//! Secrets in Windows Credential Manager — the only place they live.
//!
//! # Interface
//! - [`get`] / [`set`] / [`delete`] take a [`SecretKey`]; there is no
//!   free-form account name, so every secret the app owns is listed here.
//! - Values never leave Rust: no command returns one to the frontend, and
//!   nothing here logs a value. Callers must not either.
//! - Calls are blocking OS calls: use them from `spawn_blocking`.
//!
//! Step 2 stores the SteamGridDB API key; Step 3 adds the Google Drive OAuth
//! tokens as new [`SecretKey`] variants.

use crate::core::error::AppResult;

/// Credential Manager "target" prefix shared by every Vanta Deck secret.
const SERVICE: &str = "dev.vantadeck.app";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKey {
    SteamGridDbApiKey,
}

impl SecretKey {
    fn account(self) -> &'static str {
        match self {
            Self::SteamGridDbApiKey => "steamgriddb-api-key",
        }
    }

    fn entry(self) -> AppResult<keyring::Entry> {
        Ok(keyring::Entry::new(SERVICE, self.account())?)
    }
}

/// The stored value, or `None` when nothing is saved.
pub fn get(key: SecretKey) -> AppResult<Option<String>> {
    match key.entry()?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub fn set(key: SecretKey, value: &str) -> AppResult<()> {
    key.entry()?.set_password(value)?;
    Ok(())
}

/// Removes the secret. Deleting a missing secret is not an error.
pub fn delete(key: SecretKey) -> AppResult<()> {
    match key.entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(err.into()),
    }
}
