//! The sound calls in the application: one of the app's sounds by name, a
//! soundboard sound into the call, and a leave the `voice_pre_leave` hook
//! holds.

use super::*;
use crate::plugins::bridge::more_calls::{MoreCall, MoreNotice};
use crate::plugins::state::AppCall;
use yapfast_plugin_api::call::{AudioPlayBuiltin, HostReturn, VoiceSoundboardPlay};

fn plugin() -> yapfast_plugin_api::PluginId {
    yapfast_plugin_api::PluginId::parse("com.example.sounds").expect("an id")
}

/// `connected()` in a call in the Lounge whose soundboard offers Discord's
/// sound 1 and server 10's sound 2.
fn in_a_call() -> Application {
    let mut app = connected();
    app.apply(Event::Voice(voice::State {
        phase: voice::Phase::Connected,
        room: Some("discord:10:30".into()),
        participants: vec![voice::Participant {
            id: "me".into(),
            user: "Me".into(),
            person: "me".into(),
            local: true,
            muted: false,
            deafened: false,
            server_muted: false,
            speaking_blocked: false,
            server_deafened: false,
            speaking: false,
            sounding: false,
            connected: true,
            problem: None,
            streaming: false,
            video: None,
            avatar: None,
        }],
        soundboard: Some(
            vec![voice::SoundGroup {
                name: "Sounds".into(),
                sounds: vec![
                    voice::SoundChoice {
                        id: "1".into(),
                        name: "quack".into(),
                        emoji: String::new(),
                        picture: None,
                        favorite: false,
                        guild: None,
                    },
                    voice::SoundChoice {
                        id: "2".into(),
                        name: "boom".into(),
                        emoji: String::new(),
                        picture: None,
                        favorite: false,
                        guild: Some("10".into()),
                    },
                ],
            }]
            .into(),
        ),
        ..Default::default()
    }));
    app
}

fn soundboard(
    app: &mut Application,
    sound: &str,
    server: Option<&str>,
) -> (Vec<Effect>, HostReturn) {
    app.plugins_call(
        &plugin(),
        AppCall::More(MoreCall::VoiceSoundboardPlay(VoiceSoundboardPlay {
            sound: sound.into(),
            server: server.map(str::to_owned),
        })),
    )
}

#[test]
fn a_plugin_plays_a_soundboard_sound_the_call_offers() {
    let mut app = in_a_call();
    let (effects, answer) = soundboard(&mut app, "2", Some("10"));
    assert_eq!(answer, HostReturn::Ok(serde_json::Value::Bool(true)));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Voice(voice::Command::Soundboard(id)))] if id == "2"
    ));
    // Discord's own, with no server named.
    let (_, answer) = soundboard(&mut app, "1", None);
    assert_eq!(answer, HostReturn::Ok(serde_json::Value::Bool(true)));
    // Not offered here, or not that server's.
    for (sound, server) in [("3", None), ("2", Some("11"))] {
        let (effects, answer) = soundboard(&mut app, sound, server);
        assert!(effects.is_empty());
        assert!(matches!(answer, HostReturn::Error { .. }), "{sound}");
    }
    // Deafened, as the soundboard's own buttons are.
    app.state.voice.deafened = true;
    let (effects, answer) = soundboard(&mut app, "1", None);
    assert!(effects.is_empty());
    assert!(matches!(answer, HostReturn::Error { message } if message.contains("deafened")));
    // Out of a call.
    let mut alone = connected();
    let (effects, answer) = soundboard(&mut alone, "1", None);
    assert!(effects.is_empty());
    assert!(matches!(answer, HostReturn::Error { .. }));
}

#[test]
fn a_plugin_plays_one_of_the_apps_sounds_at_its_volume() {
    let mut app = connected();
    let (effects, answer) = app.plugins_call(
        &plugin(),
        AppCall::More(MoreCall::AudioPlayBuiltin(AudioPlayBuiltin {
            sound: "stream_start".into(),
            volume: Some(50),
        })),
    );
    assert_eq!(answer, HostReturn::Ok(serde_json::Value::Bool(true)));
    let played: Vec<(crate::sounds::Sound, f32)> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::SoundAt(sound, share) => Some((*sound, *share)),
            _ => None,
        })
        .collect();
    assert_eq!(played, vec![(crate::sounds::Sound::StreamStart, 0.25)]);
    assert!(
        app.state.plugin_playing.is_some(),
        "whose sound it is shows"
    );
}

#[test]
fn a_held_leave_closes_the_call_when_the_chain_ends() {
    let data = tempfile::tempdir().expect("a data folder");
    let mut app = in_a_call();
    let wake: std::sync::Arc<dyn Fn(crate::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins =
        crate::plugins::state::PluginState::open(data.path(), "0.1.0", wake).expect("plugins");
    app.state.plugins = Some(Box::new(plugins));
    // No plugin asks: the call closes at once.
    assert!(matches!(
        app.dispatch(Action::Voice(voice::Command::Leave))
            .as_slice(),
        [Effect::Backend(Command::Voice(voice::Command::Leave))]
    ));
    // While a chain answers, the button again is the same leave.
    app.state.plugins.as_mut().expect("plugins").held_leave = Some(7);
    assert!(
        app.dispatch(Action::Voice(voice::Command::Leave))
            .is_empty()
    );
    // Another chain's end is not this leave's.
    assert!(
        app.plugins_more_notice(MoreNotice::VoiceLeave { id: 6 })
            .is_empty()
    );
    assert!(matches!(
        app.plugins_more_notice(MoreNotice::VoiceLeave { id: 7 })
            .as_slice(),
        [Effect::Backend(Command::Voice(voice::Command::Leave))]
    ));
    assert_eq!(
        app.state.plugins.as_ref().expect("plugins").held_leave,
        None
    );
    // A call that ended meanwhile isn't left twice.
    app.state.plugins.as_mut().expect("plugins").held_leave = Some(8);
    app.state.voice.phase = voice::Phase::Disconnected;
    assert!(
        app.plugins_more_notice(MoreNotice::VoiceLeave { id: 8 })
            .is_empty()
    );
}
