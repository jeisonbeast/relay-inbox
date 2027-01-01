//! Turns whatever HTML a sender mailed us into something safe to display, and applies the
//! privacy rules on the way: tracking pixels are dropped, remote images are held back until
//! the reader asks for them, and links are cleaned.

use super::links;
use super::model::PrivacyReport;
use super::trackers;
use ammonia::{Builder, UrlRelative};
use parking_lot::Mutex;
use regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use url::Url;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub load_images: bool,
    pub clean_links: bool,
}

/// Transparent 1x1 gif used where a remote image was held back, so layouts keep their shape.
const BLANK: &str = "data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==";

static IMG_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());
static SRC_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap());
static DIM_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\b(width|height)\s*=\s*["']?\s*([0-9]+)"#).unwrap());
static STYLE_ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static TINY_STYLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(display\s*:\s*none|visibility\s*:\s*hidden|opacity\s*:\s*0(\.0+)?\s*(;|$)|(?:^|;|\s)(?:max-)?(?:width|height)\s*:\s*[01](px)?\s*(;|$|!))").unwrap()
});
static CSS_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)url\(\s*['"]?([^'")]*)['"]?\s*\)"#).unwrap());
static CSS_POSITION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)position\s*:\s*(fixed|absolute|sticky)").unwrap());
static SRCLESS_IMG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());
static BARE_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s<>"']+[^\s<>"'.,;:!?)\]]"#).unwrap());

fn html_unescape_attr(s: &str) -> String {
    s.replace("&amp;", "&").replace("&#38;", "&").replace("&quot;", "\"").replace("&#39;", "'")
}

/// First pass over the raw markup: collect the sources of images that are sized or styled to be
/// invisible. The sanitiser callback only sees one attribute at a time, so this has to happen first.
fn find_hidden_images(html: &str) -> HashSet<String> {
    let mut hidden = HashSet::new();
    for tag in IMG_TAG.find_iter(html) {
        let tag = tag.as_str();
        let Some(src) = SRC_ATTR.captures(tag).and_then(|c| c.get(1).or(c.get(2)).or(c.get(3))) else {
            continue;
        };
        let mut tiny = DIM_ATTR.captures_iter(tag).any(|c| c[2].parse::<u32>().map(|n| n <= 1).unwrap_or(false));
        if !tiny {
            if let Some(style) = STYLE_ATTR.captures(tag).and_then(|c| c.get(1).or(c.get(2))) {
                tiny = TINY_STYLE.is_match(style.as_str());
            }
        }
        if tiny {
            hidden.insert(html_unescape_attr(src.as_str().trim()));
        }
    }
    hidden
}

struct State {
    report: PrivacyReport,
    tracker_hosts: HashSet<String>,
}

fn image_verdict(src: &str, hidden: &HashSet<String>) -> (bool, String) {
    let Ok(url) = Url::parse(src) else { return (false, String::new()) };
    let host = url.host_str().unwrap_or("").to_string();
    let pq = format!("{}{}", url.path(), url.query().map(|q| format!("?{q}")).unwrap_or_default());
    let tracker = hidden.contains(src) || trackers::looks_like_pixel_url(&host, &pq);
    (tracker, host)
}

fn clean_style(value: &str, opts: Options, hidden: &HashSet<String>, state: &Mutex<State>) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if ["expression(", "javascript:", "behavior:", "-moz-binding", "@import"].iter().any(|bad| lower.contains(bad)) {
        return None;
    }
    let out = CSS_URL.replace_all(value, |caps: &regex::Captures| {
        let target = caps[1].trim();
        if target.starts_with("data:image/") {
            return caps[0].to_string();
        }
        let (tracker, host) = image_verdict(target, hidden);
        if tracker {
            state.lock().tracker_hosts.insert(host);
            return "none".to_string();
        }
        if opts.load_images && target.starts_with("https://") {
            caps[0].to_string()
        } else {
            state.lock().report.blocked_images += 1;
            "none".to_string()
        }
    });
    // Mail has no business pinning things over the reader UI.
    Some(CSS_POSITION.replace_all(&out, "position:static").into_owned())
}

pub fn sanitize_html(html: &str, cid_images: &HashMap<String, String>, opts: Options) -> (String, PrivacyReport) {
    let hidden = Arc::new(find_hidden_images(html));
    let state = Arc::new(Mutex::new(State { report: PrivacyReport::default(), tracker_hosts: HashSet::new() }));
    let cids = Arc::new(cid_images.clone());

    let mut b = Builder::default();
    b.add_tags(["font", "center", "u", "s", "strike", "big", "tt", "nobr", "wbr", "label"]);
    b.add_generic_attributes([
        "style", "align", "valign", "bgcolor", "width", "height", "border", "cellpadding", "cellspacing",
        "color", "dir", "lang", "title", "face", "size", "role", "nowrap",
    ]);
    // A page title belongs in a browser tab, not in the message. Without this its words are
    // kept when the tag is dropped, and the subject shows up again as the first line of the mail.
    b.add_clean_content_tags(["title"]);
    b.add_tag_attributes("a", ["name", "target"]);
    b.add_tag_attributes("img", ["border", "hspace", "vspace"]);
    b.url_schemes(HashSet::from(["http", "https", "mailto", "tel", "data", "cid"]));
    b.url_relative(UrlRelative::Deny);
    b.link_rel(Some("noopener noreferrer"));

    {
        let state = state.clone();
        let hidden = hidden.clone();
        b.attribute_filter(move |element, attribute, value| -> Option<Cow<'_, str>> {
            match (element, attribute) {
                ("img", "src") => {
                    let v = value.trim();
                    if let Some(id) = v.strip_prefix("cid:") {
                        return cids.get(id.trim_matches(['<', '>'])).map(|d| Cow::Owned(d.clone()));
                    }
                    if v.starts_with("data:image/") {
                        return Some(value.into());
                    }
                    if v.starts_with("data:") {
                        return None;
                    }
                    let (tracker, host) = image_verdict(v, &hidden);
                    if tracker {
                        state.lock().tracker_hosts.insert(host);
                        return None;
                    }
                    if opts.load_images && v.starts_with("https://") {
                        return Some(value.into());
                    }
                    state.lock().report.blocked_images += 1;
                    Some(BLANK.into())
                }
                ("a", "href") | ("area", "href") => {
                    let v = value.trim();
                    if v.starts_with("mailto:") || v.starts_with("tel:") {
                        return Some(value.into());
                    }
                    if !(v.starts_with("http://") || v.starts_with("https://")) {
                        return None;
                    }
                    let report = links::inspect(v);
                    let mut st = state.lock();
                    if report.tracked {
                        st.report.tracked_links += 1;
                    }
                    if !opts.clean_links {
                        return Some(value.into());
                    }
                    if report.cleaned != report.original {
                        st.report.cleaned_links += 1;
                        st.report.originals.entry(report.cleaned.clone()).or_insert_with(|| report.original.clone());
                    }
                    Some(Cow::Owned(report.cleaned))
                }
                ("a", "target") => Some("_blank".into()),
                (_, "style") => clean_style(value, opts, &hidden, &state).map(Cow::Owned),
                // Anything else that can carry a URL besides the two cases above goes.
                (_, "src") | (_, "background") | (_, "srcset") | (_, "cite") | (_, "longdesc") => None,
                (_, "href") => None,
                _ => Some(value.into()),
            }
        });
    }

    let cleaned = b.clean(html).to_string();
    // Images whose source we removed would only show as broken icons.
    let cleaned = SRCLESS_IMG
        .replace_all(&cleaned, |c: &regex::Captures| if SRC_ATTR.is_match(&c[0]) { c[0].to_string() } else { String::new() })
        .into_owned();

    let st = state.lock();
    let mut report = st.report.clone();
    let mut hosts: Vec<String> = st.tracker_hosts.iter().filter(|h| !h.is_empty()).cloned().collect();
    hosts.sort();
    report.trackers = hosts;
    (cleaned, report)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Plain-text mail gets wrapped so it can go through the same pipeline (links still get cleaned).
pub fn text_to_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut last = 0;
    for m in BARE_URL.find_iter(text) {
        out.push_str(&escape(&text[last..m.start()]));
        let url = escape(m.as_str());
        out.push_str(&format!("<a href=\"{url}\">{url}</a>"));
        last = m.end();
    }
    out.push_str(&escape(&text[last..]));
    format!("<div style=\"white-space:pre-wrap;word-break:break-word\">{out}</div>")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(html: &str, load: bool) -> (String, PrivacyReport) {
        sanitize_html(html, &HashMap::new(), Options { load_images: load, clean_links: true })
    }

    #[test]
    fn the_page_title_is_not_shown_in_the_message() {
        let (out, _) = run("<html><head><title>Your order has shipped</title><style>p{color:red}</style></head><body><p>Hello</p><TITLE>again</TITLE></body></html>", true);
        assert!(!out.contains("Your order has shipped") && !out.contains("again"), "{out}");
        assert!(out.contains("Hello"));
        // A title attribute (the hover text on a link) is something else and stays.
        let (out, _) = run(r#"<a href="https://example.com/" title="Open the page">link</a>"#, true);
        assert!(out.contains(r#"title="Open the page""#));
    }

    #[test]
    fn scripts_and_handlers_are_removed() {
        let (out, _) = run(r#"<p onclick="x()">hi</p><script>alert(1)</script><iframe src="https://e.com"></iframe>"#, true);
        assert!(!out.contains("script") && !out.contains("onclick") && !out.contains("iframe"));
        assert!(out.contains("hi"));
    }

    #[test]
    fn tracking_pixel_is_dropped_even_when_images_load() {
        let (out, r) = run(r#"<img src="https://t.example.com/a.png?id=9" width="1" height="1"><img src="https://cdn.example.com/hero.jpg" width="600">"#, true);
        assert!(!out.contains("t.example.com"));
        assert!(out.contains("hero.jpg"));
        assert_eq!(r.trackers, vec!["t.example.com"]);
    }

    #[test]
    fn known_tracker_path_is_caught_without_size_hint() {
        let (out, r) = run(r#"<img src="https://u99.ct.sendgrid.net/wf/open?upn=abc">"#, true);
        assert!(!out.contains("sendgrid"));
        assert_eq!(r.trackers.len(), 1);
    }

    #[test]
    fn remote_images_wait_for_permission() {
        let (out, r) = run(r#"<img src="https://cdn.example.com/hero.jpg" alt="Hero">"#, false);
        assert!(!out.contains("cdn.example.com"));
        assert!(out.contains("alt=\"Hero\""));
        assert_eq!(r.blocked_images, 1);
    }

    #[test]
    fn links_are_cleaned_in_place() {
        let (out, r) = run(r#"<a href="https://example.com/p?utm_source=x&amp;id=1">go</a>"#, false);
        assert!(out.contains("https://example.com/p?id=1"));
        assert_eq!(r.cleaned_links, 1);
        assert_eq!(r.originals.get("https://example.com/p?id=1").map(String::as_str), Some("https://example.com/p?utm_source=x&id=1"));
        assert!(out.contains("noopener"));
    }

    #[test]
    fn javascript_links_die() {
        let (out, _) = run(r#"<a href="javascript:alert(1)">x</a>"#, true);
        assert!(!out.contains("javascript"));
    }

    #[test]
    fn css_urls_and_fixed_position_are_neutralised() {
        let (out, r) = run(r#"<div style="background:url(https://cdn.example.com/bg.png);position:fixed">x</div>"#, false);
        assert!(!out.contains("cdn.example.com") && !out.contains("fixed"));
        assert_eq!(r.blocked_images, 1);
    }

    #[test]
    fn cid_images_are_inlined() {
        let mut cids = HashMap::new();
        cids.insert("logo@x".to_string(), "data:image/png;base64,AAAA".to_string());
        let (out, _) = sanitize_html(r#"<img src="cid:logo@x">"#, &cids, Options { load_images: false, clean_links: true });
        assert!(out.contains("data:image/png;base64,AAAA"));
    }

    #[test]
    fn plain_text_is_escaped_and_linkified() {
        let html = text_to_html("see <this> https://example.com/a?utm_source=z.");
        assert!(html.contains("&lt;this&gt;"));
        assert!(html.contains("<a href=\"https://example.com/a?utm_source=z\">"));
    }
}
