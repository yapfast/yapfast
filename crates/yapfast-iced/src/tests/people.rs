//! People: a profile's More menu being the person's own and asking before
//! a block, the profile docked beside a DM and the header's button, the
//! friends list's tabs and search, requests listing someone once, a blocked
//! person's message folded until asked, and View Reactions.

use std::sync::Arc;

use iced::{
    Point,
    keyboard::{self, key},
    mouse,
};
use iced_test::{Simulator, simulator::click};
use yapfast_core::{
    application::{Action, DiscoverState, DmScreen, Navigation, PersonAsk},
    chat::{
        ChatMessage, ChatRoom, DiscoverableServer, Friend, FriendRequest, Picture, Presence,
        Reaction, RequestPreview,
    },
    discord,
};

use super::{change, clipboard_writes, interact, last, preview, right_click, shows};
use crate::{
    app::{App, Message},
    friends, person_menu, profile,
};

/// Riley's message in the preview's #general.
const RILEYS: &str = "Yep. I should be free after dinner.";

/// The labels of the open menu's rows.
fn menu_rows(app: &App) -> Vec<String> {
    app.win
        .menu
        .as_ref()
        .expect("a menu")
        .rows
        .iter()
        .map(|row| row.label.to_string())
        .collect()
}

/// The DM home's screen open, with no conversation.
fn dm_screen(app: &mut App, screen: DmScreen) {
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    app.client.dispatch(Action::OpenDmScreen(screen));
    let _ = app.sync();
    assert_eq!(crate::friends::dm_screen(app), Some(screen));
}

fn icon(index: usize) -> String {
    format!("https://cdn.discordapp.com/icons/{index}/test.png")
}

fn discover(app: &mut App, count: usize) {
    app.client.app.state.discover = Some(DiscoverState {
        guilds: (0..count)
            .map(|index| DiscoverableServer {
                id: index.to_string(),
                name: format!("Server {index}"),
                icon: Some(icon(index)),
                ..Default::default()
            })
            .collect(),
        total: count as u64,
        ..Default::default()
    });
    dm_screen(app, DmScreen::Discover);
}

#[test]
fn discover_shows_the_first_row_again_when_every_card_fits() {
    let (mut app, _folder) = preview();
    discover(&mut app, 10);
    let mut rt = super::scroll_runaway::Runtime::new(app);
    rt.frame(vec![]);
    let [bottom, _] = crate::widgets::swipe(-10_000.0);
    rt.frame(vec![bottom]);
    assert!(!rt.app.friends.discover_pictures.contains(&icon(0)));
    assert!(rt.app.friends.discover_pictures.contains(&icon(9)));

    rt.apply(Message::Shell(crate::shell::Event::Resized(
        iced::Size::new(1200., 1600.),
    )));
    rt.frame(vec![]);
    assert_eq!(rt.app.friends.discover_pictures.len(), 10);
    assert!(shows(&rt.app, "Server 0"));
}

#[test]
fn discover_updates_picture_requests_when_only_the_column_count_changes() {
    let (mut app, _folder) = preview();
    discover(&mut app, 80);
    let mut rt = super::scroll_runaway::Runtime::new(app);
    rt.frame(vec![]);
    let wide = rt.app.friends.discover_pictures.len();
    rt.apply(Message::Shell(crate::shell::Event::Resized(
        iced::Size::new(960., 760.),
    )));
    rt.frame(vec![]);
    assert_eq!(rt.app.friends.discover_pictures.len() * 2, wide);
    rt.apply(Message::Shell(crate::shell::Event::Resized(
        iced::Size::new(1120., 760.),
    )));
    rt.frame(vec![]);
    assert_eq!(rt.app.friends.discover_pictures.len(), wide);
}

#[test]
fn discover_releases_pictures_outside_the_viewport_and_on_exit() {
    let (mut app, _folder) = preview();
    // The second server is also visible on the rail.
    Arc::make_mut(&mut app.client.app.state.servers[0]).icon = Some(icon(1));
    app.client.app.state.list_changes += 1;
    discover(&mut app, 80);
    let mut shown = app.pictures_shown(false);
    assert!(shown.contains(&icon(0)));
    assert!(!shown.contains(&icon(79)));
    let picture = Arc::new(Picture::default());
    app.client
        .app
        .state
        .pictures
        .insert(icon(1), picture.clone());
    app.client
        .app
        .state
        .pictures
        .insert(icon(0), picture.clone());

    let _ = app.update(Message::Discover(crate::discover::Event::Scrolled(
        crate::sync::Scroll {
            offset: 100_000.0,
            height: 500.0,
        },
    )));
    shown = app.pictures_shown(false);
    assert!(!shown.contains(&icon(0)));
    assert!(shown.contains(&icon(79)));
    assert!(!app.client.state().pictures.contains_key(&icon(0)));
    app.client.app.state.pictures.insert(icon(79), picture);

    dm_screen(&mut app, DmScreen::Friends);
    assert!(!app.client.state().pictures.contains_key(&icon(79)));
    assert!(app.client.state().pictures.contains_key(&icon(1)));
    assert!(app.friends.discover_scroll.is_none());
}

fn friend(id: &str, name: &str, presence: Presence) -> Friend {
    Friend {
        id: id.into(),
        name: name.into(),
        decoration: None,
        nickname: None,
        avatar: None,
        presence: Some(presence),
        activity: None,
        activities: Default::default(),
        since: None,
        style: None,
    }
}

#[test]
fn a_profiles_more_menu_is_the_persons_own_and_asks_before_a_block() {
    let (mut app, _folder) = preview();
    // Alice, "1", has #general open; Dave, "4", is her friend there.
    app.client.app = yapfast_core::application::member_server(&["30"]);
    change(&mut app, |_| {});
    let _ = crate::person_menu::open_person_menu(
        &mut app,
        "4",
        Point::new(300.0, 200.0),
        person_menu::CONTEXT_MENU,
    );
    let from_list = menu_rows(&app);
    assert!(from_list.iter().any(|row| row == "Block"));
    app.win.menu = None;
    let _ = app.update(Message::Profile(profile::Event::More("4".into())));
    assert_eq!(
        menu_rows(&app),
        from_list,
        "the same menu as a right click's"
    );
    // The fixture has no account, so its window is the sign-in screen: the
    // row is chosen as a click on it chooses it.
    let block = from_list
        .iter()
        .position(|row| row == "Block")
        .expect("Block");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(block)));
    let dialog = app
        .client
        .state()
        .person_dialog
        .clone()
        .expect("Block asks first");
    assert_eq!(
        (dialog.user.as_str(), dialog.ask, dialog.location),
        ("4", PersonAsk::Block, person_menu::PROFILE_OVERFLOW)
    );
    let _ = app.person.focus(app.client.state());
    let mut ui = iced_test::Simulator::with_size(
        iced::Settings::default(),
        app.window,
        crate::person_menu::view(&app.person, app.ctx()).expect("the question"),
    );
    assert!(ui.find("Block Dave?").is_ok());
    drop(ui);
    // Escape closes the question.
    let _ = app.update(Message::Key(
        keyboard::Key::Named(key::Named::Escape),
        keyboard::Modifiers::default(),
    ));
    assert!(app.client.state().person_dialog.is_none());
}

#[test]
fn a_profiles_local_nickname_can_be_saved_edited_and_removed() {
    let (mut app, _folder) = preview();
    app.client.app = yapfast_core::application::member_server(&["30"]);
    change(&mut app, |_| {});
    for (label, before, input, expected) in [
        ("Add nickname", "", "  Pal  ", "Pal"),
        ("Change local nickname", "Pal", "Buddy", "Buddy"),
        ("Change local nickname", "Buddy", "  ", "Cara"),
    ] {
        let _ = app.update(Message::Profile(profile::Event::More("3".into())));
        let index = menu_rows(&app)
            .iter()
            .position(|row| row == label)
            .expect(label);
        let _ = app.update(Message::Menu(crate::menus::Event::Choose(index)));
        let dialog = app
            .client
            .state()
            .person_dialog
            .as_ref()
            .expect("nickname dialog");
        assert_eq!(dialog.ask, PersonAsk::LocalNickname);
        assert_eq!(dialog.text.as_deref(), Some(before));
        let _ = app.update(Message::Person(person_menu::Event::Text(input.into())));
        let _ = app.update(Message::Person(person_menu::Event::Answer));
        assert!(app.client.state().person_dialog.is_none());
        let state = app.client.state();
        assert_eq!(app.layout.display_name(state, "3", "Cara"), expected);
        let restored = crate::layout::Layout::read(app.client.root());
        assert_eq!(restored.display_name(state, "discord:3", "Cara"), expected);
        assert_eq!(restored.display_name(state, "4", "Dave"), "Dave");
    }
}

#[test]
fn switching_accounts_hides_the_local_nickname_and_closes_its_editor() {
    let (mut app, _folder) = preview();
    app.client.app = yapfast_core::application::member_server(&["30"]);
    change(&mut app, |_| {});
    let edit = |app: &mut App, label: &str| {
        let _ = app.update(Message::Profile(profile::Event::More("4".into())));
        let index = menu_rows(app)
            .iter()
            .position(|row| row == label)
            .expect(label);
        let _ = app.update(Message::Menu(crate::menus::Event::Choose(index)));
    };
    edit(&mut app, "Add nickname");
    let _ = app.update(Message::Person(person_menu::Event::Text("Buddy".into())));
    let _ = app.update(Message::Person(person_menu::Event::Answer));
    edit(&mut app, "Change local nickname");
    assert_eq!(app.person.text, "Buddy");
    app.client
        .app
        .apply(yapfast_core::chat::Event::DiscordSwitched);
    change(&mut app, |state| {
        state.account = Some("2".into());
        state.discord_user = Some("2".into());
        state.friends = vec![friend("4", "Dave", Presence::Online)];
    });
    assert!(app.client.state().person_dialog.is_none());
    assert!(app.person.text.is_empty());
    assert!(app.layout.nickname(app.client.state(), "4").is_none());
    dm_screen(&mut app, DmScreen::Friends);
    assert!(shows(&app, "Dave") && !shows(&app, "Buddy"));
    change(&mut app, |state| {
        state.account = Some("1".into());
        state.discord_user = Some("1".into());
    });
    let _ = app.update(Message::Friends(friends::Event::Filter("bud".into())));
    assert!(shows(&app, "Buddy"));
}

#[test]
fn the_friends_list_shows_those_around_or_all_and_its_search_narrows_it() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.friends = vec![
            friend("1", "Ann", Presence::Online),
            friend("2", "Bob", Presence::Offline),
            friend("3", "Bea", Presence::Idle),
        ];
    });
    dm_screen(&mut app, DmScreen::Friends);
    assert!(shows(&app, "Online \u{2014} 2"));
    assert!(shows(&app, "Ann") && shows(&app, "Bea"));
    assert!(!shows(&app, "Bob"), "offline friends wait for All");
    assert!(shows(&app, "Idle"), "a friend's presence in words");
    interact(&mut app, |ui| {
        ui.click("All").expect("the All tab");
    });
    assert!(shows(&app, "All Friends \u{2014} 3"));
    assert!(shows(&app, "Bob"));
    let _ = app.update(Message::Friends(friends::Event::Filter("b".into())));
    assert!(shows(&app, "All Friends \u{2014} 2"));
    assert!(!shows(&app, "Ann"));
    let _ = app.update(Message::Friends(friends::Event::Filter("zed".into())));
    assert!(shows(&app, "No friend's name matches that."));
    // Back to those around, the search cleared.
    let _ = app.update(Message::Friends(friends::Event::Filter(String::new())));
    let _ = app.update(Message::Friends(friends::Event::Tab(friends::Tab::Online)));
    assert!(shows(&app, "Online \u{2014} 2"));
}

#[test]
fn blocked_notice_stays_closed_for_just_the_account_that_dismissed_it() {
    let (mut app, folder) = preview();
    let show_friends = |app: &mut App, id: &str| {
        change(app, |state| {
            state.preview = false;
            state.account = Some(id.into());
            state.discord_user = Some(id.into());
            state.friends = vec![friend("3", "Ann", Presence::Online)];
            state.discord_ignored = Arc::from(["20".into()]);
        });
        dm_screen(app, DmScreen::Friends);
    };
    let note = "Looking for accounts you've blocked or ignored?";
    show_friends(&mut app, "1");
    assert!(shows(&app, note));
    let _ = app.update(Message::Friends(friends::Event::DismissNote));
    assert!(!shows(&app, note));
    drop(app);
    let mut app = super::start(&folder, true);
    show_friends(&mut app, "1");
    assert!(!shows(&app, note));
    show_friends(&mut app, "2");
    assert!(shows(&app, note));
}

#[test]
fn friends_blocked_tab_lists_filters_and_unblocks_accounts() {
    use yapfast_core::chat::{Blocked, Command, DiscordCommand, RelationshipChange};

    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.preview = false;
        state.account = Some("1".into());
        state.discord_user = Some("1".into());
        state.friends.clear();
        state.discord_blocked = vec![
            Blocked {
                id: "20".into(),
                name: "Mallory".into(),
                username: Some("mallory_m".into()),
                avatar: None,
            },
            Blocked {
                id: "21".into(),
                name: "Trent".into(),
                username: None,
                avatar: None,
            },
        ];
    });
    dm_screen(&mut app, DmScreen::Friends);
    interact(&mut app, |ui| {
        ui.click("Blocked").expect("the Blocked tab");
    });
    assert!(shows(&app, "Blocked \u{2014} 2"));
    assert!(shows(&app, "Mallory") && shows(&app, "mallory_m"));
    assert!(shows(&app, "Trent"));

    let _ = app.update(Message::Friends(friends::Event::Filter("mallory_m".into())));
    assert!(shows(&app, "Blocked \u{2014} 1"));
    assert!(shows(&app, "Mallory") && !shows(&app, "Trent"));

    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Unblock").expect("Unblock button");
    });
    assert!(app.client.sent.iter().any(|command| matches!(
        command,
        Command::Discord(DiscordCommand::Relationship {
            user,
            change: RelationshipChange::Unblock,
            ..
        }) if user == "20"
    )));

    let _ = app.update(Message::Friends(friends::Event::Filter("nobody".into())));
    assert!(shows(&app, "No blocked account matches that."));
}

#[test]
fn settings_discord_lists_ignored_accounts_and_stops_ignoring() {
    use yapfast_core::chat::{Blocked, Command, DiscordCommand, RelationshipChange};

    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.preview = false;
        state.account = Some("1".into());
        state.discord_linked = true;
        state.discord_user = Some("1".into());
        state.discord_ignored_list = (1..=12)
            .map(|i| Blocked {
                id: i.to_string(),
                name: format!("Ignored {i:02}"),
                username: Some(format!("ign_{i}")),
                avatar: None,
            })
            .collect();
    });
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(crate::settings::Event::Open(
        crate::settings::Section::Discord,
    )));
    assert!(shows(&app, "Ignored accounts"));
    assert!(shows(&app, "12 accounts"));
    assert!(shows(&app, "Ignored 05"));
    assert!(!shows(&app, "Ignored 06"));
    // As Discord's client counts it: the next five, then the two left.
    assert!(shows(&app, "See 5 more"));

    interact(&mut app, |ui| {
        ui.click("See 5 more").expect("See 5 more");
    });
    assert!(shows(&app, "Ignored 10"));
    assert!(!shows(&app, "Ignored 11"));
    assert!(shows(&app, "See 2 more"));

    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Unignore").expect("Unignore");
    });
    assert!(app.client.sent.iter().any(|command| matches!(
        command,
        Command::Discord(DiscordCommand::Relationship {
            user,
            change: RelationshipChange::Unignore,
            ..
        }) if user == "1"
    )));
}

#[test]
fn requests_list_someone_once_with_their_message() {
    let (mut app, _folder) = preview();
    let request = |id: &str, name: &str, incoming, spam| FriendRequest {
        id: id.into(),
        name: name.into(),
        avatar: None,
        incoming,
        spam,
    };
    change(&mut app, |state| {
        // Lena asked to be friends and wrote too, Max was asked by this
        // account, and Sam's came as spam.
        state.friend_requests = vec![
            request("10", "Lena", true, false),
            request("11", "Max", false, false),
            request("12", "Sam", true, true),
        ];
        let template = (*state.rooms[0]).clone();
        state.rooms.push(Arc::new(ChatRoom {
            id: "discord:dm:10".into(),
            name: "Lena".into(),
            direct: true,
            request: true,
            person: Some("10".into()),
            category: discord::REQUESTS.into(),
            unread: 1,
            preview: Some(Box::new(RequestPreview {
                text: "Hi from Lena".into(),
                at: 1_700_000_000_000,
            })),
            ..template
        }));
    });
    // Lena's friend request and message are one request.
    assert_eq!(friends::waiting(app.client.state()), 1);
    dm_screen(&mut app, DmScreen::Requests);
    assert!(shows(&app, "REQUESTS — 1"));
    assert!(shows(&app, "Sent you a friend request and a message"));
    assert!(shows(&app, "Hi from Lena"));
    assert!(shows(&app, "Accept") && shows(&app, "Ignore"));
    assert!(shows(&app, "SENT — 1"));
    assert!(shows(&app, "You sent a friend request"));
    assert!(shows(&app, "Cancel"));
    // Spam folds away until opened.
    assert!(shows(&app, "SPAM — 1"));
    assert!(!shows(&app, "Maybe spam"));
    interact(&mut app, |ui| {
        ui.click("SPAM — 1").expect("the spam heading");
    });
    assert!(shows(&app, "Maybe spam"));
    // Clicking any requester opens their full profile.
    for (id, name, about) in [
        ("10", "Lena", "Sent you a friend request and a message"),
        ("11", "Max", "You sent a friend request"),
        ("12", "Sam", "Maybe spam"),
    ] {
        interact(&mut app, |ui| {
            ui.click(about).expect("the requester's row");
        });
        let view = app
            .client
            .state()
            .profile
            .as_ref()
            .expect("the profile opened");
        assert!(view.large);
        assert_eq!(view.profile.id, id);
        assert_eq!(view.profile.name, name);
        let _ = app.update(Message::Profile(crate::profile::Event::Close));
    }
}

#[test]
fn a_blocked_persons_message_shows_folded_until_asked() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let messages: Vec<Arc<ChatMessage>> = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                message.blocked = message.body == RILEYS;
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
    assert!(!shows(&app, RILEYS));
    assert!(shows(&app, "Blocked message."));
    assert!(shows(&app, "Blocked user"));
    interact(&mut app, |ui| {
        ui.click("Show it").expect("Show it");
    });
    assert!(shows(&app, RILEYS));
    assert!(!shows(&app, "Blocked message."));
}

#[test]
fn view_reactions_opens_from_a_messages_menu_and_escape_closes_it() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let messages: Vec<Arc<ChatMessage>> = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                if message.body == RILEYS {
                    message.reactions = vec![
                        Reaction {
                            key: "👍".into(),
                            count: 2,
                            mine: true,
                        },
                        Reaction {
                            key: "🎉".into(),
                            count: 5,
                            mine: false,
                        },
                    ];
                }
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
    interact(&mut app, |ui| right_click(ui, RILEYS));
    interact(&mut app, |ui| {
        ui.click("View Reactions").expect("View Reactions");
    });
    let window = app.client.state().reactions.as_ref().expect("the window");
    assert_eq!(window.key, "🎉", "the one most reacted with first");
    assert!(shows(&app, "Reactions"));
    // The counts in the window itself: the timeline's chips show them too.
    {
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            app.window,
            crate::reactions::view(&app.reactions, app.ctx()).expect("the window"),
        );
        assert!(
            ui.find("5").is_ok() && ui.find("2").is_ok(),
            "its tabs count them"
        );
    }
    let _ = app.update(Message::Key(
        keyboard::Key::Named(key::Named::Escape),
        keyboard::Modifiers::default(),
    ));
    assert!(app.client.state().reactions.is_none());
}

#[test]
fn clicking_a_reactions_hover_tooltip_opens_view_reactions_on_that_reaction() {
    let (mut app, _folder) = preview();
    let mut item = String::new();
    change(&mut app, |state| {
        let messages: Vec<Arc<ChatMessage>> = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                if message.body == RILEYS {
                    item = message.item.clone();
                    message.reactions = vec![
                        Reaction {
                            key: "👍".into(),
                            count: 2,
                            mine: true,
                        },
                        Reaction {
                            key: "🎉".into(),
                            count: 5,
                            mine: false,
                        },
                    ];
                }
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
    let room = app.client.state().selected.clone().expect("selected room");
    // Hover the less-used reaction so we verify the modal opens on it rather
    // than defaulting to the most-reacted emoji.
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointReaction(
        item.clone(),
        "👍".into(),
        true,
    )));
    let _ = app.update(Message::Timeline(crate::timeline::Event::ReactionDue(
        item.clone(),
        "👍".into(),
    )));
    app.client.app.apply(yapfast_core::chat::Event::Reactors {
        room,
        item: item.clone(),
        key: "👍".into(),
        after: None,
        limit: yapfast_core::application::TIP_PEOPLE,
        result: Ok(vec![
            yapfast_core::chat::Reactor {
                id: "riley".into(),
                name: "Riley".into(),
                me: false,
                ..Default::default()
            },
            yapfast_core::chat::Reactor {
                id: "me".into(),
                name: "You".into(),
                me: true,
                ..Default::default()
            },
        ]),
    });
    let tip = ":thumbsup: reacted by Riley and You";
    assert!(shows(&app, tip), "the hover tooltip shows who reacted");
    interact(&mut app, |ui| {
        ui.click(tip).expect("the reaction tooltip");
    });
    let window = app.client.state().reactions.as_ref().expect("the window");
    assert_eq!(window.item, item);
    assert_eq!(window.key, "👍", "opens on the tooltip's reaction");
    assert!(
        app.client.state().hovered_reaction.is_none(),
        "clicking the tooltip closes it"
    );
    // Where the chip takes no click, as while timed out, nor does its
    // tooltip: Discord's read-only tooltip opens nothing.
    app.client.dispatch(Action::CloseReactions);
    change(&mut app, |state| {
        state.discord_online = true;
        let open = state.selected.clone();
        for room in &mut state.rooms {
            if Some(&room.id) == open.as_ref() {
                let room = Arc::make_mut(room);
                room.network = yapfast_core::network::Network::Discord;
                room.reacts = yapfast_core::chat::Reacts::None;
            }
        }
    });
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointReaction(
        item.clone(),
        "👍".into(),
        true,
    )));
    let _ = app.update(Message::Timeline(crate::timeline::Event::ReactionDue(
        item.clone(),
        "👍".into(),
    )));
    assert!(shows(&app, tip), "a read-only chip still names who reacted");
    interact(&mut app, |ui| {
        ui.click(tip).expect("the reaction tooltip");
    });
    assert!(
        app.client.state().reactions.is_none(),
        "a read-only tooltip opens nothing"
    );
}

#[test]
fn a_custom_emoji_reactions_hover_tooltip_draws_its_picture_and_animates() {
    use iced_test::selector::Candidate;
    use yapfast_core::chat::{CustomEmoji, Pixels};

    let (mut app, _folder) = preview();
    let party = super::animated_emoji();
    // Bright magenta static emoji so rendered pixels differ unmistakably from background.
    let calm_rgba: Vec<u8> = [255u8, 0, 255, 255].repeat(64 * 64);
    let calm = Arc::new(Picture {
        width: 64,
        height: 64,
        rgba: Pixels::new(64, 64, calm_rgba),
        ..Default::default()
    });
    let emoji = vec![
        CustomEmoji {
            text: ":calm:".into(),
            id: "2".into(),
            animated: false,
            usable: true,
            picture: "https://cdn/emojis/2.png?size=64".into(),
        },
        CustomEmoji {
            text: ":party:".into(),
            id: "1".into(),
            animated: true,
            usable: true,
            picture: "https://cdn/emojis/1.gif?size=64".into(),
        },
    ];
    let mut item = String::new();
    change(&mut app, |state| {
        let messages: Vec<Arc<ChatMessage>> = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                if message.body == RILEYS {
                    item = message.item.clone();
                    message.emoji = emoji.clone();
                    message.reactions = vec![
                        Reaction {
                            key: ":calm:".into(),
                            count: 2,
                            mine: false,
                        },
                        Reaction {
                            key: ":party:".into(),
                            count: 1,
                            mine: false,
                        },
                    ];
                }
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
    let room = app.client.state().selected.clone().expect("selected room");

    // Before pictures arrive, the tooltip reserves space instead of rendering a second `:calm:`.
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointReaction(
        item.clone(),
        ":calm:".into(),
        true,
    )));
    let _ = app.update(Message::Timeline(crate::timeline::Event::ReactionDue(
        item.clone(),
        ":calm:".into(),
    )));
    app.client.app.apply(yapfast_core::chat::Event::Reactors {
        room: room.clone(),
        item: item.clone(),
        key: ":calm:".into(),
        after: None,
        limit: yapfast_core::application::TIP_PEOPLE,
        result: Ok(vec![
            yapfast_core::chat::Reactor {
                id: "riley".into(),
                name: "Riley".into(),
                me: false,
                ..Default::default()
            },
            yapfast_core::chat::Reactor {
                id: "me".into(),
                name: "You".into(),
                me: true,
                ..Default::default()
            },
        ]),
    });
    let calm_tip = ":calm: reacted by Riley and You";
    assert!(
        shows(&app, calm_tip),
        "the hover tooltip shows who reacted before pictures arrive"
    );
    let mut calm_texts = 0usize;
    {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let _ = ui.find(|candidate: Candidate<'_>| {
            if let Candidate::Text {
                content: ":calm:",
                visible_bounds: Some(_),
                ..
            } = candidate
            {
                calm_texts += 1;
            }
            None::<()>
        });
    }
    assert_eq!(
        calm_texts, 1,
        "only the unloaded chip shows raw :calm:, not the tooltip (found {calm_texts})"
    );

    // Once pictures arrive, neither chip nor tooltip shows raw `:calm:`, and the tooltip draws it.
    change(&mut app, |state| {
        state.pictures.insert(emoji[0].picture.clone(), calm);
        state
            .pictures
            .insert(emoji[1].picture.clone(), party.clone());
    });
    assert!(shows(&app, calm_tip), "tooltip text stays visible");
    assert!(
        !shows(&app, ":calm:"),
        "raw :calm: is replaced by the custom emoji picture"
    );
    let (tip_bounds, width, height, rgba) = {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let tip_bounds = ui
            .find(|candidate: Candidate<'_>| match candidate {
                Candidate::Text {
                    content,
                    visible_bounds: Some(bounds),
                    ..
                } if content == calm_tip => Some(bounds),
                _ => None,
            })
            .expect("calm tooltip text bounds");
        let (width, height, rgba) = super::drawn(&mut ui);
        (tip_bounds, width, height, rgba)
    };
    let scale = width as f32 / app.shell.frame.width;
    let x0 = ((tip_bounds.x - 48.0).max(0.0) * scale) as usize;
    let x1 = (((tip_bounds.x - 4.0).max(0.0) * scale).ceil() as usize).min(width as usize);
    let y0 = ((tip_bounds.center_y() - 18.0).max(0.0) * scale) as usize;
    let y1 =
        (((tip_bounds.center_y() + 18.0).max(0.0) * scale).ceil() as usize).min(height as usize);
    let has_magenta = (y0..y1).any(|y| {
        (x0..x1).any(|x| {
            let at = (y * width as usize + x) * 4;
            rgba[at] > 200 && rgba[at + 1] < 40 && rgba[at + 2] > 160
        })
    });
    assert!(
        has_magenta,
        "static custom emoji renders its pixels in the reaction hover tooltip"
    );

    // Animated custom emoji gets its own 32 px player while the tooltip is open.
    app.layout.prefs.animate = crate::layout::Animate::Always;
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointReaction(
        item.clone(),
        ":calm:".into(),
        false,
    )));
    let party_sizes = |app: &App| {
        super::redraw(app);
        let at = Arc::as_ptr(&party) as usize;
        let mut sizes: Vec<(u32, u32)> = app
            .win
            .pictures
            .players
            .keys()
            .into_iter()
            .filter(|key| key.0 == at)
            .map(|key| (key.1, key.2))
            .collect();
        sizes.sort_unstable();
        sizes
    };
    assert_eq!(
        party_sizes(&app),
        vec![(18, 18)],
        "only the chip plays before hovering"
    );
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointReaction(
        item.clone(),
        ":party:".into(),
        true,
    )));
    let _ = app.update(Message::Timeline(crate::timeline::Event::ReactionDue(
        item.clone(),
        ":party:".into(),
    )));
    app.client.app.apply(yapfast_core::chat::Event::Reactors {
        room,
        item: item.clone(),
        key: ":party:".into(),
        after: None,
        limit: yapfast_core::application::TIP_PEOPLE,
        result: Ok(vec![yapfast_core::chat::Reactor {
            id: "riley".into(),
            name: "Riley".into(),
            me: false,
            ..Default::default()
        }]),
    });
    assert!(shows(&app, ":party: reacted by Riley"));
    assert!(!shows(&app, ":party:"));
    assert_eq!(
        party_sizes(&app),
        vec![(18, 18), (32, 32)],
        "the chip and its hover tooltip each play at their own size"
    );
    app.layout.prefs.animate = crate::layout::Animate::Never;
    assert_eq!(party_sizes(&app), Vec::new());
    assert!(!shows(&app, ":party:"));
    app.layout.prefs.animate = crate::layout::Animate::Always;
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointReaction(
        item,
        ":party:".into(),
        false,
    )));
    assert_eq!(
        party_sizes(&app),
        vec![(18, 18)],
        "closing the tooltip drops its 32 px player"
    );
}

#[test]
fn the_header_shows_and_hides_the_profile_beside_a_dm_and_remembers_it() {
    let (mut app, folder) = preview();
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    let _ = app.update(Message::Side(crate::sidebar::Event::Select("riley".into())));
    assert!(app.header.profile_available, "a one-to-one DM offers it");
    assert!(crate::profile::panel_shown(&app), "shown until hidden");
    assert!(shows(&app, "View Full Profile"));
    let _ = app.update(Message::Profile(profile::Event::TogglePanel));
    assert!(!crate::profile::panel_shown(&app));
    assert!(!shows(&app, "View Full Profile"));
    let layout: serde_json::Value = serde_json::from_slice(&{
        crate::layout::flush(folder.path());
        std::fs::read(folder.path().join("layout.json")).expect("the layout")
    })
    .expect("JSON");
    assert_eq!(layout["profile_panel_hidden"], true);
}

#[test]
fn a_profile_theme_is_light_by_its_first_colour_as_in_discord() {
    use crate::profile::look::Inks;
    let (app, _folder) = preview();
    let inks = |first: u32| Inks::new(&app.theme, Some([first, 0]), iced::Color::BLACK);
    // Discord's client: light when 0.299 red, 0.587 green and 0.114 blue come
    // to at least half of full, whatever the second colour or the app's theme.
    assert!(inks(0xfde2e4).light, "a pale pink");
    assert!(inks(0x808080).light, "the middle grey");
    assert!(!inks(0x7f7f7f).light, "just under it");
    assert!(!inks(0x5865f2).light, "Discord's blurple");
    assert!(!inks(0xff0000).light, "red is dark");
    assert!(inks(0x00ff00).light, "green is light");
    // A light theme lies under 60% white and takes black text; a dark one
    // under 60% black and takes white.
    let near = |color: iced::Color, rgb: u32| {
        let [_, r, g, b] = rgb.to_be_bytes();
        let channels = color.into_rgba8();
        [r, g, b]
            .iter()
            .zip(channels)
            .all(|(want, got)| want.abs_diff(got) <= 1)
    };
    let light = Inks::new(&app.theme, Some([0xfde2e4, 0xff0000]), iced::Color::BLACK);
    assert!(near(light.end, 0xff9999));
    assert!(near(inks(0xff0000).start, 0x660000));
    assert_eq!(
        light.ink,
        iced::Color {
            a: 0.96,
            ..iced::Color::BLACK
        }
    );
    assert_eq!(
        inks(0xff0000).ink,
        iced::Color {
            a: 0.96,
            ..iced::Color::WHITE
        }
    );
}

#[test]
fn the_full_profiles_tabs_and_dates_are_discords() {
    use crate::profile::look::{Look, Tab};
    use yapfast_core::{
        application::{AppState, ProfileView},
        chat::{Profile, ProfileFriend, ProfileServer},
    };
    let view = |id: &str| ProfileView {
        profile: Profile {
            id: id.into(),
            name: "Sam".into(),
            servers: vec![ProfileServer {
                id: "s".into(),
                name: "Server".into(),
                icon: None,
                banner: None,
                members: None,
                channels: 2,
                nick: None,
            }],
            friends: vec![ProfileFriend {
                id: "7".into(),
                name: "Bob".into(),
                avatar: None,
            }],
            created: Some("May 4, 2024".into()),
            joined: Some("Nov 5, 2026".into()),
            server_name: "Server".into(),
            // Discord said what they did lately: nothing.
            recent_came: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut state = AppState::default();
    state.discord_user = Some("42".into());
    // Sam, "7", is a friend since a day the friend list says; "9" is a bot.
    let since = |id: &str| Friend {
        // 2025-03-03 at noon UTC, in milliseconds.
        since: Some(1_741_003_200_000),
        ..friend(id, "Sam", Presence::Online)
    };
    state.friends = vec![since("7"), since("42")];
    let mut names = yapfast_core::yapfast_discord::message::Names::default();
    names.learn_user(&serde_json::json!({"id": "9", "username": "helper", "bot": true}));
    state.discord_names = Some(yapfast_core::yapfast_discord::service::SharedNames::new(
        std::sync::Arc::new(std::sync::RwLock::new(names)),
    ));
    let look =
        |view: &ProfileView| Look::new(&state, &std::sync::Arc::new(view.clone()), None, &[], 0);

    // Anyone else's card and full profile name what the account shares with
    // them, as the client words it, and when they became friends.
    let other = look(&view("7"));
    assert_eq!(other.mutual_friends, "1 Mutual Friend");
    assert_eq!(other.mutual_servers, "1 Mutual Server");
    assert_eq!(other.friends_label, "1 Mutual Friend");
    assert_eq!(other.servers_label, "1 Mutual Server");
    assert!(other.mutuals_known);
    assert_eq!(other.tabs, [Tab::Activity, Tab::Friends, Tab::Servers]);
    assert_eq!(other.friends_since, "Mar 3, 2025");
    assert!(!other.own);

    // The tabs say "Mutual Friends" till Discord has said, then "No Mutual
    // Friends" for none.
    let mut loading = view("7");
    loading.loading = true;
    let loading = look(&loading);
    assert!(!loading.mutuals_known);
    assert_eq!(loading.friends_label, "Mutual Friends");
    let mut none = view("7");
    none.profile.friends.clear();
    none.profile.servers.clear();
    let none = look(&none);
    assert_eq!(none.friends_label, "No Mutual Friends");
    assert_eq!(none.servers_label, "No Mutual Servers");
    // A profile Discord didn't give says nothing of who's shared.
    let mut failed = view("7");
    failed.note = Some("Discord didn't share the rest of this profile.".into());
    let failed = look(&failed);
    assert!(!failed.mutuals_known);
    assert_eq!(failed.friends_label, "Mutual Friends");

    // A bot's full profile has Mutual Servers alone, as the client's bot
    // profile does.
    let bot = look(&view("9"));
    assert!(bot.bot);
    assert_eq!(bot.tabs, [Tab::Activity, Tab::Servers]);
    assert_eq!(bot.friends_since, "");

    // Its own shares them with nobody, so its full profile has no mutual
    // tabs, but a Board; nor is anyone their own friend.
    let own = look(&view("42"));
    assert!(own.own);
    assert_eq!(own.tabs, [Tab::Board, Tab::Activity, Tab::Wishlist]);
    assert_eq!(own.friends_since, "");
}

#[test]
fn a_discord_dm_offers_add_friend_or_accept_in_its_opening() {
    let (mut app, _folder) = super::preview();
    let _ = app.update(crate::app::Message::Rail(crate::rail::Event::Dm(
        "riley".into(),
    )));
    let person = |app: &crate::app::App| {
        app.client
            .state()
            .selected_room()
            .and_then(|room| room.person.clone())
            .expect("a DM's person")
    };
    super::change(&mut app, |state| {
        let room = state
            .rooms
            .iter_mut()
            .map(std::sync::Arc::make_mut)
            .find(|room| room.id == "riley")
            .expect("Riley's DM");
        room.capabilities.dm_calls = true;
        state.discord_friends = Arc::from(Vec::<String>::new());
    });
    // The DM's opening offers it, not the header.
    assert_eq!(app.header.befriend, Some((person(&app), false)));
    let riley = person(&app);
    super::change(&mut app, |state| {
        state.friend_requests = vec![yapfast_core::chat::FriendRequest {
            id: riley.clone(),
            name: "Riley".into(),
            avatar: None,
            incoming: true,
            spam: false,
        }];
    });
    assert_eq!(app.header.befriend, Some((riley.clone(), true)));
    super::change(&mut app, |state| {
        state.discord_friends = Arc::from(vec![riley.clone()]);
    });
    assert_eq!(app.header.befriend, None);
}

#[test]
fn a_cards_effect_plays_only_under_the_pointer_and_its_frame_shows() {
    use yapfast_core::chat::{EffectLayer, ProfileEffect, ProfileFrameLayer};
    const BANNER: &str = "https://cdn.discordapp.com/banners/1/a_b.png?size=600";
    const MOVING_BANNER: &str = "https://cdn.discordapp.com/banners/1/a_b.gif?size=600";
    let (mut app, _folder) = preview();
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    let _ = app.open_card(user, Point::new(400.0, 200.0));
    change(&mut app, |state| {
        state.profile_effects.push(Arc::new(ProfileEffect {
            sku: "9".into(),
            still: Some("effect-still".into()),
            layers: vec![EffectLayer {
                src: "effect-layer".into(),
                x: 0,
                y: 0,
                start: 0,
                duration: 2000,
                looped: false,
                loop_delay: 0,
            }],
        }));
        let profile = &mut state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("open")
            .profile;
        profile.effect = Some("9".into());
        profile.frame = Arc::from(vec![ProfileFrameLayer {
            src: "frame-staple".into(),
            kind: "staple".into(),
            anchor: "top".into(),
            front: true,
        }]);
        profile.banner = Some(BANNER.into());
    });
    let wanted = |app: &App, url: &str| {
        crate::profile::profile_pictures(app.ctx())
            .iter()
            .any(|got| got == url)
    };
    assert!(wanted(&app, "effect-still"), "its still at rest");
    assert!(!wanted(&app, "effect-layer"), "no layers at rest");
    assert!(wanted(&app, "frame-staple"));
    assert!(wanted(&app, BANNER), "the banner's still");
    assert!(wanted(&app, MOVING_BANNER), "and its moving one");
    let _ = app.update(Message::Profile(profile::Event::Pointed(true)));
    assert!(wanted(&app, "effect-layer"), "it plays under the pointer");
    let _ = app.update(Message::Profile(profile::Event::Pointed(false)));
    assert!(
        !wanted(&app, "effect-layer"),
        "and lets its layers go after"
    );
    // With effects, frames and backgrounds switched off, none is asked
    // for.
    change(&mut app, |state| {
        state.cosmetics.effects = false;
        state.cosmetics.frames = false;
        state.cosmetics.background = false;
    });
    assert!(!wanted(&app, "effect-still"));
    assert!(!wanted(&app, "frame-staple"));
    assert!(!wanted(&app, BANNER));
    assert!(!wanted(&app, MOVING_BANNER));
}

#[test]
fn a_cards_badges_are_asked_for_only_while_badges_show() {
    use yapfast_core::chat::{ProfileBadge, ProfileBadgeLevel};
    let (mut app, _folder) = preview();
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    let _ = app.open_card(user, Point::new(400.0, 200.0));
    change(&mut app, |state| {
        let profile = &mut state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("open")
            .profile;
        profile.badges = vec![ProfileBadge {
            description: "Quest".into(),
            icon: "badge-icon".into(),
            link: None,
            level: Some(ProfileBadgeLevel {
                kind: None,
                title: "Level 2".into(),
                progress: String::new(),
                picture: "badge-level".into(),
            }),
        }];
    });
    let wanted = |app: &App, url: &str| {
        crate::profile::profile_pictures(app.ctx())
            .iter()
            .any(|got| got == url)
    };
    assert!(wanted(&app, "badge-icon"));
    assert!(
        wanted(&app, "badge-level"),
        "the level's picture, for its tooltip"
    );
    change(&mut app, |state| state.cosmetics.badges = false);
    assert!(!wanted(&app, "badge-icon"), "no badge is asked for");
    assert!(!wanted(&app, "badge-level"));
}

#[test]
fn a_cards_frame_that_came_and_went_is_asked_for_again_as_it_shows() {
    use yapfast_core::chat::{Event, Picture, ProfileFrameLayer};
    const FRAME: &str = "https://cdn.discordapp.com/assets/collectibles-shop/1/2/static";
    let (mut app, _folder) = preview();
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    let framed = |state: &mut yapfast_core::application::AppState| {
        state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("open")
            .profile
            .frame = Arc::from(vec![ProfileFrameLayer {
            src: FRAME.into(),
            kind: "staple".into(),
            anchor: "top".into(),
            front: true,
        }]);
    };
    let _ = app.open_card(user.clone(), Point::new(400.0, 200.0));
    change(&mut app, framed);
    let _ = app.ask_now();
    assert!(app.client.app.picture_requested(FRAME), "asked for");
    // It comes, and goes with the card, before the window next asks.
    app.client.apply(Event::Picture {
        url: FRAME.into(),
        picture: Arc::new(Picture::default()),
    });
    let _ = app.update(Message::Profile(profile::Event::Close));
    assert!(
        !app.client.state().pictures.contains_key(FRAME),
        "let go of"
    );
    let _ = app.open_card(user, Point::new(400.0, 200.0));
    change(&mut app, framed);
    let _ = app.ask_now();
    assert!(app.client.app.picture_requested(FRAME), "asked for again");
}

#[test]
fn a_boosters_gem_in_the_member_list_says_since_when() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        for members in state.members.iter_mut().flatten() {
            for member in Arc::make_mut(members).iter_mut() {
                if member.name == "Riley" {
                    member.boosting_since = Some(1_700_000_000_000);
                }
            }
        }
    });
    app.show_roster(false);
    let mut ui = iced_test::Simulator::with_size(Default::default(), app.shell.frame, app.view());
    // The last "Riley" is the member list's; the gem follows the name.
    let name = ui
        .find(
            |candidate: iced_test::selector::Candidate<'_>| match candidate {
                iced_test::selector::Candidate::Text {
                    content: "Riley",
                    visible_bounds: Some(bounds),
                    ..
                } if bounds.x > app.window.width - 300.0 => Some(bounds),
                _ => None,
            },
        )
        .expect("Riley in the member list");
    let gem = Point::new(name.x + name.width + 11.0, name.center_y());
    // Its tooltip shows over the row.
    let over = iced::Rectangle::new(
        Point::new(name.x, name.y - 40.0),
        iced::Size::new(200.0, 36.0),
    );
    assert!(super::hover_draws(&mut ui, gem, over), "the gem's tooltip");
}

/// The member list's names, in order.
fn member_names(app: &App) -> Vec<String> {
    app.roster
        .lines
        .iter()
        .filter_map(|line| match line {
            crate::looks::MemberLine::Member(look) => Some(look.name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_room_opened_during_the_member_lists_pause_shows_its_own_members() {
    let (mut app, _folder) = preview();
    app.show_roster(false);
    assert!(member_names(&app).iter().any(|name| name == "Riley"));
    // A change in this room's list, held for the pause...
    change(&mut app, |state| {
        for members in state.members.iter_mut().flatten() {
            Arc::make_mut(members)[0].name = "Changed".into();
        }
    });
    assert!(app.roster.waiting, "held for the pause");
    // ...then another room, with its own members, before it's over.
    change(&mut app, |state| {
        let other = state
            .rooms
            .iter()
            .find(|room| Some(&room.id) != state.selected.as_ref() && !room.direct)
            .map(|room| room.id.clone())
            .expect("another channel");
        state.selected = Some(other);
        let mut zed = state.members.iter().flatten().next().expect("members")[0].clone();
        zed.id = "zed".into();
        zed.name = "Zed".into();
        state.members = Some(Ok(Arc::new(vec![zed])));
    });
    assert_eq!(member_names(&app), ["Zed"], "the new room's, at once");
    assert!(
        app.roster.motion.is_none(),
        "no departures from the previous room"
    );
}

#[test]
fn roster_motion_keeps_visible_departures_until_the_fade_finishes() {
    use crate::looks::MemberLine;
    let (mut app, _folder) = preview();
    app.show_roster(false);
    let name = |line: &MemberLine| match line {
        MemberLine::Member(look) => look.name.clone(),
        MemberLine::Heading { text, .. } => text.clone(),
        MemberLine::Placeholder => String::new(),
    };
    let riley = app
        .roster
        .lines
        .iter()
        .position(|line| name(line) == "Riley")
        .expect("Riley listed");
    let under = app.roster.lines.get(riley + 1).map(name);
    change(&mut app, |state| {
        let members = state.members.iter_mut().flatten().next().expect("members");
        Arc::make_mut(members).retain(|member| member.name != "Riley");
    });
    let _ = app.update(Message::Members(crate::members::Event::Due));
    assert!(!member_names(&app).iter().any(|name| name == "Riley"));
    let motion = app.roster.motion.as_ref().expect("departing row");
    // Riley's row keeps its place over the line that was under it, which
    // stays a row lower until the fade ends instead of moving up under it.
    assert_eq!(motion.held_places(), [(riley, "Riley")]);
    assert_eq!(app.roster.lines.get(riley).map(name), under);
    let started = motion.started;
    let _ = app.update(Message::Members(crate::members::Event::MotionDone(started)));
    assert!(app.roster.motion.is_none(), "the departing row is released");
}

#[test]
fn the_member_list_says_what_its_waiting_for_or_why_its_empty() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| state.members = None);
    assert!(shows(&app, "Loading members..."));
    change(&mut app, |state| {
        state.members = Some(Ok(Arc::new(Vec::new())));
    });
    assert!(shows(&app, "No one else has joined yet."));
    assert!(!shows(&app, "Loading members..."));
}

#[test]
fn a_long_status_in_the_member_list_ends_in_an_ellipsis() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        for members in state.members.iter_mut().flatten() {
            for member in Arc::make_mut(members).iter_mut() {
                if member.name == "Riley" {
                    member.activity = Some(
                        "Out walking the dogs by the river until the rain comes back again".into(),
                    );
                }
            }
        }
    });
    app.show_roster(false);
    let right = app.window.width - 300.0;
    let mut ui = iced_test::Simulator::with_size(Default::default(), app.shell.frame, app.view());
    let cut = ui
        .find(
            |candidate: iced_test::selector::Candidate<'_>| match candidate {
                iced_test::selector::Candidate::Text {
                    content,
                    visible_bounds: Some(bounds),
                    ..
                } if bounds.x > right && content.starts_with("Out walking") => {
                    Some(content.to_owned())
                }
                _ => None,
            },
        )
        .expect("Riley's status in the member list");
    assert!(cut.ends_with('…'), "{cut:?}");
}

#[test]
fn a_note_typed_on_a_profile_is_kept_as_it_changes_without_enter() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| state.discord_user = Some("42".into()));
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    let _ = app.open_card(user, Point::new(400.0, 200.0));
    // A Discord user's, whose notes Discord keeps.
    change(&mut app, |state| {
        state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("the card")
            .profile
            .id = "77".into();
    });
    let _ = app.update(Message::Profile(profile::Event::Note(
        "met at RustConf".into(),
    )));
    // Shown large without Enter: the note went first.
    let _ = app.update(Message::Profile(profile::Event::Enlarge(None, false)));
    let state = app.client.state();
    let view = state.profile.as_ref().expect("the profile");
    assert_eq!(view.profile.note, "met at RustConf");
}

#[test]
fn view_full_bio_shows_when_the_bio_is_taller_than_three_lines_as_laid_out() {
    let (mut app, _folder) = preview();
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    let _ = app.open_card(user, Point::new(400.0, 200.0));
    let bio = |app: &mut App, bio: &str| {
        let bio = bio.to_owned();
        change(app, move |state| {
            state
                .profile
                .as_mut()
                .map(Arc::make_mut)
                .expect("the card")
                .profile
                .bio = bio;
        });
    };
    // Wide letters on one line: few by count, four lines as laid out.
    bio(&mut app, &"W".repeat(70));
    assert!(shows(&app, "View full bio"), "a long bio offers it");
    // Narrow ones: many by count, two lines as laid out.
    bio(&mut app, &"il ".repeat(40));
    assert!(!shows(&app, "View full bio"), "a bio that fits doesn't");
}

#[test]
fn a_hidden_member_list_keeps_no_lines_and_builds_them_again_when_shown() {
    let (mut app, _folder) = preview();
    app.layout.sync_reduced_motion = false;
    app.layout.reduce_motion = true;
    app.show_roster(false);
    assert!(!app.roster.lines.is_empty(), "the list shows");
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    assert!(!crate::header::members_shown(&app));
    assert!(app.roster.lines.is_empty(), "hidden, its lines go");
    // The roster churns meanwhile: nothing is built.
    change(&mut app, |state| {
        for members in state.members.iter_mut().flatten() {
            let members = Arc::make_mut(members);
            let mut first = members[0].clone();
            first.id = "newcomer".into();
            first.name = "Aaron".into();
            members.insert(0, first);
        }
    });
    assert!(app.roster.lines.is_empty(), "nor while the roster changes");
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    assert!(
        app.roster.lines.iter().any(|line| matches!(
            line,
            crate::looks::MemberLine::Member(look) if look.name == "Aaron"
        )),
        "shown again, as the roster is now"
    );
}

#[test]
fn member_pane_animates_and_releases_its_roster_after_closing() {
    let (mut app, _folder) = preview();
    app.layout.sync_reduced_motion = false;
    app.layout.reduce_motion = false;
    app.show_roster(false);
    let full = crate::members::shown_width(&app);
    assert!(full > 0.0);
    let now = std::time::Instant::now();
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    assert_eq!(crate::members::shown_width(&app), full);
    assert!(!app.roster.lines.is_empty());
    let half = now + app.theme.motion().popup / 2;
    let _ = app.update(Message::Members(crate::members::Event::PaneFrame(half)));
    let middle = crate::members::shown_width(&app);
    assert!(middle > 0.0 && middle < full);
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    assert_eq!(crate::members::shown_width(&app), middle);
    let end = std::time::Instant::now() + app.theme.motion().popup;
    let _ = app.update(Message::Members(crate::members::Event::PaneFrame(end)));
    assert_eq!(crate::members::shown_width(&app), full);
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    let end = std::time::Instant::now() + app.theme.motion().popup;
    let _ = app.update(Message::Members(crate::members::Event::PaneFrame(end)));
    assert_eq!(crate::members::shown_width(&app), 0.0);
    assert!(app.roster.lines.is_empty());
    assert!(crate::members::pane_subscription(&app).is_none());
}

#[test]
fn member_pane_expands_on_hover_and_snaps_in_light_mode() {
    let (mut app, _folder) = super::themed(
        serde_json::json!({ "layout": { "members": "collapsed" } }),
        &[],
    );
    app.layout.sync_reduced_motion = false;
    app.layout.reduce_motion = false;
    assert_eq!(crate::members::shown_width(&app), 56.0);
    let _ = app.update(Message::Members(crate::members::Event::Collapsed(true)));
    assert_eq!(crate::members::shown_width(&app), 56.0);
    let now = std::time::Instant::now() + app.theme.motion().popup;
    let _ = app.update(Message::Members(crate::members::Event::PaneFrame(now)));
    let full = crate::members::width(&app.layout, &app.theme);
    assert_eq!(crate::members::shown_width(&app), full);
    let _ = app.update(Message::Members(crate::members::Event::Collapsed(false)));
    assert_eq!(crate::members::shown_width(&app), full);
    let now = std::time::Instant::now() + app.theme.motion().popup;
    let _ = app.update(Message::Members(crate::members::Event::PaneFrame(now)));
    assert_eq!(crate::members::shown_width(&app), 56.0);
    app.layout.theme_performance = yapfast_core::themes::Performance::Light;
    let _ = app.update(Message::Members(crate::members::Event::Collapsed(true)));
    assert_eq!(crate::members::shown_width(&app), full);
    assert!(crate::members::pane_subscription(&app).is_none());
}

/// Part closed, the pane still has the room a theme's art reserves beside
/// its rows, so it doesn't jump by it as it starts and stops.
#[test]
fn a_moving_member_pane_keeps_the_room_a_theme_reserves_in_it() {
    let (mut app, _folder) = super::themed(
        serde_json::json!({ "art": { "surfaces": {
            "members": { "texture": "paper", "reserve": { "left": 24 } }
        } } }),
        &[],
    );
    app.layout.sync_reduced_motion = false;
    app.layout.reduce_motion = false;
    app.show_roster(false);
    let name = |app: &mut crate::app::App| {
        let mut at = 0.0;
        interact(app, |ui| at = last(ui, "Riley").x);
        at
    };
    let still = name(&mut app);
    let full = crate::members::shown_width(&app);
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    let half = std::time::Instant::now() + app.theme.motion().popup / 2;
    let _ = app.update(Message::Members(crate::members::Event::PaneFrame(half)));
    let shown = crate::members::shown_width(&app);
    assert!(shown > 0.0 && shown < full);
    let moved = name(&mut app) - still;
    let expected = (full + 24.0) * (1.0 - shown / full);
    assert!((moved - expected).abs() < 1.0, "{moved}, not {expected}");
}

#[test]
fn a_narrow_window_opens_the_member_list_over_the_chat() {
    let (mut app, _folder) = preview();
    app.layout.sync_reduced_motion = false;
    app.layout.reduce_motion = true;
    let resize = |app: &mut App, width| {
        let size = iced::Size::new(width, 1536.0);
        let _ = app.update(Message::Shell(crate::shell::Event::Resized(size)));
    };
    // A 1080 px portrait screen at 125% scale.
    resize(&mut app, 864.0);
    assert!(!crate::header::members_shown(&app));
    assert!(app.roster.lines.is_empty());
    let right = crate::conversation::chat_right(&app);
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    assert!(crate::header::members_shown(&app));
    assert_eq!(crate::conversation::chat_right(&app), right);
    interact(&mut app, |ui| {
        assert!(last(ui, "Riley").x > right - crate::members::WIDTH);
    });
    resize(&mut app, 1200.0);
    assert_eq!(
        crate::conversation::chat_right(&app),
        1200.0 - crate::members::WIDTH
    );
    resize(&mut app, 864.0);
    let _ = app.update(Message::Members(crate::members::Event::Toggle));
    assert!(!crate::header::members_shown(&app));
    assert!(app.roster.lines.is_empty());
    resize(&mut app, 1200.0);
    assert!(!crate::header::members_shown(&app), "closed by choice");
}

#[test]
fn a_group_dm_lists_its_members() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let template = (*state.rooms[0]).clone();
        state.rooms.push(Arc::new(ChatRoom {
            id: "discord:dm:20".into(),
            name: "Riley, Sam".into(),
            direct: true,
            members: 3,
            person: None,
            category: String::new(),
            ..template
        }));
        state.navigation = Navigation::DirectMessages;
        state.selected = Some("discord:dm:20".into());
    });
    assert!(
        crate::header::members_shown(&app),
        "the group's list is open"
    );
    assert!(
        app.roster.lines.iter().any(|line| matches!(
            line,
            crate::looks::MemberLine::Member(look) if look.name == "Riley"
        )),
        "and lists its members"
    );
    assert!(shows(&app, "Riley"));

    let size = iced::Size::new(864.0, 1536.0);
    let _ = app.update(Message::Shell(crate::shell::Event::Resized(size)));
    assert!(!crate::header::members_shown(&app));
    interact(&mut app, |ui| {
        ui.click("3 members").expect("the group toggle");
    });
    assert!(crate::header::members_shown(&app));
}

#[test]
fn active_now_is_made_only_while_the_friends_screen_has_room_for_it() {
    let (mut app, _folder) = preview();
    let playing = yapfast_core::chat::Activity {
        application_id: Some("stardew".into()),
        ..yapfast_core::chat::Activity::new(
            yapfast_core::chat::ActivityKind::Playing,
            "Stardew Valley",
        )
    };

    change(&mut app, |state| {
        let mut ann = friend("1", "Ann", Presence::Online);
        ann.activities = Arc::from([playing]);
        state.friends = vec![ann];
    });
    let width = |app: &mut App, width: f32| {
        let size = iced::Size::new(width, app.shell.frame.height);
        let _ = app.update(Message::Shell(crate::shell::Event::Resized(size)));
    };
    width(&mut app, 1201.0);
    dm_screen(&mut app, DmScreen::Friends);
    assert!(
        !app.active_now.is_empty(),
        "wider than 1200 px, Ann's card is made"
    );
    width(&mut app, 1200.0);
    assert!(app.active_now.is_empty(), "too narrow to show, none is");
    assert!(!crate::active_now::active_now_minutes(&app));
    width(&mut app, 1500.0);
    assert!(!app.active_now.is_empty(), "wide again");
}

#[test]
fn a_member_clicked_in_the_list_shows_their_card_until_a_click_outside() {
    let (mut app, _folder) = preview();
    // The last "Riley" is the member list's: the timeline comes before it.
    interact(&mut app, |ui| {
        let line = last(ui, "Riley");
        ui.point_at(line);
        ui.simulate(click());
    });
    let view = app.client.state().profile.as_ref().expect("the profile");
    assert_eq!(view.profile.name, "Riley");
    assert_eq!(
        app.profiles.card.as_ref().expect("the card").user,
        view.profile.id
    );
    // Their name on the card itself: the timeline and the list show it too.
    {
        let mut ui = Simulator::with_size(
            iced::Settings::default(),
            app.window,
            crate::profile::card_view(app.ctx()).expect("the card"),
        );
        assert!(ui.find("Riley").is_ok(), "on the card");
    }
    interact(&mut app, |ui| {
        ui.point_at(Point::new(500.0, 300.0));
        ui.simulate(click());
    });
    assert!(app.profiles.card.is_none());
    assert!(app.client.state().profile.is_none());
}

#[test]
fn a_right_click_outside_a_menu_opens_the_menu_of_whats_under_it() {
    let (mut app, _folder) = preview();
    let menu = |app: &App| {
        let menu = app.win.menu.as_ref().expect("a menu");
        (menu.item.is_some(), menu.place.clone(), menu.at)
    };
    let press = |app: &mut App, at: Point, button| {
        interact(app, |ui| {
            ui.point_at(at);
            ui.simulate([
                iced::Event::Mouse(mouse::Event::ButtonPressed(button)),
                iced::Event::Mouse(mouse::Event::ButtonReleased(button)),
            ]);
        });
    };
    interact(&mut app, |ui| right_click(ui, RILEYS));
    let (message, _, message_at) = menu(&app);
    assert!(message, "the message's");

    // The last "Riley" is the member list's.
    let mut line = Point::ORIGIN;
    interact(&mut app, |ui| line = last(ui, "Riley"));
    press(&mut app, line, mouse::Button::Right);
    let (message, person, at) = menu(&app);
    assert!(!message && person.is_some(), "Riley's, not the message's");
    assert!((at.x - line.x).abs() < 1.0 && (at.y - line.y).abs() < 1.0);
    // The list is at the window's right: the menu opens left of the pointer.
    {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let row = ui.find("Profile").expect("a row").bounds();
        assert!(row.x + row.width < line.x, "{row:?} left of {line:?}");
    }

    // And back, to a message from a member's.
    press(&mut app, message_at, mouse::Button::Right);
    assert!(menu(&app).0, "the message's again");

    // On the menu itself it stays open.
    press(
        &mut app,
        message_at + iced::Vector::new(20.0, 60.0),
        mouse::Button::Right,
    );
    assert!(menu(&app).0, "still open");

    // A left click outside only closes it.
    press(&mut app, line, mouse::Button::Left);
    assert!(app.win.menu.is_none());
    assert!(app.profiles.card.is_none(), "the row took no click");

    // So does a right click where nothing has a menu.
    interact(&mut app, |ui| right_click(ui, RILEYS));
    press(&mut app, Point::new(1.0, 1.0), mouse::Button::Right);
    assert!(app.win.menu.is_none());
}

/// Riley, a friend, in Co-op crew's Party voice channel, with the window
/// wide enough for Active Now, on the Friends screen.
fn riley_in_party(app: &mut App) {
    change(app, |state| {
        state.friends = vec![friend("riley", "Riley", Presence::Online)];
        let party = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "party-voice")
            .expect("the preview's Party");
        Arc::make_mut(party).people = vec![yapfast_core::chat::VoicePerson {
            id: "riley".into(),
            name: "Riley".into(),
            ..Default::default()
        }];
    });
    let size = iced::Size::new(1500.0, app.shell.frame.height);
    let _ = app.update(Message::Shell(crate::shell::Event::Resized(size)));
    dm_screen(app, DmScreen::Friends);
}

/// The colour Active Now draws low in its empty column, under its one card.
fn active_now_ground(app: &App) -> [u8; 3] {
    let size = iced::Size::new(420.0, 600.0);
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        size,
        crate::active_now::view(app.ctx()),
    );
    let (width, _, pixels) = super::drawn(&mut ui);
    // Drawn at twice the size: well clear of the card and the edge line.
    let at = ((1000 * width + 400) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

fn rgb_bytes(colour: iced::Color) -> [u8; 3] {
    let byte = |part: f32| (part * 255.0).round() as u8;
    [byte(colour.r), byte(colour.g), byte(colour.b)]
}

/// Active Now lies on the chat's ground, as the member list does, not on
/// the account panel's darker one.
#[test]
fn active_now_lies_on_the_chat_ground_like_the_member_list() {
    let (mut app, _folder) = preview();
    assert!(app.choose_theme("yap"));
    riley_in_party(&mut app);
    assert_ne!(app.theme.chat, app.theme.panel);
    assert_eq!(active_now_ground(&app), rgb_bytes(app.theme.chat));
    // Bonfire keeps Discord's measured shade.
    assert!(app.choose_theme("bonfire"));
    assert_eq!(
        active_now_ground(&app),
        rgb_bytes(crate::style::hex(0x1a1a1e))
    );
}

/// A theme's art for the members surface shows in Active Now, as it does
/// in the member list, rather than a solid ground hiding it.
#[test]
fn a_themes_members_art_shows_in_active_now() {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([16, 56, 24, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a picture");
    let (mut app, _folder) = super::themed(
        serde_json::json!({
            "art": { "surfaces": { "members": { "image": "moss.png", "fit": "cover" } } }
        }),
        &[("moss.png", &png)],
    );
    riley_in_party(&mut app);
    assert!(app.themes.decorates(
        &app.theme.id,
        yapfast_core::themes::package::art::ArtSurface::Members
    ));
    assert_eq!(active_now_ground(&app), [16, 56, 24]);
}

#[test]
fn a_friends_voice_channel_clicked_on_the_friends_screen_goes_to_it() {
    let (mut app, _folder) = preview();
    riley_in_party(&mut app);
    interact(&mut app, |ui| {
        ui.click("Party — Co-op crew")
            .expect("Riley's voice channel");
    });
    let state = app.client.state();
    assert_eq!(state.navigation, Navigation::Server("coop".into()));
    assert_eq!(state.selected.as_deref(), Some("party-voice"));
}

#[test]
fn a_voice_row_of_an_active_now_card_goes_to_its_channel() {
    let (mut app, _folder) = preview();
    riley_in_party(&mut app);
    assert!(!app.active_now.is_empty(), "Riley's card");
    interact(&mut app, |ui| {
        ui.click("Party").expect("the card's voice row");
    });
    let state = app.client.state();
    assert_eq!(state.navigation, Navigation::Server("coop".into()));
    assert_eq!(state.selected.as_deref(), Some("party-voice"));
}

#[test]
fn a_message_requests_time_today_follows_the_12_hour_clock() {
    let (mut app, _folder) = preview();
    app.layout.prefs.twelve_hour_clock = Some(true);
    let now = yapfast_core::clock::now_ms();
    change(&mut app, |state| {
        state.friend_requests = vec![FriendRequest {
            id: "10".into(),
            name: "Lena".into(),
            avatar: None,
            incoming: true,
            spam: false,
        }];
        let template = (*state.rooms[0]).clone();
        state.rooms.push(Arc::new(ChatRoom {
            id: "discord:dm:10".into(),
            name: "Lena".into(),
            direct: true,
            request: true,
            person: Some("10".into()),
            category: discord::REQUESTS.into(),
            preview: Some(Box::new(RequestPreview {
                text: "Hi from Lena".into(),
                at: now,
            })),
            ..template
        }));
    });
    dm_screen(&mut app, DmScreen::Requests);
    let seconds = now / 1000;
    let twelve = yapfast_core::clock::time_on(seconds, true);
    assert!(shows(&app, &twelve), "{twelve}");
    assert!(!shows(&app, &yapfast_core::clock::time_on(seconds, false)));
}

#[test]
fn the_full_profiles_tab_is_settled_as_it_opens() {
    let (mut app, _folder) = preview();
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    app.client
        .dispatch(Action::ShowProfile { user, large: true });
    fn profile(
        state: &mut yapfast_core::application::AppState,
    ) -> &mut yapfast_core::chat::Profile {
        &mut state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("the profile")
            .profile
    }
    // A Discord user's, with no board yet.
    change(&mut app, |state| profile(state).id = "77".into());
    assert!(shows(&app, "Activity") && !shows(&app, "Board"));
    // Their board comes with Discord's answer while Activity shows.
    change(&mut app, |state| {
        profile(state).widgets = vec![yapfast_core::chat::ProfileWidget {
            title: "Favourite Games".into(),
            application: None,
            games: Vec::new(),
            lists_games: true,
        }];
    });
    assert!(shows(&app, "Board"), "the Board's tab comes");
    assert!(!shows(&app, "Favourite Games"), "Activity stays shown");
    let _ = app.update(Message::Profile(profile::Event::Tab(
        crate::profile::look::Tab::Board,
    )));
    assert!(shows(&app, "Favourite Games"));
}

#[test]
fn a_styled_name_on_the_card_opens_the_full_profile() {
    let (mut app, _folder) = preview();
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    let _ = app.open_card(user, Point::new(400.0, 200.0));
    // Where the card's name is, drawn plain.
    let at = {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        last(&mut ui, "Riley")
    };
    change(&mut app, |state| {
        state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("the card")
            .profile
            .style = Some(Arc::new(yapfast_core::chat::NameStyle::new(
            1,
            0,
            &[0xff0000],
        )));
    });
    interact(&mut app, |ui| {
        ui.point_at(at);
        ui.simulate(click());
    });
    let view = app.client.state().profile.as_ref().expect("a profile");
    assert!(view.large, "the full profile");
}

/// Riley's id: someone in the preview's member list.
fn riley(app: &App) -> String {
    app.client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview")
}

/// A press at `from`, the pointer moved to `to` and let go there.
fn drag_over(ui: &mut Simulator<'_, Message>, from: Point, to: Point) {
    use iced::mouse;
    ui.point_at(from);
    ui.simulate([iced::Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    ui.point_at(to);
    ui.simulate([
        iced::Event::Mouse(mouse::Event::CursorMoved { position: to }),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
}

/// Where the last text in view reading `text` is.
fn text_bounds(app: &App, text: &str) -> iced::Rectangle {
    let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let mut found = None;
    let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
        if let iced_test::selector::Candidate::Text {
            content,
            visible_bounds: Some(bounds),
            ..
        } = candidate
            && content == text
        {
            found = Some(bounds);
        }
        None::<()>
    });
    found.unwrap_or_else(|| panic!("{text:?} isn't in view"))
}

/// A drag across `line`, from its start to past its end, then Ctrl+C, as
/// the window runs them: the messages go to `update`, and the key, if
/// nothing in the view took it, to the window's keys. What that put on
/// the clipboard, and whether the view took the key.
fn select_and_copy(app: &mut App, line: iced::Rectangle) -> (Vec<String>, iced::event::Status) {
    let c = keyboard::Key::Character("c".into());
    let physical = key::Physical::Code(key::Code::KeyC);
    let (messages, status) = {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        drag_over(
            &mut ui,
            Point::new(line.x + 0.5, line.center_y()),
            Point::new(line.x + line.width + 20.0, line.center_y()),
        );
        let status = ui.simulate([iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: c.clone(),
            modified_key: c.clone(),
            physical_key: physical,
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::COMMAND,
            repeat: false,
            text: None,
        })])[0];
        (ui.into_messages().collect::<Vec<_>>(), status)
    };
    let mut written = Vec::new();
    for message in messages {
        written.extend(clipboard_writes(app.update(message)));
    }
    if status == iced::event::Status::Ignored {
        written.extend(clipboard_writes(app.update(Message::Pressed(
            c,
            keyboard::Modifiers::COMMAND,
            physical,
            None,
        ))));
    }
    (written, status)
}

#[test]
fn repeated_left_clicks_select_a_word_or_line_in_the_timeline() {
    use iced::mouse::{Button, Event as Mouse};

    for (clicks, expected) in [(2, "Yep"), (3, RILEYS)] {
        let (mut app, _folder) = preview();
        let body = text_bounds(&app, RILEYS);
        interact(&mut app, |ui| {
            ui.point_at(Point::new(body.x + 6.0, body.center_y()));
            ui.simulate((0..clicks).flat_map(|_| {
                [
                    iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
                    iced::Event::Mouse(Mouse::ButtonReleased(Button::Left)),
                ]
            }));
        });
        interact(&mut app, |ui| {
            ui.simulate([iced::Event::Mouse(Mouse::ButtonReleased(Button::Left))]);
        });
        assert_eq!(
            crate::timeline::selection::copied_selection(&app).as_deref(),
            Some(expected)
        );
    }
}

/// In the Compact display a message's first line runs on after the name:
/// a double click on its first word, just past the name, selects that
/// word, the blanks before it being no part of the text.
#[test]
fn a_double_click_in_a_compact_line_selects_the_word_under_it() {
    use iced::mouse::{Button, Event as Mouse};

    let (mut app, _folder) = preview();
    let _ = app.update(crate::app::settings(crate::settings::Event::Open(
        crate::settings::Section::Accessibility,
    )));
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::CompactDisplay(true),
    ));
    let _ = app.update(crate::app::settings(crate::settings::Event::Close));
    let body = text_bounds(&app, RILEYS);
    // The name on the text's line, which the text starts after.
    let mut name = None;
    {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
            if let iced_test::selector::Candidate::Text {
                content,
                visible_bounds: Some(bounds),
                ..
            } = candidate
                && content == "Riley"
                && (bounds.center_y() - body.y - 11.0).abs() < 8.0
            {
                name = Some(bounds);
            }
            None::<()>
        });
    }
    let name = name.expect("Riley's name on the line");
    interact(&mut app, |ui| {
        ui.point_at(Point::new(name.x + name.width + 4.0 + 8.0, body.y + 11.0));
        ui.simulate((0..2).flat_map(|_| {
            [
                iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
                iced::Event::Mouse(Mouse::ButtonReleased(Button::Left)),
            ]
        }));
    });
    interact(&mut app, |ui| {
        ui.simulate([iced::Event::Mouse(Mouse::ButtonReleased(Button::Left))]);
    });
    assert_eq!(
        crate::timeline::selection::copied_selection(&app).as_deref(),
        Some("Yep")
    );
}

#[test]
fn a_cards_username_selects_and_ctrl_c_copies_it_not_the_timelines_selection() {
    let (mut app, _folder) = preview();
    // Riley's message selected in the timeline first: a press on it, then
    // a drag along it once the window knows a selection is being made.
    let body = {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        ui.find(RILEYS)
            .expect("Riley's message")
            .visible_bounds()
            .expect("in view")
    };
    interact(&mut app, |ui| {
        ui.point_at(Point::new(body.x + 1.0, body.center_y()));
        ui.simulate([iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Left,
        ))]);
    });
    interact(&mut app, |ui| {
        let end = Point::new(body.x + body.width - 1.0, body.center_y());
        ui.point_at(end);
        ui.simulate([
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: end }),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
        ]);
    });
    assert!(
        crate::timeline::selection::copied_selection(&app).is_some(),
        "the timeline has a selection"
    );
    let _ = app.open_card(riley(&app), Point::new(400.0, 200.0));
    change(&mut app, |state| {
        let profile = &mut state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("the card")
            .profile;
        profile.handle = "riley.dev".into();
        profile.pronouns = "they/them".into();
    });
    let line = text_bounds(&app, "riley.dev \u{2022} they/them");
    let (copied, status) = select_and_copy(&mut app, line);
    assert_eq!(copied, ["riley.dev \u{2022} they/them"]);
    assert_eq!(
        status,
        iced::event::Status::Captured,
        "the card's selection takes Ctrl+C"
    );
    assert!(app.profiles.card.is_some(), "the card stays open");
    assert!(
        crate::timeline::selection::copied_selection(&app).is_none(),
        "one thing is selected at a time"
    );
}

#[test]
fn a_full_profiles_plain_name_selects_and_a_styled_one_doesnt() {
    let (mut app, _folder) = preview();
    let _ = app.open_card(riley(&app), Point::new(400.0, 200.0));
    let _ = app.update(Message::Profile(profile::Event::Enlarge(None, false)));
    assert!(app.client.state().profile.as_ref().expect("open").large);
    let name = text_bounds(&app, "Riley");
    let (copied, _) = select_and_copy(&mut app, name);
    assert_eq!(copied, ["Riley"]);
    change(&mut app, |state| {
        state
            .profile
            .as_mut()
            .map(Arc::make_mut)
            .expect("the full profile")
            .profile
            .style = Some(Arc::new(yapfast_core::chat::NameStyle::new(
            1,
            0,
            &[0xff0000],
        )));
    });
    // In its style the name is a picture: the same drag selects nothing.
    let (copied, status) = select_and_copy(&mut app, name);
    assert!(copied.is_empty(), "{copied:?}");
    assert_eq!(status, iced::event::Status::Ignored);
}

/// Gives the open server `count` more members online, "Member 0" on.
fn crowd(app: &mut App, count: usize) {
    change(app, |state| {
        for members in state.members.iter_mut().flatten() {
            let members = Arc::make_mut(members);
            let first = members[0].clone();
            for at in 0..count {
                let mut member = first.clone();
                member.id = format!("crowd-{at}");
                member.name = format!("Member {at}");
                members.push(member);
            }
        }
    });
    app.show_roster(false);
}

#[test]
fn a_discord_list_is_sized_to_its_full_count_and_tells_its_rows_in_view() {
    use crate::looks::MemberLine;
    use yapfast_core::chat::{Command, DiscordCommand, MemberRows};

    let (mut app, _folder) = preview();
    let room = discord::room_id("10", "20");
    // A server of 1,000 online, Discord's first range of them sent.
    change(&mut app, |state| {
        let mut channel = (*state.rooms[0]).clone();
        channel.id.clone_from(&room);
        state.rooms.push(Arc::new(channel));
        state.selected = Some(room.clone());
        let Some(Ok(members)) = &state.members else {
            panic!("the preview lists members");
        };
        let first = members[0].clone();
        let members: Vec<_> = (0..99)
            .map(|at| {
                let mut member = first.clone();
                member.id = format!("crowd-{at}");
                member.name = format!("Member {at}");
                member.group = Some("Online — 1000".into());
                member
            })
            .collect();
        state.members = Some(Ok(Arc::new(members)));
        state.member_rows = Some(Arc::new(MemberRows {
            total: 1001,
            headings: vec![(0, "Online — 1000".into(), None)],
            members: (1..100).collect(),
        }));
    });
    app.show_roster(false);
    assert_eq!(app.roster.lines.len(), 1001, "a line for every row");
    assert!(matches!(app.roster.lines[99], MemberLine::Member(_)));
    assert!(matches!(app.roster.lines[100], MemberLine::Placeholder));
    let told = |app: &App| {
        app.client
            .sent
            .iter()
            .rev()
            .find_map(|command| match command {
                Command::Discord(DiscordCommand::MemberRows {
                    room: on,
                    first,
                    last,
                }) if *on == room => Some((*first, *last)),
                _ => None,
            })
    };
    assert_eq!(
        told(&app).map(|(first, _)| first),
        Some(0),
        "shown, its top is told"
    );

    // Scrolled to the end, the rows there are told once scrolling stops,
    // as Discord's client tells them.
    app.client.sent.clear();
    let (width, height) = (app.shell.frame.width, app.shell.frame.height);
    interact(&mut app, |ui| {
        ui.point_at(Point::new(width - 100.0, height / 2.0));
        ui.simulate(crate::widgets::swipe(-100_000.0));
    });
    assert!(
        app.roster.scroll.offset > 40_000.0,
        "the list scrolls past what came"
    );
    assert_eq!(told(&app), None, "not while it scrolls");
    let due = app.roster.rows_due;
    let _ = app.update(Message::Members(crate::members::Event::RowsDue(due)));
    let (first, last) = told(&app).expect("the rows in view");
    assert_eq!(last, 1000);
    assert!(first > 900 && first < last);
    // A report that came before another tells nothing.
    app.client.sent.clear();
    let _ = app.update(Message::Members(crate::members::Event::RowsDue(due - 1)));
    assert_eq!(told(&app), None);
}

/// The names of the member lines whose pictures are asked for.
fn names_shown(app: &App) -> Vec<String> {
    crate::members::lines_shown(app)
        .into_iter()
        .filter_map(|line| match line {
            crate::looks::MemberLine::Member(look) => Some(look.name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_member_grid_asks_for_the_pictures_of_the_tiles_it_builds() {
    let (mut app, _folder) = super::themed(
        serde_json::json!({
            "layout": { "members_style": "grid", "grid": { "columns": 3, "size": 50 } }
        }),
        &[],
    );
    crowd(&mut app, 150);
    app.roster.scroll = crate::sync::Scroll {
        offset: 1500.0,
        height: 600.0,
    };
    let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let mut built = Vec::new();
    let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
        if let iced_test::selector::Candidate::Text { content, .. } = candidate
            && content.starts_with("Member ")
        {
            built.push(content.to_owned());
        }
        None::<()>
    });
    drop(ui);
    // Asked for at the room the grid was laid out in.
    let shown = names_shown(&app);
    assert!(!built.is_empty(), "the grid builds tiles down the list");
    for name in &built {
        assert!(
            shown.contains(name),
            "{name}'s tile is built, so their picture is asked for ({shown:?})"
        );
    }
}

#[test]
fn a_collapsed_strip_builds_and_asks_for_only_the_faces_near_its_view() {
    let (mut app, _folder) = super::themed(
        serde_json::json!({ "layout": { "members": "collapsed" } }),
        &[],
    );
    crowd(&mut app, 120);
    app.roster.strip = crate::sync::Scroll {
        offset: 1200.0,
        height: 600.0,
    };
    let shown = names_shown(&app);
    assert!(shown.iter().any(|name| name == "Member 30"), "{shown:?}");
    assert!(!shown.iter().any(|name| name == "Member 0"), "{shown:?}");
    assert!(shown.len() < 40, "a screen's worth, not every member");
}

/// Keeps the open server's first `count` members.
fn keep_members(app: &mut App, count: usize) {
    change(app, |state| {
        for members in state.members.iter_mut().flatten() {
            Arc::make_mut(members).truncate(count);
        }
    });
    app.show_roster(false);
}

/// The member texts the window builds.
fn members_built(app: &App) -> Vec<String> {
    let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let mut built = Vec::new();
    let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
        if let iced_test::selector::Candidate::Text { content, .. } = candidate
            && content.starts_with("Member ")
        {
            built.push(content.to_owned());
        }
        None::<()>
    });
    built
}

#[test]
fn a_member_list_left_far_down_shows_a_shorter_one_whole() {
    let (mut app, _folder) = super::preview();
    // Far down a big server's list, then a conversation with few members
    // (a group DM): the list that fits never reports where it is.
    crowd(&mut app, 150);
    app.roster.scroll = crate::sync::Scroll {
        offset: 4000.0,
        height: 600.0,
    };
    assert!(!members_built(&app).iter().any(|name| name == "Member 0"));
    keep_members(&mut app, 4);
    let kept: Vec<String> = app
        .roster
        .lines
        .iter()
        .filter_map(|line| match line {
            crate::looks::MemberLine::Member(look) => Some(look.name.clone()),
            _ => None,
        })
        .collect();
    assert!(!kept.is_empty());
    let shown = names_shown(&app);
    for name in &kept {
        assert!(shown.contains(name), "{name} shows ({shown:?})");
    }
    crowd(&mut app, 1);
    app.roster.scroll = crate::sync::Scroll {
        offset: 4000.0,
        height: 600.0,
    };
    assert!(
        members_built(&app).iter().any(|name| name == "Member 0"),
        "the short list's rows are built"
    );
}

#[test]
fn a_member_grid_left_far_down_shows_a_shorter_one_whole() {
    let (mut app, _folder) = super::themed(
        serde_json::json!({
            "layout": { "members_style": "grid", "grid": { "columns": 3, "size": 50 } }
        }),
        &[],
    );
    crowd(&mut app, 150);
    app.roster.scroll = crate::sync::Scroll {
        offset: 4000.0,
        height: 600.0,
    };
    keep_members(&mut app, 3);
    crowd(&mut app, 1);
    assert!(names_shown(&app).iter().any(|name| name == "Member 0"));
    assert!(members_built(&app).iter().any(|name| name == "Member 0"));
}

#[test]
fn a_member_card_opens_beside_their_row_in_a_shorter_list_left_far_down() {
    let (mut app, _folder) = super::preview();
    crowd(&mut app, 150);
    app.roster.scroll = crate::sync::Scroll {
        offset: 4000.0,
        height: 600.0,
    };
    keep_members(&mut app, 4);
    let id = app
        .roster
        .lines
        .iter()
        .find_map(|line| match line {
            crate::looks::MemberLine::Member(look) => Some(look.id.clone()),
            _ => None,
        })
        .expect("a member");
    let _ = crate::members::open_member(&mut app, &id);
    let left_down = app.profiles.card.as_ref().expect("the card").at;
    // The list that fits sits at its top, whatever offset it last reported.
    app.roster.scroll.offset = 0.0;
    let _ = crate::members::open_member(&mut app, &id);
    assert_eq!(app.profiles.card.as_ref().expect("the card").at, left_down);
}

#[test]
fn a_collapsed_strip_that_fits_shows_every_face_however_it_was_left() {
    let (mut app, _folder) = super::themed(
        serde_json::json!({ "layout": { "members": "collapsed" } }),
        &[],
    );
    // Left far down a big server's strip, then a server whose faces fit:
    // a strip that fits never reports where it is.
    crowd(&mut app, 120);
    app.roster.strip = crate::sync::Scroll {
        offset: 2000.0,
        height: 600.0,
    };
    keep_members(&mut app, 8);
    assert_eq!(names_shown(&app).len(), 8, "every face, from the top");
    // Started 600 px tall, then made taller with 25 faces that fit.
    app.roster.strip = crate::sync::Scroll {
        offset: 0.0,
        height: 600.0,
    };
    crowd(&mut app, 17);
    assert!(names_shown(&app).len() < 25);
    let _ = app.update(Message::Members(crate::members::Event::StripSized(
        iced::Size::new(56.0, 1400.0),
    )));
    assert_eq!(
        names_shown(&app).len(),
        25,
        "the strip's laid-out height counts"
    );
}

#[test]
fn a_theme_cuts_peoples_names_only_once_let() {
    let face = |name: &str| {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/fonts/display-names")
                .join(name),
        )
        .expect("a face")
    };
    let (first, second) = (face("DisplayName-8Bit.ttf"), face("DisplayName-Modern.ttf"));
    let (mut app, _folder) = super::themed(
        serde_json::json!({
            "type": { "names": { "style": "ransom", "fonts": ["a.ttf", "b.ttf"],
                "papers": [["#ffffff", "#000000"]] } }
        }),
        &[("a.ttf", &first), ("b.ttf", &second)],
    );
    assert!(
        app.themes.ransom(&app.theme.id).is_some(),
        "the theme cuts names"
    );
    assert!(!crate::theme_chrome::cuts_names(app.ctx()), "not until let");
    let id = app.theme.id.clone();
    app.layout.theme_content.insert(id);
    assert!(crate::theme_chrome::cuts_names(app.ctx()));
}

#[test]
fn a_composer_key_is_kept_no_bigger_than_its_drawn_at() {
    use yapfast_core::themes::package::art::KeySlot;
    let mut png = Vec::new();
    image::RgbaImage::new(1024, 1024)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a key picture");
    let (app, _folder) = super::themed(
        serde_json::json!({
            "art": { "keys": {
                "gif": { "image": "key.png" },
                "emoji": { "image": "key.png", "pressed": "key.png", "size": [40, 30] }
            } }
        }),
        &[("key.png", &png)],
    );
    let kept = |handle: &iced::advanced::image::Handle| match handle {
        iced::advanced::image::Handle::Rgba { width, height, .. } => (*width, *height),
        _ => panic!("decoded"),
    };
    let gif = app
        .themes
        .composer_key(&app.theme.id, KeySlot::Gif)
        .expect("the GIF key");
    // No size: half its picture, at most the largest key, kept at 2x.
    assert_eq!((gif.size.width, gif.size.height), (96.0, 96.0));
    assert_eq!(kept(&gif.up), (192, 192));
    let emoji = app
        .themes
        .composer_key(&app.theme.id, KeySlot::Emoji)
        .expect("the emoji key");
    assert!(kept(&emoji.up).0 <= 80 && kept(&emoji.up).1 <= 60);
    assert!(kept(emoji.down.as_ref().expect("pressed")).1 <= 60);
    assert!(
        app.themes
            .composer_key(&app.theme.id, KeySlot::Sticker)
            .is_none()
    );
}

/// Every display name style draws a name that can be seen, on a light
/// profile and a dark one, in each font Discord has and in fonts and
/// effects Yapfast doesn't know: one person's own card showed no name.
/// `YAPFAST_NAME_SHEET=file.ppm` also writes them all out, to look at.
#[test]
fn every_name_style_draws_a_name_that_shows() {
    use yapfast_core::chat::NameStyle;
    let (_app, _folder) = preview();
    let name = "Lyric x7o6 ✦";
    let colors: [&[u32]; 3] = [&[0xffffff], &[0x1e1f22], &[0xff66cc, 0x66ccff]];
    let mut rows: Vec<(u32, u32, Vec<u8>)> = Vec::new();
    let mut missing = Vec::new();
    for dark in [false, true] {
        let ground: u32 = if dark { 0x121214 } else { 0xfbfbfb };
        for font in [
            0u8, 1, 3, 4, 6, 7, 8, 10, 11, 12, 13, 14, 15, 16, 17, 18, 99,
        ] {
            for effect in 0u8..=9 {
                for colors in colors {
                    let style = NameStyle::new(font, effect, colors);
                    let look = crate::looks::name_look(Some(&style), name, false, dark)
                        .expect("a style with colours");
                    let _ = crate::fonts::style_font(look.font(), 700);
                    let mut system = iced::advanced::graphics::text::font_system()
                        .write()
                        .expect("font system");
                    let picture = crate::paint::styled_name(system.raw(), name, &look, 20.0, 700);
                    drop(system);
                    let canvas = picture.canvas;
                    // Over the ground, how many pixels stand out from it.
                    let [gr, gg, gb] = [(ground >> 16) & 255, (ground >> 8) & 255, ground & 255];
                    let mut over = Vec::with_capacity(canvas.pixels.len());
                    let mut seen = 0;
                    for pixel in canvas.pixels.as_chunks::<4>().0 {
                        let a = u32::from(pixel[3]);
                        let mix = |c: u8, g: u32| (u32::from(c) * a + g * (255 - a)) / 255;
                        let (r, g, b) = (mix(pixel[0], gr), mix(pixel[1], gg), mix(pixel[2], gb));
                        let far = r.abs_diff(gr) + g.abs_diff(gg) + b.abs_diff(gb);
                        seen += usize::from(far > 120);
                        over.extend_from_slice(&[r as u8, g as u8, b as u8, 255]);
                    }
                    if seen < 40 {
                        missing.push((dark, font, effect, colors.to_vec(), seen));
                    }
                    rows.push((canvas.width, canvas.height, over));
                }
            }
        }
    }
    // A PPM picture, rows one under another on the first row's ground.
    if let Ok(path) = std::env::var("YAPFAST_NAME_SHEET") {
        let width = rows.iter().map(|row| row.0).max().unwrap_or(1);
        let height: u32 = rows.iter().map(|row| row.1).sum();
        let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
        for (w, h, pixels) in &rows {
            for y in 0..*h {
                for x in 0..width {
                    let at = ((y * w + x.min(w - 1)) * 4) as usize;
                    out.extend_from_slice(&pixels[at..at + 3]);
                }
            }
        }
        std::fs::write(path, out).expect("sheet");
    }
    assert!(missing.is_empty(), "names that don't show: {missing:?}");
}

/// A card seen 2026-11-22: a light profile theme in the dark
/// app, and a white display name style. The style takes the card's
/// light ground, so the name is drawn dark enough to read; before, it
/// was made for the app's dark ground and drawn white on white.
#[test]
fn a_styled_name_on_a_light_profile_theme_reads_on_it() {
    use yapfast_core::chat::{NameStyle, Profile};
    let (mut app, _folder) = preview();
    let style = Arc::new(NameStyle::new(10, 1, &[0xffffff]));
    change(&mut app, |state| {
        state.discord_user = Some("42".into());
        state.account_profile = Some(Arc::new(Profile {
            id: "42".into(),
            name: "Lyric".into(),
            handle: "x7o6".into(),
            style: Some(style.clone()),
            theme: Some([0xf4e9ff, 0xffffff]),
            ..Default::default()
        }));
    });
    let theme = app.ctx().look.theme;
    assert!(theme.dark, "the preview's app theme is dark");
    let light_card = Some([0xf4e9ff, 0xffffff]);
    assert!(!crate::profile::body::name_on_dark(theme, light_card));
    assert!(crate::profile::body::name_on_dark(theme, None));
    assert!(crate::profile::body::name_on_dark(
        theme,
        Some([0x101018, 0x202030])
    ));
    let on_card = crate::looks::name_look(Some(&style), "Lyric", false, false).expect("styled");
    let [r, g, b] = [
        on_card.main >> 16,
        (on_card.main >> 8) & 255,
        on_card.main & 255,
    ];
    assert!(
        r + g + b < 3 * 0xa0,
        "white is darkened to read on the light card: {:06x}",
        on_card.main
    );
    // The card itself opens with its name drawn.
    let _ = app.update(Message::Status(crate::status::Event::Toggle));
    assert!(app.profiles.account.is_some());
}

/// Someone in a voice channel wears their server tag beside their name,
/// as their member row does, and only while server tags show.
#[test]
fn someone_in_voice_wears_their_server_tag() {
    use yapfast_core::chat::{NameStyle, ServerTag, VoicePerson};
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let party = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "party-voice")
            .expect("the preview's Party");
        Arc::make_mut(party).people = vec![VoicePerson {
            id: "riley".into(),
            name: "Riley".into(),
            style: Some(Arc::new(NameStyle::new(3, 2, &[0xff00ff]))),
            tag: Some(ServerTag {
                text: "GUYS".into(),
                badge: None,
                guild: None,
            }),
            ..Default::default()
        }];
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server("coop".into())));
    let _ = app.sync();
    assert!(shows(&app, "Riley"), "Riley under Party");
    assert!(shows(&app, "GUYS"), "with her server tag");
}

/// A status of emoji alone shows big, on a profile's bubble and in the
/// account popover; words, or emoji among words, keep their size.
#[test]
fn a_status_of_emoji_alone_is_big() {
    use crate::looks::Status;
    let alone = |words: &str, emoji: Option<&str>| {
        crate::profile::body::emoji_alone(&Status {
            words: words.into(),
            emoji: emoji.map(str::to_owned),
            ..Status::default()
        })
    };
    assert!(alone("🍵", None));
    assert!(alone("🍵 ✨", None));
    assert!(alone("", Some("https://cdn.discordapp.com/emojis/1.png")));
    assert!(!alone("tea 🍵", None));
    assert!(!alone("brb", None));
    assert!(!alone(
        "brb",
        Some("https://cdn.discordapp.com/emojis/1.png")
    ));
    assert!(!alone("", None));
}

#[test]
fn a_nitro_avatar_in_the_member_list_plays_only_while_its_row_is_pointed_at() {
    let (mut app, _folder) = preview();
    let still = "https://cdn.discordapp.com/avatars/3/a_riley.png?size=128";
    let gif = "https://cdn.discordapp.com/avatars/3/a_riley.gif?size=128";
    let party = super::animated_emoji();
    let mut riley = String::new();
    change(&mut app, |state| {
        for members in state.members.iter_mut().flatten() {
            for member in Arc::make_mut(members).iter_mut() {
                if member.name == "Riley" {
                    member.avatar = Some(still.into());
                    riley = member.id.clone();
                }
            }
        }
        state.pictures.insert(gif.into(), party.clone());
    });
    app.show_roster(false);
    app.layout.prefs.animate = crate::layout::Animate::Always;
    let plays = |app: &App| {
        super::redraw(app);
        let at = Arc::as_ptr(&party) as usize;
        app.win
            .pictures
            .players
            .keys()
            .iter()
            .any(|key| key.0 == at)
    };
    let wanted = |app: &App| app.pictures_shown(false).iter().any(|url| url == gif);
    assert!(
        !wanted(&app) && !plays(&app),
        "held still and not asked for"
    );
    let _ = app.update(Message::Members(crate::members::Event::Point(
        riley.clone(),
        true,
    )));
    assert!(wanted(&app), "asked for while pointed at");
    assert!(plays(&app), "playing while pointed at");
    // Animate's Never holds it still, and nothing asks for it.
    app.layout.prefs.animate = crate::layout::Animate::Never;
    assert!(!wanted(&app) && !plays(&app));
    app.layout.prefs.animate = crate::layout::Animate::Always;
    let _ = app.update(Message::Members(crate::members::Event::Point(riley, false)));
    assert!(!wanted(&app), "let go once the pointer leaves");
    assert!(!plays(&app), "and its player with it");
}
