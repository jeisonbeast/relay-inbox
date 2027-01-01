use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    /// Label shown in the sidebar, e.g. "Personal".
    pub name: String,
    /// Display name used in the From header.
    pub display_name: String,
    /// Bridge username (normally the primary address).
    pub username: String,
    pub host: String,
    pub imap_port: u16,
    pub smtp_port: u16,
    /// "starttls" or "ssl"
    pub security: String,
    /// Every address this account can send from. The first is the default.
    pub addresses: Vec<String>,
    /// Default signature, used for any address without one of its own.
    #[serde(default)]
    pub signature: String,
    /// Signatures per sending address (lowercase address -> signature).
    #[serde(default)]
    pub signatures: std::collections::HashMap<String, String>,
    /// Who hosts the mailbox: "proton" (through Bridge), "gmail", "icloud", "yahoo", "fastmail"
    /// or "other". Accounts saved before other providers existed have none and are Proton.
    #[serde(default)]
    pub provider: String,
    /// Outgoing server, when it is not the same machine as the incoming one.
    #[serde(default)]
    pub smtp_host: String,
    /// "starttls" or "ssl" for the outgoing server. Empty means the same as incoming.
    #[serde(default)]
    pub smtp_security: String,
    /// How the account is shown: empty for its initial, "badge" for the provider badge, or a
    /// small picture as a data URL.
    #[serde(default)]
    pub avatar: String,
}

/// How a server arranges people's own mailboxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Proton through Bridge: Folders/x and Labels/x.
    Bridge,
    /// Every mailbox outside the system ones is a label, and a message can sit in several.
    Gmail,
    /// Every mailbox outside the system ones is a folder.
    Plain,
}

impl Account {
    /// Proton through Bridge: mail lives under Folders/ and Labels/, and Bridge files sent
    /// mail by itself.
    pub fn is_bridge(&self) -> bool {
        self.provider.is_empty() || self.provider == "proton"
    }

    pub fn smtp_host(&self) -> &str {
        if self.smtp_host.trim().is_empty() { &self.host } else { self.smtp_host.trim() }
    }

    pub fn smtp_security(&self) -> &str {
        if self.smtp_security.is_empty() { &self.security } else { &self.smtp_security }
    }

    pub fn layout(&self) -> Layout {
        if self.is_bridge() {
            Layout::Bridge
        } else if self.provider == "gmail" {
            Layout::Gmail
        } else {
            Layout::Plain
        }
    }

    /// Gmail and Bridge put what you send into Sent themselves. Everyone else expects the
    /// mail program to do it.
    pub fn files_sent_itself(&self) -> bool {
        self.is_bridge() || self.provider == "gmail"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInput {
    #[serde(flatten)]
    pub account: Account,
    /// Empty when editing an account without changing the password.
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// Full IMAP path, e.g. "Folders/Receipts".
    pub path: String,
    pub name: String,
    /// inbox, drafts, sent, starred, archive, spam, trash, all, folder, label
    pub kind: String,
    pub total: u32,
    pub unread: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub account: String,
    pub uid: u32,
    pub folder: String,
    pub message_id: String,
    pub subject: String,
    pub from: Contact,
    pub to: Vec<Contact>,
    /// Unix seconds.
    pub date: i64,
    pub preview: String,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub has_attachments: bool,
    pub size: u32,
    /// Shared by every message in one conversation.
    pub thread_id: String,
    /// Names of the Proton labels on this message, as far as the cache knows.
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInfo {
    pub index: usize,
    pub name: String,
    pub mime: String,
    pub size: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyReport {
    /// Hosts of tracking pixels that were removed.
    pub trackers: Vec<String>,
    /// Remote images held back (not counting trackers).
    pub blocked_images: u32,
    /// Links that had tracking parameters stripped or a redirect unwrapped.
    pub cleaned_links: u32,
    /// Links that go through a click-tracking service we cannot unwrap offline.
    pub tracked_links: u32,
    /// Cleaned link -> the link as the sender wrote it, so the link check can show both.
    pub originals: std::collections::HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Unsubscribe {
    /// https target that supports RFC 8058 one-click.
    pub one_click: Option<String>,
    pub mailto: Option<String>,
    pub link: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetail {
    pub account: String,
    pub uid: u32,
    pub folder: String,
    pub message_id: String,
    pub references: Vec<String>,
    pub subject: String,
    pub from: Contact,
    pub to: Vec<Contact>,
    pub cc: Vec<Contact>,
    pub bcc: Vec<Contact>,
    pub reply_to: Vec<Contact>,
    pub date: i64,
    /// Sanitised HTML, safe to drop into the sandboxed reader frame.
    pub html: String,
    /// Plain text version, used for quoting in replies.
    pub text: String,
    pub is_html: bool,
    pub attachments: Vec<AttachmentInfo>,
    pub privacy: PrivacyReport,
    pub unsubscribe: Unsubscribe,
    pub images_loaded: bool,
    /// Remote pictures were fetched through the user's proxy and are embedded in `html`, so
    /// the window must not load anything from the network for this message.
    pub images_proxied: bool,
    /// Pictures the proxy could not fetch.
    pub images_failed: u32,
    /// Pictures still being fetched through the proxy when this was put together.
    #[serde(default)]
    pub images_pending: u32,
    /// When pictures are handed to the window one by one: each private address in `html`
    /// and the real address behind it (needed again when the message is quoted or forwarded).
    #[serde(default)]
    pub picture_sources: Vec<(String, String)>,
    /// Present when the message carries a calendar invitation.
    pub invite: Option<Invite>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    /// REQUEST, CANCEL, REPLY...
    pub method: String,
    pub uid: String,
    pub sequence: u32,
    pub summary: String,
    pub location: String,
    pub description: String,
    /// The DTSTART / DTEND values exactly as written, e.g. 20270104T150000Z or 20270104.
    pub start: String,
    pub end: String,
    /// TZID given on DTSTART, when there is one.
    pub timezone: String,
    pub organizer_name: String,
    pub organizer_email: String,
    pub attendees: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BookContact {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyTotals {
    pub trackers: u64,
    pub links: u64,
    pub images: u64,
    pub unsubscribes: u64,
    pub messages: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingAttachment {
    /// Path on disk for files picked in the composer.
    #[serde(default)]
    pub path: Option<String>,
    /// Or an attachment carried over from another message (forwarding).
    #[serde(default)]
    pub source: Option<AttachmentRef>,
    /// Or a file dropped or pasted into the composer, carried as base64.
    #[serde(default)]
    pub data: Option<InlineFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineFile {
    pub name: String,
    pub mime: String,
    pub base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRef {
    pub folder: String,
    pub uid: u32,
    pub index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outgoing {
    pub from: String,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    pub html: String,
    pub text: String,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<OutgoingAttachment>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkReport {
    pub original: String,
    pub cleaned: String,
    pub host: String,
    pub removed_params: Vec<String>,
    /// Set when the link was a known redirect wrapper and we pulled the real target out of it.
    pub unwrapped_from: Option<String>,
    /// The link points at a click-tracking service and the real destination is hidden.
    pub tracked: bool,
    /// Lookalike/punycode host or plain-http link.
    pub warning: Option<String>,
}
