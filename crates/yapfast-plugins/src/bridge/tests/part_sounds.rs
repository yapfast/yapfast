//! The sound calls the sound ports needed: `sounds.replace` while a plugin
//! runs, `audio.play` from a kept body and past 512 KB, `audio.play_builtin`,
//! `voice.soundboard_play`, the `voice_pre_leave` hook, and a soundboard
//! sound's file on Discord's CDN.

use super::*;
use crate::bridge::supervisor_account::Replacement;
use std::path::Path;

const BEEP: &[u8] = b"RIFF\0\0\0\0WAVEfmt a sound";

fn plugin_with(directory: &Path, capabilities: &[&str]) -> PluginId {
    let declared: Vec<String> = capabilities
        .iter()
        .map(|capability| format!("\"{capability}\""))
        .collect();
    let manifest = format!(
        r#"{{"api":1,"id":"com.example.sounds","name":"Sounds","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{{"capabilities":[{}]}}}}"#,
        declared.join(",")
    );
    installed(directory, &manifest, b"not a real module")
}

/// One call: answered at once, or handed to the application (`Pending`, and
/// the call it was handed as).
fn call_once(
    shared: &Arc<Shared>,
    notices: &std::sync::mpsc::Receiver<Notice>,
    plugin: &PluginId,
    method: &str,
    payload: serde_json::Value,
) -> (HostReturn, Option<AppCall>) {
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload,
    };
    runtime().block_on(async { session.on_call(shared, 9, plugin.clone(), call) });
    match written.recv_timeout(Duration::from_millis(100)) {
        Ok(frame) => (returned(&frame).1, None),
        Err(_) => {
            let handed =
                std::iter::from_fn(|| notices.recv_timeout(Duration::from_millis(200)).ok())
                    .find_map(|notice| match notice {
                        Notice::Call { request, .. } => Some(request),
                        _ => None,
                    });
            (
                HostReturn::Pending {
                    tag: "the application".into(),
                },
                handed,
            )
        }
    }
}

/// A WAV header and `bytes` of it in all.
fn wav_of(bytes: usize) -> Vec<u8> {
    let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    wav.resize(bytes, 0);
    wav
}

#[test]
fn a_sound_larger_than_a_call_plays_from_a_kept_body() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = plugin_with(directory.path(), &["audio.play"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    // Moyai's HD recording, 776,686 bytes: more than a call carries.
    let moyai = wav_of(776_686);
    let path = directory.path().join("kept-moyai");
    std::fs::write(&path, &moyai).expect("a kept body");
    let body = shared.keep_body(&plugin, path, moyai.len() as u64);

    let (answer, handed) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "body": body, "volume": 50 }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    assert_eq!(
        handed,
        Some(AppCall::PlaySound {
            sound: moyai,
            volume: Some(50),
        })
    );

    // Bytes in the call itself go past the old 512 KB, to what a call holds.
    let inline = wav_of(600 << 10);
    let (answer, handed) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "sound_base64": call::base64::encode(&inline) }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    assert!(
        matches!(handed, Some(AppCall::PlaySound { sound, .. }) if sound.len() == inline.len())
    );

    // Someone else's body, and a body with bytes too, are refused.
    let (answer, _) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "body": body + 40 }),
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    let (answer, _) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "body": body, "sound_base64": "aGk=" }),
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
}

/// `audio.load` hands the application the file, as `audio.play` would, and
/// `audio.play` by the name it answered carries no bytes at all.
#[test]
fn a_sound_is_loaded_once_and_played_by_name() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = plugin_with(directory.path(), &["audio.play"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let click = wav_of(9_086);

    let (answer, handed) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::AUDIO_LOAD,
        serde_json::json!({ "sound_base64": call::base64::encode(&click) }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    assert_eq!(handed, Some(AppCall::LoadSound { sound: click }));

    let name = "0123456789abcdef".repeat(4);
    let (answer, handed) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::AUDIO_PLAY,
        serde_json::json!({ "sound": name, "volume": 40 }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    assert_eq!(
        handed,
        Some(AppCall::PlayLoaded {
            sound: name.clone(),
            volume: Some(40),
        })
    );

    // A name with bytes as well, a name of the wrong shape, and a load with
    // a field it doesn't take are refused here.
    for (method, payload) in [
        (
            call::method::AUDIO_PLAY,
            serde_json::json!({ "sound": name, "sound_base64": "aGk=" }),
        ),
        (
            call::method::AUDIO_PLAY,
            serde_json::json!({ "sound": "click1" }),
        ),
        (
            call::method::AUDIO_LOAD,
            serde_json::json!({ "sound_base64": "aGk=", "volume": 3 }),
        ),
    ] {
        let (answer, _) = call_once(&shared, &notices, &plugin, method, payload.clone());
        assert!(
            matches!(answer, HostReturn::Error { .. }),
            "{payload}: {answer:?}"
        );
    }
}

/// Loading is playing's: a plugin without `audio.play` loads nothing.
#[test]
fn loading_a_sound_needs_audio_play() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = plugin_with(directory.path(), &[]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (answer, handed) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::AUDIO_LOAD,
        serde_json::json!({ "sound_base64": call::base64::encode(&wav_of(64)) }),
    );
    assert!(handed.is_none(), "{handed:?}");
    assert!(matches!(answer, HostReturn::Denied { .. }), "{answer:?}");
}

#[test]
fn a_plugin_replaces_a_sound_while_it_runs_and_takes_it_back() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = plugin_with(directory.path(), &["sounds.replace"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let ask = |payload: serde_json::Value| {
        call_once(
            &shared,
            &notices,
            &plugin,
            call::method::SOUNDS_REPLACE,
            payload,
        )
        .0
    };
    assert!(
        shared.sound_for("message").is_none(),
        "nothing until it asks"
    );

    // Discord's alternate sound by Discord's name, at a volume.
    let answer =
        ask(serde_json::json!({ "event": "message", "builtin": "mention1", "volume": 40 }));
    assert_eq!(answer, HostReturn::Ok(serde_json::Value::Bool(true)));
    let replaced = shared.sound_for("message").expect("replaced");
    assert_eq!(replaced.plugin, plugin);
    assert_eq!(replaced.with, Replacement::Builtin("mention"));
    assert_eq!(replaced.volume, Some(40));

    // The event's own sound at a volume, and a file of the plugin's.
    ask(serde_json::json!({ "event": "join", "volume": 10 }));
    assert_eq!(
        shared
            .sound_for("join")
            .map(|replaced| (replaced.with, replaced.volume)),
        Some((Replacement::Builtin("join"), Some(10)))
    );
    ask(serde_json::json!({ "event": "leave", "sound_base64": call::base64::encode(BEEP) }));
    assert_eq!(
        shared.sound_for("leave").map(|replaced| replaced.with),
        Some(Replacement::File(BEEP.into()))
    );

    // What isn't an event, a sound or a volume is refused by name.
    for wrong in [
        serde_json::json!({ "event": "ringing" }),
        serde_json::json!({ "event": "mute", "sound_base64": "aGk=" }),
        serde_json::json!({ "event": "mute", "builtin": "vibing_wumpus" }),
        serde_json::json!({ "event": "mute", "volume": 150 }),
        serde_json::json!({ "event": "mute", "builtin": "mute", "asset": "beep" }),
    ] {
        assert!(
            matches!(ask(wrong.clone()), HostReturn::Error { .. }),
            "{wrong}"
        );
    }
    assert!(shared.sound_for("mute").is_none());

    // One event undone, then every one.
    let (answer, _) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::SOUNDS_CLEAR,
        serde_json::json!({ "event": "message" }),
    );
    assert_eq!(answer, HostReturn::Ok(serde_json::Value::Bool(true)));
    assert!(shared.sound_for("message").is_none());
    assert!(shared.sound_for("join").is_some());
    call_once(
        &shared,
        &notices,
        &plugin,
        call::method::SOUNDS_CLEAR,
        serde_json::json!({}),
    );
    assert!(shared.sound_for("join").is_none() && shared.sound_for("leave").is_none());

    // A plugin that stops takes them with it.
    ask(serde_json::json!({ "event": "message" }));
    assert!(shared.sound_for("message").is_some());
    shared.announce(Notice::SlotsGone(plugin.clone()));
    assert!(
        shared.sound_for("message").is_none(),
        "gone with the plugin"
    );
}

#[test]
fn replacing_a_sound_needs_sounds_replace() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = plugin_with(directory.path(), &["audio.play"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    for method in [call::method::SOUNDS_REPLACE, call::method::SOUNDS_CLEAR] {
        let (answer, _) = call_once(
            &shared,
            &notices,
            &plugin,
            method,
            serde_json::json!({ "event": "message" }),
        );
        assert!(
            matches!(&answer, HostReturn::Denied { reason } if reason.contains("sounds.replace")),
            "{method}: {answer:?}"
        );
    }
    assert!(shared.sound_for("message").is_none());
}

#[test]
fn a_builtin_sound_is_named_as_the_app_or_discord_names_it() {
    use super::super::more_calls::{self, MoreCall};
    let parse = |sound: &str| {
        let request = HostCall::new(
            call::method::AUDIO_PLAY_BUILTIN,
            serde_json::json!({ "sound": sound, "volume": 40 }),
        )
        .expect("a call");
        more_calls::parse(call::method::AUDIO_PLAY_BUILTIN, &request)
    };
    let Ok(MoreCall::AudioPlayBuiltin(asked)) = parse("stream_started") else {
        panic!("Discord's name for the stream starting is a sound here");
    };
    assert_eq!(asked.sound, "stream_start");
    assert_eq!(asked.volume, Some(40));
    let parsed = parse("viewer_leave").expect("the app's own name");
    assert_eq!(parsed.capability(), Some(Capability::AudioPlay));
    let Err(HostReturn::Error { message }) = parse("vibing_wumpus") else {
        panic!("a sound the app doesn't have is refused");
    };
    assert!(message.contains("stream_started"), "{message}");

    // Through a session: the application plays it, and it needs `audio.play`.
    let directory = tempfile::tempdir().expect("a temporary directory");
    let quiet = plugin_with(directory.path(), &[]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (answer, _) = call_once(
        &shared,
        &notices,
        &quiet,
        call::method::AUDIO_PLAY_BUILTIN,
        serde_json::json!({ "sound": "stream_ended" }),
    );
    assert!(matches!(answer, HostReturn::Denied { .. }), "{answer:?}");
}

#[test]
fn a_soundboard_sound_is_named_by_its_id_and_needs_voice_soundboard() {
    use super::super::more_calls::{self, MoreCall};
    let parse = |payload: serde_json::Value| {
        let request = HostCall::new(call::method::VOICE_SOUNDBOARD_PLAY, payload).expect("a call");
        more_calls::parse(call::method::VOICE_SOUNDBOARD_PLAY, &request)
    };
    let Ok(MoreCall::VoiceSoundboardPlay(asked)) =
        parse(serde_json::json!({ "sound": "1234567890", "server": "discord:42" }))
    else {
        panic!("a sound and its server");
    };
    assert_eq!(asked.sound, "1234567890");
    assert_eq!(
        asked.server.as_deref(),
        Some("42"),
        "one shape of a server's id"
    );
    assert_eq!(
        MoreCall::VoiceSoundboardPlay(asked).capability(),
        Some(Capability::VoiceSoundboard)
    );
    assert!(parse(serde_json::json!({ "sound": "airhorn" })).is_err());
    assert!(parse(serde_json::json!({ "sound": "1", "server": "home" })).is_err());

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = plugin_with(directory.path(), &["audio.play", "voice.read"]);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (answer, _) = call_once(
        &shared,
        &notices,
        &plugin,
        call::method::VOICE_SOUNDBOARD_PLAY,
        serde_json::json!({ "sound": "1" }),
    );
    assert!(
        matches!(&answer, HostReturn::Denied { reason } if reason.contains("voice.soundboard")),
        "{answer:?}"
    );
    let other = tempfile::tempdir().expect("a temporary directory");
    let allowed = plugin_with(other.path(), &["voice.soundboard"]);
    let (wake, notices) = notice_channel();
    let shared = super::shared(other.path(), wake);
    let (answer, handed) = call_once(
        &shared,
        &notices,
        &allowed,
        call::method::VOICE_SOUNDBOARD_PLAY,
        serde_json::json!({ "sound": "1" }),
    );
    assert!(matches!(answer, HostReturn::Pending { .. }), "{answer:?}");
    assert!(matches!(
        handed,
        Some(AppCall::More(MoreCall::VoiceSoundboardPlay(_)))
    ));
}

#[test]
fn leaving_a_call_goes_on_whatever_voice_pre_leave_answers() {
    use super::super::more_calls::MoreNotice;
    use super::part_r14b::answer_more_hook;
    use yapfast_plugin_api::hook::VoiceLeavePending;
    const EXIT: &str = r#"{"api":1,"id":"com.example.exit","name":"Exit","version":"1.0.0",
        "wasm":"plugin.wasm","activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["voice.soundboard"]}}"#;
    let leaving = || {
        HookSubject::VoiceLeave(VoiceLeavePending {
            room: "discord:1:2".into(),
        })
    };
    for answer in [
        HookOutcome::Unchanged,
        HookOutcome::Changed(leaving()),
        HookOutcome::Block {
            reason: "stay".into(),
        },
    ] {
        let told = answer_more_hook(EXIT, HookKind::VoicePreLeave, leaving(), answer.clone());
        assert_eq!(
            told,
            Some(Notice::More(MoreNotice::VoiceLeave { id: 21 })),
            "{answer:?}"
        );
    }
    assert_eq!(
        HookKind::VoicePreLeave.capability(),
        Capability::VoiceSoundboard
    );
    assert!(HookKind::DISPATCHED.contains(&HookKind::VoicePreLeave));
}

#[test]
fn a_soundboard_sounds_file_is_the_one_discord_address_a_plugin_reaches() {
    use crate::network::{Target, is_soundboard_sound};
    let target = |url: &str| Target::parse(url).expect("a URL");
    assert!(is_soundboard_sound(&target(
        "https://cdn.discordapp.com/soundboard-sounds/1234567890"
    )));
    for other in [
        "https://cdn.discordapp.com/soundboard-sounds/1234?size=2",
        "https://cdn.discordapp.com/soundboard-sounds/abc",
        "https://cdn.discordapp.com/attachments/1/2/a.png",
        "https://discord.com/soundboard-sounds/1234",
        "https://cdn.discordapp.com:8443/soundboard-sounds/1234",
    ] {
        assert!(!is_soundboard_sound(&target(other)), "{other}");
    }

    let fetch = |capabilities: &[&str], url: &str| {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let plugin = plugin_with(directory.path(), capabilities);
        let (wake, _notices) = notice_channel();
        let shared = shared(directory.path(), wake);
        let (_session_directory, mut session, written, _inbound) = session_stub();
        install_gate(&shared, directory.path(), &plugin);
        let runtime = runtime();
        runtime.block_on(async {
            session.on_call(&shared, 7, plugin.clone(), fetch_call(url));
        });
        let reply = next_frame(&written);
        returned(&reply).1
    };
    let sound = "https://cdn.discordapp.com/soundboard-sounds/1234567890";
    let answer = fetch(&["voice.soundboard"], sound);
    let HostReturn::Ok(response) = answer else {
        panic!("a soundboard sound's file is fetched with voice.soundboard: {answer:?}");
    };
    assert_eq!(response["status"], 200);
    // Without the capability Discord's CDN stays closed, and with it
    // anything else on it does.
    assert!(!matches!(fetch(&["network"], sound), HostReturn::Ok(_)));
    assert!(!matches!(
        fetch(
            &["voice.soundboard"],
            "https://cdn.discordapp.com/attachments/1/2/a.png"
        ),
        HostReturn::Ok(_)
    ));
}

#[test]
fn playing_into_a_call_is_said_in_red() {
    let (line, tone) = crate::page::capability("voice.soundboard");
    assert!(line.contains("everyone in the call hears"), "{line}");
    assert_eq!(tone, crate::page::Tone::Danger);
    let (line, _) = crate::page::capability("sounds.replace");
    assert!(line.contains("how loud"), "{line}");
}
