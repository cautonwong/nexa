#![forbid(unsafe_code)]
//! UI-framework-independent ViewModel crate for Nexa.
//!
//! Shared cleanly across GPUI desktop shells, headless CLI, MCP Apps, and future TUI/Web shells
//! without pulling any graphics or windowing dependencies.

pub mod a11y_bridge;
pub mod domain_views;
pub mod headless_eyes;
pub mod inspector;
pub mod layout_guards;
pub mod live_data;
pub mod mail_suite;
pub mod notifications;
pub mod virtual_list;
pub mod waveform;

pub use a11y_bridge::*;
pub use domain_views::*;
pub use headless_eyes::*;
pub use inspector::*;
pub use layout_guards::*;
pub use live_data::*;
pub use mail_suite::*;
pub use notifications::*;
pub use virtual_list::*;
pub use waveform::*;
