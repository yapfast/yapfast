//! Threads and forums.

use super::*;

#[test]
#[cfg(feature = "discord")]
fn a_side_thread_only_acknowledges_its_visible_newest_message() {
    let mut app = connected();
    let room = "discord:10:22";
    app.state.rooms.push(Arc::new(ChatRoom {
        id: room.into(),
        network: Network::Discord,
        unread: 1,
        ..(*app.state.rooms[0]).clone()
    }));
    app.state.aside = Some(aside::Aside {
        room: room.into(),
        ready: true,
        messages: Arc::new(timeline(vec![
            message("d:10", false),
            message("d:11", false),
        ])),
        ..Default::default()
    });
    let report = |at_end| Action::VisibleMessages {
        room: room.into(),
        items: vec!["d:10".into(), "d:11".into()],
        at_end,
    };
    let marks = |effect: &Effect| matches!(effect, Effect::Backend(Command::MarkRead { room: marked, .. }) if marked == room);
    assert!(!app.dispatch(report(false)).iter().any(marks));
    assert!(!app.mark_aside_read().iter().any(marks));
    assert!(app.dispatch(report(true)).iter().any(marks));
    app.apply(Event::Timeline {
        room: room.into(),
        messages: timeline(vec![
            message("d:10", false),
            message("d:11", false),
            message("d:12", false),
        ]),
    });
    assert!(app.mark_aside_read().is_empty());
    // The newest message gone, the one before it is the bottom, and reads
    // what the gateway knows as newest.
    app.apply(Event::Timeline {
        room: room.into(),
        messages: timeline(vec![message("d:10", false), message("d:11", false)]),
    });
    assert!(app.dispatch(report(true)).iter().any(marks));
}

#[test]
#[cfg(feature = "discord")]
fn discord_threads_open_once_listed() {
    use yapfast_discord::{
        ready::{Channel, Server, Thread},
        service::{Snapshot, Status},
    };
    let snapshot = |threads: &[&str], joined: &[&str], viewing: Option<&str>| Snapshot {
        status: Status::Online,
        servers: vec![MarkedServer::from(Server {
            id: "10".into(),
            name: "Test".into(),
            text_channels: vec![Channel {
                id: "21".into(),
                name: "general".into(),
                ..Default::default()
            }],
            threads: threads
                .iter()
                .map(|id| Channel {
                    id: (*id).into(),
                    name: "Plans".into(),
                    parent: Some("21".into()),
                    thread: Some(Box::new(Thread {
                        joined: joined.contains(id),
                        ..Default::default()
                    })),
                    ..Default::default()
                })
                .collect::<Vec<_>>()
                .into(),
            ..Default::default()
        })],
        viewing: viewing.into_iter().map(Into::into).collect(),
        ..Default::default()
    };
    let mut app = connected();
    app.apply(discord_event(snapshot(&[], &[], None)));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom("discord:10:21".into()));
    // A thread this account isn't in isn't listed: Yapfast asks for it.
    let effects = app.dispatch(Action::Open("discord:10:30".into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::OpenThread { room, beside: false }))]
            if room == "discord:10:30"
    ));
    app.apply(Event::ThreadOpened {
        room: "discord:10:30".into(),
        result: Ok(()),
    });
    let effects = app.apply(discord_event(snapshot(&["30"], &[], Some("30"))));
    assert_eq!(app.state.selected.as_deref(), Some("discord:10:30"));
    assert!(effects.iter().any(
        |effect| matches!(effect, Effect::Backend(Command::Open(id)) if id == "discord:10:30")
    ));
    let thread = app.state.selected_room().unwrap();
    assert_eq!(thread.parent.as_deref(), Some("discord:10:21"));
    // Its menu has no channel's notifications, invites or managing, and
    // joins it.
    let choices = app.menu_choices("discord:10:30");
    assert_eq!(
        choices,
        [
            MenuChoice::JoinThread,
            MenuChoice::AddFavorite,
            MenuChoice::CopyLink,
            MenuChoice::CopyId
        ]
    );
    let join = |join| Action::JoinThread {
        room: "discord:10:30".into(),
        join,
        location: "Context Menu",
    };
    assert!(matches!(
        app.dispatch(join(true)).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::JoinThread {
            room,
            join: true,
            location: "Context Menu",
        }))] if room == "discord:10:30"
    ));
    // Its header's More menu offers the same, less marking it read.
    assert_eq!(
        app.thread_more_choices("discord:10:30"),
        [
            MenuChoice::JoinThread,
            MenuChoice::AddFavorite,
            MenuChoice::CopyLink,
            MenuChoice::CopyId
        ]
    );
    assert!(app.dispatch(join(false)).is_empty(), "it isn't in it");

    // One Discord won't give says why, and doesn't open later.
    app.dispatch(Action::Open("discord:10:31".into()));
    app.apply(Event::ThreadOpened {
        room: "discord:10:31".into(),
        result: Err("Couldn't open the thread: Missing Access".into()),
    });
    assert_eq!(
        app.state.notice.as_deref(),
        Some("Couldn't open the thread: Missing Access")
    );
    app.apply(discord_event(snapshot(&["30", "31"], &["31"], Some("30"))));
    assert!(
        app.state
            .rooms
            .iter()
            .any(|room| room.id == "discord:10:31")
    );
    assert_eq!(app.state.selected.as_deref(), Some("discord:10:30"));
    // One it's in, it leaves.
    let choices = app.menu_choices("discord:10:31");
    assert!(choices.contains(&MenuChoice::LeaveThread));
    assert!(!choices.contains(&MenuChoice::JoinThread));
}

#[test]
#[cfg(feature = "discord")]
fn discord_threads_show_beside_their_channel() {
    use yapfast_discord::{
        ready::{Channel, Server, Thread},
        service::{Snapshot, Status},
    };
    let snapshot = |threads: &[&str], viewing: &[&str]| Snapshot {
        status: Status::Online,
        servers: vec![MarkedServer::from(Server {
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
            threads: threads
                .iter()
                .map(|id| Channel {
                    id: (*id).into(),
                    name: "Plans".into(),
                    parent: Some("21".into()),
                    thread: Some(Box::new(Thread {
                        joined: *id == "30",
                        ..Default::default()
                    })),
                    ..Default::default()
                })
                .collect::<Vec<_>>()
                .into(),
            ..Default::default()
        })],
        viewing: viewing.iter().map(|id| (*id).into()).collect(),
        ..Default::default()
    };
    let mut app = connected();
    app.apply(discord_event(snapshot(&["30"], &[])));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom("discord:10:21".into()));
    let effects = app.dispatch(Action::OpenAside("discord:10:30".into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Aside(Some(room)))] if room == "discord:10:30"
    ));
    app.apply(Event::Timeline {
        room: "discord:10:30".into(),
        messages: timeline(vec![ChatMessage {
            item: "d:5".into(),
            body: "Saturday?".into(),
            attachments: vec![chat::Attachment {
                name: "map.png".into(),
                size: None,
                image: true,
                dimensions: None,
                preview: None,
                preview_failed: false,
                placement: chat::Placement::Message,
                from_embed: false,
                gif: None,
                spoiler: false,
                video: false,
                audio: false,
                url: None,
                description: None,
            }],
            can_react: true,
            can_reply: true,
            ..Default::default()
        }]),
    });
    let aside = app.state.aside.as_ref().unwrap();
    assert!(aside.ready && aside.messages.len() == 1);
    assert_eq!(app.state.selected.as_deref(), Some("discord:10:21"));

    // Its images open from the thread, and show once they come from there.
    let effects = app.dispatch(Action::ViewImage {
        item: "d:5".into(),
        index: 0,
    });
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::ViewImage { room, .. })] if room == "discord:10:30"
    ));
    app.apply(Event::Image {
        request: 1,
        room: "discord:10:30".into(),
        item: "d:5".into(),
        index: 0,
        picture: Err("gone"),
    });
    assert_eq!(
        app.state.viewer.as_ref().unwrap().pictures[&0],
        Some(Err("gone"))
    );
    app.dispatch(Action::CloseImage);

    // Its messages act in the thread, and its composer writes there.
    let effects = app.dispatch(Action::React {
        item: "d:5".into(),
        key: "👍".into(),
    });
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::React { room, .. })] if room == "discord:10:30"
    ));
    app.dispatch(Action::Reply("d:5".into()));
    assert!(matches!(
        app.state.compose.get("discord:10:30"),
        Some(Compose::Reply { item, .. }) if item == "d:5"
    ));
    assert!(
        app.state.compose().is_none(),
        "the channel's composer stays"
    );
    app.dispatch(Action::SetAsideDraft("Yes".into()));
    let effects = app.dispatch(Action::SendAside);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Send { room, body, reply: Some(reply), .. })]
            if room == "discord:10:30" && body == "Yes" && reply == "d:5"
    ));
    app.apply(Event::SendResult {
        room: "discord:10:30".into(),
        body: "Yes".into(),
        result: Ok(()),
    });

    // Files go with its next message, not the channel's.
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str| {
        let path = folder.path().join(name);
        std::fs::write(&path, b"png").unwrap();
        path
    };
    let (picture, notes) = (file("map.png"), file("notes.txt"));
    assert!(app.state.aside_can_attach());
    app.dispatch(Action::StageAside(vec![picture.clone(), notes]));
    assert!(
        app.state.staged().is_empty(),
        "the channel's composer stays"
    );
    assert_eq!(app.state.aside_staged().len(), 2);
    app.dispatch(Action::ToggleAsideSpoiler(0));
    app.dispatch(Action::UnstageAside(1));
    assert!(app.state.can_send_in("discord:10:30"), "files alone send");
    let effects = app.dispatch(Action::SendAside);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Send { room, files, .. })]
            if room == "discord:10:30"
                && matches!(files.as_slice(), [chat::OutgoingFile { path, spoiler: true, .. }] if *path == picture)
    ));
    app.apply(Event::SendResult {
        room: "discord:10:30".into(),
        body: String::new(),
        result: Ok(()),
    });
    assert!(app.state.aside_staged().is_empty(), "sent with the message");

    // Expanding it shows it in place of its channel. The check for new
    // pictures mustn't hold on to the closed side panel's timeline.
    let rows = Arc::downgrade(&app.state.aside.as_ref().unwrap().messages);
    let effects = app.dispatch(Action::ExpandAside);
    assert!(rows.upgrade().is_none());
    assert!(app.state.aside.is_none());
    assert_eq!(app.state.selected.as_deref(), Some("discord:10:30"));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Aside(None)), .., Effect::Backend(Command::Open(room))]
            if room == "discord:10:30"
    ));

    // One that isn't listed shows once Discord gives it, and goes with
    // its channel.
    app.dispatch(Action::SelectRoom("discord:10:21".into()));
    let effects = app.dispatch(Action::OpenAside("discord:10:31".into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::OpenThread { room, beside: true }))]
            if room == "discord:10:31"
    ));
    let effects = app.apply(discord_event(snapshot(&["30", "31"], &["21", "31"])));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Aside(Some(room))) if room == "discord:10:31"
    )));
    let effects = app.dispatch(Action::SelectRoom("discord:10:22".into()));
    assert!(matches!(
        effects.first(),
        Some(Effect::Backend(Command::Aside(None)))
    ));
    assert!(app.state.aside.is_none());
}

#[test]
#[cfg(feature = "discord")]
fn a_channels_threads_list_as_discords_client_lists_them() {
    use chat::ListedThread;
    use yapfast_discord::{
        ready::{self, Access, permission},
        service::{Snapshot, Status},
    };
    let bits = |bits: u64| bits.to_string();
    let thread = |id: &str, name: &str, parent: &str, last: &str, archived: bool, joined: bool| {
        let mut thread = serde_json::json!({
            "id": id, "type": 11, "name": name, "parent_id": parent, "guild_id": "10",
            "last_message_id": last, "member_count": 3, "member_ids_preview": ["2", "3"],
            "thread_metadata": {"archived": archived, "locked": false},
        });
        if joined {
            thread["member"] = serde_json::json!({"id": id, "user_id": "1", "flags": 1});
        }
        thread
    };
    let mut server = ready::server(&serde_json::json!({
        "id": "10", "owner_id": "99", "properties": {"name": "Test"},
        "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": bits(
            permission::VIEW_CHANNEL | permission::SEND_MESSAGES
                | permission::READ_MESSAGE_HISTORY | permission::SEND_MESSAGES_IN_THREADS)}],
        "channels": [
            {"id": "11", "type": 0, "name": "general", "position": 0},
            {"id": "12", "type": 5, "name": "news", "position": 1,
             "permission_overwrites": [{"id": "10", "type": 0, "allow": "0",
                                        "deny": bits(permission::READ_MESSAGE_HISTORY)}]},
            {"id": "13", "type": 2, "name": "Lounge", "position": 2},
        ],
        "threads": [
            thread("30", "Plans", "11", "300", false, true),
            thread("31", "Book club", "11", "310", false, false),
            thread("32", "Old", "11", "200", true, false),
            thread("33", "Secret", "11", "320", false, false),
            thread("34", "Elsewhere", "12", "330", false, false),
        ],
    }))
    .unwrap();
    // READY lists only those she's in; the rest came with THREAD_LIST_SYNC.
    // As the service publishes them, a private one she isn't in is hidden.
    for channel in std::sync::Arc::make_mut(&mut server.threads) {
        channel.thread.as_mut().unwrap().joined = channel.id == "30";
    }
    let server = marked(
        server,
        &[(
            "33",
            ChannelMarks {
                access: Access::Hidden,
                ..Default::default()
            },
        )],
    );
    let mut app = Application::default();
    app.apply(discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        servers: vec![server],
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let general = "discord:10:11".to_owned();
    app.dispatch(Action::SelectRoom(general.clone()));
    assert_eq!(app.state.threads_channel(), Some(general.as_str()));

    // Opening it asks for the first page of archived threads, and only that.
    assert!(matches!(
        app.dispatch(Action::ShowThreads(true)).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Threads {
            room,
            query: None,
            tags,
            match_all: false,
            offset: 0,
        }))] if *room == general && tags.is_empty()
    ));
    let rooms = |threads: &[ListedThread]| {
        threads
            .iter()
            .map(|thread| {
                thread
                    .room
                    .as_str()
                    .trim_start_matches("discord:10:")
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    let listed = |id: &str, last: u64| ListedThread {
        room: format!("discord:10:{id}"),
        name: format!("Thread {id}"),
        archived: true,
        last,
        ..Default::default()
    };
    // Until the first page answers, the active ones show, and none of the
    // archived ones the server knows.
    let sections = app.thread_sections().unwrap();
    assert_eq!(rooms(&sections.joined), ["30"]);
    assert!(sections.older.is_empty());
    app.apply(Event::Threads {
        room: general.clone(),
        query: None,
        tags: vec![],
        match_all: false,
        offset: 0,
        result: Ok((vec![listed("40", 250), listed("41", 150)], true)),
        starters: vec![],
    });
    let sections = app.thread_sections().unwrap();
    assert_eq!(rooms(&sections.joined), ["30"]);
    assert_eq!(rooms(&sections.other), ["31"], "the hidden one stays out");
    // Those the server knows were archived join the pages they fall within.
    assert_eq!(rooms(&sections.older), ["40", "32", "41"]);
    let plans = &sections.joined[0];
    assert_eq!((plans.last, plans.members), (300, 3));
    assert_eq!(plans.member_avatars.len(), 2);

    // The next page loads once, from where the last ended.
    assert!(matches!(
        app.dispatch(Action::MoreThreads).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Threads {
            query: None,
            offset: 25,
            ..
        }))]
    ));
    assert!(app.dispatch(Action::MoreThreads).is_empty());
    app.apply(Event::Threads {
        room: general.clone(),
        query: None,
        tags: vec![],
        match_all: false,
        offset: 25,
        result: Ok((vec![listed("42", 100)], false)),
        starters: vec![],
    });
    assert_eq!(
        rooms(&app.thread_sections().unwrap().older),
        ["40", "32", "41", "42"]
    );
    assert!(app.dispatch(Action::MoreThreads).is_empty(), "none left");

    // A search stands in for the list until it's cleared.
    assert!(matches!(
        app.dispatch(Action::SearchThreads(" book ".into())).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Threads { query: Some(query), offset: 0, .. }))]
            if query == "book"
    ));
    app.apply(Event::Threads {
        room: general.clone(),
        query: Some("book".into()),
        tags: vec![],
        match_all: false,
        offset: 0,
        result: Ok((vec![listed("31", 310)], false)),
        starters: vec![],
    });
    let search = app.state.thread_list().unwrap().search.as_ref().unwrap();
    assert!(matches!(&search.found, Some(Ok(found)) if found.len() == 1));
    assert!(
        app.dispatch(Action::SearchThreads(String::new()))
            .is_empty()
    );
    assert!(app.state.thread_list().unwrap().search.is_none());

    // Closing it, or opening another room, forgets what it found.
    assert!(matches!(
        app.dispatch(Action::ShowThreads(false)).as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::CloseThreads
        ))]
    ));
    assert!(app.state.threads.is_none());
    app.dispatch(Action::ShowThreads(true));
    let effects = app.dispatch(Action::SelectRoom("discord:10:30".into()));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::CloseThreads))
    )));
    assert!(app.state.threads.is_none());
    // A thread lists its channel's threads.
    assert_eq!(app.state.threads_channel(), Some(general.as_str()));

    // Without its history, a channel lists only its active threads, as
    // Discord's client does.
    app.dispatch(Action::SelectRoom("discord:10:12".into()));
    assert!(app.dispatch(Action::ShowThreads(true)).is_empty());
    let sections = app.thread_sections().unwrap();
    assert_eq!(rooms(&sections.other), ["34"]);
    // A voice channel has none.
    app.dispatch(Action::Open("discord:10:13".into()));
    assert_eq!(app.state.threads_channel(), None);
}

#[test]
#[cfg(feature = "discord")]
fn a_thread_starts_from_discords_new_thread_form() {
    use yapfast_discord::{
        ready::{self, permission},
        service::{Snapshot, Status},
    };
    let bits = |bits: u64| bits.to_string();
    let server = |threads: Vec<serde_json::Value>| {
        let mut server = ready::server(&serde_json::json!({
            "id": "10", "owner_id": "99", "properties": {"name": "Test"},
            "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": bits(
                permission::VIEW_CHANNEL | permission::SEND_MESSAGES | permission::ATTACH_FILES
                    | permission::READ_MESSAGE_HISTORY | permission::SEND_MESSAGES_IN_THREADS
                    | permission::CREATE_PUBLIC_THREADS | permission::CREATE_PRIVATE_THREADS)}],
            "channels": [
                {"id": "11", "type": 0, "name": "general", "position": 0},
                {"id": "12", "type": 5, "name": "news", "position": 1},
                {"id": "14", "type": 0, "name": "quiet", "position": 2,
                 "permission_overwrites": [{"id": "10", "type": 0, "allow": "0",
                                            "deny": bits(permission::CREATE_PUBLIC_THREADS)}]},
            ],
            "threads": threads,
        }))
        .unwrap();
        for channel in std::sync::Arc::make_mut(&mut server.threads) {
            channel.thread.as_mut().unwrap().joined = true;
        }
        Event::Discord(Arc::new(Snapshot {
            status: Status::Online,
            user_id: Some("1".into()),
            servers: vec![MarkedServer::from(server)],
            ..Default::default()
        }))
    };
    let mut app = Application::default();
    app.apply(server(vec![]));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let general = "discord:10:11".to_owned();
    app.dispatch(Action::SelectRoom(general.clone()));
    app.apply(Event::Timeline {
        room: general.clone(),
        messages: timeline(vec![ChatMessage {
            body: "## Plan for the weekend trip to the mountains with everyone\nDetails".into(),
            ..message("d:500", false)
        }]),
    });
    assert!(app.can_start_threads());
    assert_eq!(app.thread_starts(&general), (true, true));

    // From a message: public, named after it unless named, and the
    // channel's draft becomes its first message.
    app.dispatch(Action::SetDraft("Who's driving?".into()));
    let effects = app.dispatch(Action::NewThread {
        message: Some("d:500".into()),
        from: ThreadFrom::Message,
    });
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::SaveDraft { room, body }) if *room == general && body.is_empty()
    )));
    let form = app.state.new_thread().unwrap();
    assert_eq!(form.default_name, "Plan for the weekend trip to the...");
    assert_eq!(form.body, "Who's driving?");
    assert!(!form.can_private);
    assert_eq!(app.state.draft(), "");
    assert!(matches!(
        app.dispatch(Action::CreateThread).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::StartThread {
            room, message: Some(message), name, private: false, location: "Message",
        }))] if *room == general && message == "d:500" && name == "Plan for the weekend trip to the..."
    ));
    // Discord tells of the thread before it answers; it opens beside the
    // channel, and its first message goes once its timeline comes.
    app.apply(server(vec![serde_json::json!({
        "id": "500", "type": 11, "name": "Plan for the weekend trip to the...",
        "parent_id": "11", "guild_id": "10", "member_count": 1,
        "thread_metadata": {"archived": false, "locked": false},
    })]));
    let thread = "discord:10:500".to_owned();
    assert!(
        app.apply(Event::ThreadStarted {
            room: general.clone(),
            result: Ok(thread.clone()),
        })
        .iter()
        .any(|effect| matches!(effect, Effect::Backend(Command::Aside(Some(room))) if *room == thread))
    );
    assert!(app.state.new_thread.is_none());
    let effects = app.apply(Event::Timeline {
        room: thread.clone(),
        messages: timeline(vec![]),
    });
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Send { room, body, .. }) if *room == thread && body == "Who's driving?"
    )));

    // From the composer's menu: it needs a name and a first message, and
    // may be private.
    app.dispatch(Action::CloseAside);
    app.dispatch(Action::NewThread {
        message: None,
        from: ThreadFrom::PlusButton,
    });
    let form = app.state.new_thread().unwrap();
    assert!(form.can_private && !form.only_private && !form.private);
    app.dispatch(Action::CreateThread);
    assert_eq!(
        app.state.new_thread().unwrap().error.as_deref(),
        Some("Thread Name is required")
    );
    app.dispatch(Action::WriteNewThread {
        name: Some(format!("Snacks\n{}", "a".repeat(150))),
        body: None,
    });
    let form = app.state.new_thread().unwrap();
    assert_eq!(form.error, None);
    assert_eq!(form.name.chars().count(), THREAD_NAME_LIMIT);
    assert!(form.name.starts_with("Snacks a"));
    app.dispatch(Action::CreateThread);
    assert_eq!(
        app.state.new_thread().unwrap().error.as_deref(),
        Some("Starter Message is required")
    );
    app.dispatch(Action::SetThreadPrivate(true));
    app.dispatch(Action::WriteNewThread {
        name: Some("Snacks".into()),
        body: Some("Chips?".into()),
    });
    assert!(matches!(
        app.dispatch(Action::CreateThread).as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::StartThread {
                message: None,
                private: true,
                location: "Plus Button",
                ..
            }
        ))]
    ));
    // A refusal leaves the form as it was, saying why.
    app.apply(Event::ThreadStarted {
        room: general,
        result: Err("Couldn't start the thread: no".into()),
    });
    let form = app.state.new_thread().unwrap();
    assert!(!form.starting);
    assert_eq!(form.error.as_deref(), Some("Couldn't start the thread: no"));
    // Closing what was written asks first.
    app.dispatch(Action::CloseNewThread);
    assert!(app.state.new_thread().unwrap().leaving);
    app.dispatch(Action::StayInNewThread);
    assert!(!app.state.new_thread().unwrap().leaving);
    app.dispatch(Action::CloseNewThread);
    app.dispatch(Action::LeaveNewThread);
    assert!(app.state.new_thread.is_none());

    // Files wait in the form and go with its first message once the
    // thread has started, as in Discord's form; they alone make one, and
    // count as written. The first thread's message went meanwhile.
    app.apply(Event::SendResult {
        room: thread,
        body: "Who's driving?".into(),
        result: Ok(()),
    });
    let folder = tempfile::tempdir().unwrap();
    let picture = folder.path().join("map.png");
    std::fs::write(&picture, b"png").unwrap();
    app.dispatch(Action::NewThread {
        message: None,
        from: ThreadFrom::PlusButton,
    });
    assert!(app.state.can_attach_first());
    app.dispatch(Action::StageFirst(vec![picture.clone()]));
    app.dispatch(Action::ToggleFirstSpoiler(0));
    assert!(
        app.state.staged().is_empty(),
        "the channel's composer stays"
    );
    app.dispatch(Action::CloseNewThread);
    assert!(app.state.new_thread().unwrap().leaving);
    app.dispatch(Action::StayInNewThread);
    app.dispatch(Action::WriteNewThread {
        name: Some("Maps".into()),
        body: None,
    });
    assert!(matches!(
        app.dispatch(Action::CreateThread).as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::StartThread { .. }
        ))]
    ));
    app.apply(server(vec![serde_json::json!({
        "id": "501", "type": 11, "name": "Maps",
        "parent_id": "11", "guild_id": "10", "member_count": 1,
        "thread_metadata": {"archived": false, "locked": false},
    })]));
    let maps = "discord:10:501".to_owned();
    app.apply(Event::ThreadStarted {
        room: "discord:10:11".into(),
        result: Ok(maps.clone()),
    });
    let effects = app.apply(Event::Timeline {
        room: maps.clone(),
        messages: timeline(vec![]),
    });
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Send { room, body, files, .. })
            if *room == maps
                && body.is_empty()
                && matches!(files.as_slice(), [chat::OutgoingFile { path, spoiler: true, .. }] if *path == picture)
    )));
    app.dispatch(Action::CloseAside);

    // An announcement channel has no private threads; where only private
    // ones may start, the form starts one, and messages offer none.
    app.dispatch(Action::SelectRoom("discord:10:12".into()));
    app.dispatch(Action::NewThread {
        message: None,
        from: ThreadFrom::PlusButton,
    });
    assert!(!app.state.new_thread().unwrap().can_private);
    app.dispatch(Action::SelectRoom("discord:10:14".into()));
    assert!(app.state.new_thread.is_none(), "another room closes it");
    assert!(!app.can_start_threads());
    app.dispatch(Action::NewThread {
        message: None,
        from: ThreadFrom::PlusButton,
    });
    let form = app.state.new_thread().unwrap();
    assert!(form.only_private && form.private);
    app.dispatch(Action::SetThreadPrivate(false));
    assert!(app.state.new_thread().unwrap().private);
}

#[test]
#[cfg(feature = "discord")]
fn forum_post_edits_validate_permissions_and_only_change_the_selected_field() {
    use chat::ThreadEdit;
    use yapfast_discord::{
        ready,
        service::{Snapshot, Status},
    };
    const POST: &str = "discord:10:45";
    let mut app = connected();
    let snapshot = |user: &str, archived: bool| {
        discord_event(Snapshot {
            status: Status::Online,
            user_id: Some(user.into()),
            servers: vec![MarkedServer::from(ready::server(&serde_json::json!({
            "id": "10", "owner_id": "99", "properties": {"name": "Test"},
            "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions":
                (ready::permission::VIEW_CHANNEL | ready::permission::SEND_MESSAGES).to_string()}],
            "channels": [{"id": "15", "type": 15, "name": "ideas", "flags": 16,
                "available_tags": [
                    {"id": "7", "name": "Bug"}, {"id": "8", "name": "Idea"},
                    {"id": "9", "name": "Done", "moderated": true}
                ]}],
            "threads": [{"id": "45", "type": 11, "name": "Old title", "parent_id": "15",
                "guild_id": "10", "owner_id": "1", "applied_tags": ["7", "9"],
                "member": {"flags": 1, "join_timestamp": "2026-12-13T00:00:00Z"},
                "thread_metadata": {"archived": archived, "locked": false}}]
        })).unwrap())],
            ..Default::default()
        })
    };
    let ask = |ask| Action::AskChannel(ask);
    app.apply(snapshot("1", false));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom("discord:10:15".into()));
    app.dispatch(Action::SearchPosts("Old".into()));
    app.apply(Event::Threads {
        room: "discord:10:15".into(),
        query: Some("Old".into()),
        tags: vec![],
        match_all: false,
        offset: 0,
        result: Ok((
            vec![chat::ListedThread {
                room: POST.into(),
                ..Default::default()
            }],
            false,
        )),
        starters: vec![],
    });
    app.dispatch(ask(ChannelAsk::EditThread(POST.into())));
    assert_eq!(app.state.channel_dialog.as_ref().unwrap().name, "Old title");
    assert!(matches!(
        app.dispatch(Action::SaveChannel {
            kind: chat::ChannelKind::Text,
            settings: chat::ChannelSettings { name: "  Keep My Case  ".into(), ..Default::default() },
        }).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::EditThread {
            room, edit: ThreadEdit::Name(name),
        }))] if room == POST && name == "Keep My Case"
    ));
    let effects = app.apply(Event::ChannelSaved(Ok(None)));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::Threads {
            query: Some(query), ..
        })) if query == "Old"
    )));
    app.dispatch(ask(ChannelAsk::EditThreadTags(POST.into())));
    assert!(matches!(
        app.dispatch(Action::SaveThreadTags(vec!["8".into(), "8".into()])).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::EditThread {
            room, edit: ThreadEdit::Tags(tags),
        }))] if room == POST && tags == &["8", "9"]
    ));
    app.apply(Event::ChannelSaved(Ok(None)));
    assert!(app.menu_choices(POST).contains(&MenuChoice::CloseThread));
    assert!(!app.menu_choices(POST).contains(&MenuChoice::DeleteChannel));
    app.apply(snapshot("2", false));
    assert!(!app.menu_choices(POST).contains(&MenuChoice::EditThreadTags));
    app.apply(snapshot("2", true));
    let choices = app.menu_choices(POST);
    assert!(!choices.contains(&MenuChoice::LeaveThread));
    assert!(!choices.contains(&MenuChoice::ReopenThread));
    assert!(choices.contains(&MenuChoice::ChannelNotifications));
    assert_eq!(app.thread_followed(POST), None);
    app.apply(snapshot("99", true));
    let choices = app.menu_choices(POST);
    assert!(choices.contains(&MenuChoice::ReopenThread));
    assert!(choices.contains(&MenuChoice::DeleteChannel));
    assert!(!choices.contains(&MenuChoice::EditThread));

    let forum = app.state.forum.as_mut().unwrap();
    forum.list.archived.push(chat::ListedThread {
        room: POST.into(),
        archived: true,
        ..Default::default()
    });
    forum.starters.insert(POST.into(), None);
    app.dispatch(ask(ChannelAsk::Delete(POST.into())));
    app.dispatch(Action::SaveChannel {
        kind: chat::ChannelKind::Text,
        settings: chat::ChannelSettings::default(),
    });
    app.apply(Event::ChannelSaved(Ok(None)));
    let forum = app.state.forum.as_ref().unwrap();
    assert!(forum.list.archived.is_empty());
    assert!(!forum.starters.contains_key(POST));
}

#[test]
#[cfg(feature = "discord")]
fn reopening_a_public_thread_checks_send_permissions_and_lock_instead_of_membership() {
    use yapfast_discord::{
        ready::{
            self,
            permission::{SEND_MESSAGES, SEND_MESSAGES_IN_THREADS, VIEW_CHANNEL},
        },
        service::{Snapshot, Status},
    };
    let mut app = connected();
    let snapshot = |locked: bool, send: u64| {
        let mut server = ready::server(&serde_json::json!({
            "id": "10", "properties": {"name": "Test"},
            "roles": [{"id": "10", "name": "@everyone", "position": 0,
                       "permissions": (VIEW_CHANNEL | send).to_string()}],
            "channels": [{"id": "15", "type": 0, "name": "chat"}],
        }))
        .unwrap();
        // An archived thread opened separately, outside READY's joined threads.
        server.put_thread(&serde_json::json!({
            "id": "45", "type": 11, "name": "Plans", "parent_id": "15",
            "guild_id": "10", "thread_metadata": {"archived": true, "locked": locked}
        }));
        discord_event(Snapshot {
            status: Status::Online,
            user_id: Some("12".into()),
            servers: vec![MarkedServer::from(server)],
            ..Default::default()
        })
    };
    let send = SEND_MESSAGES | SEND_MESSAGES_IN_THREADS;
    app.apply(snapshot(false, send));
    assert_eq!(app.thread_state("discord:10:45"), Some((false, true)));
    let choices = app.menu_choices("discord:10:45");
    assert!(choices.contains(&MenuChoice::ReopenThread));
    assert!(!choices.contains(&MenuChoice::JoinThread));
    app.apply(snapshot(true, send));
    assert!(
        !app.menu_choices("discord:10:45")
            .contains(&MenuChoice::ReopenThread)
    );
    app.apply(snapshot(false, SEND_MESSAGES_IN_THREADS));
    assert!(
        !app.menu_choices("discord:10:45")
            .contains(&MenuChoice::ReopenThread)
    );
}

#[test]
fn a_threads_default_name_is_discords() {
    let named = |body: &str| {
        default_thread_name(&ChatMessage {
            body: body.into(),
            ..Default::default()
        })
    };
    assert_eq!(named("- # Short\nmore"), "Short");
    assert_eq!(named(""), "Thread");
    assert_eq!(named(&"x".repeat(50)), format!("{}...", "x".repeat(40)));
}

#[test]
#[cfg(feature = "discord")]
fn a_forum_shows_its_posts_as_discords_client_does() {
    use chat::{ListedThread, PostStarter};
    use yapfast_discord::{
        ready::{self, permission},
        service::{Snapshot, Status},
    };
    let bits = |bits: u64| bits.to_string();
    let post = |id: &str, name: &str, last: &str, flags: u64, tags: &[&str]| {
        serde_json::json!({
            "id": id, "type": 11, "name": name, "parent_id": "15", "guild_id": "10",
            "last_message_id": last, "flags": flags, "applied_tags": tags, "message_count": 2,
            "thread_metadata": {"archived": false, "locked": false},
        })
    };
    let snapshot = |posts: &[serde_json::Value]| {
        let mut server = ready::server(&serde_json::json!({
            "id": "10", "owner_id": "99", "properties": {"name": "Test"},
            "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": bits(
                permission::VIEW_CHANNEL | permission::SEND_MESSAGES
                    | permission::READ_MESSAGE_HISTORY | permission::SEND_MESSAGES_IN_THREADS)}],
            "channels": [
                {"id": "11", "type": 0, "name": "general", "position": 0},
                {"id": "15", "type": 15, "name": "ideas", "position": 1,
                 "available_tags": [
                     {"id": "7", "name": "Bug", "emoji_id": null, "emoji_name": "🐛"},
                     {"id": "8", "name": "Idea", "emoji_id": "9", "emoji_name": "idea"},
                 ],
                 "default_reaction_emoji": {"emoji_id": null, "emoji_name": "👍"}},
            ],
            "threads": posts,
        }))
        .unwrap();
        // Read up to the joined post, which she opened; the newest she never
        // opened.
        for channel in std::sync::Arc::make_mut(&mut server.threads) {
            if let Some(thread) = channel.thread.as_deref_mut() {
                thread.joined = channel.id == "45";
            }
        }
        let server = MarkedServer::marked(server, ServerMarks::default(), |channel| ChannelMarks {
            last_read: 45,
            opened: channel.thread.is_some() && channel.id == "45",
            ..Default::default()
        });
        discord_event(Snapshot {
            status: Status::Online,
            user_id: Some("1".into()),
            servers: vec![server],
            ..Default::default()
        })
    };
    let posts = vec![
        post("40", "Welcome", "41", 2, &[]),
        post("45", "Joined", "60", 0, &["7"]),
        post("50", "Newest", "50", 0, &["8", "7"]),
    ];
    let mut app = Application::default();
    app.apply(snapshot(&posts));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let ideas = "discord:10:15".to_owned();
    let room = |id: &str| format!("discord:10:{id}");
    assert!(
        app.state
            .rooms
            .iter()
            .any(|listed| listed.id == ideas && listed.forum)
    );

    // Opening it shows its posts in place of messages: it asks for older
    // ones and for the first messages of the cards on top, pinned first.
    let effects = app.dispatch(Action::SelectRoom(ideas.clone()));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Backend(Command::Open(_))))
    );
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::ViewForum { room })) if *room == ideas
    )));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::Threads {
            room,
            query: None,
            tags,
            match_all: false,
            offset: 0,
        })) if *room == ideas && tags.is_empty()
    )));
    let asked: Vec<_> = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Backend(Command::Discord(DiscordCommand::Posts { posts, .. })) => {
                Some(posts.clone())
            }
            _ => None,
        })
        .expect("first messages asked for");
    assert_eq!(asked, [room("40"), room("45"), room("50")]);
    assert!(app.state.room_ready);
    // A forum has no list of threads, pins or member list.
    assert_eq!(app.state.threads_channel(), None);
    assert!(!app.state.lists_members());

    let shown = app.forum_posts().unwrap();
    let names: Vec<_> = shown
        .active
        .iter()
        .map(|post| post.thread.name.as_str())
        .collect();
    assert_eq!(names, ["Welcome", "Joined", "Newest"]);
    let news: Vec<_> = shown.active.iter().map(|post| post.new).collect();
    assert_eq!(news, [false, false, true], "only one made since, unopened");
    let tags: Vec<_> = shown.active[2]
        .tags
        .iter()
        .map(|tag| tag.name.as_str())
        .collect();
    assert_eq!(tags, ["Bug", "Idea"], "in the forum's order");
    assert!(shown.active[0].thread.pinned);

    // Their first messages come; one Discord didn't answer for was deleted,
    // and nothing more is asked for.
    let starter = |text: &str| PostStarter {
        text: text.into(),
        ..Default::default()
    };
    let effects = app.apply(Event::Posts {
        room: ideas.clone(),
        result: Ok(vec![
            (room("40"), Some(starter("Hello"))),
            (room("45"), Some(starter("Idea"))),
        ]),
    });
    assert!(effects.is_empty());
    let shown = app.forum_posts().unwrap();
    assert_eq!(shown.active[0].starter, Some(Some(starter("Hello"))));
    assert_eq!(shown.active[2].starter, Some(None));

    // Older posts come with their own first messages.
    app.apply(Event::Threads {
        room: ideas.clone(),
        query: None,
        tags: vec![],
        match_all: false,
        offset: 0,
        result: Ok((
            vec![ListedThread {
                room: room("30"),
                name: "Old".into(),
                archived: true,
                last: 30,
                ..Default::default()
            }],
            true,
        )),
        starters: vec![(room("30"), Some(starter("Long ago")))],
    });
    let shown = app.forum_posts().unwrap();
    assert_eq!(shown.older.len(), 1);
    assert_eq!(shown.older[0].starter, Some(Some(starter("Long ago"))));
    // Scrolled near the end, the next page of older posts loads.
    assert!(
        app.dispatch(Action::MorePosts)
            .iter()
            .any(|effect| matches!(
                effect,
                Effect::Backend(Command::Discord(DiscordCommand::Threads { offset: 25, .. }))
            ))
    );

    // A post made while it shows wants its first message.
    let mut more = posts;
    more.push(post("55", "Brand new", "55", 0, &[]));
    let effects = app.apply(snapshot(&more));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::Posts { posts, .. })) if *posts == [room("55")]
    )));

    // Search pages have no marks of their own, so use the live read state.
    app.dispatch(Action::SearchPosts("Joined".into()));
    app.apply(Event::Threads {
        room: ideas,
        query: Some("Joined".into()),
        tags: vec![],
        match_all: false,
        offset: 0,
        result: Ok((
            vec![ListedThread {
                room: room("45"),
                name: "Joined".into(),
                last: 60,
                ..Default::default()
            }],
            false,
        )),
        starters: vec![],
    });
    let found = app.forum_posts().unwrap().found.unwrap().unwrap().unwrap();
    assert!(found[0].thread.opened);
    assert!(!found[0].thread.unread);

    // Another room forgets it all.
    let effects = app.dispatch(Action::SelectRoom(room("11")));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::CloseThreads))
    )));
    assert!(app.state.forum.is_none());
}

#[test]
#[cfg(feature = "discord")]
fn a_forum_post_needs_a_title_a_message_and_a_tag_the_forum_requires() {
    use yapfast_discord::{
        ready::{self, permission},
        service::{Snapshot, Status},
    };
    let backend = |effects: Vec<Effect>| -> Vec<Command> {
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Backend(command) => Some(command),
                _ => None,
            })
            .collect()
    };
    let folder = tempfile::tempdir().unwrap();
    let crash = folder.path().join("crash.png");
    std::fs::File::create(&crash).unwrap().set_len(3).unwrap();
    let server = ready::server(&serde_json::json!({
        "id": "10", "owner_id": "99", "properties": {"name": "Test"},
        "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": (
            permission::VIEW_CHANNEL | permission::SEND_MESSAGES | permission::ATTACH_FILES
                | permission::READ_MESSAGE_HISTORY).to_string()}],
        "channels": [
            {"id": "11", "type": 0, "name": "general", "position": 0},
            {"id": "15", "type": 15, "name": "ideas", "position": 1, "flags": 16,
             "available_tags": [
                 {"id": "7", "name": "Bug", "emoji_id": null, "emoji_name": "🐛"},
                 {"id": "8", "name": "Idea", "emoji_id": null, "emoji_name": "💡"},
                 {"id": "9", "name": "Done", "moderated": true, "emoji_id": null, "emoji_name": "✅"},
             ]},
        ],
    }))
    .unwrap();
    let mut app = Application::default();
    app.apply(discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        servers: vec![MarkedServer::from(server)],
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let ideas = "discord:10:15".to_owned();
    app.dispatch(Action::SelectRoom(ideas.clone()));
    assert!(app.can_post(), "Send Messages is enough");
    // A moderated tag is for those who manage threads.
    let tags: Vec<_> = app
        .post_tags(&ideas)
        .into_iter()
        .map(|tag| tag.id)
        .collect();
    assert_eq!(tags, ["7", "8"]);

    app.dispatch(Action::NewPost);
    let error = |app: &Application| app.state.new_post().and_then(|post| post.error.clone());
    assert!(backend(app.dispatch(Action::CreatePost)).is_empty());
    assert_eq!(error(&app).as_deref(), Some("A title is required"));

    // A title is one line of at most 100 characters.
    app.dispatch(Action::WriteNewPost {
        title: Some(format!("Crash\n{}", "x".repeat(120))),
        body: None,
    });
    let title = app.state.new_post().unwrap().title.clone();
    assert!(title.starts_with("Crash x") && title.chars().count() == POST_TITLE_LIMIT);
    app.dispatch(Action::WriteNewPost {
        title: Some("Crash when pasting".into()),
        body: None,
    });
    assert!(backend(app.dispatch(Action::CreatePost)).is_empty());
    assert_eq!(error(&app).as_deref(), Some("A message is required"));

    // A file is a message too, and the forum requires a tag.
    app.dispatch(Action::Stage(vec![crash.clone()]));
    assert!(backend(app.dispatch(Action::CreatePost)).is_empty());
    assert_eq!(
        error(&app).as_deref(),
        Some("A tag is required to create a post in this channel")
    );
    for tag in ["9", "8", "7", "8"] {
        app.dispatch(Action::TogglePostTag(tag.into()));
    }
    assert_eq!(app.state.new_post().unwrap().tags, ["7"]);
    app.dispatch(Action::WriteNewPost {
        title: None,
        body: Some("It closes.\n".into()),
    });
    let posted = backend(app.dispatch(Action::CreatePost));
    assert!(matches!(
        posted.as_slice(),
        [Command::Discord(DiscordCommand::PostInForum { room, title, tags, body, files })]
            if *room == ideas && title == "Crash when pasting" && tags == &["7"]
                && body == "It closes." && files.len() == 1 && files[0].path == crash
    ));
    // Nothing changes while it's on its way, and a refusal says why.
    app.dispatch(Action::TogglePostTag("8".into()));
    assert_eq!(app.state.new_post().unwrap().tags, ["7"]);
    app.apply(Event::ForumPosted {
        room: ideas.clone(),
        result: Err("Couldn't create the post: Missing Access".into()),
    });
    assert!(!app.state.new_post().unwrap().posting);
    assert!(error(&app).is_some_and(|error| error.contains("Missing Access")));

    // Once made, the form and its files go.
    assert_eq!(backend(app.dispatch(Action::CreatePost)).len(), 1);
    app.apply(Event::ForumPosted {
        room: ideas.clone(),
        result: Ok("discord:10:70".into()),
    });
    assert!(app.state.new_post.is_none());
    assert!(app.state.staged().is_empty());

    // What was written stays while another room shows, and closing asks
    // first.
    app.dispatch(Action::NewPost);
    app.dispatch(Action::WriteNewPost {
        title: Some("Later".into()),
        body: None,
    });
    app.dispatch(Action::SelectRoom("discord:10:11".into()));
    assert!(app.state.new_post().is_none());
    app.dispatch(Action::SelectRoom(ideas));
    assert_eq!(app.state.new_post().unwrap().title, "Later");
    app.dispatch(Action::CloseNewPost);
    assert!(app.state.new_post().unwrap().leaving);
    app.dispatch(Action::StayInNewPost);
    assert!(!app.state.new_post().unwrap().leaving);
    app.dispatch(Action::LeaveNewPost);
    assert!(app.state.new_post.is_none());

    // Files dropped on the forum open the form.
    app.dispatch(Action::Stage(vec![crash]));
    assert!(app.state.new_post().is_some());
    assert_eq!(app.state.staged().len(), 1);
}

#[test]
#[cfg(feature = "discord")]
fn a_forum_sorts_filters_by_tag_and_switches_to_gallery() {
    use yapfast_discord::{
        ready::{self, permission},
        service::{Snapshot, Status},
    };
    let bits = |bits: u64| bits.to_string();
    let post = |id: &str, name: &str, last: &str, flags: u64, tags: &[&str]| {
        serde_json::json!({
            "id": id, "type": 11, "name": name, "parent_id": "15", "guild_id": "10",
            "last_message_id": last, "flags": flags, "applied_tags": tags, "message_count": 1,
            "thread_metadata": {"archived": false, "locked": false},
        })
    };
    let server = ready::server(&serde_json::json!({
        "id": "10", "owner_id": "99", "properties": {"name": "Test"},
        "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": bits(
            permission::VIEW_CHANNEL | permission::SEND_MESSAGES
                | permission::READ_MESSAGE_HISTORY | permission::SEND_MESSAGES_IN_THREADS)}],
        "channels": [
            {"id": "15", "type": 15, "name": "ideas", "position": 0,
             "default_forum_layout": 2,
             "available_tags": [
                 {"id": "7", "name": "Bug", "emoji_id": null, "emoji_name": "🐛"},
                 {"id": "8", "name": "Idea", "emoji_id": null, "emoji_name": "💡"},
             ]},
            {"id": "16", "type": 16, "name": "gallery", "position": 1},
        ],
        "threads": [
            post("40", "Pinned", "41", 2, &["7"]),
            post("45", "OlderActive", "90", 0, &["7"]),
            post("55", "NewerPost", "55", 0, &["7", "8"]),
        ],
    }))
    .unwrap();
    let mut app = Application::default();
    app.apply(discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        servers: vec![MarkedServer::from(server)],
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let ideas = "discord:10:15".to_owned();
    app.dispatch(Action::SelectRoom(ideas.clone()));

    // Default forum layout 2 opens in gallery mode, sorted by latest activity.
    assert!(app.state.forum().unwrap().gallery);
    let names = |app: &Application| {
        app.forum_posts()
            .unwrap()
            .active
            .into_iter()
            .map(|post| post.thread.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&app), ["Pinned", "OlderActive", "NewerPost"]);

    // Sorting by when they were made puts NewerPost (id 55) ahead of
    // OlderActive (id 45), without asking again: Discord's client asks for
    // the older posts the same way and sorts them itself.
    assert!(app.dispatch(Action::SetForumSort(true)).is_empty());
    assert_eq!(names(&app), ["Pinned", "NewerPost", "OlderActive"]);

    // A tag keeps the posts with it, and the older ones come again with it.
    let asked = |effects: &[Effect], wanted: &[&str]| {
        effects.iter().any(|effect| {
            matches!(
                effect,
                Effect::Backend(Command::Discord(DiscordCommand::Threads {
                    room,
                    query: None,
                    tags,
                    match_all: false,
                    offset: 0,
                })) if *room == ideas && tags == wanted
            )
        })
    };
    let effects = app.dispatch(Action::ToggleForumTag("8".into()));
    assert!(asked(&effects, &["8"]));
    assert_eq!(names(&app), ["NewerPost"]);
    // Two keep those with some of them, as the forum's tag setting says by
    // default.
    let effects = app.dispatch(Action::ToggleForumTag("7".into()));
    assert!(asked(&effects, &["8", "7"]));
    assert_eq!(names(&app), ["Pinned", "NewerPost", "OlderActive"]);
    app.dispatch(Action::ToggleForumTag("7".into()));

    // A search shows: a tag picked searches again, and the older posts come
    // again too, for when the search is gone.
    app.dispatch(Action::SearchPosts("Newer".into()));
    let effects = app.dispatch(Action::ToggleForumTag("7".into()));
    assert!(asked(&effects, &["8", "7"]));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Backend(Command::Discord(DiscordCommand::Threads { query: Some(query), .. }))
            if query == "Newer"
    )));
    app.dispatch(Action::SearchPosts(String::new()));

    // Clear shows every post again and asks for the older ones without tags.
    let effects = app.dispatch(Action::ClearForumTags);
    assert!(asked(&effects, &[]));
    assert_eq!(names(&app), ["Pinned", "NewerPost", "OlderActive"]);

    // A regular forum can switch between gallery and list view.
    app.dispatch(Action::SetForumGallery(false));
    assert!(!app.state.forum().unwrap().gallery);

    // A media channel (type 16) opens in gallery layout and ignores list view.
    app.dispatch(Action::SelectRoom("discord:10:16".into()));
    assert!(app.state.forum().unwrap().gallery);
    app.dispatch(Action::SetForumGallery(false));
    assert!(app.state.forum().unwrap().gallery);
}

#[test]
#[cfg(feature = "discord")]
fn a_forum_switches_tag_setting_and_resets_its_view() {
    use yapfast_discord::{
        ready::{self, permission},
        service::{Snapshot, Status},
    };
    let bits = |bits: u64| bits.to_string();
    let post = |parent: &str, id: &str, name: &str, last: &str, flags: u64, tags: &[&str]| {
        serde_json::json!({
            "id": id, "type": 11, "name": name, "parent_id": parent, "guild_id": "10",
            "last_message_id": last, "flags": flags, "applied_tags": tags, "message_count": 1,
            "thread_metadata": {"archived": false, "locked": false},
        })
    };
    let server = ready::server(&serde_json::json!({
        "id": "10", "owner_id": "99", "properties": {"name": "Test"},
        "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": bits(
            permission::VIEW_CHANNEL | permission::SEND_MESSAGES
                | permission::READ_MESSAGE_HISTORY | permission::SEND_MESSAGES_IN_THREADS)}],
        "channels": [
            {"id": "11", "type": 0, "name": "general", "position": 0},
            {"id": "15", "type": 15, "name": "ideas", "position": 1,
             "default_sort_order": 1, "default_forum_layout": 0,
             "default_tag_setting": "match_all",
             "available_tags": [
                 {"id": "7", "name": "Bug", "emoji_id": null, "emoji_name": "🐛"},
                 {"id": "8", "name": "Idea", "emoji_id": null, "emoji_name": "💡"},
             ]},
            {"id": "16", "type": 16, "name": "showcase", "position": 2,
             "default_tag_setting": "match_all",
             "available_tags": [
                 {"id": "7", "name": "Bug", "emoji_id": null, "emoji_name": "🐛"},
                 {"id": "8", "name": "Idea", "emoji_id": null, "emoji_name": "💡"},
             ]},
        ],
        "threads": [
            post("15", "40", "Pinned", "41", 2, &["7"]),
            post("15", "45", "ActiveBug", "90", 0, &["7"]),
            post("15", "55", "Both", "55", 0, &["7", "8"]),
            post("15", "60", "OnlyIdea", "60", 0, &["8"]),
            post("16", "65", "Shot", "65", 0, &["8"]),
        ],
    }))
    .unwrap();
    let mut app = Application::default();
    app.apply(discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        servers: vec![MarkedServer::from(server)],
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let ideas = "discord:10:15".to_owned();
    let effects = app.dispatch(Action::SelectRoom(ideas.clone()));
    let asked =
        |effects: &[Effect], room: &str, query: Option<&str>, wanted: &[&str], all: bool| {
            effects.iter().any(|effect| {
                matches!(
                    effect,
                    Effect::Backend(Command::Discord(DiscordCommand::Threads {
                        room: asked_room,
                        query: asked_query,
                        tags,
                        match_all,
                        offset: 0,
                    })) if asked_room == room
                        && asked_query.as_deref() == query
                        && tags == wanted
                        && *match_all == all
                )
            })
        };
    let names = |app: &Application| {
        app.forum_posts()
            .unwrap()
            .active
            .into_iter()
            .map(|post| post.thread.name)
            .collect::<Vec<_>>()
    };

    // It opens with the forum's defaults: Date Posted, list layout, and all
    // picked tags required.
    assert!(asked(&effects, &ideas, None, &[], true));
    let forum = app.state.forum().unwrap();
    assert!(forum.by_creation && !forum.gallery && forum.list.match_all);
    assert_eq!(names(&app), ["Pinned", "OnlyIdea", "Both", "ActiveBug"]);

    // Switching the tag setting with no tags picked and no search changes
    // the setting alone, and setting it again asks for nothing.
    assert!(app.dispatch(Action::SetForumMatchAll(false)).is_empty());
    assert!(!app.state.forum().unwrap().list.match_all);
    assert!(app.dispatch(Action::SetForumMatchAll(false)).is_empty());
    // With no tags, accept an archive page requested before changing the
    // setting and a title search requested before resetting it.
    app.apply(Event::Threads {
        room: ideas.clone(),
        query: None,
        tags: vec![],
        match_all: true,
        offset: 0,
        result: Ok((vec![], false)),
        starters: vec![],
    });
    assert!(!app.state.forum().unwrap().list.loading);
    app.dispatch(Action::SearchPosts("Both".into()));
    assert!(app.dispatch(Action::ResetForumView).is_empty());
    assert!(app.state.forum().unwrap().list.match_all);
    app.apply(Event::Threads {
        room: ideas.clone(),
        query: Some("Both".into()),
        tags: vec![],
        match_all: false,
        offset: 0,
        result: Ok((vec![], false)),
        starters: vec![],
    });
    assert_eq!(app.forum_posts().unwrap().found, Some(Some(Ok(vec![]))));
    assert!(app.dispatch(Action::SetForumMatchAll(false)).is_empty());
    assert_eq!(app.forum_posts().unwrap().found, Some(Some(Ok(vec![]))));
    app.dispatch(Action::SearchPosts(String::new()));
    assert!(app.dispatch(Action::SetForumMatchAll(true)).is_empty());

    // With tags picked, matching all keeps the posts with both and asks for
    // older posts with the setting; matching some asks again and keeps those
    // with either.
    let effects = app.dispatch(Action::ToggleForumTag("7".into()));
    assert!(asked(&effects, &ideas, None, &["7"], true));
    let effects = app.dispatch(Action::ToggleForumTag("8".into()));
    assert!(asked(&effects, &ideas, None, &["7", "8"], true));
    assert_eq!(names(&app), ["Both"]);
    let effects = app.dispatch(Action::SetForumMatchAll(false));
    assert!(asked(&effects, &ideas, None, &["7", "8"], false));
    assert_eq!(names(&app), ["Pinned", "OnlyIdea", "Both", "ActiveBug"]);
    assert!(app.dispatch(Action::SetForumMatchAll(false)).is_empty());

    // A search that shows comes again with the new setting, and a page
    // asked with the old setting is dropped.
    app.dispatch(Action::SearchPosts("Both".into()));
    let effects = app.dispatch(Action::SetForumMatchAll(true));
    assert!(asked(&effects, &ideas, None, &["7", "8"], true));
    assert!(asked(&effects, &ideas, Some("Both"), &["7", "8"], true));
    app.apply(Event::Threads {
        room: ideas.clone(),
        query: Some("Both".into()),
        tags: vec!["7".into(), "8".into()],
        match_all: false,
        offset: 0,
        result: Ok((vec![], false)),
        starters: vec![("discord:10:55".into(), None)],
    });
    assert!(
        !app.state
            .forum()
            .unwrap()
            .starters
            .contains_key("discord:10:55")
    );
    assert!(
        app.state
            .forum()
            .unwrap()
            .list
            .search
            .as_ref()
            .unwrap()
            .found
            .is_none()
    );
    app.apply(Event::Threads {
        room: ideas.clone(),
        query: Some("Both".into()),
        tags: vec!["7".into(), "8".into()],
        match_all: true,
        offset: 0,
        result: Ok((vec![], false)),
        starters: vec![],
    });
    assert!(
        app.state
            .forum()
            .unwrap()
            .list
            .search
            .as_ref()
            .unwrap()
            .found
            .is_some()
    );
    app.dispatch(Action::SearchPosts(String::new()));

    // Changing the sort and view, then Reset: back to the forum's defaults
    // and all posts again, asking for older posts without tags.
    assert!(app.dispatch(Action::SetForumSort(false)).is_empty());
    app.dispatch(Action::SetForumGallery(true));
    let effects = app.dispatch(Action::SetForumMatchAll(false));
    assert!(asked(&effects, &ideas, None, &["7", "8"], false));
    let effects = app.dispatch(Action::ResetForumView);
    let forum = app.state.forum().unwrap();
    assert!(forum.by_creation && !forum.gallery && forum.list.match_all);
    assert!(forum.tags().is_empty());
    assert!(asked(&effects, &ideas, None, &[], true));
    assert_eq!(names(&app), ["Pinned", "OnlyIdea", "Both", "ActiveBug"]);
    // Already at its defaults, Reset asks for nothing.
    assert!(app.dispatch(Action::ResetForumView).is_empty());

    // Sort and view alone come back with Reset without asking for anything.
    assert!(app.dispatch(Action::SetForumSort(false)).is_empty());
    app.dispatch(Action::SetForumGallery(true));
    assert!(app.dispatch(Action::ResetForumView).is_empty());
    let forum = app.state.forum().unwrap();
    assert!(forum.by_creation && !forum.gallery);

    // A search that shows comes again without the cleared tags.
    app.dispatch(Action::ToggleForumTag("7".into()));
    app.dispatch(Action::SearchPosts("Pinned".into()));
    let effects = app.dispatch(Action::ResetForumView);
    assert!(asked(&effects, &ideas, None, &[], true));
    assert!(asked(&effects, &ideas, Some("Pinned"), &[], true));
    app.dispatch(Action::SearchPosts(String::new()));

    // Another room forgets the changes; opening it again starts at defaults.
    app.dispatch(Action::SetForumSort(false));
    app.dispatch(Action::SetForumGallery(true));
    app.dispatch(Action::SetForumMatchAll(false));
    app.dispatch(Action::ToggleForumTag("8".into()));
    app.dispatch(Action::SelectRoom("discord:10:11".into()));
    assert!(app.state.forum.is_none());
    let effects = app.dispatch(Action::SelectRoom(ideas.clone()));
    assert!(asked(&effects, &ideas, None, &[], true));
    let forum = app.state.forum().unwrap();
    assert!(forum.by_creation && !forum.gallery && forum.list.match_all);
    assert!(forum.tags().is_empty());

    // A media channel always stays in gallery layout; its tag setting and
    // picked tags work as a forum's do, and Reset restores its defaults.
    let showcase = "discord:10:16".to_owned();
    let effects = app.dispatch(Action::SelectRoom(showcase.clone()));
    assert!(asked(&effects, &showcase, None, &[], true));
    let forum = app.state.forum().unwrap();
    assert!(forum.gallery && !forum.by_creation && forum.list.match_all);
    let effects = app.dispatch(Action::ToggleForumTag("8".into()));
    assert!(asked(&effects, &showcase, None, &["8"], true));
    let effects = app.dispatch(Action::SetForumMatchAll(false));
    assert!(asked(&effects, &showcase, None, &["8"], false));
    app.dispatch(Action::SetForumSort(true));
    app.dispatch(Action::SetForumGallery(false));
    let forum = app.state.forum().unwrap();
    assert!(forum.gallery && forum.by_creation && !forum.list.match_all);
    let effects = app.dispatch(Action::ResetForumView);
    assert!(asked(&effects, &showcase, None, &[], true));
    let forum = app.state.forum().unwrap();
    assert!(forum.gallery && !forum.by_creation && forum.list.match_all);
    assert!(forum.tags().is_empty());

    // With no forum open the actions do nothing, and a forum whose channel
    // is unknown resets to the plain defaults without failing.
    app.dispatch(Action::SelectRoom("discord:10:11".into()));
    assert!(app.dispatch(Action::SetForumMatchAll(true)).is_empty());
    assert!(app.dispatch(Action::ResetForumView).is_empty());
    app.dispatch(Action::SelectRoom(ideas));
    {
        let forum = app.state.forum.as_mut().unwrap();
        forum.list.room = "discord:10:999".into();
        forum.by_creation = true;
        forum.gallery = true;
        forum.list.match_all = true;
        forum.list.tags = vec!["7".into()];
    }
    app.state.selected = Some("discord:10:999".into());
    assert!(app.forum_info("discord:10:999").is_none());
    let effects = app.dispatch(Action::ResetForumView);
    assert!(asked(&effects, "discord:10:999", None, &[], false));
    let forum = app.state.forum().unwrap();
    assert!(!forum.by_creation && !forum.gallery && !forum.list.match_all);
    assert!(forum.tags().is_empty());
}
