//! Threads beside a channel, forum posts, and their sidebar connectors.

use std::sync::Arc;

use iced::{
    keyboard::{self, key},
    widget::Id,
};
use yapfast_core::chat::ChatMessage;

use super::{change, interact, preview, shows};
use crate::thread::COMPOSER;

#[test]
fn creating_from_the_threads_popover_uses_its_channel() {
    use crate::app::Message;
    use crate::header_popovers::Event;
    use yapfast_core::application::Action;
    use yapfast_core::yapfast_discord::ready::permission;

    let (mut app, _folder) = super::server::discord_server(
        permission::CREATE_PUBLIC_THREADS | permission::READ_MESSAGE_HISTORY,
        |_, _| {},
    );
    app.client.dispatch(Action::Open("discord:10:11".into()));
    app.client.dispatch(Action::ShowThreads(true));
    assert!(app.client.state().thread_list().is_some());
    let _ = app.update(Message::Popover(Event::CreateThread));
    assert!(app.client.state().new_thread().is_some());
    assert!(app.client.state().thread_list().is_none());
}

/// The preview with a thread of its open channel, "Plans", beside it,
/// holding one message.
fn thread_beside() -> (crate::app::App, tempfile::TempDir) {
    let (mut app, folder) = preview();
    change(&mut app, |state| {
        let channel = state.selected.clone().expect("an open channel");
        let mut thread = (*state.rooms[0]).clone();
        thread.id = "plans".into();
        thread.name = "Plans".into();
        thread.parent = Some(channel);
        state.rooms.push(Arc::new(thread));
        // The core's type isn't named outside it; its fields are.
        state.aside = Some(Default::default());
        let aside = state.aside.as_mut().expect("the thread beside");
        aside.room = "plans".into();
        aside.ready = true;
        aside.history_start = true;
        aside.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "t0".into(),
            author: "Sam".into(),
            body: "Saturday works for me".into(),
            timestamp: 1,
            can_reply: true,
            ..Default::default()
        })]);
    });
    (app, folder)
}

#[test]
fn a_thread_beside_shows_its_messages_and_writes_in_its_own_room() {
    let (mut app, _folder) = thread_beside();
    assert!(shows(&app, "Saturday works for me"));
    assert!(shows(&app, "Plans"));
    interact(&mut app, |ui| {
        ui.click(Id::new(COMPOSER)).expect("the thread's composer");
        ui.typewrite("see you there");
    });
    let state = app.client.state();
    assert_eq!(state.aside_draft(), "see you there");
    assert!(
        app.composer.draft.is_empty(),
        "the channel's draft stays its own"
    );
}

#[test]
fn escape_with_everything_read_closes_the_thread_beside() {
    let (mut app, _folder) = thread_beside();
    assert!(app.aside.is_some());
    let _ = app.update(crate::app::Message::Key(
        keyboard::Key::Named(key::Named::Escape),
        keyboard::Modifiers::empty(),
    ));
    assert!(app.client.state().aside.is_none(), "as Discord's sidebar");
}

#[test]
fn page_keys_scroll_the_thread_beside_not_the_channel() {
    let (mut app, _folder) = thread_beside();
    let _ = app.update(crate::app::Message::Key(
        keyboard::Key::Named(key::Named::PageUp),
        keyboard::Modifiers::empty(),
    ));
    assert_eq!(app.timeline.from_end, 0.0, "the channel stays");
}

#[test]
fn closing_the_thread_beside_lets_go_of_its_rows() {
    let (mut app, _folder) = thread_beside();
    assert!(app.aside.is_some());
    let _ = app.update(crate::app::Message::Thread(crate::thread::Event::Close));
    assert!(app.client.state().aside.is_none());
    assert!(app.aside.is_none());
    assert!(!shows(&app, "Saturday works for me"));
}

#[test]
fn the_thread_besides_edge_drags_it_wider_within_its_room_and_keeps_it() {
    use crate::{app::Message, thread::Event};
    let (mut app, folder) = thread_beside();
    app.shell.frame = iced::Size::new(1600.0, 900.0);
    crate::window_bar::fit_window(&mut app);
    assert_eq!(crate::thread::aside_width(&app), crate::thread::WIDTH);
    // Dragged 100 px to the left, the panel grows by as much.
    let _ = app.update(Message::Thread(Event::Resize(-60.0)));
    let _ = app.update(Message::Thread(Event::Resize(-100.0)));
    assert_eq!(crate::thread::aside_width(&app), 520.0);
    let _ = app.update(Message::Thread(Event::Resized));
    assert_eq!(
        crate::layout::Layout::read(folder.path()).aside_width,
        Some(520.0),
        "kept as it's let go"
    );
    // Never past 800 px, nor narrower than 320.
    let _ = app.update(Message::Thread(Event::Resize(-900.0)));
    assert_eq!(crate::thread::aside_width(&app), 800.0);
    let _ = app.update(Message::Thread(Event::Resized));
    let _ = app.update(Message::Thread(Event::Resize(900.0)));
    assert_eq!(crate::thread::aside_width(&app), 320.0);
    let _ = app.update(Message::Thread(Event::Resized));
    // A double click puts it back.
    let _ = app.update(Message::Thread(Event::ResetWidth));
    assert_eq!(crate::thread::aside_width(&app), crate::thread::WIDTH);
}

#[test]
fn escape_from_anywhere_cancels_the_channels_reply_then_the_threads() {
    use crate::app::Message;
    use yapfast_core::application::Action;
    let (mut app, _folder) = thread_beside();
    let channels = app
        .timeline
        .messages
        .last()
        .expect("the channel's messages")
        .item
        .clone();
    app.client.dispatch(Action::Reply(channels));
    app.client.dispatch(Action::Reply("t0".into()));
    let _ = app.sync();
    let escape = |app: &mut crate::app::App| {
        let _ = app.update(Message::Key(
            keyboard::Key::Named(key::Named::Escape),
            keyboard::Modifiers::default(),
        ));
    };
    let replies = |app: &crate::app::App| {
        let state = app.client.state();
        (state.compose().is_some(), state.aside_compose().is_some())
    };
    assert_eq!(replies(&app), (true, true));
    escape(&mut app);
    assert_eq!(replies(&app), (false, true), "the channel's first");
    escape(&mut app);
    assert_eq!(replies(&app), (false, false));
}

#[test]
fn typing_with_nothing_focused_goes_to_the_composer_used_last() {
    use crate::app::Message;
    let (mut app, _folder) = thread_beside();
    let letter = |app: &mut crate::app::App, text: &str| {
        let _ = app.update(Message::Key(
            keyboard::Key::Character(text.into()),
            keyboard::Modifiers::default(),
        ));
    };
    // The thread's from when it opens.
    letter(&mut app, "a");
    assert_eq!(app.client.state().aside_draft(), "a");
    assert!(app.composer.draft.is_empty());
    // The channel's once it's written in.
    interact(&mut app, |ui| {
        ui.click(Id::new(crate::composer::COMPOSER))
            .expect("the channel's composer");
        ui.typewrite("b");
    });
    letter(&mut app, "c");
    assert_eq!(app.composer.draft.text(), "bc");
    assert_eq!(app.client.state().aside_draft(), "a");
}

#[test]
fn files_dropped_over_the_thread_go_to_it() {
    use crate::uploads::Event;
    let (mut app, folder) = thread_beside();
    // The preview takes no files: as a trusted Matrix device's instead.
    change(&mut app, |state| {
        state.preview = false;
        state.trusted = true;
        for room in &mut state.rooms {
            Arc::make_mut(room).encrypted = true;
        }
    });
    let file = folder.path().join("notes.txt");
    std::fs::write(&file, "seeds").expect("a file");
    let width = app.shell.frame.width;
    let _ = crate::uploads::update(&mut app, Event::Hovered);
    let _ = crate::uploads::update(
        &mut app,
        Event::Moved(iced::Point::new(width - 50.0, 300.0)),
    );
    assert!(app.uploads.drop.aside);
    let _ = crate::uploads::update(&mut app, Event::Dropped(file.clone()));
    let _ = crate::uploads::update(&mut app, Event::Drop);
    assert_eq!(
        app.client.state().aside_staged().len(),
        1,
        "staged in the thread"
    );
    assert!(app.client.state().staged().is_empty());
    // Over the channel they go to the channel.
    let _ = crate::uploads::update(&mut app, Event::Moved(iced::Point::new(500.0, 300.0)));
    let _ = crate::uploads::update(&mut app, Event::Dropped(file));
    let _ = crate::uploads::update(&mut app, Event::Drop);
    assert_eq!(app.client.state().staged().len(), 1);
}

#[test]
fn the_new_thread_form_takes_files_dropped_pasted_and_removed() {
    use crate::{composer::Writing, uploads::Event};
    let (mut app, folder) = preview();
    // The preview takes no files: as a trusted Matrix device's instead.
    change(&mut app, |state| {
        state.preview = false;
        state.trusted = true;
        for room in &mut state.rooms {
            Arc::make_mut(room).encrypted = true;
        }
        let channel = state.selected.clone().expect("an open channel");
        // The core's type isn't named outside it; its fields are.
        state.new_thread = Some(Default::default());
        state.new_thread.as_mut().expect("the form").room = channel;
    });
    let file = |name: &str| {
        let path = folder.path().join(name);
        std::fs::write(&path, "seeds").expect("a file");
        path
    };
    let width = app.shell.frame.width;
    let _ = crate::uploads::update(&mut app, Event::Hovered);
    let _ = crate::uploads::update(
        &mut app,
        Event::Moved(iced::Point::new(width - 50.0, 300.0)),
    );
    assert!(app.uploads.drop.aside, "over the form");
    let _ = crate::uploads::update(&mut app, Event::Dropped(file("notes.txt")));
    let _ = crate::uploads::update(&mut app, Event::Drop);
    let _ = crate::uploads::update(
        &mut app,
        Event::Clipboard(Writing::NewThread, Some(vec![file("plan.txt")])),
    );
    let state = app.client.state();
    let names: Vec<_> = state
        .new_thread()
        .expect("the form")
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["notes.txt", "plan.txt"], "dropped, then pasted");
    assert!(state.staged().is_empty(), "the channel's composer stays");
    // Out of the preview the window asks to sign in: back in it, to look.
    change(&mut app, |state| state.preview = true);
    assert!(shows(&app, "plan.txt"), "in the form's tray");
    change(&mut app, |state| state.preview = false);
    let _ = crate::uploads::update(&mut app, Event::UnstageFirst(0));
    let state = app.client.state();
    assert_eq!(state.new_thread().expect("the form").files.len(), 1);
}

#[test]
fn files_dropped_where_search_hides_the_thread_go_to_the_channel() {
    use crate::uploads::Event;
    let (mut app, folder) = thread_beside();
    change(&mut app, |state| {
        state.preview = false;
        state.trusted = true;
        for room in &mut state.rooms {
            Arc::make_mut(room).encrypted = true;
        }
        // Search's results take the thread's place.
        for room in &mut state.rooms {
            Arc::make_mut(room).capabilities.search = true;
        }
        let place = state.search_place().expect("a place to search");
        state.search = Some(yapfast_core::application::Search {
            place,
            query: "seeds".into(),
            ..Default::default()
        });
    });
    assert!(crate::search::search_shown(&app) && !crate::thread::aside_shown(&app));
    let file = folder.path().join("notes.txt");
    std::fs::write(&file, "seeds").expect("a file");
    let width = app.shell.frame.width;
    let _ = crate::uploads::update(&mut app, Event::Hovered);
    let _ = crate::uploads::update(
        &mut app,
        Event::Moved(iced::Point::new(width - 50.0, 300.0)),
    );
    assert!(!app.uploads.drop.aside, "not over a thread that shows");
    let _ = crate::uploads::update(&mut app, Event::Dropped(file));
    let _ = crate::uploads::update(&mut app, Event::Drop);
    assert!(app.client.state().aside_staged().is_empty());
    assert_eq!(
        app.client.state().staged().len(),
        1,
        "staged in the channel"
    );
}

#[test]
fn the_thread_besides_composer_suggests_over_itself() {
    let (mut app, _folder) = thread_beside();
    interact(&mut app, |ui| {
        ui.click(Id::new(COMPOSER)).expect("the thread's composer");
        ui.typewrite("hi :smi");
    });
    assert!(
        crate::suggest::suggesting(app.ctx(), crate::composer::Writing::Aside),
        "emoji suggested for the thread's draft"
    );
    assert!(shows(&app, "EMOJI MATCHING :smi"));
    assert!(!crate::suggest::suggesting(
        app.ctx(),
        crate::composer::Writing::Draft
    ));
}

/// The platform's pointer as X11's and Windows' are asked, at a point set
/// by the test.
struct Pointer(std::sync::Mutex<(f64, f64)>);

impl crate::desktop::PointerAt for Pointer {
    fn at(&self) -> Option<(f64, f64)> {
        Some(*self.0.lock().expect("the point"))
    }
}

#[test]
fn where_winit_says_nothing_of_a_drag_the_platforms_pointer_says_where() {
    use crate::uploads::{Event, Following};
    let (mut app, folder) = thread_beside();
    change(&mut app, |state| {
        state.preview = false;
        state.trusted = true;
        for room in &mut state.rooms {
            Arc::make_mut(room).encrypted = true;
        }
    });
    let file = folder.path().join("notes.txt");
    std::fs::write(&file, "seeds").expect("a file");
    let width = f64::from(app.shell.frame.width);
    let pointer = Arc::new(Pointer(std::sync::Mutex::new((500.0, 300.0))));
    let _ = crate::uploads::update(&mut app, Event::Hovered);
    let _ = crate::uploads::update(&mut app, Event::Pointer(Following(Some(pointer.clone()))));
    assert!(!app.uploads.drop.aside, "over the channel");
    assert!(
        crate::uploads::follow_subscription(&app).is_some(),
        "asked while they hover"
    );
    // Moved over the thread and let go there, without a look in between:
    // where it was let go counts.
    *pointer.0.lock().expect("the point") = (width - 50.0, 300.0);
    let _ = crate::uploads::update(&mut app, Event::Dropped(file));
    let _ = crate::uploads::update(&mut app, Event::Drop);
    assert_eq!(
        app.client.state().aside_staged().len(),
        1,
        "staged in the thread"
    );
    assert!(
        crate::uploads::follow_subscription(&app).is_none(),
        "and no longer asked"
    );
}

#[test]
fn a_thread_whose_rows_fit_tells_them_without_a_scroll() {
    // Its scrollable never reports a viewport while its rows fit, so the
    // rows in view are told as its messages come: their pictures load.
    let (app, _folder) = thread_beside();
    let aside = app.aside.as_ref().expect("the thread beside");
    assert!(aside.told(), "its rows were told as its messages came");
}

#[test]
fn a_report_the_throttle_holds_back_follows_after_it() {
    use crate::{app::Message, thread::Event};
    let (mut app, _folder) = thread_beside();
    let _ = app.update(Message::Thread(Event::Report));
    // A second within the throttle: held back, and a timer for it.
    let held = app.update(Message::Thread(Event::Report));
    assert!(held.units() > 0, "a timer for the held report");
}

#[test]
fn a_pictures_menu_in_the_thread_beside_opens_with_its_messages_rows() {
    use crate::{app::Message, image_viewer::Event};
    let (mut app, _folder) = thread_beside();
    change(&mut app, |state| {
        let aside = state.aside.as_mut().expect("the thread beside");
        let messages = Arc::make_mut(&mut aside.messages);
        let message = Arc::make_mut(&mut messages[0]);
        message.attachments = vec![yapfast_core::chat::Attachment {
            name: "map.png".into(),
            size: None,
            image: true,
            dimensions: Some((400, 300)),
            preview: None,
            preview_failed: false,
            placement: yapfast_core::chat::Placement::Message,
            from_embed: false,
            spoiler: false,
            video: false,
            audio: false,
            gif: None,
            url: Some("https://example.com/map.png".into()),
            description: None,
        }];
    });
    let _ = app.update(Message::Image(Event::Menu("t0".into(), 0, false)));
    let menu = app.win.menu.as_ref().expect("a menu");
    assert_eq!(menu.item.as_deref(), Some("t0"));
    assert!(
        menu.rows.iter().any(|row| row.label == "Copy Link"),
        "with the picture's rows"
    );
}

#[test]
fn a_sent_threads_picture_lets_go_of_its_preview_beside_a_channels_file() {
    use crate::uploads::Event;
    let (mut app, folder) = thread_beside();
    change(&mut app, |state| {
        state.preview = false;
        state.trusted = true;
        for room in &mut state.rooms {
            Arc::make_mut(room).encrypted = true;
        }
    });
    let (notes, picture) = (folder.path().join("notes.txt"), folder.path().join("a.png"));
    std::fs::write(&notes, "seeds").expect("a file");
    std::fs::write(&picture, "not really").expect("a picture");
    let _ = crate::uploads::update(&mut app, Event::Chosen(vec![notes]));
    let _ = crate::uploads::update(&mut app, Event::ChosenAside(vec![picture.clone()]));
    assert!(
        app.uploads.thumbnails.contains_key(&picture),
        "its preview asked for"
    );
    // One staged in each place, one preview: as many as the channel has.
    let _ = crate::uploads::update(&mut app, Event::UnstageAside(0));
    assert!(app.client.state().aside_staged().is_empty());
    assert!(
        !app.uploads.thumbnails.contains_key(&picture),
        "the thread's picture's preview let go"
    );
}

/// The window on a Discord server with a forum, #ideas, holding a post,
/// "Dark mode", which this account follows, open in place with its first
/// message loaded.
fn forum_post_open() -> (crate::app::App, tempfile::TempDir) {
    use yapfast_core::{application::Action, yapfast_discord::ready};
    let (mut app, folder) = super::server::discord_server(
        ready::permission::READ_MESSAGE_HISTORY | ready::permission::ADD_REACTIONS,
        |server, _| {
            let forum = ready::server(&serde_json::json!({
                "id": "10", "owner_id": "99", "properties": {"name": "Test"},
                "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": "0"}],
                "channels": [{"id": "15", "type": 15, "name": "ideas", "position": 2,
                    "available_tags": [{"id": "7", "name": "Suggestion"}]}],
                "threads": [{"id": "45", "type": 11, "name": "Dark mode", "parent_id": "15",
                             "owner_id": "1",
                             "guild_id": "10", "last_message_id": "45", "message_count": 1,
                             "thread_metadata": {"archived": false, "locked": false}}],
            }))
            .expect("the forum");
            server.text_channels.extend(forum.text_channels);
            std::sync::Arc::make_mut(&mut server.threads)
                .extend(std::sync::Arc::unwrap_or_clone(forum.threads));
        },
    );
    app.client.dispatch(Action::Navigate(
        yapfast_core::application::Navigation::Server("discord:10".into()),
    ));
    app.client
        .dispatch(Action::SelectRoom("discord:10:45".into()));
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "d:45".into(),
            author: "Sam".into(),
            body: "A dark theme, please".into(),
            timestamp: 1,
            can_react: true,
            ..Default::default()
        })]);
    });
    (app, folder)
}

#[test]
fn a_forum_posts_more_menu_opens_the_tag_editor() {
    use yapfast_core::chat::{Command, DiscordCommand, ThreadEdit};
    let (mut app, _folder) = forum_post_open();
    let _ = crate::place_menus::open_thread_more(
        &mut app,
        "discord:10:45",
        iced::Point::new(400.0, 60.0),
    );
    interact(&mut app, |ui| {
        ui.click("Edit tags").expect("edit tags");
    });
    assert!(shows(&app, "Suggestion"));
    interact(&mut app, |ui| {
        ui.click("Suggestion").expect("select tag");
        ui.click("Save").expect("save tags");
    });
    assert!(app.client.sent.iter().any(|command| matches!(
        command,
        Command::Discord(DiscordCommand::EditThread { room, edit: ThreadEdit::Tags(tags) })
            if room == "discord:10:45" && tags == &["7"]
    )));
}

#[test]
fn a_followed_forum_posts_menu_orders_and_performs_its_actions() {
    use crate::{app::Message, menus::Event};
    use yapfast_core::{
        application::Action,
        chat::{Command, DiscordCommand, Muting, NotificationChange, NotifyLevel},
    };
    let (mut app, _folder) = forum_post_open();
    let room = "discord:10:45";
    app.client
        .dispatch(Action::SelectRoom("discord:10:15".into()));
    change(&mut app, |state| {
        Arc::make_mut(state.rooms.iter_mut().find(|item| item.id == room).unwrap()).unread = 1;
    });
    app.layout.developer_mode = true;
    let open = |app: &mut crate::app::App| {
        interact(app, |ui| {
            let at = super::last(ui, "Dark mode");
            ui.point_at(at);
            ui.simulate([iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Right,
            ))]);
        });
    };
    open(&mut app);
    let menu = app.win.menu.as_ref().expect("post menu");
    assert_eq!(menu.place.as_deref(), Some(room));
    let labels: Vec<_> = menu.rows.iter().map(|row| row.label.as_ref()).collect();
    assert_eq!(
        &labels[..6],
        [
            "Mark as read",
            "Add to Favorites",
            "Copy link",
            "Mute post",
            "Notification settings",
            "Unfollow post"
        ]
    );
    assert_eq!(labels.last(), Some(&"Copy thread ID"));
    assert!(!menu.rows[0].disabled);
    assert!(menu.rows[3].submenu.len() > 1);
    assert_eq!(menu.rows[4].submenu.len(), 4);
    let last = menu.rows.len() - 1;
    let choose = |app: &mut crate::app::App, index| app.update(Message::Menu(Event::Choose(index)));
    assert_eq!(
        super::clipboard_writes(choose(&mut app, 2)),
        ["https://discord.com/channels/10/45"]
    );
    open(&mut app);
    assert_eq!(super::clipboard_writes(choose(&mut app, last)), ["45"]);
    open(&mut app);
    let _ = choose(&mut app, 0);
    open(&mut app);
    let _ = choose(&mut app, 1);
    open(&mut app);
    let _ = choose(&mut app, 3);
    open(&mut app);
    let _ = app.update(Message::Menu(Event::Light(4)));
    let _ = app.update(Message::Menu(Event::SubChoose(3)));
    open(&mut app);
    let _ = choose(&mut app, 5);
    let sent = &app.client.sent;
    assert!(sent.iter().any(
        |command| matches!(command, Command::MarkRead { room: target, .. } if target == room)
    ));
    assert!(sent.iter().any(|command| matches!(command, Command::Discord(DiscordCommand::FavoriteChannel { room: target, favorite: true }) if target == room)));
    assert!(sent.iter().any(|command| matches!(command, Command::Discord(DiscordCommand::ThreadNotifications { room: target, change: NotificationChange::Mute(Muting::Always) }) if target == room)));
    assert!(sent.iter().any(|command| matches!(command, Command::Discord(DiscordCommand::ThreadNotifications { room: target, change: NotificationChange::Level(Some(NotifyLevel::Nothing)) }) if target == room)));
    assert!(sent.iter().any(|command| matches!(command, Command::Discord(DiscordCommand::JoinThread { room: target, join: false, .. }) if target == room)));
}

#[test]
fn a_forum_post_opened_in_place_has_its_bar_under_the_header() {
    use yapfast_core::chat::{Command, DiscordCommand};
    let (mut app, _folder) = forum_post_open();
    assert!(shows(&app, "A dark theme, please"));
    for words in ["React to post", "Following"] {
        assert!(shows(&app, words), "{words}");
    }
    // React to post opens the picker for the post's first message.
    interact(&mut app, |ui| {
        ui.click("React to post").expect("React to post");
    });
    let spot = app.forum_post.react_spot.get();
    assert!(spot.height > 0.0, "the button's place is noted");
    assert!(
        matches!(
            app.win.picker.get().map(|picker| &picker.target),
            Some(crate::picker::Target::React(item, at))
                if item == "d:45" && at.x == spot.x && at.y == spot.y + spot.height + 4.0
        ),
        "the picker opens under the button"
    );
    let _ = crate::picker::close_picker(&mut app);
    // Without Add Reactions, React to post is hidden.
    change(&mut app, |state| {
        if let Some(room) = state.rooms.iter_mut().find(|r| r.id == "discord:10:45") {
            Arc::make_mut(room).reacts = yapfast_core::chat::Reacts::Existing;
        }
    });
    assert!(
        !shows(&app, "React to post"),
        "React to post hides without Add Reactions"
    );
    change(&mut app, |state| {
        if let Some(room) = state.rooms.iter_mut().find(|r| r.id == "discord:10:45") {
            Arc::make_mut(room).reacts = yapfast_core::chat::Reacts::Any;
        }
    });
    // Following leaves the post.
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Following").expect("Following");
    });
    assert!(
        app.client.sent.iter().any(|command| matches!(
            command,
            Command::Discord(DiscordCommand::JoinThread { room, join: false, .. })
                if room == "discord:10:45"
        )),
        "Following leaves the post"
    );
}

#[test]
fn a_forum_posts_bar_waits_for_its_first_message_to_react_and_a_channel_has_none() {
    let (mut app, _folder) = forum_post_open();
    change(&mut app, |state| {
        state.messages = Arc::new(Vec::new());
    });
    assert!(shows(&app, "Following"));
    assert!(!shows(&app, "React to post"));
    app.client
        .dispatch(yapfast_core::application::Action::SelectRoom(
            "discord:10:11".into(),
        ));
    let _ = app.sync();
    assert!(!shows(&app, "Following"));
}

#[test]
fn a_forums_row_counts_its_posts_mentions_and_the_server_counts_them_once() {
    use crate::sidebar::SideRow;
    let (mut app, _folder) = forum_post_open();
    super::unread(&mut app, "discord:10:45", 2);
    let _ = app.sync();
    assert!(
        app.sidebar.rows.iter().any(|row| matches!(
            row,
            SideRow::Room(room) if room.id == "discord:10:15" && room.badge == "2" && room.posts == "1"
        )),
        "the forum's row counts the post's mentions and the unread post"
    );
    let server = app
        .rail
        .items
        .iter()
        .find(|item| item.id == "discord:10")
        .expect("the server's tile");
    // The fixture's #general has a mention of its own.
    assert_eq!(server.badge, "3", "the post's mentions count once");
}

#[test]
fn sidebar_connectors_curve_into_text_threads_and_forum_posts() {
    use iced::{Color, Settings, Size};
    use iced_test::Simulator;
    use yapfast_core::{
        application::{Action, Navigation},
        yapfast_discord::ready,
    };

    let (mut app, folder) = super::server::discord_server(0, |server, _| {
        let extra = ready::server(&serde_json::json!({
            "id": "10", "owner_id": "99", "properties": {"name": "Test"},
            "channels": [{"id": "15", "type": 15, "name": "ideas", "position": 2}],
            "threads": [
                {"id": "41", "type": 11, "name": "Plans", "parent_id": "11", "guild_id": "10"},
                {"id": "42", "type": 11, "name": "Notes", "parent_id": "11", "guild_id": "10"},
                {"id": "43", "type": 11, "name": "Dark mode", "parent_id": "15", "guild_id": "10"},
                {"id": "44", "type": 11, "name": "Shortcuts", "parent_id": "15", "guild_id": "10"}
            ]
        }))
        .expect("a forum and four threads");
        server.text_channels.extend(extra.text_channels);
        std::sync::Arc::make_mut(&mut server.threads)
            .extend(std::sync::Arc::unwrap_or_clone(extra.threads));
        for thread in std::sync::Arc::make_mut(&mut server.threads) {
            thread.thread.as_mut().expect("thread details").joined = true;
        }
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.client
        .dispatch(Action::SelectRoom("discord:10:11".into()));
    let _ = app.sync();

    // A theme with taller rows and a wider gap between them: the stem
    // runs on through what the connector's square leaves.
    let source = folder.path().join("tall-rows");
    std::fs::create_dir_all(&source).expect("theme source");
    std::fs::write(
        source.join(yapfast_core::themes::MANIFEST),
        serde_json::to_vec(&serde_json::json!({
            "theme_api": 1, "id": "dev.example.tall", "name": "Tall", "version": "1.0.0",
            "variants": { "dark": {
                "base": "bonfire",
                "spacing": { "channel_row_height": 40 },
                "layout": { "channel_rows": { "gap": 6 } }
            } }
        }))
        .expect("manifest JSON"),
    )
    .expect("theme manifest");
    let fetched = yapfast_core::themes::install::Fetched::local(&source).expect("local package");
    let root = app.client.root().to_path_buf();
    let tall = app
        .themes
        .install_fetched(&root, &app.layout, &fetched)
        .expect("installed");

    for (theme, height, gap) in [
        ("bonfire", 32.0, 2.0),
        ("catppuccin-latte", 32.0, 2.0),
        (tall.as_str(), 40.0, 6.0),
    ] {
        app.theme = app.themes.find(theme).expect("the theme");
        let _ = app.sync();
        let pitch: f32 = height + gap;
        let size = Size::new(
            crate::sidebar::width(&app.layout, &app.theme),
            app.shell.frame.height,
        );
        let sidebar = crate::sidebar::view(&app.sidebar, app.ctx());
        let mut ui = Simulator::with_size(Settings::default(), size, sidebar);
        let mut bounds = |label: &str| {
            ui.find(label)
                .unwrap_or_else(|_| panic!("{label} is in the sidebar"))
                .visible_bounds()
                .expect("the whole row is in view")
        };
        let groups = [
            (bounds("general"), [bounds("Plans"), bounds("Notes")]),
            (bounds("ideas"), [bounds("Dark mode"), bounds("Shortcuts")]),
        ];
        let (width, _, rgba) = super::drawn(&mut ui);
        let is_colour = |x: f32, y: f32, colour: Color| {
            let at = ((y * 2.0) as usize * width as usize + (x * 2.0) as usize) * 4;
            rgba[at..at + 3]
                .iter()
                .zip(colour.into_rgba8())
                .all(|(&drawn, expected)| drawn.abs_diff(expected) <= 3)
        };
        let spine = |x, y| is_colour(x, y, app.theme.reply_spine);
        let ground = |x, y| is_colour(x, y, app.theme.sidebar);
        for (parent, mut threads) in groups {
            threads.sort_by(|a, b| a.y.total_cmp(&b.y));
            let [first, last] = threads;
            let first_y = first.center().y;
            let last_y = last.center().y;
            assert!(
                (first_y - parent.center().y - pitch).abs() < 0.01,
                "{theme}"
            );
            assert!((last_y - first_y - pitch).abs() < 0.01, "{theme}");
            assert!((first.x - parent.x).abs() < 0.01 && (last.x - first.x).abs() < 0.01);

            // The titles start 36 px into the row and the stem is at 17 px.
            let stem = first.x - 19.0;
            let start = first_y - height / 2.0 - gap + 3.0;
            let parent_foot = parent.center().y + height / 2.0;
            assert!(!spine(stem, start - 4.0), "starts below the parent face");
            assert!(
                ground(stem, parent_foot) && !ground(stem, parent_foot + 1.0),
                "{theme}: one pixel of space before the stem"
            );
            for y in (start * 2.0) as u32..((last_y - 6.0) * 2.0) as u32 {
                assert!(spine(stem, y as f32 / 2.0), "{theme}: gap in stem at {y}");
            }
            for y in [first_y, last_y] {
                assert!(
                    spine(stem + 7.0, y),
                    "the arm meets the middle of its title"
                );
                assert!(ground(stem + 7.0, y - 2.0) && ground(stem + 7.0, y + 2.0));
                assert!(ground(stem + 2.5, y - 4.0) && !ground(stem + 1.5, y - 2.0));
            }
            for offset in 0..=15 {
                assert!(
                    spine(stem + (offset as f32) / 2.0, first_y),
                    "{theme}: gap between the stem and arm at {offset}"
                );
            }
            assert!(
                !ground(stem + 1.5, first_y + 1.5) && ground(stem + 2.5, first_y + 4.0),
                "the continuing arm curves below with the same radius"
            );
            assert!(
                ground(stem, last_y + 3.0) && ground(stem, last_y + height / 2.0 + 1.0),
                "the terminal arm has no stub"
            );
        }
    }
}

#[test]
fn a_forum_sorts_filters_by_tag_and_renders_gallery_layout() {
    use yapfast_core::{application::Action, yapfast_discord::ready};
    let (mut app, _folder) = super::server::discord_server(
        ready::permission::READ_MESSAGE_HISTORY | ready::permission::SEND_MESSAGES,
        |server, _| {
            let mut forum = ready::server(&serde_json::json!({
                "id": "10", "owner_id": "99", "properties": {"name": "Test"},
                "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": "0"}],
                "channels": [
                    {
                        "id": "15", "type": 15, "name": "ideas", "position": 2,
                        "available_tags": [
                            {"id": "7", "name": "Bug", "emoji_id": null, "emoji_name": "🐛"},
                            {"id": "8", "name": "Feature", "emoji_id": null, "emoji_name": "✨"},
                        ],
                    },
                    {
                        "id": "16", "type": 16, "name": "showcase", "position": 3,
                        "default_tag_setting": "match_all",
                        "available_tags": [
                            {"id": "7", "name": "Bug", "emoji_id": null, "emoji_name": "🐛"},
                            {"id": "8", "name": "Feature", "emoji_id": null, "emoji_name": "✨"},
                        ],
                    },
                ],
                "threads": [
                    {
                        "id": "45", "type": 11, "name": "Crash fix", "parent_id": "15",
                        "guild_id": "10", "last_message_id": "90", "applied_tags": ["7"],
                        "message_count": 2, "thread_metadata": {"archived": false, "locked": false}
                    },
                    {
                        "id": "55", "type": 11, "name": "Dark theme", "parent_id": "15",
                        "guild_id": "10", "last_message_id": "55", "applied_tags": ["8"],
                        "message_count": 1, "thread_metadata": {"archived": false, "locked": false}
                    },
                    {
                        "id": "65", "type": 11, "name": "Screenshot", "parent_id": "16",
                        "guild_id": "10", "last_message_id": "65", "applied_tags": [],
                        "message_count": 0, "thread_metadata": {"archived": false, "locked": false}
                    },
                ],
            }))
            .expect("the forum and media channel");
            for thread in std::sync::Arc::make_mut(&mut forum.threads) {
                if let Some(meta) = thread.thread.as_deref_mut() {
                    meta.joined = false;
                }
            }
            server.text_channels.extend(forum.text_channels);
            std::sync::Arc::make_mut(&mut server.threads)
                .extend(std::sync::Arc::unwrap_or_clone(forum.threads));
        },
    );
    app.client.dispatch(Action::Navigate(
        yapfast_core::application::Navigation::Server("discord:10".into()),
    ));
    app.client
        .dispatch(Action::SelectRoom("discord:10:15".into()));
    let _ = app.sync();

    assert!(shows(&app, "Sort & View"));
    assert!(shows(&app, "Crash fix"));
    assert!(shows(&app, "Dark theme"));

    interact(&mut app, |ui| super::right_click(ui, "Crash fix"));
    let menu = app.win.menu.as_ref().expect("the list card's menu");
    assert_eq!(menu.place.as_deref(), Some("discord:10:45"));
    assert_eq!(
        menu.rows
            .iter()
            .map(|row| row.label.as_ref())
            .collect::<Vec<_>>(),
        [
            "Mark as read",
            "Add to Favorites",
            "Copy link",
            "Follow post"
        ]
    );
    assert!(menu.rows[0].disabled);
    assert!(shows(&app, "Follow post"));
    assert!(shows(&app, "Copy link"));
    assert!(app.client.state().aside.is_none());
    let _ = app.update(crate::app::Message::Menu(crate::menus::Event::Close));

    // Clicking a tag filter pill narrows the visible cards and shows Clear.
    interact(&mut app, |ui| {
        ui.click("Feature").expect("Feature tag filter");
    });
    assert!(shows(&app, "Dark theme"));
    assert!(!shows(&app, "Crash fix"));
    assert!(shows(&app, "Clear"));

    // Clicking Clear restores all posts.
    interact(&mut app, |ui| {
        ui.click("Clear").expect("Clear filter button");
    });
    assert!(shows(&app, "Crash fix"));
    assert!(shows(&app, "Dark theme"));

    // Sort & View menu switches sort order, gallery view, the tag setting
    // and resets them.
    interact(&mut app, |ui| {
        ui.click("Sort & View").expect("Sort & View button");
    });
    assert!(shows(&app, "SORT BY"));
    assert!(shows(&app, "Recently Active"));
    assert!(shows(&app, "Date Posted"));
    assert!(shows(&app, "VIEW AS"));
    assert!(shows(&app, "List View"));
    assert!(shows(&app, "Gallery View"));
    assert!(shows(&app, "TAG MATCHING"));
    assert!(shows(&app, "Match Some"));
    assert!(shows(&app, "Match All"));
    assert!(shows(&app, "Reset to default"));
    interact(&mut app, |ui| {
        ui.click("Match All").expect("Match All option");
    });
    assert!(app.client.state().forum().unwrap().list.match_all);
    assert!(shows(&app, "Crash fix"));
    assert!(shows(&app, "Dark theme"));

    // With two tags picked, Match All keeps only posts with both: none
    // here, until Match Some shows the posts with either.
    interact(&mut app, |ui| {
        ui.click("Bug").expect("Bug tag filter");
        ui.click("Feature").expect("Feature tag filter");
    });
    assert!(!shows(&app, "Crash fix"));
    assert!(!shows(&app, "Dark theme"));
    interact(&mut app, |ui| {
        ui.click("Sort & View").expect("Sort & View button");
    });
    interact(&mut app, |ui| {
        ui.click("Match Some").expect("Match Some option");
    });
    assert!(!app.client.state().forum().unwrap().list.match_all);
    assert!(shows(&app, "Crash fix"));
    assert!(shows(&app, "Dark theme"));

    interact(&mut app, |ui| {
        ui.click("Sort & View").expect("Sort & View button");
    });
    interact(&mut app, |ui| {
        ui.click("Date Posted").expect("Date Posted option");
    });
    assert!(app.client.state().forum().unwrap().by_creation);
    interact(&mut app, |ui| {
        ui.click("Sort & View").expect("Sort & View button");
    });
    interact(&mut app, |ui| {
        ui.click("Gallery View").expect("Gallery View option");
    });
    assert!(app.client.state().forum().unwrap().gallery);
    assert!(shows(&app, "Crash fix"));
    assert!(shows(&app, "Dark theme"));

    interact(&mut app, |ui| super::right_click(ui, "Dark theme"));
    let menu = app.win.menu.as_ref().expect("the gallery card's menu");
    assert_eq!(menu.place.as_deref(), Some("discord:10:55"));
    assert!(shows(&app, "Follow post"));
    assert!(shows(&app, "Copy link"));
    assert!(app.client.state().aside.is_none());
    let _ = app.update(crate::app::Message::Menu(crate::menus::Event::Close));

    // Reset puts back the forum's defaults and keeps the picked tags.
    interact(&mut app, |ui| {
        ui.click("Sort & View").expect("Sort & View button");
    });
    interact(&mut app, |ui| {
        ui.click("Reset to default").expect("Reset entry");
    });
    let forum = app.client.state().forum().unwrap();
    assert!(!forum.by_creation && !forum.gallery && !forum.list.match_all);
    assert_eq!(forum.tags(), ["7", "8"]);
    assert!(shows(&app, "Crash fix"));
    assert!(shows(&app, "Dark theme"));
    assert!(shows(&app, "Clear"));
    assert!(!shows(&app, "Match All"), "the menu closed");

    // Media channel opens in gallery view and only offers Sort (no List View),
    // with its tags' setting and Reset, which keeps gallery layout.
    app.client
        .dispatch(Action::SelectRoom("discord:10:16".into()));
    let _ = app.sync();
    let forum = app.client.state().forum().unwrap();
    assert!(forum.gallery && forum.list.match_all && !forum.by_creation);
    assert!(shows(&app, "Screenshot"));
    interact(&mut app, |ui| {
        ui.click("Sort").expect("Sort button");
    });
    interact(&mut app, |ui| {
        ui.click("Date Posted").expect("Date Posted option");
    });
    assert!(app.client.state().forum().unwrap().by_creation);
    interact(&mut app, |ui| {
        ui.click("Sort").expect("Sort button");
    });
    assert!(shows(&app, "SORT BY"));
    assert!(shows(&app, "Date Posted"));
    assert!(shows(&app, "TAG MATCHING"));
    assert!(shows(&app, "Match Some"));
    assert!(shows(&app, "Match All"));
    assert!(shows(&app, "Reset to default"));
    assert!(!shows(&app, "VIEW AS"));
    assert!(!shows(&app, "List View"));
    assert!(!shows(&app, "Gallery View"));
    interact(&mut app, |ui| {
        ui.click("Match Some").expect("Match Some option");
    });
    assert!(!app.client.state().forum().unwrap().list.match_all);
    interact(&mut app, |ui| {
        ui.click("Sort").expect("Sort button");
    });
    interact(&mut app, |ui| {
        ui.click("Reset to default").expect("Reset entry");
    });
    let forum = app.client.state().forum().unwrap();
    assert!(forum.gallery && forum.list.match_all && !forum.by_creation);
    assert!(forum.tags().is_empty());
    assert!(shows(&app, "Screenshot"));
}
