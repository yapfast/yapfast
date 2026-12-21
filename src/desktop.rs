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
    Autostart, Heard, IconChoice, IconTarget, Offered, Tell, TrayChoice, UpdateChannel,
    UpdateChoices, UpdateStatus, UpdatesShown,
};

use crate::{
    icon::Artwork,
    keybinds, paste,
    update::{
        self, Outcome, Release, UpdateError, Version,
        install::pending,
        install::{self, Prepared, Progress, Stage},
        rebuild,
    },
};

/// What the window asks of the desktop, for one start of Yapfast.
pub struct Shell {
    runtime: Arc<BackgroundRuntime>,
    /// The preview offers neither starting at sign-in nor Discord's links.
    preview: bool,
    root: PathBuf,
    manager: String,
    supported: bool,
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
    status: UpdateStatus,
    error: String,
    offer: Option<Offer>,
    checked: Option<std::time::SystemTime>,
    flight: Flight,
    task: Option<yapfast_core::runtime::BackgroundTask<()>>,
    cleanup: Option<yapfast_core::runtime::BackgroundTask<()>>,
    progress: Option<Arc<Progress>>,
    auto_start: bool,
    staged: bool,
    install_error: String,
    /// An update that is ready for `main` to finish once the window closes.
    prepared: Option<Prepared>,
}

impl Shell {
    pub fn new(
        runtime: Arc<BackgroundRuntime>,
        preview: bool,
        instance: crate::instance::Instance,
        root: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            preview,
            root,
            manager: tr(update::source().manager().unwrap_or_default()).to_owned(),
            supported: if default_channel() == UpdateChannel::Source {
                rebuild::program().is_ok()
            } else {
                update::source() == update::Source::AppImage
                    || (cfg!(windows)
                        && update::source().manager().is_none()
                        && std::env::current_exe()
                            .is_ok_and(|p| p.with_file_name("unins000.exe").is_file()))
            },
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
        root.path().to_owned(),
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

    fn show(&self, unread: bool, call: bool) {
        self.0.show(crate::tray::Shown { unread, call });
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
        self.instance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .listen(move |launch| {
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
        crate::drop::Pointer::of(window, scale)
            .map(|pointer| Box::new(pointer) as Box<dyn yapfast_iced::PointerAt>)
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
        cfg!(any(windows, target_os = "linux"))
    }

    #[cfg(any(windows, target_os = "linux"))]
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

fn default_channel() -> UpdateChannel {
    use crate::build_info::Channel;
    match crate::build_info::current().channel() {
        Channel::Nightly => UpdateChannel::Nightly,
        Channel::Development => UpdateChannel::Source,
        _ => UpdateChannel::Stable,
    }
}

#[derive(Default)]
struct Flight(std::sync::atomic::AtomicBool);

impl Flight {
    fn begin(&self) -> bool {
        !self.0.swap(true, std::sync::atomic::Ordering::AcqRel)
    }
    fn end(&self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[test]
fn only_one_update_worker_can_enter() {
    let flight = Flight::default();
    std::thread::scope(|scope| {
        let other = scope.spawn(|| flight.begin());
        let here = flight.begin();
        assert_ne!(here, other.join().ok() == Some(true));
    });
    flight.end();
    assert!(flight.begin());
}

#[derive(Default)]
struct Offer {
    tag: String,
    notes: String,
    page: String,
    note: String,
    can_install: bool,
    release: Option<Release>,
}

fn check(
    runtime: &BackgroundRuntime,
    choices: &UpdateChoices,
    progress: &Progress,
) -> Result<Option<Offer>, UpdateError> {
    if choices.channel == UpdateChannel::Source {
        return Ok(rebuild::latest()?.map(|tag| Offer {
            page: format!("https://github.com/yapfast/yapfast/commit/{tag}"),
            tag,
            can_install: true,
            ..Offer::default()
        }));
    }
    let releases = update::retry(|| runtime.block_on(update::check()), progress)?;
    let build = crate::build_info::current();
    let version = Version::parse(build.version()).ok_or(UpdateError::Invalid)?;
    let Outcome::Available(mut release) = update::decide(
        &releases,
        &version,
        crate::build_info::Channel::Stable,
        choices.channel == UpdateChannel::Nightly,
        None,
    ) else {
        return Ok(None);
    };
    let (can_install, note) = if default_channel() == UpdateChannel::Source {
        (false, tr("Choose Source to rebuild this copy.").to_owned())
    } else {
        install_offer(&release)
    };
    Ok(Some(Offer {
        tag: release.tag.clone(),
        page: release.page.clone(),
        notes: std::mem::take(&mut release.notes),
        note,
        can_install,
        release: Some(release),
    }))
}

fn staged_path(root: &Path) -> PathBuf {
    rebuild::program().map_or_else(
        |_| pending::folder(root),
        |exe| exe.with_extension("update"),
    )
}

fn resume(runtime: &BackgroundRuntime, root: &Path) -> Result<Option<Prepared>, UpdateError> {
    pending::cleanup(root);
    if default_channel() != UpdateChannel::Source {
        pending::previous_install(root, crate::build_info::current().version())?;
    }
    if let Ok(exe) = rebuild::program() {
        let _ = std::fs::remove_file(exe.with_extension("update.old"));
    }
    let path = staged_path(root);
    if !path.is_dir() {
        return Ok(None);
    }
    let choices = yapfast_iced::saved_update_choices(root, default_channel());
    let result = if !choices.automatic {
        Ok(None)
    } else if choices.channel == UpdateChannel::Source && default_channel() == UpdateChannel::Source
    {
        rebuild::program()
            .and_then(|exe| rebuild::apply(&exe))
            .map(Some)
    } else {
        runtime.block_on(pending::resume(root, runtime, &choices))
    };
    if pending::discard(&path).is_err() {
        tracing::warn!("could not remove staged update files");
    }
    result
}

impl Shell {
    pub fn resume_update(&self) -> Option<Prepared> {
        let root = self.root.clone();
        let runtime = self.runtime.clone();
        let task = self.runtime.spawn_blocking(move || resume(&runtime, &root));
        match self
            .runtime
            .block_on(task)
            .unwrap_or(Err(UpdateError::Storage))
        {
            Ok(prepared) => prepared,
            Err(error) => {
                tracing::warn!(reason = error.kind(), "could not apply staged update");
                self.lock_updates().install_error = error.message();
                None
            }
        }
    }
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
    fn default_channel(&self) -> UpdateChannel {
        default_channel()
    }

    fn look(&self, choices: UpdateChoices) {
        let mut updating = self.lock_updates();
        if updating.staged || updating.prepared.is_some() || !updating.flight.begin() {
            return;
        }
        let startup_failure = updating.checked.is_none() && !updating.install_error.is_empty();
        if !startup_failure {
            updating.install_error.clear();
        }
        updating.status = UpdateStatus::Checking;
        updating.offer = None;
        let progress = Arc::new(Progress::default());
        updating.progress = Some(progress.clone());
        let (shared, tell, runtime) = (
            self.updates.clone(),
            self.tell.get().cloned(),
            self.runtime.clone(),
        );
        updating.task = Some(self.runtime.spawn_blocking(move || {
            progress.record("Checking");
            let result = check(&runtime, &choices, &progress);
            let mut state = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.checked = Some(std::time::SystemTime::now());
            state.progress = None;
            state.status = match result {
                Ok(offer) => {
                    state.auto_start = choices.automatic
                        && !startup_failure
                        && offer.as_ref().is_some_and(|o| {
                            o.can_install && Some(&o.tag) != choices.skipped.as_ref()
                        });
                    state.offer = offer;
                    progress.record("Idle");
                    if state.offer.is_some() {
                        UpdateStatus::Available
                    } else {
                        UpdateStatus::Current
                    }
                }
                Err(error) => {
                    progress.record("Failed");
                    tracing::warn!(reason = error.kind(), "update check failed");
                    state.error = error.message();
                    UpdateStatus::Failed
                }
            };
            state.flight.end();
            drop(state);
            if let Some(tell) = tell {
                tell(Heard::Updates);
            }
        }));
        drop(updating);
        self.tell(Heard::Updates);
    }

    fn staged(&self) -> bool {
        self.lock_updates().staged
    }
    fn start_automatically(&self) -> bool {
        std::mem::take(&mut self.lock_updates().auto_start)
    }

    fn discard(&self) {
        let mut updating = self.lock_updates();
        updating.auto_start = false;
        if std::mem::take(&mut updating.staged) {
            let root = self.root.clone();
            updating.cleanup = Some(self.runtime.spawn_blocking(move || {
                let _ = pending::discard(&staged_path(&root));
            }));
        }
    }

    fn installing(&self) -> bool {
        let state = self.lock_updates();
        state.status != UpdateStatus::Checking
            && (state.progress.is_some() || state.prepared.is_some())
    }

    fn shown(&self, choices: &UpdateChoices) -> UpdatesShown {
        let updating = self.lock_updates();
        let source_build = choices.channel == UpdateChannel::Source;
        let mut shown = UpdatesShown {
            source_build,
            supported: !self.preview
                && self.supported
                && source_build == (default_channel() == UpdateChannel::Source),
            checked: updating.checked,
            staged: updating.staged,
            manager: self.manager.clone(),
            status: updating.status,
            error: updating.error.clone(),
            install_error: updating.install_error.clone(),
            installing: updating.status != UpdateStatus::Checking
                && (updating.progress.is_some() || updating.prepared.is_some()),
            ..UpdatesShown::default()
        };
        if let Some(offer) = &updating.offer {
            if choices.skipped.as_ref() == Some(&offer.tag) {
                shown.status = UpdateStatus::Skipped;
            }
            shown.latest.clone_from(&offer.tag);
            shown.notes.clone_from(&offer.notes);
            shown.can_install = offer.can_install && !shown.installing && !self.preview;
            if !shown.staged {
                shown.install_note.clone_from(&offer.note);
            }
        }
        if let Some(installing) = &updating.progress {
            let (stage, fraction) = installing.read();
            (shown.install_text, shown.install_progress) = match (stage, fraction) {
                (Stage::Starting, _) => (tr("Preparing…").to_owned(), -1.0),
                (Stage::Downloading, Some(done)) => (
                    i18n::fill(tr("Downloading {}%"), &[&format!("{:.0}", done * 100.0)]),
                    done,
                ),
                (Stage::Downloading, None) => (tr("Downloading").to_owned(), -1.0),
                (Stage::Testing, _) => (tr("Checking the update…").to_owned(), -1.0),
                (Stage::Staged, _) => (
                    tr("Update staged. It will apply on the next launch.").to_owned(),
                    1.0,
                ),
                (Stage::Installing, _) => (tr("Restarting…").to_owned(), 1.0),
                (Stage::Cancelled, _) => (String::new(), -1.0),
            };
            shown.can_cancel =
                !source_build && matches!(stage, Stage::Starting | Stage::Downloading);
        } else if updating.prepared.is_some() {
            (shown.install_text, shown.install_progress) = (tr("Restarting…").to_owned(), 1.0);
        }
        shown
    }

    fn offered(&self, choices: &UpdateChoices) -> Option<Offered> {
        let state = self.lock_updates();
        let offer = state.offer.as_ref()?;
        Some(Offered {
            tag: offer.tag.clone(),
            page: offer.page.clone(),
            skipped: choices.skipped.as_ref() == Some(&offer.tag),
        })
    }

    fn install(&self, choices: &UpdateChoices, automatic: bool) {
        let mut state = self.lock_updates();
        let Some(offer) = state.offer.as_ref() else {
            return;
        };
        if self.preview
            || !offer.can_install
            || choices.skipped.as_ref() == Some(&offer.tag)
            || state.staged
            || state.prepared.is_some()
            || (offer.release.is_none() != (choices.channel == UpdateChannel::Source))
            || !state.flight.begin()
        {
            return;
        }
        let release = offer.release.clone();
        let tag = offer.tag.clone();
        state.install_error.clear();
        let progress = Arc::new(Progress::default());
        state.progress = Some(progress.clone());
        let (shared, tell, runtime, root) = (
            self.updates.clone(),
            self.tell.get().cloned(),
            self.runtime.clone(),
            self.root.clone(),
        );
        state.task = Some(self.runtime.spawn_blocking(move || {
            progress.record("Starting");
            let result = (|| -> Result<Option<Prepared>, UpdateError> {
                if let Some(release) = release {
                    let target = install::target(&release)?;
                    let client = update::client()?;
                    if automatic {
                        update::retry(
                            || {
                                runtime.block_on(pending::stage(
                                    &root, &client, &release, &target, &progress,
                                ))
                            },
                            &progress,
                        )?;
                        Ok(None)
                    } else {
                        Ok(Some(runtime.block_on(install::prepare(
                            &runtime,
                            &client,
                            &release,
                            &target,
                            progress.clone(),
                        ))?))
                    }
                } else {
                    rebuild::build(&tag, &progress)?;
                    if automatic {
                        return Ok(None);
                    }
                    let exe = rebuild::program()?;
                    progress.stage(Stage::Installing)?;
                    let prepared = rebuild::apply(&exe);
                    let _ = pending::discard(&exe.with_extension("update"));
                    prepared.map(Some)
                }
            })();
            let mut state = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.progress = None;
            match result {
                Ok(Some(prepared)) => state.prepared = Some(prepared),
                Ok(None) => state.staged = true,
                Err(_) if progress.read().0 == Stage::Cancelled => progress.record("Cancelled"),
                Err(error) => {
                    progress.record("Failed");
                    tracing::warn!(reason = error.kind(), "update installation failed");
                    state.install_error = error.message();
                }
            }
            state.flight.end();
            drop(state);
            if let Some(tell) = tell {
                tell(Heard::Updates);
            }
        }));
        drop(state);
        self.tell(Heard::Updates);
    }

    fn cancel(&self) {
        if let Some(progress) = &self.lock_updates().progress {
            progress.cancel();
        }
    }

    fn ready(&self) -> bool {
        self.lock_updates().prepared.is_some()
    }
}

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
