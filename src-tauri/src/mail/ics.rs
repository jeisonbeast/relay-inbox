//! Calendar invitations (iCalendar / iTIP). Only what a mail client needs: read the invite well
//! enough to show it, and build the reply the organizer's calendar expects.

use super::model::Invite;

/// Undo RFC 5545 line folding: a line starting with a space or tab continues the previous one.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !line.is_empty() {
            lines.push(line.to_string());
        }
    }
    lines
}

struct Property<'a> {
    name: String,
    params: Vec<(String, String)>,
    value: &'a str,
}

fn property(line: &str) -> Option<Property<'_>> {
    // The value starts at the first colon that is not inside a quoted parameter.
    let mut quoted = false;
    let split = line.char_indices().find_map(|(i, c)| match c {
        '"' => {
            quoted = !quoted;
            None
        }
        ':' if !quoted => Some(i),
        _ => None,
    })?;
    let (head, value) = (&line[..split], &line[split + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_string()))
        .collect();
    Some(Property { name, params, value })
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn mailto(value: &str) -> String {
    let v = value.trim();
    let v = match v.get(..7) {
        Some(head) if head.eq_ignore_ascii_case("mailto:") => &v[7..],
        _ => v,
    };
    v.to_ascii_lowercase()
}

pub fn parse(text: &str) -> Option<Invite> {
    let lines = unfold(text);
    let mut invite = Invite {
        method: String::new(), uid: String::new(), sequence: 0, summary: String::new(), location: String::new(),
        description: String::new(), start: String::new(), end: String::new(), timezone: String::new(),
        organizer_name: String::new(), organizer_email: String::new(), attendees: 0,
    };
    let mut depth_event = 0;
    let mut seen_event = false;
    // Alarms and the like are nested inside the event; skip their properties.
    let mut nested = 0;

    for line in &lines {
        let Some(p) = property(line) else { continue };
        match (p.name.as_str(), p.value.trim().to_ascii_uppercase().as_str()) {
            ("BEGIN", "VEVENT") if !seen_event => {
                depth_event = 1;
                seen_event = true;
                continue;
            }
            ("END", "VEVENT") if depth_event == 1 && nested == 0 => {
                depth_event = 0;
                continue;
            }
            ("BEGIN", _) if depth_event == 1 => {
                nested += 1;
                continue;
            }
            ("END", _) if depth_event == 1 && nested > 0 => {
                nested -= 1;
                continue;
            }
            _ => {}
        }
        if depth_event == 0 {
            if p.name == "METHOD" {
                invite.method = p.value.trim().to_ascii_uppercase();
            }
            continue;
        }
        if nested > 0 {
            continue;
        }
        match p.name.as_str() {
            "UID" => invite.uid = p.value.trim().to_string(),
            "SEQUENCE" => invite.sequence = p.value.trim().parse().unwrap_or(0),
            "SUMMARY" => invite.summary = unescape(p.value),
            "LOCATION" => invite.location = unescape(p.value),
            "DESCRIPTION" => invite.description = unescape(p.value),
            "DTSTART" => {
                invite.start = p.value.trim().to_string();
                invite.timezone = p.params.iter().find(|(k, _)| k == "TZID").map(|(_, v)| v.clone()).unwrap_or_default();
            }
            "DTEND" => invite.end = p.value.trim().to_string(),
            "ORGANIZER" => {
                invite.organizer_email = mailto(p.value);
                invite.organizer_name = p.params.iter().find(|(k, _)| k == "CN").map(|(_, v)| v.clone()).unwrap_or_default();
            }
            "ATTENDEE" => invite.attendees += 1,
            _ => {}
        }
    }

    if !seen_event || invite.uid.is_empty() || invite.start.is_empty() {
        return None;
    }
    if invite.method.is_empty() {
        invite.method = "PUBLISH".into();
    }
    Some(invite)
}

fn fold(line: &str, out: &mut String) {
    // 75 octets per line at most; counting 60 characters keeps multi-byte text within that.
    let chars: Vec<char> = line.chars().collect();
    for (i, chunk) in chars.chunks(60).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend(chunk.iter());
        out.push_str("\r\n");
    }
}

/// Build the iTIP REPLY for an invitation. `partstat` is ACCEPTED, TENTATIVE or DECLINED.
pub fn reply(original: &str, attendee_email: &str, attendee_name: &str, partstat: &str, stamp: &str) -> Option<String> {
    parse(original)?;
    let lines = unfold(original);
    let mut out = String::new();
    for l in ["BEGIN:VCALENDAR", "PRODID:-//Beast Inc//Relay Inbox//EN", "VERSION:2.0", "CALSCALE:GREGORIAN", "METHOD:REPLY"] {
        fold(l, &mut out);
    }

    // Time zone definitions are copied as they are, so local start times keep their meaning.
    let mut in_tz = false;
    for line in &lines {
        let upper = line.to_ascii_uppercase();
        if upper == "BEGIN:VTIMEZONE" {
            in_tz = true;
        }
        if in_tz {
            fold(line, &mut out);
        }
        if upper == "END:VTIMEZONE" {
            in_tz = false;
        }
    }

    fold("BEGIN:VEVENT", &mut out);
    let mut in_event = false;
    let mut nested = 0;
    for line in &lines {
        let upper = line.to_ascii_uppercase();
        if upper == "BEGIN:VEVENT" {
            if in_event {
                break;
            }
            in_event = true;
            continue;
        }
        if !in_event {
            continue;
        }
        if upper == "END:VEVENT" && nested == 0 {
            break;
        }
        if upper.starts_with("BEGIN:") {
            nested += 1;
            continue;
        }
        if upper.starts_with("END:") {
            nested -= 1;
            continue;
        }
        if nested > 0 {
            continue;
        }
        let name = property(line).map(|p| p.name).unwrap_or_default();
        if matches!(name.as_str(), "UID" | "SEQUENCE" | "DTSTART" | "DTEND" | "DURATION" | "RECURRENCE-ID" | "ORGANIZER" | "SUMMARY") {
            fold(line, &mut out);
        }
    }
    let name = attendee_name.replace(['"', ';', ':', ','], " ");
    let attendee = if name.trim().is_empty() {
        format!("ATTENDEE;PARTSTAT={partstat}:mailto:{attendee_email}")
    } else {
        format!("ATTENDEE;PARTSTAT={partstat};CN=\"{}\":mailto:{attendee_email}", name.trim())
    };
    fold(&attendee, &mut out);
    fold(&format!("DTSTAMP:{stamp}"), &mut out);
    fold("END:VEVENT", &mut out);
    fold("END:VCALENDAR", &mut out);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Example//Cal//EN\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VTIMEZONE\r\nTZID:America/New_York\r\nBEGIN:STANDARD\r\nDTSTART:19701101T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:abc-123@example.com\r\nSEQUENCE:2\r\nDTSTART;TZID=America/New_York:20270104T150000\r\nDTEND;TZID=America/New_York:20270104T160000\r\nSUMMARY:Budget review\\, part two\r\nLOCATION:Room 4\r\nDESCRIPTION:Bring the numbers.\\nAnd coffee.\r\nORGANIZER;CN=\"Dana Whitfield\":mailto:Dana@Example.com\r\nATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:me@example.org\r\nATTENDEE;PARTSTAT=ACCEPTED:mailto:other@example.or\r\n g\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Reminder\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn reads_an_invitation() {
        let i = parse(SAMPLE).unwrap();
        assert_eq!(i.method, "REQUEST");
        assert_eq!(i.uid, "abc-123@example.com");
        assert_eq!(i.sequence, 2);
        assert_eq!(i.summary, "Budget review, part two");
        assert_eq!(i.description, "Bring the numbers.\nAnd coffee.", "alarm text must not overwrite the event's");
        assert_eq!(i.start, "20270104T150000");
        assert_eq!(i.timezone, "America/New_York");
        assert_eq!((i.organizer_name.as_str(), i.organizer_email.as_str()), ("Dana Whitfield", "dana@example.com"));
        assert_eq!(i.attendees, 2);
    }

    #[test]
    fn not_every_ics_is_an_invite() {
        assert!(parse("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n").is_none());
        assert!(parse("hello").is_none());
    }

    #[test]
    fn builds_a_reply() {
        let r = reply(SAMPLE, "me@example.org", "Sam Doe", "ACCEPTED", "20261230T200000Z").unwrap();
        assert!(r.contains("METHOD:REPLY\r\n"));
        assert!(r.contains("UID:abc-123@example.com\r\n"));
        assert!(r.contains("SEQUENCE:2\r\n"));
        assert!(r.contains("DTSTART;TZID=America/New_York:20270104T150000\r\n"));
        assert!(r.contains("BEGIN:VTIMEZONE\r\n"));
        // Long lines are folded on the wire; join them again before looking.
        let flat = r.replace("\r\n ", "");
        assert!(flat.contains("ATTENDEE;PARTSTAT=ACCEPTED;CN=\"Sam Doe\":mailto:me@example.org\r\n"));
        assert!(r.lines().all(|l| l.len() <= 75));
        assert!(!r.contains("VALARM") && !r.contains("other@example.org"), "only our own attendee line goes back");
        assert_eq!(r.matches("BEGIN:VEVENT").count(), 1);
        assert!(parse(&r).is_some(), "the reply is itself valid");
    }
}
