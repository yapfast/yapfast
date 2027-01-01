//! The send path's interception: the composer's draft, an edit's text, a typing
//! indicator and an upload, before any of them becomes a message.
//!
//! A chain that answers at once leaves no trace; one that holds clears the
//! composer and lets the answer finish the send, so nobody waits on a plugin.
//! Nothing here runs while no plugin intercepts, which is the first check each
//! function makes.

use super::*;

/// Only the request that started a hold can finish it. A message carries the
/// files and reply selected then, even if a different composer is now open.
pub(in crate::application) struct PendingSend {
    id: u64,
    room: String,
    kind: PendingKind,
}

enum PendingKind {
    Edit {
        item: String,
    },
    Message {
        original: String,
        compose: Option<Compose>,
        files: Vec<crate::chat::OutgoingFile>,
    },
    /// A picked sticker's own draft ([`Application::plugins_send_sticker`]):
    /// the composer's text and files were never taken, so nothing goes back.
    Sticker {
        compose: Option<Compose>,
    },
}

impl Application {
    /// The send path's interception: hands a composer's draft to the
    /// `message.pre_send` chain, before any of the send itself is composed.
    ///
    /// `None` leaves the send exactly as it was, which is what a build
    /// without plugins, a run without one enabled, and a chain that answered
    /// without changing anything all do.
    pub(in crate::application) fn plugins_send(&mut self, room: &str) -> Option<Vec<AppEffect>> {
        // A preview has no account and no helper to ask, and a plugin system
        // with nothing intercepting has nothing to ask either. A send a plugin
        // asked for isn't intercepted: the chain is for what the person wrote.
        if self.state.preview || !self.plugins_on() || self.plugin_sending {
            return None;
        }
        if !self
            .state
            .plugins
            .as_ref()
            .is_some_and(|plugins| plugins.intercepts_sends())
        {
            return None;
        }
        let draft = self.plugins_draft(room);
        let decision = self.state.plugins.as_mut()?.pre_send(draft);
        self.plugins_answer(room, decision)
    }

    /// The edit path's interception: hands an edit's text to the
    /// `message.pre_edit` chain, before any of the edit itself is composed.
    ///
    /// `None` leaves the edit exactly as it was, which is what a build without
    /// plugins, a run without one enabled, and a chain that answered without
    /// changing anything all do. An edit has its own chain and its own answer:
    /// a `Changed` draft replaces the text the person is editing, and a held
    /// chain keeps the edit back until it answers rather than sending it.
    #[cfg(feature = "plugins")]
    pub(in crate::application) fn plugins_edit(&mut self) -> Option<Vec<AppEffect>> {
        // A preview has no account and no helper to ask, and a plugin system
        // with nothing intercepting has nothing to ask either. An edit a plugin
        // asked for isn't intercepted: the chain is for what the person wrote.
        if self.state.preview || !self.plugins_on() || self.plugin_sending {
            return None;
        }
        if !self
            .state
            .plugins
            .as_ref()
            .is_some_and(|plugins| plugins.intercepts_sends())
        {
            return None;
        }
        let edit = self.state.edit.clone()?;
        let mut draft = Draft {
            room: edit.room.clone(),
            body: edit.text,
            // An edit is its own field, apart from a reply the composer has
            // open, so the chain sees no reply to keep.
            reply_to: None,
            attachments: Vec::new(),
            reply_ping: None,
            ..Default::default()
        };
        self.plugins_locked_facts(&mut draft);
        let decided = self.state.plugins.as_mut()?.pre_edit(draft);
        self.plugins_edit_answer(decided)
    }

    /// Carries out what a chain decided about an edit.
    ///
    /// Separate from [`Self::plugins_edit`], as [`Self::plugins_answer`] is
    /// from [`Self::plugins_send`], so that the answer can be replayed without
    /// a bridge: a `Changed` draft has already replaced the edit's text, and a
    /// hold leaves the edit where it is until the answer comes.
    pub(super) fn plugins_edit_answer(&mut self, decided: PreSend) -> Option<Vec<AppEffect>> {
        match decided {
            PreSend::Send(draft) => {
                if let Some(edit) = self.state.edit.as_mut() {
                    edit.text = draft.body;
                }
                None
            }
            PreSend::Held { id } => {
                let edit = self.state.edit.as_ref()?;
                self.pending_send = Some(Box::new(PendingSend {
                    id,
                    room: edit.room.clone(),
                    kind: PendingKind::Edit {
                        item: edit.item.clone(),
                    },
                }));
                self.state.sending = Some(edit.room.clone());
                Some(Vec::new())
            }
        }
    }

    /// The draft a hook sees: the composer's text as the person typed it,
    /// before its mentions are wired and its `@silent` taken off; while a
    /// plugin asked for them, the custom emoji in it this account can't use
    /// written as Discord's markup and named ([`Draft::locked_emoji`]).
    pub(super) fn plugins_draft(&self, room: &str) -> Draft {
        let mut draft = Draft {
            room: room.to_owned(),
            body: self.state.drafts.get(room).cloned().unwrap_or_default(),
            reply_to: match self.state.compose.get(room) {
                Some(Compose::Reply { item, .. }) => Some(item.clone()),
                _ => None,
            },
            // A hook changes text; files are `attachment.pre_upload`'s, and
            // they stay with the composer until the send they belong to.
            attachments: Vec::new(),
            reply_ping: match self.state.compose.get(room) {
                Some(Compose::Reply { ping, .. }) => Some(*ping),
                _ => None,
            },
            ..Draft::default()
        };
        self.plugins_locked_facts(&mut draft);
        draft
    }

    /// While a plugin asked for the emoji this account can't use
    /// (`ui.picker_options` `locked_emoji`): those `draft`'s text names,
    /// written in it as Discord's `<:name:id>` and listed, with what the
    /// room allows of links and files. FakeNitro's pre-send listener reads
    /// the same of Discord's message: its `validNonShortcutEmojis` and the
    /// channel's permissions.
    pub(super) fn plugins_locked_facts(&self, draft: &mut Draft) {
        if !draft.body.contains(':') {
            return;
        }
        let (body, locked) = self.locked_emoji_in(&draft.room, &draft.body);
        if locked.is_empty() {
            return;
        }
        draft.body = body;
        draft.locked_emoji = locked;
        self.plugins_room_facts(draft);
    }

    /// What the room a draft goes to allows: link previews (Embed Links) and
    /// files (Attach Files), as Discord's client asks of a channel; a DM
    /// allows both.
    fn plugins_room_facts(&self, draft: &mut Draft) {
        let room = Some(draft.room.as_str());
        draft.embed_links =
            Some(self.may_use_external_in(room, crate::chat::Permission::EmbedLinks));
        draft.attach_files =
            Some(self.may_use_external_in(room, crate::chat::Permission::AttachFiles));
    }

    /// `text`, as the composer writes custom emoji (`:name:`), with those
    /// this account can't use in `room` but the composer offers
    /// ([`Application::chat_emoji_sets_for`]) as Discord's `<:name:id>`
    /// (`<a:name:id>`), and each of them. A name an emoji usable there has
    /// too stays that one's, as the send wires it. Nothing unless a plugin
    /// asked for them.
    pub(in crate::application) fn locked_emoji_in(
        &self,
        room: &str,
        text: &str,
    ) -> (String, Vec<LockedEmoji>) {
        let none = || (text.to_owned(), Vec::new());
        if !self.unlocks_emoji() || Network::of(room) != Network::Discord {
            return none();
        }
        #[cfg(feature = "discord")]
        if let Some(snapshot) = &self.discord {
            let usable = self.emoji_rule(Some(room));
            let here = crate::discord::parse_room(room).map(|(guild, _)| guild);
            let mut servers: Vec<_> = snapshot.servers.iter().collect();
            servers.sort_by_key(|server| Some(server.id.as_str()) != here);
            let usable_names: std::collections::HashSet<&str> = servers
                .iter()
                .flat_map(|server| server.emojis.iter().map(move |emoji| (server, emoji)))
                .filter(|(server, emoji)| usable(&server.id, emoji))
                .map(|(_, emoji)| emoji.name.as_str())
                .collect();
            let (locked, sources): (Vec<crate::chat::CustomEmoji>, Vec<&str>) = servers
                .iter()
                .flat_map(|server| server.emojis.iter().map(move |emoji| (server, emoji)))
                .filter(|(server, emoji)| {
                    !usable(&server.id, emoji) && !usable_names.contains(emoji.name.as_str())
                })
                .map(|(server, emoji)| {
                    (
                        crate::chat::CustomEmoji {
                            text: format!(":{}:", emoji.name),
                            id: emoji.id.clone(),
                            animated: emoji.animated,
                            usable: true,
                            picture: String::new(),
                        },
                        server.id.as_str(),
                    )
                })
                .unzip();
            if locked.is_empty() {
                return none();
            }
            let wired = crate::chat::wire_emoji(text, &locked);
            if wired == text {
                return none();
            }
            let mut named: Vec<LockedEmoji> = Vec::new();
            for (emoji, server) in locked.into_iter().zip(sources) {
                let name = emoji.text.trim_matches(':');
                if named.len() < Draft::MAX_LOCKED
                    && !named.iter().any(|known| known.id == emoji.id)
                    && wired.contains(&format!(":{name}:{}>", emoji.id))
                {
                    named.push(LockedEmoji {
                        id: emoji.id,
                        name: name.to_owned(),
                        animated: emoji.animated,
                        server: server.to_owned(),
                    });
                }
            }
            return (wired, named);
        }
        none()
    }

    /// A sticker this account can't send where it is, picked while a plugin
    /// asked for such stickers (`ui.picker_options` `locked_stickers`): it
    /// goes through the `message.pre_send` chain as a draft carrying it
    /// ([`Draft::stickers`], [`Draft::locked_stickers`]), as Discord's
    /// client runs FakeNitro's pre-send listener on a sticker's
    /// `stickerIds`. The answer is sent by [`Self::plugins_sticker_answer`];
    /// the composer's own text stays where it is.
    pub(in crate::application) fn plugins_send_sticker(
        &mut self,
        room: String,
        sticker: LockedSticker,
    ) -> Vec<AppEffect> {
        let mut draft = Draft {
            room: room.clone(),
            body: String::new(),
            reply_to: match self.state.compose.get(&room) {
                Some(Compose::Reply { item, .. }) => Some(item.clone()),
                _ => None,
            },
            reply_ping: match self.state.compose.get(&room) {
                Some(Compose::Reply { ping, .. }) => Some(*ping),
                _ => None,
            },
            stickers: Some(vec![sticker.id.clone()]),
            locked_stickers: vec![sticker],
            ..Draft::default()
        };
        self.plugins_room_facts(&mut draft);
        let intercepts = !self.state.preview
            && self.plugins_on()
            && self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.intercepts_sends());
        let decision = match self.state.plugins.as_mut() {
            Some(plugins) if intercepts => plugins.pre_send(draft),
            _ => PreSend::Send(draft),
        };
        self.plugins_sticker_decided(room, decision)
    }

    /// Carries out what a chain decided about a picked sticker: separate from
    /// [`Self::plugins_send_sticker`], as [`Self::plugins_answer`] is from
    /// [`Self::plugins_send`], so that the answer can be replayed without a
    /// bridge.
    pub(in crate::application) fn plugins_sticker_decided(
        &mut self,
        room: String,
        decision: PreSend,
    ) -> Vec<AppEffect> {
        let compose = self.state.compose.get(&room).cloned();
        match decision {
            PreSend::Send(draft) => self.plugins_sticker_answer(room, draft, compose),
            // The answer comes as [`Notice::SendReady`] under this id;
            // `sending` keeps the room's next message behind it, and nothing
            // of the composer's is taken.
            PreSend::Held { id } => {
                self.pending_send = Some(Box::new(PendingSend {
                    id,
                    room: room.clone(),
                    kind: PendingKind::Sticker { compose },
                }));
                self.state.sending = Some(room);
                self.state.notice = None;
                vec![]
            }
        }
    }

    /// Sends what the chain made of a picked sticker: the sticker, if the
    /// answer kept it, and the text it answered with, the link in its place,
    /// as a message of its own; the composer's text and files stay.
    fn plugins_sticker_answer(
        &mut self,
        room: String,
        draft: Draft,
        mut compose: Option<Compose>,
    ) -> Vec<AppEffect> {
        if let (Some(answered), Some(Compose::Reply { ping, .. })) =
            (draft.reply_ping, &mut compose)
        {
            *ping = answered;
        }
        let (reply, quiet_reply) = match &compose {
            Some(Compose::Reply { item, ping, .. }) => (Some(item.clone()), !ping),
            _ => (None, false),
        };
        let mut effects = Vec::new();
        if !draft.body.trim().is_empty() {
            effects = self.send_composed(room.clone(), draft.body, compose, Vec::new());
            if self.state.sending.is_some() {
                self.sent_draft = Some(crate::application::SentDraft::Separate);
            }
        }
        if let Some(id) = draft.stickers.and_then(|mut ids| ids.pop()) {
            effects.push(AppEffect::Backend(Command::Discord(
                crate::chat::DiscordCommand::SendSticker {
                    room,
                    id,
                    reply,
                    quiet_reply,
                },
            )));
        }
        effects
    }

    /// What a chain's answer says of a reply's ping: the reply bar's switch
    /// as the answer has it, so the send carries it.
    pub(super) fn plugins_reply_ping(&mut self, room: &str, draft: &Draft) {
        if let (Some(answered), Some(Compose::Reply { ping, .. })) =
            (draft.reply_ping, self.state.compose.get_mut(room))
        {
            *ping = answered;
        }
    }

    /// Carries out what a chain decided about a send.
    ///
    /// Separate from [`Self::plugins_send`] so that the answer can be replayed
    /// without a bridge: the helper is another process, and this half is what
    /// the application does with what it says.
    pub(super) fn plugins_answer(
        &mut self,
        room: &str,
        decision: PreSend,
    ) -> Option<Vec<AppEffect>> {
        match decision {
            // Nothing intercepts sends, or the chain is done in one step: the
            // message goes as it always does, carrying whatever the chain made
            // of it. A chain that changed nothing leaves no trace at all.
            PreSend::Send(draft) => {
                self.plugins_reply_ping(room, &draft);
                let typed = self.state.drafts.get(room).cloned().unwrap_or_default();
                if draft.body == typed {
                    return None;
                }
                // The answered text goes out in place of the typed one, and
                // the composer clears as it does after any send: this is what
                // a send that fails keeps, so the person sends what was
                // attempted.
                self.state.drafts.insert(room.to_owned(), draft.body);
                Some(self.send_composed_in(room.to_owned()))
            }
            // Interceptors are running: the composer empties now, so the next
            // message can be written while they think, and the send waits for
            // their answer.
            PreSend::Held { id } => {
                self.pending_send = Some(Box::new(PendingSend {
                    id,
                    room: room.to_owned(),
                    kind: PendingKind::Message {
                        original: self.state.drafts.remove(room).unwrap_or_default(),
                        compose: self.state.compose.get(room).cloned(),
                        files: self.outgoing_files(room),
                    },
                }));
                self.state.sending = Some(room.to_owned());
                self.state.notice = None;
                Some(vec![])
            }
        }
    }

    /// The `typing.pre_send` chain, asked before a typing indicator goes.
    ///
    /// True when a plugin may withhold it: the indicator then goes when the
    /// chain answers, as [`Notice::Typing`], so the composer never waits on a
    /// plugin. A chain that runs out of time lets it go, as every hook does.
    pub(in crate::application) fn plugins_typing(&mut self, room: &str) -> bool {
        /// As often as the indicator itself goes out: Discord shows one for
        /// ten seconds, and Yapfast sends it again after eight.
        const ASK_AGAIN: std::time::Duration = std::time::Duration::from_secs(8);
        if self.state.preview || !self.plugins_on() {
            return false;
        }
        // Within that, what the chain answered for this room still stands: it
        // sent the indicator itself or withheld it, and either way nothing
        // should go out for the next keystroke. Asking on every key was a
        // round trip to the helper per character typed.
        let now = std::time::Instant::now();
        if let Some((asked, at)) = &self.plugin_typing
            && asked == room
            && now.duration_since(*at) < ASK_AGAIN
        {
            return true;
        }
        let held = self
            .state
            .plugins
            .as_mut()
            .and_then(|plugins| plugins.typing(room))
            .is_some();
        self.plugin_typing = held.then(|| (room.to_owned(), now));
        held
    }

    /// The `attachment.pre_upload` chain, asked about a file the composer is
    /// taking.
    ///
    /// True when a plugin may rename or withhold it: the file stays here, in
    /// [`Application::pending_uploads`], until [`Notice::Attachment`] says what
    /// became of it, and the composer keeps working in the meantime.
    pub(in crate::application) fn plugins_upload(
        &mut self,
        room: &str,
        file: &crate::chat::Staged,
    ) -> bool {
        if self.state.preview || !self.plugins_on() {
            return false;
        }
        let pending = AttachmentPending {
            room: room.to_owned(),
            name: file.name.clone(),
            bytes: file.size,
            content_type: content_type(&file.name),
            upload: 0,
            hold: false,
        };
        let limit = self
            .state
            .rooms
            .iter()
            .find(|candidate| candidate.id == room)
            .map_or(file.size, |candidate| candidate.upload_limit);
        let held = self
            .state
            .plugins
            .as_mut()
            .and_then(|plugins| plugins.attachment(pending, &file.path, limit));
        match held {
            Some(id) => {
                self.pending_uploads
                    .insert(id, (room.to_owned(), file.clone()));
                true
            }
            None => false,
        }
    }

    /// Carries out what the `attachment.pre_upload` chain said about a file it
    /// held: the name it gives it, or the reason it doesn't go.
    pub(super) fn plugins_upload_answered(
        &mut self,
        id: u64,
        name: Option<String>,
        blocked: Option<String>,
    ) -> Vec<AppEffect> {
        let Some((room, mut file)) = self.pending_uploads.remove(&id) else {
            return vec![];
        };
        if let Some(reason) = blocked {
            self.state.notice = Some(crate::application::Notice::Error(reason));
            return vec![];
        }
        if let Some(name) = name {
            file.name = upload_name(&name, &file.name);
        }
        let staged = self.state.staged.entry(room).or_default();
        if staged.len() >= crate::chat::MAX_FILES {
            self.state.notice = Some(crate::application::Notice::Error(format!(
                "A message carries up to {} files.",
                crate::chat::MAX_FILES
            )));
            return vec![];
        }
        staged.push(file);
        vec![]
    }

    /// A plugin kept a file to work on its bytes: the composer says so, and
    /// goes on without it until the plugin says what goes.
    pub(super) fn plugins_upload_held(
        &mut self,
        id: u64,
        plugin: &PluginId,
        name: &str,
    ) -> Vec<AppEffect> {
        if self.pending_uploads.contains_key(&id) {
            let by = self.plugin_name(plugin);
            self.state.notice = Some(crate::application::Notice::Error(format!(
                "{by} is working on {name}."
            )));
        }
        vec![]
    }

    /// The plugin that held a file said what goes: the file it wrote or the
    /// person's, under the name it gives, or nothing, and text for the
    /// composer, such as a link to where it put the file.
    pub(in crate::application) fn plugins_upload_finished(
        &mut self,
        id: u64,
        file: Option<(std::path::PathBuf, u64)>,
        name: String,
        insert: Option<String>,
    ) -> Vec<AppEffect> {
        let Some((room, mut staged)) = self.pending_uploads.remove(&id) else {
            return vec![];
        };
        self.state.notice = None;
        let mut effects = Vec::new();
        if let Some(text) = insert {
            let draft = self.state.drafts.get(&room).cloned().unwrap_or_default();
            let joined = if draft.is_empty() || draft.ends_with(char::is_whitespace) {
                format!("{draft}{text}")
            } else {
                format!("{draft} {text}")
            };
            effects.extend(self.set_draft_in(room.clone(), joined));
        }
        let Some((path, size)) = file else {
            return effects;
        };
        staged.name = upload_name(&name, &staged.name);
        if path != staged.path {
            staged.image = ["png", "jpg", "jpeg", "gif", "webp"].iter().any(|kind| {
                staged
                    .name
                    .rsplit_once('.')
                    .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case(kind))
            });
        }
        staged.path = path;
        staged.size = size;
        let files = self.state.staged.entry(room).or_default();
        if files.len() >= crate::chat::MAX_FILES {
            self.state.notice = Some(crate::application::Notice::Error(format!(
                "A message carries up to {} files.",
                crate::chat::MAX_FILES
            )));
            return effects;
        }
        files.push(staged);
        effects
    }

    pub(in crate::application) fn cancel_held_edit(&mut self) {
        if self
            .pending_send
            .as_ref()
            .is_some_and(|held| matches!(held.kind, PendingKind::Edit { .. }))
        {
            self.pending_send = None;
            self.state.sending = None;
        }
    }

    pub(super) fn plugins_send_answer(
        &mut self,
        id: u64,
        answer: Result<Draft, String>,
    ) -> Vec<AppEffect> {
        let Some(held) = self.pending_send.take_if(|held| held.id == id) else {
            return vec![];
        };
        let PendingSend { room, kind, .. } = *held;
        if self.state.sending.as_ref() != Some(&room) {
            return vec![];
        }
        self.state.sending = None;
        match kind {
            PendingKind::Edit { item } => {
                let Some(edit) = self
                    .state
                    .edit
                    .as_mut()
                    .filter(|edit| edit.room == room && edit.item == item)
                else {
                    return vec![];
                };
                match answer {
                    Ok(draft) => {
                        edit.text = draft.body;
                        self.save_edit_now()
                    }
                    Err(reason) => {
                        self.state.notice = Some(crate::application::Notice::Error(reason));
                        vec![]
                    }
                }
            }
            PendingKind::Message {
                original,
                mut compose,
                files,
            } => {
                let effects = match answer {
                    Ok(draft) if self.state.can_write_in(&room) => {
                        if let (Some(answered), Some(Compose::Reply { ping, .. })) =
                            (draft.reply_ping, &mut compose)
                        {
                            *ping = answered;
                        }
                        self.send_composed(room.clone(), draft.body, compose, files)
                    }
                    Ok(_) => vec![],
                    Err(reason) => {
                        self.state.notice = Some(crate::application::Notice::Error(reason));
                        vec![]
                    }
                };
                if self.state.sending.is_some() {
                    self.sent_draft = Some(crate::application::SentDraft::Cleared(original));
                } else if self.state.drafts.get(&room).is_none_or(String::is_empty) {
                    self.state.drafts.insert(room, original);
                }
                effects
            }
            PendingKind::Sticker { compose } => match answer {
                Ok(draft) if self.state.can_write_in(&room) => {
                    self.plugins_sticker_answer(room, draft, compose)
                }
                Ok(_) => vec![],
                Err(reason) => {
                    self.state.notice = Some(crate::application::Notice::Error(reason));
                    vec![]
                }
            },
        }
    }

    /// Runs a `/name option…` the composer holds, leaving the composer empty
    /// when it does.
    ///
    /// `None` leaves a `/` as the text it is, which is what the composer has
    /// always sent when nothing claims what was typed.
    pub(in crate::application) fn plugins_typed_command(
        &mut self,
        room: &str,
    ) -> Option<Vec<AppEffect>> {
        if self.state.preview
            || !self.plugins_on()
            || self
                .state
                .edit
                .as_ref()
                .is_some_and(|edit| edit.room == room)
        {
            return None;
        }
        let plugins = self.state.plugins.as_ref()?;
        let place = crate::plugins::scopes::Place::of_room(room);
        let declared: Vec<_> = plugins
            .commands()
            .into_iter()
            .filter(|(plugin, _)| plugins.runs_in(plugin, &place))
            .collect();
        let (plugin, invocation) = parse_command(self.state.drafts.get(room)?, &declared)?;
        // A command isn't a message: its text leaves the composer, which saves
        // the empty draft the next keystroke would have saved anyway.
        let mut effects = self.set_draft_in(room.to_owned(), String::new());
        effects.extend(self.dispatch(AppAction::Plugin(Action::Command { plugin, invocation })));
        Some(effects)
    }
}
