//! Cross-cutting building blocks shared by every domain module.
//! Nothing in `core` may depend on anything in `modules`.

pub mod app_info;
pub mod appearance;
pub mod clock;
pub mod db;
pub mod error;
pub mod event_bus;
pub mod magnet;
pub mod markup;
pub mod net;
pub mod secrets;
pub mod shell;
pub mod title;
pub mod tray;
