//! Nexa Mail core library — Zero-WebView HTML sanitizer/renderer, RFC 5322/MIME parser,
//! IMAP/SMTP/iCalendar/vCard protocol framing, and 1 MiB-capped SQLite WAL+FTS5 store.

pub mod html_render;
pub mod mime;
pub mod protocols;
pub mod store;
