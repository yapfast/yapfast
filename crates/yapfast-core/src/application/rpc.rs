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
    voice_settings::{self, PersonChange},
    volume,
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
    /// An app muted or deafened the call going on, which the preferences
    /// to join unmuted or deafened then leave as it is.
    switched_call: bool,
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

fn chosen(device: String) -> Option<String> {
    (device != DEFAULT_DEVICE).then_some(device)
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
        // An app's end is told even after its account stopped.
        if stopped.load(Ordering::Relaxed) && !matches!(ask, Ask::Gone { .. }) {
            let _ = reply.send(Err(STOPPED.into()));
            return vec![];
        }
        let done = match ask {
            // The window keeps these, and answers once it did.
            Ask::Voice { client: _, change } => return self.rpc_voice(change, reply),
            Ask::Person {
                client: _,
                user,
                volume,
                muted,
                pan,
            } => {
                if let Some(pan) = pan {
                    volume::set_pan(&user, pan);
                }
                let person = PersonChange {
                    person: user,
                    volume,
                    muted,
                };
                return vec![change_person(person, Some(reply))];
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
            Ask::Gone { client, .. } => {
                self.rpc.certified.remove(&client);
                self.rpc_microphone_changed();
                Ok(vec![])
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

    fn rpc_voice(&mut self, mut change: Change, reply: Reply<()>) -> Vec<Effect> {
        let voice = &self.state.voice;
        let connected = matches!(voice.phase, Phase::Connected | Phase::Reconnecting);
        let switches = change.muted.is_some() || change.deafened.is_some();
        let refused = if switches && voice.active() && !in_discord_call(voice) {
            Err("Muting and deafening act on Discord calls, and this is a Matrix call".to_owned())
        } else if switches && voice.active() && !connected {
            Err("The call is still connecting".to_owned())
        } else {
            Ok(())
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
        self.set_voice(change, next, Some(reply))
    }

    /// Changes the voice settings, each where it's kept: `next` is the next
    /// call's mute and deafening, and `change`'s are of the call going on.
    fn set_voice(&mut self, change: Change, next: Next, done: Option<Reply<()>>) -> Vec<Effect> {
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

    /// The voice worker says how the call is `next`.
    pub(super) fn rpc_call_changes(&mut self, next: &voice::State) {
        let now = &self.state.voice;
        let starts = next.active()
            && (!now.active() || next.phase == Phase::Joining && now.room != next.room);
        if starts || !next.active() {
            self.rpc.switched_call = false;
        }
    }

    /// Leaves to the microphone chosen what it does itself.
    pub(super) fn rpc_microphone_changed(&self) {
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
