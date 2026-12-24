//! Sound through PulseAudio, or PipeWire's PulseAudio server.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, bail};
use libpulse_binding::{
    callbacks::ListResult,
    context::{self, Context, FlagSet as ContextFlags},
    def::BufferAttr,
    mainloop::standard::{IterateResult, Mainloop},
    sample::{Format as PulseFormat, Spec},
    stream::Direction,
};
use libpulse_simple_binding::Simple;

use super::Format;
use crate::voice::NAMED;

/// Real-time priority for Yapfast's audio threads: above every ordinary
/// thread, and below PipeWire's own, which run at 88 or more. A
/// microphone's thread runs a step below those that play.
#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "only Discord uses it")
)]
const REALTIME: i32 = 10;

/// Says how it raised the calling thread, or why it couldn't.
#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "only Discord uses it")
)]
pub fn raise_priority(priority: super::Priority) -> Result<&'static str, String> {
    let (sched_priority, how) = match priority {
        super::Priority::Playback => (REALTIME, "SCHED_FIFO 10"),
        super::Priority::Capture => (REALTIME - 1, "SCHED_FIFO 9"),
    };
    let param = libc::sched_param { sched_priority };
    // SAFETY: 0 is the calling thread, and `param` outlives the call. Threads
    // it starts later begin at normal priority again.
    let raised = unsafe {
        libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &param)
    };
    if raised != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(how)
}

/// Linux neither throttles a background window's process nor needs a
/// finer timer.
#[cfg(feature = "discord")]
pub fn full_speed(_: bool) {}

pub struct Output(Simple);

impl Output {
    pub fn open(
        speaker: Option<&str>,
        name: &'static str,
        format: Format,
        queue: Option<Duration>,
    ) -> Result<Self> {
        let sink = sink(speaker)?;
        let attributes = queue
            .map(|queue| -> Result<BufferAttr> {
                Ok(BufferAttr {
                    maxlength: u32::MAX,
                    tlength: u32::try_from(format.bytes(queue))?,
                    prebuf: u32::MAX,
                    minreq: u32::MAX,
                    fragsize: u32::MAX,
                })
            })
            .transpose()?;
        open(
            Direction::Playback,
            sink.as_deref(),
            name,
            format,
            attributes.as_ref(),
        )
        .map(Self)
    }

    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        self.0.write(bytes).map_err(|error| anyhow!("{error}"))
    }

    pub fn drain(&self) -> Result<()> {
        self.0.drain().map_err(|error| anyhow!("{error}"))
    }

    pub fn flush(&self) {
        let _ = self.0.flush();
    }

    pub fn latency(&self) -> Duration {
        self.0
            .get_latency()
            .map_or(Duration::ZERO, |latency| Duration::from_micros(latency.0))
    }
}

pub struct Input(Simple);

impl Input {
    pub fn open(
        microphone: Option<&str>,
        name: &'static str,
        format: Format,
        fragment: Duration,
    ) -> Result<Self> {
        let source = source(microphone)?;
        let attributes = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: u32::try_from(format.bytes(fragment))?,
        };
        open(
            Direction::Record,
            source.as_deref(),
            name,
            format,
            Some(&attributes),
        )
        .map(Self)
    }

    pub fn read(&self, bytes: &mut [u8]) -> Result<()> {
        self.0.read(bytes).map_err(|error| anyhow!("{error}"))
    }
}

fn open(
    direction: Direction,
    device: Option<&str>,
    name: &str,
    format: Format,
    attributes: Option<&BufferAttr>,
) -> Result<Simple> {
    let spec = Spec {
        // The samples go as they are in memory.
        format: if format.float {
            PulseFormat::FLOAT32NE
        } else {
            PulseFormat::S16NE
        },
        channels: u8::try_from(format.channels)?,
        rate: format.rate,
    };
    Simple::new(
        None, "Yapfast", direction, device, name, &spec, None, attributes,
    )
    .map_err(|error| anyhow!("{error}"))
}

/// The PulseAudio source behind a WebRTC device: its first entry is the
/// default source, prefixed "default: ", and the rest are the sources that
/// are not monitors, by description.
fn source(microphone: Option<&str>) -> Result<Option<String>> {
    device(microphone, false)
        .map_err(|error| error.context("this microphone is no longer connected"))
}

/// The PulseAudio sink behind a WebRTC playout device, named the same way.
fn sink(speakers: Option<&str>) -> Result<Option<String>> {
    device(speakers, true).map_err(|error| error.context("these speakers are no longer connected"))
}

fn device(id: Option<&str>, sink: bool) -> Result<Option<String>> {
    let Some(description) = id.and_then(|id| id.strip_prefix(NAMED)) else {
        return Ok(None);
    };
    if description.starts_with("default: ") {
        return Ok(None);
    }
    list(sink)?
        .into_iter()
        .find(|found| found.description == description)
        .map(|found| Some(found.name))
        .context("device not found")
}

/// The sink or source a stream for `id` would open now, by its name and
/// index, which a device gets anew each time it comes back: the server moves
/// a stream to another device when its own goes away, and leaves it there
/// when that returns. Empty for the default, which streams follow anyway.
#[cfg(feature = "discord")]
pub fn endpoint(id: Option<&str>, sink: bool) -> String {
    let Some(description) = id
        .and_then(|id| id.strip_prefix(NAMED))
        .filter(|description| !description.starts_with("default: "))
    else {
        return String::new();
    };
    list(sink)
        .ok()
        .and_then(|devices| {
            devices
                .into_iter()
                .find(|found| found.description == description)
        })
        .map(|found| format!("{}#{}", found.name, found.index))
        .unwrap_or_default()
}

/// A sink or source as the server lists it.
struct Listed {
    name: String,
    description: String,
    #[cfg_attr(
        not(feature = "discord"),
        allow(dead_code, reason = "only Discord uses it")
    )]
    index: u32,
}

fn connect() -> Result<(Mainloop, Context)> {
    let mut mainloop = Mainloop::new().context("no PulseAudio main loop")?;
    let mut context = Context::new(&mainloop, "Yapfast").context("no PulseAudio context")?;
    context
        .connect(None, ContextFlags::NOAUTOSPAWN, None)
        .map_err(|error| anyhow!("{error}"))
        .context("could not reach the sound server")?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        anyhow::ensure!(
            Instant::now() < deadline,
            "timed out connecting to PulseAudio"
        );
        mainloop
            .prepare(Some(libpulse_binding::time::MicroSeconds(50_000)))
            .map_err(|error| anyhow!("{error}"))?;
        mainloop.poll().map_err(|error| anyhow!("{error}"))?;
        mainloop.dispatch().map_err(|error| anyhow!("{error}"))?;
        match context.get_state() {
            context::State::Ready => break,
            context::State::Failed | context::State::Terminated => {
                bail!("the sound server refused Yapfast")
            }
            _ => {}
        }
    }
    Ok((mainloop, context))
}

pub fn available() -> Result<()> {
    anyhow::ensure!(
        libpulse_sys::available() && libpulse_simple_sys::available(),
        "PulseAudio client libraries are missing"
    );
    let (_mainloop, mut context) = connect()?;
    context.disconnect();
    Ok(())
}

/// Every sink, or every source that is not a monitor.
fn list(sinks: bool) -> Result<Vec<Listed>> {
    let (mut mainloop, mut context) = connect()?;
    let found = Rc::new(RefCell::new(Vec::new()));
    let done = Rc::new(RefCell::new(false));
    let introspect = context.introspect();
    // Each listing is its own operation type; keep whichever runs alive.
    let _sinks = sinks.then(|| {
        let found = found.clone();
        let done = done.clone();
        introspect.get_sink_info_list(move |result| match result {
            ListResult::Item(info) => {
                if let (Some(name), Some(description)) = (&info.name, &info.description) {
                    found.borrow_mut().push(Listed {
                        name: name.to_string(),
                        description: description.to_string(),
                        index: info.index,
                    });
                }
            }
            ListResult::End | ListResult::Error => *done.borrow_mut() = true,
        })
    });
    let _sources = (!sinks).then(|| {
        let found = found.clone();
        let done = done.clone();
        introspect.get_source_info_list(move |result| match result {
            ListResult::Item(info) if info.monitor_of_sink.is_none() => {
                if let (Some(name), Some(description)) = (&info.name, &info.description) {
                    found.borrow_mut().push(Listed {
                        name: name.to_string(),
                        description: description.to_string(),
                        index: info.index,
                    });
                }
            }
            ListResult::Item(_) => {}
            ListResult::End | ListResult::Error => *done.borrow_mut() = true,
        })
    });
    while !*done.borrow() {
        iterate(&mut mainloop)?;
    }
    context.disconnect();
    Ok(found.take())
}

fn iterate(mainloop: &mut Mainloop) -> Result<()> {
    match mainloop.iterate(true) {
        IterateResult::Success(_) => Ok(()),
        IterateResult::Quit(_) | IterateResult::Err(_) => {
            bail!("the sound server connection ended")
        }
    }
}

#[cfg(feature = "discord")]
pub use others::{others, playback_apps};

/// What other applications play, for Go Live's sound.
#[cfg(feature = "discord")]
mod others {
    use std::{
        cell::RefCell,
        collections::HashMap,
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread::JoinHandle,
    };

    use anyhow::{Context as _, Result, anyhow, bail};
    use libpulse_binding::{
        callbacks::ListResult,
        context::{
            self, Context,
            introspect::SinkInputInfo,
            subscribe::{Facility, InterestMaskSet, Operation},
        },
        def::BufferAttr,
        sample::{Format as PulseFormat, Spec},
        stream::{FlagSet as StreamFlags, PeekResult, Stream},
        time::MicroSeconds,
    };

    use super::super::{Hear, Heard, RATE};
    use crate::voice::PlaybackApp;

    pub fn playback_apps(skip: fn(&str) -> bool) -> Result<Vec<PlaybackApp>> {
        let (mut mainloop, mut context) = super::connect()?;
        let apps = Rc::new(RefCell::new(Vec::new()));
        let found = apps.clone();
        let own = std::process::id();
        let listing = context
            .introspect()
            .get_sink_input_info_list(move |result| {
                if let ListResult::Item(info) = result
                    && process(info) != Some(own)
                    && let Some(app) = application(info, skip)
                    && !app.name.is_empty()
                {
                    found.borrow_mut().push(app);
                }
            });
        while listing.get_state() == libpulse_binding::operation::State::Running {
            super::iterate(&mut mainloop)?;
        }
        context.disconnect();
        let mut apps = apps.take();
        apps.sort_unstable();
        apps.dedup();
        Ok(apps)
    }

    /// Monitors each application's playback stream on its own
    /// (`pa_stream_set_monitor_stream`, as pavucontrol's level meters do).
    pub fn others(
        only: Option<Arc<PlaybackApp>>,
        skip: fn(&str) -> bool,
        heard: Hear,
        stop: Arc<AtomicBool>,
    ) -> Result<JoinHandle<()>> {
        let (ready, started) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("yapfast-stream-capture".into())
            .spawn(move || {
                if let Err(error) = run(only, skip, heard, &stop, &ready) {
                    let _ = ready.try_send(Err(anyhow!("{error:#}")));
                    tracing::warn!(error = format!("{error:#}"), "stopped capturing sound");
                }
            })
            .context("could not start capturing sound")?;
        started
            .recv()
            .context("sound capture stopped before it started")??;
        Ok(thread)
    }

    /// What PulseAudio's callbacks found, handled after each dispatch so
    /// no callback touches the context.
    enum Change {
        /// A playback stream appeared or changed: look it up.
        Check(u32),
        /// A playback stream, the sink it plays on, and its process.
        Found {
            input: u32,
            sink: u32,
            process: Option<u32>,
        },
        /// The monitor source of the sink a stream plays on.
        Monitor {
            input: u32,
            sink: u32,
            process: Option<u32>,
            source: u32,
        },
        Gone(u32),
    }

    type Changes = Rc<RefCell<Vec<Change>>>;
    type Shared = Rc<RefCell<Hear>>;
    type Monitors = HashMap<u32, (u32, Rc<RefCell<Stream>>)>;

    fn run(
        only: Option<Arc<PlaybackApp>>,
        skip: fn(&str) -> bool,
        heard: Hear,
        stop: &AtomicBool,
        ready: &mpsc::SyncSender<Result<()>>,
    ) -> Result<()> {
        let heard: Shared = Rc::new(RefCell::new(heard));
        let (mut mainloop, context) = super::connect()?;
        let context = Rc::new(RefCell::new(context));
        let changes = Changes::default();
        let found = changes.clone();
        context.borrow_mut().set_subscribe_callback(Some(Box::new(
            move |facility, operation, index| {
                if facility != Some(Facility::SinkInput) {
                    return;
                }
                found.borrow_mut().push(match operation {
                    Some(Operation::Removed) => Change::Gone(index),
                    _ => Change::Check(index),
                });
            },
        )));
        context
            .borrow_mut()
            .subscribe(InterestMaskSet::SINK_INPUT, |_| {});
        let found = changes.clone();
        let selected = only.clone();
        context
            .borrow()
            .introspect()
            .get_sink_input_info_list(move |result| {
                if let ListResult::Item(info) = result {
                    found
                        .borrow_mut()
                        .push(found_change(info, selected.as_deref(), skip));
                }
            });
        let _ = ready.send(Ok(()));

        // Yapfast's own processes: this worker and the Yapfast that started it.
        let excluded = [std::process::id(), std::os::unix::process::parent_id()];
        let mut streams = Monitors::new();
        let mut pending_sinks = HashMap::new();
        while !stop.load(Ordering::Relaxed) {
            mainloop
                .prepare(Some(MicroSeconds(50_000)))
                .map_err(|error| anyhow!("{error}"))?;
            mainloop.poll().map_err(|error| anyhow!("{error}"))?;
            mainloop.dispatch().map_err(|error| anyhow!("{error}"))?;
            if let context::State::Failed | context::State::Terminated =
                context.borrow().get_state()
            {
                bail!("PulseAudio went away");
            }
            let pending = std::mem::take(&mut *changes.borrow_mut());
            for change in pending {
                match change {
                    Change::Check(input) => {
                        let found = changes.clone();
                        let selected = only.clone();
                        context
                            .borrow()
                            .introspect()
                            .get_sink_input_info(input, move |result| {
                                if let ListResult::Item(info) = result {
                                    found.borrow_mut().push(found_change(
                                        info,
                                        selected.as_deref(),
                                        skip,
                                    ));
                                }
                            });
                    }
                    Change::Found {
                        input,
                        sink,
                        process,
                    } => {
                        pending_sinks.remove(&input);
                        if process.is_some_and(|process| excluded.contains(&process)) {
                            forget(&mut streams, &heard, input);
                            continue;
                        }
                        if streams.get(&input).is_some_and(|(on, _)| *on == sink) {
                            continue;
                        }
                        pending_sinks.insert(input, sink);
                        let found = changes.clone();
                        context
                            .borrow()
                            .introspect()
                            .get_sink_info_by_index(sink, move |result| {
                                if let ListResult::Item(info) = result {
                                    found.borrow_mut().push(Change::Monitor {
                                        input,
                                        sink,
                                        process,
                                        source: info.monitor_source,
                                    });
                                }
                            });
                    }
                    Change::Monitor {
                        input,
                        sink,
                        process,
                        source,
                    } => {
                        // The input may have disappeared or changed identity
                        // while its monitor source was being looked up.
                        if pending_sinks.get(&input) != Some(&sink) {
                            continue;
                        }
                        pending_sinks.remove(&input);
                        forget(&mut streams, &heard, input);
                        match monitor(&mut context.borrow_mut(), &heard, input, process, source) {
                            Ok(stream) => {
                                streams.insert(input, (sink, stream));
                            }
                            Err(error) => {
                                tracing::warn!(
                                    error = format!("{error:#}"),
                                    "could not capture an application's sound"
                                );
                            }
                        }
                    }
                    Change::Gone(input) => {
                        pending_sinks.remove(&input);
                        forget(&mut streams, &heard, input);
                    }
                }
            }
        }
        while let Some(&input) = streams.keys().next() {
            forget(&mut streams, &heard, input);
        }
        context.borrow_mut().disconnect();
        Ok(())
    }

    fn process(info: &SinkInputInfo<'_>) -> Option<u32> {
        info.proplist
            .get_str("application.process.id")?
            .parse()
            .ok()
    }

    fn application(info: &SinkInputInfo<'_>, skip: fn(&str) -> bool) -> Option<PlaybackApp> {
        let name = info.proplist.get_str("application.name");
        let program = info.proplist.get_str("application.process.binary");
        if name.as_deref().is_some_and(skip) || program.as_deref().is_some_and(skip) {
            return None;
        }
        // Unnamed streams can be mixed with All, but cannot be chosen individually.
        let name = name
            .filter(|name| !name.is_empty())
            .or_else(|| program.clone())
            .unwrap_or_default();
        Some(PlaybackApp { name, program })
    }

    fn found_change(
        info: &SinkInputInfo<'_>,
        only: Option<&PlaybackApp>,
        skip: fn(&str) -> bool,
    ) -> Change {
        let Some(app) = application(info, skip) else {
            return Change::Gone(info.index);
        };
        if only.is_some_and(|selected| selected != &app || app.name.is_empty()) {
            return Change::Gone(info.index);
        }
        Change::Found {
            input: info.index,
            sink: info.sink,
            process: process(info),
        }
    }

    /// Records one playback stream from the monitor source of its sink, as
    /// 48 kHz stereo floats.
    fn monitor(
        context: &mut Context,
        heard: &Shared,
        input: u32,
        process: Option<u32>,
        source: u32,
    ) -> Result<Rc<RefCell<Stream>>> {
        let spec = Spec {
            format: PulseFormat::FLOAT32NE,
            rate: RATE,
            channels: 2,
        };
        let stream = Stream::new(context, "Yapfast stream sound", &spec, None)
            .context("PulseAudio refused a capture stream")?;
        let stream = Rc::new(RefCell::new(stream));
        stream
            .borrow_mut()
            .set_monitor_stream(input)
            .map_err(|error| anyhow!("{error}"))?;
        (heard.borrow_mut())(Heard::Started {
            source: input,
            process,
        });
        let weak = Rc::downgrade(&stream);
        let into = heard.clone();
        // One callback's fragments, kept from callback to callback so hearing
        // them costs no allocation, and handed over once they're discarded:
        // what hears them mixes, which waits, and the server can't reuse a
        // fragment still peeked.
        let mut sound: Vec<f32> = Vec::new();
        stream
            .borrow_mut()
            .set_read_callback(Some(Box::new(move |_| {
                let Some(stream) = weak.upgrade() else { return };
                let mut stream = stream.borrow_mut();
                while let Ok(peeked) = stream.peek() {
                    match peeked {
                        PeekResult::Data(bytes) => {
                            // SAFETY: every bit pattern is a valid f32.
                            match unsafe { bytes.align_to::<f32>() } {
                                ([], samples, []) => sound.extend_from_slice(samples),
                                // A fragment that doesn't start on a float's
                                // alignment is read a sample at a time.
                                _ => sound.extend(
                                    bytes
                                        .as_chunks::<4>()
                                        .0
                                        .iter()
                                        .map(|&sample| f32::from_ne_bytes(sample)),
                                ),
                            }
                        }
                        PeekResult::Hole(_) => {}
                        PeekResult::Empty => break,
                    }
                    if stream.discard().is_err() {
                        break;
                    }
                }
                if !sound.is_empty() {
                    (into.borrow_mut())(Heard::Samples {
                        source: input,
                        samples: &sound,
                    });
                    sound.clear();
                }
            })));
        // About 10 ms at a time.
        let attributes = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: RATE / 100 * 2 * 4,
        };
        stream
            .borrow_mut()
            .connect_record(
                Some(&source.to_string()),
                Some(&attributes),
                StreamFlags::ADJUST_LATENCY | StreamFlags::DONT_MOVE,
            )
            .map_err(|error| anyhow!("{error}"))?;
        tracing::debug!(?process, "capturing an application's sound");
        Ok(stream)
    }

    /// Stops recording a playback stream.
    fn forget(streams: &mut Monitors, heard: &Shared, input: u32) {
        if let Some((_, stream)) = streams.remove(&input) {
            let mut stream = stream.borrow_mut();
            stream.set_read_callback(None);
            let _ = stream.disconnect();
            (heard.borrow_mut())(Heard::Stopped { source: input });
        }
    }
}
