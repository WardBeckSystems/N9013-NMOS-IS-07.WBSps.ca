// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The node's registration: with the best registry heard, else an advertisement peer to peer.
//!
//! The registrar registers with the best registry heard (_nmos-register._tcp): the resources in order, heartbeats each
//! 5 s, and a new registration after a 404. When there is no registry, it advertises the node peer to peer
//! (_nmos-node._tcp). When the install profile goes quiet, it leaves the registry and stops the advertisement.
//!
//! Why it is a separate file: registration is a job apart from the node's routes (node.rs) and the listener (http.rs).
//! http.rs starts registrar() and browse_registries(); node.rs re-exports mdns(), on_air() and status().

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::node::{base, device, flow, host, node, node_id, port, receiver, receiver_id, sender, source, ws_uri, NODE_TYPE};

/// The Bonjour types of an NMOS registry (v1.3 and an older name). Why: http.rs browses each one.
pub(crate) const REGISTRY_TYPES: [&str; 2] = ["_nmos-register._tcp.local.", "_nmos-registration._tcp.local."];
/// The time between two heartbeats. Why: a registry drops a node without a heartbeat.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// Gives the module's own Bonjour daemon, or None when Bonjour does not start.
///
/// Why: the registrar, MQTT and WILD browse and advertise with it.
pub fn mdns() -> Option<&'static mdns_sd::ServiceDaemon> {
    static D: OnceLock<Option<mdns_sd::ServiceDaemon>> = OnceLock::new();
    D.get_or_init(|| mdns_sd::ServiceDaemon::new().map_err(|e| wbs_log::warn("IS-07", &format!("Bonjour off: {e}"))).ok()).as_ref()
}

/// A registry heard on Bonjour: its URL and its priority (lower is better).
///
/// Why: the registrar picks the best registry.
#[derive(Clone, Debug)]
struct Registry {
    url: String,
    pri: i64,
}

/// Gives the registries heard, by full name. Why: the browse threads write them, and the registrar reads them.
fn registries() -> &'static Mutex<HashMap<String, Registry>> {
    static R: OnceLock<Mutex<HashMap<String, Registry>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The URL of the registry that the node is registered with. Why: on_air() and status() show it.
static REGISTERED: Mutex<Option<String>> = Mutex::new(None);
/// The full name of the peer-to-peer advertisement. Why: advertise(false) withdraws it.
static ADVERTISED: Mutex<Option<String>> = Mutex::new(None);

/// Tells if the node is on NMOS now (registered, or advertised peer to peer), and with which registry.
///
/// Why: the devices list shows it. The call does no address lookup.
pub fn on_air() -> (bool, Option<String>) {
    let reg = REGISTERED.lock().ok().and_then(|r| r.clone());
    let peer = ADVERTISED.lock().map(|m| m.is_some()).unwrap_or(false);
    (reg.is_some() || peer, reg)
}

/// Gives the node's state: {port, url, ws, node_id, receiver_id, live, mode, registry}. Why: GET /api/is07 shows it.
pub fn status() -> Value {
    let reg = REGISTERED.lock().ok().and_then(|r| r.clone());
    let peer = ADVERTISED.lock().map(|m| m.is_some()).unwrap_or(false);
    json!({"port": port(), "url": base(), "ws": ws_uri(), "node_id": node_id(), "receiver_id": receiver_id(), "live": crate::live(),
           "mode": if reg.is_some() { Some("registered") } else if peer { Some("peer-to-peer") } else { None }, "registry": reg})
}

/// Browses one registry type, and keeps each v1.3 HTTP registry heard. Why: the registrar picks from them.
pub(crate) fn browse_registries(ty: &'static str) {
    // Local only (Tap #9): no Bonjour browse.
    if !wbs_common::profile::receive() {
        return;
    }
    let Some(d) = mdns() else { return };
    let Ok(rx) = d.browse(ty) else { return };
    while let Ok(ev) = rx.recv() {
        match ev {
            mdns_sd::ServiceEvent::ServiceResolved(info) => {
                let get = |k: &str| info.get_property_val_str(k).map(|v| v.to_string());
                let v13 = get("api_ver").map(|v| v.split(',').any(|x| x.trim() == "v1.3")).unwrap_or(false);
                let http = get("api_proto").map(|v| v == "http").unwrap_or(true);
                let Some(ip) = info.get_addresses_v4().into_iter().find(|a| !a.is_loopback()).or_else(|| info.get_addresses_v4().into_iter().next()) else { continue };
                if !(v13 && http) {
                    continue;
                }
                let pri = get("pri").and_then(|p| p.parse().ok()).unwrap_or(100);
                let url = format!("http://{ip}:{}", info.get_port());
                registries().lock().unwrap().insert(info.get_fullname().to_string(), Registry { url, pri });
            }
            mdns_sd::ServiceEvent::ServiceRemoved(_, full) => {
                registries().lock().unwrap().remove(&full);
            }
            _ => {}
        }
    }
}

/// Gives each resource in registration order: (type, id, version, data).
///
/// Why: the registrar sends each resource whose version changed.
fn resources() -> Vec<(&'static str, String, String, Value)> {
    let all = crate::all();
    let mq = crate::mqtt::connected();
    let mut v = Vec::new();
    let mut push = |t: &'static str, d: Value| v.push((t, d["id"].as_str().unwrap_or("").to_string(), d["version"].as_str().unwrap_or("").to_string(), d));
    push("node", node());
    push("device", device(&all, mq));
    for t in &all {
        push("source", source(t));
        push("flow", flow(t));
        push("sender", sender(t, false));
        if mq {
            push("sender", sender(t, true));
        }
    }
    push("receiver", receiver());
    v
}

/// Advertises the node peer to peer on Bonjour, or withdraws the advertisement.
///
/// Why: without a registry, controllers find the node by this advertisement.
fn advertise(on: bool) {
    let mut m = ADVERTISED.lock().unwrap();
    // Nothing to withdraw: no Bonjour daemon (it joins 224.0.0.251; Tap #9 local only).
    if !on && m.is_none() {
        return;
    }
    let Some(d) = mdns() else { return };
    if on && m.is_none() {
        let props = [("api_proto", "http"), ("api_ver", "v1.3"), ("api_auth", "false"), ("pri", "100")];
        let name = format!("Ward-Beck Tap IS-07 {}", crate::host_name());
        if let Ok(info) = mdns_sd::ServiceInfo::new(NODE_TYPE, &name, &wbs_sdp::mdns_host(), host().to_string(), port(), &props[..]) {
            let full = info.get_fullname().to_string();
            if d.register(info).is_ok() {
                *m = Some(full);
            }
        }
    } else if !on {
        if let Some(full) = m.take() {
            if let Ok(rx) = d.unregister(&full) {
                let _ = rx.recv_timeout(Duration::from_millis(500));
            }
        }
    }
}

/// The registrar thread: registers with the best registry heard, keeps it in step and sends heartbeats. Without a
/// registry (for 5 s), it advertises peer to peer.
///
/// Why: http.rs serve() starts it. At shutdown, it tells the subscribers, leaves the registry and withdraws.
pub(crate) fn registrar() {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
    let mut sent: HashMap<String, (&'static str, String)> = HashMap::new();
    let mut current: Option<String> = None;
    let mut failed: HashMap<String, Instant> = HashMap::new();
    let mut last_hb = Instant::now() - HEARTBEAT;
    let mut no_registry_since: Option<Instant> = None;
    let order = |t: &str| ["receiver", "sender", "flow", "source", "device", "node"].iter().position(|x| *x == t).unwrap_or(9);
    let mut retry_now = false;
    loop {
        if !std::mem::take(&mut retry_now) {
            std::thread::sleep(Duration::from_millis(500));
        }
        if wbs_common::is_shutting_down() {
            crate::shutdown();
            if let Some(url) = current.take() {
                let _ = agent.delete(&format!("{url}/x-nmos/registration/v1.3/resource/nodes/{}", node_id())).call();
            }
            *REGISTERED.lock().unwrap() = None;
            advertise(false);
            return;
        }
        // Quiet now (the install profile changed while the Tap runs): leave the registry, stop the advertisement, wait.
        if !crate::live() {
            if let Some(url) = current.take() {
                let _ = agent.delete(&format!("{url}/x-nmos/registration/v1.3/resource/nodes/{}", node_id())).call();
                wbs_log::info("IS-07", &format!("node left {url}: the profile announces nothing"));
            }
            sent.clear();
            *REGISTERED.lock().unwrap() = None;
            advertise(false);
            continue;
        }
        if current.is_none() {
            let mut regs: Vec<Registry> = registries().lock().unwrap().values().cloned().collect();
            if !regs.is_empty() && regs.iter().all(|r| failed.contains_key(&r.url)) {
                failed.clear();
            }
            regs.retain(|r| !failed.contains_key(&r.url));
            regs.sort_by_key(|r| r.pri);
            if let Some(r) = regs.first() {
                current = Some(r.url.clone());
                last_hb = Instant::now() - HEARTBEAT;
            }
        }
        let Some(url) = current.clone() else {
            *REGISTERED.lock().unwrap() = None;
            let since = *no_registry_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(5) {
                advertise(true);
            }
            continue;
        };
        no_registry_since = None;
        advertise(false);
        let base = format!("{url}/x-nmos/registration/v1.3");
        let mut ok = true;
        if !sent.is_empty() && last_hb.elapsed() >= HEARTBEAT {
            last_hb = Instant::now();
            match agent.post(&format!("{base}/health/nodes/{}", node_id())).send_bytes(&[]) {
                Ok(_) => {}
                Err(ureq::Error::Status(404, _)) => sent.clear(),
                Err(_) => ok = false,
            }
        }
        let want = resources();
        for (t, id, ver, data) in want.iter().filter(|_| ok) {
            if sent.get(id).map(|(_, v)| v == ver).unwrap_or(false) {
                continue;
            }
            let fresh = *t == "node" && sent.is_empty();
            #[allow(clippy::result_large_err)] // ureq's own Error.
            let post = || agent.post(&format!("{base}/resource")).set("Content-Type", "application/json").send_string(&json!({"type": t, "data": data}).to_string());
            let mut r = post();
            if fresh && matches!(&r, Ok(resp) if resp.status() == 200) {
                let _ = agent.delete(&format!("{base}/resource/nodes/{id}")).call();
                r = post();
            }
            match r {
                Ok(_) => {
                    sent.insert(id.clone(), (*t, ver.clone()));
                }
                Err(e) => {
                    wbs_log::warn("IS-07", &format!("register {t} at {url}: {e}"));
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            let mut gone: Vec<(String, &'static str)> =
                sent.iter().filter(|(id, _)| !want.iter().any(|w| &w.1 == *id)).map(|(id, (t, _))| (id.clone(), *t)).collect();
            gone.sort_by_key(|(_, t)| order(t));
            for (id, t) in gone {
                let _ = agent.delete(&format!("{base}/resource/{t}s/{id}")).call();
                sent.remove(&id);
            }
        }
        if ok && last_hb.elapsed() >= HEARTBEAT {
            last_hb = Instant::now();
            match agent.post(&format!("{base}/health/nodes/{}", node_id())).send_bytes(&[]) {
                Ok(_) => {}
                Err(ureq::Error::Status(404, _)) => sent.clear(),
                Err(_) => ok = false,
            }
        }
        if ok {
            failed.clear();
            if REGISTERED.lock().unwrap().as_deref() != Some(url.as_str()) {
                wbs_log::info("IS-07", &format!("node registered with {url}"));
            }
            *REGISTERED.lock().unwrap() = Some(url.clone());
        } else {
            failed.insert(url.clone(), Instant::now());
            current = None;
            *REGISTERED.lock().unwrap() = None;
            retry_now = true;
        }
    }
}
