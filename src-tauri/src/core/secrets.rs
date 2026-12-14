//! Secrets in Windows Credential Manager — the only place they live.
//!
//! # Interface
//! - [`get`] / [`set`] / [`delete`] take a [`SecretKey`]; there is no
//!   free-form account name, so every secret the app owns is listed here.
//! - Values never leave Rust: no command returns one to the frontend, and
//!   nothing here logs a value. Callers must not either.
//! - Calls are blocking OS calls: use them from `spawn_blocking`.
//!
//! Step 2 stores the SteamGridDB API key; Step 3 the user's own Google OAuth
//! client (id + secret) and the tokens it was granted. Nothing OAuth-related
//! is ever written to SQLite, JSON stores or logs.
//!
//! Credential Manager caps a value at 2,560 bytes; every value stored here is
//! far below that.

use crate::core::error::AppResult;

/// Credential Manager "target" prefix shared by every Vanta Deck secret.
const SERVICE: &str = "dev.vantadeck.app";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKey {
    SteamGridDbApiKey,
    /// The user's Google Cloud "Desktop app" OAuth client id.
    GoogleClientId,
    /// The matching client secret (Desktop clients still send one).
    GoogleClientSecret,
    /// Long-lived; exchanged for access tokens.
    GoogleRefreshToken,
    /// JSON `{ token, expiresAt }` — short-lived, cached so a restart does not
    /// need a refresh round-trip.
    GoogleAccessToken,
    /// The user's own Torznab indexer (Prowlarr / Jackett) API key (Step 3.7).
    IndexerApiKey,
}

impl SecretKey {
    fn account(self) -> &'static str {
        match self {
            Self::SteamGridDbApiKey => "steamgriddb-api-key",
            Self::IndexerApiKey => "indexer-api-key",
            Self::GoogleClientId => "google-oauth-client-id",
            Self::GoogleClientSecret => "google-oauth-client-secret",
            Self::GoogleRefreshToken => "google-oauth-refresh-token",
            Self::GoogleAccessToken => "google-oauth-access-token",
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
