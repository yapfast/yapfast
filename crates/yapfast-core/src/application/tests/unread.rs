//! Unread messages: the new divider, what marks a channel read, and highlighted replies.

use super::*;

#[cfg(feature = "discord")]
fn unread_channel(unread: bool, last_read: u64) -> Event {
    use yapfast_discord::{
        ready::{Channel, Server},
        service::{Snapshot, Status},
    };
    discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        servers: vec![marked(
            Server {
                id: "10".into(),
                name: "Test".into(),
                text_channels: vec![
                    Channel {
                        id: "21".into(),
                        name: "general".into(),
                        ..Default::default()
                    },
                    Channel {
                        id: "22".into(),
                        name: "news".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            &[(
                "21",
                ChannelMarks {
                    unread,
                    last_read,
                    ..Default::default()
                },
            )],
        )],
        ..Default::default()
    })
}

/// A server's channel rooms, 21 to 23, marked with these mentions and kinds.
#[cfg(feature = "discord")]
fn mention_channels(marks: [(u64, yapfast_discord::mention_kind::MentionKinds); 3]) -> Event {
    use yapfast_discord::{
        ready::{Channel, Server},
        service::{Snapshot, Status},
    };
    let channel = |id: &str| Channel {
        id: id.into(),
        name: format!("channel-{id}"),
        ..Default::default()
    };
    let marks: Vec<(String, ChannelMarks)> = marks
        .into_iter()
        .enumerate()
        .map(|(at, (mentions, kinds))| {
            (
                format!("2{}", at + 1),
                ChannelMarks {
                    unread: true,
                    mentions,
                    kinds,
                    ..Default::default()
                },
            )
        })
        .collect();
    let marks: Vec<(&str, ChannelMarks)> = marks
        .iter()
        .map(|(id, marks)| (id.as_str(), *marks))
        .collect();
    discord_event(Snapshot {
        status: Status::Online,
        servers: vec![marked(
            Server {
                id: "10".into(),
                name: "Test".into(),
                text_channels: vec![channel("21"), channel("22"), channel("23")],
                ..Default::default()
            },
            &marks,
        )],
        ..Default::default()
    })
}

#[test]
#[cfg(feature = "discord")]
fn a_rooms_mention_kinds_come_from_its_marks_and_are_direct_without_them() {
    use crate::mention::{MentionKind, MentionKinds};
    use yapfast_discord::mention_kind::MentionKinds as Marked;
    let mut app = connected();
    app.apply(mention_channels([
        // A role's mention and @everyone, as the gateway's messages counted them.
        (
            3,
            Marked {
                role: 2,
                everyone: 1,
                ..Default::default()
            },
        ),
        // A count Discord's read state gave without messages.
        (2, Marked::default()),
        // A mention that counts for little.
        (
            1,
            Marked {
                low: 1,
                ..Default::default()
            },
        ),
    ]));
    let kinds = |app: &Application, room: &str| {
        let room = app
            .state
            .rooms
            .iter()
            .find(|listed| listed.id == room)
            .unwrap();
        (room.mentions, room.mention_kinds())
    };
    let (mentions, kinds_21) = kinds(&app, "discord:10:21");
    assert_eq!(mentions, 3, "the count stays the total");
    assert_eq!(
        kinds_21,
        MentionKinds {
            role: 2,
            everyone: 1,
            ..Default::default()
        }
    );
    assert_eq!(
        kinds_21.top(),
        Some(MentionKind::Role),
        "the role over @everyone"
    );
    assert_eq!(kinds(&app, "discord:10:22").1, MentionKinds::of_total(2));
    assert_eq!(
        kinds(&app, "discord:10:22").1.top(),
        Some(MentionKind::Direct)
    );
    assert_eq!(kinds(&app, "discord:10:23").1.top(), Some(MentionKind::Low));

    // Read, then a new message: the kinds follow the count.
    app.apply(mention_channels([
        (0, Marked::default()),
        (
            1,
            Marked {
                everyone: 1,
                ..Default::default()
            },
        ),
        (0, Marked::default()),
    ]));
    assert!(
        kinds(&app, "discord:10:21").1.is_empty(),
        "read clears them"
    );
    assert_eq!(
        kinds(&app, "discord:10:22").1.top(),
        Some(MentionKind::Everyone)
    );
}

#[test]
fn a_room_whose_kinds_do_not_add_up_to_its_count_has_direct_mentions() {
    use crate::mention::{MentionKind, MentionKinds};
    // Matrix, and any room made without kinds, counts mentions only.
    let mut room = preview_room("!room:preview.local", "Room", false, 3);
    room.mentions = 4;
    assert_eq!(room.mention_kinds(), MentionKinds::of_total(4));
    assert_eq!(room.mention_kinds().top(), Some(MentionKind::Direct));
    room.mention_kinds = MentionKinds {
        role: 4,
        ..Default::default()
    };
    assert_eq!(room.mention_kinds().top(), Some(MentionKind::Role));
    room.mentions = 5;
    assert_eq!(
        room.mention_kinds().top(),
        Some(MentionKind::Direct),
        "stale kinds are not trusted"
    );
    room.mentions = 0;
    room.mention_kinds = MentionKinds::default();
    assert_eq!(room.mention_kinds().top(), None);
}

/// Bob's Discord messages with these snowflakes, and Alice's where `own`.
#[cfg(feature = "discord")]
fn discord_messages(ids: impl IntoIterator<Item = u64>, own: &[u64]) -> Vec<ChatMessage> {
    ids.into_iter()
        .map(|id| message(&format!("d:{id}"), own.contains(&id)))
        .collect()
}

#[test]
#[cfg(feature = "discord")]
fn the_new_divider_waits_for_the_newest_page_when_kept_messages_show_first() {
    let general = "discord:10:21";
    let open = || {
        let mut app = connected();
        app.apply(unread_channel(true, 103));
        app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
        app.dispatch(Action::SelectRoom(general.into()));
        app.apply(window(general, chat::Direction::Kept, true));
        app.apply(Event::Timeline {
            room: general.into(),
            messages: timeline(discord_messages(95..=106, &[])),
        });
        app
    };
    let newest = |app: &mut Application, ids: std::ops::RangeInclusive<u64>| {
        app.apply(Event::Timeline {
            room: general.into(),
            messages: timeline(discord_messages(ids, &[])),
        })
    };
    // What was kept holds unread messages, and shows at once, but newer ones
    // may be missing: no divider yet, and the view at its end reads nothing.
    let mut app = open();
    assert_eq!(app.state.first_unread, None);
    assert_eq!(app.state.unread_jump, 0);
    assert!(app.dispatch(Action::Reading(true)).is_empty());
    assert!(newest(&mut app, 95..=130).is_empty());
    assert_eq!(app.state.first_unread, None, "nor as a timeline comes");

    // The newest page came: the view goes to the divider, reading nothing.
    assert!(
        app.apply(window(general, chat::Direction::Latest, true))
            .is_empty()
    );
    assert_eq!(app.state.first_unread.as_deref(), Some("d:104"));
    assert_eq!(app.state.unread_jump, 1);
    assert!(!app.state.reading && !app.state.caught_up);
    assert!(matches!(
        app.dispatch(Action::Reading(true)).as_slice(),
        [Effect::Backend(Command::MarkRead { room, .. })] if room == general
    ));

    // Without the newest page, it goes in from what's kept.
    let mut app = open();
    app.apply(Event::HistoryLoaded {
        room: general.into(),
        direction: chat::Direction::Latest,
        history: chat::History::Failed,
    });
    assert_eq!(app.state.first_unread.as_deref(), Some("d:104"));

    // A newest page that no longer reaches the last read message asks for the
    // messages around it, once.
    let mut app = open();
    let effects = newest(&mut app, 200..=249);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Around { room, .. })] if room == general
    ));
    assert!(
        app.apply(window(general, chat::Direction::Latest, true))
            .is_empty()
    );
    assert_eq!(app.state.first_unread, None);
    app.apply(window(general, chat::Direction::Around, false));
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(90..=115, &[])),
    });
    assert_eq!(app.state.first_unread.as_deref(), Some("d:104"));
}

#[test]
#[cfg(feature = "discord")]
fn mark_as_read_on_the_unread_banner_reads_the_channel_and_takes_the_banner_away() {
    let general = "discord:10:21";
    let mut app = connected();
    app.apply(unread_channel(true, 103));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom(general.into()));
    app.apply(window(general, chat::Direction::Around, true));
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(95..=110, &[104])),
    });
    assert!(!app.state.caught_up, "the banner shows");
    assert!(matches!(
        app.dispatch(Action::MarkRead(general.into())).as_slice(),
        [Effect::Backend(Command::MarkRead { room, .. })] if room == general
    ));
    assert!(app.state.caught_up, "the banner went");
    assert_eq!(
        app.state.first_unread.as_deref(),
        Some("d:105"),
        "the divider stays"
    );
}

#[test]
#[cfg(feature = "discord")]
fn the_new_divider_marks_the_first_unread_message_until_the_channel_is_left() {
    let general = "discord:10:21";
    let mut app = connected();
    app.apply(unread_channel(true, 103));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom(general.into()));
    // The backend answers the messages around the last read one from
    // what it kept, which reaches it.
    app.apply(window(general, chat::Direction::Around, true));
    assert_eq!(app.state.first_unread, None);
    // The view still at the end of what showed before reads nothing: the
    // divider isn't placed yet.
    assert!(app.dispatch(Action::Reading(true)).is_empty());
    let effects = app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(95..=110, &[104])),
    });
    assert!(
        effects.is_empty(),
        "the last read message is loaded, so no earlier history is, and \
         the view goes to the divider, not reading the channel yet"
    );
    // Alice's own message after the last read one isn't new to her.
    assert_eq!(app.state.first_unread.as_deref(), Some("d:105"));
    assert_eq!(app.state.unread_jump, 1, "shown once");
    assert!(!app.state.reading && !app.state.caught_up);
    assert!(
        !app.apply(unread_channel(true, 103))
            .iter()
            .any(|effect| matches!(effect, Effect::Backend(Command::MarkRead { .. }))),
        "news of the channel doesn't read it either"
    );

    // Read down to the newest message, the channel is read, and the bar
    // back to the divider goes.
    app.dispatch(Action::Reading(false));
    assert!(matches!(
        app.dispatch(Action::Reading(true)).as_slice(),
        [Effect::Backend(Command::MarkRead { room, .. })] if room == general
    ));
    assert!(app.state.caught_up);

    // Reading the channel and newer messages leave the divider where it is.
    app.apply(unread_channel(false, 110));
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(95..=111, &[104])),
    });
    assert_eq!(app.state.first_unread.as_deref(), Some("d:105"));
    assert_eq!(app.state.unread_jump, 1);
    assert!(app.dispatch(Action::JumpToUnread).is_empty());
    assert_eq!(app.state.unread_jump, 2);
    assert_eq!(app.state.jump, None, "the jump doesn't highlight");

    // Left and read, the channel has no divider when it opens again.
    app.dispatch(Action::SelectRoom("discord:10:22".into()));
    assert_eq!(app.state.first_unread, None);
    assert!(!app.state.caught_up);
    app.dispatch(Action::SelectRoom(general.into()));
    // The backend answers the messages around the last read one from
    // what it kept, which reaches it.
    app.apply(window(general, chat::Direction::Around, true));
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(95..=111, &[104])),
    });
    assert_eq!(app.state.first_unread, None);
    assert!(app.dispatch(Action::JumpToUnread).is_empty());
    assert_eq!(app.state.unread_jump, 2);
}

#[test]
#[cfg(feature = "discord")]
fn mark_unread_reads_up_to_the_message_before_and_holds_until_the_channel_is_left() {
    let general = "discord:10:21";
    let mut app = connected();
    app.apply(unread_channel(false, 110));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom(general.into()));
    app.apply(window(general, chat::Direction::Latest, true));
    let mut messages = discord_messages(95..=110, &[104]);
    // One later message calls on Alice through a role she has.
    messages[14].mentions_me = true;
    messages[14].mention_kind = Some(crate::mention::MentionKind::Role);
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(messages),
    });
    app.dispatch(Action::Reading(true));
    assert!(app.marks_unread("d:107"));
    assert!(!app.marks_unread("d:999"), "not loaded");
    assert_eq!(
        app.state.message_link("d:107"),
        Some((
            "https://discord.com/channels/10/21/107".into(),
            "107".into()
        ))
    );
    // Reads stay in Yapfast here, so this does too.
    // It keeps the kind of the mention it leaves unread.
    assert!(matches!(
        app.dispatch(Action::MarkUnread("d:107".into())).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::MarkUnread {
            room,
            last: 106,
            mentions,
            sync: false,
        }))] if room == general
            && *mentions == crate::mention::MentionKinds { role: 1, ..Default::default() }
    ));
    assert_eq!(app.state.first_unread.as_deref(), Some("d:107"));
    // Discord says it's unread, and the newest message in view doesn't
    // read it while it shows.
    let reads = |effects: &[Effect]| {
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Backend(Command::MarkRead { .. })))
    };
    assert!(!reads(&app.apply(unread_channel(true, 106))));
    app.dispatch(Action::Reading(false));
    assert!(!reads(&app.dispatch(Action::Reading(true))));
    // Left, it reads again as it opens.
    app.dispatch(Action::SelectRoom("discord:10:22".into()));
    assert_eq!(app.held_unread, None);
}

#[test]
#[cfg(feature = "discord")]
fn mark_unread_in_a_muted_channel_only_lowers_group_pings() {
    use crate::mention::{MentionKind, MentionKinds};
    let general = "discord:10:21";
    let mut app = connected();
    app.apply(unread_channel(false, 110));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom(general.into()));
    app.apply(window(general, chat::Direction::Latest, true));
    let mut messages = discord_messages(108..=110, &[]);
    for (message, kind) in messages.iter_mut().zip([
        MentionKind::Direct,
        MentionKind::Role,
        MentionKind::Everyone,
    ]) {
        message.mentions_me = true;
        message.mention_kind = Some(kind);
    }
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(messages),
    });
    change_marks(&mut app, |server, marks| {
        marks.channel_mut(server, "21").unwrap().muted = true;
    });
    assert!(matches!(
        app.dispatch(Action::MarkUnread("d:108".into())).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::MarkUnread { mentions, .. }))]
            if *mentions == MentionKinds { direct: 1, low: 2, ..Default::default() }
    ));
}

#[test]
#[cfg(feature = "discord")]
fn a_channel_whose_new_messages_dont_show_reads_once_its_newest_came() {
    let general = "discord:10:21";
    let latest = |history| Event::HistoryLoaded {
        room: general.into(),
        direction: chat::Direction::Latest,
        history,
    };
    let reads = |effects: &[Effect]| {
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Backend(Command::MarkRead { room, .. }) if room == general))
    };
    let mut app = connected();
    // Discord's newest message is 104, deleted, of a kind Yapfast doesn't
    // show or hidden as blocked.
    app.apply(unread_channel(true, 103));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom(general.into()));
    // The backend answers the messages around the last read one from
    // what it kept, which reaches it.
    app.apply(window(general, chat::Direction::Around, true));
    app.dispatch(Action::Reading(true));
    // What was kept on disk shows first; newer messages may come with the
    // newest page.
    let effects = app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(95..=103, &[])),
    });
    assert!(!reads(&effects));
    assert!(!reads(&app.apply(latest(chat::History::Failed))));
    assert!(!reads(&app.dispatch(Action::Reading(true))));

    // The newest page came with nothing new: no divider, and the channel reads.
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(95..=103, &[])),
    });
    let effects = app.apply(latest(chat::History::Loaded {
        start: false,
        present: true,
    }));
    assert!(reads(&effects));
    assert_eq!(app.state.first_unread, None);
    assert!(app.state.caught_up);

    // When it brings new messages, the divider goes above them as before,
    // and the view goes there first.
    app.dispatch(Action::SelectRoom("discord:10:22".into()));
    app.apply(unread_channel(true, 103));
    app.dispatch(Action::SelectRoom(general.into()));
    // The backend answers the messages around the last read one from
    // what it kept, which reaches it.
    app.apply(window(general, chat::Direction::Around, true));
    app.dispatch(Action::Reading(true));
    app.apply(Event::Timeline {
        room: general.into(),
        messages: timeline(discord_messages(95..=106, &[])),
    });
    let effects = app.apply(latest(chat::History::Loaded {
        start: false,
        present: true,
    }));
    assert!(!reads(&effects));
    assert_eq!(app.state.first_unread.as_deref(), Some("d:104"));
}

#[test]
#[cfg(feature = "discord")]
fn opening_a_channel_shows_the_messages_around_its_last_read_one() {
    let general = "discord:10:21";
    let around = |effects: &[Effect]| {
        effects.iter().find_map(|effect| match effect {
            Effect::Backend(Command::Around { room, item }) if room == general => {
                Some(item.clone())
            }
            _ => None,
        })
    };
    let show = |app: &mut Application, ids: Vec<u64>| {
        app.apply(Event::Timeline {
            room: general.into(),
            messages: timeline(discord_messages(ids, &[])),
        })
    };
    let mut app = connected();
    app.apply(unread_channel(true, 50));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let effects = app.dispatch(Action::SelectRoom(general.into()));
    let open = effects.iter().position(
        |effect| matches!(effect, Effect::Backend(Command::Open(room)) if room == general),
    );
    assert!(open.is_some(), "it opens");
    assert_eq!(
        around(&effects).as_deref(),
        Some("d:50"),
        "nothing shows yet, so the messages around the last read one load with the newest"
    );
    let effects = show(&mut app, (100..110).collect());
    assert!(around(&effects).is_none(), "asked once");
    assert_eq!(app.state.first_unread, None);
    // Until the window comes, timelines are of what showed before.
    assert!(around(&show(&mut app, (100..111).collect())).is_none());
    assert_eq!(app.state.first_unread, None);
    app.apply(window(general, chat::Direction::Around, false));
    // Messages 49 and 50 were deleted: the divider goes above the next one.
    let effects = show(&mut app, (40..48).chain(100..110).collect());
    assert!(around(&effects).is_none());
    assert_eq!(app.state.first_unread.as_deref(), Some("d:100"));
    assert_eq!(app.state.unread_jump, 1);
    assert!(app.state.detached);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Backend(Command::MarkRead { .. }))),
        "a window of older messages doesn't read the channel"
    );

    // Scrolled on to the present, the first unread message was let go;
    // the jump loads the messages around it again.
    app.apply(window(general, chat::Direction::Later, true));
    show(&mut app, (105..120).collect());
    assert_eq!(app.state.first_unread.as_deref(), Some("d:100"), "it stays");
    assert_eq!(
        around(&app.dispatch(Action::JumpToUnread)).as_deref(),
        Some("d:100")
    );
    app.apply(window(general, chat::Direction::Around, false));
    show(&mut app, (95..110).collect());
    assert_eq!(app.state.unread_jump, 2);
    assert_eq!(app.state.jump, None, "the jump doesn't highlight");

    // When even the messages around the last read one are all newer, the
    // divider goes above the oldest loaded.
    app.dispatch(Action::SelectRoom("discord:10:22".into()));
    app.apply(unread_channel(true, 1));
    assert!(around(&app.dispatch(Action::SelectRoom(general.into()))).is_some());
    show(&mut app, (1000..1010).collect());
    app.apply(window(general, chat::Direction::Around, false));
    assert!(around(&show(&mut app, (1000..1010).collect())).is_none());
    assert_eq!(app.state.first_unread.as_deref(), Some("d:1000"));
}

#[test]
fn a_matrix_room_divider_follows_its_read_receipt_once_loaded() {
    let mut app = connected();
    app.apply(Event::Rooms(RoomIndex {
        rooms: vec![
            preview_room("dm", "DM", true, 2),
            ChatRoom {
                unread: 2,
                last_read: Some("e:2".into()),
                ..preview_room("general", "general", false, 3)
            },
        ],
        servers: vec![ChatServer {
            id: "friends".into(),
            name: "Friends".into(),
            channels: vec!["general".into()],
            discord: false,
            muted: false,
            unavailable: false,
            icon: None,
            folder: None,
            hide_muted: false,
            community: false,
            pinned: Vec::new(),
            ..Default::default()
        }],
    }));
    app.dispatch(Action::Navigate(Navigation::Server("friends".into())));
    app.dispatch(Action::SelectRoom("general".into()));
    let messages = |items: &[&str]| items.iter().map(|item| message(item, false)).collect();
    // The receipt's message isn't loaded: Matrix can't tell where it is,
    // so no history loads for it.
    let effects = app.apply(Event::Timeline {
        room: "general".into(),
        messages: timeline(messages(&["e:3", "e:4"])),
    });
    assert!(effects.is_empty());
    assert_eq!(app.state.first_unread, None);
    app.apply(Event::Timeline {
        room: "general".into(),
        messages: timeline(messages(&["e:1", "e:2", "e:3", "e:4"])),
    });
    assert_eq!(app.state.first_unread.as_deref(), Some("e:3"));
    assert_eq!(app.state.unread_jump, 1);
}

/// Which of the selected room's or `aside`'s messages the timeline
/// highlights, by item.
fn highlighted(app: &Application, aside: bool) -> Vec<String> {
    let (messages, seen) = match (&app.state.aside, aside) {
        (Some(aside), true) => (&aside.messages, aside.seen.as_deref()),
        _ => (&app.state.messages, app.state.seen.as_deref()),
    };
    let first_new = chat::first_new(messages, seen);
    messages
        .iter()
        .enumerate()
        .filter(|(index, message)| message.highlighted(*index >= first_new))
        .map(|(_, message)| message.item.clone())
        .collect()
}

/// Bob's messages with these items, replying to Alice's where `replies`
/// says and mentioning her where `mentions` does.
fn calling(items: &[&str], replies: &[&str], mentions: &[&str]) -> Vec<Arc<ChatMessage>> {
    timeline(
        items
            .iter()
            .map(|item| ChatMessage {
                replies_to_me: replies.contains(item),
                mentions_me: mentions.contains(item),
                ..message(item, false)
            })
            .collect(),
    )
}

#[test]
#[cfg(feature = "discord")]
fn replies_to_this_account_are_highlighted_while_new_and_mentions_always() {
    let general = "discord:10:21";
    let replies = ["d:100", "d:106", "d:111"];
    let mentions = ["d:99"];
    let show = |app: &mut Application, last: &str| {
        let items: Vec<String> = (95..=last.parse().unwrap())
            .map(|id| format!("d:{id}"))
            .collect();
        let items: Vec<&str> = items.iter().map(String::as_str).collect();
        app.apply(Event::Timeline {
            room: general.into(),
            messages: calling(&items, &replies, &mentions),
        });
    };
    let mut app = connected();
    app.apply(unread_channel(true, 103));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom(general.into()));
    // The backend answers the messages around the last read one from
    // what it kept, which reaches it.
    app.apply(window(general, chat::Direction::Around, true));
    show(&mut app, "110");
    assert_eq!(app.state.first_unread.as_deref(), Some("d:104"));
    // A reply from the "New" divider down is highlighted, an older one
    // isn't, and a mention is however old.
    assert_eq!(highlighted(&app, false), ["d:99", "d:106"]);
    // One arriving while the channel is open is new too, even once read.
    app.apply(unread_channel(false, 110));
    show(&mut app, "111");
    assert_eq!(highlighted(&app, false), ["d:99", "d:106", "d:111"]);

    // Opened again with nothing unread, only what comes after is new.
    app.dispatch(Action::SelectRoom("discord:10:22".into()));
    app.apply(unread_channel(false, 111));
    app.dispatch(Action::SelectRoom(general.into()));
    // The backend answers the messages around the last read one from
    // what it kept, which reaches it.
    app.apply(window(general, chat::Direction::Around, true));
    show(&mut app, "111");
    assert_eq!(app.state.first_unread, None);
    assert_eq!(highlighted(&app, false), ["d:99"]);
    let mut replies = replies.to_vec();
    replies.push("d:112");
    app.apply(Event::Timeline {
        room: general.into(),
        messages: calling(&["d:110", "d:111", "d:112"], &replies, &mentions),
    });
    assert_eq!(highlighted(&app, false), ["d:112"]);
}

#[test]
fn a_matrix_rooms_new_replies_follow_its_receipt_or_its_newest_message() {
    let mut app = connected();
    let rooms = |last_read: &str| {
        Event::Rooms(RoomIndex {
            rooms: vec![
                ChatRoom {
                    last_read: Some(last_read.into()),
                    ..preview_room("dm", "DM", true, 2)
                },
                preview_room("other", "Other", true, 2),
            ],
            servers: vec![],
        })
    };
    let show = |app: &mut Application, items: &[&str]| {
        app.apply(Event::Timeline {
            room: "dm".into(),
            messages: calling(items, &["e:1", "e:3", "e:5"], &[]),
        });
    };
    // Its receipt is on the second message: the third is new.
    app.apply(rooms("e:2"));
    app.dispatch(Action::SelectRoom("dm".into()));
    show(&mut app, &["e:1", "e:2", "e:3"]);
    assert_eq!(highlighted(&app, false), ["e:3"]);

    // A receipt the timeline doesn't have, as on an event it leaves out,
    // makes what's newest when it opens the last message seen.
    app.dispatch(Action::SelectRoom("other".into()));
    app.apply(rooms("e:0"));
    app.dispatch(Action::SelectRoom("dm".into()));
    show(&mut app, &["e:1", "e:2", "e:3"]);
    assert!(highlighted(&app, false).is_empty());
    show(&mut app, &["e:1", "e:2", "e:3", "e:4", "e:5"]);
    assert_eq!(highlighted(&app, false), ["e:5"]);
}

#[test]
#[cfg(feature = "discord")]
fn the_thread_beside_highlights_new_replies_from_its_own_read_point() {
    use yapfast_discord::{
        ready::{Channel, Server, Thread},
        service::{Snapshot, Status},
    };
    let snapshot = |last_read: u64| {
        discord_event(Snapshot {
            status: Status::Online,
            servers: vec![marked(
                Server {
                    id: "10".into(),
                    name: "Test".into(),
                    text_channels: vec![Channel {
                        id: "21".into(),
                        name: "general".into(),
                        ..Default::default()
                    }],
                    threads: vec![Channel {
                        id: "30".into(),
                        name: "Plans".into(),
                        parent: Some("21".into()),
                        thread: Some(Box::new(Thread {
                            joined: true,
                            ..Default::default()
                        })),
                        ..Default::default()
                    }]
                    .into(),
                    ..Default::default()
                },
                &[(
                    "30",
                    ChannelMarks {
                        last_read,
                        ..Default::default()
                    },
                )],
            )],
            ..Default::default()
        })
    };
    let show = |app: &mut Application, items: &[&str]| {
        app.apply(Event::Timeline {
            room: "discord:10:30".into(),
            messages: calling(items, &["d:5", "d:7", "d:9"], &["d:4"]),
        });
    };
    let mut app = connected();
    app.apply(snapshot(6));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom("discord:10:21".into()));
    app.dispatch(Action::OpenAside("discord:10:30".into()));
    show(&mut app, &["d:4", "d:5", "d:6", "d:7"]);
    assert_eq!(highlighted(&app, true), ["d:4", "d:7"]);
    show(&mut app, &["d:4", "d:5", "d:6", "d:7", "d:8", "d:9"]);
    assert_eq!(highlighted(&app, true), ["d:4", "d:7", "d:9"]);

    // Never read, it has its newest message as its read point.
    app.dispatch(Action::CloseAside);
    app.apply(snapshot(0));
    app.dispatch(Action::OpenAside("discord:10:30".into()));
    show(&mut app, &["d:4", "d:5", "d:6", "d:7"]);
    assert_eq!(highlighted(&app, true), ["d:4"]);
    show(&mut app, &["d:4", "d:5", "d:6", "d:7", "d:8", "d:9"]);
    assert_eq!(highlighted(&app, true), ["d:4", "d:9"]);
}

#[test]
#[cfg(feature = "discord")]
fn the_inbox_asks_for_a_rooms_unread_messages_after_its_read_mark_without_reading_it() {
    let general = "discord:10:21";
    let mut app = connected();
    app.apply(unread_channel(true, 103));
    let open = app.state.selected.clone();
    // Asked for once, from its last read message; nothing opens or reads.
    let asked = app.dispatch(Action::LoadUnreads(vec![general.into()]));
    assert!(matches!(
        asked.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Unreads { room, after }))]
            if room == general && after.as_deref() == Some("d:103")
    ));
    assert_eq!(app.state.unreads.get(general), Some(&None), "on its way");
    assert!(
        app.dispatch(Action::LoadUnreads(vec![general.into()]))
            .is_empty(),
        "asked for once"
    );
    assert_eq!(app.state.selected, open);
    let page = chat::UnreadPage {
        messages: discord_messages(104..=106, &[]),
        more: false,
    };
    let effects = app.apply(Event::Unreads {
        room: general.into(),
        result: Ok(page.clone()),
    });
    assert!(
        !effects.iter().any(|effect| matches!(
            effect,
            Effect::Backend(Command::MarkRead { .. } | Command::Open(_))
        )),
        "nothing opens or reads"
    );
    assert_eq!(app.state.unreads.get(general), Some(&Some(Ok(page))));
    // Marking it read lets go of its messages; ones still on their way go
    // too, and Undo makes it unread from where it was.
    app.dispatch(Action::MarkRead(general.into()));
    assert!(!app.state.unreads.contains_key(general));
    app.apply(Event::Unreads {
        room: general.into(),
        result: Ok(chat::UnreadPage::default()),
    });
    assert!(!app.state.unreads.contains_key(general));
    assert!(matches!(
        app.dispatch(Action::UndoMarkRead {
            room: general.into(),
            last_read: "d:103".into(),
            mentions: crate::mention::MentionKinds::of_total(1),
        })
        .as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::MarkUnread { room, last: 103, mentions, .. }))]
            if room == general && mentions.total() == 1
    ));
    // Closing the tab forgets them; only Discord's rooms are asked for.
    app.dispatch(Action::LoadUnreads(vec![general.into()]));
    app.dispatch(Action::ForgetUnreads);
    assert!(app.state.unreads.is_empty());
    assert!(
        app.dispatch(Action::LoadUnreads(vec!["!m:example.org".into()]))
            .is_empty()
    );
}
