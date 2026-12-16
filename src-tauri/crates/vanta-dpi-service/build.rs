//! Delay-loads `WinDivert.dll`: the DLL is looked up at the first driver call,
//! not when the process starts. `--validate-config` and the tests therefore
//! run on a computer that has never seen WinDivert, and a missing DLL is an
//! error we report (`divert::open`) instead of a loader dialog.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:WinDivert.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}
