//! One QuickJS runtime per active plugin. Workers may move between calls.
//! The scheduler owns admission and deadlines. Its watchdog never needs to
//! acquire the plugin lock to interrupt a running script.

mod host;
pub(crate) mod kept;
mod module;
pub(crate) mod settle;
mod utf8;

use module::Instance;
pub(crate) use module::{read_script, validate};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

use yapfast_plugin_api::call::{CommandInvocation, CommandOutcome};
use yapfast_plugin_api::event::{EventEnvelope, TopicEvent};
use yapfast_plugin_api::guest::{ActivatePayload, CallResult, DeactivatePayload};
use yapfast_plugin_api::hook::{HookOutcome, HookRequest};
use yapfast_plugin_api::limits::{MAX_HANDOFF_BYTES, MAX_PAYLOAD_BYTES};
use yapfast_plugin_api::message::{Activation, Fault, FaultKind, FromHelper};
use yapfast_plugin_api::{API_VERSION, PluginId};

use crate::backend::{Backend, Events, Waits};

const MAX_REASON_BYTES: usize = 1024;
pub type CancelToken = Arc<dyn Fn() + Send + Sync>;

pub struct QuickJsBackend {
    outbox: mpsc::Sender<FromHelper>,
    loaded: Mutex<HashMap<PluginId, Arc<Slot>>>,
    waits: Mutex<Option<Waits>>,
    settle: settle::Settle,
}

struct Slot {
    loaded: Mutex<Loaded>,
    cancelled: Arc<AtomicBool>,
}

impl Slot {
    fn lock(&self) -> std::sync::MutexGuard<'_, Loaded> {
        self.loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl QuickJsBackend {
    pub fn new(outbox: mpsc::Sender<FromHelper>) -> Self {
        Self {
            outbox,
            loaded: Mutex::default(),
            waits: Mutex::default(),
            settle: settle::Settle::default(),
        }
    }

    fn slot(&self, plugin: &PluginId) -> Option<Arc<Slot>> {
        self.loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(plugin)
            .cloned()
    }
}

impl Backend for QuickJsBackend {
    fn load(&self, plugin: &PluginId, spec: Activation) {
        let waits = self
            .waits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let loaded = Loaded {
            channel: Arc::new(host::Channel::new(
                plugin.clone(),
                self.outbox.clone(),
                waits,
            )),
            cancelled: cancelled.clone(),
            instance: None,
            spec,
        };
        let slot = Arc::new(Slot {
            loaded: Mutex::new(loaded),
            cancelled,
        });
        let previous = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(plugin.clone(), slot);
        // Free the heap after releasing the map lock shared by every plugin.
        drop(previous);
    }

    fn unload(&self, plugin: &PluginId) {
        let _job = self.settle.job();
        let previous = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(plugin);
        drop(previous);
    }

    fn activate(&self, plugin: &PluginId) -> Result<Option<String>, Fault> {
        let _job = self.settle.job();
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot.lock();
        let loaded = &mut *guard;
        loaded.ensure()?;
        Ok(loaded.spec.state.clone())
    }

    fn deactivate(&self, plugin: &PluginId) -> Result<Option<String>, Fault> {
        let Some(slot) = self.slot(plugin) else {
            return Ok(None);
        };
        let mut guard = slot.lock();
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
        loaded.spec.state.clone_from(&state);
        Ok(state)
    }

    fn event(&self, plugin: &PluginId, events: &Events) -> Result<(), Fault> {
        let bytes = events.batch();
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot.lock();
        let loaded = &mut *guard;
        // A callback may immediately rearm its own tag.
        if !events.timers.is_empty() {
            loaded.channel.ticked(&events.timers);
        }
        loaded.ensure()?;
        loaded.call::<()>("yf_event", &bytes).map(|_| ())
    }

    fn hook(&self, plugin: &PluginId, request: &HookRequest) -> Result<HookOutcome, Fault> {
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
            .ask::<HookOutcome>(plugin, "yf_hook", &bytes, cap)?
            .unwrap_or(HookOutcome::Unchanged))
    }

    fn command(
        &self,
        plugin: &PluginId,
        command: &CommandInvocation,
    ) -> Result<CommandOutcome, Fault> {
        let bytes = encode(command)?;
        self.ask::<CommandOutcome>(plugin, "yf_command", &bytes, usize::MAX)?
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
        let mut loaded = slot.lock();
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
            slot.lock().instance = None;
        }
    }

    fn invoke(
        &self,
        plugin: &PluginId,
        function: &str,
        args: &[u8],
    ) -> Result<Option<Vec<u8>>, Fault> {
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot.lock();
        let loaded = &mut *guard;
        loaded.ensure()?;
        loaded.call_bytes(function, args)
    }

    fn has_export(&self, plugin: &PluginId, export: &str) -> bool {
        let Some(slot) = self.slot(plugin) else {
            return false;
        };
        let loaded = slot.lock();
        loaded.instance.as_ref().is_some_and(|i| i.has(export))
    }

    fn memory_bytes(&self, plugin: &PluginId) -> Option<u64> {
        // Sample only between guest calls.
        let slot = self.slot(plugin)?;
        let loaded = slot.loaded.try_lock().ok()?;
        Some(loaded.instance.as_ref().map_or(0, Instance::bytes))
    }

    fn cancel_handle(&self, plugin: &PluginId) -> Option<CancelToken> {
        let cancelled = self.slot(plugin)?.cancelled.clone();
        Some(Arc::new(move || cancelled.store(true, Ordering::Relaxed)))
    }

    fn set_wait_sink(&self, waits: Waits) {
        *self
            .waits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(waits);
    }
}

impl QuickJsBackend {
    /// Refuse oversized answers before parsing them.
    fn ask<T: DeserializeOwned>(
        &self,
        plugin: &PluginId,
        export: &str,
        input: &[u8],
        cap: usize,
    ) -> Result<Option<T>, Fault> {
        let slot = self.slot(plugin).ok_or_else(|| not_loaded(plugin))?;
        let mut guard = slot.lock();
        let loaded = &mut *guard;
        loaded.ensure()?;
        loaded.call_within(export, input, cap)
    }
}

struct Loaded {
    spec: Activation,
    channel: Arc<host::Channel>,
    cancelled: Arc<AtomicBool>,
    instance: Option<Instance>,
}

impl Loaded {
    fn ensure(&mut self) -> Result<(), Fault> {
        if self.instance.is_some() {
            return Ok(());
        }
        self.cancelled.store(false, Ordering::Relaxed);
        self.instance = Some(Instance::start(self)?);
        let payload = ActivatePayload {
            api: API_VERSION,
            plugin: self.channel.plugin.clone(),
            state: self.spec.state.take(),
        };
        let bytes = encode(&payload);
        self.spec.state = payload.state;
        let bytes = bytes?;
        match self.call::<()>("yf_activate", &bytes) {
            Ok(_) => Ok(()),
            Err(fault) => {
                // A half-activated guest must not be called again as if it had
                // been set up. The cause is kept rather than folded into
                // "activation failed": a plugin that ran out of memory in
                // `yf_activate` needs the same 16 MiB sentence a later call
                // would get, and a deadline in it is still a deadline.
                self.instance = None;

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
        self.call_raw(export, input, |bytes| read_answer(bytes, cap))
    }

    /// Calls one export and keeps the bytes it answered, which is what
    /// `plugin.call` is: the two plugins agree on what those bytes mean, and
    /// the runtime only carries them.
    fn call_bytes(&mut self, export: &str, input: &[u8]) -> Result<Option<Vec<u8>>, Fault> {
        self.call_raw(export, input, |bytes| {
            if export.starts_with("yf_") {
                Ok(json_bytes(bytes).into_owned())
            } else {
                Ok(bytes.to_vec())
            }
        })
    }

    fn call_raw<T>(
        &mut self,
        export: &str,
        input: &[u8],
        read: impl FnOnce(&[u8]) -> Result<T, Fault>,
    ) -> Result<Option<T>, Fault> {
        let plugin = &self.channel.plugin;
        let instance = self.instance.as_ref().ok_or_else(|| not_loaded(plugin))?;
        self.cancelled.store(false, Ordering::Relaxed);
        let result = instance.call(export, input, read);
        if let Err(mut fault) = result {
            if matches!(fault.kind, FaultKind::Deadline | FaultKind::OutOfMemory) {
                self.instance = None;
            }
            fault.reason = summarize(format!("`{plugin}`'s {export}: {}", fault.reason));
            return Err(fault);
        }
        result
    }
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

/// The most bytes a hook's answer may be: the payload cap, or the question's
/// own size when that was already larger.
fn hook_answer_cap(question: usize) -> usize {
    MAX_PAYLOAD_BYTES.max(question)
}

/// JSON.stringify escapes isolated UTF-16 halves (for example after slice).
/// serde_json needs Unicode scalars. Repair only genuine unpaired escapes,
/// preserving literal backslashes, paired escapes and the original byte count.
fn json_bytes(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    fn surrogate(bytes: &[u8]) -> Option<u8> {
        match bytes {
            [b'\\', b'u', b'd' | b'D', digit, _, _, ..] => Some(digit.to_ascii_lowercase()),
            _ => None,
        }
    }

    let mut result = std::borrow::Cow::Borrowed(bytes);
    let mut offset = 0;
    while let Some(at) = bytes
        .get(offset..)
        .and_then(|tail| tail.iter().position(|&b| b == b'\\'))
    {
        offset += at;
        let tail = &bytes[offset..];
        match surrogate(tail) {
            Some(b'8' | b'9' | b'a' | b'b')
                if matches!(surrogate(&tail[6..]), Some(b'c'..=b'f')) =>
            {
                offset += 12;
            }
            Some(b'8' | b'9' | b'a'..=b'f') => {
                result.to_mut()[offset..offset + 6].copy_from_slice(br"\ufffd");
                offset += 6;
            }
            _ => offset += 2,
        }
    }
    result
}

#[test]
fn json_repairs_only_unpaired_surrogates() {
    let source = br#"["\\ud800","\uD83D\uDE00","\ud800\ud800\udc00\udfff"]"#;
    assert_eq!(
        json_bytes(source).as_ref(),
        br#"["\\ud800","\uD83D\uDE00","\ufffd\ud800\udc00\ufffd"]"#
    );
}

/// Parses a guest's answer, refusing one over `cap` bytes before parsing it.
fn read_answer<T: DeserializeOwned>(bytes: &[u8], cap: usize) -> Result<T, Fault> {
    if bytes.len() > cap {
        return Err(Fault {
            kind: FaultKind::BadAnswer,
            reason: format!("answered {} bytes, over its {cap}", bytes.len()),
        });
    }
    serde_json::from_slice(&json_bytes(bytes)).map_err(|error| Fault {
        kind: FaultKind::BadAnswer,
        reason: format!("answered something else than the ABI says: {error}"),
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
    fn reactivation_after_eviction_checks_the_original_package_digest() {
        use sha2::{Digest, Sha256};

        let directory = tempfile::tempdir().unwrap();
        let script = directory.path().join("plugin.js");
        let bytes = include_bytes!("../../../testing/plugins/echo.js");
        std::fs::write(&script, bytes).unwrap();
        let (outbox, _inbox) = mpsc::channel();
        let backend = QuickJsBackend::new(outbox);
        let plugin = PluginId::parse("com.example.evicted").unwrap();
        backend.load(
            &plugin,
            Activation {
                script: script.clone(),
                script_sha256: crate::hex(&Sha256::digest(bytes)),
                memory_pages: 64,
                state: None,
                hooks: false,
            },
        );
        backend.activate(&plugin).unwrap();
        backend.evict(&plugin);
        std::fs::write(script, "yapfast.register({})").unwrap();
        let fault = backend.activate(&plugin).unwrap_err();
        assert_eq!(fault.kind, FaultKind::BadModule);
        assert!(fault.reason.contains("verified package"));
    }

    #[test]
    fn a_late_result_cannot_resume_a_replacement_or_settle_its_call() {
        let directory = tempfile::tempdir().unwrap();
        let (outbox, inbox) = mpsc::channel();
        let backend = QuickJsBackend::new(outbox);
        let id = PluginId::parse("com.example.reload").unwrap();
        let load = |name: &str| {
            let script = directory.path().join(name);
            std::fs::write(
                &script,
                include_bytes!("../../../testing/plugins/slow_host.js"),
            )
            .unwrap();
            backend.load(
                &id,
                Activation {
                    script_sha256: {
                        use sha2::{Digest, Sha256};
                        crate::hex(&Sha256::digest(std::fs::read(&script).unwrap()))
                    },
                    script,
                    memory_pages: 64,
                    state: None,
                    hooks: false,
                },
            );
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
        load("first.js");
        let old = ask();
        backend.deactivate(&id).unwrap();
        load("second.js");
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
        let backend = QuickJsBackend::new(outbox);
        let plugin = PluginId::parse("com.example.word-filter").unwrap();
        let fault = backend.activate(&plugin).unwrap_err();
        assert_eq!(fault.kind, FaultKind::BadModule);
        assert!(backend.memory_bytes(&plugin).is_none());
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
        let fault = read_answer::<HookOutcome>(&answer, cap).unwrap_err();
        assert_eq!(fault.kind, FaultKind::BadAnswer);
        assert!(fault.reason.contains("over its"), "{}", fault.reason);

        // A draft that fits is read as ever.
        let small = serde_json::to_vec(&HookOutcome::Changed(request().subject)).unwrap();
        assert_eq!(
            read_answer::<HookOutcome>(&small, cap).unwrap(),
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
        let answer = host::bridge(&channel, false, r#"{"method":"unknown","payload":{}}"#).unwrap();
        assert_eq!(answer.as_deref(), Some("\"unsupported\""));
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
