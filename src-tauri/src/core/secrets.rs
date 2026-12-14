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
//! # Isolation per app identity
//! The Credential Manager "target" is the app identifier ([`init`], called
//! first thing at startup). The shipped identifier equals the historical fixed
//! name, so existing production secrets keep working; a differently
//! identified build (a verification sandbox, `dev.vantadeck.verify`) reads and
//! writes its own entries and can never see or delete the user's real keys.
//!
//! Credential Manager caps a value at 2,560 bytes; every value stored here is
//! far below that.

use std::sync::OnceLock;

use crate::core::error::AppResult;

/// Credential Manager "target" prefix of the shipped app (and of anything that
/// forgot to call [`init`], e.g. unit tests — which never touch real entries).
const DEFAULT_SERVICE: &str = "dev.vantadeck.app";

static SERVICE: OnceLock<String> = OnceLock::new();

/// Binds every later call to this app identity. Call once, before any secret
/// is read or written; later calls are ignored.
pub fn init(identifier: &str) {
    let _ = SERVICE.set(identifier.to_owned());
}

fn service() -> &'static str {
    SERVICE.get().map_or(DEFAULT_SERVICE, String::as_str)
}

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
        Ok(keyring::Entry::new(service(), self.account())?)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_init_the_shipped_identity_is_used() {
        // Unit tests never call `init`, so this also proves the default
        // stays the historical target the user's existing secrets live under.
        assert_eq!(DEFAULT_SERVICE, "dev.vantadeck.app");
        assert_eq!(service(), DEFAULT_SERVICE);
    }
}
