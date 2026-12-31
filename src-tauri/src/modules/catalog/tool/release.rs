//! What a release of fitgirl-sync is (`docs/contract.md` of its repository).
//! The public half of its developer's key is compiled in
//! (`sidecars/fitgirl-sync.pub`); the rest is `core::released_program`.

use crate::core::released_program::Spec;

pub static SPEC: Spec = Spec {
    label: "fitgirl-sync",
    key: include_str!("../../../../sidecars/fitgirl-sync.pub"),
    note: "fitgirl-sync.json",
    newest: "https://github.com/yilmaz-mert/fitgirl-sync/releases/latest/download/",
    releases: "https://github.com/yilmaz-mert/fitgirl-sync/releases/download/",
    program: "fitgirl-sync.exe",
    licence: ("LICENSE.txt", include_str!("../../../../sidecars/fitgirl-sync.LICENSE.txt")),
    licences: &["THIRD-PARTY-LICENSES.txt", "RUST-STANDARD-LIBRARY-LICENSES.html"],
    contract: 1,
    // The first one that says which of a post's torrents is the game, and how far it is.
    oldest: "0.3.0",
};

/// By the key that is compiled in.
pub fn signed(note: &[u8], signature: &[u8]) -> bool {
    SPEC.signed(note, signature)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::released_program::{Found, read, tests};

    /// What fitgirl-sync signed about version 0.3.0, to the byte.
    const REAL_NOTE: &str = r#"{
  "contract": 1,
  "version": "0.3.0",
  "program": {
    "name": "fitgirl-sync.exe",
    "url": "https://github.com/yilmaz-mert/fitgirl-sync/releases/download/v0.3.0/fitgirl-sync-x86_64-pc-windows-msvc.exe",
    "sha256": "e6ce541598080cd8ece0ff595cd2962b4365dee3c3ae0e30e4498a3cf9f91240",
    "size": 6843392
  },
  "licences": [
    {
      "name": "THIRD-PARTY-LICENSES.txt",
      "url": "https://github.com/yilmaz-mert/fitgirl-sync/releases/download/v0.3.0/THIRD-PARTY-LICENSES.txt",
      "sha256": "5cd4473505bf01ee072ff16e5333b443cf29a8c5409fd4b3fdddf732f0b919ed",
      "size": 201316
    },
    {
      "name": "RUST-STANDARD-LIBRARY-LICENSES.html",
      "url": "https://github.com/yilmaz-mert/fitgirl-sync/releases/download/v0.3.0/RUST-STANDARD-LIBRARY-LICENSES.html",
      "sha256": "78c163fcec50e64bfd85fedb850c273595602fafa2b41f30f75d4e410b80ee83",
      "size": 425651
    }
  ]
}
"#;
    const REAL_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSYm42NUlUTnRjVmc2YmZweExzUHpQS3NiMmxQR1FDNk1DNngwQ1hTWURFd2p5QkZXQ2UvZ0dQc0JFOHZqT2RJT1c5S0tWUzNGZlZwYitUMW9EWGp1aTVLd1g1MHMwK2dzPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4NjU3MDQ4CWZpbGU6Zml0Z2lybC1zeW5jLmpzb24JdmVyc2lvbjowLjMuMAp6bUVVSGJvQk5qRWwxNE5ucXhEZ21mSW5CV3JnZE9zL1pKK1BnUkxlVjRDNDFpRmdLNTg1V3ZURW5PMFR1dzE5dnlSWW01QzlQZ01EUEJVWmFGMHNEdz09Cg==";

    pub fn note(version: &str, contract: u32, program: &[u8]) -> Vec<u8> {
        tests::note(&SPEC, version, contract, program)
    }

    #[test]
    fn what_was_really_signed_is_read_and_nothing_else() -> AppResult<()> {
        let found = read(&SPEC, REAL_NOTE.into(), REAL_SIGNATURE.into(), signed);
        let Ok(Found::Fits(release)) = found else { return Err(std::io::Error::other(format!("{found:?}")).into()) };
        assert_eq!((release.version.as_str(), release.files.last().map(|file| file.size)), ("0.3.0", Some(6_843_392)));
        assert!(read(&SPEC, REAL_NOTE.replace("0.3.0", "0.3.1").into(), REAL_SIGNATURE.into(), signed).is_err());
        assert!(read(&SPEC, note("0.3.1", 1, b"x"), b"signed".to_vec(), signed).is_err());
        assert!(SPEC.licence.1.starts_with("MIT License"));
        Ok(())
    }
}
