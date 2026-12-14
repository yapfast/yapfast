//! Yapfast port (patch 47): winit requests a redraw for X11 Expose,
//! but by the time iced presents it looks like any other frame. Listen
//! for the same events on a separate connection so we never take events
//! from winit or replace its event mask.

use crate::graphics::compositor;
use raw_window_handle::RawWindowHandle;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt, EventMask};
use x11rb::rust_connection::RustConnection;

pub(super) enum Exposure {
    Other,
    Watching(Box<RustConnection>),
    Always,
}

impl Exposure {
    pub(super) fn new(window: &impl compositor::Window) -> Self {
        let id = match window.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Xlib(handle)) => handle.window as u32,
            Ok(RawWindowHandle::Xcb(handle)) => handle.window.get(),
            Ok(_) => return Self::Other,
            Err(_) => return Self::Always,
        };
        match watch(id) {
            Ok(connection) => Self::Watching(Box::new(connection)),
            Err(error) => {
                log::warn!("Cannot watch X11 exposures, presenting whole frames: {error}");
                Self::Always
            }
        }
    }

    /// Drain all exposures since the last frame without a server round trip.
    pub(super) fn take(&mut self) -> bool {
        let Self::Watching(connection) = self else {
            return matches!(self, Self::Always);
        };
        let mut exposed = false;
        loop {
            match connection.poll_for_event() {
                Ok(Some(Event::Expose(_))) => exposed = true,
                Ok(Some(_)) => {}
                Ok(None) => return exposed,
                Err(_) => {
                    *self = Self::Always;
                    return true;
                }
            }
        }
    }
}

fn watch(window: u32) -> Result<RustConnection, Box<dyn std::error::Error>> {
    let (connection, _) = x11rb::connect(None)?;
    let attributes = ChangeWindowAttributesAux::new().event_mask(EventMask::EXPOSURE);
    connection
        .change_window_attributes(window, &attributes)?
        .check()?;
    Ok(connection)
}

#[test]
#[ignore = "needs DISPLAY on a private X server such as Xvfb"]
fn exposures_require_one_whole_presentation_per_batch() -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::protocol::xproto::{CreateWindowAux, WindowClass};
    use x11rb::wrapper::ConnectionExt as _;

    let (client, screen) = x11rb::connect(None)?;
    let root = client.setup().roots[screen].root;
    let id = client.generate_id()?;
    client
        .create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            id,
            root,
            0,
            0,
            40,
            40,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().override_redirect(1),
        )?
        .check()?;
    let mut exposure = Exposure::Watching(Box::new(watch(id)?));
    assert!(!exposure.take());

    for _ in 0..2 {
        client.map_window(id)?.check()?;
        client.clear_area(true, id, 0, 0, 10, 10)?.check()?;
        client.clear_area(true, id, 20, 20, 10, 10)?.check()?;
        client.unmap_window(id)?.check()?;
        if let Exposure::Watching(connection) = &exposure {
            connection.sync()?;
        }
        assert!(exposure.take());
        assert!(!exposure.take());
    }
    Ok(())
}
