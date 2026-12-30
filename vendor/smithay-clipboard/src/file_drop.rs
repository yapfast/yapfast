//! File drops on the same seat device as the clipboard.

use std::sync::OnceLock;

use sctk::data_device_manager::data_device::DataDeviceData;
use sctk::data_device_manager::data_offer::DragOffer;
use sctk::reexports::client::Proxy;
use sctk::reexports::client::protocol::wl_data_device::WlDataDevice;
use sctk::reexports::client::protocol::wl_data_device_manager::DndAction;

pub(crate) const URI_LIST: &str = "text/uri-list";

/// A drag of a file manager's URI list over a Wayland surface.
pub enum FileDrop {
    /// The pointer entered with files, in Wayland surface coordinates.
    Entered { x: f64, y: f64 },
    /// The pointer moved while holding files.
    Moved { x: f64, y: f64 },
    /// The pointer left or the transfer failed.
    Left,
    /// The URI list that was dropped.
    Dropped(String),
}

type Handler = dyn Fn(FileDrop) + Send + Sync;
static HANDLER: OnceLock<Box<Handler>> = OnceLock::new();

/// Sets the process-wide file-drop handler before opening the first window.
/// It runs on the clipboard thread and should return promptly.
pub fn on_file_drop(handler: impl Fn(FileDrop) + Send + Sync + 'static) {
    let _ = HANDLER.set(Box::new(handler));
}

pub(crate) fn report(event: FileDrop) {
    if let Some(handler) = HANDLER.get() {
        handler(event);
    }
}

pub(crate) fn offer(device: &WlDataDevice) -> Option<DragOffer> {
    HANDLER.get()?;
    let offer = device.data::<DataDeviceData>()?.drag_offer()?;
    (offer.inner().is_alive()
        && offer.with_mime_types(|types| types.iter().any(|kind| kind == URI_LIST)))
    .then_some(offer)
}

pub(crate) fn accept(offer: &DragOffer) {
    offer.accept_mime_type(offer.serial, Some(URI_LIST.into()));
    offer.set_actions(DndAction::Copy, DndAction::Copy);
}
