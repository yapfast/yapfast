//! The walls Yapfast builds around the helper on Windows, tested through the
//! real launch: `yapfast-plugins sandbox-check` is started the way `run` is
//! (AppContainer, job object, inherited pipes), and what it prints says what
//! the process could still reach.
//!
//! The helper binary is another crate's, so the test needs `YAPFAST_PLUGINS`
//! to name a built `yapfast-plugins.exe` (as `cargo build -p
//! yapfast-plugin-host` leaves it in the target folder). Without it the test
//! says so and passes, so a plain `cargo test` on Windows isn't red for want
//! of a path.

#![cfg(windows)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;

use yapfast_plugins::spawn::{self, Confine, Stderr};

fn helper() -> Option<PathBuf> {
    let program = PathBuf::from(std::env::var_os("YAPFAST_PLUGINS")?);
    program.is_file().then_some(program)
}

#[test]
fn the_launched_helper_is_in_an_appcontainer_and_a_job() {
    let Some(program) = helper() else {
        eprintln!("YAPFAST_PLUGINS is not set; the Windows launch is not tested here");
        return;
    };
    let folder = tempfile::tempdir().expect("a folder");
    let confine = Confine {
        store: folder.path().join("store"),
        cache: folder.path().join("cache"),
        memory_bytes: 512 << 20,
    };
    std::fs::create_dir_all(&confine.store).unwrap();
    std::fs::create_dir_all(&confine.cache).unwrap();
    std::fs::write(confine.store.join("plugin.wasm"), b"\0asm").unwrap();
    let outside = folder.path().join("token");
    std::fs::write(&outside, b"secret").unwrap();
    let arguments: Vec<OsString> = [
        OsString::from("sandbox-check"),
        confine.store.clone().into_os_string(),
        confine.cache.clone().into_os_string(),
        outside.clone().into_os_string(),
    ]
    .to_vec();
    let mut helper = spawn::launch(
        &program,
        &arguments,
        &spawn::environment(),
        Stderr::Inherit,
        &confine,
    )
    .expect("the helper launches");
    drop(helper.stdin);
    let mut text = String::new();
    helper
        .stdout
        .read_to_string(&mut text)
        .expect("the helper's report");
    let status = helper.child.wait().expect("it ends");
    assert!(status.success(), "{status:?}\n{text}");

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
    let applied = &values["applied"];
    eprintln!("applied: {applied}\nmissing: {missing:?}");
    // The parent's walls, as the helper read them back from the kernel.
    for part in [
        "job",
        "one process",
        "job memory 768 MiB",
        "no desktop",
        "appcontainer",
        "no privileges",
        "no child processes",
    ] {
        assert!(
            applied.contains(part),
            "{part} missing from {applied}: {missing:?}"
        );
    }
    assert!(missing.is_empty(), "{missing:?}");
    // What they stop, and what they must not.
    assert_eq!(values["read_store"], "true", "{values:?}");
    assert_eq!(values["write_cache"], "true", "{values:?}");
    assert_eq!(values["thread"], "true", "{values:?}");
    assert_eq!(
        values["read_outside"], "false",
        "a file outside the store was read: {values:?}"
    );
    assert_eq!(values["exec"], "false", "a program was started: {values:?}");
    assert_eq!(
        values["sent"], "false",
        "a datagram left the helper: {values:?}"
    );
}

/// The job ends the helper when the handle closes: a Yapfast that crashes
/// takes its helper with it.
#[test]
fn closing_the_job_ends_the_helper() {
    let Some(program) = helper() else {
        return;
    };
    let folder = tempfile::tempdir().expect("a folder");
    let confine = Confine {
        store: folder.path().join("store"),
        cache: folder.path().join("cache"),
        memory_bytes: 256 << 20,
    };
    std::fs::create_dir_all(&confine.store).unwrap();
    std::fs::create_dir_all(&confine.cache).unwrap();
    // `run` waits on its stdin for a `Hello`; nothing is sent, so it lives
    // until something ends it.
    let arguments = vec![
        OsString::from("run"),
        OsString::from("--cache"),
        confine.cache.clone().into_os_string(),
        OsString::from("--store"),
        confine.store.clone().into_os_string(),
    ];
    let mut helper = spawn::launch(
        &program,
        &arguments,
        &spawn::environment(),
        Stderr::Null,
        &confine,
    )
    .expect("the helper launches");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        helper.child.try_wait().expect("asked").is_none(),
        "the helper exited on its own"
    );
    drop(helper.job);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if helper.child.try_wait().expect("asked").is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the helper outlived its job"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
