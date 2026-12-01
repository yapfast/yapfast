//! Round 19 in the application: what the still-missing plugins asked for.

use super::*;

/// A room says how many of its messages are unread and mention the account,
/// and whether it is muted, as its sidebar row does; a room with none says
/// nothing of them.
#[test]
fn a_room_says_its_unread_and_mentions() {
    use crate::application::preview::preview_room;
    use crate::plugins::world::room_view;
    let busy = ChatRoom {
        unread: 1,
        mentions: 3,
        muted: true,
        ..preview_room("discord:1:2", "general", false, 3)
    };
    let view = room_view(&busy, None, &Default::default());
    assert_eq!((view.unread, view.mentions, view.muted), (1, 3, true));
    let quiet = room_view(
        &preview_room("discord:1:3", "quiet", false, 3),
        None,
        &Default::default(),
    );
    let json = serde_json::to_value(&quiet).expect("json");
    assert!(json.get("unread").is_none() && json.get("mentions").is_none());
    assert!(json.get("muted").is_none());
}
