//! Windows ending the session with Yapfast open is a clean end: the next
//! start has nothing to ask about plugins. In a program of its own, since it
//! ends every record the program keeps.
#![cfg(all(windows, feature = "plugins"))]

use std::collections::BTreeMap;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            EnumThreadWindows, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION,
        },
    },
    core::BOOL,
};
use yapfast_core::plugins::{
    safe_mode::{self, Session},
    watch_the_run,
};

/// Tells this thread's top-level windows, as Windows does, whether the
/// session ends.
fn tell(ends: bool) {
    unsafe extern "system" fn each(window: HWND, ends: LPARAM) -> BOOL {
        // SAFETY: a live window of this thread, and messages without pointers.
        unsafe {
            SendMessageW(window, WM_QUERYENDSESSION, None, None);
            SendMessageW(window, WM_ENDSESSION, Some(WPARAM(ends.0 as usize)), None);
        }
        true.into()
    }
    // SAFETY: the callback has the signature Windows calls and keeps nothing.
    let _ =
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(isize::from(ends))) };
}

#[test]
fn the_end_of_the_windows_session_is_a_clean_end() {
    let directory = tempfile::tempdir().expect("a data directory");
    watch_the_run();
    let on = BTreeMap::from([("local.one".to_owned(), "One".to_owned())]);
    let session = Session::begin(directory.path(), on);
    assert!(session.path().exists(), "written while a plugin is on");

    tell(false);
    assert!(session.path().exists(), "the shutdown was called off");

    tell(true);
    assert!(!session.path().exists(), "ended cleanly");
    assert_eq!(safe_mode::previous(directory.path()), None);
}
