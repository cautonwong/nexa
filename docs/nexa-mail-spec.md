# Nexa Mail — Full Flectar Mail Parity Specification

> Target Reference: **Flectar Mail** (`flectar/mail`, Rust native zero-WebView Mail + Calendar + Contacts client)
> Implementation License: Clean-room Apache-2.0 inside the `nexa` GPUI platform (`nexa-view-model` + `nexa-gpui` + `apps/nexa-mail`).

## 1. Architecture & Non-Negotiable Invariants
1. **Zero WebView / Zero Email JS**: Email HTML is parsed and rendered exclusively in Rust (`apps/nexa-mail/src/html_render.rs` → `nexa-view-model::MailRenderedBlock` → `nexa-gpui::mail_view`).
2. **Privacy by Default**: Remote images and 1×1 / beacon tracking pixels are blocked by default until the user clicks `Load Once` or `Trust Sender`.
3. **Ultra-Low-RAM Budget**:
   - SQLite WAL + FTS5 strictly capped via `PRAGMA cache_size = -1024` (1 MiB).
   - Minimize-to-tray executes `PRAGMA shrink_memory` + `PRAGMA wal_checkpoint(PASSIVE)` and sheds transient render caches.
   - Windows private working set verified on release builds via `scripts/idle-sample.ps1`.
4. **Workspace Architecture Gates**: Must pass `cargo xtask check-all` (5/5: `check-deps`, `check-resources`, `check-no-unwrap`, `check-feature-map`, `check-manifests`) and compile cleanly under `--features gpui-host` with zero warnings.

## 2. Parity Matrix & Milestones

| Milestone | Scope | Verification Gate |
| :--- | :--- | :--- |
| **M1: Native GPUI UI & UX Parity** | Browser-style persistent tabs, 56px App Rail, Full/Minimal layout toggle, 3-pane Mail (Folders + Color-coded Profiles/Accounts + Threaded Message List + Native HTML Reader + Privacy Shield Banner), Calendar Week Grid + Quick-Add Event, Contacts Master-Detail + Quick-Add Contact, **Real Editable GPUI `InputState` Composer** (`To`, `Subject`, `Body`), **Flectar Keyboard Navigation** (`↑`/`↓`/`j`/`k`/`Home`/`End`/`r`/`s`/`e`/`c`/`t`/`m`/`1-4`), Richer HTML renderer (`<table>`, `<code>`/`<pre>`, `<hr>`, `<blockquote>`, links, blocked images) | `nexa-view-model` + `nexa-gpui --features gpui-host` zero errors/warnings + unit tests |
| **M2: Real TLS Network Sync & Send** | Pure-Rust `rustls` (`ring` + `rustls-native-certs`, zero OpenSSL) IMAPS (:993) sync (`LOGIN`, `SELECT`, `FETCH`), SMTPS (:465) send (`EHLO`, `AUTH PLAIN`, `MAIL FROM`, `RCPT TO`, `DATA`), plus CalDAV/CardDAV/JMAP protocol framing | Loopback & protocol unit tests + CLI `--imap-sync` / `--smtp-send` / `--probe-imap` / `--probe-smtp` |
| **M3: OpenPGP/MIME & Mailbox Importers** | GnuPG 2.x (`gpg`) subprocess bridge (`--version`, `--clearsign`, `--verify`, `--encrypt --armor`) with graceful fallback; standard `mbox` (Thunderbird/Apple Mail) and `Maildir` bulk importers into SQLite FTS5 | Unit tests for `mbox` multi-message split, `Maildir` ingestion, and `gpg` availability/parse |
| **M4: Full SQLite Persistence & Tray Shrink** | Persist `starred`, `unread`, `folder`, `thread_id`, `html_raw`, `attachments_json`, `trusted_senders` in SQLite; every UI mutation survives restart; tray memory shrink controller | End-to-end SQLite roundtrip & restart persistence unit tests |

## 3. Keyboard Shortcuts Contract (Flectar Mail Parity)
- `j` / `ArrowDown`: Select next visible message
- `k` / `ArrowUp`: Select previous visible message
- `Home` / `End`: Jump to first / last visible message
- `c`: Open Native Composer (`New Message` tab)
- `r`: Reply to selected message
- `s`: Toggle Star on selected message
- `e`: Archive selected message
- `t`: Toggle Conversation Threading (`Threads` / `Single`)
- `m`: Toggle Layout (`Full` / `Minimal`)
- `1` / `2` / `3` / `4`: Switch surface (`Mail` / `Calendar` / `Contacts` / `Settings`)
