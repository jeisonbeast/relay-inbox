//! Loading a message's remote pictures through a proxy.
//!
//! Normally the window fetches remote images itself, which shows the sender your IP address.
//! With a proxy set, the pictures are fetched here instead, through the proxy, and handed to
//! the window as data. The window is then never allowed to contact the sender at all.

use crate::error::{Error, Result};
use base64::Engine;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

const BLANK: &str = "data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==";
const MAX_IMAGES: usize = 60;
const MAX_IMAGE_BYTES: usize = 6 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 30 * 1024 * 1024;

static IMG_SRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)(<img\b[^>]*?\bsrc=")(https://[^"]+)(")"#).unwrap());
static CSS_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)url\(\s*(?:&quot;|')?(https://[^)'&\s]+)(?:&quot;|')?\s*\)"#).unwrap());

/// Turn what the user typed into a proxy address we are willing to use.
pub fn normalise_proxy(input: &str) -> Result<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(Error::msg("Enter a proxy address first."));
    }
    // A bare host:port is taken to be an HTTP proxy, the most common kind.
    let with_scheme = if raw.contains("://") { raw.to_string() } else { format!("http://{raw}") };
    let url = url::Url::parse(&with_scheme).map_err(|_| Error::msg("That proxy address is not valid. Use something like socks5://127.0.0.1:1080 or http://user:password@host:3128."))?;
    let scheme = match url.scheme() {
        "http" | "https" => url.scheme().to_string(),
        // socks5h resolves names at the proxy, so the sender's domain is not looked up from here.
        "socks5" | "socks5h" | "socks" => "socks5h".to_string(),
        other => return Err(Error::msg(format!("\"{other}\" proxies are not supported. Use http, https or socks5."))),
    };
    if url.host_str().is_none() {
        return Err(Error::msg("The proxy address needs a host name."));
    }
    Ok(format!("{scheme}{}", &with_scheme[with_scheme.find("://").unwrap_or(0)..]))
}

/// The web client for a proxy. One is kept per proxy and reused, so connections that are
/// already open to a sender's picture host serve the next picture, and the next message,
/// without a new handshake. Through a VPN each handshake costs several round trips.
pub fn client(proxy: &str) -> Result<reqwest::blocking::Client> {
    static KEPT: parking_lot::Mutex<Option<(String, reqwest::blocking::Client)>> = parking_lot::Mutex::new(None);
    let address = normalise_proxy(proxy)?;
    if let Some((kept, client)) = KEPT.lock().as_ref() {
        if *kept == address {
            return Ok(client.clone());
        }
    }
    let through = reqwest::Proxy::all(&address).map_err(|e| Error::msg(format!("That proxy address is not valid: {e}")))?;
    let client = reqwest::blocking::Client::builder()
        .proxy(through)
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(8))
        .pool_idle_timeout(Duration::from_secs(120))
        .pool_max_idle_per_host(12)
        .tcp_nodelay(true)
        .redirect(reqwest::redirect::Policy::limited(4))
        // Look like any browser, send nothing that identifies this machine.
        .user_agent("Mozilla/5.0")
        .referer(false)
        .build()?;
    *KEPT.lock() = Some((address, client.clone()));
    Ok(client)
}

/// Addresses that only mean something on this machine or network. A proxy would resolve them
/// against its own network, which is never what a sender's picture should reach.
pub fn is_private_target(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return true };
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Some(url::Host::Domain(d)) => {
            let d = d.to_ascii_lowercase();
            d == "localhost" || d.ends_with(".localhost") || d.ends_with(".local") || d.ends_with(".internal") || !d.contains('.')
        }
        None => true,
    }
}

fn fetch(client: &reqwest::blocking::Client, url: &str) -> Option<String> {
    if is_private_target(url) {
        return None;
    }
    let resp = client.get(url).header(reqwest::header::ACCEPT, "image/*").send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let mime = resp.headers().get(reqwest::header::CONTENT_TYPE)?.to_str().ok()?.split(';').next()?.trim().to_ascii_lowercase();
    // Only real pictures. SVG can carry scripts and links of its own, so it stays out.
    if !mime.starts_with("image/") || mime.contains("svg") {
        return None;
    }
    if resp.content_length().map(|n| n as usize > MAX_IMAGE_BYTES).unwrap_or(false) {
        return None;
    }
    let bytes = resp.bytes().ok()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)))
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&")
}

pub struct Inlined {
    pub html: String,
    #[cfg_attr(not(test), allow(dead_code))]
    pub loaded: u32,
    pub failed: u32,
    /// Pictures still on their way when the answer was put together. Ask again to get them.
    pub pending: u32,
}

/// Replace every remote picture in sanitised HTML with whatever `get` returns for its address.
/// A picture that cannot be fetched becomes a blank placeholder; it is never left pointing at
/// the sender.
pub fn inline_with(html: &str, get: impl Fn(&str) -> Option<String> + Sync) -> Inlined {
    let mut urls: Vec<String> = Vec::new();
    for caps in IMG_SRC.captures_iter(html).map(|c| c[2].to_string()).chain(CSS_URL.captures_iter(html).map(|c| c[1].to_string())) {
        let url = unescape(&caps);
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    let wanted: Vec<String> = urls.iter().take(MAX_IMAGES).cloned().collect();

    // Ten at a time: quick enough for a newsletter, gentle on the proxy.
    let fetched: HashMap<String, Option<String>> = std::thread::scope(|scope| {
        let get = &get;
        let handles: Vec<_> = wanted
            .chunks(wanted.len().div_ceil(10).max(1))
            .map(|chunk| scope.spawn(move || chunk.iter().map(|u| (u.clone(), get(u))).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });

    let mut total = 0usize;
    let (mut loaded, mut failed) = (0u32, 0u32);
    let mut resolved: HashMap<String, String> = HashMap::new();
    for url in &urls {
        let data = fetched.get(url).cloned().flatten().filter(|d| {
            total += d.len();
            total <= MAX_TOTAL_BYTES
        });
        match data {
            Some(d) => {
                loaded += 1;
                resolved.insert(url.clone(), d);
            }
            None => failed += 1,
        }
    }

    let pick = |raw: &str| resolved.get(&unescape(raw)).cloned();
    let step = IMG_SRC.replace_all(html, |c: &regex::Captures| format!("{}{}{}", &c[1], pick(&c[2]).unwrap_or_else(|| BLANK.to_string()), &c[3]));
    let out = CSS_URL.replace_all(&step, |c: &regex::Captures| match pick(&c[1]) {
        Some(data) => format!("url({data})"),
        None => "none".to_string(),
    });
    Inlined { html: out.into_owned(), loaded, failed, pending: 0 }
}

/// Pictures already fetched, so opening a message again, or trying again after some pictures
/// failed, only asks for what is still missing. The newest are held in memory; all of them are
/// also written to the local database, so a message opened yesterday shows its pictures
/// today without asking anyone.
static FETCHED: std::sync::LazyLock<parking_lot::Mutex<(HashMap<String, String>, usize)>> =
    std::sync::LazyLock::new(Default::default);
const KEEP_BYTES: usize = 48 * 1024 * 1024;
/// Room on disk for fetched pictures before the oldest are dropped.
const DISK_BYTES: i64 = 400 * 1024 * 1024;

type Get = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;
type Put = Box<dyn Fn(&str, &str) + Send + Sync>;
type Prune = Box<dyn Fn(i64) + Send + Sync>;

/// Where fetched pictures are kept between runs.
pub struct Disk {
    pub get: Get,
    pub put: Put,
    pub prune: Prune,
}

static DISK: std::sync::OnceLock<Disk> = std::sync::OnceLock::new();

/// Called once at start with the app's database.
pub fn keep_on_disk(disk: Disk) {
    (disk.prune)(DISK_BYTES);
    let _ = DISK.set(disk);
}

fn remembered(url: &str) -> Option<String> {
    if let Some(data) = FETCHED.lock().0.get(url).cloned() {
        return Some(data);
    }
    let data = (DISK.get()?.get)(url)?;
    hold(url, &data);
    Some(data)
}

fn hold(url: &str, data: &str) {
    let mut kept = FETCHED.lock();
    if kept.1 + data.len() > KEEP_BYTES {
        // Simple and good enough: start over when full.
        kept.0.clear();
        kept.1 = 0;
    }
    if kept.0.insert(url.to_string(), data.to_string()).is_none() {
        kept.1 += data.len();
    }
}

fn remember(url: &str, data: &str) {
    hold(url, data);
    if let Some(disk) = DISK.get() {
        (disk.put)(url, data);
        static STORED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        if STORED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 200 == 199 {
            (disk.prune)(DISK_BYTES);
        }
    }
}

/// A picture that failed over one route may well arrive over another: when the VPN or proxy
/// changes, earlier failures no longer count.
pub fn forget_failures() {
    BOARD.0.lock().failed.clear();
}

/// Forget every fetched picture held in memory (the database copy is cleared by its owner).
pub fn forget_all() {
    let mut kept = FETCHED.lock();
    kept.0.clear();
    kept.1 = 0;
}

/// Which pictures are being fetched right now, and which recently failed.
#[derive(Default)]
struct Board {
    flying: std::collections::HashSet<String>,
    failed: HashMap<String, std::time::Instant>,
    /// Fetches running at this moment, to keep the number in the air reasonable.
    busy: usize,
}

static BOARD: std::sync::LazyLock<(parking_lot::Mutex<Board>, parking_lot::Condvar)> = std::sync::LazyLock::new(Default::default);
const AT_ONCE: usize = 16;
/// After the first picture of a round arrives, how long to collect others before answering.
const GATHER: Duration = Duration::from_millis(180);
/// A picture that failed is not asked for again for this long, unless the person says so.
const FAILED_FOR: Duration = Duration::from_secs(300);

fn picture_urls(html: &str) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for caps in IMG_SRC.captures_iter(html).map(|c| c[2].to_string()).chain(CSS_URL.captures_iter(html).map(|c| c[1].to_string())) {
        let url = unescape(&caps);
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    urls.truncate(MAX_IMAGES);
    urls
}

/// Put in the pictures that are ready, and start fetching the rest without waiting for them
/// beyond `wait`. Fetches carry on after this returns, so asking again a moment later finds
/// more of them ready. That is what lets a message fill in picture by picture over a slow
/// link instead of showing nothing until the slowest one is done.
pub fn inline(html: &str, client: &reqwest::blocking::Client, wait: Duration, retry: bool) -> Inlined {
    let client = client.clone();
    inline_using(html, wait, retry, std::sync::Arc::new(move |url: &str| fetch(&client, url)))
}

type Fetcher = std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Start fetching one picture in the background unless it is already here, already on its way,
/// or failed a moment ago.
fn launch(url: &str, retry: bool, fetcher: &Fetcher) {
    if remembered(url).is_some() {
        return;
    }
    let (lock, _) = &*BOARD;
    {
        let mut board = lock.lock();
        if retry {
            board.failed.remove(url);
        }
        if board
            .failed
            .get(url)
            .is_some_and(|at| at.elapsed() < FAILED_FOR)
            || !board.flying.insert(url.to_string())
        {
            return;
        }
    }
    let (fetcher, url) = (fetcher.clone(), url.to_string());
    std::thread::spawn(move || {
        let (lock, signal) = &*BOARD;
        {
            let mut board = lock.lock();
            while board.busy >= AT_ONCE {
                signal.wait(&mut board);
            }
            board.busy += 1;
        }
        let data = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetcher(&url)))
            .ok()
            .flatten();
        if let Some(data) = &data {
            remember(&url, data);
        }
        let mut board = lock.lock();
        board.busy -= 1;
        board.flying.remove(&url);
        if data.is_none() {
            board.failed.insert(url, std::time::Instant::now());
        }
        signal.notify_all();
    });
}

// ---------- pictures handed to the window one by one ----------
//
// The quick way to show fetched pictures: the message keeps its small HTML, each picture's
// address is swapped for a private one that only this app answers, and the window asks for
// them like any web page asks for its images. Each picture appears the moment its bytes are
// here, nothing is repacked into the message, and the window caches them itself.

/// The addresses the window may use to ask this app for a picture, best first. Which one
/// works depends on the system; the window finds out by trying. The first is a small web
/// server on this computer only (the window fetches from it several pictures at a time, like
/// from any website); the others go through the window's own app-address mechanism.
pub fn picture_bases() -> Vec<String> {
    let mut bases = Vec::new();
    if let Some(port) = *LOCAL_PORT {
        bases.push(format!("http://127.0.0.1:{port}"));
    }
    bases.extend(["relaypic://localhost", "http://relaypic.localhost", "https://relaypic.localhost"].map(String::from));
    bases
}

/// The port of the pictures-only web server, started the first time it is asked for.
static LOCAL_PORT: LazyLock<Option<u16>> = LazyLock::new(|| {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = serve_local(stream);
            });
        }
    });
    Some(port)
});

/// One connection from the window: answer picture requests until it hangs up. Nothing but
/// `GET /<ticket>` is understood, and only tickets this app issued get an answer.
fn serve_local(stream: std::net::TcpStream) -> std::io::Result<()> {
    use std::io::{BufRead, Write};
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    stream.set_nodelay(true)?;
    let mut reader = std::io::BufReader::new(stream.try_clone()?);
    let mut out = stream;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.len() > 4096 {
            return Ok(());
        }
        let mut parts = line.split_whitespace();
        let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        // Headers are read and ignored.
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header)? == 0 || header.len() > 8192 {
                return Ok(());
            }
            if header == "\r\n" || header == "\n" {
                break;
            }
        }
        let id = path.trim_start_matches('/').split('?').next().unwrap_or("");
        let found = if method == "GET" { picture(id) } else { None };
        match found {
            Some((bytes, mime)) => {
                write!(out, "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: private, max-age=86400\r\nX-Content-Type-Options: nosniff\r\n\r\n", bytes.len())?;
                out.write_all(&bytes)?;
            }
            None => out.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nCache-Control: no-store\r\n\r\n")?,
        }
        out.flush()?;
    }
}

/// A picture the window may ask for: where it really lives and which proxy fetches it.
static TICKETS: LazyLock<parking_lot::Mutex<HashMap<String, (String, String)>>> =
    LazyLock::new(Default::default);
/// Keys nobody outside this run of the app knows, so a ticket cannot be guessed or forged by
/// the author of a message.
static KEYS: LazyLock<(std::hash::RandomState, std::hash::RandomState)> =
    LazyLock::new(Default::default);

fn ticket(url: &str, proxy: &str) -> String {
    use std::hash::BuildHasher;
    let id = format!(
        "{:016x}{:016x}",
        KEYS.0.hash_one((url, proxy)),
        KEYS.1.hash_one((proxy, url))
    );
    let mut tickets = TICKETS.lock();
    if tickets.len() > 20_000 {
        tickets.clear();
    }
    tickets.insert(id.clone(), (url.to_string(), proxy.to_string()));
    id
}

/// Swap every remote picture in a message for a private address under `base`. With `start`
/// the fetches begin now, all together; without it a picture is fetched when the window
/// first asks for it. Returns the new HTML and, for each private address, the real one.
pub fn by_ticket(
    html: &str,
    base: &str,
    proxy: &str,
    start: bool,
    retry: bool,
) -> (String, Vec<(String, String)>) {
    let urls = picture_urls(html);
    let mut private: HashMap<String, String> = HashMap::new();
    let mut sources = Vec::new();
    let fetcher = if start || retry {
        fetcher_for(proxy)
    } else {
        None
    };
    for url in &urls {
        let address = format!("{base}/{}", ticket(url, proxy));
        if retry {
            BOARD.0.lock().failed.remove(url);
        }
        if let (true, Some(fetcher)) = (start, &fetcher) {
            launch(url, retry, fetcher);
        }
        sources.push((address.clone(), url.clone()));
        private.insert(url.clone(), address);
    }
    let pick = |raw: &str| private.get(&unescape(raw)).cloned();
    let step = IMG_SRC.replace_all(html, |c: &regex::Captures| {
        format!(
            "{}{}{}",
            &c[1],
            pick(&c[2]).unwrap_or_else(|| BLANK.to_string()),
            &c[3]
        )
    });
    let out = CSS_URL.replace_all(&step, |c: &regex::Captures| match pick(&c[1]) {
        Some(address) => format!("url({address})"),
        None => "none".to_string(),
    });
    (out.into_owned(), sources)
}

fn fetcher_for(proxy: &str) -> Option<Fetcher> {
    let client = client(proxy).ok()?;
    Some(std::sync::Arc::new(move |url: &str| fetch(&client, url)))
}

/// What to send the window for one picture request: the bytes and their type, or nothing.
/// Waits for a picture that is still on its way.
pub fn picture(id: &str) -> Option<(Vec<u8>, String)> {
    // RELAYINBOX_NO_PICTURE_ADDRESSES=1 switches this whole path off: the window then finds
    // that it does not work and packs pictures into the message as before.
    if std::env::var_os("RELAYINBOX_NO_PICTURE_ADDRESSES").is_some() {
        return None;
    }
    if id == "probe" {
        use base64::Engine;
        let gif = base64::engine::general_purpose::STANDARD
            .decode(BLANK.split(',').nth(1)?)
            .ok()?;
        return Some((gif, "image/gif".into()));
    }
    let (url, proxy) = TICKETS.lock().get(id).cloned()?;
    if remembered(&url).is_none() {
        // Not asked for yet (the message was prepared ahead): fetch it now.
        if let Some(fetcher) = fetcher_for(&proxy) {
            launch(&url, false, &fetcher);
        }
        let (lock, signal) = &*BOARD;
        let deadline = std::time::Instant::now() + Duration::from_secs(25);
        let mut board = lock.lock();
        while board.flying.contains(&url) && std::time::Instant::now() < deadline {
            signal.wait_until(&mut board, deadline);
        }
    }
    let data = remembered(&url)?;
    let (head, body) = data.strip_prefix("data:")?.split_once(";base64,")?;
    if !head.starts_with("image/") {
        return None;
    }
    use base64::Engine;
    Some((
        base64::engine::general_purpose::STANDARD
            .decode(body)
            .ok()?,
        head.to_string(),
    ))
}

fn inline_using(html: &str, wait: Duration, retry: bool, fetcher: Fetcher) -> Inlined {
    let urls = picture_urls(html);
    let (lock, signal) = &*BOARD;
    for url in &urls {
        launch(url, retry, &fetcher);
    }

    // Come back as soon as there is something new to show: when the first picture of this
    // round lands, give its neighbours a moment to land too, then answer. Waiting out the
    // whole allowance each time made fast pictures appear in slow, even steps.
    let deadline = std::time::Instant::now() + wait;
    let pending = {
        let mut board = lock.lock();
        let mut at_start: Option<usize> = None;
        let mut until = deadline;
        loop {
            let left = urls.iter().filter(|u| board.flying.contains(*u)).count();
            let now = std::time::Instant::now();
            if left == 0 || now >= until {
                break left as u32;
            }
            match at_start {
                None => at_start = Some(left),
                Some(start) if left < start && until == deadline => until = deadline.min(now + GATHER),
                Some(_) => {}
            }
            signal.wait_until(&mut board, until);
        }
    };
    let mut done = inline_with(html, remembered);
    done.failed = done.failed.saturating_sub(pending);
    done.pending = pending;
    done
}

/// The address the outside world sees when going through the proxy, so the user can check that
/// it is not their own.
pub fn exit_ip(client: &reqwest::blocking::Client) -> Result<String> {
    let body = client
        .get("https://www.cloudflare.com/cdn-cgi/trace")
        .send()
        .map_err(|e| Error::msg(format!("Could not connect through the proxy: {}", root_cause(&e))))?
        .text()?;
    body.lines()
        .find_map(|l| l.strip_prefix("ip="))
        .map(|ip| ip.trim().to_string())
        .ok_or_else(|| Error::msg("The proxy answered, but not with what was expected. Check the address and port."))
}

fn root_cause(e: &dyn std::error::Error) -> String {
    let mut current = e;
    while let Some(next) = current.source() {
        current = next;
    }
    current.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_addresses() {
        assert_eq!(normalise_proxy(" 127.0.0.1:3128 ").unwrap(), "http://127.0.0.1:3128");
        assert_eq!(normalise_proxy("socks5://127.0.0.1:9050").unwrap(), "socks5h://127.0.0.1:9050");
        assert_eq!(normalise_proxy("socks5h://user:pw@proxy.example.com:1080").unwrap(), "socks5h://user:pw@proxy.example.com:1080");
        assert_eq!(normalise_proxy("https://proxy.example.com:8443").unwrap(), "https://proxy.example.com:8443");
        assert!(normalise_proxy("").is_err());
        assert!(normalise_proxy("ftp://example.com").is_err());
        assert!(client("socks5://127.0.0.1:9050").is_ok());
    }

    #[test]
    fn pictures_are_swapped_for_data_and_failures_go_blank() {
        let html = r#"<p><img src="https://cdn.example.com/a.png?x=1&amp;y=2" alt="A"><img src="https://cdn.example.com/missing.png"><img src="data:image/png;base64,AAAA"></p><div style="background:url(https://cdn.example.com/bg.jpg)">x</div><a href="https://cdn.example.com/a.png?x=1&amp;y=2">link</a>"#;
        let asked = std::sync::Mutex::new(Vec::new());
        let out = inline_with(html, |url| {
            asked.lock().unwrap().push(url.to_string());
            if url.contains("missing") { None } else { Some(format!("data:image/png;base64,FETCHED{}", url.len())) }
        });
        assert_eq!((out.loaded, out.failed), (2, 1));
        let mut asked = asked.into_inner().unwrap();
        asked.sort();
        assert_eq!(asked, vec!["https://cdn.example.com/a.png?x=1&y=2", "https://cdn.example.com/bg.jpg", "https://cdn.example.com/missing.png"]);
        assert!(out.html.contains(r#"<img src="data:image/png;base64,FETCHED"#));
        assert!(out.html.contains(BLANK), "a picture that failed must not keep pointing at the sender");
        assert!(out.html.contains("url(data:image/png;base64,FETCHED"));
        assert!(out.html.contains(r#"src="data:image/png;base64,AAAA""#), "pictures that are already data stay as they are");
        assert!(out.html.contains(r#"<a href="https://cdn.example.com/a.png?x=1&amp;y=2">"#), "links are not pictures and stay links");
        assert!(!out.html.contains(r#"src="https://"#) && !out.html.contains("url(https://"));
    }

    #[test]
    fn local_addresses_are_never_fetched() {
        for url in ["https://127.0.0.1/a.png", "https://localhost/a.png", "https://192.168.1.10/a.png", "https://10.0.0.5/x", "https://printer.local/logo.png", "https://intranet/logo.png", "https://[::1]/a.png"] {
            assert!(is_private_target(url), "{url}");
        }
        assert!(!is_private_target("https://cdn.example.com/a.png"));
    }

    /// A stand-in proxy that records what it was asked for. The picture's host does not exist, so
    /// the only way this can succeed is if the request really went to the proxy.
    #[test]
    fn requests_go_to_the_proxy_and_nowhere_else() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let seen_by_proxy = seen.clone();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap();
            *seen_by_proxy.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = b"GIF89a-bytes";
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: image/gif\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        });
        let through_proxy = client(&format!("127.0.0.1:{port}")).unwrap();
        let data = fetch(&through_proxy, "http://pictures.example.invalid/logo.gif?id=7").expect("fetched through the proxy");
        assert!(data.starts_with("data:image/gif;base64,"));
        let request = seen.lock().unwrap().clone();
        assert!(request.starts_with("GET http://pictures.example.invalid/logo.gif?id=7 "), "proxy saw: {request}");
        let lower = request.to_lowercase();
        assert!(!lower.contains("referer:") && !lower.contains("cookie:"));
        assert!(lower.contains("user-agent: mozilla/5.0"));
    }

    /// A tiny web server on a free port, to prove pictures really are fetched and encoded.
    #[test]
    fn pictures_get_private_addresses_only_this_app_answers() {
        let html = r#"<p>Hi</p><img src="https://cdn.example/a.png?x=1&amp;y=2"><div style="background:url(https://cdn.example/b.png)">x</div><img src="https://cdn.example/a.png?x=1&amp;y=2">"#;
        // Nothing is fetched when the message is only being prepared.
        let (out, sources) = by_ticket(html, "relaypic://localhost", "127.0.0.1:9", false, false);
        assert!(!out.contains("cdn.example"), "{out}");
        assert_eq!(sources.len(), 2, "each picture once");
        assert_eq!(out.matches(&sources[0].0).count(), 2, "the repeated picture shares one address");
        assert_eq!(sources[0].1, "https://cdn.example/a.png?x=1&y=2", "the real address is kept for forwarding");
        assert!(BOARD.0.lock().flying.iter().all(|u| !u.contains("cdn.example")));
        // The same picture gets the same address again, so the window's own cache works.
        assert_eq!(by_ticket(html, "relaypic://localhost", "127.0.0.1:9", false, false).0, out);

        // An address nobody issued gets nothing, whatever it looks like.
        assert!(picture("00000000000000000000000000000000").is_none());
        assert!(picture("../../etc/passwd").is_none());
        assert!(picture("https://cdn.example/a.png").is_none());
        assert!(picture("probe").is_some_and(|(bytes, mime)| mime == "image/gif" && bytes.starts_with(b"GIF")));
    }

    #[test]
    fn the_local_picture_server_answers_the_window() {
        use std::io::{Read, Write};
        let base = picture_bases().into_iter().find(|b| b.starts_with("http://127.0.0.1:")).expect("the local server is up");
        let mut stream = std::net::TcpStream::connect(base.trim_start_matches("http://")).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        // Two requests on one connection: a real one, then one for something it never issued.
        stream.write_all(b"GET /probe HTTP/1.1\r\nHost: x\r\n\r\nGET /nope HTTP/1.1\r\nHost: x\r\n\r\nPOST /probe HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 2048];
        while got.windows(3).filter(|w| w == b"404").count() < 2 {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "connection closed early: {}", String::from_utf8_lossy(&got));
            got.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&got);
        assert!(text.starts_with("HTTP/1.1 200 OK"), "{text}");
        assert!(text.contains("Content-Type: image/gif") && text.contains("GIF89a"));
        assert_eq!(text.matches("HTTP/1.1 404").count(), 2, "unknown pictures and anything but GET get nothing");
    }

    #[test]
    fn pictures_fill_in_as_they_arrive() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let html = r#"<img src="https://fast.progress.test/a.png"><img src="https://slow.progress.test/b.png"><img src="https://dead.progress.test/c.png">"#;
        let asked = std::sync::Arc::new(AtomicUsize::new(0));
        let fetcher: Fetcher = {
            let asked = asked.clone();
            std::sync::Arc::new(move |url: &str| {
                asked.fetch_add(1, Ordering::SeqCst);
                if url.contains("slow.") {
                    std::thread::sleep(Duration::from_millis(700));
                }
                (!url.contains("dead.")).then(|| format!("data:image/png;base64,{}", if url.contains("fast.") { "FAST" } else { "SLOW" }))
            })
        };

        // The first answer does not wait for the slow picture.
        let began = std::time::Instant::now();
        let first = inline_using(html, Duration::from_millis(250), false, fetcher.clone());
        assert!(began.elapsed() < Duration::from_millis(600), "answered in {:?}", began.elapsed());
        assert_eq!((first.loaded, first.pending, first.failed), (1, 1, 1));
        assert!(first.html.contains("base64,FAST") && !first.html.contains("base64,SLOW"));
        assert!(!first.html.contains("progress.test"), "nothing is left pointing at the sender");

        // Asking again finds it, without fetching anything a second time.
        let second = inline_using(html, Duration::from_secs(5), false, fetcher.clone());
        assert_eq!((second.loaded, second.pending, second.failed), (2, 0, 1));
        assert!(second.html.contains("base64,SLOW"));
        assert_eq!(asked.load(Ordering::SeqCst), 3, "each picture was asked for once, the dead one included");

        // "Try again" asks only for the one that failed.
        let third = inline_using(html, Duration::from_secs(5), true, fetcher);
        assert_eq!((third.loaded, third.failed), (2, 1));
        assert_eq!(asked.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn fetched_pictures_are_remembered_for_the_session() {
        assert_eq!(remembered("https://cdn.example.org/unique-test-picture.png"), None);
        remember("https://cdn.example.org/unique-test-picture.png", "data:image/png;base64,AAAA");
        assert_eq!(remembered("https://cdn.example.org/unique-test-picture.png").as_deref(), Some("data:image/png;base64,AAAA"));
        // Remembering the same picture twice does not count its size twice.
        let before = FETCHED.lock().1;
        remember("https://cdn.example.org/unique-test-picture.png", "data:image/png;base64,AAAA");
        assert_eq!(FETCHED.lock().1, before);
    }

    #[test]
    fn fetches_a_real_picture_and_refuses_other_things() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 1024];
                let n = stream.read(&mut buf).unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let (ctype, body): (&str, &[u8]) = if request.contains("/pic.png") { ("image/png", b"\x89PNG-bytes") } else { ("text/html", b"<html>") };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
            }
        });
        // Straight to the test server, without the private-address guard that `fetch` applies.
        let direct = reqwest::blocking::Client::builder().no_proxy().build().unwrap();
        let get = |path: &str| {
            let resp = direct.get(format!("http://127.0.0.1:{port}{path}")).send().unwrap();
            let mime = resp.headers().get(reqwest::header::CONTENT_TYPE).unwrap().to_str().unwrap().to_string();
            (mime, resp.bytes().unwrap().to_vec())
        };
        let (mime, bytes) = get("/pic.png");
        assert_eq!((mime.as_str(), bytes.as_slice()), ("image/png", &b"\x89PNG-bytes"[..]));
        assert_eq!(get("/page").0, "text/html");
        // And the guarded path refuses the same address because it is local.
        assert!(fetch(&direct, &format!("http://127.0.0.1:{port}/pic.png")).is_none());
    }
}
