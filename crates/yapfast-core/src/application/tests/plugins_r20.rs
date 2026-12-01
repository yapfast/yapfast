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
