//! Whether someone is using the computer, judged as Discord's client
//! judges it: a key, a click or the wheel in Yapfast's window counts, a
//! passing pointer doesn't, and neither does anything done in another app
//! on its own; but Discord's desktop client also asks the system how long
//! it has been since anyone used it, so playing a game beside it counts
//! too ([`Desktop::system_idle`]). Once nobody has for [`QUIET`], Discord
//! hears since when (`Action::Inactive`, with Settings' Show idle), and
//! goes AFK and then idle on its own clock; moving pictures hold still
//! until someone is back ([`pictures::plays`]). Where the build can't ask
//! the system, only the window's input counts.
//!
//! Input in the window while someone is using it costs no message: the
//! event filter notes the time in [`LAST_USE`], and one timer, due
//! [`QUIET`] after the last check, reads it with the system's. Once quiet,
//! the window's first input comes as a message, and so does the system's:
//! it is read every [`POLL`] while the build can ask it.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use iced::{Subscription, Task};
use yapfast_core::application::Action;

use crate::app::{App, Message};

/// How long without input before Yapfast tells Discord. Discord's shortest
/// AFK timeout that matters is a minute; its timeouts count from the last
/// input, not from this.
pub const QUIET: Duration = Duration::from_secs(15);

/// How often the system is asked while quiet, whether anyone is back in
/// another app.
const POLL: Duration = Duration::from_secs(5);

/// How far past the start of the quiet an input has to be to count as
/// someone back: the readings of the system's idle time differ by a tick.
const SLACK_MS: u64 = 2_000;

/// When someone last used the window, in Unix milliseconds.
pub(crate) static LAST_USE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// The timer of the watch that started as the number says: ask the
    /// system how long it has been since anyone used it.
    Check(u32),
    /// The system's answer, to that watch's question: how long since anyone
    /// used the computer, or none where it can't say.
    Read(u32, Option<Duration>),
    /// Someone used the window after it went quiet.
    Used,
}

/// Whether Discord heard nobody is using the computer.
#[derive(Default)]
pub struct Away {
    pub inactive: bool,
    /// When the last input was before it went quiet, in Unix milliseconds,
    /// while [`Away::inactive`].
    pub(crate) since: u64,
    /// Which watch is running: someone back starts a new one, and the
    /// timers and answers of the old one are let go.
    pub(crate) watch: u32,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// Whether a window event is input Discord's web client counts as someone
/// using it: a key pressed, a button released, or the wheel.
fn is_use(event: &iced::Event) -> bool {
    use iced::{keyboard, mouse};
    matches!(
        event,
        iced::Event::Keyboard(keyboard::Event::KeyPressed { .. })
            | iced::Event::Mouse(
                mouse::Event::ButtonReleased(_) | mouse::Event::WheelScrolled { .. }
            )
    )
}

/// What a reading of the last input comes to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Someone is using it: look again when it could have gone quiet.
    Busy(Duration),
    /// Nobody has since then, in Unix milliseconds.
    Quiet(u64),
    /// Someone is back.
    Back,
    /// Nobody is yet.
    Away,
}

/// When the last input was, in Unix milliseconds, of the window's and of the
/// system's idle time, as read at `now`: the later.
pub(crate) fn last_input(window: u64, system: Option<Duration>, now: u64) -> u64 {
    system.map_or(window, |idle| {
        window.max(now.saturating_sub(idle.as_millis() as u64))
    })
}

/// Whether the last input at `last` means nobody is using the computer at
/// `now`, given since when it was quiet if it was.
pub(crate) fn judge(quiet_since: Option<u64>, last: u64, now: u64) -> Verdict {
    match quiet_since {
        None => {
            let quiet = Duration::from_millis(now.saturating_sub(last));
            if quiet < QUIET {
                Verdict::Busy(QUIET - quiet)
            } else {
                Verdict::Quiet(last)
            }
        }
        Some(since) if last > since + SLACK_MS => Verdict::Back,
        Some(_) => Verdict::Away,
    }
}

/// Watches for nobody using the computer, from now.
pub fn watch_away() -> Task<Message> {
    LAST_USE.store(now(), Ordering::Relaxed);
    crate::after(QUIET, Message::Away(Event::Check(0)))
}

/// Asks the system, off the window's thread, as its answer may wait on D-Bus
/// or the display.
fn ask(watch: u32) -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(|| crate::desktop::desktop().system_idle())
                .await
                .ok()
                .flatten()
        },
        move |idle| Message::Away(Event::Read(watch, idle)),
    )
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Check(watch) if watch != app.away.watch => Task::none(),
        Event::Check(watch) => ask(watch),
        Event::Read(watch, _) if watch != app.away.watch => Task::none(),
        Event::Read(watch, system) => {
            let now = now();
            let last = last_input(LAST_USE.load(Ordering::Relaxed), system, now);
            let quiet_since = app.away.inactive.then_some(app.away.since);
            // Without the system's answer nothing is read while quiet: the
            // window's first input ends it.
            let again = || {
                if system.is_some() {
                    crate::after(POLL, Message::Away(Event::Check(watch)))
                } else {
                    Task::none()
                }
            };
            match judge(quiet_since, last, now) {
                Verdict::Busy(wait) => crate::after(wait, Message::Away(Event::Check(watch))),
                Verdict::Quiet(since) => {
                    app.away.inactive = true;
                    app.away.since = since;
                    tracing::debug!(since, system = ?system, "nobody is using the computer");
                    tell_away(app);
                    again()
                }
                Verdict::Away => again(),
                Verdict::Back => back(app),
            }
        }
        Event::Used => {
            LAST_USE.store(now(), Ordering::Relaxed);
            if !app.away.inactive {
                return Task::none();
            }
            back(app)
        }
    }
}

/// Someone is using the computer again: Discord hears, and a new watch
/// starts.
fn back(app: &mut App) -> Task<Message> {
    tracing::debug!("someone is using the computer again");
    app.away.inactive = false;
    app.away.watch = app.away.watch.wrapping_add(1);
    tell_away(app);
    Task::batch([
        app.sync(),
        crate::after(QUIET, Message::Away(Event::Check(app.away.watch))),
    ])
}

/// Tells Discord again, as Show idle changed.
pub fn idle_setting_changed(app: &mut App) {
    if app.away.inactive {
        tell_away(app);
    }
}

fn tell_away(app: &mut App) {
    let since = app.away.inactive.then_some(app.away.since);
    let show_idle = app.layout.prefs.show_idle.unwrap_or(true);
    app.client.dispatch(Action::Inactive { since, show_idle });
}

/// The window's input: noted without a message while someone is using
/// it, and the first once it went quiet as [`Event::Used`].
pub fn away_subscription(app: &App) -> Subscription<Message> {
    if app.away.inactive {
        iced::event::listen_with(|event, _, _| is_use(&event).then_some(Message::Away(Event::Used)))
    } else {
        iced::event::listen_with(|event, _, _| {
            if is_use(&event) {
                LAST_USE.store(now(), Ordering::Relaxed);
            }
            None
        })
    }
}
