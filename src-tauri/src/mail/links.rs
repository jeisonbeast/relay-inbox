//! Link cleaner: strips tracking parameters, unwraps known redirect wrappers and flags
//! click-tracking links whose destination is hidden.

use super::model::LinkReport;
use super::trackers::{self, AMBIGUOUS_PARAMS, TRACKING_PARAMS};
use crate::error::{Error, Result};
use url::Url;

fn is_tracking_param(name: &str, on_tracker_host: bool) -> bool {
    let n = name.to_ascii_lowercase();
    if AMBIGUOUS_PARAMS.contains(&n.as_str()) && !on_tracker_host {
        return false;
    }
    TRACKING_PARAMS.iter().any(|p| match p.strip_suffix('*') {
        Some(prefix) => n.starts_with(prefix),
        None => n == *p,
    })
}

/// Redirect wrappers that carry the real destination in a query parameter.
/// (host suffix, path prefix, parameter)
const WRAPPERS: &[(&str, &str, &str)] = &[
    ("google.com", "/url", "q"),
    ("google.com", "/url", "url"),
    ("youtube.com", "/redirect", "q"),
    ("facebook.com", "/l.php", "u"),
    ("l.instagram.com", "/", "u"),
    ("safelinks.protection.outlook.com", "/", "url"),
    ("linkedin.com", "/redir/redirect", "url"),
    ("linkedin.com", "/comm/redirect", "url"),
    ("href.li", "/", ""),
    ("t.umblr.com", "/redirect", "z"),
    ("vk.com", "/away.php", "to"),
    ("slack-redir.net", "/link", "url"),
    ("steamcommunity.com", "/linkfilter", "url"),
    ("deref-gmx.net", "/mail/client", "redirectUrl"),
    ("deref-web.de", "/mail/client", "redirectUrl"),
    ("urldefense.proofpoint.com", "/v1/url", "u"),
    ("urldefense.proofpoint.com", "/v2/url", "u"),
    ("nam.safelink.emails.azure.net", "/redirect", "destination"),
    ("click.linksynergy.com", "/deeplink", "murl"),
    ("awin1.com", "/cread.php", "ued"),
    ("anrdoezrs.net", "/links", "url"),
    ("shareasale.com", "/r.cfm", "urllink"),
    ("go.redirectingat.com", "/", "url"),
    ("go.skimresources.com", "/", "url"),
    ("medium.com", "/r/", "url"),
    ("substack.com", "/redirect", "url"),
];

fn host_matches(host: &str, suffix: &str) -> bool {
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

fn decode_proofpoint_v2(u: &str) -> String {
    // Proofpoint v2 swaps "-" for "%" and "_" for "/".
    let swapped = u.replace('-', "%").replace('_', "/");
    percent_decode(&swapped)
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| s.to_string())
}

fn unwrap_once(url: &Url) -> Option<Url> {
    let host = url.host_str()?.to_ascii_lowercase();
    let path = url.path();

    // Proofpoint v3 keeps the target in the path: /v3/__https://example.com__;...
    if host_matches(&host, "urldefense.com") && path.starts_with("/v3/__") {
        let rest = &url.as_str()[url.as_str().find("/v3/__")? + 6..];
        let end = rest.find("__;").unwrap_or(rest.len());
        return Url::parse(&rest[..end]).ok();
    }

    for (suffix, prefix, param) in WRAPPERS {
        if !host_matches(&host, suffix) || !path.starts_with(prefix) {
            continue;
        }
        if param.is_empty() {
            let q = url.query()?;
            return Url::parse(&percent_decode(q)).ok();
        }
        if let Some((_, value)) = url.query_pairs().find(|(k, _)| k == param) {
            let value = if host.contains("proofpoint") && path.starts_with("/v2") {
                decode_proofpoint_v2(&value)
            } else {
                value.into_owned()
            };
            if let Ok(target) = Url::parse(&value) {
                if matches!(target.scheme(), "http" | "https") {
                    return Some(target);
                }
            }
        }
    }
    None
}

fn strip_params(url: &mut Url, removed: &mut Vec<String>) {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let on_tracker = trackers::is_tracker_host(&host, url.path());
    let Some(_) = url.query() else { return };
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter_map(|(k, v)| {
            if is_tracking_param(&k, on_tracker) {
                removed.push(k.into_owned());
                None
            } else {
                Some((k.into_owned(), v.into_owned()))
            }
        })
        .collect();
    if removed.is_empty() {
        return; // leave the query byte-for-byte as it was
    }
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept);
    }
    // Some senders also hide utm tags in the fragment.
    if let Some(frag) = url.fragment() {
        if frag.starts_with("utm_") || frag.contains("&utm_") {
            url.set_fragment(None);
        }
    }
}

fn host_warning(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    if host.split('.').any(|l| l.starts_with("xn--")) {
        return Some("This address uses look-alike characters. Check the domain carefully.".into());
    }
    if url.scheme() == "http" {
        return Some("This link is not encrypted (http).".into());
    }
    if !url.username().is_empty() {
        return Some("This link has a username in front of the real domain, a common trick in phishing.".into());
    }
    None
}

/// Clean a link without touching the network.
pub fn inspect(raw: &str) -> LinkReport {
    let trimmed = raw.trim();
    let Ok(mut url) = Url::parse(trimmed) else {
        return LinkReport {
            original: raw.to_string(),
            cleaned: trimmed.to_string(),
            host: String::new(),
            removed_params: vec![],
            unwrapped_from: None,
            tracked: false,
            warning: None,
        };
    };
    if !matches!(url.scheme(), "http" | "https") {
        return LinkReport {
            original: raw.to_string(),
            cleaned: url.to_string(),
            host: url.host_str().unwrap_or("").to_string(),
            removed_params: vec![],
            unwrapped_from: None,
            tracked: false,
            warning: None,
        };
    }

    let mut unwrapped_from = None;
    // Wrappers are sometimes nested (Safe Links around a Google redirect, for instance).
    for _ in 0..4 {
        match unwrap_once(&url) {
            Some(inner) => {
                if unwrapped_from.is_none() {
                    unwrapped_from = url.host_str().map(|h| h.to_string());
                }
                url = inner;
            }
            None => break,
        }
    }

    let mut removed = Vec::new();
    strip_params(&mut url, &mut removed);

    let host = url.host_str().unwrap_or("").to_string();
    let pq = format!("{}{}", url.path(), url.query().map(|q| format!("?{q}")).unwrap_or_default());
    let tracked = trackers::looks_like_click_tracker(&host, &pq);

    LinkReport {
        original: raw.to_string(),
        cleaned: url.to_string(),
        host,
        removed_params: removed,
        unwrapped_from,
        tracked,
        warning: host_warning(&url),
    }
}

/// Follow a click-tracking link to find out where it really goes. This does contact the
/// tracker (there is no other way), but sends no cookies, no referrer and a generic user agent,
/// and stops before loading the destination page itself.
pub fn resolve(raw: &str, proxy: Option<&str>) -> Result<LinkReport> {
    let mut builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Mozilla/5.0");
    if let Some(proxy) = proxy.map(str::trim).filter(|p| !p.is_empty()) {
        let address = super::remote_images::normalise_proxy(proxy)?;
        builder = builder.proxy(reqwest::Proxy::all(address).map_err(|e| Error::msg(format!("That proxy address is not valid: {e}")))?);
    }
    let client = builder.build()?;

    let mut current = Url::parse(raw.trim()).map_err(|_| Error::msg("That link is not a valid address."))?;
    let first_host = current.host_str().unwrap_or("").to_string();

    for _ in 0..8 {
        let host = current.host_str().unwrap_or("").to_string();
        let pq = format!("{}?{}", current.path(), current.query().unwrap_or(""));
        // Once we are off the tracking service we have our answer.
        if host != first_host && !trackers::looks_like_click_tracker(&host, &pq) {
            break;
        }
        let resp = client.get(current.clone()).send()?;
        if !resp.status().is_redirection() {
            break;
        }
        let Some(loc) = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()) else {
            break;
        };
        current = current.join(loc).map_err(|_| Error::msg("The tracker returned an invalid redirect."))?;
        if !matches!(current.scheme(), "http" | "https") {
            return Err(Error::msg("The link redirects to something that is not a web page."));
        }
    }

    let mut report = inspect(current.as_str());
    report.original = raw.to_string();
    if report.host != first_host {
        report.unwrapped_from = Some(first_host);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_utm_and_click_ids() {
        let r = inspect("https://shop.example.com/item?id=42&utm_source=news&utm_medium=email&fbclid=abc");
        assert_eq!(r.cleaned, "https://shop.example.com/item?id=42");
        assert_eq!(r.removed_params.len(), 3);
        assert!(!r.tracked);
    }

    #[test]
    fn leaves_clean_links_untouched() {
        let u = "https://example.com/a%20b?q=caf%C3%A9&page=2#top";
        assert_eq!(inspect(u).cleaned, u);
    }

    #[test]
    fn drops_empty_query() {
        assert_eq!(inspect("https://example.com/?utm_campaign=x").cleaned, "https://example.com/");
    }

    #[test]
    fn unwraps_google_redirect() {
        let r = inspect("https://www.google.com/url?q=https%3A%2F%2Fexample.org%2Fpage%3Futm_source%3Dx&sa=D");
        assert_eq!(r.cleaned, "https://example.org/page");
        assert_eq!(r.unwrapped_from.as_deref(), Some("www.google.com"));
    }

    #[test]
    fn unwraps_safelinks() {
        let r = inspect("https://nam02.safelinks.protection.outlook.com/?url=https%3A%2F%2Fexample.com%2Fdoc&data=05%7C01");
        assert_eq!(r.cleaned, "https://example.com/doc");
    }

    #[test]
    fn unwraps_proofpoint_v3() {
        let r = inspect("https://urldefense.com/v3/__https://example.com/path__;!!abc$");
        assert_eq!(r.cleaned, "https://example.com/path");
    }

    #[test]
    fn flags_click_trackers() {
        let r = inspect("https://u1234.ct.sendgrid.net/ls/click?upn=u001.AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCdEfGh");
        assert!(r.tracked);
        assert!(inspect("https://example.us5.list-manage.com/track/click?u=abc&id=def&e=ghi").tracked);
        assert!(!inspect("https://github.com/tauri-apps/tauri/releases").tracked);
    }

    #[test]
    fn ambiguous_params_survive_on_normal_sites() {
        let u = "https://example.com/search?j=1&mid=77";
        assert_eq!(inspect(u).cleaned, u);
    }

    #[test]
    fn warns_on_punycode_and_userinfo() {
        assert!(inspect("https://xn--pple-43d.com/").warning.is_some());
        assert!(inspect("https://paypal.com@evil.example/").warning.is_some());
    }

    #[test]
    fn non_http_passes_through() {
        assert_eq!(inspect("mailto:hi@example.com").cleaned, "mailto:hi@example.com");
    }
}
