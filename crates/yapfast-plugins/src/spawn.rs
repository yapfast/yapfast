//! Starting the `yapfast-plugins` helper, and starting it again after a crash.
//!
//! The helper is disposable. It is started the first time a plugin has
//! something to do and ends with the last instance, so a Yapfast whose plugins
//! are all idle pays neither its memory nor its threads, and one that crashed
//! can be replaced by a fresh process rather than repaired.
//!
//! It is started with an empty environment. Extism reads `EXTISM_*` variables
//! and one of them sends guest stdout to the helper's stdout, which is the pipe
//! frames travel on; an inherited environment would also hand the helper the
//! Discord token Yapfast was started with, which the design says it never sees.
//! Only what the helper needs is passed: its thread count, and the log level so
//! its warnings land in the same log as the app's. On Windows `SystemRoot` is
//! kept too, because parts of Win32 (Winsock's providers, some of the DLLs the
//! loader finds by it) look for it and fail without it.
//!
//! On Linux the helper confines itself (`yapfast-plugin-host`'s `sandbox`), so
//! it is started like any process. Windows has no call a process
//! confines itself with, so there the parent builds the walls before the first
//! instruction runs ([`windows`]): the helper is created suspended inside an
//! **AppContainer**, a token that reaches only the files its SID is granted (the
//! store to read, the compile cache to write, the helper's own folder to run
//! from) and no network, and inside a **job object** that ends with Yapfast's
//! handle to it, allows one process, refuses the desktop, and caps committed
//! memory at the plugin budget plus [`JOB_HEADROOM_BYTES`]; then it is resumed.
//! The budget moves with the setting ([`Job::set_memory_budget`]). When the
//! AppContainer can't be made (an old Windows, a folder whose ACL the person
//! can't change) the helper is started the ordinary way and still put in the
//! job; the helper reports what it got in its `Ready`, so nothing is claimed
//! that isn't on.
//!
//! Every helper process, the long-lived `run` and the short `fetch` and
//! `catalog`, is started through [`command`]: Yapfast is a windowed program and
//! the helper a console one, so on Windows each start would otherwise open a
//! console window of its own.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use yapfast_plugin_api::limits;

/// The helper's file name, beside the running Yapfast.
const PROGRAM: &str = if cfg!(windows) {
    "yapfast-plugins.exe"
} else {
    "yapfast-plugins"
};

/// What the job object's commit limit allows the helper above the plugin
/// budget: wasmtime's compiled code, its runtime, the pipe's buffers and the
/// helper's own heap. 256 MiB, which a helper running 128 plugins stays well
/// under; the budget itself counts only the guests' linear memories.
pub const JOB_HEADROOM_BYTES: u64 = 256 << 20;

/// The job's commit limit for a plugin budget.
pub fn job_memory_limit(budget_bytes: u64) -> u64 {
    budget_bytes.saturating_add(JOB_HEADROOM_BYTES)
}

/// A helper process and the two pipes it speaks on.
///
/// Its standard error is the app's to say ([`start`] takes it): a helper that
/// fails before its pipe is up still says why somewhere a person can read it.
pub struct Helper {
    pub child: Process,
    /// The helper's standard input, which the parent writes frames to.
    pub stdin: File,
    /// The helper's standard output, which the parent reads frames from.
    pub stdout: File,
    /// The job the helper runs in on Windows; nothing elsewhere.
    pub job: Job,
}

/// Where the helper's standard error goes.
pub enum Stderr {
    Inherit,
    Null,
    File(File),
    Pipe(std::io::PipeWriter),
}

impl Stderr {
    /// As a child's standard error, leaving this to try again with.
    fn stdio(&self) -> Stdio {
        match self {
            Stderr::Inherit => Stdio::inherit(),
            Stderr::Null => Stdio::null(),
            Stderr::File(file) => file.try_clone().map_or_else(|_| Stdio::null(), Stdio::from),
            Stderr::Pipe(pipe) => pipe.try_clone().map_or_else(|_| Stdio::null(), Stdio::from),
        }
    }
}

/// A running helper, however it was started: `std`'s child on Linux and on a
/// Windows that fell back to it, else the raw process handle the
/// AppContainer launch gave.
pub struct Process(Inner);

enum Inner {
    Std(Child),
    #[cfg(windows)]
    Raw(windows::RawProcess),
}

impl From<Child> for Process {
    /// A process `std` started, for a test's stand-in helper.
    fn from(child: Child) -> Self {
        Process(Inner::Std(child))
    }
}

impl Process {
    pub fn id(&self) -> u32 {
        match &self.0 {
            Inner::Std(child) => child.id(),
            #[cfg(windows)]
            Inner::Raw(process) => process.id(),
        }
    }

    /// Whether the helper has exited, without waiting.
    pub fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        match &mut self.0 {
            Inner::Std(child) => child.try_wait(),
            #[cfg(windows)]
            Inner::Raw(process) => process.try_wait(),
        }
    }

    /// Ends the helper now.
    pub fn kill(&mut self) -> std::io::Result<()> {
        match &mut self.0 {
            Inner::Std(child) => child.kill(),
            #[cfg(windows)]
            Inner::Raw(process) => process.kill(),
        }
    }

    /// Waits for the helper to exit.
    pub fn wait(&mut self) -> std::io::Result<ExitStatus> {
        match &mut self.0 {
            Inner::Std(child) => child.wait(),
            #[cfg(windows)]
            Inner::Raw(process) => process.wait(),
        }
    }
}

/// The job object a Windows helper runs in, kept for its life: closing the
/// handle ends the helper, and the memory ceiling is moved through it.
pub struct Job(#[cfg(windows)] Option<windows::JobHandle>);

impl Job {
    /// No job: a test's stand-in helper, or a platform without one.
    pub fn none() -> Self {
        Job(
            #[cfg(windows)]
            None,
        )
    }

    /// Moves the job's commit limit to `budget_bytes` plus the headroom. A no-op
    /// where there is no job.
    pub fn set_memory_budget(&self, budget_bytes: u64) {
        #[cfg(windows)]
        if let Some(job) = &self.0
            && let Err(error) = job.set_memory(job_memory_limit(budget_bytes))
        {
            tracing::warn!(%error, "the plugin helper's memory ceiling could not be moved");
        }
        #[cfg(not(windows))]
        let _ = budget_bytes;
    }
}

/// What the helper's process is confined to: the folders the sandbox grants,
/// and the memory budget. On Windows the parent builds the walls from it;
/// elsewhere the helper does, from its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confine {
    /// Read only: the plugin store.
    pub store: PathBuf,
    /// Read and write: the compile cache.
    pub cache: PathBuf,
    /// The plugin budget in bytes, as the person set it.
    pub memory_bytes: u64,
}

/// Starts the helper, telling it where to keep compiled modules and what it
/// may hold.
///
/// The cache directory is created here because the helper treats it as given:
/// it belongs to this app's data directory, and a plugin that is enabled at
/// startup must run even on the first launch.
pub fn start(data_dir: &Path, stderr: Stderr, memory_bytes: u64) -> Result<Helper> {
    let program = program()?;
    let cache = data_dir.join("plugins").join("cache");
    // On Windows the cache is made, or kept, labelled Low here, at Medium:
    // the helper runs at Low (an AppContainer always does) and a Low process
    // can neither write an unlabelled folder nor label one.
    let store = data_dir.join("plugins").join("store");
    // There, too, the store and the cache get Yapfast's own DACL, so nothing
    // the folders above hold (another app's package ACE) keeps a Low helper out.
    #[cfg(windows)]
    prepare_folders(&store, &cache);
    #[cfg(not(windows))]
    if let Err(error) = std::fs::create_dir_all(&cache) {
        // A missing cache costs a compile per module and nothing else, so this
        // is worth a line in the log, not the end of the plugin system.
        tracing::warn!(%error, path = %cache.display(), "could not create the plugin compile cache");
    }
    let confine = Confine {
        store: store.clone(),
        cache,
        memory_bytes,
    };
    // How much of the sandbox this machine lets a helper read its plugins
    // under, found by trying: Windows has more ways than one to refuse it.
    #[cfg(windows)]
    let chosen = choose_start(&program, &confine);
    #[cfg(not(windows))]
    let chosen = START_PLAN[0];
    let confine = confine_for(&confine, chosen);
    let mut arguments = vec![
        OsString::from("run"),
        OsString::from("--cache"),
        confine.cache.clone().into_os_string(),
        // The one other folder the helper's OS sandbox lets it read.
        OsString::from("--store"),
        store.into_os_string(),
    ];
    if chosen.level > 0 {
        arguments.push(OsString::from("--level"));
        arguments.push(OsString::from(chosen.level.to_string()));
    }
    launch_at(
        &program,
        &arguments,
        &environment(),
        stderr,
        &confine,
        chosen,
    )
}

/// One way to start the helper on Windows: in an AppContainer or not, and the
/// helper's `--level` (0 every step it puts on its own token, 1 none of them,
/// 2 nothing on itself but the job).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    pub container: bool,
    pub level: u8,
}

/// The starts the self-test tries, strongest first. The AppContainer is
/// tried at level 0 only; without it, the helper at level 0 still drops to
/// Low integrity and sheds its privileges, which is the next best wall.
pub const START_PLAN: [Start; 4] = [
    Start {
        container: true,
        level: 0,
    },
    Start {
        container: false,
        level: 0,
    },
    Start {
        container: false,
        level: 1,
    },
    Start {
        container: false,
        level: 2,
    },
];

impl Start {
    /// The start in plain words, for the sandbox check: only what Yapfast
    /// chose (the AppContainer or not, and how much the helper may put on
    /// itself). What the helper's own steps then did is the `in short:` line,
    /// read back from the kernel, since each step is left off when it would
    /// stop the store being read.
    pub fn describe(self) -> &'static str {
        match (self.container, self.level) {
            (true, _) => "in an AppContainer and a job",
            (false, 0) => {
                "outside an AppContainer, in a job, the helper trying Low integrity and removing privileges itself"
            }
            (false, 1) => {
                "outside an AppContainer, in a job, the helper keeping its token (no Low integrity, privileges kept)"
            }
            (false, _) => {
                "outside an AppContainer, in a job only, nothing put on the helper itself"
            }
        }
    }
}

/// Whether a `selftest`'s output came from a helper inside an AppContainer
/// (for a log reader; the self-test asks the launch itself):
/// its `applied=` line, read back from the kernel, names it.
pub fn ran_in_container(output: &str) -> bool {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("applied="))
        .any(|applied| applied.split(',').any(|part| part == "appcontainer"))
}

/// How the last start found the cache's Low label, for the sandbox check.
static CACHE_NOTE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// What the last start did about the cache's Low label: `labelled Low (...)`
/// or why it couldn't. Nothing off Windows.
pub fn cache_note() -> Option<String> {
    CACHE_NOTE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

#[cfg(windows)]
fn prepare_folders(store: &Path, cache: &Path) {
    let note = match windows::prepare_folders(store, cache) {
        Ok(outcome) => format!(
            "{}; store and cache have Yapfast's own DACL",
            outcome.describe()
        ),
        Err(reason) => {
            tracing::warn!(%reason, "the plugin store or compile cache could not be prepared");
            // Made plainly, so a helper outside a sandbox still has it.
            let _ = std::fs::create_dir_all(cache);
            format!("NOT prepared: {reason}; a helper at Low integrity may not read or write them")
        }
    };
    *CACHE_NOTE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(note);
}

/// The folders a start uses: an AppContainer start has a cache of its own
/// ([`windows::container_cache`]), so its package ACE never sits on the cache
/// a helper outside the container writes.
pub fn confine_for(confine: &Confine, start: Start) -> Confine {
    let mut confine = confine.clone();
    if start.container {
        confine.cache = windows::container_cache(&confine.cache);
    }
    confine
}

/// The start the self-test chose last, for the sandbox check.
static CHOSEN: std::sync::Mutex<Option<Start>> = std::sync::Mutex::new(None);

/// How the last helper was started, in plain words. Nothing off Windows.
pub fn start_summary() -> Option<String> {
    let chosen = (*CHOSEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))?;
    Some(format!(
        "{} (start {} of {} in the start-up self-test's order; what applied is the next line)",
        chosen.describe(),
        START_PLAN
            .iter()
            .position(|start| *start == chosen)
            .map_or(0, |index| index + 1),
        START_PLAN.len()
    ))
}

/// What the start-up self-test found, for the sandbox check: empty when the
/// full sandbox could read the store.
static SELFTEST_NOTE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only Windows runs the self-test")
)]
fn set_selftest_note(note: Option<String>) {
    *SELFTEST_NOTE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = note;
}

/// What the self-test said about the last start, if it found a problem.
pub fn selftest_note() -> Option<String> {
    SELFTEST_NOTE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// One self-test run: what the helper printed, how it ended, and whether the
/// AppContainer was really made for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelfTestRun {
    /// Its standard output: `applied=`, `missing=` and `store=` lines.
    pub output: String,
    /// Its exit code, when it ended (as Windows writes it, an NTSTATUS for a
    /// process that died).
    pub exit: Option<u32>,
    /// The last lines it wrote to standard error.
    pub stderr: String,
    /// Whether it ran in the AppContainer.
    pub contained: bool,
    /// Why the AppContainer couldn't be made, when it was asked for and not
    /// made (the start then ran without one).
    pub container_failure: Option<String>,
}

impl SelfTestRun {
    /// Whether the helper read the plugin store.
    pub fn read_store(&self) -> bool {
        self.output.lines().any(|line| line == "store=ok")
    }
}

/// What an exit code means, for the codes a helper that never reported ends
/// with.
pub fn exit_meaning(code: u32) -> &'static str {
    match code {
        0xC000_0142 => {
            "STATUS_DLL_INIT_FAILED: a DLL's start-up routine failed before the helper's own code ran (in an AppContainer or a job without the desktop, typically user32 or gdi32 that can't reach a window station or desktop)"
        }
        0xC000_0135 => {
            "STATUS_DLL_NOT_FOUND: a DLL the helper imports could not be found or opened"
        }
        0xC000_0022 => "STATUS_ACCESS_DENIED: the process was refused something it needed to start",
        0xC000_0005 => "STATUS_ACCESS_VIOLATION: it crashed",
        0xC000_0409 => "STATUS_STACK_BUFFER_OVERRUN / fail fast: it aborted itself",
        0xC000_0017 | 0xC000_012D => "out of memory or commit (the job's ceiling?)",
        101 => "a Rust panic",
        _ => "",
    }
}

/// The self-test's line for a start that wasn't taken: the real reason, not
/// a guess. `name` is the start's name.
pub fn failed_start_line(name: &str, run: &SelfTestRun) -> String {
    let mut line = String::new();
    if let Some(why) = &run.container_failure {
        let _ = write!(
            line,
            "{name}: the AppContainer could not be made ({why}), so this start ran without one; "
        );
    } else {
        let _ = write!(line, "{name}: ");
    }
    if run.output.lines().any(|line| line.starts_with("store=")) {
        line.push_str("it started but could not read the plugin store:\n");
        line.push_str(run.output.trim());
    } else {
        line.push_str("the helper ended before it reported anything");
        match run.exit {
            Some(code) => {
                let _ = write!(line, " (exit code {code:#010X}");
                let meaning = exit_meaning(code);
                if !meaning.is_empty() {
                    let _ = write!(line, ", {meaning}");
                }
                line.push(')');
            }
            None => line.push_str(" (its exit code could not be read)"),
        }
        if !run.output.trim().is_empty() {
            let _ = write!(line, "; it printed: {}", run.output.trim());
        }
    }
    if !run.stderr.trim().is_empty() {
        let _ = write!(line, "; its last error output: {}", run.stderr.trim());
    }
    line
}

/// Runs the helper's `selftest` at each start of [`START_PLAN`], strongest
/// first, and returns the first at which it reads the plugin store, writing a
/// canary file the way a plugin is written first so an empty store tests
/// something. Each start passed over is logged with its real reason: the
/// AppContainer not made, the helper dying before it reported (its exit code),
/// or the store unreadable (what the helper said of its token and the file).
#[cfg(windows)]
fn choose_start(program: &Path, confine: &Confine) -> Start {
    let _ = std::fs::create_dir_all(&confine.store);
    let _ = std::fs::write(confine.store.join(".canary"), b"yapfast canary\n");
    let mut said = Vec::new();
    // A container start whose container couldn't be made ran as the plain
    // level-0 start already; that one isn't run twice. A container that was
    // made and then died says nothing about the plain start, which runs.
    let mut plain_tried = false;
    let mut chosen = None;
    for start in START_PLAN {
        if !start.container && start.level == 0 && plain_tried {
            continue;
        }
        let name = if start.container {
            format!("level {} in an AppContainer", start.level)
        } else {
            format!("level {} without an AppContainer", start.level)
        };
        match selftest(program, &confine_for(confine, start), start) {
            Ok(run) => {
                if start.container && !run.contained {
                    plain_tried = true;
                }
                // What really ran: a container start may have fallen back.
                let ran = Start {
                    container: run.contained,
                    level: start.level,
                };
                if run.read_store() {
                    chosen = Some(ran);
                    break;
                }
                let line = failed_start_line(&name, &run);
                tracing::debug!(
                    level = ran.level,
                    container = ran.container,
                    "self-test could not read store"
                );
                said.push(line);
            }
            Err(error) => {
                tracing::debug!(
                    level = start.level,
                    container = start.container,
                    "self-test did not finish"
                );
                said.push(format!("{name}: {error}"));
            }
        }
    }
    let note = match chosen {
        Some(start) if start == START_PLAN[0] => None,
        Some(start) => Some(format!(
            "the helper runs {} because each stronger start failed:\n{}",
            start.describe(),
            said.join("\n")
        )),
        None => Some(format!(
            "no start could read the plugin store:\n{}",
            said.join("\n")
        )),
    };
    if note.is_some() {
        tracing::warn!(available = chosen.is_some(), "preferred sandbox rejected");
    }
    set_selftest_note(note);
    let chosen = chosen.unwrap_or(START_PLAN[START_PLAN.len() - 1]);
    *CHOSEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(chosen);
    chosen
}

/// One `selftest` run: what it printed and how it ended, or why it didn't
/// finish. Its standard error goes to a temporary file whose tail is kept.
#[cfg(windows)]
fn selftest(program: &Path, confine: &Confine, start: Start) -> Result<SelfTestRun, String> {
    fn read_output(mut pipe: impl std::io::Read) -> String {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        String::from_utf8(bytes)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
    }

    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let arguments = [
        OsString::from("selftest"),
        OsString::from(start.level.to_string()),
        confine.store.clone().into_os_string(),
        confine.cache.clone().into_os_string(),
    ];
    let stderr_path = std::env::temp_dir().join(format!(
        "yapfast-selftest-{}-{}.log",
        std::process::id(),
        COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let stderr = File::create(&stderr_path).map_or(Stderr::Null, Stderr::File);
    if start.container {
        set_container_failure(None);
    }
    let launched = launch_at(program, &arguments, &environment(), stderr, confine, start);
    let container_failure = if start.container {
        container_failure()
    } else {
        None
    };
    let Helper {
        mut child,
        stdin,
        stdout,
        job: _job,
    } = launched.map_err(|error| format!("{error:#}"))?;
    drop(stdin);
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(read_output(stdout));
    });
    let result = match receiver.recv_timeout(std::time::Duration::from_secs(20)) {
        Ok(output) => {
            let exit = child
                .wait()
                .ok()
                .and_then(|status| status.code())
                .map(|code| code as u32);
            Ok(SelfTestRun {
                output,
                exit,
                stderr: String::new(),
                contained: start.container && container_failure.is_none(),
                container_failure,
            })
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            Err("it didn't finish in 20 seconds".to_owned())
        }
    };
    let tail = std::fs::read_to_string(&stderr_path)
        .map(|text| {
            let lines: Vec<&str> = text.lines().collect();
            lines[lines.len().saturating_sub(5)..].join(" | ")
        })
        .unwrap_or_default();
    let _ = std::fs::remove_file(&stderr_path);
    result.map(|run| SelfTestRun {
        stderr: tail,
        ..run
    })
}

/// The helper's environment: nothing of the parent's but what it needs.
pub fn environment() -> Vec<(OsString, OsString)> {
    // Wasmtime's compile pool would otherwise size itself to the machine:
    // plugins are a side feature and must not take every core.
    let mut pairs = vec![(OsString::from("RAYON_NUM_THREADS"), OsString::from("2"))];
    if let Some(level) = std::env::var_os("YAPFAST_LOG") {
        pairs.push((OsString::from("YAPFAST_LOG"), level));
    }
    #[cfg(windows)]
    for key in WINDOWS_ENVIRONMENT {
        if let Some(value) = std::env::var_os(key) {
            pairs.push((OsString::from(*key), value));
        }
    }
    pairs
}

/// What a Windows helper is given of Yapfast's environment, besides the two
/// above: where Windows and the person's profile are, nothing else (no token,
/// no PATH). `SystemRoot` for Winsock and the loader. The profile folders for
/// the AppContainer start: `CreateProcessW` points `TEMP`, `TMP`,
/// `LOCALAPPDATA` and the like at the container's own folder, looking them up
/// in the block it is given, and refuses a block without them with error 203
/// ("the system could not find the environment option that was entered").
/// They name folders the container can't open anyway.
pub const WINDOWS_ENVIRONMENT: &[&str] = &[
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ProgramData",
    "ALLUSERSPROFILE",
    "PUBLIC",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERDOMAIN",
    "COMPUTERNAME",
];

/// Starts `program` with `arguments` and exactly `environment`, its stdin and
/// stdout as pipes, confined as this platform's parent can.
///
/// Public so a Windows test can run `yapfast-plugins sandbox-check` through
/// the same walls the real helper gets.
pub fn launch(
    program: &Path,
    arguments: &[OsString],
    environment: &[(OsString, OsString)],
    stderr: Stderr,
    confine: &Confine,
) -> Result<Helper> {
    launch_at(
        program,
        arguments,
        environment,
        stderr,
        confine,
        START_PLAN[0],
    )
}

/// [`launch`] as `start` says: in an AppContainer only when it says so (the
/// self-test may have found one that left the helper unable to read its
/// store), falling back to the ordinary start when the container can't be
/// made.
fn launch_at(
    program: &Path,
    arguments: &[OsString],
    environment: &[(OsString, OsString)],
    stderr: Stderr,
    confine: &Confine,
    start: Start,
) -> Result<Helper> {
    #[cfg(windows)]
    if start.container {
        match windows::launch(program, arguments, environment, &stderr, confine) {
            Ok(helper) => {
                set_container_failure(None);
                return Ok(helper);
            }
            Err(error) => {
                tracing::warn!(
                    error = %format!("{error:#}"),
                    "the plugin helper could not be started in an AppContainer; it runs in the job alone"
                );
                set_container_failure(Some(format!("{error:#}")));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = start;
    plain(program, arguments, environment, stderr, confine)
}

/// Why the last start could not use an AppContainer, for the sandbox check:
/// the helper only knows it isn't in one.
static CONTAINER_FAILURE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only Windows has an AppContainer")
)]
fn set_container_failure(why: Option<String>) {
    *CONTAINER_FAILURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = why;
}

/// The reason the AppContainer could not be made, if the last start went
/// without one.
pub fn container_failure() -> Option<String> {
    CONTAINER_FAILURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// The ordinary start: `std`'s `Command`, which is the whole story on Linux,
/// and on Windows the fallback that still gets the job object.
fn plain(
    program: &Path,
    arguments: &[OsString],
    environment: &[(OsString, OsString)],
    stderr: Stderr,
    confine: &Confine,
) -> Result<Helper> {
    let build = |breakaway: bool| {
        let mut command = command(program);
        command
            .args(arguments)
            .env_clear()
            .envs(environment.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr.stdio());
        #[cfg(windows)]
        if breakaway {
            use std::os::windows::process::CommandExt;
            // Out of whatever job Yapfast itself was started in (a launcher's,
            // a terminal's), so the helper's own job can hold it: a process
            // that is in another job often can't be put in a second one.
            command.creation_flags(windows::CREATE_NO_WINDOW | windows::CREATE_BREAKAWAY_FROM_JOB);
        }
        #[cfg(not(windows))]
        let _ = breakaway;
        command
    };
    // Breaking away is refused (access denied) by a job that doesn't allow
    // it, and that is no reason to go without the helper: it starts again
    // inside that job.
    #[cfg(windows)]
    let mut child = match build(true).spawn() {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!(%error, "the plugin helper could not break away from Yapfast's job; starting it inside it");
            build(false)
                .spawn()
                .with_context(|| format!("could not start {}", program.display()))?
        }
    };
    #[cfg(not(windows))]
    let mut child = build(false)
        .spawn()
        .with_context(|| format!("could not start {}", program.display()))?;
    let stdin = child
        .stdin
        .take()
        .context("the plugin helper has no standard input")?;
    let stdout = child
        .stdout
        .take()
        .context("the plugin helper has no standard output")?;
    let job = job_for(&child, confine);
    Ok(Helper {
        child: Process(Inner::Std(child)),
        stdin: into_file(stdin),
        stdout: into_file(stdout),
        job,
    })
}

/// A pipe end as a plain file, which reads and writes the same bytes.
#[cfg(unix)]
fn into_file<P: Into<std::os::fd::OwnedFd>>(pipe: P) -> File {
    File::from(pipe.into())
}

#[cfg(windows)]
fn into_file<P: Into<std::os::windows::io::OwnedHandle>>(pipe: P) -> File {
    File::from(pipe.into())
}

/// The job for a helper `std` started: made and assigned after the fact on
/// Windows, which leaves the helper's first milliseconds outside it. Those
/// run the helper's own code (no guest exists before the parent's first
/// frame, which waits for `Ready`), so nothing untrusted runs unconfined.
#[cfg(windows)]
fn job_for(child: &Child, confine: &Confine) -> Job {
    use std::os::windows::io::AsRawHandle;
    match windows::JobHandle::new(job_memory_limit(confine.memory_bytes))
        .and_then(|job| job.assign(child.as_raw_handle()).map(|()| job))
    {
        Ok(job) => Job(Some(job)),
        Err(error) => {
            tracing::warn!(%error, "the plugin helper runs outside a job object");
            Job(None)
        }
    }
}

#[cfg(not(windows))]
fn job_for(_child: &Child, _confine: &Confine) -> Job {
    Job()
}

/// A command that runs the helper at `program`, with no console window.
///
/// The helper is built as a console program, so a windowed parent starting it
/// on Windows gets a new console window for it unless it says
/// `CREATE_NO_WINDOW` (the updater's installer is started the same way, in
/// `src/update/install.rs`). Its pipes are unaffected: the flag only stops the
/// console from being made. Elsewhere this is `Command::new`.
pub fn command(program: &Path) -> Command {
    #[cfg_attr(
        not(windows),
        allow(unused_mut, reason = "only Windows has a flag to set")
    )]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows::CREATE_NO_WINDOW);
    }
    command
}

/// Where the helper should be, whether or not it is there.
///
/// `YAPFAST_PLUGINS` names it outright, which is how a build of the helper in a
/// target directory is tried without installing it. Otherwise it sits beside
/// the running Yapfast, which is where a package puts it, and keeps it the same
/// version as the window it talks to.
pub fn program() -> Result<PathBuf> {
    if let Some(program) = std::env::var_os("YAPFAST_PLUGINS") {
        let program = PathBuf::from(program);
        if !program.is_file() {
            bail!(
                "YAPFAST_PLUGINS names {}, which isn't a file",
                program.display()
            );
        }
        return Ok(program);
    }
    let beside = running_dir()?.join(PROGRAM);
    if !beside.is_file() {
        bail!("{} isn't installed, so plugins can't run", beside.display());
    }
    Ok(beside)
}

/// The directory the running Yapfast was started from.
///
/// On Linux this reads `/proc/self/exe` rather than asking for the current
/// executable, because an update replaces Yapfast's file: the path through
/// `/proc` still names the directory the package installed into, while the
/// answered path names a file that no longer exists.
fn running_dir() -> Result<PathBuf> {
    let exe = if cfg!(target_os = "linux") {
        let exe = std::fs::read_link("/proc/self/exe").context("could not find Yapfast")?;
        // A deleted binary is reported as `/path/to/yapfast (deleted)`.
        match exe
            .to_str()
            .and_then(|path| path.strip_suffix(" (deleted)"))
        {
            Some(stripped) => PathBuf::from(stripped),
            None => exe,
        }
    } else {
        std::env::current_exe().context("could not find Yapfast")?
    };
    exe.parent()
        .map(Path::to_path_buf)
        .context("Yapfast has no directory to look for the plugin helper in")
}

/// What to do after the helper ended without being asked to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Start it again after this long. The wait grows with each crash, so a
    /// helper that dies on every input can't spin the disk and the CPU.
    After(Duration),
    /// Stop trying, with a sentence for the person: this many crashes inside
    /// one window means the fault is not a hiccup.
    Off(String),
}

/// Counts the helper's crashes inside [`limits::CRASH_WINDOW_MS`] and decides
/// what the next start should be.
///
/// Only crashes that the parent didn't ask for are recorded: a helper that exits
/// because nothing is left to run is doing its job.
#[derive(Debug, Default)]
pub struct Restarts {
    crashes: Vec<Instant>,
}

impl Restarts {
    pub fn new() -> Self {
        Restarts::default()
    }

    /// Records that the helper ended on its own, and says what happens next.
    pub fn crashed(&mut self, now: Instant) -> Next {
        let window = Duration::from_millis(limits::CRASH_WINDOW_MS);
        self.crashes.retain(|at| now.duration_since(*at) < window);
        self.crashes.push(now);
        let count = self.crashes.len() as u32;
        if count >= limits::MAX_CRASHES {
            return Next::Off(format!(
                "the plugin helper stopped {count} times in {} seconds",
                limits::CRASH_WINDOW_MS / 1000
            ));
        }
        let wait = limits::RESTART_BACKOFF_MS
            [(count as usize - 1).min(limits::RESTART_BACKOFF_MS.len() - 1)];
        Next::After(Duration::from_millis(wait))
    }
}

/// The Windows walls: the AppContainer, the job object and the raw launch.
pub mod windows;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_crash_backs_off_briefly_and_the_third_gives_up() {
        let mut restarts = Restarts::new();
        let now = Instant::now();
        assert_eq!(
            restarts.crashed(now),
            Next::After(Duration::from_millis(limits::RESTART_BACKOFF_MS[0]))
        );
        assert_eq!(
            restarts.crashed(now),
            Next::After(Duration::from_millis(limits::RESTART_BACKOFF_MS[1]))
        );
        match restarts.crashed(now) {
            Next::Off(reason) => assert!(reason.contains("3 times"), "{reason}"),
            other => panic!("three crashes in a row should give up, not {other:?}"),
        }
    }

    #[test]
    fn crashes_older_than_the_window_are_forgotten() {
        let mut restarts = Restarts::new();
        let start = Instant::now();
        let window = Duration::from_millis(limits::CRASH_WINDOW_MS);
        for _ in 0..(limits::MAX_CRASHES - 1) {
            assert!(matches!(restarts.crashed(start), Next::After(_)));
        }
        // One more crash, but a window later: the count starts over.
        assert!(matches!(
            restarts.crashed(start + window + Duration::from_millis(1)),
            Next::After(_)
        ));
    }

    #[test]
    fn the_helper_is_looked_for_beside_the_running_program() {
        // The path a packaged Yapfast looks for, without needing the helper to
        // be there: the directory is the test binary's, which plainly exists.
        let directory = running_dir().expect("the test binary has a directory");
        assert!(directory.is_dir(), "{}", directory.display());
        assert!(directory.join(PROGRAM).starts_with(&directory));
    }

    #[test]
    fn the_job_ceiling_is_the_budget_plus_the_headroom() {
        assert_eq!(job_memory_limit(2048 << 20), (2048 + 256) << 20);
        assert_eq!(job_memory_limit(u64::MAX), u64::MAX, "it saturates");
    }

    #[test]
    fn the_environment_holds_only_what_the_helper_needs() {
        let pairs = environment();
        let keys: Vec<&str> = pairs.iter().map(|(key, _)| key.to_str().unwrap()).collect();
        assert_eq!(keys[0], "RAYON_NUM_THREADS");
        for key in &keys {
            assert!(
                ["RAYON_NUM_THREADS", "YAPFAST_LOG"].contains(key)
                    || (cfg!(windows) && WINDOWS_ENVIRONMENT.contains(key)),
                "{key} leaked into the helper's environment"
            );
        }
    }

    #[test]
    fn the_windows_environment_has_the_profile_folders_and_no_secrets() {
        for key in [
            "SystemRoot",
            "USERPROFILE",
            "LOCALAPPDATA",
            "TEMP",
            "TMP",
            "APPDATA",
        ] {
            assert!(WINDOWS_ENVIRONMENT.contains(&key), "{key}");
        }
        for key in WINDOWS_ENVIRONMENT {
            let upper = key.to_ascii_uppercase();
            assert!(
                !upper.contains("TOKEN") && !upper.contains("KEY") && upper != "PATH",
                "{key}"
            );
        }
    }

    /// A helper that is given a real program and a budget comes up with the two
    /// pipes and a process id, on this platform's ordinary path.
    #[test]
    fn a_launched_process_has_pipes_and_an_id() {
        let (program, arguments): (&str, &[&str]) = if cfg!(windows) {
            ("cmd.exe", &["/c", "exit"])
        } else {
            ("/bin/sh", &["-c", "exit 0"])
        };
        let folder = tempfile::tempdir().expect("a folder");
        let confine = Confine {
            store: folder.path().join("store"),
            cache: folder.path().join("cache"),
            memory_bytes: 256 << 20,
        };
        std::fs::create_dir_all(&confine.store).unwrap();
        std::fs::create_dir_all(&confine.cache).unwrap();
        let arguments: Vec<OsString> = arguments.iter().map(OsString::from).collect();
        let mut helper = plain(
            Path::new(program),
            &arguments,
            &environment(),
            Stderr::Null,
            &confine,
        )
        .expect("a shell starts");
        assert!(helper.child.id() > 0);
        let status = helper.child.wait().expect("it ends");
        assert!(status.success(), "{status:?}");
        drop(helper.stdin);
        drop(helper.stdout);
    }

    #[test]
    fn the_self_test_tries_the_appcontainer_first_then_ever_lighter_starts() {
        assert_eq!(
            START_PLAN[0],
            Start {
                container: true,
                level: 0
            }
        );
        // Without the container, the token steps still come before nothing.
        assert_eq!(
            START_PLAN[1..],
            [
                Start {
                    container: false,
                    level: 0
                },
                Start {
                    container: false,
                    level: 1
                },
                Start {
                    container: false,
                    level: 2
                },
            ]
        );
    }

    #[test]
    fn each_start_says_plainly_what_the_helper_got() {
        assert!(
            START_PLAN[0]
                .describe()
                .contains("in an AppContainer and a job")
        );
        // Level 0 outside the container says what the helper tries, never
        // that Low integrity is on: the probe may leave it off.
        assert!(START_PLAN[1].describe().contains("outside an AppContainer"));
        assert!(START_PLAN[1].describe().contains("trying Low integrity"));
        assert!(!START_PLAN[1].describe().contains("at Low integrity"));
        assert!(START_PLAN[2].describe().contains("privileges kept"));
        assert!(START_PLAN[3].describe().contains("job only"));
        let texts: Vec<&str> = START_PLAN.iter().map(|start| start.describe()).collect();
        for (index, text) in texts.iter().enumerate() {
            assert!(!texts[..index].contains(text), "{text} said twice");
        }
    }

    #[test]
    fn an_appcontainer_start_writes_a_cache_of_its_own() {
        let base = Confine {
            store: PathBuf::from("data").join("store"),
            cache: PathBuf::from("data").join("cache"),
            memory_bytes: 7,
        };
        let contained = confine_for(&base, START_PLAN[0]);
        assert_eq!(contained.cache, base.cache.join("appcontainer"));
        assert_eq!(contained.store, base.store);
        for start in &START_PLAN[1..] {
            assert_eq!(confine_for(&base, *start), base);
        }
    }

    #[test]
    fn a_container_that_died_at_start_says_so_with_its_exit_code() {
        // Round 3 on Windows 10: the container was made, the helper died in
        // DLL start-up and printed nothing.
        let run = SelfTestRun {
            output: String::new(),
            exit: Some(0xC000_0142),
            stderr: String::new(),
            contained: true,
            container_failure: None,
        };
        assert!(!run.read_store());
        let line = failed_start_line("level 0 in an AppContainer", &run);
        assert!(
            line.starts_with(
                "level 0 in an AppContainer: the helper ended before it reported anything"
            ),
            "{line}"
        );
        assert!(line.contains("0xC0000142"), "{line}");
        assert!(line.contains("STATUS_DLL_INIT_FAILED"), "{line}");
        assert!(!line.contains("could not be made"), "{line}");
        assert!(!line.contains("could not read the plugin store"), "{line}");
    }

    #[test]
    fn a_container_not_made_names_why_and_what_ran_instead() {
        let run = SelfTestRun {
            output: "applied=job\nstore=ERR Access is denied.".to_owned(),
            exit: Some(0),
            stderr: "a warning".to_owned(),
            contained: false,
            container_failure: Some("error 203".to_owned()),
        };
        let line = failed_start_line("level 0 in an AppContainer", &run);
        assert!(line.contains("could not be made (error 203)"), "{line}");
        assert!(line.contains("ran without one"), "{line}");
        assert!(line.contains("could not read the plugin store"), "{line}");
        assert!(line.contains("store=ERR Access is denied."), "{line}");
        assert!(line.contains("its last error output: a warning"), "{line}");
    }

    #[test]
    fn an_unknown_exit_code_is_still_written_out() {
        let run = SelfTestRun {
            exit: Some(7),
            ..SelfTestRun::default()
        };
        let line = failed_start_line("level 1 without an AppContainer", &run);
        assert!(line.contains("exit code 0x00000007)"), "{line}");
        assert_eq!(exit_meaning(7), "");
        assert!(
            SelfTestRun {
                output: "applied=\nstore=ok\n".to_owned(),
                ..SelfTestRun::default()
            }
            .read_store()
        );
    }

    #[test]
    fn a_self_test_in_a_container_is_told_by_its_applied_line() {
        assert!(ran_in_container(
            "applied=job,one process,token: integrity 0x1000, appcontainer true,appcontainer,no child processes\nstore=ok"
        ));
        // The token summary's words are not the part's name.
        assert!(!ran_in_container(
            "applied=job,token: integrity 0x2000, appcontainer false,low integrity\nmissing=the helper runs outside an AppContainer\nstore=ok"
        ));
        assert!(!ran_in_container("store=ok"));
    }
}
