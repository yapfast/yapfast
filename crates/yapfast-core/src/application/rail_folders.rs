//! Folder Settings: a Discord rail folder's name and colour, saved to the
//! account's server list as its settings keep it, and a folder taken apart.
//! What the dialog shows is [`AppState::folder_settings`]; saving sends
//! [`DiscordCommand::EditFolder`], and [`Event::FolderSaved`] closes the
//! dialog or shows why Discord refused.

use super::*;

/// The most characters Folder Settings takes for a folder's name, as in
/// Discord's client.
pub const FOLDER_NAME_LIMIT: usize = 32;

/// The colours Folder Settings offers, as Discord's: its default first,
/// then the role colours, bright and dark.
pub const FOLDER_COLORS: [u32; 21] = [
    0x5865f2, 0x1abc9c, 0x2ecc71, 0x3498db, 0x9b59b6, 0xe91e63, 0xf1c40f, 0xe67e22, 0xe74c3c,
    0x95a5a6, 0x607d8b, 0x11806a, 0x1f8b4c, 0x206694, 0x71368a, 0xad1457, 0xc27c0e, 0xa84300,
    0x992d22, 0x979c9f, 0x546e7a,
];

/// Folder Settings, from a rail folder's menu, while it's open: the folder,
/// by its rail id, the name and colour it's to have, whether a save is under
/// way and why the last one failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSettings {
    /// The folder's rail id, such as `discord-folder:7`.
    pub folder: String,
    /// The name typed for it; empty for none, and the rail names it by its
    /// servers.
    pub name: String,
    /// Its colour as RGB; none for Discord's default.
    pub color: Option<u32>,
    pub saving: bool,
    pub error: Option<String>,
}

impl Application {
    /// The Discord id of the rail folder `folder`, and the name and colour the
    /// rail knows it by; none when no listed server sits in it.
    fn folder_now(&self, folder: &str) -> Option<(String, String, Option<u32>)> {
        let known = self
            .state
            .servers
            .iter()
            .find_map(|server| server.folder.as_ref().filter(|known| known.id == folder))?;
        let id = discord::parse_folder(folder)?.to_owned();
        Some((id, known.name.clone().unwrap_or_default(), known.color))
    }

    /// Opens Folder Settings for a Discord rail folder, by its rail id, on
    /// the name and colour it has while Discord is connected.
    pub(super) fn open_folder_settings(&mut self, folder: String) -> Vec<Effect> {
        if self.state.preview || !self.state.discord_online {
            return vec![];
        }
        let Some((_, name, color)) = self.folder_now(&folder) else {
            return vec![];
        };
        self.state.folder_settings = Some(FolderSettings {
            folder,
            name,
            color,
            saving: false,
            error: None,
        });
        vec![]
    }

    /// Types a folder's name in Folder Settings, up to [`FOLDER_NAME_LIMIT`]
    /// characters. A longer name another client gave it can only get shorter.
    pub(super) fn folder_settings_name(&mut self, name: String) -> Vec<Effect> {
        if let Some(dialog) = self
            .state
            .folder_settings
            .as_mut()
            .filter(|dialog| !dialog.saving)
        {
            let limit = FOLDER_NAME_LIMIT.max(dialog.name.chars().count());
            dialog.name = name.chars().take(limit).collect();
            dialog.error = None;
        }
        vec![]
    }

    /// Picks a folder's colour in Folder Settings: none for Discord's default.
    pub(super) fn folder_settings_color(&mut self, color: Option<u32>) -> Vec<Effect> {
        if let Some(dialog) = self
            .state
            .folder_settings
            .as_mut()
            .filter(|dialog| !dialog.saving)
        {
            dialog.color = color;
            dialog.error = None;
        }
        vec![]
    }

    /// Saves Folder Settings' name and colour to the account's Discord
    /// settings, or closes the dialog when neither changed.
    /// [`Event::FolderSaved`] follows a save.
    pub(super) fn save_folder_settings(&mut self) -> Vec<Effect> {
        let Some(dialog) = self
            .state
            .folder_settings
            .as_ref()
            .filter(|dialog| !dialog.saving)
        else {
            return vec![];
        };
        let folder = dialog.folder.clone();
        let name = Some(dialog.name.trim().to_owned()).filter(|name| !name.is_empty());
        let color = dialog.color;
        let Some((id, now, current)) = self.folder_now(&folder) else {
            // Another client took the folder apart meanwhile: there's nothing
            // left to save.
            self.state.folder_settings = None;
            return vec![];
        };
        let now = Some(now.as_str()).filter(|now| !now.is_empty());
        if name.as_deref() == now && color == current {
            self.state.folder_settings = None;
            return vec![];
        }
        self.send_folder_edit(&id, name, color, false)
    }

    /// Takes the folder Folder Settings is about apart, leaving its servers
    /// in their places, each on its own; [`Event::FolderSaved`] follows.
    pub(super) fn delete_folder(&mut self) -> Vec<Effect> {
        let Some(dialog) = self
            .state
            .folder_settings
            .as_ref()
            .filter(|dialog| !dialog.saving)
        else {
            return vec![];
        };
        let folder = dialog.folder.clone();
        let Some((id, _, _)) = self.folder_now(&folder) else {
            self.state.folder_settings = None;
            return vec![];
        };
        self.send_folder_edit(&id, None, None, true)
    }

    /// Sends Discord the folder's new name, colour or taking apart, and holds
    /// the dialog on it until [`Event::FolderSaved`] comes.
    fn send_folder_edit(
        &mut self,
        folder: &str,
        name: Option<String>,
        color: Option<u32>,
        delete: bool,
    ) -> Vec<Effect> {
        if let Some(dialog) = &mut self.state.folder_settings {
            dialog.saving = true;
            dialog.error = None;
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::EditFolder {
                folder: folder.to_owned(),
                name,
                color,
                delete,
            },
        ))]
    }
}
