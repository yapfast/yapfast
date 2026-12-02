//! The helper's OS sandbox, applied in a process of its own through
//! `yapfast-plugins sandbox-check`, since a sandbox can't be lifted from the
//! test runner again.
//!
//! On Linux the helper confines itself, so the check started plainly shows the
//! whole sandbox. On Windows the strong walls (the AppContainer, the
//! job) are the parent's, so a plain start shows only what the helper does to
//! itself; the whole thing is tested from the parent's crate
//! (`yapfast-plugins`' `tests/sandbox_windows.rs`), which starts this same
//! check through the real launch.

#![cfg(any(target_os = "linux", windows))]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

fn check() -> (BTreeMap<String, String>, Vec<String>) {
    let store = tempfile::tempdir().expect("a store");
    std::fs::write(store.path().join("plugin.wasm"), b"\0asm").expect("a module");
    let cache = tempfile::tempdir().expect("a cache");
    let outside = tempfile::tempdir().expect("somewhere else");
    let secret = outside.path().join("token");
    std::fs::write(&secret, b"secret").expect("a secret");
    check_with(store.path(), cache.path(), &secret)
}

fn check_with(
    store: &Path,
    cache: &Path,
    secret: &Path,
) -> (BTreeMap<String, String>, Vec<String>) {
    let output = Command::new(env!("CARGO_BIN_EXE_yapfast-plugins"))
        .arg("sandbox-check")
        .arg(store)
        .arg(cache)
        .arg(secret)
        .output()
        .expect("the helper runs");
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("text");
    let mut values = BTreeMap::new();
    let mut missing = Vec::new();
    for line in text.lines() {
        let (key, value) = line.split_once('=').expect("key=value");
        if key == "missing" {
            missing.push(value.to_owned());
        } else {
            values.insert(key.to_owned(), value.to_owned());
        }
    }
    (values, missing)
}

#[test]
fn the_sandbox_keeps_the_store_and_cache_and_nothing_else() {
    let (values, missing) = check();
    let applied = &values["applied"];
    // The store and the cache stay reachable whatever applied, and so does
    // starting a thread: the pipe and the workers need one.
    assert_eq!(values["read_store"], "true", "{values:?} {missing:?}");
    assert_eq!(values["write_cache"], "true", "{values:?} {missing:?}");
    assert_eq!(values["thread"], "true", "{values:?} {missing:?}");
    if cfg!(target_os = "linux") {
        if applied.contains("landlock") {
            assert_eq!(
                values["read_outside"], "false",
                "a file outside the store was read"
            );
        } else {
            eprintln!("Landlock is unavailable here: {missing:?}");
        }
        if applied.contains("seccomp") {
            assert_eq!(values["socket"], "false", "a socket was opened");
            assert_eq!(values["exec"], "false", "a program was started");
        } else {
            eprintln!("seccomp is unavailable here: {missing:?}");
        }
    }
    if cfg!(windows) {
        // Started plainly, the helper is outside the parent's job and
        // AppContainer and says so; what it does to itself must hold.
        assert!(
            missing
                .iter()
                .any(|line| line.contains("outside a job object")),
            "{missing:?}"
        );
        assert!(
            missing
                .iter()
                .any(|line| line.contains("outside an AppContainer")),
            "{missing:?}"
        );
        for part in ["low integrity", "no privileges", "no child processes"] {
            assert!(
                applied.contains(part),
                "{part} missing from {applied}: {missing:?}"
            );
        }
        assert_eq!(
            values["exec"], "false",
            "a program was started despite the child process policy"
        );
        // Low integrity can still read: the AppContainer is what refuses that.
        assert_eq!(values["read_outside"], "true");
    }
}

/// The helper's own steps (Low integrity, privileges removed but bypass
/// traverse checking) with the store directly under `C:\`, as a tester's
/// `--data-dir C:\yapfast-test`: the store must still read. The cache there
/// can't be labelled by a helper run by hand (no `WRITE_OWNER` under `C:\` for
/// a person who isn't elevated; Yapfast makes it labelled before it starts the
/// helper), so a cache it can't write must say so. Run with `--ignored` from a
/// terminal that is not elevated.
#[cfg(windows)]
#[test]
#[ignore = "makes a folder directly under C:\\"]
fn under_the_drive_root_the_store_still_reads_at_low() {
    let root =
        std::path::PathBuf::from(format!("C:\\yapfast-sandbox-plain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let store = root.join("plugins").join("store");
    let cache = root.join("plugins").join("cache");
    std::fs::create_dir_all(&store).expect("a store under C:\\");
    std::fs::create_dir_all(&cache).expect("a cache under C:\\");
    std::fs::write(store.join("plugin.wasm"), b"\0asm").expect("a module");
    std::fs::write(store.join(".canary"), b"yapfast canary\n").expect("a canary");
    let secret = root.join("token");
    std::fs::write(&secret, b"secret").expect("a secret");
    let (values, missing) = check_with(&store, &cache, &secret);
    let _ = std::fs::remove_dir_all(&root);
    eprintln!("{values:?}\n{missing:?}");
    let applied = &values["applied"];
    for part in [
        "low integrity",
        "no privileges but bypass traverse checking",
    ] {
        assert!(
            applied.contains(part),
            "{part} missing from {applied}: {missing:?}"
        );
    }
    assert_eq!(values["read_store"], "true", "{values:?} {missing:?}");
    if values["write_cache"] != "true" {
        assert!(
            missing.iter().any(|line| line.contains("compile cache")),
            "an unwritable cache must be named: {missing:?}"
        );
    }
}
