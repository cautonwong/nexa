//! Nexa Mail core library — Zero-WebView HTML sanitizer/renderer, RFC 5322/MIME parser,
//! pure-Rust TLS IMAPS/SMTPS + OAuth2 PKCE/XOAUTH2 + CalDAV/CardDAV/JMAP, GnuPG OpenPGP bridge,
//! mbox/Maildir importers, and 1 MiB-capped SQLite WAL+FTS5 store.

pub mod html_render;
pub mod importer;
pub mod mime;
pub mod oauth_jmap;
pub mod pgp;
pub mod protocols;
pub mod store;
pub mod tls_net;
pub mod tray;
pub mod app;
pub use app::run_with_args;
