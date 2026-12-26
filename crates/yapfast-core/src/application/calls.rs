//! Joining and switching calls, and answering them, and the sounds they make.

use super::*;
use crate::sounds::Sound;

/// The sound a change in the call makes: this account joining it, leaving it
/// or moved to another, or, while it's there, someone else connecting or
/// going, a stream starting or stopping, or this account's camera. People
/// arriving together make one sound. Reconnecting makes none, and nor do
/// those a DM call is still ringing, until they answer.
pub(super) fn call_sounds(before: &voice::State, after: &voice::State) -> Vec<Effect> {
    let here = |state: &voice::State| matches!(state.phase, Phase::Connected | Phase::Reconnecting);
    let others = |state: &voice::State| -> HashSet<String> {
        state
            .participants
            .iter()
            .filter(|person| !person.local && person.connected)
            .map(|person| person.id.clone())
            .collect()
    };
    let sound = if here(before) && here(after) && before.room != after.room {
        Some(Sound::Moved)
    } else if after.phase == Phase::Connected && !here(before) {
        Some(Sound::Join)
    } else if here(before) && !here(after) {
        Some(Sound::Disconnect)
    } else if before.phase == Phase::Connected && after.phase == Phase::Connected {
        let (before, after) = (others(before), others(after));
        if !after.is_subset(&before) {
            Some(Sound::Join)
        } else if !before.is_subset(&after) {
            Some(Sound::Leave)
        } else {
            None
        }
    } else {
        None
    }
    .or_else(|| stream_sound(before, after))
    .or_else(|| camera_sound(before, after))
    .or_else(|| viewer_sound(before, after));
    sound.map(Effect::Sound).into_iter().collect()
}

/// This account's camera coming on or going off while it stays in a call.
fn camera_sound(before: &voice::State, after: &voice::State) -> Option<Sound> {
    let filming = |state: &voice::State| state.camera_phase == voice::CameraPhase::On;
    let here = before.phase == Phase::Connected && after.phase == Phase::Connected;
    match (filming(before), filming(after)) {
        (false, true) if here => Some(Sound::CameraOn),
        (true, false) if here => Some(Sound::CameraOff),
        _ => None,
    }
}

/// Someone already in the call, this account included, going live or ending
/// their stream.
/// Those streaming as this account arrives, or as they arrive, make only the
/// sound of joining, and those leaving mid-stream the sound of leaving, which
/// come first.
fn stream_sound(before: &voice::State, after: &voice::State) -> Option<Sound> {
    if before.phase != Phase::Connected
        || after.phase != Phase::Connected
        || before.room != after.room
    {
        return None;
    }
    // This account's own, as none, once others can watch.
    fn streaming(state: &voice::State) -> HashSet<Option<&str>> {
        let mine = state
            .sharing
            .as_ref()
            .is_some_and(|sharing| sharing.phase == voice::SharePhase::Live);
        state
            .participants
            .iter()
            .filter(|person| !person.local && person.connected && person.streaming)
            .map(|person| Some(person.id.as_str()))
            .chain(mine.then_some(None))
            .collect()
    }
    let (before, after) = (streaming(before), streaming(after));
    if !after.is_subset(&before) {
        Some(Sound::StreamStart)
    } else if !before.is_subset(&after) {
        Some(Sound::StreamStop)
    } else {
        None
    }
}

/// Someone else starting or stopping watching this account's stream, or the
/// one it watches, while that stream goes on.
fn viewer_sound(before: &voice::State, after: &voice::State) -> Option<Sound> {
    let me = after
        .participants
        .iter()
        .find(|person| person.local)
        .map(|person| person.id.as_str());
    // Each viewer by the stream they watch: this account's, as none, or the
    // streamer's id.
    let viewers = |state: &voice::State| -> HashSet<(Option<String>, String)> {
        let mine = state
            .sharing
            .iter()
            .flat_map(|sharing| sharing.viewers.iter().map(|viewer| (None, viewer)));
        let watched = state.watching.iter().flat_map(|watching| {
            watching
                .viewers
                .iter()
                .map(|viewer| (Some(watching.user.clone()), viewer))
        });
        mine.chain(watched)
            .filter(|(_, viewer)| Some(viewer.as_str()) != me)
            .map(|(stream, viewer)| (stream, viewer.clone()))
            .collect()
    };
    let streams = |state: &voice::State| -> HashSet<Option<String>> {
        let mine = state.sharing.as_ref().map(|_| None);
        let watched = state
            .watching
            .iter()
            .map(|watching| Some(watching.user.clone()));
        mine.into_iter().chain(watched).collect()
    };
    let lasting = streams(before);
    let lasting: HashSet<_> = lasting.intersection(&streams(after)).cloned().collect();
    let (before, after) = (viewers(before), viewers(after));
    let changed = |from: &HashSet<(Option<String>, String)>, to: &HashSet<_>| {
        from.difference(to)
            .any(|(stream, _)| lasting.contains(stream))
    };
    if changed(&after, &before) {
        Some(Sound::ViewerJoin)
    } else if changed(&before, &after) {
        Some(Sound::ViewerLeave)
    } else {
        None
    }
}

impl Application {
    pub(super) fn request_join_voice(&mut self, id: String) -> Vec<Effect> {
        if !self.state.can_join_voice(&id) {
            return vec![];
        }
        self.state.pending_camera = None;
        self.state.pending_ring = None;
        self.join_or_switch(id)
    }

    /// Starts a room's call ringing only `recipients`, as the group DM's
    /// call button's menu asks; none rings nobody.
    pub(super) fn request_join_voice_ringing(
        &mut self,
        id: String,
        recipients: Vec<String>,
    ) -> Vec<Effect> {
        if !self.state.can_join_voice(&id) {
            return vec![];
        }
        self.state.pending_camera = None;
        self.state.pending_ring = Some(recipients);
        self.join_or_switch(id)
    }

    fn join_or_switch(&mut self, id: String) -> Vec<Effect> {
        if self.state.voice.active() {
            if self.state.voice.room.as_ref() != Some(&id) {
                self.state.switch_voice = Some(id);
            }
            vec![]
        } else {
            let mut effects = vec![];
            if let Some(recipients) = self.state.pending_ring.take() {
                effects.extend(self.voice_command(voice::Command::Ring(Some(recipients))));
            }
            effects.extend(self.voice_command(voice::Command::Join(id)));
            effects
        }
    }

    /// Joins a room's call and, once it is connected, turns the camera on,
    /// as Discord's video call button does; in a call already, only the
    /// camera goes on.
    pub(super) fn request_video_call(&mut self, id: String) -> Vec<Effect> {
        if !self.state.can_join_voice(&id) {
            return vec![];
        }
        if self.state.voice.active() && self.state.voice.room.as_ref() == Some(&id) {
            if self.state.voice.camera_phase == voice::CameraPhase::Off {
                return self.voice_command(voice::Command::Video(true));
            }
            return vec![];
        }
        self.state.pending_camera = Some(id.clone());
        self.state.pending_ring = None;
        self.join_or_switch(id)
    }

    /// Rings `recipients` in the DM or group DM call this account is in, or
    /// everyone not in it when none are named.
    pub(super) fn ring_call(
        &mut self,
        room: String,
        recipients: Option<Vec<String>>,
    ) -> Vec<Effect> {
        if !self.in_dm_call(&room) {
            return vec![];
        }
        self.voice_command(voice::Command::Ring(recipients))
    }

    /// Stops ringing `recipients` in the DM or group DM call this account is in.
    pub(super) fn stop_ringing_call(
        &mut self,
        room: String,
        recipients: Vec<String>,
    ) -> Vec<Effect> {
        if !self.in_dm_call(&room) || recipients.is_empty() {
            return vec![];
        }
        self.voice_command(voice::Command::StopRinging(recipients))
    }

    /// Whether this account is in `room`'s call, a Discord DM or group DM
    /// where ringing rings the others.
    fn in_dm_call(&self, room: &str) -> bool {
        let voice = &self.state.voice;
        voice.active()
            && voice.room.as_deref() == Some(room)
            && self.state.rooms.iter().any(|known| {
                known.id == room && known.direct && known.capabilities.dm_calls && !known.request
            })
    }

    /// Turns the camera on for the call [`AppState::pending_camera`] waits
    /// for, once it connects.
    pub(super) fn film_when_connected(&mut self) -> Vec<Effect> {
        let voice = &self.state.voice;
        let ready = self.state.pending_camera.as_ref().is_some_and(|room| {
            voice.phase == Phase::Connected && voice.room.as_ref() == Some(room)
        });
        if ready {
            self.state.pending_camera = None;
            return self.voice_command(voice::Command::Video(true));
        }
        vec![]
    }

    pub(super) fn accept_call(&mut self, id: String) -> Vec<Effect> {
        if !self.state.can_join_voice(&id) {
            return vec![];
        }
        // What's on screen stays, as in Discord's client: the call shows in
        // the voice dock, and the DM opens from there or from its row.
        let mut effects = vec![];
        if self.state.voice.room.as_ref() != Some(&id) || !self.state.voice.active() {
            if self.state.voice.active() {
                effects.extend(self.voice_command(voice::Command::Leave));
            }
            effects.extend(self.voice_command(voice::Command::Join(id)));
        }
        effects
    }

    pub(super) fn confirm_voice_switch(&mut self) -> Vec<Effect> {
        let Some(id) = self.state.switch_voice.take() else {
            return vec![];
        };
        // Leaving clears both requests. Keep the camera request only for
        // the call the user confirms they want to join.
        let camera = self.state.pending_camera.take().filter(|room| room == &id);
        let ring = self.state.pending_ring.take();
        if !self.state.can_join_voice(&id) {
            self.state.pending_watch = None;
            return vec![];
        }
        let watch = self.state.pending_watch.take();
        let mut effects = if self.state.voice.active() {
            self.voice_command(voice::Command::Leave)
        } else {
            vec![]
        };
        self.state.pending_watch = watch;
        self.state.pending_camera = camera;
        if let Some(recipients) = ring {
            effects.extend(self.voice_command(voice::Command::Ring(Some(recipients))));
        }
        effects.extend(self.voice_command(voice::Command::Join(id)));
        effects.extend(self.watch_when_connected());
        effects.extend(self.film_when_connected());
        effects
    }

    /// Someone in a voice channel's list was clicked: shows the channel,
    /// and watches them if they share their screen. Watching from outside
    /// the call joins it once asked, as [`AppState::switch_voice`] does, and
    /// [`Self::watch_when_connected`] then watches.
    pub(super) fn show_voice_person(&mut self, room: String, user: String) -> Vec<Effect> {
        let voice = &self.state.voice;
        let here = voice.active() && voice.room.as_ref() == Some(&room);
        let call = voice
            .participants
            .iter()
            .find(|person| here && person.id == user);
        let listed = self
            .state
            .rooms
            .iter()
            .find(|listed| listed.id == room)
            .and_then(|listed| listed.people.iter().find(|person| person.id == user));
        let me = call.is_some_and(|person| person.local)
            || self.state.discord_user.as_ref() == Some(&user);
        let streaming = call.is_some_and(|person| person.streaming)
            || listed.is_some_and(|person| person.streaming);
        let mut effects = self.dispatch(Action::Open(room.clone()));
        if me || !streaming || self.state.selected.as_ref() != Some(&room) {
            return effects;
        }
        if here {
            self.state.pending_watch = Some((room, user));
            effects.extend(self.watch_when_connected());
        } else if self.state.can_join_voice(&room) {
            self.state.pending_camera = None;
            self.state.switch_voice = Some(room.clone());
            self.state.pending_watch = Some((room, user));
        }
        effects
    }

    /// Watches the stream [`AppState::pending_watch`] waits for, once its
    /// call is connected and they show sharing in it.
    pub(super) fn watch_when_connected(&mut self) -> Vec<Effect> {
        let voice = &self.state.voice;
        let ready = self
            .state
            .pending_watch
            .as_ref()
            .is_some_and(|(room, user)| {
                voice.phase == Phase::Connected
                    && voice.room.as_ref() == Some(room)
                    && voice
                        .participants
                        .iter()
                        .any(|person| &person.id == user && person.streaming)
            });
        match self.state.pending_watch.take_if(|_| ready) {
            Some((_, user)) => self.watch(user, false),
            None => vec![],
        }
    }

    /// Watches `user`'s stream as Discord's client does (`STREAM_WATCH`'s
    /// `allowMultiple`): while none or one other is watched, in place of
    /// it; `alongside` those watched, or while two or more are, beside
    /// them.
    pub(super) fn watch(&mut self, user: String, alongside: bool) -> Vec<Effect> {
        let watching = &self.state.voice.watching;
        let mut commands: Vec<voice::Command> = if alongside || watching.len() >= 2 {
            Vec::new()
        } else {
            watching
                .iter()
                .filter(|watching| watching.user != user)
                .map(|watching| voice::Command::StopWatching(watching.user.clone()))
                .collect()
        };
        commands.push(voice::Command::Watch(user));
        commands
            .into_iter()
            .flat_map(|command| self.voice_command(command))
            .collect()
    }

    /// The person leaves the call, by its button or a plugin's
    /// `voice.leave`, as Discord's `disconnect()`: the plugins with
    /// `voice_pre_leave` are asked first, and it closes once they answered.
    pub(super) fn leave_voice(&mut self) -> Vec<Effect> {
        #[cfg(feature = "plugins")]
        if let Some(effects) = self.plugins_hold_leave() {
            return effects;
        }
        self.voice_command(voice::Command::Leave)
    }

    /// A call command, with the sound of muting or deafening in a call.
    pub(super) fn voice_command(&mut self, command: voice::Command) -> Vec<Effect> {
        let connected = self.state.voice.phase == Phase::Connected;
        let sound = match &command {
            _ if !connected => None,
            voice::Command::Deafen(true) | voice::Command::DeafenUnmuted => Some(Sound::Deafen),
            // Unmuting undeafens too.
            voice::Command::Deafen(false) | voice::Command::Mute(false)
                if self.state.voice.deafened =>
            {
                Some(Sound::Undeafen)
            }
            voice::Command::Mute(true) => Some(Sound::Mute),
            voice::Command::Mute(false) => Some(Sound::Unmute),
            _ => None,
        };
        let mut effects = self.voice_command_quietly(command);
        effects.extend(sound.map(Effect::Sound));
        effects
    }

    pub(super) fn voice_command_quietly(&mut self, command: voice::Command) -> Vec<Effect> {
        if matches!(command, voice::Command::Leave) {
            self.state.switch_voice = None;
            self.state.pending_watch = None;
            self.state.pending_camera = None;
            self.state.pending_ring = None;
        }
        if !self.state.preview {
            return vec![Effect::Backend(Command::Voice(command))];
        }
        let before = self.state.voice.clone();
        match command {
            voice::Command::Join(id) => {
                let joinable = self
                    .state
                    .rooms
                    .iter()
                    .find(|room| {
                        room.id == id
                            && (room.voice
                                || (room.direct && room.capabilities.dm_calls && !room.request))
                    })
                    .map(|room| (room.name.clone(), room.direct));
                if let Some((name, direct)) = joinable {
                    self.state.voice = voice::State {
                        phase: Phase::Connected,
                        room: Some(id.clone()),
                        name,
                        participants: vec![voice::Participant {
                            id: "preview-you".into(),
                            user: "You".into(),
                            person: "preview-you".into(),
                            local: true,
                            muted: true,
                            deafened: false,
                            server_muted: false,
                            speaking_blocked: false,
                            server_deafened: false,
                            speaking: false,
                            connected: true,
                            problem: None,
                            avatar: None,
                            streaming: false,
                            video: None,
                        }],
                        can_film: true,
                        ..self.preview_voice()
                    };
                    if direct {
                        let ring = self.state.pending_ring.take();
                        self.preview_ring(&id, ring);
                    }
                }
            }
            voice::Command::Ring(recipients) => {
                if self.state.voice.active() {
                    if let Some(id) = self.state.voice.room.clone() {
                        self.preview_ring(&id, recipients);
                    }
                } else {
                    self.state.pending_ring = recipients;
                }
            }
            voice::Command::StopRinging(recipients) => {
                if let Some(id) = self.state.voice.room.clone() {
                    self.preview_stop_ringing(&id, &recipients);
                }
            }
            voice::Command::Leave => {
                let filming = self.state.voice.camera_phase != voice::CameraPhase::Off;
                self.state.voice = self.preview_voice();
                if filming {
                    let mut effects = call_sounds(&before, &self.state.voice);
                    effects.push(Effect::PreviewCamera(None));
                    return effects;
                }
            }
            voice::Command::Video(on) if self.state.voice.active() => {
                let feed = on.then(crate::picture::Feed::new);
                for person in &mut self.state.voice.participants {
                    if person.local {
                        person.video.clone_from(&feed);
                    }
                }
                self.state.voice.camera_phase = if on {
                    voice::CameraPhase::On
                } else {
                    voice::CameraPhase::Off
                };
                let camera = self.state.voice.camera.clone();
                let mut effects = call_sounds(&before, &self.state.voice);
                effects.push(Effect::PreviewCamera(feed.map(|feed| (camera, feed))));
                return effects;
            }
            voice::Command::Devices => return vec![Effect::ListDevices],
            voice::Command::Microphone(id) => self.state.voice.microphone = Some(id),
            voice::Command::Speaker(id) => self.state.voice.speaker = Some(id),
            voice::Command::Camera(id) => self.state.voice.camera = Some(id),
            voice::Command::StreamAudio(audio) => self.state.voice.share_audio(audio),
            voice::Command::Mute(muted) => {
                if !muted {
                    self.state.voice.deafened = false;
                }
                self.state.voice.muted = muted;
                self.state.voice.unmute_on_undeafen = false;
            }
            voice::Command::Deafen(false) => {
                let voice = &mut self.state.voice;
                voice.deafened = false;
                // The user's own mute is as it was before deafening.
                if std::mem::take(&mut voice.unmute_on_undeafen) {
                    voice.muted = false;
                }
            }
            command @ (voice::Command::Deafen(true) | voice::Command::DeafenUnmuted) => {
                let voice = &mut self.state.voice;
                voice.unmute_on_undeafen |=
                    !voice.muted || matches!(command, voice::Command::DeafenUnmuted);
                voice.deafened = true;
                voice.muted = true;
            }
            _ => {}
        }
        for participant in &mut self.state.voice.participants {
            if participant.connected {
                participant.muted = self.state.voice.muted;
            }
        }
        call_sounds(&before, &self.state.voice)
    }

    /// Rings `recipients` in a preview DM call, or everyone in it not yet
    /// in the call when none are named, as Discord's snapshot shows them.
    fn preview_ring(&mut self, id: &str, recipients: Option<Vec<String>>) {
        let Some(room) = self.state.rooms.iter().find(|room| room.id == id) else {
            return;
        };
        let targets: Vec<String> = match recipients {
            Some(recipients) => recipients,
            None => match &room.person {
                Some(person) => vec![person.clone()],
                None => room.recipients.clone(),
            },
        };
        let in_call: Vec<String> = room.people.iter().map(|person| person.id.clone()).collect();
        let me = self.state.discord_user.clone();
        let targets: Vec<String> = targets
            .into_iter()
            .filter(|user| Some(user) != me.as_ref() && !in_call.contains(user))
            .collect();
        let Some(room) = self.state.rooms.iter_mut().find(|room| room.id == id) else {
            return;
        };
        let room = Arc::make_mut(room);
        for user in &targets {
            if !room.ringing.iter().any(|person| &person.id == user) {
                room.ringing.push(crate::chat::VoicePerson {
                    id: user.clone(),
                    name: preview_name(id, user),
                    ..Default::default()
                });
            }
        }
        for user in &targets {
            if !self
                .state
                .voice
                .participants
                .iter()
                .any(|person| &person.person == user)
            {
                self.state.voice.participants.push(voice::Participant {
                    id: user.clone(),
                    user: preview_name(id, user),
                    person: user.clone(),
                    local: false,
                    muted: false,
                    deafened: false,
                    server_muted: false,
                    speaking_blocked: false,
                    server_deafened: false,
                    speaking: false,
                    connected: false,
                    problem: Some("Calling...".into()),
                    avatar: None,
                    streaming: false,
                    video: None,
                });
            }
        }
    }

    /// Stops ringing `recipients` in a preview DM call: they leave the
    /// call's ringing list and the stage.
    fn preview_stop_ringing(&mut self, id: &str, recipients: &[String]) {
        let Some(room) = self.state.rooms.iter_mut().find(|room| room.id == id) else {
            return;
        };
        let room = Arc::make_mut(room);
        room.ringing
            .retain(|person| !recipients.contains(&person.id));
        self.state.voice.participants.retain(|person| {
            person.local || person.connected || !recipients.contains(&person.person)
        });
    }
}
