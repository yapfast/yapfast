//! Round 20 in the application: the APIs the waiting ports asked for.

use super::*;

/// A room says what kind it is, its thread's parent, a voice channel's user
/// limit, whether it's locked or read-only, and a group DM's other members;
/// a plain text channel says the kind alone.
#[test]
fn a_room_says_its_kind_limit_lock_and_group_members() {
    use crate::application::preview::preview_room;
    use crate::plugins::world::room_view;
    let plain = room_view(
        &preview_room("discord:1:2", "general", false, 3),
        None,
        &Default::default(),
    );
    assert_eq!(plain.kind, "text");
    let json = serde_json::to_value(&plain).expect("json");
    for absent in ["parent", "user_limit", "locked", "read_only", "members"] {
        assert!(json.get(absent).is_none(), "{absent} left out at none");
    }
    let voice = ChatRoom {
        voice: true,
        voice_limit: std::num::NonZeroU8::new(5),
        join_locked: true,
        ..preview_room("discord:1:3", "Lounge", false, 3)
    };
    let view = room_view(&voice, None, &Default::default());
    assert_eq!(
        (view.kind.as_str(), view.user_limit, view.locked),
        ("voice", Some(5), true)
    );
    let stage = ChatRoom {
        voice: true,
        mark: crate::chat::ChannelMark {
            kind: crate::chat::MarkKind::Stage,
            ..Default::default()
        },
        ..preview_room("discord:1:4", "Stage", false, 3)
    };
    assert_eq!(room_view(&stage, None, &Default::default()).kind, "stage");
    let thread = ChatRoom {
        parent: Some("discord:1:2".into()),
        read_only: true,
        ..preview_room("discord:1:5", "a thread", false, 3)
    };
    let view = room_view(&thread, None, &Default::default());
    assert_eq!(view.kind, "thread");
    assert_eq!(view.parent.as_deref(), Some("discord:1:2"));
    assert!(view.read_only);
    let group = ChatRoom {
        direct: true,
        person: None,
        recipients: vec!["7".into(), "8".into()],
        ..preview_room("discord:@me:9", "friends", true, 3)
    };
    let view = room_view(&group, None, &Default::default());
    assert_eq!(view.kind, "group");
    assert_eq!(view.members, ["7", "8"]);
}

/// A plugin's `voice.ignore_call` keeps a room's call from notifying here,
/// the call still ringing in the room; `voice.decline` declines a ringing
/// call and refuses a room nothing rings in. `voice.set` mutes and deafens
/// the account as its own buttons do.
#[test]
fn a_plugin_quiets_declines_and_mutes_calls() {
    use crate::plugins::bridge::more_calls::MoreCall;
    use yapfast_discord::service::{Conversation, Snapshot, Status, VoiceMember};
    use yapfast_plugin_api::call::{HostReturn, VoiceDecline, VoiceIgnoreCall, VoiceSet};
    let person = |id: &str, name: &str| VoiceMember {
        user_id: id.into(),
        name: name.into(),
        avatar: format!("{id}.png"),
        muted: false,
        deafened: false,
        streaming: false,
        video: false,
        elsewhere: false,
        joined: None,
        server_muted: false,
        speaking_blocked: false,
        server_deafened: false,
        style: None,
        tag: None,
    };
    let snapshot = |ringing: Vec<VoiceMember>, in_call: Vec<VoiceMember>| Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        conversations: vec![Arc::new(Conversation {
            id: "30".into(),
            name: "Ann".into(),
            people: 2,
            person: Some("2".into()),
            ringing,
            ..Default::default()
        })],
        voice: [("30".to_owned(), in_call)].into(),
        ..Default::default()
    };
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.calls").expect("an id");
    let mut app = Application::default();
    app.apply(discord_event(snapshot(vec![], vec![])));
    let dm = "discord:@me:30".to_owned();
    // Nothing rings: declining is refused.
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::VoiceDecline(VoiceDecline { room: dm.clone() }),
    );
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    // The room's calls are kept quiet, then Ann calls: no notification.
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::VoiceIgnoreCall(VoiceIgnoreCall {
            room: dm.clone(),
            ignore: true,
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    let effects = app.apply(discord_event(snapshot(
        vec![person("1", "Me")],
        vec![person("2", "Ann")],
    )));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Notify(alert) if alert.call)),
        "a quiet room's call doesn't notify"
    );
    let room = app.state.rooms.iter().find(|room| room.id == dm).unwrap();
    assert!(room.incoming, "the call still shows in the room");
    // Declining it goes to Discord as the Decline button's does.
    let (effects, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::VoiceDecline(VoiceDecline { room: dm.clone() }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::DeclineCall { room })) if *room == dm
    )));
    // Taken back, the next call notifies again.
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::VoiceIgnoreCall(VoiceIgnoreCall {
            room: dm.clone(),
            ignore: false,
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(!app.state.plugin_quiet_calls.contains(&dm));
    // Mute and deafen go to the voice backend as the buttons' do.
    let (effects, answer) = app.plugins_call(
        &plugin,
        crate::plugins::state::AppCall::VoiceSet(VoiceSet {
            muted: Some(true),
            deafened: Some(true),
            ..VoiceSet::default()
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    let voice: Vec<&crate::voice::Command> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Backend(Command::Voice(command)) => Some(command),
            _ => None,
        })
        .collect();
    assert!(matches!(
        voice.as_slice(),
        [
            crate::voice::Command::Mute(true),
            crate::voice::Command::Deafen(true)
        ]
    ));
}

/// The window's folded categories reach plugins as a channel's
/// `category_collapsed`, left out while open; the same folds told again
/// change nothing.
#[test]
fn the_windows_folded_categories_reach_a_plugins_rooms() {
    use crate::application::preview::preview_room;
    use crate::plugins::world::room_view;
    let mut app = connected();
    let before = app.state.list_changes;
    app.dispatch(Action::FoldedCategories(vec!["discord:1:9".into()]));
    assert_eq!(
        app.state.list_changes,
        before + 1,
        "the rooms publish again"
    );
    app.dispatch(Action::FoldedCategories(vec!["discord:1:9".into()]));
    assert_eq!(
        app.state.list_changes,
        before + 1,
        "the same folds change nothing"
    );
    let under = ChatRoom {
        category_id: Some("discord:1:9".into()),
        category: "Chat".into(),
        ..preview_room("discord:1:2", "general", false, 3)
    };
    assert!(room_view(&under, None, &app.state.folded_categories).category_collapsed);
    let open = serde_json::to_value(room_view(&under, None, &Default::default())).expect("json");
    assert!(open.get("category_collapsed").is_none());
    assert!(open.get("collapsed").is_none());
}

/// A decorator is told the row above each row and whether the row starts a
/// group of its author's, as the timeline groups them; a notice above counts
/// as nothing.
#[test]
fn a_decorate_request_names_the_row_above_and_the_groups_start() {
    use crate::application::plugins::events::decorate_request;
    let said = |item: &str, sender: &str, at: u64| ChatMessage {
        id: item.into(),
        item: item.into(),
        sender: format!("discord:{sender}"),
        author: sender.into(),
        body: "hi".into(),
        timestamp: at,
        ..Default::default()
    };
    let first = said("d:1", "7", 1_000);
    let second = said("d:2", "7", 1_000 + 60);
    let later = said("d:3", "7", 1_000 + 60 + 8 * 60);
    let other = said("d:4", "8", 1_000 + 60 + 8 * 60 + 5);
    let alone = decorate_request("discord:1:2", &first, None);
    assert!(alone.first_of_group && alone.previous_message.is_empty());
    let follows = decorate_request("discord:1:2", &second, Some(&first));
    assert!(!follows.first_of_group);
    assert_eq!(
        (
            follows.previous_message.as_str(),
            follows.previous_author.as_str()
        ),
        ("d:1", "7")
    );
    assert!(decorate_request("discord:1:2", &later, Some(&second)).first_of_group);
    let changed = decorate_request("discord:1:2", &other, Some(&later));
    assert!(changed.first_of_group);
    assert_eq!(changed.previous_author, "7");
    let notice = ChatMessage {
        notice: Some(crate::chat::Notice {
            kind: crate::chat::NoticeKind::Joined,
            text: "joined the server.".into(),
        }),
        ..said("d:5", "9", 1_000)
    };
    let under_notice = decorate_request("discord:1:2", &second, Some(&notice));
    assert!(under_notice.first_of_group && under_notice.previous_message.is_empty());
}

/// A gating plugin's answer sets the notification's title and body as it
/// wrote them, blank included, and `avatar: false` leaves the picture out.
#[test]
fn a_gating_plugin_blanks_a_notifications_words_and_drops_its_picture() {
    use crate::plugins::bridge::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::hook::NotificationPending;
    let data = tempfile::tempdir().expect("a data folder");
    let mut app = connected();
    let wake: std::sync::Arc<dyn Fn(crate::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins =
        crate::plugins::state::PluginState::open(data.path(), "0.1.0", wake).expect("plugins");
    app.state.plugins = Some(Box::new(plugins));
    let picture = Arc::new(crate::chat::Picture {
        width: 1,
        height: 1,
        rgba: crate::chat::Pixels::new(1, 1, vec![0; 4]),
        ..Default::default()
    });
    let alert = chat::Alert {
        room: "dm".into(),
        account: String::new(),
        title: "Ann".into(),
        body: "hi".into(),
        picture: Some(picture),
        call: false,
        mention: false,
        quiet: false,
        volume: None,
        plugin: None,
    };
    app.state
        .plugins
        .as_mut()
        .expect("plugins")
        .held_alerts
        .push((1, alert, false));
    let effects = app.plugins_more_notice(MoreNotice::Notification {
        id: 1,
        shown: Shown::Changed(Box::new(NotificationPending {
            show: true,
            title: String::new(),
            body: "  someone wrote  ".into(),
            avatar: false,
            ..NotificationPending::default()
        })),
    });
    let [Effect::Notify(shown)] = effects.as_slice() else {
        panic!("one notification");
    };
    assert_eq!(shown.title, "");
    assert_eq!(shown.body, "someone wrote");
    assert!(shown.picture.is_none());
}

/// A plugin's own notification (`notify.send`) held for the plugin that
/// gates toasts shows as that one answered: with its words, not at all, or
/// as posted.
#[test]
fn a_plugins_notification_held_for_a_toast_gate_shows_as_answered() {
    use crate::plugins::bridge::more_calls::{MoreNotice, ToastShown};
    use yapfast_plugin_api::hook::ToastPending;
    let data = tempfile::tempdir().expect("a data folder");
    let mut app = connected();
    let wake: std::sync::Arc<dyn Fn(crate::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins =
        crate::plugins::state::PluginState::open(data.path(), "0.1.0", wake).expect("plugins");
    app.state.plugins = Some(Box::new(plugins));
    let alert = chat::Alert {
        room: "dm".into(),
        account: String::new(),
        title: "Timer plugin".into(),
        body: "time to go".into(),
        picture: None,
        call: false,
        mention: false,
        quiet: false,
        volume: None,
        plugin: Some(chat::PluginAlert {
            plugin: "com.example.timer".into(),
            click: false,
            id: String::new(),
            room: None,
            buttons: Vec::new(),
            own: false,
        }),
    };
    let hold = |app: &mut Application, id: u64| {
        app.state
            .plugins
            .as_mut()
            .expect("plugins")
            .held_toasts
            .push((id, alert.clone()));
    };
    hold(&mut app, 1);
    let effects = app.plugins_more_notice(MoreNotice::Toast {
        id: 1,
        shown: ToastShown::Changed(Box::new(ToastPending {
            title: "Timer".into(),
            text: " go ".into(),
            show: true,
            ..ToastPending::default()
        })),
    });
    let [Effect::Notify(shown)] = effects.as_slice() else {
        panic!("one notification, not {}", effects.len());
    };
    assert_eq!((shown.title.as_str(), shown.body.as_str()), ("Timer", "go"));
    assert_eq!(shown.plugin, alert.plugin, "still the poster's");
    hold(&mut app, 2);
    assert!(
        app.plugins_more_notice(MoreNotice::Toast {
            id: 2,
            shown: ToastShown::Dropped,
        })
        .is_empty()
    );
    hold(&mut app, 3);
    assert!(
        app.plugins_more_notice(MoreNotice::Toast {
            id: 3,
            shown: ToastShown::Changed(Box::new(ToastPending {
                show: false,
                ..ToastPending::default()
            })),
        })
        .is_empty()
    );
    hold(&mut app, 4);
    let effects = app.plugins_more_notice(MoreNotice::Toast {
        id: 4,
        shown: ToastShown::AsIs,
    });
    let [Effect::Notify(shown)] = effects.as_slice() else {
        panic!("one notification, not {}", effects.len());
    };
    assert_eq!(shown.body, "time to go");
    // An answer about nothing held does nothing.
    assert!(
        app.plugins_more_notice(MoreNotice::Toast {
            id: 9,
            shown: ToastShown::AsIs,
        })
        .is_empty()
    );
}

/// A plugin hides parts of the window and colours it while it runs, as its
/// manifest could: the parts are the closed list, the colours Yapfast's
/// tokens, one wrong id or value refuses the call, and `{}` takes each back.
/// `ui.colors` answers the person's theme as the window reported it.
#[test]
fn a_plugin_moves_idle_and_keeps_it_until_wake() {
    use crate::plugins::bridge::more_calls::MoreCall;
    use crate::plugins::slots::Slots;
    use crate::plugins::ui::PluginName;
    use yapfast_plugin_api::call::{HostReturn, PresenceIdleOptions, PresenceWake};
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.idle").expect("an id");
    let mut app = connected();
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![PluginName {
        id: plugin.to_string(),
        name: "Idle".into(),
    }])));
    let told = |effects: &[Effect]| -> Vec<(Option<u64>, bool, Option<u64>)> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Backend(Command::Discord(DiscordCommand::Inactive {
                    since,
                    show_idle,
                    idle_after_ms,
                })) => Some((*since, *show_idle, *idle_after_ms)),
                _ => None,
            })
            .collect()
    };
    let away = |app: &mut Application, since: Option<u64>| {
        app.dispatch(Action::Inactive {
            since,
            show_idle: true,
        })
    };
    // Yapfast's own: the window's word goes to Discord as it is.
    assert_eq!(told(&away(&mut app, Some(10))), [(Some(10), true, None)]);
    assert_eq!(app.state.away_since, Some(10));
    // Idle at two minutes, and stay: Discord hears the absence again under
    // the options at once.
    let (effects, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::PresenceIdleOptions(PresenceIdleOptions {
            after_minutes: Some(2),
            stay: true,
        }),
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert_eq!(told(&effects), [(Some(10), true, Some(120_000))]);
    // The person is back: `stay` keeps the absence Discord was told.
    assert_eq!(
        told(&away(&mut app, None)),
        [(Some(10), true, Some(120_000))],
        "kept past the return"
    );
    assert_eq!(app.state.away_since, Some(10));
    // `presence.wake` lets it go: Discord hears what the window last said.
    let (effects, answer) = app.plugins_more_call(&plugin, MoreCall::PresenceWake(PresenceWake {}));
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert_eq!(told(&effects), [(None, true, Some(120_000))]);
    assert_eq!(app.state.away_since, None);
    // Away again, then the options taken back: Yapfast's own, the absence
    // as the window reports it.
    let _ = away(&mut app, Some(20));
    let (effects, _) = app.plugins_more_call(
        &plugin,
        MoreCall::PresenceIdleOptions(PresenceIdleOptions::default()),
    );
    assert_eq!(told(&effects), [(Some(20), true, None)]);
    assert_eq!(told(&away(&mut app, None)), [(None, true, None)]);
    assert!(app.plugin_idle_options().is_none());
}

#[test]
fn a_plugin_hides_parts_and_sets_colours_while_it_runs() {
    use crate::plugins::bridge::more_calls::MoreCall;
    use crate::plugins::slots::Slots;
    use crate::plugins::ui::{Part, PluginName};
    use yapfast_plugin_api::call::{HostReturn, UiColors, UiHideParts, UiSetColors};
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.looks").expect("an id");
    let mut app = Application::default();
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![PluginName {
        id: plugin.to_string(),
        name: "Looks".into(),
    }])));
    let hide = |app: &mut Application, parts: &[&str]| {
        app.plugins_more_call(
            &plugin,
            MoreCall::UiHideParts(UiHideParts {
                parts: parts.iter().map(|part| (*part).to_owned()).collect(),
            }),
        )
    };
    for (wrong, why) in [
        ("composer.send", "no plugin can hide"),
        ("account.identity", "can't be hidden"),
        ("timeline.gone", "isn't a part"),
    ] {
        let (effects, answer) = hide(&mut app, &["composer.gif", wrong]);
        assert!(effects.is_empty());
        assert!(
            matches!(&answer, HostReturn::Error { message } if message.contains(why)),
            "{wrong}: {answer:?}"
        );
        assert!(app.plugin_hidden_parts().is_empty(), "nothing changed");
    }
    let (effects, answer) = hide(
        &mut app,
        &["composer.gif", "composer.sticker", "composer.gif"],
    );
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Plugin(super::plugins::Effect::Interface))),
        "the window builds its overrides again"
    );
    assert_eq!(
        app.plugin_hidden_parts(),
        [
            (Part::ComposerGif, plugin.to_string()),
            (Part::ComposerSticker, plugin.to_string()),
        ]
    );
    let (effects, _) = hide(&mut app, &["composer.gif", "composer.sticker"]);
    assert!(effects.is_empty(), "the same list changes nothing");
    let (_, answer) = hide(&mut app, &[]);
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(app.plugin_hidden_parts().is_empty(), "taken back");

    let colour = |app: &mut Application, colours: &[(&str, &str)]| {
        app.plugins_more_call(
            &plugin,
            MoreCall::UiSetColors(UiSetColors {
                colors: colours
                    .iter()
                    .map(|(token, value)| ((*token).to_owned(), (*value).to_owned()))
                    .collect(),
            }),
        )
    };
    for (token, value, why) in [
        ("danger", "#ff0000", "warnings use"),
        ("tomato", "#ff0000", "no colour named"),
        ("accent", "red", "isn't #rgb"),
    ] {
        let (_, answer) = colour(&mut app, &[("link", "#7aa2ff"), (token, value)]);
        assert!(
            matches!(&answer, HostReturn::Error { message } if message.contains(why)),
            "{token}: {answer:?}"
        );
        assert!(app.plugin_colours().is_empty(), "nothing changed");
    }
    let (effects, answer) = colour(&mut app, &[("accent", "#7aa2ff"), ("shimmer", "#ffffff10")]);
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert_eq!(effects.len(), 1);
    assert_eq!(
        app.plugin_colours(),
        [
            ("accent", 0xff7a_a2ff, plugin.to_string()),
            ("shimmer", 0x10ff_ffff, plugin.to_string()),
        ]
    );
    let (_, answer) = colour(&mut app, &[]);
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(app.plugin_colours().is_empty(), "taken back");

    // The person's theme, as the window reported it, with an alpha where
    // it has one.
    app.dispatch(Action::ThemeColours(vec![
        ("accent".into(), 0xff7a_a2ff),
        ("shimmer".into(), 0x10ff_ffff),
    ]));
    let (_, answer) = app.plugins_more_call(&plugin, MoreCall::UiColors(UiColors {}));
    assert_eq!(
        answer,
        HostReturn::Ok(serde_json::json!({ "accent": "#7aa2ff", "shimmer": "#ffffff10" }))
    );
}
