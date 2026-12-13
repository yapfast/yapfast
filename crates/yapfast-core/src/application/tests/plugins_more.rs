//! Round 14b in the application: what plugins ask of Yapfast's surfaces.

use super::*;
use crate::plugins::slots::{Output, Slots};
use crate::plugins::ui::PluginName;

/// A Discord channel open, with one plugin's slots kept.
fn discord_channel() -> Application {
    use yapfast_discord::ready::{Channel, Server};
    let mut app = connected();
    app.apply(discord_event(yapfast_discord::service::Snapshot {
        status: yapfast_discord::service::Status::Online,
        servers: vec![MarkedServer::from(Server {
            id: "10".into(),
            name: "Test".into(),
            text_channels: vec![Channel {
                id: "21".into(),
                name: "general".into(),
                ..Default::default()
            }],
            ..Default::default()
        })],
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom("discord:10:21".into()));
    app.apply(Event::Timeline {
        room: "discord:10:21".into(),
        messages: timeline(vec![]),
    });
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![PluginName {
        id: "com.example.picky".into(),
        name: "Picky".into(),
    }])));
    app
}

fn ask(app: &mut Application, pref: crate::plugins::prefs::Pref) {
    let slots = app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.apply(Output::Pref {
        plugin: "com.example.picky".into(),
        pref,
    }));
}

/// A plugin that asks a picked GIF and sticker go into the composer has
/// them do so, and the GIF tab opens on the favourites.
#[test]
fn a_plugin_has_picks_go_into_the_composer() {
    use crate::chat::Gif;
    use crate::plugins::prefs::{PickerOptions, Pref};
    let mut app = discord_channel();
    ask(
        &mut app,
        Pref::Picker(Some(PickerOptions {
            gif_insert: Some(true),
            gifs_favourites: Some(true),
            ..PickerOptions::default()
        })),
    );
    assert_eq!(app.plugin_picker().gif_insert, Some(true));
    app.dispatch(Action::OpenGifs);
    assert_eq!(app.state.gifs.view, crate::application::GifView::Favorites);
    app.state.gifs.results = vec![Gif {
        id: Some("id-cat".into()),
        url: "https://klipy.com/gifs/cat".into(),
        src: "https://static.klipy.com/cat.webp".into(),
        ..Default::default()
    }];
    app.dispatch(Action::SetDraft("Look".into()));
    let effects = app.dispatch(Action::PickGif {
        url: "https://klipy.com/gifs/cat".into(),
        insert: false,
    });
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Backend(Command::Send { .. }))),
        "nothing sent"
    );
    assert_eq!(app.state.draft(), "Look https://klipy.com/gifs/cat");

    // Taken back, a pick sends again.
    ask(&mut app, Pref::Picker(None));
    assert_eq!(app.plugin_picker(), PickerOptions::default());
}

/// A plugin's voice speed is what a voice message plays at.
#[test]
fn a_plugins_media_options_are_read_back_together() {
    use crate::plugins::prefs::{MediaOptions, Pref};
    let mut app = discord_channel();
    ask(
        &mut app,
        Pref::Media(Some(MediaOptions {
            voice_speed: Some(1.5),
            viewer_zoom: Some(true),
            ..MediaOptions::default()
        })),
    );
    let media = app.plugin_media();
    assert_eq!(media.voice_speed, Some(1.5));
    assert_eq!(media.viewer_zoom, Some(true));
    assert_eq!(media.video_loop, None);
}

/// A plugin that hides cameras (`voice.hide_video`) takes the hidden
/// people's video out of the call, never this account's own, and gives it
/// back when it shows them again; a fresh call state is hidden again.
#[test]
fn a_plugin_hides_other_peoples_cameras() {
    use crate::plugins::prefs::{HiddenVideo, Pref};
    let mut app = discord_channel();
    let person = |id: &str, local: bool| crate::voice::Participant {
        id: id.into(),
        user: id.into(),
        person: id.into(),
        local,
        muted: false,
        deafened: false,
        server_muted: false,
        speaking_blocked: false,
        server_deafened: false,
        speaking: false,
        connected: true,
        problem: None,
        streaming: false,
        video: Some(crate::picture::Feed::new()),
        avatar: None,
    };
    let call = crate::voice::State {
        participants: vec![person("1", true), person("2", false), person("3", false)],
        ..crate::voice::State::default()
    };
    app.apply(Event::Voice(call.clone()));
    let cameras = |app: &Application| -> Vec<bool> {
        app.state
            .voice
            .participants
            .iter()
            .map(|person| person.video.is_some())
            .collect()
    };
    assert_eq!(cameras(&app), [true, true, true]);
    ask(
        &mut app,
        Pref::HideVideo(Some(HiddenVideo {
            all: false,
            people: vec!["3".into()],
        })),
    );
    app.dispatch(Action::DismissVoiceError);
    assert_eq!(cameras(&app), [true, true, false]);
    ask(
        &mut app,
        Pref::HideVideo(Some(HiddenVideo {
            all: true,
            people: Vec::new(),
        })),
    );
    app.dispatch(Action::DismissVoiceError);
    assert_eq!(cameras(&app), [true, false, false]);
    // The call's state comes again: still hidden.
    app.apply(Event::Voice(call));
    assert_eq!(cameras(&app), [true, false, false]);
    ask(&mut app, Pref::HideVideo(None));
    app.dispatch(Action::DismissVoiceError);
    assert_eq!(cameras(&app), [true, true, true]);
}

/// A channel says its category, which `rooms.get` answers by its id; a
/// group DM says it is one, and a DM with one person doesn't.
#[test]
fn a_channel_names_its_category_and_a_group_dm_says_so() {
    use crate::application::preview::preview_room;
    use crate::plugins::world::{World, room_view};
    let general = ChatRoom {
        category: "Text Channels".into(),
        category_id: Some("discord:1:9".into()),
        ..preview_room("discord:1:2", "general", false, 3)
    };
    let group = preview_room("discord:@me:5", "Ann, Bob", true, 3);
    let one = ChatRoom {
        person: Some("7".into()),
        ..preview_room("discord:@me:6", "Ann", true, 2)
    };
    let world = World::new("0.3.0");
    world.publish_lists(
        1,
        vec![
            room_view(&general, None, &Default::default()),
            room_view(&group, None, &Default::default()),
        ],
    );
    let listed = world.room("discord:1:2").expect("the channel");
    assert_eq!(listed.category_id.as_deref(), Some("discord:1:9"));
    assert_eq!(listed.category_name.as_deref(), Some("Text Channels"));
    assert!(!listed.category && !listed.group);
    let category = world.room("discord:1:9").expect("its category");
    assert!(category.category);
    assert_eq!(category.name, "Text Channels");
    assert_eq!(category.server.as_deref(), Some("1"));
    assert!(world.room("discord:@me:5").expect("the group").group);
    assert!(!room_view(&one, None, &Default::default()).group);
}

/// A notification a plugin answers `quiet` shows without its sound, and
/// one answered without it shows with it.
#[test]
fn a_gating_plugin_may_show_a_notification_without_its_sound() {
    use crate::plugins::bridge::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::hook::NotificationPending;
    let data = tempfile::tempdir().expect("a data folder");
    let mut app = discord_channel();
    let wake: std::sync::Arc<dyn Fn(crate::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins =
        crate::plugins::state::PluginState::open(data.path(), "0.1.0", wake).expect("plugins");
    app.state.plugins = Some(Box::new(plugins));
    let alert = |title: &str| chat::Alert {
        room: "discord:10:21".into(),
        account: String::new(),
        title: title.into(),
        body: "hi".into(),
        picture: None,
        call: false,
        mention: false,
        quiet: false,
        volume: None,
        plugin: None,
    };
    for (id, quiet) in [(1, true), (2, false)] {
        let plugins = app.state.plugins.as_mut().expect("plugins");
        plugins.held_alerts.push((id, alert("Ann"), true));
        let effects = app.plugins_more_notice(MoreNotice::Notification {
            id,
            shown: Shown::Changed(Box::new(NotificationPending {
                show: true,
                quiet,
                ..NotificationPending::default()
            })),
        });
        let [Effect::Notify(shown)] = effects.as_slice() else {
            panic!("one notification");
        };
        assert_eq!(shown.quiet, quiet);
    }
}

/// A plugin's `voice_loop` starts a voice message again when it plays to
/// its end; without it, it stays stopped, and a pause is no end.
#[test]
fn a_plugins_voice_loop_plays_a_voice_message_again() {
    use crate::plugins::prefs::{MediaOptions, Pref};
    let mut app = discord_channel();
    app.apply(Event::Timeline {
        room: "discord:10:21".into(),
        messages: vec![Arc::new(ChatMessage {
            id: "1".into(),
            item: "d:1".into(),
            voice: Some(chat::VoiceMessage {
                duration_ms: 5000,
                waveform: [0, 128, 255].into(),
            }),
            ..Default::default()
        })],
    });
    let play_to_the_end = |app: &mut Application| {
        app.dispatch(Action::ToggleVoiceMessage("d:1".into()));
        let playing = app.state.voice_message.clone().expect("playing");
        app.apply(Event::VoiceMessage(Some(chat::VoicePlayback {
            loading: false,
            position_ms: 4900,
            ..playing.clone()
        })));
        app.apply(Event::VoiceMessage(Some(chat::VoicePlayback {
            loading: false,
            playing: false,
            position_ms: 0,
            ..playing
        })))
    };
    let again = |effects: &[Effect]| {
        effects.iter().any(|effect| {
            matches!(effect, Effect::Backend(Command::PlayVoiceMessage { item, .. }) if item == "d:1")
        })
    };
    assert!(
        !again(&play_to_the_end(&mut app)),
        "no loop of Yapfast's own"
    );
    ask(
        &mut app,
        Pref::Media(Some(MediaOptions {
            voice_loop: Some(true),
            ..MediaOptions::default()
        })),
    );
    assert!(again(&play_to_the_end(&mut app)), "the plugin's loop");
    // Paused part way: no end.
    let playing = app.state.voice_message.clone().expect("playing again");
    app.dispatch(Action::ToggleVoiceMessage("d:1".into()));
    let effects = app.apply(Event::VoiceMessage(Some(chat::VoicePlayback {
        loading: false,
        playing: false,
        position_ms: 1200,
        ..playing
    })));
    assert!(!again(&effects));
}

/// A gating plugin's `volume` carries to the notification's sound, cut to
/// 100 percent; none leaves it as loud as the settings say.
#[test]
fn a_gating_plugin_sets_a_notifications_volume() {
    use crate::plugins::bridge::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::hook::NotificationPending;
    let data = tempfile::tempdir().expect("a data folder");
    let mut app = discord_channel();
    let wake: std::sync::Arc<dyn Fn(crate::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins =
        crate::plugins::state::PluginState::open(data.path(), "0.1.0", wake).expect("plugins");
    app.state.plugins = Some(Box::new(plugins));
    let alert = chat::Alert {
        room: "discord:10:21".into(),
        account: String::new(),
        title: "Ann".into(),
        body: "hi".into(),
        picture: None,
        call: false,
        mention: false,
        quiet: false,
        volume: None,
        plugin: None,
    };
    for (id, asked, shown) in [
        (1, Some(30), Some(30)),
        (2, Some(250), Some(100)),
        (3, None, None),
    ] {
        let plugins = app.state.plugins.as_mut().expect("plugins");
        plugins.held_alerts.push((id, alert.clone(), true));
        let effects = app.plugins_more_notice(MoreNotice::Notification {
            id,
            shown: Shown::Changed(Box::new(NotificationPending {
                show: true,
                volume: asked,
                ..NotificationPending::default()
            })),
        });
        let [Effect::Notify(notified)] = effects.as_slice() else {
            panic!("one notification");
        };
        assert_eq!(notified.volume, shown);
    }
}
