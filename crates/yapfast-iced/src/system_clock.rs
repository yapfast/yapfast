//! The operating system's preferred time format, read once per process.

pub fn twelve_hour() -> bool {
    // Tests see a 24-hour system whatever the host's locale.
    if cfg!(test) {
        return false;
    }
    static TWELVE_HOUR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TWELVE_HOUR.get_or_init(read)
}

#[cfg(windows)]
fn read() -> bool {
    const LOCALE_USER_DEFAULT: u32 = 0x0400;
    const LOCALE_SSHORTTIME: u32 = 0x79;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoW(locale: u32, kind: u32, buffer: *mut u16, length: i32) -> i32;
    }
    let mut pattern = [0; 128];
    // SAFETY: pattern stays writable for the call, and the length includes
    // all 128 UTF-16 code units available for the pattern and its terminator.
    let count = unsafe {
        GetLocaleInfoW(
            LOCALE_USER_DEFAULT,
            LOCALE_SSHORTTIME,
            pattern.as_mut_ptr(),
            pattern.len() as i32,
        )
    };
    count > 0
        && pattern
            .split(|&word| word == u16::from(b'\''))
            .step_by(2)
            .scan(false, |ended, part| {
                if *ended {
                    return None;
                }
                let first = part.split(|&word| word == u16::from(b';')).next()?;
                *ended = first.len() < part.len();
                Some(first)
            })
            .any(|part| part.contains(&u16::from(b'h')))
}

#[cfg(target_os = "macos")]
fn read() -> bool {
    use std::ffi::c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFLocaleCopyCurrent() -> *const c_void;
        fn CFDateFormatterCreate(
            allocator: *const c_void,
            locale: *const c_void,
            date_style: isize,
            time_style: isize,
        ) -> *const c_void;
        fn CFDateFormatterGetFormat(formatter: *const c_void) -> *const c_void;
        fn CFStringGetCString(
            string: *const c_void,
            buffer: *mut u8,
            size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(value: *const c_void);
    }

    const NO_STYLE: isize = 0;
    const SHORT_STYLE: isize = 1;
    const UTF8: u32 = 0x0800_0100;
    let mut pattern = [0; 128];
    // SAFETY: The copied locale and created formatter are released once after
    // null checks. The borrowed format stays valid while the formatter is live,
    // and pattern is writable for the supplied byte count.
    let copied = unsafe {
        let locale = CFLocaleCopyCurrent();
        if locale.is_null() {
            return false;
        }
        let formatter = CFDateFormatterCreate(std::ptr::null(), locale, NO_STYLE, SHORT_STYLE);
        CFRelease(locale);
        if formatter.is_null() {
            return false;
        }
        let format = CFDateFormatterGetFormat(formatter);
        let copied = !format.is_null()
            && CFStringGetCString(format, pattern.as_mut_ptr(), pattern.len() as isize, UTF8) != 0;
        CFRelease(formatter);
        copied
    };
    copied
        && pattern
            .split(|&byte| byte == b'\'')
            .step_by(2)
            .any(|part| part.contains(&b'h') || part.contains(&b'K'))
}

#[cfg(target_os = "linux")]
fn read() -> bool {
    fn output(command: &str, args: &[&str]) -> Option<String> {
        let output = std::process::Command::new(command)
            .args(args)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let on = |wanted: &str| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case(wanted))
    };
    // Cinnamon keeps a boolean, GNOME a '12h' or '24h' string.
    let setting = if on("X-Cinnamon") {
        output(
            "gsettings",
            &["get", "org.cinnamon.desktop.interface", "clock-use-24h"],
        )
    } else if on("GNOME") {
        output(
            "gsettings",
            &["get", "org.gnome.desktop.interface", "clock-format"],
        )
    } else {
        None
    };
    match setting.as_deref().map(str::trim) {
        Some("'12h'" | "false") => return true,
        Some("'24h'" | "true") => return false,
        _ => {}
    }

    output("locale", &["t_fmt"]).is_some_and(|format| {
        format.split('%').skip(1).any(|field| {
            field
                .trim_start_matches(['-', '_', '0', 'E', 'O'])
                .starts_with(['I', 'l', 'r'])
        })
    })
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn read() -> bool {
    false
}
