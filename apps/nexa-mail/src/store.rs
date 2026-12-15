//! Ultra-low-RAM local-first SQLite WAL + FTS5 store for Mail, Calendar & Contacts.
//!
//! Configured with `PRAGMA cache_size = -1024` (1 MiB cap) and `trim_to_tray()` (`PRAGMA shrink_memory`
//! + `wal_checkpoint(PASSIVE)`) to keep background tray private memory minimal.

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::html_render::render_email_html_safely;
use crate::mime::parse_eml;
use crate::protocols::{CalendarEvent, ContactCard};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailAccount {
    pub id: String,
    pub label: String,
    pub email: String,
    pub color_hex: String,
    pub imap_host: String,
    pub smtp_host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredMailRecord {
    pub id: i64,
    pub account_id: String,
    pub account_color: String,
    pub folder: String,
    pub sender: String,
    pub subject: String,
    pub date: String,
    pub preview: String,
    pub unread: bool,
    pub blocked_trackers: usize,
    pub stripped_scripts: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayTrimReport {
    pub status: String,
    pub cache_cap_kib: i64,
    pub accounts_synced: usize,
    pub total_messages: usize,
    pub wal_checkpoint_busy: i64,
}

pub struct MailStore {
    conn: Connection,
}

impl MailStore {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -1024;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS accounts (
                 id TEXT PRIMARY KEY,
                 label TEXT NOT NULL,
                 email TEXT NOT NULL,
                 color_hex TEXT NOT NULL,
                 imap_host TEXT NOT NULL,
                 smtp_host TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS messages (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 account_id TEXT NOT NULL,
                 folder TEXT NOT NULL,
                 message_id TEXT NOT NULL UNIQUE,
                 sender TEXT NOT NULL,
                 subject TEXT NOT NULL,
                 date TEXT NOT NULL,
                 preview TEXT NOT NULL,
                 unread INTEGER NOT NULL DEFAULT 1,
                 blocked_trackers INTEGER NOT NULL DEFAULT 0,
                 stripped_scripts INTEGER NOT NULL DEFAULT 0
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                 subject, sender, preview, content='messages', content_rowid='id'
             );
             CREATE TABLE IF NOT EXISTS calendar_events (
                 uid TEXT PRIMARY KEY,
                 summary TEXT NOT NULL,
                 dtstart TEXT NOT NULL,
                 dtend TEXT NOT NULL,
                 location TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS contacts (
                 email TEXT PRIMARY KEY,
                 full_name TEXT NOT NULL,
                 org TEXT NOT NULL,
                 phone TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS trusted_senders (
                 email TEXT PRIMARY KEY
             );",
        )?;
        Ok(())
    }

    pub fn upsert_account(&self, acc: &MailAccount) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO accounts (id, label, email, color_hex, imap_host, smtp_host)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![acc.id, acc.label, acc.email, acc.color_hex, acc.imap_host, acc.smtp_host],
        )?;
        Ok(())
    }

    pub fn ingest_raw_eml(&self, account_id: &str, folder: &str, raw_eml: &str) -> Result<i64> {
        let parsed = parse_eml(raw_eml);
        let safe = parsed
            .html_body
            .as_deref()
            .map(|h| render_email_html_safely(h, false));

        let (preview, blocked_trackers, stripped_scripts) = match safe {
            Some(ref r) if !r.plain_preview.is_empty() => (
                r.plain_preview.clone(),
                r.blocked_remote_images.len(),
                r.stripped_scripts,
            ),
            Some(ref r) => (
                parsed.text_body.clone(),
                r.blocked_remote_images.len(),
                r.stripped_scripts,
            ),
            None => (parsed.text_body.clone(), 0, 0),
        };

        let inserted = self.conn.execute(
            "INSERT OR IGNORE INTO messages
             (account_id, folder, message_id, sender, subject, date, preview, unread, blocked_trackers, stripped_scripts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9)",
            params![
                account_id,
                folder,
                parsed.message_id,
                parsed.from,
                parsed.subject,
                parsed.date,
                preview,
                blocked_trackers as i64,
                stripped_scripts as i64
            ],
        )?;
        let row_id = if inserted > 0 {
            let id = self.conn.last_insert_rowid();
            self.conn.execute(
                "INSERT INTO messages_fts(rowid, subject, sender, preview) VALUES (?1, ?2, ?3, ?4)",
                params![id, parsed.subject, parsed.from, preview],
            )?;
            id
        } else {
            0
        };
        Ok(row_id)
    }

    pub fn upsert_event(&self, ev: &CalendarEvent) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO calendar_events (uid, summary, dtstart, dtend, location)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![ev.uid, ev.summary, ev.dtstart, ev.dtend, ev.location],
        )?;
        Ok(())
    }

    pub fn upsert_contact(&self, c: &ContactCard) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO contacts (email, full_name, org, phone)
             VALUES (?1, ?2, ?3, ?4)",
            params![c.email, c.full_name, c.org, c.phone],
        )?;
        Ok(())
    }

    pub fn list_messages(&self, limit: usize) -> Result<Vec<StoredMailRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.account_id, COALESCE(a.color_hex, '#3B82F6'), m.folder, m.sender,
                    m.subject, m.date, m.preview, m.unread, m.blocked_trackers, m.stripped_scripts
             FROM messages m
             LEFT JOIN accounts a ON a.id = m.account_id
             ORDER BY m.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(StoredMailRecord {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    account_color: r.get(2)?,
                    folder: r.get(3)?,
                    sender: r.get(4)?,
                    subject: r.get(5)?,
                    date: r.get(6)?,
                    preview: r.get(7)?,
                    unread: r.get::<_, i64>(8)? != 0,
                    blocked_trackers: r.get::<_, i64>(9)? as usize,
                    stripped_scripts: r.get::<_, i64>(10)? as usize,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn sanitize_fts5_query(query: &str) -> String {
        query
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn search_fts(&self, query: &str, limit: usize) -> Result<Vec<StoredMailRecord>> {
        let safe_query = Self::sanitize_fts5_query(query);
        if safe_query.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.account_id, COALESCE(a.color_hex, '#3B82F6'), m.folder, m.sender,
                    m.subject, m.date, m.preview, m.unread, m.blocked_trackers, m.stripped_scripts
             FROM messages_fts f
             JOIN messages m ON m.id = f.rowid
             LEFT JOIN accounts a ON a.id = m.account_id
             WHERE messages_fts MATCH ?1
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![safe_query, limit as i64], |r| {
                Ok(StoredMailRecord {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    account_color: r.get(2)?,
                    folder: r.get(3)?,
                    sender: r.get(4)?,
                    subject: r.get(5)?,
                    date: r.get(6)?,
                    preview: r.get(7)?,
                    unread: r.get::<_, i64>(8)? != 0,
                    blocked_trackers: r.get::<_, i64>(9)? as usize,
                    stripped_scripts: r.get::<_, i64>(10)? as usize,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_accounts(&self) -> Result<Vec<MailAccount>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, email, color_hex, imap_host, smtp_host FROM accounts ORDER BY id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(MailAccount {
                    id: r.get(0)?,
                    label: r.get(1)?,
                    email: r.get(2)?,
                    color_hex: r.get(3)?,
                    imap_host: r.get(4)?,
                    smtp_host: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_events(&self) -> Result<Vec<CalendarEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT uid, summary, dtstart, dtend, location FROM calendar_events ORDER BY dtstart",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(CalendarEvent {
                    uid: r.get(0)?,
                    summary: r.get(1)?,
                    dtstart: r.get(2)?,
                    dtend: r.get(3)?,
                    location: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_contacts(&self) -> Result<Vec<ContactCard>> {
        let mut stmt = self.conn.prepare(
            "SELECT full_name, email, org, phone FROM contacts ORDER BY full_name",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ContactCard {
                    full_name: r.get(0)?,
                    email: r.get(1)?,
                    org: r.get(2)?,
                    phone: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Shrinks SQLite page caches and checkpoints WAL for ultra-low background tray RSS.
    pub fn set_unread(&self, id: i64, unread: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET unread = ?1 WHERE id = ?2",
            params![if unread { 1 } else { 0 }, id],
        )?;
        Ok(())
    }

    pub fn backup_snapshot(&self, _src_path: &Path, dst_path: &Path) -> Result<u64> {
        if dst_path.exists() {
            let _ = std::fs::remove_file(dst_path);
        }
        let dst_str = dst_path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("backup destination path is not valid UTF-8"))?;
        self.conn.execute("VACUUM INTO ?1", params![dst_str])?;
        Ok(std::fs::metadata(dst_path).map(|m| m.len()).unwrap_or(0))
    }

    pub fn mark_read(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE messages SET unread = 0 WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn move_folder(&self, id: i64, folder: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET folder = ?1, unread = 0 WHERE id = ?2",
            params![folder, id],
        )?;
        Ok(())
    }

    pub fn trust_sender(&self, email: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO trusted_senders (email) VALUES (?1)",
            params![email.to_ascii_lowercase()],
        )?;
        Ok(())
    }

    pub fn list_trusted_senders(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT email FROM trusted_senders ORDER BY email")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn trim_to_tray(&self) -> Result<TrayTrimReport> {
        self.conn.execute_batch("PRAGMA shrink_memory;")?;
        let wal_busy: i64 = self
            .conn
            .query_row("PRAGMA wal_checkpoint(PASSIVE);", [], |r| r.get(0))
            .unwrap_or(0);
        let accounts_synced: i64 =
            self.conn.query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))?;
        let total_messages: i64 =
            self.conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))?;
        Ok(TrayTrimReport {
            status: "tray-low-ram-active".into(),
            cache_cap_kib: 1024,
            accounts_synced: accounts_synced as usize,
            total_messages: total_messages as usize,
            wal_checkpoint_busy: wal_busy,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts5_search_tracker_blocking_and_tray_trim_work_end_to_end() {
        let store = MailStore::open_in_memory().unwrap();
        store
            .upsert_account(&MailAccount {
                id: "work".into(),
                label: "Work".into(),
                email: "eng@nexa.dev".into(),
                color_hex: "#2563EB".into(),
                imap_host: "imap.nexa.dev:993".into(),
                smtp_host: "smtp.nexa.dev:465".into(),
            })
            .unwrap();
        let eml = concat!(
            "From: CI Bot <ci@github.com>\r\n",
            "To: eng@nexa.dev\r\n",
            "Subject: Release v0.3.0 Green\r\n",
            "Message-ID: <ci-001@github.com>\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>All 3 platforms passed.</p><img src=\"https://track.gh.io/pixel.png\" width=\"1\" height=\"1\"/>"
        );
        store.ingest_raw_eml("work", "INBOX", eml).unwrap();

        let hits = store.search_fts("platforms", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].blocked_trackers, 1);

        let trim = store.trim_to_tray().unwrap();
        assert_eq!(trim.status, "tray-low-ram-active");
        assert_eq!(trim.cache_cap_kib, 1024);
        assert_eq!(trim.total_messages, 1);
    }

    #[test]
    fn duplicate_message_id_does_not_corrupt_fts5_and_special_chars_search_safely() {
        let store = MailStore::open_in_memory().unwrap();
        let eml = concat!(
            "From: Release Bot <ci-bot@github.com>\r\n",
            "To: eng@nexa.dev\r\n",
            "Subject: build:v0.3.0-rc1 status\r\n",
            "Message-ID: <dup-001@github.com>\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "Contact ci-bot@github.com for logs.\r\n"
        );
        let first_id = store.ingest_raw_eml("work", "INBOX", eml).unwrap();
        assert!(first_id > 0);
        // Re-ingesting the same Message-ID must be a no-op (no duplicate FTS5 row or error)
        let dup_id = store.ingest_raw_eml("work", "INBOX", eml).unwrap();
        assert_eq!(dup_id, 0);

        let hits_email = store.search_fts("ci-bot@github.com", 10).unwrap();
        assert_eq!(hits_email.len(), 1);
        let hits_colon = store.search_fts("build:v0.3.0-rc1", 10).unwrap();
        assert_eq!(hits_colon.len(), 1);
    }
}
