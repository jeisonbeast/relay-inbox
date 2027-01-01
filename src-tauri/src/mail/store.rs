//! Local cache. Headers and bodies are kept in SQLite so the app opens instantly and keeps
//! working for reading when Bridge is not running. Passwords never go in here.

use super::model::{Account, BookContact, Contact, MessageSummary, PrivacyTotals};
use crate::error::Result;
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct Store {
    conn: Mutex<Connection>,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS accounts (id TEXT PRIMARY KEY, position INTEGER NOT NULL, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS folder_state (
    account TEXT NOT NULL, folder TEXT NOT NULL, uidvalidity INTEGER NOT NULL,
    PRIMARY KEY (account, folder)
);
CREATE TABLE IF NOT EXISTS messages (
    account TEXT NOT NULL, folder TEXT NOT NULL, uid INTEGER NOT NULL,
    message_id TEXT NOT NULL, subject TEXT NOT NULL,
    from_name TEXT NOT NULL, from_email TEXT NOT NULL, recipients TEXT NOT NULL,
    date INTEGER NOT NULL, preview TEXT NOT NULL,
    seen INTEGER NOT NULL, flagged INTEGER NOT NULL, answered INTEGER NOT NULL,
    has_attachments INTEGER NOT NULL, size INTEGER NOT NULL,
    thread_id TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (account, folder, uid)
);
CREATE INDEX IF NOT EXISTS messages_by_date ON messages (account, folder, date DESC);
CREATE INDEX IF NOT EXISTS messages_by_sender ON messages (account, from_email);
CREATE INDEX IF NOT EXISTS messages_by_message_id ON messages (account, message_id);
CREATE TABLE IF NOT EXISTS bodies (
    account TEXT NOT NULL, folder TEXT NOT NULL, uid INTEGER NOT NULL,
    raw BLOB NOT NULL, stored_at INTEGER NOT NULL,
    PRIMARY KEY (account, folder, uid)
);
CREATE TABLE IF NOT EXISTS contacts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL, email TEXT NOT NULL UNIQUE COLLATE NOCASE, note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account TEXT NOT NULL, payload TEXT NOT NULL, created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS favicons (
    domain TEXT PRIMARY KEY, data TEXT NOT NULL, fetched INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS pictures (
    url TEXT PRIMARY KEY, data TEXT NOT NULL, stored_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS privacy_stats (
    day TEXT PRIMARY KEY,
    trackers INTEGER NOT NULL DEFAULT 0, links INTEGER NOT NULL DEFAULT 0, images INTEGER NOT NULL DEFAULT 0,
    unsubscribes INTEGER NOT NULL DEFAULT 0, messages INTEGER NOT NULL DEFAULT 0
);
";

const COLUMNS: &str = "account, uid, folder, message_id, subject, from_name, from_email, recipients, date, preview, seen, flagged, answered, has_attachments, size, thread_id";

fn row_to_summary(r: &Row) -> rusqlite::Result<MessageSummary> {
    let recipients: String = r.get(7)?;
    Ok(MessageSummary {
        account: r.get(0)?,
        uid: r.get(1)?,
        folder: r.get(2)?,
        message_id: r.get(3)?,
        subject: r.get(4)?,
        from: Contact { name: r.get(5)?, email: r.get(6)? },
        to: serde_json::from_str(&recipients).unwrap_or_default(),
        date: r.get(8)?,
        preview: r.get(9)?,
        seen: r.get(10)?,
        flagged: r.get(11)?,
        answered: r.get(12)?,
        has_attachments: r.get(13)?,
        size: r.get(14)?,
        thread_id: r.get(15)?,
        labels: vec![],
    })
}

fn like_pattern(query: &str) -> String {
    format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
}

/// How much we would rather show one copy of a message than another. Proton keeps the same
/// message in its folder, in All Mail and in every label; the folder copy is the "real" one.
fn copy_rank(folder: &str, prefer: Option<&str>) -> u8 {
    if Some(folder) == prefer {
        0
    } else if folder.starts_with("Labels/") {
        3
    } else if folder == "All Mail" || folder == "Starred" || folder == "All Sent" || folder == "All Drafts" {
        2
    } else {
        1
    }
}

/// Keep one row per Message-ID, choosing the best copy. Rows without a Message-ID are all kept.
fn dedupe(rows: Vec<MessageSummary>, prefer: Option<&str>) -> Vec<MessageSummary> {
    let mut best: HashMap<(String, String), usize> = HashMap::new();
    let mut out: Vec<MessageSummary> = Vec::with_capacity(rows.len());
    for row in rows {
        if row.message_id.is_empty() {
            out.push(row);
            continue;
        }
        let key = (row.account.clone(), row.message_id.clone());
        match best.get(&key) {
            Some(&at) => {
                if copy_rank(&row.folder, prefer) < copy_rank(&out[at].folder, prefer) {
                    out[at] = row;
                }
            }
            None => {
                best.insert(key, out.len());
                out.push(row);
            }
        }
    }
    out
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::prepare(&conn)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    fn prepare(conn: &Connection) -> Result<()> {
        conn.execute_batch(SCHEMA)?;
        // Databases created by 0.1.0 predate conversations.
        let has_thread: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'thread_id'")?
            .exists([])?;
        if !has_thread {
            conn.execute_batch("ALTER TABLE messages ADD COLUMN thread_id TEXT NOT NULL DEFAULT '';")?;
        }
        // Databases created before 0.3.0 predate scheduled sending.
        // Bodies are now downloaded before they are read, so "has this been read here" needs
        // its own mark. Everything stored before this was stored by opening it.
        let has_opened: bool = conn.prepare("SELECT 1 FROM pragma_table_info('bodies') WHERE name = 'opened'")?.exists([])?;
        if !has_opened {
            conn.execute_batch("ALTER TABLE bodies ADD COLUMN opened INTEGER NOT NULL DEFAULT 1;")?;
        }
        let has_due: bool = conn.prepare("SELECT 1 FROM pragma_table_info('outbox') WHERE name = 'not_before'")?.exists([])?;
        if !has_due {
            conn.execute_batch("ALTER TABLE outbox ADD COLUMN not_before INTEGER NOT NULL DEFAULT 0;")?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS messages_by_thread ON messages (account, thread_id);
             CREATE INDEX IF NOT EXISTS messages_by_mid ON messages (account, message_id);",
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        let conn = Connection::open_in_memory().unwrap();
        Self::prepare(&conn).unwrap();
        Self { conn: Mutex::new(conn) }
    }

    // ---- accounts ----

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT data FROM accounts ORDER BY position")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).filter_map(|d| serde_json::from_str(&d).ok()).collect())
    }

    pub fn account(&self, id: &str) -> Result<Option<Account>> {
        Ok(self.accounts()?.into_iter().find(|a| a.id == id))
    }

    pub fn save_account(&self, account: &Account) -> Result<()> {
        let conn = self.conn.lock();
        let data = serde_json::to_string(account).unwrap_or_default();
        conn.execute(
            "INSERT INTO accounts (id, position, data) VALUES (?1, (SELECT COALESCE(MAX(position), 0) + 1 FROM accounts), ?2)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![account.id, data],
        )?;
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        for table in ["accounts WHERE id", "messages WHERE account", "bodies WHERE account", "folder_state WHERE account", "outbox WHERE account"] {
            conn.execute(&format!("DELETE FROM {table} = ?1"), params![id])?;
        }
        Ok(())
    }

    // ---- settings ----

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        Ok(conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---- folders ----

    /// Records the folder's UIDVALIDITY. Returns true when the folder has been synced before and
    /// is unchanged; false on the very first sync or when the server reset it (the cache is
    /// dropped in that case).
    pub fn check_uidvalidity(&self, account: &str, folder: &str, uidvalidity: u32) -> Result<bool> {
        let conn = self.conn.lock();
        let known: Option<u32> = conn
            .query_row("SELECT uidvalidity FROM folder_state WHERE account = ?1 AND folder = ?2", params![account, folder], |r| r.get(0))
            .optional()?;
        let reset = matches!(known, Some(k) if k != uidvalidity);
        if reset {
            conn.execute("DELETE FROM messages WHERE account = ?1 AND folder = ?2", params![account, folder])?;
            conn.execute("DELETE FROM bodies WHERE account = ?1 AND folder = ?2", params![account, folder])?;
        }
        conn.execute(
            "INSERT INTO folder_state (account, folder, uidvalidity) VALUES (?1, ?2, ?3)
             ON CONFLICT(account, folder) DO UPDATE SET uidvalidity = excluded.uidvalidity",
            params![account, folder, uidvalidity],
        )?;
        Ok(known == Some(uidvalidity))
    }

    pub fn forget_folder(&self, account: &str, folder: &str) -> Result<()> {
        let conn = self.conn.lock();
        for table in ["messages", "bodies", "folder_state"] {
            conn.execute(&format!("DELETE FROM {table} WHERE account = ?1 AND folder = ?2"), params![account, folder])?;
        }
        Ok(())
    }

    // ---- messages ----

    pub fn known_uids(&self, account: &str, folder: &str) -> Result<HashSet<u32>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT uid FROM messages WHERE account = ?1 AND folder = ?2")?;
        let rows = stmt.query_map(params![account, folder], |r| r.get::<_, u32>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert(&self, account: &str, messages: &[MessageSummary]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO messages (account, folder, uid, message_id, subject, from_name, from_email, recipients, date, preview, seen, flagged, answered, has_attachments, size, thread_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            )?;
            for m in messages {
                stmt.execute(params![
                    account, m.folder, m.uid, m.message_id, m.subject, m.from.name, m.from.email,
                    serde_json::to_string(&m.to).unwrap_or_else(|_| "[]".into()),
                    m.date, m.preview, m.seen, m.flagged, m.answered, m.has_attachments, m.size, m.thread_id
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn update_flags(&self, account: &str, folder: &str, flags: &[(u32, bool, bool, bool)]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "UPDATE messages SET seen = ?4, flagged = ?5, answered = ?6
                 WHERE account = ?1 AND folder = ?2 AND uid = ?3 AND (seen != ?4 OR flagged != ?5 OR answered != ?6)",
            )?;
            for (uid, seen, flagged, answered) in flags {
                stmt.execute(params![account, folder, uid, seen, flagged, answered])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_flag(&self, account: &str, folder: &str, uids: &[u32], column: &str, value: bool) -> Result<()> {
        let column = match column {
            "seen" => "seen",
            "flagged" => "flagged",
            _ => "answered",
        };
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for uid in uids {
            tx.execute(&format!("UPDATE messages SET {column} = ?4 WHERE account = ?1 AND folder = ?2 AND uid = ?3"), params![account, folder, uid, value])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove(&self, account: &str, folder: &str, uids: &[u32]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for uid in uids {
            tx.execute("DELETE FROM messages WHERE account = ?1 AND folder = ?2 AND uid = ?3", params![account, folder, uid])?;
            tx.execute("DELETE FROM bodies WHERE account = ?1 AND folder = ?2 AND uid = ?3", params![account, folder, uid])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Message-ID -> the labels that message carries, from the cached label folders.
    fn label_map(conn: &Connection, account: &str) -> Result<HashMap<String, Vec<String>>> {
        let named = Self::label_folders(conn, account);
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        if named.is_empty() {
            let mut stmt = conn.prepare("SELECT message_id, folder FROM messages WHERE account = ?1 AND folder LIKE 'Labels/%' AND message_id != ''")?;
            let rows = stmt.query_map(params![account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for (mid, folder) in rows.filter_map(|r| r.ok()) {
                let name = super::imap_client::decode_name(&folder)["Labels/".len()..].to_string();
                let entry = map.entry(mid).or_default();
                if !entry.contains(&name) {
                    entry.push(name);
                }
            }
        } else {
            let mut stmt = conn.prepare("SELECT message_id FROM messages WHERE account = ?1 AND folder = ?2 AND message_id != ''")?;
            for (path, name) in named {
                let rows = stmt.query_map(params![account, path], |r| r.get::<_, String>(0))?;
                for mid in rows.filter_map(|r| r.ok()) {
                    let entry = map.entry(mid).or_default();
                    if !entry.contains(&name) {
                        entry.push(name.clone());
                    }
                }
            }
        }
        for names in map.values_mut() {
            names.sort_by_key(|n| n.to_lowercase());
        }
        Ok(map)
    }

    fn with_labels(conn: &Connection, account: &str, mut rows: Vec<MessageSummary>) -> Result<Vec<MessageSummary>> {
        if rows.is_empty() {
            return Ok(rows);
        }
        let map = Self::label_map(conn, account)?;
        if !map.is_empty() {
            for row in &mut rows {
                if let Some(labels) = map.get(&row.message_id) {
                    row.labels = labels.clone();
                }
            }
        }
        Ok(rows)
    }

    pub fn list(&self, account: &str, folder: &str, limit: u32) -> Result<Vec<MessageSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM messages WHERE account = ?1 AND folder = ?2 ORDER BY date DESC, uid DESC LIMIT ?3"
        ))?;
        let rows: Vec<MessageSummary> = stmt.query_map(params![account, folder, limit], row_to_summary)?.filter_map(|r| r.ok()).collect();
        Self::with_labels(&conn, account, rows)
    }

    pub fn by_uids(&self, account: &str, folder: &str, uids: &[u32]) -> Result<Vec<MessageSummary>> {
        let wanted: HashSet<u32> = uids.iter().copied().collect();
        Ok(self.list(account, folder, u32::MAX)?.into_iter().filter(|m| wanted.contains(&m.uid)).collect())
    }

    /// Every cached message of one conversation, oldest first, one row per message. Drafts are
    /// left out: an unsent reply is not part of the conversation yet.
    pub fn thread(&self, account: &str, thread_id: &str, prefer_folder: &str, drafts_folder: Option<&str>) -> Result<Vec<MessageSummary>> {
        if thread_id.is_empty() {
            return Ok(vec![]);
        }
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM messages WHERE account = ?1 AND thread_id = ?2 ORDER BY date ASC, uid ASC"
        ))?;
        let rows: Vec<MessageSummary> = stmt
            .query_map(params![account, thread_id], row_to_summary)?
            .filter_map(|r| r.ok())
            .filter(|m| Some(m.folder.as_str()) != drafts_folder || m.folder == prefer_folder)
            .collect();
        Self::with_labels(&conn, account, dedupe(rows, Some(prefer_folder)))
    }

    /// Where a message lives besides the given folder: used to find the copy inside a label
    /// folder, or the copy that landed in a destination after a move.
    pub fn uids_by_message_id(&self, account: &str, folder: &str, message_id: &str) -> Result<Vec<u32>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT uid FROM messages WHERE account = ?1 AND folder = ?2 AND message_id = ?3")?;
        let rows = stmt.query_map(params![account, folder, message_id], |r| r.get::<_, u32>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Quick search over what is already cached. Runs on every keystroke. With no folder it
    /// looks everywhere and returns one row per message.
    pub fn search(&self, account: &str, folder: Option<&str>, query: &str, limit: u32) -> Result<Vec<MessageSummary>> {
        let conn = self.conn.lock();
        let like = like_pattern(query);
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM messages
             WHERE account = ?1 AND (?2 IS NULL OR folder = ?2)
               AND (subject LIKE ?3 ESCAPE '\\' OR from_name LIKE ?3 ESCAPE '\\' OR from_email LIKE ?3 ESCAPE '\\'
                    OR preview LIKE ?3 ESCAPE '\\' OR recipients LIKE ?3 ESCAPE '\\')
             ORDER BY date DESC LIMIT ?4"
        ))?;
        // Fetch extra when searching everywhere because duplicates are folded afterwards.
        let fetch = if folder.is_none() { limit.saturating_mul(4) } else { limit };
        let rows: Vec<MessageSummary> = stmt.query_map(params![account, folder, like, fetch], row_to_summary)?.filter_map(|r| r.ok()).collect();
        let mut rows = if folder.is_none() { dedupe(rows, None) } else { rows };
        rows.truncate(limit as usize);
        Self::with_labels(&conn, account, rows)
    }

    // ---- bodies ----

    /// Note that a message has been read on this computer. True the first time only.
    pub fn mark_opened(&self, account: &str, folder: &str, uid: u32) -> Result<bool> {
        let changed = self.conn.lock().execute(
            "UPDATE bodies SET opened = 1 WHERE account = ?1 AND folder = ?2 AND uid = ?3 AND opened = 0",
            params![account, folder, uid],
        )?;
        Ok(changed > 0)
    }

    /// The newest messages in a folder whose bodies are not on this computer yet, skipping
    /// ones too large to be worth downloading before anyone asks for them.
    pub fn uids_without_body(&self, account: &str, folder: &str, limit: u32, max_size: u32) -> Result<Vec<u32>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT m.uid FROM messages m LEFT JOIN bodies b ON b.account = m.account AND b.folder = m.folder AND b.uid = m.uid
             WHERE m.account = ?1 AND m.folder = ?2 AND b.uid IS NULL AND m.size <= ?3 ORDER BY m.date DESC, m.uid DESC LIMIT ?4",
        )?;
        let rows = stmt.query_map(params![account, folder, max_size, limit], |r| r.get::<_, u32>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// The same message already downloaded from another folder (a copy in All Mail or under a
    /// label). Saves fetching it a second time.
    pub fn body_elsewhere(&self, account: &str, folder: &str, uid: u32) -> Result<Option<Vec<u8>>> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row(
                "SELECT b.raw FROM messages me
                 JOIN messages other ON other.account = me.account AND other.message_id = me.message_id AND NOT (other.folder = me.folder AND other.uid = me.uid)
                 JOIN bodies b ON b.account = other.account AND b.folder = other.folder AND b.uid = other.uid
                 WHERE me.account = ?1 AND me.folder = ?2 AND me.uid = ?3 AND me.message_id != '' AND other.size = me.size LIMIT 1",
                params![account, folder, uid],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Keep downloaded bodies under a size limit by dropping the ones stored longest ago.
    pub fn prune_bodies(&self, max_bytes: i64) -> Result<()> {
        let conn = self.conn.lock();
        for _ in 0..50 {
            let bytes: i64 = conn.query_row("SELECT COALESCE(SUM(LENGTH(raw)), 0) FROM bodies", [], |r| r.get(0))?;
            if bytes <= max_bytes {
                break;
            }
            conn.execute("DELETE FROM bodies WHERE rowid IN (SELECT rowid FROM bodies ORDER BY stored_at LIMIT 200)", [])?;
        }
        Ok(())
    }


    pub fn body(&self, account: &str, folder: &str, uid: u32) -> Result<Option<Vec<u8>>> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row("SELECT raw FROM bodies WHERE account = ?1 AND folder = ?2 AND uid = ?3", params![account, folder, uid], |r| r.get(0))
            .optional()?)
    }

    pub fn put_body(&self, account: &str, folder: &str, uid: u32, raw: &[u8]) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        self.conn.lock().execute(
            "INSERT OR REPLACE INTO bodies (account, folder, uid, raw, stored_at, opened) VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            params![account, folder, uid, raw, now],
        )?;
        Ok(())
    }

    /// Returns (messages, bytes of cached bodies).
    pub fn cache_stats(&self) -> Result<(u64, u64)> {
        let conn = self.conn.lock();
        let messages: i64 = conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))?;
        let bytes: i64 = conn.query_row("SELECT COALESCE(SUM(LENGTH(raw)), 0) FROM bodies", [], |r| r.get(0))?;
        Ok((messages as u64, bytes as u64))
    }

    pub fn clear_cache(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute_batch("DELETE FROM messages; DELETE FROM bodies; DELETE FROM folder_state; DELETE FROM pictures;")?;
        conn.execute_batch("VACUUM;")?;
        Ok(())
    }

    // ---- contacts ----

    /// Suggestions for the composer: saved contacts first, then people you have had mail from.
    pub fn suggest(&self, account: &str, query: &str, limit: u32) -> Result<Vec<Contact>> {
        let conn = self.conn.lock();
        let like = like_pattern(query);
        let mut out: Vec<Contact> = Vec::new();
        {
            let mut stmt = conn.prepare("SELECT name, email FROM contacts WHERE name LIKE ?1 ESCAPE '\\' OR email LIKE ?1 ESCAPE '\\' ORDER BY name COLLATE NOCASE LIMIT ?2")?;
            let rows = stmt.query_map(params![like, limit], |r| Ok(Contact { name: r.get(0)?, email: r.get(1)? }))?;
            out.extend(rows.filter_map(|r| r.ok()));
        }
        let mut stmt = conn.prepare(
            "SELECT MAX(from_name), from_email, COUNT(*) AS n FROM messages
             WHERE account = ?1 AND from_email != '' AND (from_email LIKE ?2 ESCAPE '\\' OR from_name LIKE ?2 ESCAPE '\\')
               AND from_email NOT LIKE '%noreply%' AND from_email NOT LIKE '%no-reply%' AND from_email NOT LIKE '%donotreply%'
             GROUP BY lower(from_email) ORDER BY n DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![account, like, limit], |r| Ok(Contact { name: r.get(0)?, email: r.get(1)? }))?;
        for c in rows.filter_map(|r| r.ok()) {
            if !out.iter().any(|have| have.email.eq_ignore_ascii_case(&c.email)) {
                out.push(c);
            }
        }
        out.truncate(limit as usize);
        Ok(out)
    }

    pub fn book(&self, query: &str) -> Result<Vec<BookContact>> {
        let conn = self.conn.lock();
        let like = like_pattern(query);
        let mut stmt = conn.prepare(
            "SELECT id, name, email, note FROM contacts WHERE name LIKE ?1 ESCAPE '\\' OR email LIKE ?1 ESCAPE '\\' OR note LIKE ?1 ESCAPE '\\'
             ORDER BY CASE WHEN name = '' THEN email ELSE name END COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![like], |r| Ok(BookContact { id: r.get(0)?, name: r.get(1)?, email: r.get(2)?, note: r.get(3)? }))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Insert or update. A contact is identified by its id when it has one, otherwise by address.
    pub fn save_contact(&self, c: &BookContact) -> Result<()> {
        let conn = self.conn.lock();
        let email = c.email.trim();
        if c.id > 0 {
            conn.execute("UPDATE contacts SET name = ?2, email = ?3, note = ?4 WHERE id = ?1", params![c.id, c.name.trim(), email, c.note.trim()])?;
        } else {
            conn.execute(
                "INSERT INTO contacts (name, email, note) VALUES (?1, ?2, ?3)
                 ON CONFLICT(email) DO UPDATE SET name = CASE WHEN excluded.name != '' THEN excluded.name ELSE name END,
                                                  note = CASE WHEN excluded.note != '' THEN excluded.note ELSE note END",
                params![c.name.trim(), email, c.note.trim()],
            )?;
        }
        Ok(())
    }

    pub fn delete_contact(&self, id: i64) -> Result<()> {
        self.conn.lock().execute("DELETE FROM contacts WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ---- outbox: changes made while Bridge was unreachable ----

    pub fn outbox_push(&self, account: &str, payload: &str) -> Result<()> {
        self.outbox_push_at(account, payload, 0)
    }

    /// `not_before` is zero for a change that should go through as soon as possible, or the
    /// time (seconds since 1970) a scheduled message is due.
    pub fn outbox_push_at(&self, account: &str, payload: &str, not_before: i64) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        self.conn.lock().execute(
            "INSERT INTO outbox (account, payload, created, not_before) VALUES (?1, ?2, ?3, ?4)",
            params![account, payload, now, not_before],
        )?;
        Ok(())
    }

    /// Everything that is due now, oldest first. Scheduled messages stay out until their time.
    pub fn outbox(&self, account: &str) -> Result<Vec<(i64, String)>> {
        let now = chrono::Utc::now().timestamp();
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id, payload FROM outbox WHERE account = ?1 AND not_before <= ?2 ORDER BY id")?;
        let rows = stmt.query_map(params![account, now], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Messages waiting for their send time: (id, account, due, payload).
    pub fn scheduled(&self) -> Result<Vec<(i64, String, i64, String)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id, account, not_before, payload FROM outbox WHERE not_before > 0 ORDER BY not_before, id")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn outbox_remove(&self, id: i64) -> Result<()> {
        self.conn.lock().execute("DELETE FROM outbox WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Changes held back because the server could not be reached. Scheduled mail is not counted.
    pub fn outbox_count(&self) -> Result<u32> {
        Ok(self.conn.lock().query_row("SELECT COUNT(*) FROM outbox WHERE not_before = 0", [], |r| r.get(0))?)
    }

    // ---- site icons ----

    /// What is remembered for a domain: Some("") means "asked, has no icon".
    pub fn favicon(&self, domain: &str) -> Result<Option<String>> {
        let now = chrono::Utc::now().timestamp();
        let row: Option<(String, i64)> =
            self.conn.lock().query_row("SELECT data, fetched FROM favicons WHERE domain = ?1", params![domain], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        // Icons are kept for a month; a miss is asked about again after a week.
        Ok(row.filter(|(data, fetched)| now - fetched < if data.is_empty() { 7 } else { 30 } * 86_400).map(|(data, _)| data))
    }

    pub fn set_favicon(&self, domain: &str, data: &str) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO favicons (domain, data, fetched) VALUES (?1, ?2, ?3) ON CONFLICT(domain) DO UPDATE SET data = excluded.data, fetched = excluded.fetched",
            params![domain, data, chrono::Utc::now().timestamp()],
        )?;
        Ok(())
    }

    // ---- pictures fetched through the VPN or a proxy ----

    /// A picture fetched earlier, if it is still fresh. Kept for a month.
    pub fn picture(&self, url: &str) -> Result<Option<String>> {
        let oldest = chrono::Utc::now().timestamp() - 30 * 86_400;
        Ok(self
            .conn
            .lock()
            .query_row(
                "SELECT data FROM pictures WHERE url = ?1 AND stored_at > ?2",
                params![url, oldest],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_picture(&self, url: &str, data: &str) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO pictures (url, data, stored_at) VALUES (?1, ?2, ?3) ON CONFLICT(url) DO UPDATE SET data = excluded.data, stored_at = excluded.stored_at",
            params![url, data, chrono::Utc::now().timestamp()],
        )?;
        Ok(())
    }

    /// Drop pictures older than a month, then the oldest ones until the rest fit.
    pub fn prune_pictures(&self, max_bytes: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM pictures WHERE stored_at <= ?1",
            params![chrono::Utc::now().timestamp() - 30 * 86_400],
        )?;
        for _ in 0..50 {
            let bytes: i64 = conn.query_row(
                "SELECT COALESCE(SUM(LENGTH(data)), 0) FROM pictures",
                [],
                |r| r.get(0),
            )?;
            if bytes <= max_bytes {
                break;
            }
            conn.execute("DELETE FROM pictures WHERE rowid IN (SELECT rowid FROM pictures ORDER BY stored_at LIMIT 200)", [])?;
        }
        Ok(())
    }

    pub fn clear_favicons(&self) -> Result<()> {
        self.conn.lock().execute("DELETE FROM favicons", [])?;
        Ok(())
    }

    // ---- label folders on servers that do not use Bridge's Labels/ prefix ----

    /// Gmail's labels are ordinary mailboxes, so which ones count as labels has to be written
    /// down: (path, shown name).
    pub fn set_label_folders(&self, account: &str, folders: &[(String, String)]) -> Result<()> {
        self.set_setting(&format!("labelfolders:{account}"), &serde_json::to_string(folders).unwrap_or_default())
    }

    fn label_folders(conn: &Connection, account: &str) -> Vec<(String, String)> {
        conn.query_row("SELECT value FROM settings WHERE key = ?1", params![format!("labelfolders:{account}")], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default()
    }

    // ---- privacy stats ----

    pub fn add_privacy(&self, trackers: u32, links: u32, images: u32, unsubscribes: u32, messages: u32) -> Result<()> {
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.conn.lock().execute(
            "INSERT INTO privacy_stats (day, trackers, links, images, unsubscribes, messages) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(day) DO UPDATE SET trackers = trackers + excluded.trackers, links = links + excluded.links,
                 images = images + excluded.images, unsubscribes = unsubscribes + excluded.unsubscribes, messages = messages + excluded.messages",
            params![day, trackers, links, images, unsubscribes, messages],
        )?;
        Ok(())
    }

    /// Totals since `since_day` (YYYY-MM-DD), or all time when it is empty.
    pub fn privacy_totals(&self, since_day: &str) -> Result<PrivacyTotals> {
        let conn = self.conn.lock();
        Ok(conn.query_row(
            "SELECT COALESCE(SUM(trackers), 0), COALESCE(SUM(links), 0), COALESCE(SUM(images), 0), COALESCE(SUM(unsubscribes), 0), COALESCE(SUM(messages), 0)
             FROM privacy_stats WHERE day >= ?1",
            params![since_day],
            |r| {
                Ok(PrivacyTotals {
                    trackers: r.get::<_, i64>(0)? as u64,
                    links: r.get::<_, i64>(1)? as u64,
                    images: r.get::<_, i64>(2)? as u64,
                    unsubscribes: r.get::<_, i64>(3)? as u64,
                    messages: r.get::<_, i64>(4)? as u64,
                })
            },
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(folder: &str, uid: u32, subject: &str, date: i64) -> MessageSummary {
        MessageSummary {
            account: "a".into(), uid, folder: folder.into(), message_id: format!("<{uid}@x>"), subject: subject.into(),
            from: Contact { name: "Sam".into(), email: "sam@example.com".into() }, to: vec![],
            date, preview: "preview".into(), seen: false, flagged: false, answered: false, has_attachments: false, size: 1,
            thread_id: format!("<{uid}@x>"), labels: vec![],
        }
    }

    #[test]
    fn roundtrip_and_ordering() {
        let s = Store::in_memory();
        s.upsert("a", &[msg("INBOX", 1, "old", 10), msg("INBOX", 2, "new", 20)]).unwrap();
        let list = s.list("a", "INBOX", 50).unwrap();
        assert_eq!(list.iter().map(|m| m.uid).collect::<Vec<_>>(), vec![2, 1]);
        assert_eq!(list[0].account, "a");
        s.set_flag("a", "INBOX", &[1], "seen", true).unwrap();
        assert!(s.by_uids("a", "INBOX", &[1]).unwrap()[0].seen);
        s.remove("a", "INBOX", &[2]).unwrap();
        assert_eq!(s.known_uids("a", "INBOX").unwrap().len(), 1);
    }

    #[test]
    fn fetched_pictures_are_kept_and_trimmed() {
        let s = Store::in_memory();
        assert!(s.picture("https://a.example/1.png").unwrap().is_none());
        s.set_picture("https://a.example/1.png", "data:image/png;base64,AAAA")
            .unwrap();
        s.set_picture("https://a.example/2.png", &"x".repeat(5000))
            .unwrap();
        assert_eq!(
            s.picture("https://a.example/1.png").unwrap().as_deref(),
            Some("data:image/png;base64,AAAA")
        );
        s.prune_pictures(1_000_000).unwrap();
        assert!(s.picture("https://a.example/2.png").unwrap().is_some());
        s.prune_pictures(10).unwrap();
        assert!(s.picture("https://a.example/2.png").unwrap().is_none());
        s.set_picture("https://a.example/3.png", "d").unwrap();
        s.clear_cache().unwrap();
        assert!(s.picture("https://a.example/3.png").unwrap().is_none());
    }

    #[test]
    fn bodies_downloaded_ahead() {
        let s = Store::in_memory();
        let mut big = msg("INBOX", 3, "big", 30);
        big.size = 9_000_000;
        // The same message filed under a label as well.
        let mut copy = msg("Labels/Work", 7, "new", 20);
        copy.message_id = "<2@x>".into();
        s.upsert("a", &[msg("INBOX", 1, "old", 10), msg("INBOX", 2, "new", 20), big, copy]).unwrap();

        // Newest first, and nothing too large to be worth fetching unasked.
        assert_eq!(s.uids_without_body("a", "INBOX", 10, 4_000_000).unwrap(), vec![2, 1]);
        assert_eq!(s.uids_without_body("a", "INBOX", 1, 4_000_000).unwrap(), vec![2]);

        s.put_body("a", "INBOX", 2, b"raw two").unwrap();
        assert_eq!(s.uids_without_body("a", "INBOX", 10, 4_000_000).unwrap(), vec![1]);
        assert_eq!(s.body_elsewhere("a", "Labels/Work", 7).unwrap().as_deref(), Some(&b"raw two"[..]), "a copy in another folder is reused");
        assert!(s.body_elsewhere("a", "INBOX", 1).unwrap().is_none());

        // Having it on disk is not having read it.
        assert!(s.mark_opened("a", "INBOX", 2).unwrap());
        assert!(!s.mark_opened("a", "INBOX", 2).unwrap());
        assert!(!s.mark_opened("a", "INBOX", 1).unwrap(), "nothing stored, nothing to mark");

        // Over the limit, the ones stored longest ago go.
        s.put_body("a", "INBOX", 1, &vec![0u8; 5000]).unwrap();
        s.prune_bodies(1_000_000).unwrap();
        assert!(s.body("a", "INBOX", 1).unwrap().is_some());
        s.prune_bodies(100).unwrap();
        assert!(s.body("a", "INBOX", 1).unwrap().is_none());
    }

    #[test]
    fn uidvalidity_change_drops_folder() {
        let s = Store::in_memory();
        assert!(!s.check_uidvalidity("a", "INBOX", 1).unwrap(), "first sync is not a known folder");
        s.upsert("a", &[msg("INBOX", 1, "x", 1)]).unwrap();
        assert!(s.check_uidvalidity("a", "INBOX", 1).unwrap());
        assert!(!s.check_uidvalidity("a", "INBOX", 2).unwrap(), "a reset folder starts over");
        assert!(s.list("a", "INBOX", 10).unwrap().is_empty());
    }

    #[test]
    fn search_escapes_wildcards() {
        let s = Store::in_memory();
        s.upsert("a", &[msg("INBOX", 1, "100% done", 1), msg("INBOX", 2, "nothing", 2)]).unwrap();
        assert_eq!(s.search("a", None, "100%", 10).unwrap().len(), 1);
        assert_eq!(s.suggest("a", "sam", 5).unwrap()[0].email, "sam@example.com");
    }

    #[test]
    fn gmail_labels_come_from_the_named_folders() {
        let s = Store::in_memory();
        s.set_label_folders("a", &[("Clients".into(), "Clients".into()), ("Work/Taxes".into(), "Work/Taxes".into())]).unwrap();
        let mut in_label = msg("Clients", 9, "hello", 5);
        in_label.message_id = "<1@x>".into();
        let mut elsewhere = msg("[Gmail]/All Mail", 30, "hello", 5);
        elsewhere.message_id = "<1@x>".into();
        s.upsert("a", &[msg("INBOX", 1, "hello", 5), msg("INBOX", 2, "other", 6), in_label, elsewhere]).unwrap();
        let list = s.list("a", "INBOX", 10).unwrap();
        assert_eq!(list.iter().find(|m| m.uid == 1).unwrap().labels, vec!["Clients"], "a copy in All Mail is not a label");
        assert!(list.iter().find(|m| m.uid == 2).unwrap().labels.is_empty());
    }

    #[test]
    fn scheduled_mail_waits_for_its_time() {
        let s = Store::in_memory();
        let now = chrono::Utc::now().timestamp();
        s.outbox_push("a", "now").unwrap();
        s.outbox_push_at("a", "later", now + 3600).unwrap();
        s.outbox_push_at("a", "due", now - 5).unwrap();
        let due: Vec<String> = s.outbox("a").unwrap().into_iter().map(|r| r.1).collect();
        assert_eq!(due, vec!["now", "due"]);
        assert_eq!(s.outbox_count().unwrap(), 1, "only the offline change counts as pending");
        let waiting: Vec<String> = s.scheduled().unwrap().into_iter().map(|r| r.3).collect();
        assert_eq!(waiting, vec!["due", "later"], "ordered by send time");
    }

    #[test]
    fn labels_come_from_label_folders() {
        let s = Store::in_memory();
        let mut copy = msg("Labels/Follow up", 9, "hello", 5);
        copy.message_id = "<1@x>".into();
        s.upsert("a", &[msg("INBOX", 1, "hello", 5), msg("INBOX", 2, "other", 6), copy]).unwrap();
        let list = s.list("a", "INBOX", 10).unwrap();
        assert_eq!(list.iter().find(|m| m.uid == 1).unwrap().labels, vec!["Follow up"]);
        assert!(list.iter().find(|m| m.uid == 2).unwrap().labels.is_empty());
        assert_eq!(s.uids_by_message_id("a", "Labels/Follow up", "<1@x>").unwrap(), vec![9]);
    }

    #[test]
    fn thread_spans_folders_without_duplicates() {
        let s = Store::in_memory();
        let mut first = msg("INBOX", 1, "Plan", 10);
        first.thread_id = "<root@x>".into();
        let mut reply = msg("Sent", 4, "Re: Plan", 20);
        reply.thread_id = "<root@x>".into();
        let mut all_mail_copy = msg("All Mail", 77, "Plan", 10);
        all_mail_copy.message_id = "<1@x>".into();
        all_mail_copy.thread_id = "<root@x>".into();
        let mut draft = msg("Drafts", 5, "Re: Plan", 30);
        draft.thread_id = "<root@x>".into();
        s.upsert("a", &[first, reply, all_mail_copy, draft, msg("INBOX", 2, "Unrelated", 15)]).unwrap();

        let thread = s.thread("a", "<root@x>", "INBOX", Some("Drafts")).unwrap();
        assert_eq!(thread.iter().map(|m| (m.folder.as_str(), m.uid)).collect::<Vec<_>>(), vec![("INBOX", 1), ("Sent", 4)]);
        // Searching everywhere folds the All Mail copy into the folder copy as well.
        let found = s.search("a", None, "Plan", 10).unwrap();
        assert!(found.iter().all(|m| m.folder != "All Mail"));
    }

    #[test]
    fn contacts_book_upserts_by_address() {
        let s = Store::in_memory();
        s.save_contact(&BookContact { id: 0, name: "Ana".into(), email: "ana@example.com".into(), note: String::new() }).unwrap();
        s.save_contact(&BookContact { id: 0, name: "Ana Li".into(), email: "ANA@example.com".into(), note: "work".into() }).unwrap();
        let book = s.book("").unwrap();
        assert_eq!(book.len(), 1);
        assert_eq!((book[0].name.as_str(), book[0].note.as_str()), ("Ana Li", "work"));
        assert_eq!(s.suggest("a", "ana", 5).unwrap()[0].name, "Ana Li");
        s.delete_contact(book[0].id).unwrap();
        assert!(s.book("").unwrap().is_empty());
    }

    #[test]
    fn outbox_and_stats() {
        let s = Store::in_memory();
        s.outbox_push("a", "{\"one\":1}").unwrap();
        s.outbox_push("a", "{\"two\":2}").unwrap();
        let items = s.outbox("a").unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0].1.contains("one"));
        s.outbox_remove(items[0].0).unwrap();
        assert_eq!(s.outbox_count().unwrap(), 1);

        s.add_privacy(2, 3, 1, 0, 1).unwrap();
        s.add_privacy(1, 0, 0, 1, 1).unwrap();
        let t = s.privacy_totals("").unwrap();
        assert_eq!((t.trackers, t.links, t.images, t.unsubscribes, t.messages), (3, 3, 1, 1, 2));
    }
}
