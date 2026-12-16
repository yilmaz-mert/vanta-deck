//! Delay-loads `WinDivert.dll`: the DLL is looked up at the first driver call,
//! not when the process starts. `--validate-config` and the tests therefore
//! run on a computer that has never seen WinDivert, and a missing DLL is an
//! error we report (`divert::open`) instead of a loader dialog.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if msvc && std::env::var_os("CARGO_FEATURE_SERVICE").is_some() {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:WinDivert.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}
