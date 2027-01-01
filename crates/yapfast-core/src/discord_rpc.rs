//! Yapfast as the application Discord's RPC server controls: it reads the
//! call and the voice settings where they are, and asks the window's thread
//! for the rest, as [`Event::Rpc`] and [`Event::RpcAuthorize`].

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use futures_util::{FutureExt, StreamExt, future::BoxFuture, stream::BoxStream};
use tokio::sync::{mpsc::UnboundedSender, oneshot, watch};
use yapfast_discord::rpc_client::{
    Application, Ask, Connection, Device, Devices, Key, KeyKind, Person, Settings, Voice,
};

use crate::{
    chat::Event,
    discord::parse_room,
    voice::{self, Phase},
    voice_settings,
    volume::{self, Kind},
};

pub(crate) struct Rpc {
    states: watch::Receiver<voice::State>,
    events: UnboundedSender<Event>,
    /// Set once its account stopped: the window refuses what its apps asked
    /// before, but for the end of a connection.
    stopped: Arc<AtomicBool>,
}

/// An app waiting for the person to authorize it. Fields drop in this order,
/// so the window hears of it once it no longer waits.
struct Asking {
    code: oneshot::Receiver<Result<String, String>>,
    _ended: Ended,
}

struct Ended(UnboundedSender<Event>);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.send(Event::RpcAuthorizeEnded);
    }
}

impl Rpc {
    pub(crate) fn new(voice: &voice::Controller, events: &UnboundedSender<Event>) -> Arc<Self> {
        Arc::new(Self {
            states: voice.states.clone(),
            events: events.clone(),
            stopped: Arc::default(),
        })
    }

    /// Refuses what its account's apps ask from now on.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

pub(crate) const STOPPED: &str = "This Discord account no longer runs in Yapfast.";

impl Application for Rpc {
    fn voice(&self) -> Voice {
        let state = self.states.borrow();
        let channel = state
            .room
            .as_deref()
            .filter(|_| !matches!(state.phase, Phase::Disconnected | Phase::Leaving))
            .and_then(parse_room)
            .map(|(guild, channel)| (guild.to_owned(), channel.to_owned()));
        let connection = match state.phase {
            _ if channel.is_none() => Connection::Disconnected,
            Phase::Joining => Connection::Connecting,
            Phase::Reconnecting => Connection::Reconnecting,
            _ => Connection::Connected,
        };
        let mut speaking: Vec<String> = state
            .participants
            .iter()
            .filter(|person| channel.is_some() && person.speaking)
            .map(|person| person.person.clone())
            .collect();
        speaking.sort_unstable();
        Voice {
            in_call: state.active(),
            channel,
            connection,
            host: state.server_host.clone(),
            speaking,
            settings: settings(&state),
        }
    }

    fn person(&self, user: &str) -> Person {
        Person {
            volume: percent(volume::get(Kind::Voice, user)),
            muted: volume::muted(Kind::Voice, user),
            pan: volume::pan(user),
        }
    }

    fn pings(&self) -> Vec<u16> {
        let link = self.states.borrow().link.clone();
        link.map(|link| link.read().pings).unwrap_or_default()
    }

    fn devices(&self) -> BoxFuture<'static, Devices> {
        async {
            tokio::task::spawn_blocking(devices)
                .await
                .unwrap_or_default()
        }
        .boxed()
    }

    fn changes(&self) -> BoxStream<'static, ()> {
        let mut states = self.states.clone();
        states.mark_unchanged();
        let changes = (states, volume::changes(), voice_settings::changes());
        futures_util::stream::unfold(changes, |mut changes| async move {
            let (states, volumes, settings) = &mut changes;
            tokio::select! {
                Ok(()) = states.changed() => {}
                Ok(()) = volumes.changed() => {}
                Ok(()) = settings.changed() => {}
                else => return None,
            }
            Some(((), changes))
        })
        .boxed()
    }

    fn authorize(&self, query: String) -> BoxFuture<'static, Result<String, String>> {
        if self.stopped() {
            return futures_util::future::ready(Err(STOPPED.to_owned())).boxed();
        }
        let (reply, code) = oneshot::channel();
        let _ = self.events.send(Event::RpcAuthorize {
            query,
            reply,
            stopped: self.stopped.clone(),
        });
        let mut asking = Asking {
            code,
            _ended: Ended(self.events.clone()),
        };
        async move {
            let asking = &mut asking;
            (&mut asking.code)
                .await
                .unwrap_or_else(|_| Err("access_denied: The person didn't authorize it.".into()))
        }
        .boxed()
    }

    fn ask(&self, ask: Ask) -> BoxFuture<'static, Result<(), String>> {
        // What an app borrowed goes back even after its account stopped.
        let ask = match ask {
            // Its account stopping ends the connection, not the app.
            Ask::Gone { client, ended } => Ask::Gone {
                client,
                ended: ended || self.stopped(),
            },
            _ if self.stopped() => {
                return futures_util::future::ready(Err(STOPPED.to_owned())).boxed();
            }
            ask => ask,
        };
        let (reply, answer) = oneshot::channel();
        let _ = self.events.send(Event::Rpc {
            ask,
            reply,
            stopped: self.stopped.clone(),
        });
        async move {
            answer
                .await
                .unwrap_or_else(|_| Err("Yapfast is closing".into()))
        }
        .boxed()
    }
}

/// A gain as its slider's percentage.
fn percent(gain: f32) -> f32 {
    volume::to_slider(gain).round()
}

/// Whether this device is in a Discord call, the only kind apps over
/// Discord's RPC mute, deafen or leave.
pub(crate) fn in_discord_call(state: &voice::State) -> bool {
    state.active() && state.room.as_deref().and_then(parse_room).is_some()
}

pub(crate) fn settings(state: &voice::State) -> Settings {
    // Out of a Discord call, muting and deafening say how the next one starts.
    let (muted, deafened) = if in_discord_call(state) {
        (state.muted, state.deafened)
    } else {
        let next = voice_settings::next_call();
        (next.muted || next.deafened, next.deafened)
    };
    let keys = voice_settings::talk_keys();
    let keys = keys.iter().flat_map(|keys| keys.keys()).map(|key| Key {
        kind: key_kind(key.scancode),
        code: key.scancode,
        name: key.name.clone(),
    });
    let processed = crate::voice_modules::get().processed();
    Settings {
        microphone: state.microphone.clone(),
        speaker: state.speaker.clone(),
        microphone_volume: percent(volume::microphone()),
        speaker_volume: percent(volume::speakers()),
        push_to_talk: crate::push_to_talk::on(),
        threshold: crate::noise::sensitivity(),
        keys: keys.collect(),
        release_delay: crate::push_to_talk::release_delay_ms(),
        gain_control: crate::leveling::gain_control(),
        // Always on, unless the microphone goes out raw or in stereo.
        echo_cancellation: processed,
        noise_suppression: crate::noise::chosen() != crate::noise::Suppressor::Off,
        qos: yapfast_discord::voice_qos::enabled(),
        muted,
        deafened,
    }
}

fn key_kind(code: u32) -> KeyKind {
    #[cfg(windows)]
    if matches!(code, crate::keybinds::MOUSE_4 | crate::keybinds::MOUSE_5) {
        return KeyKind::Mouse;
    }
    if crate::keybinds::modifier(code).is_some() {
        KeyKind::Modifier
    } else {
        KeyKind::Keyboard
    }
}

/// The system's microphones and speakers, listed without opening them; none
/// without its audio service.
fn devices() -> Devices {
    let mut state = voice::State::default();
    match voice::audio() {
        Ok(audio) => voice::collect_devices(&audio, &mut state),
        Err(error) => tracing::debug!(%error, "no audio devices for an RPC client"),
    }
    let rows = |devices: Vec<voice::Device>| {
        devices
            .into_iter()
            .map(|device| Device {
                id: device.id,
                name: device.name,
            })
            .collect()
    };
    Devices {
        microphones: rows(state.microphones),
        speakers: rows(state.speakers),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_bridge_tells_the_window_only_that_an_app_went() {
        let (events, mut window) = tokio::sync::mpsc::unbounded_channel();
        let rpc = Rpc {
            states: watch::channel(voice::State::default()).1,
            events,
            stopped: Arc::default(),
        };
        rpc.stop();
        assert!(rpc.ask(Ask::Leave).now_or_never().unwrap().is_err());
        assert!(
            rpc.authorize("query".into())
                .now_or_never()
                .unwrap()
                .is_err()
        );
        assert!(window.try_recv().is_err());
        drop(rpc.ask(Ask::Gone {
            client: 1,
            ended: false,
        }));
        assert!(matches!(
            window.try_recv(),
            Ok(Event::Rpc { ask: Ask::Gone { client: 1, ended: true }, stopped, .. })
                if stopped.load(Ordering::Relaxed)
        ));
    }
}
