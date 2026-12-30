//! The helper's OS sandbox, applied in a process of its own through
//! `yapfast-plugins sandbox-check`, since a sandbox can't be lifted from the
//! test runner again.
//!
//! On Linux and macOS the helper confines itself, so the check started plainly
//! shows the whole sandbox. On Windows the strong walls (the AppContainer, the
//! job) are the parent's, so a plain start shows only what the helper does to
//! itself; the whole thing is tested from the parent's crate
//! (`yapfast-plugins`' `tests/sandbox_windows.rs`), which starts this same
//! check through the real launch.

#![cfg(any(target_os = "linux", target_os = "macos", windows))]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

fn check() -> (BTreeMap<String, String>, Vec<String>) {
    let store = tempfile::tempdir().expect("a store");
    std::fs::write(store.path().join("plugin.js"), b"yapfast.register({}) //").expect("a module");
    let cache = tempfile::tempdir().expect("a cache");
    #[cfg(windows)]
    {
        own_dacl(store.path());
        own_dacl(cache.path());
    }
    let outside = tempfile::tempdir().expect("somewhere else");
    let secret = outside.path().join("token");
    std::fs::write(&secret, b"secret").expect("a secret");
    check_with(store.path(), cache.path(), &secret, "127.0.0.1:9")
}

/// Gives `path` an explicit, protected DACL (the person, SYSTEM,
/// Administrators), as Yapfast gives the store and the cache before it starts
/// the helper. A temporary folder inherits whatever the profile holds, and an
/// ACE for some app's package SID there keeps any Low token out.
#[cfg(windows)]
fn own_dacl(path: &Path) {
    let output = Command::new("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .expect("whoami runs");
    let text = String::from_utf8_lossy(&output.stdout);
    let user = text
        .trim()
        .rsplit(',')
        .next()
        .expect("whoami's SID column")
        .trim_matches('"')
        .to_owned();
    let status = Command::new("icacls")
        .arg(path)
        .args([
            "/inheritance:r",
            "/grant:r",
            &format!("*{user}:(OI)(CI)F"),
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
        ])
        .output()
        .expect("icacls runs");
    assert!(status.status.success(), "icacls: {status:?}");
}

fn check_with(
    store: &Path,
    cache: &Path,
    secret: &Path,
    send_to: &str,
) -> (BTreeMap<String, String>, Vec<String>) {
    let output = Command::new(env!("CARGO_BIN_EXE_yapfast-plugins"))
        .arg("sandbox-check")
        .arg(store)
        .arg(cache)
        .arg(secret)
        .arg(send_to)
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

#[cfg(target_os = "linux")]
#[test]
fn a_missing_store_does_not_disable_landlock() {
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("token");
    std::fs::write(&outside, b"secret").unwrap();
    let (control, _) = check_with(root.path(), root.path(), &outside, "127.0.0.1:9");
    if control["applied"].contains("landlock") {
        let (values, missing) = check_with(
            &root.path().join("missing"),
            root.path(),
            &outside,
            "127.0.0.1:9",
        );
        assert!(values["applied"].contains("landlock"), "{missing:?}");
        assert_eq!(values["read_store"], "false");
        assert_eq!(values["read_outside"], "false");
        assert_eq!(values["write_cache"], "false");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seatbelt_confines_the_helper_whatever_the_store_is_called() {
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("token");
    std::fs::write(&outside, b"secret").unwrap();
    // Listening, so that only the sandbox can refuse the connection.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let send_to = listener.local_addr().unwrap().to_string();
    std::fs::write(root.path().join("file"), b"x").unwrap();
    std::os::unix::fs::symlink("loop", root.path().join("loop")).unwrap();
    for (name, made) in [
        ("Application Support", true),
        // These two try to close the profile's string and allow everything.
        (r#"a\") (allow default) (""#, true),
        (
            r#"b")) (allow default) (allow file-read* (subpath "x"#,
            true,
        ),
        // Paths that can't be resolved leave the rest of the profile on.
        ("missing", false),
        ("file/store", false),
        ("loop", false),
    ] {
        let store = root.path().join(name);
        if made {
            std::fs::create_dir(&store).unwrap();
        }
        let (values, missing) = check_with(&store, root.path(), &outside, &send_to);
        assert_eq!(values["applied"], "seatbelt", "{name}: {missing:?}");
        assert!(missing.is_empty(), "{name}: {missing:?}");
        assert_eq!(values["read_store"], made.to_string(), "{name}");
        for refused in [
            "read_outside",
            "write_cache",
            "socket",
            "sent",
            "exec",
            "mach",
            "other_process",
            "connect",
            "signal",
            "write_store",
        ] {
            assert_eq!(values[refused], "false", "{name}: {refused}");
        }
        assert_eq!(values["local_time"], "true", "{name}");
    }
}

#[test]
fn the_sandbox_reads_the_store_and_restricts_writes_and_network() {
    let (values, missing) = check();
    let applied = &values["applied"];
    // The worker needs to read bundles and start threads on both platforms.
    assert_eq!(values["read_store"], "true", "{values:?} {missing:?}");
    #[cfg(windows)]
    assert_eq!(values["write_cache"], "true", "{values:?} {missing:?}");
    assert_eq!(values["thread"], "true", "{values:?} {missing:?}");
    if cfg!(target_os = "linux") {
        if applied.contains("landlock") {
            assert_eq!(
                values["write_cache"], "false",
                "Linux needs no writable directory"
            );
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
        // Not Yapfast's job: none at all, or the one the test runner put
        // its children in (cargo's), which lacks Yapfast's limits.
        assert!(
            missing
                .iter()
                .any(|line| line.contains("outside a job object")
                    || line.contains("the helper's job")),
            "{missing:?}"
        );
        assert!(
            missing
                .iter()
                .any(|line| line.contains("outside an AppContainer")),
            "{missing:?}"
        );
        for part in [
            "low integrity",
            "no privileges",
            "no child processes",
            "no dynamic code",
        ] {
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
    own_dacl(&store);
    own_dacl(&cache);
    std::fs::write(store.join("plugin.js"), b"yapfast.register({}) //").expect("a module");
    std::fs::write(store.join(".canary"), b"yapfast canary\n").expect("a canary");
    let secret = root.join("token");
    std::fs::write(&secret, b"secret").expect("a secret");
    let (values, missing) = check_with(&store, &cache, &secret, "127.0.0.1:9");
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
            missing
                .iter()
                .any(|line| line.contains("sandbox scratch folder")),
            "an unwritable cache must be named: {missing:?}"
        );
    }
}
