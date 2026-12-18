//! AppKit's menu bar status item, owned by the window's event loop.

use std::{ffi::c_void, ptr::NonNull};

use super::{Artwork, Choice, Chosen, Shown};

unsafe extern "C" {
    fn yapfast_install_window_menu();
    fn yapfast_status_item_new(
        callback: extern "C" fn(*const c_void, i32),
        context: *const c_void,
    ) -> *mut c_void;
    fn yapfast_status_item_set_icon(item: *mut c_void, png: *const u8, len: usize);
    fn yapfast_status_item_show(item: *mut c_void, unread: u8, call: bool);
    fn yapfast_status_item_drop(item: *mut c_void);
}

/// Adds macOS' Window menu with Close Window (Cmd-W), called before the
/// event loop runs so it is there even without the tray icon.
pub fn install_window_menu() {
    // SAFETY: AppKit checks the current thread; this runs on the main thread
    // before the event loop, and the menu is installed after launch.
    unsafe { yapfast_install_window_menu() };
}

pub struct Tray {
    item: NonNull<c_void>,
    _chosen: Box<Chosen>,
}

impl Tray {
    pub fn start(chosen: Chosen, artwork: &Artwork) -> Option<Self> {
        let chosen = Box::new(chosen);
        // SAFETY: AppKit checks the current thread. The callback's context
        // stays at this address until after the item is removed in Drop.
        let item = NonNull::new(unsafe {
            yapfast_status_item_new(choose, std::ptr::from_ref(&*chosen).cast())
        })?;
        chosen(Choice::Available);
        let tray = Self {
            item,
            _chosen: chosen,
        };
        tray.set_icon(artwork);
        Some(tray)
    }

    pub fn available(&self) -> bool {
        true
    }

    pub fn set_icon(&self, artwork: &Artwork) {
        if let Some(icon) = artwork.tray(36, false)
            && let Ok(png) = icon.png()
        {
            // SAFETY: The item belongs to this main-thread tray. AppKit
            // copies the bytes before returning, while png is still live.
            unsafe { yapfast_status_item_set_icon(self.item.as_ptr(), png.as_ptr(), png.len()) };
        }
    }

    pub fn show(&self, shown: Shown) {
        // SAFETY: This main-thread tray owns the live status item.
        unsafe { yapfast_status_item_show(self.item.as_ptr(), shown.unread, shown.call) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: This is the sole owner and the callback context is still live.
        unsafe { yapfast_status_item_drop(self.item.as_ptr()) };
    }
}

extern "C" fn choose(context: *const c_void, action: i32) {
    let choice = match action {
        0 => Choice::Open,
        1 => Choice::Disconnect,
        2 => Choice::CheckForUpdates,
        3 => Choice::Restart,
        4 => Choice::Quit,
        _ => return,
    };
    // SAFETY: AppKit received this pointer from start. Drop removes the
    // menu before releasing the context and both run on the main thread.
    unsafe { (*context.cast::<Chosen>())(choice) };
}
