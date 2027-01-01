//! Voice's settings changed or read outside the window's own controls, by a
//! plugin or by an app over Discord's RPC. The window keeps them all in
//! `layout.json`, and tells the modules that use each; this holds those no
//! other module needs, and ticks when any changes.

use std::{
    collections::BTreeMap,
    sync::{
        LazyLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::sync::watch;

use crate::{keybinds::Shortcut, noise::Suppressor};

static CHANGES: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::channel(()).0);
static NEXT_CALL: RwLock<NextCall> = RwLock::new(NextCall {
    muted: false,
    deafened: false,
});
static UNDOES_APPS: AtomicBool = AtomicBool::new(true);
static TALK_KEYS: RwLock<Option<Shortcut>> = RwLock::new(None);

/// How the next call starts: out of a call, this account's mute and deafening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NextCall {
    pub muted: bool,
    pub deafened: bool,
}

/// Changes for the window to keep and play; what's none stays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// The volumes, as the sliders' percentages.
    pub microphone_volume: Option<u16>,
    pub speaker_volume: Option<u16>,
    pub suppressor: Option<Suppressor>,
    /// Noise suppression off, or on with the suppressor last used.
    pub suppress_noise: Option<bool>,
    /// Whether anything raises or lowers the microphone by itself.
    pub gain_control: Option<bool>,
    /// Calls' packets ask the network for priority.
    pub priority: Option<bool>,
    pub push_to_talk: Option<bool>,
    /// The quietest speech voice activity sends, in dBFS.
    pub sensitivity: Option<i32>,
    /// Push to talk's, in ms.
    pub release_delay: Option<u32>,
    /// How the next call starts. Unmuting it undeafens it too.
    pub mute_next: Option<bool>,
    pub deafen_next: Option<bool>,
    pub person: Option<PersonChange>,
}

/// How someone's voice plays, by Discord or Matrix user id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonChange {
    pub person: String,
    pub volume: Option<u16>,
    pub muted: Option<bool>,
}

/// A setting an app changed: how it was before, and how the app left it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Lent<T> {
    pub was: T,
    pub set: T,
}

/// The voice settings an app changed over Discord's RPC, to put back once it
/// disconnects, or at the next start if Yapfast ends first.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Borrowed {
    pub microphone: Option<Lent<String>>,
    pub speaker: Option<Lent<String>>,
    pub microphone_volume: Option<Lent<u16>>,
    pub speaker_volume: Option<Lent<u16>>,
    pub suppress_noise: Option<Lent<bool>>,
    /// The suppressor that was on before the app turned noise suppression
    /// off, which the window may not know after a restart.
    pub suppressor: Option<Suppressor>,
    pub gain_control: Option<Lent<bool>>,
    pub priority: Option<Lent<bool>>,
    pub push_to_talk: Option<Lent<bool>>,
    pub sensitivity: Option<Lent<i32>>,
    pub release_delay: Option<Lent<u32>>,
    pub mute_next: Option<Lent<bool>>,
    pub deafen_next: Option<Lent<bool>>,
    /// The call's own, which end with it.
    #[serde(skip)]
    pub muted: Option<Lent<bool>>,
    #[serde(skip)]
    pub deafened: Option<Lent<bool>>,
    /// People's own, by user id.
    pub volumes: BTreeMap<String, Lent<u16>>,
    pub mutes: BTreeMap<String, Lent<bool>>,
    /// These end with Yapfast.
    #[serde(skip)]
    pub pans: BTreeMap<String, Lent<[f32; 2]>>,
}

/// Whether what an app changes goes back once it disconnects; it does unless
/// this says otherwise.
pub fn set_undoes_apps(on: bool) {
    UNDOES_APPS.store(on, Ordering::Relaxed);
}

#[cfg(feature = "discord")]
pub(crate) fn undoes_apps() -> bool {
    UNDOES_APPS.load(Ordering::Relaxed)
}

/// Notes that a voice setting changed.
pub(crate) fn changed() {
    CHANGES.send_replace(());
}

/// Ticks as voice settings change. People's own volumes, and the speakers',
/// tick [`crate::volume::changes`] instead.
pub fn changes() -> watch::Receiver<()> {
    CHANGES.subscribe()
}

pub fn set_next_call(next: NextCall) {
    if *NEXT_CALL.read().unwrap() != next {
        *NEXT_CALL.write().unwrap() = next;
        changed();
    }
}

pub fn next_call() -> NextCall {
    *NEXT_CALL.read().unwrap()
}

pub fn set_talk_keys(keys: Option<&Shortcut>) {
    if TALK_KEYS.read().unwrap().as_ref() != keys {
        *TALK_KEYS.write().unwrap() = keys.cloned();
        changed();
    }
}

pub fn talk_keys() -> Option<Shortcut> {
    TALK_KEYS.read().unwrap().clone()
}

/// The voice settings are the process's: the tests that change or read them
/// take turns, and leave them as Yapfast starts with them.
#[cfg(all(test, feature = "discord"))]
pub(crate) struct Alone(
    #[allow(dead_code, reason = "held for its drop")] std::sync::MutexGuard<'static, ()>,
);

#[cfg(all(test, feature = "discord"))]
impl Drop for Alone {
    fn drop(&mut self) {
        set_undoes_apps(true);
        set_next_call(NextCall::default());
        crate::noise::set(Suppressor::default());
        crate::leveling::set_gain_control(true);
        crate::volume::set_microphone(1.0);
        crate::volume::set_speakers(1.0);
    }
}

#[cfg(all(test, feature = "discord"))]
pub(crate) fn alone() -> Alone {
    let turn = crate::volume::tests::SPEAKERS_SET.lock();
    Alone(turn.unwrap_or_else(std::sync::PoisonError::into_inner))
}
