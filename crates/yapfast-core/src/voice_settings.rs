//! Voice's settings changed or read outside the window's own controls, by a
//! plugin or by an app over Discord's RPC. The window keeps them all in
//! `layout.json`, and tells the modules that use each; this holds those no
//! other module needs, and ticks when any changes.

use std::sync::{LazyLock, RwLock};

use tokio::sync::watch;

use crate::{keybinds::Shortcut, noise::Suppressor};

static CHANGES: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::channel(()).0);
static NEXT_CALL: RwLock<NextCall> = RwLock::new(NextCall {
    muted: false,
    deafened: false,
});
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
