//! Places' and people's menus with their submenus: a server's notification
//! choices and what each sends, the bell's and a channel's alike, a submenu
//! beside its row (turned to the other side without room) that the pointer
//! and the keys open and close, roles ticked in place, the servers to
//! invite someone to, the choices that ask first, and a server's events
//! menu.

use iced::{
    Point, Rectangle, Settings,
    keyboard::{self, key},
};
use iced_test::{Simulator, selector::Candidate};
use yapfast_core::{
    application::{Action, MUTE_TIMES, Navigation, member_server, with_clubs, with_vanity},
    chat::{Command, DiscordCommand, Muting, NotificationChange, NotifyLevel},
    yapfast_discord::ready,
};

use super::{interact, preview, server::discord_server, shows};
use crate::{
    app::{App, Message},
    controls::Check,
};

const SERVER: &str = "discord:10";
const GENERAL: &str = "discord:10:11";
const TALK: &str = "discord:10:4";

/// The open menu's rows: each one's label, subtitle and tick.
fn rows(app: &App) -> Vec<(String, String, Check)> {
    app.win
        .menu
        .as_ref()
        .expect("a menu")
        .rows
        .iter()
        .map(|row| {
            let subtitle = row.subtitle.as_deref().unwrap_or_default();
            (row.label.to_string(), subtitle.to_owned(), row.check)
        })
        .collect()
}

fn labels(app: &App) -> Vec<String> {
    rows(app).into_iter().map(|row| row.0).collect()
}

/// The labels of the submenu of the row labelled `label`, and their ticks.
fn submenu(app: &App, label: &str) -> Vec<(String, Check)> {
    let menu = app.win.menu.as_ref().expect("a menu");
    let row = menu
        .rows
        .iter()
        .find(|row| row.label == label)
        .unwrap_or_else(|| panic!("no {label:?}"));
    row.submenu
        .iter()
        .map(|row| (row.label.to_string(), row.check))
        .collect()
}

fn index(app: &App, label: &str) -> usize {
    labels(app)
        .iter()
        .position(|row| row == label)
        .unwrap_or_else(|| panic!("no {label:?}"))
}

/// The notification changes the core sent Discord since this was last
/// asked.
fn changes(app: &mut App) -> Vec<(String, NotificationChange)> {
    std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Discord(DiscordCommand::Notifications { place, change }) => {
                Some((place, change))
            }
            _ => None,
        })
        .collect()
}

fn key(app: &mut App, named: key::Named) {
    let _ = app.update(Message::Key(
        keyboard::Key::Named(named),
        keyboard::Modifiers::default(),
    ));
}

/// Where the text `label` shows in the window.
fn bounds(app: &App, label: &str) -> Rectangle {
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let mut found = None;
    let _ = ui.find(|candidate: Candidate<'_>| {
        if let Candidate::Text {
            content,
            visible_bounds: Some(bounds),
            ..
        } = candidate
            && content == label
        {
            found = Some(bounds);
        }
        None::<()>
    });
    found.unwrap_or_else(|| panic!("{label:?} isn't in view"))
}

#[test]
fn a_right_click_on_a_servers_tile_opens_its_menu() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    // The server "Test" has no icon: its tile shows its initial.
    interact(&mut app, |ui| super::right_click(ui, "T"));
    let menu = app.win.menu.as_ref().expect("the server's menu");
    assert_eq!(menu.place.as_deref(), Some(SERVER));
    assert!(labels(&app).contains(&"Leave server".to_owned()));
}

#[test]
fn a_servers_menu_shows_and_changes_its_notifications() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    assert_eq!(
        labels(&app),
        [
            "Mark as read",
            "Mute server",
            "Notification settings",
            "Privacy settings",
            "Hide muted channels",
            "Edit server profile",
            "Leave server",
            "Copy link",
        ]
    );
    let shown = rows(&app);
    assert_eq!(shown[2].1, "Only @mentions", "the server's default");
    assert_eq!(shown[4].2, Check::Box(true));
    assert_eq!(submenu(&app, "Mute server").len(), MUTE_TIMES.len());
    assert_eq!(
        submenu(&app, "Notification settings"),
        [
            ("All messages".into(), Check::None),
            ("Only @mentions".into(), Check::Current),
            ("Nothing".into(), Check::None),
            ("Suppress @everyone and @here".into(), Check::Box(false)),
            ("Suppress all role @mentions".into(), Check::Box(true)),
        ]
    );

    // Clicked itself, Mute server mutes until it's turned back on.
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(1)));
    assert!(app.win.menu.is_none());
    assert_eq!(
        changes(&mut app),
        [(SERVER.into(), NotificationChange::Mute(Muting::Always))]
    );

    // Its times are its submenu's, which the pointer opens.
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    let _ = app.update(Message::Menu(crate::menus::Event::Light(1)));
    interact(&mut app, |ui| {
        ui.click("For 1 hour").expect("the time");
    });
    assert_eq!(
        changes(&mut app),
        [(SERVER.into(), NotificationChange::Mute(Muting::Minutes(60)))]
    );

    // A level, then a switch, which turns over and keeps the menu open, as
    // Hide muted channels does in the menu itself.
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(2)));
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub), Some(2));
    let _ = app.update(Message::Menu(crate::menus::Event::SubChoose(4)));
    assert_eq!(
        submenu(&app, "Notification settings")[4].1,
        Check::Box(false)
    );
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(4)));
    assert_eq!(rows(&app)[4].2, Check::Box(false));
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(2)));
    let _ = app.update(Message::Menu(crate::menus::Event::SubChoose(2)));
    assert!(app.win.menu.is_none());
    assert_eq!(
        changes(&mut app),
        [
            (SERVER.into(), NotificationChange::SuppressRoles(false)),
            (SERVER.into(), NotificationChange::HideMuted(false)),
            (
                SERVER.into(),
                NotificationChange::Level(Some(NotifyLevel::Nothing))
            ),
        ]
    );

    // The header's dropdown has the same rows, in Discord's order.
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), true);
    assert_eq!(
        labels(&app),
        [
            "Server Boost",
            "Notification settings",
            "Privacy settings",
            "Edit server profile",
            "Hide muted channels",
            "Leave server"
        ]
    );
    // Server Boost, first, opens the open server's boosts.
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    let _ = app.sync();
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), true);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(0)));
    assert!(app.sidebar.boosts_open);
}

#[test]
fn the_bell_and_a_channels_menu_offer_the_same_notification_choices() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    app.client.dispatch(Action::SelectRoom(GENERAL.into()));
    let _ = app.sync();
    assert_eq!(app.client.state().selected.as_deref(), Some(GENERAL));
    assert!(app.client.app.notifications(GENERAL).is_some());
    let _ = app.update(Message::Bell);
    let row = |label: &str, subtitle: &str, check| (label.into(), subtitle.into(), check);
    assert_eq!(
        rows(&app),
        [
            row("Mute channel", "", Check::None),
            row("Use category default", "Only @mentions", Check::Current),
            row("All messages", "", Check::None),
            row("Only @mentions", "", Check::None),
            row("Nothing", "", Check::None),
        ]
    );
    assert_eq!(submenu(&app, "Mute channel").len(), MUTE_TIMES.len());
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(3)));
    assert_eq!(
        changes(&mut app),
        [(
            GENERAL.into(),
            NotificationChange::Level(Some(NotifyLevel::Mentions))
        )]
    );

    // Its own menu has the same, the levels in a submenu.
    let _ = crate::place_menus::open_place_menu(&mut app, GENERAL, Point::new(100.0, 100.0), false);
    let at = index(&app, "Notification settings");
    assert_eq!(rows(&app)[at].1, "Only @mentions");
    assert_eq!(submenu(&app, "Notification settings").len(), 4);
    assert!(labels(&app).contains(&"Mute channel".to_owned()));

    // A category's says what it is.
    let _ = crate::place_menus::open_place_menu(&mut app, TALK, Point::new(100.0, 100.0), false);
    assert_eq!(
        labels(&app),
        ["Mark as read", "Mute category", "Notification settings"]
    );
    assert_eq!(rows(&app)[2].1, "Only @mentions");
}

/// Installs and chooses a theme whose menus have art.
fn papery_menus(app: &mut App, folder: &std::path::Path) {
    let fetched = yapfast_core::themes::install::Fetched::new(
        "https://github.com/ada/papery".into(),
        String::new(),
        "main".into(),
        "0123456789abcdef0123456789abcdef01234567".into(),
        yapfast_core::themes::check::Files {
            manifest: r##"{ "theme_api": 1, "id": "dev.example.papery", "name": "Papery",
                "version": "1.0.0",
                "art": { "surfaces": { "menu": { "texture": "paper" } } },
                "variants": { "dark": { "base": "yap" } } }"##
                .into(),
            ..Default::default()
        },
    )
    .expect("a package");
    yapfast_core::themes::install::Themes::open(folder)
        .install(&fetched)
        .expect("installed");
    app.themes.refresh(folder, &app.layout);
    assert!(app.choose_theme("installed:dev.example.papery"));
}

/// A theme whose menus have art lays it and a ground under the rows:
/// a submenu still opens level with its row.
#[test]
fn a_submenu_opens_beside_its_row_in_a_menu_with_art() {
    let (mut app, folder) = discord_server(0, |_, _| {});
    papery_menus(&mut app, folder.path());
    let surface = yapfast_core::themes::package::art::ArtSurface::Menu;
    assert_eq!(
        crate::theme_art::surface_content_index(app.ctx(), surface),
        Some(2),
        "over its art and its ground"
    );
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    let _ = app.update(Message::Menu(crate::menus::Event::Light(2)));
    let row = bounds(&app, "Notification settings");
    let first = bounds(&app, "All messages");
    assert!(first.x > row.x + row.width, "to the right of the menu");
    assert!(
        (first.y - row.y).abs() < 2.0,
        "its first row level with the row: {first:?} {row:?}"
    );
}

#[test]
fn a_submenu_opens_beside_its_row_and_follows_the_keys() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    let _ = app.update(Message::Menu(crate::menus::Event::Light(2)));
    let row = bounds(&app, "Notification settings");
    let first = bounds(&app, "All messages");
    assert!(first.x > row.x + row.width, "to the right of the menu");
    assert!(
        (first.y - row.y).abs() < 2.0,
        "its first row level with the row: {first:?} {row:?}"
    );
    // The pointer onto another row closes it.
    let _ = app.update(Message::Menu(crate::menus::Event::Light(4)));
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub), None);

    // In a window too short for it the menu scrolls, and says how far...
    let frame = app.shell.frame;
    app.shell.frame = iced::Size::new(frame.width, 200.0);
    app.window = app.shell.frame;
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 20.0), false);
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    ui.point_at(Point::new(150.0, 100.0));
    ui.simulate(crate::widgets::swipe(-40.0));
    let scrolled: Vec<f32> = ui
        .into_messages()
        .filter_map(|message| match message {
            Message::Menu(crate::menus::Event::Scrolled(down)) => Some(down),
            _ => None,
        })
        .collect();
    assert_eq!(scrolled.last(), Some(&40.0), "{scrolled:?}");
    app.shell.frame = frame;
    app.window = frame;
    // ...and a submenu opens beside its row where the row shows, that
    // far up from its unscrolled place.
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    let _ = app.update(Message::Menu(crate::menus::Event::Light(2)));
    let unscrolled = bounds(&app, "All messages");
    let _ = app.update(Message::Menu(crate::menus::Event::Scrolled(40.0)));
    let first = bounds(&app, "All messages");
    assert!((unscrolled.y - 40.0 - first.y).abs() < 1.0, "{first:?}");

    // Without room on the right, it opens on the left.
    let right = app.window.width - 10.0;
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(right, 100.0), false);
    let _ = app.update(Message::Menu(crate::menus::Event::Light(2)));
    let row = bounds(&app, "Notification settings");
    let first = bounds(&app, "All messages");
    assert!(first.x + first.width < row.x, "{first:?} {row:?}");

    // Right opens the lit row's, its first row lit; the arrows move in it,
    // Left leaves it and Escape closes the menu.
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    key(&mut app, key::Named::ArrowDown);
    key(&mut app, key::Named::ArrowDown);
    key(&mut app, key::Named::ArrowRight);
    let menu = app.win.menu.as_ref().expect("open");
    assert_eq!((menu.sub, menu.sub_lit), (Some(1), Some(0)));
    key(&mut app, key::Named::ArrowDown);
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub_lit), Some(1));
    key(&mut app, key::Named::ArrowLeft);
    let menu = app.win.menu.as_ref().expect("open");
    assert_eq!((menu.sub, menu.lit), (None, Some(1)));
    key(&mut app, key::Named::ArrowRight);
    key(&mut app, key::Named::Enter);
    assert!(app.win.menu.is_none());
    assert_eq!(
        changes(&mut app),
        [(SERVER.into(), NotificationChange::Mute(Muting::Minutes(15)))]
    );
}

#[test]
fn a_submenu_folds_down_under_its_row_when_chosen() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    // Chosen in Appearance: submenus fold down inside the menu.
    app.layout.submenus_beside = Some(false);
    // Snapping, so its rows are in place at once.
    app.layout.submenus_slide = Some(false);
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    // The pointer alone opens nothing; a click opens the list under its
    // row, inside the menu, stood in from its edge.
    let _ = app.update(Message::Menu(crate::menus::Event::Light(2)));
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub), None);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(2)));
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub), Some(2));
    let row = bounds(&app, "Notification settings");
    let first = bounds(&app, "All messages");
    assert!(
        first.y > row.y + row.height / 2.0,
        "under it: {first:?} {row:?}"
    );
    assert!(
        first.x > row.x && first.x < row.x + row.width,
        "inside: {first:?} {row:?}"
    );
    // The rows after it move down to make room.
    let after = bounds(&app, "Hide muted channels");
    assert!(after.y > bounds(&app, "Suppress all role @mentions").y);
    // Mute server's, clicked, opens in its place: one at a time, and the
    // click no longer mutes.
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(1)));
    let menu = app.win.menu.as_ref().expect("open");
    assert_eq!((menu.sub, menu.closing), (Some(1), Some(2)));
    assert!(changes(&mut app).is_empty());
    // Clicked again, it folds up.
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(1)));
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub), None);

    // A level applies and the menu stays, ticked in place and said on its
    // row.
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(2)));
    let _ = app.update(Message::Menu(crate::menus::Event::SubChoose(2)));
    assert!(app.win.menu.is_some());
    assert_eq!(submenu(&app, "Notification settings")[2].1, Check::Current);
    assert_eq!(submenu(&app, "Notification settings")[1].1, Check::None);
    assert_eq!(rows(&app)[2].1, "Nothing");
    assert_eq!(
        changes(&mut app),
        [(
            SERVER.into(),
            NotificationChange::Level(Some(NotifyLevel::Nothing))
        )]
    );

    // The keys: Right opens the lit row's list, Down goes into it and on
    // past its end, Up comes back up into it, Left folds it.
    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    key(&mut app, key::Named::ArrowDown);
    key(&mut app, key::Named::ArrowDown);
    key(&mut app, key::Named::ArrowRight);
    let menu = app.win.menu.as_ref().expect("open");
    assert_eq!((menu.sub, menu.lit, menu.sub_lit), (Some(1), Some(1), None));
    key(&mut app, key::Named::ArrowDown);
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub_lit), Some(0));
    key(&mut app, key::Named::ArrowUp);
    let menu = app.win.menu.as_ref().expect("open");
    assert_eq!((menu.lit, menu.sub_lit), (Some(1), None));
    key(&mut app, key::Named::ArrowLeft);
    assert_eq!(app.win.menu.as_ref().and_then(|menu| menu.sub), None);
    // Escape folds an open list first, then closes the menu.
    key(&mut app, key::Named::Enter);
    key(&mut app, key::Named::ArrowDown);
    key(&mut app, key::Named::Escape);
    let menu = app.win.menu.as_ref().expect("still open");
    assert_eq!(menu.sub, None);
    // Enter on a time mutes for it and closes the menu.
    key(&mut app, key::Named::Enter);
    key(&mut app, key::Named::ArrowDown);
    key(&mut app, key::Named::Enter);
    assert!(app.win.menu.is_none());
    assert_eq!(
        changes(&mut app),
        [(SERVER.into(), NotificationChange::Mute(Muting::Minutes(15)))]
    );
}

#[test]
fn a_members_roles_tick_in_place_and_invite_to_server_lists_the_servers() {
    let (mut app, _folder) = super::preview();
    let mut core = member_server(&["30"]);
    with_clubs(&mut core);
    with_vanity(&mut core);
    app.client.app = core;
    let _ = app.sync();
    let _ = crate::person_menu::open_person_menu(
        &mut app,
        "4",
        Point::new(300.0, 200.0),
        crate::person_menu::CONTEXT_MENU,
    );
    // Roles: those this account may give or take, ticked where held.
    assert_eq!(
        submenu(&app, "Roles"),
        [
            ("Crew".into(), Check::Box(true)),
            ("Wardens".into(), Check::Box(false)),
        ]
    );
    assert_eq!(
        submenu(&app, "Invite to server"),
        [
            ("Club".into(), Check::None),
            ("Vanity".into(), Check::None),
            ("Premier".into(), Check::None),
        ],
        "not the server she's shown in, nor one without a vanity URL that doesn't let Alice invite"
    );
    let roles = index(&app, "Roles");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(roles)));
    let _ = app.update(Message::Menu(crate::menus::Event::SubChoose(0)));
    assert_eq!(
        submenu(&app, "Roles")[0].1,
        Check::Box(false),
        "Crew unticks at once, and the menu stays open"
    );
}

#[test]
fn the_roles_submenu_scrolls_only_when_taller_than_the_window() {
    use crate::menus::{Event, Menu, MenuAct, MenuRow};
    use yapfast_core::application::MenuChoice;

    let (mut app, _folder) = preview();
    // Room for 16 rows of 36 px; 12 fit, 40 don't.
    app.shell.frame = iced::Size::new(1000.0, 600.0);
    app.window = app.shell.frame;
    for count in [12, 40] {
        let mut roles = MenuRow::plain(MenuAct::Person(MenuChoice::Roles), "Roles");
        roles.submenu = (0..count)
            .map(|index| MenuRow {
                check: Check::Box(false),
                ..MenuRow::plain(MenuAct::Role, format!("Role {index}"))
            })
            .collect();
        app.win.menu = Some(Menu::new(Point::new(100.0, 100.0), vec![roles]));
        let _ = app.update(Message::Menu(Event::Light(0)));

        let first = bounds(&app, "Role 0");
        let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
        let last = format!("Role {}", count - 1);
        let last_row = |candidate: Candidate<'_>| match candidate {
            Candidate::Text {
                content,
                visible_bounds,
                ..
            } if content == last => visible_bounds,
            _ => None,
        };
        let before = ui.find(last_row).ok();
        ui.point_at(first.center());
        ui.simulate(crate::widgets::swipe(-2000.0));
        let after = ui
            .find(last_row)
            .expect("last role is visible after scrolling");
        if count == 12 {
            assert_eq!(before, Some(after));
        } else {
            assert_eq!(before, None);
        }
    }
}

#[test]
fn a_channels_management_choices_ask_first() {
    let (mut app, _folder) = discord_server(
        yapfast_core::yapfast_discord::ready::permission::MANAGE_CHANNELS
            | yapfast_core::yapfast_discord::ready::permission::CREATE_INSTANT_INVITE,
        |_, _| {},
    );
    let _ = crate::place_menus::open_place_menu(&mut app, GENERAL, Point::new(100.0, 100.0), false);
    let delete = index(&app, "Delete channel");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(delete)));
    assert!(app.client.state().channel_dialog.is_some(), "it asks");
    app.client.app.state.channel_dialog = None;

    let _ = crate::place_menus::open_place_menu(&mut app, GENERAL, Point::new(100.0, 100.0), false);
    let invite = index(&app, "Invite to channel");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(invite)));
    assert!(app.client.state().invite.is_some(), "the invite's dialog");

    let _ = crate::place_menus::open_place_menu(&mut app, SERVER, Point::new(100.0, 100.0), false);
    let leave = index(&app, "Leave server");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(leave)));
    assert!(app.client.state().leave.is_some(), "Leave server asks");
}

#[test]
fn a_servers_top_shows_its_boost_goal_and_events_as_discords_does() {
    // An administrator's, who has the Server Boosts row.
    let admin = yapfast_core::yapfast_discord::ready::permission::ADMINISTRATOR;
    let (mut app, _folder) = discord_server(admin, |server, _| {
        server.banner = Some("https://cdn.example/banner.png".into());
        server.boost_bar = true;
        server.boosts = 7;
        server.premium_tier = 2;
        server.events = std::sync::Arc::new(ready::scheduled_events(&serde_json::json!([
            {"id": "1", "name": "Movie night", "status": 2,
             "scheduled_start_time": "2026-11-14T20:00:00+00:00",
             "entity_metadata": {"location": "Lounge"}},
            {"id": "2", "name": "Over", "status": 3,
             "scheduled_start_time": "2026-11-01T20:00:00+00:00"},
        ])));
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    let _ = app.sync();
    for words in ["Boost Goal", "7/33 Boosts", "1 Event", "Server Boosts"] {
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click("1 Event").expect("the events row");
    });
    assert_eq!(
        rows(&app),
        [
            (
                "Movie night".to_owned(),
                "Happening now · Lounge".to_owned(),
                Check::None
            ),
            ("Create Event".to_owned(), String::new(), Check::None),
        ]
    );
    // The menu opens under the Events row, over Server Boosts, inside
    // the sidebar.
    let menu = app.win.menu.as_ref().expect("the events menu");
    let top = app.sidebar.top_height();
    assert!(
        menu.at.y > top - 60.0 && menu.at.y < top - 32.0,
        "{:?}",
        menu.at
    );
    let _ = app.update(Message::Menu(crate::menus::Event::Close));
    // Server Boosts opens the server's level, its boosts and the perks;
    // Escape closes it.
    interact(&mut app, |ui| {
        ui.click("Server Boosts").expect("the boosts row");
    });
    assert!(app.sidebar.boosts_open);
    for words in [
        "Server Boost",
        "Level 2",
        "7 Boosts",
        "Unlocked",
        "7 more Boosts to reach Level 3.",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    let _ = app.update(Message::Key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        Default::default(),
    ));
    assert!(!app.sidebar.boosts_open, "Escape closes it");
    // Settings' Show boost goal turned off takes the goal away, and the
    // list moves up into its place.
    let with_goal = app.sidebar.top_height();
    let _ = app.update(crate::app::settings(crate::settings::Event::Open(
        crate::settings::Section::Appearance,
    )));
    let _ = app.update(crate::app::settings(crate::settings::Event::Pref(
        crate::settings::Pref::BoostGoal(false),
    )));
    assert_eq!(app.sidebar.header.boosts, None);
    assert_eq!(app.sidebar.top_height(), with_goal - 55.0);
}

#[test]
fn a_community_without_events_says_so_and_a_server_without_a_bar_shows_none() {
    // Only a member who may create events is offered the Events row, and
    // only an administrator the Server Boosts row, as Discord's client.
    let (mut plain, _plain_folder) = discord_server(0, |server, _| {
        server.community = true;
    });
    plain
        .client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    let _ = plain.sync();
    assert!(!shows(&plain, "Events"), "a plain member has no row");
    assert!(!shows(&plain, "Server Boosts"));
    assert_eq!(
        plain.sidebar.top_height(),
        crate::sidebar::HEADER,
        "no rows, no line"
    );
    let (mut app, _folder) = discord_server(
        yapfast_core::yapfast_discord::ready::permission::CREATE_EVENTS,
        |server, _| {
            server.community = true;
            server.boosts = 7;
        },
    );
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    let _ = app.sync();
    assert!(!shows(&app, "Boost Goal"), "the bar is off");
    assert!(!shows(&app, "Server Boosts"), "not an administrator");
    interact(&mut app, |ui| {
        ui.click("Events").expect("the events row");
    });
    let menu = app.win.menu.as_ref().expect("the events menu");
    assert!(menu.rows[0].disabled);
    assert_eq!(labels(&app), ["No upcoming events", "Create Event"]);
    // Create Event, chosen there, opens the editor for a new event in the
    // server. This account lacks Connect, so no voice channel is offered and
    // it opens somewhere else.
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(1)));
    let editor = app
        .client
        .state()
        .event_editor
        .clone()
        .expect("the editor opens");
    assert_eq!(
        (
            editor.server.as_str(),
            editor.kind,
            editor.channel.as_deref()
        ),
        (SERVER, yapfast_core::chat::EventKind::External, None)
    );
}

#[test]
fn the_window_size_follows_a_resize() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    // As it opens, then resized smaller than it lays out in.
    let _ = app.update(Message::Shell(crate::shell::Event::Resized(
        app.shell.frame,
    )));
    let size = iced::Size::new(700.0, 500.0);
    let _ = app.update(Message::Shell(crate::shell::Event::Resized(size)));
    assert_eq!(app.window, size);
}

#[test]
fn a_messages_menu_takes_its_apps_in_place_once_they_come() {
    use std::sync::Arc;
    use yapfast_core::chat::{ChatMessage, CommandIndex, Event};
    let (mut app, _folder) = discord_server(0, |_, _| {});
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    app.client.dispatch(Action::SelectRoom(GENERAL.into()));
    assert_eq!(app.client.state().selected.as_deref(), Some(GENERAL));
    let said = |item: &str, body: &str| {
        Arc::new(ChatMessage {
            item: item.into(),
            author: "Sam".into(),
            body: body.into(),
            timestamp: 1,
            can_react: true,
            can_reply: true,
            ..Default::default()
        })
    };
    super::change(&mut app, |state| {
        state.messages = Arc::new(vec![said("m0", "first"), said("m1", "second")]);
    });
    let _ = crate::menus::open_menu(&mut app, 1, Point::new(400.0, 300.0));
    assert_eq!(
        app.win.menu.as_ref().and_then(|menu| menu.item.as_deref()),
        Some("m1")
    );
    let before = rows(&app);
    assert!(
        !before.iter().any(|(label, ..)| label == "Apps"),
        "no index yet"
    );

    let _ = crate::menus::menu_light(&mut app, 0);
    // Earlier history comes in above while the menu is open, then the
    // room's commands.
    super::change(&mut app, |state| {
        let mut messages = vec![said("m-1", "earlier")];
        messages.extend(state.messages.iter().cloned());
        state.messages = Arc::new(messages);
    });
    let notes = CommandIndex::parse(
        &serde_json::json!({
            "applications": [{"id": "8", "name": "Notes", "flags": "0"}],
            "application_commands": [
                {"id": "4", "type": 3, "application_id": "8", "name": "Save note",
                 "description": "", "integration_types": [1], "contexts": [0, 1, 2],
                 "version": "1"}],
        }),
        true,
    );
    app.client.apply(Event::CommandIndex {
        room: GENERAL.into(),
        index: Ok(Arc::new(notes)),
    });
    let _ = app.sync();
    let menu = app.win.menu.as_ref().expect("still open");
    assert_eq!(menu.item.as_deref(), Some("m1"), "the same message's");
    assert_eq!(menu.lit, Some(0), "its light kept");
    let after = rows(&app);
    assert_eq!(after.len(), before.len() + 1);
    let apps = after
        .iter()
        .position(|(label, ..)| label == "Apps")
        .expect("Apps");
    assert_eq!(menu.rows[apps].submenu[0].label, "Save note");
    // Once in, it isn't built again on the next batch.
    let _ = crate::menus::menu_light(&mut app, apps);
    let _ = app.sync();
    assert_eq!(app.win.menu.as_ref().expect("open").sub, Some(apps));
}

#[test]
fn a_menus_keys_pass_over_greyed_rows_and_clicks_on_them_do_nothing() {
    use crate::menus::{Menu, MenuAct, MenuRow};
    use yapfast_core::application::MenuChoice;
    let (mut app, _folder) = preview();
    let row = |choice, disabled| MenuRow {
        disabled,
        ..MenuRow::new(MenuAct::Place(choice), "row", crate::pictures::Icon::Id)
    };
    app.win.menu = Some(Menu {
        place: Some("nowhere".into()),
        ..Menu::new(
            Point::new(200.0, 120.0),
            vec![
                row(MenuChoice::MarkRead, false),
                row(MenuChoice::AddFriend, true),
                row(MenuChoice::OpenChat, false),
                row(MenuChoice::AcceptFriend, true),
            ],
        )
    });
    let down = || {
        Message::Key(
            keyboard::Key::Named(key::Named::ArrowDown),
            keyboard::Modifiers::default(),
        )
    };
    let mut lit = Vec::new();
    for _ in 0..4 {
        let _ = app.update(down());
        lit.push(app.win.menu.as_ref().expect("the menu stays").lit);
    }
    assert_eq!(lit, [Some(0), Some(2), Some(0), Some(2)]);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(1)));
    assert!(app.win.menu.is_some(), "a greyed row keeps the menu open");
}

/// The member list's menu opened on `user` with the Lounge's chat open,
/// where Dave, server muted, and Alice are in the call.
fn lounge_member_menu(user: &str) -> (App, tempfile::TempDir) {
    let (mut app, folder) = super::preview();
    app.client.app = member_server(&["30"]);
    app.client.app.state.selected = Some("discord:10:12".into());
    let _ = app.sync();
    let _ = crate::person_menu::open_person_menu(
        &mut app,
        user,
        Point::new(300.0, 200.0),
        crate::person_menu::CONTEXT_MENU,
    );
    (app, folder)
}

#[test]
fn a_members_menu_beside_a_voice_channel_ticks_and_changes_the_calls_rows() {
    let (mut app, _folder) = lounge_member_menu("4");
    let shown = rows(&app);
    let row = |label: &str| {
        shown
            .iter()
            .find(|row| row.0 == label)
            .unwrap_or_else(|| panic!("no {label:?}"))
            .clone()
    };
    assert_eq!(row("Mute").2, Check::Box(false));
    assert_eq!(
        row("Server mute").2,
        Check::Box(true),
        "Dave is server muted"
    );
    assert_eq!(row("Server deafen").2, Check::Box(false));
    let menu = app.win.menu.as_ref().expect("a menu");
    for label in [
        "Mute",
        "Mute Soundboard",
        "Server mute",
        "Server deafen",
        "Disconnect",
    ] {
        let row = menu
            .rows
            .iter()
            .find(|row| row.label == label)
            .expect(label);
        assert!(!row.disabled, "{label} acts");
    }
    let _ = std::mem::take(&mut app.client.sent);
    let server_mute = index(&app, "Server mute");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(server_mute)));
    assert!(app.win.menu.is_some(), "a tick keeps the menu open");
    assert_eq!(rows(&app)[server_mute].2, Check::Box(false));
    let sent = std::mem::take(&mut app.client.sent);
    assert!(
        sent.iter().any(|command| matches!(
            command,
            Command::Discord(DiscordCommand::Member { user, change, .. })
                if user == "4"
                    && *change == yapfast_core::chat::MemberChange::ServerMute(false)
        )),
        "unmuted on the server"
    );
    // Clicked again before Discord answers, the row's tick is what goes.
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(server_mute)));
    assert_eq!(rows(&app)[server_mute].2, Check::Box(true));
    let sent = std::mem::take(&mut app.client.sent);
    assert!(
        sent.iter().any(|command| matches!(
            command,
            Command::Discord(DiscordCommand::Member { user, change, .. })
                if user == "4"
                    && *change == yapfast_core::chat::MemberChange::ServerMute(true)
        )),
        "muted again, as the box shows"
    );
}

#[test]
fn ones_own_members_menu_opens_the_server_profile_editor() {
    let (mut app, _folder) = lounge_member_menu("1");
    let edit = index(&app, "Edit server profile");
    assert!(!app.win.menu.as_ref().expect("a menu").rows[edit].disabled);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(edit)));
    let editor = app.client.state().profile_editor.as_ref();
    assert!(
        editor.is_some_and(|editor| editor.server.is_some() && editor.page),
        "the server's profile opens in Settings' Profiles"
    );
    assert_eq!(
        app.win.settings.get().map(|settings| settings.section()),
        Some(crate::settings::Section::Profiles)
    );
}

#[test]
fn add_note_says_whom_the_note_is_for() {
    let (app, _folder) = lounge_member_menu("4");
    let note = rows(&app)
        .into_iter()
        .find(|row| row.0 == "Add note")
        .expect("Add note");
    assert_eq!(note.1, "Only visible to you");
}

#[test]
fn a_dm_rows_menu_joins_the_call_going_rather_than_starting_one() {
    use std::sync::Arc;
    let (mut app, _folder) = preview();
    super::change(&mut app, |state| {
        let riley = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "riley")
            .expect("Riley's DM");
        Arc::make_mut(riley).capabilities.dm_calls = true;
    });
    let menu = |app: &mut App| {
        let _ = app.update(Message::Side(crate::sidebar::Event::Menu(
            "riley".into(),
            Point::new(300.0, 200.0),
        )));
        let shown = labels(app);
        key(app, key::Named::Escape);
        shown
    };
    let shown = menu(&mut app);
    assert!(shown.contains(&"Start call".to_owned()), "{shown:?}");
    super::change(&mut app, |state| {
        let riley = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "riley")
            .expect("Riley's DM");
        Arc::make_mut(riley).people = vec![yapfast_core::chat::VoicePerson {
            id: "riley".into(),
            name: "Riley".into(),
            ..Default::default()
        }];
    });
    let shown = menu(&mut app);
    assert!(shown.contains(&"Join call".to_owned()), "{shown:?}");
    assert!(!shown.contains(&"Start call".to_owned()));
}

#[test]
fn shift_and_tab_step_back_through_a_menu() {
    use crate::menus::{Menu, MenuAct, MenuRow};
    use yapfast_core::application::MenuChoice;
    let (mut app, _folder) = preview();
    let row = |choice| MenuRow::new(MenuAct::Place(choice), "row", crate::pictures::Icon::Id);
    app.win.menu = Some(Menu {
        place: Some("nowhere".into()),
        ..Menu::new(
            Point::new(200.0, 120.0),
            vec![
                row(MenuChoice::MarkRead),
                row(MenuChoice::AddFriend),
                row(MenuChoice::OpenChat),
            ],
        )
    });
    let tab = |app: &mut App, modifiers: keyboard::Modifiers| {
        app.modifiers = modifiers;
        let _ = app.update(Message::Key(
            keyboard::Key::Named(key::Named::Tab),
            modifiers,
        ));
        app.win.menu.as_ref().expect("the menu stays").lit
    };
    let none = keyboard::Modifiers::default();
    assert_eq!(tab(&mut app, none), Some(0));
    assert_eq!(tab(&mut app, none), Some(1));
    assert_eq!(tab(&mut app, keyboard::Modifiers::SHIFT), Some(0));
    assert_eq!(
        tab(&mut app, keyboard::Modifiers::SHIFT),
        Some(2),
        "round to the last"
    );
}

#[test]
fn every_row_of_a_persons_and_a_places_menu_has_its_icon() {
    let iconless = |app: &App| -> Vec<String> {
        let menu = app.win.menu.as_ref().expect("a menu");
        menu.rows
            .iter()
            .filter(|row| row.icon.is_none())
            .map(|row| row.label.to_string())
            .collect()
    };
    // A member's, from the member list.
    let (mut app, _folder) = super::preview();
    app.client.app = member_server(&["30"]);
    let _ = app.sync();
    let _ = crate::person_menu::open_person_menu(
        &mut app,
        "4",
        Point::new(300.0, 200.0),
        crate::person_menu::CONTEXT_MENU,
    );
    assert_eq!(iconless(&app), [""; 0], "a member's");
    // A server's, from its tile and from its name, and a channel's.
    let (mut app, _folder) = discord_server(0, |_, _| {});
    for (place, header) in [(SERVER, false), (SERVER, true), (GENERAL, false)] {
        let at = Point::new(100.0, 100.0);
        let _ = crate::place_menus::open_place_menu(&mut app, place, at, header);
        assert_eq!(iconless(&app), [""; 0], "{place}'s, {header}");
    }
}

/// Folded down in a menu with art, a server's own choices still open
/// level with its row in the folder's Servers list.
#[test]
fn a_folded_lists_own_choices_open_level_with_their_row_in_a_menu_with_art() {
    const FOLDER: &str = "discord-folder:7";
    let (mut app, folder) = discord_server(0, |_, _| {});
    app.layout.submenus_beside = Some(false);
    app.layout.submenus_slide = Some(false);
    papery_menus(&mut app, folder.path());
    super::change(&mut app, |state| {
        for server in &mut state.servers {
            std::sync::Arc::make_mut(server).folder = Some(yapfast_core::chat::ServerFolder {
                id: FOLDER.into(),
                name: None,
                color: None,
            });
        }
    });
    let _ = crate::place_menus::open_place_menu(&mut app, FOLDER, Point::new(100.0, 100.0), false);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(3)));
    let _ = app.update(Message::Menu(crate::menus::Event::SideOpen(0)));
    let first = app
        .win
        .menu
        .as_ref()
        .and_then(|menu| menu.side.as_ref())
        .expect("its own choices")
        .1[0]
        .label
        .to_string();
    let row = bounds(&app, "Test");
    let choice = bounds(&app, &first);
    assert!(choice.x > row.x + row.width, "to the right of the menu");
    assert!(
        (choice.y - row.y).abs() < 2.0,
        "level with its row: {choice:?} {row:?}"
    );
}

#[test]
fn a_folders_menu_changes_its_servers_together_and_lists_them() {
    const FOLDER: &str = "discord-folder:7";
    let (mut app, _folder) = discord_server(0, |_, _| {});
    super::change(&mut app, |state| {
        state.discord_online = true;
        for server in &mut state.servers {
            std::sync::Arc::make_mut(server).folder = Some(yapfast_core::chat::ServerFolder {
                id: FOLDER.into(),
                name: None,
                color: None,
            });
        }
    });
    let open = |app: &mut App| {
        let _ = crate::place_menus::open_place_menu(app, FOLDER, Point::new(100.0, 100.0), false);
    };
    open(&mut app);
    assert_eq!(
        labels(&app),
        [
            "Mark folder as read",
            "Mute folder",
            "Notification settings",
            "Servers",
            "Folder settings"
        ]
    );
    assert!(
        !app.win.menu.as_ref().unwrap().rows[0].disabled,
        "#general mentions her"
    );
    assert_eq!(
        submenu(&app, "Notification settings"),
        [
            ("All messages".into(), Check::None),
            ("Only @mentions".into(), Check::Current),
            ("Nothing".into(), Check::None),
            ("Suppress @everyone and @here".into(), Check::Box(false)),
            ("Suppress all role @mentions".into(), Check::Box(true)),
        ]
    );
    let servers = &app.win.menu.as_ref().unwrap().rows[3].submenu;
    assert_eq!(
        (servers[0].label.as_ref(), servers[0].subtitle.as_deref()),
        ("Test", Some("Only @mentions")),
        "each server says how it notifies"
    );
    // Mute folder, clicked itself, mutes every server in one request.
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(1)));
    let sent: Vec<_> = std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Discord(DiscordCommand::FolderNotifications { servers, change }) => {
                Some((servers, change))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        sent,
        [(
            vec![SERVER.to_owned()],
            NotificationChange::Mute(Muting::Always)
        )]
    );
    // A server of its list opens; with a folder open, Close all folders
    // closes it.
    app.layout.open_folders.insert(FOLDER.into());
    open(&mut app);
    assert_eq!(
        labels(&app).last().map(String::as_str),
        Some("Close all folders")
    );
    let last = labels(&app).len() - 1;
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(last)));
    assert!(app.layout.open_folders.is_empty());
    // A right click on a server of its list opens that server's own
    // choices beside it, which change it alone and keep the menu open.
    open(&mut app);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(3)));
    let _ = app.update(Message::Menu(crate::menus::Event::SideOpen(0)));
    let side: Vec<(String, Check)> = app
        .win
        .menu
        .as_ref()
        .and_then(|menu| menu.side.as_ref())
        .expect("its own choices")
        .1
        .iter()
        .map(|row| (row.label.to_string(), row.check))
        .collect();
    assert_eq!(
        side.len(),
        MUTE_TIMES.len() + 5,
        "its mutes, levels, switches"
    );
    assert_eq!(
        side[MUTE_TIMES.len() + 1],
        ("Only @mentions".to_owned(), Check::Current)
    );
    let nothing = MUTE_TIMES.len() + 2;
    let _ = app.update(Message::Menu(crate::menus::Event::SideChoose(nothing)));
    assert_eq!(
        changes(&mut app),
        [(
            SERVER.into(),
            NotificationChange::Level(Some(NotifyLevel::Nothing))
        )],
        "the server's own, not the folder's"
    );
    let menu = app.win.menu.as_ref().expect("still open");
    let (_, side) = menu.side.as_ref().expect("its choices too");
    assert_eq!(side[nothing].check, Check::Current, "checked in place");
    assert_eq!(side[nothing - 1].check, Check::None);
    let _ = app.update(Message::Menu(crate::menus::Event::SideChoose(
        MUTE_TIMES.len() + 4,
    )));
    assert_eq!(
        changes(&mut app),
        [(SERVER.into(), NotificationChange::SuppressRoles(false))]
    );
    // A left click on a server goes to it.
    let _ = app.update(Message::Menu(crate::menus::Event::SubChoose(0)));
    assert_eq!(
        app.client.state().navigation,
        Navigation::Server(SERVER.into())
    );
}

/// A plugin's row for the `category` target shows on a category's menu,
/// and its `channel` row on a channel's, each about its own place.
#[cfg(feature = "plugins")]
#[test]
fn a_categorys_menu_takes_the_category_targets_rows() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    let manifest = yapfast_core::plugins::Manifest::parse(
        r#"{ "api": 2, "id": "local.categories", "name": "Categories", "version": "1.0.0",
            "menus": [
                { "target": "category", "label": "Duplicate category", "action": "duplicate" },
                { "target": "channel", "label": "Channel thing", "action": "channel" }
            ] }"#,
    )
    .expect("a manifest");
    app.plugin_ui = crate::plugins_ui::overrides(&[manifest]);
    let _ = crate::place_menus::open_place_menu(&mut app, TALK, Point::new(100.0, 100.0), false);
    let category = labels(&app);
    assert!(category.contains(&"Duplicate category".to_owned()));
    assert!(!category.contains(&"Channel thing".to_owned()));
    let _ = crate::place_menus::open_place_menu(&mut app, GENERAL, Point::new(100.0, 100.0), false);
    let channel = labels(&app);
    assert!(channel.contains(&"Channel thing".to_owned()));
    assert!(!channel.contains(&"Duplicate category".to_owned()));
}

/// A one-to-one DM's row takes the `dm` target's rows and the `group_dm`
/// ones (every DM's menu was `group_dm` before `dm` came); a group DM's takes
/// `group_dm` alone, and `when.dm` tells the two apart there.
#[cfg(feature = "plugins")]
#[test]
fn a_dms_menu_takes_the_dm_and_group_dm_rows() {
    let (mut app, _data) = preview();
    let manifest = yapfast_core::plugins::Manifest::parse(
        r#"{ "api": 2, "id": "local.dms", "name": "DMs", "version": "1.0.0",
            "menus": [
                { "target": "dm", "label": "Pin DM", "action": "pin" },
                { "target": "group_dm", "label": "Any DM thing", "action": "any" },
                { "target": "group_dm", "label": "Groups only", "action": "group",
                  "when": { "dm": false } }
            ] }"#,
    )
    .expect("a manifest");
    app.plugin_ui = crate::plugins_ui::overrides(&[manifest]);
    let (one, group) = {
        let rooms = &app.client.state().rooms;
        let one = rooms
            .iter()
            .find(|room| room.direct && !room.request && room.person.is_some())
            .expect("a one-to-one DM")
            .id
            .clone();
        let group = rooms
            .iter()
            .find(|room| room.direct && !room.request && room.person.is_none())
            .expect("a group DM")
            .id
            .clone();
        (one, group)
    };
    let _ = crate::place_menus::open_place_menu(&mut app, &one, Point::new(100.0, 100.0), false);
    let dm = labels(&app);
    assert!(dm.contains(&"Pin DM".to_owned()), "{dm:?}");
    assert!(dm.contains(&"Any DM thing".to_owned()), "{dm:?}");
    assert!(!dm.contains(&"Groups only".to_owned()), "{dm:?}");
    // The preview gives a group DM no rows of its own, and plugin rows only
    // follow a menu Yapfast has: out of the preview the group has Pin.
    app.win.menu = None;
    app.client.app.state.preview = false;
    let _ = crate::place_menus::open_place_menu(&mut app, &group, Point::new(100.0, 100.0), false);
    let grouped = labels(&app);
    assert!(!grouped.is_empty(), "the group DM's menu opened");
    assert!(!grouped.contains(&"Pin DM".to_owned()), "{grouped:?}");
    assert!(grouped.contains(&"Any DM thing".to_owned()), "{grouped:?}");
    assert!(grouped.contains(&"Groups only".to_owned()), "{grouped:?}");
}
