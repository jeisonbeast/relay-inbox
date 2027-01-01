//! MIME parsing helpers built on mail-parser.

use super::ics;
use super::model::{AttachmentInfo, Contact, Invite, MessageDetail, MessageSummary};
use super::sanitize::{self, Options};
use super::unsubscribe;
use crate::error::{Error, Result};
use base64::Engine;
use mail_parser::{AddressList, Message, MessageParser, MessagePart, TextList};
use std::collections::HashMap;

fn contacts(addr: Option<AddressList>) -> Vec<Contact> {
    let Some(addr) = addr else { return vec![] };
    addr.mailboxes()
        .filter_map(|a| {
            let email = a.address()?.to_string();
            Some(Contact { name: a.name().unwrap_or("").trim().to_string(), email })
        })
        .collect()
}

fn first_contact(addr: Option<AddressList>) -> Contact {
    contacts(addr).into_iter().next().unwrap_or(Contact { name: String::new(), email: String::new() })
}

fn id_list(v: Option<TextList>) -> Vec<String> {
    v.map(|l| l.iter().map(|s| s.to_string()).collect()).unwrap_or_default()
}

/// A header exactly as it was written, for the few we read by hand.
fn header_text(msg: &Message, name: &str) -> Option<String> {
    msg.headers().get(name).map(|h| String::from_utf8_lossy(h.raw_value()).trim().to_string())
}

fn is_html(part: &MessagePart) -> bool {
    part.is_content_type("text", "html")
}

fn squash(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for ch in s.chars() {
        // Senders pad previews with zero-width characters; drop them.
        if matches!(ch, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{034f}' | '\u{00ad}' | '\u{2007}') {
            continue;
        }
        if ch.is_whitespace() {
            space = !out.is_empty();
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(ch);
        }
    }
    out
}

/// The conversation a message belongs to: the first Message-ID in References (the message that
/// started it), else what it replies to, else itself.
fn thread_root(msg: &Message) -> Option<String> {
    let first = |v: Option<TextList>| id_list(v).into_iter().map(|id| id.trim().to_string()).find(|id| !id.is_empty());
    first(msg.references())
        .or_else(|| first(msg.in_reply_to()))
        .or_else(|| msg.message_id().map(|id| id.trim().to_string()).filter(|id| !id.is_empty()))
}

/// The text of the calendar part, if the message has one.
fn calendar_text(msg: &Message) -> Option<String> {
    msg.parts().find_map(|part| {
        let mime = part_mime(&part);
        let named_ics = part.attachment_name().map(|n| n.to_ascii_lowercase().ends_with(".ics")).unwrap_or(false);
        if mime == "text/calendar" || mime == "application/ics" || named_ics {
            Some(String::from_utf8_lossy(&part.decoded()).into_owned())
        } else {
            None
        }
    })
}

pub fn invite(raw: &[u8]) -> Option<(Invite, String)> {
    let msg = MessageParser::default().parse(raw)?;
    let text = calendar_text(&msg)?;
    ics::parse(&text).map(|i| (i, text))
}

static TAGS: std::sync::LazyLock<(regex::Regex, regex::Regex)> = std::sync::LazyLock::new(|| {
    (regex::Regex::new(r"(?is)<(style|script|head|title)\b.*?(</(style|script|head|title)>|$)").unwrap(), regex::Regex::new(r"(?s)<[^>]*>?").unwrap())
});

/// A line of text for the list. Mail that only has an HTML part is stripped by hand so that
/// words from neighbouring blocks do not run together.
fn preview(msg: &Message) -> String {
    let has_plain = msg.text_body().next().map(|p| !is_html(&p)).unwrap_or(false);
    let text = if has_plain {
        msg.body_text(0).map(|t| t.into_owned()).unwrap_or_default()
    } else {
        let html = msg.body_html(0).map(|h| h.into_owned()).unwrap_or_default();
        let visible = TAGS.0.replace_all(&html, " ");
        TAGS.1
            .replace_all(&visible, " ")
            .replace("&nbsp;", " ")
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&zwnj;", "")
    };
    squash(&text).chars().take(220).collect()
}

pub struct Flags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
}

/// Build a list row from the headers plus the first couple of KB of the body.
pub fn summary(folder: &str, uid: u32, header: &[u8], body_start: &[u8], flags: Flags, fallback_date: i64, size: u32) -> MessageSummary {
    let mut raw = Vec::with_capacity(header.len() + body_start.len());
    raw.extend_from_slice(header);
    raw.extend_from_slice(body_start);
    let parsed = MessageParser::default().parse(&raw);

    let mut s = MessageSummary {
        account: String::new(),
        uid,
        folder: folder.to_string(),
        message_id: String::new(),
        subject: String::new(),
        from: Contact { name: String::new(), email: String::new() },
        to: vec![],
        date: fallback_date,
        preview: String::new(),
        seen: flags.seen,
        flagged: flags.flagged,
        answered: flags.answered,
        has_attachments: false,
        size,
        // A message that cannot be threaded is a conversation of one.
        thread_id: format!("{folder}:{uid}"),
        labels: vec![],
    };
    let Some(msg) = parsed else { return s };

    s.message_id = msg.message_id().unwrap_or("").to_string();
    if let Some(root) = thread_root(&msg) {
        s.thread_id = root;
    }
    s.subject = squash(msg.subject().unwrap_or(""));
    s.from = first_contact(msg.from());
    s.to = contacts(msg.to());
    if let Some(d) = msg.date() {
        s.date = d.to_timestamp();
    }
    s.preview = preview(&msg);
    s.has_attachments = msg
        .content_type()
        .map(|ct| ct.ctype().eq_ignore_ascii_case("multipart") && ct.subtype().map(|st| st.eq_ignore_ascii_case("mixed")).unwrap_or(false))
        .unwrap_or(false);
    s
}

fn parse(raw: &[u8]) -> Result<Message<'_>> {
    MessageParser::default().parse(raw).ok_or_else(|| Error::msg("This message could not be read."))
}

fn part_mime(part: &MessagePart) -> String {
    part.content_type()
        .map(|ct| match ct.subtype() {
            Some(st) => format!("{}/{}", ct.ctype(), st).to_ascii_lowercase(),
            None => ct.ctype().to_ascii_lowercase(),
        })
        .unwrap_or_else(|| "application/octet-stream".into())
}

fn part_name(part: &MessagePart, index: usize) -> String {
    match part.attachment_name() {
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        _ if part.is_message() => format!("message-{}.eml", index + 1),
        // A part without a name still gets one that says what it is and opens in the right app.
        _ => match part_mime(part).as_str() {
            "text/calendar" | "application/ics" => "invitation.ics".to_string(),
            "application/pdf" => format!("attachment-{}.pdf", index + 1),
            "image/png" => format!("image-{}.png", index + 1),
            "image/jpeg" => format!("image-{}.jpg", index + 1),
            "image/gif" => format!("image-{}.gif", index + 1),
            "text/plain" => format!("attachment-{}.txt", index + 1),
            "text/html" => format!("attachment-{}.html", index + 1),
            "text/vcard" | "text/x-vcard" => format!("contact-{}.vcf", index + 1),
            _ => format!("attachment-{}", index + 1),
        },
    }
}

pub fn detail(raw: &[u8], folder: &str, uid: u32, opts: Options) -> Result<MessageDetail> {
    let msg = parse(raw)?;

    // Inline images referenced as cid: become data URLs so they render without a network trip.
    let mut cid_images = HashMap::new();
    for part in msg.attachments() {
        if let Some(cid) = part.content_id() {
            let mime = part_mime(&part);
            let bytes = part.decoded();
            if mime.starts_with("image/") && bytes.len() < 4 * 1024 * 1024 {
                let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                cid_images.insert(cid.trim_matches(['<', '>']).to_string(), format!("data:{mime};base64,{data}"));
            }
        }
    }

    let real_html = msg.html_body().next().map(|p| is_html(&p)).unwrap_or(false);

    let text = msg.body_text(0).map(|t| t.into_owned()).unwrap_or_default();
    let source_html = if real_html {
        msg.body_html(0).map(|h| h.into_owned()).unwrap_or_default()
    } else {
        sanitize::text_to_html(&text)
    };
    let (html, privacy) = sanitize::sanitize_html(&source_html, &cid_images, opts);

    let attachments = msg
        .attachments()
        .enumerate()
        .filter(|(_, part)| {
            // Hide inline images that the body already shows.
            match part.content_id() {
                Some(cid) => !(real_html && source_html.contains(cid.trim_matches(['<', '>']))),
                None => true,
            }
        })
        .map(|(index, part)| AttachmentInfo { index, name: part_name(&part, index), mime: part_mime(&part), size: part.decoded_len() })
        .collect();

    let mut references = id_list(msg.references());
    if references.is_empty() {
        references = id_list(msg.in_reply_to());
    }

    Ok(MessageDetail {
        account: String::new(),
        images_proxied: false,
        images_failed: 0,
        images_pending: 0,
        picture_sources: Vec::new(),
        invite: calendar_text(&msg).and_then(|t| ics::parse(&t)),
        uid,
        folder: folder.to_string(),
        message_id: msg.message_id().unwrap_or("").to_string(),
        references,
        subject: squash(msg.subject().unwrap_or("")),
        from: first_contact(msg.from()),
        to: contacts(msg.to()),
        cc: contacts(msg.cc()),
        bcc: contacts(msg.bcc()),
        reply_to: contacts(msg.reply_to()),
        date: msg.date().map(|d| d.to_timestamp()).unwrap_or(0),
        html,
        text,
        is_html: real_html,
        attachments,
        privacy,
        unsubscribe: unsubscribe::parse(
            header_text(&msg, "List-Unsubscribe").as_deref(),
            header_text(&msg, "List-Unsubscribe-Post").as_deref(),
        ),
        images_loaded: opts.load_images,
    })
}

pub struct AttachmentData {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

pub fn attachment(raw: &[u8], index: usize) -> Result<AttachmentData> {
    let msg = parse(raw)?;
    let part = msg.attachments().nth(index).ok_or_else(|| Error::msg("That attachment is no longer in the message."))?;
    Ok(AttachmentData { name: part_name(&part, index), mime: part_mime(&part), bytes: part.decoded().into_owned() })
}

pub fn raw_headers(raw: &[u8]) -> String {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").or_else(|| raw.windows(2).position(|w| w == b"\n\n")).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &[u8] = b"From: =?UTF-8?Q?Ana_Mar=C3=ADa?= <ana@example.com>\r\nTo: me@example.com\r\nSubject: Hello   there\r\nMessage-ID: <abc@example.com>\r\nDate: Tue, 1 Dec 2026 10:00:00 +0000\r\nList-Unsubscribe: <https://example.com/u/1>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nPlain body here\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Rich <b>body</b> <a href=\"https://example.com/x?utm_source=a\">link</a><img src=\"https://t.example.com/o.gif?u=1\" width=1 height=1></p>\r\n--b--\r\n";

    #[test]
    fn a_part_without_a_name_is_named_for_what_it_is() {
        let raw = b"Subject: Invite\r\nFrom: a@example.com\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n--b\r\nContent-Type: text/calendar; method=REQUEST\r\nContent-Disposition: attachment\r\n\r\nBEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment\r\n\r\n%PDF\r\n--b--\r\n";
        let d = detail(raw, "INBOX", 1, Options { load_images: false, clean_links: true }).unwrap();
        let names: Vec<&str> = d.attachments.iter().map(|a| a.name.as_str()).collect();
        assert!(names.contains(&"invitation.ics"), "{names:?}");
        assert!(names.iter().any(|n| n.ends_with(".pdf")), "{names:?}");
    }

    #[test]
    fn full_message() {
        let d = detail(SAMPLE, "INBOX", 7, Options { load_images: false, clean_links: true }).unwrap();
        assert_eq!(d.from.name, "Ana Mar\u{ed}a");
        assert_eq!(d.subject, "Hello there");
        assert!(d.is_html);
        assert!(d.html.contains("https://example.com/x\""));
        assert_eq!(d.privacy.trackers, vec!["t.example.com"]);
        assert_eq!(d.unsubscribe.one_click.as_deref(), Some("https://example.com/u/1"));
        assert_eq!(d.text.trim(), "Plain body here");
    }

    #[test]
    fn summary_from_partial_body() {
        let split = SAMPLE.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let s = summary("INBOX", 7, &SAMPLE[..split], &SAMPLE[split..split + 80], Flags { seen: false, flagged: true, answered: false }, 0, 10);
        assert_eq!(s.from.email, "ana@example.com");
        assert!(s.preview.starts_with("Plain body"));
        assert!(s.flagged && !s.seen);
        assert_eq!(s.date, 1796119200);
        assert_eq!(s.thread_id, "abc@example.com", "a message with no references starts its own thread");
    }

    #[test]
    fn replies_join_the_thread_of_the_first_message() {
        let raw = b"From: a@example.com\r\nSubject: Re: Plan\r\nMessage-ID: <three@x>\r\nIn-Reply-To: <two@x>\r\nReferences: <one@x> <two@x>\r\n\r\nok\r\n";
        let s = summary("INBOX", 1, raw, b"", Flags { seen: true, flagged: false, answered: false }, 0, 1);
        assert_eq!(s.thread_id, "one@x");
        let raw = b"From: a@example.com\r\nSubject: Re: Plan\r\nMessage-ID: <two@x>\r\nIn-Reply-To: <one@x>\r\n\r\nok\r\n";
        assert_eq!(summary("INBOX", 2, raw, b"", Flags { seen: true, flagged: false, answered: false }, 0, 1).thread_id, "one@x");
        let s = summary("INBOX", 3, b"garbage", b"", Flags { seen: true, flagged: false, answered: false }, 0, 1);
        assert_eq!(s.thread_id, "INBOX:3");
    }

    #[test]
    fn html_only_preview_keeps_words_apart() {
        let raw = b"From: n@example.com\r\nSubject: News\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><head><style>p{color:red}</style></head><body><h2>Fieldnotes Weekly</h2><p>Why hikers &amp; walkers print maps.</p><a href=\"x\">Read";
        let s = summary("INBOX", 1, raw, b"", Flags { seen: true, flagged: false, answered: false }, 0, 1);
        assert_eq!(s.preview, "Fieldnotes Weekly Why hikers & walkers print maps. Read");
    }

    #[test]
    fn finds_the_invitation() {
        let raw = b"From: dana@example.com\r\nTo: me@example.org\r\nSubject: Invitation\r\nMessage-ID: <inv@x>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nYou are invited\r\n--b\r\nContent-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\nBEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:u1\r\nDTSTART:20270104T150000Z\r\nSUMMARY:Sync\r\nORGANIZER:mailto:dana@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n--b--\r\n";
        let d = detail(raw, "INBOX", 1, Options { load_images: false, clean_links: true }).unwrap();
        let i = d.invite.expect("invite found");
        assert_eq!((i.summary.as_str(), i.method.as_str()), ("Sync", "REQUEST"));
        assert!(invite(raw).is_some());
    }
}
