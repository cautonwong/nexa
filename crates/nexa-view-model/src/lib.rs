#![forbid(unsafe_code)]
//! UI-framework-independent ViewModel crate for Nexa.
//!
//! Shared cleanly across GPUI desktop shells, headless CLI, MCP Apps, and future TUI/Web shells
//! without pulling any graphics or windowing dependencies.

pub mod domain_views;
pub mod inspector;
pub mod live_data;
pub mod mail_suite;
pub mod notifications;
pub mod waveform;

pub use domain_views::*;
pub use inspector::*;
pub use live_data::*;
pub use mail_suite::*;
pub use notifications::*;
pub use waveform::*;
