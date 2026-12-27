use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use url::Url;
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};

pub type Result<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Serialize, Deserialize)]
pub struct Server {
    pub name: String,
    pub base: String,
    pub token: String,
    pub id: String,
}
#[derive(Clone)]
pub struct Choice {
    pub name: String,
    pub owned: bool,
    pub endpoints: Vec<Server>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Title {
    pub cast: Vec<String>,
    pub hdr: String,
    pub versions: Vec<crate::editions::Version>,
    pub key: String,
    pub guid: String,
    pub alternate_guids: Vec<String>,
    pub name: String,
    pub kind: String,
    pub meta: String,
    pub summary: String,
    pub tagline: String,
    pub poster: String,
    pub wide: String,
    pub part: String,
    pub extra: String,
    pub show_key: String,
    pub season_key: String,
    pub season: u64,
    pub episode: u64,
    pub year: u64,
    /// YYYYMMDD for Plex's original release date, YYYY0000 if only a year is known.
    pub release_date: u64,
    pub rating: f64,
    pub last_viewed: u64,
    pub clear_logo: String,
    pub genre: String,
    pub duration: f64,
    pub offset: f64,
    pub added: u64,
    pub watched: bool,
    pub remaining: Option<u64>,
    pub member_count: Option<u64>,
    pub original_width: u64,
    pub original_height: u64,
}
impl Title {
    pub fn caption(&self) -> String {
        if self.extra.is_empty() {
            self.meta.clone()
        } else {
            self.extra.clone()
        }
    }
    pub fn progress(&self) -> f32 {
        if self.duration > 0.0 {
            (self.offset / self.duration).clamp(0., 1.) as f32
        } else {
            0.
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Library {
    pub movies: Vec<Title>,
    pub shows: Vec<Title>,
    pub ongoing: Vec<Title>,
}

pub fn dir() -> PathBuf {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join("MinovaCinemaRustPreview");
    let _ = fs::create_dir_all(&dir);
    dir
}
pub fn identifier() -> String {
    let path = dir().join("client-id");
    if let Ok(s) = fs::read_to_string(&path)
        && s.len() == 32
        && s.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return s;
    }
    let mut b = [0; 16];
    getrandom::getrandom(&mut b).expect("Windows random");
    let s = format!("{:032x}", u128::from_le_bytes(b));
    let _ = fs::write(path, &s);
    s
}
pub(crate) fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut _,
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // DPAPI allocates the result with LocalAlloc and binds it to the current Windows user.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err("Windows could not access the saved connection.");
        }
        let value = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(value)
    }
}
pub fn save(s: &Server) -> Result<()> {
    let path = dir().join("server.bin");
    let bytes = protect(&serde_json::to_vec(s).unwrap(), true)?;
    fs::write(path.with_extension("tmp"), bytes)
        .and_then(|_| fs::rename(path.with_extension("tmp"), path))
        .map_err(|_| "Could not save your Plex connection.")
}
pub fn saved() -> Option<Server> {
    let data = fs::read(dir().join("server.bin")).ok()?;
    serde_json::from_slice(&protect(&data, false).ok()?).ok()
}
pub fn forget() {
    let _ = fs::remove_file(dir().join("server.bin"));
}

pub fn normalize(s: &str) -> Result<String> {
    let s = s.trim();
    let invalid = "Enter a server address such as 192.168.1.10:32400.";
    let mut url = Url::parse(&if s.contains("://") {
        s.to_string()
    } else {
        format!("http://{s}")
    })
    .map_err(|_| invalid)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.path() != "/"
        || url.fragment().is_some()
    {
        return Err(invalid);
    }
    if url.scheme() == "http" && url.port().is_none() && !s.trim_end_matches('/').ends_with(":80") {
        url.set_port(Some(32400)).map_err(|_| invalid)?
    }
    Ok(url.origin().ascii_serialization())
}
fn agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(Duration::from_secs(4))
                .timeout(Duration::from_secs(16))
                .build()
        })
        .clone()
}
fn request(url: &str, id: &str, token: &str, post: bool) -> ureq::Request {
    let mut req = agent()
        .request(if post { "POST" } else { "GET" }, url)
        .set("Accept", "application/json")
        .set("X-Plex-Product", "Minova Cinema")
        .set("X-Plex-Version", env!("CARGO_PKG_VERSION"))
        .set("X-Plex-Client-Identifier", id)
        .set("X-Plex-Platform", "Windows")
        .set("X-Plex-Device", "PC")
        .set("X-Plex-Device-Name", "Minova Cinema");
    if !token.is_empty() {
        req = req.set("X-Plex-Token", token)
    }
    req
}
fn json(url: &str, id: &str, token: &str, post: bool) -> Result<Value> {
    let rsp = request(url, id, token, post)
        .call()
        .map_err(request_error)?;
    decode_json(rsp)
}
fn request_error(e: ureq::Error) -> &'static str {
    match e {
        ureq::Error::Status(401 | 403, _) => {
            "Plex denied access. Check the token or sign in again."
        }
        _ => "Plex could not be reached. Check the server and try again.",
    }
}
fn decode_json(rsp: ureq::Response) -> Result<Value> {
    if rsp.status() != 200 && rsp.status() != 201 {
        return Err("Unexpected Plex response.");
    }
    serde_json::from_reader(rsp.into_reader().take(64 * 1024 * 1024))
        .map_err(|_| "Plex did not return valid library data.")
}
fn txt<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn number(v: &Value, k: &str) -> u64 {
    v[k].as_u64()
        .unwrap_or_else(|| txt(v, k).parse().unwrap_or(0))
}
fn first(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| txt(v, k))
        .find(|x| !x.is_empty())
        .unwrap_or_default()
        .into()
}
fn join(parts: &[&str]) -> String {
    parts
        .iter()
        .copied()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("   ·   ")
}
fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|c| c.is_ascii_graphic() && c != b',')
}

// Keep explicit HTTP port 80 when round-tripping an origin through the editor.
// normalize() treats an omitted HTTP port as Plex's default 32400.
pub fn editable_address(server: &Server) -> String {
    let Ok(url) = Url::parse(&server.base) else {
        return String::new();
    };
    if !matches!(url.scheme(), "http" | "https")
        || url.origin().ascii_serialization() != server.base
    {
        return String::new();
    }
    if url.scheme() == "http" && url.port().is_none() {
        format!("{}:80", server.base)
    } else {
        server.base.clone()
    }
}

pub fn can_reuse(host: &str, saved: &Server) -> bool {
    valid_token(&saved.token) && normalize(host).is_ok_and(|base| base == saved.base)
}

pub fn manual_server(host: &str, token: &str, saved: Option<&Server>) -> Result<Server> {
    let base = normalize(host)?;
    let token = token.trim_matches(' ');
    if token.is_empty() {
        // Never move a saved credential to a different host, port or protocol.
        return saved
            .filter(|s| can_reuse(host, s))
            .cloned()
            .ok_or("Enter a Plex token for this server.");
    }
    if !valid_token(token) {
        return Err("Check your Plex token and try again.");
    }
    Ok(Server {
        id: saved.map_or_else(identifier, |s| s.id.clone()),
        name: "Plex".into(),
        base,
        token: token.to_owned(),
    })
}

// The browser receives only the short-lived pairing code. Account and server
// credentials stay out of URLs, error strings and browser history.
fn link_url(code: &str) -> Option<String> {
    ((1..=8).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| format!("https://plex.tv/link/?pin={code}"))
}

pub fn open_link(code: &str) {
    if let Some(url) = link_url(code) {
        std::thread::spawn(move || {
            // The manual code and retry button remain available if launch fails.
            let _ = webbrowser::open(&url);
        });
    }
}

fn discovered_endpoint(connection: &Value) -> Option<String> {
    let uri = txt(connection, "uri");
    let url = Url::parse(uri).ok()?;
    let base = normalize(uri).ok()?;
    if url.scheme() == "https" {
        return Some(base);
    }
    // A public HTTP endpoint is not a LAN address even if marked local.
    if connection["local"] != true || connection["relay"] == true {
        return None;
    }
    let local = match url.host()? {
        url::Host::Ipv4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        url::Host::Ipv6(ip) => {
            ip.is_unique_local() || ip.is_loopback() || ip.is_unicast_link_local()
        }
        url::Host::Domain(host) => {
            host == "localhost" || host.ends_with(".local") || host.ends_with(".lan")
        }
    };
    local.then_some(base)
}

fn server_choices(resources: &Value, id: &str) -> Result<Vec<Choice>> {
    let mut choices = Vec::new();
    for r in arr(resources) {
        let token = txt(r, "accessToken");
        if !txt(r, "provides").split(',').any(|p| p.trim() == "server") || !valid_token(token) {
            // The account credential is for plex.tv, never a fallback credential
            // to send to a shared server when it lacks a scoped access token.
            continue;
        }
        let name = match txt(r, "name").trim() {
            "" => "Plex Media Server",
            name => name,
        };
        let mut connections: Vec<_> = arr(&r["connections"]).iter().collect();
        connections.sort_by_key(|v| {
            (
                v["relay"] == true,
                v["local"] != true,
                !txt(v, "uri").starts_with("https://"),
            )
        });
        let mut endpoints = Vec::<Server>::new();
        for con in connections {
            if let Some(base) = discovered_endpoint(con)
                && !endpoints.iter().any(|s| s.base == base)
            {
                endpoints.push(Server {
                    name: name.into(),
                    base,
                    token: token.into(),
                    id: id.into(),
                });
            }
        }
        if !endpoints.is_empty() {
            choices.push(Choice {
                name: name.into(),
                owned: r["owned"] == true,
                endpoints,
            });
        }
    }
    if choices.is_empty() {
        return Err("No accessible Plex servers found for this account.");
    }
    choices.sort_by_cached_key(|c| (!c.owned, c.name.to_lowercase()));
    Ok(choices)
}

pub fn authorize(
    id: String,
    cancel: Arc<AtomicBool>,
    code: impl FnOnce(String),
) -> Result<Vec<Choice>> {
    let pin = json("https://plex.tv/api/v2/pins?strong=false", &id, "", true)?;
    let key = number(&pin, "id");
    let c = txt(&pin, "code").trim().to_ascii_uppercase();
    if key == 0 || link_url(&c).is_none() {
        return Err("Plex could not create a sign-in code.");
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.");
    }
    code(c);
    let ttl = match number(&pin, "expiresIn") {
        0 => 300,
        secs => secs.min(300),
    };
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(1700));
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        if start.elapsed().as_secs() >= ttl {
            return Err("Your code expired. Sign in again.");
        }
        let status = json(
            &format!("https://plex.tv/api/v2/pins/{key}"),
            &id,
            "",
            false,
        )?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        let account = txt(&status, "authToken");
        if account.is_empty() {
            continue;
        }
        if !valid_token(account) {
            return Err("Plex could not complete sign-in. Try again.");
        }
        let resources = json(
            "https://plex.tv/api/v2/resources?includeHttps=1&includeRelay=1",
            &id,
            account,
            false,
        )?;
        return server_choices(&resources, &id);
    }
}

fn release_date(s: &str) -> Option<u64> {
    let (year, rest) = s.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    let year: u64 = year.parse().ok()?;
    let month: u64 = month.parse().ok()?;
    let day: u64 = day.parse().ok()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    (year > 0 && (1..=last).contains(&day)).then_some(year * 10000 + month * 100 + day)
}

fn metadata_key(v: &Value, k: &str) -> String {
    v[k].as_u64()
        .map_or_else(|| txt(v, k).into(), |id| id.to_string())
}

pub fn parse(v: &Value) -> Title {
    let date = release_date(txt(v, "originallyAvailableAt"));
    let release_year = match number(v, "year") {
        y @ 1..=9999 => y,
        _ => date.unwrap_or_default() / 10000,
    };
    let year = if release_year > 0 {
        release_year.to_string()
    } else {
        String::new()
    };
    let kind = txt(v, "type");
    let duration = number(v, "duration") as f64 / 1000.;
    let mins = (duration / 60.).round() as u64;
    let runtime = if kind == "show" {
        let n = number(v, "childCount");
        match n {
            0 => "Series".into(),
            1 => "1 season".into(),
            _ => format!("{n} seasons"),
        }
    } else if mins >= 60 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else if mins > 0 {
        format!("{mins} min")
    } else {
        String::new()
    };
    let mut genres = Vec::new();
    for genre in arr(&v["Genre"]) {
        let tag = txt(genre, "tag").trim();
        if !tag.is_empty() && !genres.contains(&tag) {
            genres.push(tag);
        }
    }
    let genre = genres.join(", ");
    let meta = join(&[&year, txt(v, "contentRating"), &runtime]);
    let episode = kind == "episode";
    let extra = if episode {
        format!(
            "{}   ·   S{} E{}",
            txt(v, "grandparentTitle"),
            number(v, "parentIndex"),
            number(v, "index")
        )
    } else {
        String::new()
    };
    let poster = if episode {
        first(v, &["grandparentThumb", "parentThumb"])
    } else {
        txt(v, "thumb").into()
    };
    let wide = if episode {
        first(v, &["thumb", "grandparentArt", "art"])
    } else {
        txt(v, "art").into()
    };
    // Use the dimensions of the actual selected edition, even if a different
    // edition is first in Plex metadata and has no playable file.
    let (part, original_width, original_height) = arr(&v["Media"])
        .iter()
        .find_map(|m| {
            arr(&m["Part"])
                .iter()
                .map(|p| txt(p, "key"))
                .find(|key| {
                    key.starts_with("/library/parts/") || key.starts_with("/services/iva/assets/")
                })
                .map(|key| (key.to_owned(), number(m, "width"), number(m, "height")))
        })
        .unwrap_or_default();
    let remaining = (matches!(kind, "show" | "season") && number(v, "leafCount") > 0)
        .then(|| number(v, "leafCount").saturating_sub(number(v, "viewedLeafCount")));
    let member_count = (kind == "collection")
        .then(|| {
            ["childCount", "leafCount"]
                .into_iter()
                .find_map(|key| v[key].as_u64().or_else(|| txt(v, key).parse().ok()))
        })
        .flatten();
    Title {
        cast: arr(&v["Role"])
            .iter()
            .map(|r| txt(r, "tag").trim())
            .filter(|s| !s.is_empty())
            .take(12)
            .map(str::to_owned)
            .collect(),
        hdr: crate::editions::hdr(v),
        versions: crate::editions::parse(v),
        key: metadata_key(v, "ratingKey"),
        guid: txt(v, "guid").into(),
        alternate_guids: arr(&v["Guid"])
            .iter()
            .map(|id| txt(id, "id").trim())
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect(),
        name: txt(v, "title").into(),
        kind: kind.into(),
        meta,
        summary: txt(v, "summary").into(),
        tagline: txt(v, "tagline").trim().into(),
        poster,
        wide,
        part,
        original_width,
        original_height,
        member_count,
        remaining,
        extra,
        show_key: if kind == "season" {
            metadata_key(v, "parentRatingKey")
        } else {
            metadata_key(v, "grandparentRatingKey")
        },
        season_key: match kind {
            "season" => metadata_key(v, "ratingKey"),
            "episode" => metadata_key(v, "parentRatingKey"),
            _ => String::new(),
        },
        season: number(
            v,
            if kind == "season" {
                "index"
            } else {
                "parentIndex"
            },
        ),
        episode: number(v, "index"),
        year: release_year,
        release_date: date.unwrap_or(release_year * 10000),
        rating: ["audienceRating", "rating"]
            .into_iter()
            .filter_map(|k| v[k].as_f64().or_else(|| txt(v, k).parse::<f64>().ok()))
            .find(|r| *r > 0. && *r <= 10.)
            .unwrap_or_default(),
        last_viewed: number(v, "lastViewedAt"),
        clear_logo: arr(&v["Image"])
            .iter()
            .filter(|img| txt(img, "type").eq_ignore_ascii_case("clearLogo"))
            .map(|img| txt(img, "url"))
            .find(|s| s.starts_with("/library/"))
            .unwrap_or_default()
            .into(),
        genre,
        duration,
        offset: number(v, "viewOffset") as f64 / 1000.,
        added: number(v, "addedAt"),
        watched: if matches!(kind, "show" | "season") && number(v, "leafCount") > 0 {
            number(v, "viewedLeafCount") >= number(v, "leafCount")
        } else {
            number(v, "viewCount") > 0
        },
    }
}
#[cfg(test)]
mod count_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn counts_reflect_plex_and_preserve_missing_values() {
        let series = parse(&json!({"type":"show","leafCount":"17","viewedLeafCount":11}));
        assert_eq!(series.remaining, Some(6));
        let done = parse(&json!({"type":"show","leafCount":7,"viewedLeafCount":8}));
        assert_eq!(done.remaining, Some(0));
        assert!(done.watched);
        assert!(parse(&json!({"type":"show"})).remaining.is_none());
        assert_eq!(
            parse(&json!({"type":"collection","childCount":"24"})).member_count,
            Some(24)
        );
        assert!(parse(&json!({"type":"collection"})).member_count.is_none());
    }
    #[test]
    fn dimensions_follow_the_chosen_edition() {
        let item = parse(
            &json!({"Media":[{"width":3840,"height":2160},{"width":1280,"height":540,"Part":[{"key":"/library/parts/9/file.mkv"}]}]}),
        );
        assert_eq!((item.original_width, item.original_height), (1280, 540));
    }
}
impl Server {
    pub fn url(&self, path: &str) -> Result<String> {
        if crate::offline::awaiting_verification(self) {
            return Err("Plex is reconnecting. Try again shortly.");
        }
        if !path.starts_with('/') || path.starts_with("//") || path.contains(['\\', '\r', '\n']) {
            return Err("Invalid Plex path.");
        }
        let url = Url::parse(&format!("{}{path}", self.base)).map_err(|_| "Invalid Plex path.")?;
        if url.origin().ascii_serialization() != self.base {
            return Err("Unexpected server.");
        }
        Ok(url.to_string())
    }
    pub(crate) fn get(&self, path: &str) -> Result<Value> {
        let recover = path.starts_with("/library/") || path.starts_with("/hubs/");
        let routed = recover.then(|| crate::offline::current(self)).flatten();
        let server = routed.as_ref().unwrap_or(self);
        let url = server.url(path)?;
        let fetch = |url: &str| {
            request(url, &self.id, &self.token, false)
                .call()
                .map_err(Box::new)
        };
        let rsp = match fetch(&url) {
            Ok(rsp) => rsp,
            Err(e) if recover => crate::offline::retry(server, e, true, |other| {
                fetch(&format!("{}{path}", other.base))
            })
            .map_err(|e| request_error(*e))?,
            Err(e) => return Err(request_error(*e)),
        };
        decode_json(rsp)
    }
    pub fn notify(&self, path: &str) -> Result<()> {
        let routed = crate::offline::current(self);
        let server = routed.as_ref().unwrap_or(self);
        let url = server.url(path)?;
        let send = |url: &str| {
            request(url, &self.id, &self.token, false)
                .timeout(Duration::from_secs(3))
                .call()
                .map_err(Box::new)
        };
        let rsp = send(&url)
            .or_else(|e| {
                crate::offline::retry(server, e, path.starts_with("/:/timeline?"), |other| {
                    send(&format!("{}{path}", other.base))
                })
            })
            .map_err(|_| "Plex couldn't save playback progress.")?;
        if !(200..300).contains(&rsp.status()) {
            return Err("Plex rejected the playback update.");
        }
        Ok(())
    }
    pub fn continuing(&self) -> Result<Vec<Title>> {
        let mut titles = self
            .list("/hubs/continueWatching")
            .or_else(|_| self.list("/library/onDeck"))?;
        if titles.is_empty() {
            titles = self.list("/library/onDeck").unwrap_or_default()
        }
        let mut seen = std::collections::HashSet::new();
        titles.retain(|t| {
            matches!(t.kind.as_str(), "movie" | "episode") && seen.insert(t.key.clone())
        });
        Ok(titles)
    }
    pub fn connect(endpoints: Vec<Server>) -> Result<(Server, Library)> {
        let mut error = "No available server.";
        for mut server in endpoints {
            match server.get("/library/sections") {
                Ok(v) => {
                    let container = &v["MediaContainer"];
                    if let Some(name) = container["friendlyName"].as_str() {
                        server.name = name.into()
                    }
                    let mut library = Library::default();
                    let mut failed = false;
                    for section in arr(&container["Directory"]) {
                        let dest = match txt(section, "type") {
                            "movie" => &mut library.movies,
                            "show" => &mut library.shows,
                            _ => continue,
                        };
                        let key = number(section, "key");
                        match server.list(&format!("/library/sections/{key}/all?includeGuids=1")) {
                            Ok(mut items) => {
                                dest.append(&mut items);
                            }
                            Err(_) => failed = true,
                        }
                    }
                    if failed {
                        // Do not replace a complete catalog with a partial one on a transient outage.
                        error = "Could not read all libraries on this server.";
                        continue;
                    }
                    library.ongoing = match server.continuing() {
                        Ok(titles) => titles,
                        Err(e) if crate::cache::available(&server) => {
                            error = e;
                            continue;
                        }
                        Err(_) => Vec::new(),
                    };
                    if library.ongoing.is_empty() {
                        library
                            .ongoing
                            .extend(library.movies.iter().filter(|t| t.offset > 0.).cloned())
                    }
                    for items in [&mut library.movies, &mut library.shows] {
                        items.sort_by_cached_key(|t| crate::library::sort_key(&t.name));
                    }
                    return Ok((server, library));
                }
                Err(e) => error = e,
            }
        }
        Err(error)
    }
    pub fn list(&self, path: &str) -> Result<Vec<Title>> {
        self.list_with(path, parse)
    }
    pub(crate) fn seasons(&self, show: &str) -> Result<Vec<Title>> {
        let valid = |key: &str| !key.is_empty() && key.bytes().all(|c| c.is_ascii_digit());
        if !valid(show) {
            return Err("Invalid Plex series.");
        }
        let mut items = self.list(&format!("/library/metadata/{show}/children"))?;
        let mut seen = std::collections::HashSet::new();
        items.retain_mut(|t| {
            // Some libraries also return a synthetic “All episodes” directory.
            if t.kind != "season"
                || !valid(&t.key)
                || t.key == show
                || (!t.show_key.is_empty() && t.show_key != show)
                || !seen.insert(t.key.clone())
            {
                return false;
            }
            t.show_key = show.to_owned();
            true
        });
        items.sort_by_key(|t| (t.season == 0, t.season));
        Ok(items)
    }
    // Let Plex use its search index. No per-show or per-episode requests.
    pub(crate) fn search_episodes(&self, query: &str) -> Result<Vec<Title>> {
        const LIMIT: usize = 32;
        let query = query.trim();
        if query.chars().count() < 2 || query.len() > 512 {
            return Ok(vec![]);
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("query", query)
            .finish();
        let response = self.get(&format!(
            "/hubs/search?{query}&limit={LIMIT}&includeExternalMedia=0"
        ))?;
        let data = &response["MediaContainer"];
        let mut keys = std::collections::HashSet::new();
        Ok(arr(&data["Hub"])
            .iter()
            .flat_map(|hub| arr(&hub["Metadata"]))
            .chain(arr(&data["Metadata"]))
            .filter(|item| txt(item, "type") == "episode")
            .map(parse)
            .filter(|item| {
                !item.key.is_empty()
                    && item.key.bytes().all(|c| c.is_ascii_digit())
                    && !item.name.is_empty()
                    && keys.insert(item.key.clone())
            })
            .take(LIMIT)
            .collect())
    }
    pub(crate) fn list_with(
        &self,
        path: &str,
        map: impl Fn(&Value) -> Title,
    ) -> Result<Vec<Title>> {
        let mut out = vec![];
        let separator = if path.contains('?') { '&' } else { '?' };
        loop {
            let page = self.get(&format!(
                "{path}{separator}X-Plex-Container-Start={}&X-Plex-Container-Size=250",
                out.len()
            ))?;
            let data = &page["MediaContainer"];
            let rows = arr(&data["Metadata"]);
            if rows.is_empty() {
                out.extend(
                    arr(&data["Hub"])
                        .iter()
                        .flat_map(|h| arr(&h["Metadata"]))
                        .map(&map),
                );
                break;
            }
            let before = out.len();
            out.extend(rows.iter().map(&map));
            if out.len() >= number(data, "totalSize") as usize
                || out.len() > 100000
                || before > 0 && out[0].key == out[before].key
            {
                break;
            }
        }
        out.retain(|t| !t.key.is_empty());
        Ok(out)
    }
    pub fn details(&self, key: &str) -> Result<Title> {
        let data = self.get(&format!("/library/metadata/{key}"))?;
        let item = parse(&data["MediaContainer"]["Metadata"][0]);
        if item.key.is_empty() {
            return Err("Title unavailable.");
        }
        Ok(item)
    }
    // Never follow a Plex redirect with account headers. libmpv starts
    // a separate, unauthenticated request for the hosted trailer.
    pub fn trailer(&self, path: &str) -> Result<String> {
        let error = "Plex could not open this trailer.";
        let url = self.url(path)?;
        let parsed = Url::parse(&url).map_err(|_| error)?;
        let (id, file) = parsed
            .path()
            .strip_prefix("/services/iva/assets/")
            .and_then(|p| p.split_once('/'))
            .ok_or(error)?;
        if id.parse::<u64>().is_err() || file.contains('/') || !file.ends_with(".mp4") {
            return Err(error);
        }
        let reply = request(&url, &self.id, &self.token, false)
            .set("Accept", "video/mp4")
            .set("Range", "bytes=0-63")
            .timeout(Duration::from_secs(8))
            .call()
            .map_err(|_| error)?;
        if !matches!(reply.status(), 301 | 302 | 303 | 307 | 308) {
            return Err(error);
        }
        let target = Url::parse(reply.header("Location").ok_or(error)?).map_err(|_| error)?;
        if target.origin().ascii_serialization() != "https://video.internetvideoarchive.net"
            || !target.username().is_empty()
            || target.password().is_some()
            || (!self.token.is_empty()
                && (target.as_str().contains(&self.token)
                    || target.query_pairs().any(|(k, v)| {
                        k.eq_ignore_ascii_case("x-plex-token") || v.contains(&self.token)
                    })))
        {
            return Err(error);
        }
        Ok(target.into())
    }
    pub fn preview(&self, path: &str) -> Option<image::RgbaImage> {
        let (part, position) = path
            .strip_prefix("/library/parts/")?
            .split_once("/indexes/sd/")?;
        part.parse::<u64>().ok()?;
        position.parse::<u64>().ok()?;
        let routed = crate::offline::current(self);
        let server = routed.as_ref().unwrap_or(self);
        let rsp = request(&server.url(path).ok()?, &self.id, &self.token, false)
            .set("Accept", "image/jpeg,image/png,image/webp")
            .timeout(Duration::from_millis(3500))
            .call()
            .ok()?;
        if rsp.status() != 200 {
            return None;
        }
        let mut bytes = Vec::new();
        const LIMIT: u64 = 512 * 1024;
        rsp.into_reader()
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > LIMIT as usize {
            return None;
        }
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        reader.limits(limits);
        Some(reader.decode().ok()?.into_rgba8())
    }
    pub fn art(&self, path: &str, width: u32) -> Option<image::RgbaImage> {
        let portrait = crate::people::is_plex_portrait(path);
        let local = path.starts_with("/library/") && !path.contains("://");
        if !(portrait || local) || path.contains("..") || path.contains(['#', '\\', '\r', '\n']) {
            return None;
        }
        let routed = crate::offline::current(self);
        let server = routed.as_ref().unwrap_or(self);
        let mut resized = Url::parse(&server.url("/photo/:/transcode").ok()?).ok()?;
        resized
            .query_pairs_mut()
            .append_pair("width", &width.to_string())
            .append_pair("height", &(width * 2).to_string())
            .append_pair("minSize", "0")
            .append_pair("url", path);
        for url in std::iter::once(resized.to_string()).chain(server.url(path).ok()) {
            let Ok(r) = agent()
                .get(&url)
                .set("X-Plex-Token", &self.token)
                .set("X-Plex-Client-Identifier", &self.id)
                .call()
            else {
                continue;
            };
            if r.status() != 200 {
                continue;
            }
            let mut data = vec![];
            r.into_reader()
                .take(16 * 1024 * 1024)
                .read_to_end(&mut data)
                .ok()?;
            if let Ok(img) = image::load_from_memory(&data) {
                return Some(
                    if img.width() > width {
                        img.thumbnail(width, width * 2)
                    } else {
                        img
                    }
                    .into_rgba8(),
                );
            }
        }
        None
    }
}
#[cfg(test)]
#[path = "plex_tests.rs"]
mod request_tests;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated() {
        let secret = b"local-test-data";
        let encoded = protect(secret, true).unwrap();
        assert_ne!(encoded, secret);
        assert_eq!(protect(&encoded, false).unwrap(), secret)
    }
    #[test]
    fn address() {
        assert_eq!(
            normalize("https://example.org:443").unwrap(),
            "https://example.org"
        );
        assert_eq!(normalize("localhost").unwrap(), "http://localhost:32400");
        assert!(normalize("http://user:pass@example.org").is_err());
    }
    #[test]
    fn metadata() {
        let item = parse(
            &serde_json::json!({"type":"episode","index":1,"parentIndex":2,"title":"Test","grandparentTitle":"Series","grandparentThumb":"/library/poster","thumb":"/library/episode","viewOffset":3000,"duration":6000}),
        );
        assert_eq!(item.progress(), 0.5);
        assert_eq!(item.wide, "/library/episode");
        assert_eq!(item.poster, "/library/poster");
    }
    #[test]
    fn only_server() {
        let s = Server {
            base: "https://example.org".into(),
            name: String::new(),
            id: String::new(),
            token: String::new(),
        };
        assert!(s.url("//other.org/library").is_err());
        assert!(s.url("https://other.org").is_err());
        assert!(s.url("/library/metadata/1").is_ok());
    }
}

#[cfg(test)]
mod sign_in_tests {
    use super::*;
    use serde_json::json;

    fn remembered(base: &str) -> Server {
        Server {
            name: "Cinema".into(),
            base: base.into(),
            token: "saved-credential".into(),
            id: "local-test-client".into(),
        }
    }

    #[test]
    fn browser_link_only_accepts_a_short_pairing_code() {
        assert_eq!(
            link_url("A3BZ").as_deref(),
            Some("https://plex.tv/link/?pin=A3BZ")
        );
        for bad in [
            "",
            "A B",
            "bad&url",
            "A#x",
            "A\n",
            "a-long-secret",
            "ABCDEFGHI",
        ] {
            assert!(link_url(bad).is_none());
        }
    }

    #[test]
    fn saved_credentials_reuse_only_the_same_origin() {
        let server = remembered("https://cinema.example");
        let saved = Some(&server);
        assert!(can_reuse("https://CINEMA.example:443/", &server));
        let same = manual_server("https://cinema.example", "", saved).unwrap();
        assert_eq!(same.id, server.id);
        assert_eq!(same.token, server.token);
        for other in [
            "http://cinema.example:443",
            "https://cinema.example:8443",
            "https://cinema.example.other",
            "https://cinema.example@other",
            "https://cinema.example/redirect",
            "https://cinema.example/?token=x",
        ] {
            assert!(!can_reuse(other, &server));
            assert!(manual_server(other, "", saved).is_err());
        }
        assert!(manual_server(&server.base, "", None).is_err());
        for token in ["bad\r\nHost:x", "bad,header", "has spaces", "x\0"] {
            assert!(manual_server(&server.base, token, saved).is_err());
        }
        let edited = manual_server("192.168.1.42", "replacement", saved).unwrap();
        assert_eq!(edited.base, "http://192.168.1.42:32400");
        assert_eq!(edited.token, "replacement");
    }

    #[test]
    fn an_explicit_http_port_80_round_trips_without_changing_server() {
        let server = remembered("http://[::1]");
        assert_eq!(editable_address(&server), "http://[::1]:80");
        assert!(can_reuse(&editable_address(&server), &server));
        assert!(!can_reuse("http://[::1]", &server));
        let invalid = remembered("http://user:pass@host");
        assert!(editable_address(&invalid).is_empty());
    }

    #[test]
    fn discovery_separates_ownership_and_keeps_each_servers_own_token() {
        let resources = json!([
            {
                "name":"A friend", "provides":"server", "owned":false,
                "accessToken":"shared-resource",
                "connections":[{"uri":"https://remote.example"}]
            },
            {
                "name":"Home", "provides":"player, server", "owned":true,
                "accessToken":"home-resource",
                "connections":[
                    {"uri":"https://relay.example", "relay":true},
                    {"uri":"https://external.example"},
                    {"uri":"http://192.168.0.5:32400", "local":true},
                    {"uri":"https://secure.example", "local":true},
                    {"uri":"https://secure.example:443/", "local":true}
                ]
            }
        ]);
        let choices = server_choices(&resources, "client").unwrap();
        assert_eq!(choices.len(), 2);
        let home = &choices[0];
        assert!(home.owned);
        assert!(!choices[1].owned);
        assert_eq!(choices[1].endpoints[0].token, "shared-resource");
        assert!(home.endpoints.iter().all(|s| s.token == "home-resource"));
        let bases: Vec<_> = home.endpoints.iter().map(|s| s.base.as_str()).collect();
        assert_eq!(
            bases,
            [
                "https://secure.example",
                "http://192.168.0.5:32400",
                "https://external.example",
                "https://relay.example"
            ]
        );
    }

    #[test]
    fn discovery_excludes_nonservers_missing_credentials_and_unsafe_addresses() {
        let mut resources = json!([
            {"provides":"player", "accessToken":"a", "connections":[{"uri":"https://player.example"}]},
            {"provides":"server", "connections":[{"uri":"https://unknown.example"}]},
            {"provides":"server", "accessToken":"b", "connections":[
                {"uri":"http://remote.example", "local":true},
                {"uri":"https://u:p@other.example"},
                {"uri":"https://remote.example/?token=bad"},
                {"uri":"ftp://example.org"},
                {"uri":"http://192.168.1.25", "relay":true, "local":true}
            ]}
        ]);
        assert!(server_choices(&resources, "client").is_err());
        resources[1]["accessToken"] = json!("scoped");
        let choices = server_choices(&resources, "client").unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].name, "Plex Media Server");
    }
}
