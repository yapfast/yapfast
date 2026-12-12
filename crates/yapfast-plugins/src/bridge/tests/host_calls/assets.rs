use super::*;

/// Asks one call of a session around `plugin`, with or without a person's
/// click behind it, and answers what came back at once, or `Pending` when the
/// application was handed it.
fn ask(
    directory: &Path,
    plugin: &PluginId,
    method: &str,
    payload: serde_json::Value,
    gesture: bool,
) -> (HostReturn, std::sync::mpsc::Receiver<Notice>) {
    let (wake, notices) = notice_channel();
    let shared = shared(directory, wake);
    if gesture {
        shared.gesture(plugin);
    }
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload,
    };
    runtime().block_on(async { session.on_call(&shared, 9, plugin.clone(), call) });
    let answer = match written.recv_timeout(Duration::from_millis(50)) {
        Ok(frame) => returned(&frame).1,
        Err(_) => HostReturn::Pending {
            tag: "the application".into(),
        },
    };
    (answer, notices)
}

fn denied_for(answer: &HostReturn, capability: &str) {
    let HostReturn::Denied { reason } = answer else {
        panic!("should need `{capability}`: {answer:?}");
    };
    assert!(reason.contains(capability), "{reason}");
}

#[test]
fn each_new_ability_needs_the_capability_the_review_showed() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed_with_assets(directory.path(), &[]);
    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::VOICE_STATE,
        serde_json::Value::Null,
        true,
    );
    denied_for(&answer, "voice.read");
    let (answer, notices) = ask(
        directory.path(),
        &plugin,
        call::method::FILES_SAVE,
        serde_json::json!({ "name": "notes.txt", "text": "hi" }),
        true,
    );
    denied_for(&answer, "files.save");
    assert!(
        notices.recv_timeout(Duration::from_millis(50)).is_err(),
        "no dialog opens without `files.save`"
    );
    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "asset": "beep" }),
        true,
    );
    denied_for(&answer, "audio.play");
}

#[test]
fn voice_state_answers_from_the_world_with_voice_read() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed_with_assets(directory.path(), &["voice.read"]);
    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::VOICE_STATE,
        serde_json::Value::Null,
        false,
    );
    assert_eq!(
        answer,
        HostReturn::Ok(serde_json::Value::Null),
        "outside a call there is no call, and no gesture is needed to read it"
    );
}

#[test]
fn a_save_needs_a_click_a_name_and_bytes_that_fit_one_frame() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed_with_assets(directory.path(), &["files.save"]);
    let save = |payload: serde_json::Value, gesture: bool| {
        ask(
            directory.path(),
            &plugin,
            call::method::FILES_SAVE,
            payload,
            gesture,
        )
    };

    let (answer, notices) = save(
        serde_json::json!({ "name": "notes.txt", "text": "hi" }),
        false,
    );
    let HostReturn::Denied { reason } = answer else {
        panic!("a save with nobody there is refused: {answer:?}");
    };
    assert!(reason.contains("save dialog"), "{reason}");
    assert!(notices.recv_timeout(Duration::from_millis(50)).is_err());

    for name in ["../notes.txt", "a/b.txt", "C:\\notes.txt", ".bashrc", ""] {
        let (answer, _) = save(serde_json::json!({ "name": name, "text": "hi" }), true);
        assert!(
            matches!(answer, HostReturn::Error { .. }),
            "`{name}` is no file name: {answer:?}"
        );
    }
    let (answer, _) = save(
        serde_json::json!({ "name": "notes.txt", "text": "hi", "bytes_base64": "aGk=" }),
        true,
    );
    assert!(
        matches!(answer, HostReturn::Error { .. }),
        "one or the other"
    );
    let big = call::base64::encode(&vec![0u8; limits::MAX_SAVED_FILE_BYTES + 1]);
    let (answer, _) = save(
        serde_json::json!({ "name": "big.bin", "bytes_base64": big }),
        true,
    );
    let HostReturn::Error { message } = answer else {
        panic!("a file past the cap is refused: {answer:?}");
    };
    assert!(
        message.contains(&limits::MAX_SAVED_FILE_BYTES.to_string()),
        "{message}"
    );

    let (answer, notices) = save(
        serde_json::json!({ "name": "notes.txt", "text": "hi" }),
        true,
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let Notice::Call { request, .. } = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the application is asked")
    else {
        panic!("a save is a call the application carries out");
    };
    assert_eq!(
        request,
        AppCall::SaveFile {
            name: "notes.txt".into(),
            bytes: b"hi".to_vec(),
        }
    );
}

#[test]
fn a_package_s_assets_are_listed_read_played_and_made_emoji_by_name() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed_with_assets(directory.path(), &["audio.play", "servers.manage"]);

    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::ASSETS_LIST,
        serde_json::Value::Null,
        false,
    );
    let HostReturn::Ok(listed) = answer else {
        panic!("the plugin's own assets need no capability: {answer:?}");
    };
    assert_eq!(listed[0]["name"], "beep");
    assert_eq!(listed[0]["kind"], "wav");
    assert_eq!(listed[1]["kind"], "png");

    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::ASSETS_GET,
        serde_json::json!({ "name": "logo" }),
        false,
    );
    let HostReturn::Ok(got) = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(
        call::base64::decode(got["bytes_base64"].as_str().expect("bytes")).expect("base64"),
        LOGO
    );
    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::ASSETS_GET,
        serde_json::json!({ "name": "../lock.json" }),
        false,
    );
    assert!(
        matches!(answer, HostReturn::Error { .. }),
        "a name, never a path"
    );

    let (answer, notices) = ask(
        directory.path(),
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "asset": "beep", "volume": 50 }),
        false,
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let Notice::Call { request, .. } = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the application plays it")
    else {
        panic!("playing is the application's");
    };
    assert_eq!(
        request,
        AppCall::PlaySound {
            sound: BEEP.to_vec(),
            volume: Some(50),
        }
    );

    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "asset": "logo" }),
        false,
    );
    assert!(
        matches!(&answer, HostReturn::Error { message } if message.contains("image/png")),
        "a picture isn't a sound: {answer:?}"
    );
    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "asset": "beep", "sound_base64": "aGk=" }),
        false,
    );
    assert!(
        matches!(answer, HostReturn::Error { .. }),
        "one or the other"
    );

    let (answer, notices) = ask(
        directory.path(),
        &plugin,
        call::method::DISCORD_ADD_EMOJI,
        serde_json::json!({ "server": "discord:1", "name": "logo", "asset": "logo" }),
        false,
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    let Notice::Call { request, .. } = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the application adds it")
    else {
        panic!("adding an emoji is the application's");
    };
    assert_eq!(
        request,
        AppCall::AddEmoji {
            server: "1".into(),
            name: "logo".into(),
            image: LOGO.to_vec(),
        },
        "a plugin's picture becomes an emoji a person can react with"
    );
}

/// The log as a test reads it: what `tracing` writes on this thread.
#[derive(Clone, Default)]
struct Logged(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Logged {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("the log").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A sound refused here (no `audio.play`, or bytes that aren't a sound) is
/// said in the log with the plugin's id and why, so a plugin that plays
/// nothing is never silent about it.
#[test]
fn a_refused_sound_is_logged_with_the_plugin_and_why() {
    let logged = Logged::default();
    let writer = logged.clone();
    let logger = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _logging = tracing::subscriber::set_default(logger);

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed_with_assets(directory.path(), &[]);
    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "asset": "beep" }),
        false,
    );
    denied_for(&answer, "audio.play");
    let log = String::from_utf8(logged.0.lock().expect("the log").clone()).expect("text");
    assert!(log.contains("WARN"), "{log}");
    assert!(log.contains("a plugin's sound was refused"), "{log}");
    assert!(
        log.contains(plugin.as_str()) && log.contains("audio.play"),
        "{log}"
    );

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed_with_assets(directory.path(), &["audio.play"]);
    let (answer, _) = ask(
        directory.path(),
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "asset": "logo" }),
        false,
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    let log = String::from_utf8(logged.0.lock().expect("the log").clone()).expect("text");
    assert!(log.contains("image/png"), "why it was refused: {log}");
}
