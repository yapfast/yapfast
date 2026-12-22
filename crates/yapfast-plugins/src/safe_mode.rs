//! Safe mode: what a session leaves behind when it ends badly, and what the
//! next start makes of it.
//!
//! While plugins are on, each running Yapfast keeps a small record in
//! `<data>/plugins/sessions/`: which plugins are on, which it turned on,
//! updated, installed, rolled back or loaded from a folder (newest last), the
//! plugin whose answer the window was handling when it stopped responding, a
//! panic and the plugin it was handling then, and the plugins the helper
//! reported failing. Beside the record is a lock file the session holds locked
//! for as long as it runs, which is how a later start tells a session that is
//! still running (another window on the same folder) from one that died: the
//! system lets go of a dead process's locks.
//!
//! A clean end ([`end_all`]) deletes both files, as does a system that ends
//! the process with a signal while nothing hangs (see `yapfast-core`). What
//! is left at the next start is a session that didn't close properly:
//! [`previous`] reads it and [`Record::blame`] says which plugin the evidence
//! points at, if any. A plugin is only named on evidence: the window hung or
//! panicked while handling it, it was turned on, updated, installed, rolled
//! back or loaded in that session, or the helper reported it failing. With no
//! evidence and plugins on, the person is offered all of them off.
//!
//! What the person is asked, and the set "Turn all plugins off" remembers for
//! "Turn them back on", are kept in the lock file under `safe_mode`
//! ([`Kept`]), so they survive a second crash before anyone answers.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::ThreadId;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bridge::messages::Notice;
use crate::store::Store;

/// Where the running sessions' records sit, inside the plugin directory.
pub const SESSIONS: &str = "sessions";

/// How long the window may spend on one plugin's answer before the record
/// says it hung on it. Long enough that no honest answer gets there (they are
/// measured in milliseconds), short enough that a person who gives up on a
/// frozen window and kills it is still caught.
pub const HANG_AFTER: Duration = Duration::from_secs(8);

/// How often the watch looks at what the window is handling.
const WATCH_EVERY: Duration = Duration::from_millis(500);

/// How often a hang already written down is written again, with its length.
const HANG_REWRITE: Duration = Duration::from_secs(5);

/// The newest changes and failures a record keeps: blame reads the last one,
/// so a long session needn't grow the file.
const CHANGES_KEPT: usize = 32;
const FAULTS_KEPT: usize = 16;

/// The longest panic message kept.
const PANIC_WORDS: usize = 400;

/// The record's format.
const RECORD_VERSION: u32 = 1;

/// Where [`Kept`] lives in the lock file.
const LOCK_KEY: &str = "safe_mode";

/// What a session did to a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    TurnedOn,
    Updated,
    Installed,
    RolledBack,
    /// Loaded, or loaded again, from a development folder.
    Loaded,
}

/// One change, by plugin id, with its name as it was then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub plugin: String,
    #[serde(default)]
    pub name: String,
    pub how: How,
    /// Unix milliseconds.
    #[serde(default)]
    pub at: u64,
}

/// The window stopped responding while it handled a plugin's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hang {
    pub plugin: String,
    #[serde(default)]
    pub name: String,
    /// How long it had been, when last written.
    pub seconds: u64,
}

/// A panic, with the plugin the panicking thread was handling, if any.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panicked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub message: String,
}

/// A plugin the helper reported failing: it trapped, ran out of memory or
/// missed a deadline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fault {
    pub plugin: String,
    #[serde(default)]
    pub name: String,
}

/// What one session wrote down about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub version: u32,
    /// When it started, in Unix milliseconds.
    #[serde(default)]
    pub started: u64,
    #[serde(default)]
    pub pid: u32,
    /// The plugins that are on, by id, with their names.
    #[serde(default)]
    pub on: BTreeMap<String, String>,
    #[serde(default)]
    pub changed: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hung: Option<Hang>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panicked: Option<Panicked>,
    #[serde(default)]
    pub faulted: Vec<Fault>,
}

/// Why a plugin is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The window stopped responding while it handled the plugin's answer.
    Hung,
    /// Yapfast panicked while it handled the plugin's answer.
    Panicked,
    TurnedOn,
    Updated,
    Installed,
    RolledBack,
    Loaded,
    /// The helper reported it failing in that session.
    Faulted,
}

impl From<How> for Why {
    fn from(how: How) -> Self {
        match how {
            How::TurnedOn => Why::TurnedOn,
            How::Updated => Why::Updated,
            How::Installed => Why::Installed,
            How::RolledBack => Why::RolledBack,
            How::Loaded => Why::Loaded,
        }
    }
}

/// What the next start tells the person about a session that didn't close
/// properly, kept until they answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crash {
    /// The plugin the evidence points at, by id; none without evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    /// How long the window hung, for [`Why::Hung`].
    #[serde(default)]
    pub seconds: u64,
    /// How many plugins were on.
    #[serde(default)]
    pub on: usize,
    /// The plugins this start held off until the person answers, which a
    /// start does only when a plugin is named: a plugin that crashes Yapfast
    /// as it starts would otherwise crash it again before the question is
    /// read.
    #[serde(default)]
    pub paused: Vec<String>,
    /// When that session started, in Unix milliseconds.
    #[serde(default)]
    pub at: u64,
}

impl Crash {
    /// What the question says happened, in the person's words.
    pub fn sentence(&self) -> String {
        let name = if self.name.is_empty() {
            self.plugin.as_deref().unwrap_or("a plugin")
        } else {
            self.name.as_str()
        };
        match self.why {
            Some(Why::Hung) => format!(
                "It stopped responding for {} s while it handled {name}.",
                self.seconds.max(HANG_AFTER.as_secs())
            ),
            Some(Why::Panicked) => format!("It hit an error while it handled {name}."),
            Some(Why::TurnedOn) => format!("The last plugin you turned on was {name}."),
            Some(Why::Updated) => format!("The last plugin you updated was {name}."),
            Some(Why::Installed) => format!("The last plugin you installed was {name}."),
            Some(Why::RolledBack) => format!("The last plugin you rolled back was {name}."),
            Some(Why::Loaded) => format!("The last plugin you loaded from a folder was {name}."),
            Some(Why::Faulted) => format!("{name} reported errors before it closed."),
            None => match self.on {
                1 => "One plugin was on, and nothing points at it.".to_owned(),
                on => format!("{on} plugins were on, and nothing points at one of them."),
            },
        }
    }
}

impl Record {
    /// What the evidence says about a session that didn't close properly:
    /// `None` when no plugin was on and nothing names one, since a crash
    /// with no plugin running is not a plugin's to answer for.
    ///
    /// The strongest evidence wins: a hang or a panic while the window
    /// handled a plugin, then the last plugin turned on, updated, installed,
    /// rolled back or loaded that is still on, then the last one the helper
    /// reported failing that is still on.
    pub fn blame(&self) -> Option<Crash> {
        let name_of = |plugin: &str, kept: &str| -> String {
            self.on
                .get(plugin)
                .filter(|name| !name.is_empty())
                .cloned()
                .unwrap_or_else(|| kept.to_owned())
        };
        let mut crash = Crash {
            on: self.on.len(),
            at: self.started,
            ..Crash::default()
        };
        let named = if let Some(hang) = &self.hung {
            crash.seconds = hang.seconds;
            Some((
                hang.plugin.clone(),
                name_of(&hang.plugin, &hang.name),
                Why::Hung,
            ))
        } else if let Some(Panicked {
            plugin: Some(plugin),
            name,
            ..
        }) = &self.panicked
        {
            Some((plugin.clone(), name_of(plugin, name), Why::Panicked))
        } else if let Some(change) = self
            .changed
            .iter()
            .rev()
            .find(|change| self.on.contains_key(&change.plugin))
        {
            Some((
                change.plugin.clone(),
                name_of(&change.plugin, &change.name),
                change.how.into(),
            ))
        } else {
            self.faulted
                .iter()
                .rev()
                .find(|fault| self.on.contains_key(&fault.plugin))
                .map(|fault| {
                    (
                        fault.plugin.clone(),
                        name_of(&fault.plugin, &fault.name),
                        Why::Faulted,
                    )
                })
        };
        match named {
            Some((plugin, name, why)) => {
                crash.plugin = Some(plugin);
                crash.name = name;
                crash.why = Some(why);
                Some(crash)
            }
            None if self.on.is_empty() => None,
            None => Some(crash),
        }
    }
}

/// What safe mode keeps in the lock file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The question about the last session, until it is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crash: Option<Crash>,
    /// The plugins that were on when every plugin was turned off, which
    /// "Turn them back on" restores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_off: Option<AllOff>,
}

/// The set "Turn all plugins off" remembers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllOff {
    pub plugins: Vec<String>,
    /// Unix milliseconds.
    #[serde(default)]
    pub at: u64,
}

impl AllOff {
    /// The set, with `more` added: turning everything off twice remembers
    /// what was on either time, rather than the empty set of the second.
    pub fn with(previous: Option<&AllOff>, more: impl IntoIterator<Item = String>) -> AllOff {
        let mut plugins: BTreeSet<String> = previous
            .map(|previous| previous.plugins.iter().cloned().collect())
            .unwrap_or_default();
        plugins.extend(more);
        AllOff {
            plugins: plugins.into_iter().collect(),
            at: now_ms(),
        }
    }
}

impl Store {
    /// What safe mode keeps in the lock file; nothing when the file has none
    /// or can't be read.
    pub fn safe_mode(&self) -> Kept {
        self.lock_value()
            .ok()
            .and_then(|lock| lock.get(LOCK_KEY).cloned())
            .and_then(|kept| serde_json::from_value(kept).ok())
            .unwrap_or_default()
    }

    /// Writes what safe mode keeps, taking the field out when it keeps
    /// nothing. A Yapfast with nothing installed has no lock file, and gets
    /// none for an empty field.
    pub fn set_safe_mode(&self, kept: &Kept) -> Result<()> {
        if *kept == Kept::default() && !self.lock_path().exists() {
            return Ok(());
        }
        self.edit_lock(|lock| {
            let Some(object) = lock.as_object_mut() else {
                anyhow::bail!("the lock file isn't an object");
            };
            if *kept == Kept::default() {
                object.remove(LOCK_KEY);
            } else {
                object.insert(LOCK_KEY.to_owned(), serde_json::to_value(kept)?);
            }
            Ok(())
        })
    }

    /// Turns off, in the lock file and before anything reads it to start
    /// them, those of `plugins` that are installed and on, and answers with
    /// the ones it turned off.
    pub fn hold_off(&self, plugins: &[String]) -> Result<Vec<String>> {
        let mut held = Vec::new();
        self.edit_lock(|lock| {
            let Some(entries) = lock.get_mut("plugins").and_then(Value::as_object_mut) else {
                return Ok(());
            };
            for plugin in plugins {
                let Some(entry) = entries.get_mut(plugin).and_then(Value::as_object_mut) else {
                    continue;
                };
                if entry.get("enabled").and_then(Value::as_bool) == Some(true) {
                    entry.insert("enabled".to_owned(), Value::Bool(false));
                    held.push(plugin.clone());
                }
            }
            Ok(())
        })?;
        Ok(held)
    }
}

/// The running sessions, for the panic hook and the watch.
static LIVE: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());

/// Each session contributes once from the first detected hang until its
/// answer finishes. A signal handler can check the total without a lock.
static HUNG_SESSIONS: AtomicUsize = AtomicUsize::new(0);

/// The first session's record and lock file, for a signal handler, which
/// may not allocate or take a lock.
static ENDING: OnceLock<(CString, CString)> = OnceLock::new();

/// One running Yapfast's record. Clones share it.
#[derive(Clone)]
pub struct Session {
    inner: Arc<Inner>,
}

struct Inner {
    /// `<data>/plugins/sessions`.
    dir: PathBuf,
    /// The file stem both files share: the process and when it started.
    stem: String,
    state: Mutex<SessionState>,
    /// Held locked while the session runs, once there is anything to write.
    lock: Mutex<Option<File>>,
}

/// The watch and the window must update the answer and its record together.
#[derive(Default)]
struct SessionState {
    record: Record,
    flight: Option<Flight>,
    ended: bool,
}

impl SessionState {
    /// Returns whether a recorded hang needs clearing on disk.
    fn finish_answer(&mut self) -> bool {
        self.flight = None;
        if self.record.hung.take().is_none() {
            return false;
        }
        HUNG_SESSIONS.fetch_sub(1, Ordering::Relaxed);
        true
    }
}

impl Inner {
    fn state(&self) -> std::sync::MutexGuard<'_, SessionState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn end(&self) {
        {
            let mut state = self.state();
            if state.ended {
                return;
            }
            state.ended = true;
            state.finish_answer();
        }
        let lock = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        let path = self.dir.join(format!("{}.json", self.stem));
        // The lock is let go before its file goes: a system that won't delete
        // an open file (Windows) deletes it then.
        drop(lock);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("lock"));
        let _ = std::fs::remove_dir(&self.dir);
    }
}

/// A session let go of on purpose (the plugin system closed with the run
/// still going) ends cleanly. One dropped while a panic unwinds keeps its
/// record: that is the evidence.
impl Drop for Inner {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.end();
        }
    }
}

/// The plugin whose answer the window is handling.
struct Flight {
    plugin: String,
    since: Instant,
    thread: ThreadId,
    /// When the hang was last written, once it was.
    written: Option<Instant>,
}

/// Held while the window handles one plugin's answer; see
/// [`Session::handling`].
pub struct Handling<'a> {
    session: Option<&'a Session>,
}

impl Drop for Handling<'_> {
    fn drop(&mut self) {
        let Some(session) = self.session else {
            return;
        };
        if session.inner.state().finish_answer() {
            session.write();
        }
    }
}

impl Session {
    /// Starts this run's record under `plugins_dir` with the plugins on, by id
    /// and name. Nothing is written while none is on, so a Yapfast without
    /// plugins leaves no folder behind.
    pub fn begin(plugins_dir: &Path, on: BTreeMap<String, String>) -> Session {
        let started = now_ms();
        let pid = std::process::id();
        let session = Session {
            inner: Arc::new(Inner {
                dir: plugins_dir.join(SESSIONS),
                stem: format!("{pid}-{started}"),
                state: Mutex::new(SessionState {
                    record: Record {
                        version: RECORD_VERSION,
                        started,
                        pid,
                        on,
                        ..Record::default()
                    },
                    ..SessionState::default()
                }),
                lock: Mutex::new(None),
            }),
        };
        {
            let mut live = LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            live.retain(|weak| weak.strong_count() > 0);
            live.push(Arc::downgrade(&session.inner));
        }
        session.write();
        session
    }

    /// What the record says now.
    pub fn record(&self) -> Record {
        self.inner.state().record.clone()
    }

    /// The record's file.
    pub fn path(&self) -> PathBuf {
        self.inner.dir.join(format!("{}.json", self.inner.stem))
    }

    /// The plugins on now, by id and name, after anything changed them.
    pub fn set_on(&self, on: BTreeMap<String, String>) {
        self.edit(|record| record.on = on);
    }

    /// A plugin this session turned on, updated, installed, rolled back or
    /// loaded: the evidence a later start reads first after a hang or a panic.
    pub fn changed(&self, plugin: &str, name: &str, how: How) {
        self.edit(|record| {
            record.changed.push(Change {
                plugin: plugin.to_owned(),
                name: name.to_owned(),
                how,
                at: now_ms(),
            });
            let extra = record.changed.len().saturating_sub(CHANGES_KEPT);
            record.changed.drain(..extra);
        });
    }

    /// A plugin the helper reported failing.
    pub fn faulted(&self, plugin: &str, name: &str) {
        self.edit(|record| {
            record.faulted.retain(|fault| fault.plugin != plugin);
            record.faulted.push(Fault {
                plugin: plugin.to_owned(),
                name: name.to_owned(),
            });
            let extra = record.faulted.len().saturating_sub(FAULTS_KEPT);
            record.faulted.drain(..extra);
        });
    }

    /// Marks the window as handling `plugin`'s answer until the guard drops.
    /// Past [`HANG_AFTER`] the watch writes the hang down; a panic meanwhile
    /// names the plugin. Costs a lock and a clock read; nothing is written
    /// unless it hangs.
    pub fn handling(&self, plugin: &str) -> Handling<'_> {
        watch();
        let mut state = self.inner.state();
        // The outer answer is the one in flight; an answer handled inside it
        // (an effect that applies another notice) is part of it.
        if state.ended || state.flight.is_some() {
            return Handling { session: None };
        }
        state.flight = Some(Flight {
            plugin: plugin.to_owned(),
            since: Instant::now(),
            thread: std::thread::current().id(),
            written: None,
        });
        Handling {
            session: Some(self),
        }
    }

    /// This run ends cleanly: both files go, and nothing is written again.
    pub fn end(&self) {
        self.inner.end();
    }

    fn edit(&self, change: impl FnOnce(&mut Record)) {
        {
            let mut state = self.inner.state();
            if state.ended {
                return;
            }
            let before = state.record.clone();
            change(&mut state.record);
            if state.record == before {
                return;
            }
        }
        self.write();
    }

    /// Writes the record beside its held lock file. While no plugin is on and
    /// nothing was written yet, it writes nothing.
    fn write(&self) {
        let mut lock = self
            .inner
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Snapshot after taking the file lock so a late watchdog write
        // cannot overwrite a more recent recovery.
        let record = {
            let state = self.inner.state();
            if state.ended {
                return;
            }
            state.record.clone()
        };
        if lock.is_none() {
            if record.on.is_empty() && record.hung.is_none() && record.panicked.is_none() {
                return;
            }
            match self.take_lock() {
                Ok(file) => *lock = Some(file),
                Err(error) => {
                    tracing::warn!(%error, "could not keep a record of this session's plugins");
                    return;
                }
            }
        }
        let Ok(bytes) = serde_json::to_vec_pretty(&record) else {
            return;
        };
        let path = self.path();
        let temporary = path.with_extension("tmp");
        let written =
            std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, &path));
        if let Err(error) = written {
            tracing::warn!(%error, "could not write this session's plugin record");
        }
    }

    /// Makes the folder and the lock file, and holds it locked.
    fn take_lock(&self) -> std::io::Result<File> {
        std::fs::create_dir_all(&self.inner.dir)?;
        let path = self.path().with_extension("lock");
        let file = File::create(&path)?;
        file.try_lock().map_err(std::io::Error::other)?;
        if let (Ok(record), Ok(lock)) = (
            CString::new(self.path().into_os_string().into_encoded_bytes()),
            CString::new(path.into_os_string().into_encoded_bytes()),
        ) {
            let _ = ENDING.set((record, lock));
        }
        Ok(file)
    }
}

/// Every running session ends cleanly: Yapfast is quitting on purpose.
pub fn end_all() {
    let live: Vec<Arc<Inner>> = LIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for inner in live {
        Session { inner }.end();
    }
}

/// Whether a running session is hung on a plugin now. Safe in a signal
/// handler: one atomic load.
pub fn hung_now() -> bool {
    HUNG_SESSIONS.load(Ordering::Relaxed) != 0
}

/// The first session's record and lock file as C strings, for a signal
/// handler that deletes them when the system ends Yapfast with nothing hung.
/// Safe in a signal handler once set: one atomic load.
pub fn ending_files() -> Option<&'static (CString, CString)> {
    ENDING.get()
}

/// The newest record a session that didn't close properly left under
/// `plugins_dir`, with every dead session's files deleted. A session whose
/// lock is still held is running (another window on the same folder) and is
/// left alone, as are this process's own.
pub fn previous(plugins_dir: &Path) -> Option<Record> {
    let dir = plugins_dir.join(SESSIONS);
    let entries = std::fs::read_dir(&dir).ok()?;
    let own: BTreeSet<String> = LIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .filter_map(Weak::upgrade)
        .map(|inner| inner.stem.clone())
        .collect();
    let mut newest: Option<Record> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if own.contains(stem) {
            continue;
        }
        let lock = path.with_extension("lock");
        if let Ok(file) = File::open(&lock)
            && file.try_lock().is_err()
        {
            // Another Yapfast holds it: running, not dead.
            continue;
        }
        let record = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&lock);
        // A record cut off as it was written is still a session that died.
        let record = record.unwrap_or_default();
        if newest
            .as_ref()
            .is_none_or(|newest| record.started >= newest.started)
        {
            newest = Some(record);
        }
    }
    // The folder goes with the last record, so nothing stays behind.
    let _ = std::fs::remove_dir(&dir);
    newest
}

/// Notes a panic in every running session, with the plugin the panicking
/// thread was handling; the hook it replaces runs after. Called once, by the
/// program, before its window opens.
pub fn watch_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = match info.payload().downcast_ref::<&str>() {
                Some(words) => (*words).to_owned(),
                None => info
                    .payload()
                    .downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_default(),
            };
            let at = info
                .location()
                .map(|place| format!(" at {}:{}", place.file(), place.line()))
                .unwrap_or_default();
            noted_panic(&format!("{message}{at}"));
            before(info);
        }));
    });
}

fn noted_panic(message: &str) {
    let thread = std::thread::current().id();
    // `try_lock` throughout: a panic inside one of these locks must not
    // deadlock in its own hook.
    let Ok(live) = LIVE.try_lock() else {
        return;
    };
    for inner in live.iter().filter_map(Weak::upgrade) {
        Session { inner }.note_panic(thread, message);
    }
}

impl Session {
    fn note_panic(&self, thread: ThreadId, message: &str) {
        let Ok(mut state) = self.inner.state.try_lock() else {
            return;
        };
        // The first panic is the cause; a second one is usually its echo.
        if state.ended || state.record.panicked.is_some() {
            return;
        }
        let plugin = state
            .flight
            .as_ref()
            .filter(|flight| flight.thread == thread)
            .map(|flight| flight.plugin.clone());
        let name = plugin
            .as_ref()
            .and_then(|plugin| state.record.on.get(plugin).cloned())
            .unwrap_or_default();
        state.record.panicked = Some(Panicked {
            plugin,
            name,
            message: message.chars().take(PANIC_WORDS).collect(),
        });
        drop(state);
        self.write();
    }

    fn check_hang(&self, now: Instant) {
        let mut state = self.inner.state();
        let SessionState { flight, record, .. } = &mut *state;
        let Some(flight) = flight else {
            return;
        };
        let waited = now.saturating_duration_since(flight.since);
        match flight.written {
            Some(last) if now.saturating_duration_since(last) < HANG_REWRITE => return,
            Some(_) => {}
            None if waited < HANG_AFTER => return,
            None => {
                HUNG_SESSIONS.fetch_add(1, Ordering::Relaxed);
            }
        }
        flight.written = Some(now);
        record.hung = Some(Hang {
            plugin: flight.plugin.clone(),
            name: record.on.get(&flight.plugin).cloned().unwrap_or_default(),
            seconds: waited.as_secs(),
        });
        drop(state);
        self.write();
    }
}

/// Start the shared watch on the first plugin answer. Opening Settings
/// with no plugins installed needs no thread or periodic wakeups.
fn watch() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("plugin-safe-mode".to_owned())
            .spawn(|| {
                loop {
                    std::thread::sleep(WATCH_EVERY);
                    look_for_hangs(Instant::now());
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the watch for hung plugin answers");
        }
    });
}

fn look_for_hangs(now: Instant) {
    let live: Vec<Arc<Inner>> = LIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for inner in live {
        Session { inner }.check_hang(now);
    }
}

impl Notice {
    /// The plugin a notice is from, when it names one: what the window is
    /// handling while it applies it.
    pub fn plugin(&self) -> Option<&str> {
        use crate::slots::Output;
        match self {
            Notice::UploadHeld { plugin, .. }
            | Notice::SignIn { plugin, .. }
            | Notice::SignInEnded { plugin }
            | Notice::Overlay { plugin, .. }
            | Notice::RecordingEnded { plugin }
            | Notice::Redecorate { plugin }
            | Notice::RedecorateMembers { plugin }
            | Notice::IdentityRefresh { plugin, .. }
            | Notice::Status { plugin, .. }
            | Notice::Command { plugin, .. }
            | Notice::Call { plugin, .. }
            | Notice::Consent { plugin, .. }
            | Notice::Powerful { plugin, .. }
            | Notice::AgentSent { plugin }
            | Notice::Identity { plugin, .. }
            | Notice::CodeBlock { plugin, .. }
            | Notice::LinkOffer { plugin, .. }
            | Notice::SwitcherRanked { plugin, .. }
            | Notice::WebPicture { plugin, .. }
            | Notice::WindowTitle { plugin, .. }
            | Notice::SlotsGone(plugin) => Some(plugin.as_str()),
            Notice::Slot(
                Output::SetSlot { plugin, .. }
                | Output::ClearSlot { plugin, .. }
                | Output::Decorate { plugin, .. }
                | Output::MemberBadge { plugin, .. }
                | Output::MarkPlace { plugin, .. }
                | Output::ClearPlaces { plugin, .. }
                | Output::Pref { plugin, .. }
                | Output::MarkRow { plugin, .. }
                | Output::ClearRows { plugin, .. },
            ) => Some(plugin.as_str()),
            _ => None,
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(plugins: &[(&str, &str)]) -> BTreeMap<String, String> {
        plugins
            .iter()
            .map(|(id, name)| ((*id).to_owned(), (*name).to_owned()))
            .collect()
    }

    fn change(plugin: &str, how: How) -> Change {
        Change {
            plugin: plugin.to_owned(),
            name: String::new(),
            how,
            at: 0,
        }
    }

    #[test]
    fn a_session_that_ends_cleanly_leaves_nothing() {
        let folder = tempfile::tempdir().expect("folder");
        let session = Session::begin(folder.path(), on(&[("a.one", "One")]));
        assert!(session.path().exists(), "written while a plugin is on");
        session.end();
        assert!(!session.path().exists());
        assert!(!session.path().with_extension("lock").exists());
        assert_eq!(previous(folder.path()), None, "nothing to report");
    }

    #[test]
    fn nothing_is_written_while_no_plugin_is_on() {
        let folder = tempfile::tempdir().expect("folder");
        let session = Session::begin(folder.path(), BTreeMap::new());
        assert!(
            !folder.path().join(SESSIONS).exists(),
            "no folder for nothing"
        );
        session.changed("a.one", "One", How::TurnedOn);
        session.set_on(on(&[("a.one", "One")]));
        assert!(session.path().exists(), "the first plugin on writes it");
        session.end();
    }

    #[test]
    fn a_session_still_running_is_not_reported() {
        let folder = tempfile::tempdir().expect("folder");
        let session = Session::begin(folder.path(), on(&[("a.one", "One")]));
        // Another process's view: copy the files under a stem that isn't
        // this process's own, and hold the copy's lock as that process would.
        let other = folder.path().join(SESSIONS).join("1-1.json");
        std::fs::copy(session.path(), &other).expect("copied");
        let held = File::create(other.with_extension("lock")).expect("lock");
        held.try_lock().expect("held");
        assert_eq!(previous(folder.path()), None, "its lock is held: running");
        assert!(other.exists(), "and its files stay");
        // On Unix a concurrent test can fork while we hold the lock. Release
        // it explicitly even if a child still has the descriptor until exec.
        #[cfg(unix)]
        held.unlock().expect("released");
        drop(held);
        let found = previous(folder.path()).expect("let go: it died");
        assert_eq!(found.on, on(&[("a.one", "One")]));
        assert!(!other.exists(), "read once, then gone");
        session.end();
    }

    #[test]
    fn an_unclean_exit_is_found_with_its_evidence() {
        let folder = tempfile::tempdir().expect("folder");
        let session = Session::begin(folder.path(), on(&[("a.one", "One"), ("b.two", "Two")]));
        session.changed("b.two", "Two", How::TurnedOn);
        // The process dies: its record stays and its lock is let go. Here the
        // session is only forgotten, so it is renamed as another process's.
        let dead = folder.path().join(SESSIONS).join("7-7.json");
        std::fs::copy(session.path(), &dead).expect("copied");
        let found = previous(folder.path()).expect("an unclean exit");
        let crash = found.blame().expect("plugins were on");
        assert_eq!(crash.plugin.as_deref(), Some("b.two"));
        assert_eq!(crash.why, Some(Why::TurnedOn));
        assert_eq!(crash.sentence(), "The last plugin you turned on was Two.");
        session.end();
    }

    #[test]
    fn blame_follows_the_strongest_evidence() {
        let mut record = Record {
            on: on(&[("a.one", "One"), ("b.two", "Two"), ("c.three", "Three")]),
            changed: vec![
                change("a.one", How::TurnedOn),
                change("c.three", How::Updated),
                // Turned on and off again: not on when it died.
                change("gone.plugin", How::TurnedOn),
            ],
            faulted: vec![Fault {
                plugin: "a.one".into(),
                name: String::new(),
            }],
            ..Record::default()
        };
        let crash = record.blame().expect("named");
        assert_eq!(
            crash.plugin.as_deref(),
            Some("c.three"),
            "the last change still on"
        );
        assert_eq!(crash.why, Some(Why::Updated));
        assert_eq!(crash.sentence(), "The last plugin you updated was Three.");

        record.panicked = Some(Panicked {
            plugin: Some("a.one".into()),
            ..Panicked::default()
        });
        let crash = record.blame().expect("named");
        assert_eq!(
            crash.plugin.as_deref(),
            Some("a.one"),
            "a panic beats a change"
        );
        assert_eq!(crash.why, Some(Why::Panicked));

        record.hung = Some(Hang {
            plugin: "b.two".into(),
            name: String::new(),
            seconds: 12,
        });
        let crash = record.blame().expect("named");
        assert_eq!(
            crash.plugin.as_deref(),
            Some("b.two"),
            "a hang beats everything"
        );
        assert_eq!(
            crash.sentence(),
            "It stopped responding for 12 s while it handled Two."
        );

        // A panic outside any plugin's answer names nobody by itself.
        let record = Record {
            on: on(&[("a.one", "One")]),
            panicked: Some(Panicked::default()),
            faulted: vec![Fault {
                plugin: "a.one".into(),
                name: String::new(),
            }],
            ..Record::default()
        };
        let crash = record.blame().expect("named");
        assert_eq!(
            crash.why,
            Some(Why::Faulted),
            "the helper's report is evidence"
        );
    }

    #[test]
    fn no_evidence_names_nobody_and_no_plugin_on_asks_nothing() {
        let record = Record {
            on: on(&[("a.one", "One"), ("b.two", "Two")]),
            // Turned on in that session, then off again.
            changed: vec![change("c.three", How::TurnedOn)],
            ..Record::default()
        };
        let crash = record.blame().expect("plugins were on");
        assert_eq!(crash.plugin, None, "nothing points at one");
        assert_eq!(crash.on, 2);
        assert_eq!(
            crash.sentence(),
            "2 plugins were on, and nothing points at one of them."
        );
        assert_eq!(Record::default().blame(), None, "no plugin on: not ours");
    }

    #[test]
    fn a_long_answer_is_written_down_as_a_hang_and_cleared_when_it_ends() {
        let folder = tempfile::tempdir().expect("folder");
        let session = Session::begin(folder.path(), on(&[("a.one", "One")]));
        {
            let _handling = session.handling("a.one");
            // An inner answer doesn't take over the one in flight.
            let _inner = session.handling("b.two");
            let other_folder = tempfile::tempdir().expect("second folder");
            let other = Session::begin(other_folder.path(), on(&[("b.two", "Two")]));
            let second = other.handling("b.two");
            let now = Instant::now() + HANG_AFTER + Duration::from_secs(1);
            session.check_hang(now);
            other.check_hang(now);
            assert!(other.record().hung.is_some());
            session.check_hang(now + HANG_REWRITE);
            drop(second);
            assert!(hung_now(), "the first session is still hung");
            let written: Record =
                serde_json::from_slice(&std::fs::read(session.path()).expect("written"))
                    .expect("a record");
            let hang = written.hung.expect("the hang is on disk");
            assert_eq!(hang.plugin, "a.one");
            assert_eq!(hang.name, "One");
            assert!(hang.seconds >= (HANG_AFTER + HANG_REWRITE).as_secs());
        }
        assert_eq!(session.record().hung, None, "it answered in the end");
        assert!(!hung_now());
        {
            let _handling = session.handling("a.one");
            session.check_hang(Instant::now() + Duration::from_secs(1));
        }
        assert_eq!(session.record().hung, None, "a quick answer is no hang");
        session.end();
    }

    #[test]
    fn a_panic_while_handling_a_plugin_names_it() {
        let folder = tempfile::tempdir().expect("folder");
        let session = Session::begin(folder.path(), on(&[("a.one", "One")]));
        {
            let _handling = session.handling("a.one");
            session.note_panic(std::thread::current().id(), "index out of bounds");
        }
        let panicked = session.record().panicked.expect("noted");
        assert_eq!(panicked.plugin.as_deref(), Some("a.one"));
        assert_eq!(panicked.name, "One");
        assert_eq!(
            session.record().blame().and_then(|crash| crash.why),
            Some(Why::Panicked)
        );
        session.end();
    }

    #[test]
    fn the_lock_keeps_what_safe_mode_remembers_beside_what_is_installed() {
        let folder = tempfile::tempdir().expect("folder");
        let store = Store::open(folder.path()).expect("store");
        // Nothing installed: nothing to write, and no file made for it.
        store.set_safe_mode(&Kept::default()).expect("nothing");
        assert!(!store.lock_path().exists());
        std::fs::create_dir_all(store.root()).expect("folder");
        std::fs::write(
            store.lock_path(),
            r#"{ "version": 1, "plugins": {
                "a.one": { "enabled": true, "rev": "x" },
                "b.two": { "enabled": false } } }"#,
        )
        .expect("a lock");
        let kept = Kept {
            crash: Some(Crash {
                plugin: Some("a.one".into()),
                why: Some(Why::Hung),
                ..Crash::default()
            }),
            all_off: Some(AllOff::with(None, ["a.one".to_owned()])),
        };
        store.set_safe_mode(&kept).expect("kept");
        assert_eq!(store.safe_mode(), kept);
        let lock = store.lock().expect("still a lock file");
        assert_eq!(lock.plugins.len(), 2, "what is installed survives");
        assert_eq!(
            store
                .hold_off(&["a.one".into(), "b.two".into(), "c.gone".into()])
                .expect("held"),
            vec!["a.one".to_owned()],
            "only what was on, and installed"
        );
        let lock = store.lock().expect("a lock");
        assert!(lock.plugins.values().all(|entry| !entry.enabled));
        assert!(
            lock.plugins.values().any(|entry| entry.rev == "x"),
            "the rest of its entry stays"
        );
        store.set_safe_mode(&Kept::default()).expect("cleared");
        let text = std::fs::read_to_string(store.lock_path()).expect("text");
        assert!(!text.contains(LOCK_KEY), "an empty field goes");
    }

    #[test]
    fn turning_all_off_twice_remembers_both_sets() {
        let first = AllOff::with(None, ["a.one".to_owned()]);
        let second = AllOff::with(Some(&first), ["b.two".to_owned()]);
        assert_eq!(second.plugins, vec!["a.one".to_owned(), "b.two".to_owned()]);
    }
}
