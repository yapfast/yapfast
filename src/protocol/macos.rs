use std::{
    ffi::{CStr, c_char},
    io,
    path::Path,
    sync::OnceLock,
};

use yapfast_iced::{Heard, Tell};

static TELL: OnceLock<Tell> = OnceLock::new();

unsafe extern "C" {
    fn yapfast_listen_for_urls(callback: extern "C" fn(*const c_char));
    fn yapfast_supports_discord_links() -> bool;
    fn yapfast_discord_links_enabled() -> bool;
    fn yapfast_set_discord_links(enabled: bool, completion: extern "C" fn(*const c_char));
}

pub(crate) fn listen(tell: Tell) {
    let _ = TELL.set(tell);
    // SAFETY: the desktop starts on the AppKit main thread. The callback is
    // a process-lifetime function with no borrowed state.
    unsafe { yapfast_listen_for_urls(opened) };
}

pub(crate) fn available() -> bool {
    // SAFETY: this queries the app bundle without retaining Rust data.
    unsafe { yapfast_supports_discord_links() }
}

pub(super) fn enabled(_: &Path) -> bool {
    // SAFETY: this queries Launch Services without retaining Rust data.
    unsafe { yapfast_discord_links_enabled() }
}

pub(super) fn set(_: &Path, enabled: bool) -> io::Result<()> {
    if !available() {
        return Err(io::Error::other(
            "Discord links require the packaged Yapfast.app",
        ));
    }
    // SAFETY: settings call this on the AppKit main thread. The completion
    // function is static and can send a result from any thread.
    unsafe { yapfast_set_discord_links(enabled, changed) };
    Ok(())
}

pub(super) fn refresh(_: &Path) -> io::Result<()> {
    // Launch Services tracks the registered bundle, including when it moves.
    Ok(())
}

extern "C" fn opened(link: *const c_char) {
    // SAFETY: AppKit supplies a non-null string valid for this call.
    let link = unsafe { CStr::from_ptr(link) };
    if let Some(link) = link.to_str().ok().and_then(crate::written_link)
        && let Some(tell) = TELL.get()
    {
        tell(Heard::Launched {
            token: None,
            link: Some(link),
        });
    }
}

extern "C" fn changed(error: *const c_char) {
    if !error.is_null() {
        // SAFETY: a non-null error is valid until this call returns.
        let error = unsafe { CStr::from_ptr(error) }.to_string_lossy();
        tracing::warn!(%error, "could not change Discord link handling");
    }
    if let Some(tell) = TELL.get() {
        tell(Heard::DiscordLinksChanged);
    }
}
