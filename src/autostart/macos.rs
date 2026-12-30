use std::ffi::{CString, c_char};
use std::io::{Error, Result};

use yapfast_iced::Autostart;

unsafe extern "C" {
    fn yapfast_login_mode() -> i32;
    fn yapfast_login_write(arguments: *const *const c_char, count: usize) -> bool;
    fn yapfast_login_remove() -> bool;
}

pub(super) fn mode() -> Autostart {
    // SAFETY: the native function only reads the user's launch agent.
    match unsafe { yapfast_login_mode() } {
        1 => Autostart::Window,
        2 => Autostart::Tray,
        _ => Autostart::Off,
    }
}

pub(super) fn write(command: &[String]) -> Result<()> {
    let arguments = command
        .iter()
        .map(|argument| CString::new(argument.as_str()))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let pointers: Vec<_> = arguments.iter().map(|argument| argument.as_ptr()).collect();
    // SAFETY: both the array and strings are live for the synchronous write.
    if unsafe { yapfast_login_write(pointers.as_ptr(), pointers.len()) } {
        Ok(())
    } else {
        Err(Error::other("could not write the macOS login LaunchAgent"))
    }
}

pub(super) fn remove() -> Result<()> {
    // SAFETY: the native function only removes Yapfast's own launch agent.
    if unsafe { yapfast_login_remove() } {
        Ok(())
    } else {
        Err(Error::other("could not remove the macOS login LaunchAgent"))
    }
}
