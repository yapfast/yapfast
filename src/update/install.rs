//! Downloads a release and puts it in place of the running program, when a
//! person presses Update and restart in Settings' About page.
//!
//! Only two installs replace themselves, because only they own their files:
//!
//! - **A Linux AppImage** is one file the person can write to. The release's
//!   AppImage is downloaded next to it, checked against the release's
//!   `SHA256SUMS.txt` once that file's signature is ([`super::signature`]),
//!   started once with `--smoke-test` to see that it runs on
//!   this computer, and renamed over the old file, which is atomic on one
//!   filesystem. The running copy keeps working from the file it has open.
//! - **Windows' installer** put the program in a folder with its uninstaller
//!   beside it. The release's installer is downloaded to the temporary folder
//!   and checked; after Yapfast has quit, a hidden `cmd` runs it silently,
//!   waits, and starts the program again, as a silent Inno Setup run starts
//!   nothing itself.
//!
//! Every other copy (a package manager's, Flatpak, a portable ZIP, a build from
//! source) is left alone, with the reason. A release file is streamed to disk in
//! chunks, hashed as it arrives, and used only when its SHA-256 matches the sum
//! the release published and signed; a failure at any step leaves the old program
//! running and the downloaded file removed.

use std::{
    collections::HashMap,
    fmt::Write as _,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
};

use sha2::{Digest, Sha256};
use yapfast_core::runtime::BackgroundRuntime;

use super::{Asset, Release, Source, UpdateError, signature};
pub mod pending;
pub const BLOCK: usize = 64 * 1024;
use yapfast_core::i18n::{self, later, tr};

/// What an update will replace, and with which of the release's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The AppImage at this path.
    AppImage { asset: Asset, current: PathBuf },
    /// The installed program at this path.
    Installer {
        asset: Asset,
        program: PathBuf,
        download_dir: PathBuf,
    },
}

impl Target {
    pub fn asset(&self) -> &Asset {
        match self {
            Target::AppImage { asset, .. } | Target::Installer { asset, .. } => asset,
        }
    }

    fn staging_dir(&self) -> PathBuf {
        match self {
            Target::AppImage { current, .. } => current
                .parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_owned(),
            Target::Installer { download_dir, .. } => download_dir.clone(),
        }
    }

    /// A file owned by this attempt: beside the AppImage, so the rename stays
    /// on one filesystem, or in the temporary folder for the installer.
    fn staging(&self) -> std::io::Result<tempfile::TempPath> {
        let folder = self.staging_dir();
        std::fs::create_dir_all(&folder)?;
        let suffix = match self {
            Target::AppImage { .. } => ".part",
            Target::Installer { .. } => ".exe",
        };
        remove_stale_staging(&folder, suffix);
        tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .suffix(suffix)
            .tempfile_in(&folder)
            .map(tempfile::NamedTempFile::into_temp_path)
    }
}

/// How a download's file is named until it is checked, after a random part.
const STAGING_PREFIX: &str = ".yapfast-download-";

/// Removes the files attempts that died (a crash, a power cut) left in
/// `folder`, as each attempt's file has a name of its own and none is reused.
/// A download still going writes to its file all the time, so one untouched
/// for an hour is no attempt's any more.
fn remove_stale_staging(folder: &Path, suffix: &str) {
    const STALE: std::time::Duration = std::time::Duration::from_secs(60 * 60);
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(STAGING_PREFIX) && name.ends_with(suffix)) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if stale && suffix == ".tmp" && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = pending::discard(&entry.path());
        } else if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// What this build's release files are named with after the version: the
/// Matrix (full) preview's, or nothing for the release. An update installs
/// its own flavour's file and never another's.
pub const FLAVOUR: &str = if cfg!(feature = "matrix") {
    "-full-preview"
} else {
    ""
};

/// Every flavour's suffix but the release's, which has none.
const FLAVOURS: [&str; 1] = ["-full-preview"];

/// Whether a release file `name` is `flavour`'s file for this platform,
/// whose names end in `platform`: `Yapfast-0.5.0-x86_64.AppImage` is the
/// release's and `Yapfast-0.5.0-full-preview-x86_64.AppImage` the full
/// preview's, though both end the same.
fn of_flavour(name: &str, platform: &str, flavour: &str) -> bool {
    let Some(stem) = name.strip_suffix(platform) else {
        return false;
    };
    let named = FLAVOURS
        .into_iter()
        .find(|known| stem.ends_with(known))
        .unwrap_or("");
    named == flavour
}

/// The release's file for this install, of this build's `flavour`. The
/// reason it has none is the text About shows beside Update and restart's
/// absence.
pub fn target_for(
    release: &Release,
    source: Source,
    program: &Path,
    appimage: Option<&Path>,
    flavour: &str,
) -> Result<Target, String> {
    // Only Inno Setup leaves this uninstaller beside the executable.
    let source = if source == Source::Installer && !program.with_file_name("unins000.exe").is_file()
    {
        Source::Other
    } else {
        source
    };
    let suffix = match source {
        Source::AppImage if cfg!(target_arch = "x86_64") => "-x86_64.AppImage",
        Source::AppImage if cfg!(target_arch = "aarch64") => "-aarch64.AppImage",
        Source::Installer if cfg!(target_arch = "x86_64") => "-windows-x64-setup.exe",
        Source::AppImage | Source::Installer => {
            return Err(tr("There's no download for your system yet.").into());
        }
        Source::Manager(name) => return Err(i18n::fill(tr("{} updates this copy."), &[&tr(name)])),
        Source::Other => {
            return Err(tr(
                "This copy can't update itself. Get the new version from the release page.",
            )
            .into());
        }
    };
    let asset = release
        .assets
        .iter()
        .find(|asset| of_flavour(&asset.name, suffix, flavour))
        .ok_or_else(|| match source {
            Source::Installer => {
                tr("There's no Windows installer for this version yet.").to_owned()
            }
            _ => tr("There's no AppImage for this version yet.").to_owned(),
        })?
        .clone();
    sums_of(release).ok_or(tr("This release doesn't publish SHA256SUMS.txt."))?;
    signature_of(release).ok_or(tr(UNSIGNED))?;
    match source {
        Source::AppImage => {
            let current = appimage
                .ok_or(tr("The AppImage's own path isn't known."))?
                .to_path_buf();
            let folder = current.parent().ok_or(tr("The AppImage has no folder."))?;
            if !writable(folder) {
                return Err(tr("Yapfast can't write to the AppImage's folder.").into());
            }
            Ok(Target::AppImage { asset, current })
        }
        _ => {
            let folder = program.parent().ok_or(tr("Yapfast has no folder."))?;
            if !writable(folder) {
                return Err(tr("Yapfast can't write to its own folder.").into());
            }
            Ok(Target::Installer {
                asset,
                program: program.to_path_buf(),
                download_dir: std::env::temp_dir().join("yapfast-update"),
            })
        }
    }
}

/// [`target_for`] for the running program.
pub fn target(release: &Release) -> Result<Target, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let mut source = super::source();
    // An install the person put in a folder of their choosing is still the
    // installer's, which its uninstaller beside the program shows.
    if cfg!(windows)
        && source == Source::Other
        && program
            .parent()
            .is_some_and(|folder| folder.join("unins000.exe").is_file())
    {
        source = Source::Installer;
    }
    target_for(release, source, &program, appimage.as_deref(), FLAVOUR)
}

/// Whether a file can be made in `folder`.
fn writable(folder: &Path) -> bool {
    tempfile::Builder::new()
        .prefix(".yapfast-write-test")
        .tempfile_in(folder)
        .is_ok()
}

/// The sums the release published for its files.
fn sums_of(release: &Release) -> Option<&Asset> {
    release
        .assets
        .iter()
        .find(|asset| asset.name == "SHA256SUMS.txt")
}

/// The signature of the release's sums.
fn signature_of(release: &Release) -> Option<&Asset> {
    release
        .assets
        .iter()
        .find(|asset| asset.name == signature::FILE)
}

/// Why a release without a signature isn't installed.
const UNSIGNED: &str = later("This release isn't signed, so it can't be installed from here.");

/// Reads `sha256sum`'s output: a hash, then the file's name, which a `*`
/// marks as read in binary mode.
fn parse_sums(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (hash, name) = line.split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*');
            (hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty())
                .then(|| (name.to_owned(), hash.to_ascii_lowercase()))
        })
        .collect()
}

/// Where an update has got to, for About's progress line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Starting,
    Downloading,
    Testing,
    Installing,
    Cancelled,
    Staged,
}

/// Progress the update task writes and About reads on a timer, so no event
/// loop call comes from the download.
#[derive(Default)]
pub struct Progress {
    stage: AtomicU8,
    wake: std::sync::Condvar,
    gate: std::sync::Mutex<Option<std::task::Waker>>,
    started: std::sync::OnceLock<std::time::Instant>,
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    pub fn record(&self, state: &'static str) {
        let elapsed = self.started.get_or_init(std::time::Instant::now).elapsed();
        tracing::info!(
            state,
            elapsed_ms = elapsed.as_millis() as u64,
            bytes = self.done.load(Ordering::Relaxed),
            "update state changed"
        );
    }

    async fn cancellable<T>(
        &self,
        work: impl Future<Output = Result<T, UpdateError>>,
    ) -> Result<T, UpdateError> {
        let mut work = std::pin::pin!(work);
        std::future::poll_fn(|cx| {
            {
                let mut gate = self.gate.lock().map_err(|_| UpdateError::Invalid)?;
                self.active()?;
                *gate = Some(cx.waker().clone());
            }
            work.as_mut().poll(cx)
        })
        .await
    }

    pub fn wait(&self, delay: std::time::Duration) -> Result<(), UpdateError> {
        let guard = self.gate.lock().map_err(|_| UpdateError::Invalid)?;
        let _wait = self
            .wake
            .wait_timeout_while(guard, delay, |_| self.read().0 != Stage::Cancelled)
            .map_err(|_| UpdateError::Invalid)?;
        self.active()
    }

    pub fn active(&self) -> Result<(), UpdateError> {
        if self.read().0 == Stage::Cancelled {
            Err(tr("The update stopped partway.").into())
        } else {
            Ok(())
        }
    }

    pub fn stage(&self, stage: Stage) -> Result<(), String> {
        self.record(match stage {
            Stage::Starting => "Starting",
            Stage::Downloading => "Downloading",
            Stage::Testing => "Verifying",
            Stage::Installing => "Applying",
            Stage::Cancelled => "Cancelled",
            Stage::Staged => "Staged",
        });
        self.stage
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                (current != Stage::Cancelled as u8).then_some(stage as u8)
            })
            .map(|_| ())
            .map_err(|_| tr("The update stopped partway.").to_owned())
    }

    pub fn cancel(&self) -> bool {
        let guard = self.gate.lock();
        let cancelled = self
            .stage
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                (current <= Stage::Downloading as u8).then_some(Stage::Cancelled as u8)
            })
            .is_ok();
        if let Ok(mut gate) = guard
            && let Some(waker) = gate.take()
        {
            waker.wake();
        }
        self.wake.notify_all();
        cancelled
    }

    /// The stage now, and how much of the download is done (0 to 1), or
    /// nothing when it isn't known.
    pub fn read(&self) -> (Stage, Option<f32>) {
        let stage = match self.stage.load(Ordering::Relaxed) {
            1 => Stage::Downloading,
            2 => Stage::Testing,
            3 => Stage::Installing,
            4 => Stage::Cancelled,
            5 => Stage::Staged,
            _ => Stage::Starting,
        };
        let total = self.total.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed);
        let fraction = (total > 0).then(|| (done as f64 / total as f64).min(1.0) as f32);
        (stage, fraction)
    }
}

/// Reads a small file of the release's, the sums or their signature, whole;
/// one over `limit` bytes isn't the release's.
async fn fetch_small(
    client: &reqwest::Client,
    url: &str,
    limit: u64,
) -> Result<String, UpdateError> {
    const TOO_LARGE: &str = later("The release's sums are too large to be right.");
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(|response| response.error_for_status())?;
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(tr(TOO_LARGE).into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if (bytes.len() + chunk.len()) as u64 > limit {
            return Err(tr(TOO_LARGE).into());
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| UpdateError::Invalid)
}

/// Downloads `url` to `to` a chunk at a time, hashing as it goes; returns the
/// SHA-256 as lower-case hex.
async fn download(
    client: &reqwest::Client,
    url: &str,
    to: &Path,
    expected_size: u64,
    progress: &Progress,
) -> Result<String, UpdateError> {
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(|response| response.error_for_status())?;
    progress.total.store(
        response.content_length().unwrap_or(expected_size),
        Ordering::Relaxed,
    );
    progress.done.store(0, Ordering::Relaxed);
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::File::create(to)?;
    let mut hasher = Sha256::new();
    while let Some(chunk) = response.chunk().await? {
        for block in chunk.chunks(BLOCK) {
            progress.active()?;
            hasher.update(block);
            file.write_all(block)?;
            progress
                .done
                .fetch_add(block.len() as u64, Ordering::Relaxed);
        }
    }
    file.sync_all()?;
    Ok(hex(&hasher.finalize()))
}

/// Bytes as lower-case hexadecimal.
fn hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Check an AppImage or local rebuild before replacing the running file.
pub(super) fn smoke_test(program: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| error.to_string())?;
    }
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .arg("--smoke-test")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| i18n::fill(tr("The new version wouldn't start: {}."), &[&error]))?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(tr("The new version didn't pass its start-up check.").into()),
            Ok(None) if started.elapsed() > std::time::Duration::from_secs(60) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(tr("The new version's start-up check took too long.").into());
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(error) => return Err(error.to_string()),
        }
    }
}

/// What [`prepare`] left ready, for the program to finish once it has quit.
#[derive(Debug)]
pub enum Prepared {
    /// An AppImage or source build was replaced. Start this file.
    Replaced(PathBuf),
    /// The installer is checked and waiting; running it replaces the program.
    Installer {
        installer: tempfile::TempPath,
        program: PathBuf,
    },
}

/// Downloads `target`'s file, checks it against the release's sums, and gets
/// it ready: an AppImage is tested and put in place, an installer waits. On a
/// failure the downloaded file is removed.
pub async fn prepare(
    runtime: &BackgroundRuntime,
    client: &reqwest::Client,
    release: &Release,
    target: &Target,
    progress: Arc<Progress>,
) -> Result<Prepared, String> {
    let verified = verified(client, release, target, &progress)
        .await
        .map_err(|error| error.message())?;
    apply(runtime, target, verified.part, &progress).await
}

struct Verified {
    part: tempfile::TempPath,
    sums: String,
    signed: String,
}

async fn verified(
    client: &reqwest::Client,
    release: &Release,
    target: &Target,
    progress: &Progress,
) -> Result<Verified, UpdateError> {
    progress
        .cancellable(transfer(client, release, target, progress))
        .await
}

async fn transfer(
    client: &reqwest::Client,
    release: &Release,
    target: &Target,
    progress: &Progress,
) -> Result<Verified, UpdateError> {
    let asset = target.asset();
    let sums = sums_of(release).ok_or(tr("This release doesn't publish SHA256SUMS.txt."))?;
    let signed = signature_of(release).ok_or(tr(UNSIGNED))?;
    let sums = fetch_small(client, &sums.url, 1 << 20).await?;
    let signed = fetch_small(client, &signed.url, signature::LIMIT).await?;
    signature::verify(&signature::KEYS, sums.as_bytes(), &signed, release)?;
    let hashes = parse_sums(&sums);
    let expected = hashes.get(&asset.name).ok_or_else(|| {
        i18n::fill(
            tr("The download of {} couldn't be verified, so it wasn't installed."),
            &[&asset.name],
        )
    })?;
    progress.stage(Stage::Downloading)?;
    let part = target.staging().map_err(|error| error.to_string())?;
    let actual = download(client, &asset.url, &part, asset.size, progress).await?;
    progress.stage(Stage::Testing)?;
    if &actual != expected {
        return Err(i18n::fill(
            tr("{} doesn't match the sum the release published."),
            &[&asset.name],
        )
        .into());
    }
    Ok(Verified { part, sums, signed })
}

async fn apply(
    runtime: &BackgroundRuntime,
    target: &Target,
    part: tempfile::TempPath,
    progress: &Progress,
) -> Result<Prepared, String> {
    match target {
        Target::AppImage { current, .. } => {
            #[cfg(unix)]
            {
                let (new, to) = (part.to_path_buf(), current.clone());
                runtime
                    .spawn_blocking(move || {
                        smoke_test(&new)?;
                        // The same folder, so the rename is atomic: the old
                        // program is there or the new one, never half of either.
                        std::fs::rename(&new, &to).map_err(|error| error.to_string())
                    })
                    .await
                    .map_err(|_| tr("The update stopped partway.").to_owned())??;
                progress.stage(Stage::Installing)?;
                Ok(Prepared::Replaced(current.clone()))
            }
            #[cfg(not(unix))]
            {
                let _ = (runtime, current);
                Err(tr("AppImages are for Linux.").into())
            }
        }
        Target::Installer { program, .. } => {
            progress.stage(Stage::Installing)?;
            Ok(Prepared::Installer {
                installer: part,
                program: program.clone(),
            })
        }
    }
}

/// The command line `cmd` runs on Windows: the installer, silent and waited
/// for, then the program again with the arguments it was started with (the
/// data folder it used, say), then the installer's file removed. `None` when a
/// path or argument holds a character `cmd` would read as more than a name
/// (`"` can't be in a Windows path; `%` would expand a variable).
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only Windows runs an installer")
)]
pub fn windows_command(
    installer: &Path,
    program: &Path,
    arguments: &[String],
    log: &Path,
) -> Option<String> {
    let quoted = |path: &Path| {
        let text = path.to_str()?;
        (!text.contains(['"', '%', '\r', '\n'])).then(|| format!("\"{text}\""))
    };
    let (installer, program, log) = (quoted(installer)?, quoted(program)?, quoted(log)?);
    let mut program = program;
    for argument in arguments {
        let argument = quoted(Path::new(argument))?;
        program.push(' ');
        program.push_str(&argument);
    }
    // Inno Setup's own switches: no pages, no message boxes, no restart, and
    // the running program closed (it has quit already, so it's belt and braces).
    // Skip the startup task so the installer preserves the user's Run entry.
    let log_switch = format!("/LOG={log}");
    Some(format!(
        "start \"\" /wait {installer} /SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /MERGETASKS=\"!startonsignin\" {log_switch} & start \"\" {program} & del /q {installer}"
    ))
}

/// Antivirus scanners can briefly hold a just-written file on Windows.
pub(super) fn retry_locked<T>(mut work: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for delay in [50, 100, 200, 400, 800] {
        match work() {
            Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    work()
}

#[cfg(all(test, windows))]
#[test]
fn transient_windows_locks_clear_before_retry() {
    for code in [5, 32] {
        let mut attempts = 0;
        let result = retry_locked(|| {
            attempts += 1;
            if attempts == 1 {
                Err(std::io::Error::from_raw_os_error(code))
            } else {
                Ok(())
            }
        });
        assert!(result.is_ok());
        assert_eq!(attempts, 2);
    }
}

/// Runs the installer once Yapfast has quit, then starts the program again.
/// The caller returns right after, so the files can be replaced.
#[cfg(windows)]
pub fn run_installer(installer: &Path, program: &Path, arguments: &[String]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let log = installer.with_extension("log");
    let line = windows_command(installer, program, arguments, &log).ok_or(tr(
        "The update's path has a character the installer can't be started with.",
    ))?;
    // `/S` makes `cmd` strip the outer quotes only, leaving the inner ones.
    retry_locked(|| {
        std::process::Command::new("cmd.exe")
            .args(["/D", "/V:OFF", "/S", "/C"])
            .raw_arg(format!("\"{line}\""))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    })
    .map(drop)
    .map_err(|error| error.to_string())
}

/// Only Windows has an installer to run.
#[cfg(not(windows))]
pub fn run_installer(_: &Path, _: &Path, _: &[String]) -> Result<(), String> {
    Err(tr("Installers are for Windows.").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::Version;
    use yapfast_core::runtime::BackgroundRuntime;

    #[test]
    fn aborting_an_update_cleans_only_its_own_staging_file() {
        let folder = tempfile::tempdir().unwrap();
        let target = Target::AppImage {
            asset: asset("Yapfast.AppImage"),
            current: folder.path().join("current.AppImage"),
        };
        let first = target.staging().unwrap();
        let retry = target.staging().unwrap();
        let cancelled_path = first.to_path_buf();
        assert_ne!(&*first, &*retry);
        drop(first);
        assert!(!cancelled_path.exists());
        assert!(retry.exists());
    }

    #[test]
    fn a_new_update_removes_only_files_left_long_ago() {
        let folder = tempfile::tempdir().unwrap();
        let target = Target::AppImage {
            asset: asset("Yapfast.AppImage"),
            current: folder.path().join("current.AppImage"),
        };
        let left = folder.path().join(format!("{STAGING_PREFIX}crashed.part"));
        let going = folder.path().join(format!("{STAGING_PREFIX}going.part"));
        let other = folder.path().join("notes.part");
        for path in [&left, &going, &other] {
            std::fs::write(path, b"x").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 60 * 60);
        for path in [&left, &other] {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }
        let _new = target.staging().unwrap();
        assert!(!left.exists());
        assert!(going.exists());
        assert!(other.exists());
    }

    #[test]
    fn a_cancelled_update_cannot_begin_installing() {
        let progress = Progress::default();
        assert!(progress.stage(Stage::Downloading).is_ok());
        assert!(progress.cancel());
        assert!(progress.stage(Stage::Installing).is_err());

        let progress = Progress::default();
        assert!(progress.stage(Stage::Testing).is_ok());
        assert!(!progress.cancel());
    }

    fn asset(name: &str) -> Asset {
        Asset {
            name: name.into(),
            url: format!("https://example.test/{name}"),
            size: 1,
        }
    }

    fn staging_files(target: &Target) -> Vec<PathBuf> {
        let mut files: Vec<_> = std::fs::read_dir(target.staging_dir())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|file| {
                file.file_name()
                    .to_string_lossy()
                    .starts_with(STAGING_PREFIX)
                    && file
                        .path()
                        .extension()
                        .is_some_and(|ext| ext == "exe" || ext == "part")
            })
            .map(|file| file.path())
            .collect();
        files.sort();
        files
    }

    fn release() -> Release {
        Release {
            version: Version::parse("0.4.1").unwrap(),
            tag: "v0.4.1".into(),
            page: String::new(),
            notes: String::new(),
            assets: vec![
                asset("Yapfast-0.4.1-x86_64.AppImage"),
                asset("Yapfast-0.4.1-x86_64.AppImage.zsync"),
                asset("Yapfast-0.4.1-aarch64.AppImage"),
                asset("Yapfast-0.4.1-windows-arm64.zip"),
                asset("Yapfast-0.4.1-windows-x64-setup.exe"),
                asset("Yapfast-0.4.1-windows-x64.zip"),
                asset("SHA256SUMS.txt"),
                asset("SHA256SUMS.txt.minisig"),
            ],
        }
    }

    #[test]
    fn only_the_installs_that_own_their_files_are_updated() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Yapfast.AppImage");
        let program = folder.path().join("yapfast.exe");
        let release = release();
        let reason = |source| {
            target_for(&release, source, &program, Some(&app), "").expect_err("not updated here")
        };
        assert!(reason(Source::Manager("Scoop")).contains("Scoop"));
        assert!(reason(Source::Other).contains("can't update itself"));
        if !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
            return;
        }
        // An AppImage in a folder that can be written to.
        let target = target_for(&release, Source::AppImage, &program, Some(&app), "").unwrap();
        assert_eq!(
            target.asset().name,
            format!("Yapfast-0.4.1-{}.AppImage", std::env::consts::ARCH)
        );
        assert_eq!(target.staging_dir(), folder.path());
        assert!(
            target_for(&release, Source::AppImage, &program, None, "")
                .unwrap_err()
                .contains("path")
        );
        // An installed program needs the installer's uninstaller beside it.
        assert!(
            reason(Source::Installer).contains("can't update itself"),
            "no uninstaller"
        );
        if !cfg!(target_arch = "x86_64") {
            return;
        }
        std::fs::write(folder.path().join("unins000.exe"), b"").unwrap();
        let target = target_for(&release, Source::Installer, &program, None, "").unwrap();
        assert_eq!(target.asset().name, "Yapfast-0.4.1-windows-x64-setup.exe");
        assert_eq!(
            target.staging_dir(),
            std::env::temp_dir().join("yapfast-update")
        );
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn each_flavour_installs_its_own_file_whatever_the_order() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Yapfast.AppImage");
        let program = folder.path().join("yapfast.exe");
        std::fs::write(folder.path().join("unins000.exe"), b"").unwrap();
        let names = [
            "Yapfast-0.4.1-full-preview-x86_64.AppImage",
            "Yapfast-0.4.1-x86_64.AppImage",
            "Yapfast-0.4.1-full-preview-windows-x64-setup.exe",
            "Yapfast-0.4.1-windows-x64-setup.exe",
            "SHA256SUMS.txt",
            "SHA256SUMS.txt.minisig",
        ];
        for reversed in [false, true] {
            let mut release = release();
            release.assets = names.iter().map(|name| asset(name)).collect();
            if reversed {
                release.assets.reverse();
            }
            let file = |source, flavour| {
                target_for(&release, source, &program, Some(&app), flavour)
                    .map(|target| target.asset().name.clone())
            };
            assert_eq!(
                file(Source::AppImage, "").unwrap(),
                "Yapfast-0.4.1-x86_64.AppImage"
            );
            assert_eq!(
                file(Source::AppImage, "-full-preview").unwrap(),
                "Yapfast-0.4.1-full-preview-x86_64.AppImage"
            );
            assert_eq!(
                file(Source::Installer, "").unwrap(),
                "Yapfast-0.4.1-windows-x64-setup.exe"
            );
            assert_eq!(
                file(Source::Installer, "-full-preview").unwrap(),
                "Yapfast-0.4.1-full-preview-windows-x64-setup.exe"
            );
        }
        // The release alone, as every release before the previews.
        let release = release();
        assert!(
            target_for(
                &release,
                Source::AppImage,
                &program,
                Some(&app),
                "-full-preview"
            )
            .is_err(),
            "the preview never takes the release's AppImage"
        );
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn a_release_without_its_file_sums_or_signature_is_not_installed() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Yapfast.AppImage");
        let program = folder.path().join("yapfast.exe");
        std::fs::write(folder.path().join("unins000.exe"), b"").unwrap();
        let mut release = release();
        release
            .assets
            .retain(|asset| !asset.name.ends_with("-setup.exe"));
        assert!(
            target_for(&release, Source::Installer, &program, None, "")
                .unwrap_err()
                .contains("no Windows installer")
        );
        release
            .assets
            .retain(|asset| asset.name != "SHA256SUMS.txt.minisig");
        assert!(
            target_for(&release, Source::AppImage, &program, Some(&app), "")
                .unwrap_err()
                .contains("isn't signed")
        );
        release
            .assets
            .retain(|asset| asset.name != "SHA256SUMS.txt");
        assert!(
            target_for(&release, Source::AppImage, &program, Some(&app), "")
                .unwrap_err()
                .contains("SHA256SUMS")
        );
    }

    #[test]
    fn sums_are_read_as_sha256sum_writes_them() {
        let hash = "a".repeat(64);
        let text = format!(
            "{hash}  Yapfast-1.AppImage\n{hash} *binary.exe\nnot a sum line\n{} short\n{} nothex.bin\n",
            "b".repeat(8),
            "z".repeat(64),
        );
        let sums = parse_sums(&text);
        assert_eq!(sums.len(), 2);
        assert_eq!(sums["Yapfast-1.AppImage"], hash);
        assert_eq!(sums["binary.exe"], hash);
    }

    #[test]
    fn the_windows_command_quotes_every_path_and_refuses_odd_ones() {
        let line = windows_command(
            Path::new(r"C:\Temp\yapfast-update\Setup.exe"),
            Path::new(r"C:\Users\Jörg Müller\AppData\Local\Programs\Yapfast\yapfast.exe"),
            &[],
            Path::new(r"C:\Temp\yapfast-update\Setup.log"),
        )
        .unwrap();
        assert_eq!(
            line,
            "start \"\" /wait \"C:\\Temp\\yapfast-update\\Setup.exe\" /SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /MERGETASKS=\"!startonsignin\" /LOG=\"C:\\Temp\\yapfast-update\\Setup.log\" & start \"\" \"C:\\Users\\Jörg Müller\\AppData\\Local\\Programs\\Yapfast\\yapfast.exe\" & del /q \"C:\\Temp\\yapfast-update\\Setup.exe\""
        );
        for odd in [r"C:\100%\yapfast.exe", "C:\\a\"b\\yapfast.exe"] {
            assert_eq!(
                windows_command(Path::new("s.exe"), Path::new(odd), &[], Path::new("s.log")),
                None
            );
        }
        // The arguments the program had come back with it, quoted the same way.
        let line = windows_command(
            Path::new("s.exe"),
            Path::new("y.exe"),
            &["--data-dir".into(), r"D:\My data".into()],
            Path::new("s.log"),
        )
        .unwrap();
        assert!(
            line.contains(r#"start "" "y.exe" "--data-dir" "D:\My data" & del"#),
            "{line}"
        );
        assert_eq!(
            windows_command(
                Path::new("s.exe"),
                Path::new("y.exe"),
                &["100%".into()],
                Path::new("s.log")
            ),
            None
        );
    }

    /// A small HTTP server on this computer that answers each request from `files`.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut request = [0u8; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_owned();
                match files.iter().find(|(name, _)| *name == path) {
                    Some((_, body)) => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(body);
                    }
                    None => {
                        let _ = stream.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                }
            }
        });
        format!("http://{address}")
    }

    fn client() -> reqwest::Client {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        reqwest::Client::new()
    }

    fn sha(bytes: &[u8]) -> String {
        super::hex(&Sha256::digest(bytes))
    }

    /// `testdata/NAME.minisig`, which `testdata/sign` made for what a test
    /// serves as the sums.
    fn signed(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/update/testdata")
            .join(format!("{name}.minisig"));
        std::fs::read(path).unwrap()
    }

    /// A signature that is good, but the nightly key's on a stable release, or
    /// that isn't there, stops the update before the download.
    #[test]
    fn a_release_without_its_own_signature_is_not_downloaded() {
        let runtime = BackgroundRuntime::new().unwrap();
        runtime.block_on(async {
            let new = b"#!/bin/sh\nexit 0\n".to_vec();
            let name = "Yapfast-0.4.1-windows-x64-setup.exe";
            let sums = format!("{}  {name}\n", sha(&new)).into_bytes();
            for (signature, error) in [
                (Some(b"".to_vec()), "doesn't check out"),
                (Some(signed("nightly-as-stable")), "doesn't check out"),
                (None, "404"),
            ] {
                let mut files = vec![(name, new.clone()), ("SHA256SUMS.txt", sums.clone())];
                files.extend(signature.map(|body| ("SHA256SUMS.txt.minisig", body)));
                let release = served_release(&serve(files));
                let folder = tempfile::tempdir().unwrap();
                let target = Target::Installer {
                    asset: release
                        .assets
                        .iter()
                        .find(|asset| asset.name == name)
                        .unwrap()
                        .clone(),
                    program: folder.path().join("yapfast.exe"),
                    download_dir: folder.path().join("download"),
                };
                let progress = Arc::new(Progress::default());
                let before = staging_files(&target);
                let result = prepare(&runtime, &client(), &release, &target, progress.clone())
                    .await
                    .unwrap_err();
                assert!(result.contains(error), "{result}");
                assert_eq!(progress.read().0, Stage::Starting, "nothing was downloaded");
                assert_eq!(staging_files(&target), before);
            }
        });
    }

    /// A release whose AppImage and sums are served from `base`.
    fn served_release(base: &str) -> Release {
        let mut release = release();
        for asset in &mut release.assets {
            asset.url = format!("{base}/{}", asset.name);
        }
        release
    }

    #[test]
    #[ignore = "measure the updater in its own process with --ignored --nocapture"]
    fn measure_signed_update() {
        use std::io::Read;
        let runtime = BackgroundRuntime::new().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 2048];
            let _ = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 67108864\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            for _ in 0..1024 {
                stream.write_all(&[0; 65536]).unwrap();
            }
        });
        let name = "Yapfast-0.4.1-windows-x64-setup.exe";
        let sums =
            format!("3b6a07d0d404fab4e23b6d34bc6696a6a312dd92821332385e5af7c01c421351  {name}\n");
        let base = serve(vec![
            ("SHA256SUMS.txt", sums.into_bytes()),
            (signature::FILE, signed("stream")),
        ]);
        let release = served_release(&base);
        let dir = tempfile::tempdir().unwrap();
        let target = Target::Installer {
            asset: Asset {
                name: name.into(),
                url: format!("http://{address}"),
                size: 67108864,
            },
            program: dir.path().join("yapfast.exe"),
            download_dir: dir.path().join("download"),
        };
        let progress = Progress::default();
        eprintln!("READY");
        std::thread::sleep(std::time::Duration::from_millis(500));
        runtime
            .block_on(pending::stage(
                dir.path(),
                &client(),
                &release,
                &target,
                &progress,
            ))
            .unwrap();
        assert_eq!(progress.done.load(Ordering::Relaxed), 67108864);
        let staged = pending::folder(dir.path());
        let (_, digest) = pending::manifest(&staged).unwrap();
        pending::copy_checked(&staged.join("payload"), &dir.path().join("copy"), &digest).unwrap();
        server.join().unwrap();
        eprintln!("DONE");
    }

    #[test]
    fn cancelling_a_stalled_transfer_drops_the_partial_file() {
        let runtime = BackgroundRuntime::new().unwrap();
        let progress = Progress::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        let path = file.path().to_owned();
        let work = async {
            let _file = file;
            progress.cancel();
            std::future::pending::<Result<(), UpdateError>>().await
        };
        assert!(runtime.block_on(progress.cancellable(work)).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn a_staged_update_is_authenticated_again_before_applying() {
        let runtime = BackgroundRuntime::new().unwrap();
        let name = "Yapfast-0.4.1-windows-x64-setup.exe";
        let new = b"#!/bin/sh\nexit 0\n".to_vec();
        let sums = format!("{}  {name}\n", sha(&new));
        let base = serve(vec![
            (name, new),
            ("SHA256SUMS.txt", sums.into_bytes()),
            (signature::FILE, signed("installer")),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let release = served_release(&base);
        let target = Target::Installer {
            asset: release
                .assets
                .iter()
                .find(|a| a.name == name)
                .unwrap()
                .clone(),
            program: dir.path().join("yapfast.exe"),
            download_dir: dir.path().join("download"),
        };
        let progress = Progress::default();
        progress.record("Checking");
        runtime
            .block_on(pending::stage(
                dir.path(),
                &client(),
                &release,
                &target,
                &progress,
            ))
            .unwrap();
        assert_eq!(progress.read().0, Stage::Staged);
        let staged = pending::folder(dir.path());
        let (_, digest) = pending::manifest(&staged).unwrap();
        let part = target.staging().unwrap();
        pending::copy_checked(&staged.join("payload"), &part, &digest).unwrap();
        let prepared = runtime
            .block_on(apply(&runtime, &target, part, &progress))
            .unwrap();
        assert_eq!(progress.read().0, Stage::Installing);
        drop(prepared);
        std::fs::write(staged.join("payload"), b"changed").unwrap();
        assert!(
            pending::copy_checked(&staged.join("payload"), &target.staging().unwrap(), &digest)
                .is_err()
        );
        std::fs::write(staged.join("tag"), "v9.9.9").unwrap();
        assert!(pending::manifest(&staged).is_err());
        assert!(staging_files(&target).is_empty());
        const { assert!(BLOCK <= 64 * 1024) };
    }

    #[test]
    fn a_download_that_matches_its_sum_is_installed() {
        let runtime = BackgroundRuntime::new().unwrap();
        runtime.block_on(matching_download(&runtime));
    }

    async fn matching_download(runtime: &BackgroundRuntime) {
        let new = b"#!/bin/sh\nexit 0\n".to_vec();
        let name = "Yapfast-0.4.1-windows-x64-setup.exe";
        let sums = format!("{}  {name}\n", sha(&new)).into_bytes();
        let base = serve(vec![
            ("Yapfast-0.4.1-windows-x64-setup.exe", new.clone()),
            ("SHA256SUMS.txt", sums),
            ("SHA256SUMS.txt.minisig", signed("installer")),
        ]);
        let release = served_release(&base);
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("yapfast.exe");
        let target = Target::Installer {
            asset: release
                .assets
                .iter()
                .find(|asset| asset.name == name)
                .unwrap()
                .clone(),
            program: program.clone(),
            download_dir: folder.path().join("download"),
        };
        let progress = Arc::new(Progress::default());
        let prepared = prepare(runtime, &client(), &release, &target, progress.clone())
            .await
            .unwrap();
        let Prepared::Installer { installer, .. } = prepared else {
            panic!("an installer was expected");
        };
        assert_eq!(std::fs::read(&installer).unwrap(), new);
        let (stage, fraction) = progress.read();
        assert_eq!(stage, Stage::Installing);
        assert_eq!(fraction, Some(1.0));
        let path = installer.to_path_buf();
        drop(installer);
        assert!(!path.exists());
    }

    #[test]
    fn a_download_that_does_not_match_leaves_nothing_behind() {
        let runtime = BackgroundRuntime::new().unwrap();
        runtime.block_on(mismatched_download(&runtime));
    }

    async fn mismatched_download(runtime: &BackgroundRuntime) {
        let name = "Yapfast-0.4.1-windows-x64-setup.exe";
        let sums = format!("{}  {name}\n", sha(b"what was published")).into_bytes();
        let base = serve(vec![
            (
                "Yapfast-0.4.1-windows-x64-setup.exe",
                b"something else".to_vec(),
            ),
            ("SHA256SUMS.txt", sums),
            ("SHA256SUMS.txt.minisig", signed("mismatched")),
        ]);
        let release = served_release(&base);
        let folder = tempfile::tempdir().unwrap();
        let target = Target::Installer {
            asset: release
                .assets
                .iter()
                .find(|a| a.name == name)
                .unwrap()
                .clone(),
            program: folder.path().join("yapfast.exe"),
            download_dir: folder.path().join("download"),
        };
        let before = staging_files(&target);
        let error = prepare(
            runtime,
            &client(),
            &release,
            &target,
            Arc::new(Progress::default()),
        )
        .await
        .unwrap_err();
        assert!(error.contains("doesn't match"), "{error}");
        assert_eq!(staging_files(&target), before);
        // A release that publishes no sum for the file isn't trusted either.
        let base = serve(vec![
            ("Yapfast-0.4.1-windows-x64-setup.exe", b"x".to_vec()),
            ("SHA256SUMS.txt", b"".to_vec()),
            ("SHA256SUMS.txt.minisig", signed("empty")),
        ]);
        let release = served_release(&base);
        let error = prepare(
            runtime,
            &client(),
            &release,
            &target,
            Arc::new(Progress::default()),
        )
        .await
        .unwrap_err();
        assert!(error.contains("couldn't be verified"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn an_appimage_that_runs_replaces_the_old_one_and_one_that_does_not_is_dropped() {
        let runtime = BackgroundRuntime::new().unwrap();
        runtime.block_on(appimage_download(&runtime));
    }

    #[cfg(unix)]
    async fn appimage_download(runtime: &BackgroundRuntime) {
        use std::os::unix::fs::PermissionsExt;
        if !cfg!(target_arch = "x86_64") {
            return;
        }
        let name = "Yapfast-0.4.1-x86_64.AppImage";
        let folder = tempfile::tempdir().unwrap();
        let current = folder.path().join("Yapfast.AppImage");
        std::fs::write(&current, b"old").unwrap();
        for (script, works, signature) in [
            (&b"#!/bin/sh\nexit 0\n"[..], true, "appimage-works"),
            (&b"#!/bin/sh\nexit 3\n"[..], false, "appimage-fails"),
        ] {
            let sums = format!("{}  {name}\n", sha(script)).into_bytes();
            let base = serve(vec![
                ("Yapfast-0.4.1-x86_64.AppImage", script.to_vec()),
                ("SHA256SUMS.txt", sums),
                ("SHA256SUMS.txt.minisig", signed(signature)),
            ]);
            let release = served_release(&base);
            let target = Target::AppImage {
                asset: release
                    .assets
                    .iter()
                    .find(|a| a.name == name)
                    .unwrap()
                    .clone(),
                current: current.clone(),
            };
            let result = prepare(
                runtime,
                &client(),
                &release,
                &target,
                Arc::new(Progress::default()),
            )
            .await;
            assert!(staging_files(&target).is_empty());
            if works {
                assert!(matches!(result, Ok(Prepared::Replaced(path)) if path == current));
                assert_eq!(std::fs::read(&current).unwrap(), script);
                assert_eq!(
                    std::fs::metadata(&current).unwrap().permissions().mode() & 0o111,
                    0o111
                );
            } else {
                assert!(result.unwrap_err().contains("start-up check"));
                // The program that works is still there.
                assert_ne!(std::fs::read(&current).unwrap(), script);
            }
        }
    }
}
