//! Terminal desktop failures are reported by a separate process.

use std::{
    backtrace::Backtrace,
    cell::RefCell,
    io::{self, Write},
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
};

pub const ARGUMENT: &str = "--crash-dialog";

thread_local! {
    static PANIC_DETAILS: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn run(root: &Path, launch: impl FnOnce() -> anyhow::Result<()>) -> anyhow::Result<()> {
    let desktop_thread = std::thread::current().id();
    panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == desktop_thread {
            PANIC_DETAILS.set(Some(format!("{info}\n\n{}", Backtrace::force_capture())));
        }
        if let Some(location) = info.location() {
            tracing::error!(
                file = Path::new(location.file())
                    .file_name()
                    .and_then(|name| name.to_str()),
                line = location.line(),
                "thread panicked"
            );
        } else {
            tracing::error!("thread panicked");
        }
    }));

    let result = panic::catch_unwind(AssertUnwindSafe(launch));
    let panic = PANIC_DETAILS.take();
    let (error, detail) = match result {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(error)) => {
            tracing::error!("desktop failed");
            let detail = format!("{error:#}");
            (error, detail)
        }
        Err(_) => (
            anyhow::anyhow!("Yapfast panicked"),
            panic.unwrap_or_else(|| "The desktop thread panicked.".to_owned()),
        ),
    };
    report(root, &detail);
    Err(error)
}

fn report(root: &Path, detail: &str) {
    let path = save(root, detail)
        .map_err(|error| {
            tracing::error!(%error, "could not save crash report");
        })
        .ok();
    if let Err(error) = std::env::current_exe().and_then(|program| {
        let mut command = std::process::Command::new(program);
        command.arg(ARGUMENT).args(path);
        if yapfast_core::logging::desktop_level() == yapfast_core::logging::LogLevel::Off {
            command
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
        }
        command.spawn()
    }) {
        tracing::error!(%error, "could not show crash dialog");
    }
}

fn save(root: &Path, detail: &str) -> io::Result<PathBuf> {
    let directory = root.join("crash-reports");
    let mut builder = tempfile::Builder::new();
    builder.prefix("yapfast-crash-").suffix(".txt");
    let mut file = std::fs::create_dir_all(&directory)
        .and_then(|()| builder.tempfile_in(&directory))
        .or_else(|_| builder.tempfile())?;
    writeln!(
        file,
        "{}\n{} {}\n\n{detail}",
        crate::build_info::current().summary(),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )?;
    Ok(file.keep()?.1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn crash_reports_are_kept_separately_from_the_log() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("yapfast.log"), "previous log line").unwrap();
        let first = super::save(root.path(), "first failure").unwrap();
        let second = super::save(root.path(), "second failure").unwrap();
        assert_eq!(
            first.parent(),
            Some(root.path().join("crash-reports").as_path())
        );
        assert_ne!(first, second);
        let report = std::fs::read_to_string(first).unwrap();
        assert!(report.contains("first failure"));
        assert!(!report.contains("previous log line"));
    }
}
