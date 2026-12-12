use super::*;

impl Session {
    // Give each helper a distinct range of application tickets. Only
    // calls leaving this session need it. The guest keeps its original ID.
    pub(super) const CALL_RANGE: u64 = 1 << 40;

    /// Decode calls handled by the application. An unrecognized method or a
    /// cached media request stays in the bridge. Invalid payloads fail here.
    fn app_call(
        &self,
        shared: &Shared,
        plugin: &PluginId,
        request: &HostCall,
    ) -> Result<Option<AppCall>, HostReturn> {
        let error = |message| HostReturn::Error { message };
        let app = match request.method.as_str() {
            call::method::MESSAGES_GET | call::method::MESSAGES_HISTORY => {
                let Some(read) = elsewhere(shared, request) else {
                    return Ok(None);
                };
                read
            }
            call::method::MESSAGES_SEND | call::method::MESSAGES_ATTACH => {
                let sent: SendMessage = parsed(request)?;
                if sent.files.len() + sent.attachments.len() > SendMessage::MAX_FILES {
                    return Err(HostReturn::Error {
                        message: format!(
                            "a message carries at most {} files, as Discord takes them",
                            SendMessage::MAX_FILES
                        ),
                    });
                }
                AppCall::Send {
                    room: sent.room,
                    body: sent.body,
                    files: self.attached(shared, plugin, &sent.files)?,
                    made: made_files(shared, plugin, &sent.attachments)?,
                    agent: false,
                }
            }
            call::method::ACTIVITY_SET => {
                let activity: yapfast_plugin_api::account::ActivitySet = parsed(request)?;
                activity.problems().map_err(error)?;
                AppCall::SetPluginActivity {
                    activity: Some(Box::new(activity)),
                }
            }
            call::method::ACTIVITY_CLEAR => AppCall::SetPluginActivity { activity: None },
            call::method::PROFILE_SET => {
                let profile: yapfast_plugin_api::account::ProfileSet = parsed(request)?;
                profile.problems().map_err(error)?;
                AppCall::SetProfile(profile)
            }
            call::method::MESSAGES_SEARCH => AppCall::Search(parsed(request)?),
            call::method::DRAFTS_LIST => AppCall::Drafts,
            call::method::ACCOUNT_SESSIONS => AppCall::Sessions,
            call::method::MICROPHONE_START => {
                let start = parsed::<Option<call::MicrophoneStart>>(request)?.unwrap_or_default();
                AppCall::Record {
                    format: start.format,
                    max_seconds: start.max_seconds,
                }
            }
            call::method::MICROPHONE_STOP => AppCall::RecordStop,
            call::method::VOICE_SETTINGS => AppCall::VoiceSettings,
            call::method::VOICE_SET => {
                let set: call::VoiceSet = parsed(request)?;
                set.check().map_err(error)?;
                AppCall::VoiceSet(set)
            }
            call::method::MICROPHONE_PLAY => {
                let play: call::MicrophonePlay = parsed(request)?;
                match play.recording.filter(|_| !play.stop) {
                    None => AppCall::PlayRecording {
                        path: None,
                        volume: None,
                    },
                    Some(id) => {
                        let (path, _, _) = shared.recording(plugin, id).map_err(error)?;
                        AppCall::PlayRecording {
                            path: Some(path),
                            volume: play.volume.map(|v| v.min(100)),
                        }
                    }
                }
            }
            call::method::SERVERS_DETAILS => {
                let asked: call::ServerDetails = parsed(request)?;
                AppCall::ServerDetails {
                    server: asked.server,
                }
            }
            call::method::GIFS_FAVOURITES => AppCall::FavouriteGifs,
            call::method::SERVERS_LIST => AppCall::Servers,
            call::method::SERVERS_FOLDERS => AppCall::Folders,
            call::method::DISCORD_MODERATE => AppCall::Moderate(parsed(request)?),
            call::method::SERVERS_ARRANGE => {
                let asked: call::ArrangeServers = parsed(request)?;
                AppCall::Arrange(asked.entries)
            }
            call::method::PEOPLE_PROFILE => {
                let asked: call::PeopleBadges = parsed(request)?;
                AppCall::Profile {
                    person: asked.person,
                    server: asked.server,
                }
            }
            call::method::PEOPLE_FRIENDS => AppCall::Relations { blocked: false },
            call::method::PEOPLE_BLOCKED => AppCall::Relations { blocked: true },
            call::method::SETTINGS_SET => {
                let set: call::SettingSet = parsed(request)?;
                AppCall::SetSetting {
                    key: set.key,
                    value: set.value,
                }
            }
            call::method::MESSAGES_RETAIN_STYLE => AppCall::RetainStyle(parsed(request)?),
            // A picture the store doesn't have yet, from Discord's CDN: the
            // application fetches it, through its own session, and answers
            // later. Anything the store holds, or any other address, is
            // answered here as before.
            call::method::MEDIA_GET => {
                let Some(url) = media_to_fetch(shared, request) else {
                    return Ok(None);
                };
                AppCall::MediaFetch { url }
            }
            call::method::PEOPLE_BADGES => {
                let asked: call::PeopleBadges = parsed(request)?;
                AppCall::Badges {
                    person: asked.person,
                    server: asked.server,
                }
            }
            call::method::MESSAGES_VOICE => {
                let voice: call::VoiceSend = parsed(request)?;
                let (path, duration_ms, waveform) =
                    shared.recording(plugin, voice.recording).map_err(error)?;
                AppCall::SendVoice {
                    room: voice.room,
                    path,
                    duration_ms,
                    waveform,
                }
            }
            call::method::RELATIONSHIPS_AFFINITIES => {
                AppCall::Affinities(parsed::<Option<_>>(request)?.unwrap_or_default())
            }
            spotify if call::method::SPOTIFY.contains(&spotify) => AppCall::Spotify(
                yapfast_plugin_api::account::SpotifyAction::of(spotify, &request.payload)
                    .map_err(error)?,
            ),
            call::method::MESSAGES_EDIT => {
                let edit: EditMessage = parsed(request)?;
                AppCall::Edit {
                    room: edit.room,
                    message: edit.message,
                    body: edit.body,
                }
            }
            call::method::MESSAGES_DELETE => {
                let deleted: MessageRef = parsed(request)?;
                AppCall::Delete {
                    room: deleted.room,
                    message: deleted.message,
                }
            }
            call::method::MESSAGES_REACT => {
                let react: ReactMessage = parsed(request)?;
                AppCall::React {
                    room: react.room,
                    message: react.message,
                    emoji: react.emoji,
                    add: react.add,
                }
            }
            call::method::MESSAGES_JUMP_TO => {
                let jump: MessageRef = parsed(request)?;
                AppCall::JumpTo {
                    room: jump.room,
                    message: jump.message,
                }
            }
            call::method::COMPOSER_GET_DRAFT => {
                let draft: DraftRequest = parsed(request)?;
                AppCall::GetDraft {
                    room: draft.room,
                    detail: draft.detail,
                }
            }
            call::method::COMPOSER_SET_DRAFT => {
                let draft: DraftRequest = parsed(request)?;
                AppCall::SetDraft {
                    room: draft.room,
                    body: draft.body.unwrap_or_default(),
                }
            }
            call::method::COMPOSER_INSERT => {
                let insert: InsertText = parsed(request)?;
                AppCall::Insert {
                    room: insert.room,
                    text: insert.text,
                }
            }
            call::method::NOTIFY_SEND => {
                let notify: NotifySend = parsed(request)?;
                let buttons = checked_buttons(&notify.buttons).map_err(error)?;
                // A button's press must reach the plugin, as a click does.
                let id = notify
                    .id
                    .or_else(|| (!buttons.is_empty()).then(String::new));
                AppCall::Notify {
                    text: notify.text,
                    click: crate::ui::Click::asked(notify.room, id).map(Box::new),
                    buttons,
                }
            }
            call::method::CLIPBOARD_WRITE => {
                let copy: CopyText = parsed(request)?;
                if copy.text.len() > limits::MAX_CLIPBOARD_BYTES {
                    return Err(HostReturn::Error {
                        message: format!(
                            "`clipboard.write` takes at most {} bytes of text; this was {}",
                            limits::MAX_CLIPBOARD_BYTES,
                            copy.text.len()
                        ),
                    });
                }
                AppCall::Copy { text: copy.text }
            }
            call::method::OPEN_URL => {
                let open: OpenUrl = parsed(request)?;
                AppCall::Open { url: open.url }
            }
            call::method::DISCORD_SET_STATUS => {
                let set: SetStatus = parsed(request)?;
                AppCall::SetStatus { status: set.status }
            }
            call::method::DISCORD_SET_CUSTOM_STATUS => {
                let set: SetCustomStatus = parsed(request)?;
                AppCall::SetCustomStatus {
                    emoji: set.emoji,
                    text: set.text,
                    clear_after: set.clear_after,
                }
            }
            call::method::DISCORD_SET_ACTIVITY => {
                let set: SetActivity = parsed(request)?;
                AppCall::SetActivity {
                    enabled: set.enabled,
                }
            }
            // Nothing to read: clearing an activity has no argument.
            call::method::DISCORD_CLEAR_ACTIVITY => AppCall::SetActivity { enabled: false },
            call::method::DISCORD_MARK_READ => {
                let room: RoomGet = parsed(request)?;
                AppCall::MarkRead { room: room.room }
            }
            call::method::DISCORD_SET_MUTE => {
                let set: SetMute = parsed(request)?;
                AppCall::SetMute {
                    room: set.room,
                    muting: set.muting,
                }
            }
            call::method::DISCORD_OPEN_ROOM => {
                let room: RoomGet = parsed(request)?;
                AppCall::OpenRoom { room: room.room }
            }
            call::method::UI_OPEN_PROFILE => {
                let asked: call::OpenProfile = parsed(request)?;
                AppCall::OpenProfile {
                    person: asked.person,
                    server: asked.server,
                }
            }
            call::method::UI_OPEN_BESIDE => {
                let asked: call::OpenBeside = parsed(request)?;
                AppCall::OpenBeside { room: asked.room }
            }
            call::method::UI_CLOSE_BESIDE => AppCall::CloseBeside,
            call::method::VOICE_JOIN => {
                let asked: call::VoiceJoin = parsed(request)?;
                AppCall::VoiceJoin {
                    room: asked.room,
                    video: asked.video,
                }
            }
            call::method::VOICE_LEAVE => AppCall::VoiceLeave,
            call::method::DISCORD_INVITE => {
                let asked: call::InviteCode = parsed(request)?;
                AppCall::Invite { code: asked.code }
            }
            call::method::UI_OPEN_INVITE => {
                let asked: call::InviteCode = parsed(request)?;
                AppCall::OpenInvite { code: asked.code }
            }
            call::method::UI_SWAP_BESIDE => AppCall::SwapBeside,
            call::method::UI_OPEN_ROLE_SETTINGS => {
                let asked: call::OpenRoleSettings = parsed(request)?;
                AppCall::OpenRoleSettings {
                    server: asked.server,
                    role: asked.role,
                }
            }
            call::method::DISCORD_START_REPLY => {
                let asked: MessageRef = parsed(request)?;
                AppCall::StartReply {
                    room: asked.room,
                    message: asked.message,
                }
            }
            call::method::DISCORD_START_EDIT => {
                let asked: MessageRef = parsed(request)?;
                AppCall::StartEdit {
                    room: asked.room,
                    message: asked.message,
                }
            }
            call::method::DISCORD_REACTORS => {
                let asked: MessageRef = parsed(request)?;
                AppCall::Reactors {
                    room: asked.room,
                    message: asked.message,
                }
            }
            call::method::DISCORD_PAUSE_INVITES => {
                let asked: PauseInvites = parsed(request)?;
                AppCall::PauseInvites {
                    server: asked.server,
                    invites: asked.invites,
                    dms: asked.dms,
                    hours: asked.hours,
                }
            }
            // A picture a plugin brings is base64 inside the one frame the
            // call arrived in, so a picture over the cap is refused here
            // rather than carried, decoded and remembered.
            call::method::DISCORD_ADD_EMOJI => {
                let emoji: AddEmoji = parsed(request)?;
                let image = carried(
                    shared,
                    plugin,
                    &emoji.image_base64,
                    emoji.asset.as_deref(),
                    MAX_ADDED_EMOJI_BYTES,
                    Carried::Picture,
                )
                .map_err(error)?;
                AppCall::AddEmoji {
                    server: emoji.server,
                    name: emoji.name,
                    image,
                }
            }
            call::method::DISCORD_ADD_STICKER => {
                let sticker: AddSticker = parsed(request)?;
                let image = carried(
                    shared,
                    plugin,
                    &sticker.image_base64,
                    sticker.asset.as_deref(),
                    MAX_ADDED_STICKER_BYTES,
                    Carried::Picture,
                )
                .map_err(error)?;
                AppCall::AddSticker {
                    server: sticker.server,
                    name: sticker.name,
                    tags: sticker.tags,
                    description: sticker.description,
                    image,
                }
            }
            call::method::AUDIO_PLAY => {
                let PlaySound {
                    sound,
                    sound_base64,
                    asset,
                    body,
                    volume,
                } = parsed(request)?;
                if let Some(sound) = sound {
                    if !sound_base64.is_empty() || asset.is_some() || body.is_some() {
                        return Err(error(
                            "`audio.play` takes `sound_base64`, `asset`, `body` or `sound`, one of them".to_owned()
                        ));
                    }
                    if !LoadedSound::is_name(&sound) {
                        return Err(error(format!("`{sound}` isn't a name `audio.load` gives")));
                    }
                    AppCall::PlayLoaded { sound, volume }
                } else {
                    let sound = played_sound(shared, plugin, &sound_base64, asset.as_deref(), body)
                        .map_err(error)?;
                    AppCall::PlaySound { sound, volume }
                }
            }
            call::method::AUDIO_LOAD => {
                let load: LoadSound = parsed(request)?;
                let sound = played_sound(
                    shared,
                    plugin,
                    &load.sound_base64,
                    load.asset.as_deref(),
                    load.body,
                )
                .map_err(error)?;
                AppCall::LoadSound { sound }
            }
            call::method::AUDIO_SPEAK => {
                let speak: Speak = parsed(request)?;
                AppCall::Speak {
                    text: speak.text,
                    voice: speak.voice,
                    rate: speak.rate,
                    volume: speak.volume,
                }
            }
            // The bytes are the plugin's and the folder is the person's: the
            // name is checked to be a name and no path, the bytes to fit one
            // frame, and the application asks where they go.
            call::method::FILES_SAVE => {
                let save: SaveFile = parsed(request)?;
                let name = saved_name(&save.name).map_err(error)?;
                let bytes = match (save.text, save.bytes_base64) {
                    (Some(text), None) => text.into_bytes(),
                    (None, Some(encoded)) => {
                        brought(&encoded, limits::MAX_SAVED_FILE_BYTES).map_err(error)?
                    }
                    _ => {
                        return Err(error(
                            "`files.save` takes `text` or `bytes_base64`, and one of them"
                                .to_owned(),
                        ));
                    }
                };
                if bytes.len() > limits::MAX_SAVED_FILE_BYTES {
                    return Err(error(format!(
                        "`files.save` writes at most {} bytes, and this file is {}",
                        limits::MAX_SAVED_FILE_BYTES,
                        bytes.len()
                    )));
                }
                AppCall::SaveFile { name, bytes }
            }
            call::method::FILES_OPEN => {
                let mut open: call::OpenFile = parsed(request)?;
                open.title = open
                    .title
                    .map(|title| title.chars().filter(|c| !c.is_control()).take(80).collect());
                open.extensions.truncate(16);
                open.extensions.retain(|extension| {
                    (1..=12).contains(&extension.len())
                        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
                });
                AppCall::OpenFile(open)
            }
            _ => match more_calls::parse(request) {
                Ok(call) => AppCall::More(call),
                Err(HostReturn::Unsupported) => return Ok(None),
                Err(answer) => return Err(answer),
            },
        };
        self.authorize(shared, plugin, app).map(Some)
    }

    /// Check the call against the installed plugin and the current gesture
    /// before the application can act on its behalf.
    fn authorize(
        &self,
        shared: &Shared,
        plugin: &PluginId,
        mut app: AppCall,
    ) -> Result<AppCall, HostReturn> {
        let registry = shared.registry();
        let Some(entry) = registry.entry(plugin) else {
            return Err(HostReturn::Error {
                message: format!("{plugin} isn't installed"),
            });
        };
        let permissions = &entry.manifest.permissions;
        if let Some(capability) = app_capability(&app)
            && let Err(denial) = crate::permissions::check(permissions, capability)
            && !app_also_allowed_by(&app).is_some_and(|other| permissions.allows(other))
        {
            return Err(HostReturn::Denied {
                reason: denial.reason().to_owned(),
            });
        }
        // An unfurl is Discord's servers opening each link as the account: the
        // links reach what `http.fetch` would, the listed hosts, or any with
        // `net.any` once the person allowed it.
        if let AppCall::More(super::more_calls::MoreCall::Unfurl { urls }) = &app
            && let Some(reason) =
                super::more_calls::unlisted_link(permissions, urls.iter().map(String::as_str))
        {
            if !permissions.allows(Capability::NetAny) {
                return Err(HostReturn::Denied { reason });
            }
            self.powerful_gate(shared, plugin, permissions, Capability::NetAny)?;
        }
        if let Some(capability) = app_asks_first(&app) {
            self.powerful_gate(shared, plugin, permissions, capability)?;
        }
        // The desktop's notifications are the one surface a plugin posts to
        // that isn't Yapfast's own: a burst is held to a rate the daemon takes.
        if matches!(app, AppCall::Notify { .. }) && !shared.may_notify(plugin) {
            return Err(HostReturn::Denied {
                reason: format!(
                    "{plugin} is posting more than {NOTIFY_LIMIT} notifications in {window} \
                     seconds",
                    window = NOTIFY_WINDOW.as_secs()
                ),
            });
        }
        // A plugin's files go with a send, under the send's own rails below.
        if let AppCall::Send { made, .. } = &app
            && !made.is_empty()
            && let Err(denial) = crate::permissions::check(permissions, Capability::MessagesAttach)
        {
            return Err(HostReturn::Denied {
                reason: denial.reason().to_owned(),
            });
        }
        // §9.1's guard rails for sending: a person's action behind it, or the
        // capability that says the plugin sends on its own, and five sends in
        // any ten seconds either way. Editing, deleting and reacting act as
        // the person under the same `messages.send`, so they share the rails:
        // without them a plugin could delete every message a moderator can
        // reach, or react in a loop, with nobody at the keyboard.
        if matches!(
            app,
            AppCall::Send { .. }
                | AppCall::SendVoice { .. }
                | AppCall::Edit { .. }
                | AppCall::Delete { .. }
                | AppCall::React { .. }
        ) {
            let mut agent = false;
            // Editing, deleting or reacting to the person's own message just
            // after they sent one through this plugin's pre-send hook stands
            // behind that send, as a hook that tidies up after itself does.
            let own_after_send = shared.sent_through(plugin)
                && match &app {
                    AppCall::Edit { room, message, .. }
                    | AppCall::Delete { room, message }
                    | AppCall::React { room, message, .. } => shared
                        .world
                        .message(room, message)
                        .is_some_and(|view| view.author.own),
                    _ => false,
                };
            if !own_after_send
                && !shared.has_gesture(plugin)
                && !permissions.allows(Capability::MessagesSendBackground)
            {
                // An agent's send: no keystroke behind it, and the person said
                // in a red dialog that this plugin may, at the rate its
                // manifest names.
                if !permissions.allows(Capability::MessagesSendAgent) {
                    return Err(HostReturn::Denied {
                        reason: format!(
                            "{plugin} wants to send without you doing anything: that needs \
                             `messages.send.background` or `messages.send.agent`, and automated \
                             sending can get a Discord account banned"
                        ),
                    });
                }
                self.powerful_gate(shared, plugin, permissions, Capability::MessagesSendAgent)?;
                if !shared.may_send_as_agent(plugin, permissions.agent_per_minute()) {
                    return Err(HostReturn::Denied {
                        reason: format!(
                            "{plugin} is sending as an agent more than {} times a minute, the \
                             rate its manifest names",
                            permissions.agent_per_minute()
                        ),
                    });
                }
                agent = true;
            }
            if !shared.may_send(plugin) {
                return Err(HostReturn::Denied {
                    reason: format!(
                        "{plugin} is sending more than {SEND_LIMIT} messages in {window} seconds",
                        window = SEND_WINDOW.as_secs()
                    ),
                });
            }
            if agent {
                if let AppCall::Send { agent: marked, .. } = &mut app {
                    *marked = true;
                }
                shared.announce(Notice::AgentSent {
                    plugin: plugin.clone(),
                });
            }
        }
        // §9.1's scheme list, checked where the manifest is in hand.
        if let Err(reason) = opened_scheme_allowed(permissions, &app) {
            return Err(HostReturn::Denied {
                reason: format!("{plugin} wants to open {reason}"),
            });
        }
        // A navigation or compose action needs no capability, and does need a
        // person's own hand behind it: a plugin must not move the window or
        // start a reply while nobody is there.
        // A plugin with `startup.open` opens its room once as Yapfast starts.
        let at_start = matches!(
            app,
            AppCall::OpenRoom { .. }
                | AppCall::OpenBeside { .. }
                | AppCall::More(super::more_calls::MoreCall::UiOpenPage(_))
        ) && permissions.allows(Capability::StartupOpen)
            && !shared.has_gesture(plugin)
            && shared.startup_open(plugin);
        if needs_gesture(&app) && !at_start && !shared.has_gesture(plugin) {
            let what = if matches!(app, AppCall::SaveFile { .. }) {
                "open a save dialog"
            } else if matches!(app, AppCall::OpenFile(_)) {
                "open a file picker"
            } else if matches!(app, AppCall::Copy { .. }) {
                "write the clipboard"
            } else {
                "move the window or write the composer"
            };
            return Err(HostReturn::Denied {
                reason: format!(
                    "{plugin} wants to {what} without you doing anything: that needs a click \
                     of yours first"
                ),
            });
        }
        Ok(app)
    }

    /// Answers a guest's host call.
    ///
    /// `call` is the guest's own number for it, which the runtime handed out
    /// when `yf_call` answered `pending`: the answer goes back under it, and the
    /// runtime delivers it to the guest in its next event batch.
    ///
    /// `http.fetch` goes beside the conversation instead of inside it: a plugin
    /// waiting on the network must not stop events reaching the others.
    pub(super) fn on_call(
        &mut self,
        shared: &Arc<Shared>,
        call: u64,
        plugin: PluginId,
        mut request: HostCall,
    ) {
        if crate::devtools::on() {
            let sent = serde_json::to_vec(&request.payload).map_or(0, |bytes| bytes.len());
            crate::devtools::called(plugin.as_str(), call, &request.method, sent);
        }
        if request.method == call::method::PLUGIN_CALL {
            self.call_plugin(shared, call, plugin, request);
            return;
        }
        // One shape of each id from here on: a plugin that kept a person as
        // `discord:<id>` or a server as `discord:<guild>` reaches the same
        // one every surface sends ("Ids" in docs/plugins/abi.md). A call to
        // another plugin is that plugin's payload and goes as written.
        yapfast_plugin_api::shapes::accept(&mut request.payload);
        // A powerful ability's first use waits for the person's answer and
        // then goes on, rather than being refused and left to be tried again.
        if let Some(capability) = self.powerful_unasked(shared, &plugin, &request) {
            self.wait_for_powerful(shared, plugin, capability, call, request);
            return;
        }
        if request.method == call::method::HTTP_FETCH {
            self.fetch(shared, call, plugin, request);
            return;
        }
        if request.method == call::method::OAUTH_LOGIN
            || request.method == call::method::OAUTH_TOKEN
        {
            self.oauth(shared, call, plugin, request);
            return;
        }
        // The powerful tier's two calls that answer later: a picture decoded
        // off this task, and an endpoint whose requests are answers to come.
        if request.method == call::method::FS_THUMBNAIL {
            self.thumbnail(shared, call, plugin, request);
            return;
        }
        if request.method == call::method::NET_LISTEN {
            self.listen(shared, call, plugin);
            return;
        }
        if request.method == call::method::NET_CONNECT {
            self.connect(shared, call, plugin, request);
            return;
        }
        match self.app_call(shared, &plugin, &request) {
            Ok(Some(request)) => {
                if call >= Self::CALL_RANGE {
                    self.reply(
                        &plugin,
                        call,
                        HostReturn::Error {
                            message: "too many calls in this helper session".into(),
                        },
                    );
                    return;
                }
                shared.announce(Notice::Call {
                    plugin,
                    call: self.call_base + call,
                    request,
                });
                return;
            }
            Err(answer) => {
                if request.method == call::method::AUDIO_PLAY {
                    refused_sound(&plugin, &answer);
                }
                self.reply(&plugin, call, answer);
                return;
            }
            Ok(None) => {}
        }
        // Being told of a change is the one call whose answer only exists
        // later: the guest is answered `pending` now, and every change after it
        // travels under this id.
        if request.method == call::method::SETTINGS_ON_CHANGE {
            self.watch_settings(&plugin, call);
            return;
        }
        let answer = self.answer(shared, &plugin, request);
        self.reply(&plugin, call, answer);
    }
}

/// A plugin's sound refused here (no `audio.play`, or bytes that aren't a sound
/// Yapfast carries) is said in the log: otherwise a plugin that plays nothing
/// looks the same as one that never asked.
fn refused_sound(plugin: &PluginId, answer: &HostReturn) {
    let why = match answer {
        HostReturn::Denied { reason } => reason,
        HostReturn::Error { message } => message,
        _ => return,
    };
    tracing::warn!(%plugin, why = %why, "a plugin's sound was refused");
}

/// What kind of asset a call that carries bytes may name instead.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Carried {
    Picture,
    Sound,
}

/// The bytes a call brought base64, or the ones of the asset it named instead:
/// one of the two, never both, and an asset of the kind the call uses.
pub(super) fn carried(
    shared: &Shared,
    plugin: &PluginId,
    encoded: &str,
    asset: Option<&str>,
    cap: usize,
    kind: Carried,
) -> Result<Vec<u8>, String> {
    let Some(name) = asset else {
        return brought(encoded, cap);
    };
    if !encoded.is_empty() {
        return Err("this call names an asset and carries bytes too: one or the other".to_owned());
    }
    let (found, bytes) = shared.asset(plugin, name)?;
    let fits = match kind {
        Carried::Picture => found.is_picture(),
        Carried::Sound => found.is_sound(),
    };
    if !fits {
        return Err(format!(
            "the asset `{name}` is {found}, which this call doesn't take"
        ));
    }
    if bytes.len() > cap {
        return Err(format!(
            "the asset `{name}` is {} bytes, and {cap} is the most this call takes",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// The sound `audio.play` plays: bytes inside the call, up to what one call
/// can carry, or an asset or a kept body, which stay in Yapfast and so may be
/// as large as [`PlaySound::MAX_KEPT_BYTES`].
fn played_sound(
    shared: &Shared,
    plugin: &PluginId,
    sound_base64: &str,
    asset: Option<&str>,
    body: Option<u64>,
) -> Result<Vec<u8>, String> {
    let Some(body) = body else {
        let cap = if asset.is_some() {
            PlaySound::MAX_KEPT_BYTES as usize
        } else {
            MAX_PLAYED_SOUND_BYTES
        };
        return carried(shared, plugin, sound_base64, asset, cap, Carried::Sound);
    };
    if !sound_base64.is_empty() || asset.is_some() {
        return Err("a sound is `sound_base64`, `asset` or `body`, one of them".to_owned());
    }
    shared.body_bytes(plugin, body, PlaySound::MAX_KEPT_BYTES)
}

/// The files a plugin made, that its package carries or that it fetched, for
/// a send: each a file name and no path, and one of bytes, an asset or a kept
/// body. Bytes come inside the call's one frame, so the frame is their cap; an
/// asset is read from the store, checked again as it is read; a body is read
/// from where `http.fetch` kept it, the plugin's own and at most a plugin's
/// largest file.
fn made_files(
    shared: &Shared,
    plugin: &PluginId,
    attachments: &[call::Attachment],
) -> Result<Vec<crate::bridge::messages::MadeFile>, HostReturn> {
    attachments
        .iter()
        .map(|attachment| {
            let name = saved_name(&attachment.name).map_err(|message| HostReturn::Error {
                message: message.replace("`files.save` suggests", "an attachment has"),
            })?;
            let bytes = match (&attachment.bytes_base64, &attachment.asset, attachment.body) {
                (Some(encoded), None, None) => brought(encoded, frame::MAX_FRAME),
                (None, Some(asset), None) => shared.asset(plugin, asset).map(|(_, bytes)| bytes),
                (None, None, Some(body)) => {
                    shared.body_bytes(plugin, body, SendMessage::MAX_FILE_BYTES)
                }
                _ => Err(format!(
                    "the attachment `{name}` takes `bytes_base64`, `asset` or `body`, and one of them"
                )),
            }
            .map_err(|message| HostReturn::Error { message })?;
            Ok(crate::bridge::messages::MadeFile {
                name,
                bytes,
                spoiler: attachment.spoiler,
            })
        })
        .collect()
}

impl Session {
    /// The files a send carries, from the plugin's folder: `messages.attach`,
    /// at most ten, each resolved inside the folder and a file.
    fn attached(
        &self,
        shared: &Shared,
        plugin: &PluginId,
        named: &[String],
    ) -> Result<Vec<std::path::PathBuf>, HostReturn> {
        if named.is_empty() {
            return Ok(Vec::new());
        }
        shared.require(plugin, Capability::MessagesAttach)?;
        let root = self.files_root(shared, plugin)?;
        named
            .iter()
            .map(|path| {
                root.file(path)
                    .map_err(|message| HostReturn::Error { message })
            })
            .collect()
    }
}

/// `messages.get` or `messages.history` about a Discord conversation that
/// isn't the one the window holds, as the call the application asks Discord.
fn elsewhere(shared: &Shared, request: &HostCall) -> Option<AppCall> {
    // A zero-length page tells us if the timeline is open without copying a message.
    let held = |room: &str| shared.world.history(room, None, Some(0)).is_some();
    let discord = |room: &str| room.starts_with("discord:");
    match request.method.as_str() {
        call::method::MESSAGES_GET => {
            let asked: MessageGet = request.parse().ok()?;
            let wanted = discord(&asked.room) && !held(&asked.room);
            wanted.then_some(AppCall::Messages {
                room: asked.room,
                message: Some(asked.message),
                before: None,
                after: None,
                limit: None,
            })
        }
        call::method::MESSAGES_HISTORY => {
            let asked: call::MessageHistory = request.parse().ok()?;
            // A page going forward is Discord's: the timeline on screen holds
            // the newest messages, not those after an old one.
            let wanted = discord(&asked.room)
                && (!held(&asked.room) || asked.after.is_some())
                && !(asked.before.is_some() && asked.after.is_some());
            wanted.then_some(AppCall::Messages {
                room: asked.room,
                message: None,
                before: asked.before,
                after: asked.after,
                limit: asked.limit,
            })
        }
        _ => None,
    }
}

/// The address `media.get` asks for, when the store has nothing kept for it
/// and it is on Discord's CDN, which the application can fetch: an attachment
/// no conversation has shown yet, a text file, a sticker.
fn media_to_fetch(shared: &Shared, request: &HostCall) -> Option<String> {
    let asked: MediaGet = request.parse().ok()?;
    let host = asked
        .url
        .strip_prefix("https://")?
        .split(['/', '?', '#'])
        .next()?;
    if !matches!(host, "cdn.discordapp.com" | "media.discordapp.net") {
        return None;
    }
    let pictures = shared
        .pictures
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()?;
    pictures.bytes(&asked.url).is_none().then_some(asked.url)
}

/// Buttons for a notification, from `notify.send` or a `notification_pre_show`
/// answer, checked: a few, each with an id and a line of words, refused whole
/// with the reason.
pub(super) fn checked_buttons(
    buttons: &[yapfast_plugin_api::call::NotifyButton],
) -> Result<Vec<(String, String)>, String> {
    if buttons.len() > NotifySend::BUTTONS {
        return Err(format!(
            "a notification takes at most {} buttons",
            NotifySend::BUTTONS
        ));
    }
    buttons
        .iter()
        .map(|button| {
            let label = button.label.trim();
            if button.id.is_empty() || button.id.len() > 128 || button.id.contains('\u{1f}') {
                return Err("a notification button's id is 1 to 128 bytes".to_owned());
            }
            if label.is_empty() || label.chars().count() > NotifySend::LABEL_CHARS {
                return Err(format!(
                    "a notification button's words are 1 to {} characters",
                    NotifySend::LABEL_CHARS
                ));
            }
            yapfast_plugin_api::text::check(label)
                .map_err(|why| format!("a notification button's words: {why}"))?;
            Ok((button.id.clone(), label.to_owned()))
        })
        .collect()
}
