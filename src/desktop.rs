//! The window's desktop (`yapfast_iced::Desktop`), made of this crate's
//! desktop modules: the tray (`tray`), notifications (`notify`), the single
//! instance (`instance`), starting at sign-in (`autostart`), Discord's links
//! (`protocol`), copied pictures (`copy`), pasted files and pictures
//! (`paste`), keybinds (`keybinds`), the window's icon (`icon`), files
//! dragged over it on Wayland (`drop`), its place on Windows
//! (`window_place`) and updates (`update`).

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use yapfast_core::{
    chat::Alert,
    i18n::{self, tr},
    runtime::BackgroundRuntime,
};
use yapfast_iced::{
    Autostart, Heard, IconChoice, IconTarget, Offered, Tell, TrayChoice, UpdateChoices,
    UpdateStatus, UpdatesShown,
};

use crate::{
    icon::Artwork,
    keybinds, paste,
    update::{
        self, Outcome, Release, Version,
        install::{self, Prepared, Progress, Stage},
    },
};

/// What the window asks of the desktop, for one start of Yapfast.
pub struct Shell {
    runtime: Arc<BackgroundRuntime>,
    /// The preview offers neither starting at sign-in nor Discord's links.
    preview: bool,
    instance: Mutex<crate::instance::Instance>,
    tell: OnceLock<Tell>,
    updates: Arc<Mutex<Updating>>,
    /// Where pasted pictures are saved, until Yapfast closes.
    pasted: Arc<Mutex<Option<tempfile::TempDir>>>,
    #[cfg(target_os = "linux")]
    taskbar: Mutex<Option<crate::taskbar::Badge>>,
}

/// What the last look at the releases found, and an update under way. The
/// tasks write their results here.
#[derive(Default)]
struct Updating {
    /// The last successful list of releases, kept across failed checks.
    found: Option<Vec<Release>>,
    check_error: String,
    checking: bool,
    /// The last look's task and the last update's: dropping one stops it,
    /// and a finished one is replaced by the next.
    look: Option<yapfast_core::runtime::BackgroundTask<()>>,
    install: Option<yapfast_core::runtime::BackgroundTask<()>>,
    installing: Option<Arc<Progress>>,
    install_error: String,
    /// An update that is ready for `main` to finish once the window closes.
    prepared: Option<Prepared>,
}

impl Updating {
    fn checked(&mut self, found: Result<Vec<Release>, String>) {
        self.checking = false;
        match found {
            Ok(found) => {
                self.found = Some(found);
                self.check_error.clear();
            }
            Err(error) => self.check_error = error,
        }
    }
}

impl Shell {
    pub fn new(
        runtime: Arc<BackgroundRuntime>,
        preview: bool,
        instance: crate::instance::Instance,
    ) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            preview,
            instance: Mutex::new(instance),
            tell: OnceLock::new(),
            updates: Arc::default(),
            pasted: Arc::default(),
            #[cfg(target_os = "linux")]
            taskbar: Mutex::default(),
        })
    }

    /// The window closed for good. The window keeps this shell until the
    /// process ends, so release what the next start needs here.
    pub fn closed(&self) {
        drop(self.pasted.lock().map(|mut folder| folder.take()));
        #[cfg(target_os = "linux")]
        if let Ok(mut taskbar) = self.taskbar.lock() {
            drop(taskbar.take());
        }
        // On Windows the replacement starts before this process exits.
        #[cfg(windows)]
        drop(std::mem::take(
            &mut *self
                .instance
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        ));
    }

    /// The update downloaded and checked, for `main` to finish.
    pub fn take_prepared(&self) -> Option<Prepared> {
        self.lock_updates().prepared.take()
    }

    fn lock_updates(&self) -> std::sync::MutexGuard<'_, Updating> {
        self.updates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn tell(&self, heard: Heard) {
        if let Some(tell) = self.tell.get() {
            tell(heard);
        }
    }
}

#[cfg(all(test, windows))]
#[test]
fn the_replacement_can_claim_the_folder_before_the_old_process_exits() {
    use crate::instance::{Start, claim};

    let root = tempfile::tempdir().expect("data folder");
    let claim = || claim(root.path(), true, false, None);
    let Start::Run(instance) = claim() else {
        panic!("the first start runs");
    };
    let shell = Shell::new(
        Arc::new(BackgroundRuntime::new().expect("background workers")),
        false,
        instance,
    );
    yapfast_iced::Desktop::start(&*shell, Arc::new(|_| {}));
    assert!(matches!(claim(), Start::Handed));

    shell.closed();

    assert!(matches!(claim(), Start::Run(_)));
}

/// The tray, as `tray::Tray`.
struct Tray(crate::tray::Tray);

impl yapfast_iced::Tray for Tray {
    fn available(&self) -> bool {
        self.0.available()
    }

    fn show(&self, unread: u8, call: bool, voice: yapfast_iced::TrayVoice) {
        #[cfg(not(target_os = "macos"))]
        let unread = unread > 0;
        let voice = if cfg!(target_os = "macos") {
            yapfast_iced::TrayVoice::Disconnected
        } else {
            voice
        };
        self.0.show(crate::tray::Shown {
            unread,
            call,
            voice,
        });
    }

    fn set_icon(&self, root: &Path, source: IconTarget, choice: &IconChoice) {
        self.0.set_icon(&Artwork::load(root, source, choice));
    }
}

struct Notifier(crate::notify::Notifier);

impl yapfast_iced::Notifier for Notifier {
    fn show(&self, alert: Alert, text: bool) {
        self.0.show(alert, crate::notify::Style { text });
    }
}

impl yapfast_iced::Desktop for Shell {
    fn app_id(&self) -> &'static str {
        crate::APP_ID
    }

    fn start(&self, tell: Tell) {
        #[cfg(target_os = "linux")]
        watch_wayland_drops(tell.clone());
        let _ = self.tell.set(tell.clone());
        #[cfg(target_os = "macos")]
        crate::motion::watch(tell.clone());
        #[cfg(target_os = "macos")]
        watch_for_termination();
        #[cfg(target_os = "macos")]
        if !self.preview {
            crate::protocol::macos::listen(tell.clone());
        }
        self.instance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .listen(move |launch| {
                if let Some(ask) = launch.overlay {
                    tell(Heard::Overlay(ask));
                    return;
                }
                tell(Heard::Launched {
                    token: launch.token,
                    link: launch.link,
                });
            });
    }

    fn tray(
        &self,
        tell: Tell,
        root: &Path,
        source: IconTarget,
        choice: &IconChoice,
    ) -> Option<Box<dyn yapfast_iced::Tray>> {
        let artwork = Artwork::load(root, source, choice);
        let chosen = Arc::new(move |choice| {
            tell(Heard::Tray(match choice {
                crate::tray::Choice::Open => TrayChoice::Open,
                crate::tray::Choice::Disconnect => TrayChoice::Disconnect,
                crate::tray::Choice::CheckForUpdates => TrayChoice::CheckForUpdates,
                crate::tray::Choice::Restart => TrayChoice::Restart,
                crate::tray::Choice::Quit => TrayChoice::Quit,
                crate::tray::Choice::Available => TrayChoice::Available,
            }));
        });
        let tray = crate::tray::Tray::start(chosen, &artwork)?;
        Some(Box::new(Tray(tray)))
    }

    fn tray_token(&self) -> Option<String> {
        crate::tray::take_activation_token()
    }

    fn notifier(&self, root: &Path, tell: Tell) -> Option<Box<dyn yapfast_iced::Notifier>> {
        #[cfg(target_os = "macos")]
        if self.preview {
            return None;
        }
        let notifier =
            crate::notify::Notifier::start(Arc::new(move |room| tell(Heard::Opened(room))), root);
        Some(Box::new(Notifier(notifier)))
    }

    fn activate(&self, window: &dyn yapfast_iced::Window, token: &str) {
        #[cfg(target_os = "linux")]
        crate::instance::activate(window, token);
        #[cfg(not(target_os = "linux"))]
        let _ = (window, token);
    }

    fn pointer(
        &self,
        window: &dyn yapfast_iced::Window,
        scale: f64,
    ) -> Option<Box<dyn yapfast_iced::PointerAt>> {
        #[cfg(any(target_os = "linux", windows))]
        {
            crate::drop::Pointer::of(window, scale)
                .map(|pointer| Box::new(pointer) as Box<dyn yapfast_iced::PointerAt>)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (window, scale);
            None
        }
    }

    fn blur_behind(
        &self,
        window: &dyn yapfast_iced::Window,
        backdrop: Option<yapfast_iced::Backdrop>,
        fresh: bool,
    ) -> Option<bool> {
        crate::blur::ask(window, backdrop, fresh)
    }

    #[cfg(windows)]
    fn taskbar_unread(&self, window: &dyn yapfast_iced::Window, unread: u8) {
        if let Some(hwnd) = win32(window) {
            crate::icon::set_taskbar(hwnd, unread);
        }
    }

    #[cfg(target_os = "linux")]
    fn launcher_unread(&self, unread: i64) {
        if !self.preview
            && let Ok(mut taskbar) = self.taskbar.lock()
        {
            taskbar
                .get_or_insert_with(crate::taskbar::Badge::start)
                .show(unread);
        }
    }

    fn window_place(&self, window: &dyn yapfast_iced::Window) -> Option<[i32; 2]> {
        #[cfg(windows)]
        {
            crate::window_place::read(win32(window)?)
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            None
        }
    }

    fn put_window(&self, window: &dyn yapfast_iced::Window, at: [i32; 2]) {
        #[cfg(windows)]
        if let Some(window) = win32(window) {
            crate::window_place::put(window, at);
        }
        #[cfg(not(windows))]
        let _ = (window, at);
    }

    fn monitor_scale(&self, window: &dyn yapfast_iced::Window) -> Option<f32> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::{
                Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
                UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            };
            let handle = window.window_handle().ok()?;
            let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else {
                return None;
            };
            let (mut x, mut y) = (0, 0);
            // SAFETY: the handle is the window's, alive while iced runs this;
            // these only read which monitor it's on and that monitor's DPI,
            // as winit's MonitorHandle::scale_factor does.
            let read = unsafe {
                let monitor = MonitorFromWindow(handle.hwnd.get() as _, MONITOR_DEFAULTTONEAREST);
                GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y)
            };
            (read == 0 && x > 0).then(|| x as f32 / 96.)
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            None
        }
    }

    #[cfg(target_os = "linux")]
    fn window_icon(&self, root: &Path, choice: &IconChoice) -> Option<(Vec<u8>, u32, u32)> {
        let icon = Artwork::load(root, IconTarget::Application, choice).window(64)?;
        Some((icon.pixels, icon.width, icon.height))
    }

    #[cfg(windows)]
    fn set_window_icon(
        &self,
        window: &dyn yapfast_iced::Window,
        root: &Path,
        choice: &IconChoice,
        unread: u8,
    ) {
        if let Some(window) = win32(window) {
            crate::icon::set_on(
                window,
                &Artwork::load(root, IconTarget::Application, choice),
                unread,
            );
        }
    }

    fn supports_desktop_icons(&self) -> bool {
        cfg!(any(windows, target_os = "linux", target_os = "macos"))
    }

    #[cfg(target_os = "macos")]
    fn set_application_icon(&self, root: &Path, choice: &IconChoice) {
        crate::icon::set_application(&Artwork::load(root, IconTarget::Application, choice));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn icon_preview(
        &self,
        root: &Path,
        target: IconTarget,
        choice: &IconChoice,
    ) -> Option<(Vec<u8>, u32, u32)> {
        let artwork = Artwork::load(root, target, choice);
        if *choice == IconChoice::Custom && !matches!(artwork, Artwork::Custom(_)) {
            return None;
        }
        let icon = match target {
            IconTarget::Application => artwork.window(48),
            IconTarget::Tray => artwork.tray(48, false),
        }?;
        Some((icon.pixels, icon.width, icon.height))
    }

    fn prepare_icon(&self, path: &Path) -> Result<Vec<u8>, String> {
        crate::icon::prepare(path)
    }

    fn save_icon(&self, root: &Path, target: IconTarget, png: &[u8]) -> Result<(), String> {
        crate::icon::save(root, target, png)
    }

    fn autostart(&self) -> Option<Autostart> {
        (crate::autostart::SUPPORTED && !self.preview).then(crate::autostart::mode)
    }

    fn set_autostart(&self, mode: Autostart) -> Result<(), String> {
        crate::autostart::set(mode).map_err(|error| error.to_string())
    }

    fn discord_links(&self, root: &Path) -> Option<bool> {
        #[cfg(target_os = "macos")]
        if !crate::protocol::macos::available() {
            return None;
        }
        (crate::protocol::SUPPORTED && !self.preview)
            .then(|| crate::protocol::discord_enabled(root))
    }

    fn set_discord_links(&self, root: &Path, on: bool) -> Result<(), String> {
        crate::protocol::set_discord_enabled(root, on).map_err(|error| error.to_string())
    }

    fn copy_picture(&self, bytes: Vec<u8>) {
        crate::copy::picture(bytes);
    }

    fn release_memory(&self) {
        release_memory();
    }

    fn reduced_motion(&self) -> Option<bool> {
        crate::motion::reduced()
    }

    fn system_idle(&self) -> Option<std::time::Duration> {
        crate::idle::time()
    }

    #[cfg(windows)]
    fn watch_front(&self, tell: Tell) -> Option<Box<dyn std::any::Any>> {
        Some(Box::new(crate::front::watch(tell)?))
    }

    #[cfg(windows)]
    fn take_overlay_keys(&self, take: bool) {
        keybinds::take_overlay_keys(take);
    }

    #[cfg(windows)]
    fn overlay_monitor(&self) -> Option<([f32; 2], [f32; 2])> {
        let (rc, scale) = overlay_monitor_rect(crate::front::target_hwnd())?;
        let origin = [rc.left as f32 / scale, rc.top as f32 / scale];
        let size = [
            (rc.right - rc.left) as f32 / scale,
            (rc.bottom - rc.top) as f32 / scale,
        ];
        Some((origin, size))
    }

    #[cfg(windows)]
    fn place_overlay(
        &self,
        window: &dyn yapfast_iced::Window,
        interactive: bool,
        size: Option<[f32; 2]>,
    ) {
        if let Some(hwnd) = win32(window) {
            place_overlay_win32(hwnd, interactive, size);
        }
    }

    #[cfg(windows)]
    fn release_overlay(&self) {
        release_overlay_win32();
    }

    #[cfg(target_os = "linux")]
    fn color_schemes(&self) -> Option<yapfast_iced::ColorSchemes> {
        Some(crate::color_scheme::changes())
    }

    fn paste_reader(&self) -> Option<yapfast_iced::PasteReader> {
        let pasted = self.pasted.clone();
        Some(Box::new(move || pasted_files(&pasted)))
    }

    fn watch_keybinds(
        &self,
        watched: Vec<keybinds::Watched>,
        runtime: &BackgroundRuntime,
        toggled: yapfast_iced::Toggled,
        told: Box<dyn Fn(keybinds::Status) + Send + Sync>,
    ) -> Option<Box<dyn std::any::Any>> {
        if watched.is_empty() {
            return None;
        }
        let watcher = keybinds::Watcher::start(watched, runtime, toggled, move |status| {
            tracing::info!(note = status.page_note(), "keybinds");
            told(status);
        });
        Some(Box::new(watcher))
    }

    fn pause_keybinds(&self, paused: bool) {
        keybinds::pause(paused);
    }

    fn window_key(&self, scancode: Option<u32>, pressed: bool) {
        keybinds::window_key(scancode, pressed);
    }

    fn updates(&self) -> Option<&dyn yapfast_iced::Updates> {
        Some(self)
    }
}

/// The window's Win32 handle.
#[cfg(windows)]
fn win32(window: &dyn yapfast_iced::Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as _),
        _ => None,
    }
}

/// Physical bounds (`rcMonitor`) and DPI scale (`dpi / 96.0`) of the monitor
/// holding `target`, falling back to the primary monitor.
#[cfg(windows)]
fn overlay_monitor_rect(
    target: Option<windows_sys::Win32::Foundation::HWND>,
) -> Option<(windows_sys::Win32::Foundation::RECT, f32)> {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
            MonitorFromPoint, MonitorFromWindow,
        },
        UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    };
    // SAFETY: Win32 monitor queries only read display metadata for valid/null handles.
    unsafe {
        let monitor = target
            .map(|hwnd| MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))
            .filter(|monitor| !monitor.is_null())
            .unwrap_or_else(|| MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY));
        if monitor.is_null() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..std::mem::zeroed()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let scale = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) == 0
            && dpi_x > 0
        {
            dpi_x as f32 / 96.0
        } else {
            1.0
        };
        Some((info.rcMonitor, scale))
    }
}

/// Configures the Game Overlay window as a topmost, transparent Win32 tool
/// window on the active monitor. When `!interactive`, keeps pointer and focus
/// with the game (`WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`); when `interactive`,
/// clears them and focuses the overlay so the user can interact without
/// Alt+Tabbing.
#[cfg(windows)]
fn place_overlay_win32(
    hwnd: windows_sys::Win32::Foundation::HWND,
    interactive: bool,
    size: Option<[f32; 2]>,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, HWND_TOPMOST, LWA_ALPHA,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
        SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TRANSPARENT,
    };
    // SAFETY: `hwnd` is a live window of this thread's, as winit hands it.
    unsafe {
        if interactive {
            let fg = GetForegroundWindow();
            if !fg.is_null() && fg != hwnd {
                crate::front::remember_target_hwnd(fg);
            }
        }
        crate::front::set_overlay_hwnd(hwnd);

        let base = (WS_EX_TOOLWINDOW | WS_EX_LAYERED) as isize;
        let passthrough = (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) as isize;
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = if interactive {
            (style | base) & !passthrough
        } else {
            style | base | passthrough
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);

        let target = crate::front::target_hwnd().or(Some(hwnd));
        let Some((rc, scale)) = overlay_monitor_rect(target) else {
            return;
        };
        let full_w = (rc.right - rc.left).max(1);
        let full_h = (rc.bottom - rc.top).max(1);
        let (w, h) = match size {
            Some([width, height]) => (
                ((width * scale).round() as i32).clamp(1, full_w),
                ((height * scale).round() as i32).clamp(1, full_h),
            ),
            None => (full_w, full_h),
        };
        let mut flags = SWP_FRAMECHANGED | SWP_SHOWWINDOW;
        if !interactive {
            flags |= SWP_NOACTIVATE;
        }
        SetWindowPos(hwnd, HWND_TOPMOST, rc.left, rc.top, w, h, flags);
        if interactive {
            focus_overlay_win32(hwnd);
        } else if GetForegroundWindow() == hwnd {
            restore_game_focus_win32();
        }
    }
}

#[cfg(windows)]
fn focus_overlay_win32(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::{
        System::Threading::{AttachThreadInput, GetCurrentThreadId},
        UI::{
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId,
                SetForegroundWindow,
            },
        },
    };
    // SAFETY: `hwnd` is a live window owned by the current UI thread.
    unsafe {
        if SetForegroundWindow(hwnd) != 0 && GetForegroundWindow() == hwnd {
            SetFocus(hwnd);
            return;
        }
        let fg = GetForegroundWindow();
        let fg_thread = if fg.is_null() {
            0
        } else {
            GetWindowThreadProcessId(fg, std::ptr::null_mut())
        };
        let our_thread = GetCurrentThreadId();
        let attached = fg_thread != 0
            && fg_thread != our_thread
            && AttachThreadInput(our_thread, fg_thread, 1) != 0;
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        if attached {
            AttachThreadInput(our_thread, fg_thread, 0);
        }
    }
}

#[cfg(windows)]
fn restore_game_focus_win32() {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    if let Some(target) = crate::front::target_hwnd() {
        // SAFETY: `target_hwnd()` verified `IsWindow(target) != 0`.
        unsafe {
            SetForegroundWindow(target);
        }
    }
}

#[cfg(windows)]
fn release_overlay_win32() {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let had_focus = crate::front::overlay_hwnd()
        // SAFETY: `GetForegroundWindow` takes no pointers.
        .is_some_and(|hwnd| unsafe { GetForegroundWindow() } == hwnd);
    crate::front::clear_overlay_hwnd();
    if had_focus {
        restore_game_focus_win32();
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn yapfast_watch_for_termination(callback: extern "C" fn());
}

/// AppKit posts `NSApplicationWillTerminateNotification` for Cmd+Q, the
/// application menu's Quit and a logout, and exits before iced's event loop
/// returns. The observer runs the same end-of-run work the code after the
/// loop does. The tray's Quit and Restart end through iced instead and reach
/// it after the loop returns.
#[cfg(target_os = "macos")]
fn watch_for_termination() {
    extern "C" fn ended() {
        yapfast_iced::run_ended();
    }

    // SAFETY: called from `Shell::start` on AppKit's main thread before the
    // event loop runs. The observer lives for the process and its callback
    // has no borrowed state.
    unsafe { yapfast_watch_for_termination(ended) };
}

/// Files dragged over a Wayland window, through Iced's clipboard device.
#[cfg(target_os = "linux")]
fn watch_wayland_drops(tell: Tell) {
    use smithay_clipboard::FileDrop;
    use yapfast_iced::Drag;

    smithay_clipboard::on_file_drop(move |event| {
        let drag = match event {
            FileDrop::Entered { x, y } => {
                tell(Heard::Drag(Drag::Moved(x, y)));
                Drag::Entered
            }
            FileDrop::Moved { x, y } => Drag::Moved(x, y),
            FileDrop::Left => Drag::Left,
            FileDrop::Dropped(uris) => {
                let report = tell.clone();
                // Checking a file on a mounted filesystem can block.
                let checked = std::thread::Builder::new()
                    .name("yapfast-drop".into())
                    .stack_size(128 * 1024)
                    .spawn(move || {
                        let files = paste::files(&uris);
                        let drag = if files.is_empty() {
                            Drag::Left
                        } else {
                            Drag::Dropped(files)
                        };
                        report(Heard::Drag(drag));
                    });
                if let Err(error) = checked {
                    tracing::warn!(%error, "could not check dropped files");
                    return tell(Heard::Drag(Drag::Left));
                }
                return;
            }
        };
        tell(Heard::Drag(drag));
    });
}

/// Gives back memory freed with the window: glibc's free heap on Linux; the
/// heap compacted and the working set emptied on Windows, where Task
/// Manager shows the private working set.
pub fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: malloc_trim only returns free memory to the system.
        unsafe { malloc_trim(0) };
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::{
            Memory::{GetProcessHeap, HeapCompact},
            Threading::{GetCurrentProcess, SetProcessWorkingSetSize},
        };
        // SAFETY: both act on this process's own heap and working set; -1 for
        // both sizes asks Windows to take out every page it can.
        unsafe {
            HeapCompact(GetProcessHeap(), 0);
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
    tracing::info!("memory released");
}

/// What the releases mean for this build under the layout's choices.
fn outcome(choices: &UpdateChoices, found: &[Release]) -> Option<Outcome> {
    let build = crate::build_info::current();
    let current = Version::parse(build.version())?;
    Some(update::decide(
        found,
        &current,
        build.channel(),
        choices.nightlies,
        choices.skipped.as_deref(),
    ))
}

/// Whether Update and restart is offered for `release`, and the line under it:
/// what it will do, or why this copy can't update itself. A package manager's
/// copy says so elsewhere on the page.
fn install_offer(release: &Release) -> (bool, String) {
    match install::target(release) {
        Ok(target) => {
            let megabytes = target.asset().size.div_ceil(1_000_000);
            (
                true,
                i18n::fill(tr("{} MB. Yapfast restarts when it's done."), &[&megabytes]),
            )
        }
        Err(_) if update::source().manager().is_some() => (false, String::new()),
        Err(reason) => (false, reason),
    }
}

impl yapfast_iced::Updates for Shell {
    fn look(&self) {
        let mut updating = self.lock_updates();
        if updating.checking {
            return;
        }
        updating.checking = true;
        let (shared, tell) = (self.updates.clone(), self.tell.get().cloned());
        updating.look = Some(self.runtime.spawn(async move {
            let found = update::check().await;
            if let Err(error) = &found {
                tracing::warn!(%error, "could not look for a newer release");
            }
            let mut updating = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            updating.checked(found);
            drop(updating);
            if let Some(tell) = tell {
                tell(Heard::Updates);
            }
        }));
        drop(updating);
        self.tell(Heard::Updates);
    }

    fn installing(&self) -> bool {
        let updating = self.lock_updates();
        updating.installing.is_some() || updating.prepared.is_some()
    }

    fn shown(&self, choices: &UpdateChoices) -> UpdatesShown {
        let updating = self.lock_updates();
        let mut shown = UpdatesShown {
            manager: tr(update::source().manager().unwrap_or_default()).to_owned(),
            error: updating.check_error.clone(),
            install_error: updating.install_error.clone(),
            installing: updating.installing.is_some() || updating.prepared.is_some(),
            ..UpdatesShown::default()
        };
        shown.status = match &updating.found {
            _ if updating.checking => UpdateStatus::Checking,
            None if !shown.error.is_empty() => UpdateStatus::Failed,
            None => UpdateStatus::Idle,
            Some(found) => match outcome(choices, found) {
                None | Some(Outcome::UpToDate) if !shown.error.is_empty() => UpdateStatus::Failed,
                None | Some(Outcome::UpToDate) => UpdateStatus::Current,
                Some(Outcome::FromSource) => UpdateStatus::Source,
                Some(Outcome::Available(release)) => {
                    let (can_install, note) = install_offer(&release);
                    shown.can_install = can_install && updating.installing.is_none();
                    shown.install_note = note;
                    shown.latest = release.tag;
                    shown.notes = release.notes;
                    UpdateStatus::Available
                }
                Some(Outcome::Skipped(release)) => {
                    shown.latest = release.tag;
                    shown.notes = release.notes;
                    UpdateStatus::Skipped
                }
            },
        };
        if let Some(installing) = &updating.installing {
            let (stage, fraction) = installing.read();
            (shown.install_text, shown.install_progress) = match (stage, fraction) {
                (Stage::Starting, _) => (tr("Preparing…").to_owned(), -1.0),
                (Stage::Downloading, Some(done)) => (
                    i18n::fill(tr("Downloading {}%"), &[&format!("{:.0}", done * 100.0)]),
                    done,
                ),
                (Stage::Downloading, None) => (tr("Downloading").to_owned(), -1.0),
                (Stage::Testing, _) => (tr("Checking the update…").to_owned(), -1.0),
                (Stage::Installing, _) => (tr("Restarting…").to_owned(), 1.0),
                (Stage::Cancelled, _) => (String::new(), -1.0),
            };
            shown.can_cancel = matches!(stage, Stage::Starting | Stage::Downloading);
        } else if updating.prepared.is_some() {
            (shown.install_text, shown.install_progress) = (tr("Restarting…").to_owned(), 1.0);
        }
        shown
    }

    fn offered(&self, choices: &UpdateChoices) -> Option<Offered> {
        let updating = self.lock_updates();
        let found = updating.found.as_ref()?;
        let (release, skipped) = match outcome(choices, found)? {
            Outcome::Available(release) => (release, false),
            Outcome::Skipped(release) => (release, true),
            Outcome::UpToDate | Outcome::FromSource => return None,
        };
        Some(Offered {
            tag: release.tag,
            page: release.page,
            skipped,
        })
    }

    fn install(&self, choices: &UpdateChoices) {
        let mut updating = self.lock_updates();
        if updating.installing.is_some() || updating.prepared.is_some() {
            return;
        }
        let Some(found) = &updating.found else {
            return;
        };
        let Some(Outcome::Available(release)) = outcome(choices, found) else {
            return;
        };
        updating.install_error.clear();
        let started = install::target(&release)
            .and_then(|target| update::client().map(|client| (target, client)));
        let (target, client) = match started {
            Ok(started) => started,
            Err(why) => {
                updating.install_error = why;
                drop(updating);
                self.tell(Heard::Updates);
                return;
            }
        };
        let progress = Arc::new(Progress::default());
        let (runtime, shared, tell) = (
            self.runtime.clone(),
            self.updates.clone(),
            self.tell.get().cloned(),
        );
        let reading = progress.clone();
        updating.install = Some(self.runtime.spawn(async move {
            let result =
                install::prepare(&runtime, &client, &release, &target, reading.clone()).await;
            let mut updating = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !updating
                .installing
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &reading))
            {
                return;
            }
            updating.installing = None;
            match result {
                Ok(prepared) => {
                    tracing::info!(?prepared, "the update is ready; restarting to finish it");
                    updating.prepared = Some(prepared);
                }
                Err(error) => {
                    tracing::warn!(%error, "the update failed");
                    updating.install_error = error;
                }
            }
            drop(updating);
            if let Some(tell) = tell {
                tell(Heard::Updates);
            }
        }));
        updating.installing = Some(progress);
        drop(updating);
        self.tell(Heard::Updates);
    }

    fn cancel(&self) {
        let mut updating = self.lock_updates();
        let Some(installing) = &updating.installing else {
            return;
        };
        // Past the download, the new version is being tried, and goes on.
        if !installing.cancel() {
            return;
        }
        updating.installing = None;
        updating.install = None;
        drop(updating);
        self.tell(Heard::Updates);
    }

    fn ready(&self) -> bool {
        self.lock_updates().prepared.is_some()
    }
}

#[cfg(any(target_os = "linux", windows))]
impl yapfast_iced::PointerAt for crate::drop::Pointer {
    fn at(&self) -> Option<(f64, f64)> {
        crate::drop::Pointer::at(self)
    }
}

/// What a paste attaches: files copied in a file manager, or a picture
/// saved as `image.<extension>` in a folder of its own under `pasted`, as in
/// Discord; none for text. Blocks while the copying app sends its data.
fn pasted_files(pasted: &Mutex<Option<tempfile::TempDir>>) -> Option<Vec<PathBuf>> {
    match paste::read() {
        paste::Clipboard::Files(files) => Some(files),
        paste::Clipboard::Picture(bytes, extension) => {
            let mut folder = pasted.lock().ok()?;
            if folder.is_none() {
                *folder = tempfile::Builder::new()
                    .prefix("yapfast-pasted-")
                    .tempdir()
                    .inspect_err(
                        |error| tracing::warn!(%error, "could not make a folder for pasted pictures"),
                    )
                    .ok();
            }
            let folder = tempfile::Builder::new()
                .prefix("")
                .tempdir_in(folder.as_ref()?.path())
                .ok()?
                .keep();
            let path = folder.join(format!("image.{extension}"));
            std::fs::write(&path, bytes).ok()?;
            Some(vec![path])
        }
        paste::Clipboard::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_release_check_keeps_the_last_successful_result() {
        let mut updating = Updating::default();
        let release = Release {
            version: Version::parse("v9.0.0").unwrap(),
            tag: "v9.0.0".into(),
            page: String::new(),
            assets: Vec::new(),
            notes: String::new(),
        };
        updating.checked(Ok(vec![release.clone()]));
        updating.checking = true;
        updating.checked(Err("offline".into()));

        assert!(!updating.checking);
        assert_eq!(updating.check_error, "offline");
        assert_eq!(updating.found.as_deref(), Some(&[release][..]));

        updating.checked(Ok(Vec::new()));
        assert!(updating.check_error.is_empty());
        assert_eq!(updating.found.as_deref(), Some(&[][..]));
    }
}
