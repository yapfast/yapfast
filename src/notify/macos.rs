use std::{
    ffi::{CStr, CString, c_char},
    fmt::Write as _,
    path::Path,
    sync::OnceLock,
};

use sha2::{Digest, Sha256};
use yapfast_core::chat::Alert;

use super::{Opened, Style};

static OPENED: OnceLock<Opened> = OnceLock::new();

unsafe extern "C" {
    fn yapfast_notifications_start(
        profile: *const c_char,
        opened: extern "C" fn(*const c_char),
    ) -> bool;
    fn yapfast_notification_show(title: *const c_char, body: *const c_char, room: *const c_char);
}

pub(super) fn start(opened: Opened, root: &Path) -> bool {
    let root = std::fs::canonicalize(root).or_else(|_| std::path::absolute(root));
    let Ok(root) = root else {
        return false;
    };
    // Notification Center persists this identity without keeping the path.
    let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());
    let profile = digest.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    let profile = CString::new(profile).expect("hex contains no nul");
    let _ = OPENED.set(opened);
    // SAFETY: called on the UI thread. The native delegate copies the profile and
    // keeps a process-lifetime callback, so nothing borrows the C string.
    unsafe { yapfast_notifications_start(profile.as_ptr(), open_room) }
}

pub(super) fn show(alert: &Alert, style: Style) {
    let (Ok(title), Ok(body), Ok(room)) = (
        CString::new(alert.title.as_str()),
        CString::new(super::body(alert, style)),
        CString::new(alert.room.as_str()),
    ) else {
        return;
    };
    // SAFETY: the native function copies the strings before returning.
    unsafe { yapfast_notification_show(title.as_ptr(), body.as_ptr(), room.as_ptr()) };
}

extern "C" fn open_room(room: *const c_char) {
    // SAFETY: the delegate passes a non-null string valid for this call.
    if let Ok(room) = unsafe { CStr::from_ptr(room) }.to_str()
        && let Some(opened) = OPENED.get()
    {
        opened(room.to_owned());
    }
}
