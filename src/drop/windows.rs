//! OLE drop target for browser links and Explorer files.

use std::cell::Cell;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::Foundation::{HGLOBAL, HWND, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::core::{Ref, Result, implement, w};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};
use yapfast_iced::{Drag, Heard, Tell};

pub fn watch(hwnd: windows_sys::Win32::Foundation::HWND, tell: Tell) {
    // SAFETY: decorate runs on winit's window thread after winit initializes
    // OLE and registers its file target. Winit revokes the target on destroy.
    unsafe {
        let hwnd = HWND(hwnd);
        let target: IDropTarget = Target {
            hwnd,
            tell,
            url_format: RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16,
            format: Cell::new(0),
        }
        .into();
        if let Err(error) = RevokeDragDrop(hwnd).and_then(|()| RegisterDragDrop(hwnd, &target)) {
            tracing::warn!(%error, "could not register the window drop target");
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    tell: Tell,
    url_format: u16,
    format: Cell<u16>,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let format = data.as_ref().and_then(|data| {
            [CF_HDROP.0, self.url_format, CF_UNICODETEXT.0]
                .into_iter()
                .filter(|&id| id != 0)
                // SAFETY: the data object and format live through the query.
                .find(|&id| unsafe { data.QueryGetData(&format_of(id)).0 == 0 })
        });
        self.format.set(format.unwrap_or(0));
        // SAFETY: OLE supplies an in/out effect pointer during the callback.
        if unsafe { set_effect(effect, self.format.get()) } && format == Some(CF_HDROP.0) {
            self.moved(point);
            (self.tell)(Heard::Drag(Drag::Entered));
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        // SAFETY: OLE supplies an in/out effect pointer during the callback.
        unsafe { set_effect(effect, self.format.get()) };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if self.format.replace(0) == CF_HDROP.0 {
            (self.tell)(Heard::Drag(Drag::Left));
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let format = self.format.replace(0);
        // SAFETY: OLE supplies an in/out effect pointer during the callback.
        let accepted = unsafe { set_effect(effect, format) };
        let dropped = data.as_ref().filter(|_| accepted).and_then(|data| {
            // SAFETY: this format requests HGLOBAL and the medium stays
            // live until we have copied the paths or text out of it.
            unsafe {
                let mut medium = data.GetData(&format_of(format)).ok()?;
                let dropped = (medium.tymed == TYMED_HGLOBAL.0 as u32).then(|| {
                    let handle = medium.u.hGlobal;
                    if format == CF_HDROP.0 {
                        Drag::Dropped(files(handle.0))
                    } else {
                        Drag::Links(super::website_links(&text(handle)))
                    }
                });
                ReleaseStgMedium(&mut medium);
                dropped
            }
        });
        match dropped {
            Some(Drag::Dropped(paths)) if !paths.is_empty() => {
                self.moved(point);
                (self.tell)(Heard::Drag(Drag::Dropped(paths)));
            }
            Some(Drag::Links(links)) if !links.is_empty() => {
                self.moved(point);
                (self.tell)(Heard::Drag(Drag::Links(links)));
            }
            _ => {
                // SAFETY: OLE supplies an in/out effect pointer.
                unsafe { set_effect(effect, 0) };
                if format == CF_HDROP.0 {
                    (self.tell)(Heard::Drag(Drag::Left));
                }
            }
        }
        Ok(())
    }
}

impl Target {
    fn moved(&self, point: &POINTL) {
        let mut at = POINT {
            x: point.x,
            y: point.y,
        };
        // SAFETY: at is writable and the HWND belongs to the active target.
        let (translated, dpi) = unsafe {
            (
                ScreenToClient(self.hwnd.0, &mut at),
                GetDpiForWindow(self.hwnd.0),
            )
        };
        if translated != 0 && dpi != 0 {
            let scale = f64::from(dpi) / 96.0;
            (self.tell)(Heard::Drag(Drag::Moved(
                f64::from(at.x) / scale,
                f64::from(at.y) / scale,
            )));
        }
    }
}

fn format_of(id: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

unsafe fn set_effect(effect: *mut DROPEFFECT, format: u16) -> bool {
    // SAFETY: the caller passes OLE's pointer for the duration of the call.
    let Some(effect) = (unsafe { effect.as_mut() }) else {
        return false;
    };
    *effect = if format != 0 && effect.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else if format != 0 && format != CF_HDROP.0 && effect.0 & DROPEFFECT_LINK.0 != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    };
    *effect != DROPEFFECT_NONE
}

unsafe fn files(handle: HDROP) -> Vec<PathBuf> {
    // SAFETY: the caller holds the medium containing the file list.
    unsafe {
        (0..DragQueryFileW(handle, u32::MAX, std::ptr::null_mut(), 0))
            .filter_map(|index| {
                let len = DragQueryFileW(handle, index, std::ptr::null_mut(), 0);
                let mut path = vec![0; len as usize + 1];
                let written = DragQueryFileW(handle, index, path.as_mut_ptr(), len + 1) as usize;
                (written > 0).then(|| PathBuf::from(OsString::from_wide(&path[..written])))
            })
            .collect()
    }
}

unsafe fn text(handle: HGLOBAL) -> String {
    // SAFETY: the caller holds the medium; GlobalLock keeps its bytes stable.
    unsafe {
        let len = GlobalSize(handle) / size_of::<u16>();
        if len == 0 || len > 64 * 1024 {
            return String::new();
        }
        let ptr = GlobalLock(handle).cast::<u16>();
        if ptr.is_null() {
            return String::new();
        }
        let units = std::slice::from_raw_parts(ptr, len);
        let text = units
            .iter()
            .position(|&unit| unit == 0)
            .and_then(|end| String::from_utf16(&units[..end]).ok())
            .unwrap_or_default();
        let _ = GlobalUnlock(handle);
        text
    }
}
