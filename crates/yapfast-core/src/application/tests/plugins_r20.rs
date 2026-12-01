//! Round 20 in the application: the APIs the waiting ports asked for.

use super::*;

/// A room says what kind it is, its thread's parent, a voice channel's user
/// limit, whether it's locked or read-only, and a group DM's other members;
/// a plain text channel says the kind alone.
#[test]
fn a_room_says_its_kind_limit_lock_and_group_members() {
    use crate::application::preview::preview_room;
    use crate::plugins::world::room_view;
    let plain = room_view(&preview_room("discord:1:2", "general", false, 3), None);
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
    let view = room_view(&voice, None);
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
    assert_eq!(room_view(&stage, None).kind, "stage");
    let thread = ChatRoom {
        parent: Some("discord:1:2".into()),
        read_only: true,
        ..preview_room("discord:1:5", "a thread", false, 3)
    };
    let view = room_view(&thread, None);
    assert_eq!(view.kind, "thread");
    assert_eq!(view.parent.as_deref(), Some("discord:1:2"));
    assert!(view.read_only);
    let group = ChatRoom {
        direct: true,
        person: None,
        recipients: vec!["7".into(), "8".into()],
        ..preview_room("discord:@me:9", "friends", true, 3)
    };
    let view = room_view(&group, None);
    assert_eq!(view.kind, "group");
    assert_eq!(view.members, ["7", "8"]);
}
