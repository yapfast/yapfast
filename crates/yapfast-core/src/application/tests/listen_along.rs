//! Listening along to someone's Spotify: the card's Listen Along picks the
//! song from the presences kept, the session's word is kept, Discord's
//! "Sorry pal" dialog follows its Premium check, the party names its
//! listeners, and the plugins' SpotifyCrack switches reach Discord.

use super::*;
use crate::application::listen_along::{
    NOT_YOURSELF, NOTHING_TO_FOLLOW, PREMIUM_SITE, PartyMember,
};
use crate::chat::{
    Activity, ActivityKind, Friend, ListenAlongEnd, ListenAlongStart, ListenAlongStatus, Presence,
};

const SONG: &str = "5hONokeHHItAVGf3rgnncY";

fn song(party: &str, sync: bool) -> Activity {
    let mut song = Activity::new(ActivityKind::Listening, "Spotify");
    song.details = Some("Song".into());
    song.state = Some("Ann; Bo".into());
    song.sync_id = Some(SONG.into());
    song.sync = sync;
    song.party_id = Some(party.to_owned().into());
    song.start = Some(1_000);
    song.end = Some(100_000);
    song
}

fn friend(id: &str, activities: Vec<Activity>) -> Friend {
    Friend {
        id: id.into(),
        name: format!("Friend {id}"),
        nickname: None,
        avatar: None,
        decoration: None,
        presence: Some(Presence::Online),
        activity: None,
        activities: activities.into(),
        since: None,
        style: None,
    }
}

fn listening(app: &mut Application) -> Option<ListenAlongStart> {
    let effects = app.dispatch(Action::ListenAlong("2".into()));
    effects.into_iter().find_map(|effect| match effect {
        Effect::Backend(Command::Discord(DiscordCommand::ListenAlong(start))) => {
            start.map(|start| *start)
        }
        _ => None,
    })
}

#[test]
fn listen_along_starts_from_the_friends_song_and_does_nothing_where_discord_cant() {
    let mut app = connected();
    app.state.discord_user = Some("1".into());
    app.state.friends = vec![friend("2", vec![song("spotify:2", true)])];
    let start = listening(&mut app).expect("the session is told to follow");
    assert_eq!(
        start,
        ListenAlongStart {
            user: "2".into(),
            party: "spotify:2".into(),
            track: SONG.into(),
            start_ms: Some(1_000),
        }
    );
    assert_eq!(
        app.state.listen_along,
        ListenAlongStatus::Starting { host: "2".into() }
    );
    // Stopping goes to the session; off, there's nothing to stop.
    let effects = app.dispatch(Action::StopListenAlong);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::ListenAlong(None)
        ))]
    ));
    app.apply(Event::ListenAlong(ListenAlongStatus::Off));
    assert!(app.dispatch(Action::StopListenAlong).is_empty());

    // One's own card, and a friend whose song can't be played along to:
    // Discord's buttons can't be clicked there, so nothing is said;
    // `listen_along_for` says why in Discord's words.
    app.state.notice = None;
    assert!(app.dispatch(Action::ListenAlong("1".into())).is_empty());
    assert_eq!(app.listen_along_for("1").err(), Some(NOT_YOURSELF));
    app.state.friends = vec![friend("2", vec![song("spotify:2", false)])];
    assert!(listening(&mut app).is_none());
    assert_eq!(app.listen_along_for("2").err(), Some(NOTHING_TO_FOLLOW));
    app.state.friends = vec![friend("2", vec![])];
    assert!(listening(&mut app).is_none());
    assert_eq!(app.state.notice, None);
}

#[test]
fn discords_premium_dialog_shows_and_upgrade_opens_spotifys_page() {
    let mut app = connected();
    app.apply(Event::ListenAlong(ListenAlongStatus::Following {
        host: "2".into(),
        party: "spotify:2".into(),
        track: SONG.into(),
    }));
    assert_eq!(app.state.listen_along.host(), Some("2"));
    assert_eq!(app.state.listen_along.party(), Some("spotify:2"));
    // Ends say nothing, as Discord's client says nothing.
    for why in [
        ListenAlongEnd::Asked,
        ListenAlongEnd::HostStopped,
        ListenAlongEnd::Paused,
        ListenAlongEnd::NoDevice,
    ] {
        app.apply(Event::ListenAlong(ListenAlongStatus::Stopped {
            host: "2".into(),
            why,
        }));
        assert_eq!(app.state.listen_along.host(), None);
        assert_eq!(app.state.notice, None);
        assert!(!app.state.spotify_not_premium);
    }
    // The Premium check refused: Discord's dialog.
    app.apply(Event::SpotifyNotPremium);
    assert!(app.state.spotify_not_premium);
    assert!(
        app.dispatch(Action::CloseSpotifyPremium { upgrade: false })
            .is_empty()
    );
    assert!(!app.state.spotify_not_premium);
    app.apply(Event::SpotifyNotPremium);
    let effects = app.dispatch(Action::CloseSpotifyPremium { upgrade: true });
    assert!(
        matches!(effects.as_slice(), [Effect::OpenPage(page)] if page == PREMIUM_SITE),
        "Spotify's Premium page opens"
    );
    assert!(!app.state.spotify_not_premium);
}

#[test]
fn play_on_spotify_asks_for_the_hosts_song_and_auto_pause_is_told() {
    let mut app = connected();
    app.state.discord_user = Some("1".into());
    app.state.friends = vec![friend("2", vec![song("spotify:2", true)])];
    let effects = app.dispatch(Action::PlayOnSpotify("2".into()));
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::Backend(Command::Discord(DiscordCommand::PlayOnSpotify { track, kind, context: None }))]
                if track == SONG && kind == "track"
        ),
        "the session is asked to play the song"
    );
    app.apply(Event::SpotifyAutoPaused);
    assert!(
        app.state.spotify_auto_paused,
        "the window is told, for its corner card"
    );
    assert_eq!(app.state.notice, None, "no strip over the chat");
    assert!(
        app.dispatch(Action::CloseSpotifyAutoPaused).is_empty(),
        "its X asks nothing of Discord"
    );
    assert!(!app.state.spotify_auto_paused);
}

#[test]
fn talking_in_a_call_here_is_told_to_discord_once_per_change() {
    use crate::voice::{Participant, Phase, State};
    let mut app = connected();
    let mut call = State {
        room: Some("discord:1:5".into()),
        phase: Phase::Connected,
        ..State::default()
    };
    call.participants = vec![Participant {
        id: "1".into(),
        user: "Me".into(),
        person: "1".into(),
        local: true,
        muted: false,
        deafened: false,
        server_muted: false,
        speaking_blocked: false,
        server_deafened: false,
        speaking: true,
        connected: true,
        problem: None,
        streaming: false,
        video: None,
        avatar: None,
    }];
    let told = |effects: &[Effect]| -> Vec<bool> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Backend(Command::Discord(DiscordCommand::Transmitting(talking))) => {
                    Some(*talking)
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(told(&app.apply(Event::Voice(call.clone()))), [true]);
    assert_eq!(
        told(&app.apply(Event::Voice(call.clone()))),
        Vec::<bool>::new()
    );
    call.participants[0].speaking = false;
    assert_eq!(told(&app.apply(Event::Voice(call.clone()))), [false]);
}

#[test]
fn the_party_names_its_listeners_with_the_host_first() {
    let mut app = connected();
    app.state.discord_user = Some("1".into());
    app.state.discord_activities = vec![song("spotify:2", true)].into();
    app.state.friends = vec![
        friend("3", vec![song("spotify:2", true)]),
        friend("2", vec![song("spotify:2", true)]),
        friend("4", vec![song("spotify:4", true)]),
    ];
    let party = app.state.spotify_party("spotify:2");
    let ids: Vec<&str> = party.iter().map(|member| member.id.as_str()).collect();
    assert_eq!(
        ids,
        ["2", "1", "3"],
        "the host, then this account and a friend"
    );
    assert_eq!(
        party[0],
        PartyMember {
            id: "2".into(),
            name: "Friend 2".into(),
            avatar: None,
        }
    );
    assert!(app.state.spotify_party("spotify:9").is_empty());
    let (activity, member) = app.state.spotify_activity_of("4").expect("Friend 4's song");
    assert_eq!(activity.party_id.as_deref(), Some("spotify:4"));
    assert_eq!(member.name, "Friend 4");
}

/// `spotify.set_overrides`: each switch on while any plugin has it on,
/// told to Discord when that changes, gone with the plugin, and told again
/// to a session that just connected.
#[cfg(feature = "plugins")]
#[test]
fn the_plugins_spotifycrack_switches_reach_discord_and_go_with_the_plugin() {
    use crate::chat::SpotifyOverrides;
    use crate::plugins::bridge::more_calls::MoreCall;
    use crate::plugins::slots::Slots;
    use crate::plugins::ui::PluginName;
    use yapfast_plugin_api::call::{HostReturn, SpotifySetOverrides};
    let crack = yapfast_plugin_api::PluginId::parse("io.example.crack").expect("an id");
    let other = yapfast_plugin_api::PluginId::parse("io.example.other").expect("an id");
    let mut app = connected();
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![
        PluginName {
            id: crack.to_string(),
            name: "Crack".into(),
        },
        PluginName {
            id: other.to_string(),
            name: "Other".into(),
        },
    ])));
    let told = |effects: &[Effect]| -> Vec<SpotifyOverrides> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Backend(Command::Discord(DiscordCommand::SpotifyOverrides(told))) => {
                    Some(*told)
                }
                _ => None,
            })
            .collect()
    };
    let (effects, answer) = app.plugins_more_call(
        &crack,
        MoreCall::SpotifySetOverrides(SpotifySetOverrides {
            premium: true,
            no_auto_pause: true,
            keep_activity_on_idle: false,
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    let both = SpotifyOverrides {
        premium: true,
        no_auto_pause: true,
        keep_activity_on_idle: false,
    };
    assert_eq!(told(&effects), [both]);
    // The same again tells nothing; another plugin adds its switch.
    let (effects, _) = app.plugins_more_call(
        &crack,
        MoreCall::SpotifySetOverrides(SpotifySetOverrides {
            premium: true,
            no_auto_pause: true,
            keep_activity_on_idle: false,
        }),
    );
    assert!(told(&effects).is_empty());
    let (effects, _) = app.plugins_more_call(
        &other,
        MoreCall::SpotifySetOverrides(SpotifySetOverrides {
            keep_activity_on_idle: true,
            ..SpotifySetOverrides::default()
        }),
    );
    assert_eq!(
        told(&effects),
        [SpotifyOverrides {
            keep_activity_on_idle: true,
            ..both
        }]
    );
    // The first plugin stops: its switches go with it.
    let effects = app.plugins_forget(&crack);
    assert_eq!(
        told(&effects),
        [SpotifyOverrides {
            keep_activity_on_idle: true,
            ..SpotifyOverrides::default()
        }]
    );
    // A session that just learned whose account it is hears them again.
    let snapshot = yapfast_discord::service::Snapshot {
        user_id: Some("1".into()),
        ..Default::default()
    };
    app.state.discord_user = None;
    let effects = app.apply(Event::Discord(std::sync::Arc::new(snapshot)));
    assert_eq!(
        told(&effects),
        [SpotifyOverrides {
            keep_activity_on_idle: true,
            ..SpotifyOverrides::default()
        }]
    );
    // `{}` takes the last one back.
    let (effects, _) = app.plugins_more_call(
        &other,
        MoreCall::SpotifySetOverrides(SpotifySetOverrides::default()),
    );
    assert_eq!(told(&effects), [SpotifyOverrides::default()]);
}

/// A tester's screenshot: the Listening Along panel showed the host, then
/// a teal circle with a "1", this account's id, where its own face and
/// name belonged. The party took them from the profile card, which is
/// fetched late (or never) and left the user id as the name.
#[test]
fn the_party_pictures_this_account_as_its_card_does_without_a_profile() {
    let mut app = connected();
    app.state.discord_user = Some("1".into());
    app.state.discord_activities = vec![song("spotify:2", true)].into();
    app.state.friends = vec![friend("2", vec![song("spotify:2", true)])];
    app.state.account_profile = None;
    app.state.account_name = Some("Xoey".into());
    app.state.account_avatar = Some("https://cdn.example/xoey.png".into());
    let party = app.state.spotify_party("spotify:2");
    assert_eq!(
        party[1],
        PartyMember {
            id: "1".into(),
            name: "Xoey".into(),
            avatar: Some("https://cdn.example/xoey.png".into()),
        },
        "the card's name and avatar, with no profile loaded"
    );
    let (_, own) = app.state.spotify_activity_of("1").expect("Its own song");
    assert_eq!(own.name, "Xoey");
}

#[test]
fn the_party_never_names_this_account_by_its_id() {
    let mut app = connected();
    app.state.discord_user = Some("1474960899340107838".into());
    app.state.discord_activities = vec![song("spotify:2", true)].into();
    app.state.account_profile = None;
    let (_, own) = app
        .state
        .spotify_activity_of("1474960899340107838")
        .expect("Its own song");
    assert_eq!(own.name, "", "no name yet, not the id");
    assert_eq!(own.avatar, None);
    // The profile fills in what the card hasn't got.
    app.state.account_profile = Some(Arc::new(crate::chat::Profile {
        id: "1474960899340107838".into(),
        name: "Profile Name".into(),
        avatar: Some("https://cdn.example/profile.png".into()),
        ..Default::default()
    }));
    let (_, own) = app
        .state
        .spotify_activity_of("1474960899340107838")
        .expect("Its own song");
    assert_eq!(own.name, "Profile Name");
    assert_eq!(
        own.avatar.as_deref(),
        Some("https://cdn.example/profile.png")
    );
    // The card's own name wins over the profile's.
    app.state.account_name = Some("Card Name".into());
    let (_, own) = app
        .state
        .spotify_activity_of("1474960899340107838")
        .expect("Its own song");
    assert_eq!(own.name, "Card Name");
}
