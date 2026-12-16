//! `\\.\pipe\vanta-deck-hw`: the only way to talk to the running service.

#[allow(unsafe_code, reason = "the other of the two places: see Cargo.toml")]
mod ffi;
pub mod server;
