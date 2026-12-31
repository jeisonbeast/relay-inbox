//! Site icons, used as sender pictures and (when asked) as an account's picture.
//!
//! Fetching an icon tells that site that someone, somewhere, looked at it. That is why the
//! feature is off until switched on, goes through the proxy or VPN when there is one, skips
//! mailbox providers (their icon says nothing about the sender) and remembers every answer,
//! including "no icon", so a site is asked once a month at most.

use super::remote_images;
use crate::error::Result;
use regex::Regex;
use std::sync::LazyLock;
use std::time::Duration;

const MAX_BYTES: usize = 200_000;

/// Domains where mail comes from people, not from the company that owns the domain.
const MAILBOX_PROVIDERS: &[&str] = &[
    "gmail.com", "googlemail.com", "outlook.com", "hotmail.com", "live.com", "msn.com", "yahoo.com", "ymail.com", "icloud.com", "me.com", "mac.com",
    "proton.me", "protonmail.com", "pm.me", "fastmail.com", "fastmail.fm", "aol.com", "gmx.com", "gmx.net", "gmx.de", "web.de", "mail.com", "zoho.com",
    "yandex.com", "yandex.ru", "tutanota.com", "tuta.com", "tuta.io", "hey.com", "mailbox.org", "posteo.de", "duck.com", "simplelogin.com", "passmail.net",
    "comcast.net", "verizon.net", "att.net", "qq.com", "163.com",
];

pub fn is_mailbox_provider(domain: &str) -> bool {
    MAILBOX_PROVIDERS.contains(&domain)
}

/// A domain worth asking: a real public name, not an address or a local machine.
pub fn usable(domain: &str) -> bool {
    domain.len() <= 253
        && domain.contains('.')
        && !domain.ends_with(".local")
        && !domain.ends_with(".internal")
        && !domain.ends_with(".example")
        && domain.parse::<std::net::IpAddr>().is_err()
        && domain.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// The domain itself, then the organisation's main domain: news.shop.example.com is also
/// tried as example.com, and mail.shop.co.uk as shop.co.uk.
pub fn candidates(domain: &str) -> Vec<String> {
    let labels: Vec<&str> = domain.split('.').collect();
    let mut out = vec![domain.to_string()];
    let two_part_suffix = labels.len() >= 3 && labels[labels.len() - 1].len() == 2 && ["co", "com", "org", "net", "ac", "gov", "edu"].contains(&labels[labels.len() - 2]);
    let keep = if two_part_suffix { 3 } else { 2 };
    if labels.len() > keep {
        out.push(labels[labels.len() - keep..].join("."));
    }
    out
}

static LINK_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<link\b[^>]*>"#).unwrap());
static REL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\brel\s*=\s*["']?([^"'>]+)"#).unwrap());
static HREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap());

/// Icon addresses named in a page's head, best first (touch icons are larger and sharper).
pub fn icon_links(html: &str, base: &url::Url) -> Vec<String> {
    let mut found: Vec<(u8, String)> = Vec::new();
    for tag in LINK_TAG.find_iter(&html[..html.len().min(200_000)]) {
        let tag = tag.as_str();
        let Some(rel) = REL.captures(tag).map(|c| c[1].to_lowercase()) else { continue };
        if !rel.contains("icon") || rel.contains("mask-icon") {
            continue;
        }
        let Some(href) = HREF.captures(tag).and_then(|c| c.get(1).or(c.get(2)).or(c.get(3))).map(|m| m.as_str().trim().replace("&amp;", "&")) else { continue };
        let Ok(url) = base.join(&href) else { continue };
        if url.scheme() != "https" || url.path().to_lowercase().ends_with(".svg") {
            continue;
        }
        found.push((if rel.contains("apple-touch") { 0 } else { 1 }, url.to_string()));
    }
    found.sort_by_key(|f| f.0);
    found.into_iter().map(|f| f.1).collect()
}

/// What kind of picture these bytes are, judged by the bytes and not by what the server says.
fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [0, 0, 1, 0, ..] => Some("image/x-icon"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

fn get(client: &reqwest::blocking::Client, url: &str, limit: usize) -> Option<Vec<u8>> {
    if remote_images::is_private_target(url) {
        return None;
    }
    let response = client.get(url).send().ok()?;
    // A redirect may not lead somewhere less safe than where it started.
    if !response.status().is_success() || response.url().scheme() != "https" || remote_images::is_private_target(response.url().as_str()) {
        return None;
    }
    if response.content_length().is_some_and(|n| n as usize > limit) {
        return None;
    }
    let bytes = response.bytes().ok()?;
    (bytes.len() <= limit).then(|| bytes.to_vec())
}

fn as_data_url(bytes: &[u8]) -> Option<String> {
    use base64::Engine;
    let kind = picture_type(bytes)?;
    (bytes.len() >= 70).then(|| format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

pub fn client(proxy: Option<&str>) -> Result<reqwest::blocking::Client> {
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .connect_timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::limited(4))
        .user_agent("Mozilla/5.0");
    builder = match proxy.map(str::trim).filter(|p| !p.is_empty()) {
        Some(proxy) => builder.proxy(reqwest::Proxy::all(remote_images::normalise_proxy(proxy)?).map_err(|e| crate::error::Error::msg(format!("That proxy address is not valid: {e}")))?),
        None => builder.no_proxy(),
    };
    builder.build().map_err(|e| crate::error::Error::msg(e.to_string()))
}

/// The icon of one site as a data URL: the page's own choice first, then /favicon.ico.
pub fn fetch_from(client: &reqwest::blocking::Client, origin: &str) -> Option<String> {
    let base = url::Url::parse(origin).ok()?;
    if let Some(page) = get(client, base.as_str(), 400_000) {
        for link in icon_links(&String::from_utf8_lossy(&page), &base).into_iter().take(3) {
            if let Some(icon) = get(client, &link, MAX_BYTES).and_then(|b| as_data_url(&b)) {
                return Some(icon);
            }
        }
    }
    get(client, base.join("/favicon.ico").ok()?.as_str(), MAX_BYTES).and_then(|b| as_data_url(&b))
}

/// The icon for a mail domain, trying the organisation's main site as well.
pub fn fetch(client: &reqwest::blocking::Client, domain: &str) -> Option<String> {
    if !usable(domain) {
        return None;
    }
    candidates(domain).iter().find_map(|d| fetch_from(client, &format!("https://{d}/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_right_domains_to_ask() {
        assert_eq!(candidates("example.com"), vec!["example.com"]);
        assert_eq!(candidates("news.shop.example.com"), vec!["news.shop.example.com", "example.com"]);
        assert_eq!(candidates("mail.shop.co.uk"), vec!["mail.shop.co.uk", "shop.co.uk"]);
        assert_eq!(candidates("shop.co.uk"), vec!["shop.co.uk"]);
        assert!(usable("shop.example.org"));
        for bad in ["localhost", "10.0.0.1", "printer.local", "bad domain.com", "x.example"] {
            assert!(!usable(bad), "{bad}");
        }
        assert!(is_mailbox_provider("gmail.com") && !is_mailbox_provider("shop.com"));
    }

    #[test]
    fn finds_icons_named_in_a_page() {
        let base = url::Url::parse("https://shop.example.org/home").unwrap();
        let html = r#"<head><link rel="stylesheet" href="/a.css"><link rel="icon" href="/img/fav.png?v=2&amp;x=1">
            <link rel='apple-touch-icon' sizes="180x180" href=touch.png><link rel="mask-icon" href="/pin.svg"><link rel="icon" href="/logo.svg">
            <link rel="icon" href="http://insecure.example.org/i.png"></head>"#;
        assert_eq!(icon_links(html, &base), vec!["https://shop.example.org/touch.png", "https://shop.example.org/img/fav.png?v=2&x=1"]);
    }

    #[test]
    fn only_real_pictures_are_accepted() {
        let png = [&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a][..], &[0u8; 80][..]].concat();
        assert!(as_data_url(&png).unwrap().starts_with("data:image/png;base64,"));
        assert!(as_data_url(b"<html>not found</html> and some more text to get past the size check, padded out").is_none());
        assert!(as_data_url(b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg> padded to be long enough").is_none());
        assert!(as_data_url(&png[..20]).is_none(), "too small to be a picture");
    }
}
