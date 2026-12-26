//! What apps ask of Yapfast over Discord's RPC: the person authorizes an app
//! in the dialog an authorization link opens, and the app then joins calls,
//! opens channels and changes the voice settings as the person would.

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use tokio::sync::oneshot;
use yapfast_discord::rpc_client::{Ask, Certified, Change, DEFAULT_DEVICE};

use super::*;
use crate::{
    certified::Does,
    chat::Command,
    discord::room_id,
    discord_rpc::{STOPPED, in_discord_call},
    noise::Suppressor,
    voice_settings::{self, Borrowed, Lent, PersonChange},
    volume::{self, Kind},
};

pub(super) type Reply<T> = oneshot::Sender<Result<T, String>>;

/// How long apps can't ask to be authorized once the person closed such a
/// dialog, doubled each time, so that none nags them into a click.
const FIRST_PAUSE: Duration = Duration::from_secs(5);
const MOST_DOUBLED: u32 = 7;
/// After this long without one, closed dialogs no longer count.
const FORGOTTEN: Duration = Duration::from_secs(10 * 60);

/// What the application keeps for RPC clients.
#[derive(Default)]
pub(super) struct RpcState {
    /// The app the authorization dialog is open for: it waits for its code.
    authorizing: Option<Reply<String>>,
    /// How many authorizations apps asked for, which numbers each dialog.
    requests: u64,
    /// How many of these dialogs closed unauthorized, and until when no app
    /// may ask again.
    closed: u32,
    paused: Option<Instant>,
    /// The certified microphones each RPC client connects, by its number.
    certified: BTreeMap<u64, Vec<Certified>>,
    /// The RPC client that changes the voice settings, and what it changed.
    /// Without a client, it's what one left as Yapfast last ended.
    controller: Option<u64>,
    borrowed: Borrowed,
    /// An app muted or deafened the call going on, which the preferences
    /// to join unmuted or deafened then leave as it is.
    switched_call: bool,
    /// Signed out, with no voice worker to take a device back: what apps
    /// changed waits for the next one.
    signed_out: bool,
}

impl RpcState {
    /// The app's dialog is gone. Without a code, it was refused.
    pub(super) fn dialog_closed(&mut self) {
        if self.authorizing.take().is_none() {
            return;
        }
        let now = Instant::now();
        if self.paused.is_some_and(|until| now > until + FORGOTTEN) {
            self.closed = 0;
        }
        self.paused = Some(now + FIRST_PAUSE * 2_u32.pow(self.closed.min(MOST_DOUBLED)));
        self.closed += 1;
    }

    /// Signing out resets the rest of the application, but apps still
    /// connected give back what they changed once they go and a voice worker
    /// runs again. One that waits for the dialog signing out closes is
    /// refused.
    pub(super) fn signed_out(&mut self) {
        self.authorizing = None;
        self.signed_out = true;
    }

    pub(super) fn switched_call(&self) -> bool {
        self.switched_call
    }

    /// The person authorized the app, which gets what Discord answered.
    pub(super) fn authorized(&mut self, code: Result<String, String>) {
        if let Some(app) = self.authorizing.take() {
            let _ = app.send(code);
        }
        self.closed = 0;
        self.paused = None;
    }
}

/// Notes that an app sets a setting that's `now` something else. It goes
/// back to how it was before the app's first change, until the person changes
/// it themselves.
fn lend<T>(kept: &mut Option<Lent<T>>, set: Option<T>, now: T) {
    let Some(set) = set else { return };
    let was = kept.take().map_or(now, |earlier| earlier.was);
    *kept = Some(Lent { was, set });
}

fn lend_of<T>(kept: &mut BTreeMap<String, Lent<T>>, person: &str, set: Option<T>, now: T) {
    let mut one = kept.remove(person);
    lend(&mut one, set, now);
    if let Some(one) = one {
        kept.insert(person.to_owned(), one);
    }
}

/// What a setting goes back to; none if the app left it as it was.
fn back<T: PartialEq>(kept: Option<Lent<T>>) -> Option<T> {
    kept.filter(|kept| kept.was != kept.set)
        .map(|kept| kept.was)
}

fn device(chosen: Option<String>) -> String {
    chosen.unwrap_or_else(|| DEFAULT_DEVICE.to_owned())
}

fn chosen(device: String) -> Option<String> {
    (device != DEFAULT_DEVICE).then_some(device)
}

/// Someone's volume as their slider's percentage.
fn volume_of(person: &str) -> u16 {
    volume::to_slider(volume::get(Kind::Voice, person)).round() as u16
}

/// The call's own mute, which deafening leaves beneath it.
fn own_mute(voice: &voice::State) -> bool {
    if voice.deafened {
        !voice.unmute_on_undeafen
    } else {
        voice.muted
    }
}

/// Muted and deafened, as an app sets them for the next call.
#[derive(Clone, Copy, Default)]
struct Next {
    muted: Option<bool>,
    deafened: Option<bool>,
}

impl Application {
    /// An app asks to be authorized: the person sees what for, and decides.
    /// While another authorization is open it's refused, so no app can put
    /// its own under a click meant for that one.
    pub(super) fn rpc_authorize(
        &mut self,
        query: String,
        reply: Reply<String>,
        stopped: &AtomicBool,
    ) -> Vec<Effect> {
        if stopped.load(Ordering::Relaxed) {
            let _ = reply.send(Err(STOPPED.into()));
            return vec![];
        }
        if self.state.oauth.is_some() {
            let _ = reply.send(Err("Another authorization is open in Yapfast.".into()));
            return vec![];
        }
        if let Some(left) = self
            .rpc
            .paused
            .and_then(|until| until.checked_duration_since(Instant::now()))
        {
            let _ = reply.send(Err(format!(
                "access_denied: The person closed the last request. Ask again in {} s.",
                left.as_secs() + 1
            )));
            return vec![];
        }
        let mut effects = self.open_oauth_link(query);
        let Some(dialog) = &mut self.state.oauth else {
            let _ = reply.send(Err("Discord isn't connected.".into()));
            return effects;
        };
        self.rpc.requests += 1;
        dialog.app = Some(self.rpc.requests);
        self.rpc.authorizing = Some(reply);
        effects.push(Effect::ShowWindow);
        effects
    }

    /// An app that asked to be authorized is gone: nobody would take the
    /// code.
    pub(super) fn rpc_authorize_ended(&mut self) {
        if self
            .rpc
            .authorizing
            .as_ref()
            .is_some_and(oneshot::Sender::is_closed)
        {
            self.close_oauth();
        }
    }

    pub(super) fn rpc_asked(
        &mut self,
        ask: Ask,
        reply: Reply<()>,
        stopped: &AtomicBool,
    ) -> Vec<Effect> {
        // What an app borrowed goes back even after its account stopped.
        if stopped.load(Ordering::Relaxed) && !matches!(ask, Ask::Gone { .. }) {
            let _ = reply.send(Err(STOPPED.into()));
            return vec![];
        }
        let done = match ask {
            // The window keeps these, and answers once it did.
            Ask::Voice { client, change } => return self.rpc_voice(client, change, reply),
            Ask::Person {
                client,
                user,
                volume,
                muted,
                pan,
            } => {
                if let Err(why) = self.rpc_controls(client) {
                    let _ = reply.send(Err(why));
                    return vec![];
                }
                let held = &mut self.rpc.borrowed;
                lend_of(&mut held.volumes, &user, volume, volume_of(&user));
                let was_muted = volume::muted(Kind::Voice, &user);
                lend_of(&mut held.mutes, &user, muted, was_muted);
                lend_of(&mut held.pans, &user, pan, volume::pan(&user));
                if let Some(pan) = pan {
                    volume::set_pan(&user, pan);
                }
                let person = PersonChange {
                    person: user,
                    volume,
                    muted,
                };
                let mut effects = self.keep_borrowed();
                effects.push(change_person(person, Some(reply)));
                return effects;
            }
            Ask::Join {
                guild,
                channel,
                force,
                show,
            } => self.rpc_join(room_id(&guild, &channel), force, show),
            // Apps over Discord's RPC leave Discord calls only.
            Ask::Leave if self.state.voice.active() && !in_discord_call(&self.state.voice) => {
                Ok(vec![])
            }
            Ask::Leave => Ok(self.leave_voice()),
            Ask::Show(None) => {
                let mut effects = self.navigate(Navigation::DirectMessages);
                effects.extend(self.open_dm_screen(DmScreen::Friends));
                Ok(effects)
            }
            Ask::Show(Some((guild, channel))) => Ok(self.open(room_id(&guild, &channel), false)),
            Ask::Certified { client, devices } => {
                self.rpc.certified.insert(client, devices);
                self.rpc_microphone_changed();
                Ok(vec![])
            }
            Ask::Gone { client, ended } => {
                self.rpc.certified.remove(&client);
                self.rpc_microphone_changed();
                if self.rpc.controller == Some(client) {
                    self.rpc.controller = None;
                    // Yapfast ended it, not the app, also as its account
                    // stopped: what decides how open the microphone is stays
                    // as the person thinks it is.
                    if ended || stopped.load(Ordering::Relaxed) {
                        let held = &mut self.rpc.borrowed;
                        (held.muted, held.deafened) = (None, None);
                        (held.mute_next, held.deafen_next) = (None, None);
                        (held.push_to_talk, held.release_delay) = (None, None);
                        held.sensitivity = None;
                        (held.microphone_volume, held.microphone) = (None, None);
                    }
                    // Signing out, which `stopped` may tell first, ends the
                    // voice worker: the next takes the devices back.
                    let ends = self.rpc.signed_out || stopped.load(Ordering::Relaxed);
                    let devices = ends.then(|| {
                        let held = &mut self.rpc.borrowed;
                        (held.microphone.take(), held.speaker.take())
                    });
                    let mut effects = self.give_back();
                    if let Some(devices) = devices {
                        let held = &mut self.rpc.borrowed;
                        (held.microphone, held.speaker) = devices;
                        effects.extend(self.keep_borrowed());
                    }
                    Ok(effects)
                } else {
                    Ok(vec![])
                }
            }
        };
        let (answer, effects) = match done {
            Ok(effects) => (Ok(()), effects),
            Err(why) => (Err(why), vec![]),
        };
        let _ = reply.send(answer);
        effects
    }

    /// Joins at once; leaves another call for it only if the app said it may
    /// (`force`).
    fn rpc_join(&mut self, room: String, force: bool, show: bool) -> Result<Vec<Effect>, String> {
        let voice = &self.state.voice;
        let here = matches!(
            voice.phase,
            Phase::Joining | Phase::Connected | Phase::Reconnecting
        ) && voice.room.as_ref() == Some(&room);
        let mut effects = vec![];
        if !here {
            if voice.active() && !force {
                return Err("User is already joined to a voice channel.".into());
            }
            if !self.state.can_join_voice(&room) {
                return Err("Yapfast can't join that call now".into());
            }
            self.state.pending_camera = None;
            effects.extend(self.accept_call(room.clone()));
        }
        if show {
            effects.extend(self.open(room, false));
        }
        Ok(effects)
    }

    /// Whether this client may change the voice settings. As in Discord's
    /// client only one does until it disconnects, so that what each setting
    /// goes back to is clear.
    fn rpc_controls(&mut self, client: u64) -> Result<(), String> {
        if voice_settings::undoes_apps() {
            if self.rpc.controller.is_some_and(|other| other != client) {
                return Err("Another app controls the voice settings until it disconnects".into());
            }
            self.rpc.controller = Some(client);
        }
        Ok(())
    }

    fn rpc_voice(&mut self, client: u64, mut change: Change, reply: Reply<()>) -> Vec<Effect> {
        let voice = &self.state.voice;
        let connected = matches!(voice.phase, Phase::Connected | Phase::Reconnecting);
        let switches = change.muted.is_some() || change.deafened.is_some();
        let refused = if switches && voice.active() && !in_discord_call(voice) {
            Err("Muting and deafening act on Discord calls, and this is a Matrix call".to_owned())
        } else if switches && voice.active() && !connected {
            Err("The call is still connecting".to_owned())
        } else {
            self.rpc_controls(client)
        };
        if let Err(why) = refused {
            let _ = reply.send(Err(why));
            return vec![];
        }
        self.rpc.switched_call |= switches && self.state.voice.active();
        // As the window's sliders go.
        change.threshold = change.threshold.map(|decibels| decibels.clamp(-80, 0));
        change.release_delay = change
            .release_delay
            .map(|delay| delay.min(crate::push_to_talk::MOST_RELEASE_DELAY));
        let next = if self.state.voice.active() {
            Next::default()
        } else {
            Next {
                muted: change.muted.take(),
                deafened: change.deafened.take(),
            }
        };
        self.borrow(&change, next);
        let mut effects = self.keep_borrowed();
        effects.extend(self.set_voice(change, next, None, Some(reply)));
        effects
    }

    /// Notes how the settings are before an app changes them.
    fn borrow(&mut self, change: &Change, next: Next) {
        let now = crate::discord_rpc::settings(&self.state.voice);
        let next_call = voice_settings::next_call();
        let voice = &self.state.voice;
        let held = &mut self.rpc.borrowed;
        lend(
            &mut held.microphone,
            change.microphone.clone(),
            device(now.microphone),
        );
        lend(
            &mut held.speaker,
            change.speaker.clone(),
            device(now.speaker),
        );
        lend(
            &mut held.microphone_volume,
            change.microphone_volume,
            now.microphone_volume as u16,
        );
        lend(
            &mut held.speaker_volume,
            change.speaker_volume,
            now.speaker_volume as u16,
        );
        // The loan notes the suppressor too, which turning noise suppression
        // off forgets.
        if held.suppress_noise.is_none() && change.noise_suppression.is_some() {
            let suppressor = crate::noise::chosen();
            held.suppressor = (suppressor != Suppressor::Off).then_some(suppressor);
        }
        lend(
            &mut held.suppress_noise,
            change.noise_suppression,
            now.noise_suppression,
        );
        lend(
            &mut held.gain_control,
            change.gain_control,
            now.gain_control,
        );
        lend(&mut held.priority, change.qos, now.qos);
        lend(
            &mut held.push_to_talk,
            change.push_to_talk,
            now.push_to_talk,
        );
        lend(
            &mut held.sensitivity,
            change.threshold,
            now.threshold.round() as i32,
        );
        lend(
            &mut held.release_delay,
            change.release_delay,
            now.release_delay,
        );
        // Unmuting undeafens too.
        let undeafens = |muted: Option<bool>, deafened: Option<bool>, now: bool| {
            deafened.or((muted == Some(false) && now).then_some(false))
        };
        lend(&mut held.muted, change.muted, own_mute(voice));
        lend(
            &mut held.deafened,
            undeafens(change.muted, change.deafened, voice.deafened),
            voice.deafened,
        );
        lend(&mut held.mute_next, next.muted, next_call.muted);
        lend(
            &mut held.deafen_next,
            undeafens(next.muted, next.deafened, next_call.deafened),
            next_call.deafened,
        );
    }

    /// Has the window keep what's borrowed, in case Yapfast ends before the
    /// app does. With apps' changes kept, nothing is.
    fn keep_borrowed(&mut self) -> Vec<Effect> {
        if !voice_settings::undoes_apps() {
            self.rpc.borrowed = Borrowed::default();
        }
        vec![Effect::KeepBorrowed(
            (self.rpc.borrowed != Borrowed::default()).then(|| Box::new(self.rpc.borrowed.clone())),
        )]
    }

    /// What an app left changed as Yapfast last ended; it goes back once the
    /// voice worker said which devices are chosen.
    pub fn remember_borrowed_voice(&mut self, borrowed: Borrowed) {
        self.rpc.borrowed = borrowed;
    }

    /// Puts the voice settings back as they were before the app that's gone,
    /// but for those the person changed since.
    fn give_back(&mut self) -> Vec<Effect> {
        if !voice_settings::undoes_apps() {
            return self.keep_borrowed();
        }
        let held = std::mem::take(&mut self.rpc.borrowed);
        let mut effects = self.keep_borrowed();
        let next_call = voice_settings::next_call();
        let voice = &self.state.voice;
        // The call's own go back to a Discord call that takes them.
        let in_call =
            in_discord_call(voice) && matches!(voice.phase, Phase::Connected | Phase::Reconnecting);
        let suppress_noise = back(held.suppress_noise);
        let mut change = Change {
            microphone: back(held.microphone),
            speaker: back(held.speaker),
            microphone_volume: back(held.microphone_volume),
            speaker_volume: back(held.speaker_volume),
            push_to_talk: back(held.push_to_talk),
            threshold: back(held.sensitivity),
            release_delay: back(held.release_delay),
            gain_control: back(held.gain_control),
            noise_suppression: suppress_noise,
            qos: back(held.priority),
            muted: back(held.muted).filter(|_| in_call),
            deafened: back(held.deafened).filter(|_| in_call),
        };
        // Unmuting undeafens, which only undoing the app's deafening may: under
        // a deafening that stays, the mute goes back beneath it.
        let beneath = voice.deafened
            && change.deafened != Some(false)
            && change.muted.take_if(|muted| !*muted).is_some();
        let mut next = Next {
            muted: back(held.mute_next),
            deafened: back(held.deafen_next),
        };
        // The window undeafens the next call it unmutes, unless told otherwise.
        if next.muted == Some(false) && next.deafened.is_none() && next_call.deafened {
            next.deafened = Some(true);
        }
        let suppressor = held.suppressor.filter(|_| suppress_noise == Some(true));
        effects.extend(self.set_voice(change, next, suppressor, None));
        if beneath {
            effects.extend(self.voice_command_quietly(voice::Command::DeafenUnmuted));
        }
        for (person, kept) in held.volumes {
            let volume = back(Some(kept));
            if volume.is_some() {
                let muted = None;
                effects.push(change_person(
                    PersonChange {
                        person,
                        volume,
                        muted,
                    },
                    None,
                ));
            }
        }
        for (person, kept) in held.mutes {
            let muted = back(Some(kept));
            if muted.is_some() {
                let volume = None;
                effects.push(change_person(
                    PersonChange {
                        person,
                        volume,
                        muted,
                    },
                    None,
                ));
            }
        }
        for (person, kept) in held.pans {
            if let Some(pan) = back(Some(kept)) {
                volume::set_pan(&person, pan);
            }
        }
        effects
    }

    /// Changes the voice settings, each where it's kept: `next` is the next
    /// call's mute and deafening, and `change`'s are of the call going on.
    /// Noise suppression turned on is `suppressor`, if it's known.
    fn set_voice(
        &mut self,
        change: Change,
        next: Next,
        suppressor: Option<Suppressor>,
        done: Option<Reply<()>>,
    ) -> Vec<Effect> {
        let opens = change.opens();
        let commands = match (change.muted, change.deafened) {
            // One after the other would open the microphone for a moment.
            (Some(false), Some(true)) => [Some(voice::Command::DeafenUnmuted), None],
            (mute, deafen) => [
                mute.map(voice::Command::Mute),
                deafen.map(voice::Command::Deafen),
            ],
        };
        let mut switches = vec![];
        for command in commands.into_iter().flatten() {
            switches.extend(self.voice_command(command));
        }
        let microphone = change
            .microphone
            .map(chosen)
            .map(voice::Command::Microphone);
        let speaker = change.speaker.map(chosen).map(voice::Command::Speaker);
        let devices = microphone
            .into_iter()
            .chain(speaker)
            .map(|command| Effect::Backend(Command::Voice(command)));
        // Only the microphone it ends with may open.
        let mut effects: Vec<Effect> = if opens {
            devices.chain(switches).collect()
        } else {
            switches.into_iter().chain(devices).collect()
        };
        effects.push(Effect::VoiceSettings {
            change: voice_settings::Change {
                microphone_volume: change.microphone_volume,
                speaker_volume: change.speaker_volume,
                suppressor,
                suppress_noise: change.noise_suppression,
                gain_control: change.gain_control,
                priority: change.qos,
                push_to_talk: change.push_to_talk,
                sensitivity: change.threshold,
                release_delay: change.release_delay,
                mute_next: next.muted,
                deafen_next: next.deafened,
                ..Default::default()
            },
            done,
        });
        effects
    }

    /// The voice worker says how the call is `next`: a Discord call's own mute
    /// and deafening start as the next call's were set, and end with it.
    pub(super) fn rpc_call_changes(&mut self, next: &voice::State) {
        let now = &self.state.voice;
        let starts = next.active()
            && (!now.active() || next.phase == Phase::Joining && now.room != next.room);
        if starts || !next.active() {
            self.rpc.switched_call = false;
        }
        let held = &mut self.rpc.borrowed;
        if starts && in_discord_call(next) {
            (held.muted, held.deafened) = (held.mute_next, held.deafen_next);
        } else if starts || !next.active() {
            (held.muted, held.deafened) = (None, None);
        }
    }

    /// The person gave the call this command themselves: what an app changed
    /// of the same is theirs now, and doesn't go back.
    pub(super) fn rpc_command_chosen(&mut self, command: &voice::Command) -> Vec<Effect> {
        let held = &mut self.rpc.borrowed;
        let kept = match command {
            // The call's own, which the window doesn't keep.
            voice::Command::Mute(_) | voice::Command::Deafen(_) | voice::Command::DeafenUnmuted => {
                (held.muted, held.deafened) = (None, None);
                return vec![];
            }
            voice::Command::Microphone(_) => &mut held.microphone,
            voice::Command::Speaker(_) => &mut held.speaker,
            _ => return vec![],
        };
        if kept.take().is_some() {
            self.keep_borrowed()
        } else {
            vec![]
        }
    }

    /// The person changed the settings `change` names themselves: what an app
    /// changed of them is theirs now, and doesn't go back.
    pub(super) fn rpc_voice_chosen(&mut self, change: &voice_settings::Change) -> Vec<Effect> {
        fn forget<T>(kept: &mut Option<T>, chosen: bool) -> bool {
            chosen && kept.take().is_some()
        }
        let held = &mut self.rpc.borrowed;
        let noise = change.suppressor.is_some() || change.suppress_noise.is_some();
        let next = change.mute_next.is_some() || change.deafen_next.is_some();
        let mut dropped = [
            forget(
                &mut held.microphone_volume,
                change.microphone_volume.is_some(),
            ),
            forget(&mut held.speaker_volume, change.speaker_volume.is_some()),
            forget(&mut held.suppress_noise, noise),
            forget(&mut held.suppressor, noise),
            forget(&mut held.gain_control, change.gain_control.is_some()),
            forget(&mut held.priority, change.priority.is_some()),
            forget(&mut held.push_to_talk, change.push_to_talk.is_some()),
            forget(&mut held.sensitivity, change.sensitivity.is_some()),
            forget(&mut held.release_delay, change.release_delay.is_some()),
            forget(&mut held.mute_next, next),
            forget(&mut held.deafen_next, next),
        ]
        .contains(&true);
        if let Some(person) = &change.person {
            if person.volume.is_some() {
                dropped |= held.volumes.remove(&person.person).is_some();
            }
            if person.muted.is_some() {
                dropped |= held.mutes.remove(&person.person).is_some();
            }
        }
        if dropped {
            self.keep_borrowed()
        } else {
            vec![]
        }
    }

    /// Follows the call as it is now.
    pub(super) fn rpc_call_changed(&mut self) -> Vec<Effect> {
        self.rpc.signed_out = false;
        self.rpc_microphone_changed();
        if self.rpc.controller.is_none() && self.rpc.borrowed != Borrowed::default() {
            self.give_back()
        } else {
            vec![]
        }
    }

    /// Leaves to the microphone chosen what it does itself.
    fn rpc_microphone_changed(&self) {
        crate::certified::set(self.microphone_does());
    }

    /// What the microphone chosen does itself, as an RPC client says of it.
    pub(super) fn microphone_does(&self) -> Does {
        let chosen = self.state.voice.microphone.as_ref();
        self.rpc
            .certified
            .values()
            .flatten()
            .find(|device| Some(&device.id) == chosen)
            .map(|device| Does {
                cancel_echo: device.echo_cancellation,
                suppress_noise: device.noise_suppression,
                control_gain: device.gain_control,
            })
            .unwrap_or_default()
    }
}

fn change_person(person: PersonChange, done: Option<Reply<()>>) -> Effect {
    Effect::VoiceSettings {
        change: voice_settings::Change {
            person: Some(person),
            ..Default::default()
        },
        done,
    }
}
