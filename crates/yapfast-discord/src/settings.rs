//! The account's status as Discord's user settings keep it: online, idle, do not
//! disturb or invisible, and a custom status; and its server list's order and
//! folders.
//! The settings are a protobuf message, `PreloadedUserSettings`, in base64;
//! Yapfast reads its `status` and `guild_folders` fields and writes each independently,
//! by hand, always whole: Discord resets what a write of it leaves out. `status`
//! also says whether the account shares the game it plays.
//!
//! Each session tells the gateway its presence, so Yapfast sends the status the
//! settings hold once connected, and again when they change.

use base64::Engine;
use serde_json::{Value, json};

/// `PreloadedUserSettings.status`.
const STATUS: u64 = 11;
/// `PreloadedUserSettings.privacy`, a `PrivacySettings`.
const PRIVACY: u64 = 8;
/// `PrivacySettings`'s per-guild restriction lists (`repeated fixed64`):
/// a server listed in one has that feature turned off.
const PRIVACY_RESTRICTED_GUILDS: u64 = 3;
const PRIVACY_ACTIVITY_RESTRICTED_GUILDS: u64 = 13;
const PRIVACY_ACTIVITY_JOINING_RESTRICTED_GUILDS: u64 = 15;
const PRIVACY_MESSAGE_REQUEST_RESTRICTED_GUILDS: u64 = 16;
/// Voice and video settings, and in them the AFK timeout.
const VOICE_AND_VIDEO: u64 = 5;
const VOICE_AFK_TIMEOUT: u64 = 6;
/// `StatusSettings.status`, a `StringValue`, and `StatusSettings.custom_status`.
const STATUS_STATUS: u64 = 1;
const STATUS_CUSTOM: u64 = 2;
/// `StatusSettings.show_current_game`, a `BoolValue`: whether the account
/// shares the game it plays and the Rich Presence games send.
const STATUS_SHOW_GAME: u64 = 3;
/// `PreloadedUserSettings.text_and_images`, and in it `view_nsfw_commands`,
/// a `BoolValue`: age-restricted commands are offered in DMs.
const TEXT_AND_IMAGES: u64 = 6;
const VIEW_NSFW_COMMANDS: u64 = 23;
/// `StatusSettings.status_expires_at_ms`, a `fixed64`, and
/// `status_created_at_ms`, a `UInt64Value`: when a status set for a while
/// ends, and when it was set.
const STATUS_EXPIRES: u64 = 4;
const STATUS_CREATED: u64 = 5;
/// `CustomStatus`'s fields.
const CUSTOM_TEXT: u64 = 1;
const CUSTOM_EMOJI_ID: u64 = 2;
const CUSTOM_EMOJI_NAME: u64 = 3;
const CUSTOM_EXPIRES: u64 = 4;
/// `CustomStatus.created_at_ms`, a `fixed64`: when it was set.
const CUSTOM_CREATED: u64 = 5;
/// `PreloadedUserSettings.guild_folders`, a `GuildFolders`: its `folders`, in
/// the order the server list shows them, and `guild_positions`, the order
/// older clients kept.
const GUILD_FOLDERS: u64 = 14;
const FOLDERS: u64 = 1;
const GUILD_POSITIONS: u64 = 2;
/// `GuildFolder.guild_ids`: one server outside a folder, or a folder's.
const FOLDER_GUILDS: u64 = 1;
/// `GuildFolder`'s `id`, an `Int64Value` that only a folder has; its `name`,
/// a `StringValue`; and its `color`, a `UInt64Value` holding RGB.
const FOLDER_ID: u64 = 2;
const FOLDER_NAME: u64 = 3;
const FOLDER_COLOR: u64 = 4;

pub(crate) const VARINT: u64 = 0;
const FIXED64: u64 = 1;
const BYTES: u64 = 2;
const FIXED32: u64 = 5;

/// A custom status: its text, its emoji, and when it ends.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CustomStatus {
    pub text: String,
    /// A Unicode emoji, or a custom emoji's name.
    pub emoji_name: Option<String>,
    /// A custom emoji's id.
    pub emoji_id: Option<String>,
    /// Unix milliseconds when it clears itself; none when it stays.
    pub expires_at_ms: Option<u64>,
}

impl CustomStatus {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.emoji_name.is_none() && self.emoji_id.is_none()
    }

    /// Whether it has ended by `now_ms`.
    pub fn expired(&self, now_ms: u64) -> bool {
        self.expires_at_ms.is_some_and(|expires| expires <= now_ms)
    }
}

/// What the settings say of the status. `None` where they don't say: a
/// partial update leaves the rest as it was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusSettings {
    /// `online`, `idle`, `dnd` or `invisible`.
    pub status: Option<String>,
    /// The custom status, `Some(None)` when it's cleared.
    pub custom: Option<Option<CustomStatus>>,
    /// How long, in seconds, nobody uses a client before it tells Discord
    /// it's away from the keyboard.
    pub afk_timeout: Option<u64>,
    /// Whether the account shares the game it plays.
    pub show_game: Option<bool>,
    /// Whether apps' age-restricted commands are offered in DMs.
    pub nsfw_commands_in_dms: Option<bool>,
}

/// The status in base64 settings, as READY's `user_settings_proto` or a
/// USER_SETTINGS_PROTO_UPDATE carries them.
pub fn read(encoded: &str) -> StatusSettings {
    let Ok(data) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
        return StatusSettings::default();
    };
    // A UInt32Value: the number in its field 1.
    let afk_timeout = message(&data, VOICE_AND_VIDEO)
        .and_then(|voice| message(voice, VOICE_AFK_TIMEOUT))
        .map(|wrapper| {
            fields(wrapper)
                .find_map(|(number, value)| match value {
                    Field::Varint(seconds) if number == 1 => Some(seconds),
                    _ => None,
                })
                .unwrap_or(0)
        });
    let nsfw_commands_in_dms = message(&data, TEXT_AND_IMAGES)
        .and_then(|text| message(text, VIEW_NSFW_COMMANDS))
        .map(bool_value);
    let mut settings = StatusSettings {
        afk_timeout,
        nsfw_commands_in_dms,
        ..StatusSettings::default()
    };
    let Some(status) = message(&data, STATUS) else {
        return settings;
    };
    // `status` comes whole: one without a custom status has none, as
    // when another device clears it or it runs out there.
    settings.custom = Some(None);
    for (number, value) in fields(status) {
        match (number, value) {
            (STATUS_STATUS, Field::Bytes(wrapper)) => {
                settings.status = fields(wrapper).find_map(|(number, value)| match value {
                    Field::Bytes(text) if number == 1 => {
                        Some(String::from_utf8_lossy(text).into_owned())
                    }
                    _ => None,
                });
            }
            (STATUS_CUSTOM, Field::Bytes(custom)) => {
                let mut status = CustomStatus::default();
                for (number, value) in fields(custom) {
                    match (number, value) {
                        (CUSTOM_TEXT, Field::Bytes(text)) => {
                            status.text = String::from_utf8_lossy(text).into_owned();
                        }
                        (CUSTOM_EMOJI_ID, Field::Fixed64(id)) if id != 0 => {
                            status.emoji_id = Some(id.to_string());
                        }
                        (CUSTOM_EMOJI_NAME, Field::Bytes(name)) if !name.is_empty() => {
                            status.emoji_name = Some(String::from_utf8_lossy(name).into_owned());
                        }
                        (CUSTOM_EXPIRES, Field::Fixed64(at)) if at != 0 => {
                            status.expires_at_ms = Some(at);
                        }
                        _ => {}
                    }
                }
                settings.custom = Some((!status.is_empty()).then_some(status));
            }
            (STATUS_SHOW_GAME, Field::Bytes(wrapper)) => {
                settings.show_game = Some(bool_value(wrapper));
            }
            _ => {}
        }
    }
    settings
}

/// A `BoolValue`'s value, which leaves out a false one.
fn bool_value(wrapper: &[u8]) -> bool {
    fields(wrapper)
        .any(|(number, value)| number == 1 && matches!(value, Field::Varint(on) if on != 0))
}

/// The last field `number` of `data` that holds a message.
pub(crate) fn message(data: &[u8], number: u64) -> Option<&[u8]> {
    fields(data)
        .filter_map(|(field, value)| match value {
            Field::Bytes(bytes) if field == number => Some(bytes),
            _ => None,
        })
        .last()
}

/// A folder in the account's server list.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Folder {
    /// Discord's id for it.
    pub id: String,
    /// Its name; none when it has none, and the rail names it by its servers.
    pub name: Option<String>,
    /// Its colour as RGB; none for Discord's default.
    pub color: Option<u32>,
    /// Its servers' ids, in order.
    pub servers: Vec<String>,
}

/// The account's server list, as its settings keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerList {
    /// Every server it places, in order, each folder's in its place.
    pub order: Vec<String>,
    pub folders: Vec<Folder>,
}

/// The account's server list. `None` when the settings don't say: a partial
/// update leaves it as it was.
pub fn server_list(encoded: &str) -> Option<ServerList> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let folders = fields(&data).find_map(|(number, value)| match value {
        Field::Bytes(bytes) if number == GUILD_FOLDERS => Some(bytes),
        _ => None,
    })?;
    let mut list = ServerList::default();
    let mut positions = Vec::new();
    for (number, value) in fields(folders) {
        match (number, value) {
            (FOLDERS, Field::Bytes(entry)) => {
                let mut folder = Folder::default();
                let mut id = None;
                for (number, value) in fields(entry) {
                    match (number, value) {
                        (FOLDER_GUILDS, value) => folder
                            .servers
                            .extend(fixed64s(value).into_iter().map(|id| id.to_string())),
                        (FOLDER_ID, Field::Bytes(wrapper)) => id = Some(wrapped_varint(wrapper)),
                        (FOLDER_NAME, Field::Bytes(wrapper)) => {
                            folder.name = fields(wrapper)
                                .find_map(|(number, value)| match value {
                                    Field::Bytes(text) if number == 1 => {
                                        Some(String::from_utf8_lossy(text).into_owned())
                                    }
                                    _ => None,
                                })
                                .filter(|name| !name.trim().is_empty());
                        }
                        (FOLDER_COLOR, Field::Bytes(wrapper)) => {
                            folder.color = u32::try_from(wrapped_varint(wrapper)).ok();
                        }
                        _ => {}
                    }
                }
                list.order.extend(folder.servers.iter().cloned());
                // An entry without an id is one server outside any folder.
                if let Some(id) = id
                    && !folder.servers.is_empty()
                {
                    folder.id = id.to_string();
                    list.folders.push(folder);
                }
            }
            (GUILD_POSITIONS, value) => positions.extend(fixed64s(value)),
            _ => {}
        }
    }
    if list.order.is_empty() {
        list.order = positions.into_iter().map(|id| id.to_string()).collect();
    }
    Some(list)
}

/// The value of a wrapper such as `Int64Value`, whose field 1 is a varint;
/// 0, protobuf's default, when it's left out.
fn wrapped_varint(wrapper: &[u8]) -> u64 {
    fields(wrapper)
        .find_map(|(number, value)| match value {
            Field::Varint(value) if number == 1 => Some(value),
            _ => None,
        })
        .unwrap_or_default()
}

/// Base64 settings holding only a server order: each folder's servers, a
/// server outside a folder as a folder of one.
#[cfg(test)]
pub(crate) fn write_server_order(folders: &[&[u64]]) -> String {
    let entries: Vec<_> = folders
        .iter()
        .map(|servers| Folder {
            servers: servers.iter().map(u64::to_string).collect(),
            ..Folder::default()
        })
        .collect();
    write_server_list(&entries).unwrap()
}

/// Base64 settings holding only a server list. An entry with an empty `id`
/// is a server outside any folder.
pub(crate) fn write_server_list(entries: &[Folder]) -> Result<String, std::num::ParseIntError> {
    let mut message = Vec::new();
    for entry in entries {
        let mut packed = Vec::with_capacity(entry.servers.len() * size_of::<u64>());
        for id in &entry.servers {
            packed.extend_from_slice(&id.parse::<u64>()?.to_le_bytes());
        }
        let mut folder = Vec::new();
        put_bytes(&mut folder, FOLDER_GUILDS, &packed);
        if let Ok(id) = entry.id.parse::<u64>() {
            let mut wrapper = Vec::new();
            put_varint(&mut wrapper, 1 << 3 | VARINT);
            put_varint(&mut wrapper, id);
            put_bytes(&mut folder, FOLDER_ID, &wrapper);
        }
        if let Some(name) = &entry.name {
            let mut wrapper = Vec::new();
            put_bytes(&mut wrapper, 1, name.as_bytes());
            put_bytes(&mut folder, FOLDER_NAME, &wrapper);
        }
        if let Some(color) = entry.color {
            let mut wrapper = Vec::new();
            put_varint(&mut wrapper, 1 << 3 | VARINT);
            put_varint(&mut wrapper, u64::from(color));
            put_bytes(&mut folder, FOLDER_COLOR, &wrapper);
        }
        put_bytes(&mut message, FOLDERS, &folder);
    }
    let mut settings = Vec::new();
    put_bytes(&mut settings, GUILD_FOLDERS, &message);
    Ok(base64::engine::general_purpose::STANDARD.encode(settings))
}

/// Builds a patch that moves a server. With `before` set, insert beside the
/// target. Otherwise, put the server into the target's folder.
pub(crate) fn file_server<'a>(
    list: &ServerList,
    joined: impl Iterator<Item = &'a str>,
    server: &str,
    source_folder: bool,
    target: &str,
    folder: bool,
    before: Option<bool>,
) -> Option<String> {
    let write = |entries: &[Folder]| {
        write_server_list(entries)
            .inspect_err(|error| tracing::warn!(%error, "could not encode the server list"))
            .ok()
    };
    if source_folder == folder && server == target {
        return None;
    }
    let placed: std::collections::HashSet<_> = list.order.iter().map(String::as_str).collect();
    let mut membership = std::collections::HashMap::new();
    for (index, folder) in list.folders.iter().enumerate() {
        for id in &folder.servers {
            membership.insert(id.as_str(), index);
        }
    }
    let mut ordered: Vec<&str> = joined
        .filter(|id| !placed.contains(id) && id.parse::<u64>().is_ok())
        .collect();
    ordered.extend(list.order.iter().map(String::as_str));
    let mut entries = Vec::new();
    let mut emitted = std::collections::HashSet::new();
    for id in ordered {
        if let Some(&index) = membership.get(id) {
            if emitted.insert(index) {
                entries.push(list.folders[index].clone());
            }
        } else {
            entries.push(Folder {
                servers: vec![id.to_owned()],
                ..Folder::default()
            });
        }
    }
    let destination = entries.iter().position(|entry| {
        if folder {
            entry.id == target
        } else {
            entry.servers.iter().any(|id| id == target)
        }
    })?;
    if source_folder {
        let before = before?;
        let source = entries.iter().position(|entry| entry.id == server)?;
        if source == destination {
            return None;
        }
        let index = destination + usize::from(!before) - usize::from(source < destination);
        if index == source {
            return None;
        }
        let entry = entries.remove(source);
        entries.insert(index, entry);
        return write(&entries);
    }
    let source = entries
        .iter()
        .position(|entry| entry.servers.iter().any(|id| id == server))?;
    if let Some(before) = before {
        let nested = !folder && !entries[destination].id.is_empty();
        entries[source].servers.retain(|id| id != server);
        if nested {
            let servers = &mut entries[destination].servers;
            let index = servers.iter().position(|id| id == target)?;
            servers.insert(index + usize::from(!before), server.to_owned());
        } else {
            entries.insert(
                destination + usize::from(!before),
                Folder {
                    servers: vec![server.to_owned()],
                    ..Folder::default()
                },
            );
        }
        entries.retain(|entry| !entry.servers.is_empty());
        return write(&entries);
    }
    if source == destination {
        return None;
    }
    if entries[destination].id.is_empty() {
        let id = loop {
            let id = rand::random::<u32>().to_string();
            if id != "0" && entries.iter().all(|entry| entry.id != id) {
                break id;
            }
        };
        entries[destination].id = id;
    }
    entries[source].servers.retain(|id| id != server);
    entries[destination].servers.push(server.to_owned());
    if entries[source].servers.is_empty() {
        entries.remove(source);
    }
    write(&entries)
}

/// The account's server list as entries like the ones [`write_server_list`]
/// takes: each folder with its servers in their place, and each server outside
/// a folder on its own, in the rail's order.
fn list_entries(list: &ServerList) -> Vec<Folder> {
    let mut membership = std::collections::HashMap::new();
    for (index, folder) in list.folders.iter().enumerate() {
        for id in &folder.servers {
            membership.insert(id.as_str(), index);
        }
    }
    let mut entries = Vec::new();
    let mut emitted = std::collections::HashSet::new();
    for id in &list.order {
        if let Some(&index) = membership.get(id.as_str()) {
            if emitted.insert(index) {
                entries.push(list.folders[index].clone());
            }
        } else {
            entries.push(Folder {
                servers: vec![id.clone()],
                ..Folder::default()
            });
        }
    }
    entries
}

/// Builds a patch that changes the folder `folder`, by its Discord id: its
/// `name`, none for no name, and its `color` as RGB, none for Discord's
/// default. With `delete` set, the folder is taken apart instead: its servers
/// stay in their places, each on its own. `None` when the list has no such
/// folder, or the folder already has that name and colour.
pub(crate) fn edit_folder(
    list: &ServerList,
    folder: &str,
    name: Option<&str>,
    color: Option<u32>,
    delete: bool,
) -> Option<String> {
    let mut entries = list_entries(list);
    let at = entries.iter().position(|entry| entry.id == folder)?;
    if delete {
        let servers = std::mem::take(&mut entries[at].servers);
        let singles = servers.into_iter().map(|server| Folder {
            servers: vec![server],
            ..Folder::default()
        });
        entries.splice(at..=at, singles);
        return write_server_list(&entries).ok();
    }
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    if entries[at].name.as_deref() == name && entries[at].color == color {
        return None;
    }
    entries[at].name = name.map(str::to_owned);
    entries[at].color = color;
    write_server_list(&entries).ok()
}

/// The values of a repeated `fixed64` field: packed, or one by one.
fn fixed64s(value: Field<'_>) -> Vec<u64> {
    match value {
        Field::Fixed64(value) => vec![value],
        Field::Bytes(packed) => packed
            .as_chunks::<8>()
            .0
            .iter()
            .copied()
            .map(u64::from_le_bytes)
            .collect(),
        _ => Vec::new(),
    }
}

/// The settings' `status` as they hold it, its bytes, when they have one:
/// what a write of it starts from.
pub fn status_field(encoded: &str) -> Option<Vec<u8>> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    message(&data, STATUS).map(<[u8]>::to_vec)
}

/// Base64 settings holding `status` alone, as a PATCH sends them: Discord
/// puts each top-level field it carries in place of the old one, and resets
/// what that field leaves out, so `status` always goes whole.
pub fn encode_status(status: &[u8]) -> String {
    let mut settings = Vec::new();
    put_bytes(&mut settings, STATUS, status);
    base64::engine::general_purpose::STANDARD.encode(settings)
}

/// `current`, the settings' `status`, with its field `number` set to
/// `value`, or left out with `None`, and the fields in `stale` taken out;
/// the rest as it was, unknown fields too, as Discord's client keeps them.
fn with_status_field(current: &[u8], number: u64, value: Option<&[u8]>, stale: &[u64]) -> Vec<u8> {
    let mut status = Vec::new();
    for (field, kept) in fields(current) {
        if field != number && !stale.contains(&field) {
            put_field(&mut status, field, &kept);
        }
    }
    if let Some(value) = value {
        put_bytes(&mut status, number, value);
    }
    status
}

/// `current`, the settings' `status`, with the custom status set, or left
/// out to clear it with `None`, as Discord's client clears it. A new one
/// says when it was set, `now_ms`, as the client's does.
pub fn write_custom(current: &[u8], custom: Option<&CustomStatus>, now_ms: u64) -> Vec<u8> {
    let message = custom.map(|custom| {
        let mut message = Vec::new();
        put_bytes(&mut message, CUSTOM_TEXT, custom.text.as_bytes());
        if let Some(id) = custom
            .emoji_id
            .as_deref()
            .and_then(|id| id.parse::<u64>().ok())
        {
            put_fixed64(&mut message, CUSTOM_EMOJI_ID, id);
        }
        if let Some(name) = &custom.emoji_name {
            put_bytes(&mut message, CUSTOM_EMOJI_NAME, name.as_bytes());
        }
        if let Some(at) = custom.expires_at_ms {
            put_fixed64(&mut message, CUSTOM_EXPIRES, at);
        }
        put_fixed64(&mut message, CUSTOM_CREATED, now_ms);
        message
    });
    with_status_field(current, STATUS_CUSTOM, message.as_deref(), &[])
}

/// `current`, the settings' `status`, with the status set: `online`,
/// `idle`, `dnd` or `invisible`. As in Discord's client it stays until
/// changed, the old one's end going with it, and says when it was set,
/// `now_ms`, or keeps when the same status was.
pub fn write_status(current: &[u8], status: &str, now_ms: u64) -> Vec<u8> {
    let mut wrapper = Vec::new();
    put_bytes(&mut wrapper, 1, status.as_bytes());
    let created = fields(current).find_map(|(number, value)| match value {
        Field::Bytes(created) if number == STATUS_CREATED => Some(created.to_vec()),
        _ => None,
    });
    let same = status_of(current).as_deref() == Some(status);
    let created = match created.filter(|_| same) {
        Some(created) => created,
        None => {
            let mut created = Vec::new();
            put_varint(&mut created, 1 << 3 | VARINT);
            put_varint(&mut created, now_ms);
            created
        }
    };
    let status = with_status_field(
        current,
        STATUS_STATUS,
        Some(&wrapper),
        &[STATUS_EXPIRES, STATUS_CREATED],
    );
    with_status_field(&status, STATUS_CREATED, Some(&created), &[])
}

/// The status `status`, the settings' field, holds, if any.
fn status_of(status: &[u8]) -> Option<String> {
    fields(status).find_map(|(number, value)| match value {
        Field::Bytes(wrapper) if number == STATUS_STATUS => {
            fields(wrapper).find_map(|(number, value)| match value {
                Field::Bytes(text) if number == 1 => {
                    Some(String::from_utf8_lossy(text).into_owned())
                }
                _ => None,
            })
        }
        _ => None,
    })
}

/// `current`, the settings' `status`, sharing the game the account plays,
/// or not.
pub fn write_show_game(current: &[u8], shown: bool) -> Vec<u8> {
    let mut wrapper = Vec::new();
    if shown {
        put_varint(&mut wrapper, 1 << 3 | VARINT);
        put_varint(&mut wrapper, 1);
    }
    with_status_field(current, STATUS_SHOW_GAME, Some(&wrapper), &[])
}

/// Per-server privacy restriction lists from `PreloadedUserSettings.privacy`.
/// A server listed in a set has that setting turned off.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PrivacySettings {
    /// Servers where direct messages from members are disabled.
    #[serde(default)]
    pub restricted_guilds: Vec<String>,
    /// Servers where message requests from members are disabled.
    #[serde(default)]
    pub message_request_restricted_guilds: Vec<String>,
    /// Servers where activity status is hidden.
    #[serde(default)]
    pub activity_restricted_guilds: Vec<String>,
    /// Servers where members cannot join your activity without a request.
    #[serde(default)]
    pub activity_joining_restricted_guilds: Vec<String>,
}

/// Effective privacy settings for one server (true = allowed / enabled).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerPrivacy {
    pub direct_messages: bool,
    pub message_requests: bool,
    pub activity_status: bool,
    pub activity_joining: bool,
}

impl Default for ServerPrivacy {
    fn default() -> Self {
        Self {
            direct_messages: true,
            message_requests: true,
            activity_status: true,
            activity_joining: true,
        }
    }
}

impl PrivacySettings {
    /// The effective privacy switches for `guild`.
    pub fn for_server(&self, guild: &str) -> ServerPrivacy {
        let allowed = |restricted: &[String]| !restricted.iter().any(|id| id == guild);
        ServerPrivacy {
            direct_messages: allowed(&self.restricted_guilds),
            message_requests: allowed(&self.message_request_restricted_guilds),
            activity_status: allowed(&self.activity_restricted_guilds),
            activity_joining: allowed(&self.activity_joining_restricted_guilds),
        }
    }
}

/// The settings' `privacy` field as raw protobuf bytes, when present.
pub fn privacy_field(encoded: &str) -> Option<Vec<u8>> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    message(&data, PRIVACY).map(<[u8]>::to_vec)
}

/// Reads per-server privacy restrictions from base64 `PreloadedUserSettings`.
/// `None` when the update does not carry `privacy`.
pub fn read_privacy(encoded: &str) -> Option<PrivacySettings> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let privacy = message(&data, PRIVACY)?;
    let mut parsed = PrivacySettings::default();
    for (number, value) in fields(privacy) {
        let target = match number {
            PRIVACY_RESTRICTED_GUILDS => &mut parsed.restricted_guilds,
            PRIVACY_ACTIVITY_RESTRICTED_GUILDS => &mut parsed.activity_restricted_guilds,
            PRIVACY_ACTIVITY_JOINING_RESTRICTED_GUILDS => {
                &mut parsed.activity_joining_restricted_guilds
            }
            PRIVACY_MESSAGE_REQUEST_RESTRICTED_GUILDS => {
                &mut parsed.message_request_restricted_guilds
            }
            _ => continue,
        };
        for id in fixed64s(value) {
            let id = id.to_string();
            if !target.contains(&id) {
                target.push(id);
            }
        }
    }
    Some(parsed)
}

/// Base64 `PreloadedUserSettings` carrying `privacy` alone, for PATCH.
pub fn encode_privacy(privacy: &[u8]) -> String {
    let mut settings = Vec::new();
    put_bytes(&mut settings, PRIVACY, privacy);
    base64::engine::general_purpose::STANDARD.encode(settings)
}

/// Updates `guild`'s entries across the four per-server restriction lists in
/// `current` (`PrivacySettings` bytes), preserving every other field untouched.
pub fn write_server_privacy(current: &[u8], guild: &str, privacy: ServerPrivacy) -> Vec<u8> {
    let Ok(guild_id) = guild.parse::<u64>() else {
        return current.to_vec();
    };
    let mut out = Vec::new();
    let mut lists = [Vec::<u64>::new(), Vec::new(), Vec::new(), Vec::new()];
    let field_nums = [
        PRIVACY_RESTRICTED_GUILDS,
        PRIVACY_MESSAGE_REQUEST_RESTRICTED_GUILDS,
        PRIVACY_ACTIVITY_RESTRICTED_GUILDS,
        PRIVACY_ACTIVITY_JOINING_RESTRICTED_GUILDS,
    ];
    for (field, value) in fields(current) {
        if let Some(slot) = field_nums.iter().position(|&n| n == field) {
            for id in fixed64s(value) {
                if !lists[slot].contains(&id) {
                    lists[slot].push(id);
                }
            }
        } else {
            put_field(&mut out, field, &value);
        }
    }
    let allowed = [
        privacy.direct_messages,
        privacy.message_requests,
        privacy.activity_status,
        privacy.activity_joining,
    ];
    for ((&field, list), allow) in field_nums.iter().zip(&mut lists).zip(allowed) {
        list.retain(|&id| id != guild_id);
        if !allow {
            list.push(guild_id);
        }
        if !list.is_empty() {
            let packed: Vec<u8> = list.iter().flat_map(|id| id.to_le_bytes()).collect();
            put_bytes(&mut out, field, &packed);
        }
    }
    out
}

/// The presence a session sends the gateway, in IDENTIFY or opcode 3: the
/// status, and the custom status as an activity unless it has ended.
/// `away` marks the session AFK, so Discord sends this account's
/// notifications to its phone, and may show an online status as idle.
pub fn presence(status: &str, custom: Option<&CustomStatus>, now_ms: u64, away: Away) -> Value {
    let activities: Vec<Value> = custom
        .filter(|custom| !custom.is_empty() && !custom.expired(now_ms))
        .map(|custom| {
            let mut activity = json!({"type": 4, "name": "Custom Status"});
            if !custom.text.is_empty() {
                activity["state"] = json!(custom.text);
            }
            if custom.emoji_name.is_some() || custom.emoji_id.is_some() {
                activity["emoji"] = json!({
                    "name": custom.emoji_name,
                    "id": custom.emoji_id,
                    "animated": false,
                });
            }
            activity
        })
        .into_iter()
        .collect();
    let status = match away.idle_since {
        Some(_) if status == "online" => "idle",
        _ => status,
    };
    json!({
        "status": status,
        "since": away.idle_since.unwrap_or(0),
        "activities": activities,
        "afk": away.afk,
    })
}

/// Nobody has used Yapfast for a while: as the web client decides it, from
/// [`Away::after`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Away {
    /// Away from the keyboard: Discord sends notifications to the phone.
    pub afk: bool,
    /// Shown idle since then, in Unix milliseconds.
    pub idle_since: Option<u64>,
}

/// The web client shows its account idle after 10 minutes without input.
const IDLE_AFTER_MS: u64 = 10 * 60 * 1000;
/// The AFK timeout the settings hold when they say none, in seconds.
pub const AFK_TIMEOUT: u64 = 60;

impl Away {
    /// How a session is away when nobody has used Yapfast since
    /// `inactive_since`, in Unix milliseconds: AFK after the account's AFK
    /// timeout, at most 10 minutes, and idle after 10 minutes unless
    /// `show_idle` is off. A plugin's `idle_after_ms` (`presence.idle_options`)
    /// moves the idle moment, `Some(0)` never showing idle. Also returns when
    /// that next changes.
    pub fn after(
        inactive_since: Option<u64>,
        afk_timeout: u64,
        show_idle: bool,
        idle_after_ms: Option<u64>,
        now_ms: u64,
    ) -> (Self, Option<u64>) {
        let Some(since) = inactive_since else {
            return (Self::default(), None);
        };
        let show_idle = show_idle && idle_after_ms != Some(0);
        let afk_at = since + afk_timeout.saturating_mul(1000).min(IDLE_AFTER_MS);
        let idle_at = since.saturating_add(idle_after_ms.unwrap_or(IDLE_AFTER_MS));
        let away = Self {
            afk: now_ms >= afk_at,
            idle_since: (show_idle && now_ms >= idle_at).then_some(since),
        };
        let next = [afk_at, idle_at]
            .into_iter()
            .filter(|&at| at > now_ms && (show_idle || at == afk_at))
            .min();
        (away, next)
    }

    /// Whether Discord's client counts the person idle (its IdleStore's
    /// `isIdle`): 10 minutes after the last input, or a plugin's
    /// `idle_after_ms` (`Some(0)` never), whatever the status shows. Also
    /// returns when that next changes.
    pub fn idle(
        inactive_since: Option<u64>,
        idle_after_ms: Option<u64>,
        now_ms: u64,
    ) -> (bool, Option<u64>) {
        let Some(since) = inactive_since else {
            return (false, None);
        };
        if idle_after_ms == Some(0) {
            return (false, None);
        }
        let idle_at = since.saturating_add(idle_after_ms.unwrap_or(IDLE_AFTER_MS));
        (now_ms >= idle_at, (now_ms < idle_at).then_some(idle_at))
    }
}

pub(crate) enum Field<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

/// A protobuf message's fields, as far as they parse.
pub(crate) fn fields(mut data: &[u8]) -> impl Iterator<Item = (u64, Field<'_>)> {
    std::iter::from_fn(move || {
        let key = varint(&mut data)?;
        let value = match key & 7 {
            VARINT => Field::Varint(varint(&mut data)?),
            FIXED64 => {
                let (bytes, rest) = data.split_first_chunk::<8>()?;
                data = rest;
                Field::Fixed64(u64::from_le_bytes(*bytes))
            }
            BYTES => {
                let length = usize::try_from(varint(&mut data)?).ok()?;
                let bytes = data.get(..length)?;
                data = &data[length..];
                Field::Bytes(bytes)
            }
            FIXED32 => {
                let (bytes, rest) = data.split_first_chunk::<4>()?;
                data = rest;
                Field::Fixed32(u32::from_le_bytes(*bytes))
            }
            _ => return None,
        };
        Some((key >> 3, value))
    })
}

pub(crate) fn varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

pub(crate) fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

pub(crate) fn put_bytes(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
    put_varint(out, number << 3 | BYTES);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

pub(crate) fn put_fixed64(out: &mut Vec<u8>, number: u64, value: u64) {
    put_varint(out, number << 3 | FIXED64);
    out.extend_from_slice(&value.to_le_bytes());
}

pub(crate) fn put_fixed32(out: &mut Vec<u8>, number: u64, value: u32) {
    put_varint(out, number << 3 | FIXED32);
    out.extend_from_slice(&value.to_le_bytes());
}

/// Writes a field as [`fields`] read it, to keep it as it was.
pub(crate) fn put_field(out: &mut Vec<u8>, number: u64, field: &Field<'_>) {
    match *field {
        Field::Varint(value) => {
            put_varint(out, number << 3 | VARINT);
            put_varint(out, value);
        }
        Field::Fixed64(value) => put_fixed64(out, number, value),
        Field::Bytes(bytes) => put_bytes(out, number, bytes),
        Field::Fixed32(value) => put_fixed32(out, number, value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_server_ids_when_writing_settings() {
        let entry = Folder {
            servers: vec!["42".into(), "not-a-server-id".into()],
            ..Folder::default()
        };
        assert!(write_server_list(&[entry]).is_err());
    }

    #[test]
    fn reads_the_server_list_with_its_folders() {
        let folder = |id: &str, name: Option<&str>, color, servers: &[&str]| Folder {
            id: id.into(),
            name: name.map(Into::into),
            color,
            servers: servers.iter().map(|&id| id.into()).collect(),
        };
        let written = write_server_list(&[
            folder("", None, None, &["30"]),
            folder("7", Some("Games"), Some(0x5865f2), &["10", "40"]),
            folder("8", Some(" "), None, &["20"]),
        ])
        .unwrap();
        let list = server_list(&written).unwrap();
        assert_eq!(list.order, ["30", "10", "40", "20"]);
        assert_eq!(
            list.folders,
            [
                folder("7", Some("Games"), Some(0x5865f2), &["10", "40"]),
                // A blank name counts as none; a folder of one is still a folder.
                folder("8", None, None, &["20"]),
            ]
        );
        // Settings that leave the list out don't empty it.
        assert_eq!(server_list(&status_only("idle")), None);
    }

    /// Settings holding a status written over none.
    #[test]
    fn dropping_servers_creates_and_updates_folders() {
        let file = |current: &str, joined: [&str; 4], server, target, folder, before| {
            file_server(
                &server_list(current).unwrap(),
                joined.into_iter(),
                server,
                false,
                target,
                folder,
                before,
            )
        };
        let named = Folder {
            id: "42".into(),
            name: Some("Friends".into()),
            color: Some(0x112233),
            servers: vec!["1".into()],
        };
        let current = write_server_list(std::slice::from_ref(&named)).unwrap();
        let joined = ["2", "3", "4", "1"];
        let created = file(&current, joined, "2", "3", false, None).unwrap();
        let list = server_list(&created).unwrap();
        assert_eq!(list.order, ["3", "2", "4", "1"]);
        assert_eq!(list.folders[0].servers, ["3", "2"]);
        assert_eq!(list.folders[1], named);

        let changed = file(&created, joined, "1", &list.folders[0].id, true, None).unwrap();
        let list = server_list(&changed).unwrap();
        assert_eq!(list.order, ["3", "2", "1", "4"]);
        assert_eq!(list.folders.len(), 1);
        assert_eq!(list.folders[0].servers, ["3", "2", "1"]);
        assert!(file(&changed, joined, "1", "2", false, None).is_none());

        let folder_id = &list.folders[0].id;
        let moved = file(&changed, joined, "2", folder_id, true, Some(true)).unwrap();
        let list = server_list(&moved).unwrap();
        assert_eq!(list.order, ["2", "3", "1", "4"]);
        assert_eq!(list.folders[0].servers, ["3", "1"]);

        let moved = file(&moved, joined, "1", "3", false, Some(true)).unwrap();
        assert_eq!(server_list(&moved).unwrap().folders[0].servers, ["1", "3"]);
    }

    #[test]
    fn moving_a_folder_keeps_its_id_metadata_and_servers() {
        let folder = Folder {
            id: "42".into(),
            name: Some("Friends".into()),
            color: Some(0x112233),
            servers: vec!["1".into(), "2".into()],
        };
        let other = Folder {
            id: "43".into(),
            servers: vec!["4".into(), "5".into()],
            ..Folder::default()
        };
        let list = ServerList {
            order: ["1", "2", "3", "4", "5"].map(str::to_owned).into(),
            folders: vec![folder.clone(), other.clone()],
        };
        let patch =
            file_server(&list, [].into_iter(), "42", true, "43", true, Some(false)).unwrap();
        let moved = server_list(&patch).unwrap();
        assert_eq!(moved.order, ["3", "4", "5", "1", "2"]);
        assert_eq!(moved.folders, [other, folder]);

        assert!(file_server(&list, [].into_iter(), "42", true, "2", false, Some(false)).is_none());
        assert!(file_server(&list, [].into_iter(), "42", true, "43", true, None).is_none());
    }

    #[test]
    fn renaming_and_recolouring_a_folder_keeps_the_rest_of_the_list() {
        let folder = |id: &str, name: Option<&str>, color, servers: &[&str]| Folder {
            id: id.into(),
            name: name.map(Into::into),
            color,
            servers: servers.iter().map(|&id| id.into()).collect(),
        };
        let list = ServerList {
            order: ["30", "10", "40", "20", "50"].map(str::to_owned).into(),
            folders: vec![
                folder("7", Some("Games"), Some(0x5865f2), &["10", "40"]),
                folder("8", None, None, &["20", "50"]),
            ],
        };
        // A new name and colour, in place, leaving the other folder and the
        // servers outside any folder where they were.
        let patch = edit_folder(&list, "7", Some("  Play  "), Some(0x1abc9c), false).unwrap();
        let edited = server_list(&patch).unwrap();
        assert_eq!(edited.order, ["30", "10", "40", "20", "50"]);
        assert_eq!(
            edited.folders,
            [
                folder("7", Some("Play"), Some(0x1abc9c), &["10", "40"]),
                folder("8", None, None, &["20", "50"]),
            ]
        );
        // A blank name is none, and no colour is Discord's default.
        let cleared = edit_folder(&edited, "7", Some("   "), None, false).unwrap();
        assert_eq!(
            server_list(&cleared).unwrap().folders[0],
            folder("7", None, None, &["10", "40"])
        );
        // The same name and colour again changes nothing, and neither does
        // a folder the list doesn't have.
        assert!(edit_folder(&edited, "7", Some("Play"), Some(0x1abc9c), false).is_none());
        assert!(edit_folder(&list, "99", Some("Nope"), None, false).is_none());
    }

    #[test]
    fn taking_a_folder_apart_leaves_its_servers_in_place() {
        let folder = Folder {
            id: "7".into(),
            name: Some("Games".into()),
            color: Some(0xed4245),
            servers: vec!["10".into(), "40".into()],
        };
        let list = ServerList {
            order: ["30", "10", "40", "20"].map(str::to_owned).into(),
            folders: vec![folder],
        };
        let patch = edit_folder(&list, "7", None, None, true).unwrap();
        let taken = server_list(&patch).unwrap();
        assert_eq!(taken.order, ["30", "10", "40", "20"]);
        assert!(taken.folders.is_empty(), "{:?}", taken.folders);
        // Each server is on its own again, in the same order.
        let entries = list_entries(&taken);
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.id.as_str(), entry.servers.clone()))
                .collect::<Vec<_>>(),
            [
                ("", vec!["30".to_owned()]),
                ("", vec!["10".to_owned()]),
                ("", vec!["40".to_owned()]),
                ("", vec!["20".to_owned()]),
            ]
        );
        assert!(edit_folder(&list, "99", None, None, true).is_none());
    }

    fn status_only(status: &str) -> String {
        encode_status(&write_status(&[], status, 1))
    }

    fn custom_only(custom: Option<&CustomStatus>) -> String {
        encode_status(&write_custom(&[], custom, 1))
    }

    #[test]
    fn reads_and_writes_the_custom_status() {
        let status = CustomStatus {
            text: "Fixing the bridge".into(),
            emoji_name: Some("pog".into()),
            emoji_id: Some("1400000000000000300".into()),
            expires_at_ms: Some(1_791_300_000_000),
        };
        let written = custom_only(Some(&status));
        assert_eq!(
            read(&written),
            StatusSettings {
                status: None,
                custom: Some(Some(status)),
                afk_timeout: None,
                show_game: None,
                nsfw_commands_in_dms: None,
            }
        );
        assert_eq!(read(&custom_only(None)).custom, Some(None));
        assert_eq!(
            read(&status_only("idle")),
            StatusSettings {
                status: Some("idle".into()),
                custom: Some(None),
                afk_timeout: None,
                show_game: None,
                nsfw_commands_in_dms: None,
            },
            "the status comes whole: none in it is none"
        );
        // Other settings around it, and a status, are read past and read.
        let mut settings = Vec::new();
        put_bytes(&mut settings, 1, b"\x08\x01");
        put_varint(&mut settings, 6 << 3 | VARINT);
        put_varint(&mut settings, 300);
        let mut inner = Vec::new();
        let mut wrapper = Vec::new();
        put_bytes(&mut wrapper, 1, b"dnd");
        put_bytes(&mut inner, STATUS_STATUS, &wrapper);
        put_fixed64(&mut inner, 4, 9);
        put_bytes(&mut settings, STATUS, &inner);
        let read = read(&base64::engine::general_purpose::STANDARD.encode(settings));
        assert_eq!(read.status.as_deref(), Some("dnd"));
        assert_eq!(
            read.custom,
            Some(None),
            "a status without a custom status clears it, as another device's clearing does"
        );
        assert_eq!(super::read("not base64!"), StatusSettings::default());
    }

    #[test]
    fn reads_and_writes_whether_the_game_shows() {
        let game = |shown| encode_status(&write_show_game(&[], shown));
        assert_eq!(read(&game(false)).show_game, Some(false));
        assert_eq!(read(&game(true)).show_game, Some(true));
        assert_eq!(read(&status_only("idle")).show_game, None);
    }

    #[test]
    fn each_write_keeps_the_rest_of_the_status() {
        let custom = CustomStatus {
            text: "away for lunch".into(),
            ..CustomStatus::default()
        };
        // The account's status: Do Not Disturb, set at 5 for a while, and a
        // field Yapfast doesn't know.
        let mut current = Vec::new();
        put_bytes(&mut current, STATUS_STATUS, b"\x0a\x03dnd");
        put_fixed64(&mut current, STATUS_EXPIRES, 9);
        put_bytes(&mut current, STATUS_CREATED, b"\x08\x05");
        put_bytes(&mut current, 9, b"kept");
        let has = |status: &[u8], number: u64| fields(status).any(|(field, _)| field == number);

        let written = write_custom(&current, Some(&custom), 100);
        let expected = StatusSettings {
            status: Some("dnd".into()),
            custom: Some(Some(custom)),
            afk_timeout: None,
            show_game: None,
            nsfw_commands_in_dms: None,
        };
        assert_eq!(read(&encode_status(&written)), expected);
        let data = base64::engine::general_purpose::STANDARD
            .decode(encode_status(&written))
            .unwrap();
        assert_eq!(
            fields(&data).map(|(number, _)| number).collect::<Vec<_>>(),
            [STATUS],
            "only the status goes, the rest stay as they are"
        );
        assert!(
            fields(&written)
                .any(|(number, value)| number == STATUS_EXPIRES
                    && matches!(value, Field::Fixed64(9))),
            "the status still ends when it would"
        );
        assert!(
            has(&written, 9),
            "unknown fields stay, as the client keeps them"
        );
        assert!(
            fields(message(&written, STATUS_CUSTOM).unwrap())
                .any(|(number, value)| number == CUSTOM_CREATED
                    && matches!(value, Field::Fixed64(100))),
            "a custom status says when it was set"
        );

        let written = write_show_game(&written, false);
        assert_eq!(
            read(&encode_status(&written)),
            StatusSettings {
                show_game: Some(false),
                ..expected.clone()
            }
        );

        // The same status again keeps when it was set; another is set now
        // and stays until changed.
        let same = write_status(&written, "dnd", 200);
        assert_eq!(message(&same, STATUS_CREATED), Some(&b"\x08\x05"[..]));
        let written = write_status(&written, "idle", 200);
        assert_eq!(
            read(&encode_status(&written)),
            StatusSettings {
                status: Some("idle".into()),
                show_game: Some(false),
                ..expected
            }
        );
        assert!(
            !has(&written, STATUS_EXPIRES),
            "a new status stays until changed"
        );
        assert_eq!(
            message(&written, STATUS_CREATED),
            Some(&b"\x08\xc8\x01"[..]),
            "and says when it was set"
        );

        // A cleared custom status is left out, as the client clears it.
        let cleared = write_custom(&written, None, 300);
        assert!(!has(&cleared, STATUS_CUSTOM));
        assert_eq!(read(&encode_status(&cleared)).custom, Some(None));
    }

    #[test]
    fn reads_whether_age_restricted_commands_are_offered_in_dms() {
        let encoded = |on: bool| {
            let mut wrapper = Vec::new();
            if on {
                put_varint(&mut wrapper, 1 << 3 | VARINT);
                put_varint(&mut wrapper, 1);
            }
            let mut text = Vec::new();
            put_bytes(&mut text, VIEW_NSFW_COMMANDS, &wrapper);
            let mut settings = Vec::new();
            put_bytes(&mut settings, TEXT_AND_IMAGES, &text);
            base64::engine::general_purpose::STANDARD.encode(settings)
        };
        assert_eq!(read(&encoded(true)).nsfw_commands_in_dms, Some(true));
        assert_eq!(read(&encoded(false)).nsfw_commands_in_dms, Some(false));
        assert_eq!(read(&status_only("idle")).nsfw_commands_in_dms, None);
    }

    #[test]
    fn reads_the_server_order_with_folders_in_place() {
        let packed = |ids: &[u64]| {
            ids.iter()
                .flat_map(|id| id.to_le_bytes())
                .collect::<Vec<_>>()
        };
        let mut folders = Vec::new();
        // A server on its own, a folder of two, then one written unpacked.
        let mut folder = Vec::new();
        put_bytes(&mut folder, FOLDER_GUILDS, &packed(&[30]));
        put_bytes(&mut folders, FOLDERS, &folder);
        let mut folder = Vec::new();
        put_bytes(&mut folder, FOLDER_GUILDS, &packed(&[10, 20]));
        put_bytes(&mut folder, 3, b"\x0a\x05Games");
        put_bytes(&mut folders, FOLDERS, &folder);
        let mut folder = Vec::new();
        put_fixed64(&mut folder, FOLDER_GUILDS, 5);
        put_bytes(&mut folders, FOLDERS, &folder);
        put_bytes(&mut folders, GUILD_POSITIONS, &packed(&[1, 2]));
        let mut settings = Vec::new();
        put_bytes(&mut settings, STATUS, b"");
        put_bytes(&mut settings, GUILD_FOLDERS, &folders);
        let encoded = base64::engine::general_purpose::STANDARD.encode(&settings);
        assert_eq!(
            server_list(&encoded).unwrap().order,
            ["30", "10", "20", "5"]
        );

        // Older settings keep only the flat order.
        let mut folders = Vec::new();
        put_bytes(&mut folders, GUILD_POSITIONS, &packed(&[2, 1]));
        let mut settings = Vec::new();
        put_bytes(&mut settings, GUILD_FOLDERS, &folders);
        let encoded = base64::engine::general_purpose::STANDARD.encode(&settings);
        assert_eq!(server_list(&encoded).unwrap().order, ["2", "1"]);
        assert_eq!(server_list(&custom_only(None)), None);
    }

    #[test]
    fn presence_carries_the_custom_status_until_it_ends() {
        let status = CustomStatus {
            text: "Away".into(),
            emoji_name: Some("🌙".into()),
            emoji_id: None,
            expires_at_ms: Some(2_000),
        };
        let shown = presence("idle", Some(&status), 1_000, Away::default());
        assert_eq!(shown["status"], "idle");
        assert_eq!(
            shown["activities"],
            json!([{"type": 4, "name": "Custom Status", "state": "Away",
                "emoji": {"name": "🌙", "id": null, "animated": false}}])
        );
        assert_eq!(
            presence("online", Some(&status), 2_000, Away::default())["activities"],
            json!([])
        );
    }

    #[test]
    fn a_session_nobody_uses_goes_afk_then_idle_as_the_web_client_does() {
        const MINUTE: u64 = 60_000;
        let since = 1_000_000;
        let at = |minutes: u64, show_idle| {
            Away::after(Some(since), 60, show_idle, None, since + minutes * MINUTE)
        };
        assert_eq!(
            Away::after(None, 60, true, None, since),
            (Away::default(), None)
        );
        assert_eq!(at(0, true), (Away::default(), Some(since + MINUTE)));
        let afk = Away {
            afk: true,
            idle_since: None,
        };
        assert_eq!(at(1, true), (afk, Some(since + 10 * MINUTE)));
        let idle = Away {
            afk: true,
            idle_since: Some(since),
        };
        assert_eq!(at(10, true), (idle, None));
        assert_eq!(at(10, false), (afk, None), "never idle when that's off");
        // A long AFK timeout still goes AFK at 10 minutes.
        assert_eq!(
            Away::after(Some(since), 3600, true, None, since + 10 * MINUTE).0,
            idle
        );
        // A plugin's own idle delay: two minutes shows idle at two, and 0
        // never does.
        assert_eq!(
            Away::after(Some(since), 60, true, Some(2 * MINUTE), since + 2 * MINUTE).0,
            idle
        );
        assert_eq!(
            Away::after(Some(since), 60, true, Some(2 * MINUTE), since + MINUTE),
            (afk, Some(since + 2 * MINUTE))
        );
        assert_eq!(
            Away::after(Some(since), 60, true, Some(0), since + 60 * MINUTE),
            (afk, None),
            "never idle at 0"
        );

        let shown = presence("online", None, 0, idle);
        assert_eq!(
            (&shown["status"], &shown["since"], &shown["afk"]),
            (&json!("idle"), &json!(since), &json!(true))
        );
        let shown = presence("online", None, 0, afk);
        assert_eq!(
            (&shown["status"], &shown["since"]),
            (&json!("online"), &json!(0))
        );
        assert_eq!(presence("dnd", None, 0, idle)["status"], "dnd");
    }

    #[test]
    fn reads_the_afk_timeout() {
        // voice_and_video { afk_timeout { value: 300 } }
        let mut wrapper = Vec::new();
        wrapper.extend([1 << 3, 0xac, 0x02]);
        let mut voice = Vec::new();
        put_bytes(&mut voice, VOICE_AFK_TIMEOUT, &wrapper);
        let mut settings = Vec::new();
        put_bytes(&mut settings, VOICE_AND_VIDEO, &voice);
        let encoded = base64::engine::general_purpose::STANDARD.encode(settings);
        assert_eq!(read(&encoded).afk_timeout, Some(300));
        assert_eq!(read(&status_only("dnd")).afk_timeout, None);
    }

    #[test]
    fn server_privacy_round_trips_and_preserves_other_fields() {
        // Seed privacy with default_guilds_restricted (field 4 = true) and another
        // server (99) already restricted for DMs.
        let mut initial = Vec::new();
        put_varint(&mut initial, (4 << 3) | VARINT);
        put_varint(&mut initial, 1);
        put_bytes(
            &mut initial,
            PRIVACY_RESTRICTED_GUILDS,
            &99u64.to_le_bytes(),
        );

        let updated = write_server_privacy(
            &initial,
            "10",
            ServerPrivacy {
                direct_messages: false,
                message_requests: false,
                activity_status: false,
                activity_joining: true,
            },
        );
        let encoded = encode_privacy(&updated);
        let parsed = read_privacy(&encoded).expect("privacy settings");
        assert_eq!(parsed.restricted_guilds, ["99", "10"]);
        assert_eq!(parsed.message_request_restricted_guilds, ["10"]);
        assert_eq!(parsed.activity_restricted_guilds, ["10"]);
        assert!(parsed.activity_joining_restricted_guilds.is_empty());
        assert_eq!(
            parsed.for_server("10"),
            ServerPrivacy {
                direct_messages: false,
                message_requests: false,
                activity_status: false,
                activity_joining: true,
            }
        );
        assert_eq!(
            parsed.for_server("99"),
            ServerPrivacy {
                direct_messages: false,
                ..ServerPrivacy::default()
            }
        );
        // Unknown/unrelated field 4 stays intact.
        let raw = privacy_field(&encoded).expect("raw privacy");
        assert!(
            fields(&raw).any(|(n, v)| n == 4 && matches!(v, Field::Varint(1))),
            "preserved unrelated privacy field"
        );

        // Re-enabling everything for server 10 removes it while keeping server 99.
        let restored = write_server_privacy(&raw, "10", ServerPrivacy::default());
        let parsed = read_privacy(&encode_privacy(&restored)).expect("restored");
        assert_eq!(parsed.restricted_guilds, ["99"]);
        assert!(parsed.message_request_restricted_guilds.is_empty());
        assert!(parsed.activity_restricted_guilds.is_empty());
        assert_eq!(parsed.for_server("10"), ServerPrivacy::default());
    }
}
