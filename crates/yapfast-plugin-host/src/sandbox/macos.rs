//! Seatbelt, the kernel sandbox a macOS process puts on itself with
//! `sandbox_init`. Apple marks the call deprecated in favour of App Sandbox
//! entitlements, which can't give a helper narrower access than its app; if a
//! later macOS drops it, the [`Report`] names the sandbox as missing.

use std::ffi::{CStr, CString, c_char, c_int};
use std::path::Path;

use super::{Paths, Report};

// From <sandbox.h>, in libSystem.
unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
    fn sandbox_free_error(errorbuf: *mut c_char);
}

pub(super) fn apply(paths: &Paths) -> Report {
    let mut report = Report::default();
    match confine(paths) {
        Ok(()) => report.applied.push("seatbelt".to_owned()),
        Err(reason) => report.missing.push(format!(
            "macOS refused the sandbox ({reason}), so the helper is not confined"
        )),
    }
    report
}

fn confine(paths: &Paths) -> Result<(), String> {
    let profile = CString::new(profile(paths)).map_err(|error| error.to_string())?;
    let mut message = std::ptr::null_mut();
    // Safety: a NUL-terminated profile and a pointer the call may fill. Flags
    // of 0 mean the string is the profile itself, not the name of one.
    if unsafe { sandbox_init(profile.as_ptr(), 0, &raw mut message) } == 0 {
        return Ok(());
    }
    if message.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // Safety: on failure the call leaves a NUL-terminated string of its own.
    let reason = unsafe { CStr::from_ptr(message) }
        .to_string_lossy()
        .into_owned();
    // Safety: the call's own string, copied above and freed once.
    unsafe { sandbox_free_error(message) };
    Err(reason)
}

/// Everything is refused but what is listed: other files, the network, Mach
/// services, starting or signalling another process, and any details of one.
fn profile(paths: &Paths) -> String {
    let mut profile = String::from(
        "(version 1)\n\
         (deny default)\n\
         ; Another process's arguments, environment and details stay hidden.\n\
         (deny process-info*)\n\
         (allow process-info* (target self))\n\
         ; The scheduler asks how many processors there are, through hw.ncpu.\n\
         (allow sysctl-read (sysctl-name \"hw.ncpu\"))\n\
         ; The hardware serial number and other properties stay hidden.\n\
         (deny iokit-get-properties)\n\
         ; Names and sizes only, as Landlock leaves them; opening is refused.\n\
         ; The timezone links need it, and so does a store path under /tmp or\n\
         ; /var, whose resolved path goes through a link.\n\
         (allow file-read-metadata)\n\
         ; Local time: the timezone file and the database it links to.\n\
         (allow file-read* (literal \"/private/etc/localtime\") (subpath \"/private/var/db/timezone\"))\n",
    );
    for (access, folders) in [
        ("file-read*", &paths.read),
        ("file-read* file-write*", &paths.write),
    ] {
        for folder in folders {
            if let Some(folder) = quoted(folder) {
                profile.extend(["(allow ", access, " (subpath ", &folder, "))\n"]);
            }
        }
    }
    profile
}

/// The folder as a string in the profile, or nothing when it can't be resolved
/// or its path isn't UTF-8, so that no path turns the sandbox off. Seatbelt
/// compares resolved paths, and `/var` and `/tmp` are links.
fn quoted(path: &Path) -> Option<String> {
    let resolved = path.canonicalize().ok()?;
    let text = resolved.to_str()?;
    // A quote in a folder's name must not end the string and add rules.
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
    Some(format!("\"{escaped}\""))
}
