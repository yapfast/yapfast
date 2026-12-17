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

/// FakeNitro's host side: while a plugin asks for them, the emoji and
/// stickers this account can't use are offered in the composer's picker and
/// suggestions, a send names them to the hook as Discord's markup, and a
/// picked sticker goes through the hook as a draft of its own, its answer's
/// text sent in its place. Reactions keep Discord's rule.
#[test]
#[cfg(feature = "discord")]
fn a_plugin_has_locked_emoji_and_stickers_offered_and_named_to_its_hook() {
    use crate::chat::DiscordCommand;
    use crate::plugins::prefs::{PickerOptions, Pref};
    use std::sync::Arc;
    use yapfast_discord::ready::{Channel, Emoji, Server};
    let backend = |effects: Vec<Effect>| -> Vec<Command> {
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Backend(command) => Some(command),
                _ => None,
            })
            .collect()
    };
    let text_sent = |sent: &[Command]| -> Vec<String> {
        sent.iter()
            .filter_map(|command| match command {
                Command::Send { body, files, .. } if files.is_empty() => Some(body.clone()),
                _ => None,
            })
            .collect()
    };
    let stickers_sent = |sent: &[Command]| -> Vec<String> {
        sent.iter()
            .filter_map(|command| match command {
                Command::Discord(DiscordCommand::SendSticker { id, .. }) => Some(id.clone()),
                _ => None,
            })
            .collect()
    };
    let emoji = |id: &str, name: &str, animated, available| Emoji {
        id: id.into(),
        name: name.into(),
        animated,
        available,
    };
    let mut app = connected();
    // No Nitro: "Test"'s still emoji are usable in its channel, its animated
    // one and the one its boosts no longer cover aren't; "Other"'s aren't.
    app.apply(discord_event(yapfast_discord::service::Snapshot {
        status: yapfast_discord::service::Status::Online,
        servers: vec![
            MarkedServer::from(Server {
                id: "10".into(),
                name: "Test".into(),
                text_channels: vec![Channel {
                    id: "21".into(),
                    name: "general".into(),
                    ..Default::default()
                }],
                emojis: vec![
                    emoji("3", "dance", true, true),
                    emoji("4", "pog", false, true),
                    emoji("6", "gone", false, false),
                ]
                .into(),
                ..Default::default()
            }),
            MarkedServer::from(Server {
                id: "30".into(),
                name: "Other".into(),
                emojis: vec![
                    emoji("5", "wave", false, true),
                    emoji("8", "pog", false, true),
                ]
                .into(),
                stickers: Arc::new(vec![yapfast_discord::stickers::Sticker {
                    id: "7".into(),
                    name: "Hi".into(),
                    format: 1,
                    unavailable: false,
                    ..Default::default()
                }]),
                ..Default::default()
            }),
        ],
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
    let room = Some("discord:10:21");
    let usable = |sets: &[crate::chat::EmojiSet]| -> Vec<String> {
        let mut ids: Vec<String> = sets
            .iter()
            .flat_map(|set| &set.emoji)
            .filter(|emoji| emoji.usable)
            .map(|emoji| emoji.id.clone())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(usable(&app.chat_emoji_sets_for(room)), ["4"]);
    assert_eq!(
        app.locked_emoji_in("discord:10:21", "hi :wave:"),
        ("hi :wave:".to_owned(), Vec::new()),
        "nothing is named while no plugin asks"
    );
    app.dispatch(Action::OpenStickers);
    assert!(
        stickers_sent(&backend(app.dispatch(Action::PickSticker("7".into())))).is_empty(),
        "another server's sticker can't go without Nitro"
    );

    ask(
        &mut app,
        Pref::Picker(Some(PickerOptions {
            locked_emoji: Some(true),
            locked_stickers: Some(true),
            ..PickerOptions::default()
        })),
    );
    // Every emoji offered, the uncovered one too; a reaction keeps the rule.
    assert_eq!(
        usable(&app.chat_emoji_sets_for(room)),
        ["3", "4", "5", "6", "8"]
    );
    assert_eq!(usable(&app.emoji_sets_for(room)), ["4"]);
    assert_eq!(usable(&app.chat_usable_emoji()), ["3", "4", "5", "6", "8"]);

    // A send names the locked ones as Discord's markup; a name usable here
    // stays the usable one's, and code is left alone.
    let (body, locked) =
        app.locked_emoji_in("discord:10:21", "hi :wave: :dance: :pog: `:wave:` :gone:");
    assert_eq!(body, "hi <:wave:5> <a:dance:3> :pog: `:wave:` <:gone:6>");
    let named: Vec<(&str, &str, bool, &str)> = locked
        .iter()
        .map(|emoji| {
            (
                emoji.id.as_str(),
                emoji.name.as_str(),
                emoji.animated,
                emoji.server.as_str(),
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            ("3", "dance", true, "10"),
            ("6", "gone", false, "10"),
            ("5", "wave", false, "30")
        ]
    );
    // Sent with no plugin to rewrite it, the markup goes as written.
    app.dispatch(Action::SetDraft("hi :wave: :pog:".into()));
    let sent = backend(app.dispatch(Action::Send));
    assert_eq!(text_sent(&sent), ["hi <:wave:5> <:pog:4>"]);
    app.dispatch(Action::OpenStickers);
    assert!(backend(app.dispatch(Action::PickSticker("7".into()))).is_empty());
    assert!(app.state.stickers.open, "the pending send keeps its slot");
    app.apply(Event::SendResult {
        room: "discord:10:21".into(),
        body: "hi <:wave:5> <:pog:4>".into(),
        result: Ok(()),
    });

    // A locked sticker is offered, and with no chain to run it goes as it
    // was picked, as a chain that fails lets it.
    app.dispatch(Action::OpenStickers);
    assert!(app.state.stickers.unlocked);
    assert_eq!(app.state.stickers.locked_server(false, "7"), Some("30"));
    let sent = backend(app.dispatch(Action::PickSticker("7".into())));
    assert_eq!(stickers_sent(&sent), ["7"]);

    // The chain's answer: the sticker taken out, its link in its place, sent
    // as a message of its own; the composer's text stays.
    app.dispatch(Action::SetDraft("still typing".into()));
    let link = "[Hi](https://media.discordapp.net/stickers/7.png?size=160&name=Hi&lossless=true)";
    let answered = |stickers: Vec<String>| yapfast_plugin_api::hook::Draft {
        room: "discord:10:21".into(),
        body: link.into(),
        stickers: Some(stickers),
        ..Default::default()
    };
    app.plugins_sticker_decided(
        "discord:10:21".into(),
        crate::plugins::state::PreSend::Held { id: 1 },
    );
    assert_eq!(app.state.draft(), "still typing");
    app.dispatch(Action::OpenStickers);
    assert!(backend(app.dispatch(Action::PickSticker("7".into()))).is_empty());
    assert!(app.state.stickers.open, "the pending send keeps its slot");
    let sent = backend(
        app.apply(Event::Plugin(crate::application::plugins::News::Notice(
            crate::plugins::state::Notice::SendReady {
                id: 1,
                draft: answered(Vec::new()),
            },
        ))),
    );
    assert_eq!(text_sent(&sent), [link]);
    assert!(stickers_sent(&sent).is_empty());
    assert_eq!(app.state.draft(), "still typing");
    app.dispatch(Action::SetDraft(link.into()));
    app.apply(Event::SendResult {
        room: "discord:10:21".into(),
        body: link.into(),
        result: Ok(()),
    });
    assert_eq!(app.state.draft(), link, "even an identical draft stays");
    app.dispatch(Action::SetDraft("still typing".into()));
    // One that keeps the sticker sends it.
    app.plugins_sticker_decided(
        "discord:10:21".into(),
        crate::plugins::state::PreSend::Held { id: 2 },
    );
    assert_eq!(app.state.draft(), "still typing");
    let sent = backend(
        app.apply(Event::Plugin(crate::application::plugins::News::Notice(
            crate::plugins::state::Notice::SendReady {
                id: 2,
                draft: yapfast_plugin_api::hook::Draft {
                    body: String::new(),
                    ..answered(vec!["7".into()])
                },
            },
        ))),
    );
    assert_eq!(stickers_sent(&sent), ["7"]);
    assert!(text_sent(&sent).is_empty());
}
