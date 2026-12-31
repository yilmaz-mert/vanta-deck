//! Whose program Emaki is. As long as `sidecars/emaki.pub` is empty there are
//! no releases of it, and nothing is trusted or downloaded.

use crate::core::released_program::Spec;

pub static SPEC: Spec = Spec {
    label: "Emaki",
    key: include_str!("../../../../sidecars/emaki.pub"),
    note: "emaki.json",
    newest: "https://github.com/yilmaz-mert/emaki/releases/latest/download/",
    releases: "https://github.com/yilmaz-mert/emaki/releases/download/",
    program: "emaki.exe",
    licence: ("LICENSE.txt", include_str!("../../../../sidecars/emaki.LICENSE.txt")),
    licences: &["THIRD-PARTY-LICENSES.txt", "RUST-STANDARD-LIBRARY-LICENSES.html"],
    contract: super::contract::CONTRACT,
    oldest: "0.1.0",
};

/// By the key that is compiled in.
pub fn signed(note: &[u8], signature: &[u8]) -> bool {
    SPEC.signed(note, signature)
}

/// A build of Emaki on this computer, in debug builds of Vanta Deck only:
/// `VANTA_EMAKI`, or the repository beside this one.
#[cfg(debug_assertions)]
pub fn local_build() -> Option<std::path::PathBuf> {
    let beside = || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).map(|projects| projects.join("emaki/target/release/emaki.exe"));
    std::env::var_os("VANTA_EMAKI").map(std::path::PathBuf::from).or_else(beside).filter(|path| path.is_file())
}
