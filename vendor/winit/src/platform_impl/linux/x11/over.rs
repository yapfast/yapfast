//! Yapfast port: windows over full-screen games. The window manager keeps an
//! override-redirect window where it was put, so one of these covers its
//! monitor, stays over what's under it, and lets the pointer and the keyboard
//! through until it's asked to take both.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use tracing::debug;
use x11rb::protocol::xproto::{self, ConnectionExt as _};

use super::{X11Error, XConnection};

static APP_ID: OnceLock<String> = OnceLock::new();
/// Whether the event loop is on X11 with a compositing manager, without
/// which a transparent window is black.
static AVAILABLE: AtomicBool = AtomicBool::new(false);

pub fn set_app_id(app_id: String) {
    let _ = APP_ID.set(app_id);
}

pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}

/// Whether windows of `app_id` are such windows.
pub fn is_over(app_id: &str) -> bool {
    available() && APP_ID.get().is_some_and(|over| over == app_id)
}

/// The event loop is on X11: whether something composites the screen, by
/// who has the selection EWMH names for it.
pub(super) fn look(xconn: &XConnection) {
    let composited = || -> Result<bool, X11Error> {
        let connection = xconn.xcb_connection();
        let name = format!("_NET_WM_CM_S{}", xconn.default_screen_index());
        let selection = connection.intern_atom(false, name.as_bytes())?.reply()?.atom;
        Ok(connection.get_selection_owner(selection)?.reply()?.owner != x11rb::NONE)
    };
    AVAILABLE.store(composited().unwrap_or(false), Ordering::Relaxed);
}

/// The monitor a window covers, in pixels, and who had the keyboard before it.
#[derive(Debug)]
pub struct Over {
    pub at: (i32, i32),
    pub size: (u32, u32),
    before: Mutex<Option<xproto::Window>>,
}

impl Over {
    pub fn new(at: (i32, i32), size: (u32, u32)) -> Self {
        Self { at, size, before: Mutex::new(None) }
    }

    /// Gives `window` the keyboard, or gives it back to who had it. A game
    /// that grabbed the pointer lets go of it as it loses the keyboard.
    pub fn take_keyboard(&self, xconn: &XConnection, window: xproto::Window, take: bool) {
        let result = || -> Result<(), X11Error> {
            let connection = xconn.xcb_connection();
            let has = connection.get_input_focus()?.reply()?.focus;
            let mut before = self.before.lock().unwrap();
            let next = if take {
                if has != window {
                    *before = Some(has);
                }
                window
            } else {
                match before.take() {
                    // Someone else took it since: it's theirs.
                    _ if has != window => return Ok(()),
                    Some(before) => before,
                    None => xproto::InputFocus::POINTER_ROOT.into(),
                }
            };
            connection
                .set_input_focus(xproto::InputFocus::POINTER_ROOT, next, x11rb::CURRENT_TIME)?
                .check()?;
            Ok(())
        };
        if let Err(error) = result() {
            debug!("couldn't move the keyboard's focus: {error}");
        }
    }

    /// Puts `window` over every other.
    pub fn raise(xconn: &XConnection, window: xproto::Window) {
        let above = xproto::ConfigureWindowAux::new().stack_mode(xproto::StackMode::ABOVE);
        if let Ok(cookie) = xconn.xcb_connection().configure_window(window, &above) {
            cookie.ignore_error();
        }
        let _ = xconn.flush_requests();
    }
}
