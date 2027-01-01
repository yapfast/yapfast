//! What the chosen microphone does itself of what Yapfast does to a voice,
//! as its maker's app says over Discord's RPC: twice sounds worse than once,
//! so Yapfast leaves it to the microphone.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

const ECHO: u8 = 1;
const NOISE: u8 = 2;
const GAIN: u8 = 4;

static DOES: AtomicU8 = AtomicU8::new(0);
static RECORDS: AtomicBool = AtomicBool::new(true);

/// What a microphone does itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Does {
    pub cancel_echo: bool,
    pub suppress_noise: bool,
    pub control_gain: bool,
}

/// A call going on takes it at its next block.
pub(crate) fn set(does: Does) {
    let flag = |on, bit| if on { bit } else { 0 };
    DOES.store(
        flag(does.cancel_echo, ECHO)
            | flag(does.suppress_noise, NOISE)
            | flag(does.control_gain, GAIN),
        Ordering::Relaxed,
    );
}

/// Whether the microphone chosen is the one recording, rather than the
/// system's own in its place while it's gone.
pub(crate) fn set_records(chosen: bool) {
    RECORDS.store(chosen, Ordering::Relaxed);
}

/// Taken by the tests that open a microphone, or need the one chosen to
/// record, as only one at a time can say whether it does.
#[cfg(test)]
pub(crate) fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) fn records() -> bool {
    RECORDS.load(Ordering::Relaxed)
}

fn does(what: u8) -> bool {
    DOES.load(Ordering::Relaxed) & what != 0 && RECORDS.load(Ordering::Relaxed)
}

pub(crate) fn cancels_echo() -> bool {
    does(ECHO)
}

pub(crate) fn suppresses_noise() -> bool {
    does(NOISE)
}

pub(crate) fn controls_gain() -> bool {
    does(GAIN)
}
