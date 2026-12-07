//! Files dragged onto the window from a file manager. winit reports them on
//! X11 and Windows. On Wayland, the clipboard's data device reports them.

/// Where the pointer is over a window, for the drags winit reports without
/// it: on X11 and Windows. One is made for each drag and asked while the
/// files hover.
pub struct Pointer {
    source: Source,
    /// The window's scale, from its physical pixels to its logical ones.
    scale: f64,
}

enum Source {
    /// A connection of its own, and the window.
    #[cfg(target_os = "linux")]
    X11(x11rb::rust_connection::RustConnection, u32),
    #[cfg(windows)]
    Win32(isize),
}

impl Pointer {
    /// For `window`, whose physical pixels are `scale` of its logical ones.
    pub fn of(
        window: &(impl raw_window_handle::HasWindowHandle + ?Sized),
        scale: f64,
    ) -> Option<Self> {
        use raw_window_handle::RawWindowHandle;
        let handle = window.window_handle().ok()?.as_raw();
        let source = match handle {
            #[cfg(target_os = "linux")]
            RawWindowHandle::Xlib(handle) => Self::x11(handle.window as u32)?,
            #[cfg(target_os = "linux")]
            RawWindowHandle::Xcb(handle) => Self::x11(handle.window.get())?,
            #[cfg(windows)]
            RawWindowHandle::Win32(handle) => Source::Win32(handle.hwnd.get()),
            _ => return None,
        };
        Some(Self { source, scale })
    }

    #[cfg(target_os = "linux")]
    fn x11(window: u32) -> Option<Source> {
        match x11rb::connect(None) {
            Ok((connection, _)) => Some(Source::X11(connection, window)),
            Err(error) => {
                tracing::warn!(%error, "could not follow files dragged over the window");
                None
            }
        }
    }

    /// Where it is now, unless the platform won't say.
    pub fn at(&self) -> Option<(f64, f64)> {
        let (x, y) = match &self.source {
            #[cfg(target_os = "linux")]
            Source::X11(connection, window) => {
                use x11rb::protocol::xproto::ConnectionExt;
                let pointer = connection.query_pointer(*window).ok()?.reply().ok()?;
                (f64::from(pointer.win_x), f64::from(pointer.win_y))
            }
            #[cfg(windows)]
            Source::Win32(hwnd) => {
                use windows_sys::Win32::Foundation::POINT;
                use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
                use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
                let mut point = POINT { x: 0, y: 0 };
                // SAFETY: point is writable for the duration of the call.
                if unsafe { GetCursorPos(&mut point) } == 0 {
                    return None;
                }
                // SAFETY: point is writable. An invalid window handle makes
                // ScreenToClient report failure.
                if unsafe { ScreenToClient(*hwnd as _, &mut point) } == 0 {
                    return None;
                }
                (f64::from(point.x), f64::from(point.y))
            }
        };
        Some((x / self.scale, y / self.scale))
    }
}
