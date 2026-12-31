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
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::node::{base, device, flow, host, listed, node, node_id, port, receiver, receiver_id, sender, source, websocket_uri, NODE_TYPE};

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

/// One resource to register: its type ("node", "sender" …), id, version and body.
struct Resource {
    resource_type: &'static str,
    id: String,
    version: String,
    data: Value,
}

impl Resource {
    fn new(resource_type: &'static str, data: Value) -> Resource {
        Resource { resource_type, id: data["id"].as_str().unwrap_or("").to_string(), version: data["version"].as_str().unwrap_or("").to_string(), data }
    }
}

/// What the resources are made from. While it stays the same, they stay the same.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Stamp {
    /// The number of tallies in the store (tallies are only added).
    tallies: usize,
    mqtt_connected: bool,
    mqtt_since: f64,
    /// The IS-05 activations so far.
    activations: u64,
    /// The changes of the published set so far.
    published: u64,
}

/// Gives the stamp now.
fn stamp() -> Stamp {
    Stamp {
        tallies: crate::state().lock().unwrap().tallies.len(),
        mqtt_connected: crate::mqtt::connected(),
        mqtt_since: crate::mqtt::since(),
        activations: crate::connection::revision(),
        published: crate::published::revision(),
    }
}

/// Gives each resource in registration order, of the published tallies.
///
/// Why: the registrar sends each resource whose version changed.
fn resources() -> Vec<Resource> {
    let all = listed(&crate::published::current());
    let mqtt_connected = crate::mqtt::connected();
    let mut ordered = Vec::new();
    let mut push = |resource_type: &'static str, data: Value| ordered.push(Resource::new(resource_type, data));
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

/// What a heartbeat found.
enum Heartbeat {
    Alive,
    /// The registry does not know the node any more (404).
    Forgotten,
    Failed,
}

/// What this node has in one registry, and what it wants there.
struct Registration {
    /// id → (type, version) of each resource the registry took.
    sent: HashMap<String, (&'static str, String)>,
    wanted: Vec<Resource>,
    /// What `wanted` was made from. None: make it again.
    stamp: Option<Stamp>,
    /// `sent` may hold resources that `wanted` does not.
    remove_old: bool,
    last_heartbeat: Instant,
    heartbeat_every: Duration,
}

impl Registration {
    fn new(heartbeat_every: Duration) -> Registration {
        Registration { sent: HashMap::new(), wanted: Vec::new(), stamp: None, remove_old: false, last_heartbeat: Instant::now(), heartbeat_every }
    }

    /// Forgets what the registry took, so that the next pass registers everything again.
    fn forget(&mut self) {
        self.sent.clear();
        self.stamp = None;
    }

    /// Sends a heartbeat when one is due. Why: a long registration or removal must not stop them, else the registry
    /// drops the node before the end.
    fn heartbeat(&mut self, agent: &ureq::Agent, base: &str, node_id: &str) -> Heartbeat {
        if self.last_heartbeat.elapsed() < self.heartbeat_every {
            return Heartbeat::Alive;
        }
        self.last_heartbeat = Instant::now();
        match agent.post(&format!("{base}/health/nodes/{node_id}")).send_bytes(&[]) {
            Ok(_) => Heartbeat::Alive,
            Err(ureq::Error::Status(404, _)) => Heartbeat::Forgotten,
            Err(_) => Heartbeat::Failed,
        }
    }

    /// One pass: keeps the registry at `base` in step. False: the registry failed.
    ///
    /// `build` runs only when `stamp` moved, so that a pass with nothing new makes nothing.
    fn pass(&mut self, agent: &ureq::Agent, base: &str, node_id: &str, stamp: Stamp, build: impl FnOnce() -> Vec<Resource>) -> bool {
        if !self.sent.is_empty() {
            match self.heartbeat(agent, base, node_id) {
                Heartbeat::Alive => {}
                Heartbeat::Forgotten => self.forget(),
                Heartbeat::Failed => return false,
            }
        }
        if self.stamp != Some(stamp) {
            self.wanted = build();
            self.stamp = Some(stamp);
            self.remove_old = true;
        }
        let wanted = std::mem::take(&mut self.wanted);
        let answered = self.register(agent, base, node_id, &wanted) && (!self.remove_old || self.remove(agent, base, node_id, &wanted));
        self.wanted = wanted;
        if !answered {
            return false;
        }
        // The first heartbeat follows the first registration.
        if !self.sent.is_empty() {
            match self.heartbeat(agent, base, node_id) {
                Heartbeat::Alive => {}
                Heartbeat::Forgotten => self.forget(),
                Heartbeat::Failed => return false,
            }
        }
        true
    }

    /// Posts each wanted resource whose version the registry does not have. False: the registry failed.
    fn register(&mut self, agent: &ureq::Agent, base: &str, node_id: &str, wanted: &[Resource]) -> bool {
        for resource in wanted {
            if self.sent.get(&resource.id).is_some_and(|(_, sent_version)| sent_version == &resource.version) {
                continue;
            }
            if wbs_common::is_shutting_down() {
                return true;
            }
            // The node goes first, so there is a node to keep alive as soon as `sent` holds anything.
            if !self.sent.is_empty() {
                match self.heartbeat(agent, base, node_id) {
                    Heartbeat::Alive => {}
                    Heartbeat::Forgotten => {
                        self.forget();
                        return true;
                    }
                    Heartbeat::Failed => return false,
                }
            }
            let fresh = resource.resource_type == "node" && self.sent.is_empty();
            #[allow(clippy::result_large_err)] // ureq's own Error.
            let post = || agent.post(&format!("{base}/resource")).set("Content-Type", "application/json").send_string(&json!({"type": resource.resource_type, "data": resource.data}).to_string());
            let mut result = post();
            if fresh && matches!(&result, Ok(response) if response.status() == 200) {
                let _ = agent.delete(&format!("{base}/resource/nodes/{}", resource.id)).call();
                result = post();
            }
            match result {
                Ok(_) => {
                    if fresh {
                        self.last_heartbeat = Instant::now();
                    }
                    self.sent.insert(resource.id.clone(), (resource.resource_type, resource.version.clone()));
                }
                Err(error) => {
                    wbs_log::warn("IS-07", &format!("register {} at {base}: {error}", resource.resource_type));
                    return false;
                }
            }
        }
        true
    }

    /// Deletes what the registry has and the node no longer wants: receivers and senders first. False: the registry
    /// failed.
    fn remove(&mut self, agent: &ureq::Agent, base: &str, node_id: &str, wanted: &[Resource]) -> bool {
        let order = |resource_type: &str| ["receiver", "sender", "flow", "source", "device", "node"].iter().position(|candidate| *candidate == resource_type).unwrap_or(9);
        let wanted_ids: HashSet<&str> = wanted.iter().map(|resource| resource.id.as_str()).collect();
        let mut gone: Vec<(String, &'static str)> =
            self.sent.iter().filter(|(id, _)| !wanted_ids.contains(id.as_str())).map(|(id, (resource_type, _))| (id.clone(), *resource_type)).collect();
        gone.sort_by_key(|(_, resource_type)| order(resource_type));
        for (id, resource_type) in gone {
            match self.heartbeat(agent, base, node_id) {
                Heartbeat::Alive => {}
                Heartbeat::Forgotten => {
                    self.forget();
                    return true;
                }
                Heartbeat::Failed => return false,
            }
            let _ = agent.delete(&format!("{base}/resource/{resource_type}s/{id}")).call();
            self.sent.remove(&id);
        }
        self.remove_old = false;
        true
    }
}

/// The registrar thread: registers with the best registry heard, keeps it in step and sends heartbeats. Without a
/// registry (for 5 seconds), it advertises peer to peer.
///
/// Why: http.rs serve() starts it. At shutdown, it tells the subscribers, leaves the registry and withdraws.
pub(crate) fn registrar() {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
    let mut registration = Registration::new(HEARTBEAT);
    let mut current: Option<String> = None;
    let mut failed: HashMap<String, Instant> = HashMap::new();
    let mut no_registry_since: Option<Instant> = None;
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
                wbs_log::information("IS-07", &format!("node left {url}: the profile announces nothing"));
            }
            registration.forget();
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
        let ok = registration.pass(&agent, &base, &node_id(), stamp(), resources);
        if ok {
            failed.clear();
            if REGISTERED.lock().unwrap().as_deref() != Some(url.as_str()) {
                wbs_log::information("IS-07", &format!("node registered with {url}"));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A registry on the loopback address that takes everything, and keeps each request as "METHOD url".
    fn fake_registry() -> (String, Arc<Mutex<Vec<String>>>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                seen.lock().unwrap().push(format!("{} {}", request.method(), request.url()));
                // Each answer takes a moment, as a registry's does.
                std::thread::sleep(Duration::from_millis(1));
                let _ = request.respond(tiny_http::Response::empty(201));
            }
        });
        (base, requests)
    }

    fn made(count: usize) -> Vec<Resource> {
        let mut all = vec![Resource::new("node", json!({"id": "node", "version": "1:0"}))];
        all.extend((0..count).map(|number| Resource::new("sender", json!({"id": format!("sender-{number}"), "version": "1:0"}))));
        all
    }

    #[test]
    fn heartbeats_go_on_during_a_long_registration_and_an_idle_pass_builds_nothing() {
        let (base, requests) = fake_registry();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        let every = Duration::from_millis(20);
        let mut registration = Registration::new(every);
        let first = Stamp { tallies: 300, mqtt_connected: false, mqtt_since: 0.0, activations: 0, published: 0 };
        assert!(registration.pass(&agent, &base, "node", first, || made(300)));
        let log = std::mem::take(&mut *requests.lock().unwrap());
        assert_eq!(log.iter().filter(|line| *line == "POST /resource").count(), 301);
        // Heartbeats come between the registrations, never a long run without one.
        let longest_run = log.split(|line| line.starts_with("POST /health")).map(<[String]>::len).max().unwrap();
        assert!(log.iter().filter(|line| line.starts_with("POST /health")).count() > 3 && longest_run < 100, "longest run {longest_run}");

        assert!(registration.pass(&agent, &base, "node", first, || panic!("an idle pass builds nothing")));
        assert!(requests.lock().unwrap().iter().all(|line| line.starts_with("POST /health")));
        requests.lock().unwrap().clear();

        // One resource removed: one DELETE, and nothing posted.
        let next = Stamp { published: 1, ..first };
        assert!(registration.pass(&agent, &base, "node", next, || made(299)));
        let log: Vec<String> = requests.lock().unwrap().iter().filter(|line| !line.starts_with("POST /health")).cloned().collect();
        assert_eq!(log, ["DELETE /resource/senders/sender-299"]);
    }
}
