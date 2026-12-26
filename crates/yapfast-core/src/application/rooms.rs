//! Moving between servers, DMs and rooms, and starting DMs.

use super::*;
use crate::chat::Muting;

/// What a conversation's or server's menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    MarkRead,
    JoinVoice,
    /// A voice channel's chat, without joining it.
    OpenChat,
    /// The other person's profile, in a one-to-one DM.
    Profile,
    /// Open the DM with someone, starting it if need be.
    Message,
    /// Send someone a Discord friend request, accept theirs, or cancel
    /// this account's.
    AddFriend,
    AcceptFriend,
    CancelFriendRequest,
    /// Keep a DM at the top of the DM list on this device, or stop.
    Pin,
    Unpin,
    AddFavorite,
    RemoveFavorite,
    /// Start a DM's call, or join the one going on.
    Call,
    /// Ring someone in the DM or group DM call this account is in, who
    /// isn't in it yet.
    Ring,
    /// Stop ringing someone in the DM or group DM call this account is in.
    StopRinging,
    /// Write this account's note on a Discord DM's other person, or the
    /// nickname it gives them as a friend.
    AddNote,
    AddNickname,
    EditNickname,
    AddLocalNickname,
    EditLocalNickname,
    /// Close a one-to-one Discord DM.
    CloseDm,
    /// Leave a Discord group DM, asking first.
    LeaveGroup,
    /// Rename a Discord group DM or change its icon, in Discord's Edit
    /// Group dialog.
    EditGroup,
    /// Send someone an invite to one of this account's Discord servers, in
    /// a submenu of them; see `places.rs`.
    InviteToServer,
    Unfriend,
    Ignore,
    Unignore,
    Block,
    Unblock,
    /// Mute a Discord DM for one of [`MUTE_TIMES`], or unmute it.
    Mute,
    Unmute,
    /// Run an app's user command on them, from a submenu of those the open
    /// room's command index offers; see `commands.rs`.
    Apps,
    /// Copy a link to it that its network's apps open.
    CopyLink,
    /// Copy its id as its network knows it.
    CopyId,
    // A Discord server member's; see `members.rs`.
    /// Mention them in the open channel's composer.
    Mention,
    /// Change their nickname in the server, or this account's own.
    ServerNickname,
    /// Give them roles or take them away, in a submenu of the server's.
    Roles,
    Timeout,
    RemoveTimeout,
    Kick,
    Ban,
    /// Give the server to them, from Members in its settings.
    TransferOwnership,
    /// Take a member out of the open Discord group DM this account owns.
    RemoveFromGroup,
    /// Make another member of the open Discord group DM this account owns
    /// its owner, Discord's Make Group Owner.
    TransferGroupOwnership,
    // A member's in a voice channel, as its menu there offers them.
    /// Mute someone for this account alone, as a box to tick.
    LocalMute,
    /// Mute just the audio of a stream this account is watching.
    StreamMute,
    /// Mute the soundboard sounds someone plays, for this account alone,
    /// as a box to tick.
    SoundboardMute,
    /// Disable receiving someone's camera video for this account alone,
    /// as a box to tick.
    DisableVideo,
    /// This account's own mute and deafen in the call it's in here.
    SelfMute,
    SelfDeafen,
    /// Move them to another voice channel, in a submenu of those.
    MoveTo,
    /// Mute or deafen them for everyone, as boxes to tick, or take them
    /// out of voice.
    ServerMute,
    ServerDeafen,
    Disconnect,
    // A Discord server channel's or category's notifications: muting it for
    // one of [`MUTE_TIMES`], or unmuting it, and which of its messages notify.
    ChannelMute,
    ChannelNotifications,
    // A Discord server's, category's and channel's own; see `places`.
    /// Mute a Discord server for one of [`MUTE_TIMES`], or unmute it.
    MuteServer,
    UnmuteServer,
    /// A Discord server's notification level and its switches, in a submenu.
    ServerNotifications,
    /// Open a Discord server's privacy settings (DMs, message requests,
    /// activity status, activity joining).
    ServerPrivacy,
    /// A box to tick that keeps a Discord server's muted channels out of
    /// its channel list.
    HideMuted,
    /// Mute every server of a rail folder for one of [`MUTE_TIMES`], or
    /// unmute them all once they all are; their level and switches, in a
    /// submenu.
    MuteFolder,
    UnmuteFolder,
    FolderNotifications,
    /// Open a rail folder's Folder Settings: its name, its colour, and
    /// Delete folder.
    FolderSettings,
    /// Make an invite link to a Discord server or channel.
    Invite,
    /// Pin a Discord server's channel to the top of its channel list, for
    /// this account wherever it signs in, or unpin it.
    PinChannel,
    UnpinChannel,
    /// Add a Discord server's channel or category to its channel list, or
    /// remove it, while the list shows only those this account follows;
    /// or stop following the category a channel is followed through.
    AddToChannelList,
    RemoveFromChannelList,
    UnfollowCategory,
    /// Show every channel of a Discord server, or only those this account
    /// follows; a checkbox.
    ShowAllChannels,
    /// Make a channel in a Discord server, or one like a channel in its
    /// category; make a category.
    CreateChannel,
    CreateCategory,
    /// Change a Discord channel or category, copy a channel, or delete one.
    EditChannel,
    DuplicateChannel,
    DeleteChannel,
    /// Leave a Discord server this account doesn't own.
    LeaveServer,
    /// Join a Discord thread this account isn't in, or leave one it is.
    JoinThread,
    LeaveThread,
    EditThread,
    EditThreadTags,
    CloseThread,
    ReopenThread,
    ExpandThread,
    SearchThread,
    ThreadPins,
    /// Change this account's nickname in a Discord server, through a
    /// member's nickname dialog.
    EditServerProfile,
    /// Open a Discord server's settings, to the pages this account may
    /// change.
    ServerSettings,
    /// Show a Discord server's boosts, as its Server Boosts row does; first
    /// in its header's dropdown, as in Discord's client.
    ServerBoost,
}

/// How long [`MenuChoice::Mute`] mutes for, as Discord's client offers.
pub const MUTE_TIMES: [Muting; 6] = [
    Muting::Minutes(15),
    Muting::Minutes(60),
    Muting::Minutes(3 * 60),
    Muting::Minutes(8 * 60),
    Muting::Minutes(24 * 60),
    Muting::Always,
];

impl AppState {
    /// What the menu of a listed server or conversation offers, in order;
    /// nothing for one that isn't listed.
    pub fn menu_choices(&self, id: &str) -> Vec<MenuChoice> {
        if self.servers.iter().any(|server| server.id == id) {
            self.server_choices(id)
        } else if self.is_folder(id) {
            self.folder_choices()
        } else if self.is_category(id) {
            self.notification_choices()
        } else {
            self.room_choices(id)
        }
    }

    /// Whether an id names a category of a listed Discord server: a room id
    /// in the server that names none of its rooms. Only a category's heading
    /// asks for a menu by one.
    pub fn is_category(&self, id: &str) -> bool {
        discord::parse_room(id).is_some_and(|(guild, _)| {
            guild != discord::DM_GUILD
                && self
                    .servers
                    .iter()
                    .any(|server| discord::parse_server(&server.id) == Some(guild))
                && !self.rooms.iter().any(|room| room.id == id)
        })
    }

    /// A Discord server channel's or category's notification choices.
    fn notification_choices(&self) -> Vec<MenuChoice> {
        if self.preview || self.discord_user.is_none() {
            return vec![];
        }
        vec![MenuChoice::ChannelMute, MenuChoice::ChannelNotifications]
    }

    /// What someone's menu offers, by Discord user id or Matrix ID: their
    /// profile when Yapfast knows them, a DM, Discord friendship and
    /// blocking, never for this account; in their DM, what the DM's menu
    /// offers.
    pub fn person_choices(&self, user: &str) -> Vec<MenuChoice> {
        // In their own DM, someone's menu is the DM's, less what's about it
        // as a conversation in the list; its ID is theirs.
        if let Some(dm) = self
            .selected_room()
            .filter(|room| room.direct && room.person.as_deref() == Some(user))
        {
            let mut choices = self.room_choices(&dm.id);
            choices.retain(|choice| !matches!(choice, MenuChoice::MarkRead | MenuChoice::CopyLink));
            return choices;
        }
        let me =
            self.discord_user.as_deref() == Some(user) || self.account.as_deref() == Some(user);
        let mut choices = vec![];
        let listed = self.selected_room().is_some() && self.person(user).is_some();
        let friend = self.friends.iter().any(|friend| friend.id == user);
        if listed || friend {
            choices.push(MenuChoice::Profile);
        }
        if !me && self.can_message(user) {
            choices.push(MenuChoice::Message);
        }
        // In a group DM call this account is in, someone who isn't in it
        // can be rung, or someone being rung stopped.
        if let Some(room) = self.selected_room().filter(|room| {
            room.direct && room.person.is_none() && room.capabilities.dm_calls && !room.request
        }) && self.voice.active()
            && self.voice.room.as_deref() == Some(room.id.as_str())
            && room.recipients.iter().any(|recipient| recipient == user)
        {
            if room.ringing.iter().any(|person| person.id == user) {
                choices.push(MenuChoice::StopRinging);
            } else if !room.people.iter().any(|person| person.id == user) {
                choices.push(MenuChoice::Ring);
            }
        }
        // Matrix IDs start with `@`; Discord user ids are numbers.
        if !me && !self.preview && !user.starts_with('@') && self.discord_user.is_some() {
            let blocked = self.is_blocked(user);
            match self.relation(user) {
                // Discord takes no request to someone blocked.
                Relation::Stranger if !blocked => choices.push(MenuChoice::AddFriend),
                Relation::Incoming => choices.push(MenuChoice::AcceptFriend),
                Relation::Outgoing => choices.push(MenuChoice::CancelFriendRequest),
                Relation::Stranger | Relation::Friend | Relation::Me | Relation::Bot => {}
            }
            // As a profile's More menu offers it in Discord's client.
            choices.push(if blocked {
                MenuChoice::Unblock
            } else {
                MenuChoice::Block
            });
        }
        if !self.preview {
            choices.push(MenuChoice::CopyId);
        }
        choices
    }

    /// Whether Yapfast can open a DM with someone: one that's listed, or a new
    /// one with a Discord friend, a member of the open Discord server's
    /// channel, or a Matrix user.
    pub(super) fn can_message(&self, user: &str) -> bool {
        self.dm_with(user).is_some()
            || (!self.preview
                && (user.starts_with('@')
                    || self.discord_friends.iter().any(|friend| friend == user)
                    || (self.discord_user.is_some()
                        && self.discord_server_open()
                        && self.person(user).is_some())))
    }

    /// Whether the open conversation is a Discord server's channel.
    pub(super) fn discord_server_open(&self) -> bool {
        self.selected
            .as_deref()
            .and_then(discord::parse_room)
            .is_some_and(|(guild, _)| guild != discord::DM_GUILD)
    }

    /// The listed one-to-one DM with someone.
    pub(super) fn dm_with(&self, user: &str) -> Option<&ChatRoom> {
        self.rooms
            .iter()
            .map(Arc::as_ref)
            .find(|room| room.direct && room.person.as_deref() == Some(user))
    }

    /// What a listed conversation's menu offers. The preview's rooms have no
    /// network to read them on or link to.
    fn room_choices(&self, id: &str) -> Vec<MenuChoice> {
        let Some(room) = self.rooms.iter().find(|room| room.id == id) else {
            return vec![];
        };
        let mut choices = vec![];
        if !self.preview && unread(room) {
            choices.push(MenuChoice::MarkRead);
        }
        let connected = self.voice.active() && self.voice.room.as_deref() == Some(id);
        if room.voice && !connected && self.can_join_voice(id) {
            choices.push(MenuChoice::JoinVoice);
        }
        if room.voice_chat() {
            choices.push(MenuChoice::OpenChat);
        }
        if room.person.is_some() {
            choices.push(MenuChoice::Profile);
        }
        if room.direct && !room.request && !self.preview {
            choices.push(if self.pinned.contains(&room.id) {
                MenuChoice::Unpin
            } else {
                MenuChoice::Pin
            });
        }
        // Adding to Favorites comes early and taking it off near the end, as
        // in Discord's menus.
        let favorite = (room.network == Network::Discord
            && !room.locked
            && !room.request
            && !self.preview
            && self.discord_online)
            .then(|| self.is_channel_favorite(id));
        if favorite == Some(false) {
            choices.push(MenuChoice::AddFavorite);
        }
        if room.direct && !connected && self.can_join_voice(id) {
            choices.push(MenuChoice::Call);
        }
        // In a one-to-one DM's call this account is in, the other person
        // can be rung again, or the ring stopped.
        if connected
            && room.direct
            && room.capabilities.dm_calls
            && !room.request
            && let Some(person) = &room.person
        {
            if room.ringing.iter().any(|ringing| &ringing.id == person) {
                choices.push(MenuChoice::StopRinging);
            } else if !room.people.iter().any(|present| &present.id == person) {
                choices.push(MenuChoice::Ring);
            }
        }
        let discord = room.network == Network::Discord
            && room.direct
            && !self.preview
            && self.discord_user.is_some();
        if discord && let Some(person) = &room.person {
            choices.push(MenuChoice::AddNote);
            let friend = self.friends.iter().find(|friend| &friend.id == person);
            match friend.map(|friend| friend.nickname.is_some()) {
                Some(false) => choices.push(MenuChoice::AddNickname),
                Some(true) => choices.push(MenuChoice::EditNickname),
                None => {}
            }
            if !room.request {
                choices.push(MenuChoice::CloseDm);
            }
            choices.extend(self.relationship_choices(person));
        }
        // Before muting, as in Discord's group menu; Discord edits a group
        // only while connected.
        if discord
            && room.person.is_none()
            && !room.request
            && room.capabilities.group_dms
            && self.discord_online
        {
            choices.push(MenuChoice::EditGroup);
        }
        if discord && !room.request {
            choices.push(if room.muted {
                MenuChoice::Unmute
            } else {
                MenuChoice::Mute
            });
        }
        // After muting, as in Discord's menu; Discord takes it only while
        // connected.
        if discord && room.person.is_none() && !room.request && self.discord_online {
            choices.push(MenuChoice::LeaveGroup);
        }
        // A thread's notifications are its own, which Yapfast doesn't change yet.
        if room.network == Network::Discord
            && !room.direct
            && !room.voice
            && !room.locked
            && room.parent.is_none()
        {
            choices.extend(self.notification_choices());
        }
        if favorite == Some(true) {
            choices.push(MenuChoice::RemoveFavorite);
        }
        if !self.preview {
            choices.extend([MenuChoice::CopyLink, MenuChoice::CopyId]);
        }
        choices
    }

    /// How a DM's or a server member's menu changes how this Discord
    /// account stands with someone: friendship, ignoring and blocking.
    pub(super) fn relationship_choices(&self, person: &str) -> Vec<MenuChoice> {
        let has = |list: &[String]| list.iter().any(|listed| listed == person);
        let blocked = self.is_blocked(person);
        let friendship = match self.relation(person) {
            Relation::Friend => Some(MenuChoice::Unfriend),
            // Discord takes no request to someone blocked.
            Relation::Stranger if !blocked => Some(MenuChoice::AddFriend),
            Relation::Incoming => Some(MenuChoice::AcceptFriend),
            Relation::Outgoing => Some(MenuChoice::CancelFriendRequest),
            Relation::Stranger | Relation::Me | Relation::Bot => None,
        };
        let ignore = if has(&self.discord_ignored) {
            MenuChoice::Unignore
        } else {
            MenuChoice::Ignore
        };
        let block = if blocked {
            MenuChoice::Unblock
        } else {
            MenuChoice::Block
        };
        friendship.into_iter().chain([ignore, block]).collect()
    }

    /// What a listed server's menu offers.
    fn server_choices(&self, id: &str) -> Vec<MenuChoice> {
        let mut choices = vec![];
        if self.preview {
            return choices;
        }
        if self.unread_channels(id).next().is_some() {
            choices.push(MenuChoice::MarkRead);
        }
        choices.extend([MenuChoice::CopyLink, MenuChoice::CopyId]);
        choices
    }

    /// Whether an id names a folder of servers on the rail.
    pub fn is_folder(&self, id: &str) -> bool {
        self.folder_servers(id).next().is_some()
    }

    /// The servers in a rail folder, in the rail's order.
    pub fn folder_servers(&self, id: &str) -> impl Iterator<Item = &ChatServer> {
        self.servers
            .iter()
            .map(Arc::as_ref)
            .filter(move |server| server.folder.as_ref().is_some_and(|folder| folder.id == id))
    }

    /// What a rail folder's menu offers: marking its servers read, always,
    /// as Discord's does; [`Self::folder_unread`] says whether it does
    /// anything, and the menu greys it when not.
    fn folder_choices(&self) -> Vec<MenuChoice> {
        if self.preview {
            vec![]
        } else {
            vec![MenuChoice::MarkRead]
        }
    }

    /// Whether any server of a rail folder has messages to read.
    pub fn folder_unread(&self, id: &str) -> bool {
        self.unread_in_folder(id).next().is_some()
    }

    /// The channels of a folder's servers with messages to read.
    fn unread_in_folder(&self, id: &str) -> impl Iterator<Item = &ChatRoom> {
        self.folder_servers(id)
            .flat_map(|server| self.unread_channels(&server.id))
    }

    /// The server's channels with messages to read.
    fn unread_channels(&self, id: &str) -> impl Iterator<Item = &ChatRoom> {
        let channels = self
            .servers
            .iter()
            .find(|server| server.id == id)
            .map(|server| server.channels.as_slice())
            .unwrap_or_default();
        self.rooms
            .iter()
            .map(Arc::as_ref)
            .filter(move |room| channels.contains(&room.id) && unread(room))
    }
}

pub(super) fn unread(room: &ChatRoom) -> bool {
    room.unread > 0 || room.mentions > 0
}

/// A link to a room or server that its network's apps open: Discord's own,
/// or matrix.to's, through the server a Matrix id names when it names one.
pub fn network_link(id: &str) -> String {
    match id.strip_prefix(discord::PREFIX) {
        Some(discord) => format!(
            "https://discord.com/channels/{}",
            discord.replacen(':', "/", 1)
        ),
        None => match id.split_once(':') {
            Some((_, server)) => format!("https://matrix.to/#/{id}?via={server}"),
            None => format!("https://matrix.to/#/{id}"),
        },
    }
}

/// A room's or server's id as its network knows it: a Discord channel's or
/// server's, or a Matrix room's or Space's.
pub fn network_id(id: &str) -> &str {
    match id.strip_prefix(discord::PREFIX) {
        Some(discord) => discord.rsplit(':').next().unwrap_or(discord),
        None => id,
    }
}

impl Application {
    pub(super) fn navigate(&mut self, navigation: Navigation) -> Vec<Effect> {
        if self.state.navigation == navigation {
            return vec![];
        }
        if let Navigation::Server(id) = &navigation
            && !self.state.servers.iter().any(|server| &server.id == id)
        {
            return vec![];
        }
        self.state.navigation = navigation;
        // A room restored records the screen it replaces in the history, so
        // they go once it has.
        let mut effects = self.restore_selection();
        self.state.dm_screen = None;
        self.state.add_friend = None;
        self.state.browse = None;
        self.state.onboarding = None;
        if let Navigation::Server(id) = self.state.navigation.clone() {
            effects.extend(self.maybe_open_onboarding(&id));
        }
        effects
    }

    /// Goes to wherever a conversation is listed and shows it; with `chat`,
    /// a voice channel's chat rather than its call.
    pub(super) fn open(&mut self, id: String, chat: bool) -> Vec<Effect> {
        let Some(room) = self.state.rooms.iter().find(|room| room.id == id) else {
            return self.open_thread(id, false);
        };
        let navigation = if room.direct {
            Some(Navigation::DirectMessages)
        } else {
            self.state
                .servers
                .iter()
                .find(|server| server.channels.contains(&id))
                .map(|server| Navigation::Server(server.id.clone()))
        };
        // It shows at once, as Discord's client goes straight to a link's
        // channel: the conversation last open there doesn't show on the
        // way, so a forum there isn't read. Showing it notes the history.
        if let Some(navigation) = navigation {
            self.state.navigation = navigation;
        }
        self.select_showing(id, chat)
    }

    /// Opens the quick switcher with nothing searched for, unless a dialog
    /// has the keyboard, or closes it.
    pub(super) fn toggle_switcher(&mut self) -> Vec<Effect> {
        if self.state.switcher.take().is_some() || self.state.dialog_open() {
            return vec![];
        }
        self.state.switcher = Some(String::new());
        // It ranks places by how much they're used, which Discord's
        // settings count.
        if self.state.discord_linked {
            return self.ask_places_used();
        }
        vec![]
    }

    /// Goes where the quick switcher found: to a server's channel shown
    /// last, or to a conversation.
    pub(super) fn switch_to(&mut self, id: String) -> Vec<Effect> {
        self.state.switcher = None;
        if self.state.servers.iter().any(|server| server.id == id) {
            self.navigate(Navigation::Server(id))
        } else {
            self.open(id, false)
        }
    }

    /// Goes to the call this account is in, as the channel line of Discord's
    /// voice panel does, unless it's what shows already: a voice channel's
    /// chat counts, as it's beside the same call in Discord.
    pub(super) fn go_to_call(&mut self) -> Vec<Effect> {
        let state = &self.state;
        let Some(id) = state.voice.room.clone().filter(|_| state.voice.active()) else {
            return vec![];
        };
        let showing = state
            .selected_room()
            .is_some_and(|room| room.id == id && state.in_scope(room))
            && state.dm_screen.is_none()
            && state.browse.is_none();
        if showing {
            return vec![];
        }
        self.open(id, false)
    }

    /// Switches the selected voice channel between its chat and its call.
    pub(super) fn show_voice_chat(&mut self, chat: bool) -> Vec<Effect> {
        match self.state.selected.clone() {
            Some(id) if self.state.voice_chat != chat => self.show_room(id, chat),
            _ => vec![],
        }
    }

    /// Opens a Discord thread that isn't listed, as a message's link to it
    /// or a notification from it does, in place of the open room or
    /// `beside` it: Discord tells a user account only of the threads it's
    /// in, so Yapfast asks for it, and opens it once it lists.
    pub(super) fn open_thread(&mut self, id: String, beside: bool) -> Vec<Effect> {
        let in_server = discord::parse_room(&id).is_some_and(|(guild, _)| {
            guild != discord::DM_GUILD
                && self
                    .state
                    .servers
                    .iter()
                    .any(|server| server.id == discord::server_id(guild))
        });
        if !in_server || self.state.preview || !self.state.discord_online {
            return vec![];
        }
        if beside {
            self.pending_aside = Some(id.clone());
        } else {
            self.pending_open = Some(id.clone());
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::OpenThread { room: id, beside },
        ))]
    }

    /// The thread [`Self::open_thread`] asked for couldn't be had.
    pub(super) fn thread_opened(&mut self, room: String, result: Result<(), String>) {
        if let Err(error) = result {
            let opening = self.pending_open.take_if(|pending| *pending == room);
            self.pending_jump.take_if(|(target, _)| *target == room);
            let beside = self.pending_aside.take_if(|pending| *pending == room);
            if opening.is_some() || beside.is_some() {
                self.state.notice = Some(error);
            }
        }
    }

    /// A click on a conversation in the list. Clicking a voice channel joins
    /// it, or asks before leaving another call, and leaves what's on screen
    /// as it is, as Discord's client does: the call shows in the voice dock
    /// until the channel is clicked again, or the dock's channel name. A
    /// voice channel whose chat mentions you opens on its chat as it joins,
    /// as Discord's does, and one that can't be joined shows. Restoring a
    /// selection, for example on navigation, never joins.
    pub(super) fn select_room(&mut self, id: String) -> Vec<Effect> {
        let voice = &self.state.voice;
        let in_call = voice.active() && voice.room.as_ref() == Some(&id);
        let joins = self
            .state
            .rooms
            .iter()
            .find(|room| room.id == id && room.voice && self.state.in_scope(room))
            .filter(|_| !in_call && self.state.can_join_voice(&id))
            .map(|room| room.mentions > 0 && room.voice_chat());
        let Some(chat) = joins else {
            return self.select(id);
        };
        let mut effects = if chat {
            self.select_showing(id.clone(), true)
        } else {
            vec![]
        };
        effects.extend(self.dispatch(Action::RequestJoinVoice(id)));
        effects
    }

    pub(super) fn message_person(&mut self, user: String) -> Vec<Effect> {
        if let Some(room) = self.state.dm_with(&user) {
            let room = room.id.clone();
            return self.dispatch(Action::Open(room));
        }
        if !self.state.can_message(&user) {
            return vec![];
        }
        self.starting_dm = true;
        let discord = !user.starts_with('@');
        vec![Effect::Backend(Command::StartDm { id: user, discord })]
    }

    pub(super) fn message_from_profile(&mut self, user: String, text: String) -> Vec<Effect> {
        let me = self.state.discord_user.as_deref() == Some(user.as_str())
            || self.state.account.as_deref() == Some(user.as_str());
        if text.trim().is_empty() || me || !self.state.can_message(&user) {
            return vec![];
        }
        self.state.profile = None;
        self.pending_message = Some(PendingMessage {
            user: user.clone(),
            text,
            shown: false,
        });
        self.message_person(user)
    }

    /// Sends what [`Action::MessageFromProfile`] holds once its DM is open
    /// and ready to send, or drops it once something else shows after it.
    pub(super) fn send_pending_message(&mut self) -> Vec<Effect> {
        let Some(pending) = &mut self.pending_message else {
            return vec![];
        };
        let dm = self
            .state
            .dm_with(&pending.user)
            .map(|room| room.id.clone());
        let Some(room) = dm.filter(|dm| self.state.selected.as_ref() == Some(dm)) else {
            if pending.shown {
                self.pending_message = None;
            }
            return vec![];
        };
        pending.shown = true;
        if !self.state.room_ready || self.state.sending.is_some() {
            return vec![];
        }
        let text = self
            .pending_message
            .take()
            .map(|pending| pending.text)
            .unwrap_or_default();
        self.send_text_in(room, text)
    }

    /// Marks a conversation read, or every conversation of a server, a
    /// folder of servers or a Discord category. The open conversation's
    /// unread banner goes with it, as Discord's does.
    pub(super) fn mark_read(&mut self, id: String) -> Vec<Effect> {
        if self.state.selected.as_deref() == Some(id.as_str()) {
            self.state.caught_up = true;
        }
        if !self.menu_choices(&id).contains(&MenuChoice::MarkRead) {
            return vec![];
        }
        let sync = self.state.sync_discord_reads;
        let rooms: Vec<String> = if self.state.servers.iter().any(|server| server.id == id) {
            self.state
                .unread_channels(&id)
                .map(|room| room.id.clone())
                .collect()
        } else if self.state.is_folder(&id) {
            self.state
                .unread_in_folder(&id)
                .map(|room| room.id.clone())
                .collect()
        } else if self.state.is_category(&id) {
            self.unread_in_category(&id)
        } else {
            vec![id]
        };
        if rooms
            .iter()
            .any(|room| self.state.selected.as_deref() == Some(room.as_str()))
        {
            self.state.caught_up = true;
        }
        // The inbox's messages of a room read go: those it has next time
        // are new.
        for room in &rooms {
            self.state.unreads.remove(room);
        }
        rooms
            .into_iter()
            .map(|room| Effect::Backend(Command::MarkRead { room, sync }))
            .collect()
    }

    /// Adds or removes one Discord reference in the account's Favorites.
    pub(super) fn favorite_channel(&self, room: String, favorite: bool) -> Vec<Effect> {
        let choice = if favorite {
            MenuChoice::AddFavorite
        } else {
            MenuChoice::RemoveFavorite
        };
        if !self.state.menu_choices(&room).contains(&choice) {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::FavoriteChannel { room, favorite },
        ))]
    }

    /// Pins a listed DM to the top of the DM list, or unpins it.
    pub(super) fn pin(&mut self, room: String, pinned: bool) -> Vec<Effect> {
        let choice = if pinned {
            MenuChoice::Pin
        } else {
            MenuChoice::Unpin
        };
        if self.state.menu_choices(&room).contains(&choice) {
            self.state.pinned.retain(|id| *id != room);
            if pinned {
                self.state.pinned.push(room);
            }
            self.state.people_changed();
        }
        vec![]
    }

    pub(super) fn close_dm(&mut self, room: String) -> Vec<Effect> {
        if !self
            .state
            .menu_choices(&room)
            .contains(&MenuChoice::CloseDm)
        {
            return vec![];
        }
        // Closed, it isn't pinned either.
        self.state.pinned.retain(|id| *id != room);
        self.state.people_changed();
        vec![Effect::Backend(Command::Discord(DiscordCommand::CloseDm {
            room,
        }))]
    }

    /// Asks before leaving a Discord group DM, from its menu, as Discord's
    /// client does.
    pub(super) fn ask_leave_group(&mut self, room: String) -> Vec<Effect> {
        if !self
            .state
            .menu_choices(&room)
            .contains(&MenuChoice::LeaveGroup)
        {
            return vec![];
        }
        let name = self
            .state
            .rooms
            .iter()
            .find(|known| known.id == room)
            .map(|known| known.name.clone())
            .unwrap_or_default();
        self.state.leave = Some(LeaveDialog {
            place: room,
            name,
            group: true,
            silent: false,
            leaving: false,
            error: None,
        });
        vec![]
    }

    pub(super) fn mute_dm(&self, room: String, muting: Muting) -> Vec<Effect> {
        let choice = if muting == Muting::Off {
            MenuChoice::Unmute
        } else {
            MenuChoice::Mute
        };
        if !self.state.menu_choices(&room).contains(&choice) {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(DiscordCommand::Mute {
            room,
            muting,
        }))]
    }

    pub(super) fn open_new_dm(&mut self) -> Vec<Effect> {
        if self.state.preview {
            return vec![];
        }
        self.state.new_dm = Some(NewDm::default());
        vec![Effect::Backend(Command::FindPeople {
            query: String::new(),
        })]
    }

    pub(super) fn start_dm(&mut self, contact: Contact) -> Vec<Effect> {
        let Some(new_dm) = self.state.new_dm.as_mut().filter(|new_dm| !new_dm.starting) else {
            return vec![];
        };
        new_dm.starting = true;
        new_dm.error = None;
        vec![Effect::Backend(Command::StartDm {
            id: contact.id,
            discord: contact.discord,
        })]
    }

    pub(super) fn load_pictures(&mut self, urls: Vec<String>) -> Vec<Effect> {
        // A marketplace row's icon is in the catalog's own bytes, not on a
        // server: it is decoded here, and only the rows on screen ask for it.
        #[cfg(feature = "plugins")]
        let urls = self.plugin_icons(urls);
        let wanted: Vec<String> = urls
            .into_iter()
            .filter(|url| self.requested_pictures.insert(url.clone()))
            .collect();
        if wanted.is_empty() || self.state.preview {
            vec![]
        } else {
            vec![Effect::Backend(Command::Discord(DiscordCommand::Pictures(
                wanted,
            )))]
        }
    }

    /// Asks for `urls` that aren't in memory, those already asked for too, so
    /// the download of each moves ahead of what was asked for since.
    pub(super) fn load_pictures_first(&mut self, urls: Vec<String>) -> Vec<Effect> {
        let wanted: Vec<String> = urls
            .into_iter()
            .filter(|url| !url.is_empty() && !self.state.pictures.contains_key(url))
            .collect();
        if wanted.is_empty() || self.state.preview {
            return vec![];
        }
        self.requested_pictures.extend(wanted.iter().cloned());
        vec![Effect::Backend(Command::Discord(DiscordCommand::Pictures(
            wanted,
        )))]
    }

    /// Steps back or forward through the places visited, to the next one
    /// still there.
    pub(super) fn walk_history(&mut self, back: bool) -> Vec<Effect> {
        let state = &mut self.state;
        let current = state.place();
        let target = loop {
            let stack = if back {
                &mut state.nav_back
            } else {
                &mut state.nav_forward
            };
            let Some(place) = stack.pop() else {
                return vec![];
            };
            if Some(&place) != current.as_ref() && state.place_exists(&place) {
                break place;
            }
        };
        if let Some(current) = current {
            let other = if back {
                &mut state.nav_forward
            } else {
                &mut state.nav_back
            };
            other.push(current);
        }
        state.nav_walking = true;
        let effects = self.show_place(target);
        self.state.nav_walking = false;
        effects
    }

    /// Shows a place, going to the server or the direct messages it belongs to.
    fn show_place(&mut self, place: HistoryPlace) -> Vec<Effect> {
        match place {
            HistoryPlace::Room(id) => self.open(id, false),
            HistoryPlace::Dm(screen) => {
                let mut effects = self.navigate(Navigation::DirectMessages);
                effects.extend(self.open_dm_screen(screen));
                effects
            }
            HistoryPlace::Browse(server) => {
                let mut effects = self.navigate(Navigation::Server(server));
                effects.extend(self.open_browse());
                effects
            }
        }
    }

    pub(super) fn select(&mut self, id: String) -> Vec<Effect> {
        self.select_showing(id, false)
    }

    /// Selects a room; with `chat`, a voice channel shows its chat rather
    /// than its call.
    fn select_showing(&mut self, id: String, chat: bool) -> Vec<Effect> {
        // A thread beside the channel goes when another room shows. A room a
        // plugin shows beside stays, unless it's the one that shows.
        let changes = self.state.selected.as_ref() != Some(&id)
            && self
                .state
                .rooms
                .iter()
                .any(|room| room.id == id && self.state.in_scope(room));
        let stays = self
            .state
            .aside
            .as_ref()
            .is_some_and(|aside| aside.split && aside.room != id);
        let mut effects = if changes && !stays {
            self.close_aside()
        } else {
            vec![]
        };
        if changes {
            // As in Discord's client, a failed control's line goes with
            // the channel.
            self.state.interaction_failed = None;
        }
        effects.extend(self.show_room(id, chat));
        effects.extend(self.ask_activity());
        effects
    }

    fn show_room(&mut self, id: String, chat: bool) -> Vec<Effect> {
        let Some(room) = self
            .state
            .rooms
            .iter()
            .find(|room| room.id == id && self.state.in_scope(room))
        else {
            return vec![];
        };
        // A voice channel shows its call, or with `chat` its messages.
        let chat = chat && room.voice_chat();
        let voice_room = room.voice && !chat;
        let locked = room.locked;
        let forum = room.forum;
        // Where the "New" divider goes, from before showing the room reads it.
        let read_marker = (room.unread > 0 || room.mentions > 0)
            .then(|| room.last_read.clone())
            .flatten();
        // Messages after the last one read are new.
        let seen = room.last_read.clone();
        self.held_unread.take_if(|held| *held != id);
        // Where the history goes back to, before the room replaces a screen.
        if !self.state.nav_walking {
            let previous = self.state.place();
            self.state
                .record_visit(previous, &HistoryPlace::Room(id.clone()));
        }
        self.remember_view();
        self.last_selected
            .insert(self.state.navigation.clone(), id.clone());
        self.state.dm_screen = None;
        self.state.add_friend = None;
        self.state.browse = None;
        self.dismiss_onboarding();
        // Showing another room forgets a stream to watch in another call.
        self.state.pending_watch.take_if(|(room, _)| *room != id);
        // Discord's client counts each conversation opened.
        if self.state.selected.as_ref() != Some(&id) {
            self.state.places_used.visit(&id, crate::clock::now_ms());
        }
        self.state.selected = Some(id.clone());
        self.state.voice_chat = chat;
        self.state.confirm_delete = None;
        self.state.confirm_end_poll = None;
        self.state.poll_draft = None;
        self.state.forwarding = None;
        self.state.viewer = None;
        self.state.video = None;
        self.state.voice_message = None;
        self.state.profile = None;
        self.state.room_ready = self.state.preview || voice_room;
        self.state.loading_history = false;
        // The preview's samples are all there is.
        self.state.history_start = self.state.preview;
        self.state.history_failed = false;
        self.state.detached = false;
        self.state.loading_later = false;
        self.state.later_failed = false;
        self.state.jump = None;
        self.seeking = None;
        self.focusing = false;
        self.state.first_unread = None;
        self.state.caught_up = false;
        self.read_marker = read_marker.map(|marker| (marker, false));
        self.divider_waits = false;
        self.state.seen = seen;
        self.placing_seen = true;
        self.state.notice = None;
        self.state.messages = Arc::new(vec![]);
        self.visible_messages.clear();
        // The member list is another room's now: what a plugin badged its
        // people with goes with it.
        #[cfg(feature = "plugins")]
        {
            self.visible_members.clear();
            self.badges_rooms = None;
        }
        self.state.members = None;
        self.state.member_rows = None;
        // A voice channel's call leaves its chat's messages for later.
        if !self.state.preview
            && !voice_room
            && let Some(index) = self.shown.iter().position(|shown| shown.room == id)
        {
            let shown = self.shown.remove(index);
            self.state.messages = shown.messages;
            self.state.members = shown.members;
            self.state.member_rows = shown.member_rows;
            self.state.room_ready = true;
            // Its commands' rows as they are now, not as they were.
            self.show_sent_commands();
        }
        self.state.selection_version = self.state.selection_version.wrapping_add(1);
        // Typing is followed only in the open conversation, so what's known of others is stale.
        self.state.typing.clear();
        self.forget_matrix_typing();
        self.state.mention_query = None;
        self.state.mention_groups.clear();
        self.state.found_members.clear();
        self.state.role = None;
        self.state.pins = None;
        // A server's search stays open in its channels.
        if self.state.search.is_some() && self.state.search_shown().is_none() {
            self.state.search = None;
        }
        self.state.add_people = None;
        self.state.group_edit = None;
        let mut effects = self.close_threads();
        effects.extend(self.drop_voice_recording());
        self.state.topic = None;
        self.searched.clear();
        // The list of threads goes, as the popout does in Discord's client,
        // and so does a new thread's form.
        effects.extend(self.close_forum());
        self.state.new_thread = None;
        if self.state.preview {
            if !voice_room {
                self.state.messages = Arc::new(self.samples.get(&id).cloned().unwrap_or_default());
                self.state.members = Some(Ok(Arc::new(preview_members(&id))));
            }
        } else if voice_room {
            effects.push(Effect::Backend(Command::CloseRoom));
        } else if forum && !locked {
            // Its posts show in place of messages, which it has none of.
            self.state.room_ready = true;
            effects.push(Effect::Backend(Command::CloseRoom));
            effects.extend(self.show_forum(id));
            effects.extend(self.mark_discord_read());
        } else if locked {
            // Discord would refuse its messages, and refusals count against
            // the account, so Yapfast doesn't ask.
            self.state.room_ready = true;
            self.state.notice =
                Some("Your roles on this Discord server don't let you read this channel.".into());
            effects.push(Effect::Backend(Command::CloseRoom));
        } else {
            effects.push(Effect::Backend(Command::Open(id)));
            // An unread Discord channel that shows nothing yet opens at its
            // last read message: the messages around it load beside the
            // newest, rather than once those showed they don't reach it.
            // The backend answers from what it kept when that reaches it.
            if self.state.messages.is_empty()
                && let Some((marker, false)) = self.read_marker.clone()
                && discord::item_order(&marker).is_some()
            {
                self.read_marker = Some((marker.clone(), true));
                effects.extend(self.focus(marker));
            }
        }
        effects
    }

    pub(super) fn restore_selection(&mut self) -> Vec<Effect> {
        let remembered = self.last_selected.get(&self.state.navigation);
        let next = self
            .state
            .rooms
            .iter()
            .map(Arc::as_ref)
            .find(|room| Some(&room.id) == remembered && self.state.in_scope(room))
            // A message request opens only when chosen.
            .or_else(|| self.state.scoped_rooms().find(|room| !room.request))
            .map(|room| room.id.clone());
        if let Some(id) = next {
            self.select(id)
        } else {
            self.deselect()
        }
    }

    /// Closes the conversation on screen, leaving none selected.
    pub(super) fn deselect(&mut self) -> Vec<Effect> {
        // A room a plugin shows beside stays, as on the friends list.
        let mut effects = if self.state.aside.as_ref().is_some_and(|aside| aside.split) {
            vec![]
        } else {
            self.close_aside()
        };
        effects.extend(self.close_room());
        effects
    }

    /// Leaving a channel or thread marked unread lets it be read again.
    pub(super) fn let_go_unread(&mut self) {
        let aside = self.state.aside.as_ref().map(|aside| &aside.room);
        let selected = self.state.selected.as_ref();
        self.held_unread
            .take_if(|held| Some(&*held) != selected && Some(&*held) != aside);
    }

    fn close_room(&mut self) -> Vec<Effect> {
        self.held_unread = None;
        let mut effects = self.close_threads();
        effects.extend(self.close_forum());
        effects.extend(self.drop_voice_recording());
        self.remember_view();
        self.state.selected = None;
        self.state.confirm_delete = None;
        self.state.confirm_end_poll = None;
        self.state.poll_draft = None;
        self.state.forwarding = None;
        self.state.viewer = None;
        self.state.video = None;
        self.state.voice_message = None;
        self.state.room_ready = false;
        self.state.loading_history = false;
        self.state.history_start = false;
        self.state.history_failed = false;
        self.state.detached = false;
        self.state.loading_later = false;
        self.state.later_failed = false;
        self.seeking = None;
        self.focusing = false;
        self.state.first_unread = None;
        self.read_marker = None;
        self.divider_waits = false;
        self.state.seen = None;
        self.placing_seen = false;
        self.state.notice = None;
        self.state.messages = Arc::new(vec![]);
        self.visible_messages.clear();
        #[cfg(feature = "plugins")]
        {
            self.visible_members.clear();
            self.badges_rooms = None;
        }
        self.state.members = None;
        self.state.member_rows = None;
        self.state.topic = None;
        self.state.selection_version = self.state.selection_version.wrapping_add(1);
        self.forget_matrix_typing();
        if !self.state.preview {
            effects.push(Effect::Backend(Command::CloseRoom));
        }
        effects
    }

    /// Matrix says who types only in the open room, and closing it ends
    /// that without a word, so its DMs' typing goes as it closes. Discord
    /// says who types in every channel, and when they stop, so its DMs'
    /// rows keep theirs.
    fn forget_matrix_typing(&mut self) {
        self.state
            .typing_dms
            .retain(|room| Network::of(room) == Network::Discord);
    }

    /// Shows the Matrix and Discord lists together, leaving a server or
    /// conversation that disappeared.
    pub(super) fn show_lists(&mut self) -> Vec<Effect> {
        #[cfg(feature = "discord")]
        let (discord_rooms, discord_servers) =
            (self.discord_index.rooms(), self.discord_index.servers());
        #[cfg(not(feature = "discord"))]
        let (discord_rooms, discord_servers) = (std::iter::empty(), std::iter::empty());
        let rooms = chat::sync_list(
            &mut self.state.rooms,
            self.matrix_rooms.iter().chain(discord_rooms),
        );
        let servers = chat::sync_list(
            &mut self.state.servers,
            self.matrix_servers.iter().chain(discord_servers),
        );
        if rooms || servers {
            self.state.list_changes = self.state.list_changes.wrapping_add(1);
        }
        if let Navigation::Server(id) = &self.state.navigation
            && !self.state.servers.iter().any(|server| &server.id == id)
        {
            self.state.navigation = Navigation::DirectMessages;
        }
        // A screen of the DM list stands in for a conversation, as Browse
        // Channels does for a server's.
        if self.state.dm_screen.is_some() && self.state.navigation == Navigation::DirectMessages {
            return vec![];
        }
        match &self.state.browse {
            Some(browse) if Navigation::Server(browse.server.clone()) == self.state.navigation => {
                return vec![];
            }
            Some(_) => self.state.browse = None,
            None => {}
        }
        if !self
            .state
            .rooms
            .iter()
            .any(|room| Some(&room.id) == self.state.selected.as_ref() && self.state.in_scope(room))
        {
            return self.restore_selection();
        }
        vec![]
    }
}
