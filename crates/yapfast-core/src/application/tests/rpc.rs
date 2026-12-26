//! What apps ask over Discord's RPC.

use std::sync::{Arc, atomic::AtomicBool};

use tokio::sync::oneshot::{self, error::TryRecvError};
use yapfast_discord::rpc_client::{Ask, Certified, Change};

use super::*;
use crate::{
    noise::Suppressor,
    voice_settings::{
        Borrowed, Lent, NextCall, PersonChange, alone, set_next_call, set_undoes_apps,
    },
};

const QUERY: &str = "client_id=157730590492196864&response_type=code&scope=rpc";

fn preview() -> chat::OAuthPreview {
    chat::OAuthPreview {
        query: QUERY.into(),
        name: "Alien App".into(),
        about: None,
        icon: None,
        bot: None,
        wants: vec!["Interface with your Discord client"],
        permissions: None,
        controls_client: true,
        authorized: true,
        redirect: Some("https://alien.example/".into()),
        guild_install: false,
        guild_locked: false,
        wanted_guild: None,
        guilds: vec![],
    }
}

fn asks_authorization(
    app: &mut Application,
) -> (Vec<Effect>, oneshot::Receiver<Result<String, String>>) {
    let (reply, code) = oneshot::channel();
    let effects = app.apply(Event::RpcAuthorize {
        query: QUERY.into(),
        reply,
        stopped: Arc::default(),
    });
    (effects, code)
}

fn asks(app: &mut Application, ask: Ask) -> (Vec<Effect>, oneshot::Receiver<Result<(), String>>) {
    let (reply, done) = oneshot::channel();
    let stopped = Arc::default();
    (
        app.apply(Event::Rpc {
            ask,
            reply,
            stopped,
        }),
        done,
    )
}

/// This device in Discord's lounge, connected.
fn in_lounge(app: &Application, muted: bool, deafened: bool) -> Event {
    let mut state = app.state.voice.clone();
    state.phase = voice::Phase::Connected;
    state.room = Some(crate::discord::room_id("10", "14"));
    state.muted = muted;
    state.deafened = deafened;
    Event::Voice(state)
}

fn changes(client: u64, change: Change) -> Ask {
    Ask::Voice { client, change }
}

fn gone(client: u64) -> Ask {
    Ask::Gone {
        client,
        ended: false,
    }
}

fn muted_change(muted: bool) -> Change {
    Change {
        muted: Some(muted),
        ..Default::default()
    }
}

fn voice_commands(effects: &[Effect]) -> Vec<&voice::Command> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Backend(Command::Voice(command)) => Some(command),
            _ => None,
        })
        .collect()
}

#[test]
fn an_app_gets_its_code_only_after_the_click() {
    let mut app = discord_server();
    let (effects, mut code) = asks_authorization(&mut app);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::ShowWindow)),
        "it may be in the tray"
    );
    // Authorized before or not, the person decides.
    app.apply(Event::OAuthResolved {
        query: QUERY.into(),
        result: Ok(preview()),
    });
    assert_eq!(code.try_recv(), Err(TryRecvError::Empty));
    let request = app.state.oauth.as_ref().and_then(|dialog| dialog.app);
    assert!(request.is_some());
    let prompt = app.state.oauth_prompt().unwrap();
    assert!(prompt.wants.contains("Yapfast can't tell"));
    assert!(!prompt.wants.contains("alien.example"));
    assert_eq!(prompt.status, "", "nor is it safe for having been before");

    // Another app can't take the dialog over.
    let (effects, mut other) = asks_authorization(&mut app);
    assert!(effects.is_empty());
    assert!(other.try_recv().unwrap().is_err());

    app.dispatch(Action::AuthorizeOAuth);
    let effects = app.apply(Event::OAuthAuthorized {
        query: QUERY.into(),
        result: Ok("https://alien.example/?code=secret&state=1".into()),
    });
    assert!(effects.is_empty(), "nothing opens in the browser");
    assert_eq!(code.try_recv().unwrap(), Ok("secret".into()));
    assert!(app.state.oauth.is_none());

    // Closed, it's refused, and so is the next one for a while.
    let (_, mut code) = asks_authorization(&mut app);
    let next = app.state.oauth.as_ref().and_then(|dialog| dialog.app);
    assert!(
        next.is_some() && next != request,
        "each request has its number"
    );
    app.dispatch(Action::CloseOAuth);
    assert_eq!(code.try_recv(), Err(TryRecvError::Closed));
    let (effects, mut code) = asks_authorization(&mut app);
    assert!(effects.is_empty() && app.state.oauth.is_none());
    assert!(code.try_recv().unwrap().unwrap_err().contains("Ask again"));
}

#[test]
fn an_apps_dialog_closes_with_the_app() {
    let mut app = discord_server();
    let (_, code) = asks_authorization(&mut app);
    // One that has its answer changes nothing.
    app.apply(Event::RpcAuthorizeEnded);
    assert!(app.state.oauth.is_some());
    drop(code);
    app.apply(Event::RpcAuthorizeEnded);
    assert!(app.state.oauth.is_none());
    // Nor does an app close the dialog of a link the person clicked.
    app.dispatch(Action::OpenOAuthLink(QUERY.into()));
    assert_eq!(app.state.oauth.as_ref().unwrap().app, None);
    app.apply(Event::RpcAuthorizeEnded);
    assert!(app.state.oauth.is_some());
}

#[test]
fn an_app_joins_calls_without_asking_the_person_to_switch() {
    let mut app = discord_server();
    let join = |channel: &str, force| Ask::Join {
        guild: "10".into(),
        channel: channel.into(),
        force,
        show: force,
    };
    let lounge = crate::discord::room_id("10", "14");
    assert!(app.state.can_join_voice(&lounge));
    let selected = app.state.selected.clone();
    let (effects, mut done) = asks(&mut app, join("14", false));
    assert_eq!(done.try_recv().unwrap(), Ok(()));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Join(room)] if *room == lounge
    ));
    assert_eq!(app.state.selected, selected, "what shows stays");

    app.state.voice.phase = voice::Phase::Connected;
    // Any other call stays unless the app says to leave it, a Matrix one too.
    app.state.voice.room = Some("!room:example.org".into());
    let (effects, mut done) = asks(&mut app, join("14", false));
    assert!(effects.is_empty());
    assert!(done.try_recv().unwrap().is_err());
    app.state.voice.room = Some("discord:@me/20".into());
    let (effects, _) = asks(&mut app, join("14", true));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Leave, voice::Command::Join(_)]
    ));
    assert!(app.state.switch_voice.is_none());
    assert_eq!(app.state.selected.as_ref(), Some(&lounge));

    let (effects, mut done) = asks(&mut app, join("404", false));
    assert!(effects.is_empty());
    assert!(done.try_recv().unwrap().is_err());
}

#[test]
fn an_apps_mute_is_the_calls_or_else_the_next_ones() {
    let _alone = alone();
    let mut app = discord_server();
    let mute = |muted| changes(1, muted_change(muted));
    let next_call = |effects: Vec<Effect>| match effects.into_iter().next_back() {
        Some(Effect::VoiceSettings { change, done }) => {
            assert!(done.is_some(), "the window answers once it kept it");
            (change.mute_next, change.deafen_next)
        }
        _ => panic!("the window keeps voice settings"),
    };
    let (effects, _) = asks(&mut app, mute(true));
    assert!(voice_commands(&effects).is_empty());
    assert_eq!(next_call(effects), (Some(true), None));

    app.state.voice.room = Some(crate::discord::room_id("10", "14"));
    app.state.voice.phase = voice::Phase::Joining;
    let (effects, mut done) = asks(&mut app, mute(true));
    assert!(effects.is_empty());
    assert!(done.try_recv().unwrap().is_err(), "nothing takes it yet");

    app.state.voice.phase = voice::Phase::Connected;
    let (effects, _) = asks(&mut app, mute(true));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Mute(true)]
    ));
    assert_eq!(next_call(effects), (None, None));
}

/// What the window is told to change, but for the call's own.
fn kept(effects: &[Effect]) -> Vec<&crate::voice_settings::Change> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::VoiceSettings { change, .. } => Some(change),
            _ => None,
        })
        .filter(|change| **change != crate::voice_settings::Change::default())
        .collect()
}

fn borrowed(effects: &[Effect]) -> Option<Borrowed> {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::KeepBorrowed(kept) => Some(kept.as_deref().cloned()),
            _ => None,
        })
        .expect("the window keeps what an app changed")
}

#[test]
fn an_apps_voice_changes_go_back_once_its_gone() {
    use crate::volume::{self, Kind};
    let _alone = alone();
    let mut app = discord_server();
    let connected = |app: &Application, muted| {
        let mut state = app.state.voice.clone();
        state.phase = voice::Phase::Connected;
        state.room = Some(crate::discord::room_id("10", "14"));
        state.muted = muted;
        Event::Voice(state)
    };
    app.apply(connected(&app, false));
    let slider = |percent| volume::set_microphone(volume::from_slider(percent));
    slider(120.0);
    let headset = Change {
        microphone: Some("headset".into()),
        microphone_volume: Some(40),
        threshold: Some(-95),
        ..muted_change(true)
    };
    let (effects, _) = asks(&mut app, changes(1, headset));
    let lent = borrowed(&effects).unwrap();
    assert_eq!(lent.microphone_volume, Some(Lent { was: 120, set: 40 }));
    let (effects, mut done) = asks(&mut app, changes(2, muted_change(false)));
    assert!(effects.is_empty(), "one app at a time");
    assert!(done.try_recv().unwrap().is_err());

    // The window and the call did it, then the app again and the person.
    slider(40.0);
    crate::noise::set_sensitivity(-80.0);
    app.state.voice.microphone = Some("headset".into());
    app.apply(connected(&app, true));
    let louder = Change {
        microphone_volume: Some(60),
        ..Default::default()
    };
    let (effects, _) = asks(&mut app, changes(1, louder));
    let lent = borrowed(&effects).unwrap();
    assert_eq!(lent.microphone_volume, Some(Lent { was: 120, set: 60 }));
    slider(60.0);
    crate::noise::set_sensitivity(-50.0);
    let sensitivity = crate::voice_settings::Change {
        sensitivity: Some(-50),
        ..Default::default()
    };
    person_changes(&mut app, sensitivity);

    let person = "rpc-undone";
    let silence = Ask::Person {
        client: 1,
        user: person.into(),
        volume: Some(10),
        muted: Some(true),
        pan: Some([0.0; 2]),
    };
    asks(&mut app, silence);
    volume::set(Kind::Voice, person, volume::from_slider(10.0));
    volume::mute(Kind::Voice, person, true);
    assert_eq!(volume::pan(person), [0.0; 2]);

    let (effects, _) = asks(&mut app, gone(1));
    assert_eq!(borrowed(&effects), None);
    assert!(matches!(
        voice_commands(&effects)[..],
        [
            voice::Command::Microphone(None),
            voice::Command::Mute(false)
        ]
    ));
    let undone = kept(&effects);
    assert_eq!(undone[0].microphone_volume, Some(120));
    assert_eq!(undone[0].sensitivity, None, "the person's own since");
    let of_person = |volume, muted| PersonChange {
        person: person.into(),
        volume,
        muted,
    };
    assert_eq!(undone[1].person, Some(of_person(Some(100), None)));
    assert_eq!(undone[2].person, Some(of_person(None, Some(false))));
    assert_eq!(volume::pan(person), [1.0; 2]);
    // The voice settings are free again.
    let (_effects, mut done) = asks(&mut app, changes(2, muted_change(true)));
    assert_eq!(done.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn an_apps_mute_doesnt_open_the_microphone_of_a_later_call() {
    let _alone = alone();
    let mut app = discord_server();
    let call = |app: &Application, phase, muted| {
        let mut state = app.state.voice.clone();
        state.phase = phase;
        state.room = Some(crate::discord::room_id("10", "14"));
        state.muted = muted;
        Event::Voice(state)
    };
    app.apply(call(&app, voice::Phase::Connected, false));
    asks(&mut app, changes(1, muted_change(true)));
    app.apply(call(&app, voice::Phase::Connected, true));
    // The person joins another, muted by their own choice.
    app.apply(call(&app, voice::Phase::Disconnected, true));
    app.apply(call(&app, voice::Phase::Joining, true));
    app.apply(call(&app, voice::Phase::Connected, true));
    let (effects, _) = asks(&mut app, gone(1));
    assert!(voice_commands(&effects).is_empty());

    // Muted for the next call, though, it's the app's in that call too.
    app.apply(call(&app, voice::Phase::Disconnected, true));
    asks(&mut app, changes(2, muted_change(true)));
    app.apply(call(&app, voice::Phase::Joining, true));
    app.apply(call(&app, voice::Phase::Connected, true));
    let (effects, _) = asks(&mut app, gone(2));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Mute(false)]
    ));
}

#[test]
fn what_an_app_left_changed_goes_back_at_the_next_start() {
    let _alone = alone();
    let mut app = discord_server();
    app.remember_borrowed_voice(Borrowed {
        microphone: Some(Lent {
            was: "webcam".into(),
            set: "headset".into(),
        }),
        ..Default::default()
    });
    let mut state = app.state.voice.clone();
    state.microphone = Some("headset".into());
    let effects = app.apply(Event::Voice(state.clone()));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Microphone(Some(id))] if id == "webcam"
    ));
    assert_eq!(borrowed(&effects), None);
    assert!(app.apply(Event::Voice(state)).is_empty(), "once");
}

#[test]
fn apps_voice_changes_stay_when_the_person_says_so() {
    let _alone = alone();
    set_undoes_apps(false);
    let mut app = discord_server();
    app.state.voice.phase = voice::Phase::Connected;
    app.state.voice.room = Some(crate::discord::room_id("10", "14"));
    for client in [1, 2] {
        let (effects, mut done) = asks(&mut app, changes(client, muted_change(true)));
        assert_eq!(voice_commands(&effects).len(), 1);
        assert_eq!(borrowed(&effects), None);
        assert_eq!(done.try_recv(), Err(TryRecvError::Empty));
    }
    let (effects, _) = asks(&mut app, gone(1));
    assert!(effects.is_empty());
}

#[test]
fn a_certified_microphone_does_its_own_part_while_chosen() {
    use crate::certified::Does;
    let _alone = alone();
    let _turn = crate::certified::turn();
    let mut app = discord_server();
    let certified = |devices| Ask::Certified { client: 7, devices };
    let headset = Certified {
        id: "headset".into(),
        echo_cancellation: false,
        noise_suppression: true,
        gain_control: true,
    };
    let (_, mut done) = asks(&mut app, certified(vec![headset]));
    assert_eq!(done.try_recv().unwrap(), Ok(()));
    assert_eq!(app.microphone_does(), Does::default(), "none is chosen");
    app.state.voice.microphone = Some("webcam".into());
    assert_eq!(app.microphone_does(), Does::default());
    app.state.voice.microphone = Some("headset".into());
    let does = Does {
        cancel_echo: false,
        suppress_noise: true,
        control_gain: true,
    };
    assert_eq!(app.microphone_does(), does);
    // The system's own chosen again.
    app.apply(Event::Voice(app.state.voice.clone()));
    assert!(crate::certified::suppresses_noise());
    let mut system = app.state.voice.clone();
    system.microphone = None;
    app.apply(Event::Voice(system));
    assert!(!crate::certified::suppresses_noise());
    // Its app went.
    app.state.voice.microphone = Some("headset".into());
    asks(&mut app, gone(7));
    assert_eq!(app.microphone_does(), Does::default());
}

#[test]
fn the_persons_own_mute_or_deafening_stays_once_the_app_is_gone() {
    let _alone = alone();
    let mut app = discord_server();
    app.apply(in_lounge(&app, false, false));
    // The person unmutes what the app muted, then mutes again.
    asks(&mut app, changes(1, muted_change(true)));
    app.apply(in_lounge(&app, true, false));
    app.dispatch(Action::Voice(voice::Command::Mute(false)));
    app.apply(in_lounge(&app, false, false));
    app.dispatch(Action::Voice(voice::Command::Mute(true)));
    app.apply(in_lounge(&app, true, false));
    let (effects, _) = asks(&mut app, gone(1));
    assert!(voice_commands(&effects).is_empty());

    // Or deafens over it.
    app.apply(in_lounge(&app, false, false));
    asks(&mut app, changes(2, muted_change(true)));
    app.apply(in_lounge(&app, true, false));
    app.dispatch(Action::Voice(voice::Command::Deafen(true)));
    app.apply(in_lounge(&app, true, true));
    let (effects, _) = asks(&mut app, gone(2));
    assert!(voice_commands(&effects).is_empty());
}

#[test]
fn the_persons_own_choice_for_the_next_call_stays_once_the_app_is_gone() {
    let _alone = alone();
    let mut app = discord_server();
    let chosen = |app: &mut Application, muted, deafened| {
        set_next_call(NextCall { muted, deafened });
        app.dispatch(Action::VoiceChosen(Box::new(
            crate::voice_settings::Change {
                mute_next: Some(muted),
                deafen_next: Some(deafened),
                ..Default::default()
            },
        )))
    };
    asks(&mut app, changes(1, muted_change(true)));
    set_next_call(NextCall {
        muted: true,
        deafened: false,
    });
    let effects = chosen(&mut app, false, false);
    assert_eq!(
        borrowed(&effects),
        None,
        "the window keeps that it's the person's"
    );
    assert!(
        chosen(&mut app, true, false).is_empty(),
        "nothing more to keep"
    );
    let (effects, _) = asks(&mut app, gone(1));
    assert!(kept(&effects).is_empty());

    set_next_call(NextCall::default());
    asks(&mut app, changes(2, muted_change(true)));
    set_next_call(NextCall {
        muted: true,
        deafened: false,
    });
    chosen(&mut app, true, true);
    let (effects, _) = asks(&mut app, gone(2));
    assert!(kept(&effects).is_empty());
}

#[test]
fn undoing_an_apps_mute_leaves_the_person_deafened() {
    let _alone = alone();
    let mut app = discord_server();
    // The person has the next call start deafened.
    let deafened = |muted| NextCall {
        muted,
        deafened: true,
    };
    set_next_call(deafened(false));
    asks(&mut app, changes(1, muted_change(true)));
    set_next_call(deafened(true));
    let (effects, _) = asks(&mut app, gone(1));
    let undone = kept(&effects);
    assert_eq!(
        (undone[0].mute_next, undone[0].deafen_next),
        (Some(false), Some(true))
    );

    // The call that starts so, too.
    set_next_call(deafened(false));
    asks(&mut app, changes(2, muted_change(true)));
    set_next_call(deafened(true));
    let mut joining = app.state.voice.clone();
    joining.phase = voice::Phase::Joining;
    joining.room = Some(crate::discord::room_id("10", "14"));
    joining.muted = true;
    app.apply(Event::Voice(joining));
    app.dispatch(Action::DeafenOnJoin { unmuted: false });
    app.apply(in_lounge(&app, true, true));
    let (effects, _) = asks(&mut app, gone(2));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::DeafenUnmuted]
    ));
}

#[test]
fn a_change_the_app_makes_as_it_goes_is_undone_too() {
    use crate::volume;
    let _alone = alone();
    let mut app = discord_server();
    app.apply(in_lounge(&app, false, false));
    volume::set_microphone(volume::from_slider(120.0));
    let person = "rpc-hurried";
    // Neither the window nor the call took these yet.
    let quieter = Change {
        microphone_volume: Some(40),
        ..muted_change(true)
    };
    asks(&mut app, changes(1, quieter));
    let silence = Ask::Person {
        client: 1,
        user: person.into(),
        volume: Some(10),
        muted: Some(true),
        pan: Some([0.0; 2]),
    };
    asks(&mut app, silence);
    let (effects, _) = asks(&mut app, gone(1));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Mute(false)]
    ));
    let undone = kept(&effects);
    assert_eq!(undone[0].microphone_volume, Some(120));
    let of_person = |volume, muted| PersonChange {
        person: person.into(),
        volume,
        muted,
    };
    assert_eq!(undone[1].person, Some(of_person(Some(100), None)));
    assert_eq!(undone[2].person, Some(of_person(None, Some(false))));
    assert_eq!(volume::pan(person), [1.0; 2]);
}

#[test]
fn an_app_neither_mutes_nor_leaves_a_matrix_call() {
    let _alone = alone();
    let mut app = discord_server();
    let matrix = |app: &Application, phase| {
        let mut state = app.state.voice.clone();
        state.phase = phase;
        state.room = Some("!room:example.org".into());
        state.muted = true;
        Event::Voice(state)
    };
    // The next call starts as the app says, a Matrix one too.
    asks(&mut app, changes(1, muted_change(true)));
    set_next_call(NextCall {
        muted: true,
        deafened: true,
    });
    app.apply(matrix(&app, voice::Phase::Joining));
    app.apply(matrix(&app, voice::Phase::Connected));
    let settings = crate::discord_rpc::settings(&app.state.voice);
    assert_eq!(
        (settings.muted, settings.deafened),
        (true, true),
        "the next call's"
    );

    let (effects, mut done) = asks(&mut app, Ask::Leave);
    assert!(effects.is_empty());
    assert_eq!(done.try_recv().unwrap(), Ok(()));
    let (effects, mut done) = asks(&mut app, changes(1, muted_change(false)));
    assert!(effects.is_empty());
    assert!(
        done.try_recv()
            .unwrap()
            .unwrap_err()
            .contains("Matrix call")
    );
    let louder = Change {
        microphone_volume: Some(60),
        ..Default::default()
    };
    let (effects, mut done) = asks(&mut app, changes(1, louder));
    assert_eq!(
        done.try_recv(),
        Err(TryRecvError::Empty),
        "the window keeps it"
    );
    assert_eq!(kept(&effects)[0].microphone_volume, Some(60));

    // What goes back is the next call's.
    let (effects, _) = asks(&mut app, gone(1));
    assert!(voice_commands(&effects).is_empty());
    assert_eq!(kept(&effects)[0].mute_next, Some(false));
}

#[test]
fn an_account_that_stopped_has_its_apps_give_back_only() {
    let _alone = alone();
    let mut app = discord_server();
    crate::volume::set_speakers(crate::volume::from_slider(100.0));
    app.apply(in_lounge(&app, false, false));
    let quieter = Change {
        speaker_volume: Some(40),
        speaker: Some("headset".into()),
        ..muted_change(true)
    };
    asks(&mut app, changes(1, quieter));
    app.apply(in_lounge(&app, true, false));
    // It stopped before the window took these.
    let stopped = Arc::new(AtomicBool::new(true));
    let old = |app: &mut Application, ask: Ask| {
        let (reply, done) = oneshot::channel();
        let stopped = stopped.clone();
        (
            app.apply(Event::Rpc {
                ask,
                reply,
                stopped,
            }),
            done,
        )
    };
    let (effects, mut done) = old(&mut app, changes(1, muted_change(false)));
    assert!(effects.is_empty());
    assert!(done.try_recv().unwrap().is_err());
    let (reply, mut code) = oneshot::channel();
    app.apply(Event::RpcAuthorize {
        query: QUERY.into(),
        reply,
        stopped: stopped.clone(),
    });
    assert!(app.state.oauth.is_none());
    assert!(code.try_recv().unwrap().is_err());
    // Yapfast ended its connection: the mute stays and the rest goes back,
    // the speakers once a voice worker is sure to take them.
    let (effects, _) = old(&mut app, gone(1));
    assert!(voice_commands(&effects).is_empty());
    assert_eq!(kept(&effects)[0].speaker_volume, Some(100));
    let effects = app.apply(in_lounge(&app, true, false));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Speaker(None)]
    ));
}

#[test]
fn an_apps_dialog_closes_as_its_account_stops() {
    for stops in [Event::DiscordSwitched, Event::DiscordUnlinked] {
        let mut app = discord_server();
        let (_, mut code) = asks_authorization(&mut app);
        assert!(app.state.oauth.is_some());
        app.apply(stops);
        assert!(app.state.oauth.is_none());
        assert_eq!(code.try_recv(), Err(TryRecvError::Closed));
    }
}

#[test]
fn noise_suppression_comes_back_as_the_suppressor_it_was() {
    let _alone = alone();
    crate::noise::set(Suppressor::RNNoise);
    let mut app = discord_server();
    let quiet = Change {
        noise_suppression: Some(false),
        ..Default::default()
    };
    let (effects, _) = asks(&mut app, changes(1, quiet));
    let lent = serde_json::to_value(borrowed(&effects).unwrap()).unwrap();
    // The window turned it off, and Yapfast ended.
    crate::noise::set(Suppressor::Off);
    let mut app = discord_server();
    app.remember_borrowed_voice(serde_json::from_value(lent).unwrap());
    let effects = app.apply(Event::Voice(app.state.voice.clone()));
    assert_eq!(kept(&effects)[0].suppressor, Some(Suppressor::RNNoise));
}

/// The person's own change, as the window says of it.
fn person_changes(app: &mut Application, change: crate::voice_settings::Change) -> Vec<Effect> {
    app.dispatch(Action::VoiceChosen(Box::new(change)))
}

#[test]
fn what_the_person_changes_since_stays_once_the_app_is_gone() {
    let _alone = alone();
    let mut app = discord_server();
    crate::noise::set(Suppressor::RNNoise);
    let switches = Change {
        push_to_talk: Some(true),
        noise_suppression: Some(false),
        ..Default::default()
    };
    asks(&mut app, changes(1, switches));
    // Push to talk off and on again, and another suppressor.
    for on in [false, true] {
        let push = crate::voice_settings::Change {
            push_to_talk: Some(on),
            ..Default::default()
        };
        person_changes(&mut app, push);
    }
    let suppressor = crate::voice_settings::Change {
        suppressor: Some(Suppressor::DeepFilterNet),
        ..Default::default()
    };
    person_changes(&mut app, suppressor);
    crate::noise::set(Suppressor::DeepFilterNet);
    let (effects, _) = asks(&mut app, gone(1));
    assert!(kept(&effects).is_empty());
}

#[test]
fn quick_changes_go_back_to_how_it_was_before_the_first() {
    use crate::volume;
    let _alone = alone();
    let mut app = discord_server();
    let slider = |percent| volume::set_microphone(volume::from_slider(percent));
    let volume = |percent| {
        let change = Change {
            microphone_volume: Some(percent),
            ..Default::default()
        };
        changes(1, change)
    };
    slider(120.0);
    asks(&mut app, volume(40));
    slider(40.0);
    // The window hasn't taken the second as the third comes.
    asks(&mut app, volume(50));
    asks(&mut app, volume(60));
    slider(60.0);
    let (effects, _) = asks(&mut app, gone(1));
    assert_eq!(kept(&effects)[0].microphone_volume, Some(120));
}

#[cfg(feature = "plugins")]
#[test]
fn a_plugins_voice_change_is_the_persons() {
    use yapfast_plugin_api::call::VoiceSet;
    let _alone = alone();
    let mut app = discord_server();
    crate::volume::set_microphone(crate::volume::from_slider(120.0));
    let quieter = Change {
        microphone_volume: Some(40),
        ..Default::default()
    };
    asks(&mut app, changes(1, quieter));
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.calls").expect("an id");
    let louder = VoiceSet {
        input_volume: Some(70),
        ..VoiceSet::default()
    };
    app.plugins_call(&plugin, crate::plugins::state::AppCall::VoiceSet(louder));
    let (effects, _) = asks(&mut app, gone(1));
    assert!(kept(&effects).is_empty());
}

#[test]
fn the_calls_own_mute_goes_back_beneath_a_deafening() {
    let _alone = alone();
    let mut app = discord_server();
    let call = |app: &Application, muted, deafened, unmute_on_undeafen| {
        let mut state = app.state.voice.clone();
        state.phase = voice::Phase::Connected;
        state.room = Some(crate::discord::room_id("10", "14"));
        state.muted = muted;
        state.deafened = deafened;
        state.unmute_on_undeafen = unmute_on_undeafen;
        Event::Voice(state)
    };
    // The app deafens a call that talks, then unmutes it, which undeafens.
    app.apply(call(&app, false, false, false));
    let deafen = Change {
        deafened: Some(true),
        ..Default::default()
    };
    asks(&mut app, changes(1, deafen));
    app.apply(call(&app, true, true, true));
    asks(&mut app, changes(1, muted_change(false)));
    app.apply(call(&app, false, false, false));
    let (effects, _) = asks(&mut app, gone(1));
    assert!(
        voice_commands(&effects).is_empty(),
        "it talks and hears as before"
    );

    // The person deafened a call that talks, and the app mutes it beneath.
    app.apply(call(&app, true, true, true));
    asks(&mut app, changes(2, muted_change(true)));
    app.apply(call(&app, true, true, false));
    let (effects, _) = asks(&mut app, gone(2));
    assert!(
        matches!(
            voice_commands(&effects)[..],
            [voice::Command::DeafenUnmuted]
        ),
        "undeafened, it talks again"
    );

    // Muted before deafening, it stays muted beneath it.
    app.apply(call(&app, true, true, false));
    asks(&mut app, changes(3, muted_change(false)));
    app.apply(call(&app, false, false, false));
    let (effects, _) = asks(&mut app, gone(3));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Mute(true), voice::Command::Deafen(true)]
    ));
}

#[test]
fn an_app_yapfast_ended_leaves_its_mutes() {
    let _alone = alone();
    let mut app = discord_server();
    crate::volume::set_microphone(crate::volume::from_slider(120.0));
    crate::volume::set_speakers(crate::volume::from_slider(100.0));
    // It mutes the next call, which then starts.
    let quieter = Change {
        microphone_volume: Some(40),
        speaker_volume: Some(40),
        push_to_talk: Some(!crate::push_to_talk::on()),
        release_delay: Some(crate::push_to_talk::release_delay_ms() + 1),
        ..muted_change(true)
    };
    asks(&mut app, changes(1, quieter));
    set_next_call(NextCall {
        muted: true,
        deafened: false,
    });
    let mut joining = app.state.voice.clone();
    joining.phase = voice::Phase::Joining;
    joining.room = Some(crate::discord::room_id("10", "14"));
    joining.muted = true;
    app.apply(Event::Voice(joining));
    app.apply(in_lounge(&app, true, false));
    let ended = Ask::Gone {
        client: 1,
        ended: true,
    };
    let (effects, _) = asks(&mut app, ended);
    assert!(voice_commands(&effects).is_empty());
    let undone = kept(&effects);
    // How open the microphone is stays too.
    assert_eq!(
        (undone[0].microphone_volume, undone[0].push_to_talk),
        (None, None)
    );
    assert_eq!(undone[0].release_delay, None);
    assert_eq!(
        (undone[0].speaker_volume, undone[0].mute_next),
        (Some(100), None)
    );
}

#[test]
fn an_app_that_unmutes_beneath_a_deafening_opens_no_microphone() {
    let _alone = alone();
    let mut app = discord_server();
    app.apply(in_lounge(&app, true, true));
    let unmuted = Change {
        deafened: Some(true),
        ..muted_change(false)
    };
    let (effects, _) = asks(&mut app, changes(1, unmuted));
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::DeafenUnmuted]
    ));
    // Nor does the microphone it switches from, or to, for a moment.
    let switched = |muted| Change {
        microphone: Some("headset".into()),
        ..muted_change(muted)
    };
    let (effects, _) = asks(&mut app, changes(1, switched(false)));
    assert!(matches!(
        voice_commands(&effects)[..],
        [
            voice::Command::Microphone(Some(_)),
            voice::Command::Mute(false)
        ]
    ));
    let (effects, _) = asks(&mut app, changes(1, switched(true)));
    assert!(matches!(
        voice_commands(&effects)[..],
        [
            voice::Command::Mute(true),
            voice::Command::Microphone(Some(_))
        ]
    ));
}

#[test]
fn what_an_app_changed_goes_back_once_though_the_account_signed_out() {
    let _alone = alone();
    for gone_first in [true, false] {
        let mut app = discord_server();
        crate::volume::set_microphone(crate::volume::from_slider(120.0));
        let quieter = Change {
            microphone_volume: Some(40),
            speaker: Some("headset".into()),
            ..Default::default()
        };
        asks(&mut app, changes(1, quieter));
        let (_, mut code) = asks_authorization(&mut app);
        let volumes = |effects: &[Effect]| -> Vec<u16> {
            kept(effects)
                .iter()
                .filter_map(|change| change.microphone_volume)
                .collect()
        };
        let mut undone = vec![];
        if gone_first {
            undone.extend(asks(&mut app, gone(1)).0);
        }
        app.apply(Event::LoggedOut);
        assert_eq!(code.try_recv(), Err(TryRecvError::Closed), "refused");
        let (effects, _) = asks(&mut app, gone(1));
        assert!(voice_commands(&effects).is_empty(), "no voice worker");
        undone.extend(effects);
        // Signed in again, the voice worker says how the devices are.
        undone.extend(app.apply(Event::Voice(app.state.voice.clone())));
        assert_eq!(volumes(&undone), [120], "gone first: {gone_first}");
        assert!(matches!(
            voice_commands(&undone)[..],
            [voice::Command::Speaker(None)]
        ));
    }
}

#[test]
fn a_change_that_hasnt_shown_yet_goes_back_too() {
    use crate::volume;
    let _alone = alone();
    let mut app = discord_server();
    let to = |percent| {
        let change = Change {
            microphone_volume: Some(percent),
            ..Default::default()
        };
        changes(1, change)
    };
    volume::set_microphone(volume::from_slider(100.0));
    asks(&mut app, to(40));
    volume::set_microphone(volume::from_slider(40.0));
    // It goes before the window takes the second.
    asks(&mut app, to(60));
    let (effects, _) = asks(&mut app, gone(1));
    assert_eq!(kept(&effects)[0].microphone_volume, Some(100));
}

#[cfg(feature = "plugins")]
#[test]
fn a_plugins_volume_for_someone_is_the_persons() {
    use crate::plugins::{bridge::more_calls::MoreCall, state::AppCall};
    let _alone = alone();
    let mut app = discord_server();
    let person = "rpc-plugin-person";
    let silence = Ask::Person {
        client: 1,
        user: person.into(),
        volume: Some(10),
        muted: None,
        pan: None,
    };
    asks(&mut app, silence);
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.calls").expect("an id");
    let louder = MoreCall::SetPersonVolume {
        person: format!("discord:{person}"),
        stream: false,
        percent: 70,
    };
    app.plugins_call(&plugin, AppCall::More(louder));
    let (effects, _) = asks(&mut app, gone(1));
    assert!(kept(&effects).is_empty());
    crate::volume::set(crate::volume::Kind::Voice, person, 1.0);
}

#[test]
fn an_apps_mute_as_the_call_connects_stays() {
    let _alone = alone();
    // Whether or not it goes back.
    set_undoes_apps(false);
    let mut app = discord_server();
    let joins = |app: &mut Application| {
        let mut joining = app.state.voice.clone();
        joining.phase = voice::Phase::Joining;
        joining.room = Some(crate::discord::room_id("10", "14"));
        joining.muted = true;
        app.apply(Event::Voice(joining));
        let connected = in_lounge(app, true, false);
        app.apply(connected);
    };
    joins(&mut app);
    asks(&mut app, changes(1, muted_change(true)));
    assert!(app.dispatch(Action::UnmuteOnJoin).is_empty());
    assert!(
        app.dispatch(Action::DeafenOnJoin { unmuted: true })
            .is_empty()
    );

    // The next call takes the preference again.
    let mut left = app.state.voice.clone();
    left.phase = voice::Phase::Disconnected;
    app.apply(Event::Voice(left));
    joins(&mut app);
    let effects = app.dispatch(Action::UnmuteOnJoin);
    assert!(matches!(
        voice_commands(&effects)[..],
        [voice::Command::Mute(false)]
    ));
}
