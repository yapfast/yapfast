//! Folder Settings: a Discord rail folder's name, colour and Delete folder,
//! from its menu to the command Discord carries out.

use super::*;

/// A connected account whose rail has a folder, "Games" in Discord's
/// blurple holding two servers, and one more server on its own.
fn folded() -> Application {
    let mut app = connected();
    app.state.discord_online = true;
    let folder = chat::ServerFolder {
        id: "discord-folder:7".into(),
        name: Some("Games".into()),
        color: Some(0x5865f2),
    };
    let mut servers = owned(&app.state.servers);
    servers[0].discord = true;
    servers[0].folder = Some(folder.clone());
    for (id, name, folder) in [
        ("discord:20", "Bravo", Some(folder)),
        ("discord:30", "Charlie", None),
    ] {
        servers.push(ChatServer {
            id: id.into(),
            name: name.into(),
            channels: vec![],
            folder,
            ..servers[0].clone()
        });
    }
    app.apply(Event::Rooms(RoomIndex {
        rooms: owned(&app.state.rooms),
        servers,
    }));
    app
}

/// The [`DiscordCommand::EditFolder`] among `effects`, if one was sent:
/// the folder's Discord id, its name and colour, and whether it's taken
/// apart.
fn sent_folder(effects: Vec<Effect>) -> Option<(String, Option<String>, Option<u32>, bool)> {
    effects.into_iter().find_map(|effect| match effect {
        Effect::Backend(Command::Discord(DiscordCommand::EditFolder {
            folder,
            name,
            color,
            delete,
        })) => Some((folder, name, color, delete)),
        _ => None,
    })
}

#[test]
fn a_folders_menu_offers_folder_settings_while_discord_is_connected() {
    let mut app = folded();
    assert_eq!(
        app.menu_choices("discord-folder:7"),
        [MenuChoice::MarkRead, MenuChoice::FolderSettings]
    );
    // As with the rest of Discord's changes, without a connection there's
    // nothing to save to.
    app.state.discord_online = false;
    assert_eq!(app.menu_choices("discord-folder:7"), [MenuChoice::MarkRead]);
    assert!(
        app.dispatch(Action::OpenFolderSettings("discord-folder:7".into()))
            .is_empty()
    );
    assert!(app.state.folder_settings.is_none());
}

#[test]
fn folder_settings_rename_recolour_and_take_a_folder_apart() {
    let mut app = folded();
    // Folder Settings opens on the folder's name and colour as the rail has
    // them.
    app.dispatch(Action::OpenFolderSettings("discord-folder:7".into()));
    assert_eq!(
        app.state.folder_settings,
        Some(FolderSettings {
            folder: "discord-folder:7".into(),
            name: "Games".into(),
            color: Some(0x5865f2),
            saving: false,
            error: None,
        })
    );
    // Saving what didn't change closes it and sends nothing.
    assert!(app.dispatch(Action::SaveFolderSettings).is_empty());
    assert!(app.state.folder_settings.is_none());
    // A folder the rail doesn't have has nothing to open.
    app.dispatch(Action::OpenFolderSettings("discord-folder:99".into()));
    assert!(app.state.folder_settings.is_none());

    // A new name is trimmed and sent with the folder's Discord id; the
    // dialog waits on the save.
    app.dispatch(Action::OpenFolderSettings("discord-folder:7".into()));
    app.dispatch(Action::FolderSettingsName("  Play  ".into()));
    let sent = sent_folder(app.dispatch(Action::SaveFolderSettings));
    assert_eq!(
        sent,
        Some(("7".into(), Some("Play".into()), Some(0x5865f2), false))
    );
    let dialog = app.state.folder_settings.as_ref().expect("still open");
    assert!(dialog.saving && dialog.error.is_none());
    // While it waits, nothing typed, picked or pressed changes it.
    app.dispatch(Action::FolderSettingsName("Other".into()));
    app.dispatch(Action::FolderSettingsColor(None));
    app.dispatch(Action::CloseFolderSettings);
    assert!(app.dispatch(Action::DeleteFolder).is_empty());
    assert!(app.dispatch(Action::SaveFolderSettings).is_empty());
    assert_eq!(
        app.state.folder_settings.as_ref().expect("still open").name,
        "  Play  "
    );

    // Discord refusing puts the dialog back to editing, saying why.
    app.apply(Event::FolderSaved(Err("Missing Access".into())));
    let dialog = app.state.folder_settings.as_ref().expect("still open");
    assert_eq!(
        (dialog.saving, dialog.error.as_deref()),
        (false, Some("Missing Access"))
    );
    // Picking a colour clears the error, and saving sends it.
    app.dispatch(Action::FolderSettingsColor(Some(0x1abc9c)));
    assert!(
        app.state
            .folder_settings
            .as_ref()
            .expect("open")
            .error
            .is_none()
    );
    let sent = sent_folder(app.dispatch(Action::SaveFolderSettings));
    assert_eq!(
        sent,
        Some(("7".into(), Some("Play".into()), Some(0x1abc9c), false))
    );
    app.apply(Event::FolderSaved(Ok(())));
    assert!(app.state.folder_settings.is_none());

    // An empty name is no name, and no colour is Discord's default.
    app.dispatch(Action::OpenFolderSettings("discord-folder:7".into()));
    app.dispatch(Action::FolderSettingsName("   ".into()));
    app.dispatch(Action::FolderSettingsColor(None));
    let sent = sent_folder(app.dispatch(Action::SaveFolderSettings));
    assert_eq!(sent, Some(("7".into(), None, None, false)));
    app.apply(Event::FolderSaved(Ok(())));

    // A name is at most what Discord's folders take.
    app.dispatch(Action::OpenFolderSettings("discord-folder:7".into()));
    app.dispatch(Action::FolderSettingsName(
        "A".repeat(FOLDER_NAME_LIMIT + 20),
    ));
    assert_eq!(
        app.state
            .folder_settings
            .as_ref()
            .expect("open")
            .name
            .chars()
            .count(),
        FOLDER_NAME_LIMIT
    );
    // A longer one another client gave it stays, and can be cut down.
    let long = "B".repeat(FOLDER_NAME_LIMIT + 8);
    app.state.folder_settings.as_mut().expect("open").name = long.clone();
    app.dispatch(Action::FolderSettingsName(format!("{long}C")));
    assert_eq!(app.state.folder_settings.as_ref().expect("open").name, long);
    app.dispatch(Action::FolderSettingsName(long[1..].into()));
    assert_eq!(
        app.state.folder_settings.as_ref().expect("open").name,
        long[1..]
    );
    app.dispatch(Action::FolderSettingsName("Games".into()));

    // Delete folder takes it apart, leaving its servers where they are.
    let sent = sent_folder(app.dispatch(Action::DeleteFolder));
    assert_eq!(sent, Some(("7".into(), None, None, true)));
    assert!(app.state.folder_settings.as_ref().expect("open").saving);
    app.apply(Event::FolderSaved(Ok(())));
    assert!(app.state.folder_settings.is_none());

    // A refusal with no dialog open says so in a notice instead.
    app.apply(Event::FolderSaved(Err("Missing Access".into())));
    assert_eq!(
        app.state.notice.as_deref(),
        Some("Couldn't save your server folders: Missing Access")
    );
}

#[test]
fn folder_settings_hold_back_the_switcher_and_close_with_the_account() {
    let mut app = folded();
    assert!(!app.state.dialog_open());
    app.dispatch(Action::OpenFolderSettings("discord-folder:7".into()));
    assert!(app.state.dialog_open());
    // A save under way doesn't keep it open over the next account.
    app.dispatch(Action::DeleteFolder);
    app.apply(Event::DiscordUnlinked);
    assert!(app.state.folder_settings.is_none());
}
