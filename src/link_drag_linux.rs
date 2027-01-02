//! Export a web link using the desktop's native drag protocol.

use anyhow::{Context, Result};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

mod x11;

pub fn start(window: &dyn yapfast_iced::Window, link: &str) -> Result<()> {
    match (
        window
            .display_handle()
            .ok()
            .context("display handle is unavailable")?
            .as_raw(),
        window
            .window_handle()
            .ok()
            .context("window handle is unavailable")?
            .as_raw(),
    ) {
        (RawDisplayHandle::Wayland(_), RawWindowHandle::Wayland(handle)) => {
            smithay_clipboard::drag_link(handle.surface.as_ptr() as usize, link.to_owned());
        }
        (RawDisplayHandle::Xlib(display), RawWindowHandle::Xlib(handle)) => {
            let display = display.display.context("X11 display is unavailable")?;
            x11::start(display, handle.window as u32, link)?;
        }
        _ => (),
    }
    Ok(())
}
