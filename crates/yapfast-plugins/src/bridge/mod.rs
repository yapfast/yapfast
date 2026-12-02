//! The bridge to the helper: the run loop's task, the frames, and the answers.
//!
//! One Tokio task owns the conversation with the helper process. The
//! application's calls become [`Command`]s into that task; the helper's frames
//! become [`Notice`]s back through the closure the bridge was opened with, which
//! the application turns into an event.
//! A guest's host call arrives as a frame and is answered here, where the token,
//! the storage, the settings, the timer table and the network gate are: none of
//! those ever enter the helper.
//!
//! Three properties shape the code here. An event that no enabled plugin
//! subscribed to must cost one load of an atomic counter and nothing else, so the
//! subscriptions are a bitmask in [`crate::registry`] and are checked
//! before anything is locked or serialized. A hook is on the path a person waits
//! on, so a chain has the budget the contract gives it and fails open. And the
//! task never blocks: the pipes are read and written by threads of their own,
//! because a helper that stops reading would otherwise stall the timers that
//! exist to notice it.
//!
//! The implementation is split by what a reader is looking for rather than by
//! type: [`mod@supervisor_queries`] answers what the application asks before it
//! draws, [`mod@supervisor_hooks`] carries a hook to the guest, the `session_*`
//! modules are one plugin instance's life through the helper, and `types_*` hold
//! the shapes they pass to each other. Each file is small enough to read in one
//! pass, which is the only reason the split exists.

use crate::bridge::messages::{AppCall, Notice, PreSend};
use crate::bridge::tasks::{Spawn, Task};
use crate::bridge::world::World;
use crate::registry::{Registry, Subscriptions};
use crate::settings;
use crate::slots::{self, Slot};
use crate::spawn::{self, Helper, Restarts};
use crate::store::{Module, Store};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};
use yapfast_plugin_api::call::{
    self, AddEmoji, AddSticker, ClearSlot, CommandInvocation, CommandOutcome, CopyText,
    DraftRequest, EditMessage, HostCall, HostReturn, HttpRequest, InsertText, Line, LoadSound,
    LoadedSound, MediaGet, MessageGet, MessageHistory, MessageRef, NotifySend, OpenDialog, OpenUrl,
    PauseInvites, PeopleGet, PeopleMember, PlaySound, PluginCall, PluginSubscribe, ReactMessage,
    RoomGet, RoomsList, SaveFile, SendMessage, SetActivity, SetCustomStatus, SetMute, SetSlot,
    SetStatus, SettingsNews, SlotDrawn, Speak, StorageGet, StorageList, StorageSet, TimerCancel,
    TimerRequest,
};
use yapfast_plugin_api::capability::{Capability, HostPattern};
use yapfast_plugin_api::event::{EventEnvelope, EventKind, TopicEvent};
use yapfast_plugin_api::frame::{self, Frame, FrameKind};
use yapfast_plugin_api::hook::{
    AttachmentPending, Draft, HookKind, HookOutcome, HookRequest, HookSubject, LinkPending,
    SwitcherPending, TypingPending,
};
use yapfast_plugin_api::limits;
use yapfast_plugin_api::manifest::{CommandDecl, PartDecl};
use yapfast_plugin_api::message::{
    Activation, Fault, FromHelper, LogLevel, LogRecord, PluginStatus, ToHelper,
};
use yapfast_plugin_api::{API_VERSION, PluginId};

pub mod messages;
pub mod more_calls;
pub mod tasks;
pub mod world;

mod caps;
mod consts;
pub(crate) mod decorate_cache;
mod helpers;

mod painting;
mod session_activation;
mod session_answer;
mod session_calls;
mod session_commands;
mod session_decorate;
mod session_dev;
mod session_drain;
mod session_events;
mod session_fetch;
mod session_frame;
mod session_graph;
mod session_hooks;
mod session_lifecycle;
pub use session_lifecycle::sandbox_check_text;
mod session_more;
pub(in crate::bridge) mod session_oauth;
mod session_powerful;
mod session_slots;
mod session_socket;
mod session_swap;
mod session_timers;
mod shared;
mod shared_events;
mod shared_held;
pub mod supervisor_account;
mod supervisor_decorate;
mod supervisor_dev;
mod supervisor_hooks;
mod supervisor_install;
mod supervisor_more;
pub mod supervisor_powerful;
mod supervisor_queries;
mod supervisor_run;
mod supervisor_start;
mod supervisor_state;
mod supervisor_teardown;
mod types_dev;
mod types_request;
mod types_session;
#[allow(unused_imports)] // the prelude the files beside this one share
use caps::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use consts::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use helpers::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use painting::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_activation::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_answer::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_calls::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_commands::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_decorate::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_dev::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_drain::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_events::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_fetch::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_frame::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_graph::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_hooks::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_lifecycle::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_slots::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_socket::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_swap::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use session_timers::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use shared::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use shared_events::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use shared_held::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_decorate::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_dev::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_hooks::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_install::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_queries::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_run::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_start::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_state::*;
pub use supervisor_state::{Answerer, OverlayTicker};
#[allow(unused_imports)] // the prelude the files beside this one share
use supervisor_teardown::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use types_dev::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use types_request::*;
#[allow(unused_imports)] // the prelude the files beside this one share
use types_session::*;

#[cfg(test)]
mod tests;

/// What the bridge needs from the application, which the plugin system can't
/// give itself: the threads the work that takes seconds runs on, and where the
/// helper's own words go.
pub struct Host {
    /// The application's background runtime, asked for work rather than owned
    /// here: a fetch, a catalog read and the supervisor all run on it.
    pub tasks: Arc<dyn Spawn>,
    /// The helper's standard error, which is the application's log: a helper
    /// that fails before its pipe is up still says why somewhere a person can
    /// read it. A function rather than a pipe, because each start needs one.
    pub stderr: fn() -> spawn::Stderr,
}

/// The parent's half of the plugin system.
pub struct Bridge {
    pub(super) data_dir: PathBuf,
    /// The application's runtime and log, given once when the bridge opens.
    pub(super) host: Host,
    /// The tasks that runtime holds, capped: a task cancelled by being dropped
    /// would report nothing, so they are kept until they end.
    pub(super) fetches: Vec<Task>,
    pub(super) shared: Arc<Shared>,
    /// The running supervisor, or nothing when the helper isn't needed.
    pub(super) supervisor: Option<Supervisor>,
    /// A helper on its way out, which the next supervisor waits for before it
    /// starts another: stopping one waits up to [`CLOSE_WAIT`] for its plugins
    /// to save, and that wait is the runtime's, never the window's.
    pub(super) closing: Option<Task>,
    /// What Settings → Plugins read from disk, kept between its draws.
    pub(super) page_cache: Mutex<crate::view::DiskCache>,
    /// Bumped for each send held for a hook chain: the composer's spinner and
    /// the answer that replaces it pair on this number.
    pub(super) next_send: u64,
    /// When each (plugin, row) was last asked what it draws, by a hash of the
    /// question: see [`DECORATE_AGAIN_AFTER`].
    pub(super) decorate_asked: std::collections::HashMap<u64, Instant>,
    /// How many times each plugin said its decorations changed
    /// (`ui.redecorate`): part of its questions' hash, so one plugin asking
    /// again costs the other plugins' rows nothing.
    pub(super) decorate_generation: std::collections::HashMap<PluginId, u64>,
    /// The folders development plugins were loaded from, by plugin: where
    /// their own pictures are read until the store keeps a package's files.
    pub(super) dev_folders: BTreeMap<PluginId, PathBuf>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// What the helper process is doing, for the page that says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelperState {
    /// No process: nothing has asked for one, or what did has gone quiet.
    Stopped,
    /// Its resident memory in bytes, where this system can tell it.
    Running { memory: Option<u64> },
    /// The binary isn't beside Yapfast's, so nothing can start.
    Missing,
    /// It crashed three times in a minute, so plugins stay off until Yapfast
    /// starts again.
    Crashed,
}
