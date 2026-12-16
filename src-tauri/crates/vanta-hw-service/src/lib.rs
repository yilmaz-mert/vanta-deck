//! Vanta Deck's own hardware telemetry and fan control. This library is the
//! whole behaviour of the service *except* the driver: it never opens PawnIO,
//! never needs an administrator and is what `cargo test` runs.
//!
//! Once a second: a [`backend::HardwareBackend`] (the binary's PawnIO adapter,
//! or [`backend::mock::MockBackend`] in tests) answers with
//! [`model::Readings`] → [`engine::Engine::tick`] decides what every fan
//! should do → [`runtime::Runtime`] makes the backend do it, after the BIOS's
//! own registers were saved ([`failsafe`]). However the runtime ends, every
//! fan is the BIOS's again.
//!
//! The register arithmetic ([`superio`], [`cpu`]) is written against a small
//! port trait, so that too is tested without hardware.
//!
//! Vanta Deck links this library with only the `driverless` feature: the same
//! types, profiles and protocol on both sides of the pipe, and no driver code.

#![forbid(unsafe_code)]

pub mod backend;
pub mod config;
pub mod cpu;
#[cfg(feature = "driverless")]
pub mod driverless;
pub mod engine;
pub mod error;
pub mod failsafe;
pub mod files;
pub mod model;
pub mod pins;
pub mod profiles;
pub mod protocol;
pub mod runtime;
pub mod storage;
pub mod superio;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
