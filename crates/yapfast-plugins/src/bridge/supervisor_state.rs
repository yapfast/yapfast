use super::*;

impl Drop for Supervisor {
    /// Forgets the helper's process id: the task is what holds the process, so
    /// once this is dropped the process is ending, whether it was asked to or
    /// the task was aborted because nothing is enabled any more. The page would
    /// otherwise show a helper that isn't there.
    fn drop(&mut self) {
        self.shared.set_helper_pid(None);
    }
}

/// How much memory a process holds of its own, in bytes: its private
/// anonymous pages, resident (`RssAnon`) or swapped out (`VmSwap`) on Linux,
/// and its physical footprint on macOS, which is what Activity Monitor shows.
///
/// That is the figure `docs/measurements` reports for the helper. `VmRSS` also
/// counts the pages of the helper's own program and libraries that are mapped
/// in, 9 to 15 MiB, which the system can drop and read again at any time.
///
/// Linux reports it in `/proc/<pid>/status`; macOS reports it through
/// `proc_pid_rusage`. Elsewhere this doesn't read it, and the page says the
/// helper is running without a number.
pub(super) fn process_memory(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        own_memory(&status)
    }
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_int, c_void};

        // From <sys/resource.h>.
        #[allow(dead_code, reason = "every field gives the buffer its layout")]
        #[repr(C)]
        struct RusageInfoV0 {
            ri_uuid: [u8; 16],
            ri_user_time: u64,
            ri_system_time: u64,
            ri_pkg_idle_wkups: u64,
            ri_interrupt_wkups: u64,
            ri_pageins: u64,
            ri_wired_size: u64,
            ri_resident_size: u64,
            ri_phys_footprint: u64,
            ri_proc_start_abstime: u64,
            ri_proc_exit_abstime: u64,
        }

        // From <libproc.h>, in libSystem. The flavor asking for RusageInfoV0.
        const RUSAGE_INFO_V0: c_int = 0;

        unsafe extern "C" {
            fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;
        }

        let pid = c_int::try_from(pid).ok()?;
        let mut info = RusageInfoV0 {
            ri_uuid: [0; 16],
            ri_user_time: 0,
            ri_system_time: 0,
            ri_pkg_idle_wkups: 0,
            ri_interrupt_wkups: 0,
            ri_pageins: 0,
            ri_wired_size: 0,
            ri_resident_size: 0,
            ri_phys_footprint: 0,
            ri_proc_start_abstime: 0,
            ri_proc_exit_abstime: 0,
        };
        // SAFETY: `info` is a full v0 structure, which is a valid buffer for
        // the v0 flavor, and the call writes it or returns -1.
        let failed =
            unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V0, (&raw mut info).cast::<c_void>()) } != 0;
        if failed {
            return None;
        }
        Some(info.ri_phys_footprint)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// [`process_memory`] from a `/proc/<pid>/status`: `RssAnon` plus `VmSwap`,
/// with a kernel that has no swap line counting none.
#[cfg(any(target_os = "linux", test))]
fn own_memory(status: &str) -> Option<u64> {
    let kilobytes = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
    };
    let anonymous = kilobytes("RssAnon:")?;
    let swapped = kilobytes("VmSwap:").unwrap_or(0);
    Some((anonymous + swapped) * 1024)
}

/// Milliseconds since the Unix epoch, which is what a topic event carries.
pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// A fault's sentence, as a line in the plugin's own log: the row that says
/// "Suspended: kept crashing" has the why under it, and the detail's log keeps
/// it after the status has moved on.
pub(super) fn failure(reason: &str) -> LogRecord {
    LogRecord {
        level: LogLevel::Error,
        target: "yapfast".to_owned(),
        message: reason.to_owned(),
        at: now_ms(),
    }
}

/// Notes a failure in the plugin's log, through the registry's ring.
pub(super) fn note_failure(shared: &Shared, plugin: &PluginId, reason: &str) {
    shared.registry_mut().note_log(plugin, failure(reason));
}

/// A running supervisor task and the channel into it.
pub struct Supervisor {
    pub(super) commands: tokio::sync::mpsc::UnboundedSender<Request>,
    /// The half both threads read, to say the process is gone when this is.
    pub(super) shared: Arc<Shared>,
    /// Aborted when this value goes, which also drops the session and with it
    /// the helper's process. The application's runtime, which runs it, outlives
    /// the bridge.
    pub(super) task: Task,
}

impl Bridge {
    /// Hands a plugin what the person did with something it drew.
    ///
    /// The interface changed when the person clicked — a toggle took its value,
    /// a notice left the screen — so nothing here answers into it. The input
    /// goes to the plugin that declared the thing: a menu row names its plugin,
    /// a slot belongs to one, and a notice is the one that drew it.
    pub fn input(&mut self, input: &crate::Input) {
        let (plugin, event) = match input {
            crate::Input::Menu {
                plugin,
                action,
                target,
                emoji,
            } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::Menu {
                    action: action.clone(),
                    target: target.clone(),
                    // Where the person is: a plugin a menu row starts has
                    // heard of no room change yet.
                    room: self.shared.world.selected().map(|room| room.id),
                    emoji: emoji.as_deref().cloned(),
                },
            ),
            crate::Input::Widget {
                plugin,
                slot,
                id,
                value,
                subject,
            } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::Widget {
                    slot: slot.id().to_owned(),
                    id: id.clone(),
                    value: value.clone(),
                    subject: subject.clone(),
                },
            ),
            crate::Input::Dismissed { plugin, slot, .. } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::Dismissed {
                    slot: slot.id().to_owned(),
                },
            ),
            crate::Input::Keybind { plugin, action } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::Keybind {
                    action: action.clone(),
                },
            ),
            crate::Input::OverlayClick { plugin, id } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::OverlayClick { id: id.clone() },
            ),
            crate::Input::RowClick {
                plugin,
                room,
                click,
            } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::RowClick {
                    room: room.clone(),
                    click: click.clone(),
                },
            ),
            crate::Input::RowDrop { plugin, room, zone } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::RowDrop {
                    room: room.clone(),
                    zone: zone.clone(),
                },
            ),
            crate::Input::Tab { plugin, act } => (
                plugin.clone(),
                match act {
                    crate::TabAct::Select { id, bookmark } => {
                        yapfast_plugin_api::message::InputEvent::TabSelect {
                            id: id.clone(),
                            bookmark: *bookmark,
                        }
                    }
                    crate::TabAct::Close { id } => {
                        yapfast_plugin_api::message::InputEvent::TabClose { id: id.clone() }
                    }
                    crate::TabAct::Reorder { id, to } => {
                        yapfast_plugin_api::message::InputEvent::TabReorder {
                            id: id.clone(),
                            to: *to,
                        }
                    }
                    crate::TabAct::Add => yapfast_plugin_api::message::InputEvent::TabAdd {},
                },
            ),
            crate::Input::Column { plugin, kind, id } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::ColumnClick {
                    entry: kind.clone(),
                    id: id.clone(),
                },
            ),
            crate::Input::Clicked {
                plugin,
                notification,
                id,
                ..
            } => (
                plugin.clone(),
                yapfast_plugin_api::message::InputEvent::Clicked {
                    from: if *notification {
                        "notification"
                    } else {
                        "toast"
                    }
                    .to_owned(),
                    id: id.clone(),
                },
            ),
        };
        let Ok(plugin) = PluginId::parse(&plugin) else {
            // A slot drawn by something that isn't a plugin id can't be handed
            // to a plugin; the interface's own id and a plugin's never collide,
            // so this is a manifest that changed under a click.
            return;
        };
        // A keybind reaches only a plugin that declared it and the action:
        // a layout that kept a binding after the plugin changed is let go.
        if let crate::Input::Keybind { action, .. } = input
            && !self.shared.declares_keybind(&plugin, action)
        {
            tracing::debug!(%plugin, %action, "a keybind for an action the plugin doesn't declare");
            return;
        }
        // A row's click reaches only a plugin whose manifest takes that click.
        if let crate::Input::RowClick { click, .. } = input
            && self.shared.row_click_taker(click).as_ref() != Some(&plugin)
        {
            return;
        }
        // A row's drop, only a plugin whose manifest takes that drop.
        if let crate::Input::RowDrop { zone, .. } = input
            && self.shared.row_drag_taker(zone).as_ref() != Some(&plugin)
        {
            return;
        }
        // A row chosen, a widget used or a keybind pressed is the person
        // asking this plugin for something; a notice closed is not.
        if !matches!(input, crate::Input::Dismissed { .. }) {
            self.shared.gesture(&plugin);
        }
        self.send(Request::Input {
            plugin,
            input: event,
        });
    }

    /// Hands one event to the plugins subscribed to it.
    ///
    /// The event is serialized once, and only if someone wants it; the filters
    /// are applied here, so a plugin that asked for one room doesn't wake the
    /// helper for the others.
    pub fn observe(&mut self, event: EventEnvelope) {
        if self.shared.wanted.load(Ordering::Relaxed) & Subscriptions::bit(event.kind) == 0 {
            return;
        }
        let targets = self.shared.registry().subscribers(&event);
        if targets.is_empty() {
            return;
        }
        let Some(shared) = SharedEvent::new(event) else {
            return;
        };
        for plugin in targets {
            self.send(Request::Event {
                plugin,
                event: shared.clone(),
            });
        }
    }

    /// Turns a plugin on or off: the registry, the lock file, the helper's
    /// instances and the page all follow, without a restart.
    pub fn set_enabled(&mut self, plugin: &PluginId, enabled: bool) -> anyhow::Result<()> {
        let turning: Vec<PluginId> = {
            let mut registry = self.shared.registry_mut();
            let store = self.shared.store();
            registry.set_enabled(plugin, enabled, &store)?
        };
        self.shared.publish();
        if enabled {
            for id in &turning {
                self.shared.unsilence(id);
                self.shared.declare(id);
            }
            // The person is asking for it to work: a helper that gave up
            // deserves another try.
            self.shared.clear_off();
            self.send(Request::Activate {
                plugins: vec![plugin.clone()],
            });
        } else {
            // The plugins that needed it are off too, and the registry answered
            // with them first: stopping a dependency before the plugins that
            // use it is the order the person watching would name.
            for id in &turning {
                self.shared.declare(id);
            }
            // A plugin that is off has no helper to run its requests, and
            // nothing will ever answer the questions they are waiting on.
            for id in &turning {
                self.shared
                    .release_plugin(id, &format!("{id} was turned off"));
                self.shared.stop_serving(id);
                // And what it drew goes with it: a plugin that isn't running
                // shows nothing, so the interface is never left with a dead
                // tree.
                self.shared.announce(Notice::SlotsGone(id.clone()));
            }
            if self.enabled() {
                for id in &turning {
                    self.send(Request::Deactivate { plugin: id.clone() });
                }
            } else {
                // Nothing is left to run, so the process goes: that is what an idle
                // Yapfast is. Asking rather than dropping the task lets the helper
                // write what the plugin saved on its way out, which the runtime
                // waits for rather than this thread.
                self.close_soon();
            }
        }
        for id in &turning {
            self.announce(id);
        }
        Ok(())
    }

    /// Only publish a preference after it is durable. No registry lock is
    /// held while writing. A concurrent reload uses the new graph on apply.
    pub fn edit_hook(&mut self, edit: crate::registry::HookEdit) -> anyhow::Result<()> {
        let Some(next) = self.shared.registry().edited_hooks(edit)? else {
            return Ok(());
        };
        let root = self.shared.store().root().to_owned();
        next.save(&root)?;
        self.shared.registry_mut().apply_hooks(next);
        Ok(())
    }

    /// Changes where a plugin runs (`scopes.rs`), and writes it down in
    /// `scopes.json` at once. The rows on screen are asked about again, so
    /// what it draws where it is on now comes; taking away what it drew where
    /// it is off now is the application's, which holds the slots. True when
    /// it changed; one that couldn't be written down still applies.
    pub fn set_scope(
        &mut self,
        plugin: &PluginId,
        scope: crate::scopes::Scope,
    ) -> anyhow::Result<bool> {
        let changed = self.shared.registry_mut().set_scope(plugin, scope);
        if !changed {
            return Ok(false);
        }
        self.decorate_asked.clear();
        let root = self.shared.store().root().to_owned();
        self.shared.registry().scopes().save(&root)?;
        Ok(true)
    }

    /// Where a plugin runs.
    pub fn scope(&self, plugin: &PluginId) -> crate::scopes::Scope {
        self.shared.registry().scopes().of(plugin)
    }

    /// Whether a plugin runs in `place`.
    pub fn runs_in(&self, plugin: &PluginId, place: &crate::scopes::Place) -> bool {
        self.shared.registry().scopes().allows(plugin, place)
    }

    /// The plugins the person turned off in `place`.
    pub fn off_in(&self, place: &crate::scopes::Place) -> Vec<PluginId> {
        self.shared.registry().scopes().off_in(place)
    }

    /// Counts one Discord request made for a plugin, and answers the warning
    /// to show when it came close to a limit, reached it or went over.
    pub fn note_rate(
        &self,
        plugin: &PluginId,
        note: &crate::rates::Note,
    ) -> Option<crate::rates::Warning> {
        self.shared
            .rates
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .note(plugin, note, Instant::now())
    }

    /// A number that moves whenever any plugin's scope does.
    pub fn scope_changes(&self) -> u64 {
        self.shared.registry().scopes().changes()
    }

    /// Records that the person answered about `host`, and lets go the requests
    /// that were waiting on that answer.
    ///
    /// The answer itself is kept by the gate's grants, which the application
    /// writes before calling this; what is left is the requests: each is made
    /// again, and this time the gate finds an answer instead of a question.
    pub fn answer_consent(&self, plugin: &PluginId, host: &HostPattern, allow: bool) -> usize {
        let answered = if allow {
            Answered::Allowed
        } else {
            Answered::Denied(format!("you refused {host} for {plugin}"))
        };
        self.shared.answer_held(plugin, &host.to_string(), answered)
    }

    /// Refuses the requests waiting about a host whose grant was taken back.
    pub fn refuse_host(&self, plugin: &PluginId, host: &HostPattern) -> usize {
        let reason = format!("you took back the grant for {host}");
        self.shared
            .answer_held(plugin, &host.to_string(), Answered::Denied(reason))
    }

    /// Runs a command a person typed, through the plugin that declares it.
    ///
    /// The answer comes back as a `CommandDone` frame, which the application
    /// shows; a command that doesn't answer within two seconds is reported as
    /// failed rather than left hanging.
    pub fn run_command(&mut self, plugin: &PluginId, invocation: CommandInvocation) {
        // The person typed this plugin's command, which is the gesture what
        // it sends in answer stands behind.
        self.shared.gesture(plugin);
        self.send(Request::Command {
            plugin: plugin.clone(),
            invocation,
        });
    }

    /// Drops the plugins' instances now, keeping the process.
    ///
    /// The idle clock and the memory budget belong to the helper, which knows
    /// when an instance has been quiet; this is for a reason it can't know, such
    /// as the window going to the tray, where the person isn't looking and the
    /// memory should go back anyway.
    pub fn evict(&mut self) {
        let plugins: Vec<PluginId> = self
            .shared
            .statuses()
            .into_iter()
            .filter(|(_, status)| matches!(status, PluginStatus::Active))
            .map(|(plugin, _)| plugin)
            .collect();
        if !plugins.is_empty() {
            self.send(Request::Evict { plugins });
        }
    }

    /// What the person allows the helper: its whole memory budget and how long
    /// an instance may sit without a call before it is evicted.
    pub fn limits(&self) -> limits::Limits {
        self.shared.limits()
    }

    /// Applies what the person allows the helper, as [`Self::limits`] reports it
    /// from now on.
    ///
    /// The pair is snapped to the offered steps, written to `budget.json` so it
    /// is still there next time, kept here even when the write failed so the
    /// choice applies now, and sent to a helper that is already running. A
    /// helper that starts later is told the same pair right after its `Ready`,
    /// so nothing is lost by the gate on the send: with no helper running there
    /// is nothing to tell, and moving a picker must not start a process.
    ///
    /// An error is the write's, returned after everything else has been done:
    /// the choice applies now but was not remembered, which is the caller's to
    /// say.
    pub fn set_limits(&mut self, chosen: limits::Limits) -> anyhow::Result<()> {
        let chosen = chosen.snapped();
        let root = self.shared.store().root().to_owned();
        let saved = crate::budget::save(&root, chosen);
        self.shared.set_limits(chosen);
        if self.shared.helper_pid().is_some() {
            self.send(Request::Limits {
                memory_mib: chosen.memory_mib,
                idle_minutes: chosen.idle_minutes,
            });
        }
        saved
    }

    /// Every plugin's state, for the page that lists them.
    pub fn statuses(&self) -> Vec<(PluginId, PluginStatus)> {
        self.shared.statuses()
    }

    /// One plugin's name as its manifest writes it, which is what the interface
    /// shows where an id would be a machine's word for it.
    pub fn name(&self, plugin: &PluginId) -> Option<String> {
        self.shared
            .registry()
            .entry(plugin)
            .map(|entry| entry.manifest.name.clone())
    }

    /// What both threads of the plugin system read, which the pages' views are
    /// built from.
    pub(crate) fn shared(&self) -> &Shared {
        &self.shared
    }
}

/// What paces a plugin's overlay: the window's frame clock hands it a frame,
/// and it goes to the plugin as an input unless the one before is still
/// unanswered, so a plugin slower than its pace is given frames at its own
/// pace instead of a queue of them. Cheap to clone and to call from the
/// window's thread: a send on a channel, and nothing waits.
#[derive(Clone)]
pub struct OverlayTicker {
    commands: tokio::sync::mpsc::UnboundedSender<Request>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for OverlayTicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OverlayTicker")
    }
}

/// How long a frame may go unanswered before the next is sent anyway.
const FRAME_ANSWER: Duration = Duration::from_secs(1);

impl OverlayTicker {
    /// Hands `plugin` its next frame: `pointer` where the pointer is over the
    /// window, and the window's size.
    pub fn frame(&self, plugin: &str, at_ms: u64, pointer: Option<(i32, i32)>, size: (u32, u32)) {
        let Ok(plugin) = PluginId::parse(plugin) else {
            return;
        };
        {
            let mut waiting = self.shared.overlay_waiting();
            if waiting
                .get(&plugin)
                .is_some_and(|sent| sent.elapsed() < FRAME_ANSWER)
            {
                return;
            }
            waiting.insert(plugin.clone(), Instant::now());
        }
        let _ = self.commands.send(Request::Input {
            plugin,
            input: yapfast_plugin_api::message::InputEvent::OverlayFrame {
                at_ms,
                pointer,
                width: size.0,
                height: size.1,
            },
        });
    }
}

impl Bridge {
    /// The ticker the window paces plugins' overlays with, once the plugin
    /// system runs.
    pub fn overlay_ticker(&mut self) -> Option<OverlayTicker> {
        let shared = Arc::clone(&self.shared);
        let commands = self.supervisor()?.commands.clone();
        Some(OverlayTicker { commands, shared })
    }
}

/// What a recording made away from the window answers through: the plugin's
/// call, the file kept for it to read and send, and the red bar going. Cheap
/// to clone, and nothing it does waits.
#[derive(Clone)]
pub struct Answerer {
    commands: tokio::sync::mpsc::UnboundedSender<Request>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Answerer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Answerer")
    }
}

impl Answerer {
    /// Answers one of `plugin`'s calls.
    pub fn answer(&self, plugin: &PluginId, call: u64, answer: HostReturn) {
        let _ = self.commands.send(Request::CallAnswer {
            plugin: plugin.clone(),
            call,
            answer,
        });
    }

    /// Keeps a finished recording for `plugin`: `microphone.read` reads it,
    /// and with `voice` (its length and waveform) `messages.voice` sends it.
    /// The number it is kept under.
    pub fn keep_recording(
        &self,
        plugin: &PluginId,
        path: std::path::PathBuf,
        bytes: u64,
        voice: Option<(u64, String)>,
    ) -> u64 {
        self.shared.keep_recording(plugin, path, bytes, voice)
    }

    /// Says a plugin's recording ended, so the window takes its bar away.
    pub fn recording_ended(&self, plugin: &PluginId) {
        self.shared.announce(Notice::RecordingEnded {
            plugin: plugin.clone(),
        });
    }
}

impl Bridge {
    /// What a recording answers through, once the plugin system runs.
    pub fn answerer(&mut self) -> Option<Answerer> {
        let shared = Arc::clone(&self.shared);
        let commands = self.supervisor()?.commands.clone();
        Some(Answerer { commands, shared })
    }
}

#[cfg(test)]
mod own_memory_tests {
    use super::own_memory;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    use super::process_memory;

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn a_live_process_has_its_memory_read() {
        let bytes = process_memory(std::process::id()).expect("this process's memory");
        assert!(bytes > 0);
    }

    #[test]
    fn the_helpers_memory_is_its_anonymous_pages_and_its_swap() {
        let status = "Name:\tyapfast-plugins\nVmRSS:\t   21504 kB\nRssAnon:\t   10752 kB\nRssFile:\t   10752 kB\nVmSwap:\t     256 kB\n";
        assert_eq!(own_memory(status), Some((10752 + 256) * 1024));
    }

    #[test]
    fn a_status_without_swap_counts_none() {
        assert_eq!(own_memory("RssAnon:\t 2048 kB\n"), Some(2048 * 1024));
        assert_eq!(own_memory("VmRSS:\t 2048 kB\n"), None);
    }
}
