//! A newer ClawdStage than the one this build pins (`lock`).
//!
//! Every release of ClawdStage carries `clawdstage.json`, which names its
//! files to the byte in the form of our own lock file, and a signature of it.
//! The private key is its developer's; the public one is compiled in
//! (`sidecars/clawdstage.pub`). Whoever could swap the files of a release
//! still could not make us run them.
//!
//! The signature says who wrote it, not that it is what we need: [`read`]
//! takes only the file names we know, from the release of that very version,
//! and the one kind of picture folder the CSP lets in.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

use super::lock::{Lock, newer, number};

pub const NOTE: &str = "clawdstage.json";
pub const NOTE_SIGNATURE: &str = "clawdstage.json.sig";
/// The newest release; GitHub sends us on to it.
pub const NEWEST: &str = "https://github.com/yilmaz-mert/clawdstage/releases/latest/download/";
/// Either of the two is a page of text.
pub const NOTE_LIMIT: usize = 16 * 1024;

/// How this Vanta Deck and ClawdStage talk (`docs/managed-api.md` there). One
/// with another number needs a newer Vanta Deck.
const CONTRACT: u32 = 1;
const KEY: &str = include_str!("../../../sidecars/clawdstage.pub");
const RELEASES: &str = "https://github.com/yilmaz-mert/clawdstage/releases/download/";
const PICTURES: (&str, &str) = ("https://cdn.jsdelivr.net/gh/yilmaz-mert/clawdstage@assets-v", "/assets/v1/");
/// Of one file; the program has about 3 MB.
const FILE_LIMIT: u64 = 32 * 1024 * 1024;

/// Whether the second is a signature of the first; [`signed`], but in tests.
pub type Trust = fn(&[u8], &[u8]) -> bool;

/// A release that was signed and fits, and the two files that say so.
#[derive(Debug, Clone)]
pub struct Release {
    pub lock: Lock,
    pub note: Vec<u8>,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum Found {
    Fits(Box<Release>),
    /// It talks to a newer Vanta Deck.
    NeedsApp { version: String },
}

/// By the key that is compiled in.
pub fn signed(note: &[u8], signature: &[u8]) -> bool {
    signed_by(KEY, note, signature)
}

/// Both in Tauri's form: the text minisign writes, in base64 once more.
fn signed_by(key: &str, note: &[u8], signature: &[u8]) -> bool {
    let text = |base64: &[u8]| String::from_utf8(STANDARD.decode(base64.trim_ascii()).ok()?).ok();
    let key = text(key.as_bytes()).and_then(|key| PublicKey::decode(&key).ok());
    let signature = text(signature).and_then(|signature| Signature::decode(&signature).ok());
    key.zip(signature).is_some_and(|(key, signature)| key.verify(note, &signature, false).is_ok())
}

/// What comes first: the rest of a later contract may look different.
#[derive(Deserialize)]
struct Head {
    contract: u32,
    version: String,
}

/// `ours`: the pinned files, whose names these must have as well.
pub fn read(note: Vec<u8>, signature: Vec<u8>, trust: Trust, ours: &Lock) -> Result<Found, &'static str> {
    if !trust(&note, &signature) {
        return Err("the signature is not ClawdStage's");
    }
    let head: Head = serde_json::from_slice(&note).map_err(|_| "it has no contract or version")?;
    if number(&head.version).is_none() {
        return Err("the version is not x.y.z");
    }
    if head.contract != CONTRACT {
        return Ok(Found::NeedsApp { version: head.version });
    }
    let lock: Lock = serde_json::from_slice(&note).map_err(|_| "a field is missing")?;
    if !lock.downloads().map(|file| &file.name).eq(ours.downloads().map(|file| &file.name)) {
        return Err("the files have other names");
    }
    let release = format!("{RELEASES}v{}/", lock.version);
    for file in lock.downloads() {
        if !file.url.strip_prefix(&release).is_some_and(|name| is_plain(name, b"-_.")) {
            return Err("a file is not from the release of that version");
        }
        if file.size > FILE_LIMIT || file.pin().is_err() {
            return Err("a size or checksum is none");
        }
    }
    let pictures = lock.assets.strip_prefix(PICTURES.0).and_then(|rest| rest.strip_suffix(PICTURES.1));
    if !pictures.is_some_and(|tag| is_plain(tag, b".")) {
        return Err("the pictures are somewhere else");
    }
    Ok(Found::Fits(Box::new(Release { lock, note, signature })))
}

impl Found {
    pub fn version(&self) -> &str {
        match self {
            Self::Fits(release) => &release.lock.version,
            Self::NeedsApp { version } => version,
        }
    }

    /// Whether it is for one who has `current`.
    pub fn is_newer_than(&self, current: &str) -> bool {
        newer(self.version(), current)
    }
}

fn is_plain(name: &str, also: &[u8]) -> bool {
    !name.is_empty() && !name.contains("..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || also.contains(&b))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::error::AppResult;

    /// Written by Tauri's own CLI (`signer sign`), as the release of ClawdStage does it, with a key made for this test.
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDMwMUE1RDczRTkwNkY2ODUKUldTRjlnYnBjMTBhTUpoVkM1WjBnZzJoRm9jR3RjNUlWa3licGFKTS9xRC9EMVZFUmRrZXdKSDAK";
    const TEST_NOTE: &str = r#"{"contract":1,"version":"0.0.9","assets":"https://cdn.jsdelivr.net/gh/yilmaz-mert/clawdstage@assets-v0.3.0/assets/v1/","program":{"name":"clawdstage-cli.exe","url":"https://github.com/yilmaz-mert/clawdstage/releases/download/v0.0.9/clawdstage-cli-x86_64-pc-windows-msvc.exe","sha256":"4f2e536913722fe6845e3a0779c1dd25f8a175f732c69d8c13f272f898fb3d0a","size":3442688},"licences":[{"name":"THIRD-PARTY-LICENSES.txt","url":"https://github.com/yilmaz-mert/clawdstage/releases/download/v0.0.9/THIRD-PARTY-LICENSES.txt","sha256":"4df578976e945033202a3b4f6afd24228b5f5d874138e062accd6cf20e9da0a6","size":130618},{"name":"RUST-STANDARD-LIBRARY-LICENSES.html","url":"https://github.com/yilmaz-mert/clawdstage/releases/download/v0.0.9/RUST-STANDARD-LIBRARY-LICENSES.html","sha256":"78c163fcec50e64bfd85fedb850c273595602fafa2b41f30f75d4e410b80ee83","size":425651}]}"#;
    const TEST_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTRjlnYnBjMTBhTUo2VDJyOWlLcHlnNk9kSXV3ZVlqQzZ5WXIwNEVOaDFQUFUxY3ByT3JYbHdNbmQ2K0k5THNRWktxYjZmdGx2cEdNMnNDYi96eGhmTlJBdHJVL0FJY2dVPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4MjA0NzEwCWZpbGU6Y2xhd2RzdGFnZS5qc29uCXZlcnNpb246MC4wLjkKYWNYVFIyNHRoNEN0V3ZuNTVxWjFNZUNaeEFEcXR4MjcxVUwyNDlkSng1ODhMZHo3NHVLeExYRm9tekxaeWwzdHRLdm9Lb2xDY3plNUFUcnZaYThqRHc9PQo=";

    /// What ClawdStage signed about the version this build pins, to the byte.
    const PINNED_NOTE: &str = r#"{
  "contract": 1,
  "version": "0.0.6",
  "assets": "https://cdn.jsdelivr.net/gh/yilmaz-mert/clawdstage@assets-v0.2.0/assets/v1/",
  "program": {
    "name": "clawdstage-cli.exe",
    "url": "https://github.com/yilmaz-mert/clawdstage/releases/download/v0.0.6/clawdstage-cli-x86_64-pc-windows-msvc.exe",
    "sha256": "dd51f0d2ad63d923382a1019029affddecedfa5cd238d7bb9fd5733aaa4a1f9c",
    "size": 3612672
  },
  "licences": [
    {
      "name": "THIRD-PARTY-LICENSES.txt",
      "url": "https://github.com/yilmaz-mert/clawdstage/releases/download/v0.0.6/THIRD-PARTY-LICENSES.txt",
      "sha256": "4df578976e945033202a3b4f6afd24228b5f5d874138e062accd6cf20e9da0a6",
      "size": 130618
    },
    {
      "name": "RUST-STANDARD-LIBRARY-LICENSES.html",
      "url": "https://github.com/yilmaz-mert/clawdstage/releases/download/v0.0.6/RUST-STANDARD-LIBRARY-LICENSES.html",
      "sha256": "78c163fcec50e64bfd85fedb850c273595602fafa2b41f30f75d4e410b80ee83",
      "size": 425651
    }
  ]
}
"#;
    const PINNED_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTbFZHQ01jd2l6VmI3dThNNnhyTUhuQ0VCS0VuYnRiNnc1Q1ZFb2tzYkFCcXZTZ1hpd2VZZEczR2dBdFdqU2wraHBhcFZUbmpNdzZVclZDSUJtV001cER0eUFMTUtLdlFvPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4MzkzODUwCWZpbGU6Y2xhd2RzdGFnZS5qc29uCXZlcnNpb246MC4wLjYKQ09yOG5NU3Fxc0tIWWYyQkE2RGNxekFqQ25uVm9sWlFIQWhZYzVWOHcrUk1GOUMxcFBrRlRNTi96MlNyNjdFeWtxL1cyVXIxM3Z1dmlhRFdid3ZpRFE9PQo=";

    /// The note of a release of `lock`'s files under another version.
    pub fn note(lock: &Lock, version: &str, contract: u32) -> Vec<u8> {
        let file = |file: &super::super::lock::Download| {
            let name = file.url.rsplit('/').next().unwrap_or_default();
            serde_json::json!({ "name": file.name, "url": format!("{RELEASES}v{version}/{name}"), "sha256": file.sha256, "size": file.size })
        };
        let licences: Vec<_> = lock.licences.iter().map(file).collect();
        serde_json::json!({ "contract": contract, "version": version, "assets": lock.assets, "program": file(&lock.program), "licences": licences, "later": 1 }).to_string().into_bytes()
    }

    #[test]
    fn only_a_note_signed_with_the_key_counts() {
        let signed = |key: &str, note: &str, signature: &str| signed_by(key, note.as_bytes(), signature.as_bytes());
        assert!(signed(TEST_KEY, TEST_NOTE, TEST_SIGNATURE));
        assert!(signed(TEST_KEY, TEST_NOTE, &format!("{TEST_SIGNATURE}\r\n")));
        assert!(!signed(TEST_KEY, &TEST_NOTE.replace("0.0.9", "0.0.8"), TEST_SIGNATURE));
        assert!(!signed(KEY, TEST_NOTE, TEST_SIGNATURE), "another key");
        for none in ["", "x", TEST_KEY] {
            assert!(!signed(TEST_KEY, TEST_NOTE, none), "{none}");
        }
        assert!(!signed("", TEST_NOTE, TEST_SIGNATURE));
    }

    #[test]
    fn the_key_that_is_compiled_in_is_one() {
        let text = STANDARD.decode(KEY.trim()).ok().and_then(|text| String::from_utf8(text).ok());
        assert!(text.is_some_and(|text| PublicKey::decode(&text).is_ok()));
    }

    /// The key that is compiled in is the other half of the one ClawdStage signs
    /// with, and our own lock file says what it signed.
    #[test]
    fn what_clawdstage_really_signed_is_what_we_pin() -> AppResult<()> {
        let ours = Lock::load()?;
        let found = read(PINNED_NOTE.into(), PINNED_SIGNATURE.into(), signed, &ours);
        let Ok(Found::Fits(release)) = found else { return Err(std::io::Error::other(format!("{found:?}")).into()) };
        assert_eq!(format!("{:?}", release.lock), format!("{ours:?}"));
        assert!(!signed(PINNED_NOTE.replace("0.0.6", "0.0.7").as_bytes(), PINNED_SIGNATURE.as_bytes()));
        Ok(())
    }

    #[test]
    fn it_is_read_like_our_own_lock_file() -> AppResult<()> {
        let ours = Lock::load()?;
        let found = read(TEST_NOTE.into(), TEST_SIGNATURE.into(), |note, signature| signed_by(TEST_KEY, note, signature), &ours);
        let Ok(Found::Fits(release)) = found else { return Err(std::io::Error::other(format!("{found:?}")).into()) };
        assert_eq!((release.lock.version.as_str(), release.lock.program.name.as_str()), ("0.0.9", "clawdstage-cli.exe"));
        assert_eq!(release.lock.assets, "https://cdn.jsdelivr.net/gh/yilmaz-mert/clawdstage@assets-v0.3.0/assets/v1/");
        assert!(matches!(read(TEST_NOTE.into(), TEST_SIGNATURE.into(), signed, &ours), Err(why) if why.contains("signature")));
        Ok(())
    }

    #[test]
    fn signed_is_not_enough() -> AppResult<()> {
        let ours = Lock::load()?;
        let read = |note: String| read(note.into_bytes(), Vec::new(), |_, _| true, &ours);
        let good = String::from_utf8(note(&ours, "0.0.9", 1)).unwrap_or_default();
        assert!(matches!(read(good.clone()), Ok(Found::Fits(_))));
        for (from, to) in [
            ("releases/download/v0.0.9/THIRD", "releases/download/v0.0.8/THIRD"),
            ("releases/download/v0.0.9/THIRD", "releases/download/v0.0.9/../THIRD"),
            ("https://github.com/yilmaz-mert/", "https://github.com/somebody/"),
            ("\"name\":\"clawdstage-cli.exe\"", "\"name\":\"..\\\\cmd.exe\""),
            ("clawdstage@assets-v", "other@assets-v"),
            ("/assets/v1/", "/assets/v1"),
            ("assets-v", "assets-v/../"),
            (ours.program.sha256.as_str(), "abc"),
            ("\"version\":\"0.0.9\"", "\"version\":\"0.0.9-rc\""),
            ("\"contract\":1,", ""),
        ] {
            assert!(good.contains(from), "{from}");
            assert!(read(good.replace(from, to)).is_err(), "{from} -> {to}");
        }
        let huge = good.replace(&format!("\"size\":{}", ours.program.size), "\"size\":99999999999");
        assert!(huge != good && read(huge).is_err());
        assert!(matches!(read(r#"{"contract":2,"version":"0.2.0"}"#.into()), Ok(Found::NeedsApp { version }) if version == "0.2.0"));
        Ok(())
    }
}
