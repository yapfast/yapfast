//! Discord voice's audio on this machine. LiveKit's device module only serves
//! its own calls, so Discord voice opens the chosen microphone and speakers
//! itself, through [`crate::audio_io`]. The microphone goes through WebRTC's
//! echo cancellation, DeepFilterNet's noise suppression (or RNNoise's), WebRTC's
//! gain control, Yapfast's leveling and the microphone's volume, and a gate
//! that speech opens; or, raw, as it comes, in mono or stereo
//! ([`crate::voice_modules`]).
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use livekit::webrtc::native::apm::AudioProcessingModule;
use tokio::sync::mpsc::UnboundedSender;
use yapfast_discord::voice::{CHANNELS, FRAME, Listener, Microphone, SAMPLE_RATE, Surplus, Track};

use crate::{
    audio_io::{LastingInput, LastingOutput},
    noise::{Denoiser, PAIR, Sent},
};

/// Whether Discord voice has audio on this platform yet.
pub const AVAILABLE: bool = crate::audio_io::AVAILABLE;

/// Someone counts as speaking for this long after their last loud frame.
const SPEAKING_HOLD: Duration = Duration::from_millis(300);
/// Frames quieter than this, in RMS dBFS, don't count as speech.
const SPEAKING_FLOOR: f32 = -50.0;

#[derive(Debug)]
pub enum VoiceEnd {
    Expired,
    Disconnected,
}

impl std::fmt::Display for VoiceEnd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Discord voice disconnected. Join again to reconnect.")
    }
}

impl std::error::Error for VoiceEnd {}

/// Hears a Discord call: mixes everyone into the speakers, with the
/// soundboard's sounds, and notes who spoke.
pub struct Hearing {
    output: Mutex<Option<SyncSender<Vec<i16>>>>,
    deafened: AtomicBool,
    heard: Mutex<HashMap<u64, Instant>>,
    sounds: Mutex<Vec<Playing>>,
    ended: UnboundedSender<VoiceEnd>,
}

/// A soundboard sound playing: 48 kHz interleaved stereo, how far it has
/// played, and its own volume.
struct Playing {
    samples: Vec<i16>,
    at: usize,
    volume: f32,
}

/// Sounds playing at once at most; another stops the oldest.
const SOUNDS_AT_ONCE: usize = 8;

impl Hearing {
    pub fn new(ended: UnboundedSender<VoiceEnd>) -> Self {
        Self {
            output: Mutex::default(),
            deafened: AtomicBool::new(false),
            heard: Mutex::default(),
            sounds: Mutex::default(),
            ended,
        }
    }

    pub fn set_output(&self, output: Option<SyncSender<Vec<i16>>>) {
        *self.output.lock().unwrap() = output;
    }

    /// Deafening stops the sounds playing, as in Discord.
    pub fn set_deafened(&self, deafened: bool) {
        self.deafened.store(deafened, Ordering::Relaxed);
        if deafened {
            self.sounds.lock().unwrap().clear();
        }
    }

    /// Plays a soundboard sound, 48 kHz interleaved stereo, at its own
    /// `volume` times the speakers'; not while deafened.
    pub fn play(&self, samples: Vec<i16>, volume: f32) {
        if self.deafened.load(Ordering::Relaxed) {
            return;
        }
        let mut sounds = self.sounds.lock().unwrap();
        if sounds.len() == SOUNDS_AT_ONCE {
            sounds.remove(0);
        }
        sounds.push(Playing {
            samples,
            at: 0,
            volume,
        });
    }

    /// The Discord users heard speaking just now.
    pub fn speaking(&self) -> Vec<u64> {
        let now = Instant::now();
        let mut heard = self.heard.lock().unwrap();
        heard.retain(|_, at| now.duration_since(*at) < SPEAKING_HOLD);
        heard.keys().copied().collect()
    }
}

impl Listener for Hearing {
    fn tick(&self, voices: &[(u64, &[i16])]) {
        let now = Instant::now();
        {
            let mut heard = self.heard.lock().unwrap();
            for (user, samples) in voices {
                if decibels(samples) > SPEAKING_FLOOR {
                    heard.insert(*user, now);
                }
            }
        }
        if self.deafened.load(Ordering::Relaxed) {
            return;
        }
        let output = self.output.lock().unwrap();
        let Some(output) = output.as_ref() else {
            return;
        };
        let volume = |user: u64| {
            let user = user.to_string();
            let heard = crate::volume::heard(crate::volume::Kind::Voice, &user);
            crate::volume::pan(&user).map(|side| side * heard)
        };
        let mut frame = spare_frame();
        let mut sounds = self.sounds.lock().unwrap();
        mix(
            voices,
            volume,
            &mut sounds,
            crate::volume::speakers(),
            &mut frame,
        );
        drop(sounds);
        // A full queue means the speakers are behind; dropping a frame keeps
        // the delay from growing.
        match output.try_send(frame) {
            Ok(()) => {}
            Err(TrySendError::Full(frame)) => recycle(frame),
            Err(TrySendError::Disconnected(frame)) => {
                tracing::warn!("Discord speakers stopped");
                recycle(frame);
            }
        }
    }

    fn disconnected(&self, _: &str) {
        let _ = self.ended.send(VoiceEnd::Disconnected);
    }

    fn invalidated(&self) {
        let _ = self.ended.send(VoiceEnd::Expired);
    }

    /// The call's thread decodes and mixes everyone each 20 ms; held up,
    /// the speakers run dry.
    fn on_call_thread(&self) {
        crate::audio_io::raise_thread_priority("call");
    }
}

/// Samples in one 20 ms frame of the call, interleaved stereo.
const FRAME_SAMPLES: usize = FRAME * CHANNELS as usize;

/// Frames the speakers played come back here to be mixed into again, so a
/// call doesn't allocate one every 20 ms. The queues they pass through bound
/// how many there are.
static SPARE: Mutex<Vec<Vec<i16>>> = Mutex::new(Vec::new());
/// More than the queues hold, so none is dropped in a call.
const SPARE_MOST: usize = 16;

fn spare_frame() -> Vec<i16> {
    let spare = SPARE.lock().unwrap().pop();
    spare.unwrap_or_else(|| vec![0; FRAME_SAMPLES])
}

fn recycle(frame: Vec<i16>) {
    let mut spare = SPARE.lock().unwrap();
    if spare.len() < SPARE_MOST {
        spare.push(frame);
    }
}

/// Sums everyone's 20 ms of interleaved stereo into `out`, each at the volume
/// chosen for them in the left and the right ear, and the next 20 ms of each
/// sound at its own volume times the `speakers'`, clipping at full scale.
/// Sounds that ended go.
fn mix(
    voices: &[(u64, &[i16])],
    volume: impl Fn(u64) -> [f32; 2],
    sounds: &mut Vec<Playing>,
    speakers: f32,
    out: &mut [i16],
) {
    let mut sum = [0f32; FRAME_SAMPLES];
    for (user, samples) in voices {
        let gains = volume(*user);
        if gains == [0.0; 2] {
            continue;
        }
        for (total, (sample, gain)) in sum.iter_mut().zip(samples.iter().zip(gains.iter().cycle()))
        {
            *total += f32::from(*sample) * gain;
        }
    }
    for sound in sounds.iter_mut() {
        let gain = sound.volume * speakers;
        let next = &sound.samples[sound.at.min(sound.samples.len())..];
        for (total, sample) in sum.iter_mut().zip(next) {
            *total += f32::from(*sample) * gain;
        }
        sound.at += FRAME_SAMPLES;
    }
    sounds.retain(|sound| sound.at < sound.samples.len());
    for (sample, total) in out.iter_mut().zip(sum) {
        *sample = total
            .round()
            .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    }
}

/// RMS level in dBFS.
fn decibels(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return -100.0;
    }
    let power = samples
        .iter()
        .map(|sample| (f32::from(*sample) / 32768.0).powi(2))
        .sum::<f32>()
        / samples.len() as f32;
    10.0 * power.max(1e-10).log10()
}

/// The gate opens on a block the suppressor takes for speech that's louder
/// than the sensitivity, in RMS dBFS after processing, or on any block this
/// many dB louder still, once [`OPEN_AFTER`] such blocks come in a row.
const NOT_SPEECH: f32 = 18.0;
/// What's left of a click comes out of DeepFilterNet louder than the
/// sensitivity, over two blocks since its frames overlap, and its speech
/// estimate takes it for speech: one such block opened the gate on 7 of 33
/// mouse clicks, two on 4. While open, one block holds it.
const OPEN_AFTER: u32 = 3;
/// It stays open this many 10 ms blocks after the last that would open it.
const GATE_HOLD: u32 = 40;
/// Blocks kept from before the gate opens and sent when it does: a word's
/// quiet start, such as an "h", comes before it's loud or clear enough to open
/// it. Speech goes out this much later while the gate stays open.
const BEFORE_OPENING: usize = 10;
/// The suppressor takes a few blocks to learn the noise, which passes
/// meanwhile, so the gate stays shut for this many after the microphone opens.
const WARM_UP: u32 = 20;

/// Sends the microphone only while someone talks, starting a little before.
struct Gate {
    /// The quietest speech it opens on, in RMS dBFS.
    sensitivity: f32,
    hold: u32,
    heard: u32,
    /// How many blocks in a row would have opened it.
    opening: u32,
    /// The last blocks while shut, oldest first.
    before: VecDeque<[f32; BLOCK]>,
    /// What the last block sends.
    sent: Vec<[f32; BLOCK]>,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            sensitivity: crate::noise::DEFAULT_SENSITIVITY,
            hold: 0,
            heard: 0,
            opening: 0,
            before: VecDeque::with_capacity(BEFORE_OPENING),
            sent: Vec::with_capacity(BEFORE_OPENING + 1),
        }
    }
}

impl Gate {
    fn is_open(&self) -> bool {
        self.hold > 0
    }

    /// Takes the next 10 ms block, with its level and whether the suppressor
    /// takes it for speech, and returns the blocks to send: none while closed,
    /// and on opening, those kept from before too.
    fn block(&mut self, samples: &[f32; BLOCK], level: f32, speech: bool) -> &[[f32; BLOCK]] {
        let was_open = self.is_open();
        self.heard = self.heard.saturating_add(1);
        let warm = self.heard > WARM_UP;
        let floor = if speech {
            self.sensitivity
        } else {
            self.sensitivity + NOT_SPEECH
        };
        self.opening = if warm && level > floor {
            self.opening.saturating_add(1)
        } else {
            0
        };
        if self.opening >= OPEN_AFTER || (self.opening > 0 && was_open) {
            self.hold = GATE_HOLD;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        self.sent.clear();
        if !self.is_open() {
            if self.before.len() == BEFORE_OPENING {
                self.before.pop_front();
            }
            self.before.push_back(*samples);
            return &self.sent;
        }
        if !was_open {
            self.sent.extend(self.before.drain(..));
        }
        self.sent.push(*samples);
        &self.sent
    }

    /// Takes the next block in push-to-talk, which sends it while `open`
    /// rather than when it hears speech, as Discord's does.
    fn pass(&mut self, samples: &[f32; BLOCK], open: bool) -> &[[f32; BLOCK]] {
        self.heard = self.heard.saturating_add(1);
        self.opening = 0;
        // Back in voice activation, the next block decides.
        self.hold = u32::from(open);
        self.before.clear();
        self.sent.clear();
        if open {
            self.sent.push(*samples);
        }
        &self.sent
    }
}

/// The playback side's copy of what it played, for echo cancellation.
pub type Reverse = Arc<Mutex<Receiver<Vec<i16>>>>;

/// Plays the call through the chosen speakers until dropped.
pub struct Speakers {
    stop: Arc<AtomicBool>,
}

impl Drop for Speakers {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The thread that runs a call's microphone, one [`capture`] after another.
/// Between them, while muted, it waits with the noise suppressor, which
/// isn't Send, so that unmuting or switching microphones doesn't load
/// DeepFilterNet again, 0.2 s of a core. It keeps the suppressor's 39 MiB
/// until the call drops it, which ends the thread.
#[derive(Default)]
pub struct MicrophoneThread(Mutex<Option<mpsc::Sender<CaptureRequest>>>);

/// What a capture needs, sent to the microphone thread.
struct CaptureRequest {
    microphone: Option<String>,
    /// The default in place of the microphone chosen.
    stands_in: bool,
    reverse: Reverse,
    out: Microphone,
    track: Track,
    state: Arc<CaptureState>,
    opened: mpsc::SyncSender<Result<()>>,
}

impl MicrophoneThread {
    /// Hands `request` to the thread, starting it if it isn't running.
    fn start(&self, request: CaptureRequest) -> Result<()> {
        let mut running = self.0.lock().unwrap();
        let request = match &*running {
            Some(requests) => match requests.send(request) {
                Ok(()) => return Ok(()),
                // A capture panicked and ended the thread.
                Err(mpsc::SendError(request)) => request,
            },
            None => request,
        };
        let (requests, waiting) = mpsc::channel::<CaptureRequest>();
        thread::Builder::new()
            .name("yapfast-discord-in".into())
            .spawn(move || {
                // Held up past the microphone's buffer by a game or a
                // stream's encoder, it loses audio, and the call sends
                // gaps: others hear a robotic voice.
                crate::audio_io::raise_capture_priority();
                let mut denoiser = None;
                for request in waiting {
                    denoiser = request.run(denoiser);
                }
            })
            .context("could not start the Discord microphone")?;
        let _ = requests.send(request);
        *running = Some(requests);
        Ok(())
    }
}

/// Sends the processed microphone to the call until dropped.
pub struct Capture {
    state: Arc<CaptureState>,
    track: Track,
}

/// Serializes the voice gate's changes to the track with stopping a capture.
#[derive(Default)]
struct CaptureState {
    stop: AtomicBool,
    talking: Mutex<bool>,
}

impl CaptureState {
    fn set_talking(&self, open: bool, set_playing: impl FnOnce(bool)) {
        let mut talking = self.talking.lock().unwrap();
        if !self.stop.load(Ordering::Relaxed) && *talking != open {
            *talking = open;
            set_playing(open);
        }
    }

    fn stop(&self, pause: impl FnOnce()) {
        let mut talking = self.talking.lock().unwrap();
        self.stop.store(true, Ordering::Relaxed);
        *talking = false;
        pause();
    }
}

impl Capture {
    /// Whether the voice gate is open: the microphone hears speech.
    pub fn talking(&self) -> bool {
        *self.state.talking.lock().unwrap()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.state.stop(|| {
            let _ = self.track.pause();
        });
    }
}

/// The Discord microphone's level as the voice gate hears it, after all the
/// processing, and whether the gate would be open: for setting the
/// sensitivity. It opens the microphone itself and sends nothing, so it works
/// outside calls and beside one. Can also play the processed input locally
/// to test the microphone, before the voice gate. Stops when dropped.
pub struct GateMeter {
    shared: Arc<MeterShared>,
}

struct MeterShared {
    /// RMS dBFS, as f32 bits, held a moment so speech reads steadily.
    level: AtomicU32,
    open: AtomicBool,
    stop: AtomicBool,
    failed: AtomicBool,
    playback_failed: AtomicBool,
    /// How many blocks in a row the microphone gave nothing at all.
    silent_blocks: AtomicU32,
}

impl GateMeter {
    /// Starts measuring `microphone`, a device id from
    /// [`crate::voice::State`], or the system default for `None`.
    /// With `listen`, plays it through `speaker` (or the default) as
    /// well, after the processing and before the gate. Tests
    /// (`test-fixtures`) open no device: it reads silence.
    pub fn start(microphone: Option<&str>, speaker: Option<&str>, listen: bool) -> Self {
        let shared = Arc::new(MeterShared {
            level: AtomicU32::new(f32::NEG_INFINITY.to_bits()),
            open: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            failed: AtomicBool::new(!AVAILABLE),
            playback_failed: AtomicBool::new(false),
            silent_blocks: AtomicU32::new(0),
        });
        if cfg!(feature = "test-fixtures") {
            return Self { shared };
        }
        let microphone = microphone.map(str::to_owned);
        // Keep capture independent of the speakers and bound preview latency.
        let playback = listen.then(|| {
            let (send, receive) = mpsc::sync_channel::<Vec<i16>>(4);
            // A stereo microphone plays back in stereo.
            let channels = crate::voice_modules::get().channels();
            let speaker = speaker.map(str::to_owned);
            let worker = shared.clone();
            let spawned = thread::Builder::new()
                .name("yapfast-mic-test-playback".into())
                .spawn(move || {
                    let result = (|| -> Result<()> {
                        crate::audio_io::raise_thread_priority("mic-test");
                        let mut output = crate::audio_io::Output::<i16>::open(
                            speaker.as_deref(),
                            "Yapfast microphone test",
                            SAMPLE_RATE,
                            channels,
                            Some(Duration::from_millis(30)),
                        )?;
                        while !worker.stop.load(Ordering::Relaxed) {
                            match receive.recv_timeout(Duration::from_millis(50)) {
                                Ok(mut block) => {
                                    if worker.stop.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    let volume = crate::volume::speakers();
                                    for sample in &mut block {
                                        *sample = (f32::from(*sample) * volume)
                                            .clamp(-32768.0, 32767.0)
                                            as i16;
                                    }
                                    output.write(&block)?;
                                }
                                Err(RecvTimeoutError::Timeout) => continue,
                                Err(RecvTimeoutError::Disconnected) => break,
                            }
                        }
                        output.flush();
                        Ok(())
                    })();
                    if result.is_err() {
                        worker.playback_failed.store(true, Ordering::Relaxed);
                    }
                });
            if spawned.is_err() {
                shared.playback_failed.store(true, Ordering::Relaxed);
            }
            send
        });
        let worker = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("yapfast-gate-meter".into())
            .spawn(move || {
                if let Err(error) = measure(microphone.as_deref(), &worker, playback) {
                    tracing::warn!(%error, "could not measure the Discord microphone");
                    worker.failed.store(true, Ordering::Relaxed);
                }
            });
        if spawned.is_err() {
            shared.failed.store(true, Ordering::Relaxed);
        }
        Self { shared }
    }

    /// In RMS dBFS; minus infinity before the first block.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Relaxed))
    }

    /// Whether the gate would be open, sending the microphone.
    pub fn sending(&self) -> bool {
        self.shared.open.load(Ordering::Relaxed)
    }

    /// The microphone could not be opened or stopped delivering sound.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

    /// The speakers playing the microphone back couldn't open, or
    /// stopped.
    pub fn playback_failed(&self) -> bool {
        self.shared.playback_failed.load(Ordering::Relaxed)
    }

    /// The microphone has given nothing at all for two seconds (200
    /// blocks of 10 ms), as a muted or wrong device does, which Discord's
    /// mic test says.
    pub fn no_input(&self) -> bool {
        self.shared.silent_blocks.load(Ordering::Relaxed) >= 200
    }
}

impl Drop for GateMeter {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// Frames waiting for the speakers; more than this and new ones are dropped.
const QUEUE: usize = 4;
/// What the speakers keep queued: three frames.
const SPEAKER_QUEUE: Duration = Duration::from_millis(60);
/// Roughly how late the microphone hears what the speakers played.
const ECHO_DELAY_MS: i32 = 60;
/// Capture works in WebRTC's 10 ms blocks, which are the suppressors'
/// frames too.
const BLOCK: usize = SAMPLE_RATE as usize / 100;
const _: () = assert!(BLOCK == crate::noise::BLOCK);
/// How long a block of the microphone lasts.
const BLOCK_TIME: Duration = Duration::from_millis(10);
/// The microphone has fallen behind once this much waits to be processed:
/// past what a device's larger packets or a thread waking late leave.
const BEHIND: Duration = Duration::from_millis(40);

/// Keeps the microphone's processing up with the microphone. Each block
/// should take no longer than the 10 ms it lasts; when a busy machine holds
/// the thread up, audio waits in the microphone's buffer, and once
/// [`BEHIND`] waits, the suppressor runs lightly until it's caught up.
/// Waiting longer, the buffer overflows and the call has nothing to send,
/// which others hear as a robotic voice; a few blocks passed with their
/// noise matter less.
#[derive(Default)]
struct Pace {
    /// About how much waits in the microphone's buffer.
    waiting: Duration,
    behind: bool,
    /// Times it fell behind, blocks run lightly in all, and the most that
    /// waited since it last fell behind, for the log.
    times: u32,
    light: u32,
    most: Duration,
}

impl Pace {
    /// Takes how long a block's read waited and how long its processing
    /// took, and says whether the next block runs lightly. A read that waits
    /// found the buffer empty; one that doesn't took what had waited, and
    /// meanwhile the microphone went on.
    fn note(&mut self, read: Duration, took: Duration) -> bool {
        self.waiting = if read >= Duration::from_millis(1) {
            took
        } else {
            (self.waiting + read + took).saturating_sub(BLOCK_TIME)
        };
        if !self.behind && self.waiting >= BEHIND {
            self.behind = true;
            self.times += 1;
            self.most = self.waiting;
            tracing::debug!(
                times = self.times,
                waiting_ms = self.waiting.as_millis() as u64,
                "the Discord microphone fell behind; suppressing noise lightly until it catches up"
            );
        } else if self.behind && self.waiting < BLOCK_TIME {
            self.behind = false;
            tracing::debug!(
                times = self.times,
                light_blocks = self.light,
                most_ms = self.most.as_millis() as u64,
                "the Discord microphone caught up"
            );
        }
        if self.behind {
            self.most = self.most.max(self.waiting);
            self.light += 1;
        }
        self.behind
    }
}

/// Opens the speakers and returns them with the queue that feeds them.
/// Every played frame also goes to `reverse` for echo cancellation.
pub fn speakers(
    speaker: Option<&str>,
    reverse: SyncSender<Vec<i16>>,
) -> Result<(Speakers, SyncSender<Vec<i16>>)> {
    let speaker = speaker.map(str::to_owned);
    let (frames, queue) = mpsc::sync_channel::<Vec<i16>>(QUEUE);
    let (opened, result) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    thread::Builder::new()
        .name("yapfast-discord-out".into())
        .spawn(move || {
            crate::audio_io::raise_thread_priority("speakers");
            // Speakers that go away, such as Bluetooth headphones, open
            // again when they come back.
            let stream = LastingOutput::<i16>::open(
                speaker.as_deref(),
                "Discord voice",
                SAMPLE_RATE,
                CHANNELS,
                Some(SPEAKER_QUEUE),
            );
            let mut stream = match stream {
                Ok(stream) => {
                    let _ = opened.send(Ok(()));
                    stream
                }
                Err(error) => {
                    let _ = opened.send(Err(error));
                    return;
                }
            };
            // The call's ticks run on the system's clock and the speakers
            // on their own, so frames come a little faster or slower than
            // they play: 50 ppm adds 90 ms in half an hour. What came while
            // the last frame was written waits here, and a quiet frame goes
            // while more wait than the ticks' unevenness needs.
            let mut waiting = VecDeque::with_capacity(QUEUE + 1);
            let mut surplus = Surplus::default();
            while !stopped.load(Ordering::Relaxed) {
                while let Ok(frame) = queue.try_recv() {
                    waiting.push_back(frame);
                    if waiting.len() > QUEUE
                        && let Some(oldest) = waiting.pop_front()
                    {
                        recycle(oldest);
                    }
                }
                let frame = match waiting.pop_front() {
                    Some(frame) => frame,
                    None => match queue.recv_timeout(Duration::from_millis(100)) {
                        Ok(frame) => frame,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => break,
                    },
                };
                surplus.note(waiting.len());
                if surplus.skips(|| decibels(&frame) < SPEAKING_FLOOR) {
                    recycle(frame);
                    continue;
                }
                stream.write(&frame);
                if let Err(TrySendError::Full(frame) | TrySendError::Disconnected(frame)) =
                    reverse.try_send(frame)
                {
                    recycle(frame);
                }
            }
            stream.drain();
        })
        .context("could not start Discord speakers")?;
    result
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| anyhow!("The speakers didn't open in time."))?
        .context("Could not open your speakers. Choose another device.")?;
    Ok((Speakers { stop }, frames))
}

/// The microphone's processing, block by block: WebRTC cancels echo and
/// filters out rumble, the chosen suppressor takes out noise and hears
/// speech, WebRTC controls the gain of what's left, and Yapfast levels it and
/// sets its volume. The gate decides what's sent.
struct Processing {
    echo: AudioProcessingModule,
    /// Takes out the room's reverb while asked to.
    dereverb: Option<crate::dereverb::Dereverb>,
    denoiser: Denoiser,
    gain: AudioProcessingModule,
    leveler: crate::leveling::Leveler,
    gate: Gate,
    /// Sends instead of the gate in push-to-talk.
    talk: crate::push_to_talk::Talk,
    /// A local microphone test is audible without a transmit key.
    preview: bool,
    /// The last block's level as the gate heard it, in RMS dBFS.
    level: f32,
    samples: [[f32; BLOCK]; PAIR],
    /// The blocks a pair sends, and how many of them each block of the pair
    /// sent.
    sent: Vec<[f32; BLOCK]>,
    sent_by: [usize; PAIR],
}

impl Processing {
    /// Takes up `denoiser` if it's the suppressor chosen.
    fn new(denoiser: Option<Denoiser>) -> Self {
        let mut echo = AudioProcessingModule::new(true, false, true, false);
        let _ = echo.set_stream_delay_ms(ECHO_DELAY_MS);
        let chosen = suppressor();
        Self {
            echo,
            dereverb: None,
            denoiser: denoiser
                .filter(|denoiser| denoiser.suppressor() == chosen)
                .unwrap_or_else(|| Denoiser::new(chosen, crate::noise::limit())),
            gain: AudioProcessingModule::new(false, true, false, false),
            leveler: crate::leveling::Leveler::default(),
            gate: Gate::default(),
            talk: crate::push_to_talk::Talk::default(),
            preview: false,
            level: f32::NEG_INFINITY,
            samples: [[0.0; BLOCK]; PAIR],
            sent: Vec::with_capacity(BEFORE_OPENING + PAIR),
            sent_by: [0; PAIR],
        }
    }

    /// Notes what the speakers played, for echo cancellation.
    fn played(&mut self, frame: &mut [i16]) {
        let _ = self
            .echo
            .process_reverse_stream(frame, SAMPLE_RATE as i32, i32::from(CHANNELS));
    }

    /// Cancels the echo in 10 ms of mono microphone, in place, as it's
    /// read, between what the speakers played before and after it.
    fn hear(&mut self, block: &mut [i16]) {
        if crate::certified::cancels_echo() {
            return;
        }
        let _ = self.echo.process_stream(block, SAMPLE_RATE as i32, 1);
    }

    /// Processes two blocks of mono microphone that [`Self::hear`] took, in
    /// place, and returns the blocks to send, as f32 in full scale: none
    /// while the gate is shut, or in push-to-talk while the key is up. Push
    /// to talk and push to mute go by the key as the pair comes, and send
    /// both blocks or neither, so what's sent starts and ends with a whole
    /// pair, as the call's 20 ms frames do. `lightly`, the suppressor does
    /// only what it must, to catch up ([`Pace`]).
    fn pair(&mut self, blocks: &mut [[i16; BLOCK]; PAIR], lightly: bool) -> &[[f32; BLOCK]] {
        let chosen = suppressor();
        if self.denoiser.suppressor() != chosen {
            tracing::info!(?chosen, "Discord microphone switches noise suppression");
            self.denoiser = Denoiser::new(chosen, crate::noise::limit());
        }
        self.denoiser.limit(crate::noise::limit());
        let dereverb = crate::noise::dereverb();
        if !dereverb {
            self.dereverb = None;
        }
        for (samples, block) in self.samples.iter_mut().zip(blocks.iter()) {
            for (value, sample) in samples.iter_mut().zip(block) {
                *value = f32::from(*sample);
            }
            if dereverb {
                self.dereverb
                    .get_or_insert_with(crate::dereverb::Dereverb::new)
                    .block(samples);
            }
        }
        let talking = keys(&mut self.talk);
        let sent = match talking {
            None => Sent::Gated,
            Some(true) => Sent::Always,
            // DeepFilterNet silences unsent audio internally. The local
            // preview must remain audible while the transmit key is up.
            Some(false) if self.preview => Sent::Always,
            Some(false) => Sent::Never,
        };
        let speech = self.denoiser.pair(&mut self.samples, sent, lightly);
        self.gate.sensitivity = crate::noise::sensitivity();
        self.sent.clear();
        for (((block, samples), speech), sent_by) in blocks
            .iter_mut()
            .zip(&mut self.samples)
            .zip(speech)
            .zip(&mut self.sent_by)
        {
            for (sample, value) in block.iter_mut().zip(samples.iter()) {
                *sample = value.clamp(-32768.0, 32767.0) as i16;
            }
            let own_gain = crate::certified::controls_gain();
            if !own_gain && crate::leveling::gain_control() {
                let _ = self.gain.process_stream(block, SAMPLE_RATE as i32, 1);
            }
            // The gate hears the voice at its volume, as it's sent, but
            // before leveling, which could lift noise past it.
            let volume = crate::volume::microphone();
            let level = decibels(block) + 20.0 * volume.log10();
            self.level = level;
            for (value, sample) in samples.iter_mut().zip(block.iter()) {
                *value = f32::from(*sample);
            }
            self.leveler.process(
                samples,
                SAMPLE_RATE,
                crate::leveling::enabled() && !own_gain,
                volume,
            );
            for (sample, value) in block.iter_mut().zip(samples.iter()) {
                *sample = value.clamp(-32768.0, 32767.0) as i16;
            }
            for value in samples.iter_mut() {
                *value /= 32768.0;
            }
            let sent = match talking {
                Some(sending) => self.gate.pass(samples, sending),
                None => self.gate.block(samples, level, speech),
            };
            *sent_by = sent.len();
            self.sent.extend_from_slice(sent);
        }
        &self.sent
    }
}

/// The suppressor chosen, unless the microphone takes out noise itself.
fn suppressor() -> crate::noise::Suppressor {
    if crate::certified::suppresses_noise() {
        crate::noise::Suppressor::Off
    } else {
        crate::noise::chosen()
    }
}

/// What the keys say of a pair: `Some(true)` sends it, `Some(false)` doesn't,
/// and `None` leaves it to the voice gate. Push to talk sends while its key
/// is down and for the release delay after; a push-to-mute key held sends
/// nothing in either mode.
fn keys(talk: &mut crate::push_to_talk::Talk) -> Option<bool> {
    let muting = crate::push_to_talk::muting();
    if crate::push_to_talk::on() {
        let (held, delay) = (
            crate::push_to_talk::held(),
            crate::push_to_talk::release_delay_ms(),
        );
        // Each block counts toward the release delay.
        let talking = [(); PAIR].map(|()| talk.block(held, delay));
        Some(talking.contains(&true) && !muting)
    } else {
        muting.then_some(false)
    }
}

/// Raises a block of the microphone by `gain`, clipping at full scale, as
/// the boost does before anything else hears it.
fn boost(block: &mut [i16], gain: f32) {
    if gain == 1.0 {
        return;
    }
    for sample in block {
        *sample = (f32::from(*sample) * gain).clamp(-32768.0, 32767.0) as i16;
    }
}

/// The raw microphone: sent as it comes, mono or interleaved stereo, at its
/// volume and no more, while the keys allow. Nothing listens for speech, so
/// in voice activity it's always sent.
#[derive(Default)]
struct Raw {
    talk: crate::push_to_talk::Talk,
    /// The last pair's level, in RMS dBFS at its volume.
    level: f32,
    /// What the last pair sends, in full scale.
    samples: Vec<f32>,
}

impl Raw {
    /// Takes a pair of 10 ms blocks, interleaved, and returns them to send
    /// as the keys say, or with the key up too for the mic test's
    /// `preview`.
    fn take(&mut self, pair: &[i16], preview: bool) -> Option<&[f32]> {
        let sending = keys(&mut self.talk).unwrap_or(true) || preview;
        self.pair(pair, sending, crate::volume::microphone())
    }

    /// The pair at `volume`, in full scale, if `sending`.
    fn pair(&mut self, pair: &[i16], sending: bool, volume: f32) -> Option<&[f32]> {
        self.level = decibels(pair) + 20.0 * volume.log10();
        self.samples.clear();
        self.samples.extend(
            pair.iter()
                .map(|sample| (f32::from(*sample) * volume / 32768.0).clamp(-1.0, 1.0)),
        );
        sending.then_some(&self.samples[..])
    }
}

/// Runs the microphone through a call's processing for [`GateMeter`]
/// until it stops. The level falls 90 dB a second, as the input menu's
/// does, and rises at once.
fn measure(
    microphone: Option<&str>,
    shared: &MeterShared,
    playback: Option<SyncSender<Vec<i16>>>,
) -> Result<()> {
    if playback.is_some() {
        crate::audio_io::raise_capture_priority();
    }
    // Voice settings start the meter again when these change.
    let modules = crate::voice_modules::get();
    let channels = modules.channels();
    let mut stream = open_microphone(microphone, false, channels)?;
    if !modules.processed() {
        return measure_raw(&mut stream, shared, playback, channels);
    }
    let mut processing = Processing::new(None);
    processing.preview = playback.is_some();
    let mut blocks = [[0i16; BLOCK]; PAIR];
    let mut shown = f32::NEG_INFINITY;
    let mut silent = 0u32;
    while !shared.stop.load(Ordering::Relaxed) {
        let gain = crate::voice_modules::get().boost();
        for block in &mut blocks {
            stream.read(block);
            boost(block, gain);
            // Nothing at all from the device, as a muted or wrong one
            // gives, before the processing makes its own quiet.
            silent = if block.iter().all(|sample| *sample == 0) {
                silent.saturating_add(1)
            } else {
                0
            };
            processing.hear(block);
        }
        processing.pair(&mut blocks, false);
        // Heard even in push to talk, or with the gate shut.
        if let Some(playback) = &playback
            && !shared.stop.load(Ordering::Relaxed)
        {
            for block in &blocks {
                let _ = playback.try_send(block.to_vec());
            }
        }
        shared.silent_blocks.store(silent, Ordering::Relaxed);
        // Two blocks' fall.
        shown = processing.level.max(shown - 1.8);
        shared.level.store(shown.to_bits(), Ordering::Relaxed);
        shared
            .open
            .store(processing.gate.is_open(), Ordering::Relaxed);
    }
    Ok(())
}

/// [`measure`] for the raw microphone: its level as it's sent, and whether
/// the keys send it.
fn measure_raw(
    stream: &mut LastingInput<i16>,
    shared: &MeterShared,
    playback: Option<SyncSender<Vec<i16>>>,
    channels: u16,
) -> Result<()> {
    let mut raw = Raw::default();
    let mut pair = vec![0i16; PAIR * BLOCK * usize::from(channels)];
    let mut shown = f32::NEG_INFINITY;
    let mut silent = 0u32;
    while !shared.stop.load(Ordering::Relaxed) {
        let gain = crate::voice_modules::get().boost();
        for block in pair.chunks_mut(BLOCK * usize::from(channels)) {
            stream.read(block);
            silent = if block.iter().all(|sample| *sample == 0) {
                silent.saturating_add(1)
            } else {
                0
            };
            boost(block, gain);
        }
        let sending = raw.take(&pair, playback.is_some()).is_some();
        if let Some(playback) = &playback
            && !shared.stop.load(Ordering::Relaxed)
        {
            for block in pair.chunks(BLOCK * usize::from(channels)) {
                let _ = playback.try_send(block.to_vec());
            }
        }
        shared.silent_blocks.store(silent, Ordering::Relaxed);
        shown = raw.level.max(shown - 1.8);
        shared.level.store(shown.to_bits(), Ordering::Relaxed);
        shared.open.store(sending, Ordering::Relaxed);
    }
    Ok(())
}

/// Opens the microphone on `thread` and sends its processed audio while
/// someone talks: the track plays while the gate is open and pauses
/// otherwise, so Discord shows speaking only during speech. `stands_in` is
/// the default opened in place of the one chosen.
pub fn capture(
    thread: &MicrophoneThread,
    microphone: Option<&str>,
    stands_in: bool,
    reverse: Reverse,
    out: Microphone,
    track: Track,
) -> Result<Capture> {
    // A successful send must mean the caller received the microphone in
    // time. A buffered reply could succeed just as recv_timeout gives up.
    let (opened, result) = mpsc::sync_channel(0);
    let state = Arc::new(CaptureState::default());
    thread.start(CaptureRequest {
        microphone: microphone.map(str::to_owned),
        stands_in,
        reverse,
        out,
        track: track.clone(),
        state: state.clone(),
        opened,
    })?;
    wait_for_microphone(result, &state.stop, Duration::from_secs(5))?;
    Ok(Capture { state, track })
}

fn wait_for_microphone(
    result: Receiver<Result<()>>,
    stop: &AtomicBool,
    wait: Duration,
) -> Result<()> {
    result
        .recv_timeout(wait)
        .map_err(|_| {
            stop.store(true, Ordering::Relaxed);
            anyhow!("The microphone didn't open in time.")
        })?
        .context("Could not open your microphone. Check permissions or choose another device.")
}

/// Skip an expired request still in the queue. If the device opened too
/// late, drop the stream before reading a single sample.
fn open_for_capture<T>(
    stop: &AtomicBool,
    opened: &SyncSender<Result<()>>,
    open: impl FnOnce() -> Result<T>,
) -> Option<T> {
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    match open() {
        Ok(stream) => {
            opened.send(Ok(())).ok()?;
            Some(stream)
        }
        Err(error) => {
            let _ = opened.send(Err(error));
            None
        }
    }
}

impl CaptureRequest {
    /// Captures until stopped, with `denoiser` if it's the suppressor
    /// chosen, and returns the one it used, or `denoiser` if the microphone
    /// didn't open.
    fn run(self, denoiser: Option<Denoiser>) -> Option<Denoiser> {
        let mut channels = crate::voice_modules::get().channels();
        let Some(mut stream) = open_for_capture(&self.state.stop, &self.opened, || {
            open_microphone(self.microphone.as_deref(), self.stands_in, channels)
        }) else {
            return denoiser;
        };
        // The modules aren't Send, so they live on this thread.
        let mut processing = Processing::new(denoiser);
        let reverse = self.reverse.lock().unwrap();
        // Drop what played before the microphone opened.
        while let Ok(played) = reverse.try_recv() {
            recycle(played);
        }
        let mut blocks = [[0i16; BLOCK]; PAIR];
        let mut pace = Pace::default();
        let mut lightly = false;
        let mut raw = Raw::default();
        let mut raw_pair = Vec::new();
        // The channels last asked for, opened or not, so a microphone that
        // won't open in stereo isn't asked again every block.
        let mut asked = channels;
        let mut sending = false;
        let mut processed = true;
        while !self.state.stop.load(Ordering::Relaxed) {
            let modules = crate::voice_modules::get();
            if modules.channels() != asked {
                asked = modules.channels();
                match open_microphone(self.microphone.as_deref(), self.stands_in, asked) {
                    Ok(opened) => {
                        stream = opened;
                        channels = asked;
                        tracing::info!(channels, "the Discord microphone opened again");
                    }
                    Err(error) => tracing::warn!(
                        %error,
                        channels = asked,
                        "the Discord microphone keeps its channels"
                    ),
                }
            }
            let gain = modules.boost();
            // Processing hears one channel; a stereo microphone goes raw.
            let open = if modules.processed() && channels == 1 {
                if !processed {
                    // Back from raw, the gate starts as when the microphone
                    // opens: what it kept from before going raw, maybe
                    // minutes old, would go out ahead of the next word.
                    processing.gate = Gate::default();
                    processed = true;
                }
                let mut times = [(Duration::ZERO, Instant::now()); PAIR];
                for (block, time) in blocks.iter_mut().zip(&mut times) {
                    let reading = Instant::now();
                    stream.read(block);
                    let read = Instant::now();
                    boost(block, gain);
                    while let Ok(mut played) = reverse.try_recv() {
                        processing.played(&mut played);
                        recycle(played);
                    }
                    processing.hear(block);
                    *time = (read - reading, read);
                }
                let sent = processing.pair(&mut blocks, lightly);
                // The gate sends while it's open.
                let open = !sent.is_empty();
                if open && !sending {
                    self.out.clear();
                }
                for samples in sent {
                    self.out.push(samples);
                }
                let [(first_read, first), (second_read, second)] = times;
                pace.note(first_read, second - first - second_read);
                lightly = pace.note(second_read, second.elapsed());
                open
            } else {
                processed = false;
                raw_pair.resize(PAIR * BLOCK * usize::from(channels), 0);
                for block in raw_pair.chunks_mut(BLOCK * usize::from(channels)) {
                    stream.read(block);
                    boost(block, gain);
                }
                // What played isn't heard for echo, but mustn't pile up.
                while let Ok(played) = reverse.try_recv() {
                    recycle(played);
                }
                let sent = raw.take(&raw_pair, false);
                let open = sent.is_some();
                if open && !sending {
                    self.out.clear();
                }
                match sent {
                    Some(samples) if channels == 2 => self.out.push_stereo(samples),
                    Some(samples) => self.out.push(samples),
                    None => {}
                }
                open
            };
            if open != sending {
                sending = open;
                self.state.set_talking(open, |playing| {
                    let _ = if playing {
                        self.track.play()
                    } else {
                        self.track.pause()
                    };
                });
            }
        }
        Some(processing.denoiser)
    }
}

/// Runs a recording through the microphone's processing: raw mono 16-bit
/// 48 kHz from `YAPFAST_AUDIO_IN`, written processed to `YAPFAST_AUDIO_OUT`, and
/// what was sent to `YAPFAST_AUDIO_SENT`, with silence where the gate was
/// closed. `YAPFAST_SUPPRESSOR` chooses the suppressor (`rnnoise`, `off`), and
/// `YAPFAST_NOISE_LIMIT` limits its attenuation, in dB. `YAPFAST_AUDIO_FAR`, raw
/// mono 16-bit 48 kHz as long as the input, is what the speakers played,
/// for echo cancellation, given a 20 ms stereo frame at a time as a call
/// gives it; then `YAPFAST_AUDIO_ECHOED` gets the microphone with only echo
/// cancelled. `YAPFAST_LEVELING=off` turns off evening out the voice.
/// `YAPFAST_NOISE_LIFT=off` leaves a quiet microphone as it is for
/// DeepFilterNet; a number is the lift in dB it starts from, as one kept from
/// an earlier call.
/// `YAPFAST_PUSH_TO_TALK`, a byte for each block, not 0 while the key is
/// down, puts the microphone in push-to-talk.
#[test]
#[ignore = "needs YAPFAST_AUDIO_IN and YAPFAST_AUDIO_OUT"]
fn processes_a_recording() {
    if let Ok(name) = std::env::var("YAPFAST_SUPPRESSOR") {
        crate::noise::set(serde_json::from_value(name.into()).unwrap());
    }
    if let Ok(limit) = std::env::var("YAPFAST_NOISE_LIMIT") {
        crate::noise::set_limit(limit.parse().unwrap());
    }
    if std::env::var("YAPFAST_DEREVERB").is_ok_and(|value| value == "on") {
        crate::noise::set_dereverb(true);
    }
    if std::env::var("YAPFAST_DECLICK").is_ok_and(|value| value == "off") {
        crate::noise::set_declick(false);
    }
    if std::env::var("YAPFAST_LEVELING").is_ok_and(|value| value == "off") {
        crate::leveling::set_enabled(false);
    }
    match std::env::var("YAPFAST_NOISE_LIFT").as_deref() {
        Ok("off") => crate::noise::set_lifting(false),
        Ok(lift) => crate::noise::set_lift(lift.parse().unwrap()),
        Err(_) => {}
    }
    let input = std::fs::read(std::env::var("YAPFAST_AUDIO_IN").unwrap()).unwrap();
    let read = |name| -> Vec<i16> {
        std::fs::read(std::env::var(name).unwrap())
            .unwrap()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect()
    };
    let far = std::env::var("YAPFAST_AUDIO_FAR")
        .is_ok()
        .then(|| read("YAPFAST_AUDIO_FAR"));
    let keys = std::env::var("YAPFAST_PUSH_TO_TALK")
        .ok()
        .map(|path| std::fs::read(path).unwrap());
    crate::push_to_talk::set_on(keys.is_some());
    // The same echo cancellation alone, to hear what it leaves.
    let mut echo = AudioProcessingModule::new(true, false, true, false);
    let mut echoed = Vec::new();
    let mut processing = Processing::new(None);
    let (mut processed, mut sent) = (Vec::new(), Vec::new());
    let (mut opened, mut blocks, mut was_open) = (0, 0, false);
    let mut took = std::time::Duration::ZERO;
    for bytes in input.as_chunks::<{ PAIR * BLOCK * 2 }>().0 {
        let mut pair = [[0i16; BLOCK]; PAIR];
        for (sample, bytes) in pair
            .as_flattened_mut()
            .iter_mut()
            .zip(bytes.as_chunks::<2>().0.iter())
        {
            *sample = i16::from_le_bytes([bytes[0], bytes[1]]);
        }
        for (index, block) in pair.iter_mut().enumerate() {
            let at = blocks as usize + index;
            if let Some(far) = &far
                && at.is_multiple_of(2)
            {
                let start = at * BLOCK;
                let mut frame: Vec<i16> = far[start.min(far.len())..(start + FRAME).min(far.len())]
                    .iter()
                    .flat_map(|sample| [*sample, *sample])
                    .collect();
                frame.resize(FRAME * 2, 0);
                processing.played(&mut frame.clone());
                let _ = echo.process_reverse_stream(&mut frame, SAMPLE_RATE as i32, 2);
                let mut alone = *block;
                let _ = echo.process_stream(&mut alone, SAMPLE_RATE as i32, 1);
                echoed.extend(alone);
            } else if far.is_some() {
                let mut alone = *block;
                let _ = echo.process_stream(&mut alone, SAMPLE_RATE as i32, 1);
                echoed.extend(alone);
            }
            processing.hear(block);
        }
        // The key as the pair's last block comes, as the microphone's
        // thread reads it.
        if let Some(keys) = &keys {
            let last = blocks as usize + PAIR - 1;
            crate::push_to_talk::hold(keys.get(last).is_some_and(|key| *key != 0));
        }
        let started = std::time::Instant::now();
        let out = processing.pair(&mut pair, false).to_vec();
        took += started.elapsed();
        // A block that sent something found the gate open.
        for (index, &count) in processing.sent_by.iter().enumerate() {
            let at = (blocks as usize + index) as f32 / 100.0;
            if count > 0 && !was_open {
                opened += 1;
                println!("opened at {at:.2} s, sending {count} blocks");
            }
            if count == 0 && was_open {
                println!("closed at {at:.2} s");
            }
            was_open = count > 0;
        }
        blocks += PAIR as u32;
        processed.extend(
            pair.as_flattened()
                .iter()
                .flat_map(|sample| sample.to_le_bytes()),
        );
        // Silence where a block sent nothing, so the file keeps time.
        let mut out = out.iter();
        for &count in &processing.sent_by {
            if count == 0 {
                sent.extend(std::iter::repeat_n(0u8, BLOCK * 2));
            }
            for samples in out.by_ref().take(count) {
                sent.extend(samples.iter().flat_map(|value| {
                    ((value * 32768.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes()
                }));
            }
        }
    }
    println!(
        "{blocks} blocks, the gate opened {opened} times, {:?} a block",
        took / blocks
    );
    #[cfg(feature = "deep-filter")]
    println!(
        "the microphone ended lifted {:.1} dB",
        processing.denoiser.lifted()
    );
    std::fs::write(std::env::var("YAPFAST_AUDIO_OUT").unwrap(), processed).unwrap();
    if let Ok(path) = std::env::var("YAPFAST_AUDIO_SENT") {
        std::fs::write(path, sent).unwrap();
    }
    if let Ok(path) = std::env::var("YAPFAST_AUDIO_ECHOED") {
        let bytes: Vec<u8> = echoed
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        std::fs::write(path, bytes).unwrap();
    }
}

/// Opens the microphone in `channels` in 10 ms blocks, to open again if it
/// goes away and comes back.
fn open_microphone(
    microphone: Option<&str>,
    stands_in: bool,
    channels: u16,
) -> Result<LastingInput<i16>> {
    LastingInput::open(
        microphone,
        stands_in,
        "Discord microphone",
        SAMPLE_RATE,
        channels,
        Duration::from_millis(10),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_capture_cannot_resume_the_track() {
        let state = CaptureState::default();
        let playing = AtomicBool::new(false);
        // The worker has finished processing speech, but mute reaches the
        // track before the worker can open its gate.
        state.stop(|| playing.store(false, Ordering::Relaxed));
        state.set_talking(true, |open| playing.store(open, Ordering::Relaxed));
        assert!(!playing.load(Ordering::Relaxed));
        assert!(!*state.talking.lock().unwrap());
    }

    #[test]
    fn muting_during_a_gate_transition_leaves_the_track_paused() {
        let state = CaptureState::default();
        let playing = AtomicBool::new(false);
        let (opening, opened) = mpsc::sync_channel(0);
        let (resume, resumed) = mpsc::sync_channel(0);
        thread::scope(|scope| {
            let state = &state;
            let playing = &playing;
            scope.spawn(move || {
                state.set_talking(true, |open| {
                    opening.send(()).unwrap();
                    resumed.recv().unwrap();
                    playing.store(open, Ordering::Relaxed);
                });
            });
            opened.recv().unwrap();
            scope.spawn(move || state.stop(|| playing.store(false, Ordering::Relaxed)));
            resume.send(()).unwrap();
        });
        assert!(!playing.load(Ordering::Relaxed));
        assert!(!*state.talking.lock().unwrap());
    }

    #[test]
    fn a_timed_out_microphone_never_starts_capturing() {
        let (opened, result) = mpsc::sync_channel(0);
        let stop = AtomicBool::new(false);
        let stream = open_for_capture(&stop, &opened, || {
            // The caller times out while the device is still opening.
            assert!(wait_for_microphone(result, &stop, Duration::ZERO).is_err());
            Ok(())
        });
        assert!(stream.is_none());

        // The same timeout while queued skips opening the device at all.
        let stream = open_for_capture(&stop, &opened, || -> Result<()> {
            panic!("opened a microphone after timeout");
        });
        assert!(stream.is_none());
    }

    #[test]
    fn without_gain_control_the_microphone_goes_out_as_loud_as_it_came() {
        let _alone = crate::voice_settings::alone();
        crate::noise::set(crate::noise::Suppressor::Off);
        let mut processing = Processing::new(None);
        let mut time = 0.0f32;
        // Two seconds of a quiet tone: how much louder it ends.
        let mut raised = || {
            let mut last = (0.0, 0.0);
            for _ in 0..100 {
                let mut blocks = [[0i16; BLOCK]; PAIR];
                for sample in blocks.as_flattened_mut() {
                    *sample = ((time * 300.0 * std::f32::consts::TAU).sin() * 1_000.0) as i16;
                    time = (time + 1.0 / SAMPLE_RATE as f32).fract();
                }
                let came = decibels(&blocks[1]);
                processing.pair(&mut blocks, false);
                last = (came, decibels(&blocks[1]));
            }
            last.1 - last.0
        };
        assert!(raised() > 1.0, "WebRTC raises it");
        crate::leveling::set_gain_control(false);
        assert_eq!(raised(), 0.0);
    }

    #[test]
    fn mixing_adds_voices_and_clips() {
        let loud = vec![30_000i16; FRAME * 2];
        let quiet = vec![100i16; FRAME * 2];
        let as_they_come = |_| [1.0; 2];
        let mixed = |voices: &[(u64, &[i16])], volume: &dyn Fn(u64) -> [f32; 2]| {
            let mut out = vec![1i16; FRAME * 2];
            mix(voices, volume, &mut Vec::new(), 1.0, &mut out);
            out
        };
        assert_eq!(
            mixed(&[(1, &loud), (2, &loud), (3, &quiet)], &as_they_come)[0],
            i16::MAX
        );
        assert_eq!(mixed(&[(3, &quiet)], &as_they_come)[0], 100);
        assert!(mixed(&[], &as_they_come).iter().all(|sample| *sample == 0));
        // Each voice at its own volume.
        let chosen = |user| if user == 3 { [1.5; 2] } else { [0.0; 2] };
        assert_eq!(mixed(&[(1, &loud), (3, &quiet)], &chosen)[0], 150);
        // In the ear it was placed.
        let placed = mixed(&[(3, &quiet)], &|_| [0.0, 0.5]);
        assert_eq!(placed[placed.len() - 2..], [0, 50]);
    }

    #[test]
    fn sounds_play_into_the_mix_until_they_end() {
        // A sound a frame and a half long, at half its volume and the
        // speakers' half.
        let mut sounds = vec![Playing {
            samples: vec![4000; FRAME_SAMPLES * 3 / 2],
            at: 0,
            volume: 0.5,
        }];
        let quiet = vec![100i16; FRAME_SAMPLES];
        let mut out = vec![0i16; FRAME_SAMPLES];
        mix(&[(3, &quiet)], |_| [1.0; 2], &mut sounds, 0.5, &mut out);
        assert!(out.iter().all(|sample| *sample == 1100));
        mix(&[], |_| [1.0; 2], &mut sounds, 0.5, &mut out);
        assert_eq!(out[FRAME_SAMPLES / 2 - 1], 1000);
        assert_eq!(out[FRAME_SAMPLES / 2], 0);
        assert!(sounds.is_empty(), "the sound ended");
    }

    #[test]
    fn the_raw_microphone_goes_out_as_it_came() {
        // Interleaved stereo, left then right, each 16-bit sample as the
        // same value in full scale: nothing filters, gates or levels it.
        let pair: Vec<i16> = (0..PAIR * BLOCK * 2)
            .map(|at| {
                if at % 2 == 0 {
                    (at as i16).wrapping_mul(7)
                } else {
                    -1_000
                }
            })
            .collect();
        let mut raw = Raw::default();
        let sent = raw
            .pair(&pair, true, 1.0)
            .expect("voice activity sends")
            .to_vec();
        assert_eq!(sent.len(), pair.len());
        for (sample, value) in pair.iter().zip(&sent) {
            assert_eq!(*value, f32::from(*sample) / 32768.0);
        }
        // Silence stays silence, with no gate holding it back or noise
        // added.
        let silent = vec![0i16; PAIR * BLOCK];
        assert!(
            raw.pair(&silent, true, 1.0)
                .unwrap()
                .iter()
                .all(|value| *value == 0.0)
        );
        assert_eq!(raw.level, -100.0);
        // The key up sends nothing; the volume still applies, clipping at
        // full scale.
        assert!(raw.pair(&pair, false, 1.0).is_none());
        let loud = raw.pair(&[16_384, -32_768], true, 4.0).unwrap();
        assert_eq!(loud, [1.0, -1.0]);
    }

    #[test]
    fn the_boost_raises_and_clips() {
        let mut block = [100i16, -100, 20_000, -20_000, 0];
        boost(&mut block, 1.0);
        assert_eq!(block, [100, -100, 20_000, -20_000, 0], "none leaves it");
        boost(&mut block, 10.0);
        assert_eq!(block, [1_000, -1_000, 32_767, -32_768, 0]);
    }

    #[test]
    fn the_gate_opens_on_speech_with_what_came_just_before() {
        let mut gate = Gate::default();
        let block = |value: f32| [value; BLOCK];
        for _ in 0..WARM_UP {
            assert!(
                gate.block(&block(0.0), -20.0, true).is_empty(),
                "warming up"
            );
        }
        for index in 0..15 {
            assert!(
                gate.block(&block(index as f32), -70.0, true).is_empty(),
                "too quiet to be speech"
            );
            assert!(!gate.is_open());
        }
        // A soft start the suppressor hears as speech opens it after a few
        // blocks, with the 100 ms before.
        let opened = 15 + OPEN_AFTER - 1;
        for index in 15..opened {
            assert!(gate.block(&block(index as f32), -50.0, true).is_empty());
        }
        let firsts: Vec<f32> = gate
            .block(&block(opened as f32), -50.0, true)
            .iter()
            .map(|samples| samples[0])
            .collect();
        assert!(gate.is_open());
        assert_eq!(
            firsts,
            (opened - BEFORE_OPENING as u32..=opened)
                .map(|index| index as f32)
                .collect::<Vec<_>>()
        );
        // Then one block at a time, through a pause shorter than the hold.
        for index in 0..GATE_HOLD - 1 {
            assert_eq!(gate.block(&block(0.0), -70.0, false).len(), 1, "{index}");
        }
        assert!(gate.block(&block(0.0), -70.0, false).is_empty());
        assert!(!gate.is_open());
        // Loud noise opens it whatever the suppressor says; quiet noise doesn't.
        assert!(gate.block(&block(0.0), -55.0, false).is_empty());
        for _ in 1..OPEN_AFTER {
            assert!(gate.block(&block(1.0), -30.0, false).is_empty());
        }
        // With the block that shut it and the quiet noise.
        assert_eq!(
            gate.block(&block(1.0), -30.0, false).len(),
            OPEN_AFTER as usize + 2
        );
    }

    #[test]
    fn a_click_alone_doesnt_open_the_gate() {
        let mut gate = Gate::default();
        let block = [0.0; BLOCK];
        for _ in 0..WARM_UP {
            gate.block(&block, -100.0, false);
        }
        // Blocks taken for speech, or loud ones, one fewer than open it, then
        // quiet.
        for (level, speech) in [(-40.0, true), (-20.0, false)] {
            for _ in 1..OPEN_AFTER {
                assert!(gate.block(&block, level, speech).is_empty());
            }
            assert!(gate.block(&block, -70.0, false).is_empty());
            assert!(!gate.is_open());
        }
    }

    #[test]
    fn the_sensitivity_sets_how_loud_sound_must_be_to_open_the_gate() {
        let mut gate = Gate {
            sensitivity: -30.0,
            ..Gate::default()
        };
        let block = [0.0; BLOCK];
        for _ in 0..WARM_UP {
            gate.block(&block, -100.0, false);
        }
        // Enough blocks of each to open it. Speech must be louder than the
        // sensitivity, and other sounds 18 dB louder still.
        let opens = |gate: &mut Gate, level, speech| {
            for _ in 1..OPEN_AFTER {
                gate.block(&block, level, speech);
            }
            !gate.block(&block, level, speech).is_empty()
        };
        assert!(!opens(&mut gate, -35.0, true));
        assert!(!opens(&mut gate, -15.0, false));
        assert!(opens(&mut gate, -25.0, true));
        let mut gate = Gate {
            sensitivity: -30.0,
            ..Gate::default()
        };
        for _ in 0..WARM_UP {
            gate.block(&block, -100.0, false);
        }
        assert!(opens(&mut gate, -10.0, false));
    }

    /// Joins the fake Discord's Lounge, unmutes, and beeps where the
    /// microphone hears it: the call sends Opus that isn't silence and says
    /// it's speaking. Needs `bun testing/fake_discord.ts`,
    /// `YAPFAST_DISCORD_TEST_SERVER`, and a sound server whose default input
    /// hears its default output, such as a private PulseAudio of null sinks,
    /// or Wine on one.
    #[test]
    #[ignore = "needs testing/fake_discord.ts, YAPFAST_DISCORD_TEST_SERVER, YAPFAST_TEST_AUDIO and sound devices"]
    fn a_call_sends_what_the_microphone_hears() {
        // A beep isn't speech, but it's loud enough to open the gate anyway
        // with the suppressor off, which would take a steady tone out.
        crate::noise::set(crate::noise::Suppressor::Off);
        let call = in_the_lounge(async |server| {
            tokio::task::spawn_blocking(beep).await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            newest(&spoken(server))
        });
        assert_eq!(call["undecryptable"], 0);
        assert!(call["voiced"].as_u64().unwrap() > 50, "too little was sent");
        // Once the beeps stop, it says it stopped, as Discord's clients do.
        assert_eq!(call["spoke"], true, "it should say it's speaking");
    }

    /// As [`a_call_sends_what_the_microphone_hears`], in push-to-talk: beeps
    /// with the key up send nothing, and with it held they're sent, and the
    /// call says it's speaking until the key comes up. Run it alone, with
    /// `--exact`: it turns push-to-talk on for the process.
    #[test]
    #[ignore = "needs testing/fake_discord.ts, YAPFAST_DISCORD_TEST_SERVER, YAPFAST_TEST_AUDIO and sound devices"]
    fn push_to_talk_sends_only_while_the_key_is_held() {
        crate::noise::set(crate::noise::Suppressor::Off);
        crate::push_to_talk::set_on(true);
        crate::push_to_talk::set_release_delay(crate::push_to_talk::DEFAULT_RELEASE_DELAY);
        let (up, held) = in_the_lounge(async |server| {
            tokio::task::spawn_blocking(beep).await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            let up = newest(&spoken(server));
            crate::push_to_talk::hold(true);
            tokio::task::spawn_blocking(beep).await.unwrap();
            crate::push_to_talk::hold(false);
            tokio::time::sleep(Duration::from_millis(500)).await;
            (up, newest(&spoken(server)))
        });
        crate::push_to_talk::set_on(false);
        eprintln!("with the key up the fake heard {up}, held {held}");
        assert_eq!(
            up["voiced"].as_u64().unwrap_or(0),
            0,
            "sent with the key up"
        );
        assert_ne!(up["spoke"], true, "said it spoke with the key up");
        assert!(held["voiced"].as_u64().unwrap() > 50, "too little was sent");
        assert_eq!(held["spoke"], true, "it should say it's speaking");
        assert_eq!(held["speaking"], 0, "it should say it stopped with the key");
    }

    /// Joins the fake Discord's Lounge, unmutes, runs `during` with the
    /// fake's address, and leaves.
    fn in_the_lounge<T>(during: impl AsyncFnOnce(&str) -> T) -> T {
        use crate::voice::{Command, Phase, State};
        let server = yapfast_discord::client::test_server().expect("YAPFAST_DISCORD_TEST_SERVER");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(tokio::task::LocalSet::new().run_until(async {
            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
            let discord =
                yapfast_discord::service::Discord::start(yapfast_discord::token::load().unwrap())
                    .unwrap();
            let mut online = discord.snapshots();
            tokio::time::timeout(
                Duration::from_secs(10),
                online.wait_for(|snapshot| {
                    snapshot.status == yapfast_discord::service::Status::Online
                }),
            )
            .await
            .expect("the fake Discord didn't come online")
            .unwrap();
            let (commands, mut received) = tokio::sync::mpsc::unbounded_channel();
            let (snapshots, mut states) = tokio::sync::watch::channel(State::default());
            let mut state = State::default();
            let call = crate::discord_voice::call(
                &discord,
                "1400000000000000100",
                "1400000000000000103",
                &mut state,
                &mut received,
                &snapshots,
                None,
            );
            let speak = async {
                let connected = tokio::time::timeout(
                    Duration::from_secs(20),
                    states.wait_for(|state| state.phase == Phase::Connected),
                )
                .await
                .is_ok();
                assert!(
                    connected,
                    "the call didn't connect: {:?}",
                    states.borrow().error
                );
                commands.send(Command::Mute(false)).unwrap();
                let result = during(server).await;
                commands.send(Command::Leave).unwrap();
                result
            };
            tokio::pin!(call);
            // The call ending first is a failure to join.
            let result = tokio::select! {
                ended = &mut call => panic!("the call ended: {ended:?}"),
                result = speak => result,
            };
            call.await.unwrap();
            // Long enough for leaving to reach the fake before the process ends.
            tokio::time::sleep(Duration::from_millis(500)).await;
            result
        }))
    }

    /// What the fake heard from the newest call, the one with the highest
    /// SSRC.
    fn newest(sent: &serde_json::Value) -> serde_json::Value {
        eprintln!("the fake heard {sent}");
        sent.as_object()
            .unwrap()
            .iter()
            .max_by_key(|(ssrc, _)| ssrc.parse::<u32>().unwrap())
            .expect("the fake heard no call")
            .1
            .clone()
    }

    /// Two seconds of beeps on the default speakers.
    fn beep() {
        let mut output = crate::audio_io::Output::<i16>::open(
            None,
            "Test beeps",
            SAMPLE_RATE,
            1,
            Some(Duration::from_millis(60)),
        )
        .unwrap();
        let mut block = [0i16; BLOCK];
        for index in 0..200 {
            for (at, sample) in block.iter_mut().enumerate() {
                let time = (index * BLOCK + at) as f32 / SAMPLE_RATE as f32;
                let on = index % 40 < 25;
                *sample = if on {
                    (8000.0 * (time * 440.0 * std::f32::consts::TAU).sin()) as i16
                } else {
                    0
                };
            }
            output.write(&block).unwrap();
        }
        output.drain().unwrap();
    }

    /// What the fake Discord heard from each call.
    fn spoken(server: &str) -> serde_json::Value {
        use std::io::{Read, Write};
        let address = server.trim_start_matches("http://").trim_end_matches('/');
        let mut connection = std::net::TcpStream::connect(address).unwrap();
        write!(
            connection,
            "GET /_control/voice-audio HTTP/1.0\r\nHost: {address}\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        connection.read_to_string(&mut response).unwrap();
        let body = response.split_once("\r\n\r\n").unwrap().1;
        serde_json::from_str(body).unwrap()
    }

    #[test]
    fn hearing_tracks_who_spoke() {
        let (ended, _) = tokio::sync::mpsc::unbounded_channel();
        let hearing = Hearing::new(ended);
        let speech = vec![8_000i16; FRAME * 2];
        let hiss = vec![10i16; FRAME * 2];
        hearing.tick(&[(1, &speech), (2, &hiss)]);
        assert_eq!(hearing.speaking(), vec![1]);
    }

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_microphone_that_keeps_up_runs_in_full() {
        let mut pace = Pace::default();
        // Each read waits for the rest of the block; a slow block nearly
        // fills it.
        for took in [3, 4, 9, 3, 9, 9, 2] {
            assert!(!pace.note((10 - took) * MS, took * MS));
        }
        // A device that delivers 30 ms at once: the reads after the first
        // don't wait.
        for _ in 0..20 {
            assert!(!pace.note(27 * MS, 3 * MS));
            assert!(!pace.note(Duration::ZERO, 3 * MS));
            assert!(!pace.note(Duration::ZERO, 3 * MS));
        }
        assert_eq!(pace.times, 0);
    }

    #[test]
    fn a_microphone_held_up_runs_lightly_until_it_catches_up() {
        let mut pace = Pace::default();
        assert!(!pace.note(7 * MS, 3 * MS));
        // A game held the thread up 60 ms: six blocks wait, and are read at
        // once, each in 1 ms lightly.
        assert!(pace.note(5 * MS, 60 * MS));
        let caught_up = (0..10)
            .position(|_| !pace.note(Duration::ZERO, MS))
            .unwrap();
        assert_eq!(caught_up, 5);
        assert!(!pace.note(9 * MS, 3 * MS));
        assert_eq!((pace.times, pace.light), (1, 6));
    }

    #[test]
    fn a_microphone_slower_than_the_audio_runs_lightly_now_and_then() {
        let mut pace = Pace::default();
        // 12 ms of work a block in full, 4 lightly: it falls behind 2 ms a
        // block and catches up 6.
        let mut lightly = false;
        let mut light = 0;
        for _ in 0..1000 {
            lightly = pace.note(Duration::ZERO, if lightly { 4 } else { 12 } * MS);
            light += u32::from(lightly);
        }
        // Behind a few blocks in each 25, never further than BEHIND and a
        // block.
        assert!((100..400).contains(&light), "{light} light blocks");
        assert!(pace.most < BEHIND + BLOCK_TIME);
        assert!(pace.times > 10);
    }
}
