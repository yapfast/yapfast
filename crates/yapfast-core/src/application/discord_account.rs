//! The linked Discord account: its friends and requests, linking, the custom status, and what its snapshots list.

use super::{members, *};

/// A DM call that started ringing this account: the room, the caller (id
/// and name) when known, and whether it is a group's call.
#[cfg(feature = "plugins")]
type RingingCall = (String, Option<(String, String)>, bool);

impl Application {
    /// Tells Discord of the person's absence as the window reports it, with
    /// the plugins' say (`presence.idle_options`, with the plugin system):
    /// `stay` keeps the last absence past the window's return until
    /// `presence.wake`, and `after_minutes` sets when idle shows. The plugins
    /// hear `idle_change` as the absence starts or ends.
    pub(super) fn tell_discord_away(&mut self, since: Option<u64>, show_idle: bool) -> Vec<Effect> {
        #[cfg(feature = "plugins")]
        let (stay, idle_after_ms) = {
            let options = self.plugin_idle_options();
            (
                options.is_some_and(|options| options.stay),
                options
                    .and_then(|options| options.after_minutes)
                    .map(|minutes| u64::from(minutes) * 60_000),
            )
        };
        #[cfg(not(feature = "plugins"))]
        let (stay, idle_after_ms) = (false, None);
        let since = match since {
            None if stay => self.state.away_since,
            since => since,
        };
        let was_away = self.state.away_since.is_some();
        self.state.away_since = since;
        let mut effects = self.feed_quiet_since(since);
        effects.push(Effect::Backend(Command::Discord(
            DiscordCommand::Inactive {
                since,
                show_idle,
                idle_after_ms,
            },
        )));
        #[cfg(feature = "plugins")]
        if was_away != since.is_some() {
            self.plugins_idle_change(since);
        }
        #[cfg(not(feature = "plugins"))]
        let _ = was_away;
        effects
    }
    pub(super) fn open_dm_screen(&mut self, screen: DmScreen) -> Vec<Effect> {
        if self.state.dm_screen == Some(screen)
            || self.state.navigation != Navigation::DirectMessages
        {
            return vec![];
        }
        let open = self.state.dm_screen.is_some();
        // The add-friend page is part of the friends screen.
        self.state.add_friend = None;
        if !self.state.nav_walking {
            let previous = self.state.place();
            self.state.record_visit(previous, &HistoryPlace::Dm(screen));
        }
        self.state.dm_screen = Some(screen);
        if open { vec![] } else { self.deselect() }
    }

    pub(super) fn add_friend(&mut self, username: String) -> Vec<Effect> {
        let username = username.trim().trim_start_matches('@').to_lowercase();
        let Some(dialog) = self
            .state
            .add_friend
            .as_mut()
            .filter(|dialog| !dialog.sending)
        else {
            return vec![];
        };
        if username.is_empty() {
            return vec![];
        }
        dialog.sending = true;
        dialog.outcome = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::AddFriend { username },
        ))]
    }

    pub(super) fn change_username(&mut self, username: String, password: String) -> Vec<Effect> {
        if self.state.username_saving {
            return vec![];
        }
        let username = username.trim().trim_start_matches('@').to_lowercase();
        if let Err(reason) = validate_discord_username(&username) {
            self.state.username_error = Some(reason.into());
            return vec![];
        }
        if password.is_empty() {
            self.state.username_error = Some("Enter your current password.".into());
            return vec![];
        }
        if self.state.account_username.as_deref() == Some(username.as_str()) {
            self.state.username_error = Some("That's already your username.".into());
            return vec![];
        }
        self.state.username_saving = true;
        self.state.username_error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ChangeUsername { username, password },
        ))]
    }

    pub(super) fn username_changed(&mut self, result: Result<String, String>) {
        self.state.username_saving = false;
        match result {
            Ok(username) => {
                self.state.username_error = None;
                // Only the username: with Matrix, the account's name and
                // avatar shown are Matrix's, not this Discord account's.
                #[cfg(feature = "discord")]
                self.describe_active_account(&username, "", "");
                self.state.account_username = Some(username);
            }
            Err(error) => {
                self.state.username_error = Some(error);
            }
        }
    }

    pub(super) fn set_custom_status(
        &mut self,
        emoji: Option<String>,
        text: String,
        clear_after: ClearAfter,
    ) -> Vec<Effect> {
        let text = text.trim().to_owned();
        let emoji = emoji.filter(|emoji| !emoji.is_empty());
        if text.is_empty() && emoji.is_none() {
            return self.dispatch(Action::ClearCustomStatus);
        }
        let (emoji, emoji_id) = match emoji {
            Some(name) if name.contains(':') => match self.status_emoji(&name) {
                Ok(found) => (
                    Some(found.text.trim_matches(':').to_owned()),
                    Some(found.id),
                ),
                Err(error) => {
                    if let Some(editor) = &mut self.state.status_editor {
                        editor.error = Some(error.into());
                    }
                    return vec![];
                }
            },
            emoji => (emoji, None),
        };
        let status = chat::CustomStatus {
            text,
            emoji,
            emoji_id,
            expires_at_ms: clear_after.at(chrono::Local::now()),
        };
        self.save_status(Some(status))
    }

    pub(super) fn answer_request(&self, accept: bool) -> Vec<Effect> {
        match self.state.selected_room() {
            Some(room) if room.request && self.state.discord_online => {
                vec![Effect::Backend(Command::Discord(
                    DiscordCommand::AnswerRequest {
                        room: room.id.clone(),
                        accept,
                    },
                ))]
            }
            _ => vec![],
        }
    }

    /// Keeps the profile beside a one-to-one DM to the open DM's other
    /// person, fetching the rest of a Discord profile once per person.
    pub(super) fn show_panel_profile(&mut self) -> Vec<Effect> {
        let room = self.state.one_to_one().filter(|_| self.state.profile_panel);
        let Some((room, person)) = room.and_then(|room| Some((room, room.person.clone()?))) else {
            self.state.panel_profile = None;
            return vec![];
        };
        if self
            .state
            .panel_profile
            .as_ref()
            .is_some_and(|view| view.profile.id == person)
        {
            return vec![];
        }
        let fetch = room.network == Network::Discord && !self.state.preview;
        let (room, profile) = (room.id.clone(), dm_profile(room, person.clone()));
        self.state.panel_profile = Some(Arc::new(ProfileView {
            profile,
            large: false,
            loading: fetch,
            kept: false,
            note: None,
            ..Default::default()
        }));
        if fetch {
            vec![Effect::Backend(Command::Discord(DiscordCommand::Profile {
                room,
                user: person,
                effect: self.state.cosmetics.effects,
                // The DM's panel draws no frame, so nothing of one is fetched.
                frame: false,
                badges: self.state.cosmetics.badges,
            }))]
        } else {
            vec![]
        }
    }

    /// Reading the newest messages of an unread Discord channel reads it,
    /// as Discord's client does: once they're in view with the window in
    /// front, and the "New" divider is placed, so the view isn't about to
    /// jump to it, and Mark Unread didn't mark it unread since it opened. A
    /// forum reads on showing it. Matrix rooms are read in the backend.
    pub(super) fn mark_discord_read(&self) -> Vec<Effect> {
        match self.state.selected_room() {
            Some(room)
                // A window of older messages doesn't read the newest.
                if self.state.room_ready
                    && !self.state.detached
                    && (room.forum || self.state.reading && self.read_marker.is_none())
                    && room.network == Network::Discord
                    && (room.unread > 0 || room.mentions > 0)
                    && self.held_unread.as_ref() != Some(&room.id) =>
            {
                vec![Effect::Backend(Command::MarkRead {
                    room: room.id.clone(),
                    sync: self.state.sync_discord_reads,
                })]
            }
            _ => vec![],
        }
    }

    pub(super) fn list_discord(&mut self) -> Vec<Effect> {
        #[allow(unused_mut, reason = "only builds with Discord add to it")]
        let mut effects = vec![];
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            let rung: Vec<String> = self
                .discord_index
                .rooms()
                .filter(|room| room.incoming)
                .map(|room| room.id.clone())
                .collect();
            self.discord_index
                .update(snapshot, self.state.show_hidden_channels);
            // A call that starts ringing this account notifies once, unless
            // it's set to Do Not Disturb or a plugin keeps the room's calls
            // quiet; plugins hear of it either way.
            let silent = self.state.do_not_disturb();
            #[cfg(feature = "plugins")]
            let mut started: Vec<RingingCall> = Vec::new();
            for room in self.discord_index.rooms() {
                #[cfg(feature = "plugins")]
                let quiet = self.state.plugin_quiet_calls.contains(&room.id);
                #[cfg(not(feature = "plugins"))]
                let quiet = false;
                if room.incoming
                    && !rung.contains(&room.id)
                    && self.state.voice.room.as_ref() != Some(&room.id)
                {
                    #[cfg(feature = "plugins")]
                    started.push((
                        room.id.clone(),
                        room.people
                            .first()
                            .map(|caller| (caller.id.clone(), caller.name.clone())),
                        room.person.is_none(),
                    ));
                }
                if room.incoming
                    && !silent
                    && !quiet
                    && !rung.contains(&room.id)
                    && self.state.voice.room.as_ref() != Some(&room.id)
                {
                    let caller = room.people.first();
                    effects.push(Effect::Notify(chat::Alert {
                        plugin: None,
                        room: room.id.clone(),
                        title: room.name.clone(),
                        body: match caller {
                            Some(caller) if room.person.is_none() => {
                                format!("{} is calling", caller.name)
                            }
                            _ => "Incoming call".into(),
                        },
                        picture: room
                            .avatar
                            .as_ref()
                            .and_then(|avatar| self.state.pictures.get(avatar).cloned()),
                        call: true,
                        mention: false,
                        quiet: false,
                        volume: None,
                    }));
                }
            }
            #[cfg(feature = "plugins")]
            for (room, caller, group) in started {
                self.plugins_call_incoming(room, caller, group);
            }
        }
        effects.extend(self.show_lists());
        effects
    }

    /// How linking a Discord account goes, from [`Effect::LinkDiscord`].
    #[cfg(feature = "discord")]
    pub fn linking(&mut self, progress: crate::discord_link::Progress) -> Vec<Effect> {
        use crate::discord_link::Progress;
        // A timed-out blocking save can finish after the import or another
        // linking run has ended. Refresh it without starting a connection.
        match progress {
            Progress::ImportSaveStarted => return vec![],
            Progress::ImportSaveFinished { linked } => {
                self.state.discord_linked |= linked;
                return self.refresh_imported_accounts();
            }
            _ => {}
        }
        // Linking that was stopped says nothing more.
        let Some(link) = &mut self.state.discord_link else {
            return vec![];
        };
        match progress {
            Progress::Code(address) => *link = DiscordLink::Code(address),
            Progress::Scanned(name) => *link = DiscordLink::Scanned(name),
            // The browser shows the captcha; the dialog says so and can
            // open it again.
            Progress::Captcha(page) => {
                *link = DiscordLink::Captcha(page.clone());
                return vec![Effect::OpenPage(page)];
            }
            // A code that showed expired, so a new one replaces it. Without
            // one, the service turned Yapfast away.
            Progress::Expired if *link == DiscordLink::Starting => {
                *link = DiscordLink::Failed(
                    "Discord's login service closed the connection. Try again.".into(),
                );
            }
            Progress::Expired => {
                *link = DiscordLink::Starting;
                return vec![Effect::LinkDiscord];
            }
            Progress::NoKeyring => *link = DiscordLink::NoKeyring,
            Progress::Failed(error) => {
                if *link == DiscordLink::CancellingImport {
                    return self.finish_cancelled_import(Notice::Error(error), false, false);
                }
                *link = if *link == DiscordLink::Importing {
                    DiscordLink::ImportFailed(error)
                } else {
                    DiscordLink::Failed(error)
                };
            }
            Progress::ImportCancelled {
                message,
                linked,
                save_pending,
            } => {
                return self.finish_cancelled_import(Notice::Info(message), linked, save_pending);
            }
            Progress::ImportSaveStarted | Progress::ImportSaveFinished { .. } => unreachable!(),
            Progress::Imported(message) => {
                if *link == DiscordLink::CancellingImport {
                    return self.finish_cancelled_import(
                        Notice::Info(format!("Import cancelled. {message}")),
                        true,
                        false,
                    );
                }
                let already_connected = self.state.discord_linked && self.state.account.is_some();
                self.state.discord_link = None;
                self.state.manage_accounts = None;
                self.state.discord_linked = true;
                let effects = if already_connected {
                    vec![Effect::Backend(Command::Discord(
                        DiscordCommand::ListAccounts,
                    ))]
                } else if self.state.account.is_some() {
                    vec![Effect::Backend(Command::Discord(
                        DiscordCommand::ConnectSaved,
                    ))]
                } else {
                    self.start(chat::Start::Restore)
                };
                self.state.notice = Some(super::Notice::Info(message));
                return effects;
            }
            Progress::Checking => *link = DiscordLink::Checking,
            Progress::Linked(connection) => {
                self.state.discord_link = None;
                self.state.discord_linked = true;
                // A running Yapfast connects the account; one without Matrix
                // signs in with it.
                return if self.state.account.is_some() {
                    vec![Effect::Backend(Command::Discord(DiscordCommand::Start(
                        connection,
                    )))]
                } else {
                    self.start(chat::Start::Discord(connection))
                };
            }
        }
        vec![]
    }

    /// Sends the custom status to Discord from its dialog.
    pub(super) fn save_status(&mut self, status: Option<chat::CustomStatus>) -> Vec<Effect> {
        let Some(editor) = self
            .state
            .status_editor
            .as_mut()
            .filter(|editor| !editor.saving)
        else {
            return vec![];
        };
        editor.saving = true;
        editor.error = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SetCustomStatus(status),
        ))]
    }

    /// The custom emoji for a status, by its `:name:` or its `name:id` key,
    /// which only Nitro may use.
    pub(super) fn status_emoji(&self, name: &str) -> Result<chat::CustomEmoji, &'static str> {
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            if !snapshot
                .account
                .as_ref()
                .is_some_and(|account| account.premium_type > 0)
            {
                return Err("A custom emoji in a status needs Discord Nitro.");
            }
            return snapshot
                .servers
                .iter()
                .flat_map(|server| server.emojis.iter())
                .find(|emoji| {
                    emoji.available
                        && (format!(":{}:", emoji.name) == name
                            || format!("{}:{}", emoji.name, emoji.id) == name)
                })
                .map(|emoji| chat::CustomEmoji {
                    text: format!(":{}:", emoji.name),
                    id: emoji.id.clone(),
                    animated: emoji.animated,
                    usable: true,
                    picture: yapfast_discord::ready::custom_emoji(
                        &emoji.id,
                        emoji.animated,
                        chat::EMOJI_PICTURE_SIZE,
                    ),
                })
                .ok_or("None of your servers has that emoji.");
        }
        let _ = name;
        Err("Discord isn't linked on this device.")
    }

    pub(super) fn change_relationship(
        &self,
        user: String,
        change: chat::RelationshipChange,
        location: &'static str,
    ) -> Vec<Effect> {
        if self.state.discord_user.is_none() || self.state.preview {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::Relationship {
                user,
                change,
                location,
            },
        ))]
    }

    /// Opens a dialog about a Discord user, from their DM's menu, their
    /// menu as a server member or their profile's, which `location` names,
    /// fetching the note it shows. A server's own dialogs open through
    /// [`Self::ask_member`].
    pub(super) fn ask_person(
        &mut self,
        user: String,
        ask: PersonAsk,
        location: &'static str,
    ) -> Vec<Effect> {
        if self.state.discord_user.is_none()
            || self.state.preview
            || self.state.relation(&user) == Relation::Me
            || user.starts_with('@')
        {
            return vec![];
        }
        if ask == PersonAsk::Call && self.state.skip_call_prompt {
            return self.call_person(user);
        }
        let friend = self.state.friends.iter().find(|friend| friend.id == user);
        // As their DM names them, or the open channel, or their profile.
        let name = self
            .state
            .dm_with(&user)
            .map(|room| room.name.clone())
            .or_else(|| self.state.person(&user).map(|person| person.name))
            .or_else(|| friend.map(|friend| friend.name.clone()))
            .or_else(|| {
                self.state
                    .profile
                    .as_ref()
                    .filter(|view| view.profile.id == user)
                    .map(|view| view.profile.name.clone())
            });
        let Some(name) = name else {
            return vec![];
        };
        let mut server = None;
        let text = match ask {
            PersonAsk::LocalNickname => return vec![],
            PersonAsk::Note => None,
            PersonAsk::Nickname => match friend {
                Some(friend) => Some(friend.nickname.clone().unwrap_or_default()),
                None => return vec![],
            },
            PersonAsk::Call | PersonAsk::Unfriend | PersonAsk::Block => Some(String::new()),
            PersonAsk::TransferGroupOwnership => {
                if !self.can_manage_group_member(&user) {
                    return vec![];
                }
                let Some(room) = self.state.selected.clone() else {
                    return vec![];
                };
                server = Some(room);
                Some(String::new())
            }
            PersonAsk::ServerNickname | PersonAsk::Timeout | PersonAsk::Kick | PersonAsk::Ban => {
                return vec![];
            }
        };
        self.state.person_dialog = Some(PersonDialog {
            user: user.clone(),
            name,
            ask,
            location,
            text,
            saving: false,
            error: None,
            server,
            choice: 0,
        });
        if ask == PersonAsk::Note {
            vec![Effect::Backend(Command::Discord(DiscordCommand::Note {
                user,
            }))]
        } else {
            vec![]
        }
    }

    /// Takes `user` out of the open group DM this account owns, with no
    /// dialog first: Discord's client removes them as soon as Remove From
    /// Group is chosen. A failure shows as a notice.
    pub(super) fn remove_from_group(&self, user: String) -> Vec<Effect> {
        if !self.can_manage_group_member(&user) {
            return vec![];
        }
        let Some(room) = self.state.selected.clone() else {
            return vec![];
        };
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::RemoveFromGroup { room, user },
        ))]
    }

    /// Carries out what the person dialog asks for: saving the note or
    /// nickname written, unfriending or blocking, or a member's change with
    /// its reason.
    pub(super) fn answer_person(&mut self, text: String) -> Vec<Effect> {
        let Some(dialog) = self
            .state
            .person_dialog
            .as_mut()
            .filter(|dialog| !dialog.saving && dialog.text.is_some())
        else {
            return vec![];
        };
        let user = dialog.user.clone();
        let location = dialog.location;
        let text = text.trim().to_owned();
        let command = match dialog.ask {
            PersonAsk::Call => {
                self.state.person_dialog = None;
                return self.call_person(user);
            }
            PersonAsk::LocalNickname => return vec![],
            PersonAsk::Note => DiscordCommand::SetNote { user, note: text },
            PersonAsk::Nickname => DiscordCommand::SetNickname {
                user,
                nickname: text,
            },
            PersonAsk::Unfriend | PersonAsk::Block => {
                let change = if dialog.ask == PersonAsk::Block {
                    chat::RelationshipChange::Block
                } else {
                    chat::RelationshipChange::Unfriend
                };
                self.state.person_dialog = None;
                // Discord's client names a confirmation by the menu it came from.
                return self.change_relationship(user, change, location);
            }
            PersonAsk::TransferGroupOwnership => {
                let Some(room) = dialog.server.clone() else {
                    return vec![];
                };
                DiscordCommand::TransferGroupOwnership { room, user }
            }
            PersonAsk::ServerNickname | PersonAsk::Timeout | PersonAsk::Kick | PersonAsk::Ban => {
                let Some(server) = dialog.server.clone() else {
                    return vec![];
                };
                let change = members::change(dialog.ask, dialog.choice, text);
                DiscordCommand::Member {
                    server,
                    user,
                    change,
                }
            }
        };
        dialog.saving = true;
        dialog.error = None;
        vec![Effect::Backend(Command::Discord(command))]
    }

    /// Takes what the connected account says of itself into its row of the
    /// switcher. The list is read when Yapfast starts, before the account
    /// has connected, so a login linked before there could be several has
    /// no name or picture in it until now; the connection's own data fills
    /// them in, and keeps them current when they change.
    #[cfg(feature = "discord")]
    pub(super) fn describe_active_account(&mut self, username: &str, name: &str, avatar: &str) {
        let active = self.state.discord_active.as_str();
        let Some(row) = self
            .state
            .discord_accounts
            .iter_mut()
            .find(|account| account.id == active)
        else {
            return;
        };
        if !username.is_empty() && row.username != username {
            username.clone_into(&mut row.username);
        }
        if !name.is_empty() && row.name != name {
            name.clone_into(&mut row.name);
        }
        if !avatar.is_empty() && row.avatar.as_deref() != Some(avatar) {
            row.avatar = Some(avatar.to_owned());
        }
    }

    /// Asks for this account's recent mentions under the Mentions inbox's
    /// filter. A filter that may list what the kept ones lack (a kind turned
    /// back on, another server or all of them) lets them go until the answer
    /// comes, as Discord's client clears its list; a narrower one keeps
    /// them, the view hiding what it leaves out.
    pub(super) fn load_recent_mentions(
        &mut self,
        query: crate::chat::MentionsQuery,
    ) -> Vec<Effect> {
        if self
            .state
            .recent_mentions_query
            .as_ref()
            .is_some_and(|before| query.widens(before))
        {
            self.state.recent_mentions = Arc::default();
        }
        self.state.recent_mentions_query = Some(query.clone());
        if self.state.preview {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::RecentMentions(query),
        ))]
    }

    /// The account's recent mentions came for `query`, each with its room:
    /// the newest first, as Discord lists them, up to [`RECENT_MENTIONS`].
    /// They take the place of those kept, as Discord's client's first page
    /// does; an answer to a query since changed is dropped.
    pub(super) fn recent_mentions_came(
        &mut self,
        query: crate::chat::MentionsQuery,
        result: Result<Vec<(String, ChatMessage)>, String>,
    ) {
        match result {
            // One that came after the account was unlinked isn't kept.
            Ok(_) if self.state.discord_user.is_none() => {}
            Ok(_) if self.state.recent_mentions_query.as_ref() != Some(&query) => {
                tracing::trace!("discarded stale mentions");
            }
            Ok(mentions) => {
                let mut kept: Vec<_> = mentions
                    .into_iter()
                    .map(|(room, message)| (room, Arc::new(message)))
                    .collect();
                kept.sort_by_key(|(_, message)| std::cmp::Reverse(message.timestamp));
                kept.truncate(RECENT_MENTIONS);
                tracing::debug!(kept = kept.len(), "loaded recent mentions");
                self.state.recent_mentions = Arc::new(kept);
            }
            Err(_) => {}
        }
    }

    /// Shows what a Discord snapshot says about the account and its lists.
    #[cfg(feature = "discord")]
    pub(super) fn show_snapshot(
        &mut self,
        snapshot: Arc<yapfast_discord::service::Snapshot>,
    ) -> Vec<Effect> {
        let connections_changed = snapshot.connections_changed;
        let new_session = !self.state.discord_online || self.state.discord_user != snapshot.user_id;
        self.state.discord_online = snapshot.status == yapfast_discord::service::Status::Online;
        self.state.discord_stopped = match &snapshot.status {
            yapfast_discord::service::Status::Stopped { reason, relink } => {
                if *relink
                    && let Some(account) = self
                        .state
                        .discord_accounts
                        .iter_mut()
                        .find(|account| account.id == self.state.discord_active)
                {
                    account.needs_login = true;
                }
                Some(super::DiscordStopped {
                    reason: reason.clone(),
                    relink: *relink,
                })
            }
            _ => None,
        };
        // The account is ready when Discord's gateway first says so, which is
        // the moment `startup_timing` measures to.
        if self.state.discord_online {
            crate::startup::ready();
            #[cfg(feature = "plugins")]
            self.plugins_startup_timing();
        }
        if let Some(account) = &snapshot.account {
            self.state.account_username =
                Some(account.username.clone()).filter(|name| !name.is_empty());
            self.describe_active_account(&account.username, &account.name, &account.avatar);
        }
        // Without Matrix, the account is Discord's.
        #[cfg(not(feature = "matrix"))]
        {
            use yapfast_discord::service::Status;
            self.state.online = self.state.discord_online;
            if let Some(account) = &snapshot.account {
                self.state.account_name = Some(account.name.clone());
                self.state.account_avatar = Some(account.avatar.clone());
                self.state
                    .account_decoration
                    .clone_from(&account.decoration);
                self.state.account_nameplate = account.nameplate.clone().map(Into::into);
            }
            self.state.account_status = Some(match &snapshot.status {
                Status::Online => "Online".into(),
                Status::Connecting => "Connecting to Discord...".into(),
                Status::Offline(reason) | Status::Stopped { reason, .. } => reason.clone(),
            });
        }
        self.state.discord_linked = true;
        // Set the initial destination before the room index can select a DM.
        if self.state.discord_user.is_none()
            && snapshot.user_id.is_some()
            && self.state.navigation == Navigation::DirectMessages
            && self.state.selected.is_none()
            && self.state.dm_screen.is_none()
            && self.pending_open.is_none()
        {
            self.state.dm_screen = Some(DmScreen::Friends);
        }
        if self.state.discord_user != snapshot.user_id {
            self.forget_activity_links();
        }
        self.state.discord_user.clone_from(&snapshot.user_id);
        #[cfg(feature = "plugins")]
        if let Some(user) = self.state.discord_user.clone()
            && let Some(trusted) = self.plugin_account_waiting.take()
        {
            self.plugins_account_ready(&user, trusted);
        }
        self.state.discord_presence = crate::chat::AccountPresence::from_wire(&snapshot.presence);
        if !Arc::ptr_eq(&self.state.discord_friends, &snapshot.friends) {
            self.state.discord_friends = snapshot.friends.clone();
            self.state.people_changed();
        }
        use yapfast_discord::service::Snapshot;
        // The tracker shares each list of people between snapshots while it
        // stays the same, so one the last snapshot shared shows already.
        // Owned, not borrowed from `self`: the blocked change below
        // re-filters the timeline, which needs `&mut self` while the
        // comparisons after it still read `earlier`.
        let earlier_owned = self.discord.clone();
        let earlier = earlier_owned.as_deref();
        let changed = |same: fn(&Snapshot, &Snapshot) -> bool| {
            earlier.is_none_or(|earlier| !same(earlier, &snapshot))
        };
        if changed(|a, b| Arc::ptr_eq(&a.blocked_list, &b.blocked_list)) {
            self.state.discord_blocked = snapshot
                .blocked_list
                .iter()
                .map(|blocked| chat::Blocked {
                    id: blocked.user_id.clone(),
                    name: blocked.name.clone(),
                    username: blocked.username.clone(),
                    avatar: Some(blocked.avatar.clone()),
                })
                .collect();
            self.state.people_changed();
            // The open timeline was republished before this snapshot, its
            // flags read against the list it replaces: read them again,
            // hidden or only collapsed.
            let all = match self.with_blocked.take() {
                Some((all, shown)) if std::sync::Arc::ptr_eq(&shown, &self.state.messages) => all,
                _ => self.state.messages.clone(),
            };
            self.state.messages = self.without_blocked(all);
        }
        if changed(|a, b| Arc::ptr_eq(&a.ignored_list, &b.ignored_list)) {
            self.state.discord_ignored_list = snapshot
                .ignored_list
                .iter()
                .map(|ignored| chat::Blocked {
                    id: ignored.user_id.clone(),
                    name: ignored.name.clone(),
                    username: ignored.username.clone(),
                    avatar: Some(ignored.avatar.clone()),
                })
                .collect();
            self.state.people_changed();
        }
        if changed(|a, b| Arc::ptr_eq(&a.favorites, &b.favorites)) {
            self.state.channel_favorites = snapshot
                .favorites
                .entries
                .iter()
                .map(|entry| ChannelFavorite {
                    id: entry.id.to_string(),
                    name: entry.nickname.clone(),
                    category: entry.kind == 2,
                    reference: entry.kind == 1,
                    parent: entry.parent_id.to_string(),
                    position: entry.position,
                    collapsed: entry.collapsed,
                })
                .collect();
            self.state.favorites_visible = snapshot.favorites.shown();
            self.state.favorites_muted = snapshot.favorites.muted;
            self.state.list_changes = self.state.list_changes.wrapping_add(1);
        }
        if changed(|a, b| Arc::ptr_eq(&a.privacy, &b.privacy))
            && let Some(dialog) = self.state.server_privacy.as_mut()
            && !dialog.saving
            && let Some(guild) = discord::parse_server(&dialog.server)
        {
            let p = snapshot.privacy.for_server(guild);
            dialog.privacy = chat::ServerPrivacy {
                direct_messages: p.direct_messages,
                message_requests: p.message_requests,
                activity_status: p.activity_status,
                activity_joining: p.activity_joining,
            };
        }
        self.state.discord_ignored = snapshot.ignored.clone();
        self.state.discord_names = Some(snapshot.names.clone());
        if changed(|a, b| Arc::ptr_eq(&a.friend_list, &b.friend_list)) {
            self.state.friends = snapshot
                .friend_list
                .iter()
                .map(|friend| chat::Friend {
                    id: friend.user_id.clone(),
                    name: friend.name.clone(),
                    nickname: friend.nickname.clone(),
                    avatar: Some(friend.avatar.clone()),
                    decoration: friend.decoration.clone(),
                    presence: friend.presence.map(discord::presence),
                    activity: friend.activity.clone(),
                    activities: friend.activities.clone(),
                    since: friend.since,
                    style: friend.style.map(|style| Arc::new(style.into())),
                })
                .collect();
            self.state.people_changed();
        }
        self.state.custom_status =
            snapshot
                .custom_status
                .as_ref()
                .map(|custom| chat::CustomStatus {
                    text: custom.text.clone(),
                    emoji: custom.emoji_name.clone(),
                    emoji_id: custom.emoji_id.clone(),
                    expires_at_ms: custom.expires_at_ms,
                });
        self.state.discord_show_game = snapshot.show_game;
        self.state.soundboard_volume = snapshot
            .soundboard_volume
            .unwrap_or(yapfast_discord::soundboard::DEFAULT_VOLUME);
        if changed(|a, b| Arc::ptr_eq(&a.join_sounds, &b.join_sounds)) {
            self.state.join_sounds = snapshot
                .join_sounds
                .iter()
                .map(|join| JoinSound {
                    server: join.server.clone(),
                    sound: join.sound.clone(),
                    guild: join.guild.clone(),
                })
                .collect();
        }
        if changed(|a, b| Arc::ptr_eq(&a.own_activities, &b.own_activities)) {
            self.state.discord_activities = snapshot.own_activities.clone();
        }
        let playing = snapshot.playing.as_deref();
        // Snapshots come often; the game rarely changes.
        let shown = self.state.discord_playing.as_ref();
        if shown.map(|shown| (shown.name.as_str(), shown.started_ms))
            != playing.map(|playing| (playing.name.as_str(), playing.started_ms))
        {
            self.state.discord_playing = playing.map(|playing| chat::Playing {
                name: playing.name.clone(),
                started_ms: playing.started_ms,
            });
        }
        if changed(|a, b| Arc::ptr_eq(&a.friend_requests, &b.friend_requests)) {
            self.state.friend_requests = snapshot
                .friend_requests
                .iter()
                .map(|request| chat::FriendRequest {
                    id: request.user_id.clone(),
                    name: request.name.clone(),
                    avatar: Some(request.avatar.clone()),
                    incoming: request.incoming,
                    spam: request.spam,
                })
                .collect();
            self.state.people_changed();
        }
        // The earlier snapshot still holds its servers' categories and roles,
        // so sharing them means nothing about them changed.
        let changed = self.discord.as_ref().is_none_or(|earlier| {
            snapshot.servers.len() != earlier.servers.len()
                || snapshot
                    .servers
                    .iter()
                    .zip(&earlier.servers)
                    .any(|(now, then)| {
                        now.id != then.id
                            || !Arc::ptr_eq(&now.categories, &then.categories)
                            || !Arc::ptr_eq(&now.roles, &then.roles)
                    })
        });
        if changed {
            self.state.category_changes = self.state.category_changes.wrapping_add(1);
        }
        let emoji_changed = self.discord.as_ref().is_none_or(|earlier| {
            snapshot.servers.len() != earlier.servers.len()
                || snapshot
                    .servers
                    .iter()
                    .zip(&earlier.servers)
                    .any(|(now, then)| now.id != then.id || !Arc::ptr_eq(&now.emojis, &then.emojis))
        });
        let stickers_changed = self.discord.as_ref().is_none_or(|earlier| {
            snapshot.servers.len() != earlier.servers.len()
                || snapshot
                    .servers
                    .iter()
                    .zip(&earlier.servers)
                    .any(|(now, then)| {
                        now.id != then.id || !Arc::ptr_eq(&now.stickers, &then.stickers)
                    })
        });
        self.discord = Some(snapshot);
        let mut effects = self.list_discord();
        self.refresh_browse();
        effects.extend(self.follow_server_settings());
        effects.extend(self.follow_channel_settings());
        effects.extend(self.mark_discord_read());
        effects.extend(self.mark_aside_read());
        // Posts that came to the forum on screen want their first messages.
        effects.extend(self.ask_starters());
        if emoji_changed {
            self.emoji_cache_current = false;
            effects.extend(self.prefetch_emoji());
        }
        effects.extend(self.prefetch_gifs());
        effects.extend(self.prefetch_server_icons());
        // The sticker picker's default packs, their pictures fetched ahead,
        // so it opens at once.
        effects.extend(self.load_sticker_packs());
        // Every server's stickers come with the snapshot, as Discord's client
        // reads them from READY: their pictures are fetched ahead as a list
        // comes or changes, and an open picker lists what changed.
        if stickers_changed {
            if self.state.stickers.open {
                self.follow_sticker_server();
            }
            effects.extend(self.prefetch_stickers());
        }
        effects.extend(self.ask_activity());
        effects.extend(self.connections_changed(connections_changed));
        // The session has installed the presence filter before the first
        // online snapshot reaches us. A different account starts without consent.
        if new_session
            && self.state.discord_online
            && !self.state.preview
            && let Some(user) = &self.state.discord_user
            && self.activity_history.contains(user)
        {
            effects.push(Effect::Backend(Command::Discord(
                DiscordCommand::ActivityHistory(Some(user.clone())),
            )));
        }
        effects
    }

    /// Fetches every server's icon into the disk cache ahead of the sticker
    /// and emoji pickers, whose rails show them all: each is a small picture,
    /// and asking for them as a picker opens leaves the rail blank meanwhile.
    #[cfg(feature = "discord")]
    fn prefetch_server_icons(&mut self) -> Option<Effect> {
        let prefetched = &mut self.server_icons_prefetched;
        let icons: Vec<String> = self
            .discord
            .as_ref()?
            .servers
            .iter()
            .filter_map(|server| server.icon.as_ref())
            .filter_map(|url| {
                if url.is_empty() || prefetched.contains(url) {
                    return None;
                }
                prefetched.insert(url.clone());
                (!yapfast_discord::cache::picture_is_kept(url)).then(|| url.clone())
            })
            .collect();
        (!icons.is_empty()).then_some(Effect::Backend(Command::Discord(
            DiscordCommand::PrefetchPictures(icons),
        )))
    }

    /// Warms the account's custom emoji cache even if avatars or some emoji
    /// were cached already. The URL set shared with the picker also catches
    /// emoji added by a later snapshot without queuing the old ones again.
    #[cfg(feature = "discord")]
    fn prefetch_emoji(&mut self) -> Vec<Effect> {
        self.cache_emoji_pictures()
    }

    /// Keep following import until an in-flight credential save has finished.
    pub(super) fn cancel_discord_link(&mut self) -> Vec<Effect> {
        match self.state.discord_link {
            Some(DiscordLink::Importing) => {
                self.state.discord_link = Some(DiscordLink::CancellingImport);
                vec![Effect::CancelDiscordImport]
            }
            Some(DiscordLink::CancellingImport) | None => vec![],
            _ => {
                self.state.discord_link = None;
                vec![Effect::StopDiscordLink]
            }
        }
    }

    #[cfg(feature = "discord")]
    fn finish_cancelled_import(
        &mut self,
        message: Notice,
        linked: bool,
        save_pending: bool,
    ) -> Vec<Effect> {
        self.state.discord_link = None;
        self.state.discord_linked |= linked;
        self.state.notice = Some(message);
        if save_pending {
            vec![]
        } else {
            self.refresh_imported_accounts()
        }
    }

    #[cfg(feature = "discord")]
    fn refresh_imported_accounts(&self) -> Vec<Effect> {
        if self.state.discord_linked && self.state.account.is_some() {
            vec![Effect::Backend(Command::Discord(
                DiscordCommand::ListAccounts,
            ))]
        } else {
            vec![]
        }
    }

    /// Link from sign-in, or add an account from Manage Accounts.
    pub(super) fn can_link_discord(&self) -> bool {
        let state = &self.state;
        cfg!(feature = "discord")
            && !state.preview
            && !matches!(
                state.discord_link,
                Some(DiscordLink::Importing | DiscordLink::CancellingImport)
            )
            && (!state.discord_linked || state.account.is_none() || state.manage_accounts.is_some())
    }

    /// Whether a Discord account with this id is linked on this device.
    pub(super) fn linked_account(&self, id: &str) -> bool {
        self.state
            .discord_accounts
            .iter()
            .any(|account| account.id == id)
    }

    /// Leaves what belonged to the Discord account before after another
    /// became the active one: everything it showed goes, and the new
    /// account's snapshots fill it in again as they come.
    pub(super) fn switched_discord(&mut self) -> Vec<Effect> {
        let active = self.state.discord_active.clone();
        if !active.is_empty() {
            let old = DiscordComposers {
                drafts: self
                    .state
                    .drafts
                    .extract_if(|id, _| Network::of(id) == Network::Discord)
                    .collect(),
                replies: self
                    .state
                    .compose
                    .extract_if(|id, _| Network::of(id) == Network::Discord)
                    .collect(),
                files: self
                    .state
                    .staged
                    .extract_if(|id, _| Network::of(id) == Network::Discord)
                    .collect(),
            };
            self.discord_composers.insert(active, old);
        }
        let state = &mut self.state;
        state.manage_accounts = None;
        // The account now connecting says for itself whether it stops.
        state.discord_stopped = None;
        state.connected_apps = Default::default();
        state.add_friend = None;
        state.status_editor = None;
        state.new_dm = None;
        state.invite = None;
        state.join = None;
        state.discover = None;
        state.create_server = None;
        state.inline_invites.clear();
        state.oauth = None;
        state.scheduled_event = None;
        state.gift = None;
        state.channel_dialog = None;
        state.leave = None;
        state.move_sync = None;
        state.profile_editor = None;
        state.forwarding = None;
        state.add_people = None;
        state.group_edit = None;
        state.switch_voice = None;
        state.reactions = None;
        state.interaction_modal = None;
        state.select_menu = None;
        state.profile = None;
        state.panel_profile = None;
        state.account_name = None;
        state.account_username = None;
        state.username_saving = false;
        state.username_error = None;
        state.account_avatar = None;
        state.account_decoration = None;
        state.account_nameplate = None;
        state.account_profile = None;
        state.account_card_open = false;
        state.discord_presence = None;
        state.pending_watch = None;
        state.pending_camera = None;
        // As in Discord's client, the switch goes Home, to the friends list,
        // with no way back to the account before's places. What was being
        // written in its rooms waits above for that account, so none of it
        // is sent as this one; an edit under way goes.
        if state
            .edit
            .as_ref()
            .is_some_and(|edit| Network::of(&edit.room) == Network::Discord)
        {
            state.edit = None;
        }
        state.nav_back.clear();
        state.nav_forward.clear();
        state.navigation = Navigation::DirectMessages;
        state.dm_screen = Some(DmScreen::Friends);
        let mut effects = self.deselect();
        effects.extend(self.forget_discord());
        self.state.discord_linked = true;
        effects
    }

    /// Forgets the Discord account after it was unlinked.
    pub(super) fn forget_discord(&mut self) -> Vec<Effect> {
        let dropped = self.drop_voice_recording();
        self.state
            .drafts
            .retain(|id, _| Network::of(id) != Network::Discord);
        self.state
            .compose
            .retain(|id, _| Network::of(id) != Network::Discord);
        self.state
            .staged
            .retain(|id, _| Network::of(id) != Network::Discord);
        if self
            .state
            .sending
            .as_deref()
            .is_some_and(|room| Network::of(room) == Network::Discord)
        {
            self.state.sending = None;
            self.sent_draft = None;
            self.sent_reply = None;
            #[cfg(feature = "plugins")]
            {
                self.pending_send = None;
            }
            self.sent_files.clear();
        }
        self.forwards
            .retain(|sent| Network::of(&sent.forwarding.room) != Network::Discord);
        #[cfg(feature = "discord")]
        {
            self.discord = None;
            self.discord_index = discord::Index::default();
            self.emoji_prefetched.clear();
            self.emoji_cache_current = false;
        }
        self.state.discord_linked = false;
        self.state.discord_online = false;
        self.state.username_saving = false;
        self.state.username_error = None;
        self.state.call_regions = None;
        self.state.connected_apps = Default::default();
        self.state.discord_user = None;
        self.state.discord_friends = Arc::default();
        self.state.discord_blocked.clear();
        self.state.discord_ignored = Arc::default();
        self.state.discord_ignored_list.clear();
        self.state.recent_mentions = Arc::default();
        self.state.recent_mentions_query = None;
        self.forget_activity_feed();
        self.forget_activity_links();
        #[cfg(feature = "discord")]
        {
            self.state.discord_names = None;
        }
        self.state.person_dialog = None;
        self.state.server_privacy = None;
        self.state.folder_settings = None;
        self.state.server_settings = None;
        self.state.channel_settings = None;
        self.state.browse = None;
        self.state.onboarding = None;
        self.pending_onboarding = None;
        self.pending_server = None;
        self.dismissed_onboarding.clear();
        self.state.mfa.clear();
        self.state.friends.clear();
        self.state.friend_requests.clear();
        self.state.people_changed();
        self.state.custom_status = None;
        self.state.discord_show_game = false;
        self.state.discord_playing = None;
        self.state.discord_activities = Default::default();
        self.state.join_sounds.clear();
        self.state.sound_catalog = None;
        // Its typers' ends would come from the session that's gone, so
        // they go now, as Discord's TypingStore empties when it connects.
        self.state
            .typing_dms
            .retain(|room| Network::of(room) != Network::Discord);
        self.state
            .typing
            .retain(|room, _| Network::of(room) != Network::Discord);
        let mut effects = self.show_lists();
        effects.extend(dropped);
        effects
    }
}

/// Checks a Discord username as Discord's client does before asking whether
/// it's free, in its order and words: letters, numbers, underscores and
/// periods only, no two periods together, 2 to 32 characters.
fn validate_discord_username(username: &str) -> Result<(), &'static str> {
    if !username
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
    {
        return Err("Please only use numbers, letters, underscores _ , or periods.");
    }
    if username.contains("..") {
        return Err("Username cannot contain repeating dots.");
    }
    if username.len() < 2 || username.len() > 32 {
        return Err("This must be 2\u{2013}32 characters.");
    }
    Ok(())
}
