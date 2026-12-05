//! Files and website links dragged onto the window. X11 gets file drops
//! from winit, Windows uses an OLE target, and Wayland uses a data device
//! on winit's connection.

use std::path::PathBuf;

#[cfg(any(windows, target_os = "linux"))]
fn website_links(list: &str) -> String {
    let mut links = String::new();
    for line in list.lines().map(str::trim) {
        if !line.split_once("://").is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
        }) || line.chars().any(char::is_whitespace)
            || !url::Url::parse(line).is_ok_and(|url| url.has_host())
        {
            continue;
        }
        if !links.is_empty() {
            links.push('\n');
        }
        links.push_str(line);
    }
    links
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::website_links;

    #[test]
    fn drop_extracts_only_website_links_and_preserves_their_spelling() {
        let list = concat!(
            "# browser\r\nfile:///tmp/picture.png\r\n",
            "https://example.org/a%20b#anchor\r\nhttps://\r\n",
            "https://example.org unrelated text\r\nhttp://example.net/path?q=1",
        );
        assert_eq!(
            website_links(list),
            "https://example.org/a%20b#anchor\nhttp://example.net/path?q=1",
        );
    }
}

#[cfg(windows)]
pub mod windows;

/// A drag over the window.
#[cfg_attr(
    windows,
    allow(
        dead_code,
        reason = "on Windows this type reports only the pointer position"
    )
)]
pub enum Drag {
    /// Files came over the window.
    Entered,
    /// The pointer dragging them is here, in the window's logical pixels as
    /// the platform has them, before Yapfast's zoom.
    Moved { x: f64, y: f64 },
    /// They left it, or the drag ended elsewhere.
    Left,
    /// They were let go over it.
    Dropped(Vec<PathBuf>),
    #[cfg(target_os = "linux")]
    Links(String),
}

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
    pub fn at(&self) -> Option<Drag> {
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
        Some(Drag::Moved {
            x: x / self.scale,
            y: y / self.scale,
        })
    }
}

#[cfg(target_os = "linux")]
pub mod wayland {
    //! A `wl_data_device` for the seat, on winit's `wl_display` but on a
    //! queue of its own, which a thread dispatches: winit reads the socket
    //! and libwayland queues these events for the thread. It takes
    //! `text/uri-list` on a drop. There's a device for each seat, not for a
    //! window, so a window made again needs nothing new.

    use std::io::Read;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
    use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
    use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};

    use super::Drag;

    const URI_LIST: &str = "text/uri-list";

    /// Watches for URIs dragged over Yapfast's windows on the connection whose
    /// `wl_display` this is, reporting each step to `report` from a thread.
    ///
    /// # Safety
    ///
    /// `display` is a live `wl_display`, which stays connected while the
    /// process runs, as winit's does for its event loop's life.
    pub unsafe fn watch(
        display: std::ptr::NonNull<std::ffi::c_void>,
        report: impl Fn(Drag) + Send + 'static,
    ) {
        let display = display.as_ptr() as usize;
        let thread = std::thread::Builder::new()
            .name("yapfast-drop".into())
            // It keeps little: the device, an offer, and a dropped list.
            .stack_size(128 * 1024)
            .spawn(move || {
                // SAFETY: the caller keeps the display connected.
                let backend = unsafe {
                    wayland_backend::client::Backend::from_foreign_display(display as *mut _)
                };
                let connection = Connection::from_backend(backend);
                tracing::debug!("watching for files dropped on the window");
                let mut queue = connection.new_event_queue();
                connection.display().get_registry(&queue.handle(), ());
                let mut state = State {
                    report: Box::new(report),
                    connection,
                    manager: None,
                    seats: Vec::new(),
                    offer: None,
                    left: None,
                };
                loop {
                    if let Err(error) = queue.blocking_dispatch(&mut state) {
                        tracing::warn!(%error, "files can no longer be dropped on the window");
                        return;
                    }
                }
            });
        if let Err(error) = thread {
            tracing::warn!(%error, "could not watch for files dropped on the window");
        }
    }

    struct State {
        report: Box<dyn Fn(Drag) + Send>,
        connection: Connection,
        manager: Option<WlDataDeviceManager>,
        /// Seats announced before the manager, waiting for it.
        seats: Vec<WlSeat>,
        /// The offer over a window, and whether it has a URI list.
        offer: Option<(WlDataOffer, bool)>,
        /// The offer a drag left with, kept until the next drag comes: Weston
        /// cancels a drag whose last offer is destroyed before another
        /// client's takes its place.
        left: Option<WlDataOffer>,
    }

    /// Whether an offer has a URI list.
    #[derive(Default)]
    struct Offered(AtomicBool);

    impl Dispatch<WlRegistry, ()> for State {
        fn event(
            state: &mut Self,
            registry: &WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            queue: &QueueHandle<Self>,
        ) {
            let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = event
            else {
                return;
            };
            match interface.as_str() {
                // Version 3 for the actions a drop needs agreed.
                "wl_data_device_manager" if state.manager.is_none() => {
                    state.manager = Some(registry.bind(name, version.min(3), queue, ()));
                }
                "wl_seat" => state.seats.push(registry.bind(name, 1, queue, ())),
                _ => return,
            }
            if let Some(manager) = &state.manager {
                for seat in state.seats.drain(..) {
                    manager.get_data_device(&seat, queue, ());
                }
            }
        }
    }

    impl Dispatch<WlDataDevice, ()> for State {
        fn event(
            state: &mut Self,
            _: &WlDataDevice,
            event: wl_data_device::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_data_device::Event::Enter {
                    serial,
                    x,
                    y,
                    id: Some(offer),
                    ..
                } => {
                    let supported = offer
                        .data::<Offered>()
                        .is_some_and(|offered| offered.0.load(Ordering::Relaxed));
                    if supported {
                        offer.accept(serial, Some(URI_LIST.into()));
                        if offer.version() >= 3 {
                            offer.set_actions(DndAction::Copy, DndAction::Copy);
                        }
                        // Where first, so the window shows the right place.
                        (state.report)(Drag::Moved { x, y });
                        (state.report)(Drag::Entered);
                    } else {
                        offer.accept(serial, None);
                    }
                    let old = state.offer.replace((offer, supported));
                    for old in [old.map(|(old, _)| old), state.left.take()]
                        .into_iter()
                        .flatten()
                    {
                        old.destroy();
                    }
                }
                wl_data_device::Event::Motion { x, y, .. } => {
                    if state
                        .offer
                        .as_ref()
                        .is_some_and(|(_, supported)| *supported)
                    {
                        (state.report)(Drag::Moved { x, y });
                    }
                }
                wl_data_device::Event::Leave => {
                    if let Some((offer, supported)) = state.offer.take() {
                        state.left = Some(offer);
                        if supported {
                            (state.report)(Drag::Left);
                        }
                    }
                }
                wl_data_device::Event::Drop => {
                    if let Some((offer, supported)) = state.offer.take() {
                        let list = supported.then(|| state.receive(&offer));
                        if supported && offer.version() >= 3 {
                            offer.finish();
                        }
                        offer.destroy();
                        if let Some(list) = list {
                            let paths = crate::paste::files(&list);
                            let links = super::website_links(&list);
                            if !paths.is_empty() {
                                (state.report)(Drag::Dropped(paths));
                            }
                            if !links.is_empty() {
                                (state.report)(Drag::Links(links));
                            }
                            (state.report)(Drag::Left);
                        }
                    }
                }
                // The clipboard's offers: Yapfast reads the clipboard elsewhere.
                wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
                _ => {}
            }
        }

        event_created_child!(State, WlDataDevice, [
            wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Offered::default()),
        ]);
    }

    impl State {
        /// The URIs a dropped offer lists. The source writes them to a pipe,
        /// read here as the source sends them.
        fn receive(&self, offer: &WlDataOffer) -> String {
            let Ok((mut reader, writer)) = std::io::pipe() else {
                return String::new();
            };
            offer.receive(URI_LIST.into(), std::os::fd::AsFd::as_fd(&writer));
            drop(writer);
            if let Err(error) = self.connection.flush() {
                tracing::warn!(%error, "could not ask for the dropped files");
                return String::new();
            }
            let mut list = String::new();
            match reader.read_to_string(&mut list) {
                Ok(_) => list,
                Err(error) => {
                    tracing::warn!(%error, "could not read the dropped files");
                    String::new()
                }
            }
        }
    }

    impl Dispatch<WlDataOffer, Offered> for State {
        fn event(
            _: &mut Self,
            _: &WlDataOffer,
            event: wl_data_offer::Event,
            offered: &Offered,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_data_offer::Event::Offer { mime_type } = event
                && mime_type == URI_LIST
            {
                offered.0.store(true, Ordering::Relaxed);
            }
        }
    }

    impl Dispatch<WlDataDeviceManager, ()> for State {
        fn event(
            _: &mut Self,
            _: &WlDataDeviceManager,
            _: <WlDataDeviceManager as Proxy>::Event,
            _: &(),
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
}
