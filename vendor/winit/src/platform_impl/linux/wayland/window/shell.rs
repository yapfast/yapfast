//! Yapfast port: what a window is to the compositor, an ordinary one
//! (`xdg_toplevel`) or a surface of wlr-layer-shell's overlay layer, which
//! the compositor keeps over every window, full-screen ones too.
//!
//! Every call a window takes that a layer surface has no word for (its
//! title, minimizing, decorations) does nothing on one.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use sctk::compositor::{CompositorState, Region};
use sctk::error::GlobalError;
use sctk::reexports::client::globals::GlobalList;
use sctk::reexports::client::protocol::wl_output::WlOutput;
use sctk::reexports::client::protocol::wl_seat::WlSeat;
use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::{Proxy, QueueHandle};
use sctk::reexports::protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface};
use sctk::shell::xdg::window::{DecorationMode, Window as Toplevel};
use sctk::shell::xdg::XdgSurface;
use sctk::shell::WaylandSurface;

use crate::platform_impl::wayland::state::WinitState;

/// The application ID whose windows are layer surfaces.
static APP_ID: OnceLock<String> = OnceLock::new();
/// The compositor has wlr-layer-shell.
static AVAILABLE: AtomicBool = AtomicBool::new(false);

pub fn set_app_id(app_id: String) {
    APP_ID.set(app_id).ok();
}

pub fn is_layer(app_id: &str) -> bool {
    available() && APP_ID.get().is_some_and(|layer| layer == app_id)
}

pub fn available() -> bool {
    AVAILABLE.load(Ordering::Relaxed)
}

/// Binds wlr-layer-shell where the compositor has it.
pub fn bind(globals: &GlobalList, queue_handle: &QueueHandle<WinitState>) -> Option<LayerShell> {
    let shell = LayerShell::bind(globals, queue_handle).ok();
    AVAILABLE.store(shell.is_some(), Ordering::Relaxed);
    shell
}

#[derive(Clone, Debug)]
pub enum ShellWindow {
    Toplevel(Toplevel),
    Layer(LayerSurface),
}

impl ShellWindow {
    /// A layer surface over the whole of the monitor the compositor picks,
    /// which is the one in use, letting the pointer and the keys through.
    pub fn layer(
        shell: &LayerShell,
        compositor: &CompositorState,
        surface: WlSurface,
        namespace: &str,
        queue_handle: &QueueHandle<WinitState>,
    ) -> Self {
        let layer = shell.create_layer_surface(
            queue_handle,
            surface,
            Layer::Overlay,
            Some(namespace),
            None,
        );
        Self::cover(&layer);
        // Under panels' room as well, not beside it.
        layer.set_exclusive_zone(-1);
        let window = Self::Layer(layer);
        window.take_input(false, compositor).ok();
        window
    }

    /// Has the surface take the pointer, or lets it through. A layer surface
    /// takes the keyboard with it, and gives both back.
    pub fn take_input(
        &self,
        take: bool,
        compositor: &CompositorState,
    ) -> Result<(), GlobalError> {
        let surface = self.wl_surface();
        if take {
            surface.set_input_region(None);
        } else {
            let region = Region::new(compositor)?;
            surface.set_input_region(Some(region.wl_region()));
        }
        if let Self::Layer(layer) = self {
            layer.set_keyboard_interactivity(if take {
                KeyboardInteractivity::Exclusive
            } else {
                KeyboardInteractivity::None
            });
        }
        Ok(())
    }

    /// Puts a layer surface over the whole of its monitor, as it opens.
    fn cover(layer: &LayerSurface) {
        layer.set_anchor(Anchor::all());
        layer.set_margin(0, 0, 0, 0);
        layer.set_size(0, 0);
    }

    /// Where a layer surface shorter than its monitor goes, from the
    /// monitor's top left.
    pub fn place(&self, x: i32, y: i32) {
        if let Self::Layer(layer) = self {
            layer.set_margin(y, 0, 0, x);
        }
    }

    /// Makes a layer surface as large as asked, held to its monitor's top
    /// left for [`Self::place`]. The compositor answers with a configure.
    pub fn shrink(&self, width: u32, height: u32) {
        if let Self::Layer(layer) = self {
            layer.set_anchor(Anchor::TOP | Anchor::LEFT);
            layer.set_size(width.max(1), height.max(1));
        }
    }

    pub fn is_layer(&self) -> bool {
        matches!(self, Self::Layer(_))
    }

    pub fn toplevel(&self) -> Option<&Toplevel> {
        match self {
            Self::Toplevel(window) => Some(window),
            Self::Layer(_) => None,
        }
    }

    pub fn toplevel_pointer(&self) -> Option<NonNull<c_void>> {
        NonNull::new(self.toplevel()?.xdg_toplevel().id().as_ptr().cast())
    }

    pub fn wl_surface(&self) -> &WlSurface {
        match self {
            Self::Toplevel(window) => window.wl_surface(),
            Self::Layer(layer) => layer.wl_surface(),
        }
    }

    pub fn commit(&self) {
        self.wl_surface().commit();
    }

    pub fn set_buffer_scale(&self, scale: u32) {
        let _ = match self {
            Self::Toplevel(window) => window.set_buffer_scale(scale),
            Self::Layer(layer) => layer.set_buffer_scale(scale),
        };
    }

    pub fn set_window_geometry(&self, x: i32, y: i32, width: i32, height: i32) {
        if let Some(window) = self.toplevel() {
            window.xdg_surface().set_window_geometry(x, y, width, height);
        }
    }

    pub fn set_app_id(&self, app_id: String) {
        if let Some(window) = self.toplevel() {
            window.set_app_id(app_id);
        }
    }

    pub fn set_title(&self, title: &str) {
        if let Some(window) = self.toplevel() {
            window.set_title(title);
        }
    }

    pub fn set_min_size(&self, size: Option<(u32, u32)>) {
        if let Some(window) = self.toplevel() {
            window.set_min_size(size);
        }
    }

    pub fn set_max_size(&self, size: Option<(u32, u32)>) {
        if let Some(window) = self.toplevel() {
            window.set_max_size(size);
        }
    }

    pub fn set_fullscreen(&self, output: Option<&WlOutput>) {
        if let Some(window) = self.toplevel() {
            window.set_fullscreen(output);
        }
    }

    pub fn unset_fullscreen(&self) {
        if let Some(window) = self.toplevel() {
            window.unset_fullscreen();
        }
    }

    pub fn set_maximized(&self) {
        match self {
            Self::Toplevel(window) => window.set_maximized(),
            Self::Layer(layer) => {
                Self::cover(layer);
                self.commit();
            },
        }
    }

    pub fn unset_maximized(&self) {
        if let Some(window) = self.toplevel() {
            window.unset_maximized();
        }
    }

    pub fn set_minimized(&self) {
        if let Some(window) = self.toplevel() {
            window.set_minimized();
        }
    }

    pub fn request_decoration_mode(&self, mode: Option<DecorationMode>) {
        if let Some(window) = self.toplevel() {
            window.request_decoration_mode(mode);
        }
    }

    pub fn resize(&self, seat: &WlSeat, serial: u32, edge: ResizeEdge) {
        if let Some(window) = self.toplevel() {
            window.resize(seat, serial, edge);
        }
    }

    pub fn move_(&self, seat: &WlSeat, serial: u32) {
        if let Some(window) = self.toplevel() {
            window.move_(seat, serial);
        }
    }

    pub fn show_window_menu(&self, seat: &WlSeat, serial: u32, position: (i32, i32)) {
        if let Some(window) = self.toplevel() {
            window.show_window_menu(seat, serial, position);
        }
    }
}
