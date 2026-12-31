//! The rail and the sidebar: servers, folders and DMs opening, their
//! unread marks, categories folding, and the DMs' search or, with its
//! setting, Find or start a conversation.

use std::sync::Arc;

use yapfast_core::application::Navigation;

use super::{change, interact, preview, shows, start, unread};
use crate::app::{App, Message};

#[test]
fn a_channel_clicked_in_the_list_opens() {
    let (mut app, _folder) = preview();
    assert!(!shows(&app, "What are we playing next?"));
    interact(&mut app, |ui| {
        ui.click("games").expect("the games channel");
    });
    assert_eq!(app.client.state().selected.as_deref(), Some("games"));
    assert_eq!(app.header.name, "games");
    assert!(!app.header.direct);
    assert!(shows(&app, "What are we playing next?"));
}

#[test]
fn a_short_server_rail_recovers_from_a_stale_viewport() {
    let (mut app, _folder) = preview();
    // A newly laid out rail can still carry the old window's scroll offset.
    app.rail.scroll.offset = 2000.0;
    assert!(!shows(&app, "CC"));
    interact(&mut app, |ui| {
        ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
            std::time::Instant::now(),
        ))]);
    });
    assert_eq!(app.rail.scroll.offset, 0.0);
    assert!(shows(&app, "CC"), "the Co-op crew server tile");
}

#[test]
fn an_unread_dm_shows_on_the_rail_above_the_servers_and_opens() {
    use crate::rail::{Event, Kind};
    let (mut app, _folder) = preview();
    let servers = app.client.state().servers.len();
    assert_eq!(
        app.rail.items.len(),
        servers + 3,
        "the line, the servers, the add tile and the discover tile"
    );
    assert_eq!(
        app.rail.items[0].kind,
        Kind::Divider,
        "the line leads the servers"
    );
    unread(&mut app, "riley", 2);
    assert_eq!(app.rail.items[0].kind, Kind::Dm);
    assert_eq!(
        (
            app.rail.items[0].name.as_str(),
            app.rail.items[0].badge.as_str()
        ),
        ("Riley", "2")
    );
    assert_eq!(app.rail.items[1].kind, Kind::Divider);
    assert_eq!(app.rail.home.badge, "2", "the DM home counts its mentions");
    let _ = app.update(Message::Rail(Event::Dm("riley".into())));
    let state = app.client.state();
    assert_eq!(state.navigation, Navigation::DirectMessages);
    assert_eq!(state.selected.as_deref(), Some("riley"));
}

/// The pointer goes from someone's row over LIVE onto the card of their
/// stream, straight or slanting over the row above, and the card stays open,
/// names their game and watches the stream on a click. Going up to the next
/// row closes it.
#[test]
fn a_streams_card_stays_open_under_the_pointer_and_watches_it() {
    let (mut app, _folder) = preview();
    let person = |id: &str, streaming| yapfast_core::chat::VoicePerson {
        id: id.into(),
        name: id.into(),
        streaming,
        ..Default::default()
    };
    change(&mut app, |state| {
        let lounge = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "lounge")
            .expect("the preview's Lounge");
        Arc::make_mut(lounge).people = vec![person("ann", false), person("dana", true)];
        state.stream_preview = Some(yapfast_core::application::StreamPreview {
            room: "lounge".into(),
            user: "dana".into(),
            asked_ms: 0,
            answered: true,
            picture: None,
            game: Some("Factorio".into()),
        });
    });
    let id = "person:lounge:dana";
    let _ = app.update(Message::Side(crate::sidebar::Event::Point(id.into(), true)));
    assert!(shows(&app, "Playing Factorio"));
    let edge = crate::rail::WIDTH + crate::sidebar::width(&app.layout, &app.theme);
    // What moving through these, from the row's middle, and a click send.
    let moved = |path: &[(f32, f32)]| -> Vec<Message> {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let row = super::last(&mut ui, "LIVE").y;
        for (x, y) in path {
            let at = iced::Point::new(edge + x, row + y);
            ui.point_at(at);
            ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: at,
            })]);
        }
        let _ = ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    let closed = |messages: &[Message]| {
        messages.iter().any(|message| {
            matches!(message, Message::Side(crate::sidebar::Event::Point(at, on))
                if !on || at != id)
        })
    };
    let straight = [(-30.0, 0.0), (-4.0, 0.0), (-4.0, -30.0), (100.0, -40.0)];
    let slanting = [
        (-150.0, 0.0),
        (-90.0, -24.0),
        (-40.0, -40.0),
        (100.0, -60.0),
    ];
    for path in [straight, slanting] {
        let messages = moved(&path);
        assert!(!closed(&messages), "open all the way: {path:?}");
        assert!(messages.iter().any(|message| matches!(
            message,
            Message::Call(crate::call::Event::ShowPerson(room, person))
                if room == "lounge" && person == "dana"
        )));
    }
    assert!(
        closed(&moved(&[(-150.0, 0.0), (-150.0, -28.0)])),
        "up to the next row"
    );
}

#[test]
fn a_dm_being_read_stays_off_the_rail_and_out_of_the_home_count() {
    use crate::rail::{Event, Kind};
    let (mut app, _folder) = preview();
    let _ = app.update(Message::Rail(Event::Dm("riley".into())));
    let read = |app: &mut App, reading: bool| {
        change(app, |state| {
            state.reading = reading;
            let room = state
                .rooms
                .iter_mut()
                .map(Arc::make_mut)
                .find(|room| room.id == "riley")
                .expect("the room");
            // A message came, which the core counts until its read reaches
            // Discord.
            room.unread = 1;
            room.mentions = 1;
        });
    };
    read(&mut app, true);
    assert_eq!(app.rail.items[0].kind, Kind::Divider, "no DM on the rail");
    assert!(!app.rail.home.unread);
    assert_eq!(app.rail.home.badge, "");
    // Scrolled up or the window behind another, the message waits.
    read(&mut app, false);
    assert_eq!(app.rail.items[0].kind, Kind::Dm);
    assert!(app.rail.home.unread);
    assert_eq!(app.rail.home.badge, "1");
}

#[test]
fn a_voice_channels_chat_marks_its_server_only_by_mentions() {
    let (mut app, _folder) = preview();
    let friends = |app: &App| {
        let row = app
            .rail
            .items
            .iter()
            .find(|item| item.id == "friends")
            .unwrap();
        (row.unread, row.badge.clone())
    };
    let discord = |app: &mut App, discord: bool| {
        change(app, |state| {
            let server = state
                .servers
                .iter_mut()
                .find(|server| server.id == "friends");
            Arc::make_mut(server.unwrap()).discord = discord;
        });
    };
    discord(&mut app, true);
    unread(&mut app, "lounge", 0);
    assert_eq!(
        friends(&app),
        (false, String::new()),
        "Discord's client leaves a server read for its voice channels' chat"
    );
    unread(&mut app, "lounge", 1);
    assert_eq!(friends(&app), (true, "1".into()), "a mention there counts");
    unread(&mut app, "lounge", 0);
    discord(&mut app, false);
    assert_eq!(
        friends(&app),
        (true, String::new()),
        "a Matrix space's call room stays as it was"
    );
}

#[test]
fn home_on_the_rail_leaves_server_discovery() {
    use crate::rail::Event;
    use yapfast_core::application::DmScreen;
    let (mut app, _folder) = preview();
    let _ = app.update(Message::Rail(Event::Discover));
    assert_eq!(app.client.state().dm_screen, Some(DmScreen::Discover));
    assert!(!crate::rail::home(app.client.state()).selected);
    let _ = app.update(Message::Rail(Event::Home));
    assert_eq!(app.client.state().navigation, Navigation::DirectMessages);
    assert_eq!(app.client.state().dm_screen, Some(DmScreen::Friends));
    assert!(crate::rail::home(app.client.state()).selected);
}

#[test]
fn a_folder_on_the_rail_holds_its_servers_until_opened_and_stays_so() {
    use crate::rail::{Event, Kind};
    let (mut app, folder) = preview();
    let in_folder = yapfast_core::chat::ServerFolder {
        id: "discord-folder:7".into(),
        name: None,
        color: Some(0xff0000),
    };
    change(&mut app, |state| {
        for server in &mut state.servers {
            Arc::make_mut(server).folder = Some(in_folder.clone());
        }
    });
    let kinds = |app: &App| -> Vec<(String, bool)> {
        app.rail
            .items
            .iter()
            .map(|item| (item.id.clone(), matches!(item.kind, Kind::Nested { .. })))
            .collect()
    };
    let closed = kinds(&app);
    assert_eq!(
        closed.len(),
        4,
        "the line, the folder, the add tile and the discover tile"
    );
    assert_eq!(
        app.rail.items[1].name, "Friends, Co-op crew",
        "named by its servers"
    );
    assert!(
        app.rail.items[1].selected,
        "closed, it shows a server of its is open"
    );
    let _ = app.update(Message::Rail(Event::Folder("discord-folder:7".into())));
    assert_eq!(
        kinds(&app),
        [
            ("divider".into(), false),
            ("discord-folder:7".into(), false),
            ("friends".into(), true),
            ("coop".into(), true),
            ("+".into(), false),
            ("discover".into(), false),
        ]
    );
    // Opened, it stays open the next time.
    let again = start(&folder, true);
    assert!(again.layout.open_folders.contains("discord-folder:7"));
    let _ = app.update(Message::Rail(Event::Folder("discord-folder:7".into())));
    assert_eq!(kinds(&app).len(), 4);
}

#[test]
fn a_middle_click_on_a_server_marks_it_read() {
    // A Discord server whose #general mentions her.
    let (mut app, _folder) = super::server::discord_server(0, |_, _| {});
    let _ = app.update(Message::Rail(crate::rail::Event::MarkRead(
        "discord:10".into(),
    )));
    let marked: Vec<String> = std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            yapfast_core::chat::Command::MarkRead { room, .. } => Some(room),
            _ => None,
        })
        .collect();
    assert_eq!(marked, ["discord:10:11"], "its unread channel is read");
}

#[test]
fn a_server_on_the_rail_opens_its_channels() {
    let (mut app, _folder) = preview();
    let _ = app.update(Message::Rail(crate::rail::Event::Server("coop".into())));
    assert_eq!(app.sidebar.header.name, "Co-op crew");
    assert!(shows(&app, "looking-for-group"));
    assert!(!shows(&app, "games"));
}

#[test]
fn clicking_a_category_folds_it_and_it_stays_folded() {
    let (mut app, folder) = preview();
    assert!(shows(&app, "games"));
    interact(&mut app, |ui| {
        ui.click("TEXT CHANNELS").expect("the heading");
    });
    // The open channel stays; the others go.
    assert!(shows(&app, "general"));
    assert!(!shows(&app, "games"));
    let again = start(&folder, true);
    assert!(again.layout.collapsed["friends"].contains("TEXT CHANNELS"));
    // An unread one stays too.
    unread(&mut app, "games", 0);
    assert!(shows(&app, "games"));
    interact(&mut app, |ui| {
        ui.click("TEXT CHANNELS").expect("the heading");
    });
    assert!(shows(&app, "weekend plans"));
}

#[test]
fn unfollowed_voice_channels_list_after_the_categories_folded_to_the_busy_ones() {
    use crate::sidebar::{SideRow, VOICE_SHOWN};
    let (mut app, folder) = preview();
    // The rows from the voice section's on.
    let section = |app: &App| -> Vec<String> {
        let rows = &app.sidebar.rows;
        let from = rows
            .iter()
            .position(|row| {
                matches!(
                    row,
                    SideRow::VoiceStart { .. } | SideRow::VoiceToggle { .. }
                )
            })
            .unwrap_or(rows.len());
        rows[from..]
            .iter()
            .map(|row| match row {
                SideRow::VoiceStart { active, gap } => format!("line active={active} gap={gap}"),
                SideRow::VoiceCategory { name, .. } => format!("category {name}"),
                SideRow::Room(room) => room.name.clone(),
                SideRow::VoiceToggle { open } => format!("button open={open}"),
                other => format!("{other:?}"),
            })
            .collect()
    };
    let in_list = |app: &App| {
        app.sidebar.rows.iter().any(|row| {
            matches!(row, SideRow::Room(room) if room.id == "lounge" && !room.people.is_empty())
        })
    };
    assert!(section(&app).is_empty());
    // Lounge left off the list, in a category.
    let lounge = |app: &mut App, people: usize| {
        change(app, |state| {
            for room in &mut state.rooms {
                if room.id == "lounge" {
                    let room = Arc::make_mut(room);
                    room.unlisted = true;
                    room.category = "Hangout".into();
                    room.category_id = Some("hangout".into());
                    room.people = (0..people)
                        .map(|n| yapfast_core::chat::VoicePerson {
                            id: format!("person-{n}"),
                            name: format!("Person {n}"),
                            ..Default::default()
                        })
                        .collect();
                }
            }
        });
    };
    lounge(&mut app, 0);
    // Folded with nobody in it: the button alone.
    assert_eq!(section(&app), ["button open=false"]);
    assert!(
        !app.sidebar
            .rows
            .iter()
            .any(|row| matches!(row, SideRow::Room(room) if room.id == "lounge"))
    );
    assert!(shows(&app, "Show All"));
    // Someone in it: under "ACTIVE NOW", with no category name.
    lounge(&mut app, 1);
    assert_eq!(
        section(&app),
        ["line active=true gap=false", "Lounge", "button open=false"]
    );
    assert!(in_list(&app));
    assert!(shows(&app, "ACTIVE NOW"));
    // Show All lists them all under their category's name, and stays.
    lounge(&mut app, 0);
    interact(&mut app, |ui| {
        ui.click("Show All").expect("the button");
    });
    assert_eq!(
        section(&app),
        [
            "line active=false gap=false",
            "category Hangout",
            "Lounge",
            "button open=true"
        ]
    );
    assert!(start(&folder, true).layout.collapsed["friends"].contains(VOICE_SHOWN));
    // They don't move by dragging.
    let lounge_row = app
        .sidebar
        .rows
        .iter()
        .position(|row| matches!(row, SideRow::Room(room) if room.id == "lounge"))
        .unwrap();
    let places = crate::arrange::places(&app.sidebar.rows, true, false);
    assert_eq!(places.of_row[lounge_row], None);
    interact(&mut app, |ui| {
        ui.click("Hide Voice Channels").expect("the button");
    });
    assert_eq!(section(&app), ["button open=false"]);
}

#[test]
fn opening_an_unread_channel_clears_its_mark() {
    use crate::sidebar::SideRow;
    let (mut app, _folder) = preview();
    unread(&mut app, "games", 1);
    let marked = |app: &App| {
        app.sidebar.rows.iter().any(|row| {
            matches!(row, SideRow::Room(room) if room.id == "games" && room.unread && room.badge == "1")
        })
    };
    assert!(marked(&app));
    assert!(
        app.rail
            .items
            .iter()
            .any(|item| item.id == "friends" && item.badge == "1")
    );
    interact(&mut app, |ui| {
        ui.click("games").expect("the games channel");
    });
    assert_eq!(app.client.state().selected.as_deref(), Some("games"));
    // Read, the backend's room list says so, and the marks go.
    unread(&mut app, "games", 0);
    change(&mut app, |state| {
        for room in &mut state.rooms {
            Arc::make_mut(room).unread = 0;
        }
    });
    assert!(!marked(&app));
    assert!(
        app.rail
            .items
            .iter()
            .any(|item| item.id == "friends" && item.badge.is_empty() && !item.unread)
    );
}

#[test]
fn an_unread_channel_past_the_lists_bottom_shows_discords_pill_which_goes_to_it() {
    use crate::sidebar::{Event, SideRow};
    let (mut app, _folder) = preview();
    let last = app
        .sidebar
        .rows
        .iter()
        .rev()
        .find_map(|row| match row {
            SideRow::Room(room) if !room.voice && !room.muted => Some(room.id.clone()),
            _ => None,
        })
        .expect("a text channel");
    assert!(!shows(&app, "NEW UNREADS"));
    unread(&mut app, &last, 0);
    // In view, it needs no pill.
    app.sidebar.scroll.offset = 0.0;
    app.sidebar.scroll.height = 5000.0;
    assert!(!shows(&app, "NEW UNREADS"));
    // The list scrolled so only its first rows are in view.
    app.sidebar.scroll.height = 40.0;
    assert!(shows(&app, "NEW UNREADS"));
    let messages: Vec<Message> = {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        ui.click("NEW UNREADS").expect("the pill");
        ui.into_messages().collect()
    };
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::Side(Event::JumpUnread { below: true }))),
        "the pill's click goes to the channel below"
    );
    // A mention past it says so instead.
    unread(&mut app, &last, 2);
    assert!(!shows(&app, "NEW UNREADS"));
    assert!(shows(&app, "NEW MENTIONS") || shows(&app, "2 NEW MENTIONS"));
    // The DMs have none.
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    app.sidebar.scroll.height = 40.0;
    assert!(!shows(&app, "NEW MENTIONS") && !shows(&app, "2 NEW MENTIONS"));
}

#[test]
fn the_dm_search_keeps_the_dms_whose_names_hold_it() {
    let (mut app, _folder) = preview();
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    assert!(!app.layout.dm_search_switcher, "the filter by default");
    assert!(!shows(&app, "Find or start a conversation"));
    assert!(shows(&app, "Sam") && shows(&app, "Friday crew"));
    let _ = app.update(Message::Side(crate::sidebar::Event::Filter("fri".into())));
    assert!(shows(&app, "Friday crew"));
    assert!(!shows(&app, "Riley"));
    // It's the DM home's: a server shows all its channels, and home again
    // shows every DM.
    let _ = app.update(Message::Rail(crate::rail::Event::Server("coop".into())));
    assert!(shows(&app, "looking-for-group"), "the server's channels");
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    assert!(shows(&app, "Riley"), "every DM again");
}

#[test]
fn server_channels_and_dms_restore_their_own_scroll_positions() {
    let (app, _folder) = preview();
    check_sidebar_scroll(app);
}

/// Exercise both the docked sidebar and a plugin's panel over the chat.
pub(super) fn check_sidebar_scroll(mut app: App) {
    use super::scroll_runaway::Runtime;
    use crate::{rail, sidebar};

    change(&mut app, |state| {
        let channel = state
            .rooms
            .iter()
            .find(|room| room.id == "general")
            .unwrap()
            .clone();
        let dm = state
            .rooms
            .iter()
            .find(|room| room.id == "sam")
            .unwrap()
            .clone();
        let server = Arc::make_mut(&mut state.servers[0]);
        for index in 0..40 {
            let id = format!("channel-{index}");
            server.channels.push(id.clone());
            state.rooms.push(Arc::new(yapfast_core::chat::ChatRoom {
                name: id.clone(),
                id,
                ..(*channel).clone()
            }));
            let id = format!("dm-{index}");
            state.rooms.push(Arc::new(yapfast_core::chat::ChatRoom {
                name: id.clone(),
                id,
                ..(*dm).clone()
            }));
        }
    });

    // Keep iced's scrollable alive across navigation. At the bottom the
    // panel can scroll farther than its sliver, which has no account card.
    let mut rt = Runtime::new(app);
    rt.pointer = iced::Point::new(160.0, 220.0);
    rt.frame(vec![]);
    let [bottom, _] = crate::widgets::swipe(-10_000.0);
    rt.frame(vec![bottom]);
    let server_offset = rt.app.sidebar.scroll.offset;
    assert!(server_offset > 0.0);

    // A final scroll report from the server reaches the app after Home.
    let [up, _] = crate::widgets::swipe(40.0);
    let (_, messages) = rt.redraw(vec![up]);
    let late = messages
        .into_iter()
        .find(|message| matches!(message, Message::Side(sidebar::Event::Scrolled(..))))
        .expect("the server reported its last scroll");
    rt.apply(Message::Rail(rail::Event::Home));
    rt.apply(late);
    assert_eq!(rt.app.sidebar.scroll.offset, 0.0);
    rt.frame(vec![]);
    let [down, _] = crate::widgets::swipe(-80.0);
    rt.frame(vec![down]);
    let dm_offset = rt.app.sidebar.scroll.offset;
    assert!(
        dm_offset > 0.0 && dm_offset < server_offset,
        "DM offset {dm_offset}, server offset {server_offset}"
    );

    for (event, offset) in [
        (rail::Event::Server("coop".into()), 0.0),
        (rail::Event::Server("friends".into()), server_offset),
        (rail::Event::Home, dm_offset),
    ] {
        rt.apply(Message::Rail(event));
        rt.frame(vec![]);
        assert_eq!(rt.app.sidebar.scroll.offset, offset);
    }
}

#[test]
fn a_short_dm_list_recovers_after_a_scrolled_sidebar() {
    let (mut app, _folder) = preview();
    // A long server list's position must stay with that server.
    app.sidebar.scroll.offset = 2000.0;
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    assert!(
        shows(&app, "Friday crew"),
        "visible before the scroll report"
    );
    interact(&mut app, |ui| {
        ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
            std::time::Instant::now(),
        ))]);
    });
    assert_eq!(app.sidebar.scroll.offset, 0.0);
}

#[test]
fn a_short_channel_list_starts_at_the_top_after_a_scrolled_sidebar() {
    let (mut app, _folder) = preview();
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    app.sidebar.scroll.offset = 2000.0;
    let _ = app.update(Message::Rail(crate::rail::Event::Server("coop".into())));
    interact(&mut app, |ui| {
        ui.click("looking-for-group")
            .expect("a channel in the new list before its first scroll report");
    });
    assert_eq!(
        app.client.state().selected.as_deref(),
        Some("looking-for-group")
    );
}

#[test]
fn with_its_setting_the_dm_lists_find_or_start_a_conversation_opens_the_quick_switcher() {
    let (mut app, _folder) = preview();
    app.layout.dm_search_switcher = true;
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    assert!(shows(&app, "Find or start a conversation"));
    interact(&mut app, |ui| {
        ui.click("Find or start a conversation")
            .expect("the button");
    });
    assert!(app.client.state().switcher.is_some(), "the quick switcher");
    assert!(shows(&app, "Where would you like to go?"));
}

#[test]
fn the_sidebars_edge_drags_it_within_limits_and_the_width_is_kept() {
    use crate::sidebar::{Event, WIDTH, width};
    let (mut app, folder) = preview();
    let side = |app: &mut App, event| {
        let _ = app.update(Message::Side(event));
    };
    assert_eq!(width(&app.layout, &app.theme), WIDTH);
    // Each move says how far the pointer is from where it pressed.
    side(&mut app, Event::Resize(20.0));
    side(&mut app, Event::Resize(40.0));
    assert_eq!(width(&app.layout, &app.theme), WIDTH + 40.0);
    assert_eq!(crate::conversation::chat_left(&app), 72.0 + WIDTH + 40.0);
    // No narrower than 180 px.
    side(&mut app, Event::Resize(-1000.0));
    assert_eq!(width(&app.layout, &app.theme), 180.0);
    // No wider than 380 px, nor than leaves the conversation 420 px.
    side(&mut app, Event::Resize(1000.0));
    let beside = app.window.width - crate::conversation::chat_right(&app);
    let most = (app.window.width - 72.0 - 420.0 - beside).clamp(180.0, 380.0);
    assert_eq!(width(&app.layout, &app.theme), most);
    side(&mut app, Event::Resize(-60.0));
    side(&mut app, Event::Resized);
    let kept = WIDTH - 60.0;
    assert_eq!(width(&app.layout, &app.theme), kept);
    // The next start has it.
    crate::layout::flush(folder.path());
    let mut next = super::start(&folder, true);
    assert_eq!(width(&next.layout, &next.theme), kept);
    // A double click gives the sidebar its own width back.
    side(&mut next, Event::ResetWidth);
    assert_eq!(width(&next.layout, &next.theme), WIDTH);
    crate::layout::flush(folder.path());
    let restarted = super::start(&folder, true);
    assert_eq!(width(&restarted.layout, &restarted.theme), WIDTH);
}

#[test]
fn the_member_lists_edge_drags_it_within_limits_and_the_width_is_kept() {
    use crate::members::{Event, WIDTH, width};
    let (mut app, folder) = preview();
    let list = |app: &mut App, event| {
        let _ = app.update(Message::Members(event));
    };
    assert_eq!(width(&app.layout, &app.theme), WIDTH);
    // Its edge is its left: a drag to the left widens it.
    list(&mut app, Event::Resize(-35.0));
    assert_eq!(width(&app.layout, &app.theme), WIDTH + 35.0);
    list(&mut app, Event::Resize(1000.0));
    assert_eq!(width(&app.layout, &app.theme), 200.0);
    list(&mut app, Event::Resize(-1000.0));
    let most =
        (app.window.width - crate::conversation::chat_left(&app) - 420.0).clamp(200.0, 480.0);
    assert_eq!(width(&app.layout, &app.theme), most);
    list(&mut app, Event::Resize(-35.0));
    list(&mut app, Event::Resized);
    crate::layout::flush(folder.path());
    let mut next = super::start(&folder, true);
    assert_eq!(width(&next.layout, &next.theme), WIDTH + 35.0);
    list(&mut next, Event::ResetWidth);
    assert_eq!(width(&next.layout, &next.theme), WIDTH);
}

#[test]
fn a_server_out_of_reach_in_an_outage_says_so_in_its_tooltip() {
    // Whether pointing at Co-op crew's tile draws a tooltip reaching past
    // where its bare name's would end.
    let long_tip = |app: &mut App| {
        let mut drawn = false;
        interact(app, |ui| {
            let tile = ui.find("CC").expect("Co-op crew's tile");
            let at = tile.visible_bounds().expect("in view").center();
            let past_the_name = iced::Rectangle {
                x: crate::rail::WIDTH + 140.0,
                y: at.y - 4.0,
                width: 120.0,
                height: 8.0,
            };
            drawn = super::hover_draws(ui, at, past_the_name);
        });
        drawn
    };
    let (mut app, _folder) = preview();
    assert!(!long_tip(&mut app), "its name alone");
    change(&mut app, |state| {
        let coop = state
            .servers
            .iter_mut()
            .find(|server| server.id == "coop")
            .expect("Co-op crew");
        Arc::make_mut(coop).unavailable = true;
    });
    assert!(
        long_tip(&mut app),
        "Co-op crew (unavailable in a Discord outage)"
    );
}

#[test]
fn this_account_in_a_call_on_another_client_says_so_under_its_channel() {
    // Whether pointing at Dana under the Lounge draws a tooltip above her.
    let tip_above = |app: &mut App| {
        let mut drawn = false;
        interact(app, |ui| {
            let name = ui.find("Dana").expect("Dana under the Lounge");
            let row = name.visible_bounds().expect("in view");
            let above = iced::Rectangle {
                x: crate::rail::WIDTH,
                y: row.y - 24.0,
                width: 200.0,
                height: 16.0,
            };
            drawn = super::hover_draws(ui, row.center(), above);
        });
        drawn
    };
    let dana = |elsewhere: bool| yapfast_core::chat::VoicePerson {
        id: "dana".into(),
        name: "Dana".into(),
        elsewhere,
        ..Default::default()
    };
    let (mut app, _folder) = preview();
    let put = |app: &mut App, person| {
        change(app, |state| {
            let lounge = state
                .rooms
                .iter_mut()
                .find(|room| room.id == "lounge")
                .expect("the preview's Lounge");
            Arc::make_mut(lounge).people = vec![person];
        });
    };
    put(&mut app, dana(false));
    assert!(!tip_above(&mut app), "someone else in the call");
    put(&mut app, dana(true));
    assert!(tip_above(&mut app), "Connected on another client");
}

/// The account card drawn alone, 376 px wide: under the stock rail and
/// sidebar.
fn account_card(app: &App) -> iced_test::Simulator<'_, Message> {
    account_card_at(app, 376.0)
}

fn account_card_at(app: &App, width: f32) -> iced_test::Simulator<'_, Message> {
    iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(width, crate::account::HEIGHT + crate::account::INSET),
        crate::account::view(app.ctx()),
    )
}

/// What a click on the account card's microphone sends: the card is 360
/// px from 8 px in, its controls 14 px from its end, the cog, both
/// devices' toggles with their carets 5 px apart.
fn account_mic_click(app: &App) -> Vec<Message> {
    let mut ui = account_card(app);
    ui.point_at(iced::Point::new(224.0, crate::account::HEIGHT / 2.0));
    ui.simulate(iced_test::simulator::click());
    ui.into_messages().collect()
}

fn phase(app: &mut App, phase: yapfast_core::voice::Phase) {
    change(app, |state| {
        state.voice.phase = phase;
        state.voice.room = Some("!lounge:test".into());
    });
}

#[test]
fn the_account_cards_mic_and_headphones_wait_while_a_call_joins() {
    use crate::account::Event;
    use yapfast_core::voice::Phase;
    let (mut app, _folder) = preview();
    let mute = |messages: &[Message]| {
        messages
            .iter()
            .any(|message| matches!(message, Message::Account(Event::Mute)))
    };
    assert!(
        mute(&account_mic_click(&app)),
        "out of a call it says how calls join"
    );
    phase(&mut app, Phase::Joining);
    assert!(
        !mute(&account_mic_click(&app)),
        "greyed while the call joins"
    );
    let muted = app.client.state().voice.muted;
    let _ = app.update(Message::Account(Event::Mute));
    assert_eq!(
        app.client.state().voice.muted,
        muted,
        "nor toggled by its message"
    );
    phase(&mut app, Phase::Connected);
    assert!(
        mute(&account_mic_click(&app)),
        "pressable once the voice is through"
    );
    phase(&mut app, Phase::Leaving);
    assert!(!mute(&account_mic_click(&app)), "greyed while it leaves");
}

#[test]
fn the_account_cards_avatar_rings_while_its_microphone_carries_voice() {
    use yapfast_core::voice::{Participant, Phase};
    let (mut app, _folder) = preview();
    phase(&mut app, Phase::Connected);
    let quiet = super::drawn(&mut account_card(&app));
    change(&mut app, |state| {
        state.voice.participants = vec![Participant {
            id: "me".into(),
            user: "me".into(),
            person: "me".into(),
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
    });
    let speaking = super::drawn(&mut account_card(&app));
    // The ring is drawn 3 px round the avatar, from 13 px in.
    let (width, _, _) = quiet;
    let scale = 2;
    let ring = |pixels: &[u8]| {
        let y = (crate::account::HEIGHT as usize / 2) * scale;
        let x = 13 * scale + 1;
        let at = (y * width as usize + x) * 4;
        pixels[at..at + 4].to_vec()
    };
    assert_ne!(ring(&quiet.2), ring(&speaking.2), "the green ring");
    let live = app.look().theme.live;
    let green = ring(&speaking.2);
    assert!(
        (green[1] as f32 / 255.0 - live.g).abs() < 0.1,
        "in the live colour: {green:?}"
    );
}

#[test]
fn the_account_card_labels_the_selected_presence_while_connected() {
    use yapfast_core::chat::{AccountPresence, CustomStatus};

    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.preview = false;
        state.online = true;
        state.discord_online = true;
        state.account_status = Some("Online".into());
    });
    for (presence, label) in [
        (AccountPresence::Idle, "Idle"),
        (AccountPresence::DoNotDisturb, "Do Not Disturb"),
        (AccountPresence::Invisible, "Invisible"),
        (AccountPresence::Online, "Online"),
    ] {
        change(&mut app, |state| state.discord_presence = Some(presence));
        assert_eq!(app.ctx().account.status.words, label);
    }
    change(&mut app, |state| {
        state.discord_presence = Some(AccountPresence::Idle);
        state.custom_status = Some(CustomStatus {
            text: "At lunch".into(),
            ..Default::default()
        });
    });
    assert_eq!(app.ctx().account.status.words, "At lunch");
    change(&mut app, |state| {
        state.online = false;
        state.discord_online = false;
        state.account_status = Some("Connecting to Discord...".into());
    });
    assert_eq!(app.ctx().account.status.words, "Connecting to Discord...");
}

#[test]
fn the_account_card_translates_the_selected_presence() {
    use yapfast_core::{
        application::AppState,
        chat::AccountPresence,
        i18n::{Language, pin_language},
    };

    let mut state = AppState::default();
    state.online = true;
    state.discord_online = true;
    state.discord_presence = Some(AccountPresence::DoNotDisturb);
    pin_language(Some(Language::from_code("de").expect("German locale")));
    let account = crate::account::account(&state);
    pin_language(None);
    assert_eq!(account.status.words, "Bitte nicht stören");
}

#[test]
fn the_account_cards_presence_dot_sits_over_the_speaking_ring() {
    use yapfast_core::voice::{Participant, Phase};
    let (mut app, _folder) = preview();
    phase(&mut app, Phase::Connected);
    change(&mut app, |state| {
        state.preview = false;
        state.discord_online = true;
        state.discord_presence = Some(yapfast_core::chat::AccountPresence::DoNotDisturb);
        state.voice.participants = vec![Participant {
            id: "me".into(),
            user: "me".into(),
            person: "me".into(),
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
    });
    assert!(app.ctx().account.speaking, "the ring is on");
    let (width, _, pixels) = super::drawn(&mut account_card(&app));
    let scale = 2.0;
    let live = app.look().theme.live;
    let green = |x: f32, y: f32| {
        let at = (((y * scale) as usize) * width as usize + (x * scale) as usize) * 4;
        let drawn = &pixels[at..at + 3];
        let near = |drawn: u8, want: f32| (drawn as f32 / 255.0 - want).abs() < 0.1;
        near(drawn[0], live.r) && near(drawn[1], live.g) && near(drawn[2], live.b)
    };
    // The avatar is 16 px in, centred down the card; its dot's 16 px sit
    // 26 px into it, where the ring crosses its lower right.
    let top = (crate::account::HEIGHT - 40.0) / 2.0;
    assert!(
        green(13.5, top + 20.0),
        "the ring still shows left of the avatar"
    );
    for step in 29..=39 {
        let t = step as f32;
        assert!(
            !green(16.0 + t, top + t),
            "the ring shows through the dot {t} px into the avatar"
        );
    }
}

#[test]
fn the_account_cards_avatar_opens_the_status_popover_only_with_discord_linked() {
    let (mut app, _folder) = preview();
    let click_avatar = |app: &App| -> Vec<Message> {
        let mut ui = account_card(app);
        ui.point_at(iced::Point::new(36.0, crate::account::HEIGHT / 2.0));
        ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    let opens = |messages: &[Message]| {
        messages
            .iter()
            .any(|message| matches!(message, Message::Status(crate::status::Event::Toggle)))
    };
    change(&mut app, |state| state.discord_linked = false);
    assert!(
        !opens(&click_avatar(&app)),
        "nothing until Discord is linked"
    );
    change(&mut app, |state| state.discord_linked = true);
    assert!(opens(&click_avatar(&app)));
}

#[test]
fn right_clicking_the_dock_avatar_opens_the_accounts_image() {
    use iced::mouse;
    let (mut app, _folder) = preview();
    let url = "https://cdn.discordapp.com/avatars/42/own.png?size=128";
    change(&mut app, |state| {
        state.account_avatar = Some(url.into());
        state.discord_linked = true;
    });
    let messages: Vec<_> = {
        let mut ui = account_card(&app);
        ui.point_at(iced::Point::new(36.0, crate::account::HEIGHT / 2.0));
        ui.simulate([iced::Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Right,
        ))]);
        ui.into_messages().collect()
    };
    for message in messages {
        let _ = app.update(message);
    }
    assert!(app.viewer.is_open(app.client.state()));
    assert!(app.viewer.avatar_urls().any(|source| source == url));
    assert!(app.status.popover.is_none());
}

#[test]
fn the_account_cards_cog_opens_settings_where_they_were_last() {
    use crate::settings::{Event, Section};
    let (mut app, _folder) = preview();
    let click_cog = |app: &mut App| {
        let messages: Vec<Message> = {
            let mut ui = account_card(app);
            ui.point_at(iced::Point::new(338.0, crate::account::HEIGHT / 2.0));
            ui.simulate(iced_test::simulator::click());
            ui.into_messages().collect()
        };
        for message in messages {
            let _ = app.update(message);
        }
    };
    let shown = |app: &App| {
        app.win
            .settings
            .get()
            .map(crate::settings::Settings::section)
    };
    click_cog(&mut app);
    assert_eq!(shown(&app), Some(Section::Account), "My Account at first");
    let _ = app.update(crate::app::settings(Event::Open(Section::Appearance)));
    let _ = app.update(crate::app::settings(Event::Close));
    assert_eq!(shown(&app), None);
    click_cog(&mut app);
    assert_eq!(shown(&app), Some(Section::Appearance), "where they were");
}

#[test]
fn the_account_card_without_a_discord_presence_shows_the_previews_dot() {
    let (app, _folder) = preview();
    let (width, _, pixels) = super::drawn(&mut account_card(&app));
    // The dot's middle: 7 px into its 14 px, which sits 27 px into the
    // avatar 16 px in, the avatar centred down the card.
    let scale = 2.0;
    let (x, y) = (
        16.0 + 27.0 + 7.0,
        (crate::account::HEIGHT - 40.0) / 2.0 + 27.0 + 7.0,
    );
    let at = (((y * scale) as usize) * width as usize + (x * scale) as usize) * 4;
    let accent = app.look().theme.accent;
    let drawn = &pixels[at..at + 3];
    let near = |drawn: u8, want: f32| (drawn as f32 / 255.0 - want).abs() < 0.08;
    assert!(
        near(drawn[0], accent.r) && near(drawn[1], accent.g) && near(drawn[2], accent.b),
        "the accent's dot: {drawn:?}"
    );
}

#[test]
fn a_dms_nameplate_fills_its_row_to_the_edges() {
    use yapfast_core::chat::Nameplate;
    let (mut app, _folder) = preview();
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    // Sam wears a red nameplate, and their DM is the open one.
    change(&mut app, |state| {
        let room = state
            .rooms
            .iter_mut()
            .find(|room| room.direct && room.name == "Sam")
            .expect("Sam's DM");
        Arc::make_mut(room).nameplate = Some(Arc::new(Nameplate {
            picture: "https://example.invalid/plate.png".into(),
            colors: Some([0xff0000, 0xff0000]),
        }));
    });
    interact(&mut app, |ui| {
        ui.click("Sam").expect("Sam's DM");
    });
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let (width, height, rgba) = super::drawn(&mut ui);
    // The rows end 8 px short of the sidebar's right edge.
    let right = 72.0 + crate::sidebar::width(&app.layout, &app.theme) - 8.0;
    // How much of a column of the window the plate's red covers, in px.
    let red = |x: f32| {
        let x = (x * 2.0) as usize;
        let tinted = (0..height as usize)
            .filter(|y| {
                let at = (y * width as usize + x) * 4;
                rgba[at] > rgba[at + 1].saturating_add(40)
            })
            .count();
        tinted as f32 / 2.0
    };
    // It's as tall as the row, 42 px, where the row is straight, runs
    // into its round corners, and ends with it.
    assert_eq!(red(right - 20.0), 42.0);
    assert!(red(right - 3.0) >= 39.0, "to the edge");
    assert_eq!(red(right + 2.0), 0.0, "and no further");
}

#[test]
fn a_dm_someone_types_in_shows_typing_dots_in_place_of_its_status_dot() {
    use yapfast_core::chat::Presence;
    let (mut app, _folder) = preview();
    // Still dots, so one pixel says which is drawn.
    app.layout.prefs.animate = crate::layout::Animate::Never;
    let _ = app.update(Message::Rail(crate::rail::Event::Home));
    // Sam is online; someone types in their DM or doesn't.
    let typing = |app: &mut App, typing: bool| {
        change(app, |state| {
            let room = state
                .rooms
                .iter_mut()
                .find(|room| room.direct && room.name == "Sam")
                .expect("Sam's DM");
            Arc::make_mut(room).presence = Some(Presence::Online);
            let id = room.id.clone();
            if typing {
                state.typing_dms.insert(id);
            } else {
                state.typing_dms.remove(&id);
            }
        });
    };
    // Pixels at `x` across the avatar's middle row of the dot, 28 px down
    // its 32 px face, which sits 12 px before the name and centred on it.
    // The dot's middle is at 28; the badge, 31 px wide with its 3 px ring,
    // is centred there, from 12.5 to 43.5.
    let pixels_at = |app: &mut App, xs: &[f32]| {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let name = ui
            .find("Sam")
            .expect("Sam's row")
            .visible_bounds()
            .expect("in view");
        let (left, y) = (name.x - 12.0 - 32.0, name.center_y() - 16.0 + 28.0);
        let (width, _, pixels) = super::drawn(&mut ui);
        xs.iter()
            .map(|x| {
                let at = (((y * 2.0) as usize) * width as usize + ((left + x) * 2.0) as usize) * 4;
                [pixels[at], pixels[at + 1], pixels[at + 2]]
            })
            .collect::<Vec<_>>()
    };
    let live = app.look().theme.live;
    let near = |drawn: u8, want: f32| (drawn as f32 / 255.0 - want).abs() < 0.08;
    let green =
        |pixel: [u8; 3]| near(pixel[0], live.r) && near(pixel[1], live.g) && near(pixel[2], live.b);
    // In the pill's fill each side of the dots (its ring ends at 15.5 and
    // 40.5, the dots run 19.25 to 36.75), the middle dot, and past it.
    let xs = [17.0, 28.0, 39.0, 45.0];
    typing(&mut app, false);
    let at_rest = pixels_at(&mut app, &xs);
    assert!(green(at_rest[1]), "the online dot: {:?}", at_rest[1]);
    typing(&mut app, true);
    let typing_now = pixels_at(&mut app, &xs);
    assert!(
        typing_now[1].iter().all(|&channel| channel > 230),
        "the badge's white middle dot: {:?}",
        typing_now[1]
    );
    // The pill's green each side of the dots, as wide as Discord's, and
    // the row's own ground past its end, as at rest.
    assert!(green(typing_now[0]), "the pill's left: {:?}", typing_now[0]);
    assert!(
        green(typing_now[2]),
        "the pill's right: {:?}",
        typing_now[2]
    );
    assert_eq!(typing_now[3], at_rest[3], "the row past the pill");
    typing(&mut app, false);
    assert_eq!(
        pixels_at(&mut app, &xs),
        at_rest,
        "the dot again once they stop"
    );
}

#[test]
fn the_account_cards_carets_sit_at_the_middle_of_their_toggles() {
    use crate::call::{Event, Popup};
    let (app, _folder) = preview();
    // The microphone's caret is the 20 px after its 32 px toggle, and a
    // press 8 px above or below the card's middle is on it.
    for off in [-8.0, 8.0] {
        let mut ui = account_card(&app);
        ui.point_at(iced::Point::new(250.0, crate::account::HEIGHT / 2.0 + off));
        ui.simulate(iced_test::simulator::click());
        assert!(
            ui.into_messages()
                .any(|message| matches!(message, Message::Call(Event::Open(Popup::Input)))),
            "{off} px from the middle"
        );
    }
}

/// Under the narrowest sidebar the buttons keep their carets, as
/// Discord's, and the name is cut to what they leave rather than drawn
/// over them; a right click on the mic opens its menu too.
#[test]
fn a_narrow_account_card_cuts_the_name_and_keeps_the_carets() {
    use crate::call::{Event, Popup};
    let (mut app, _folder) = preview();
    app.account.name = "a name far too long for the card".into();
    // The stock rail (72 px) and the narrowest sidebar (180 px): the card
    // is 236 px from 8 px in, its controls end 14 px from its end, the
    // cog, then both devices' 32 px toggles and 20 px carets 5 px apart,
    // so the mic is the 32 px from 84 px and its caret the 20 px after.
    let at = |x: f32, right: bool| -> Vec<Message> {
        let mut ui = account_card_at(&app, 252.0);
        ui.point_at(iced::Point::new(x, crate::account::HEIGHT / 2.0));
        if right {
            ui.simulate([
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                    iced::mouse::Button::Right,
                )),
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                    iced::mouse::Button::Right,
                )),
            ]);
        } else {
            ui.simulate(iced_test::simulator::click());
        }
        ui.into_messages().collect()
    };
    let mut ui = account_card_at(&app, 252.0);
    assert!(
        ui.find("a name far too long for the card").is_err(),
        "the name is cut"
    );
    let input = |messages: Vec<Message>| {
        messages
            .iter()
            .any(|message| matches!(message, Message::Call(Event::Open(Popup::Input))))
    };
    assert!(
        input(at(100.0, true)),
        "the mic's right click opens its menu"
    );
    assert!(input(at(126.0, false)), "the mic's caret stays");
    assert!(
        at(183.0, false)
            .iter()
            .any(|message| matches!(message, Message::Call(Event::Open(Popup::Output)))),
        "the headphones' caret stays"
    );
    assert!(
        at(214.0, false)
            .iter()
            .any(|message| matches!(message, Message::Settings(_))),
        "the cog stays on the card"
    );
}

/// The preview's Friends server as a Discord one, with a voice channel
/// beside Lounge for each kind Discord's server list leaves out: muted,
/// the inactive channel, a Stage, one hidden from this account, and one
/// holding only someone blocked.
fn voice_server(app: &mut App) {
    use yapfast_core::chat::{Blocked, MarkKind, VoicePerson};
    let person = |id: &str, name: &str| VoicePerson {
        id: id.into(),
        name: name.into(),
        ..Default::default()
    };
    change(app, |state| {
        let lounge = state
            .rooms
            .iter()
            .find(|room| room.id == "lounge")
            .expect("Lounge")
            .clone();
        let left_out = |id: &str, set: &dyn Fn(&mut yapfast_core::chat::ChatRoom)| {
            let mut room = (*lounge).clone();
            room.id = id.into();
            room.name = id.into();
            room.people = vec![person(&format!("{id}-1"), "Someone")];
            set(&mut room);
            Arc::new(room)
        };
        let extra = [
            left_out("quiet", &|room| room.muted = true),
            left_out("afk", &|_| {}),
            left_out("talks", &|room| room.mark.kind = MarkKind::Stage),
            left_out("staff", &|room| room.locked = true),
            left_out("den", &|room| room.people = vec![person("9", "Blocked")]),
        ];
        let server = Arc::make_mut(&mut state.servers[0]);
        server.discord = true;
        server.afk_channel = Some("afk".into());
        server
            .channels
            .extend(extra.iter().map(|room| room.id.clone()));
        state.rooms.extend(extra);
        let lounge = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "lounge")
            .expect("Lounge");
        Arc::make_mut(lounge).people = vec![person("2", "Ann"), person("3", "Ben")];
        state.discord_blocked = vec![Blocked {
            id: "9".into(),
            name: "Blocked".into(),
            username: None,
            avatar: None,
        }];
    });
}

/// A capped voice channel's row shows Discord's pill: who is in it against
/// its limit, zero-padded, kept up as people leave; not on the open channel,
/// nor where this account may not connect, and a mention badge takes its
/// place.
#[test]
fn a_capped_voice_channel_shows_its_limit_pill() {
    let (mut app, _folder) = preview();
    voice_server(&mut app);
    let set_lounge = |app: &mut App, set: fn(&mut yapfast_core::chat::ChatRoom)| {
        change(app, |state| {
            let lounge = state
                .rooms
                .iter_mut()
                .find(|room| room.id == "lounge")
                .expect("Lounge");
            set(Arc::make_mut(lounge));
        });
    };
    assert!(!shows(&app, "07"));
    set_lounge(&mut app, |lounge| {
        lounge.voice_limit = std::num::NonZeroU8::new(7);
    });
    assert!(shows(&app, "02") && shows(&app, "07"));
    set_lounge(&mut app, |lounge| lounge.people.clear());
    assert!(shows(&app, "00") && !shows(&app, "02"));
    set_lounge(&mut app, |lounge| lounge.join_locked = true);
    assert!(
        !shows(&app, "07"),
        "no pill where this account may not connect"
    );
    set_lounge(&mut app, |lounge| {
        lounge.join_locked = false;
        lounge.mentions = 3;
    });
    assert!(!shows(&app, "07"), "a mention badge takes the pill's place");
    set_lounge(&mut app, |lounge| lounge.mentions = 0);
    assert!(shows(&app, "07"));
    change(&mut app, |state| state.selected = Some("lounge".into()));
    assert!(!shows(&app, "07"), "no pill on the open channel");
}

/// A voice channel hidden from this account, listed with Show channels you
/// can't access, shows who is in it under its lock, as other voice channels
/// do, and a click on it joins nothing.
#[test]
fn a_hidden_voice_channel_lists_who_is_in_it_and_joins_nothing() {
    let (mut app, _folder) = preview();
    voice_server(&mut app);
    change(&mut app, |state| {
        let staff = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "staff")
            .expect("staff");
        let staff = Arc::make_mut(staff);
        staff.name = "No Access".into();
        staff.people[0].name = "Hana".into();
        staff.people[0].deafened = true;
    });
    assert!(shows(&app, "No Access"));
    assert!(shows(&app, "Hana"), "who is in it shows under it");
    interact(&mut app, |ui| {
        ui.click("No Access").expect("the hidden channel");
    });
    let _ = app.sync();
    let state = app.client.state();
    assert_eq!(state.voice.room, None, "it can't be joined");
    assert!(!state.voice.active());
}

#[test]
fn a_server_with_people_in_voice_shows_a_speaker_as_discords_list_does() {
    use crate::rail::Media;
    let (mut app, _folder) = preview();
    let friends = |app: &App| {
        let item = app
            .rail
            .items
            .iter()
            .find(|item| item.id == "friends")
            .expect("Friends")
            .clone();
        let busy: Vec<String> = item.busy.0.iter().map(|room| room.id.clone()).collect();
        (item.media, item.call, busy)
    };
    assert_eq!(friends(&app), (None, false, vec![]));
    voice_server(&mut app);
    assert_eq!(
        friends(&app),
        (Some(Media::Voice), false, vec!["lounge".to_owned()]),
        "Lounge only: muted, inactive, Stage, hidden and blocked-only channels don't count"
    );
    let set_lounge = |app: &mut App, set: fn(&mut yapfast_core::chat::VoicePerson)| {
        change(app, |state| {
            let lounge = state
                .rooms
                .iter_mut()
                .find(|room| room.id == "lounge")
                .expect("Lounge");
            set(&mut Arc::make_mut(lounge).people[0]);
        });
    };
    set_lounge(&mut app, |ann| ann.video = true);
    assert_eq!(friends(&app).0, Some(Media::Video), "a camera over a voice");
    set_lounge(&mut app, |ann| ann.streaming = true);
    assert_eq!(
        friends(&app).0,
        Some(Media::Screen),
        "a screen over a camera"
    );
    // A muted server shows no speaker, but its tooltip still lists them.
    change(&mut app, |state| {
        Arc::make_mut(&mut state.servers[0]).muted = true;
    });
    assert_eq!(friends(&app), (None, false, vec!["lounge".to_owned()]));
    // In a call there, it shows green whatever its mute, with this
    // account's own call's marks: no screen of its own, a camera in it.
    change(&mut app, |state| {
        state.voice.phase = yapfast_core::voice::Phase::Connected;
        state.voice.room = Some("lounge".into());
    });
    assert_eq!(friends(&app).0, Some(Media::Video));
    assert!(friends(&app).1, "green");
}

#[test]
fn a_closed_folder_shows_a_speaker_only_for_this_accounts_call() {
    use crate::rail::{Event, Media};
    let (mut app, _folder) = preview();
    voice_server(&mut app);
    change(&mut app, |state| {
        for server in &mut state.servers {
            Arc::make_mut(server).folder = Some(yapfast_core::chat::ServerFolder {
                id: "discord-folder:7".into(),
                name: None,
                color: None,
            });
        }
    });
    let folder = |app: &App| {
        let item = &app.rail.items[1];
        assert_eq!(item.id, "discord-folder:7");
        (item.media, item.call)
    };
    assert_eq!(folder(&app), (None, false), "others in voice don't mark it");
    change(&mut app, |state| {
        state.voice.phase = yapfast_core::voice::Phase::Connected;
        state.voice.room = Some("party-voice".into());
    });
    assert_eq!(folder(&app), (Some(Media::Voice), true));
    // Open, the folder leaves it to its servers: Friends grey, Co-op green.
    let _ = app.update(Message::Rail(Event::Folder("discord-folder:7".into())));
    let marks: Vec<_> = app
        .rail
        .items
        .iter()
        .filter(|item| item.id == "friends" || item.id == "coop")
        .map(|item| (item.id.as_str(), item.media, item.call))
        .collect();
    assert_eq!(
        marks,
        [
            ("friends", Some(Media::Voice), false),
            ("coop", Some(Media::Voice), true)
        ]
    );
}

#[test]
fn a_busy_servers_tooltip_lists_its_voice_channels_under_the_pointer() {
    use crate::rail::Event;
    use iced::{Point, Rectangle, Size};
    let (mut app, _folder) = preview();
    // Below where a plain tooltip reaches: it is 32 px tall, centred on
    // the tile, and its shadow 12 px past that. The card reaches lower,
    // to the channel's faces.
    let below_name = |tile: Point| {
        Rectangle::new(
            Point::new(tile.x + 44.0, tile.y + 36.0),
            Size::new(160.0, 8.0),
        )
    };
    let tile = |ui: &mut iced_test::Simulator<'_, Message>| {
        // Friends is the tile above Co-op crew's.
        let coop = ui
            .find("CC")
            .expect("Co-op crew's tile")
            .visible_bounds()
            .expect("in view")
            .center();
        Point::new(coop.x, coop.y - crate::rail::TILE - crate::rail::GAP)
    };
    let _ = app.update(Message::Rail(Event::Point("friends".into(), true)));
    interact(&mut app, |ui| {
        let at = tile(ui);
        assert!(
            !super::hover_draws(ui, at, below_name(at)),
            "nobody in voice: just its name"
        );
    });
    voice_server(&mut app);
    interact(&mut app, |ui| {
        let at = tile(ui);
        assert!(
            super::hover_draws(ui, at, below_name(at)),
            "Lounge, with Ann's and Ben's faces"
        );
    });
}

#[test]
fn group_dm_icons_wire_custom_placeholder_and_pair_across_sidebar_header_and_rail() {
    use crate::pictures::GroupIcon;
    use yapfast_core::{
        application::Navigation,
        chat::{ChatRoom, GroupAvatar, Presence},
    };
    let (mut app, _folder) = preview();
    let template = (*app.client.state().rooms[0]).clone();
    let pair = [
        GroupAvatar {
            id: "2".into(),
            name: "Ann".into(),
            avatar: "https://cdn.example/a2.png".into(),
        },
        GroupAvatar {
            id: "5".into(),
            name: "Cy".into(),
            avatar: "https://cdn.example/a5.png".into(),
        },
    ];
    change(&mut app, |state| {
        state.navigation = Navigation::DirectMessages;
        state.selected = Some("discord:@me:two".into());
        state.rooms = vec![
            Arc::new(ChatRoom {
                id: "discord:@me:custom".into(),
                name: "Custom".into(),
                network: yapfast_core::network::Network::Discord,
                direct: true,
                person: None,
                members: 4,
                unread: 1,
                mentions: 1,
                avatar: Some("https://cdn.example/custom.png".into()),
                group_avatars: None,
                presence: Some(Presence::Online),
                ..template.clone()
            }),
            Arc::new(ChatRoom {
                id: "discord:@me:two".into(),
                name: "Two".into(),
                network: yapfast_core::network::Network::Discord,
                direct: true,
                person: None,
                members: 2,
                unread: 1,
                mentions: 1,
                avatar: None,
                group_avatars: None,
                presence: Some(Presence::Online),
                ..template.clone()
            }),
            Arc::new(ChatRoom {
                id: "discord:@me:five".into(),
                name: "Five".into(),
                network: yapfast_core::network::Network::Discord,
                direct: true,
                person: None,
                members: 5,
                unread: 1,
                mentions: 1,
                avatar: None,
                group_avatars: Some(pair.clone()),
                presence: Some(Presence::Online),
                ..template
            }),
        ];
    });

    let side_room = |app: &App, id: &str| {
        app.sidebar
            .rows
            .iter()
            .find_map(|row| match row {
                crate::sidebar::SideRow::Room(room) if room.id == id => Some(room.clone()),
                _ => None,
            })
            .expect("sidebar room")
    };
    assert_eq!(side_room(&app, "discord:@me:custom").group_icon, None);
    assert_eq!(
        side_room(&app, "discord:@me:custom").avatar.as_deref(),
        Some("https://cdn.example/custom.png")
    );
    assert_eq!(
        side_room(&app, "discord:@me:two").group_icon,
        Some(GroupIcon::Placeholder(0x29c566))
    );
    assert_eq!(
        side_room(&app, "discord:@me:two").presence,
        Some(Presence::Online)
    );
    assert_eq!(
        side_room(&app, "discord:@me:five").group_icon,
        Some(GroupIcon::Pair(pair.clone()))
    );
    assert_eq!(
        side_room(&app, "discord:@me:five").presence,
        Some(Presence::Online)
    );

    // Header reflects the currently selected group DM's icon variant, with
    // no dot, as Discord's header bar draws a group's icon.
    assert_eq!(
        app.header.group_icon,
        Some(GroupIcon::Placeholder(0x29c566))
    );
    assert_eq!(app.header.presence, None);

    change(&mut app, |state| {
        state.selected = Some("discord:@me:five".into());
    });
    assert_eq!(app.header.group_icon, Some(GroupIcon::Pair(pair.clone())));
    assert_eq!(app.header.presence, None);

    change(&mut app, |state| {
        state.selected = Some("discord:@me:custom".into());
    });
    assert_eq!(app.header.group_icon, None);
    assert_eq!(
        app.header.avatar.as_deref(),
        Some("https://cdn.example/custom.png")
    );

    // Unread DM tiles on the rail carry the same group icon variant.
    let rail_item = |id: &str| {
        app.rail
            .items
            .iter()
            .find(|item| item.id == id)
            .expect("rail item")
    };
    assert_eq!(rail_item("discord:@me:custom").group_icon, None);
    assert_eq!(
        rail_item("discord:@me:two").group_icon,
        Some(GroupIcon::Placeholder(0x29c566))
    );
    assert_eq!(
        rail_item("discord:@me:five").group_icon,
        Some(GroupIcon::Pair(pair))
    );
}

#[test]
fn group_dm_icons_render_placeholder_and_overlapping_pair_with_cutout() {
    use crate::pictures::{Face, GroupFace};
    use iced::{Color, Point, Settings, Size, widget::container};
    use yapfast_core::chat::{GroupAvatar, Picture, Pixels, Presence};
    let (mut app, _folder) = preview();
    let solid = |value: u8| {
        Arc::new(Picture {
            width: 32,
            height: 32,
            rgba: Pixels::new(32, 32, vec![value; 32 * 32 * 4]),
            ..Default::default()
        })
    };
    let pair = [
        GroupAvatar {
            id: "2".into(),
            name: "Ann".into(),
            avatar: "back.png".into(),
        },
        GroupAvatar {
            id: "5".into(),
            name: "Cy".into(),
            avatar: "front.png".into(),
        },
    ];
    change(&mut app, |state| {
        state.pictures.insert("back.png".into(), solid(200));
        state.pictures.insert("front.png".into(), solid(80));
    });

    fn sample(app: &App, face: Face<'_>) -> (u32, u32, Vec<u8>) {
        let el = container(app.ctx().face(face))
            .width(32)
            .height(32)
            .style(|_| crate::style::fill(Color::BLACK));
        let mut ui =
            iced_test::Simulator::with_size(Settings::default(), Size::new(32.0, 32.0), el);
        super::drawn(&mut ui)
    }
    let at = |width: u32, rgba: &[u8], x: u32, y: u32| -> [u8; 4] {
        let i = ((y * width + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };

    // 2-member placeholder: green circle, white group glyph in middle, online dot bottom-right.
    let (w, _, placeholder) = sample(
        &app,
        Face::new(None, "Two", 32.0)
            .group(Some(GroupFace::Placeholder(0x29c566)))
            .dot(Some((Presence::Online, 0x000000, Point::new(20.0, 20.0)))),
    );
    let top = at(w, &placeholder, 32, 8);
    assert!(
        top[1] > top[0] + 40 && top[1] > top[2] + 20,
        "expected green placeholder circle, got {top:?}"
    );
    let dot = at(w, &placeholder, 54, 54);
    assert!(
        dot[1] > dot[0] + 30 && dot[1] > dot[2] + 20,
        "expected online dot bottom-right, got {dot:?}"
    );

    // >2-member overlapping pair: back top-left, transparent cutout gap, front bottom-right.
    let (w, _, overlap) = sample(
        &app,
        Face::new(None, "Five", 32.0).group(Some(GroupFace::Pair(&pair))),
    );
    let back = at(w, &overlap, 14, 14);
    assert!(back[0] > 170, "expected bright back avatar, got {back:?}");
    let cutout = at(w, &overlap, 26, 26);
    assert!(
        cutout[0] < 20 && cutout[1] < 20 && cutout[2] < 20,
        "expected transparent cutout revealing black ground, got {cutout:?}"
    );
    let front = at(w, &overlap, 43, 43);
    assert!(
        (60..=100).contains(&front[0]),
        "expected darker front avatar, got {front:?}"
    );
}

#[test]
fn a_servers_tooltip_says_its_invites_are_paused_to_one_who_may_manage_it() {
    use crate::rail::Event;
    use iced::{Point, Rectangle, Size};
    let (mut app, _folder) = preview();
    // Below where a plain tooltip reaches: it is 32 px tall, centred on
    // the tile, and its shadow 12 px past that. The paused line under the
    // name makes it taller.
    let below_name = |tile: Point| {
        Rectangle::new(
            Point::new(tile.x + 44.0, tile.y + 33.0),
            Size::new(160.0, 4.0),
        )
    };
    let tip_reaches_lower = |app: &mut App| {
        let _ = app.update(Message::Rail(Event::Point("coop".into(), true)));
        let mut drawn = false;
        interact(app, |ui| {
            let at = ui
                .find("CC")
                .expect("Co-op crew's tile")
                .visible_bounds()
                .expect("in view")
                .center();
            drawn = super::hover_draws(ui, at, below_name(at));
        });
        drawn
    };
    let pause = |app: &mut App, until: Option<u64>| {
        change(app, |state| {
            let coop = state
                .servers
                .iter_mut()
                .find(|server| server.id == "coop")
                .expect("Co-op crew");
            Arc::make_mut(coop).invites_paused_until = until;
        });
    };
    assert!(!tip_reaches_lower(&mut app), "its name alone");
    // The core says when they resume only to one who may Manage Server.
    let now = super::now_ms() / 1000;
    pause(&mut app, Some(now + 600));
    assert!(
        tip_reaches_lower(&mut app),
        "Invites paused for this server"
    );
    pause(&mut app, Some(u64::MAX));
    assert!(tip_reaches_lower(&mut app), "paused with no end");
    pause(&mut app, Some(now - 600));
    assert!(!tip_reaches_lower(&mut app), "resumed");
}

#[test]
fn plain_folder_icons_hide_previews_until_the_sidebar_settings_are_reset() {
    use crate::app::settings;
    use crate::rail::{Event as RailEvent, Kind};
    use crate::settings::{Card, Event, Pref, Section};

    let (mut app, data) = preview();
    change(&mut app, |state| {
        for server in &mut state.servers {
            Arc::make_mut(server).folder = Some(yapfast_core::chat::ServerFolder {
                id: "discord-folder:7".into(),
                name: None,
                color: Some(0xff0000),
            });
        }
    });
    let folder = |app: &App| {
        let Kind::Folder {
            open,
            tint,
            preview,
        } = &app.rail.items[1].kind
        else {
            panic!("expected a folder");
        };
        assert_eq!(*tint, 0xff0000);
        (*open, preview.len())
    };
    assert_eq!(folder(&app), (false, 2));
    let _ = app.update(settings(Event::Open(Section::Appearance)));
    let _ = app.update(settings(Event::Pref(Pref::PlainFolderIcons(true))));
    assert_eq!(folder(&app), (false, 0));
    assert!(start(&data, true).layout.prefs.plain_folder_icons);

    let toggle = || Message::Rail(RailEvent::Folder("discord-folder:7".into()));
    let _ = app.update(toggle());
    assert_eq!(folder(&app), (true, 0));
    assert!(matches!(app.rail.items[2].kind, Kind::Nested { .. }));
    let _ = app.update(toggle());
    assert_eq!(folder(&app), (false, 0));
    let _ = app.update(settings(Event::Reset(Card::Sidebar)));
    assert_eq!(folder(&app), (false, 2));
}

#[test]
fn a_closed_folder_shows_up_to_four_server_icons_in_a_two_by_two_grid() {
    use iced_test::{Simulator, selector::Candidate};
    use yapfast_core::chat::{ChatServer, Picture, Pixels, ServerFolder};

    let (mut app, _folder) = preview();
    let in_folder = ServerFolder {
        id: "discord-folder:7".into(),
        name: None,
        color: Some(0xff0000),
    };
    change(&mut app, |state| {
        let channels = state.servers[0].channels.clone();
        state.servers = ["Alpha", "Beta", "Gamma", "Delta"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                Arc::new(ChatServer {
                    id: if index == 0 {
                        "friends".into()
                    } else {
                        format!("s{index}")
                    },
                    name: name.into(),
                    channels: if index == 0 {
                        channels.clone()
                    } else {
                        Vec::new()
                    },
                    folder: Some(in_folder.clone()),
                    ..Default::default()
                })
            })
            .collect();
    });

    let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let mut folder_bounds = None;
    let mut initials: [Option<iced::Rectangle>; 4] = [None; 4];
    let _ = ui.find(|candidate: Candidate<'_>| {
        match candidate {
            Candidate::Container {
                visible_bounds: Some(bounds),
                ..
            } if bounds.x < crate::rail::WIDTH
                && (bounds.width - crate::rail::FOLDER).abs() < 0.5
                && (bounds.height - crate::rail::FOLDER).abs() < 0.5 =>
            {
                folder_bounds = Some(bounds);
            }
            Candidate::Text {
                content,
                visible_bounds: Some(bounds),
                ..
            } if bounds.x < crate::rail::WIDTH => {
                if let Some(slot) = ["A", "B", "G", "D"]
                    .iter()
                    .position(|label| *label == content)
                {
                    initials[slot] = Some(bounds);
                }
            }
            _ => {}
        }
        None::<()>
    });

    let folder = folder_bounds.expect("the closed 48x48 folder");
    let slots = initials.map(|slot| slot.expect("folder preview initial in view"));
    for (index, bounds) in slots.iter().enumerate() {
        assert!(
            bounds.width > 0.0 && bounds.height > 0.0,
            "slot {index} has non-empty bounds: {bounds:?}"
        );
        assert!(
            bounds.x >= folder.x
                && bounds.y >= folder.y
                && bounds.x + bounds.width <= folder.x + folder.width
                && bounds.y + bounds.height <= folder.y + folder.height,
            "slot {index} ({bounds:?}) sits inside the 48x48 folder ({folder:?})"
        );
    }
    // Top-left (0), top-right (1), bottom-left (2), bottom-right (3).
    assert!(slots[1].center_x() > slots[0].center_x());
    assert!((slots[1].center_y() - slots[0].center_y()).abs() < 2.0);
    assert!(slots[2].center_y() > slots[0].center_y());
    assert!((slots[2].center_x() - slots[0].center_x()).abs() < 2.0);
    assert!(slots[3].center_x() > slots[2].center_x());
    assert!(slots[3].center_y() > slots[1].center_y());
    drop(ui);

    // Picture icons also render in all 4 quadrants of the 48x48 folder.
    let green = Arc::new(Picture {
        width: 19,
        height: 19,
        rgba: Pixels::new(19, 19, [0_u8, 255, 0, 255].repeat(19 * 19)),
        ..Default::default()
    });
    change(&mut app, |state| {
        for (index, server) in state.servers.iter_mut().enumerate() {
            let url = format!("https://example.invalid/folder-{index}.png");
            Arc::make_mut(server).icon = Some(url.clone());
            state.pictures.insert(url, Arc::clone(&green));
        }
    });
    let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let (width, _, rgba) = super::drawn(&mut ui);
    let pixel = |x: f32, y: f32| {
        let px = (x * 2.0) as usize;
        let py = (y * 2.0) as usize;
        let at = (py * width as usize + px) * 4;
        [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]]
    };
    for index in 0..4 {
        let cx = folder.x + 4.0 + (index % 2) as f32 * 21.0 + 9.5;
        let cy = folder.y + 4.0 + (index / 2) as f32 * 21.0 + 9.5;
        let [r, g, b, _] = pixel(cx, cy);
        assert!(
            g > 200 && g > r.saturating_add(100) && g > b.saturating_add(100),
            "slot {index} picture at ({cx}, {cy}) should be green, got [{r}, {g}, {b}]"
        );
    }
}

#[test]
fn holding_alt_over_a_channel_peeks_at_it_only_with_the_switch_on() {
    use crate::{peek, sidebar};
    let (mut app, _folder) = preview();
    let open = app.client.state().selected.clone();
    assert_ne!(open.as_deref(), Some("games"));
    let hold = |app: &mut App, alt: bool| {
        let modifiers = if alt {
            iced::keyboard::Modifiers::ALT
        } else {
            iced::keyboard::Modifiers::default()
        };
        let _ = app.update(Message::Modifiers(modifiers));
    };
    let _ = app.update(Message::Side(sidebar::Event::Point("games".into(), true)));
    hold(&mut app, true);
    let _ = app.update(Message::Peek(peek::Event::Due("games".into())));
    assert!(app.client.state().peek.is_none(), "off, Alt does nothing");
    hold(&mut app, false);

    app.layout.peek_channels = true;
    hold(&mut app, true);
    assert!(app.peek.wanted.is_some(), "the row under the pointer");
    let _ = app.update(Message::Peek(peek::Event::Due("games".into())));
    assert!(app.client.state().peek.is_some());
    assert!(!app.peek.found.is_empty(), "its messages' cards");
    assert!(shows(&app, "#games"), "beside the list");
    assert_eq!(app.client.state().selected, open, "the open channel stays");
    // Ctrl and Alt together don't peek; letting go closes it.
    let _ = app.update(Message::Modifiers(
        iced::keyboard::Modifiers::ALT | iced::keyboard::Modifiers::CTRL,
    ));
    assert!(app.client.state().peek.is_none());
    assert!(app.peek.found.is_empty(), "its cards go with it");
    // A late timer for a row left asks for nothing.
    let _ = app.update(Message::Peek(peek::Event::Due("games".into())));
    assert!(app.client.state().peek.is_none());
}

#[test]
fn favorites_keep_saved_category_order_and_open_real_conversations() {
    use crate::sidebar::SideRow;
    use yapfast_core::{
        application::{ChannelFavorite, MenuChoice},
        network::Network,
    };
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.preview = false;
        state.discord_linked = true;
        state.discord_online = true;
        state.favorites_visible = true;
        for (index, room) in state.rooms.iter_mut().take(3).enumerate() {
            let room = std::sync::Arc::make_mut(room);
            room.id = if index == 2 {
                "discord:10:43".into()
            } else {
                format!("discord:@me:{}", index + 41)
            };
            room.network = Network::Discord;
            room.direct = index < 2;
            room.person = (index == 0).then(|| "2".into());
            room.voice = false;
            room.parent = None;
            room.locked = false;
            room.request = false;
            room.unread = 0;
            room.mentions = 0;
            room.forum = index == 2;
            room.people.clear();
        }
        let mut post = (*state.rooms[2]).clone();
        post.id = "discord:10:44".into();
        post.parent = Some("discord:10:43".into());
        post.forum = false;
        post.unread = 1;
        post.mentions = 2;
        state.rooms.push(std::sync::Arc::new(post));
        state.channel_favorites = vec![
            ChannelFavorite {
                id: "900".into(),
                name: "Friends".into(),
                category: true,
                position: 0,
                ..Default::default()
            },
            ChannelFavorite {
                id: "42".into(),
                name: "Second".into(),
                reference: true,
                parent: "900".into(),
                position: 1,
                ..Default::default()
            },
            ChannelFavorite {
                id: "41".into(),
                name: "First".into(),
                reference: true,
                parent: "900".into(),
                position: 0,
                ..Default::default()
            },
            ChannelFavorite {
                id: "43".into(),
                name: "Top level".into(),
                reference: true,
                position: 1,
                ..Default::default()
            },
        ];
        state.list_changes += 1;
    });
    let _ = app.update(Message::Rail(crate::rail::Event::Server(
        "@favorites".into(),
    )));
    assert_eq!(app.client.state().navigation, Navigation::Favorites);
    let labels: Vec<_> = app
        .sidebar
        .rows
        .iter()
        .filter_map(|row| match row {
            SideRow::Heading { name, .. } => Some(name.as_str()),
            SideRow::Room(room) => Some(room.name.as_str()),
            _ => None,
        })
        .collect();
    // The channels in no category come first, as in Discord's client, and a
    // one-to-one DM keeps its person's name.
    let dm = app
        .client
        .state()
        .rooms
        .iter()
        .find(|room| room.id == "discord:@me:41")
        .unwrap()
        .name
        .clone();
    assert_eq!(labels, ["Top level", "Friends", dm.as_str(), "Second"]);
    let forum = app
        .sidebar
        .rows
        .iter()
        .find_map(|row| match row {
            SideRow::Room(room) if room.id == "discord:10:43" => Some(room),
            _ => None,
        })
        .unwrap();
    assert_eq!((forum.posts.as_str(), forum.badge.as_str()), ("1", "2"));
    // The tile counts the mentions of what's saved and its threads, as
    // Discord's does, and is unread unless Favorites are muted.
    let tile = |app: &App| {
        crate::rail::rail(app, &Default::default())
            .into_iter()
            .find(|item| item.id == "@favorites")
            .unwrap()
    };
    assert_eq!(
        (tile(&app).unread, tile(&app).badge),
        (true, "2".to_owned())
    );
    change(&mut app, |state| state.favorites_muted = true);
    assert_eq!(
        (tile(&app).unread, tile(&app).badge),
        (false, "2".to_owned())
    );
    let _ = app.update(Message::Side(crate::sidebar::Event::Select(
        "discord:@me:42".into(),
    )));
    assert_eq!(
        app.client.state().selected.as_deref(),
        Some("discord:@me:42")
    );
    assert_eq!(app.client.state().navigation, Navigation::Favorites);
    assert!(
        app.client
            .state()
            .menu_choices("discord:@me:42")
            .contains(&MenuChoice::RemoveFavorite)
    );
    let _ = app.update(Message::Side(crate::sidebar::Event::Toggle("900".into())));
    assert!(app.sidebar.rows.iter().any(|row| matches!(
        row,
        SideRow::Heading {
            collapsed: true,
            ..
        }
    )));
}

fn rail_theme(side: &str, resize: &str) -> (App, tempfile::TempDir) {
    super::themed_with_options(
        serde_json::json!({
            "layout": { "rail": side },
            "chrome": { "rail": { "mode": "text", "resize": resize } },
        }),
        serde_json::json!([
            { "id": "width", "label": "Rail width", "kind": "slider",
              "min": 160, "max": 320, "step": 10, "default": 220,
              "paths": ["chrome.rail.width"] },
            { "id": "nick", "label": "Nick width", "kind": "slider",
              "min": 120, "max": 220, "step": 10, "default": 140,
              "paths": ["layout.irc.nick_width"] },
            { "id": "custom", "label": "Custom", "kind": "toggle",
              "default": false, "on": { "chrome.rail.mode": "text" } },
            { "id": "hidden", "label": "Hidden width", "kind": "slider",
              "when": { "custom": true }, "min": 160, "max": 320,
              "paths": ["chrome.rail.width"] },
        ]),
        &[],
    )
}

#[test]
fn a_text_rails_edge_drags_the_themes_own_width_slider() {
    let (mut app, folder) = rail_theme("left", "width");
    let rail = |app: &mut App, event| {
        let _ = app.update(Message::Rail(event));
    };
    let width = |app: &App| {
        crate::rail::resolved_width(
            app.themes.package_layout(&app.theme.id),
            app.themes.chrome(&app.theme.id),
        )
    };
    assert_eq!(app.themes.rail_resize(&app.theme.id), Some("width"));
    assert_eq!(width(&app), 220.0);
    // Each move says how far the pointer is from where it pressed; the
    // theme's slider keeps its own steps and ends.
    rail(&mut app, crate::rail::Event::Resize(20.0));
    rail(&mut app, crate::rail::Event::Resize(43.0));
    assert_eq!(width(&app), 260.0);
    rail(&mut app, crate::rail::Event::Resize(1000.0));
    assert_eq!(width(&app), 320.0);
    rail(&mut app, crate::rail::Event::Resize(-1000.0));
    assert_eq!(width(&app), 160.0);
    rail(&mut app, crate::rail::Event::Resize(-30.0));
    assert!(!app.layout.theme_options.contains_key(&app.theme.id));
    rail(&mut app, crate::rail::Event::Resized);
    assert_eq!(width(&app), 190.0);
    // The next start has it, as the theme's option.
    crate::layout::flush(folder.path());
    let mut next = super::start(&folder, true);
    let _ = next.sync();
    assert_eq!(width(&next), 190.0);
    // A double click gives the slider its default back.
    rail(&mut next, crate::rail::Event::ResetWidth);
    assert_eq!(width(&next), 220.0);
    assert!(!next.layout.theme_options.contains_key(&next.theme.id));
}

#[test]
fn a_right_hand_rail_grows_to_the_left() {
    let (mut app, _folder) = rail_theme("right", "width");
    let _ = app.update(Message::Rail(crate::rail::Event::Resize(-30.0)));
    let _ = app.update(Message::Rail(crate::rail::Event::Resized));
    assert_eq!(
        app.layout.theme_options[&app.theme.id]["width"].as_f64(),
        Some(250.0)
    );
}

#[test]
fn a_rail_without_a_named_slider_has_no_edge_to_drag() {
    let (app, _folder) = preview();
    assert_eq!(app.themes.rail_resize(&app.theme.id), None);
    for id in ["nick", "custom", "hidden", "unknown"] {
        let (app, _folder) = rail_theme("left", id);
        assert_eq!(app.themes.rail_resize(&app.theme.id), None, "{id}");
    }
}

#[test]
fn navigation_edges_align_in_every_builtin_theme() {
    let (mut app, _folder) = preview();
    for preset in yapfast_core::theme::BUILT_IN {
        app.theme = crate::themes::theme(preset.id, &preset.theme);
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let (width, height, rgba) = super::drawn(&mut ui);
        let top = crate::window_bar::bar_height(&app) as usize;
        // The simulator draws at twice the logical size.
        let pixel = |x: usize, y: usize| {
            let at = (y * width as usize + x) * 8;
            &rgba[at..at + 4]
        };
        for x in [100, 600] {
            assert_ne!(pixel(x, top), pixel(x, top + 1), "{}", preset.id);
            assert_eq!(pixel(x, top), pixel(x, top + 49), "{}", preset.id);
        }
        assert_ne!(pixel(36, top + 48), pixel(36, top + 49), "{}", preset.id);
        assert_ne!(pixel(36, top + 49), pixel(36, top + 50), "{}", preset.id);
        let bottom = height as usize / 2;
        let card = pixel(36, bottom - 64);
        assert_eq!(card, pixel(36, bottom - 63), "{}", preset.id);
        assert_ne!(card, pixel(36, bottom - 65), "{}", preset.id);
    }
}
