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
use std::path::{Path, PathBuf};

use yapfast_plugins::spawn::{self, Confine, Stderr};

fn helper() -> Option<PathBuf> {
    let program = PathBuf::from(std::env::var_os("YAPFAST_PLUGINS")?);
    program.is_file().then_some(program)
}

/// Runs `sandbox-check` through the real launch with the store and the cache
/// under `root`, made the way Yapfast makes them (the store plainly, the cache
/// plainly too, as an older build left it, so the launch has to label it),
/// and returns its `key=value` lines and its `missing` lines.
fn contained_check(program: &Path, root: &Path) -> (BTreeMap<String, String>, Vec<String>) {
    let confine = Confine {
        store: root.join("plugins").join("store"),
        cache: root.join("plugins").join("cache"),
        memory_bytes: 512 << 20,
    };
    std::fs::create_dir_all(&confine.store).unwrap();
    std::fs::create_dir_all(&confine.cache).unwrap();
    std::fs::write(confine.store.join("plugin.wasm"), b"\0asm").unwrap();
    std::fs::write(confine.store.join(".canary"), b"yapfast canary\n").unwrap();
    // A real module, compiled in the container through the compile cache as
    // `run` compiles one: test 10 shipped a cache that failed every compile.
    let module = confine.store.join("ping.wasm");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/ping/plugin.wasm"),
        &module,
    )
    .expect("the sample plugin is in the repository");
    let outside = root.join("token");
    std::fs::write(&outside, b"secret").unwrap();
    // The probe's datagram comes here: a `send_to` that succeeds says nothing
    // in an AppContainer, whose network isolation drops it after the call.
    let listener = std::net::UdpSocket::bind("127.0.0.1:0").expect("a listener");
    let arguments: Vec<OsString> = [
        OsString::from("sandbox-check"),
        confine.store.clone().into_os_string(),
        confine.cache.clone().into_os_string(),
        outside.clone().into_os_string(),
        OsString::from(listener.local_addr().unwrap().to_string()),
        module.into_os_string(),
    ]
    .to_vec();
    let mut helper = spawn::launch(
        program,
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
    assert!(
        spawn::windows::folder_is_low(&confine.cache),
        "the cache isn't labelled Low after the launch"
    );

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
    listener
        .set_read_timeout(Some(std::time::Duration::from_millis(500)))
        .unwrap();
    let mut datagram = [0u8; 16];
    let arrived = listener.recv(&mut datagram).is_ok();
    values.insert("arrived".to_owned(), arrived.to_string());
    let cached = count_files(&confine.cache.join("wasmtime"));
    values.insert("cached".to_owned(), cached.to_string());
    eprintln!("{text}arrived={arrived}\ncached={cached}");
    (values, missing)
}

/// Files anywhere under `folder`, none when it is missing.
fn count_files(folder: &Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |entries| {
        entries
            .flatten()
            .map(|entry| {
                let path = entry.path();
                if path.is_dir() { count_files(&path) } else { 1 }
            })
            .sum()
    })
}

/// What the AppContainer launch must give, wherever the data folder is.
fn assert_contained(values: &BTreeMap<String, String>, missing: &[String]) {
    let applied = &values["applied"];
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
        values["arrived"], "false",
        "a datagram left the helper: {values:?}"
    );
    assert_eq!(
        values["compile"], "ok",
        "a plugin didn't compile in the container: {values:?}"
    );
}

/// The smallest start in the AppContainer and the job, with the same UI
/// limits, token and creation mitigations as the real one: `help`, which
/// prints and exits. A helper that loads user32 at start (through shell32 or
/// ole32) dies here before its first instruction with 0xC0000142
/// (STATUS_DLL_INIT_FAILED), which is what Windows 10 showed in job 7.
#[test]
fn the_helper_starts_and_exits_cleanly_in_its_appcontainer_and_job() {
    let Some(program) = helper() else {
        eprintln!("YAPFAST_PLUGINS is not set; the Windows launch is not tested here");
        return;
    };
    let folder = tempfile::tempdir().expect("a folder");
    let confine = Confine {
        store: folder.path().join("plugins").join("store"),
        cache: folder
            .path()
            .join("plugins")
            .join("cache")
            .join("appcontainer"),
        memory_bytes: 256 << 20,
    };
    std::fs::create_dir_all(&confine.store).unwrap();
    let mut helper = spawn::launch(
        &program,
        &[OsString::from("help")],
        &spawn::environment(),
        Stderr::Inherit,
        &confine,
    )
    .expect("the helper launches");
    drop(helper.stdin);
    let mut text = String::new();
    let _ = helper.stdout.read_to_string(&mut text);
    let status = helper.child.wait().expect("it ends");
    let code = status.code().map(|code| code as u32);
    assert_eq!(
        code,
        Some(0),
        "exit {}: {}\n{text}",
        code.map_or("none".to_owned(), |code| format!("{code:#010X}")),
        code.map_or("", spawn::exit_meaning)
    );
    assert!(text.contains("yapfast-plugins"), "{text}");
}

#[test]
fn the_helper_writes_diagnostics_to_the_parent_pipe() {
    let Some(program) = helper() else {
        eprintln!("YAPFAST_PLUGINS is not set; the Windows stderr pipe is not tested here");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let confine = Confine {
        store: root.path().join("store"),
        cache: root.path().join("cache"),
        memory_bytes: 256 << 20,
    };
    std::fs::create_dir(&confine.store).unwrap();
    let (mut reader, writer) = std::io::pipe().unwrap();
    let mut child = spawn::launch(
        &program,
        &[OsString::from("stderr-pipe-test")],
        &spawn::environment(),
        Stderr::Pipe(writer),
        &confine,
    )
    .unwrap();
    let mut diagnostics = String::new();
    reader.read_to_string(&mut diagnostics).unwrap();
    assert!(!child.child.wait().unwrap().success());
    assert!(
        diagnostics.contains("unknown subcommand"),
        "{diagnostics:?}"
    );
}

/// A folder directly under `C:\`, as a tester's `--data-dir C:\yapfast-test`:
/// there a person who isn't elevated has Modify (through Authenticated Users)
/// but not `WRITE_OWNER`, which is what labelling an existing folder takes.
/// Removed when dropped.
struct DriveRootFolder(PathBuf);

impl DriveRootFolder {
    fn new(name: &str) -> Self {
        let path = PathBuf::from(format!("C:\\yapfast-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).expect("a folder under C:\\ (Authenticated Users may add one)");
        DriveRootFolder(path)
    }
}

impl Drop for DriveRootFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_launched_helper_is_in_an_appcontainer_and_a_job() {
    let Some(program) = helper() else {
        eprintln!("YAPFAST_PLUGINS is not set; the Windows launch is not tested here");
        return;
    };
    // Under the person's profile (%TEMP%), where they have Full control.
    let folder = tempfile::tempdir().expect("a folder");
    let (values, missing) = contained_check(&program, folder.path());
    assert_contained(&values, &missing);
}

/// The tester's case: the data folder directly under `C:\`. Ignored by
/// default because it writes there; run with `--ignored` from a terminal that
/// is not elevated, as Yapfast runs.
#[test]
#[ignore = "makes a folder directly under C:\\"]
fn the_launched_helper_is_contained_with_its_data_under_the_drive_root() {
    let Some(program) = helper() else {
        eprintln!("YAPFAST_PLUGINS is not set; the Windows launch is not tested here");
        return;
    };
    let root = DriveRootFolder::new("sandbox-launch");
    let (values, missing) = contained_check(&program, &root.0);
    assert_contained(&values, &missing);
}

/// The cache's label, made by Yapfast at Medium, in each state it can be
/// found in: missing (made with the label), plain (labelled in place, or
/// replaced where that is refused), labelled (left alone).
fn label_the_cache_in(root: &Path) {
    use spawn::windows::{LowFolder, folder_is_low, prepare_low_folder};
    let fresh = root.join("fresh").join("cache");
    assert_eq!(prepare_low_folder(&fresh), Ok(LowFolder::Created));
    assert!(folder_is_low(&fresh));
    std::fs::write(fresh.join("module.bin"), b"compiled").unwrap();
    assert_eq!(prepare_low_folder(&fresh), Ok(LowFolder::AlreadyLow));
    assert!(
        fresh.join("module.bin").is_file(),
        "a labelled cache is kept"
    );

    let plain = root.join("plain").join("cache");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("module.bin"), b"compiled").unwrap();
    assert!(!folder_is_low(&plain));
    let outcome = prepare_low_folder(&plain).expect("labelled one way or the other");
    eprintln!("a plain cache under {}: {outcome:?}", root.display());
    assert!(
        matches!(outcome, LowFolder::Labelled | LowFolder::Replaced),
        "{outcome:?}"
    );
    assert!(folder_is_low(&plain));
    // Nothing left aside once the old one is deleted.
    let leftovers: Vec<_> = std::fs::read_dir(root.join("plain"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(leftovers, vec![OsString::from("cache")]);
}

#[test]
fn the_cache_is_labelled_low_under_the_profile() {
    let folder = tempfile::tempdir().expect("a folder");
    label_the_cache_in(folder.path());
}

#[test]
#[ignore = "makes a folder directly under C:\\"]
fn the_cache_is_labelled_low_under_the_drive_root() {
    let root = DriveRootFolder::new("sandbox-label");
    label_the_cache_in(&root.0);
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
