//! Vanta Deck's own DPI engine. This library is the whole behaviour of the
//! service *except* the driver: it never loads WinDivert, never needs an
//! administrator and is what `cargo test` runs.
//!
//! One packet's way through it: [`pump`] receives it from a
//! [`pump::PacketPort`] (the binary's WinDivert adapter, or a fake in tests)
//! → [`engine::Engine::process`] answers pass / replace / drop → the pump
//! sends. Around it, [`runtime`] keeps the config, the learned list and
//! `status.json` in step with the disk, and [`supervisor`] swaps the capture
//! session when the kernel filter has to change.
//!
//! Vanta Deck links this library too (without the `service` feature): what it
//! writes to and reads from the service's folder is the same code.

pub mod auto_list;
pub mod bounded_map;
pub mod config;
pub mod detector;
pub mod domains;
pub mod engine;
pub mod error;
pub mod filter;
pub mod packet;
pub mod profiles;
pub mod pump;
pub mod runtime;
pub mod strategy;
pub mod supervisor;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
