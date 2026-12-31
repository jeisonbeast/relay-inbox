//! Deciding whether a message should get an automatic reply.
//!
//! An auto-responder that answers the wrong mail is worse than none: it replies to newsletters,
//! starts loops with other auto-responders and tells bounce addresses you are away. The checks
//! here follow RFC 3834 and err on the side of staying quiet.

use mail_parser::{Message, MessageParser};

#[derive(Debug, PartialEq)]
pub struct Target {
    /// Where the reply goes: Reply-To when the sender set one, otherwise From.
    pub to: String,
    pub subject: String,
    pub message_id: String,
}

fn text(msg: &Message, name: &str) -> Option<String> {
    msg.headers().get(name).map(|h| String::from_utf8_lossy(h.raw_value()).trim().to_lowercase())
}

fn first_address(msg: &Message, name: &str) -> Option<String> {
    let raw = text(msg, name)?;
    // Take what is inside <...> when present, otherwise the bare address.
    let candidate = match (raw.rfind('<'), raw.rfind('>')) {
        (Some(a), Some(b)) if a < b => raw[a + 1..b].to_string(),
        _ => raw.split(',').next().unwrap_or("").trim().to_string(),
    };
    (candidate.contains('@') && !candidate.contains(char::is_whitespace)).then_some(candidate)
}

const ROBOT_NAMES: &[&str] = &[
    "noreply", "no-reply", "no_reply", "donotreply", "do-not-reply", "do_not_reply", "mailer-daemon", "postmaster", "bounce", "bounces",
    "notification", "notifications", "notify", "alerts", "newsletter", "news", "mailer", "automated", "auto",
];

/// `own` holds the account's addresses in lowercase. None means: do not answer this one.
pub fn target(header: &[u8], own: &[String]) -> Option<Target> {
    let msg = MessageParser::default().parse_headers(header)?;

    // Mail sent by a machine says so in one of these.
    if text(&msg, "Auto-Submitted").is_some_and(|v| v != "no") {
        return None;
    }
    if text(&msg, "Precedence").is_some_and(|v| ["bulk", "list", "junk", "auto_reply"].iter().any(|p| v.contains(p))) {
        return None;
    }
    for name in ["List-Id", "List-Unsubscribe", "List-Post", "X-Auto-Response-Suppress", "X-Autoreply", "X-Autorespond", "Feedback-ID", "X-Campaign"] {
        if msg.headers().get(name).is_some() {
            return None;
        }
    }
    // An empty return path is how bounces are marked.
    if text(&msg, "Return-Path").is_some_and(|v| v == "<>") {
        return None;
    }

    let from = first_address(&msg, "From")?;
    let to = first_address(&msg, "Reply-To").unwrap_or_else(|| from.clone());
    for address in [&from, &to] {
        if own.contains(address) {
            return None;
        }
        let local = address.split('@').next().unwrap_or("");
        if ROBOT_NAMES.iter().any(|r| local == *r || local.starts_with(&format!("{r}+")) || local.starts_with(&format!("{r}-")) || local.starts_with(&format!("{r}."))) {
            return None;
        }
    }

    // Only answer mail addressed to the person directly, not a list or a blind copy.
    let recipients = format!("{} {}", text(&msg, "To").unwrap_or_default(), text(&msg, "Cc").unwrap_or_default());
    if !own.iter().any(|a| recipients.contains(a.as_str())) {
        return None;
    }

    Some(Target {
        to,
        subject: msg.subject().unwrap_or("").trim().to_string(),
        message_id: msg.message_id().unwrap_or("").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> Vec<String> {
        vec!["me@example.com".into()]
    }

    fn head(extra: &str) -> Vec<u8> {
        format!("From: Dana <dana@client.example>\r\nTo: Me <me@example.com>\r\nSubject: Quote for March\r\nMessage-ID: <abc@client.example>\r\n{extra}\r\n").into_bytes()
    }

    #[test]
    fn a_person_writing_directly_gets_an_answer() {
        let t = target(&head(""), &own()).expect("should reply");
        assert_eq!(t.to, "dana@client.example");
        assert_eq!(t.subject, "Quote for March");
        assert_eq!(t.message_id, "abc@client.example");
    }

    #[test]
    fn reply_to_wins_over_from() {
        let t = target(&head("Reply-To: desk@client.example\r\n"), &own()).unwrap();
        assert_eq!(t.to, "desk@client.example");
    }

    #[test]
    fn machines_lists_and_bounces_are_left_alone() {
        for extra in [
            "Auto-Submitted: auto-replied\r\n",
            "Auto-Submitted: auto-generated\r\n",
            "Precedence: bulk\r\n",
            "List-Id: <news.example.com>\r\n",
            "List-Unsubscribe: <https://example.com/u>\r\n",
            "X-Auto-Response-Suppress: All\r\n",
            "Return-Path: <>\r\n",
            "Reply-To: no-reply@client.example\r\n",
        ] {
            assert_eq!(target(&head(extra), &own()), None, "{extra}");
        }
        // Auto-Submitted: no is a person.
        assert!(target(&head("Auto-Submitted: no\r\n"), &own()).is_some());
    }

    #[test]
    fn robot_senders_own_mail_and_blind_copies_are_left_alone() {
        let robot = b"From: Shop <noreply@shop.example>\r\nTo: me@example.com\r\nSubject: Receipt\r\n\r\n";
        assert_eq!(target(robot, &own()), None);
        let tagged = b"From: bounces+123@mail.example\r\nTo: me@example.com\r\nSubject: x\r\n\r\n";
        assert_eq!(target(tagged, &own()), None);
        let mine = b"From: me@example.com\r\nTo: me@example.com\r\nSubject: Note to self\r\n\r\n";
        assert_eq!(target(mine, &own()), None);
        let blind = b"From: dana@client.example\r\nTo: team@client.example\r\nSubject: FYI\r\n\r\n";
        assert_eq!(target(blind, &own()), None);
        // A name that merely starts like a robot word is still a person.
        let person = b"From: newsome@client.example\r\nTo: me@example.com\r\nSubject: Hi\r\n\r\n";
        assert!(target(person, &own()).is_some());
    }
}
