//! Remember the identity of a confirmed Plex server, independently of its network address.
//! Only private IPv4 endpoints are eligible for LAN recovery. Discovery is a hint,
//! never permission to send a token. Probe /identity without any Plex credentials first.
use crate::plex::{self, Server};
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use url::Url;

pub(crate) fn digest(parts: &[&str]) -> String {
    use std::fmt::Write;
    let mut hash = Context::new(&SHA256);
    for part in parts {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    let mut key = String::with_capacity(64);
    for b in hash.finish().as_ref() {
        let _ = write!(key, "{b:02x}");
    }
    key
}

#[derive(Clone, Serialize, Deserialize)]
struct Identity {
    machine: String,
    lan: Option<SocketAddrV4>,
    #[serde(default)]
    origins: Vec<String>,
}

fn location(s: &Server) -> PathBuf {
    let key = digest(&["endpoint", &s.id, &s.token, &s.base]);
    plex::dir().join("servers").join(format!("{key}.json"))
}

fn machine_id(value: &str) -> Option<&str> {
    (!value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then_some(value)
}

fn load(s: &Server) -> Option<Identity> {
    let bytes = fs::read(location(s)).ok()?;
    // Legacy files only stored a LAN hint and a machine ID. Never accept
    // external addresses from an unauthenticated legacy file.
    let record = if bytes.starts_with(b"{") {
        let mut old: Identity = serde_json::from_slice(&bytes).ok()?;
        old.origins.clear();
        old
    } else {
        serde_json::from_slice(&plex::protect(&bytes, false).ok()?).ok()?
    };
    machine_id(&record.machine)?;
    Some(record)
}

fn store(s: &Server, record: &Identity) {
    let path = location(s);
    let tmp = path.with_extension("tmp");
    static LOCK: Mutex<()> = Mutex::new(());
    let Ok(_guard) = LOCK.lock() else { return };
    if let Ok(data) = serde_json::to_vec(record)
        && let Ok(data) = plex::protect(&data, true)
        && fs::create_dir_all(path.parent().unwrap()).is_ok()
        && fs::write(&tmp, data).is_ok()
    {
        let _ = fs::rename(tmp, path);
    }
}

pub(crate) fn artwork_scope(s: &Server) -> String {
    let identity = load(s).map(|v| v.machine);
    digest(&[
        "artwork",
        &s.id,
        &s.token,
        identity.as_deref().unwrap_or(&s.base),
    ])
}

fn local(ip: Ipv4Addr, port: u16) -> Option<SocketAddrV4> {
    (ip.is_private() && port > 0 && !matches!(ip.octets()[3], 0 | 255))
        .then_some(SocketAddrV4::new(ip, port))
}

// plex.direct names encode the local address. Never do a DNS lookup for candidates.
fn direct(base: &str) -> Option<SocketAddrV4> {
    let url = Url::parse(base).ok()?;
    let host = url.host_str()?;
    let ip = if let Some(name) = host.strip_suffix(".plex.direct") {
        let (encoded, domain) = name.split_once('.')?;
        if domain.is_empty() {
            return None;
        }
        encoded.replace('-', ".").parse().ok()?
    } else {
        host.parse().ok()?
    };
    local(ip, url.port_or_known_default()?)
}

pub(crate) fn is_lan(s: &Server) -> bool {
    direct(&s.base).is_some()
}

pub(crate) fn lan_ready(s: &Server) -> bool {
    load(s)
        .and_then(|record| record.lan)
        .and_then(|a| local(*a.ip(), a.port()))
        .is_some()
}

fn eligible(base: &str) -> bool {
    Url::parse(base).is_ok_and(|url| {
        url.origin().ascii_serialization() == base
            && (url.scheme() == "https" || (url.scheme() == "http" && direct(base).is_some()))
    })
}

const MAX_ROUTES: usize = 8;

impl Identity {
    fn include(&mut self, base: &str) {
        if eligible(base)
            && self.origins.len() < MAX_ROUTES
            && !self.origins.iter().any(|b| b == base)
        {
            self.origins.push(base.to_owned());
        }
    }

    fn candidates(&self, current: &str) -> Vec<String> {
        let mut bases = Vec::new();
        let mut add = |base: String| {
            if base != current && eligible(&base) && !bases.contains(&base) {
                bases.push(base);
            }
        };
        // A raw IP also works without a DNS resolver or an internet link.
        if let Some(addr) = self.lan.and_then(|a| local(*a.ip(), a.port())) {
            add(format!("http://{addr}"));
        }
        for base in self.origins.iter().take(MAX_ROUTES) {
            add(base.clone());
            if let Some(addr) = direct(base) {
                add(format!("http://{addr}"));
            }
        }
        bases.sort_by_key(|base| direct(base).is_none());
        bases
    }
}

// One desktop session owns one Plex connection. Keep the last working route
// in memory across the playback, history, and artwork worker threads. Keys
// include the token, but the registry never retains the token itself.
struct Routes {
    keys: Vec<String>,
    active: String,
    record: Identity,
}

static ROUTES: Mutex<Option<Routes>> = Mutex::new(None);

// Cached browsing can begin before the saved IP is confirmed. Never send
// credentials to a potentially reassigned address while the catalog connects.
static UNVERIFIED: Mutex<Option<String>> = Mutex::new(None);

pub(super) fn guard_cached(s: &Server) {
    *UNVERIFIED.lock().unwrap() = Some(key(s));
}

pub(super) fn awaiting_verification(s: &Server) -> bool {
    !DIRECT.get()
        && UNVERIFIED
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|k| k == &key(s))
}

pub(super) fn verified(s: &Server) {
    let mut unverified = UNVERIFIED.lock().unwrap();
    if unverified.as_ref().is_some_and(|k| k == &key(s)) {
        *unverified = None;
    }
}

/// Initialize a fresh player process with its parent's active Plex endpoint.
/// No network requests or sign-in changes. Alternates still require a fresh
/// /identity check immediately before use.
pub(super) fn restore_routes(s: &Server) {
    if let Some(record) = load(s) {
        activate(s, &record, &[]);
    }
}

// A manual Sync asks for the original address. The catalog request must
// try that address directly, even if a background job just switched routes.
thread_local! {
    static DIRECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn catalog(endpoints: Vec<Server>) -> plex::Result<(Server, plex::Library)> {
    let old = DIRECT.replace(true);
    let result = Server::connect(endpoints);
    DIRECT.set(old);
    result
}

fn key(s: &Server) -> String {
    digest(&["route", &s.id, &s.token, &s.base])
}

fn activate(server: &Server, record: &Identity, known: &[Server]) {
    if let Ok(mut routes) = ROUTES.lock() {
        *routes = Some(Routes {
            keys: known
                .iter()
                .map(key)
                .chain(std::iter::once(key(server)))
                .collect(),
            active: server.base.clone(),
            record: record.clone(),
        });
    }
}

pub(crate) fn current(s: &Server) -> Option<Server> {
    if DIRECT.get() {
        return None;
    }
    let routes = ROUTES.lock().ok()?;
    let state = routes.as_ref()?;
    if state.active == s.base || !state.keys.contains(&key(s)) {
        return None;
    }
    Some(Server {
        base: state.active.clone(),
        ..s.clone()
    })
}

fn select(s: &Server, other: &Server, record: &Identity) {
    if let Ok(mut routes) = ROUTES.lock()
        && let Some(state) = routes.as_mut()
        && state.keys.contains(&key(s))
        && state.record.machine == record.machine
    {
        state.active = other.base.clone();
        let next = key(other);
        if !state.keys.contains(&next) {
            state.keys.push(next);
        }
        state.record = record.clone();
    }
}

fn remember_routes(server: &Server, endpoints: &[Server]) {
    let Some(id) = probe(&server.base).or_else(|| {
        server
            .get("/")
            .ok()?
            .get("MediaContainer")?
            .get("machineIdentifier")?
            .as_str()
            .and_then(machine_id)
            .map(str::to_owned)
    }) else {
        return;
    };
    let mut record = load(server)
        .filter(|old| old.machine == id)
        .unwrap_or(Identity {
            machine: id,
            lan: None,
            origins: vec![],
        });
    let old = std::mem::take(&mut record.origins);
    record.include(&server.base);
    for endpoint in endpoints {
        if endpoint.id == server.id && endpoint.token == server.token {
            record.include(&endpoint.base);
        }
    }
    for base in old {
        record.include(&base);
    }
    // Alternate URLs are only hints. Recheck /identity immediately before
    // using one, even when it came directly from the Plex account.
    record.lan = direct(&server.base)
        .filter(|a| server.base == format!("http://{a}"))
        .or_else(|| find(server, &record, discover, verify));
    store(server, &record);
    activate(server, &record, std::slice::from_ref(server));
}

pub(super) fn connect(
    endpoints: Vec<Server>,
    live: bool,
) -> plex::Result<(Server, plex::Library, Option<Server>)> {
    if !live {
        return catalog(endpoints).map(|(s, lib)| (s, lib, None));
    }
    let primary = endpoints.first().ok_or("No available server.")?;
    // A cached private IP can be reassigned to another machine by DHCP.
    // Probe its identity before sending a saved credential after a restart.
    let known = load(primary);
    let primary_ok = known.as_ref().is_none_or(|record| {
        !is_lan(primary) || probe(&primary.base).as_deref() == Some(&record.machine)
    });
    let direct = if primary_ok {
        catalog(endpoints.clone())
    } else {
        Err("The saved local Plex address no longer identifies your server.")
    };
    match direct {
        Ok((server, library)) => {
            verified(&server);
            remember_routes(&server, &endpoints);
            Ok((server, library, None))
        }
        Err(err) => {
            let record = known.ok_or(err)?;
            let (library, recovered) = try_alternates(primary, record, |other| {
                catalog(vec![other.clone()])
                    .ok()
                    .map(|(_, library)| library)
            })
            .ok_or(err)?;
            if let Some(record) = load(&recovered) {
                activate(&recovered, &record, std::slice::from_ref(primary));
            }
            verified(&recovered);
            Ok((recovered, library, Some(primary.clone())))
        }
    }
}

fn announcement(data: &[u8], from: SocketAddr, machine: &str) -> Option<SocketAddrV4> {
    let SocketAddr::V4(sender) = from else {
        return None;
    };
    let mut lines = std::str::from_utf8(data).ok()?.lines();
    let mut status = lines.next()?.split_ascii_whitespace();
    if !matches!(status.next(), Some("HTTP/1.0" | "HTTP/1.1")) || status.next()? != "200" {
        return None;
    }
    let mut id = None;
    let mut port = 32400;
    for line in lines.take_while(|l| !l.is_empty()) {
        let Some((key, val)) = line.split_once(':') else {
            continue;
        };
        if key.eq_ignore_ascii_case("Resource-Identifier") {
            id = Some(val.trim());
        }
        if key.eq_ignore_ascii_case("Port") {
            port = val.trim().parse().ok()?;
        }
    }
    if id? != machine {
        return None;
    }
    local(*sender.ip(), port)
}

fn discover(machine: &str) -> Option<SocketAddrV4> {
    let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    udp.set_broadcast(true).ok()?;
    udp.send_to(b"M-SEARCH * HTTP/1.1\r\n\r\n", (Ipv4Addr::BROADCAST, 32414))
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(1400);
    let mut buf = [0; 4096];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        udp.set_read_timeout(Some(left)).ok()?;
        let (n, sender) = udp.recv_from(&mut buf).ok()?;
        if let Some(addr) = announcement(&buf[..n], sender, machine) {
            return Some(addr);
        }
    }
    None
}

// Older Plex versions may ignore Accept and return a small XML MediaContainer.
fn identity(bytes: &[u8]) -> Option<String> {
    use quick_xml::{Reader, events::Event};
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) {
        return machine_id(v["MediaContainer"]["machineIdentifier"].as_str()?).map(str::to_owned);
    }
    let mut xml = Reader::from_reader(bytes);
    xml.config_mut().trim_text(true);
    xml.config_mut().expand_empty_elements = true;
    let mut id = None;
    let mut closed = false;
    loop {
        match xml.read_event().ok()? {
            Event::Decl(_) if id.is_none() => (),
            Event::Start(tag) if tag.name().as_ref() == b"MediaContainer" && id.is_none() => {
                for attr in tag.attributes() {
                    let attr = attr.ok()?;
                    if attr.key.as_ref() == b"machineIdentifier" {
                        id = Some(machine_id(std::str::from_utf8(&attr.value).ok()?)?.to_owned());
                    }
                }
                id.as_ref()?;
            }
            Event::End(tag) if tag.name().as_ref() == b"MediaContainer" && !closed => closed = true,
            Event::Eof if closed => return id,
            _ => return None,
        }
    }
}

fn probe(base: &str) -> Option<String> {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_millis(1600))
        .build();
    let rsp = agent
        .get(&format!("{base}/identity"))
        .set("Accept", "application/json")
        .call()
        .ok()?;
    if rsp.status() != 200 {
        return None;
    }
    let mut data = Vec::new();
    rsp.into_reader().take(16385).read_to_end(&mut data).ok()?;
    if data.len() > 16384 {
        return None;
    }
    identity(&data)
}

fn verify(addr: SocketAddrV4, expected: &str) -> bool {
    probe(&format!("http://{addr}")).as_deref() == Some(expected)
}

fn find(
    s: &Server,
    record: &Identity,
    discover: impl FnOnce(&str) -> Option<SocketAddrV4>,
    verify: impl Fn(SocketAddrV4, &str) -> bool,
) -> Option<SocketAddrV4> {
    machine_id(&record.machine)?;
    let mut tried = Vec::new();
    for addr in [record.lan, direct(&s.base)]
        .into_iter()
        .chain(record.origins.iter().take(MAX_ROUTES).map(|b| direct(b)))
        .chain(std::iter::once_with(|| discover(&record.machine)))
        .flatten()
    {
        if local(*addr.ip(), addr.port()).is_none()
            || tried.contains(&addr)
            || s.base == format!("http://{addr}")
        {
            continue;
        }
        tried.push(addr);
        if verify(addr, &record.machine) {
            return Some(addr);
        }
    }
    None
}

fn try_alternates<T>(
    s: &Server,
    mut record: Identity,
    attempt: impl FnMut(&Server) -> Option<T>,
) -> Option<(T, Server)> {
    let (value, other) = verified_route(s, &record, probe, discover, attempt)?;
    record.include(&s.base);
    record.include(&other.base);
    if let Some(addr) = direct(&other.base) {
        record.lan = Some(addr);
    }
    store(s, &record);
    store(&other, &record);
    select(s, &other, &record);
    Some((value, other))
}

fn verified_route<T>(
    s: &Server,
    record: &Identity,
    probe: impl Fn(&str) -> Option<String>,
    discover: impl Fn(&str) -> Option<SocketAddrV4>,
    mut attempt: impl FnMut(&Server) -> Option<T>,
) -> Option<(T, Server)> {
    machine_id(&record.machine)?;
    let mut bases = record.candidates(&s.base);
    let mut discovered = false;
    let mut index = 0;
    while index < bases.len() || !discovered {
        if index == bases.len() {
            discovered = true;
            let addr = discover(&record.machine)?;
            let base = format!("http://{addr}");
            if base == s.base || bases.contains(&base) {
                break;
            }
            bases.push(base);
        }
        let base = &bases[index];
        index += 1;
        if probe(base).as_deref() != Some(&record.machine) {
            continue;
        }
        let other = Server {
            base: base.clone(),
            ..s.clone()
        };
        let Some(value) = attempt(&other) else {
            continue;
        };
        return Some((value, other));
    }
    None
}

fn replayable(kind: ureq::ErrorKind, repeat_safe: bool) -> bool {
    use ureq::ErrorKind::*;
    matches!(kind, Dns | ConnectionFailed | ProxyConnect)
        || (repeat_safe && matches!(kind, Io | BadStatus | BadHeader))
}

// Reads and absolute timeline positions are safe to retry. Never blindly
// reissue a scrobble after a timeout as it may already have reached Plex.
pub(crate) fn retry<T>(
    s: &Server,
    mut error: Box<ureq::Error>,
    repeat_safe: bool,
    operation: impl Fn(&Server) -> Result<T, Box<ureq::Error>>,
) -> Result<T, Box<ureq::Error>> {
    if DIRECT.get() || !replayable(error.kind(), repeat_safe) {
        return Err(error);
    }
    let record = ROUTES.lock().ok().and_then(|routes| {
        let routes = routes.as_ref()?;
        routes.keys.contains(&key(s)).then(|| routes.record.clone())
    });
    let Some(record) = record else {
        return Err(error);
    };
    // Stop trying further endpoints after a rejection, or any error for
    // which we cannot establish whether a mutation was already applied.
    try_alternates(s, record, |other| {
        if !replayable(error.kind(), repeat_safe) {
            return None;
        }
        match operation(other) {
            Ok(value) => Some(value),
            Err(err) => {
                error = err;
                None
            }
        }
    })
    .map(|(value, _)| value)
    .ok_or(error)
}

// Return the actual working endpoint for direct playback and stream setup.
pub(super) fn read_with_lan<T>(
    s: &Server,
    live: bool,
    read: impl Fn(&Server) -> plex::Result<T>,
) -> plex::Result<(T, Option<Server>)> {
    let routed = live.then(|| current(s)).flatten();
    let value = read(routed.as_ref().unwrap_or(s))?;
    Ok((value, live.then(|| current(s)).flatten()))
}

pub fn fallback(s: &Server) -> Option<Server> {
    let record = load(s)?;
    try_alternates(s, record, |_| Some(())).map(|(_, server)| server)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_url_stays_closed_until_catalog_verification() {
        let s = Server {
            id: "cached-url-test".into(),
            name: String::new(),
            base: "http://192.168.42.42:32400".into(),
            token: "test".into(),
        };
        guard_cached(&s);
        assert!(s.url("/library/sections").is_err());
        DIRECT.set(true);
        assert!(s.url("/library/sections").is_ok());
        DIRECT.set(false);
        assert!(s.url("/library/sections").is_err());
        verified(&s);
        assert!(s.url("/library/sections").is_ok());
    }
    #[test]
    fn recovery_never_sends_credentials_to_an_unverified_endpoint() {
        let server = Server {
            name: "Test".into(),
            id: "client".into(),
            base: "https://primary.test".into(),
            token: "dummy".into(),
        };
        let record = Identity {
            machine: "expected".into(),
            lan: Some("192.168.10.3:32400".parse().unwrap()),
            origins: vec![
                "https://primary.test".into(),
                "https://first.test".into(),
                "https://second.test".into(),
            ],
        };
        let mut attempted = Vec::new();
        let (value, route) = verified_route(
            &server,
            &record,
            |url| {
                Some(
                    if url.starts_with("http://") {
                        "wrong-machine"
                    } else {
                        "expected"
                    }
                    .into(),
                )
            },
            |_| panic!("no discovery needed"),
            |s| {
                attempted.push(s.base.clone());
                (s.base == "https://second.test").then_some(42)
            },
        )
        .unwrap();
        assert_eq!(attempted, ["https://first.test", "https://second.test"]);
        assert_eq!(value, 42);
        assert_eq!(route.token, server.token);
        assert_eq!(route.base, "https://second.test");
        assert!(
            verified_route(
                &server,
                &record,
                |_| None,
                |_| None,
                |_| -> Option<()> { panic!("must not send a credential when all probes failed") }
            )
            .is_none()
        );
    }

    #[test]
    fn failed_catalog_section_does_not_replace_a_complete_library() {
        let (s, requests) = crate::history::tests::mock(vec![
            r#"{"MediaContainer":{"Directory":[{"key":"1","type":"movie"},{"key":"2","type":"show"}]}}"#,
            r#"{"MediaContainer":{"Metadata":[{"ratingKey":"100","type":"movie"}]}}"#,
            "not json",
        ]);
        assert!(catalog(vec![s]).is_err());
        assert_eq!(requests.join().unwrap().len(), 3);
    }
    #[test]
    fn only_remember_canonical_origins_and_prefer_local_endpoints() {
        let mut identity = Identity {
            machine: "abc".into(),
            lan: None,
            origins: vec![],
        };
        for url in [
            "https://example.test",
            "https://second.test",
            "http://192.168.10.2:32400",
            "https://example.test",
            "http://not-local.test",
            "https://user@unsafe.test",
            "https://other.invalid/path",
            "https://other.invalid?key=1",
            "file:///example",
        ] {
            identity.include(url);
        }
        assert_eq!(
            identity.candidates("https://example.test"),
            ["http://192.168.10.2:32400", "https://second.test"]
        );
    }

    #[test]
    fn legacy_lan_record_still_parses() {
        let old: Identity =
            serde_json::from_str(r#"{"machine":"abc","lan":"10.1.1.9:32400"}"#).unwrap();
        assert_eq!(
            old.candidates("https://server.example"),
            ["http://10.1.1.9:32400"]
        );
    }

    #[test]
    fn only_presend_failures_can_repeat_watched_updates() {
        use ureq::ErrorKind::*;
        assert!(replayable(Dns, false));
        assert!(replayable(ConnectionFailed, false));
        assert!(!replayable(Io, false));
        assert!(replayable(Io, true));
        assert!(!replayable(HTTP, true));
    }

    #[test]
    fn accepts_json_and_xml_identity_only_from_root() {
        for data in [
            r#"{"MediaContainer":{"machineIdentifier":"server-1"}}"#,
            r#"<?xml version="1.0"?><MediaContainer size="0" machineIdentifier="server-1"/>"#,
            r#"<MediaContainer machineIdentifier="server-1"></MediaContainer>"#,
        ] {
            assert_eq!(identity(data.as_bytes()).as_deref(), Some("server-1"));
        }
        for data in [
            r#"{"machineIdentifier":"server-1"}"#,
            r#"<other machineIdentifier="server-1"/>"#,
            r#"<MediaContainer machineIdentifier=""/>"#,
            r#"<MediaContainer machineIdentifier="server-1">"#,
            r#"<MediaContainer machineIdentifier="server-1" machineIdentifier="server-2"/>"#,
        ] {
            assert!(identity(data.as_bytes()).is_none());
        }
    }

    #[test]
    fn only_private_ipv4_candidates() {
        assert_eq!(
            direct("https://192-168-1-8.server.plex.direct:32222")
                .unwrap()
                .to_string(),
            "192.168.1.8:32222"
        );
        for url in [
            "http://localhost:32400",
            "https://127.0.0.1",
            "http://169.254.169.254",
            "https://8-8-8-8.server.plex.direct",
            "http://192-168-2-2.server.plex.direct.example",
            "http://192.168.3.2:0",
        ] {
            assert!(direct(url).is_none());
        }
    }

    #[test]
    fn discovery_uses_source_address_and_requires_matching_id() {
        let msg=b"HTTP/1.0 200 OK\r\nLocation: http://8.8.8.8\r\nPort: 32400\r\nResource-Identifier: abc\r\n\r\n";
        let from = "10.0.0.6:32414".parse().unwrap();
        assert_eq!(
            announcement(msg, from, "abc").unwrap().to_string(),
            "10.0.0.6:32400"
        );
        assert!(announcement(msg, from, "abc2").is_none());
        assert!(announcement(msg, "8.8.8.8:32414".parse().unwrap(), "abc").is_none());
    }

    #[test]
    fn stale_address_requires_verified_rediscovery() {
        let s = Server {
            name: "Test".into(),
            id: "pc".into(),
            base: "https://example.test".into(),
            token: "test".into(),
        };
        let stale = "192.168.0.4:32400".parse().unwrap();
        let fresh = "192.168.0.5:32400".parse().unwrap();
        let mut r = Identity {
            machine: "known".into(),
            lan: Some(stale),
            origins: vec![],
        };
        assert!(find(&s, &r, |_| Some(fresh), |_, _| false).is_none());
        assert_eq!(
            find(
                &s,
                &r,
                |_| Some(fresh),
                |addr, id| addr == fresh && id == "known"
            ),
            Some(fresh)
        );
        r.lan = Some("8.8.8.8:32400".parse().unwrap());
        assert!(find(&s, &r, |_| None, |_, _| panic!("public endpoint probed")).is_none());
        r.machine.clear();
        assert!(find(&s, &r, |_| Some(fresh), |_, _| true).is_none());
    }
}
