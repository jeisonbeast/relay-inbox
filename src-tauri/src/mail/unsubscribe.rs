//! List-Unsubscribe handling (RFC 2369 and one-click per RFC 8058).

use super::model::Unsubscribe;
use crate::error::{Error, Result};

pub fn parse(list_unsubscribe: Option<&str>, list_unsubscribe_post: Option<&str>) -> Unsubscribe {
    let mut out = Unsubscribe::default();
    let Some(header) = list_unsubscribe else { return out };
    let one_click = list_unsubscribe_post
        .map(|v| v.to_ascii_lowercase().contains("list-unsubscribe=one-click"))
        .unwrap_or(false);

    for part in header.split(',') {
        let target = part.trim().trim_start_matches('<').trim_end_matches('>').trim();
        // Headers get folded, so targets can contain stray whitespace.
        let target: String = target.chars().filter(|c| !c.is_whitespace()).collect();
        if target.to_ascii_lowercase().starts_with("mailto:") {
            out.mailto.get_or_insert(target);
        } else if target.starts_with("https://") {
            if one_click {
                out.one_click.get_or_insert(target.clone());
            }
            out.link.get_or_insert(target);
        } else if target.starts_with("http://") {
            out.link.get_or_insert(target);
        }
    }
    out
}

/// The RFC 8058 POST. No cookies, no referrer.
pub fn one_click(url: &str) -> Result<()> {
    if !url.starts_with("https://") {
        return Err(Error::msg("One-click unsubscribe needs a secure (https) address."));
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Mozilla/5.0")
        .build()?;
    let resp = client
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body("List-Unsubscribe=One-Click")
        .send()?;
    if resp.status().is_success() || resp.status().is_redirection() {
        Ok(())
    } else {
        Err(Error::msg(format!("The sender's server answered with {}.", resp.status())))
    }
}

/// Split a mailto: target into (address, subject, body).
pub fn parse_mailto(mailto: &str) -> Option<(String, String, String)> {
    let rest = mailto.get(7..)?;
    let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut subject = String::from("unsubscribe");
    let mut body = String::from("unsubscribe");
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        match k.to_ascii_lowercase().as_str() {
            "subject" => subject = v.into_owned(),
            "body" => body = v.into_owned(),
            _ => {}
        }
    }
    let addr = url::form_urlencoded::parse(format!("a={addr}").as_bytes()).next()?.1.into_owned();
    if addr.contains('@') { Some((addr, subject, body)) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_one_click_when_advertised() {
        let u = parse(Some("<mailto:leave@list.example.com?subject=bye>, <https://example.com/u/abc>"), Some("List-Unsubscribe=One-Click"));
        assert_eq!(u.one_click.as_deref(), Some("https://example.com/u/abc"));
        assert!(u.mailto.is_some());
    }

    #[test]
    fn no_post_header_means_plain_link() {
        let u = parse(Some("<https://example.com/u/abc>"), None);
        assert!(u.one_click.is_none());
        assert_eq!(u.link.as_deref(), Some("https://example.com/u/abc"));
    }

    #[test]
    fn mailto_parts() {
        let (a, s, _) = parse_mailto("mailto:leave@list.example.com?subject=Remove%20me").unwrap();
        assert_eq!(a, "leave@list.example.com");
        assert_eq!(s, "Remove me");
    }
}
