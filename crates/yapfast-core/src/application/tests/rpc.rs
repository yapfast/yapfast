//! What apps ask over Discord's RPC.

use std::sync::Arc;

use tokio::sync::oneshot::{self, error::TryRecvError};
use yapfast_discord::rpc_client::{Ask, Certified, Change};

use super::*;
use crate::voice_settings::{NextCall, alone, set_next_call};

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
fn an_apps_mute_as_the_call_connects_stays() {
    let _alone = alone();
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
