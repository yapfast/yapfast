use super::*;

impl Session {
    pub(super) fn answer(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        call: HostCall,
    ) -> HostReturn {
        // The powerful tier's reads and writes take the registry themselves,
        // so they go before the guard below is held.
        match call.method.as_str() {
            call::method::FS_LIST
            | call::method::FS_STAT
            | call::method::FS_READ
            | call::method::FS_WRITE => return self.files_call(shared, plugin, &call),
            call::method::NET_RESPOND => return self.respond(shared, plugin, &call),
            call::method::NET_SEND | call::method::NET_CLOSE => {
                return self.socket_call(shared, plugin, &call);
            }
            call::method::UPLOADS_READ
            | call::method::UPLOADS_WRITE
            | call::method::UPLOADS_FINISH => return upload_call(shared, plugin, &call),
            call::method::HTTP_READ | call::method::MICROPHONE_READ => {
                let request: call::BodyRead = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(&call.method, error),
                };
                return match shared.read_body(plugin, &request) {
                    Ok((piece, bytes, eof)) => answered(&call::UploadPiece {
                        data_base64: call::base64::encode(&piece),
                        offset: request.offset,
                        bytes,
                        eof,
                    }),
                    Err(message) => HostReturn::Error { message },
                };
            }
            call::method::HTTP_RELEASE => {
                let body = call
                    .payload
                    .get("body")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or_default();
                return HostReturn::Ok(serde_json::Value::Bool(shared.release_body(plugin, body)));
            }
            call::method::OAUTH_LOGOUT => {
                return super::session_oauth::oauth_logout(shared, plugin, &call);
            }
            // Kept here, beside the manifest's sounds the window asks for,
            // and read from the store, so before the registry's guard below.
            call::method::SOUNDS_REPLACE | call::method::SOUNDS_CLEAR => {
                return sounds_call(shared, plugin, &call);
            }
            _ => {}
        }
        let registry = shared.registry();
        let Some(entry) = registry.entry(plugin) else {
            return HostReturn::Error {
                message: format!("{plugin} isn't installed"),
            };
        };
        let permissions = &entry.manifest.permissions;
        let storage_cap = entry.manifest.limits.storage_bytes;
        let method = call.method.as_str();
        let capability = match method {
            call::method::STORAGE_GET
            | call::method::STORAGE_SET
            | call::method::STORAGE_DELETE
            | call::method::STORAGE_LIST
            | call::method::STORAGE_CLEAR => Some(Capability::Storage),
            // A read is a capability, and it is checked here rather than by
            // the method that answers it: a plugin that declares none of these
            // gets `denied` with the capability's name in the sentence.
            call::method::ROOMS_SELECTED | call::method::ROOMS_GET | call::method::ROOMS_LIST => {
                Some(Capability::ServersRead)
            }
            call::method::MESSAGES_GET | call::method::MESSAGES_HISTORY => {
                Some(Capability::MessagesRead)
            }
            call::method::PEOPLE_GET
            | call::method::PEOPLE_MEMBER
            | call::method::PEOPLE_MEMBERS => Some(Capability::PeopleRead),
            call::method::MEDIA_GET => Some(Capability::MediaRead),
            // Who is in the call and who is talking is what people do, read
            // the way presence is: a capability the review names.
            call::method::VOICE_STATE => Some(Capability::VoiceRead),
            // A plugin's slots, notices, toasts and dialogs need no
            // capability: each is the plugin's own surface and is drawn under
            // its name, so nothing it shows can pass for Yapfast's. `ui.modify`
            // is for changing Yapfast's own interface, which says so at
            // install in the danger tone; asking it for a panel made every
            // plugin that draws one look as though it rewrote the window.
            call::method::WINDOW_SET_TITLE => Some(Capability::WindowTitle),
            _ => None,
        };
        if let Some(capability) = capability
            && let Err(denial) = crate::permissions::check(permissions, capability)
        {
            return HostReturn::Denied {
                reason: denial.reason().to_owned(),
            };
        }
        match method {
            call::method::WINDOW_SET_TITLE => {
                let request: call::WindowTitle = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                let suffix = match request.suffix.as_deref().map(str::trim) {
                    None | Some("") => None,
                    Some(words) => {
                        if words.chars().count() > call::WindowTitle::MAX_SUFFIX {
                            return HostReturn::Error {
                                message: format!(
                                    "the window's title takes at most {} characters from a plugin",
                                    call::WindowTitle::MAX_SUFFIX
                                ),
                            };
                        }
                        if let Err(why) = yapfast_plugin_api::text::check(words) {
                            return HostReturn::Error {
                                message: format!("those words can't go in the title: {why}"),
                            };
                        }
                        Some(words.to_owned())
                    }
                };
                shared.announce(Notice::WindowTitle {
                    plugin: plugin.clone(),
                    suffix,
                });
                HostReturn::Ok(serde_json::Value::Bool(true))
            }
            call::method::STORAGE_GET => {
                let request: StorageGet = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                let value = shared.store().storage_get(plugin, &request.key);
                let value = value.unwrap_or(serde_json::Value::Null);
                // A value can be as large as the plugin's whole quota, and one
                // answer is one frame: the guest is told rather than handed
                // nothing, which would read as an absent key.
                let bytes = value.to_string().len();
                if bytes > yapfast_plugin_api::frame::MAX_FRAME - 4096 {
                    return HostReturn::Error {
                        message: format!(
                            "`{}` is {} bytes, and one answer carries at most {}: \
                             keep a value under that, or split it across keys",
                            request.key,
                            bytes,
                            yapfast_plugin_api::frame::MAX_FRAME - 4096
                        ),
                    };
                }
                HostReturn::Ok(value)
            }
            call::method::STORAGE_SET => {
                let request: StorageSet = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                match shared
                    .store()
                    .storage_set(plugin, &request.key, request.value, storage_cap)
                {
                    Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                    Err(reason) => HostReturn::Denied { reason },
                }
            }
            call::method::STORAGE_DELETE => {
                let request: StorageGet = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                match shared.store().storage_delete(plugin, &request.key) {
                    Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                    Err(reason) => HostReturn::Denied { reason },
                }
            }
            call::method::STORAGE_LIST => {
                let request: StorageList = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                let keys = shared.store().storage_list(plugin, &request.prefix);
                match serde_json::to_value(keys) {
                    Ok(value) => HostReturn::Ok(value),
                    Err(error) => HostReturn::Error {
                        message: format!("could not answer `{method}`: {error}"),
                    },
                }
            }
            // PLAN.md 10.4's last storage method: everything the plugin keeps,
            // gone, its quota with it. It takes no payload.
            call::method::STORAGE_CLEAR => {
                shared.store().storage_clear(plugin);
                HostReturn::Ok(serde_json::Value::Bool(true))
            }
            call::method::SETTINGS_GET => {
                let request: StorageGet = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                let settings = shared.store().settings(plugin, &entry.manifest);
                match settings.get(&request.key) {
                    // A setting the manifest doesn't declare has no answer to
                    // give: an empty one would look like a value the person set.
                    Some(value) => HostReturn::Ok(value.clone()),
                    None => HostReturn::Error {
                        message: format!("{plugin} declares no setting named `{}`", request.key),
                    },
                }
            }
            // The settings file as it was saved, a key the manifest no longer
            // declares included; null for one never saved.
            call::method::SETTINGS_SAVED => {
                let request: StorageGet = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                let path = shared.store().settings_path(plugin);
                let saved = crate::settings::read_with_pending(&path);
                HostReturn::Ok(
                    saved
                        .as_ref()
                        .and_then(|saved| saved.get(&request.key))
                        .cloned()
                        .unwrap_or(serde_json::Value::Null),
                )
            }
            call::method::TIMERS_AFTER | call::method::TIMERS_EVERY => {
                let request: TimerRequest = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                self.set_timer(plugin, request, method == call::method::TIMERS_EVERY)
            }
            call::method::TIMERS_CANCEL => {
                let request: TimerCancel = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                let key = TimerKey {
                    plugin: plugin.clone(),
                    tag: request.tag,
                };
                HostReturn::Ok(serde_json::Value::Bool(self.timers.remove(&key).is_some()))
            }
            call::method::PLUGIN_PUBLISH => self.publish(shared, plugin, call),
            call::method::PLUGIN_SUBSCRIBE => self.subscribe(shared, plugin, call),
            call::method::OVERLAY_SET | call::method::OVERLAY_CLEAR => {
                if let Err(denial) = crate::permissions::check(permissions, Capability::Overlay) {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                // Its answer to a frame, or a change of its own: either way the
                // next frame may go.
                shared.overlay_waiting().remove(plugin);
                let layer = if method == call::method::OVERLAY_CLEAR {
                    None
                } else {
                    let layer: call::OverlaySet = match call.parse() {
                        Ok(layer) => layer,
                        Err(error) => return wrong_payload(method, error),
                    };
                    let held = shared
                        .overlay_pictures()
                        .get(plugin)
                        .cloned()
                        .unwrap_or_default();
                    if let Err(message) = overlay_problems(&layer, &entry.manifest, &held) {
                        return HostReturn::Error { message };
                    }
                    Some(layer)
                };
                shared.announce(Notice::Overlay {
                    plugin: plugin.clone(),
                    layer,
                });
                HostReturn::Ok(serde_json::Value::Bool(true))
            }
            call::method::OVERLAY_PICTURE => {
                if let Err(denial) = crate::permissions::check(permissions, Capability::Overlay) {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                let request: call::OverlayPicture = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                let bytes = match call::base64::decode(&request.bytes_base64) {
                    Some(bytes) => bytes,
                    None => {
                        return HostReturn::Error {
                            message: "`bytes_base64` isn't base64".to_owned(),
                        };
                    }
                };
                if bytes.len() > call::OverlayPicture::MAX_BYTES {
                    return HostReturn::Error {
                        message: format!(
                            "an overlay's picture is at most {} bytes",
                            call::OverlayPicture::MAX_BYTES
                        ),
                    };
                }
                if !yapfast_plugin_api::assets::AssetKind::sniff(&bytes)
                    .is_some_and(|kind| kind.is_picture())
                {
                    return HostReturn::Error {
                        message: "those bytes aren't a PNG, JPEG, GIF or WebP picture".to_owned(),
                    };
                }
                let mut held = shared.overlay_pictures();
                let pictures = held.entry(plugin.clone()).or_default();
                // A new name each time, so a window that read the last one
                // under a name reads this one fresh.
                let next = pictures
                    .last()
                    .and_then(|(name, _)| name.strip_prefix("held:")?.parse::<u64>().ok())
                    .map_or(1, |last| last + 1);
                let name = format!("held:{next}");
                pictures.push((name.clone(), Arc::from(bytes)));
                if pictures.len() > call::OverlayPicture::MAX_HELD {
                    pictures.remove(0);
                }
                HostReturn::Ok(serde_json::json!({ "image": name }))
            }
            call::method::UI_REDECORATE => {
                // What was kept of its answers goes, and the rows on screen
                // ask again: a plugin whose answer changed (a review loaded,
                // a setting of its own) has no other way to say so.
                shared.decorated().forget(plugin);
                shared.announce(Notice::Redecorate {
                    plugin: plugin.clone(),
                });
                HostReturn::Ok(serde_json::Value::Bool(true))
            }
            call::method::UI_REDECORATE_MEMBERS => {
                // Its badges stay drawn until it answers again, so the list
                // doesn't blink; the people on screen are asked again.
                shared.announce(Notice::RedecorateMembers {
                    plugin: plugin.clone(),
                });
                HostReturn::Ok(serde_json::Value::Bool(true))
            }
            call::method::UI_MARK_PLACE => match call.parse::<call::MarkPlace>() {
                Ok(request) => {
                    let actions: Vec<String> = entry
                        .manifest
                        .rail_items
                        .iter()
                        .map(|item| item.action.clone())
                        .collect();
                    self.mark_place(plugin, permissions, &actions, request)
                }
                Err(error) => wrong_payload(method, error),
            },
            call::method::UI_CLEAR_PLACES => match call.parse::<call::ClearPlaces>() {
                Ok(request) => self.clear_places(plugin, request),
                Err(error) => wrong_payload(method, error),
            },
            call::method::UI_PICKER_OPTIONS => {
                let request = match call.parse::<call::PickerOptions>() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                // How the picker behaves is `ui.modify`'s; offering emoji and
                // stickers this account can't use, for a send hook to turn
                // into links, is `messages.intercept`'s, the grant to change
                // what is sent. `{}` takes back what the plugin asked under
                // either.
                let holds = |capability| crate::permissions::check(permissions, capability);
                let denied = if request == call::PickerOptions::default() {
                    holds(Capability::UiModify)
                        .err()
                        .filter(|_| holds(Capability::MessagesIntercept).is_err())
                } else {
                    [
                        (request.modifies_ui(), Capability::UiModify),
                        (request.unlocks(), Capability::MessagesIntercept),
                    ]
                    .into_iter()
                    .filter(|(asked, _)| *asked)
                    .find_map(|(_, capability)| holds(capability).err())
                };
                if let Some(denial) = denied {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                if request == call::PickerOptions::default() {
                    return self.ask_pref(plugin, crate::prefs::Pref::Picker(None));
                }
                match super::session_more::picker_options(request) {
                    Ok(options) => self.ask_pref(plugin, crate::prefs::Pref::Picker(Some(options))),
                    Err(message) => HostReturn::Error { message },
                }
            }
            call::method::UI_MEDIA_OPTIONS => {
                if let Err(denial) = crate::permissions::check(permissions, Capability::UiModify) {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                match call.parse::<call::MediaOptions>() {
                    Ok(request) if request == call::MediaOptions::default() => {
                        self.ask_pref(plugin, crate::prefs::Pref::Media(None))
                    }
                    Ok(request) => match super::session_more::media_options(request) {
                        Ok(options) => {
                            self.ask_pref(plugin, crate::prefs::Pref::Media(Some(options)))
                        }
                        Err(message) => HostReturn::Error { message },
                    },
                    Err(error) => wrong_payload(method, error),
                }
            }
            call::method::VOICE_HIDE_VIDEO => {
                if let Err(denial) =
                    crate::permissions::check(permissions, Capability::VoiceControl)
                {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                match call.parse::<call::VoiceHideVideo>() {
                    Ok(request) => match super::session_more::hidden_video(request) {
                        Ok(hidden) => self.ask_pref(plugin, crate::prefs::Pref::HideVideo(hidden)),
                        Err(message) => HostReturn::Error { message },
                    },
                    Err(error) => wrong_payload(method, error),
                }
            }
            call::method::UI_TIME_OPTIONS => {
                if let Err(denial) = crate::permissions::check(permissions, Capability::UiModify) {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                match call.parse::<call::TimeOptions>() {
                    Ok(request) => match super::session_more::time_options(request) {
                        Ok(options) => self.ask_pref(plugin, crate::prefs::Pref::Time(options)),
                        Err(message) => HostReturn::Error { message },
                    },
                    Err(error) => wrong_payload(method, error),
                }
            }
            call::method::MESSAGES_REVEAL_SPOILERS => match call.parse::<call::RevealSpoilers>() {
                Ok(request) => self.ask_pref(
                    plugin,
                    crate::prefs::Pref::Reveal {
                        room: request.room,
                        message: request.message,
                    },
                ),
                Err(error) => wrong_payload(method, error),
            },
            call::method::UI_SET_SUGGESTIONS => match call.parse::<call::SetSuggestions>() {
                Ok(request) => match super::session_more::suggestions(request) {
                    Ok(items) => self.ask_pref(plugin, crate::prefs::Pref::Suggestions(items)),
                    Err(message) => HostReturn::Error { message },
                },
                Err(error) => wrong_payload(method, error),
            },
            call::method::IDENTITY_REFRESH => {
                let person = call
                    .payload
                    .get("person")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                shared.announce(Notice::IdentityRefresh {
                    plugin: plugin.clone(),
                    person,
                });
                HostReturn::Ok(serde_json::Value::Bool(true))
            }
            call::method::APP_NOW => HostReturn::Ok(serde_json::json!(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_millis() as u64)
            )),
            call::method::APP_VERSION | call::method::APP_LOCALE | call::method::APP_THEME_MODE => {
                answered(shared.world.app())
            }
            call::method::ACCOUNT_ME => match shared.world.me() {
                Some(me) => answered(me),
                // Nobody is signed in, which is a thing a plugin can be told
                // rather than a failure: a build without a link has no account.
                None => HostReturn::Error {
                    message: "no account is signed in".to_owned(),
                },
            },
            call::method::ROOMS_SELECTED => answered_option(shared.world.selected()),
            call::method::ROOMS_GET => match parsed::<RoomGet>(&call) {
                Ok(request) => answered_option(shared.world.room(&request.room)),
                Err(answer) => answer,
            },
            call::method::ROOMS_LIST => match parsed::<RoomsList>(&call) {
                Ok(request) => answered(shared.world.rooms(request.limit)),
                Err(answer) => answer,
            },
            call::method::MESSAGES_GET => match parsed::<MessageGet>(&call) {
                Ok(request) => match shared.world.message(&request.room, &request.message) {
                    Some(message) => answered(message),
                    None => unknown_room(&request.room, "that message"),
                },
                Err(answer) => answer,
            },
            call::method::MESSAGES_HISTORY => match parsed::<MessageHistory>(&call) {
                Ok(request) if request.after.is_some() => HostReturn::Error {
                    message: if request.before.is_some() {
                        "`messages.history` takes `before` or `after`, not both".to_owned()
                    } else {
                        "`after` pages a Discord conversation's history".to_owned()
                    },
                },
                Ok(request) => {
                    match shared.world.history(
                        &request.room,
                        request.before.as_deref(),
                        request.limit,
                    ) {
                        Some(page) => answered(page),
                        None => unknown_room(&request.room, "its history"),
                    }
                }
                Err(answer) => answer,
            },
            call::method::PEOPLE_GET => match parsed::<PeopleGet>(&call) {
                Ok(request) => answered_option(shared.world.person(&request.person)),
                Err(answer) => answer,
            },
            call::method::PEOPLE_MEMBERS => match shared.world.members() {
                Some(members) => answered(members),
                None => HostReturn::Error {
                    message: "no member list is open: `people.members` reads the open \
                              conversation's"
                        .to_owned(),
                },
            },
            call::method::PEOPLE_MEMBER => match parsed::<PeopleMember>(&call) {
                Ok(request) => match shared.world.member(&request.server, &request.person) {
                    crate::bridge::world::MemberAnswer::Open(found) => answered_option(found),
                    crate::bridge::world::MemberAnswer::NotOpen => HostReturn::Error {
                        message: format!(
                            "the members of {} aren't open: `people.member` answers for the \
                             conversation on screen",
                            request.server
                        ),
                    },
                },
                Err(answer) => answer,
            },
            call::method::UI_SET_SLOT => {
                let request: SetSlot = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                // A part's own slot is the plugin's only when its manifest
                // replaces that part, which the review listed.
                if let Some(part) = Slot::from_id(&request.slot).and_then(Slot::replaces)
                    && !entry
                        .manifest
                        .ui
                        .as_ref()
                        .is_some_and(|ui| ui.parts.replace.iter().any(|named| named == part.id()))
                {
                    return HostReturn::Denied {
                        reason: format!(
                            "`{}` draws in place of Yapfast's own, which needs `ui.modify` and \
                             the part in the manifest's `ui.parts.replace`",
                            request.slot
                        ),
                    };
                }
                self.paint_slot(shared, plugin, &entry.manifest.parts, request)
            }
            call::method::UI_MARK_ROW | call::method::UI_CLEAR_ROWS => {
                if let Err(denial) =
                    crate::permissions::check(permissions, Capability::ChannelsDecorate)
                {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                if method == call::method::UI_CLEAR_ROWS {
                    let request: call::ClearRows = match call.parse() {
                        Ok(request) => request,
                        Err(error) => return wrong_payload(method, error),
                    };
                    self.clear_rows(plugin, request.room)
                } else {
                    let request: call::MarkRow = match call.parse() {
                        Ok(request) => request,
                        Err(error) => return wrong_payload(method, error),
                    };
                    // Sorting the DM list or renaming a row changes Yapfast's
                    // own list, which the review names as an interface change.
                    if (request.order.is_some()
                        || request.name.is_some()
                        || request.colour.is_some()
                        || request.section.is_some())
                        && crate::permissions::check(permissions, Capability::UiModify).is_err()
                    {
                        return HostReturn::Denied {
                            reason: "an order, a name, a colour or a section changes Yapfast's \
                                     own list, which needs `ui.modify`"
                                .to_owned(),
                        };
                    }
                    self.mark_row(plugin, request)
                }
            }
            call::method::UI_CLEAR_SLOT => {
                let request: ClearSlot = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                self.clear_paint(plugin, &request.slot, request.person)
            }
            call::method::UI_NOTICE => {
                let request: Line = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                if request.room.is_some() || request.id.is_some() || request.toast_only() {
                    return HostReturn::Error {
                        message: "a notice takes only text and icon; room, id, title, from, \
                                  avatar, person, message, timeout_ms, sticky and key are a \
                                  toast's (ui.toast)"
                            .to_owned(),
                    };
                }
                self.paint_line(
                    plugin,
                    &entry.manifest.parts,
                    Slot::Banner,
                    &request.text,
                    request.icon.as_deref().unwrap_or_default(),
                    None,
                )
            }
            call::method::UI_TOAST => {
                let request: Line = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                // A person named is shown as Yapfast knows them: what a
                // plugin is told of them is unchanged.
                let person = request
                    .person
                    .as_deref()
                    .filter(|person| !person.is_empty())
                    .and_then(|person| shared.world.person(person));
                self.toast_or_hold(shared, plugin, &entry.manifest.parts, request, person)
            }
            call::method::UI_OPEN_DIALOG => {
                let request: OpenDialog = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                // Keeping the person out of their own window is a grant of
                // its own, red in the review.
                if request.lock
                    && let Err(denial) = crate::permissions::check(permissions, Capability::UiLock)
                {
                    return HostReturn::Denied {
                        reason: denial.reason().to_owned(),
                    };
                }
                self.paint_slot_locked(
                    shared,
                    plugin,
                    &entry.manifest.parts,
                    SetSlot {
                        slot: Slot::Dialog.id().to_owned(),
                        tree: request.tree,
                        part: None,
                        person: None,
                    },
                    request.subject,
                    request.lock,
                )
            }
            call::method::MEDIA_GET => {
                let request: MediaGet = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                // The store is the application's, and a build without one
                // answers `unsupported` rather than pretending it has no
                // pictures: the difference matters to a plugin telling the two
                // builds apart.
                let pictures = shared
                    .pictures
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                match pictures {
                    Some(pictures) => crate::media::answer(pictures.as_ref(), &request.url),
                    None => HostReturn::Unsupported,
                }
            }
            call::method::VOICE_STATE => answered_option(shared.world.voice()),
            // A plugin's own assets need no capability: they are what its
            // package carried and the review listed, and nobody else's.
            call::method::ASSETS_LIST => match shared.asset_infos(plugin) {
                Ok(infos) => answered(infos),
                Err(message) => HostReturn::Error { message },
            },
            call::method::ASSETS_GET => {
                let request: yapfast_plugin_api::call::AssetGet = match call.parse() {
                    Ok(request) => request,
                    Err(error) => return wrong_payload(method, error),
                };
                match shared.asset(plugin, &request.name) {
                    Ok((kind, bytes)) => answered(yapfast_plugin_api::call::AssetBytes {
                        name: request.name,
                        kind,
                        bytes: bytes.len() as u64,
                        bytes_base64: call::base64::encode(&bytes),
                    }),
                    Err(message) => HostReturn::Error { message },
                }
            }
            // Everything else is named in the contract so a plugin can
            // feature-detect it, and answers so rather than failing to link.
            _ => HostReturn::Unsupported,
        }
    }
}

/// `sounds.replace` and `sounds.clear`, with `sounds.replace`.
fn sounds_call(shared: &Shared, plugin: &PluginId, call: &HostCall) -> HostReturn {
    if let Err(answer) = shared.require(plugin, Capability::SoundsReplace) {
        return answer;
    }
    let done = HostReturn::Ok(serde_json::Value::Bool(true));
    if call.method == call::method::SOUNDS_CLEAR {
        return match call.parse::<call::SoundsClear>() {
            Ok(asked) => {
                shared.clear_sounds(plugin, asked.event.as_deref());
                done
            }
            Err(error) => wrong_payload(&call.method, error),
        };
    }
    match call.parse::<call::SoundsReplace>() {
        Ok(asked) => match shared.replace_sound(plugin, asked) {
            Ok(()) => done,
            Err(message) => HostReturn::Error { message },
        },
        Err(error) => wrong_payload(&call.method, error),
    }
}

/// `uploads.read`, `uploads.write` and `uploads.finish`: a file the
/// `attachment.pre_upload` chain holds, read in pieces, replaced, and let go.
/// Each needs `uploads.intercept`, which is what put the plugin in the chain,
/// and each is refused for a file that isn't this plugin's to touch.
pub(super) fn upload_call(shared: &Shared, plugin: &PluginId, call: &HostCall) -> HostReturn {
    if let Err(answer) = shared.require(plugin, Capability::UploadsIntercept) {
        return answer;
    }
    let method = call.method.as_str();
    let failed = |message: String| HostReturn::Error { message };
    match method {
        call::method::UPLOADS_READ => {
            let request: call::UploadRead = match call.parse() {
                Ok(request) => request,
                Err(error) => return wrong_payload(method, error),
            };
            match shared.uploads().read(plugin, &request) {
                Ok((piece, bytes, eof)) => answered(&call::UploadPiece {
                    data_base64: call::base64::encode(&piece),
                    offset: request.offset,
                    bytes,
                    eof,
                }),
                Err(message) => failed(message),
            }
        }
        call::method::UPLOADS_WRITE => {
            let request: call::UploadWrite = match call.parse() {
                Ok(request) => request,
                Err(error) => return wrong_payload(method, error),
            };
            let Some(bytes) = call::base64::decode(&request.data_base64) else {
                return failed("`data_base64` isn't base64".to_owned());
            };
            match shared
                .uploads()
                .write(plugin, request.upload, request.offset, &bytes)
            {
                Ok(written) => HostReturn::Ok(serde_json::json!({ "written": written })),
                Err(message) => failed(message),
            }
        }
        _ => {
            let request: call::UploadFinish = match call.parse() {
                Ok(request) => request,
                Err(error) => return wrong_payload(method, error),
            };
            let name = match request.name.as_deref().map(saved_name) {
                Some(Ok(name)) => Some(name),
                Some(Err(message)) => {
                    return failed(message.replace("`files.save` suggests", "an upload has"));
                }
                None => None,
            };
            let finished =
                shared
                    .uploads()
                    .finish(plugin, request.upload, request.send, name, request.insert);
            match finished {
                Ok(finished) => {
                    shared.announce(Notice::UploadFinished {
                        id: request.upload,
                        file: finished.file,
                        name: finished.name,
                        insert: finished.insert,
                    });
                    HostReturn::Ok(serde_json::Value::Bool(true))
                }
                Err(message) => failed(message),
            }
        }
    }
}

/// Why an overlay can't be drawn as asked: too many sprites or frames, a
/// picture that isn't one of the package's, or a size that isn't one.
fn overlay_problems(
    layer: &call::OverlaySet,
    manifest: &yapfast_plugin_api::PluginManifest,
    held: &[(String, Arc<[u8]>)],
) -> Result<(), String> {
    if layer.sprites.len() > call::OverlaySet::MAX_SPRITES {
        return Err(format!(
            "an overlay draws at most {} sprites",
            call::OverlaySet::MAX_SPRITES
        ));
    }
    if layer.fps > call::OverlaySet::MAX_FPS {
        return Err(format!(
            "an overlay is asked for at most {} frames a second, the screen's pace",
            call::OverlaySet::MAX_FPS
        ));
    }
    for sprite in &layer.sprites {
        if !manifest.assets.contains_key(&sprite.image)
            && !held.iter().any(|(name, _)| *name == sprite.image)
        {
            return Err(format!(
                "`{}` isn't one of the manifest's `assets`",
                sprite.image
            ));
        }
        let finite = [sprite.x, sprite.y]
            .into_iter()
            .chain(sprite.width)
            .chain(sprite.height)
            .chain(sprite.opacity)
            .all(f32::is_finite);
        if !finite
            || sprite.width.is_some_and(|w| w < 0.0)
            || sprite.height.is_some_and(|h| h < 0.0)
        {
            return Err(format!(
                "sprite `{}` has a place or size that isn't a number",
                sprite.id
            ));
        }
    }
    Ok(())
}
