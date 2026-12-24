//! Discord's permissions as a channel's or category's Permissions page
//! lists them (`generateChannelPermissionSpec`): its groups for each kind
//! of channel, in its order, with Discord's titles and descriptions for a
//! channel, which differ from a role's. Those only behind Discord's
//! experiments aren't listed.

use crate::chat::ChannelKind;
use crate::i18n::later;

const GENERAL: &[u32] = &[10, 4, 28, 29];
const MEMBERSHIP: &[u32] = &[0];
const TEXT: &[u32] = &[
    11, 38, 35, 36, 14, 15, 6, 18, 37, 17, 13, 51, 52, 34, 16, 12, 46, 49,
];
const VOICE: &[u32] = &[20, 21, 9, 42, 45, 25, 8, 22, 23, 24, 48];
const VOICE_CHAT: &[u32] = &[11, 14, 15, 6, 18, 37, 17, 13, 52, 16, 12, 46, 49];
const EVENTS: &[u32] = &[44, 33];
const APPS: &[u32] = &[31, 39, 50];

/// The groups of permissions a channel of `kind` shows, as headings with
/// their permissions' bit numbers.
pub fn channel_groups(kind: ChannelKind) -> &'static [(&'static str, &'static [u32])] {
    match kind {
        ChannelKind::Text => {
            const {
                &[
                    (later("General Channel Permissions"), GENERAL),
                    (later("Membership Permissions"), MEMBERSHIP),
                    (later("Text Channel Permissions"), TEXT),
                    (later("Apps Permissions"), APPS),
                ]
            }
        }
        ChannelKind::Voice => {
            const {
                &[
                    (later("General Channel Permissions"), GENERAL),
                    (later("Membership Permissions"), MEMBERSHIP),
                    (later("Voice Channel Permissions"), VOICE),
                    (later("Voice Channel Chat Permissions"), VOICE_CHAT),
                    (later("Events Permissions"), EVENTS),
                    (later("Apps Permissions"), APPS),
                ]
            }
        }
        ChannelKind::Category => {
            const {
                &[
                    (later("General Category Permissions"), GENERAL),
                    (later("Membership Permissions"), MEMBERSHIP),
                    (later("Text Channel Permissions"), TEXT),
                    (later("Voice Channel Permissions"), VOICE),
                    (later("Apps Permissions"), APPS),
                    (later("Events Permissions"), EVENTS),
                ]
            }
        }
    }
}

/// A permission's title and description in a channel of `kind`, as
/// Discord words them there; `everyone` when it's @everyone's overwrite.
pub fn channel_permission(
    bit: u32,
    kind: ChannelKind,
    everyone: bool,
) -> (&'static str, &'static str) {
    use ChannelKind::{Category, Voice};
    let category = kind == Category;
    // Most read "these channels" for a category, "this channel" otherwise.
    let these = |one: &'static str, many: &'static str| if category { many } else { one };
    match bit {
        10 => (
            these(later("View Channel"), later("View Channels")),
            match (everyone, kind) {
                (true, Category) => later(
                    "Allows members to view these channels by default. Disabling this for @everyone will make text channels private. Disabling this and the Connect permission for @everyone will make voice channels private.",
                ),
                (true, Voice) => later(
                    "Allows members to view this channel by default. Disabling this and the Connect permission for @everyone will make this channel private.",
                ),
                (true, _) => later(
                    "Allows members to view this channel by default. Disabling this for @everyone will make this channel private.",
                ),
                (false, _) => these(
                    later("Allows members to view this channel by default."),
                    later("Allows members to view these channels by default."),
                ),
            },
        ),
        4 => (
            these(later("Manage Channel"), later("Manage Channels")),
            match kind {
                Category => later(
                    "Allows members to change these channels’ name, description, and text / voice settings. They can also delete these channels.",
                ),
                Voice => later(
                    "Allows members to change this channel’s name, description, and voice settings. They can also delete the channel.",
                ),
                _ => later(
                    "Allows members to change this channel’s name, description, and text settings. They can also delete the channel.",
                ),
            },
        ),
        28 => (
            later("Manage Permissions"),
            these(
                later("Allows members to change this channel’s permissions."),
                later("Allows members to change these channels’ permissions."),
            ),
        ),
        29 => (
            later("Manage Webhooks"),
            these(
                later(
                    "Allows members to create, edit, or delete webhooks in this channel, which can post messages from other apps or sites.",
                ),
                later(
                    "Allows members to create, edit, or delete webhooks in these channels, which can post messages from other apps or sites.",
                ),
            ),
        ),
        0 => (
            later("Create Invite"),
            match kind {
                Category => later(
                    "Allows members to invite new people to this server via a direct invite link to these channels.",
                ),
                Voice => later(
                    "Allows members to invite new people to this server via a direct invite link to this channel. The recipient will automatically join the voice channel if they have permission to connect.",
                ),
                _ => later(
                    "Allows members to invite new people to this server via a direct invite link to this channel.",
                ),
            },
        ),
        11 => (
            these(
                later("Send Messages"),
                later("Send Messages and Create Posts"),
            ),
            these(
                later("Allows members to send messages in this channel."),
                later("Allow members to send messages and create posts in these channels."),
            ),
        ),
        14 => (
            later("Embed Links"),
            these(
                later("Allows links that members share to show embedded content in this channel."),
                later(
                    "Allows links that members share to show embedded content in these channels.",
                ),
            ),
        ),
        15 => (
            later("Attach Files"),
            these(
                later("Allows members to upload files or media in this channel."),
                later("Allows members to upload files or media in these channels."),
            ),
        ),
        6 => (
            later("Add Reactions"),
            match kind {
                Category => later(
                    "Allows members to add new emoji reactions to a message in these channels. If this permission is disabled, members can still react using any existing reactions on a message.",
                ),
                Voice => later(
                    "Allows members to add new emoji reactions to a message in this channel and send reactions in voice channels. If this permission is disabled, members can still react using any existing reactions on a message.",
                ),
                _ => later(
                    "Allows members to add new emoji reactions to a message in this channel. If this permission is disabled, members can still react using any existing reactions on a message.",
                ),
            },
        ),
        18 => (
            later("Use External Emoji"),
            these(
                later(
                    "Allows members to use emoji from other servers in this channel, if they’re a Discord Nitro member.",
                ),
                later(
                    "Allows members to use emoji from other servers in these channels, if they’re a Discord Nitro member.",
                ),
            ),
        ),
        37 => (
            later("Use External Stickers"),
            these(
                later(
                    "Allows members to use stickers from other servers in this channel, if they’re a Discord Nitro member.",
                ),
                later(
                    "Allows members to use stickers from other servers in these channels, if they’re a Discord Nitro member.",
                ),
            ),
        ),
        17 => (
            later("Mention @everyone, @here, and All Roles"),
            these(
                later(
                    "Allows members to use @everyone or @here (only online members) in this channel. They can also @mention all roles in this channel, even if the role’s “Allow anyone to mention this role” permission is disabled.",
                ),
                later(
                    "Allows members to use @everyone or @here (only online members) in these channels. They can also @mention all roles in these channels, even if the role’s “Allow anyone to mention this role” permission is disabled.",
                ),
            ),
        ),
        13 => (
            later("Manage Messages"),
            these(
                later(
                    "Allows members to delete or remove embeds from messages by other members in this channel.",
                ),
                later(
                    "Allows members to delete or remove embeds from messages by other members in these channels.",
                ),
            ),
        ),
        51 => (
            later("Pin Messages"),
            these(
                later("Allows members to pin or unpin any message in this channel."),
                later("Allows members to pin or unpin any message in these channels."),
            ),
        ),
        52 => (
            later("Bypass Slowmode"),
            these(
                later(
                    "Allows members to send messages in this channel without being affected by slowmode.",
                ),
                later(
                    "Allows members to send messages in these channels without being affected by slowmode.",
                ),
            ),
        ),
        16 => (
            later("Read Message History"),
            these(
                later(
                    "Allows members to read previous messages sent in this channel. If this permission is disabled, members only see messages sent when they are online.",
                ),
                later(
                    "Allows members to read previous messages sent in these channels. If this permission is disabled, members only see messages sent when they are online.",
                ),
            ),
        ),
        12 => (
            later("Send Text-to-Speech Messages"),
            these(
                later(
                    "Allows members to send text-to-speech messages in this channel by starting a message with /tts. These messages can be heard by anyone focused on this channel.",
                ),
                later(
                    "Allows members to send text-to-speech messages in these channels by starting a message with /tts. These messages can be heard by anyone focused on that channel.",
                ),
            ),
        ),
        31 => (
            later("Use Application Commands"),
            these(
                later(
                    "Allows members to use commands from applications in this channel, including slash commands and context menu commands.",
                ),
                later(
                    "Allows members to use commands from applications in these channels, including slash commands and context menu commands.",
                ),
            ),
        ),
        46 => (
            later("Send Voice Messages"),
            these(
                later(
                    "Allows members to send voice messages in this channel. Requires the \"Attach Files\" permission as well.",
                ),
                later(
                    "Allows members to send voice messages in these channels. Requires the \"Attach Files\" permission as well.",
                ),
            ),
        ),
        49 => (
            later("Create Polls"),
            these(
                later("Allows members to create polls in this channel."),
                later("Allows members to create polls in these channels."),
            ),
        ),
        20 => (
            later("Connect"),
            match (everyone, category) {
                (true, true) => later(
                    "Allows members to join these voice channels and hear others. Disabling this and the View Channel permissions for @everyone will make these channels private.",
                ),
                (true, false) => later(
                    "Allows members to join this voice channel and hear others. Disabling this and the View Channel permissions for @everyone will make this channel private.",
                ),
                (false, true) => {
                    later("Allows members to join these voice channels and hear others.")
                }
                (false, false) => {
                    later("Allows members to join this voice channel and hear others.")
                }
            },
        ),
        21 => (
            later("Speak"),
            these(
                later(
                    "Allows members to talk in this voice channel. If this permission is disabled, members are default muted until somebody with the “Mute Members” permission un-mutes them.",
                ),
                later(
                    "Allows members to talk in these voice channels. If this permission is disabled, members are default muted until somebody with the “Mute Members” permission un-mutes them.",
                ),
            ),
        ),
        9 => (
            later("Video"),
            these(
                later(
                    "Allows members to share their video, screen share, or stream a game in this voice channel.",
                ),
                later(
                    "Allows members to share their video, screen share, or stream a game in these voice channels.",
                ),
            ),
        ),
        39 => (
            later("Use Activities"),
            these(
                later("Allows members to use Activities in this channel."),
                later("Allows members to use Activities in these channels."),
            ),
        ),
        50 => (
            later("Use External Apps"),
            these(
                later(
                    "Allows apps that members have added to their account to post messages in this channel. When disabled, the messages will be private.",
                ),
                later(
                    "Allows apps that members have added to their account to post messages in these channels. When disabled, the messages will be private.",
                ),
            ),
        ),
        42 => (
            later("Use Soundboard"),
            these(
                later(
                    "Allows members to send sounds from server soundboard in this voice channel.",
                ),
                later(
                    "Allows members to send sounds from server soundboard in these voice channels.",
                ),
            ),
        ),
        45 => (
            later("Use External Sounds"),
            later(
                "Allows members to use sounds from other servers, if they're a Discord Nitro member.",
            ),
        ),
        25 => (
            later("Use Voice Activity"),
            these(
                later(
                    "Allows members to speak in this voice channel by simply talking. If this permission is disabled, members are required to use Push-to-talk. Good for controlling background noise or noisy members.",
                ),
                later(
                    "Allows members to speak in these voice channels by simply talking. If this permission is disabled, members are required to use Push-to-talk. Good for controlling background noise or noisy members.",
                ),
            ),
        ),
        8 => (
            later("Priority Speaker"),
            these(
                later(
                    "Allows members to be more easily heard in this voice channel. When activated, the volume of others without this permission will be automatically lowered. Priority Speaker is activated by using the Push to Talk (Priority) keybind.",
                ),
                later(
                    "Allows members to be more easily heard in these voice channels. When activated, the volume of others without this permission will be automatically lowered. Priority Speaker is activated by using the Push to Talk (Priority) keybind.",
                ),
            ),
        ),
        22 => (
            later("Mute Members"),
            these(
                later("Allows members to mute other members in this voice channel for everyone."),
                later("Allows members to mute other members in these voice channels for everyone."),
            ),
        ),
        23 => (
            later("Deafen Members"),
            these(
                later(
                    "Allows members to deafen other members in this voice channel, which means they won’t be able to speak or hear others.",
                ),
                later(
                    "Allows members to deafen other members in these voice channels, which means they won’t be able to speak or hear others.",
                ),
            ),
        ),
        24 => (
            later("Move Members"),
            these(
                later(
                    "Allows members to disconnect other members from this channel. They will also be able to move somebody into other channels that they have this permission in.",
                ),
                later(
                    "Allows members to disconnect other members from these channels. They will also be able to move somebody into other channels that they have this permission in.",
                ),
            ),
        ),
        34 => (
            these(later("Manage Threads"), later("Manage Threads and Posts")),
            these(
                later(
                    "Allows members to rename, delete, close, and turn on slow mode for threads in this channel. They can also view private threads.",
                ),
                later(
                    "Allows members to rename, delete, close, and turn on slow mode for threads and posts in these channels. They can also view private threads.",
                ),
            ),
        ),
        35 => (
            later("Create Public Threads"),
            these(
                later("Allow members to create threads that everyone in this channel can view."),
                later("Allow members to create threads that everyone in these channels can view."),
            ),
        ),
        36 => (
            later("Create Private Threads"),
            these(
                later("Allow members to create invite-only threads in this channel."),
                later("Allow members to create invite-only threads in these channels."),
            ),
        ),
        38 => (
            these(
                later("Send Messages in Threads"),
                later("Send Messages in Threads and Posts"),
            ),
            these(
                later("Allow members to send messages in threads under this channel."),
                later("Allow members to send messages in threads and posts under these channels."),
            ),
        ),
        33 => (
            later("Manage Events"),
            these(
                later("Allows members to edit and cancel events in this channel."),
                later("Allows members to edit and cancel events in these channels."),
            ),
        ),
        44 => (
            later("Create Events"),
            these(
                later("Allows members to create events in this channel."),
                later("Allows members to create events in these channels."),
            ),
        ),
        48 => (
            later("Set Voice Channel Status"),
            later("Allows members to create and edit voice channel status."),
        ),
        _ => ("", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_lists_discords_permissions_each_with_its_words() {
        let count = |kind| -> usize {
            channel_groups(kind)
                .iter()
                .map(|(_, bits)| bits.len())
                .sum()
        };
        assert_eq!(
            (
                count(ChannelKind::Text),
                count(ChannelKind::Voice),
                count(ChannelKind::Category)
            ),
            (26, 34, 39)
        );
        for kind in [ChannelKind::Text, ChannelKind::Voice, ChannelKind::Category] {
            for (_, bits) in channel_groups(kind) {
                for &bit in *bits {
                    let (title, description) = channel_permission(bit, kind, false);
                    assert!(!title.is_empty() && !description.is_empty(), "{bit}");
                }
            }
        }
        assert_eq!(
            channel_permission(10, ChannelKind::Text, true).1,
            "Allows members to view this channel by default. Disabling this for @everyone will make this channel private."
        );
        assert_eq!(
            channel_permission(4, ChannelKind::Category, false).0,
            "Manage Channels"
        );
    }
}
