//! Blur behind the see-through window (Settings → Appearance →
//! See-through), asked of the desktop by the protocol each one offers:
//!
//! - Wayland: `ext-background-effect-v1`, here, on winit's connection (KWin
//!   and Hyprland, among others), and KDE's older `org_kde_kwin_blur`,
//!   which winit asks itself for the window's blur flag;
//! - X11: KWin's `_KDE_NET_WM_BLUR_BEHIND_REGION` on the window, where the
//!   window manager lists it as supported;
//! - Windows 11: the system backdrop, Acrylic, Mica or Mica Alt, with the
//!   frame extended over the whole window.
//!
//! None of them lets an app choose how strong the blur is, past Windows'
//! choice of material: the desktop blurs as it blurs its own.

use yapfast_iced::Backdrop;

/// Asks the desktop to blur behind `window`, with `backdrop` on Windows,
/// or to stop with none. `fresh` is a window just made, whose surface
/// takes its own blur object. Whether the desktop blurs it.
pub fn ask(
    window: &dyn yapfast_iced::Window,
    backdrop: Option<Backdrop>,
    fresh: bool,
) -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
        let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle()) else {
            return None;
        };
        match (display.as_raw(), handle.as_raw()) {
            (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) => {
                // SAFETY: winit's display and surface live while its window
                // does, which outlives this call; the blur object is made
                // again for each window made (`fresh`), before the old
                // surface's could be used.
                unsafe {
                    wayland::ask(
                        display.display.as_ptr(),
                        surface.surface.as_ptr(),
                        backdrop.is_some(),
                        fresh,
                    )
                }
            }
            (_, RawWindowHandle::Xlib(handle)) => x11(handle.window as u32, backdrop.is_some()),
            (_, RawWindowHandle::Xcb(handle)) => x11(handle.window.get(), backdrop.is_some()),
            _ => None,
        }
    }
    #[cfg(windows)]
    {
        let _ = fresh;
        let handle = window.window_handle().ok()?;
        let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return None;
        };
        windows(handle.hwnd.get() as _, backdrop)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (window, backdrop, fresh);
        Some(false)
    }
}

#[cfg(target_os = "linux")]
pub mod wayland {
    use std::{ffi::c_void, sync::Mutex};

    use wayland_client::{
        Connection, Dispatch, EventQueue, Proxy, QueueHandle,
        backend::{Backend, ObjectId},
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry::WlRegistry,
            wl_surface::WlSurface,
        },
    };
    use wayland_protocols::ext::background_effect::v1::client::{
        ext_background_effect_manager_v1::{self, Capability, ExtBackgroundEffectManagerV1},
        ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
    };

    /// What the compositor offers, as its globals and the manager's
    /// capabilities said.
    #[derive(Default)]
    pub struct State {
        /// The manager's capabilities include blur.
        pub blurs: bool,
    }

    /// The blur's own queue and objects on winit's connection.
    struct Blur {
        connection: Connection,
        queue: EventQueue<State>,
        state: State,
        compositor: Option<WlCompositor>,
        manager: Option<ExtBackgroundEffectManagerV1>,
        /// KDE's blur manager is offered: winit's blur flag asks it.
        kde: bool,
        /// The window's surface's blur object.
        effect: Option<ExtBackgroundEffectSurfaceV1>,
    }

    // SAFETY: only used under the mutex, on the window's thread.
    unsafe impl Send for Blur {}

    static BLUR: Mutex<Option<Blur>> = Mutex::new(None);

    /// Asks the compositor to blur all of `surface`, or none of it.
    ///
    /// # Safety
    ///
    /// `display` and `surface` are winit's, alive for this call, and
    /// `fresh` is true for a surface not asked before.
    pub unsafe fn ask(
        display: *mut c_void,
        surface: *mut c_void,
        on: bool,
        fresh: bool,
    ) -> Option<bool> {
        let mut held = BLUR.lock().ok()?;
        if held.is_none() {
            // SAFETY: the caller keeps the display connected.
            let connection =
                Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) });
            *held = Some(
                start(connection)
                    .map_err(|error| {
                        tracing::warn!(%error, "could not ask the compositor for blur");
                    })
                    .ok()?,
            );
        }
        let blur = held.as_mut()?;
        // Capabilities can change: the latest count.
        let _ = blur.queue.dispatch_pending(&mut blur.state);
        let (Some(manager), Some(compositor)) = (&blur.manager, &blur.compositor) else {
            return Some(blur.kde);
        };
        // SAFETY: the caller keeps the surface alive.
        let surface = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) }
            .and_then(|id| WlSurface::from_id(&blur.connection, id))
            .ok()?;
        let handle = blur.queue.handle();
        if fresh {
            // The old window's surface is gone and its object inert.
            if let Some(old) = blur.effect.take() {
                old.destroy();
            }
        }
        let effect = blur
            .effect
            .get_or_insert_with(|| manager.get_background_effect(&surface, &handle, ()));
        if on && blur.state.blurs {
            let region = compositor.create_region(&handle, ());
            region.add(0, 0, i32::MAX, i32::MAX);
            effect.set_blur_region(Some(&region));
            region.destroy();
        } else {
            effect.set_blur_region(None);
        }
        // The region is the surface's next commit's, which the window's next
        // frame makes.
        let _ = blur.connection.flush();
        Some(blur.state.blurs || blur.kde)
    }

    fn start(connection: Connection) -> Result<Blur, String> {
        let (globals, mut queue) =
            registry_queue_init::<State>(&connection).map_err(|error| error.to_string())?;
        let handle = queue.handle();
        let kde = globals.contents().with_list(|list| {
            list.iter()
                .any(|global| global.interface == "org_kde_kwin_blur_manager")
        });
        let manager: Option<ExtBackgroundEffectManagerV1> = globals.bind(&handle, 1..=1, ()).ok();
        let compositor: Option<WlCompositor> = globals.bind(&handle, 1..=6, ()).ok();
        let mut state = State::default();
        if manager.is_some() {
            // The capabilities come as the manager is bound.
            queue
                .roundtrip(&mut state)
                .map_err(|error| error.to_string())?;
        }
        tracing::info!(
            ext_background_effect = manager.is_some(),
            blurs = state.blurs,
            kde,
            "the compositor's blur behind windows"
        );
        Ok(Blur {
            connection,
            queue,
            state,
            compositor,
            manager,
            kde,
            effect: None,
        })
    }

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

    impl Dispatch<ExtBackgroundEffectManagerV1, ()> for State {
        fn event(
            state: &mut Self,
            _: &ExtBackgroundEffectManagerV1,
            event: ext_background_effect_manager_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
                state.blurs = flags
                    .into_result()
                    .is_ok_and(|flags| flags.contains(Capability::Blur));
            }
        }
    }

    macro_rules! no_events {
        ($($proxy:ty),*) => {$(
            impl Dispatch<$proxy, ()> for State {
                fn event(
                    _: &mut Self,
                    _: &$proxy,
                    _: <$proxy as Proxy>::Event,
                    _: &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                }
            }
        )*};
    }
    no_events!(WlCompositor, WlRegion, ExtBackgroundEffectSurfaceV1);
}

/// KWin's blur behind an X11 window: the property, empty for the whole
/// window, or none. Whether the window manager lists it as supported.
#[cfg(target_os = "linux")]
fn x11(window: u32, on: bool) -> Option<bool> {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode},
        wrapper::ConnectionExt as _,
    };
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let atom = |name: &[u8]| {
        connection
            .intern_atom(false, name)
            .ok()?
            .reply()
            .ok()
            .map(|reply| reply.atom)
    };
    let blur = atom(b"_KDE_NET_WM_BLUR_BEHIND_REGION")?;
    let listed = atom(b"_NET_SUPPORTED")?;
    let supported = connection
        .get_property(false, root, listed, AtomEnum::ATOM, 0, u32::MAX / 4)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .and_then(|reply| reply.value32().map(|mut atoms| atoms.any(|at| at == blur)))
        .unwrap_or(false);
    if on {
        connection
            .change_property32(PropMode::REPLACE, window, blur, AtomEnum::CARDINAL, &[])
            .ok()?;
    } else {
        connection.delete_property(window, blur).ok()?;
    }
    connection.flush().ok()?;
    Some(supported)
}

/// Windows 11's backdrop behind the window, over all of it, or none.
/// Whether Windows took it: builds before 22H2 refuse the attribute.
#[cfg(windows)]
fn windows(
    window: windows_sys::Win32::Foundation::HWND,
    backdrop: Option<Backdrop>,
) -> Option<bool> {
    use windows_sys::Win32::{
        Graphics::Dwm::{
            DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
            DWMWA_SYSTEMBACKDROP_TYPE, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute,
            DwmSetWindowAttribute,
        },
        UI::Controls::MARGINS,
    };
    let kind = match backdrop {
        None => DWMSBT_NONE,
        Some(Backdrop::Acrylic) => DWMSBT_TRANSIENTWINDOW,
        Some(Backdrop::Mica) => DWMSBT_MAINWINDOW,
        Some(Backdrop::MicaAlt) => DWMSBT_TABBEDWINDOW,
    };
    // The backdrop shows only where the frame is: over the whole window
    // while it's asked, back to the frame alone after.
    let all = if backdrop.is_some() { -1 } else { 0 };
    let margins = MARGINS {
        cxLeftWidth: all,
        cxRightWidth: all,
        cyTopHeight: all,
        cyBottomHeight: all,
    };
    // SAFETY: the handle is the window's, alive while iced runs this; the
    // attribute is a 4-byte DWM_SYSTEMBACKDROP_TYPE, as documented.
    let (frame, material) = unsafe {
        let frame = DwmExtendFrameIntoClientArea(window, &margins);
        let material = DwmSetWindowAttribute(
            window,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&raw const kind).cast(),
            std::mem::size_of_val(&kind) as u32,
        );
        (frame, material)
    };
    if frame < 0 || material < 0 {
        tracing::debug!(?backdrop, frame, material, "Windows rejected the backdrop");
        return Some(false);
    }
    // Window customizers can replace a successful request with DWMSBT_AUTO.
    // SAFETY: same live window and attribute as above, with a writable enum.
    let mut actual = DWMSBT_NONE;
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&raw mut actual).cast(),
            std::mem::size_of_val(&actual) as u32,
        )
    };
    if read >= 0 && actual != kind {
        tracing::warn!(
            ?backdrop,
            actual,
            "Windows backdrop was overridden; check window customization tools"
        );
        return None;
    }
    Some(true)
}
