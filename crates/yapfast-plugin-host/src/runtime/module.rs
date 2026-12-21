//! Compile UTF-8 source only. No bytecode reader, module loader, OS or std bindings.
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Runtime, Value};
use sha2::{Digest, Sha256};
use yapfast_plugin_api::call::base64;
use yapfast_plugin_api::guest::source;
use yapfast_plugin_api::limits::{self, MAX_CALL_BYTES, MAX_SCRIPT_BYTES};
use yapfast_plugin_api::message::{EXPORTS, Fault, FaultKind};

use super::{LoadSpec, Loaded, host, summarize, utf8};

fn bad(reason: impl ToString) -> Fault {
    Fault {
        kind: FaultKind::BadModule,
        reason: summarize(reason.to_string()),
    }
}

pub(crate) fn read_script(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_SCRIPT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Recheck on every activation. Evicted instances retain no script bytes.
fn verified_script(spec: &LoadSpec) -> Result<Vec<u8>, Fault> {
    let bytes = read_script(&spec.script).map_err(bad)?;
    if crate::hex(&Sha256::digest(&bytes)) != spec.script_sha256 {
        return Err(bad("the script differs from the verified package"));
    }
    Ok(bytes)
}

pub(super) fn check(spec: &LoadSpec) -> Result<(), Fault> {
    validate(&verified_script(spec)?, spec.memory_pages).map_err(bad)
}

fn runtime(pages: u32) -> anyhow::Result<Runtime> {
    anyhow::ensure!(
        (limits::MIN_MEMORY_PAGES..=limits::MAX_MEMORY_PAGES).contains(&pages),
        "invalid plugin memory budget"
    );
    let rt = Runtime::new()?;
    rt.set_memory_limit((pages as usize) << 16);
    rt.set_max_stack_size(256 << 10);
    Ok(rt)
}

/// Calling the built-in Function constructor parses the body without invoking it.
/// Fetch and registry verification have filesystem and network access, so they
/// must never run even a bundle's initialization code.
fn compile<'js>(ctx: &Ctx<'js>, source: &str) -> rquickjs::Result<Function<'js>> {
    let constructor: Function<'_> = ctx.globals().get("Function")?;
    constructor.call(("yapfast", source))
}

pub(crate) fn validate(bytes: &[u8], pages: u32) -> anyhow::Result<()> {
    let source = source(bytes).map_err(anyhow::Error::msg)?;
    let rt = runtime(pages)?;
    Context::full(&rt)?.with(|ctx| {
        compile(&ctx, source)
            .map(|_| ())
            .catch(&ctx)
            .map_err(|error| anyhow::anyhow!("{}", summarize(error.to_string())))
    })
}

pub(super) struct Instance {
    pub first_call: u64,
    context: Context,
    runtime: Runtime,
    cancelled: Arc<AtomicBool>,
    handlers: u32,
}

impl Instance {
    pub(super) fn start(loaded: &Loaded) -> Result<Self, Fault> {
        let bytes = verified_script(&loaded.spec)?;
        let source = source(&bytes).map_err(bad)?;
        let runtime = runtime(loaded.spec.memory_pages).map_err(bad)?;
        let mut instance = Self {
            first_call: host::first_unissued_call(),
            context: Context::full(&runtime).map_err(bad)?,
            runtime,
            cancelled: loaded.cancelled.clone(),
            handlers: 0,
        };
        let channel = loaded.channel.clone();
        instance.handlers = instance.run(|ctx| {
            let bundle = compile(&ctx, source)?;
            let bridge = Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, post: bool, text: rquickjs::String<'_>| {
                    let text = text.to_cstring()?.validate()?;
                    host::bridge(&channel, post, text.as_str())
                        .map_err(|e| Exception::throw_message(&ctx, &e.to_string()))
                },
            )?;
            let start: Function<'_> = ctx.eval(include_str!("bootstrap.js"))?;
            let codecs = utf8::loader(&ctx, loaded.cancelled.clone())?;
            start.call((bundle, bridge, EXPORTS.to_vec(), codecs))
        })?;
        Ok(instance)
    }

    pub(super) fn has(&self, name: &str) -> bool {
        if !name.starts_with("yf_") {
            // The bootstrap owns the immutable lookup and its null-prototype
            // handler table. An unknown name is a caller error, not a trap.
            return self.context.with(|ctx| {
                ctx.globals()
                    .get::<_, Function<'_>>("__hasRpc")
                    .and_then(|lookup| lookup.call((name,)))
                    .unwrap_or(false)
            });
        }
        EXPORTS
            .iter()
            .position(|&n| n == name)
            .is_some_and(|bit| self.handlers & (1 << bit) != 0)
    }

    pub(super) fn bytes(&self) -> u64 {
        self.runtime.memory_usage().malloc_size as u64
    }

    fn run<T>(&self, f: impl for<'js> FnOnce(Ctx<'js>) -> rquickjs::Result<T>) -> Result<T, Fault> {
        let cancel = self.cancelled.clone();
        let start = Instant::now();
        self.runtime.set_interrupt_handler(Some(Box::new(move || {
            if start.elapsed() >= Duration::from_secs(30) {
                cancel.store(true, Ordering::Relaxed);
            }
            cancel.load(Ordering::Relaxed)
        })));
        let result = self.context.with(|ctx| {
            f(ctx.clone()).catch(&ctx).map_err(|error| {
                let reason = summarize(error.to_string());
                let kind = if reason.contains("out of memory") {
                    FaultKind::OutOfMemory
                } else {
                    FaultKind::Trap
                };
                Fault { kind, reason }
            })
        });
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(Fault {
                kind: FaultKind::Deadline,
                reason: "execution deadline exceeded".into(),
            });
        }
        if self.runtime.is_job_pending() {
            return Err(Fault {
                kind: FaultKind::Trap,
                reason: "asynchronous JavaScript jobs are unsupported".into(),
            });
        }
        result
    }

    pub(super) fn call<T>(
        &self,
        name: &str,
        input: &[u8],
        read: impl FnOnce(&[u8]) -> Result<T, Fault>,
    ) -> Result<Option<T>, Fault> {
        let custom = !name.starts_with("yf_");
        if !custom && !self.has(name) {
            return Ok(None);
        }
        self.run(|ctx| {
            let dispatch: Function<'_> = ctx.globals().get("__dispatch")?;
            // RPC is byte-oriented. Base64 preserves binary data and keeps it
            // separate from the JSON payloads reserved for host callbacks.
            if custom {
                let answer: Option<rquickjs::String<'_>> =
                    dispatch.call((name, base64::encode(input), true))?;
                let Some(answer) = answer else {
                    return Ok(Ok(None));
                };
                let answer = answer.to_cstring()?.validate()?;
                let decoded = (answer.len() <= MAX_CALL_BYTES.div_ceil(3) * 4)
                    .then(|| base64::decode(answer.as_str()))
                    .flatten();
                return Ok(match decoded.filter(|v| v.len() <= MAX_CALL_BYTES) {
                    Some(bytes) => read(&bytes).map(Some),
                    None => Err(Fault {
                        kind: FaultKind::BadAnswer,
                        reason: "invalid or oversized RPC answer".into(),
                    }),
                });
            }
            let payload = if input.is_empty() {
                Value::new_undefined(ctx.clone())
            } else {
                ctx.json_parse(input)?
            };
            let output: Value<'_> = dispatch.call((name, payload, false))?;
            if output.is_undefined() || output.is_null() {
                return Ok(Ok(None));
            }
            let Some(json) = ctx.json_stringify(output)? else {
                return Ok(Err(Fault {
                    kind: FaultKind::BadAnswer,
                    reason: "expected a JSON answer".into(),
                }));
            };
            let bytes = json.to_cstring()?;
            if bytes.len() > yapfast_plugin_api::frame::MAX_FRAME {
                return Ok(Err(Fault {
                    kind: FaultKind::BadAnswer,
                    reason: "answer exceeds the frame limit".into(),
                }));
            }
            Ok(read(bytes.as_bytes()).map(Some))
        })?
    }
}
