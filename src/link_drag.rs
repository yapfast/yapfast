//! Export a web link through Windows OLE on the window thread.

use windows::Win32::{
    Foundation::{
        DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, GlobalFree, S_OK,
    },
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL},
        DataExchange::RegisterClipboardFormatW,
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::{
            CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DoDragDrop, IDropSource,
            IDropSource_Impl, OleInitialize, OleUninitialize,
        },
        SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
    },
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
        Shell::{CFSTR_INETURLW, SHCreateDataObject},
    },
};
use windows_core::{BOOL, HRESULT, Result, implement};

pub fn start(link: &str) -> Result<()> {
    // SAFETY: this runs on the window thread. OLE pairs with the guard below,
    // and both COM objects stay alive through the modal drag.
    unsafe {
        if GetAsyncKeyState(i32::from(VK_LBUTTON.0)) >= 0 {
            return Ok(());
        }
        OleInitialize(None)?;
        let _ole = Ole;
        let data = link_data(link)?;
        let source: IDropSource = Source.into();
        let mut effect = DROPEFFECT::default();
        DoDragDrop(
            &data,
            &source,
            DROPEFFECT_LINK | DROPEFFECT_COPY,
            &mut effect,
        )
        .ok()
    }
}

struct Ole;

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: created only after a successful OleInitialize on this thread.
        unsafe { OleUninitialize() }
    }
}

fn link_data(link: &str) -> Result<IDataObject> {
    let text: Vec<u16> = link.encode_utf16().chain([0]).collect();
    // SAFETY: OLE is initialized and the registered format name is static.
    // There are no shell items or inner data source in this drag.
    unsafe {
        let url = RegisterClipboardFormatW(CFSTR_INETURLW);
        if url == 0 {
            return Err(windows_core::Error::from_thread());
        }
        let data = SHCreateDataObject(None, None, None::<&IDataObject>)?;
        set_text(&data, url as u16, &text)?;
        set_text(&data, CF_UNICODETEXT.0, &text)?;
        Ok(data)
    }
}

fn set_text(data: &IDataObject, format: u16, text: &[u16]) -> Result<()> {
    let format = text_format(format);
    // SAFETY: allocate space for the UTF-16 bytes, copy while locked, then
    // hand the unlocked handle to OLE only if SetData succeeds.
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(text))?;
        let buffer = GlobalLock(handle).cast::<u16>();
        if buffer.is_null() {
            let error = windows_core::Error::from_thread();
            let _ = GlobalFree(Some(handle));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
        // Releasing the last lock also returns zero.
        let _ = GlobalUnlock(handle);
        let medium = STGMEDIUM {
            tymed: format.tymed,
            u: STGMEDIUM_0 { hGlobal: handle },
            ..Default::default()
        };
        let result = data.SetData(&format, &medium, true);
        if result.is_err() {
            let _ = GlobalFree(Some(handle));
        }
        result
    }
}

fn text_format(format: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if !keys.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{System::Memory::GlobalSize, System::Ole::ReleaseStgMedium};

    #[test]
    fn exports_the_original_url_as_a_link_and_as_text() -> Result<()> {
        let link = "https://discord.com/channels/123/456/789?example=a%20b#here";
        let expected: Vec<u16> = link.encode_utf16().chain([0]).collect();
        // SAFETY: this thread owns the OLE objects and checks the memory size
        // before reading. Each retrieved medium is unlocked and released.
        unsafe {
            OleInitialize(None)?;
            let _ole = Ole;
            let data = link_data(link)?;
            for format in [
                RegisterClipboardFormatW(CFSTR_INETURLW) as u16,
                CF_UNICODETEXT.0,
            ] {
                let mut medium = data.GetData(&text_format(format))?;
                let handle = medium.u.hGlobal;
                let actual = if GlobalSize(handle) >= std::mem::size_of_val(expected.as_slice()) {
                    let buffer = GlobalLock(handle).cast::<u16>();
                    if buffer.is_null() {
                        None
                    } else {
                        let text = std::slice::from_raw_parts(buffer, expected.len()).to_vec();
                        let _ = GlobalUnlock(handle);
                        Some(text)
                    }
                } else {
                    None
                };
                ReleaseStgMedium(&mut medium);
                assert_eq!(actual.as_deref(), Some(expected.as_slice()));
            }
        }
        Ok(())
    }
}
