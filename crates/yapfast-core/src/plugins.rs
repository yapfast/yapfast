//! Plugins, as the application has them: the state a session keeps, the bridge
//! to the helper process, and the places the rest of the application asks what
//! the plugins want of it.
//!
//! What a plugin *is* — its manifest, its settings, the store it is installed
//! into, what it may do and reach, and what the Plugins page shows — is
//! `yapfast-plugins`, which knows about plugins and nothing about Yapfast. What
//! is here is the other half: [`state::PluginState`] holds a session's plugins
//! and answers for them, [`world`] hands a plugin the application's own state as
//! the value the wire carries, [`audio`] gives it the sounds and recordings only
//! the application has, and [`bridge`] runs the helper and its sessions. Both
//! halves are re-exported through this module, so `crate::plugins::page` and
//! `crate::plugins::state` read alike where the application uses them.
//!
//! Nothing in this half runs while no plugin is enabled:
//! [`state::PluginState`] is `None` in the application's state, and every tap
//! point in the send path, the event path and the menus checks that before it
//! looks at anything else.
//!
//! The parent holds the Discord token, the network stack and the consent
//! dialogs; the helper holds only JavaScript and its scheduler. A guest's host
//! call therefore crosses the pipe to be answered here.
//!
//! ```text
//! application  ──Action::Plugin──▶  PluginState  ──frames──▶  helper
//!      ▲                                │                        │
//!      └──────Effect::Plugin────────────┘◀───────frames───────────┘
//! ```

pub mod audio;
pub mod dress;
pub mod identity;
pub mod presence;
pub mod recorder;
pub mod retention;
pub mod state;
pub mod tasks;
pub mod world;

// The plugin system's own knowledge, which the application names through this
// module as well: one import path for both halves.
pub use yapfast_plugins::*;

pub use state::PluginState;

/// Started with `--no-plugins`, the way back from an interface a plugin
/// made unusable: no plugin's `ui` section applies, and which plugins are
/// enabled stays. [`crate::cli::parse_no_plugins`] reads the flag.
pub fn safe_mode() -> bool {
    !crate::cli::plugins_allowed()
}

/// The plugins in the folder [`FOLDER_VARIABLE`] names: none when it names
/// none, or in safe mode.
pub fn load_from_environment() -> Vec<Found> {
    yapfast_plugins::load_from_environment(safe_mode())
}

/// Safe mode's watch over the run (`safe_mode`): a panic is written into
/// the record with the plugin it happened in, and the system ending Yapfast
/// while nothing hangs (on Linux and macOS a signal, for a logout, a shutdown or
/// Ctrl+C; on Windows a sign-out, a shutdown or an installer closing it) ends
/// the record cleanly, so a computer turned off with Yapfast open doesn't ask
/// about plugins at the next start. Called once, on the window's thread,
/// before the window opens.
pub fn watch_the_run() {
    safe_mode::watch_panics();
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    signals::install();
    #[cfg(windows)]
    session_end::install();
}

/// The run ends on purpose: its safe-mode record goes, so the next start
/// finds nothing to ask about.
pub fn run_ended() {
    safe_mode::end_all();
}

/// Windows ends a program at a sign-out or shutdown without returning from
/// its message loop, after telling its top-level windows. winit doesn't pass
/// that on, and closed to the tray Yapfast has no window of its own.
#[cfg(windows)]
mod session_end {
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, GWLP_WNDPROC, SetWindowLongPtrW, WINDOW_EX_STYLE,
                WM_ENDSESSION, WS_OVERLAPPED,
            },
        },
        core::w,
    };

    /// Ends the record when the session does end (`wparam` is zero when
    /// something called it off), unless the window hangs on a plugin.
    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_ENDSESSION && wparam.0 != 0 && !super::safe_mode::hung_now() {
            super::safe_mode::end_all();
        }
        // SAFETY: the arguments are the ones Windows called this with.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// Makes a hidden window for the program's life, on the calling thread,
    /// whose messages winit's loop handles. It is a top-level window: a
    /// message-only one isn't told that the session ends.
    pub fn install() {
        // SAFETY: a window of a system class that is never shown, and a
        // procedure with the signature Windows calls.
        unsafe {
            match CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            ) {
                Ok(window) => {
                    SetWindowLongPtrW(window, GWLP_WNDPROC, procedure as *const () as isize);
                }
                Err(error) => {
                    tracing::warn!(%error, "could not watch for the end of the Windows session");
                }
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod signals {
    /// Deletes the record unless the window hangs on a plugin, then lets the
    /// signal do what it did before: `SA_RESETHAND` put the default back, so
    /// raising it again ends the process as it would have.
    extern "C" fn ended(signal: libc::c_int) {
        // Two atomic loads and two `unlink`s: all safe in a signal handler.
        if !super::safe_mode::hung_now()
            && let Some((record, lock)) = super::safe_mode::ending_files()
        {
            // SAFETY: both are NUL-terminated paths that live for the
            // program's life (a `OnceLock`), and `unlink` is
            // async-signal-safe.
            unsafe {
                libc::unlink(record.as_ptr());
                libc::unlink(lock.as_ptr());
            }
        }
        // SAFETY: `raise` is async-signal-safe.
        unsafe {
            libc::raise(signal);
        }
    }

    /// Takes the three signals a desktop or a terminal ends a program with,
    /// each only while nobody else has: a handler someone installed keeps
    /// its signal.
    pub fn install() {
        for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            // SAFETY: `sigaction` with zeroed structs and an empty mask is
            // the documented way to read and set a disposition; the handler
            // only does async-signal-safe work.
            unsafe {
                let mut before: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, std::ptr::null(), &mut before) != 0
                    || before.sa_sigaction != libc::SIG_DFL
                {
                    continue;
                }
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = ended as extern "C" fn(libc::c_int) as usize;
                action.sa_flags = libc::SA_RESETHAND;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    }
}
