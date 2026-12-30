//! The signed note of a release of fitgirl-sync (`docs/contract.md` of its
//! repository): the files of that version, to the byte. The public half of
//! its developer's key is compiled in (`sidecars/fitgirl-sync.pub`).

use serde::Deserialize;

use crate::core::signed_release::{Download, Trust, belong_to, newer, number, signed_by};

pub const NOTE: &str = "fitgirl-sync.json";
pub const NOTE_SIGNATURE: &str = "fitgirl-sync.json.sig";
/// The newest release; GitHub sends us on to it.
pub const NEWEST: &str = "https://github.com/yilmaz-mert/fitgirl-sync/releases/latest/download/";
pub const PROGRAM: &str = "fitgirl-sync.exe";
/// Its own licence: the releases carry only those of what is inside it.
pub const LICENCE: (&str, &str) = ("LICENSE.txt", include_str!("../../../../sidecars/fitgirl-sync.LICENSE.txt"));
pub const LICENCES: [&str; 2] = ["THIRD-PARTY-LICENSES.txt", "RUST-STANDARD-LIBRARY-LICENSES.html"];

/// How this Vanta Deck and the tool talk. One with another number needs a newer Vanta Deck.
const CONTRACT: u32 = 1;
/// The first one that says which of a post's torrents is the game, and how far it is.
const OLDEST: &str = "0.3.0";
const KEY: &str = include_str!("../../../../sidecars/fitgirl-sync.pub");
const RELEASES: &str = "https://github.com/yilmaz-mert/fitgirl-sync/releases/download/";

/// A release that was signed and fits, and the two files that say so.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    /// The program last: with it the version counts as installed.
    pub files: Vec<Download>,
    pub note: Vec<u8>,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum Found {
    Fits(Release),
    /// It talks to a newer Vanta Deck.
    NeedsApp { version: String },
}

/// By the key that is compiled in.
pub fn signed(note: &[u8], signature: &[u8]) -> bool {
    signed_by(KEY, note, signature)
}

/// What comes first: the rest of a later contract may look different.
#[derive(Deserialize)]
struct Head {
    contract: u32,
    version: String,
}

#[derive(Deserialize)]
struct Files {
    program: Download,
    licences: Vec<Download>,
}

/// `trust` is [`signed`], but in tests.
pub fn read(note: Vec<u8>, signature: Vec<u8>, trust: Trust) -> Result<Found, &'static str> {
    if !trust(&note, &signature) {
        return Err("the signature is not fitgirl-sync's");
    }
    let head: Head = serde_json::from_slice(&note).map_err(|_| "it has no contract or version")?;
    if number(&head.version).is_none() {
        return Err("the version is not x.y.z");
    }
    if head.contract != CONTRACT {
        return Ok(Found::NeedsApp { version: head.version });
    }
    if newer(OLDEST, &head.version) {
        return Err("it is older than what we can use");
    }
    let Files { program, licences } = serde_json::from_slice(&note).map_err(|_| "a field is missing")?;
    let files: Vec<Download> = licences.into_iter().chain([program]).collect();
    if !files.iter().map(|file| file.name.as_str()).eq(LICENCES.into_iter().chain([PROGRAM])) {
        return Err("the files have other names");
    }
    belong_to(&files, RELEASES, &head.version)?;
    Ok(Found::Fits(Release { version: head.version, files, note, signature }))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::setup_files::sha256_hex;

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

    /// `signed` is the signature of everything in the tests.
    pub fn trusting(_: &[u8], signature: &[u8]) -> bool {
        signature == b"signed"
    }

    /// A release whose three files are these bytes.
    pub fn note(version: &str, contract: u32, program: &[u8]) -> Vec<u8> {
        let file = |name: &str, bytes: &[u8]| serde_json::json!({ "name": name, "url": format!("{RELEASES}v{version}/{name}"), "sha256": sha256_hex(bytes), "size": bytes.len() });
        let licences = LICENCES.map(|name| file(name, name.as_bytes()));
        serde_json::json!({ "contract": contract, "version": version, "program": file(PROGRAM, program), "licences": licences, "later": 1 }).to_string().into_bytes()
    }

    #[test]
    fn what_was_really_signed_is_read_and_nothing_else() -> AppResult<()> {
        let found = read(REAL_NOTE.into(), REAL_SIGNATURE.into(), signed);
        let Ok(Found::Fits(release)) = found else { return Err(std::io::Error::other(format!("{found:?}")).into()) };
        assert_eq!((release.version.as_str(), release.files.last().map(|file| file.size)), ("0.3.0", Some(6_843_392)));
        assert!(read(REAL_NOTE.replace("0.3.0", "0.3.1").into(), REAL_SIGNATURE.into(), signed).is_err());
        assert!(read(note("0.3.1", 1, b"x"), b"signed".to_vec(), signed).is_err());
        assert!(LICENCE.1.starts_with("MIT License"));
        Ok(())
    }

    #[test]
    fn signed_is_not_enough() {
        let read = |note: String| read(note.into_bytes(), b"signed".to_vec(), trusting);
        let good = String::from_utf8(note("0.4.0", 1, b"program")).unwrap_or_default();
        assert!(matches!(read(good.clone()), Ok(Found::Fits(_))));
        for (from, to) in [
            ("download/v0.4.0/fitgirl", "download/v0.3.0/fitgirl"),
            ("download/v0.4.0/fitgirl", "download/v0.4.0/../fitgirl"),
            ("https://github.com/yilmaz-mert/", "https://github.com/somebody/"),
            ("\"name\":\"fitgirl-sync.exe\"", "\"name\":\"..\\\\cmd.exe\""),
            ("\"version\":\"0.4.0\"", "\"version\":\"0.4.0-rc\""),
            ("\"contract\":1,", ""),
            ("\"size\":7", "\"size\":99999999999"),
        ] {
            assert!(good.contains(from), "{from}");
            assert!(read(good.replace(from, to)).is_err(), "{from} -> {to}");
        }
        assert!(read(good.replace("0.4.0", "0.2.0")).is_err(), "too old for us");
        assert!(matches!(read(r#"{"contract":2,"version":"1.0.0"}"#.into()), Ok(Found::NeedsApp { version }) if version == "1.0.0"));
    }
}
