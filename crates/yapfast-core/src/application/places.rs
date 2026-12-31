//! The menus of Discord servers, their categories and their channels: what
//! they offer beyond a conversation's menu, by what this account may do
//! there and how the server notifies it. A server's header opens the same
//! choices as its menu in the rail, in the order Discord's dropdown has.

use super::*;
use crate::chat::{ChannelKind, ChannelSettings, Permission, ServerNotifications};

#[cfg(feature = "discord")]
enum PersonInvite<'a> {
    Channel { guild: &'a str, channel: &'a str },
    Vanity(&'a str),
}

/// A Discord category as the channel list heads its channels with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedCategory {
    /// Its room id, which its menu takes.
    pub id: String,
    pub name: String,
    /// No channel sits in it, so it shows as its heading alone.
    pub empty: bool,
}

/// The server menu's choices its header's dropdown lists, in its order.
const HEADER: [MenuChoice; 12] = [
    MenuChoice::ServerBoost,
    MenuChoice::Invite,
    MenuChoice::ServerSettings,
    MenuChoice::CreateChannel,
    MenuChoice::CreateCategory,
    MenuChoice::ServerNotifications,
    MenuChoice::ServerPrivacy,
    MenuChoice::EditServerProfile,
    MenuChoice::ShowAllChannels,
    MenuChoice::HideMuted,
    MenuChoice::LeaveServer,
    MenuChoice::CopyId,
];

/// A Discord server's privacy settings dialog: DMs, message requests,
/// activity status, and activity joining.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPrivacyDialog {
    /// The server's id (`discord:{guild}`) and name.
    pub server: String,
    pub name: String,
    pub privacy: chat::ServerPrivacy,
    pub saving: bool,
    pub error: Option<String>,
}

/// Asks before leaving a Discord server or group DM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaveDialog {
    /// The server's or group's id and name.
    pub place: String,
    pub name: String,
    /// A group DM, which its dialog offers to leave `silent`ly, without
    /// telling its other members.
    pub group: bool,
    pub silent: bool,
    pub leaving: bool,
    pub error: Option<String>,
}

/// The slowmodes Discord's channel settings offer, in seconds: off, then
/// 5 seconds to 6 hours.
pub const SLOWMODES: [u32; 14] = [
    0, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21_600,
];
/// The longest name and topic Discord's channel settings take.
pub(super) const CHANNEL_NAME_LIMIT: usize = 100;
pub(super) const CHANNEL_TOPIC_LIMIT: usize = 1024;

/// A dialog that makes, changes or deletes a Discord channel or category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelDialog {
    pub ask: ChannelAsk,
    /// The server's id and name.
    pub server: String,
    pub server_name: String,
    /// The name of what it's about: the channel or category, or for one to
    /// make, the category it goes in; empty for none.
    pub name: String,
    /// What it makes, changes or deletes.
    pub kind: ChannelKind,
    /// Its settings as they stand; none while Discord sends them.
    pub settings: Option<ChannelSettings>,
    pub saving: bool,
    pub error: Option<String>,
}

/// What a [`ChannelDialog`] does, with the room id of the channel or
/// category it's about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelAsk {
    /// Make one, inside this category, if any.
    Create {
        parent: Option<String>,
    },
    /// Make a copy of this channel.
    Duplicate(String),
    EditThread(String),
    EditThreadTags(String),
    ArchiveThread {
        room: String,
        archived: bool,
    },
    Delete(String),
}

/// How long an invite lasts, in seconds, as Discord's invite dialog offers:
/// 30 minutes, an hour, 6 and 12 hours, a day, 7 days, and for good.
pub const INVITE_AGES: [u32; 7] = [1800, 3600, 21_600, 43_200, 86_400, 604_800, 0];
/// How many times an invite works, any number first.
pub const INVITE_USES: [u32; 7] = [0, 1, 5, 10, 25, 50, 100];
/// What a new invite dialog's link starts with, as in Discord: 7 days, any
/// number of times.
const FIRST_INVITE: (u32, u32) = (604_800, 0);

/// An invite dialog: where it invites to, and the link Discord made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteDialog {
    /// The server's name.
    pub server: String,
    /// The channel the link lands people in, by its room id, and its name.
    pub room: String,
    pub channel: String,
    pub voice: bool,
    /// How long the link lasts, in seconds, 0 for good, and how many times
    /// it works, 0 for any number.
    pub max_age: u32,
    pub max_uses: u32,
    /// The link, once Discord made it.
    pub link: Option<String>,
    pub making: bool,
    pub error: Option<String>,
}

impl Application {
    /// What the menu of a listed server, Discord category or conversation
    /// offers, in order; nothing for one Yapfast doesn't know. A Discord
    /// server's and its categories' menus offer what this account may do
    /// there, as Discord's do.
    pub fn menu_choices(&self, id: &str) -> Vec<MenuChoice> {
        let listed = self.state.menu_choices(id);
        if self.state.preview {
            return listed;
        }
        if self.discord_server(id) {
            return self.discord_server_choices(id, &listed);
        }
        if self.state.is_folder(id) {
            return self.folder_choices(id, listed);
        }
        if self.is_forum_post(id) {
            return self.forum_post_choices(id, &listed);
        }
        if self.is_thread(id) {
            return self.discord_channel_choices(id, &listed);
        }
        if self.state.is_category(id) {
            return self.category_choices(id, &listed);
        }
        if self.discord_channel(id) {
            return self.discord_channel_choices(id, &listed);
        }
        let mut listed = listed;
        // A one-to-one Discord DM's menu invites its person, and offers
        // the apps' user commands for them once the DM's index came.
        if let Some(person) = self.state.rooms.iter().find_map(|room| {
            (room.id == id && room.direct && !room.request && room.network == Network::Discord)
                .then_some(room.person.as_deref())
                .flatten()
        }) {
            self.offer_invite(person, &mut listed);
            self.offer_apps(id, person, &mut listed);
        }
        listed
    }

    /// A forum post's menu is ordered independently of ordinary threads.
    fn forum_post_choices(&self, id: &str, listed: &[MenuChoice]) -> Vec<MenuChoice> {
        let mut choices = Vec::new();
        if listed.contains(&MenuChoice::MarkRead) || self.forum_post_unread(id) {
            choices.push(MenuChoice::MarkRead);
        }
        if self.state.discord_online && self.forum_post_visible(id) {
            choices.push(if self.state.is_channel_favorite(id) {
                MenuChoice::RemoveFavorite
            } else {
                MenuChoice::AddFavorite
            });
        }
        choices.push(MenuChoice::CopyLink);
        if let Some((joined, archived)) = self.thread_state(id) {
            if self.state.discord_online && joined {
                choices.extend([MenuChoice::ChannelMute, MenuChoice::ChannelNotifications]);
            }
            if self.state.discord_online && !archived {
                choices.push(if joined {
                    MenuChoice::LeaveThread
                } else {
                    MenuChoice::JoinThread
                });
            }
        }
        choices.extend(self.thread_edit_choices(id));
        choices.push(MenuChoice::CopyId);
        choices
    }

    fn listed_forum_post(&self, id: &str) -> Option<&crate::chat::ListedThread> {
        let list = &self.state.forum()?.list;
        list.archived
            .iter()
            .chain(
                list.search
                    .iter()
                    .filter_map(|search| search.found.as_ref()?.as_ref().ok())
                    .flatten(),
            )
            .find(|post| post.room == id)
    }

    fn forum_post_visible(&self, id: &str) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, Some(channel), _)) = self.discord_place(id)
            && let Some(thread) = server.channel(channel)
        {
            return thread.marks.access != yapfast_discord::ready::Access::Hidden;
        }
        self.listed_forum_post(id).is_some()
    }

    /// A post may have a read state even if its thread isn't in the sidebar.
    fn forum_post_unread(&self, room: &str) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, Some(id), _)) = self.discord_place(room) {
            return server.channel(id).is_some_and(|thread| {
                thread.marks.opened && (thread.marks.unread || thread.marks.mentions > 0)
            });
        }
        let _ = room;
        false
    }

    /// What a Discord server's header opens: the choices of its menu that
    /// Discord's dropdown lists, in that order, so the two agree.
    pub fn header_choices(&self, server: &str) -> Vec<MenuChoice> {
        if !self.discord_server(server) {
            return vec![];
        }
        let mut offered = self.menu_choices(server);
        // Every Discord server has boosts to show, while Discord is there.
        if self.state.discord_online {
            offered.push(MenuChoice::ServerBoost);
        }
        HEADER
            .into_iter()
            .filter(|choice| offered.contains(choice))
            .collect()
    }

    /// A listed Discord server.
    fn discord_server(&self, id: &str) -> bool {
        self.state
            .servers
            .iter()
            .any(|server| server.discord && server.id == id)
    }

    /// A listed channel of a Discord server.
    fn discord_channel(&self, id: &str) -> bool {
        discord::parse_room(id).is_some_and(|(guild, _)| guild != discord::DM_GUILD)
            && self
                .state
                .rooms
                .iter()
                .any(|room| room.id == id && !room.direct)
    }

    /// The server menu: marking it read, inviting, its notifications, then
    /// copying.
    fn discord_server_choices(&self, id: &str, listed: &[MenuChoice]) -> Vec<MenuChoice> {
        let mut choices = vec![];
        if listed.contains(&MenuChoice::MarkRead) {
            choices.push(MenuChoice::MarkRead);
        }
        if self.state.discord_online && self.invite_channel(id).is_some() {
            choices.push(MenuChoice::Invite);
        }
        // Discord takes changes only while it's connected.
        if self.state.discord_online
            && let Some(notifications) = self.server_notifications(id)
        {
            choices.push(if notifications.own.muted {
                MenuChoice::UnmuteServer
            } else {
                MenuChoice::MuteServer
            });
            choices.push(MenuChoice::ServerNotifications);
            choices.push(MenuChoice::ServerPrivacy);
            if notifications.show_all.is_some() {
                choices.push(MenuChoice::ShowAllChannels);
            }
            choices.push(MenuChoice::HideMuted);
        }
        if self.state.discord_online && !self.settings_sections(id).is_empty() {
            choices.push(MenuChoice::ServerSettings);
        }
        // One's own profile there, which anyone may change something of.
        if self.state.discord_online && self.state.discord_user.is_some() {
            choices.push(MenuChoice::EditServerProfile);
        }
        if self.manages(id) {
            choices.extend([MenuChoice::CreateChannel, MenuChoice::CreateCategory]);
        }
        if self.state.discord_online && self.may_leave(id) {
            choices.push(MenuChoice::LeaveServer);
        }
        choices.extend([MenuChoice::CopyLink, MenuChoice::CopyId]);
        choices
    }

    /// A rail folder's menu: marking it read, as Discord's does, then the
    /// notifications of all its servers at once, while Discord is connected
    /// and knows each one's, and Folder Settings. Unmute shows once every one
    /// of them is muted.
    fn folder_choices(&self, id: &str, mut listed: Vec<MenuChoice>) -> Vec<MenuChoice> {
        let notifications: Option<Vec<_>> = self
            .folder_notifications(id)
            .map(|(_, notifications)| notifications)
            .collect();
        if let (true, Some(all)) = (self.state.discord_online, notifications)
            && !all.is_empty()
        {
            listed.push(if all.iter().all(|known| known.own.muted) {
                MenuChoice::UnmuteFolder
            } else {
                MenuChoice::MuteFolder
            });
            listed.push(MenuChoice::FolderNotifications);
        }
        if self.state.discord_online {
            listed.push(MenuChoice::FolderSettings);
        }
        listed
    }

    /// How each Discord server of a rail folder notifies this account, by
    /// its server id, in the rail's order; none for one Yapfast doesn't
    /// know the settings of.
    pub fn folder_notifications<'a>(
        &'a self,
        folder: &'a str,
    ) -> impl Iterator<Item = (&'a str, Option<ServerNotifications>)> + 'a {
        self.state
            .folder_servers(folder)
            .filter(|server| server.discord)
            .map(|server| (server.id.as_str(), self.server_notifications(&server.id)))
    }

    /// Whether this account may leave a Discord server: any but one it
    /// owns, which Discord asks to hand on or delete instead.
    fn may_leave(&self, id: &str) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, None, me)) = self.discord_place(id) {
            return server.owner_id.as_deref() != Some(me);
        }
        let _ = id;
        false
    }

    /// Asks before leaving a Discord server, from its menu.
    pub(super) fn ask_leave(&mut self, server: String) -> Vec<Effect> {
        if !self
            .menu_choices(&server)
            .contains(&MenuChoice::LeaveServer)
        {
            return vec![];
        }
        let name = self
            .state
            .servers
            .iter()
            .find(|known| known.id == server)
            .map(|known| known.name.clone())
            .unwrap_or_default();
        self.state.leave = Some(LeaveDialog {
            place: server,
            name,
            group: false,
            silent: false,
            leaving: false,
            error: None,
        });
        vec![]
    }

    /// Leaves the server or group DM the dialog asked about. A server's
    /// GUILD_DELETE takes it out of the list, and Yapfast to the DMs if it
    /// was open; a group's CHANNEL_DELETE takes it out of the DM list.
    pub(super) fn leave(&mut self) -> Vec<Effect> {
        let Some(dialog) = self.state.leave.as_mut().filter(|dialog| !dialog.leaving) else {
            return vec![];
        };
        dialog.leaving = true;
        dialog.error = None;
        let place = dialog.place.clone();
        let command = if dialog.group {
            DiscordCommand::LeaveGroup {
                room: place,
                silent: dialog.silent,
            }
        } else {
            DiscordCommand::LeaveServer { server: place }
        };
        vec![Effect::Backend(Command::Discord(command))]
    }

    pub(super) fn left(&mut self, place: String, result: Result<(), String>) {
        let Some(dialog) = self
            .state
            .leave
            .as_mut()
            .filter(|dialog| dialog.leaving && dialog.place == place)
        else {
            return;
        };
        match result {
            Ok(()) => self.state.leave = None,
            Err(error) => {
                dialog.leaving = false;
                dialog.error = Some(error);
            }
        }
    }

    /// This account's effective privacy settings for a Discord server.
    pub fn server_privacy(&self, server: &str) -> chat::ServerPrivacy {
        #[cfg(feature = "discord")]
        {
            let Some(guild) = discord::parse_server(server) else {
                return chat::ServerPrivacy::default();
            };
            let Some(snapshot) = self.discord.as_deref() else {
                return chat::ServerPrivacy::default();
            };
            let p = snapshot.privacy.for_server(guild);
            chat::ServerPrivacy {
                direct_messages: p.direct_messages,
                message_requests: p.message_requests,
                activity_status: p.activity_status,
                activity_joining: p.activity_joining,
            }
        }
        #[cfg(not(feature = "discord"))]
        {
            let _ = server;
            chat::ServerPrivacy::default()
        }
    }

    /// Opens the Privacy Settings dialog for a Discord server.
    pub(super) fn open_server_privacy(&mut self, server: String) -> Vec<Effect> {
        if !self.state.discord_online || !self.discord_server(&server) {
            return vec![];
        }
        let name = self
            .state
            .servers
            .iter()
            .find(|listed| listed.id == server)
            .map(|listed| listed.name.clone())
            .unwrap_or_default();
        let privacy = self.server_privacy(&server);
        self.state.server_privacy = Some(ServerPrivacyDialog {
            server,
            name,
            privacy,
            saving: false,
            error: None,
        });
        vec![]
    }

    /// Saves updated privacy switches for the open Privacy Settings dialog.
    pub(super) fn set_server_privacy(&mut self, privacy: chat::ServerPrivacy) -> Vec<Effect> {
        let Some(dialog) = self.state.server_privacy.as_mut() else {
            return vec![];
        };
        if dialog.saving || dialog.privacy == privacy {
            return vec![];
        }
        dialog.privacy = privacy;
        dialog.saving = true;
        dialog.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SetServerPrivacy {
                server: dialog.server.clone(),
                privacy,
            },
        ))]
    }

    pub(super) fn server_privacy_saved(&mut self, server: String, result: Result<(), String>) {
        let fallback = self.server_privacy(&server);
        let Some(dialog) = self
            .state
            .server_privacy
            .as_mut()
            .filter(|dialog| dialog.server == server)
        else {
            return;
        };
        dialog.saving = false;
        if let Err(error) = result {
            dialog.privacy = fallback;
            dialog.error = Some(error);
        }
    }

    /// Whether this account may create a channel in a category, for the "+" on
    /// its heading.
    pub fn may_create_channel(&self, category: &str) -> bool {
        !category.is_empty()
            && !self.state.preview
            && self.state.is_category(category)
            && self.manages(category)
    }

    /// Whether this account may make, change and delete channels in a
    /// Discord server, category or channel, while Discord takes it.
    fn manages(&self, place: &str) -> bool {
        self.state.discord_online && self.may(place, Permission::ManageChannels)
    }

    /// Whether a channel's or category's settings have a page this account
    /// may change: Overview with Manage Channels, Permissions with Manage
    /// Permissions there.
    fn edits(&self, place: &str) -> bool {
        !self.channel_sections(place).is_empty()
    }

    /// A Discord channel's menu: a conversation's, with inviting to it and
    /// pinning it before its link, and its notifications after, as in
    /// Discord's menu.
    fn discord_channel_choices(&self, id: &str, listed: &[MenuChoice]) -> Vec<MenuChoice> {
        let mut choices = listed.to_vec();
        if let Some((joined, archived)) = self.thread_state(id) {
            if !choices.contains(&MenuChoice::CopyLink) {
                choices = vec![MenuChoice::CopyLink, MenuChoice::CopyId];
            }
            let at = choices
                .iter()
                .position(|choice| *choice == MenuChoice::CopyLink)
                .unwrap_or(choices.len());
            choices.splice(at..at, self.thread_edit_choices(id));
            if self.state.discord_online && joined {
                choices.splice(
                    at..at,
                    [MenuChoice::ChannelMute, MenuChoice::ChannelNotifications],
                );
            }
            if self.state.discord_online && !archived {
                let at = usize::from(choices.first() == Some(&MenuChoice::MarkRead));
                choices.insert(
                    at,
                    if joined {
                        MenuChoice::LeaveThread
                    } else {
                        MenuChoice::JoinThread
                    },
                );
            }
            return choices;
        }
        if self.state.discord_online
            && self.invite_channel(id).is_some()
            && let Some(at) = choices
                .iter()
                .position(|choice| *choice == MenuChoice::CopyLink)
        {
            choices.insert(at, MenuChoice::Invite);
        }
        // Pinning it goes between inviting to it and its link, as in
        // Discord's menu; Discord takes it only while connected.
        if self.state.discord_online
            && let Some(at) = choices
                .iter()
                .position(|choice| *choice == MenuChoice::CopyLink)
        {
            choices.insert(
                at,
                if self.channel_pinned(id) {
                    MenuChoice::UnpinChannel
                } else {
                    MenuChoice::PinChannel
                },
            );
        }
        // Then adding it to the channel list or taking it off, while the
        // list shows only the channels followed.
        if let Some(choice) = self.list_choice(id)
            && let Some(at) = choices
                .iter()
                .position(|choice| *choice == MenuChoice::CopyLink)
        {
            choices.insert(at, choice);
        }
        let notifying: Vec<MenuChoice> = choices
            .extract_if(.., |choice| {
                matches!(
                    choice,
                    MenuChoice::ChannelMute | MenuChoice::ChannelNotifications
                )
            })
            .collect();
        let at = choices
            .iter()
            .position(|choice| *choice == MenuChoice::CopyLink)
            .map_or(choices.len(), |at| at + 1);
        choices.splice(at..at, notifying);
        // Managing it goes after its notifications, before its id.
        let mut managing = vec![];
        if self.edits(id) {
            managing.push(MenuChoice::EditChannel);
        }
        if self.manages(id) {
            managing.push(MenuChoice::DuplicateChannel);
        }
        let around = self
            .category_of(id)
            .or_else(|| discord::parse_room(id).map(|(guild, _)| discord::server_id(guild)));
        if around.is_some_and(|place| self.manages(&place)) {
            managing.push(MenuChoice::CreateChannel);
        }
        if self.manages(id) {
            managing.push(MenuChoice::DeleteChannel);
        }
        // Taking it off Favorites goes after managing it, before its id, as
        // in Discord's channel menus.
        managing.extend(choices.extract_if(.., |choice| *choice == MenuChoice::RemoveFavorite));
        let at = choices
            .iter()
            .position(|choice| *choice == MenuChoice::CopyId)
            .unwrap_or(choices.len());
        choices.splice(at..at, managing);
        choices
    }

    /// Whether Discord knows this room as a thread.
    pub fn is_thread(&self, room: &str) -> bool {
        self.thread_state(room).is_some()
    }

    fn thread_edit_choices(&self, room: &str) -> Vec<MenuChoice> {
        #[cfg(feature = "discord")]
        if self.state.discord_online
            && let Some((server, Some(id), me)) = self.discord_place(room)
            && let Some(channel) = server.server.channel(id)
            && let Some(thread) = channel.thread.as_ref()
        {
            use yapfast_discord::ready::permission::{
                MANAGE_THREADS, SEND_MESSAGES, SEND_MESSAGES_IN_THREADS,
            };
            let held = server.channel_permissions(channel, me, &server.marks.roles);
            let manages = held & MANAGE_THREADS != 0;
            let owns = thread.owner.as_deref() == Some(me);
            let mut choices = vec![];
            if !thread.archived && (manages || owns && !thread.locked) {
                choices.push(MenuChoice::EditThread);
                if channel
                    .parent
                    .as_deref()
                    .and_then(|parent| server.server.channel(parent))
                    .and_then(|parent| parent.forum.as_deref())
                    .is_some_and(|forum| forum.tags.iter().any(|tag| manages || !tag.moderated))
                {
                    choices.push(MenuChoice::EditThreadTags);
                }
                choices.push(MenuChoice::CloseThread);
            }
            // Discord checks both send permissions for an unlocked thread,
            // even for someone who hasn't joined it.
            let send = SEND_MESSAGES | SEND_MESSAGES_IN_THREADS;
            let reopens = if thread.locked {
                manages
            } else {
                held & send == send
            };
            if thread.archived && reopens {
                choices.push(MenuChoice::ReopenThread);
            }
            if manages {
                choices.push(MenuChoice::DeleteChannel);
            }
            return choices;
        }
        let _ = room;
        vec![]
    }

    /// Whether this thread belongs to a forum or media channel.
    pub fn is_forum_post(&self, room: &str) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, Some(id), _)) = self.discord_place(room)
            && let Some(thread) = server
                .server
                .channel(id)
                .filter(|channel| channel.thread.is_some())
        {
            return server
                .parent(thread)
                .is_some_and(|parent| parent.forum.is_some());
        }
        self.listed_forum_post(room).is_some()
    }

    /// The forum's available tags and the post's current selection.
    pub fn thread_tags(&self, room: &str) -> Option<(ForumInfo, Vec<String>)> {
        #[cfg(feature = "discord")]
        {
            let (server, Some(id), _) = self.discord_place(room)? else {
                return None;
            };
            let channel = server.server.channel(id)?;
            let forum =
                self.forum_info(&discord::room_id(&server.id, channel.parent.as_deref()?))?;
            Some((forum, channel.thread.as_ref()?.tags.clone()))
        }
        #[cfg(not(feature = "discord"))]
        {
            let _ = room;
            None
        }
    }
    /// Whether this account is in a Discord thread, and whether it's
    /// archived; none for a room that isn't a thread.
    pub(super) fn thread_state(&self, room: &str) -> Option<(bool, bool)> {
        #[cfg(feature = "discord")]
        {
            let (guild, channel) = discord::parse_room(room)?;
            let snapshot = self.discord.as_ref()?;
            let server = snapshot.servers.iter().find(|server| server.id == guild)?;
            if let Some(known) = server.channel(channel) {
                return known
                    .channel
                    .thread
                    .as_deref()
                    .map(|thread| (thread.joined, thread.archived));
            }
            self.listed_forum_post(room)
                .map(|thread| (thread.joined, thread.archived))
        }
        #[cfg(not(feature = "discord"))]
        {
            let _ = room;
            None
        }
    }

    /// Whether this account follows a Discord thread, by its room id, where
    /// it may join or leave it now: nothing while archived or offline.
    pub fn thread_followed(&self, room: &str) -> Option<bool> {
        let (joined, archived) = self.thread_state(room)?;
        (self.state.discord_online && !archived).then_some(joined)
    }

    /// What a Discord thread header's More menu offers, by its room id, as
    /// Discord's does: the thread's menu, less marking it read.
    pub fn thread_more_choices(&self, room: &str) -> Vec<MenuChoice> {
        let mut choices = self.menu_choices(room);
        choices.retain(|choice| *choice != MenuChoice::MarkRead);
        choices
    }

    /// Joins a Discord thread from a menu, or leaves it. It lists, or
    /// stops listing, once Discord confirms it; one left stays open, as in
    /// Discord's client.
    pub(super) fn join_thread(
        &self,
        room: String,
        join: bool,
        location: &'static str,
    ) -> Vec<Effect> {
        let choice = if join {
            MenuChoice::JoinThread
        } else {
            MenuChoice::LeaveThread
        };
        if !self.menu_choices(&room).contains(&choice) {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::JoinThread {
                room,
                join,
                location,
            },
        ))]
    }

    /// What a Discord channel's or category's menu, by its room id, offers
    /// for the channel list while it shows only the channels this account
    /// follows, as Discord's client offers it: to stop following the
    /// category a channel is followed through, else to add the channel or
    /// category, or to remove it. None while Discord is away, and for a
    /// thread.
    fn list_choice(&self, id: &str) -> Option<MenuChoice> {
        #[cfg(feature = "discord")]
        if self.state.discord_online
            && let Some((server, Some(channel), _)) = self.discord_place(id)
            && server.follows_only()
        {
            let known = server.server.channel(channel);
            if known.is_some_and(|known| known.thread.is_some()) {
                return None;
            }
            let settings = &server.marks.notifications;
            let category = known.and_then(|known| known.parent.as_deref());
            return Some(
                if category.is_some_and(|category| settings.of(category).followed()) {
                    MenuChoice::UnfollowCategory
                } else if settings.of(channel).followed() {
                    MenuChoice::RemoveFromChannelList
                } else {
                    MenuChoice::AddToChannelList
                },
            );
        }
        let _ = id;
        None
    }

    /// Asks Discord to add a channel or category to the channel list that
    /// shows only those this account follows, or to remove it, from its
    /// menu: its override's flags, as Discord's client writes them. The
    /// list changes when Discord confirms it.
    pub(super) fn follow_channel(&self, room: String, follow: bool) -> Vec<Effect> {
        let choice = if follow {
            MenuChoice::AddToChannelList
        } else {
            MenuChoice::RemoveFromChannelList
        };
        if self.list_choice(&room) != Some(choice) {
            return vec![];
        }
        #[cfg(feature = "discord")]
        if let Some((server, Some(channel), _)) = self.discord_place(&room) {
            let flags = server.marks.notifications.of(channel).follow_flags(follow);
            return vec![Effect::Backend(Command::Discord(
                DiscordCommand::FollowChannel { room, flags },
            ))];
        }
        vec![]
    }

    /// Asks Discord to show every channel of a server in its channel list,
    /// or only those this account follows, from the server's menu. Turning
    /// Show All Channels off with nothing followed follows every channel
    /// this account sees, as Discord's client does, so the list doesn't
    /// empty. The list changes when Discord confirms it.
    pub(super) fn show_all_channels(&self, server: String, show: bool) -> Vec<Effect> {
        if !self
            .menu_choices(&server)
            .contains(&MenuChoice::ShowAllChannels)
            || self
                .server_notifications(&server)
                .and_then(|known| known.show_all)
                == Some(show)
        {
            return vec![];
        }
        #[cfg(feature = "discord")]
        if let Some((known, None, _)) = self.discord_place(&server) {
            let settings = &known.marks.notifications;
            let flags = settings.show_all_flags(show);
            let follow = if show || settings.follows_any() {
                vec![]
            } else {
                known
                    .text_channels()
                    .chain(known.voice_channels())
                    .filter(|channel| {
                        channel.marks.access != yapfast_discord::ready::Access::Hidden
                    })
                    .map(|channel| {
                        let flags = settings.of(&channel.id).follow_flags(true);
                        (channel.id.clone(), flags)
                    })
                    .collect()
            };
            return vec![Effect::Backend(Command::Discord(
                DiscordCommand::ShowAllChannels {
                    server,
                    flags,
                    follow,
                },
            ))];
        }
        vec![]
    }

    /// Whether this account pinned a Discord channel, by its room id, to
    /// the top of its server's channel list.
    pub fn channel_pinned(&self, room: &str) -> bool {
        self.state
            .servers
            .iter()
            .any(|server| server.pinned.iter().any(|pinned| pinned == room))
    }

    /// Asks Discord to pin a channel to the top of its server's channel
    /// list, or to unpin it, from its menu: its override's flags with the
    /// pin set or cleared, as Discord's client writes them. The list
    /// changes when Discord confirms it.
    pub(super) fn pin_channel(&self, room: String, pin: bool) -> Vec<Effect> {
        let choice = if pin {
            MenuChoice::PinChannel
        } else {
            MenuChoice::UnpinChannel
        };
        if !self.menu_choices(&room).contains(&choice) {
            return vec![];
        }
        #[cfg(feature = "discord")]
        if let Some((server, Some(channel), _)) = self.discord_place(&room) {
            let flags = server.marks.notifications.of(channel).pin_flags(pin);
            return vec![Effect::Backend(Command::Discord(
                DiscordCommand::PinChannel { room, flags },
            ))];
        }
        vec![]
    }

    /// The channel an invite from a Discord server's or channel's menu
    /// lands people in, by its room id: the channel itself, or for the
    /// server the open channel, else the first in Discord's order, as
    /// Discord's client picks; each only if this account may invite there.
    pub fn invite_channel(&self, place: &str) -> Option<String> {
        let invitable = |room: &str| {
            self.may(room, chat::Permission::ViewChannel)
                && self.may(room, chat::Permission::CreateInvite)
                && !self.state.is_category(room)
        };
        let server = self
            .state
            .servers
            .iter()
            .find(|server| server.discord && server.id == place);
        let Some(server) = server else {
            return invitable(place).then(|| place.to_owned());
        };
        self.state
            .selected
            .iter()
            .filter(|open| server.channels.contains(open))
            .chain(&server.channels)
            .find(|room| invitable(room))
            .cloned()
    }

    pub(super) fn open_invite(&mut self, place: String) -> Vec<Effect> {
        if !self.menu_choices(&place).contains(&MenuChoice::Invite) {
            return vec![];
        }
        let Some(room) = self.invite_channel(&place) else {
            return vec![];
        };
        let listed = self.state.rooms.iter().find(|known| known.id == room);
        let server = self
            .state
            .servers
            .iter()
            .find(|server| server.channels.contains(&room));
        self.state.invite = Some(InviteDialog {
            server: server.map(|server| server.name.clone()).unwrap_or_default(),
            channel: listed.map(|room| room.name.clone()).unwrap_or_default(),
            voice: listed.is_some_and(|room| room.voice),
            room,
            max_age: FIRST_INVITE.0,
            max_uses: FIRST_INVITE.1,
            link: None,
            making: false,
            error: None,
        });
        self.make_invite(FIRST_INVITE.0, FIRST_INVITE.1)
    }

    /// Asks Discord for a new link for the invite dialog, unless one is on
    /// its way or the choices are none Discord's dialog offers.
    pub(super) fn make_invite(&mut self, max_age: u32, max_uses: u32) -> Vec<Effect> {
        let offered = INVITE_AGES.contains(&max_age) && INVITE_USES.contains(&max_uses);
        let Some(invite) = self
            .state
            .invite
            .as_mut()
            .filter(|invite| !invite.making && offered)
        else {
            return vec![];
        };
        invite.max_age = max_age;
        invite.max_uses = max_uses;
        invite.making = true;
        invite.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::CreateInvite {
                room: invite.room.clone(),
                max_age,
                max_uses,
            },
        ))]
    }

    pub(super) fn invite_made(&mut self, room: String, result: Result<String, String>) {
        let Some(invite) = self
            .state
            .invite
            .as_mut()
            .filter(|invite| invite.room == room && invite.making)
        else {
            return;
        };
        invite.making = false;
        match result {
            Ok(code) => invite.link = Some(format!("https://discord.gg/{code}")),
            Err(error) => invite.error = Some(error),
        }
    }

    /// The Discord servers someone's Invite to server submenu lists, in the
    /// rail's order. Only list servers where the action can send an invite.
    /// Skip the server they're shown in. Discord doesn't leave out other
    /// servers they're in. None for oneself, a bot, or someone blocked or
    /// ignored. Built when their menu opens.
    pub fn invite_servers(&self, user: &str) -> Vec<&ChatServer> {
        #[cfg(feature = "discord")]
        {
            let state = &self.state;
            let listed = |list: &[String]| list.iter().any(|listed| listed == user);
            let bot = self
                .discord
                .as_ref()
                .is_some_and(|snapshot| snapshot.names.read().is_bot(user));
            let person = !state.preview
                && state.discord_online
                && !user.starts_with('@')
                && state.relation(user) != Relation::Me
                && !bot
                && !state.is_blocked(user)
                && !listed(&state.discord_ignored);
            if !person {
                return vec![];
            }
            let shown_in = self
                .member_place(user)
                .and_then(discord::parse_room)
                .map(|(guild, _)| guild);
            state
                .servers
                .iter()
                .map(Arc::as_ref)
                .filter(|server| server.discord && !server.unavailable)
                .filter(|server| discord::parse_server(&server.id) != shown_in)
                .filter(|server| self.person_invite(&server.id).is_some())
                .collect()
        }
        #[cfg(not(feature = "discord"))]
        {
            let _ = user;
            vec![]
        }
    }

    /// Puts Invite to server in someone's menu where Discord's has it,
    /// before how this account stands with them, when it lists a server.
    pub(super) fn offer_invite(&self, user: &str, choices: &mut Vec<MenuChoice>) {
        if self.invite_servers(user).is_empty() {
            return;
        }
        let at = choices
            .iter()
            .position(|choice| {
                matches!(
                    choice,
                    MenuChoice::AddFriend
                        | MenuChoice::AcceptFriend
                        | MenuChoice::CancelFriendRequest
                        | MenuChoice::Unfriend
                        | MenuChoice::Ignore
                        | MenuChoice::Unignore
                        | MenuChoice::Block
                        | MenuChoice::Unblock
                        | MenuChoice::CopyId
                )
            })
            .unwrap_or(choices.len());
        choices.insert(at, MenuChoice::InviteToServer);
    }

    /// Discord checks for an eligible channel even for a vanity link.
    /// It uses that link only when the server permission is missing.
    #[cfg(feature = "discord")]
    fn person_invite<'a>(&'a self, server: &'a str) -> Option<PersonInvite<'a>> {
        use yapfast_discord::ready::permission::{CREATE_INSTANT_INVITE, VIEW_CHANNEL};
        let (server, None, me) = self.discord_place(server)? else {
            return None;
        };
        let can_create =
            server.server_permissions(me, &server.marks.roles) & CREATE_INSTANT_INVITE != 0;
        if !can_create && server.vanity_url.is_none() {
            return None;
        }
        // First by position, regardless of category. Fall back to voice.
        let wanted = VIEW_CHANNEL | CREATE_INSTANT_INVITE;
        let first = |channels: &'a [yapfast_discord::ready::Channel]| {
            channels
                .iter()
                .filter(|channel| {
                    server.channel_permissions(channel, me, &server.marks.roles) & wanted == wanted
                })
                .min_by_key(|channel| (channel.position, &channel.id))
        };
        let channel = first(&server.text_channels).or_else(|| first(&server.voice_channels))?;
        if can_create {
            Some(PersonInvite::Channel {
                guild: &server.id,
                channel: &channel.id,
            })
        } else {
            server.vanity_url.as_deref().map(PersonInvite::Vanity)
        }
    }

    /// Sends someone an invite to a server their menu's submenu lists.
    pub(super) fn invite_to_server(&self, user: String, server: String) -> Vec<Effect> {
        #[cfg(feature = "discord")]
        if self
            .invite_servers(&user)
            .iter()
            .any(|listed| listed.id == server)
            && let Some(invite) = self.person_invite(&server)
        {
            let command = match invite {
                PersonInvite::Channel { guild, channel } => DiscordCommand::SendInvite {
                    user,
                    room: discord::room_id(guild, channel),
                },
                PersonInvite::Vanity(code) => DiscordCommand::SendInviteLink {
                    user,
                    code: code.to_owned(),
                    server,
                },
            };
            return vec![Effect::Backend(Command::Discord(command))];
        }
        let _ = (user, server);
        vec![]
    }

    /// Says why an invite didn't go. One that went shows in the DM, which
    /// lists it, as Discord's client shows it.
    pub(super) fn invite_sent(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.state.notice = Some(error);
        }
    }

    /// A category's menu: marking its channels read, then its notification
    /// choices, then copying its id, as Discord's has them.
    fn category_choices(&self, id: &str, listed: &[MenuChoice]) -> Vec<MenuChoice> {
        let mut choices = vec![];
        if !self.unread_in_category(id).is_empty() {
            choices.push(MenuChoice::MarkRead);
        }
        // Following it comes before its notifications, as in Discord's menu.
        choices.extend(self.list_choice(id));
        choices.extend_from_slice(listed);
        if self.edits(id) {
            choices.push(MenuChoice::EditChannel);
        }
        if self.manages(id) {
            choices.push(MenuChoice::DeleteChannel);
        }
        choices.push(MenuChoice::CopyId);
        choices
    }

    /// The room ids of a Discord category's listed channels with messages to read.
    pub(super) fn unread_in_category(&self, id: &str) -> Vec<String> {
        #[cfg(feature = "discord")]
        if let Some((server, Some(category), _)) = self.discord_place(id) {
            let inside: HashSet<String> = server
                .text_channels
                .iter()
                .chain(&server.voice_channels)
                .filter(|channel| channel.parent.as_deref() == Some(category))
                .map(|channel| discord::room_id(&server.id, &channel.id))
                .collect();
            return self
                .state
                .rooms
                .iter()
                .filter(|room| inside.contains(&room.id) && rooms::unread(room))
                .map(|room| room.id.clone())
                .collect();
        }
        let _ = id;
        vec![]
    }

    /// A Discord server's categories this account may see, in Discord's
    /// order; none for any other server.
    pub fn categories(&self, server: &str) -> Vec<ListedCategory> {
        #[cfg(feature = "discord")]
        if let Some((known, None, me)) = self.discord_place(server) {
            let roles = &known.marks.roles;
            let mut categories: Vec<_> = known
                .categories
                .iter()
                .filter(|(id, _)| {
                    known
                        .category_permissions(id, me, roles)
                        .is_some_and(|held| {
                            held & yapfast_discord::ready::permission::VIEW_CHANNEL != 0
                        })
                })
                .collect();
            categories.sort_by_key(|(id, category)| (category.position, id.as_str()));
            return categories
                .into_iter()
                .map(|(id, category)| ListedCategory {
                    id: discord::room_id(&known.id, id),
                    name: category.name.clone(),
                    empty: !known
                        .text_channels
                        .iter()
                        .chain(&known.voice_channels)
                        .any(|channel| channel.parent.as_ref() == Some(id)),
                })
                .collect();
        }
        let _ = server;
        vec![]
    }

    /// Opens the dialog that makes a channel of `kind` from a Discord
    /// server's menu, or from a channel's, one like it in its category.
    pub(super) fn new_channel(&mut self, place: String, kind: ChannelKind) -> Vec<Effect> {
        let choice = if kind == ChannelKind::Category {
            MenuChoice::CreateCategory
        } else {
            MenuChoice::CreateChannel
        };
        // A category's "+" makes a channel in it, as Discord's does; its
        // menu doesn't offer it.
        let in_category = kind != ChannelKind::Category && self.state.is_category(&place);
        let allowed = if in_category {
            self.may_create_channel(&place)
        } else {
            self.menu_choices(&place).contains(&choice)
        };
        if !allowed {
            return vec![];
        }
        // In the category it's in, or the category itself.
        let parent = self
            .category_of(&place)
            .or_else(|| in_category.then(|| place.clone()));
        let name = parent
            .as_deref()
            .and_then(|category| {
                self.categories(&self.server_of(category)?)
                    .into_iter()
                    .find(|known| known.id == category)
            })
            .map(|category| category.name)
            .unwrap_or_default();
        let kind = match self.state.rooms.iter().find(|room| room.id == place) {
            Some(room) if room.voice => ChannelKind::Voice,
            Some(_) => ChannelKind::Text,
            None => kind,
        };
        self.open_channel_dialog(
            &place,
            ChannelAsk::Create { parent },
            name,
            kind,
            Some(ChannelSettings::default()),
        );
        vec![]
    }

    /// Opens a Discord channel's or category's dialog from its menu: to
    /// copy it, or to make sure before deleting it.
    pub(super) fn ask_channel(&mut self, ask: ChannelAsk) -> Vec<Effect> {
        let (room, choice) = match &ask {
            ChannelAsk::Duplicate(room) => (room.clone(), MenuChoice::DuplicateChannel),
            ChannelAsk::EditThread(room) => (room.clone(), MenuChoice::EditThread),
            ChannelAsk::EditThreadTags(room) => (room.clone(), MenuChoice::EditThreadTags),
            ChannelAsk::ArchiveThread { room, archived } => (
                room.clone(),
                if *archived {
                    MenuChoice::CloseThread
                } else {
                    MenuChoice::ReopenThread
                },
            ),
            ChannelAsk::Delete(room) => (room.clone(), MenuChoice::DeleteChannel),
            ChannelAsk::Create { .. } => return vec![],
        };
        if !self.menu_choices(&room).contains(&choice) {
            return vec![];
        }
        let kind = self.channel_kind(&room);
        let name = self.channel_title(&room);
        #[cfg(feature = "discord")]
        let name = if self.is_thread(&room) {
            self.discord_place(&room)
                .and_then(|(server, id, _)| server.server.channel(id?))
                .map_or(name, |channel| channel.name.clone())
        } else {
            name
        };
        let settings = ChannelSettings {
            name: if matches!(ask, ChannelAsk::Delete(_)) {
                String::new()
            } else {
                name.clone()
            },
            ..Default::default()
        };
        self.open_channel_dialog(&room, ask, name, kind, Some(settings));
        vec![]
    }

    /// The server id of the Discord server a room id names.
    fn server_of(&self, room: &str) -> Option<String> {
        discord::parse_room(room).map(|(guild, _)| discord::server_id(guild))
    }

    fn open_channel_dialog(
        &mut self,
        place: &str,
        ask: ChannelAsk,
        name: String,
        kind: ChannelKind,
        settings: Option<ChannelSettings>,
    ) {
        let server = self.server_of(place).unwrap_or_else(|| place.to_owned());
        let server_name = self
            .state
            .servers
            .iter()
            .find(|known| known.id == server)
            .map(|known| known.name.clone())
            .unwrap_or_default();
        self.state.channel_dialog = Some(ChannelDialog {
            ask,
            server,
            server_name,
            name,
            kind,
            settings,
            saving: false,
            error: None,
        });
    }

    /// Carries out the channel dialog with what it was given: of `kind`, text
    /// or voice, for a channel it makes.
    pub(super) fn save_channel(
        &mut self,
        kind: ChannelKind,
        settings: ChannelSettings,
    ) -> Vec<Effect> {
        let Some(dialog) = self
            .state
            .channel_dialog
            .as_ref()
            .filter(|dialog| !dialog.saving)
        else {
            return vec![];
        };
        match &dialog.ask {
            ChannelAsk::EditThread(_) | ChannelAsk::ArchiveThread { .. } => {
                return self.save_thread_edit(settings.name, vec![]);
            }
            ChannelAsk::Delete(room)
                if self.is_thread(room)
                    && !self.menu_choices(room).contains(&MenuChoice::DeleteChannel) =>
            {
                return self.thread_edit_error("You can no longer delete this thread.");
            }
            ChannelAsk::EditThreadTags(_) => return vec![],
            _ => {}
        }
        let Some(dialog) = self
            .state
            .channel_dialog
            .as_mut()
            .filter(|dialog| !dialog.saving && dialog.settings.is_some())
        else {
            return vec![];
        };
        let kind = match dialog.ask {
            // Making a channel chooses text or voice; a category stays one,
            // and a channel stays what it was.
            ChannelAsk::Create { .. } if dialog.kind != ChannelKind::Category => {
                if kind == ChannelKind::Category {
                    ChannelKind::Text
                } else {
                    kind
                }
            }
            _ => dialog.kind,
        };
        let mut settings = settings;
        settings.name.truncate(settings.name.trim_end().len());
        let leading = settings.name.len() - settings.name.trim_start().len();
        settings.name.drain(..leading);
        // Discord's text channel names are lower case, with dashes for spaces.
        if kind == ChannelKind::Text {
            settings.name = settings
                .name
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-");
        }
        let deleting = matches!(dialog.ask, ChannelAsk::Delete(_));
        let problem = if deleting {
            None
        } else if settings.name.is_empty() {
            Some("Give it a name.".to_owned())
        } else if settings.name.chars().count() > CHANNEL_NAME_LIMIT {
            Some(format!(
                "Names can be up to {CHANNEL_NAME_LIMIT} characters."
            ))
        } else if settings.topic.chars().count() > CHANNEL_TOPIC_LIMIT {
            Some(format!(
                "Topics can be up to {CHANNEL_TOPIC_LIMIT} characters."
            ))
        } else if !SLOWMODES.contains(&settings.slowmode) {
            Some("Pick one of the slowmodes.".to_owned())
        } else {
            None
        };
        if let Some(problem) = problem {
            dialog.error = Some(problem);
            return vec![];
        }
        dialog.saving = true;
        dialog.error = None;
        let command = match dialog.ask.clone() {
            ChannelAsk::Create { parent } => DiscordCommand::CreateChannel {
                server: dialog.server.clone(),
                kind,
                parent,
                copy_of: None,
                settings: Box::new(settings),
            },
            ChannelAsk::Duplicate(room) => DiscordCommand::CreateChannel {
                server: dialog.server.clone(),
                kind,
                parent: None,
                copy_of: Some(room),
                settings: Box::new(settings),
            },
            ChannelAsk::Delete(room) => DiscordCommand::DeleteChannel { room },
            ChannelAsk::EditThread(_)
            | ChannelAsk::EditThreadTags(_)
            | ChannelAsk::ArchiveThread { .. } => return vec![],
        };
        dialog.kind = kind;
        vec![Effect::Backend(Command::Discord(command))]
    }

    fn thread_edit_error(&mut self, error: &str) -> Vec<Effect> {
        if let Some(dialog) = self.state.channel_dialog.as_mut() {
            dialog.error = Some(error.to_owned());
        }
        vec![]
    }

    pub(super) fn save_thread_edit(&mut self, name: String, picked: Vec<String>) -> Vec<Effect> {
        let Some(dialog) = self
            .state
            .channel_dialog
            .as_ref()
            .filter(|dialog| !dialog.saving)
        else {
            return vec![];
        };
        let (room, choice, edit) = match &dialog.ask {
            ChannelAsk::EditThread(room) => {
                let name = name.trim();
                if name.is_empty() || name.chars().count() > CHANNEL_NAME_LIMIT {
                    return self.thread_edit_error("Enter a title between 1 and 100 characters.");
                }
                (
                    room,
                    MenuChoice::EditThread,
                    chat::ThreadEdit::Name(name.to_owned()),
                )
            }
            ChannelAsk::EditThreadTags(room) => {
                let Some((forum, current)) = self.thread_tags(room) else {
                    return self.thread_edit_error("The forum's tags are no longer available.");
                };
                let manages = self.may(room, Permission::ManageThreads);
                let tags: Vec<_> = forum
                    .tags
                    .into_iter()
                    .filter_map(|tag| {
                        let selected = if tag.moderated && !manages {
                            current.contains(&tag.id)
                        } else {
                            picked.contains(&tag.id)
                        };
                        selected.then_some(tag.id)
                    })
                    .collect();
                if tags.len() > POST_TAGS || forum.require_tag && tags.is_empty() {
                    return self.thread_edit_error(
                        "Choose up to five tags and keep at least one if the forum requires it.",
                    );
                }
                (
                    room,
                    MenuChoice::EditThreadTags,
                    chat::ThreadEdit::Tags(tags),
                )
            }
            ChannelAsk::ArchiveThread { room, archived } => (
                room,
                if *archived {
                    MenuChoice::CloseThread
                } else {
                    MenuChoice::ReopenThread
                },
                chat::ThreadEdit::Archived(*archived),
            ),
            _ => return vec![],
        };
        if !self.menu_choices(room).contains(&choice) {
            return self.thread_edit_error("You can no longer make this change to the thread.");
        }
        let room = room.clone();
        if let Some(dialog) = self.state.channel_dialog.as_mut() {
            dialog.saving = true;
            dialog.error = None;
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::EditThread { room, edit },
        ))]
    }

    /// Closes the channel dialog once Discord did what it asked, opening a
    /// text channel it made, as Discord's client does; or says why not.
    pub(super) fn channel_saved(&mut self, result: Result<Option<String>, String>) -> Vec<Effect> {
        let Some(dialog) = self
            .state
            .channel_dialog
            .as_mut()
            .filter(|dialog| dialog.saving)
        else {
            return vec![];
        };
        match result {
            Ok(made) => {
                if dialog.kind == ChannelKind::Text {
                    self.pending_open = made;
                }
                let effects = match self.state.forum.as_mut() {
                    Some(forum) => forum.post_saved(&dialog.ask),
                    None => vec![],
                };
                self.state.channel_dialog = None;
                effects
            }
            Err(error) => {
                dialog.saving = false;
                dialog.error = Some(error);
                vec![]
            }
        }
    }
}
