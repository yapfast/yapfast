//! What this account may do in a Discord server, and how the server notifies
//! it: what server, channel and member menus ask before offering a choice.
//! Each looks at the server the latest snapshot shares, rather than copying
//! roles and settings into every room or member.

use super::*;
use crate::chat::{
    DiscordCommand, NotificationChange, Notifications, Permission, ServerNotifications,
    ServerPreview, ServerRole, TagServerAnswer,
};

#[cfg(feature = "discord")]
use crate::chat::NotifyLevel;
#[cfg(feature = "discord")]
use yapfast_discord::{marked::MarkedServer, notifications::Level, ready::permission};

/// The Discord server and, for a room id, the channel or category a place
/// names: a server id or a room id.
#[cfg(feature = "discord")]
fn place(place: &str) -> Option<(&str, Option<&str>)> {
    match discord::parse_room(place) {
        Some((guild, channel)) => Some((guild, Some(channel))),
        None => discord::parse_server(place).map(|guild| (guild, None)),
    }
}

#[cfg(feature = "discord")]
fn level(level: Level) -> NotifyLevel {
    match level {
        Level::All => NotifyLevel::All,
        Level::Mentions => NotifyLevel::Mentions,
        Level::Nothing => NotifyLevel::Nothing,
    }
}

#[cfg(feature = "discord")]
fn bits(permission: Permission) -> u64 {
    match permission {
        Permission::CreateInvite => permission::CREATE_INSTANT_INVITE,
        Permission::Kick => permission::KICK_MEMBERS,
        Permission::Ban => permission::BAN_MEMBERS,
        Permission::Moderate => permission::MODERATE_MEMBERS,
        Permission::ManageRoles => permission::MANAGE_ROLES,
        Permission::ManageChannels => permission::MANAGE_CHANNELS,
        Permission::ManageServer => permission::MANAGE_GUILD,
        Permission::ChangeNickname => permission::CHANGE_NICKNAME,
        Permission::ManageNicknames => permission::MANAGE_NICKNAMES,
        Permission::ViewChannel => permission::VIEW_CHANNEL,
        Permission::SendMessages => permission::SEND_MESSAGES,
        Permission::ReadHistory => permission::READ_MESSAGE_HISTORY,
        Permission::CreatePublicThreads => permission::CREATE_PUBLIC_THREADS,
        Permission::CreatePrivateThreads => permission::CREATE_PRIVATE_THREADS,
        Permission::ManageMessages => permission::MANAGE_MESSAGES,
        Permission::SendPolls => permission::SEND_POLLS,
        Permission::SendVoiceMessages => permission::SEND_VOICE_MESSAGES,
        Permission::ManageThreads => permission::MANAGE_THREADS,
        Permission::Connect => permission::CONNECT,
        Permission::Settings => permission::SETTINGS,
        Permission::MuteMembers => permission::MUTE_MEMBERS,
        Permission::DeafenMembers => permission::DEAFEN_MEMBERS,
        Permission::MoveMembers => permission::MOVE_MEMBERS,
        Permission::ViewAuditLog => permission::VIEW_AUDIT_LOG,
        Permission::ManageExpressions => permission::MANAGE_GUILD_EXPRESSIONS,
        Permission::CreateExpressions => permission::CREATE_GUILD_EXPRESSIONS,
        Permission::UseExternalEmojis => permission::USE_EXTERNAL_EMOJIS,
        Permission::UseExternalStickers => permission::USE_EXTERNAL_STICKERS,
        Permission::EmbedLinks => permission::EMBED_LINKS,
        Permission::AttachFiles => permission::ATTACH_FILES,
        Permission::CreateEvents => permission::CREATE_EVENTS,
        Permission::Administrator => permission::ADMINISTRATOR,
        Permission::ManageWebhooks => permission::MANAGE_WEBHOOKS,
    }
}

impl Application {
    /// The Discord server a place names, its channel or category if it
    /// names one, and this account's id.
    #[cfg(feature = "discord")]
    pub(super) fn discord_place<'a>(
        &'a self,
        at: &'a str,
    ) -> Option<(&'a MarkedServer, Option<&'a str>, &'a str)> {
        let snapshot = self.discord.as_ref()?;
        let (guild, channel) = place(at)?;
        let server = snapshot.servers.iter().find(|server| server.id == guild)?;
        Some((server, channel, snapshot.user_id.as_deref()?))
    }

    /// The user id of the owner of the Discord server a place is in, when
    /// it's known.
    pub fn server_owner(&self, place: &str) -> Option<String> {
        #[cfg(feature = "discord")]
        if let Some((server, _, _)) = self.discord_place(place) {
            return server.owner_id.clone();
        }
        // A group DM's creator, whom its member list crowns, as Discord's does.
        #[cfg(feature = "discord")]
        if let Some((_, Some(channel))) = self::place(place)
            && let Some(snapshot) = self.discord.as_ref()
        {
            return snapshot
                .conversations
                .iter()
                .find(|conversation| conversation.id == channel && conversation.group)
                .and_then(|conversation| conversation.owner.clone());
        }
        let _ = place;
        None
    }

    /// A Discord server's roles, highest first, without @everyone; empty for
    /// a place that isn't one, or a server whose roles aren't known.
    pub fn server_roles(&self, place: &str) -> Vec<ServerRole> {
        #[cfg(feature = "discord")]
        if let Some((server, _, _)) = self.discord_place(place) {
            let mut roles: Vec<ServerRole> = server
                .role_names
                .iter()
                .filter(|(id, _)| **id != server.id)
                .map(|(id, name)| ServerRole {
                    id: id.clone(),
                    name: name.clone(),
                    position: server.role_positions.get(id).copied().unwrap_or_default(),
                    color: server.role_colors.get(id).map(|(_, color)| *color),
                    managed: server.managed_roles.contains(id),
                })
                .collect();
            roles.sort_by(|a, b| b.position.cmp(&a.position).then_with(|| a.id.cmp(&b.id)));
            return roles;
        }
        let _ = place;
        vec![]
    }

    /// Whether this account may do what `permission` names in a Discord
    /// server, by its server id, or in a channel or category of it, by its
    /// room id, as its roles and the channel's overwrites say.
    pub fn may(&self, place: &str, permission: Permission) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, id, me)) = self.discord_place(place) {
            let roles = &server.marks.roles;
            let channel = id.and_then(|id| server.server.channel(id));
            let held = match (channel, id) {
                (Some(channel), _) => server.channel_permissions(channel, me, roles),
                // A category, or a channel Yapfast doesn't know.
                (None, Some(id)) => server
                    .category_permissions(id, me, roles)
                    .unwrap_or_else(|| server.server_permissions(me, roles)),
                (None, None) => server.server_permissions(me, roles),
            };
            return held & bits(permission) != 0;
        }
        let _ = (place, permission);
        false
    }

    /// Whether the open room lets this account use another server's emoji or
    /// stickers, as `permission` names them: anywhere outside a server, as a
    /// DM is, and in a server's channel as its roles and overwrites say,
    /// which Discord's client asks even of Nitro. Until the server's roles
    /// are known, it may.
    pub(super) fn may_use_external(&self, permission: Permission) -> bool {
        self.may_use_external_in(self.state.selected.as_deref(), permission)
    }

    /// Whether `room` lets this account use another server's emoji or stickers.
    pub(super) fn may_use_external_in(&self, room: Option<&str>, permission: Permission) -> bool {
        let Some(room) = room else {
            return true;
        };
        #[cfg(feature = "discord")]
        if let Some((server, Some(_), _)) = self.discord_place(room) {
            return server.roles.is_empty() || self.may(room, permission);
        }
        let _ = (room, permission);
        true
    }

    /// Whether this account may do what `permission` names in the Discord
    /// server a place is in, whatever that channel's overwrites say, as
    /// Discord's member menu asks for Manage Roles.
    pub fn may_in_server(&self, place: &str, permission: Permission) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, _, _)) = self.discord_place(place) {
            return self.may(&discord::server_id(&server.id), permission);
        }
        self.may(place, permission)
    }

    /// Whether this account outranks `user`, holding `roles`, in the Discord
    /// server a place names, as kicking, banning, timing out, renaming or
    /// changing the roles of someone requires; see
    /// [`yapfast_discord::ready::Server::outranks`].
    pub fn outranks(&self, place: &str, user: &str, roles: &[String]) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, _, me)) = self.discord_place(place) {
            return server.outranks(me, &server.marks.roles, user, roles);
        }
        let _ = (place, user, roles);
        false
    }

    /// The boost level of the Discord server a place names: 0 to 3.
    pub fn premium_tier(&self, place: &str) -> u8 {
        #[cfg(feature = "discord")]
        if let Some((server, _, _)) = self.discord_place(place) {
            return server.premium_tier;
        }
        let _ = place;
        0
    }

    /// Whether this account may give `role` to someone, or take it, in the
    /// Discord server a place names.
    pub fn may_grant(&self, place: &str, role: &str) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, _, me)) = self.discord_place(place) {
            return server.may_grant(me, &server.marks.roles, role);
        }
        let _ = (place, role);
        false
    }

    /// How a Discord server, by its server id, or a channel or category in
    /// it, by its room id, notifies this account.
    pub fn notifications(&self, place: &str) -> Option<Notifications> {
        #[cfg(feature = "discord")]
        if let Some((server, channel, _)) = self.discord_place(place) {
            let settings = &server.marks.notifications;
            let now = crate::clock::now_ms();
            let server_level = settings.level.unwrap_or(server.default_level);
            return Some(match channel {
                Some(channel) => {
                    if let Some(known) = server.server.channel(channel)
                        && let Some(thread) = known.thread.as_ref()
                    {
                        let inherited = server.parent(known).map_or(server_level, |parent| {
                            settings
                                .of(&parent.id)
                                .level
                                .or_else(|| {
                                    parent
                                        .parent
                                        .as_deref()
                                        .and_then(|category| settings.of(category).level)
                                })
                                .unwrap_or(server_level)
                        });
                        let muted = thread.mute.active(now);
                        return Some(Notifications {
                            muted,
                            muted_until: thread.mute.until.filter(|_| muted),
                            level: thread.level.map(level),
                            inherited: level(inherited),
                        });
                    }
                    let own = settings.of(channel);
                    let category = server
                        .text_channels
                        .iter()
                        .chain(&server.voice_channels)
                        .find(|known| known.id == channel)
                        .and_then(|known| known.parent.as_deref());
                    let inherited = category
                        .and_then(|category| settings.of(category).level)
                        .unwrap_or(server_level);
                    Notifications {
                        muted: own.mute.active(now),
                        muted_until: own.mute.until.filter(|_| own.mute.active(now)),
                        level: own.level.map(level),
                        inherited: level(inherited),
                    }
                }
                None => Notifications {
                    muted: settings.mute.active(now),
                    muted_until: settings.mute.until.filter(|_| settings.mute.active(now)),
                    level: settings.level.map(level),
                    inherited: level(server.default_level),
                },
            });
        }
        let _ = place;
        None
    }

    /// The room id of the category a Discord channel, by its room id, is
    /// listed under, for the menu of the category's heading.
    pub fn category_of(&self, room: &str) -> Option<String> {
        #[cfg(feature = "discord")]
        if let Some((server, Some(channel), _)) = self.discord_place(room) {
            return server
                .text_channels
                .iter()
                .chain(&server.voice_channels)
                .find(|known| known.id == channel)
                .and_then(|known| known.parent.as_deref())
                .filter(|parent| server.categories.contains_key(*parent))
                .map(|parent| discord::room_id(&server.id, parent));
        }
        let _ = room;
        None
    }

    /// How a Discord server notifies this account, with its switches.
    pub fn server_notifications(&self, server: &str) -> Option<ServerNotifications> {
        let own = self.notifications(server)?;
        #[cfg(feature = "discord")]
        if let Some((known, None, _)) = self.discord_place(server) {
            let settings = &known.marks.notifications;
            return Some(ServerNotifications {
                own,
                suppress_everyone: settings.suppress_everyone,
                suppress_roles: settings.suppress_roles,
                hide_muted: settings.hide_muted_channels,
                show_all: known.community.then_some(!settings.follows_only()),
            });
        }
        let _ = own;
        None
    }

    /// Asks Discord to change a server's, channel's or category's
    /// notification settings; snapshots show it once Discord confirms it.
    /// A server's own switches change only for a server, and only while
    /// Discord is connected. A rail folder, by its id, changes all its
    /// servers at once.
    pub(super) fn change_notifications(
        &self,
        place: String,
        change: NotificationChange,
    ) -> Vec<Effect> {
        if self.state.is_folder(&place) {
            let servers: Vec<String> = self
                .state
                .folder_servers(&place)
                .filter(|server| server.discord)
                .map(|server| server.id.clone())
                .collect();
            if !self.state.discord_online || servers.is_empty() {
                return vec![];
            }
            return vec![Effect::Backend(Command::Discord(
                DiscordCommand::FolderNotifications { servers, change },
            ))];
        }
        let server_only = matches!(
            change,
            NotificationChange::HideMuted(_)
                | NotificationChange::SuppressEveryone(_)
                | NotificationChange::SuppressRoles(_)
        );
        if let Some((joined, _)) = self.thread_state(&place) {
            return if !server_only && self.state.discord_online && joined {
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::ThreadNotifications {
                        room: place,
                        change,
                    },
                ))]
            } else {
                vec![]
            };
        }
        let known = discord::parse_room(&place)
            .filter(|(guild, _)| *guild != discord::DM_GUILD)
            .map(|_| false)
            .or_else(|| discord::parse_server(&place).map(|_| true));
        match known {
            Some(server) if self.state.discord_online && (server || !server_only) => {
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::Notifications { place, change },
                ))]
            }
            _ => vec![],
        }
    }

    /// Asks Discord what a server's card shows, for the card an emoji of it
    /// opens: how many of its members are online, and whether Discover lists
    /// it. A server's answer stands, so a card opened again asks nothing.
    pub(super) fn preview_server(&self, server: String) -> Vec<Effect> {
        if self.state.preview
            || !self.state.discord_online
            || self.state.server_previews.contains_key(&server)
            || Network::of(&server) != Network::Discord
        {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ServerPreview { server },
        ))]
    }

    /// Keeps what Discord said a server's card shows, for the cards that open
    /// again, or says it didn't answer.
    pub(super) fn show_server_preview(
        &mut self,
        server: String,
        result: Result<ServerPreview, String>,
    ) {
        match result {
            Ok(preview) => {
                self.state.server_previews.insert(server, preview);
            }
            Err(error) => {
                tracing::warn!(%error, "could not show what a server's card shows");
            }
        }
    }

    /// Asks Discord for the picture of someone's live stream, for the card
    /// their row shows; one asked for in the last half minute stands.
    pub(super) fn preview_stream(&mut self, room: String, user: String) -> Vec<Effect> {
        const STANDS_MS: u64 = 30_000;
        if self.state.preview
            || !self.state.discord_online
            || Network::of(&room) != Network::Discord
        {
            return vec![];
        }
        let now = crate::clock::now_ms();
        match &mut self.state.stream_preview {
            Some(kept) if kept.room == room && kept.user == user => {
                if now.saturating_sub(kept.asked_ms) < STANDS_MS {
                    return vec![];
                }
                // The older picture shows until the new one comes.
                kept.asked_ms = now;
            }
            kept => {
                *kept = Some(StreamPreview {
                    room: room.clone(),
                    user: user.clone(),
                    asked_ms: now,
                    answered: false,
                    picture: None,
                    game: None,
                });
            }
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::StreamPreview { room, user },
        ))]
    }

    /// Shows a stream's picture, unless someone else was pointed at since.
    pub(super) fn show_stream_preview(
        &mut self,
        room: &str,
        user: &str,
        picture: Option<Arc<Picture>>,
    ) {
        if let Some(kept) = &mut self.state.stream_preview
            && kept.room == room
            && kept.user == user
        {
            kept.answered = true;
            kept.picture = picture;
        }
    }

    /// Shows the game of someone streaming, unless someone else was pointed
    /// at since.
    pub(super) fn show_stream_game(&mut self, room: &str, user: &str, game: Option<String>) {
        if let Some(kept) = &mut self.state.stream_preview
            && kept.room == room
            && kept.user == user
        {
            kept.game = game;
        }
    }

    /// Asks Discord for the profile of the server a tag is from, for the
    /// tag's card, which loads until it answers; opened again after a
    /// failure, it tries again. Discord's service answers from what it
    /// fetched in the last minute, so a card opened again soon asks Discord
    /// nothing.
    pub(super) fn open_server_tag(&mut self, server: String) -> Vec<Effect> {
        if self.state.preview || Network::of(&server) != Network::Discord {
            return vec![];
        }
        if !self.state.discord_online {
            let failed = Err("Discord is out of reach".to_owned());
            self.state.tag_server = Some((server, failed));
            return vec![];
        }
        if self
            .state
            .tag_server
            .as_ref()
            .is_some_and(|(asked, answer)| *asked == server && answer.is_err())
        {
            self.state.tag_server = None;
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::TagServer { server },
        ))]
    }

    /// Keeps what Discord said of a tag's server, for its card. A failure
    /// leaves what an earlier answer for the same server said.
    pub(super) fn show_tag_server(&mut self, server: String, result: TagServerAnswer) {
        if let Err(error) = &result {
            tracing::debug!(%error, "Discord didn't show a server tag's server");
            if self
                .state
                .tag_server
                .as_ref()
                .is_some_and(|(shown, answer)| *shown == server && answer.is_ok())
            {
                return;
            }
        }
        self.state.tag_server = Some((server, result));
    }
}
