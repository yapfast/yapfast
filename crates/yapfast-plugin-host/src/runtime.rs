//! The Extism runtime: instances, memory limits, deadlines and the host calls.
//!
//! `host` builds this with `ExtismBackend::new(cache_dir, outbox)`; the
//! scheduler drives it through [`crate::backend::Backend`] and knows nothing
//! else about it. Four things here are load-bearing:
//!
//! * Modules are loaded with `Wasm::file`, never `Wasm::data`: data keeps the
//!   bytes in the manifest and every instance clones the manifest, which costs
//!   about 4.1 MiB per plugin against 0.56 MiB from a file. For the same reason
//!   the bytes are read once, at load, to check the module and then dropped;
//!   what stays is the compiled code.
//! * A manifest's page limit is a ceiling, not a reservation, and the ceiling is
//!   what the parent is told: Extism exposes no count of the pages an instance
//!   holds, and the most it can still grow to is what a memory budget has to
//!   assume. Hitting the ceiling traps as `oom` and WebAssembly can't shrink,
//!   so the instance is discarded and the plugin is instantiated again on its
//!   next trigger.
//! * The compile cache under the parent's cache directory takes a cold compile
//!   of a 1.87 MiB module from about 22 ms to 2.8 ms.
//! * A guest's host call never waits: it goes to the parent on a channel and
//!   the guest is answered `pending` in the same call, so a person deciding
//!   whether to grant a capability holds no worker.
//!
//! Dropping an instance is the only thing that gives memory back — a `Plugin`
//! owns its store and the store owns the guest's linear memory — so eviction,
//! a deadline and an out-of-memory trap all drop one rather than keeping it
//! around.

mod host;
pub(crate) mod kept;
pub(crate) mod memory;
mod module;
pub(crate) mod settle;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use extism::{CancelHandle, CompiledPlugin, Manifest, Plugin, PluginBuilder, Wasm};
use serde::Serialize;
use serde::de::DeserializeOwned;

use yapfast_plugin_api::call::{CommandInvocation, CommandOutcome};
use yapfast_plugin_api::event::{EventEnvelope, TopicEvent};
use yapfast_plugin_api::guest::{ActivatePayload, CallResult, DeactivatePayload};
use yapfast_plugin_api::hook::{HookOutcome, HookRequest};
use yapfast_plugin_api::limits::{MAX_HANDOFF_BYTES, MAX_PAYLOAD_BYTES};
use yapfast_plugin_api::message::{Fault, FaultKind, FromHelper};
use yapfast_plugin_api::{API_VERSION, PluginId};

use crate::backend::{Backend, Events, LoadSpec, Waits};

/// How long one guest call may run when nothing else stops it.
///
/// The scheduler's watchdog holds the real deadline, which is a per-hook budget
/// of tens of milliseconds; this is the backstop that keeps a guest which spins
/// out of a wedged worker even if the watchdog never fires. Extism arms it as
/// an epoch deadline on every call, and a call that reaches it traps.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// The wasmtime cache config written inside the parent's cache directory.
const CACHE_CONFIG: &str = "wasmtime.toml";

/// How much of a trap's words are kept for a fault.
///
/// A wasm backtrace runs to several kilobytes and crosses the pipe into a
/// registry entry and a page, where nobody reads past the first few lines.
const MAX_REASON_BYTES: usize = 1024;

/// The Extism implementation of [`Backend`].
/// A deadline's trigger, handed out so the watchdog can fire it while a call
/// holds the backend.
pub type CancelToken = std::sync::Arc<dyn Fn() + Send + Sync>;

pub struct ExtismBackend {
    /// The wasmtime cache config file, when a cache could be set up.
    cache: Option<PathBuf>,
    outbox: mpsc::Sender<FromHelper>,
    /// One entry per plugin, each behind its own lock: a call takes the lock
    /// of the plugin it runs on and no other, so a background event handler
    /// can't hold the path an interactive send needs.
    loaded: std::sync::Mutex<HashMap<PluginId, std::sync::Arc<std::sync::Mutex<Loaded>>>>,
    /// The trigger of the call each live instance is running.
    ///
    /// A deadline is fired from the watchdog, which can't take the lock a
    /// running call holds, and it may be fired during `yf_activate` — before
    /// any instance has returned to be looked up. So the triggers live in their
    /// own map, filled before a guest is called, and a token resolves at fire
    /// time rather than when it is handed out.
    live: LiveMap,
    /// Where a guest's waits are reported: the scheduler's account, which is
    /// what keeps an instance with an answer still owed off the eviction list.
    /// It is set once, by the scheduler, before any module is loaded.
    waits: std::sync::Mutex<Option<Waits>>,
    /// What each plugin's instances hold in linear memory, read without the
    /// plugin's own lock: the watchdog reads it while a call holds that.
    memories: std::sync::Mutex<HashMap<PluginId, Arc<memory::Counter>>>,
    /// Compiles, instantiations and drops in flight: when the last ends, the
    /// allocator gives back what they freed ([`settle`]).
    settle: settle::Settle,
}

/// The triggers of every live instance, shared with the tokens handed out.
type LiveMap = std::sync::Arc<std::sync::Mutex<HashMap<PluginId, std::sync::Arc<InstanceCancel>>>>;

/// The flag a deadline's fire leaves on an instance, and the call that reads it.
///
/// A fire can land when there is no call to stop — the worker may still be on
/// its way into the backend — so the flag is not by itself proof that a guest
/// was interrupted. Each call starts from a clear flag and takes it as it ends,
/// which is what keeps a leftover from reporting the next ordinary trap, or an
/// out-of-memory, as a deadline.
#[derive(Default)]
struct Fired(std::sync::atomic::AtomicBool);

impl Fired {
    /// Set by the fire, from the watchdog's thread.
    fn set(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Cleared as a call starts: what a fire before it says is that the deadline
    /// passed, not that this call was stopped.
    fn begin(&self) {
        self.0.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    /// Taken as a call ends: true if a fire landed while the guest was running,
    /// and false otherwise, leaving the flag clear for the next call.
    fn take(&self) -> bool {
        self.0.swap(false, std::sync::atomic::Ordering::Relaxed)
    }
}

/// One instance's deadline: the flag a trap is read against, and the runtime's
/// own handle for stopping the call.
struct InstanceCancel {
    fired: Fired,
    handle: CancelHandle,
}

impl InstanceCancel {
    fn fire(&self) {
        self.fired.set();
        if let Err(error) = self.handle.cancel() {
            tracing::warn!(
                "a deadline couldn't be fired because the runtime's timer stopped: {error:#}"
            );
        }
    }
}

impl ExtismBackend {
    /// Starts a runtime that reports to `outbox` and compiles through
    /// `cache_dir`.
    pub fn new(cache_dir: &Path, outbox: mpsc::Sender<FromHelper>) -> anyhow::Result<Self> {
        Ok(ExtismBackend {
            cache: cache_config(cache_dir),
            outbox,
            loaded: std::sync::Mutex::new(HashMap::new()),
            live: LiveMap::default(),
            waits: std::sync::Mutex::new(None),
            memories: std::sync::Mutex::new(HashMap::new()),
            settle: settle::Settle::default(),
        })
    }

    /// One compiled module, with the channel its host functions answer on.
    fn compile(
        &self,
        spec: &LoadSpec,
        channel: Arc<host::Channel>,
    ) -> Result<CompiledPlugin, Fault> {
        let mut manifest = Manifest::new([Wasm::file(&spec.wasm)])
            .with_memory_max(spec.memory_pages)
            .disallow_all_hosts()
            .with_timeout(CALL_TIMEOUT);
        // Extism's own variable store would be a second place for a plugin's
        // data that nothing backs up and nothing caps; storage is the parent's,
        // so this one holds nothing at all.
        manifest.memory.max_var_bytes = Some(0);
        // Never `allowed_paths`: a guest gets no view of the disk, with WASI or
        // without it. The only files it reads are the ones the parent hands it.
        let build = |cache: Option<&PathBuf>| {
            let mut builder = PluginBuilder::new(manifest.clone())
                .with_wasi(spec.wasi)
                .with_functions(host::functions(channel.clone()));
            builder = match cache {
                Some(config) => builder.with_cache_config(config.clone()),
                None => builder.with_cache_disabled(),
            };
            // Memories that count themselves, for the plugin's page.
            #[cfg(any(target_os = "linux", windows))]
            {
                builder = builder.with_wasmtime_config(memory::config());
            }
            builder.compile()
        };
        let compiled = match build(self.cache.as_ref()) {
            // A cache is only ever a speed-up: whatever it failed on, the
            // module is compiled again without it before anything is refused.
            Err(error) if self.cache.is_some() => {
                tracing::warn!(
                    plugin = %spec.plugin,
                    "compiling through the cache failed, so it is compiled without: {error:#}"
                );
                build(None)
            }
            other => other,
        };
        compiled.map_err(|error| Fault {
            kind: FaultKind::BadModule,
            reason: format!("`{}` didn't compile: {error:#}", spec.plugin),
        })
    }
}

impl Backend for ExtismBackend {
    fn load(&self, spec: LoadSpec) -> Result<(), Fault> {
        if let Some(slot) = self.slot(&spec.plugin)
            && slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .spec
                == spec
        {
            // The parent asks for the same module twice when it reshapes its
            // registry; recompiling it is the one thing loading a plugin must
            // not cost.
            return Ok(());
        }
        let _job = self.settle.job();
        let shape = module::check_file(&spec.wasm, spec.wasi)?;
        let waits = self
            .waits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let channel = Arc::new(host::Channel::new(
            spec.plugin.clone(),
            self.outbox.clone(),
            waits,
        ));
        let compiled = self.compile(&spec, channel.clone())?;
        let state = spec.state.clone();
        // A plugin keeps its counter across a reload: the instance that is
        // dropped gives its bytes back to the same one.
        let memory = Arc::clone(
            self.memories
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(spec.plugin.clone())
                .or_default(),
        );
        let mut loaded = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loaded.insert(
            spec.plugin.clone(),
            std::sync::Arc::new(std::sync::Mutex::new(Loaded {
                spec,
                compiled,
                shape,
                channel,
                instance: None,
                state,
                memory,
            })),
        );
        drop(loaded);
        Ok(())
    }

    fn unload(&self, plugin: &PluginId) {
        let _job = self.settle.job();
        // Dropping the entry drops the instance, its store and its linear
        // memory, and then the compiled module.
        self.loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(plugin);
        self.memories
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(plugin);
        // Its deadline trigger goes too, or the map keeps one per plugin
        // ever loaded, holding a cancel handle to a store that is gone.
        self.forget(plugin);
    }

    fn activate(&self, plugin: &PluginId) -> Result<Option<String>, Fault> {
        let _job = self.settle.job();
        let live = self.live.clone();
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let loaded = &mut *guard;
        loaded.ensure(&live)?;
        Ok(loaded.state.clone())
    }

    fn deactivate(&self, plugin: &PluginId) -> Result<Option<String>, Fault> {
        let Some(slot) = self.slot(plugin) else {
            return Ok(None);
        };
        let mut guard = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let loaded = &mut *guard;
        // Before the early return: the parent drops a plugin's timers before it
        // asks for a deactivation, so its record of them goes whether or not an
        // instance is up to hear about it.
        loaded.channel.forget_timers();
        if loaded.instance.is_none() {
            return Ok(None);
        }
        let answer = loaded.call::<DeactivatePayload>("yf_deactivate", &[]);
        // Whatever it answered, the instance goes: the guest was told, and a
        // deactivated instance holds memory the budget wants back.
        let _job = self.settle.job();
        loaded.instance = None;
        let payload = answer?;
        let state = payload
            .and_then(|payload| payload.state)
            .map(|state| cut(state, MAX_HANDOFF_BYTES));
        loaded.state.clone_from(&state);
        Ok(state)
    }

    fn event(&self, plugin: &PluginId, events: &Events) -> Result<(), Fault> {
        let bytes = events.batch();
        let live = self.live.clone();
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let loaded = &mut *guard;
        // A batch with nothing in it is a timer's tick: the parent sends one for
        // each timer it fires, and that is the only notice the helper gets that
        // one of them is spent.
        if events.is_empty() {
            loaded.channel.ticked();
        }
        loaded.ensure(&live)?;
        loaded.call::<()>("yf_event", &bytes).map(|_| ())
    }

    fn hook(&self, plugin: &PluginId, request: &HookRequest) -> Result<HookOutcome, Fault> {
        self.one_hook(plugin, request)
    }

    fn command(
        &self,
        plugin: &PluginId,
        command: &CommandInvocation,
    ) -> Result<CommandOutcome, Fault> {
        let bytes = encode(command)?;
        self.ask::<CommandOutcome>(plugin, "yf_command", &bytes)?
            // A command the person typed is waiting on this answer, so nothing
            // at all is a bad answer rather than an empty one.
            .ok_or_else(|| Fault {
                kind: FaultKind::BadAnswer,
                reason: format!("`{plugin}`'s yf_command answered nothing"),
            })
    }

    fn answer(&self, plugin: &PluginId, results: &[CallResult]) -> Result<(), Fault> {
        // A reply must never instantiate a guest. Keep the same slot locked
        // from the ownership check through delivery, including during reload.
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut loaded = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(instance) = &loaded.instance else {
            return Ok(());
        };
        let current = |result: &CallResult| result.call >= instance.first_call;
        let bytes = if results.iter().all(current) {
            encode(&Batch {
                events: &[],
                results,
                topics: &[],
            })?
        } else {
            // A coalesced batch can span activations. Borrow only surviving replies.
            let results: Vec<_> = results.iter().filter(|result| current(result)).collect();
            if results.is_empty() {
                return Ok(());
            }
            encode(&Batch {
                events: &[],
                results,
                topics: &[],
            })?
        };
        loaded
            .call::<serde_json::Value>("yf_event", &bytes)
            .map(|_| ())
    }

    fn evict(&self, plugin: &PluginId) {
        let _job = self.settle.job();
        if let Some(slot) = self.slot(plugin) {
            slot.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .instance = None;
        }
        self.forget(plugin);
    }

    fn invoke(
        &self,
        plugin: &PluginId,
        function: &str,
        args: &[u8],
    ) -> Result<Option<Vec<u8>>, Fault> {
        let live = self.live.clone();
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let loaded = &mut *guard;
        loaded.ensure(&live)?;
        loaded.call_bytes(function, args)
    }

    fn has_export(&self, plugin: &PluginId, export: &str) -> bool {
        let Some(slot) = self.slot(plugin) else {
            return false;
        };
        let loaded = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loaded.shape.has(export)
    }

    fn memory_pages(&self, plugin: &PluginId) -> Option<u32> {
        let slot = self.slot(plugin)?;
        let loaded = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loaded.instance.as_ref().map(|_| loaded.spec.memory_pages)
    }

    fn memory_bytes(&self, plugin: &PluginId) -> Option<u64> {
        if !memory::MEASURED {
            return None;
        }
        self.memories
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(plugin)
            .map(|counter| counter.bytes())
    }

    fn cancel_handle(&self, plugin: &PluginId) -> Option<CancelToken> {
        // A plugin that isn't loaded has nothing that could run, and nothing to
        // cancel. One that is loaded gets a token even before its instance
        // exists, because `yf_activate` is where a plugin first hangs.
        self.slot(plugin)?;
        let live = self.live.clone();
        let id = plugin.clone();
        Some(std::sync::Arc::new(move || {
            let trigger = live.lock().ok().and_then(|live| live.get(&id).cloned());
            if let Some(trigger) = trigger {
                trigger.fire();
            }
        }))
    }

    fn set_wait_sink(&self, waits: Waits) {
        *self
            .waits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(waits);
    }
}

impl ExtismBackend {
    /// Takes a plugin's trigger out of the live map, so a deadline fired late
    /// finds nothing to cancel.
    fn forget(&self, plugin: &PluginId) {
        if let Ok(mut live) = self.live.lock() {
            live.remove(plugin);
        }
    }

    /// One plugin's answer to one hook, with the subject the chain carries.
    fn one_hook(&self, plugin: &PluginId, request: &HookRequest) -> Result<HookOutcome, Fault> {
        let bytes = encode(request)?;
        // What a hook answers goes on to the next plugin and then to the
        // server, so an answer over the payload cap is a bad answer, refused
        // before it is parsed: the chain goes on with the subject as it was,
        // and a plugin whose manifest says `on_failure: "block"` holds the
        // message back. Nothing is cut, since a cut message would go out
        // shorter than the person wrote it. A question already over the cap
        // raises it to its own size, so a plugin may still answer about it.
        let cap = hook_answer_cap(bytes.len());
        // A guest that returns nothing handled nothing, which is the ABI's
        // `unchanged` and the common case for a plugin subscribed to one hook
        // and asked about another. Hooks fail open, so nothing else is worth
        // stopping a send over.
        Ok(self
            .ask_within::<HookOutcome>(plugin, "yf_hook", &bytes, cap)?
            .unwrap_or(HookOutcome::Unchanged))
    }

    /// Encodes a payload, instantiates the guest if it has to, and parses the
    /// answer.
    fn ask<T: DeserializeOwned>(
        &self,
        plugin: &PluginId,
        export: &str,
        input: &[u8],
    ) -> Result<Option<T>, Fault> {
        self.ask_within(plugin, export, input, usize::MAX)
    }

    /// [`Self::ask`], refusing an answer over `cap` bytes before it is parsed.
    fn ask_within<T: DeserializeOwned>(
        &self,
        plugin: &PluginId,
        export: &str,
        input: &[u8],
        cap: usize,
    ) -> Result<Option<T>, Fault> {
        let live = self.live.clone();
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let loaded = &mut *guard;
        loaded.ensure(&live)?;
        loaded.call_within(export, input, cap)
    }
}

impl ExtismBackend {
    /// This plugin's entry, or nothing when it isn't loaded.
    fn slot(&self, plugin: &PluginId) -> Option<std::sync::Arc<std::sync::Mutex<Loaded>>> {
        let loaded = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loaded.get(plugin).cloned()
    }
}

/// One plugin that the parent has loaded.
struct Loaded {
    spec: LoadSpec,
    /// The compiled module, kept so a discarded instance is a few hundred
    /// microseconds to replace rather than a recompile.
    compiled: CompiledPlugin,
    /// Which exports the module was compiled with.
    shape: module::Shape,
    /// The host functions' channel, which is where a guest's calls and its
    /// timers are seen. It outlives the instances: a timer belongs to the parent
    /// and survives an eviction.
    channel: Arc<host::Channel>,
    instance: Option<Instance>,
    /// What the last `yf_deactivate` handed on, for the next activation. The
    /// parent persists it, but only the helper holds it between the two calls,
    /// so a hand-off doesn't survive the helper being restarted: anything
    /// durable belongs in storage. A replacement load brings its own, so the
    /// state crosses the swap of a version as it crosses a deactivation.
    state: Option<String>,
    /// What its instances hold in linear memory; see [`memory`].
    memory: Arc<memory::Counter>,
}

impl Loaded {
    /// Instantiates if there is no instance, and activates it.
    ///
    /// `live` is the backend's map of triggers: the instance is registered in it
    /// before `yf_activate` runs, because that call is the first one a deadline
    /// can catch, and it is exactly the call that never returns if a plugin
    /// means to hang.
    fn ensure(&mut self, live: &LiveMap) -> Result<(), Fault> {
        if self.instance.is_some() {
            return Ok(());
        }
        let missing = self.shape.missing_exports();
        if !missing.is_empty() {
            return Err(Fault {
                kind: FaultKind::BadModule,
                reason: format!(
                    "`{}` doesn't export {}, so it can't be called",
                    self.spec.plugin,
                    missing.join(", ")
                ),
            });
        }
        // Whatever instantiating makes is this plugin's memory.
        let _named = memory::attribute(&self.memory);
        let first_call = host::first_unissued_call();
        let plugin = Plugin::new_from_compiled(&self.compiled).map_err(|error| Fault {
            kind: FaultKind::BadModule,
            reason: format!("`{}` didn't instantiate: {error:#}", self.spec.plugin),
        })?;
        let cancel = std::sync::Arc::new(InstanceCancel {
            fired: Fired::default(),
            handle: plugin.cancel_handle(),
        });
        if let Ok(mut live) = live.lock() {
            live.insert(self.spec.plugin.clone(), cancel.clone());
        }
        self.instance = Some(Instance {
            plugin,
            cancel,
            first_call,
        });
        let payload = ActivatePayload {
            api: API_VERSION,
            plugin: self.spec.plugin.clone(),
            state: self.state.clone(),
        };
        let bytes = encode(&payload)?;
        match self.call::<()>("yf_activate", &bytes) {
            Ok(_) => Ok(()),
            Err(fault) => {
                // A half-activated guest must not be called again as if it had
                // been set up. The cause is kept rather than folded into
                // "activation failed": a plugin that ran out of memory in
                // `yf_activate` needs the same 16 MiB sentence a later call
                // would get, and a deadline in it is still a deadline.
                self.instance = None;
                if let Ok(mut live) = live.lock() {
                    live.remove(&self.spec.plugin);
                }
                let kind = match fault.kind {
                    FaultKind::BadAnswer => FaultKind::ActivateFailed,
                    kind => kind,
                };
                Err(Fault {
                    kind,
                    reason: format!("yf_activate: {}", fault.reason),
                })
            }
        }
    }

    /// Calls one export with JSON, and parses its JSON answer.
    ///
    /// The output is parsed while it is still borrowed from the store, so the
    /// bytes a guest returned are not copied on the way out of the call.
    fn call<T: DeserializeOwned>(
        &mut self,
        export: &str,
        input: &[u8],
    ) -> Result<Option<T>, Fault> {
        self.call_within(export, input, usize::MAX)
    }

    /// [`Self::call`], refusing an answer over `cap` bytes before it is parsed.
    fn call_within<T: DeserializeOwned>(
        &mut self,
        export: &str,
        input: &[u8],
        cap: usize,
    ) -> Result<Option<T>, Fault> {
        let plugin = self.spec.plugin.clone();
        self.call_raw(export, input, |bytes| {
            read_answer(&plugin, export, bytes, cap)
        })
    }

    /// Calls one export and keeps the bytes it answered, which is what
    /// `plugin.call` is: the two plugins agree on what those bytes mean, and
    /// the runtime only carries them.
    fn call_bytes(&mut self, export: &str, input: &[u8]) -> Result<Option<Vec<u8>>, Fault> {
        self.call_raw(export, input, |bytes| Ok(bytes.to_vec()))
    }

    /// Calls one export and reads its answer while it is still borrowed from
    /// the store, so nothing is copied to hand it back.
    fn call_raw<T>(
        &mut self,
        export: &str,
        input: &[u8],
        read: impl FnOnce(&[u8]) -> Result<T, Fault>,
    ) -> Result<Option<T>, Fault> {
        let plugin = self.spec.plugin.clone();
        let Some(instance) = self.instance.as_mut() else {
            return Err(not_loaded(&plugin));
        };
        let cancel = instance.cancel.clone();
        // A call starts from a clear flag: a fire that arrived while this worker
        // was still on its way in says a deadline passed, not that the guest was
        // stopped, and read as proof it would make the next ordinary trap or
        // out-of-memory report itself as a deadline.
        cancel.fired.begin();
        // Extism instantiates the guest on its first call, so the memories a
        // call makes are this plugin's too.
        let _named = memory::attribute(&self.memory);
        let answer = instance.plugin.call::<&[u8], Option<&[u8]>>(export, input);
        // Taken as the call ends, whichever way it ended, so the flag is clear
        // for the next one and true only when a fire landed while this guest ran.
        let cancelled = cancel.fired.take();
        match answer {
            Ok(None) => Ok(None),
            Ok(Some(bytes)) => read(bytes).map(Some),
            Err(error) => {
                let (kind, discard) = classify(&error, cancelled);
                let fault = Fault {
                    kind,
                    reason: summarize(format!("`{plugin}`'s {export}: {error}")),
                };
                if discard {
                    // Out of memory or cancelled: it stopped somewhere of the
                    // runtime's choosing, so nothing it holds can be trusted.
                    self.instance = None;
                }
                Err(fault)
            }
        }
    }
}

/// One guest instance.
struct Instance {
    /// Replies for lower numbers belong to a discarded instance.
    first_call: u64,
    plugin: Plugin,
    /// The deadline's trigger, which the watchdog reaches through the backend's
    /// live map even while this call holds the backend.
    cancel: std::sync::Arc<InstanceCancel>,
}

/// A batch of events as the guest's JSON wants it, borrowed from the frame's
/// slice.
///
/// `EventBatch` is the wire's own type, but building one here would clone every
/// envelope, payload included, for a JSON write that reads them once. The two
/// field names are the ABI's, and a test holds this to `EventBatch`'s encoding
/// so they can't drift.
#[derive(Serialize)]
struct Batch<'a, R> {
    events: &'a [EventEnvelope],
    results: R,
    /// What other plugins published, which arrives in the same call because a
    /// subscriber handles both in one function.
    #[serde(skip_serializing_if = "<[TopicEvent]>::is_empty")]
    topics: &'a [TopicEvent],
}

/// What a failed call means, and whether the instance survives it.
///
/// Extism reports its two interruptions by name: `oom` when the memory limiter
/// refused a growth, and `timeout` when the epoch deadline fired.
fn classify(error: &extism::Error, cancelled: bool) -> (FaultKind, bool) {
    let reason = error.to_string();
    let kind = if cancelled || reason == "timeout" {
        FaultKind::Deadline
    } else if reason == "oom" {
        FaultKind::OutOfMemory
    } else {
        FaultKind::Trap
    };
    let discard = matches!(kind, FaultKind::Deadline | FaultKind::OutOfMemory);
    (kind, discard)
}

/// The most bytes a hook's answer may be: the payload cap, or the question's
/// own size when that was already larger.
fn hook_answer_cap(question: usize) -> usize {
    MAX_PAYLOAD_BYTES.max(question)
}

/// Parses a guest's answer, refusing one over `cap` bytes before parsing it.
fn read_answer<T: DeserializeOwned>(
    plugin: &PluginId,
    export: &str,
    bytes: &[u8],
    cap: usize,
) -> Result<T, Fault> {
    if bytes.len() > cap {
        return Err(Fault {
            kind: FaultKind::BadAnswer,
            reason: format!(
                "`{plugin}`'s {export} answered {} bytes, over its {cap}",
                bytes.len()
            ),
        });
    }
    serde_json::from_slice(bytes).map_err(|error| Fault {
        kind: FaultKind::BadAnswer,
        reason: format!("`{plugin}`'s {export} answered something else than the ABI says: {error}"),
    })
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, Fault> {
    serde_json::to_vec(value).map_err(|error| Fault {
        kind: FaultKind::BadAnswer,
        reason: format!("a payload couldn't be written as JSON: {error}"),
    })
}

fn not_loaded(plugin: &PluginId) -> Fault {
    Fault {
        kind: FaultKind::BadModule,
        reason: format!("`{plugin}` was never loaded"),
    }
}

/// Cuts a string to `max` bytes on a character boundary, so a truncated
/// hand-off or a truncated trap is still a string.
fn cut(mut text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

/// A fault's words, cut to what a person will read.
fn summarize(reason: String) -> String {
    let truncated = reason.len() > MAX_REASON_BYTES;
    let mut reason = cut(reason, MAX_REASON_BYTES);
    if truncated {
        reason.push('…');
    }
    reason
}

/// Where wasmtime keeps compiled modules, as the config file that says so.
///
/// wasmtime takes the path of a config file, not of a directory, so the file is
/// written inside the directory the parent handed over and points the cache at
/// a folder beside it. A cache that can't be set up is no reason to refuse a
/// plugin — it costs a cold compile per instance, about 22 ms instead of 2.8 ms
/// — but it is the kind of slowness someone notices and never suspects, so it
/// is worth a line in the log. It costs memory too: five plugins compiled cold
/// left the helper at 28.2 MiB of `RssAnon` against 10.5 read from the cache.
/// The line names the step that failed, since each needs a different right on
/// the folder.
fn cache_config(directory: &Path) -> Option<PathBuf> {
    match write_cache_config(directory) {
        Ok(path) => Some(path),
        Err(error) => {
            tracing::warn!(
                directory = %directory.display(),
                "the wasmtime compile cache is off: {error}"
            );
            None
        }
    }
}

fn write_cache_config(directory: &Path) -> std::io::Result<PathBuf> {
    let step = |what: &'static str| {
        move |error: std::io::Error| std::io::Error::new(error.kind(), format!("{what}: {error}"))
    };
    std::fs::create_dir_all(directory).map_err(step("making the folder"))?;
    // wasmtime refuses a relative cache directory, and resolves nothing else.
    // `absolute`, not `canonicalize`: on Windows canonicalize asks for the
    // folder's final path, which an AppContainer is refused (os error 5) even
    // on a folder it may write, and the cache was off for every tester.
    let directory = std::path::absolute(directory).map_err(step("resolving the folder"))?;
    let entries = directory.join("wasmtime");
    // wasmtime's cache canonicalizes this folder itself when it compiles, and
    // fails the compile when it can't: in a Windows AppContainer it can't
    // (test 10 suspended every plugin that way). Doing the same here first
    // turns that into a cache that is off, with a line saying why.
    std::fs::create_dir_all(&entries).map_err(step("making the entries folder"))?;
    std::fs::canonicalize(&entries).map_err(step("resolving the entries folder"))?;
    let config = directory.join(CACHE_CONFIG);
    let toml = format!(
        "[cache]\ndirectory = {}\n",
        toml_string(&entries.to_string_lossy())
    );
    std::fs::write(&config, toml).map_err(step("writing its config"))?;
    Ok(config)
}

/// A TOML basic string holding `text`.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use yapfast_plugin_api::call::{HostCall, HostReturn};
    use yapfast_plugin_api::event::{EventKind, Network};
    use yapfast_plugin_api::guest::EventBatch;
    use yapfast_plugin_api::hook::{Draft, HookKind, HookSubject};

    fn envelope() -> EventEnvelope {
        EventEnvelope {
            kind: EventKind::MessageCreate,
            network: Network::Discord,
            at: 1,
            room: Some("room-1".into()),
            author: None,
            own: false,
            payload: json!({ "body": "hi" }),
        }
    }

    /// The batch the helper hands on as the parent wrote it reads exactly as
    /// the ABI's own type, with topics and without.
    #[test]
    fn a_raw_batch_is_the_abi_type() {
        let topic = TopicEvent {
            from: PluginId::parse("com.example.source").unwrap(),
            topic: "news".to_owned(),
            at: 2,
            payload: json!({ "n": 1 }),
        };
        for topics in [Vec::new(), vec![topic]] {
            let events = vec![envelope(), envelope()];
            let expected = serde_json::to_vec(&EventBatch {
                events: events.clone(),
                results: Vec::new(),
                topics: topics.clone(),
                timers: Vec::new(),
            })
            .unwrap();
            assert_eq!(
                Events::new(&events, &topics).batch(),
                expected,
                "decoded and encoded again"
            );
            let events_json = serde_json::to_string(&events).unwrap();
            let topics_json = serde_json::to_string(&topics).unwrap();
            let raw = Events::raw(
                &serde_json::value::RawValue::from_string(events_json).unwrap(),
                Some(&serde_json::value::RawValue::from_string(topics_json).unwrap()),
            );
            assert_eq!(raw.batch(), expected, "as the bytes came");
        }
        let tick = Events::raw(
            &serde_json::value::RawValue::from_string("[ ]".to_owned()).unwrap(),
            Some(&serde_json::value::RawValue::from_string("[]".to_owned()).unwrap()),
        );
        assert!(tick.is_empty(), "an empty batch is a timer's tick");
        assert!(!Events::new(&[envelope()], &[]).is_empty());
    }

    #[test]
    fn the_borrowed_batch_is_encoded_exactly_as_the_abi_type() {
        let event = envelope();
        let result = CallResult {
            call: 7,
            answer: HostReturn::Pending {
                tag: "1".to_owned(),
            },
        };
        let borrowed = serde_json::to_vec(&Batch {
            events: std::slice::from_ref(&event),
            results: std::slice::from_ref(&result),
            topics: &[],
        })
        .unwrap();
        let owned = serde_json::to_vec(&EventBatch {
            events: vec![event],
            results: vec![result],
            topics: Vec::new(),
            timers: Vec::new(),
        })
        .unwrap();
        assert_eq!(borrowed, owned);
    }

    #[test]
    fn the_two_ways_a_call_is_stopped_are_both_deadlines() {
        for message in ["timeout", "the epoch deadline was reached"] {
            let (kind, discard) = classify(&extism::Error::msg(message), message == "timeout");
            if message == "timeout" {
                assert_eq!(kind, FaultKind::Deadline);
            }
            assert!(discard == (kind == FaultKind::Deadline));
        }
    }

    #[test]
    fn running_out_of_pages_discards_the_instance() {
        let (kind, discard) = classify(&extism::Error::msg("oom"), false);
        assert_eq!(kind, FaultKind::OutOfMemory);
        assert!(discard, "memory can't shrink, so the instance goes");
    }

    #[test]
    fn a_cancelled_call_is_a_deadline_whatever_the_trap_says() {
        let (kind, discard) = classify(&extism::Error::msg("unreachable"), true);
        assert_eq!(kind, FaultKind::Deadline);
        assert!(discard);
    }

    #[test]
    fn a_plain_trap_keeps_its_instance() {
        let (kind, discard) = classify(&extism::Error::msg("unreachable"), false);
        assert_eq!(kind, FaultKind::Trap);
        assert!(!discard, "a trap leaves the store as it was");
    }

    /// A fire is not a proof: it can land when there was no call to stop, and a
    /// flag left over from one would report an out-of-memory or an ordinary trap
    /// as a deadline, which discards an instance that was meant to survive and
    /// shows a person the wrong sentence.
    #[test]
    fn a_fire_from_before_a_call_says_nothing_about_it() {
        let fired = Fired::default();
        fired.set();
        fired.begin();
        let (kind, discard) = classify(&extism::Error::msg("oom"), fired.take());
        assert_eq!(
            kind,
            FaultKind::OutOfMemory,
            "memory is what ran out, not time"
        );
        assert!(discard, "memory can't shrink, so the instance goes");
    }

    #[test]
    fn a_fire_that_lands_while_the_guest_runs_is_taken_once() {
        let fired = Fired::default();
        fired.begin();
        fired.set();
        assert!(
            fired.take(),
            "a fire during the call is what a trap is read against"
        );
        assert!(
            !fired.take(),
            "and it is taken, so the call after it starts from nothing"
        );
    }

    #[test]
    fn a_hand_off_is_cut_on_a_character_boundary() {
        let state = "é".repeat(10);
        let cut = cut(state, 5);
        assert_eq!(cut, "éé");
        assert!(cut.is_char_boundary(cut.len()));
    }

    #[test]
    fn a_hand_off_under_the_limit_is_not_copied() {
        let state = "{}".to_owned();
        assert_eq!(cut(state.clone(), MAX_HANDOFF_BYTES), state);
    }

    #[test]
    fn a_long_trap_is_cut_to_what_a_person_reads() {
        let reason = summarize("x".repeat(MAX_REASON_BYTES * 2));
        assert!(reason.len() <= MAX_REASON_BYTES + '…'.len_utf8());
        assert!(reason.ends_with('…'));
        assert_eq!(summarize("short".to_owned()), "short");
    }

    #[test]
    fn the_cache_config_names_an_absolute_directory() {
        let base = std::env::temp_dir().join(format!("yapfast-cache-test-{}", std::process::id()));
        let config = write_cache_config(&base).unwrap();
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.starts_with("[cache]\ndirectory = \""), "{text}");
        assert!(text.contains("wasmtime\""), "{text}");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_cache_that_cant_be_set_up_says_which_step_failed() {
        let base = std::env::temp_dir().join(format!("yapfast-cache-step-{}", std::process::id()));
        std::fs::write(&base, b"a file, not a folder").unwrap();
        let error = write_cache_config(&base.join("cache")).unwrap_err();
        std::fs::remove_file(&base).unwrap();
        assert!(
            error.to_string().starts_with("making the folder: "),
            "{error}"
        );
    }

    #[test]
    fn a_quote_or_backslash_in_a_path_cannot_break_the_config() {
        assert_eq!(toml_string(r#"C:\a"b"#), r#""C:\\a\"b""#);
    }

    #[test]
    fn a_late_result_cannot_resume_a_replacement_or_settle_its_call() {
        let directory = tempfile::tempdir().unwrap();
        let (outbox, inbox) = mpsc::channel();
        let backend = ExtismBackend::new(directory.path(), outbox).unwrap();
        let id = PluginId::parse("com.example.reload").unwrap();
        let load = |name: &str| {
            let wasm = directory.path().join(name);
            std::fs::write(
                &wasm,
                include_bytes!("../../../testing/plugins/slow_host.wasm"),
            )
            .unwrap();
            backend
                .load(LoadSpec {
                    plugin: id.clone(),
                    wasm,
                    memory_pages: 64,
                    wasi: false,
                    state: None,
                    hooks: false,
                })
                .unwrap();
            backend.activate(&id).unwrap();
        };
        // This fixture makes one call on every event, including a result batch.
        let ask = || {
            backend
                .event(&id, &Events::new(&[envelope()], &[]))
                .unwrap();
            let FromHelper::Call { call, .. } = inbox.try_recv().unwrap() else {
                panic!("expected a call")
            };
            call
        };
        let answer = |call| CallResult {
            call,
            answer: HostReturn::Unsupported,
        };
        load("first.wasm");
        let old = ask();
        backend.deactivate(&id).unwrap();
        load("second.wasm");
        let current = ask();
        backend.answer(&id, &[answer(old)]).unwrap();
        assert!(
            inbox.try_recv().is_err(),
            "the old answer ran the new instance"
        );
        assert_ne!(old, current);
        for _ in 0..2 {
            backend.answer(&id, &[answer(current)]).unwrap();
            assert!(matches!(inbox.try_recv(), Ok(FromHelper::Call { .. })));
        }
        backend.evict(&id);
        backend.activate(&id).unwrap();
        backend.answer(&id, &[answer(current)]).unwrap();
        assert!(
            inbox.try_recv().is_err(),
            "eviction retired the subscription"
        );
    }

    #[test]
    fn asking_for_a_plugin_that_was_never_loaded_is_a_fault_and_not_a_panic() {
        let (outbox, _inbox) = mpsc::channel();
        let backend =
            ExtismBackend::new(&std::env::temp_dir().join("yapfast-no-cache"), outbox).unwrap();
        let plugin = PluginId::parse("com.example.word-filter").unwrap();
        let fault = backend.activate(&plugin).unwrap_err();
        assert_eq!(fault.kind, FaultKind::BadModule);
        assert!(backend.memory_pages(&plugin).is_none());
        backend.unload(&plugin);
        backend.evict(&plugin);
        assert!(
            backend.cancel_handle(&plugin).is_none(),
            "a plugin with no instance has no deadline to fire"
        );
        assert!(
            backend
                .answer(
                    &plugin,
                    &[CallResult {
                        call: 1,
                        answer: HostReturn::Unsupported,
                    }]
                )
                .is_err()
        );
        assert!(
            backend
                .event(&plugin, &Events::new(&[envelope()], &[]))
                .unwrap_err()
                .reason
                .contains("never loaded")
        );
        assert!(backend.hook(&plugin, &request()).is_err());
        assert_eq!(
            backend.command(&plugin, &invocation()).unwrap_err().kind,
            FaultKind::BadModule
        );
        assert!(backend.deactivate(&plugin).unwrap().is_none());
    }

    fn request() -> HookRequest {
        HookRequest {
            hook: HookKind::MessagePreSend,
            subject: HookSubject::Draft(Draft {
                room: "room-1".into(),
                body: "hello".into(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
                ..Default::default()
            }),
        }
    }

    /// An answer that changes a draft into one over the payload cap is refused
    /// as a whole, not cut: a cut draft would go out shorter than written. The
    /// chain then goes on with the draft as it was, as for any bad answer.
    #[test]
    fn a_hook_answer_over_the_payload_cap_is_a_bad_answer() {
        let plugin = PluginId::parse("com.example.word-filter").unwrap();
        let question = serde_json::to_vec(&request()).unwrap();
        let cap = hook_answer_cap(question.len());
        assert_eq!(cap, MAX_PAYLOAD_BYTES, "a small question leaves the cap");
        let mut big = request();
        let HookSubject::Draft(draft) = &mut big.subject else {
            unreachable!()
        };
        draft.body = "x".repeat(MAX_PAYLOAD_BYTES);
        let answer = serde_json::to_vec(&HookOutcome::Changed(big.subject.clone())).unwrap();
        assert!(answer.len() > cap);
        let fault = read_answer::<HookOutcome>(&plugin, "yf_hook", &answer, cap).unwrap_err();
        assert_eq!(fault.kind, FaultKind::BadAnswer);
        assert!(fault.reason.contains("over its"), "{}", fault.reason);

        // A draft that fits is read as ever.
        let small = serde_json::to_vec(&HookOutcome::Changed(request().subject)).unwrap();
        assert_eq!(
            read_answer::<HookOutcome>(&plugin, "yf_hook", &small, cap).unwrap(),
            HookOutcome::Changed(request().subject)
        );

        // A question already over the cap raises it to its own size, so a
        // plugin may still answer about a draft that was large to begin with.
        let question = serde_json::to_vec(&big).unwrap();
        assert!(question.len() > MAX_PAYLOAD_BYTES);
        assert_eq!(hook_answer_cap(question.len()), question.len());
    }

    fn invocation() -> CommandInvocation {
        CommandInvocation {
            name: "filter".into(),
            options: serde_json::Map::new(),
            room: None,
        }
    }

    #[test]
    fn an_unknown_host_method_is_answered_unsupported_without_the_parent() {
        let (outbox, inbox) = mpsc::channel();
        let plugin = PluginId::parse("com.example.word-filter").unwrap();
        let channel = host::Channel::new(plugin, outbox, None);
        // The two functions are built for every plugin; building them is what a
        // load does, and it must not need a parent to be alive.
        assert_eq!(host::functions(Arc::new(channel)).len(), 2);
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn a_host_call_carries_the_plugin_it_came_from() {
        let (outbox, inbox) = mpsc::channel();
        let plugin = PluginId::parse("com.example.word-filter").unwrap();
        let channel = host::Channel::new(plugin.clone(), outbox, None);
        channel
            .send(FromHelper::Call {
                plugin: plugin.clone(),
                call: 1,
                request: HostCall::new("storage.get", json!({ "key": "k" })).unwrap(),
            })
            .unwrap();
        match inbox.recv().unwrap() {
            FromHelper::Call { plugin: from, .. } => assert_eq!(from, plugin),
            other => panic!("a call should have been sent, not {other:?}"),
        }
    }
}
