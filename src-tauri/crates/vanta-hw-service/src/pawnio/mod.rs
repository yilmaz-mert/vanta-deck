//! PawnIO: a signed driver that runs small signed programs ("modules"), each
//! with a fixed list of what it lets through. Nothing here can reach the
//! hardware past such a module.
//!
//! The modules are read from the folder of the program and handed to the
//! driver only with the exact hash of `pawnio.lock.json`.

pub mod client;
#[allow(unsafe_code, reason = "one of the two places: see Cargo.toml")]
pub mod ffi;
