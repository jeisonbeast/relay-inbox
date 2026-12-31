//! Building and sending outgoing mail over SMTP.

use super::imap_client::is_local;
use super::model::{Account, Outgoing};
use crate::error::{Error, Result};
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};
use regex::Regex;
use std::sync::LazyLock;

static DATA_IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)src\s*=\s*"data:(image/[a-z0-9.+-]+);base64,([A-Za-z0-9+/=\s]+)""#).unwrap());

/// Pictures pasted into the composer arrive as data: URLs. Mail clients want them as inline
/// attachments referenced by cid:, so pull them out of the HTML.
fn extract_inline_images(html: &str) -> (String, Vec<(String, String, Vec<u8>)>) {
    use base64::Engine;
    let mut images = Vec::new();
    let out = DATA_IMAGE.replace_all(html, |caps: &regex::Captures| {
        let compact: String = caps[2].chars().filter(|c| !c.is_whitespace()).collect();
        match base64::engine::general_purpose::STANDARD.decode(compact) {
            // Tiny images are the placeholders left where a remote image was blocked; leave them be.
            Ok(bytes) if bytes.len() > 256 => {
                let cid = format!("{}@relayinbox", uuid::Uuid::new_v4().simple());
                let replaced = format!("src=\"cid:{cid}\"");
                images.push((cid, caps[1].to_ascii_lowercase(), bytes));
                replaced
            }
            _ => caps[0].to_string(),
        }
    });
    (out.into_owned(), images)
}

pub struct FilePart {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

fn mailbox(raw: &str) -> Result<Mailbox> {
    raw.trim().parse::<Mailbox>().map_err(|_| Error::msg(format!("\"{}\" is not a valid email address.", raw.trim())))
}

fn angle(id: &str) -> String {
    let id = id.trim();
    if id.starts_with('<') { id.to_string() } else { format!("<{id}>") }
}

pub fn build(account: &Account, out: &Outgoing, files: Vec<FilePart>, draft: bool) -> Result<Message> {
    compose(account, out, files, draft, None)
}

/// The copy that is filed in Sent on servers that do not do it themselves. It carries the
/// same Message-ID as what was sent, so replies thread with it, and it keeps the Bcc line,
/// which the sent message must not have.
pub fn build_sent_copy(account: &Account, out: &Outgoing, files: Vec<FilePart>, sent: &Message) -> Result<Message> {
    let id = message_id_of(sent);
    compose(account, out, files, false, (!id.is_empty()).then(|| format!("<{id}>")))
}

fn compose(account: &Account, out: &Outgoing, files: Vec<FilePart>, draft: bool, copy_of: Option<String>) -> Result<Message> {
    let from_addr = if out.from.trim().is_empty() { account.addresses.first().cloned().unwrap_or_default() } else { out.from.clone() };
    let from_addr: lettre::Address = from_addr.trim().parse().map_err(|_| Error::msg("The From address is not valid."))?;
    let name = account.display_name.trim();
    let from = Mailbox::new(if name.is_empty() { None } else { Some(name.to_string()) }, from_addr.clone());

    let keep_bcc = draft || copy_of.is_some();
    let mut b = Message::builder().from(from).subject(out.subject.trim()).message_id(copy_of);
    for r in &out.to {
        b = b.to(mailbox(r)?);
    }
    for r in &out.cc {
        b = b.cc(mailbox(r)?);
    }
    for r in &out.bcc {
        b = b.bcc(mailbox(r)?);
    }
    if keep_bcc {
        // Keep Bcc in the stored copy so it is still there when it is opened again.
        b = b.keep_bcc();
    }
    if draft {
        // A draft may not have recipients yet. It is never handed to SMTP, so give it a
        // placeholder envelope to keep the builder happy.
        let envelope = lettre::address::Envelope::new(Some(from_addr.clone()), vec![from_addr.clone()]).map_err(|e| Error::Smtp(e.to_string()))?;
        b = b.envelope(envelope);
    }
    if let Some(id) = out.in_reply_to.as_deref().filter(|s| !s.trim().is_empty()) {
        b = b.in_reply_to(angle(id));
    }
    if !out.references.is_empty() {
        b = b.references(out.references.iter().map(|r| angle(r)).collect::<Vec<_>>().join(" "));
    }

    let (inner, images) = extract_inline_images(&out.html);
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"></head><body style=\"font-family:-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;font-size:14px;line-height:1.5\">{inner}</body></html>"
    );
    let body = if images.is_empty() {
        MultiPart::alternative().singlepart(SinglePart::plain(out.text.clone())).singlepart(SinglePart::html(html))
    } else {
        let mut related = MultiPart::related().singlepart(SinglePart::html(html));
        for (cid, mime, bytes) in images {
            let ct = ContentType::parse(&mime).unwrap_or(ContentType::parse("application/octet-stream").unwrap());
            related = related.singlepart(Attachment::new_inline(cid).body(bytes, ct));
        }
        MultiPart::alternative().singlepart(SinglePart::plain(out.text.clone())).multipart(related)
    };

    let message = if files.is_empty() {
        b.multipart(body)
    } else {
        let mut mixed = MultiPart::mixed().multipart(body);
        for f in files {
            let ct = ContentType::parse(&f.mime).unwrap_or(ContentType::parse("application/octet-stream").unwrap());
            mixed = mixed.singlepart(Attachment::new(f.name).body(f.bytes, ct));
        }
        b.multipart(mixed)
    };
    message.map_err(|e| match e {
        lettre::error::Error::MissingTo => Error::msg("Add at least one recipient."),
        other => Error::Smtp(other.to_string()),
    })
}

/// The reply an organizer's calendar understands: a short note plus a text/calendar part.
pub fn build_calendar_reply(account: &Account, from: &str, organizer: &str, subject: &str, note: &str, ics: String) -> Result<Message> {
    let from_addr: lettre::Address = from.trim().parse().map_err(|_| Error::msg("The From address is not valid."))?;
    let name = account.display_name.trim();
    let calendar = SinglePart::builder()
        .header(ContentType::parse("text/calendar; charset=utf-8; method=REPLY").map_err(|e| Error::Smtp(e.to_string()))?)
        .body(ics);
    Message::builder()
        .from(Mailbox::new(if name.is_empty() { None } else { Some(name.to_string()) }, from_addr))
        .to(mailbox(organizer)?)
        .subject(subject)
        .message_id(None)
        .multipart(MultiPart::alternative().singlepart(SinglePart::plain(note.to_string())).singlepart(calendar))
        .map_err(|e| Error::Smtp(e.to_string()))
}

/// Mark a message as written by a program, so other auto-responders do not answer it and
/// mail systems do not send their own out-of-office notes back.
pub fn mark_automatic(message: &mut Message) {
    use lettre::message::header::{HeaderName, HeaderValue};
    for (name, value) in [("Auto-Submitted", "auto-replied"), ("X-Auto-Response-Suppress", "All"), ("Precedence", "auto_reply")] {
        if let Ok(name) = HeaderName::new_from_ascii(name.to_string()) {
            message.headers_mut().insert_raw(HeaderValue::new(name, value.to_string()));
        }
    }
}

pub fn message_id_of(message: &Message) -> String {
    message.headers().get_raw("Message-ID").unwrap_or("").trim().trim_matches(['<', '>']).to_string()
}

fn transport(account: &Account, password: &str, timeout: u64) -> Result<SmtpTransport> {
    let host = account.smtp_host().to_string();
    let mut tls = TlsParameters::builder(host.clone());
    if is_local(&host) {
        // Same reasoning as on the IMAP side: Bridge's loopback certificate is self-signed.
        tls = tls.dangerous_accept_invalid_certs(true).dangerous_accept_invalid_hostnames(true);
    }
    let tls = tls.build().map_err(|e| Error::Smtp(e.to_string()))?;
    Ok(SmtpTransport::builder_dangerous(&host)
        .port(account.smtp_port)
        .tls(if account.smtp_security() == "ssl" { Tls::Wrapper(tls) } else { Tls::Required(tls) })
        .credentials(Credentials::new(account.username.clone(), password.to_string()))
        .timeout(Some(std::time::Duration::from_secs(timeout)))
        .build())
}

/// Sign in to the outgoing server without sending anything, so wrong settings show up when
/// the account is added instead of when the first message fails.
pub fn check(account: &Account, password: &str) -> Result<()> {
    let what = format!("Receiving mail works, but the outgoing server {}:{} ", account.smtp_host(), account.smtp_port);
    match transport(account, password, 20)?.test_connection() {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::msg(format!("{what}did not answer like a mail server."))),
        Err(e) => {
            let mut text = e.to_string();
            let mut source = std::error::Error::source(&e);
            while let Some(inner) = source {
                text.push_str(": ");
                text.push_str(&inner.to_string());
                source = inner.source();
            }
            let lower = text.to_lowercase();
            let why = if lower.contains("535") || lower.contains("authentication") || lower.contains("credentials") {
                "rejected the username or password.".to_string()
            } else if lower.contains("refused") || lower.contains("timed out") || lower.contains("unreachable") || lower.contains("lookup") || lower.contains("resolve") {
                "could not be reached. Check the server name and port.".to_string()
            } else {
                format!("could not be used. Check the port and security setting (465 goes with SSL/TLS, 587 with STARTTLS). Details: {text}")
            };
            Err(Error::msg(format!("{what}{why}")))
        }
    }
}

pub fn send(account: &Account, password: &str, message: &Message) -> Result<()> {
    let transport = transport(account, password, 120)?;
    transport.send(message).map_err(|e| {
        // lettre nests the reason inside its error, so look through the whole chain.
        let mut text = e.to_string();
        let mut source = std::error::Error::source(&e);
        while let Some(inner) = source {
            text.push_str(": ");
            text.push_str(&inner.to_string());
            source = inner.source();
        }
        let lower = text.to_lowercase();
        if lower.contains("refused") || lower.contains("unreachable") || lower.contains("timed out") || lower.contains("lookup") || lower.contains("resolve") {
            Error::BridgeOffline
        } else {
            Error::Smtp(text)
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> Account {
        Account {
            id: "a".into(), name: "Personal".into(), display_name: "Sam Doe".into(), username: "sam@example.com".into(),
            host: "127.0.0.1".into(), imap_port: 1143, smtp_port: 1025, security: "starttls".into(),
            addresses: vec!["sam@example.com".into()], signature: String::new(), signatures: Default::default(), provider: String::new(), smtp_host: String::new(), smtp_security: String::new(), avatar: String::new(),
        }
    }

    fn outgoing() -> Outgoing {
        Outgoing {
            from: "sam@example.com".into(), to: vec!["Ana Li <ana@example.org>".into()], cc: vec![], bcc: vec!["hidden@example.org".into()],
            subject: "Hello".into(), html: "<p>Hi</p>".into(), text: "Hi".into(),
            in_reply_to: Some("abc@example.org".into()), references: vec!["first@example.org".into(), "<abc@example.org>".into()],
            attachments: vec![],
        }
    }

    #[test]
    fn reply_headers_and_hidden_bcc() {
        let files = vec![FilePart { name: "notes.txt".into(), mime: "text/plain".into(), bytes: b"hello".to_vec() }];
        let raw = String::from_utf8(build(&account(), &outgoing(), files, false).unwrap().formatted()).unwrap();
        assert!(raw.lines().any(|l| l.starts_with("From:") && l.contains("Sam Doe") && l.contains("<sam@example.com>")));
        assert!(raw.contains("In-Reply-To: <abc@example.org>"));
        assert!(raw.contains("References: <first@example.org> <abc@example.org>"));
        assert!(raw.contains("notes.txt"));
        assert!(!raw.contains("hidden@example.org"), "Bcc must not appear in what recipients receive");
    }

    #[test]
    fn pasted_pictures_become_inline_parts() {
        use base64::Engine;
        let png = base64::engine::general_purpose::STANDARD.encode(vec![7u8; 600]);
        let blank = "data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==";
        let mut out = outgoing();
        out.html = format!("<p>Look</p><img src=\"data:image/png;base64,{png}\"><img src=\"{blank}\">");
        let msg = build(&account(), &out, vec![], false).unwrap();
        let raw = String::from_utf8(msg.formatted()).unwrap();
        assert!(raw.contains("multipart/related"));
        assert!(raw.contains("cid:") && raw.contains("@relayinbox"));
        assert!(raw.contains("Content-ID: <"));
        assert_eq!(raw.matches("Content-ID:").count(), 1, "the blocked-image placeholder stays as it is");
        assert!(!message_id_of(&msg).is_empty());
    }

    #[test]
    fn calendar_reply_has_a_calendar_part() {
        let msg = build_calendar_reply(&account(), "sam@example.com", "dana@example.com", "Accepted: Sync", "Sam accepted.", "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n".into()).unwrap();
        let raw = String::from_utf8(msg.formatted()).unwrap();
        assert!(raw.contains("text/calendar") && raw.contains("method=REPLY"));
        assert!(raw.contains("To: dana@example.com"));
    }

    #[test]
    fn drafts_keep_bcc_and_may_have_no_recipients() {
        let raw = String::from_utf8(build(&account(), &outgoing(), vec![], true).unwrap().formatted()).unwrap();
        assert!(raw.contains("hidden@example.org"));

        let mut empty = outgoing();
        empty.to.clear();
        empty.bcc.clear();
        assert!(build(&account(), &empty, vec![], true).is_ok());
        assert!(build(&account(), &empty, vec![], false).is_err());
    }
}
