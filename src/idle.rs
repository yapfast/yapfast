//! How long since anyone last used the computer: a key, a click or the
//! pointer moving, in any app, as Discord's client reads it from Electron's
//! `powerMonitor.getSystemIdleTime`. The window's own input says nothing of
//! someone playing a game or browsing beside it, and Discord counts them as
//! there.
//!
//! On Windows, `GetLastInputInfo`. On Linux, the first of these that works,
//! chosen once: on Wayland the compositor's `ext-idle-notify-v1` (with the
//! version that ignores idle inhibitors, so a playing video doesn't hold it
//! back), else GNOME's `org.gnome.Mutter.IdleMonitor`; on X11 the
//! screensaver extension's idle time, else GNOME's again. X11's is never
//! used on Wayland, where it only sees X apps' input. Where none answers,
//! none: the window's own input decides, as it did.

use std::time::Duration;

/// How long since anyone used the computer, or none where this build can't
/// tell. It may wait on D-Bus or the display, so it is read off the
/// window's thread.
pub fn time() -> Option<Duration> {
    #[cfg(windows)]
    return windows::time();
    #[cfg(target_os = "linux")]
    return linux::time();
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// The time between two readings of Windows' millisecond tick count, which
/// wraps every 49 days.
#[cfg(any(windows, test))]
fn since_tick(now: u32, then: u32) -> Duration {
    Duration::from_millis(u64::from(now.wrapping_sub(then)))
}

#[cfg(windows)]
mod windows {
    use std::time::Duration;

    use windows_sys::Win32::{
        System::SystemInformation::GetTickCount,
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };

    pub fn time() -> Option<Duration> {
        let mut last = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: cbSize is set, and the pointer is to `last` for the call.
        if unsafe { GetLastInputInfo(&raw mut last) } == 0 {
            return None;
        }
        // SAFETY: no arguments.
        let now = unsafe { GetTickCount() };
        Some(super::since_tick(now, last.dwTime))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{sync::Mutex, time::Duration};

    use x11rb::{
        connection::Connection as _, protocol::screensaver, rust_connection::RustConnection,
    };
    use zbus::blocking::Connection;

    const MUTTER: &str = "org.gnome.Mutter.IdleMonitor";
    const MUTTER_PATH: &str = "/org/gnome/Mutter/IdleMonitor/Core";
    /// How long a D-Bus call waits for its answer.
    const ANSWER: Duration = Duration::from_secs(2);

    /// Where the idle time comes from.
    enum Source {
        Wayland(wayland::Watch),
        Mutter(Connection),
        X11(Box<RustConnection>, u32),
        None,
    }

    /// Chosen by the first reading.
    static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

    pub fn time() -> Option<Duration> {
        let mut held = SOURCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match held.get_or_insert_with(open) {
            Source::Wayland(watch) => watch.idle(),
            Source::Mutter(connection) => mutter(connection),
            Source::X11(connection, root) => x11(connection, *root),
            Source::None => None,
        }
    }

    fn open() -> Source {
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
        let source = if on_wayland {
            wayland::watch()
                .map(Source::Wayland)
                .or_else(|| open_mutter().map(Source::Mutter))
        } else {
            open_x11()
                .map(|(connection, root)| Source::X11(Box::new(connection), root))
                .or_else(|| open_mutter().map(Source::Mutter))
        };
        let source = source.unwrap_or(Source::None);
        tracing::info!(
            source = match &source {
                Source::Wayland(_) => "ext-idle-notify-v1",
                Source::Mutter(_) => "org.gnome.Mutter.IdleMonitor",
                Source::X11(..) => "the X11 screensaver extension",
                Source::None => "none: the window's own input",
            },
            "how long since anyone used the computer"
        );
        source
    }

    fn open_mutter() -> Option<Connection> {
        let connection = zbus::blocking::connection::Builder::session()
            .ok()?
            .method_timeout(ANSWER)
            .build()
            .ok()?;
        mutter(&connection)?;
        Some(connection)
    }

    fn mutter(connection: &Connection) -> Option<Duration> {
        let reply = connection
            .call_method(Some(MUTTER), MUTTER_PATH, Some(MUTTER), "GetIdletime", &())
            .ok()?;
        let milliseconds: u64 = reply.body().deserialize().ok()?;
        Some(Duration::from_millis(milliseconds))
    }

    fn open_x11() -> Option<(RustConnection, u32)> {
        let (connection, screen) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots.get(screen)?.root;
        screensaver::query_version(&connection, 1, 1)
            .ok()?
            .reply()
            .ok()?;
        Some((connection, root))
    }

    fn x11(connection: &RustConnection, root: u32) -> Option<Duration> {
        let info = screensaver::query_info(connection, root)
            .ok()?
            .reply()
            .ok()?;
        Some(Duration::from_millis(info.ms_since_user_input.into()))
    }

    /// Wayland's `ext-idle-notify-v1` only says when input stops and when it
    /// starts again, so the time since is worked out from those.
    mod wayland {
        use std::{
            sync::{Arc, Mutex},
            time::{Duration, Instant},
        };

        use wayland_client::{
            Connection, Dispatch, Proxy, QueueHandle,
            globals::{GlobalListContents, registry_queue_init},
            protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
        };
        use wayland_protocols::ext::idle_notify::v1::client::{
            ext_idle_notification_v1::{self, ExtIdleNotificationV1},
            ext_idle_notifier_v1::ExtIdleNotifierV1,
        };

        /// How long without input before the compositor says so. Until then
        /// the time since reads as none at all, so it is exact once someone
        /// has been away this long and no more than this out before.
        const AFTER: Duration = Duration::from_secs(5);

        /// What the compositor has said.
        #[derive(Default)]
        pub(super) struct Tracker {
            /// When input stopped, once the compositor has said it did.
            stopped: Option<Instant>,
            /// The connection ended, and nothing more will be said.
            ended: bool,
        }

        impl Tracker {
            /// No input for [`AFTER`], as of `now`.
            pub(super) fn idled(&mut self, now: Instant) {
                self.stopped = Some(now.checked_sub(AFTER).unwrap_or(now));
            }

            /// Input again.
            pub(super) fn resumed(&mut self) {
                self.stopped = None;
            }

            /// How long since input, as of `now`; none when the compositor
            /// can't be heard any more.
            pub(super) fn idle(&self, now: Instant) -> Option<Duration> {
                if self.ended {
                    return None;
                }
                Some(self.stopped.map_or(Duration::ZERO, |stopped| {
                    now.saturating_duration_since(stopped)
                }))
            }
        }

        pub(super) struct Watch(Arc<Mutex<Tracker>>);

        impl Watch {
            pub(super) fn idle(&self) -> Option<Duration> {
                self.0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .idle(Instant::now())
            }
        }

        struct State(Arc<Mutex<Tracker>>);

        impl Dispatch<WlRegistry, GlobalListContents> for State {
            fn event(
                _: &mut Self,
                _: &WlRegistry,
                _: <WlRegistry as Proxy>::Event,
                _: &GlobalListContents,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<WlSeat, ()> for State {
            fn event(
                _: &mut Self,
                _: &WlSeat,
                _: <WlSeat as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<ExtIdleNotifierV1, ()> for State {
            fn event(
                _: &mut Self,
                _: &ExtIdleNotifierV1,
                _: <ExtIdleNotifierV1 as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<ExtIdleNotificationV1, ()> for State {
            fn event(
                state: &mut Self,
                _: &ExtIdleNotificationV1,
                event: ext_idle_notification_v1::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                let mut tracker = state
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match event {
                    ext_idle_notification_v1::Event::Idled => tracker.idled(Instant::now()),
                    ext_idle_notification_v1::Event::Resumed => tracker.resumed(),
                    _ => {}
                }
            }
        }

        /// Asks the compositor, on a connection of its own, to say when input
        /// stops and starts; none where it offers no such thing.
        pub(super) fn watch() -> Option<Watch> {
            let connection = Connection::connect_to_env().ok()?;
            let (globals, mut queue) = registry_queue_init::<State>(&connection).ok()?;
            let handle = queue.handle();
            let seat: WlSeat = globals.bind(&handle, 1..=1, ()).ok()?;
            let notifier: ExtIdleNotifierV1 = globals.bind(&handle, 1..=2, ()).ok()?;
            let milliseconds = AFTER.as_millis() as u32;
            // Version 2's ignores idle inhibitors, as Electron's reading of
            // the system does; version 1's only has the other.
            let notification = if notifier.version() >= 2 {
                notifier.get_input_idle_notification(milliseconds, &seat, &handle, ())
            } else {
                notifier.get_idle_notification(milliseconds, &seat, &handle, ())
            };
            let tracker = Arc::new(Mutex::new(Tracker::default()));
            let mut state = State(tracker.clone());
            queue.roundtrip(&mut state).ok()?;
            std::thread::Builder::new()
                .name("idle".into())
                .stack_size(256 * 1024)
                .spawn(move || {
                    let _held = (connection, seat, notifier, notification);
                    while queue.blocking_dispatch(&mut state).is_ok() {}
                    state
                        .0
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .ended = true;
                })
                .ok()?;
            Some(Watch(tracker))
        }

        #[cfg(test)]
        mod tests {
            use super::*;

            #[test]
            fn input_reads_as_no_time_until_the_compositor_says_it_stopped() {
                let start = Instant::now();
                let mut tracker = Tracker::default();
                assert_eq!(tracker.idle(start), Some(Duration::ZERO));
                tracker.idled(start + Duration::from_secs(30));
                // It said so 30 s in, after 5 s of nothing: 25 s in is where
                // the last input was.
                assert_eq!(
                    tracker.idle(start + Duration::from_secs(40)),
                    Some(Duration::from_secs(15))
                );
                tracker.resumed();
                assert_eq!(
                    tracker.idle(start + Duration::from_secs(41)),
                    Some(Duration::ZERO)
                );
            }

            #[test]
            fn a_connection_that_ended_tells_nothing() {
                let tracker = Tracker {
                    ended: true,
                    ..Tracker::default()
                };
                assert_eq!(tracker.idle(Instant::now()), None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tick_count_wraps_without_a_huge_idle_time() {
        assert_eq!(since_tick(5_000, 2_000), Duration::from_secs(3));
        // 3 s across the 49-day wrap.
        assert_eq!(since_tick(1_000, u32::MAX - 1_999), Duration::from_secs(3));
    }

    /// Leave the keyboard and mouse alone for ten seconds, then touch them.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    #[ignore = "reads the real desktop's idle time for 40 s"]
    fn the_desktops_idle_time_over_40_seconds() {
        let mut was_idle = false;
        for _ in 0..40 {
            let idle = time().expect("this desktop must report idle time");
            if was_idle && idle < Duration::from_secs(2) {
                return;
            }
            was_idle |= idle >= Duration::from_secs(5);
            std::thread::sleep(Duration::from_secs(1));
        }
        panic!("expected at least five seconds idle followed by input within 40 seconds");
    }
}
