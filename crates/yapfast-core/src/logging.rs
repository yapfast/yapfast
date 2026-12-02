use std::{
    fs::File,
    io::{self, IsTerminal, Read, Seek, SeekFrom, Write},
    path::Path,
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
pub fn init_desktop(root: &Path, console: bool, level: Option<LogLevel>, stable: bool) {
    let level = level.or_else(|| {
        std::env::var_os("YAPFAST_LOG")
            .is_none()
            .then_some(if stable {
                LogLevel::Off
            } else {
                LogLevel::Info
            })
    });
    let file = std::fs::create_dir_all(root)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(root.join(LOG_NAME))
        })
        .and_then(|file| {
            if file.metadata()?.len() > LOG_FILE_SIZE {
                File::create(root.join(LOG_NAME))?;
            }
            Ok(file)
        });
    let error = match file {
        Ok(file) => {
            let _ = LOG_FILE.set(file);
            None
        }
        Err(error) => Some(error),
    };
    let (layer, handle) =
        tracing_subscriber::reload::Layer::new(level.map_or_else(filter, LogLevel::targets));
    if tracing_subscriber::registry()
        .with(layer)
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(move || LogWriter {
                    console: console || LOG_FILE.get().is_none(),
                }),
        )
        .try_init()
        .is_ok()
    {
        let _ = DESKTOP_FILTER.set(handle);
        let _ = DESKTOP_LEVEL.set(Mutex::new(level));
    }
    if let Some(error) = error {
        tracing::warn!(%error, "could not open the desktop log file");
    }
}

struct LogWriter {
    console: bool,
}

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(mut file) = LOG_FILE.get() {
            file.write_all(bytes)?;
        }
        if self.console {
            io::stdout().write_all(bytes)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.console {
            io::stdout().flush()?;
        }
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
    DESKTOP_LEVEL
        .get()
        .and_then(|current| *current.lock().ok()?)
        .unwrap_or_else(|| match std::env::var("YAPFAST_LOG").as_deref() {
            Ok("off" | "none") => LogLevel::Off,
            Ok("error" | "warn") => LogLevel::Error,
            _ => LogLevel::Info,
        })
}

pub fn set_desktop_level(level: LogLevel) {
    if let (Some(handle), Some(current)) = (DESKTOP_FILTER.get(), DESKTOP_LEVEL.get())
        && let Ok(mut current) = current.lock()
        && handle.reload(level.targets()).is_ok()
    {
        *current = Some(level);
    }
}

/// A new worker starts with the chosen level and writes to the desktop log.
pub fn configure_worker(command: &mut Command) {
    if let Some(level) = DESKTOP_LEVEL
        .get()
        .and_then(|current| *current.lock().ok()?)
    {
        command.env("YAPFAST_LOG", level.setting());
    }
    command.stderr(
        LOG_FILE
            .get()
            .and_then(|file| file.try_clone().ok())
            .map_or_else(Stdio::inherit, Stdio::from),
    );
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

static LOG_FILE: OnceLock<File> = OnceLock::new();
static DESKTOP_LEVEL: OnceLock<Mutex<Option<LogLevel>>> = OnceLock::new();
static DESKTOP_FILTER: OnceLock<
    tracing_subscriber::reload::Handle<Targets, tracing_subscriber::Registry>,
> = OnceLock::new();

const LOG_NAME: &str = "yapfast.log";
const LOG_FILE_SIZE: u64 = 4 << 20;
const LOG_VIEW_SIZE: u64 = 32 << 10;

// Dependency debug logs can contain tokens or message content. Keep them off.
// `YAPFAST_LOG=debug` shows Yapfast's own, such as what Go Live's servers say.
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

    use super::{LOG_NAME, LOG_VIEW_SIZE, LogLevel, recent, targets};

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
}
