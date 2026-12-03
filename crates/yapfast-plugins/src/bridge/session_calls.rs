use super::*;

impl Session {
    /// Answers a host call that needs no waiting.
    /// Hands a call only the application can carry out to it, or answers why it
    /// can't.
    ///
    /// `None` means the call was passed on: the application answers it with
    /// [`Bridge::answer_call`]. `Some` is the refusal or the bad payload, which
    /// is answered here and now, because neither can change by waiting.
    pub(super) fn forward_call(
        &mut self,
        shared: &Shared,
        call: u64,
        plugin: &PluginId,
        request: &HostCall,
    ) -> Option<HostReturn> {
        let method = request.method.as_str();
        let parsed: Result<AppCall, serde_json::Error> = match method {
            // `messages.attach` is `messages.send` with files: the same
            // payload, the same rails below, and its own capability.
            call::method::MESSAGES_SEND | call::method::MESSAGES_ATTACH => {
                match request.parse::<SendMessage>() {
                    Err(error) => return Some(wrong_payload(method, error)),
                    Ok(sent) => {
                        if sent.files.len() + sent.attachments.len() > SendMessage::MAX_FILES {
                            return Some(HostReturn::Error {
                                message: format!(
                                    "a message carries at most {} files, as Discord takes them",
                                    SendMessage::MAX_FILES
                                ),
                            });
                        }
                        let files = if sent.files.is_empty() {
                            Vec::new()
                        } else {
                            match self.attached(shared, plugin, &sent.files) {
                                Ok(files) => files,
                                Err(answer) => return Some(answer),
                            }
                        };
                        let made = if sent.attachments.is_empty() {
                            Vec::new()
                        } else {
                            match made_files(shared, plugin, &sent.attachments) {
                                Ok(made) => made,
                                Err(answer) => return Some(answer),
                            }
                        };
                        Ok(AppCall::Send {
                            room: sent.room,
                            body: sent.body,
                            files,
                            made,
                            agent: false,
                        })
                    }
                }
            }
            call::method::ACTIVITY_SET => {
                match request.parse::<yapfast_plugin_api::account::ActivitySet>() {
                    Err(error) => return Some(wrong_payload(method, error)),
                    Ok(activity) => match activity.problems() {
                        Ok(()) => Ok(AppCall::SetPluginActivity {
                            activity: Some(Box::new(activity)),
                        }),
                        Err(message) => return Some(HostReturn::Error { message }),
                    },
                }
            }
            call::method::ACTIVITY_CLEAR => Ok(AppCall::SetPluginActivity { activity: None }),
            call::method::PROFILE_SET => {
                match request.parse::<yapfast_plugin_api::account::ProfileSet>() {
                    Err(error) => return Some(wrong_payload(method, error)),
                    Ok(profile) => match profile.problems() {
                        Ok(()) => Ok(AppCall::SetProfile(profile)),
                        Err(message) => return Some(HostReturn::Error { message }),
                    },
                }
            }
            call::method::MESSAGES_SEARCH => request
                .parse::<yapfast_plugin_api::account::SearchRequest>()
                .map(AppCall::Search),
            call::method::DRAFTS_LIST => Ok(AppCall::Drafts),
            call::method::ACCOUNT_SESSIONS => Ok(AppCall::Sessions),
            call::method::MICROPHONE_START => {
                // No payload is an Opus recording until it is stopped.
                if request.payload.is_null() {
                    Ok(AppCall::Record {
                        format: Default::default(),
                        max_seconds: None,
                    })
                } else {
                    request
                        .parse::<yapfast_plugin_api::call::MicrophoneStart>()
                        .map(|start| AppCall::Record {
                            format: start.format,
                            max_seconds: start.max_seconds,
                        })
                }
            }
            call::method::MICROPHONE_STOP => Ok(AppCall::RecordStop),
            call::method::VOICE_SETTINGS => Ok(AppCall::VoiceSettings),
            call::method::VOICE_SET => match request.parse::<call::VoiceSet>() {
                Ok(set) => match set.check() {
                    Ok(()) => Ok(AppCall::VoiceSet(set)),
                    Err(message) => return Some(HostReturn::Error { message }),
                },
                Err(error) => Err(error),
            },
            call::method::MICROPHONE_PLAY => match request.parse::<call::MicrophonePlay>() {
                Err(error) => return Some(wrong_payload(method, error)),
                Ok(play) if play.stop || play.recording.is_none() => Ok(AppCall::PlayRecording {
                    path: None,
                    volume: None,
                }),
                Ok(play) => match shared.recording(plugin, play.recording.unwrap_or_default()) {
                    Ok((path, _, _)) => Ok(AppCall::PlayRecording {
                        path: Some(path),
                        volume: play.volume.map(|volume| volume.min(100)),
                    }),
                    Err(message) => return Some(HostReturn::Error { message }),
                },
            },
            call::method::SERVERS_DETAILS => {
                request
                    .parse::<call::ServerDetails>()
                    .map(|asked| AppCall::ServerDetails {
                        server: asked.server,
                    })
            }
            call::method::GIFS_FAVOURITES => Ok(AppCall::FavouriteGifs),
            call::method::SERVERS_LIST => Ok(AppCall::Servers),
            call::method::SERVERS_FOLDERS => Ok(AppCall::Folders),
            call::method::DISCORD_MODERATE => {
                request.parse::<call::Moderate>().map(AppCall::Moderate)
            }
            call::method::SERVERS_ARRANGE => request
                .parse::<call::ArrangeServers>()
                .map(|asked| AppCall::Arrange(asked.entries)),
            call::method::PEOPLE_PROFILE => {
                request
                    .parse::<call::PeopleBadges>()
                    .map(|asked| AppCall::Profile {
                        person: asked.person,
                        server: asked.server,
                    })
            }
            call::method::PEOPLE_FRIENDS => Ok(AppCall::Relations { blocked: false }),
            call::method::PEOPLE_BLOCKED => Ok(AppCall::Relations { blocked: true }),
            call::method::SETTINGS_SET => {
                request
                    .parse::<call::SettingSet>()
                    .map(|set| AppCall::SetSetting {
                        key: set.key,
                        value: set.value,
                    })
            }
            call::method::MESSAGES_RETAIN_STYLE => request
                .parse::<call::RetainStyle>()
                .map(AppCall::RetainStyle),
            // A picture the store doesn't have yet, from Discord's CDN: the
            // application fetches it, through its own session, and answers
            // later. Anything the store holds, or any other address, is
            // answered here as before.
            call::method::MEDIA_GET => Ok(AppCall::MediaFetch {
                url: media_to_fetch(shared, request)?,
            }),
            call::method::PEOPLE_BADGES => {
                request
                    .parse::<call::PeopleBadges>()
                    .map(|asked| AppCall::Badges {
                        person: asked.person,
                        server: asked.server,
                    })
            }
            call::method::MESSAGES_VOICE => {
                match request.parse::<yapfast_plugin_api::call::VoiceSend>() {
                    Err(error) => return Some(wrong_payload(method, error)),
                    Ok(voice) => match shared.recording(plugin, voice.recording) {
                        Ok((path, duration_ms, waveform)) => Ok(AppCall::SendVoice {
                            room: voice.room,
                            path,
                            duration_ms,
                            waveform,
                        }),
                        Err(message) => return Some(HostReturn::Error { message }),
                    },
                }
            }
            call::method::RELATIONSHIPS_AFFINITIES => {
                // No payload is the plain list of people.
                if request.payload.is_null() {
                    Ok(AppCall::Affinities(Default::default()))
                } else {
                    request
                        .parse::<yapfast_plugin_api::account::AffinitiesRequest>()
                        .map(AppCall::Affinities)
                }
            }
            spotify if call::method::SPOTIFY.contains(&spotify) => {
                match yapfast_plugin_api::account::SpotifyAction::of(spotify, &request.payload) {
                    Ok(action) => Ok(AppCall::Spotify(action)),
                    Err(message) => return Some(HostReturn::Error { message }),
                }
            }
            call::method::MESSAGES_EDIT => {
                request.parse::<EditMessage>().map(|edit| AppCall::Edit {
                    room: edit.room,
                    message: edit.message,
                    body: edit.body,
                })
            }
            call::method::MESSAGES_DELETE => {
                request
                    .parse::<MessageRef>()
                    .map(|deleted| AppCall::Delete {
                        room: deleted.room,
                        message: deleted.message,
                    })
            }
            call::method::MESSAGES_REACT => {
                request.parse::<ReactMessage>().map(|react| AppCall::React {
                    room: react.room,
                    message: react.message,
                    emoji: react.emoji,
                    add: react.add,
                })
            }
            call::method::MESSAGES_JUMP_TO => {
                request.parse::<MessageRef>().map(|jump| AppCall::JumpTo {
                    room: jump.room,
                    message: jump.message,
                })
            }
            call::method::COMPOSER_GET_DRAFT => {
                request
                    .parse::<DraftRequest>()
                    .map(|draft| AppCall::GetDraft {
                        room: draft.room,
                        detail: draft.detail,
                    })
            }
            call::method::COMPOSER_SET_DRAFT => {
                request
                    .parse::<DraftRequest>()
                    .map(|draft| AppCall::SetDraft {
                        room: draft.room,
                        body: draft.body.unwrap_or_default(),
                    })
            }
            call::method::COMPOSER_INSERT => {
                request.parse::<InsertText>().map(|insert| AppCall::Insert {
                    room: insert.room,
                    text: insert.text,
                })
            }
            call::method::NOTIFY_SEND => match request.parse::<NotifySend>() {
                Err(error) => return Some(wrong_payload(method, error)),
                Ok(notify) => match notify_buttons(&notify) {
                    Err(message) => return Some(HostReturn::Error { message }),
                    Ok(buttons) => {
                        // A button's press must reach the plugin, as a click does.
                        let id = notify
                            .id
                            .or_else(|| (!buttons.is_empty()).then(String::new));
                        Ok(AppCall::Notify {
                            text: notify.text,
                            click: crate::ui::Click::asked(notify.room, id).map(Box::new),
                            buttons,
                        })
                    }
                },
            },
            // Refused whole rather than cut: half of what the person meant to
            // copy, pasted somewhere, is worse than nothing copied.
            call::method::CLIPBOARD_WRITE => match request.parse::<CopyText>() {
                Err(error) => return Some(wrong_payload(method, error)),
                Ok(copy) if copy.text.len() > limits::MAX_CLIPBOARD_BYTES => {
                    return Some(HostReturn::Error {
                        message: format!(
                            "`clipboard.write` takes at most {} bytes of text; this was {}",
                            limits::MAX_CLIPBOARD_BYTES,
                            copy.text.len()
                        ),
                    });
                }
                Ok(copy) => Ok(AppCall::Copy { text: copy.text }),
            },
            call::method::OPEN_URL => request
                .parse::<OpenUrl>()
                .map(|open| AppCall::Open { url: open.url }),
            call::method::DISCORD_SET_STATUS => request
                .parse::<SetStatus>()
                .map(|set| AppCall::SetStatus { status: set.status }),
            call::method::DISCORD_SET_CUSTOM_STATUS => {
                request
                    .parse::<SetCustomStatus>()
                    .map(|set| AppCall::SetCustomStatus {
                        emoji: set.emoji,
                        text: set.text,
                        clear_after: set.clear_after,
                    })
            }
            call::method::DISCORD_SET_ACTIVITY => {
                request
                    .parse::<SetActivity>()
                    .map(|set| AppCall::SetActivity {
                        enabled: set.enabled,
                    })
            }
            // Nothing to read: clearing an activity has no argument.
            call::method::DISCORD_CLEAR_ACTIVITY => Ok(AppCall::SetActivity { enabled: false }),
            call::method::DISCORD_MARK_READ => request
                .parse::<RoomGet>()
                .map(|room| AppCall::MarkRead { room: room.room }),
            call::method::DISCORD_SET_MUTE => {
                request.parse::<SetMute>().map(|set| AppCall::SetMute {
                    room: set.room,
                    muting: set.muting,
                })
            }
            call::method::DISCORD_OPEN_ROOM => request
                .parse::<RoomGet>()
                .map(|room| AppCall::OpenRoom { room: room.room }),
            call::method::UI_OPEN_PROFILE => {
                request
                    .parse::<call::OpenProfile>()
                    .map(|asked| AppCall::OpenProfile {
                        person: asked.person,
                        server: asked.server,
                    })
            }
            call::method::UI_OPEN_BESIDE => request
                .parse::<call::OpenBeside>()
                .map(|asked| AppCall::OpenBeside { room: asked.room }),
            call::method::UI_CLOSE_BESIDE => Ok(AppCall::CloseBeside),
            call::method::VOICE_JOIN => {
                request
                    .parse::<call::VoiceJoin>()
                    .map(|asked| AppCall::VoiceJoin {
                        room: asked.room,
                        video: asked.video,
                    })
            }
            call::method::VOICE_LEAVE => Ok(AppCall::VoiceLeave),
            call::method::DISCORD_INVITE => request
                .parse::<call::InviteCode>()
                .map(|asked| AppCall::Invite { code: asked.code }),
            call::method::UI_OPEN_INVITE => request
                .parse::<call::InviteCode>()
                .map(|asked| AppCall::OpenInvite { code: asked.code }),
            call::method::UI_SWAP_BESIDE => Ok(AppCall::SwapBeside),
            call::method::UI_OPEN_ROLE_SETTINGS => {
                request
                    .parse::<call::OpenRoleSettings>()
                    .map(|asked| AppCall::OpenRoleSettings {
                        server: asked.server,
                        role: asked.role,
                    })
            }
            call::method::DISCORD_START_REPLY => {
                request
                    .parse::<MessageRef>()
                    .map(|asked| AppCall::StartReply {
                        room: asked.room,
                        message: asked.message,
                    })
            }
            call::method::DISCORD_START_EDIT => {
                request
                    .parse::<MessageRef>()
                    .map(|asked| AppCall::StartEdit {
                        room: asked.room,
                        message: asked.message,
                    })
            }
            call::method::DISCORD_REACTORS => {
                request
                    .parse::<MessageRef>()
                    .map(|asked| AppCall::Reactors {
                        room: asked.room,
                        message: asked.message,
                    })
            }
            call::method::DISCORD_PAUSE_INVITES => {
                request
                    .parse::<PauseInvites>()
                    .map(|asked| AppCall::PauseInvites {
                        server: asked.server,
                        invites: asked.invites,
                        dms: asked.dms,
                        hours: asked.hours,
                    })
            }
            // A picture a plugin brings is base64 inside the one frame the
            // call arrived in, so a picture over the cap is refused here
            // rather than carried, decoded and remembered.
            call::method::DISCORD_ADD_EMOJI => match request.parse::<AddEmoji>() {
                Err(error) => return Some(wrong_payload(method, error)),
                Ok(emoji) => match carried(
                    shared,
                    plugin,
                    &emoji.image_base64,
                    emoji.asset.as_deref(),
                    MAX_ADDED_EMOJI_BYTES,
                    Carried::Picture,
                ) {
                    Ok(image) => Ok(AppCall::AddEmoji {
                        server: emoji.server,
                        name: emoji.name,
                        image,
                    }),
                    Err(message) => return Some(HostReturn::Error { message }),
                },
            },
            call::method::DISCORD_ADD_STICKER => match request.parse::<AddSticker>() {
                Err(error) => return Some(wrong_payload(method, error)),
                Ok(sticker) => match carried(
                    shared,
                    plugin,
                    &sticker.image_base64,
                    sticker.asset.as_deref(),
                    MAX_ADDED_STICKER_BYTES,
                    Carried::Picture,
                ) {
                    Ok(image) => Ok(AppCall::AddSticker {
                        server: sticker.server,
                        name: sticker.name,
                        tags: sticker.tags,
                        description: sticker.description,
                        image,
                    }),
                    Err(message) => return Some(HostReturn::Error { message }),
                },
            },
            call::method::AUDIO_PLAY => match request.parse::<PlaySound>() {
                Err(error) => return Some(wrong_payload(method, error)),
                // A sound `audio.load` kept: its name, and no bytes.
                Ok(PlaySound {
                    sound: Some(sound),
                    sound_base64,
                    asset,
                    body,
                    volume,
                }) => {
                    if !sound_base64.is_empty() || asset.is_some() || body.is_some() {
                        return Some(HostReturn::Error {
                            message:
                                "`audio.play` takes `sound_base64`, `asset`, `body` or `sound`, \
                                      one of them"
                                    .to_owned(),
                        });
                    }
                    if !LoadedSound::is_name(&sound) {
                        return Some(HostReturn::Error {
                            message: format!("`{sound}` isn't a name `audio.load` gives"),
                        });
                    }
                    Ok(AppCall::PlayLoaded { sound, volume })
                }
                Ok(play) => match played_sound(
                    shared,
                    plugin,
                    &play.sound_base64,
                    play.asset.as_deref(),
                    play.body,
                ) {
                    Ok(sound) => Ok(AppCall::PlaySound {
                        sound,
                        volume: play.volume,
                    }),
                    Err(message) => return Some(HostReturn::Error { message }),
                },
            },
            call::method::AUDIO_LOAD => match request.parse::<LoadSound>() {
                Err(error) => return Some(wrong_payload(method, error)),
                Ok(load) => match played_sound(
                    shared,
                    plugin,
                    &load.sound_base64,
                    load.asset.as_deref(),
                    load.body,
                ) {
                    Ok(sound) => Ok(AppCall::LoadSound { sound }),
                    Err(message) => return Some(HostReturn::Error { message }),
                },
            },
            call::method::AUDIO_SPEAK => request.parse::<Speak>().map(|speak| AppCall::Speak {
                text: speak.text,
                voice: speak.voice,
                rate: speak.rate,
                volume: speak.volume,
            }),
            // The bytes are the plugin's and the folder is the person's: the
            // name is checked to be a name and no path, the bytes to fit one
            // frame, and the application asks where they go.
            call::method::FILES_SAVE => match request.parse::<SaveFile>() {
                Err(error) => return Some(wrong_payload(method, error)),
                Ok(save) => {
                    let name = match saved_name(&save.name) {
                        Ok(name) => name,
                        Err(message) => return Some(HostReturn::Error { message }),
                    };
                    let bytes = match (save.text, save.bytes_base64) {
                        (Some(text), None) => Ok(text.into_bytes()),
                        (None, Some(encoded)) => brought(&encoded, limits::MAX_SAVED_FILE_BYTES),
                        _ => Err(
                            "`files.save` takes `text` or `bytes_base64`, and one of them"
                                .to_owned(),
                        ),
                    };
                    match bytes {
                        Ok(bytes) if bytes.len() > limits::MAX_SAVED_FILE_BYTES => {
                            return Some(HostReturn::Error {
                                message: format!(
                                    "`files.save` writes at most {} bytes, and this file is {}",
                                    limits::MAX_SAVED_FILE_BYTES,
                                    bytes.len()
                                ),
                            });
                        }
                        Ok(bytes) => Ok(AppCall::SaveFile { name, bytes }),
                        Err(message) => return Some(HostReturn::Error { message }),
                    }
                }
            },
            // The person picks the file; the title and the extensions are only
            // what the dialog shows.
            call::method::FILES_OPEN => {
                request
                    .parse::<yapfast_plugin_api::call::OpenFile>()
                    .map(|mut open| {
                        open.title = open.title.map(|title| {
                            title.chars().filter(|c| !c.is_control()).take(80).collect()
                        });
                        open.extensions.truncate(16);
                        open.extensions.retain(|extension| {
                            (1..=12).contains(&extension.len())
                                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
                        });
                        AppCall::OpenFile(open)
                    })
            }
            method if super::more_calls::is_method(method) => {
                match super::more_calls::parse(method, request) {
                    Ok(call) => Ok(AppCall::More(call)),
                    Err(answer) => return Some(answer),
                }
            }
            _ => return None,
        };
        let mut app = match parsed {
            Ok(app) => app,
            Err(error) => return Some(wrong_payload(method, error)),
        };
        let registry = shared.registry();
        let Some(entry) = registry.entry(plugin) else {
            return Some(HostReturn::Error {
                message: format!("{plugin} isn't installed"),
            });
        };
        let permissions = entry.manifest.permissions.clone();
        if let Some(capability) = app_capability(&app)
            && let Err(denial) = crate::permissions::check(&permissions, capability)
            && !app_also_allowed_by(&app).is_some_and(|other| permissions.allows(other))
        {
            return Some(HostReturn::Denied {
                reason: denial.reason().to_owned(),
            });
        }
        // An unfurl is Discord's servers opening each link as the account: the
        // links reach what `http.fetch` would, the listed hosts, or any with
        // `net.any` once the person allowed it.
        if let AppCall::More(super::more_calls::MoreCall::Unfurl { urls }) = &app
            && let Some(reason) = super::more_calls::unlisted_link(&permissions, urls)
        {
            if !permissions.allows(Capability::NetAny) {
                return Some(HostReturn::Denied { reason });
            }
            if let Err(answer) =
                self.powerful_gate(shared, plugin, &permissions, Capability::NetAny)
            {
                return Some(answer);
            }
        }
        // The camera turned on and a share are asked about the first time,
        // in the dialog `profile.write` and the microphone open, whatever
        // picks the screen.
        if let Some(capability) = app_asks_first(&app)
            && let Err(answer) = self.powerful_gate(shared, plugin, &permissions, capability)
        {
            return Some(answer);
        }
        // The desktop's notifications are the one surface a plugin posts to
        // that isn't Yapfast's own: a burst is held to a rate the daemon takes.
        if matches!(app, AppCall::Notify { .. }) && !shared.may_notify(plugin) {
            return Some(HostReturn::Denied {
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
            && let Err(denial) = crate::permissions::check(&permissions, Capability::MessagesAttach)
        {
            return Some(HostReturn::Denied {
                reason: denial.reason().to_owned(),
            });
        }
        // Changing what everyone sees on the account is asked about the first
        // time, in the dialog the powerful tier's first use opens, though it
        // doesn't wait for that tier's switch.
        if matches!(app, AppCall::SetProfile(_))
            && let Err(answer) =
                self.powerful_gate(shared, plugin, &permissions, Capability::ProfileWrite)
        {
            return Some(answer);
        }
        // The microphone is asked about the first time the same way, and the
        // red bar shows for as long as each recording runs.
        if matches!(app, AppCall::Record { .. })
            && let Err(answer) =
                self.powerful_gate(shared, plugin, &permissions, Capability::Microphone)
        {
            return Some(answer);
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
                    return Some(HostReturn::Denied {
                        reason: format!(
                            "{plugin} wants to send without you doing anything: that needs \
                             `messages.send.background` or `messages.send.agent`, and automated \
                             sending can get a Discord account banned"
                        ),
                    });
                }
                if let Err(answer) =
                    self.powerful_gate(shared, plugin, &permissions, Capability::MessagesSendAgent)
                {
                    return Some(answer);
                }
                if !shared.may_send_as_agent(plugin, permissions.agent_per_minute()) {
                    return Some(HostReturn::Denied {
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
                return Some(HostReturn::Denied {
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
        if let Err(reason) = opened_scheme_allowed(&permissions, &app) {
            return Some(HostReturn::Denied {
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
            return Some(HostReturn::Denied {
                reason: format!(
                    "{plugin} wants to {what} without you doing anything: that needs a click \
                     of yours first"
                ),
            });
        }
        shared.announce(Notice::Call {
            plugin: plugin.clone(),
            call,
            request: app,
        });
        None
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
        // A message or history of a conversation the window doesn't hold is
        // asked of Discord, later; one it holds is answered below, now.
        if let Some(app) = elsewhere(shared, &request) {
            let permissions = shared
                .registry()
                .entry(&plugin)
                .map(|entry| entry.manifest.permissions.clone())
                .unwrap_or_default();
            if let Err(denial) = crate::permissions::check(&permissions, Capability::MessagesRead) {
                self.reply(
                    &plugin,
                    call,
                    HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    },
                );
                return;
            }
            shared.announce(Notice::Call {
                plugin,
                call,
                request: app,
            });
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
        // A `media.get` sent on to the application (see `forward_call`).
        let fetched =
            request.method == call::method::MEDIA_GET && media_to_fetch(shared, &request).is_some();
        // The calls only the application can answer go to it and are answered
        // later through `PluginState::answer_call`, so the interface thread is
        // never waited on and the guest is never left thinking nothing happened.
        if let Some(answer) = self.forward_call(shared, call, &plugin, &request) {
            if request.method == call::method::AUDIO_PLAY {
                refused_sound(&plugin, &answer);
            }
            self.reply(&plugin, call, answer);
        }
        if is_app_call(request.method.as_str()) || fetched {
            return;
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
        let permissions = shared
            .registry()
            .entry(plugin)
            .map(|entry| entry.manifest.permissions.clone())
            .unwrap_or_default();
        crate::permissions::check(&permissions, Capability::MessagesAttach).map_err(|denial| {
            HostReturn::Denied {
                reason: denial.reason().to_owned(),
            }
        })?;
        if named.len() > SendMessage::MAX_FILES {
            return Err(HostReturn::Error {
                message: format!("a message carries at most {} files", SendMessage::MAX_FILES),
            });
        }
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
    let held = |room: &str| shared.world.history(room, None, Some(1)).is_some();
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

/// A notification's buttons, checked: a few, each with an id and a line of
/// words, refused whole with the reason.
fn notify_buttons(notify: &NotifySend) -> Result<Vec<(String, String)>, String> {
    checked_buttons(&notify.buttons)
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
