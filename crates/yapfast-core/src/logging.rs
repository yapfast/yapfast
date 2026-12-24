use std::{
    fs::File,
    io::{self, IsTerminal, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
};

use tracing_subscriber::{filter::LevelFilter, filter::Targets, prelude::*};

pub fn init() {
    // Several tests in one process may call this; the first subscriber stays.
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(filter()))
        .try_init();
}

/// Logs to standard error, for a worker whose standard output is for Yapfast.
pub fn init_to_stderr() {
    let _ = tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(io::stderr().is_terminal())
                .with_writer(std::io::stderr)
                .with_filter(filter()),
        )
        .try_init();
}

/// Each desktop start appends to the log file and mirrors it to the console.
/// Info unless a level was saved or `YAPFAST_LOG` asks for another, on every
/// channel: a bug report should come with a log.
pub fn init_desktop(root: &Path, console: bool, level: Option<LogLevel>) {
    let level = starting_level(level, std::env::var_os("YAPFAST_LOG").as_deref());
    let mut desktop = DesktopLog {
        level,
        root: root.to_owned(),
        console,
        file: None,
    };
    let error = desktop.open().err();
    let _ = DESKTOP_LOG.set(Mutex::new(desktop));
    let (layer, handle) =
        tracing_subscriber::reload::Layer::new(level.map_or_else(filter, LogLevel::targets));
    if tracing_subscriber::registry()
        .with(layer)
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(|| LogWriter),
        )
        .try_init()
        .is_ok()
    {
        let _ = DESKTOP_FILTER.set(handle);
    }
    if let Some(error) = error {
        tracing::warn!(%error, "could not open the desktop log file");
    }
}

/// The saved level, else what `YAPFAST_LOG` says (`None` when it names a
/// level or targets [`filter`] reads), else Info.
fn starting_level(saved: Option<LogLevel>, setting: Option<&std::ffi::OsStr>) -> Option<LogLevel> {
    saved.or_else(|| match setting {
        None => Some(LogLevel::Info),
        Some(setting) if setting == "off" || setting == "none" => Some(LogLevel::Off),
        Some(_) => None,
    })
}

struct DesktopLog {
    level: Option<LogLevel>,
    root: PathBuf,
    console: bool,
    file: Option<LogFile>,
}

impl DesktopLog {
    fn open(&mut self) -> io::Result<()> {
        if self.level != Some(LogLevel::Off) && self.file.is_none() {
            self.file = Some(LogFile::open(&self.root)?);
        }
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.level == Some(LogLevel::Off) {
            return Ok(());
        }
        if let Some(file) = &mut self.file {
            file.append(bytes)?;
        }
        if self.console || self.file.is_none() {
            let mut stdout = io::stdout().lock();
            stdout.write_all(bytes)?;
            stdout.flush()?;
        }
        Ok(())
    }
}

struct LogFile {
    append: File,
    truncate: File,
    lines: usize,
}

impl LogFile {
    fn open(root: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(root)?;
        let path = root.join(LOG_NAME);
        let append = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        let truncate = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        let mut log = Self {
            append,
            truncate,
            lines: 0,
        };
        if log.truncate.metadata()?.len() > LOG_FILE_SIZE {
            log.clear()?;
        } else {
            let mut buffer = [0; 8192];
            let mut ends_with_newline = true;
            loop {
                let read = log.truncate.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                ends_with_newline = buffer[read - 1] == b'\n';
                log.lines += buffer[..read].iter().filter(|&&byte| byte == b'\n').count();
            }
            if log.lines + usize::from(!ends_with_newline) > LOG_LINE_LIMIT {
                log.clear()?;
            }
        }
        Ok(log)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.truncate.set_len(0)?;
        self.lines = 0;
        Ok(())
    }

    fn append(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            if self.lines == LOG_LINE_LIMIT {
                self.clear()?;
            }
            let remaining = LOG_LINE_LIMIT - self.lines;
            let mut lines = 0;
            let end = bytes
                .iter()
                .position(|&byte| {
                    lines += usize::from(byte == b'\n');
                    lines == remaining
                })
                .map_or(bytes.len(), |index| index + 1);
            self.append.write_all(&bytes[..end])?;
            self.lines += lines;
            bytes = &bytes[end..];
        }
        Ok(())
    }
}

struct LogWriter;

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(desktop) = DESKTOP_LOG.get() {
            desktop
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .write(bytes)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Off,
    #[serde(alias = "warn")]
    Error,
    #[serde(alias = "debug")]
    Info,
}

impl LogLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "None",
            Self::Error => "Error",
            Self::Info => "Info",
        }
    }

    fn setting(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Error => "error",
            Self::Info => "info",
        }
    }

    fn targets(self) -> Targets {
        targets(self.setting())
    }
}

pub fn desktop_level() -> LogLevel {
    DESKTOP_LOG
        .get()
        .and_then(|desktop| desktop.lock().ok()?.level)
        .unwrap_or_else(|| match std::env::var("YAPFAST_LOG").as_deref() {
            Ok("off" | "none") => LogLevel::Off,
            Ok("error" | "warn") => LogLevel::Error,
            _ => LogLevel::Info,
        })
}

pub fn set_desktop_level(level: LogLevel) {
    let (Some(handle), Some(desktop)) = (DESKTOP_FILTER.get(), DESKTOP_LOG.get()) else {
        return;
    };
    let error = {
        let mut desktop = desktop
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        desktop.level = Some(level);
        desktop.open().err()
    };
    let _ = handle.reload(level.targets());
    if let Some(error) = error {
        tracing::warn!(%error, "could not open the desktop log file");
    }
}

#[cfg(feature = "plugins")]
pub(crate) fn plugin_stderr() -> io::Result<yapfast_plugins::spawn::Stderr> {
    use yapfast_plugins::spawn::Stderr;

    let Some(desktop) = DESKTOP_LOG.get() else {
        return Ok(Stderr::Inherit);
    };
    let level = desktop
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .level
        .map(LogLevel::setting);
    let (reader, writer) = io::pipe()?;
    forward_worker_stderr(reader)?;
    Ok(Stderr::Pipe { writer, level })
}

/// Route desktop worker output through the parent's current level.
pub fn configure_worker(command: &mut Command) {
    if let Some(desktop) = DESKTOP_LOG.get() {
        if let Some(level) = desktop.lock().ok().and_then(|desktop| desktop.level) {
            command.env("YAPFAST_LOG", level.setting());
        }
        command.stderr(Stdio::piped());
    }
}

/// Drain stderr even with logging off, so a worker cannot block on its output.
pub fn forward_worker_stderr(mut stderr: impl Read + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name("yapfast-worker-stderr".into())
        .spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(read @ 1..) = stderr.read(&mut buffer) {
                let _ = LogWriter.write_all(&buffer[..read]);
            }
        })?;
    Ok(())
}

/// Read a bounded snapshot when the viewer opens or refreshes.
pub fn recent(root: &Path) -> io::Result<String> {
    let mut file = File::open(root.join(LOG_NAME))?;
    let start = file.metadata()?.len().saturating_sub(LOG_VIEW_SIZE);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(LOG_VIEW_SIZE).read_to_end(&mut bytes)?;
    if start > 0 {
        let cut = bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |index| index + 1);
        bytes.drain(..cut);
    }
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()))
}

/// Truncate in place so open append handles keep working.
pub fn clear(root: &Path) -> io::Result<()> {
    if let Some(desktop) = DESKTOP_LOG.get()
        && let Ok(mut desktop) = desktop.lock()
        && desktop.root == root
        && let Some(file) = &mut desktop.file
    {
        return file.clear();
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(root.join(LOG_NAME))
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

static DESKTOP_LOG: OnceLock<Mutex<DesktopLog>> = OnceLock::new();
static DESKTOP_FILTER: OnceLock<
    tracing_subscriber::reload::Handle<Targets, tracing_subscriber::Registry>,
> = OnceLock::new();

const LOG_NAME: &str = "yapfast.log";
const LOG_FILE_SIZE: u64 = 4 << 20;
const LOG_LINE_LIMIT: usize = 2_000;
const LOG_VIEW_SIZE: u64 = 32 << 10;

// Dependency debug logs can contain tokens or message content. Keep them off.
// `YAPFAST_LOG=debug` shows Yapfast's diagnostics, such as Go Live statistics.
fn filter() -> Targets {
    targets(&std::env::var("YAPFAST_LOG").unwrap_or_default())
}

/// Yapfast's own logs at info, or debug with `debug`; or debug for only
/// those of Yapfast's targets `setting` names, separated by commas, such as
/// `yapfast_discord::voice_presence`.
fn targets(setting: &str) -> Targets {
    let level = match setting {
        "off" | "none" => LevelFilter::OFF,
        "error" => LevelFilter::ERROR,
        "warn" => LevelFilter::WARN,
        "debug" => LevelFilter::DEBUG,
        "trace" => LevelFilter::TRACE,
        _ => LevelFilter::INFO,
    };
    setting
        .split(',')
        .map(str::trim)
        .filter(|target| target.starts_with("yapfast"))
        .fold(
            Targets::new()
                .with_target("yapfast", level)
                .with_target("yapfast_core", level),
            |targets, target| targets.with_target(target, LevelFilter::DEBUG),
        )
}

#[cfg(test)]
mod tests {
    use tracing::Level;
    use tracing_subscriber::prelude::*;

    use super::{
        DesktopLog, LOG_LINE_LIMIT, LOG_NAME, LOG_VIEW_SIZE, LogFile, LogLevel, recent,
        starting_level, targets,
    };

    #[test]
    fn info_unless_a_level_was_saved_or_asked_for() {
        use std::ffi::OsStr;

        // Every channel, stable included.
        assert_eq!(starting_level(None, None), Some(LogLevel::Info));
        assert_eq!(
            starting_level(None, Some(OsStr::new("off"))),
            Some(LogLevel::Off)
        );
        // A level or targets in YAPFAST_LOG are the env filter's to read.
        assert_eq!(starting_level(None, Some(OsStr::new("debug"))), None);
        // A saved level wins over both.
        assert_eq!(
            starting_level(Some(LogLevel::Error), None),
            Some(LogLevel::Error)
        );
        assert_eq!(
            starting_level(Some(LogLevel::Info), Some(OsStr::new("none"))),
            Some(LogLevel::Info)
        );
    }

    #[test]
    fn debug_for_only_the_targets_named() {
        // Off unless asked for: the default writes none of them.
        assert!(!targets("").would_enable("yapfast_discord::voice_presence", &Level::DEBUG));
        let voice = targets("yapfast_discord::voice_presence");
        assert!(voice.would_enable("yapfast_discord::voice_presence", &Level::DEBUG));
        assert!(!voice.would_enable("yapfast_discord::gateway", &Level::DEBUG));
        assert!(voice.would_enable("yapfast_discord::gateway", &Level::INFO));
        // Never a dependency's.
        assert!(!targets("hyper").would_enable("hyper", &Level::DEBUG));
        assert!(targets("debug").would_enable("yapfast_discord::gateway", &Level::DEBUG));
        assert!(!targets("debug").would_enable("yapfast_discord::gateway", &Level::TRACE));
        assert!(targets("trace").would_enable("yapfast_discord::gateway", &Level::TRACE));
        assert!(!targets("trace").would_enable("hyper", &Level::ERROR));
    }

    #[test]
    fn desktop_filter_switches_level_at_an_existing_callsite() {
        fn info_enabled() -> bool {
            tracing::enabled!(target: "yapfast_discord::gateway", Level::INFO)
        }

        let (layer, handle) = tracing_subscriber::reload::Layer::new(LogLevel::Error.targets());
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            assert!(!info_enabled());
            handle.reload(LogLevel::Info.targets()).unwrap();
            assert!(info_enabled());
            assert!(!tracing::enabled!(target: "hyper", Level::ERROR));
            handle.reload(LogLevel::Off.targets()).unwrap();
            assert!(!info_enabled());
            assert!(!tracing::enabled!(target: "yapfast", Level::ERROR));
        });
    }

    #[test]
    fn log_snapshot_skips_the_cut_line() {
        let root = tempfile::tempdir().unwrap();
        let mut content = "é".repeat(LOG_VIEW_SIZE as usize / 2);
        content.push_str("\n2026-12-02 INFO Yapfast started\n");
        std::fs::write(root.path().join(LOG_NAME), content).unwrap();
        assert_eq!(
            recent(root.path()).unwrap(),
            "2026-12-02 INFO Yapfast started\n"
        );
    }

    #[test]
    fn disabled_desktop_logging_never_creates_or_updates_the_log() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(LOG_NAME);
        let mut desktop = DesktopLog {
            level: Some(LogLevel::Off),
            root: folder.path().into(),
            console: true,
            file: None,
        };
        desktop.open().unwrap();
        desktop.write(b"discarded\n").unwrap();
        assert!(!path.exists());

        desktop.level = Some(LogLevel::Info);
        desktop.console = false;
        desktop.open().unwrap();
        desktop.write(b"kept\n").unwrap();
        desktop.level = Some(LogLevel::Off);
        desktop.write(b"discarded\n").unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"kept\n");
    }

    #[test]
    fn log_rotation_caps_lines_and_keeps_accepting_output_after_clear() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = LogFile::open(folder.path()).unwrap();
        log.append(&b"entry\n".repeat(LOG_LINE_LIMIT)).unwrap();
        assert_eq!(
            recent(folder.path()).unwrap().lines().count(),
            LOG_LINE_LIMIT
        );
        drop(log);
        let mut log = LogFile::open(folder.path()).unwrap();
        assert_eq!(
            recent(folder.path()).unwrap().lines().count(),
            LOG_LINE_LIMIT
        );
        log.append(b"next entry\n").unwrap();
        assert_eq!(recent(folder.path()).unwrap(), "next entry\n");
        log.clear().unwrap();
        log.append(b"after clear\n").unwrap();
        assert_eq!(recent(folder.path()).unwrap(), "after clear\n");
    }
}
