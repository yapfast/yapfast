//! Round 14b in the application: what plugins asked of the picker, and the
//! events of what the person picked.

use super::*;

impl Application {
    /// What plugins asked of the expression picker and the suggestions.
    pub fn plugin_picker(&self) -> crate::plugins::prefs::PickerOptions {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::picker_options)
            .unwrap_or_default()
    }

    /// The person picked an emoji, a sticker or a GIF (`kind`), in the
    /// picker or the suggestions: the plugins subscribed to `expression_pick`
    /// are told what and where, which is their gesture. `inserted` says it
    /// went into the composer rather than being sent or reacted with.
    pub fn plugins_picked(
        &mut self,
        kind: &str,
        key: &str,
        name: &str,
        url: Option<&str>,
        inserted: bool,
    ) {
        if self.state.plugins.is_none() {
            return;
        }
        let room = self.state.selected.clone();
        let mut payload = serde_json::json!({
            "kind": kind,
            "id": key,
            "name": name,
            "inserted": inserted,
        });
        if let Some(url) = url {
            payload["url"] = Value::String(url.to_owned());
        }
        let event = envelope(
            EventKind::ExpressionPick,
            self.on_screen_network(),
            room,
            None,
            true,
            payload,
        );
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.observe_gesture(event);
        }
    }

    /// Whether a plugin listens for keys (`key_down` or `key_up`), which the
    /// window asks before it listens for every key itself.
    pub fn plugins_hear_keys(&self) -> bool {
        self.plugins_on()
            && self.state.plugins.as_ref().is_some_and(|plugins| {
                plugins.subscribes(EventKind::KeyDown) || plugins.subscribes(EventKind::KeyUp)
            })
    }

    /// A key went down (`down`) or came up while a Yapfast window had the
    /// keyboard: the plugins subscribed to `key_down` or `key_up` are told
    /// its `code` (the web's `KeyboardEvent.code` name), `key` (the web's
    /// `KeyboardEvent.key`, only for a key that types nothing) and whether
    /// it is the key held down repeating, as a page's listener on
    /// `document` is. Not a gesture: a key is not a click on what a plugin
    /// drew, and a send on every key would be one without the person.
    pub fn plugins_key(&mut self, down: bool, code: &str, key: Option<&str>, repeat: bool) {
        let kind = if down {
            EventKind::KeyDown
        } else {
            EventKind::KeyUp
        };
        if !self.plugins_on()
            || !self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.subscribes(kind))
        {
            return;
        }
        let event = key_envelope(kind, self.on_screen_network(), code, key, repeat);
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.observe(event);
        }
    }
}

/// A `key_down` or `key_up` as the plugins are told it: the whole window's,
/// as `document`'s listener is, so it has no room and a room filter never
/// narrows it to one conversation; `key` only for a key that types nothing,
/// and a key coming up never repeats.
pub(crate) fn key_envelope(
    kind: EventKind,
    network: yapfast_plugin_api::event::Network,
    code: &str,
    key: Option<&str>,
    repeat: bool,
) -> EventEnvelope {
    let mut payload =
        serde_json::json!({ "code": code, "repeat": repeat && kind == EventKind::KeyDown });
    if let Some(key) = key {
        payload["key"] = serde_json::Value::from(key);
    }
    envelope(kind, network, None, None, false, payload)
}

impl Application {
    /// What plugins asked of the picture viewer and the players.
    pub fn plugin_media(&self) -> crate::plugins::prefs::MediaOptions {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::media_options)
            .unwrap_or_default()
    }

    /// How links open, as plugins asked (`ui.link_options`).
    pub fn plugin_links(&self) -> crate::plugins::prefs::LinkOptions {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::link_options)
            .unwrap_or_default()
    }

    /// What running plugins say of streamer mode (`privacy.request`).
    pub fn plugin_privacy(&self) -> crate::plugins::prefs::PrivacyAsks {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::privacy_asks)
            .unwrap_or_default()
    }

    /// Streamer mode as the window last told it, or off.
    pub(in crate::application) fn plugin_privacy_state(&self) -> Value {
        self.plugin_privacy.clone().unwrap_or_else(|| {
            serde_json::json!({
                "on": false,
                "why": [],
                "surfaces": {},
                "sounds_silenced": false,
                "notifications_silenced": false,
            })
        })
    }

    /// The window worked streamer mode out (`state` as `privacy.state`
    /// answers it): kept, and when it differs from what was told last, the
    /// plugins subscribed to `privacy_change` are told. The first telling
    /// says nothing unless it's on.
    pub fn plugins_privacy(&mut self, state: Value) {
        if self.plugin_privacy.as_ref() == Some(&state) {
            return;
        }
        let quiet = self.plugin_privacy.is_none() && state["on"] != Value::Bool(true);
        self.plugin_privacy = Some(state.clone());
        if quiet
            || !self.plugins_on()
            || !self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.subscribes(EventKind::PrivacyChange))
        {
            return;
        }
        let event = envelope(
            EventKind::PrivacyChange,
            self.on_screen_network(),
            None,
            None,
            true,
            state,
        );
        self.plugins_observe(event);
    }

    /// How the account goes idle, as a plugin asked
    /// (`presence.idle_options`).
    pub fn plugin_idle_options(&self) -> Option<crate::plugins::prefs::IdleOptions> {
        self.state
            .plugin_slots
            .as_deref()
            .and_then(crate::plugins::slots::Slots::idle_options)
    }

    /// Discord's Spotify rules as the plugins change them now, told to
    /// Discord when they moved (`spotify.set_overrides`).
    pub(in crate::application) fn plugins_spotify_overrides_moved(&mut self) -> Vec<AppEffect> {
        let overrides = self
            .state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::spotify_overrides)
            .unwrap_or_default();
        self.tell_spotify_overrides(
            crate::chat::SpotifyOverrides {
                premium: overrides.premium,
                no_auto_pause: overrides.no_auto_pause,
                keep_activity_on_idle: overrides.keep_activity_on_idle,
            },
            false,
        )
    }

    /// Tells Discord again of the absence the window last reported, as the
    /// plugins' say changed.
    fn retell_discord_away(&mut self) -> Vec<AppEffect> {
        match self.state.away_told {
            Some((since, show_idle)) => self.tell_discord_away(since, show_idle),
            None => Vec::new(),
        }
    }

    /// The parts of the window plugins hide while they run
    /// (`ui.hide_parts`), over what their manifests hide, each with its
    /// plugin's id.
    pub fn plugin_hidden_parts(&self) -> Vec<(crate::plugins::ui::Part, String)> {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::hidden_parts)
            .unwrap_or_default()
    }

    /// The colours plugins lay over the theme while they run
    /// (`ui.set_colors`): token, colour and the plugin's id.
    pub fn plugin_colours(&self) -> Vec<(&'static str, u32, String)> {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::colours)
            .unwrap_or_default()
    }

    /// A message's picture opened in the viewer, or its video, sound file or
    /// voice message (`kind`) started: the plugins subscribed to
    /// `media_open` are told which, with its address and size.
    pub(in crate::application) fn plugins_media_open(
        &mut self,
        kind: &str,
        item: &str,
        index: usize,
    ) {
        if !self.plugins_on()
            || !self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.subscribes(EventKind::MediaOpen))
        {
            return;
        }
        let Some(message) = self.state.message(item) else {
            return;
        };
        let attachment = message.attachments.get(index);
        let mut payload = serde_json::json!({
            "kind": kind,
            "message": item,
            "index": index,
        });
        if let Some(attachment) = attachment {
            payload["name"] = Value::String(attachment.name.clone());
            if let Some(url) = &attachment.url {
                payload["url"] = Value::String(url.to_string());
            }
            if let Some((width, height)) = attachment.dimensions {
                payload["width"] = Value::from(width);
                payload["height"] = Value::from(height);
            }
        }
        let room = self.state.room_of(item).cloned();
        let event = envelope(
            EventKind::MediaOpen,
            self.on_screen_network(),
            room,
            None,
            true,
            payload,
        );
        self.plugins_observe(event);
    }
}

impl Application {
    /// Keeps the cameras plugins hide (`voice.hide_video`) out of the call:
    /// a hidden participant's feed is told it shows nowhere, so its video
    /// stops coming, and is taken out of the call's state, so every surface
    /// draws them as with their camera off; one shown again gets it back.
    /// `fresh` after the call's state came anew, with every camera in it;
    /// otherwise only a change of what plugins hide does anything.
    pub(in crate::application) fn plugins_hide_video(&mut self, fresh: bool) {
        let wanted = self
            .state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::hidden_video)
            .unwrap_or_default();
        if fresh {
            self.plugin_hidden_feeds.clear();
        } else if wanted == self.plugin_hidden_video {
            return;
        }
        if wanted.is_empty() && self.plugin_hidden_feeds.is_empty() {
            self.plugin_hidden_video = wanted;
            return;
        }
        let mut kept = std::mem::take(&mut self.plugin_hidden_feeds);
        for person in &mut self.state.voice.participants {
            if person.local {
                continue;
            }
            let ids = [
                person.id.as_str(),
                person.user.as_str(),
                person.person.as_str(),
            ];
            if wanted.hides(&ids) {
                if let Some(feed) = person.video.take() {
                    feed.show_at(None);
                    kept.retain(|(id, _)| *id != person.id);
                    kept.push((person.id.clone(), feed));
                }
            } else if person.video.is_none()
                && let Some(at) = kept.iter().position(|(id, _)| *id == person.id)
            {
                person.video = Some(kept.remove(at).1);
            }
        }
        // Only the feeds of people still in the call, and still hidden.
        let participants = &self.state.voice.participants;
        kept.retain(|(id, _)| participants.iter().any(|person| person.id == *id));
        self.plugin_hidden_feeds = kept;
        self.plugin_hidden_video = wanted;
    }
}

/// The source `voice.go_live` names, from what Go Live's menu would list:
/// a screen, a window or a camera by its id or a name its title contains.
/// Where the system's dialog picks (a Wayland session), a screen or a window
/// is whatever it picks.
fn share_source(
    asked: &yapfast_plugin_api::call::ShareSource,
) -> Result<crate::stream_worker::Source, String> {
    use crate::stream_worker::Source;
    let name = asked.name.as_deref().map(str::to_lowercase);
    let named = |title: &str, program: Option<&str>| {
        name.as_deref().is_none_or(|name| {
            title.to_lowercase().contains(name)
                || program.is_some_and(|program| program.to_lowercase().contains(name))
        })
    };
    let id_is = |id: &str| asked.id.as_deref().is_none_or(|wanted| wanted == id);
    if asked.kind == "camera" {
        return crate::camera::list()
            .into_iter()
            .find(|device| id_is(&device.id) && named(&device.name, None))
            .map(|device| Source::Camera(device.id))
            .ok_or_else(|| "no camera like that is here".to_owned());
    }
    if crate::stream_worker::portal_picks() {
        return Ok(Source::Screen);
    }
    let window = asked.kind == "window";
    crate::stream_worker::shareable()
        .into_iter()
        .find(|listed| match listed.source {
            Source::Display(id) if !window => id_is(&id.to_string()) && named(&listed.title, None),
            Source::Window(id) if window => {
                (asked.id.is_some() || asked.name.is_some())
                    && id_is(&id.to_string())
                    && named(&listed.title, listed.program.as_deref())
            }
            _ => false,
        })
        .map(|listed| listed.source)
        .ok_or_else(|| {
            if window {
                "no window like that is open: give its id or a name its title holds".to_owned()
            } else {
                "no screen like that is here".to_owned()
            }
        })
}

impl Application {
    /// The person started a reply in `room`: the plugins subscribed to
    /// `reply_start` hear the message it answers, its author, and the reply
    /// bar's @ as it starts, which `composer.reply_ping` may set.
    pub(in crate::application) fn plugins_reply_start(&mut self, room: &str, reply: &Compose) {
        let Compose::Reply { item, ping, .. } = reply;
        if !self.plugins_on()
            || !self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.subscribes(EventKind::ReplyStart))
        {
            return;
        }
        let Some(message) = self.state.message(item) else {
            return;
        };
        let author = crate::discord::sender_user(&message.sender).unwrap_or(&message.sender);
        let payload = serde_json::json!({
            "room": room,
            "message": item,
            "author": author,
            "author_name": message.author,
            "own": message.own,
            "ping": ping,
        });
        let network = self.on_screen_network();
        // Told to every subscriber, one that leaves out the account's own
        // messages too: the payload says whose message it answers.
        let event = envelope(
            EventKind::ReplyStart,
            network,
            Some(room.to_owned()),
            None,
            false,
            payload,
        );
        self.plugins_observe(event);
    }
}

fn not_in_a_call() -> HostReturn {
    HostReturn::Error {
        message: "this account isn't in a call".to_owned(),
    }
}

impl Application {
    /// One of round 14b's calls the application answers now; those Discord
    /// answers go by `plugins_ask`.
    pub(in crate::application) fn plugins_more_call(
        &mut self,
        plugin: &PluginId,
        call: crate::plugins::bridge::more_calls::MoreCall,
    ) -> (Vec<AppEffect>, HostReturn) {
        use crate::plugins::bridge::more_calls::MoreCall;
        let kind = |stream: bool| {
            if stream {
                crate::volume::Kind::Stream
            } else {
                crate::volume::Kind::Voice
            }
        };
        let bare = |person: &str| -> String {
            person.strip_prefix("discord:").unwrap_or(person).to_owned()
        };
        match call {
            // The person's own slider moves with it, since it reads the same
            // volume; it lasts until Yapfast closes, as a plugin's setting is
            // its own to keep.
            MoreCall::SetPersonVolume {
                person,
                stream,
                percent,
            } => {
                crate::volume::set(
                    kind(stream),
                    &bare(&person),
                    crate::volume::from_slider(f32::from(percent)),
                );
                (Vec::new(), HostReturn::Ok(Value::Bool(true)))
            }
            MoreCall::PersonVolume { person, stream } => {
                let person = bare(&person);
                let gain = crate::volume::get(kind(stream), &person);
                (
                    Vec::new(),
                    HostReturn::Ok(serde_json::json!({
                        "percent": crate::volume::to_slider(gain).round() as u16,
                        "muted": !stream && crate::volume::muted(&person),
                    })),
                )
            }
            MoreCall::Camera { on } => {
                if !self.state.voice.active() {
                    return (Vec::new(), not_in_a_call());
                }
                let effects = self.dispatch(super::super::Action::Voice(
                    crate::voice::Command::Video(on),
                ));
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            MoreCall::GoLive {
                resolution,
                fps,
                source,
                audio,
            } => {
                if !self.state.voice.active() {
                    return (Vec::new(), not_in_a_call());
                }
                // What to share, found before anything starts, so a source
                // that isn't there changes nothing.
                let mut effects = Vec::new();
                let picked = match source.as_ref().map(share_source).transpose() {
                    Ok(picked) => picked,
                    Err(message) => return (Vec::new(), HostReturn::Error { message }),
                };
                if let Some(audio) = audio.as_deref() {
                    use crate::voice::StreamAudio;
                    let audio = match (audio, &picked) {
                        ("off", _) => StreamAudio::Off,
                        ("window", Some(crate::stream_worker::Source::Window(window))) => {
                            StreamAudio::Window(*window)
                        }
                        _ => StreamAudio::All,
                    };
                    effects.extend(self.dispatch(super::super::Action::Voice(
                        crate::voice::Command::StreamAudio(audio),
                    )));
                }
                if let Some(picked) = picked {
                    crate::stream_worker::pick(picked);
                }
                use crate::voice::{Resolution, StreamQuality};
                let last = self.state.voice.quality;
                let resolution = match resolution.as_deref() {
                    Some("480") => Resolution::P480,
                    Some("720") => Resolution::P720,
                    Some("1080") => Resolution::P1080,
                    Some("1440") => Resolution::P1440,
                    Some("source") => Resolution::Source,
                    _ => last.resolution,
                };
                let quality = StreamQuality {
                    resolution,
                    fps: fps.unwrap_or(last.fps),
                    ..last
                };
                effects.extend(self.dispatch(super::super::Action::Voice(
                    crate::voice::Command::GoLive {
                        quality,
                        effective_resolution: resolution,
                    },
                )));
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            MoreCall::StopLive => {
                let effects =
                    self.dispatch(super::super::Action::Voice(crate::voice::Command::StopLive));
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            MoreCall::ComposerReplyPing(asked) => {
                // The reply being written there, in the room's composer.
                let set = match self.state.compose.get_mut(&asked.room) {
                    Some(Compose::Reply { ping, .. }) => {
                        *ping = asked.ping;
                        true
                    }
                    _ => false,
                };
                (Vec::new(), HostReturn::Ok(Value::Bool(set)))
            }
            MoreCall::UiLinkOptions(asked) => {
                // Kept with the plugin's other asks of Yapfast's surfaces,
                // which go when it stops.
                let links =
                    (asked.ask_masked.is_some()).then_some(crate::plugins::prefs::LinkOptions {
                        ask_masked: asked.ask_masked,
                    });
                if let Some(slots) = self.state.plugin_slots.as_mut() {
                    slots.apply(crate::plugins::slots::Output::Pref {
                        plugin: plugin.to_string(),
                        pref: crate::plugins::prefs::Pref::Links(links),
                    });
                }
                (Vec::new(), HostReturn::Ok(Value::Bool(true)))
            }
            // As the Decline button: only a call ringing this account.
            MoreCall::VoiceDecline(asked) => {
                let ringing = self
                    .state
                    .rooms
                    .iter()
                    .any(|room| room.id == asked.room && room.incoming);
                if !ringing {
                    return (
                        Vec::new(),
                        HostReturn::Error {
                            message: format!("no call rings this account in {}", asked.room),
                        },
                    );
                }
                let effects = self.dispatch(super::super::Action::DeclineCall(asked.room));
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            // Quiet on this device alone: the window's ringer and the
            // notification skip the room; the room still shows its call.
            MoreCall::VoiceIgnoreCall(asked) => {
                if asked.ignore {
                    self.state.plugin_quiet_calls.insert(asked.room);
                } else {
                    self.state.plugin_quiet_calls.remove(&asked.room);
                }
                (Vec::new(), HostReturn::Ok(Value::Bool(true)))
            }
            // As a click on the page's own button; Settings is the window's,
            // so it opens by an effect.
            MoreCall::UiOpenPage(asked) => {
                use super::super::{Action, DmScreen, Navigation};
                if let Some(section) = asked.settings_section() {
                    return (
                        vec![AppEffect::Plugin(Effect::OpenSettings(section.to_owned()))],
                        HostReturn::Ok(Value::Bool(true)),
                    );
                }
                let action = match asked.page.as_str() {
                    "friends" => Action::OpenDmScreen(DmScreen::Friends),
                    "requests" => Action::OpenDmScreen(DmScreen::Requests),
                    "dms" => Action::Navigate(Navigation::DirectMessages),
                    _ => Action::Navigate(Navigation::Favorites),
                };
                let effects = self.dispatch(action);
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            MoreCall::PrivacyRequest(asked) => {
                // Kept with the plugin's other asks, which go when it stops;
                // the window works streamer mode out from them as it draws.
                let ask = asked.on.map(|on| crate::plugins::prefs::PrivacyAsk {
                    on,
                    reason: asked.reason,
                });
                if let Some(slots) = self.state.plugin_slots.as_mut() {
                    slots.apply(crate::plugins::slots::Output::Pref {
                        plugin: plugin.to_string(),
                        pref: crate::plugins::prefs::Pref::Privacy(ask),
                    });
                }
                (Vec::new(), HostReturn::Ok(Value::Bool(true)))
            }
            MoreCall::PrivacyState(_) => (Vec::new(), HostReturn::Ok(self.plugin_privacy_state())),
            // The parts are checked as a manifest's `ui.parts.hide` are: a
            // closed list, and nothing protected. One wrong id refuses the
            // call, so a plugin can't hide half of what it meant to.
            MoreCall::UiHideParts(asked) => {
                use crate::plugins::ui::Part;
                let mut parts: Vec<Part> = Vec::new();
                for id in &asked.parts {
                    let part = if crate::plugins::ui::protected_part(id) {
                        Err(format!("no plugin can hide `{id}`"))
                    } else {
                        match Part::from_id(id) {
                            Some(part) if part.hideable() => Ok(part),
                            Some(_) => Err(format!("`{id}` can't be hidden")),
                            None => Err(format!(
                                "`{id}` isn't a part of the window; the parts are {}",
                                Part::ALL
                                    .iter()
                                    .filter(|part| part.hideable())
                                    .map(|part| part.id())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )),
                        }
                    };
                    match part {
                        Ok(part) if !parts.contains(&part) => parts.push(part),
                        Ok(_) => {}
                        Err(message) => return (Vec::new(), HostReturn::Error { message }),
                    }
                }
                self.plugins_set_look(plugin, crate::plugins::prefs::Pref::HiddenParts(parts))
            }
            // Colours are checked as a manifest's `ui.colors` are: Yapfast's
            // tokens, none of the locked ones, `#rgb`, `#rrggbb` or
            // `#rrggbbaa`. The window leaves out one that would make text
            // hard to read, as it does a manifest's.
            MoreCall::UiSetColors(asked) => {
                use crate::plugins::ui::{COLOURS, LOCKED_COLOURS, parse_colour};
                let mut colours: Vec<(&'static str, u32)> = Vec::new();
                for (name, value) in &asked.colors {
                    if LOCKED_COLOURS.contains(&name.as_str()) {
                        return (
                            Vec::new(),
                            HostReturn::Error {
                                message: format!(
                                    "Yapfast's warnings use `{name}`, so no plugin can set it"
                                ),
                            },
                        );
                    }
                    let Some(token) = COLOURS.into_iter().find(|token| token == name) else {
                        return (
                            Vec::new(),
                            HostReturn::Error {
                                message: format!(
                                    "Yapfast has no colour named `{name}`; ui.colors lists them"
                                ),
                            },
                        );
                    };
                    let Some(colour) = parse_colour(value) else {
                        return (
                            Vec::new(),
                            HostReturn::Error {
                                message: format!(
                                    "`{value}` for `{name}` isn't #rgb, #rrggbb or #rrggbbaa"
                                ),
                            },
                        );
                    };
                    colours.push((token, colour));
                }
                self.plugins_set_look(plugin, crate::plugins::prefs::Pref::Colours(colours))
            }
            // The person's own theme, as the window last reported it
            // ([`Action::ThemeColours`]): what a plugin derives its colours
            // from.
            MoreCall::UiColors(_) => {
                let colours: serde_json::Map<String, Value> = self
                    .state
                    .theme_colours
                    .iter()
                    .map(|(token, argb)| {
                        let [alpha, red, green, blue] = argb.to_be_bytes();
                        let text = if alpha == 0xff {
                            format!("#{red:02x}{green:02x}{blue:02x}")
                        } else {
                            format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
                        };
                        (token.clone(), Value::String(text))
                    })
                    .collect();
                (Vec::new(), HostReturn::Ok(Value::Object(colours)))
            }
            // Kept with the plugin's other asks, which go when it stops;
            // Discord hears the absence again under the new options.
            MoreCall::PresenceIdleOptions(asked) => {
                let options = (asked.after_minutes.is_some() || asked.stay).then_some(
                    crate::plugins::prefs::IdleOptions {
                        after_minutes: asked.after_minutes,
                        stay: asked.stay,
                    },
                );
                let changed = self.state.plugin_slots.as_mut().is_some_and(|slots| {
                    slots.apply(crate::plugins::slots::Output::Pref {
                        plugin: plugin.to_string(),
                        pref: crate::plugins::prefs::Pref::Idle(options),
                    })
                });
                let effects = if changed {
                    self.retell_discord_away()
                } else {
                    Vec::new()
                };
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            // The absence a plugin kept lets go: Discord hears what the
            // window last said, as if nothing kept it.
            MoreCall::PresenceWake(_) => {
                self.state.away_since = None;
                let effects = self.retell_discord_away();
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            // A plugin's tab strip and column are kept with its other asks,
            // which go when it stops; the window draws them from there.
            MoreCall::UiSetTabs(asked) => self.plugins_set_look(
                plugin,
                crate::plugins::prefs::Pref::Tabs(Some(
                    crate::plugins::prefs::TabStrip::from_call(&asked),
                )),
            ),
            MoreCall::UiClearTabs(_) => {
                self.plugins_set_look(plugin, crate::plugins::prefs::Pref::Tabs(None))
            }
            MoreCall::UiSetColumn(asked) => self.plugins_set_look(
                plugin,
                crate::plugins::prefs::Pref::Column(Some(
                    crate::plugins::prefs::SideColumn::from_call(&asked),
                )),
            ),
            MoreCall::UiClearColumn(_) => {
                self.plugins_set_look(plugin, crate::plugins::prefs::Pref::Column(None))
            }
            // The rail's folders are the window's: the ask is kept for it to
            // take once, and it tells every plugin `folder_toggle` after.
            MoreCall::UiOpenFolder(asked) => {
                if !self.state.servers.iter().any(|server| {
                    server
                        .folder
                        .as_ref()
                        .is_some_and(|folder| folder.id == asked.folder)
                }) {
                    return (
                        Vec::new(),
                        HostReturn::Error {
                            message: format!("the rail has no folder `{}`", asked.folder),
                        },
                    );
                }
                self.plugins_set_look(
                    plugin,
                    crate::plugins::prefs::Pref::FolderOpen {
                        folder: asked.folder,
                        open: asked.open,
                    },
                )
            }
            // As the soundboard's own button: a sound the call offers, not
            // while deafened or muted by the server, played here at once and
            // sent to Discord, which plays it for everyone there.
            MoreCall::VoiceSoundboardPlay(asked) => {
                let voice = &self.state.voice;
                if !voice.active() {
                    return (Vec::new(), not_in_a_call());
                }
                let refused = |message: &str| {
                    (
                        Vec::new(),
                        HostReturn::Error {
                            message: message.to_owned(),
                        },
                    )
                };
                if voice.deafened {
                    return refused("the soundboard doesn't play while you're deafened");
                }
                if voice
                    .participants
                    .iter()
                    .any(|person| person.local && (person.server_muted || person.speaking_blocked))
                {
                    return refused("the soundboard doesn't play while the server mutes you");
                }
                let Some(groups) = voice.soundboard.as_deref() else {
                    return refused("this call has no soundboard you may use");
                };
                let offered = groups.iter().flat_map(|group| &group.sounds).find(|sound| {
                    sound.id == asked.sound
                        && asked
                            .server
                            .as_ref()
                            .is_none_or(|server| sound.guild.as_ref() == Some(server))
                });
                if offered.is_none() {
                    return (
                        Vec::new(),
                        HostReturn::Error {
                            message: format!(
                                "the soundboard doesn't offer sound {} in this call",
                                asked.sound
                            ),
                        },
                    );
                }
                let effects = self.dispatch(super::super::Action::Voice(
                    crate::voice::Command::Soundboard(asked.sound),
                ));
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            // Played by the window as its own sounds are, so the person's
            // sound set, the theme's and a plugin's replacements all hold.
            MoreCall::AudioPlayBuiltin(asked) => {
                let Some(sound) = crate::sounds::Sound::ALL
                    .into_iter()
                    .find(|sound| crate::sounds::event_name(*sound) == asked.sound)
                else {
                    return (
                        Vec::new(),
                        HostReturn::Error {
                            message: format!("`{}` isn't one of Yapfast's sounds", asked.sound),
                        },
                    );
                };
                let share = crate::sounds::gain(asked.volume.unwrap_or(100));
                self.state.plugin_playing = Some(super::PlayingShown {
                    plugin: plugin.clone(),
                    name: self.plugin_name(plugin),
                    at: crate::clock::now_ms(),
                });
                (
                    vec![
                        AppEffect::SoundAt(sound, share),
                        AppEffect::Plugin(super::Effect::Slots),
                    ],
                    HostReturn::Ok(Value::Bool(true)),
                )
            }
            // Typing moves between the two composers in the window, which
            // takes the ask once; nothing moves while no split shows.
            MoreCall::UiFocusBeside(asked) => {
                if !self.state.aside.as_ref().is_some_and(|aside| aside.split) {
                    return (
                        Vec::new(),
                        HostReturn::Error {
                            message: "no room shows in split view".to_owned(),
                        },
                    );
                }
                self.plugins_set_look(plugin, crate::plugins::prefs::Pref::FocusBeside(asked.to))
            }
            MoreCall::UiMarkBeside(asked) => {
                self.plugins_set_look(plugin, crate::plugins::prefs::Pref::BesideDot(asked.dot))
            }
            // The owner's defaults fill what the plugin left out. A pane the
            // theme keeps (as the window last reported its layout) is named
            // in the answer; the ask is kept, so it folds once the theme
            // lets it.
            MoreCall::UiFoldPanes(asked) => {
                use yapfast_plugin_api::call::PaneFoldAsk;
                let fold = |ask: Option<PaneFoldAsk>, width: u32| {
                    ask.map(|ask| {
                        let sliver = ask.sliver.unwrap_or_default();
                        crate::plugins::prefs::Fold {
                            width: ask.width.unwrap_or(width) as f32,
                            open_ms: ask.open_ms.unwrap_or(PaneFoldAsk::DEFAULT_OPEN_MS),
                            close_ms: ask.close_ms.unwrap_or(PaneFoldAsk::DEFAULT_CLOSE_MS),
                            over: ask.over.unwrap_or(true),
                            shadow: ask.shadow.unwrap_or(true),
                            animate_ms: ask.animate_ms.unwrap_or(PaneFoldAsk::DEFAULT_ANIMATE_MS),
                            unread: sliver.unread.unwrap_or(true),
                            voice: sliver.voice.unwrap_or(true),
                            server_icon: sliver.server_icon.unwrap_or(true),
                            pin_button: ask.pin_button.unwrap_or(true),
                            pinned: ask.pinned.unwrap_or(false),
                        }
                    })
                };
                let asked_panes: Vec<&str> = [
                    ("sidebar", asked.sidebar.is_some()),
                    ("members", asked.members.is_some()),
                ]
                .into_iter()
                .filter_map(|(pane, asked)| asked.then_some(pane))
                .collect();
                let refused: serde_json::Map<String, Value> = self
                    .state
                    .fixed_panes
                    .iter()
                    .filter(|(pane, _)| asked_panes.contains(&pane.as_str()))
                    .map(|(pane, why)| (pane.clone(), Value::String(why.clone())))
                    .collect();
                let (effects, answer) = self.plugins_set_look(
                    plugin,
                    crate::plugins::prefs::Pref::Folds {
                        sidebar: fold(asked.sidebar, PaneFoldAsk::SIDEBAR_WIDTH),
                        members: fold(asked.members, PaneFoldAsk::MEMBERS_WIDTH),
                    },
                );
                if refused.is_empty() {
                    (effects, answer)
                } else {
                    (
                        effects,
                        HostReturn::Ok(serde_json::json!({ "refused": refused })),
                    )
                }
            }
            // A pin is the window's: it takes the ask once, and tells
            // `pane_fold` after.
            MoreCall::UiPinPane(asked) => {
                use crate::plugins::prefs::FoldPane;
                let Some(pane) = FoldPane::from_id(&asked.pane) else {
                    return (
                        Vec::new(),
                        HostReturn::Error {
                            message: format!("no pane `{}`", asked.pane),
                        },
                    );
                };
                if self
                    .state
                    .plugin_slots
                    .as_deref()
                    .and_then(|slots| slots.fold(pane))
                    .is_none()
                {
                    return (
                        Vec::new(),
                        HostReturn::Error {
                            message: format!("no plugin folds `{}`", asked.pane),
                        },
                    );
                }
                self.plugins_set_look(
                    plugin,
                    crate::plugins::prefs::Pref::PinPane {
                        pane,
                        pinned: asked.pinned,
                    },
                )
            }
            // Kept with the plugin's other asks, which go when it stops;
            // Discord hears every plugin's switches together.
            MoreCall::SpotifySetOverrides(asked) => {
                let overrides = crate::plugins::prefs::SpotifyOverrides {
                    premium: asked.premium,
                    no_auto_pause: asked.no_auto_pause,
                    keep_activity_on_idle: asked.keep_activity_on_idle,
                };
                let any = overrides != crate::plugins::prefs::SpotifyOverrides::default();
                if let Some(slots) = self.state.plugin_slots.as_mut() {
                    slots.apply(crate::plugins::slots::Output::Pref {
                        plugin: plugin.to_string(),
                        pref: crate::plugins::prefs::Pref::Spotify(any.then_some(overrides)),
                    });
                }
                let effects = self.plugins_spotify_overrides_moved();
                (effects, HostReturn::Ok(Value::Bool(true)))
            }
            _ => (
                Vec::new(),
                HostReturn::Error {
                    message: "this call is answered by Discord, later".to_owned(),
                },
            ),
        }
    }
}

impl Application {
    /// Keeps a plugin's ask about the window's look (its hidden parts, its
    /// colours) with its other asks, which go when it stops, and has the
    /// window build its overrides again when the ask changed anything.
    fn plugins_set_look(
        &mut self,
        plugin: &PluginId,
        pref: crate::plugins::prefs::Pref,
    ) -> (Vec<AppEffect>, HostReturn) {
        let changed = self.state.plugin_slots.as_mut().is_some_and(|slots| {
            slots.apply(crate::plugins::slots::Output::Pref {
                plugin: plugin.to_string(),
                pref,
            })
        });
        let effects = if changed {
            vec![AppEffect::Plugin(Effect::Interface)]
        } else {
            Vec::new()
        };
        (effects, HostReturn::Ok(Value::Bool(true)))
    }

    /// Whether a plugin gates notifications (`notification_pre_show`).
    pub(in crate::application) fn plugins_gate_notifications(&self) -> bool {
        self.plugins_on()
            && self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.gates_notifications())
    }

    /// Holds a notification while the plugins that gate them answer; it
    /// shows as Yapfast would when none is asked.
    pub(in crate::application) fn plugins_hold_alert(
        &mut self,
        notification: crate::chat::Notification,
    ) -> Vec<AppEffect> {
        let dnd = self.state.do_not_disturb();
        let direct = self
            .state
            .rooms
            .iter()
            .find(|room| room.id == notification.room)
            .is_some_and(|room| room.direct);
        let pending = yapfast_plugin_api::hook::NotificationPending {
            room: notification.room.clone(),
            message: notification.message.clone(),
            author: notification.author_id.clone(),
            author_name: notification.author.clone(),
            title: String::new(),
            body: notification.body.clone(),
            mention: notification.mention,
            direct,
            dnd,
            status: self.state.discord_presence.clone().unwrap_or_default(),
            silent: notification.silent,
            reply_author: notification.reply_author_id.clone(),
            reply_author_name: notification.reply_author.clone(),
            avatar: true,
            show: !dnd,
            quiet: false,
            volume: None,
            buttons: Vec::new(),
        };
        let alert = self.alert(notification);
        let pending = yapfast_plugin_api::hook::NotificationPending {
            title: alert.title.clone(),
            ..pending
        };
        let held = self
            .state
            .plugins
            .as_mut()
            .and_then(|plugins| plugins.notification(pending));
        match held {
            Some(id) => {
                if let Some(plugins) = self.state.plugins.as_mut() {
                    // A notification nobody answers goes when the chain's
                    // deadline does; these are only a few at a time.
                    if plugins.held_alerts.len() >= 64 {
                        plugins.held_alerts.remove(0);
                    }
                    plugins.held_alerts.push((id, alert, dnd));
                }
                Vec::new()
            }
            None if dnd => Vec::new(),
            None => vec![AppEffect::Notify(alert)],
        }
    }

    /// Holds the person's leave of the call while the plugins with
    /// `voice_pre_leave` answer, which [`MoreNotice::VoiceLeave`] ends; `None`
    /// when no plugin is asked, and the call closes now.
    ///
    /// [`MoreNotice::VoiceLeave`]: crate::plugins::bridge::more_calls::MoreNotice::VoiceLeave
    pub(in crate::application) fn plugins_hold_leave(&mut self) -> Option<Vec<AppEffect>> {
        if !self.state.voice.active() {
            return None;
        }
        let room = self.state.voice.room.clone()?;
        let plugins = self.state.plugins.as_mut()?;
        // A second click while they answer is the same leave.
        if plugins.held_leave.is_some() {
            return Some(Vec::new());
        }
        let id = plugins.voice_leaving(&room)?;
        plugins.held_leave = Some(id);
        Some(Vec::new())
    }

    /// One of round 14b's notices from the bridge.
    pub(in crate::application) fn plugins_more_notice(
        &mut self,
        notice: crate::plugins::bridge::more_calls::MoreNotice,
    ) -> Vec<AppEffect> {
        use crate::plugins::bridge::more_calls::{MoreNotice, Shown, ToastShown};
        use yapfast_plugin_api::hook::NotificationPending;
        match notice {
            MoreNotice::Activity { id, activities } => {
                self.plugins_activities_answered(id, activities)
            }
            // The plugins had their say, or ran out of time: the call
            // closes, unless it already ended some other way.
            MoreNotice::VoiceLeave { id } => {
                let held = self
                    .state
                    .plugins
                    .as_mut()
                    .and_then(|plugins| plugins.held_leave.take_if(|held| *held == id));
                if held.is_none() || !self.state.voice.active() {
                    return Vec::new();
                }
                self.voice_command(crate::voice::Command::Leave)
            }
            MoreNotice::Toast { id, shown } => {
                let Some(plugins) = self.state.plugins.as_mut() else {
                    return Vec::new();
                };
                let Some(place) = plugins.held_toasts.iter().position(|(held, _)| *held == id)
                else {
                    return Vec::new();
                };
                let (_, mut alert) = plugins.held_toasts.remove(place);
                match shown {
                    ToastShown::AsIs => vec![AppEffect::Notify(alert)],
                    ToastShown::Dropped => Vec::new(),
                    ToastShown::Changed(changed) if !changed.show => Vec::new(),
                    // The words as the gating plugin answered them, within
                    // what a notification holds.
                    ToastShown::Changed(changed) => {
                        let words = |text: &str, most: usize| -> String {
                            text.trim().chars().take(most).collect()
                        };
                        alert.title = words(&changed.title, NotificationPending::MAX_TITLE);
                        alert.body = words(&changed.text, NotificationPending::MAX_BODY);
                        vec![AppEffect::Notify(alert)]
                    }
                }
            }
            MoreNotice::Notification { id, shown } => {
                let Some(plugins) = self.state.plugins.as_mut() else {
                    return Vec::new();
                };
                let Some(place) = plugins
                    .held_alerts
                    .iter()
                    .position(|(held, ..)| *held == id)
                else {
                    return Vec::new();
                };
                let (_, mut alert, dnd) = plugins.held_alerts.remove(place);
                // A plugin's buttons after Open: their presses are its own,
                // and a click on the notification opens its room as
                // Yapfast's own does.
                let shown = match shown {
                    Shown::Buttons(changed, plugin, buttons) => {
                        alert.plugin = Some(crate::chat::PluginAlert {
                            plugin,
                            click: true,
                            id: String::new(),
                            room: Some(alert.room.clone()),
                            buttons,
                            own: true,
                        });
                        Shown::Changed(changed)
                    }
                    shown => shown,
                };
                match shown {
                    Shown::AsIs if dnd => Vec::new(),
                    Shown::AsIs => vec![AppEffect::Notify(alert)],
                    Shown::Dropped => Vec::new(),
                    Shown::Buttons(..) => Vec::new(),
                    Shown::Changed(changed) if !changed.show => Vec::new(),
                    // The words as the plugin answered them, an empty one
                    // blank (a plugin that hides who wrote it says nothing
                    // in the title); the picture only while it keeps it.
                    Shown::Changed(changed) => {
                        let words = |text: &str, most: usize| -> String {
                            text.trim().chars().take(most).collect()
                        };
                        alert.title = words(&changed.title, NotificationPending::MAX_TITLE);
                        alert.body = words(&changed.body, NotificationPending::MAX_BODY);
                        if !changed.avatar {
                            alert.picture = None;
                        }
                        alert.quiet = changed.quiet;
                        alert.volume = changed.volume.map(|volume| volume.min(100));
                        vec![AppEffect::Notify(alert)]
                    }
                }
            }
        }
    }
}

impl Application {
    /// Whether a plugin listens for clicks on messages, which the timeline
    /// asks before it listens for them itself.
    pub fn plugins_hear_clicks(&self) -> bool {
        self.plugins_on()
            && self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.subscribes(EventKind::MessageClick))
    }

    /// The person clicked (`clicks` 1) or double-clicked (2) a message with
    /// these keys held: the plugins subscribed to `message_click` are told,
    /// and it is their gesture.
    pub fn plugins_message_click(&mut self, item: &str, clicks: u8, keys: [bool; 4]) {
        if !self.plugins_hear_clicks() {
            return;
        }
        let Some(message) = self.state.message(item) else {
            return;
        };
        let own = message.own;
        let [ctrl, shift, alt, meta] = keys;
        let payload = serde_json::json!({
            "message": item,
            "clicks": clicks,
            "own": own,
            "ctrl": ctrl,
            "shift": shift,
            "alt": alt,
            "meta": meta,
        });
        let room = self.state.room_of(item).cloned();
        let event = envelope(
            EventKind::MessageClick,
            self.on_screen_network(),
            room,
            None,
            true,
            payload,
        );
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.observe_gesture(event);
        }
    }
}

impl Application {
    /// The Discord session is about to publish `activities`: the plugins'
    /// `activity_pre_publish` chain is asked, or the session told at once to
    /// publish them as they are.
    pub(in crate::application) fn plugins_activities(
        &mut self,
        id: u64,
        activities: Value,
    ) -> Vec<AppEffect> {
        let as_is = |id: u64| {
            vec![AppEffect::Backend(Command::Discord(
                crate::chat::DiscordCommand::PluginPresence {
                    id,
                    activities: None,
                },
            ))]
        };
        if !self.plugins_on() {
            return as_is(id);
        }
        let Some(plugins) = self.state.plugins.as_mut() else {
            return as_is(id);
        };
        match plugins.activities(activities.clone()) {
            Some(held) => {
                if plugins.held_presence.len() >= 16 {
                    plugins.held_presence.remove(0);
                }
                plugins.held_presence.push((held, id, activities));
                Vec::new()
            }
            None => as_is(id),
        }
    }

    /// The chain's answer about held activities, for the session.
    fn plugins_activities_answered(
        &mut self,
        held: u64,
        activities: Option<Value>,
    ) -> Vec<AppEffect> {
        let Some(plugins) = self.state.plugins.as_mut() else {
            return Vec::new();
        };
        let Some(place) = plugins
            .held_presence
            .iter()
            .position(|(chain, ..)| *chain == held)
        else {
            return Vec::new();
        };
        let (_, id, before) = plugins.held_presence.remove(place);
        // The custom status is the person's own, never a plugin's to take:
        // it stays first whatever the chain left.
        let activities = activities.map(|answer| {
            let custom = before
                .as_array()
                .into_iter()
                .flatten()
                .filter(|activity| activity["type"].as_u64() == Some(4))
                .cloned();
            let theirs = answer
                .as_array()
                .into_iter()
                .flatten()
                .filter(|activity| activity.is_object() && activity["type"].as_u64() != Some(4))
                .take(10)
                .cloned();
            Value::Array(custom.chain(theirs).collect())
        });
        vec![AppEffect::Backend(Command::Discord(
            crate::chat::DiscordCommand::PluginPresence { id, activities },
        ))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::bridge::more_calls::MoreCall;
    use crate::plugins::state::AppCall;

    /// A plugin sets how loud someone sounds on the slider's own scale, and
    /// reads it back as the slider shows it.
    #[test]
    fn a_plugin_sets_and_reads_a_persons_volume() {
        let mut app = Application::default();
        let plugin = PluginId::parse("dev.local.volume").expect("an id");
        let (_, answer) = app.plugins_call(
            &plugin,
            AppCall::More(MoreCall::SetPersonVolume {
                person: "discord:r14b-volume".into(),
                stream: false,
                percent: 250,
            }),
        );
        assert_eq!(answer, HostReturn::Ok(Value::Bool(true)));
        let (_, answer) = app.plugins_call(
            &plugin,
            AppCall::More(MoreCall::PersonVolume {
                person: "r14b-volume".into(),
                stream: false,
            }),
        );
        assert_eq!(
            answer,
            HostReturn::Ok(serde_json::json!({ "percent": 250, "muted": false }))
        );
        crate::volume::set(crate::volume::Kind::Voice, "r14b-volume", 1.0);
    }

    /// `composer.reply_ping` sets the reply bar's @ of the reply being
    /// written in a room, and says so; with no reply there, it says not.
    #[test]
    fn a_plugin_sets_the_reply_bars_at() {
        let mut app = Application::default();
        let plugin = PluginId::parse("dev.local.replies").expect("an id");
        let ask = |app: &mut Application, ping: bool| {
            app.plugins_call(
                &plugin,
                AppCall::More(MoreCall::ComposerReplyPing(
                    yapfast_plugin_api::call::ComposerReplyPing {
                        room: "room".into(),
                        ping,
                    },
                )),
            )
            .1
        };
        assert_eq!(ask(&mut app, false), HostReturn::Ok(Value::Bool(false)));
        app.state.compose.insert(
            "room".into(),
            Compose::Reply {
                item: "d:1".into(),
                author: "Ann".into(),
                body: "hi".into(),
                emoji: Vec::new(),
                ping: true,
            },
        );
        assert_eq!(ask(&mut app, false), HostReturn::Ok(Value::Bool(true)));
        assert!(matches!(
            app.state.compose.get("room"),
            Some(Compose::Reply { ping: false, .. })
        ));
    }

    /// A reply's draft says whether it pings, and the chain's answer turns
    /// the reply bar's switch the way it says.
    #[test]
    fn a_chain_decides_whether_a_reply_pings() {
        let mut app = Application::default();
        app.state.compose.insert(
            "room".into(),
            Compose::Reply {
                item: "d:1".into(),
                author: "Ann".into(),
                body: "hi".into(),
                emoji: Vec::new(),
                ping: true,
            },
        );
        let draft = app.plugins_draft("room");
        assert_eq!(draft.reply_ping, Some(true));
        let quiet = Draft {
            reply_ping: Some(false),
            ..draft
        };
        app.plugins_reply_ping("room", &quiet);
        assert!(matches!(
            app.state.compose.get("room"),
            Some(Compose::Reply { ping: false, .. })
        ));
    }

    /// The camera and the screen share are the call's: out of one, a plugin
    /// is told so and nothing turns on.
    #[test]
    fn the_camera_and_a_share_need_a_call() {
        let mut app = Application::default();
        let plugin = PluginId::parse("dev.local.camera").expect("an id");
        for call in [
            MoreCall::Camera { on: true },
            MoreCall::GoLive {
                resolution: Some("720".into()),
                fps: Some(120),
                source: None,
                audio: None,
            },
        ] {
            let (effects, answer) = app.plugins_call(&plugin, AppCall::More(call));
            assert!(effects.is_empty());
            assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
        }
    }

    /// A share of a source that isn't there starts nothing and says so,
    /// and changes no sound: what to share is found first.
    #[test]
    fn a_share_of_a_source_that_isnt_there_starts_nothing() {
        let mut app = Application::default();
        app.state.voice.phase = crate::voice::Phase::Connected;
        app.state.voice.room = Some("discord:1:2".into());
        assert!(app.state.voice.active());
        let plugin = PluginId::parse("dev.local.camera").expect("an id");
        let call = MoreCall::GoLive {
            resolution: None,
            fps: None,
            source: Some(yapfast_plugin_api::call::ShareSource {
                kind: "camera".into(),
                id: None,
                name: Some("no camera is ever called this".into()),
            }),
            audio: Some("off".into()),
        };
        let (effects, answer) = app.plugins_call(&plugin, AppCall::More(call));
        assert!(effects.is_empty());
        assert!(
            matches!(&answer, HostReturn::Error { message } if message.contains("camera")),
            "{answer:?}"
        );
    }
}
