//! Mailbox importers for Thunderbird / Apple Mail `mbox`, `Maildir`, and `.eml` directories.

use crate::store::MailStore;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSummary {
    pub format: String,
    pub source: String,
    pub imported_count: usize,
    pub skipped_count: usize,
}

/// Splits a standard RFC 4155 / Thunderbird / Apple Mail `mbox` text into individual RFC 5322 emails,
/// unescaping `>From ` lines cleanly.
pub fn split_mbox_messages(content: &str) -> Vec<String> {
    let mut messages = Vec::new();
    let mut current = String::new();
    let mut in_msg = false;

    for line in content.lines() {
        if line.starts_with("From ") && line.contains(' ') {
            if in_msg && !current.trim().is_empty() {
                messages.push(current.clone());
                current.clear();
            }
            in_msg = true;
            continue;
        }
        if !in_msg {
            // Allow mbox files that omit a leading "From " separator
            in_msg = true;
        }
        if let Some(unescaped) = line.strip_prefix(">From ") {
            current.push_str("From ");
            current.push_str(unescaped);
        } else {
            current.push_str(line);
        }
        current.push_str("\r\n");
    }
    if in_msg && !current.trim().is_empty() {
        messages.push(current);
    }
    messages
}

pub fn import_mbox_file(
    path: &Path,
    store: &MailStore,
    account_id: &str,
    folder: &str,
) -> Result<ImportSummary> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read mbox file {}", path.display()))?;
    let chunks = split_mbox_messages(&raw);
    let mut imported = 0usize;
    let mut skipped = 0usize;
    for msg in &chunks {
        match store.ingest_raw_eml(account_id, folder, msg) {
            Ok(_) => imported += 1,
            Err(_) => skipped += 1,
        }
    }
    Ok(ImportSummary {
        format: "mbox".into(),
        source: path.display().to_string(),
        imported_count: imported,
        skipped_count: skipped,
    })
}

/// Imports a `Maildir` directory (`cur/`, `new/`, or flat `.eml` files) into `MailStore`.
pub fn import_maildir(
    dir: &Path,
    store: &MailStore,
    account_id: &str,
    folder: &str,
) -> Result<ImportSummary> {
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let subdirs = [dir.join("cur"), dir.join("new"), dir.to_path_buf()];
    for sub in subdirs {
        if !sub.is_dir() {
            continue;
        }
        let entries = fs::read_dir(&sub)
            .with_context(|| format!("failed to read maildir {}", sub.display()))?;
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&p) {
                if store.ingest_raw_eml(account_id, folder, &raw).is_ok() {
                    imported += 1;
                } else {
                    skipped += 1;
                }
            } else {
                skipped += 1;
            }
        }
    }
    Ok(ImportSummary {
        format: "maildir".into(),
        source: dir.display().to_string(),
        imported_count: imported,
        skipped_count: skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MailAccount;

    #[test]
    fn imports_multi_message_mbox_with_escaped_from_lines() {
        let mbox = concat!(
            "From alice@example.com Sun Dec 13 10:00:00 2026\n",
            "From: Alice <alice@example.com>\n",
            "To: me@nexa.io\n",
            "Subject: First Imported Mail\n",
            "Message-ID: <mbox-1@example.com>\n\n",
            "Hello!\n>From the engineering team.\n",
            "From bob@example.com Sun Dec 13 11:00:00 2026\n",
            "From: Bob <bob@example.com>\n",
            "To: me@nexa.io\n",
            "Subject: Second Imported Mail\n",
            "Message-ID: <mbox-2@example.com>\n\n",
            "Ready for release.\n"
        );
        let parts = split_mbox_messages(mbox);
        assert_eq!(parts.len(), 2);
        assert!(parts[0].contains("From the engineering team."));

        let store = MailStore::open_in_memory().expect("in-memory store");
        store
            .upsert_account(&MailAccount {
                id: "import".into(),
                label: "Imported".into(),
                email: "me@nexa.io".into(),
                color_hex: "#8B5CF6".into(),
                imap_host: "imap.local:993".into(),
                smtp_host: "smtp.local:465".into(),
            })
            .expect("upsert");
        for p in &parts {
            store.ingest_raw_eml("import", "INBOX", p).expect("ingest");
        }
        let msgs = store.list_messages(10).expect("list");
        assert_eq!(msgs.len(), 2);
    }
}
