//! Cross-cutting building blocks shared by every domain module.
//! Nothing in `core` may depend on anything in `modules`.

pub mod app_info;
pub mod error;
pub mod event_bus;
pub mod shell;
pub mod tray;
