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

/// Pictures already fetched in this session, so opening a message again, or trying again
/// after some pictures failed, only asks for what is still missing. Kept in memory only.
static FETCHED: std::sync::LazyLock<parking_lot::Mutex<(HashMap<String, String>, usize)>> = std::sync::LazyLock::new(Default::default);
const KEEP_BYTES: usize = 48 * 1024 * 1024;

fn remembered(url: &str) -> Option<String> {
    FETCHED.lock().0.get(url).cloned()
}

fn remember(url: &str, data: &str) {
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

fn inline_using(html: &str, wait: Duration, retry: bool, fetcher: Fetcher) -> Inlined {
    let urls = picture_urls(html);
    let (lock, signal) = &*BOARD;
    for url in &urls {
        if remembered(url).is_some() {
            continue;
        }
        {
            let mut board = lock.lock();
            if retry {
                board.failed.remove(url);
            }
            if board.failed.get(url).is_some_and(|at| at.elapsed() < FAILED_FOR) || !board.flying.insert(url.clone()) {
                continue;
            }
        }
        let (fetcher, url) = (fetcher.clone(), url.clone());
        std::thread::spawn(move || {
            let (lock, signal) = &*BOARD;
            {
                let mut board = lock.lock();
                while board.busy >= AT_ONCE {
                    signal.wait(&mut board);
                }
                board.busy += 1;
            }
            let data = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetcher(&url))).ok().flatten();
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
