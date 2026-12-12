//! The helper's Windows link: DLLs it imports but doesn't use at start are
//! delay-loaded, so they load only if they are called.
//!
//! `shell32.dll` and `ole32.dll` come in through wasmtime's cache
//! (`directories-next` asks `SHGetKnownFolderPath` for a default cache folder,
//! which the helper never needs: it always names its own). Loaded at start,
//! shell32 brings `user32.dll`, whose start-up connects to a window station
//! and a desktop; in an AppContainer inside a job with the desktop walls that
//! fails, and the helper dies before its first instruction with
//! 0xC0000142 (STATUS_DLL_INIT_FAILED). Chromium delay-loads the same DLLs in
//! its sandboxed processes for the same reason. `crypt32.dll` (certificate
//! checks for `fetch`, which runs outside the sandbox) and `userenv.dll`
//! (`sandbox-diag`, the profile folder) are only used by commands that aren't
//! `run`, so they wait too.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || env != "msvc" {
        return;
    }
    for dll in ["shell32.dll", "ole32.dll", "crypt32.dll", "userenv.dll"] {
        println!("cargo:rustc-link-arg-bin=yapfast-plugins=/DELAYLOAD:{dll}");
    }
    // The delay-load helper (__delayLoadHelper2) is the CRT's.
    println!("cargo:rustc-link-arg-bin=yapfast-plugins=delayimp.lib");
}
