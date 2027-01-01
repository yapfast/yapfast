//! The window in front on Windows, for the Game Overlay to show over games
//! alone, and whether it's a game.
//!
//! Uses only read-only Win32 window and process metadata
//! (`GetForegroundWindow`, `GetWindowThreadProcessId`,
//! `QueryFullProcessImageNameW` with `PROCESS_QUERY_LIMITED_INFORMATION`).
//! Nothing is injected into any game and no game memory is read.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    System::Threading::{
        GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
    },
};
use yapfast_iced::{Front, Heard, Tell};

/// Matches `yapfast_iced::overlay::APP_ID` so the overlay ignores itself when
/// it holds keyboard focus.
const OVERLAY_ID: &str = "yapfast-overlay";
/// How often the foreground window is polled.
const POLL: Duration = Duration::from_millis(200);
/// Re-check the current foreground window periodically so newly launched games
/// are picked up once Discord's game detection finishes scanning them.
const AGAIN: Duration = Duration::from_secs(5);

/// The active overlay window's `HWND` (`0` when closed).
static OVERLAY_HWND: AtomicUsize = AtomicUsize::new(0);
/// The last external (non-Yapfast) foreground window's `HWND`, used to pick
/// the overlay's monitor and return focus when the overlay closes.
static TARGET_HWND: AtomicUsize = AtomicUsize::new(0);

pub fn set_overlay_hwnd(hwnd: HWND) {
    OVERLAY_HWND.store(hwnd as usize, Ordering::Relaxed);
}

pub fn overlay_hwnd() -> Option<HWND> {
    let raw = OVERLAY_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return None;
    }
    let hwnd = raw as HWND;
    // SAFETY: `IsWindow` only validates an opaque window handle.
    (unsafe { IsWindow(hwnd) } != 0).then_some(hwnd)
}

pub fn clear_overlay_hwnd() {
    OVERLAY_HWND.store(0, Ordering::Relaxed);
}

pub fn remember_target_hwnd(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let mut pid = 0u32;
    // SAFETY: `GetWindowThreadProcessId` only reads the window's owning PID.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid != 0 && pid != std::process::id() {
        TARGET_HWND.store(hwnd as usize, Ordering::Relaxed);
    }
}

pub fn target_hwnd() -> Option<HWND> {
    let raw = TARGET_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        let hwnd = raw as HWND;
        // SAFETY: `IsWindow` only validates an opaque window handle.
        if unsafe { IsWindow(hwnd) } != 0 {
            return Some(hwnd);
        }
    }
    // SAFETY: `GetForegroundWindow` returns the current foreground HWND or null.
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() || overlay_hwnd() == Some(fg) {
        return None;
    }
    Some(fg)
}

/// Watches until it's dropped.
pub struct Watch(Arc<AtomicBool>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub fn watch(tell: Tell) -> Option<Watch> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let said = move |front| tell(Heard::Front(front));
    std::thread::Builder::new()
        .name("yapfast-front".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let mut teller = Teller {
                said: Box::new(said),
                last: None,
            };
            let mut last_hwnd: usize = usize::MAX;
            let mut since = Duration::ZERO;
            while !stopped.load(Ordering::Relaxed) {
                // SAFETY: `GetForegroundWindow` takes no pointers.
                let hwnd = unsafe { GetForegroundWindow() };
                let raw = hwnd as usize;
                if raw != last_hwnd || since >= AGAIN {
                    last_hwnd = raw;
                    since = Duration::ZERO;
                    let front = describe(hwnd);
                    teller.say(Some(front));
                }
                std::thread::sleep(POLL);
                since += POLL;
            }
        })
        .inspect_err(|error| tracing::warn!(%error, "can't watch the window in front"))
        .ok()?;
    Some(Watch(stop))
}

struct Teller {
    said: Box<dyn Fn(Option<Front>)>,
    last: Option<Front>,
}

impl Teller {
    fn say(&mut self, front: Option<Front>) {
        if self.last != front {
            (self.said)(front.clone());
            self.last = front;
        }
    }
}

#[derive(Debug, Default)]
struct WindowInfo {
    pid: u32,
    exe_path: Option<String>,
    class: String,
    title: String,
}

fn describe(hwnd: HWND) -> Front {
    if hwnd.is_null() {
        return Front::default();
    }
    if overlay_hwnd() == Some(hwnd) {
        return Front {
            id: OVERLAY_ID.to_owned(),
            name: String::new(),
            game: false,
        };
    }
    let mut pid = 0u32;
    // SAFETY: `GetWindowThreadProcessId` only reads the window's owning PID.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        return Front::default();
    }
    // SAFETY: `GetCurrentProcessId` takes no arguments.
    if pid == unsafe { GetCurrentProcessId() } {
        return Front {
            id: "yapfast".to_owned(),
            name: "Yapfast".to_owned(),
            game: false,
        };
    }
    TARGET_HWND.store(hwnd as usize, Ordering::Relaxed);
    let info = WindowInfo {
        pid,
        exe_path: process_image_path(pid),
        class: window_class(hwnd),
        title: window_title(hwnd),
    };
    let id = window_id(&info);
    let name = game_name(&info, &id);
    let game = is_game(&info);
    Front { id, name, game }
}

fn process_image_path(pid: u32) -> Option<String> {
    // SAFETY: `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION` requests
    // only read-only process metadata; handle is closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: `GetWindowTextW` writes at most `buf.len()` UTF-16 code units.
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: `GetClassNameW` writes at most `buf.len()` UTF-16 code units.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn exe_file_name(path: &str) -> Option<String> {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
}

fn window_id(info: &WindowInfo) -> String {
    if let Some(name) = info.exe_path.as_deref().and_then(exe_file_name) {
        return name;
    }
    info.class.to_ascii_lowercase()
}

fn game_name(info: &WindowInfo, id: &str) -> String {
    let title = info.title.trim();
    let base = if !title.is_empty() {
        title
    } else {
        id.strip_suffix(".exe").unwrap_or(id)
    };
    base.chars().take(60).collect()
}

fn is_game(info: &WindowInfo) -> bool {
    let exe = info.exe_path.as_deref().and_then(exe_file_name);
    if exe.as_deref().is_some_and(is_excluded_exe) {
        return false;
    }
    if yapfast_core::discord::is_game_process(info.pid) {
        return true;
    }
    is_game_by_path_or_title(info.exe_path.as_deref(), exe.as_deref(), &info.title)
}

fn is_excluded_exe(exe: &str) -> bool {
    matches!(
        exe,
        "explorer.exe"
            | "shellexperiencehost.exe"
            | "searchhost.exe"
            | "startmenuexperiencehost.exe"
            | "lockapp.exe"
            | "applicationframehost.exe"
            | "dwm.exe"
            | "taskmgr.exe"
            | "steam.exe"
            | "steamwebhelper.exe"
            | "epicgameslauncher.exe"
            | "epicwebhelper.exe"
            | "riotclientservices.exe"
            | "riotclientux.exe"
            | "riotclientuxrender.exe"
            | "battle.net.exe"
            | "galaxyclient.exe"
            | "upc.exe"
            | "eadesktop.exe"
            | "eabackgroundservice.exe"
            | "origin.exe"
            | "crashpad_handler.exe"
            | "unitycrashhandler64.exe"
            | "unrealcefsubprocess.exe"
            | "cefsharp.browsersubprocess.exe"
            | "yapfast.exe"
    )
}

fn is_game_by_path_or_title(path: Option<&str>, exe: Option<&str>, title: &str) -> bool {
    if let Some(exe) = exe
        && is_excluded_exe(exe)
    {
        return false;
    }
    if let Some(path) = path {
        let lower = path.to_ascii_lowercase().replace('/', "\\");
        const LIBRARIES: [&str; 8] = [
            "\\steamapps\\common\\",
            "\\epic games\\",
            "\\riot games\\",
            "\\xboxgames\\",
            "\\gog galaxy\\games\\",
            "\\ubisoft game launcher\\games\\",
            "\\ea games\\",
            "\\origin games\\",
        ];
        if LIBRARIES.iter().any(|marker| lower.contains(marker)) {
            return true;
        }
    }
    matches!(exe, Some("javaw.exe" | "java.exe"))
        && title.trim().to_ascii_lowercase().starts_with("minecraft")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_library_paths_identify_games_but_not_launchers() {
        assert!(is_game_by_path_or_title(
            Some(
                r"C:\Program Files (x86)\Steam\steamapps\common\Rocket League\Binaries\Win64\RocketLeague.exe"
            ),
            Some("rocketleague.exe"),
            "Rocket League"
        ));
        assert!(is_game_by_path_or_title(
            Some(
                r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe"
            ),
            Some("valorant-win64-shipping.exe"),
            "VALORANT"
        ));
        assert!(!is_game_by_path_or_title(
            Some(r"C:\Program Files (x86)\Steam\steam.exe"),
            Some("steam.exe"),
            "Steam"
        ));
        assert!(!is_game_by_path_or_title(
            Some(r"C:\Riot Games\Riot Client\RiotClientUx.exe"),
            Some("riotclientux.exe"),
            "Riot Client"
        ));
        assert!(is_game_by_path_or_title(
            Some(r"C:\Program Files\Java\bin\javaw.exe"),
            Some("javaw.exe"),
            "Minecraft 1.21.4"
        ));
        assert!(!is_game_by_path_or_title(
            Some(r"C:\Windows\explorer.exe"),
            Some("explorer.exe"),
            ""
        ));
    }

    #[test]
    fn teller_emits_each_foreground_window_once() {
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = told.clone();
        let mut teller = Teller {
            said: Box::new(move |front| sink.lock().unwrap().push(front)),
            last: None,
        };
        let game = Front {
            id: "rocketleague.exe".into(),
            name: "Rocket League".into(),
            game: true,
        };
        teller.say(Some(game.clone()));
        teller.say(Some(game.clone()));
        teller.say(Some(Front::default()));
        let told = told.lock().unwrap();
        assert_eq!(told.len(), 2);
        assert_eq!(told[0].as_ref(), Some(&game));
        assert_eq!(told[1].as_ref(), Some(&Front::default()));
    }
}
