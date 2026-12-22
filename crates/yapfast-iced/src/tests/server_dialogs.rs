//! The dialogs a server's and a channel's menus open: the invite link with
//! how long it lasts, making and deleting channels, leaving a server or
//! group in red, and Join a Server, which a clicked invite link opens too.

use std::sync::Arc;

use iced::{
    Point,
    keyboard::{Key, key},
    widget::Id,
};
use yapfast_core::{
    application::{ChannelAsk, ChannelDialog, InviteDialog, JoinDialog},
    chat::{ChannelKind, ChannelSettings, Event, InvitePreview},
    yapfast_discord::{
        ready::permission,
        service::{Conversation, Snapshot, Status},
    },
};

use iced_test::simulator::click;

use super::{change, interact, last, server::discord_server, shows};
use crate::app::{App, Message};

const SERVER: &str = "discord:10";

fn press(app: &mut App, named: key::Named) {
    let _ = app.update(Message::Key(Key::Named(named), Default::default()));
}

/// The menu of `place`, and `row` chosen from it.
fn choose(app: &mut App, place: &str, header: bool, row: &str) {
    let _ = crate::place_menus::open_place_menu(app, place, Point::new(120.0, 100.0), header);
    interact(app, |ui| {
        ui.click(row).unwrap_or_else(|_| panic!("{row}"));
    });
}

#[test]
fn the_invite_dialog_shows_its_link_and_how_long_it_lasts() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    let invite = InviteDialog {
        server: "Test".into(),
        room: "discord:10:14".into(),
        channel: "Lounge".into(),
        voice: true,
        max_age: 43_200,
        max_uses: 25,
        link: None,
        making: true,
        error: None,
    };
    let show =
        |app: &mut App, invite: InviteDialog| change(app, |state| state.invite = Some(invite));
    show(&mut app, invite.clone());
    for words in [
        "Invite friends to Test",
        "They'll land in Lounge.",
        "Making a link...",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "This link"), "no note before the link");

    // Its choices start from the link's, and others chosen stay while the
    // dialog is open.
    interact(&mut app, |ui| {
        ui.click("Never").expect("Never");
        ui.click("100").expect("100");
    });
    show(
        &mut app,
        InviteDialog {
            link: Some("https://discord.gg/abc".into()),
            making: false,
            ..invite.clone()
        },
    );
    assert!(shows(&app, "https://discord.gg/abc"));
    assert!(shows(
        &app,
        "This link expires in 12 hours and works 25 times."
    ));
    interact(&mut app, |ui| {
        ui.click("Generate a new link")
            .expect("Generate a new link");
    });
    let asked = app.client.state().invite.clone().expect("open");
    assert_eq!((asked.max_age, asked.max_uses), (0, 100), "{asked:?}");

    show(
        &mut app,
        InviteDialog {
            max_age: 0,
            max_uses: 1,
            channel: "general".into(),
            voice: false,
            link: Some("https://discord.gg/abc".into()),
            making: false,
            ..invite
        },
    );
    assert!(shows(&app, "This link never expires and works once."));
    assert!(shows(&app, "They'll land in #general."));
    interact(&mut app, |ui| {
        ui.click("Copy").expect("Copy");
    });
    assert!(shows(&app, "Copied"));
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().invite.is_none());
    assert!(!shows(&app, "Invite friends to Test"));
}

#[test]
fn channel_menus_and_their_dialog_make_change_and_delete_channels() {
    let (mut app, _folder) = discord_server(permission::MANAGE_CHANNELS, |_, _| {});
    choose(&mut app, SERVER, true, "Create channel");
    for words in ["Create channel", "In Test", "CHANNEL TYPE", "CHANNEL NAME"] {
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click(Id::new("channel-name")).expect("the name's field");
        ui.typewrite("plans");
        ui.click("Voice").expect("Voice");
    });
    assert!(shows(&app, "plans"));
    // The last "Create channel" is the button, after the title.
    interact(&mut app, |ui| {
        let button = last(ui, "Create channel");
        ui.point_at(button);
        ui.simulate(click());
    });
    let dialog = app.client.state().channel_dialog.clone().expect("open");
    assert!(dialog.saving || dialog.error.is_some(), "{dialog:?}");
    assert_eq!(dialog.kind, ChannelKind::Voice);
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().channel_dialog.is_none());

    // A category's is named, without the kinds.
    choose(&mut app, SERVER, true, "Create category");
    assert!(shows(&app, "CATEGORY NAME") && !shows(&app, "CHANNEL TYPE"));
    press(&mut app, key::Named::Escape);

    // A copy starts from its channel's name.
    choose(&mut app, "discord:10:11", false, "Duplicate channel");
    assert!(shows(
        &app,
        "A copy of #general, with its settings and permissions, in the same category."
    ));
    press(&mut app, key::Named::Escape);

    change(&mut app, |state| {
        state.channel_dialog = Some(ChannelDialog {
            ask: ChannelAsk::Delete("discord:10:4".into()),
            server: SERVER.into(),
            server_name: "Test".into(),
            name: "Talk".into(),
            kind: ChannelKind::Category,
            settings: Some(ChannelSettings::default()),
            saving: false,
            error: None,
        });
    });
    assert!(shows(
        &app,
        "Are you sure you want to delete Talk? This cannot be undone."
    ));
    assert!(shows(&app, "Delete category") && !shows(&app, "CATEGORY NAME"));
    // Enter deletes it, as the button does.
    press(&mut app, key::Named::Enter);
    let dialog = app.client.state().channel_dialog.clone().expect("open");
    assert!(dialog.saving || dialog.error.is_some(), "{dialog:?}");
}

#[test]
fn leaving_a_server_asks_first_in_red() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    choose(&mut app, SERVER, false, "Leave server");
    for words in [
        "Leave 'Test'",
        "Are you sure you want to leave Test? You won't be able to rejoin this server unless you are re-invited.",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "Leave without notifying other members"));
    interact(&mut app, |ui| {
        ui.click("Leave server").expect("Leave server");
    });
    let leave = app.client.state().leave.clone().expect("open");
    assert!(leave.leaving || leave.error.is_some(), "{leave:?}");
    let _ = app.update(Message::ServerDialog(
        crate::server_dialogs::Event::CloseLeave,
    ));
    assert!(app.client.state().leave.is_none());
    assert!(!shows(&app, "Leave 'Test'"));
}

#[test]
fn leaving_a_group_dm_asks_first_and_offers_to_tell_no_one() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    app.client.apply(Event::Discord(Arc::new(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        conversations: vec![Arc::new(Conversation {
            id: "31".into(),
            name: "Hikers".into(),
            group: true,
            people: 3,
            ..Default::default()
        })],
        ..Default::default()
    })));
    let _ = app.sync();
    choose(&mut app, "discord:@me:31", false, "Leave group");
    for words in [
        "Leave 'Hikers'",
        "Are you sure you want to leave Hikers? You won't be able to rejoin this group unless you are re-invited.",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click("Leave without notifying other members")
            .expect("the tick");
    });
    assert!(app.client.state().leave.as_ref().expect("open").silent);
    press(&mut app, key::Named::Enter);
    let leave = app.client.state().leave.clone().expect("open");
    assert!(
        leave.silent && (leave.leaving || leave.error.is_some()),
        "{leave:?}"
    );
}

/// A Discord group DM, Hikers, with a name of its own or not.
fn hikers(app: &mut App, named: bool) {
    app.client.apply(Event::Discord(Arc::new(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        conversations: vec![Arc::new(Conversation {
            id: "31".into(),
            name: "Hikers".into(),
            group: true,
            named,
            people: 3,
            ..Default::default()
        })],
        ..Default::default()
    })));
    let _ = app.sync();
}

#[test]
fn edit_group_opens_from_the_groups_menu_as_discords_dialog() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    hikers(&mut app, false);
    choose(&mut app, "discord:@me:31", false, "Edit group");
    for words in ["Edit Group", "Cancel", "Save"] {
        assert!(shows(&app, words), "{words}");
    }
    // No icon to remove, and the field starts empty with the members'
    // names suggested, as Discord's has it.
    assert!(!shows(&app, "Remove Icon"));
    let edit = app.client.state().group_edit.clone().expect("open");
    assert_eq!(
        (edit.name.as_str(), edit.placeholder.as_str()),
        ("", "Hikers")
    );

    // Save waits for a change.
    interact(&mut app, |ui| {
        ui.click("Save").expect("Save");
    });
    assert!(!app.client.state().group_edit.as_ref().expect("open").saving);
    interact(&mut app, |ui| {
        ui.click(Id::new("group-edit-name"))
            .expect("the name's field");
        ui.typewrite("Trail crew");
    });
    assert_eq!(
        app.client.state().group_edit.as_ref().expect("open").name,
        "Trail crew"
    );

    // Closing with the change unsaved asks first, over the dialog.
    press(&mut app, key::Named::Escape);
    for words in [
        "Discard unsaved changes?",
        "You have unsaved changes. Are you sure you want to discard them?",
        "Keep Editing",
        "Discard",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click("Keep Editing").expect("Keep Editing");
    });
    assert!(!shows(&app, "Discard unsaved changes?"));
    assert_eq!(
        app.client
            .state()
            .group_edit
            .as_ref()
            .expect("still open")
            .name,
        "Trail crew"
    );

    // Enter saves it.
    press(&mut app, key::Named::Enter);
    let edit = app.client.state().group_edit.clone().expect("open");
    assert!(edit.saving || edit.error.is_some(), "{edit:?}");
}

#[test]
fn discarding_edit_groups_changes_closes_it() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    hikers(&mut app, true);
    choose(&mut app, "discord:@me:31", false, "Edit group");
    // A name of its own starts in the field.
    assert_eq!(
        app.client.state().group_edit.as_ref().expect("open").name,
        "Hikers"
    );
    // Unchanged, Cancel closes at once.
    interact(&mut app, |ui| {
        ui.click("Cancel").expect("Cancel");
    });
    assert!(app.client.state().group_edit.is_none());
    assert!(!shows(&app, "Edit Group"));

    choose(&mut app, "discord:@me:31", false, "Edit group");
    let _ = app.update(Message::ServerDialog(
        crate::server_dialogs::Event::GroupName(String::new()),
    ));
    interact(&mut app, |ui| {
        ui.click("Cancel").expect("Cancel");
    });
    assert!(shows(&app, "Discard unsaved changes?"));
    interact(&mut app, |ui| {
        ui.click("Discard").expect("Discard");
    });
    assert!(app.client.state().group_edit.is_none());
    assert!(!shows(&app, "Discard unsaved changes?"));
    assert!(!shows(&app, "Edit Group"));
}

#[test]
fn join_a_server_shows_the_invites_server_and_a_link_opens_it() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    // A clicked invite link opens the dialog rather than the browser.
    let _ = crate::links::follow_link(&mut app, "https://discord.gg/abc", Point::new(400.0, 300.0));
    let join = app.client.state().join.clone().expect("open");
    assert!(join.from_link && join.resolving);
    assert_eq!(join.code.as_deref(), Some("abc"));
    assert!(shows(&app, "You've been invited to join a server"));
    assert!(shows(&app, "Looking up the invite..."));
    assert!(!shows(&app, "INVITE LINK"), "no field for a clicked link");
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().join.is_none());

    // The rail's button opens it with the field, which takes the keys.
    let _ = app.update(Message::Rail(crate::rail::Event::Join));
    assert!(shows(&app, "Join a Server") && shows(&app, "Find Invite"));
    interact(&mut app, |ui| {
        ui.click(Id::new("join-invite")).expect("the field");
        ui.typewrite("abc");
    });
    change(&mut app, |state| {
        state.join = Some(JoinDialog {
            code: Some("abc".into()),
            preview: Some(InvitePreview {
                code: "abc".into(),
                server: "discord:20".into(),
                name: "Builders".into(),
                icon: None,
                room: "discord:20:21".into(),
                channel: "general".into(),
                channel_type: 0,
                voice: false,
                members: Some(42),
                online: Some(7),
            }),
            ..Default::default()
        });
    });
    for words in [
        "Join a Server",
        "Builders",
        "7 online, 42 members",
        "Join in Browser",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    let _ = app.update(Message::ServerDialog(
        crate::server_dialogs::Event::JoinLink("other".into()),
    ));
    assert!(!shows(&app, "Builders"));
    interact(&mut app, |ui| {
        ui.click("Find Invite").expect("look up the edited invite");
    });
    let join = app.client.state().join.as_ref().expect("open");
    assert_eq!(join.code.as_deref(), Some("other"));
    assert!(!join.joining);

    change(&mut app, |state| {
        state.join = Some(JoinDialog {
            code: Some("abc".into()),
            preview: Some(InvitePreview {
                code: "abc".into(),
                server: "discord:20".into(),
                name: "Builders".into(),
                icon: None,
                room: "discord:20:21".into(),
                channel: "general".into(),
                channel_type: 0,
                voice: false,
                members: Some(42),
                online: Some(7),
            }),
            ..Default::default()
        });
    });
    interact(&mut app, |ui| {
        ui.click("Join in Browser").expect("Join in Browser");
    });
    assert!(app.client.state().join.is_none());
}

#[test]
fn browse_channels_opens_from_a_community_servers_list_and_searches() {
    use yapfast_core::application::{Action, Navigation};
    let (mut app, _folder) = super::server::discord_server(0, |server, _| {
        server.community = true;
        server.text_channels[0].topic = Some("Say **hi**".into());
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let _ = app.sync();
    interact(&mut app, |ui| {
        ui.click("Browse channels").expect("Browse channels");
    });
    assert!(app.client.state().browse.is_some());
    assert!(shows(&app, "Browse Channels"));
    // The topic as plain text, every channel's box ticked with none followed.
    assert!(shows(&app, "Say hi"));
    assert!(shows(&app, "Lounge"));
    interact(&mut app, |ui| {
        ui.click(iced::widget::Id::new(crate::browse_channels::FILTER))
            .expect("the search");
        ui.typewrite("lou");
    });
    assert_eq!(app.sidebar.browse_filter, "lou");
    assert!(!shows(&app, "Say hi"));
    assert!(shows(&app, "Join"));
}

#[test]
fn a_categorys_plus_makes_a_channel_in_it() {
    let (mut app, _folder) = discord_server(permission::MANAGE_CHANNELS, |_, _| {});
    let category = "discord:10:4";
    assert!(app.client.app.may_create_channel(category));
    let _ = app.update(Message::Side(crate::sidebar::Event::CreateIn(
        category.into(),
    )));
    let dialog = app.client.state().channel_dialog.clone().expect("open");
    assert_eq!(dialog.kind, ChannelKind::Text);
    assert!(shows(&app, "In Talk"));
}

#[test]
fn a_voice_channels_chat_opens_from_its_row_and_its_header_goes_back() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    let lounge = "discord:10:14";
    let _ = app.update(Message::Side(crate::sidebar::Event::OpenChat(
        lounge.into(),
    )));
    let state = app.client.state();
    assert_eq!(state.selected.as_deref(), Some(lounge));
    assert!(state.voice_chat, "its chat, not its call");
    assert_eq!(app.header.voice_chat, Some(true));
    assert!(!shows(&app, "Join voice"));
    let _ = app.update(Message::Side(crate::sidebar::Event::VoiceChat(false)));
    assert!(!app.client.state().voice_chat);
    assert_eq!(app.header.voice_chat, Some(false));
    assert!(shows(&app, "Join voice"), "the call's view again");
}

#[test]
fn browse_channels_join_joins_a_voice_channels_call() {
    use yapfast_core::application::{Action, Navigation};
    let (mut app, _folder) = discord_server(permission::CONNECT, |server, _| {
        server.community = true;
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    app.client.dispatch(Action::BrowseChannels);
    let _ = app.sync();
    assert!(app.client.state().browse.is_some());
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Join").expect("the Lounge's Join");
    });
    let joins = app.client.sent.iter().any(|command| {
        matches!(
            command,
            yapfast_core::chat::Command::Voice(yapfast_core::voice::Command::Join(room))
                if room == "discord:10:14"
        )
    });
    assert!(joins, "the Lounge's call joined");
}

#[test]
fn onboarding_screen_shows_questions_and_verification_banner_when_dismissed() {
    use yapfast_core::{
        application::{Action, Navigation},
        chat::{Event as ChatEvent, OnboardingData, OnboardingOption, OnboardingPrompt},
    };
    let (mut app, _folder) = discord_server(0, |server, marks| {
        server.community = true;
        server.onboarding = true;
        marks.onboarding_needed = true;
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    app.client.apply(ChatEvent::OnboardingLoaded {
        server: SERVER.into(),
        result: Ok(OnboardingData {
            prompts: vec![OnboardingPrompt {
                id: "p1".into(),
                title: "Which system do you use?".into(),
                single_select: false,
                required: false,
                in_onboarding: true,
                options: vec![
                    OnboardingOption {
                        id: "o1".into(),
                        title: "Windows".into(),
                        ..Default::default()
                    },
                    OnboardingOption {
                        id: "o2".into(),
                        title: "Linux".into(),
                        ..Default::default()
                    },
                ],
            }],
            responses: vec![],
            verification: None,
        }),
    });
    let _ = app.sync();
    assert!(shows(&app, "Which system do you use?"));
    assert!(shows(&app, "Windows"));
    assert!(shows(&app, "Linux"));

    interact(&mut app, |ui| {
        ui.click("Dismiss").expect("Dismiss button");
    });
    assert!(shows(&app, "Start"), "banner offers to resume onboarding");
}

/// Folder Settings: a Discord rail folder's name, its colour from Discord's
/// swatches and Delete folder, from the folder's menu to the command Discord
/// carries out and what its refusal shows.
#[test]
fn folder_settings_rename_recolour_and_take_a_folder_apart() {
    use yapfast_core::chat::{Command, DiscordCommand};

    const FOLDER: &str = "discord-folder:7";
    let (mut app, _folder) = discord_server(0, |_, _| {});
    let set_folder = |app: &mut App, name: Option<&str>, color| {
        change(app, |state| {
            state.discord_online = true;
            for server in &mut state.servers {
                std::sync::Arc::make_mut(server).folder = Some(yapfast_core::chat::ServerFolder {
                    id: FOLDER.into(),
                    name: name.map(Into::into),
                    color,
                });
            }
        });
    };
    let edits = |app: &mut App| -> Vec<(String, Option<String>, Option<u32>, bool)> {
        std::mem::take(&mut app.client.sent)
            .into_iter()
            .filter_map(|command| match command {
                Command::Discord(DiscordCommand::EditFolder {
                    folder,
                    name,
                    color,
                    delete,
                }) => Some((folder, name, color, delete)),
                _ => None,
            })
            .collect()
    };

    // The folder's menu opens Folder Settings on the folder's name and
    // colour.
    set_folder(&mut app, Some("Games"), Some(0x5865f2));
    choose(&mut app, FOLDER, false, "Folder settings");
    let dialog = app.client.state().folder_settings.clone().expect("open");
    assert_eq!(
        (dialog.name.as_str(), dialog.color),
        ("Games", Some(0x5865f2))
    );
    for words in [
        "Folder settings",
        "FOLDER NAME",
        "FOLDER COLOR",
        "Delete folder",
        "Cancel",
        "Done",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(shows(&app, "Games"), "the field holds its name");
    // Cancel closes it and saves nothing.
    interact(&mut app, |ui| {
        ui.click("Cancel").expect("Cancel");
    });
    assert!(app.client.state().folder_settings.is_none());
    assert!(!shows(&app, "FOLDER NAME"));
    assert!(edits(&mut app).is_empty());

    // A folder with no name or colour yet: typing its name and picking a
    // swatch, Done saves both to Discord in one command, and the dialog
    // waits on it.
    set_folder(&mut app, None, None);
    choose(&mut app, FOLDER, false, "Folder settings");
    assert!(!shows(&app, "Games"));
    interact(&mut app, |ui| {
        ui.click(Id::new("folder-name")).expect("the name's field");
        ui.typewrite("Play");
    });
    assert!(shows(&app, "Play"));
    let _ = app.update(Message::ServerDialog(
        crate::server_dialogs::Event::FolderColor(Some(0x1abc9c)),
    ));
    assert_eq!(
        app.client
            .state()
            .folder_settings
            .as_ref()
            .expect("open")
            .color,
        Some(0x1abc9c)
    );
    interact(&mut app, |ui| {
        ui.click("Done").expect("Done");
    });
    assert_eq!(
        edits(&mut app),
        [("7".into(), Some("Play".into()), Some(0x1abc9c), false)]
    );
    let dialog = app
        .client
        .state()
        .folder_settings
        .clone()
        .expect("still open");
    assert!(dialog.saving);
    // Escape doesn't close it while the save is under way; Discord's answer
    // does.
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().folder_settings.is_some());
    app.client.apply(Event::FolderSaved(Ok(())));
    let _ = app.sync();
    assert!(app.client.state().folder_settings.is_none());
    assert!(!shows(&app, "FOLDER NAME"));

    // If Discord refuses, the dialog stays open and says why; Enter tries
    // the save again.
    set_folder(&mut app, Some("Games"), Some(0x5865f2));
    choose(&mut app, FOLDER, false, "Folder settings");
    let _ = app.update(Message::ServerDialog(
        crate::server_dialogs::Event::FolderColor(Some(0xe74c3c)),
    ));
    press(&mut app, key::Named::Enter);
    assert_eq!(
        edits(&mut app),
        [("7".into(), Some("Games".into()), Some(0xe74c3c), false)]
    );
    app.client
        .apply(Event::FolderSaved(Err("Missing Access".into())));
    let _ = app.sync();
    assert!(shows(&app, "Missing Access"), "the dialog says why not");
    let dialog = app
        .client
        .state()
        .folder_settings
        .clone()
        .expect("stays open");
    assert!(!dialog.saving);

    // Delete folder takes it apart, asking Discord to leave its servers on
    // their own; its answer closes the dialog.
    interact(&mut app, |ui| {
        ui.click("Delete folder").expect("Delete folder");
    });
    assert_eq!(edits(&mut app), [("7".into(), None, None, true)]);
    app.client.apply(Event::FolderSaved(Ok(())));
    let _ = app.sync();
    assert!(app.client.state().folder_settings.is_none());
    assert!(!shows(&app, "FOLDER NAME"));
}

/// A colour another client picked that isn't one of Discord's swatches
/// stays chosen as a swatch of its own, and saving it again sends nothing.
#[test]
fn folder_settings_keeps_a_colour_of_another_client() {
    const FOLDER: &str = "discord-folder:7";
    let (mut app, _folder) = discord_server(0, |_, _| {});
    change(&mut app, |state| {
        state.discord_online = true;
        for server in &mut state.servers {
            std::sync::Arc::make_mut(server).folder = Some(yapfast_core::chat::ServerFolder {
                id: FOLDER.into(),
                name: Some("Games".into()),
                color: Some(0x123456),
            });
        }
    });
    choose(&mut app, FOLDER, false, "Folder settings");
    assert_eq!(
        app.client
            .state()
            .folder_settings
            .as_ref()
            .expect("open")
            .color,
        Some(0x123456)
    );
    // Done with nothing changed closes it, sending nothing.
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Done").expect("Done");
    });
    assert!(app.client.state().folder_settings.is_none());
    assert!(app.client.sent.is_empty(), "nothing to save, nothing sent");
}

/// The scheduled-event editor: making a new event with its place, name,
/// description and times, Discord's refusal kept in the editor, and
/// cancelling an event after a question.
#[test]
fn the_event_editor_makes_a_new_event_and_cancels_one() {
    use yapfast_core::{
        application::{Action, EventDialog},
        chat::{Command, DiscordCommand, Event as ChatEvent, EventKind, EventPreview},
        yapfast_discord::ready::permission,
    };
    let (mut app, _folder) =
        discord_server(permission::CREATE_EVENTS | permission::CONNECT, |_, _| {});
    app.client
        .dispatch(Action::OpenCreateEvent("discord:10".into()));
    let _ = app.sync();
    assert!(app.client.state().event_editor.is_some());
    for words in [
        "Create Event",
        "EVENT LOCATION",
        "Voice Channel",
        "Stage Channel",
        "Somewhere Else",
        "VOICE CHANNEL",
        "EVENT NAME",
        "START DATE AND TIME",
        "END DATE AND TIME (OPTIONAL)",
        "DESCRIPTION",
        "Cancel",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(
        shows(&app, "Lounge"),
        "the server's voice channel is offered"
    );
    assert!(
        !shows(&app, "LOCATION"),
        "no place field for a voice channel"
    );

    // Somewhere else asks where, and has no channel to pick.
    interact(&mut app, |ui| {
        ui.click("Somewhere Else").expect("Somewhere Else");
    });
    assert!(shows(&app, "LOCATION") && !shows(&app, "VOICE CHANNEL"));
    assert!(!shows(&app, "Lounge"));
    // Back to a voice channel: the Lounge is picked again.
    interact(&mut app, |ui| {
        ui.click("Voice Channel").expect("Voice Channel");
    });
    assert!(shows(&app, "VOICE CHANNEL") && shows(&app, "Lounge"));

    // Typing the name and the description, then Create Event with the times
    // the editor started with.
    interact(&mut app, |ui| {
        ui.click(Id::new("event-name")).expect("the name's field");
        ui.typewrite("Movie night");
        ui.click(Id::new("event-description"))
            .expect("the description's area");
        ui.typewrite("Bring snacks.");
    });
    let editor = app.client.state().event_editor.clone().expect("open");
    assert_eq!(
        (editor.name.as_str(), editor.description.as_str()),
        ("Movie night", "Bring snacks.")
    );
    app.client.sent.clear();
    interact(&mut app, |ui| {
        let button = last(ui, "Create Event");
        ui.point_at(button);
        ui.simulate(click());
    });
    let sent: Vec<_> = std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Discord(DiscordCommand::SaveEvent {
                guild,
                event,
                draft,
            }) => Some((guild, event, draft)),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 1);
    let (guild, event, draft) = &sent[0];
    assert_eq!((guild.as_str(), event.as_deref()), ("10", None));
    assert_eq!(
        (
            draft.name.as_str(),
            draft.description.as_deref(),
            draft.kind,
            draft.room.as_deref()
        ),
        (
            "Movie night",
            Some("Bring snacks."),
            EventKind::Voice,
            Some("discord:10:14")
        )
    );
    assert!(
        draft.starts_at.ends_with('Z')
            && draft
                .ends_at
                .as_deref()
                .is_some_and(|ends| ends.ends_with('Z'))
    );
    assert!(app.client.state().event_editor.as_ref().unwrap().saving);
    // Escape doesn't close the editor while the save is under way.
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().event_editor.is_some());

    // Discord's refusal shows in the editor, which stays open.
    app.client.apply(ChatEvent::EventSaved {
        event: None,
        result: Err("Couldn't save the event: Missing Permissions".into()),
    });
    let _ = app.sync();
    assert!(shows(&app, "Couldn't save the event: Missing Permissions"));
    let editor = app.client.state().event_editor.clone().expect("still open");
    assert!(!editor.saving && editor.error.is_some());

    // Closing it drops the new event.
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().event_editor.is_none());
    assert!(app.client.state().scheduled_event.is_none());

    // An event being changed: Cancel Event asks first; Escape keeps it;
    // pressing Cancel Event twice cancels it at Discord.
    let preview = EventPreview {
        event: "5".into(),
        guild: "10".into(),
        name: "Game night".into(),
        description: None,
        starts_at: 1_800_000_000,
        ends_at: None,
        room: Some("discord:10:14".into()),
        location: None,
        kind: EventKind::Voice,
        creator_id: Some("1".into()),
        creator: Some("Alice".into()),
        interested_count: Some(3),
        image: None,
        active: false,
        over: false,
        interested: false,
    };
    change(&mut app, |state| {
        state.scheduled_event = Some(EventDialog {
            event: Some("5".into()),
            preview: Some(preview),
            editable: true,
            ..Default::default()
        });
    });
    interact(&mut app, |ui| {
        ui.click("Edit Event").expect("Edit Event");
    });
    for words in ["Update Event", "Save Changes", "Game night", "Cancel Event"] {
        assert!(shows(&app, words), "{words}");
    }
    // The first press asks; Escape means Keep Event.
    interact(&mut app, |ui| {
        ui.click("Cancel Event").expect("Cancel Event");
    });
    assert!(shows(&app, "Are you sure you want to cancel this event?"));
    assert!(shows(&app, "Keep Event"));
    press(&mut app, key::Named::Escape);
    assert!(
        !app.client
            .state()
            .event_editor
            .as_ref()
            .expect("still open")
            .confirming_cancel
    );
    assert!(!shows(&app, "Are you sure you want to cancel this event?"));
    // Twice, the second one cancelling it at Discord.
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Cancel Event").expect("Cancel Event");
    });
    interact(&mut app, |ui| {
        ui.click("Cancel Event").expect("Cancel Event again");
    });
    let sent: Vec<_> = std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Discord(DiscordCommand::CancelEvent { guild, event }) => Some((guild, event)),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [("10".into(), "5".into())]);
    assert!(app.client.state().event_editor.as_ref().unwrap().saving);
    // Discord's answer closes the editor and its event's dialog.
    app.client.apply(ChatEvent::EventCanceled {
        event: "5".into(),
        result: Ok(()),
    });
    let _ = app.sync();
    assert!(app.client.state().event_editor.is_none());
    assert!(app.client.state().scheduled_event.is_none());
    assert!(!shows(&app, "Update Event"));
}
