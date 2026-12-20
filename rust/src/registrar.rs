// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The node's registration: with the best registry heard, else an advertisement peer to peer.
//!
//! The registrar registers with the best registry heard (_nmos-register._tcp): the resources in order, heartbeats each
//! 5 seconds, and a new registration after a 404. When there is no registry, it advertises the node peer to peer
//! (_nmos-node._tcp). When the install profile goes quiet, it leaves the registry and stops the advertisement.
//!
//! Why it is a separate file: registration is a job apart from the node's routes (node.rs) and the listener (http.rs).
//! http.rs starts registrar() and browse_registries(); node.rs re-exports mdns(), on_air() and status().

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::node::{base, device, flow, host, node, node_id, port, receiver, receiver_id, sender, source, websocket_uri, NODE_TYPE};

/// The Bonjour types of an NMOS (Networked Media Open Specifications) registry (v1.3 and an older name). Why: http.rs browses each one.
pub(crate) const REGISTRY_TYPES: [&str; 2] = ["_nmos-register._tcp.local.", "_nmos-registration._tcp.local."];
/// The time between two heartbeats. Why: a registry drops a node without a heartbeat.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// Gives the module's own Bonjour daemon, or None when Bonjour does not start.
///
/// Why: the registrar, MQTT (Message Queuing Telemetry Transport) and WILD browse and advertise with it.
pub fn mdns() -> Option<&'static mdns_sd::ServiceDaemon> {
    static DAEMON: OnceLock<Option<mdns_sd::ServiceDaemon>> = OnceLock::new();
    DAEMON.get_or_init(|| mdns_sd::ServiceDaemon::new().map_err(|error| wbs_log::warn("IS-07", &format!("Bonjour off: {error}"))).ok()).as_ref()
}

/// A registry heard on Bonjour: its URL (Uniform Resource Locator) and its priority (lower is better).
///
/// Why: the registrar picks the best registry.
#[derive(Clone, Debug)]
struct Registry {
    url: String,
    priority: i64,
}

/// Gives the registries heard, by full name. Why: the browse threads write them, and the registrar reads them.
fn registries() -> &'static Mutex<HashMap<String, Registry>> {
    static REGISTRIES: OnceLock<Mutex<HashMap<String, Registry>>> = OnceLock::new();
    REGISTRIES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The URL of the registry that the node is registered with. Why: on_air() and status() show it.
static REGISTERED: Mutex<Option<String>> = Mutex::new(None);
/// The full name of the peer-to-peer advertisement. Why: advertise(false) withdraws it.
static ADVERTISED: Mutex<Option<String>> = Mutex::new(None);

/// Tells if the node is on NMOS now (registered, or advertised peer to peer), and with which registry.
///
/// Why: the devices list shows it. The call does no address lookup.
pub fn on_air() -> (bool, Option<String>) {
    let registry = REGISTERED.lock().ok().and_then(|registered| registered.clone());
    let peer = ADVERTISED.lock().map(|advertised| advertised.is_some()).unwrap_or(false);
    (registry.is_some() || peer, registry)
}

/// Gives the node's state: `{port, url, ws, node_id, receiver_id, live, mode, registry}`. Why: GET /api/is07 shows it.
pub fn status() -> Value {
    let registry = REGISTERED.lock().ok().and_then(|registered| registered.clone());
    let peer = ADVERTISED.lock().map(|advertised| advertised.is_some()).unwrap_or(false);
    json!({"port": port(), "url": base(), "ws": websocket_uri(), "node_id": node_id(), "receiver_id": receiver_id(), "live": crate::live(),
           "mode": if registry.is_some() { Some("registered") } else if peer { Some("peer-to-peer") } else { None }, "registry": registry})
}

/// Browses one registry type, and keeps each v1.3 HTTP (Hypertext Transfer Protocol) registry heard. Why: the
/// registrar picks from them.
pub(crate) fn browse_registries(service_type: &'static str) {
    // Local only (Tap #9): no Bonjour browse.
    if !wbs_common::profile::receive() {
        return;
    }
    let Some(daemon) = mdns() else { return };
    let Ok(events) = daemon.browse(service_type) else { return };
    while let Ok(event) = events.recv() {
        match event {
            mdns_sd::ServiceEvent::ServiceResolved(service) => {
                let property = |key: &str| service.get_property_val_str(key).map(|value| value.to_string());
                let version_1_3 = property("api_ver").map(|versions| versions.split(',').any(|version| version.trim() == "v1.3")).unwrap_or(false);
                let http = property("api_proto").map(|protocol| protocol == "http").unwrap_or(true);
                let Some(ip) = service.get_addresses_v4().into_iter().find(|address| !address.is_loopback()).or_else(|| service.get_addresses_v4().into_iter().next()) else { continue };
                if !(version_1_3 && http) {
                    continue;
                }
                let priority = property("pri").and_then(|text| text.parse().ok()).unwrap_or(100);
                let url = format!("http://{ip}:{}", service.get_port());
                registries().lock().unwrap().insert(service.get_fullname().to_string(), Registry { url, priority });
            }
            mdns_sd::ServiceEvent::ServiceRemoved(_, full_name) => {
                registries().lock().unwrap().remove(&full_name);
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
    let mqtt_connected = crate::mqtt::connected();
    let mut ordered = Vec::new();
    let mut push = |resource_type: &'static str, data: Value| ordered.push((resource_type, data["id"].as_str().unwrap_or("").to_string(), data["version"].as_str().unwrap_or("").to_string(), data));
    push("node", node());
    push("device", device(&all, mqtt_connected));
    for tally in &all {
        push("source", source(tally));
        push("flow", flow(tally));
        push("sender", sender(tally, false));
        if mqtt_connected {
            push("sender", sender(tally, true));
        }
    }
    push("receiver", receiver());
    ordered
}

/// Advertises the node peer to peer on Bonjour, or withdraws the advertisement.
///
/// Why: without a registry, controllers find the node by this advertisement.
fn advertise(on: bool) {
    let mut advertised = ADVERTISED.lock().unwrap();
    // Nothing to withdraw: no Bonjour daemon (it joins 224.0.0.251; Tap #9 local only).
    if !on && advertised.is_none() {
        return;
    }
    let Some(daemon) = mdns() else { return };
    if on && advertised.is_none() {
        let properties = [("api_proto", "http"), ("api_ver", "v1.3"), ("api_auth", "false"), ("pri", "100")];
        let name = format!("Ward-Beck Tap IS-07 {}", crate::host_name());
        if let Ok(service) = mdns_sd::ServiceInfo::new(NODE_TYPE, &name, &wbs_sdp::mdns_host(), host().to_string(), port(), &properties[..]) {
            let full_name = service.get_fullname().to_string();
            if daemon.register(service).is_ok() {
                *advertised = Some(full_name);
            }
        }
    } else if !on {
        if let Some(full_name) = advertised.take() {
            if let Ok(unregistered) = daemon.unregister(&full_name) {
                let _ = unregistered.recv_timeout(Duration::from_millis(500));
            }
        }
    }
}

/// The registrar thread: registers with the best registry heard, keeps it in step and sends heartbeats. Without a
/// registry (for 5 seconds), it advertises peer to peer.
///
/// Why: http.rs serve() starts it. At shutdown, it tells the subscribers, leaves the registry and withdraws.
pub(crate) fn registrar() {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
    let mut sent: HashMap<String, (&'static str, String)> = HashMap::new();
    let mut current: Option<String> = None;
    let mut failed: HashMap<String, Instant> = HashMap::new();
    let mut last_heartbeat = Instant::now() - HEARTBEAT;
    let mut no_registry_since: Option<Instant> = None;
    let order = |resource_type: &str| ["receiver", "sender", "flow", "source", "device", "node"].iter().position(|candidate| *candidate == resource_type).unwrap_or(9);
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
            let mut heard: Vec<Registry> = registries().lock().unwrap().values().cloned().collect();
            if !heard.is_empty() && heard.iter().all(|registry| failed.contains_key(&registry.url)) {
                failed.clear();
            }
            heard.retain(|registry| !failed.contains_key(&registry.url));
            heard.sort_by_key(|registry| registry.priority);
            if let Some(registry) = heard.first() {
                current = Some(registry.url.clone());
                last_heartbeat = Instant::now() - HEARTBEAT;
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
        if !sent.is_empty() && last_heartbeat.elapsed() >= HEARTBEAT {
            last_heartbeat = Instant::now();
            match agent.post(&format!("{base}/health/nodes/{}", node_id())).send_bytes(&[]) {
                Ok(_) => {}
                Err(ureq::Error::Status(404, _)) => sent.clear(),
                Err(_) => ok = false,
            }
        }
        let want = resources();
        for (resource_type, id, version, data) in want.iter().filter(|_| ok) {
            if sent.get(id).map(|(_, sent_version)| sent_version == version).unwrap_or(false) {
                continue;
            }
            let fresh = *resource_type == "node" && sent.is_empty();
            #[allow(clippy::result_large_err)] // ureq's own Error.
            let post = || agent.post(&format!("{base}/resource")).set("Content-Type", "application/json").send_string(&json!({"type": resource_type, "data": data}).to_string());
            let mut result = post();
            if fresh && matches!(&result, Ok(response) if response.status() == 200) {
                let _ = agent.delete(&format!("{base}/resource/nodes/{id}")).call();
                result = post();
            }
            match result {
                Ok(_) => {
                    sent.insert(id.clone(), (*resource_type, version.clone()));
                }
                Err(error) => {
                    wbs_log::warn("IS-07", &format!("register {resource_type} at {url}: {error}"));
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            let mut gone: Vec<(String, &'static str)> =
                sent.iter().filter(|(id, _)| !want.iter().any(|wanted| &wanted.1 == *id)).map(|(id, (resource_type, _))| (id.clone(), *resource_type)).collect();
            gone.sort_by_key(|(_, resource_type)| order(resource_type));
            for (id, resource_type) in gone {
                let _ = agent.delete(&format!("{base}/resource/{resource_type}s/{id}")).call();

                sent.remove(&id);
            }
        }
        if ok && last_heartbeat.elapsed() >= HEARTBEAT {
            last_heartbeat = Instant::now();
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
