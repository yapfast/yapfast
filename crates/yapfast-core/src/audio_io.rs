//! Yapfast's own sound on this machine, outside LiveKit's calls: Discord voice,
//! the input meter, ringing, Yapfast's sounds, and a stream's or a video's sound.
//! A device is named by its id from [`crate::voice::State`], as LiveKit lists
//! it, and `None` is the system's default. Streams block on the caller's own
//! thread: [`Input::read`] waits for the microphone, and [`Output::write`] for
//! room in the speakers' queue. Samples go to the system as they are, with no
//! copy of their own.
//!
//! Linux goes through PulseAudio, or PipeWire's PulseAudio server, and
//! Windows through WASAPI and macOS through Audio Queue Services. Tests use
//! no device at all; see [`silence_audio`].

use std::{
    marker::PhantomData,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
#[cfg(feature = "discord")]
use std::{sync::Arc, thread::JoinHandle};

use anyhow::Result;

#[cfg(target_os = "linux")]
mod pulse;
#[cfg(target_os = "linux")]
use pulse as platform;

#[cfg(target_os = "windows")]
mod wasapi;
#[cfg(target_os = "windows")]
use wasapi as platform;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
use unsupported as platform;

pub(crate) mod silent;

/// Whether streams are kept off the system's devices; see
/// [`silence_audio`]. The core's own tests start so.
static SILENCED: AtomicBool = AtomicBool::new(cfg!(test));

/// The variable a test run sets to use the system's devices after all, as
/// the ignored device tests do, with `PULSE_SERVER` naming a private
/// PulseAudio of null sinks so nothing reaches real speakers.
const TEST_AUDIO: &str = "YAPFAST_TEST_AUDIO";

/// From now on, every stream this process opens is a silent stand-in that
/// takes and gives samples at a device's pace: nothing is heard, the
/// microphone isn't recorded, and other applications aren't listened to,
/// unless [`TEST_AUDIO`] is set. The window's tests call it as they make
/// its state, so no test reaches the speakers it runs beside.
pub fn silence_audio() {
    SILENCED.store(true, Ordering::Relaxed);
}

fn devices() -> bool {
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !SILENCED.load(Ordering::Relaxed)
        || *ASKED.get_or_init(|| std::env::var_os(TEST_AUDIO).is_some())
}

/// The device's endpoint, as [`lasting`] follows it; none while silent.
#[cfg(feature = "discord")]
fn endpoint(device: Option<&str>, output: bool) -> String {
    if devices() {
        platform::endpoint(device, output)
    } else {
        String::new()
    }
}

/// Yapfast's id for the device LiveKit calls `guid`: the device's UID on
/// macOS, where LiveKit reports CoreAudio's device number; `guid` itself
/// elsewhere.
pub(crate) fn device_id(guid: &str) -> String {
    #[cfg(target_os = "macos")]
    {
        platform::device_id(guid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        guid.into()
    }
}

#[cfg(feature = "discord")]
mod lasting;
#[cfg(feature = "discord")]
pub use lasting::{LastingInput, LastingOutput};

/// Raises the calling thread to the priority audio threads run at, so a
/// busy machine, such as one running a game, doesn't hold up what plays:
/// MMCSS's "Pro Audio" task on Windows, which Discord's and browsers' audio
/// threads take, and real-time scheduling on Linux where the user's limits
/// allow it. Otherwise the thread carries on as it was. It lasts until the
/// thread ends.
///
/// `thread` names it for the log, which says at info level whether it was
/// raised, and for [`NO_PRIORITY`], which leaves it at normal priority.
#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "only Discord uses it")
)]
pub fn raise_thread_priority(thread: &str) {
    raise(thread, Priority::Playback);
}

/// Raises the calling thread as [`raise_thread_priority`] does, a step below
/// the threads that play, for a microphone's thread and its processing:
/// MMCSS's "Audio" task on Windows. Above every ordinary thread, such as
/// a game's or a stream's encoder, it doesn't hold up what plays.
/// [`NO_PRIORITY`] knows it as `microphone`.
#[cfg(feature = "discord")]
pub fn raise_capture_priority() {
    raise("microphone", Priority::Capture);
}

#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "only Discord uses it")
)]
fn raise(thread: &str, priority: Priority) {
    if priority_off(std::env::var(NO_PRIORITY).ok().as_deref(), thread) {
        tracing::info!(
            thread,
            "an audio thread stays at normal priority, as {NO_PRIORITY} says"
        );
        return;
    }
    match platform::raise_priority(priority) {
        Ok(how) => tracing::info!(thread, how, "an audio thread raised its priority"),
        Err(error) => tracing::info!(thread, %error, "an audio thread stays at normal priority"),
    }
}

/// Which audio threads a thread joins in priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "only Discord uses it")
)]
enum Priority {
    /// Threads that play: a call's and the speakers'.
    Playback,
    /// A microphone's.
    Capture,
}

/// Leaves audio threads at normal priority, to tell whether raising them is
/// what goes wrong on a machine: `1` or `all` for every one, or a list of
/// them, such as `call,speakers,microphone`.
#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "only Discord uses it")
)]
pub const NO_PRIORITY: &str = "YAPFAST_VOICE_NO_PRIORITY";

/// Whether [`NO_PRIORITY`]'s value leaves `thread` at normal priority.
#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "only Discord uses it")
)]
fn priority_off(value: Option<&str>, thread: &str) -> bool {
    match value.map(str::trim) {
        None | Some("" | "0") => false,
        Some("1" | "all") => true,
        Some(list) => list.split(',').any(|name| name.trim() == thread),
    }
}

/// Keeps the whole process running at full speed while held, as a call
/// needs with its window in the background: on Windows the process opts
/// out of power throttling (EcoQoS), which Windows 11 may otherwise give a
/// minimized or hidden window's process, putting its threads on efficient
/// cores at a low clock, and Windows' timer wakes it every millisecond
/// rather than every 15.6, minimized or not. Elsewhere it changes nothing.
/// Holds nest; the last one dropped gives the system its default back.
#[cfg(feature = "discord")]
pub struct FullSpeed(());

#[cfg(feature = "discord")]
static FULL_SPEED: std::sync::Mutex<usize> = std::sync::Mutex::new(0);

#[cfg(feature = "discord")]
impl FullSpeed {
    pub fn hold() -> Self {
        let mut held = FULL_SPEED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *held == 0 {
            platform::full_speed(true);
        }
        *held += 1;
        Self(())
    }
}

#[cfg(feature = "discord")]
impl Drop for FullSpeed {
    fn drop(&mut self) {
        let mut held = FULL_SPEED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *held -= 1;
        if *held == 0 {
            platform::full_speed(false);
        }
    }
}

static WINDOWS_EFFECTS: AtomicBool = AtomicBool::new(false);

/// Lets Windows run its microphone effects, a driver's noise suppression or
/// beamforming, on microphones that open from now on, and on a call's within
/// a couple of seconds. Off, microphones open in raw mode, which skips them,
/// where the device offers it. Elsewhere it changes nothing.
pub fn set_windows_effects(on: bool) {
    WINDOWS_EFFECTS.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(any(windows, feature = "discord"))]
fn windows_effects() -> bool {
    WINDOWS_EFFECTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether this system has sound here.
pub const AVAILABLE: bool = cfg!(any(
    target_os = "linux",
    target_os = "windows",
    target_os = "macos"
));

/// The rate every stream runs at, unless it asks for another.
pub const RATE: u32 = 48_000;

/// Fold one frame into stereo, mixing the centre and rear channels into the front pair.
#[cfg(feature = "discord")]
pub(crate) fn stereo(frame: &[f32]) -> [f32; 2] {
    match frame {
        [mono] => [*mono, *mono],
        [left, right] => [*left, *right],
        [left, right, centre, rest @ ..] => {
            let (back_left, back_right) = match rest {
                [_, back_left, back_right, ..] => (*back_left, *back_right),
                _ => (0.0, 0.0),
            };
            [
                (left + 0.7 * centre + 0.7 * back_left) * 0.6,
                (right + 0.7 * centre + 0.7 * back_right) * 0.6,
            ]
        }
        [] => [0.0, 0.0],
    }
}

/// A sample a stream carries: 16-bit integers or 32-bit floats, in the
/// machine's own byte order.
pub trait Sample: bytemuck::Pod + Default + Send {
    #[doc(hidden)]
    const FLOAT: bool;
}

impl Sample for i16 {
    const FLOAT: bool = false;
}

impl Sample for f32 {
    const FLOAT: bool = true;
}

/// What a stream carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    pub rate: u32,
    pub channels: u16,
    pub float: bool,
}

impl Format {
    fn of<S: Sample>(rate: u32, channels: u16) -> Self {
        Self {
            rate,
            channels,
            float: S::FLOAT,
        }
    }

    pub fn frame_bytes(self) -> usize {
        usize::from(self.channels) * if self.float { 4 } else { 2 }
    }

    /// The bytes `duration` of this takes.
    pub fn bytes(self, duration: Duration) -> usize {
        (u128::from(self.rate) * duration.as_micros() / 1_000_000) as usize * self.frame_bytes()
    }
}

/// Samples as the bytes they're made of.
fn bytes<S: Sample>(samples: &[S]) -> &[u8] {
    bytemuck::cast_slice(samples)
}

fn bytes_mut<S: Sample>(samples: &mut [S]) -> &mut [u8] {
    bytemuck::cast_slice_mut(samples)
}

/// Speakers Yapfast plays to, until dropped.
pub struct Output<S: Sample> {
    stream: OutputStream,
    _samples: PhantomData<S>,
}

enum OutputStream {
    Device(platform::Output),
    Silent(silent::Output),
}

impl<S: Sample> Output<S> {
    /// Opens `speaker` for `channels` at `rate`. The system lists the stream
    /// as `name`. Writing waits once about `queue` is waiting to play, or
    /// what the system chooses for none.
    pub fn open(
        speaker: Option<&str>,
        name: &'static str,
        rate: u32,
        channels: u16,
        queue: Option<Duration>,
    ) -> Result<Self> {
        let format = Format::of::<S>(rate, channels);
        let stream = if devices() {
            OutputStream::Device(platform::Output::open(speaker, name, format, queue)?)
        } else {
            OutputStream::Silent(silent::Output::open(format, queue))
        };
        Ok(Self {
            stream,
            _samples: PhantomData,
        })
    }

    /// As [`Output::open`], but speakers that are gone or won't open give way
    /// to the default ones.
    pub fn open_or_default(
        speaker: Option<&str>,
        name: &'static str,
        rate: u32,
        channels: u16,
        queue: Option<Duration>,
    ) -> Result<Self> {
        match Self::open(speaker, name, rate, channels, queue) {
            Err(error) if speaker.is_some() => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    stream = name,
                    "playing on the default speakers"
                );
                Self::open(None, name, rate, channels, queue)
            }
            opened => opened,
        }
    }

    /// Queues interleaved samples to play, waiting while the queue is full.
    pub fn write(&mut self, samples: &[S]) -> Result<()> {
        match &mut self.stream {
            OutputStream::Device(stream) => stream.write(bytes(samples)),
            OutputStream::Silent(stream) => {
                stream.write(bytes(samples));
                Ok(())
            }
        }
    }

    /// Waits until everything queued has played.
    pub fn drain(&mut self) -> Result<()> {
        match &mut self.stream {
            OutputStream::Device(stream) => stream.drain(),
            OutputStream::Silent(stream) => {
                stream.drain();
                Ok(())
            }
        }
    }

    /// Drops everything queued and not yet played.
    #[cfg_attr(
        not(feature = "discord"),
        allow(dead_code, reason = "only Discord uses it")
    )]
    pub fn flush(&mut self) {
        match &mut self.stream {
            OutputStream::Device(stream) => stream.flush(),
            OutputStream::Silent(stream) => stream.flush(),
        }
    }

    /// How long until what's written now is heard.
    #[cfg_attr(
        not(feature = "discord"),
        allow(dead_code, reason = "only Discord uses it")
    )]
    pub fn latency(&self) -> Duration {
        match &self.stream {
            OutputStream::Device(stream) => stream.latency(),
            OutputStream::Silent(stream) => stream.latency(),
        }
    }
}

/// A microphone Yapfast records, until dropped.
pub struct Input<S: Sample> {
    stream: InputStream,
    _samples: PhantomData<S>,
}

enum InputStream {
    Device(platform::Input),
    Silent(silent::Input),
}

impl<S: Sample> Input<S> {
    /// Opens `microphone` for `channels` at `rate`, delivering about
    /// `fragment` at a time. The system lists the stream as `name`.
    pub fn open(
        microphone: Option<&str>,
        name: &'static str,
        rate: u32,
        channels: u16,
        fragment: Duration,
    ) -> Result<Self> {
        let format = Format::of::<S>(rate, channels);
        let stream = if devices() {
            InputStream::Device(platform::Input::open(microphone, name, format, fragment)?)
        } else {
            InputStream::Silent(silent::Input::open(format))
        };
        Ok(Self {
            stream,
            _samples: PhantomData,
        })
    }

    /// Fills `samples` with what the microphone hears next, interleaved,
    /// waiting for it.
    pub fn read(&mut self, samples: &mut [S]) -> Result<()> {
        match &mut self.stream {
            InputStream::Device(stream) => stream.read(bytes_mut(samples)),
            InputStream::Silent(stream) => {
                stream.read(bytes_mut(samples));
                Ok(())
            }
        }
    }
}

/// What [`others`] hears from the other applications playing.
#[cfg(feature = "discord")]
pub enum Heard<'a> {
    /// An application started playing, and the process playing it when the
    /// system says which.
    Started {
        source: u32,
        process: Option<u32>,
    },
    /// Interleaved stereo at [`RATE`] from one.
    Samples {
        source: u32,
        samples: &'a [f32],
    },
    Stopped {
        source: u32,
    },
}

/// Playback applications the system can isolate independently of a window.
#[cfg(feature = "discord")]
pub fn playback_apps(skip: fn(&str) -> bool) -> Vec<crate::voice::PlaybackApp> {
    #[cfg(target_os = "linux")]
    if devices() {
        return platform::playback_apps(skip).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not list playing applications");
            Vec::new()
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = skip;
    Vec::new()
}

/// Hears the selected application or all other applications, at [`RATE`] in
/// stereo, on a thread of its own until `stop`. Linux can select one
/// application and excludes both Yapfast and the clients named by `skip`.
/// Windows mixes all applications except Yapfast into one stream.
/// Returns once it hears, or with why it can't.
#[cfg(feature = "discord")]
pub fn others(
    only: Option<Arc<crate::voice::PlaybackApp>>,
    skip: fn(&str) -> bool,
    heard: impl FnMut(Heard<'_>) + Send + 'static,
    stop: Arc<AtomicBool>,
) -> Result<JoinHandle<()>> {
    if !devices() {
        anyhow::bail!("Yapfast hears no other applications in tests");
    }
    #[cfg(target_os = "linux")]
    {
        platform::others(only, skip, Box::new(heard), stop)
    }
    #[cfg(not(target_os = "linux"))]
    {
        anyhow::ensure!(only.is_none(), "Playback application unavailable");
        platform::others(skip, Box::new(heard), stop)
    }
}

/// Captures only the application owning a window and its child processes.
/// Unsupported platforms fail without falling back to a broader audio source.
#[cfg(feature = "discord")]
pub fn window_audio(
    window: u64,
    heard: impl FnMut(Heard<'_>) + Send + 'static,
    stop: Arc<AtomicBool>,
) -> Result<JoinHandle<()>> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        platform::window_audio(window, Box::new(heard), stop)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (window, heard, stop);
        anyhow::bail!("Application audio capture is unavailable on this platform")
    }
}

/// The program each of `windows` belongs to, by its file's name in lower
/// case (`game.exe`), where the system names it: what an application chosen
/// for a stream's sound is remembered by, as its windows' ids end with it.
/// Only Windows names it.
pub fn window_programs(windows: &[u64]) -> Vec<Option<String>> {
    #[cfg(all(windows, feature = "discord"))]
    {
        platform::window_programs(windows)
    }
    #[cfg(not(all(windows, feature = "discord")))]
    {
        vec![None; windows.len()]
    }
}

#[cfg(feature = "discord")]
type Hear = Box<dyn FnMut(Heard<'_>) + Send>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_priority_switch_names_threads() {
        for unset in [None, Some(""), Some("0")] {
            assert!(!priority_off(unset, "call"));
        }
        assert!(priority_off(Some("1"), "speakers"));
        assert!(priority_off(Some("all"), "call"));
        assert!(priority_off(Some("call"), "call"));
        assert!(!priority_off(Some("call"), "speakers"));
        assert!(priority_off(Some("call, speakers"), "speakers"));
    }

    #[test]
    fn formats_count_their_bytes() {
        let stereo = Format::of::<i16>(RATE, 2);
        assert_eq!(stereo.frame_bytes(), 4);
        assert_eq!(stereo.bytes(Duration::from_millis(60)), 11_520);
        let video = Format::of::<f32>(RATE, 2);
        assert_eq!(video.bytes(Duration::from_millis(100)), 38_400);
        let meter = Format::of::<i16>(16_000, 1);
        assert_eq!(meter.bytes(Duration::from_millis(20)), 640);
    }

    /// Plays a tone on the default speakers and hears it on the default
    /// microphone, which must be what the speakers play, as on a private
    /// PulseAudio whose only devices are null sinks.
    #[test]
    #[ignore = "needs YAPFAST_TEST_AUDIO and a sound server whose default input hears its default output"]
    fn hears_what_it_plays() {
        let block = RATE as usize / 100;
        let mut input =
            Input::<i16>::open(None, "Test input", RATE, 1, Duration::from_millis(10)).unwrap();
        // Hearing first, so the tone's start isn't lost to the input starting.
        let mut heard = vec![0i16; RATE as usize * 2];
        for chunk in heard[..RATE as usize * 3 / 10].chunks_mut(block) {
            input.read(chunk).unwrap();
        }
        let playing = std::thread::spawn(play_tone);
        for chunk in heard.chunks_mut(block) {
            input.read(chunk).unwrap();
        }
        playing.join().unwrap();
        let peak = heard
            .iter()
            .map(|sample| sample.unsigned_abs())
            .max()
            .unwrap();
        // A second of a 440 Hz tone crosses zero 880 times; silence doesn't.
        let crossings = heard
            .windows(2)
            .filter(|pair| (pair[0] < 0) != (pair[1] < 0))
            .count();
        let loud = |sample: &i16| sample.unsigned_abs() > 1000;
        let at = |index: Option<usize>| index.map(|index| index as f32 / RATE as f32);
        let (first, last) = (heard.iter().position(loud), heard.iter().rposition(loud));
        eprintln!(
            "peak {peak}, {crossings} zero crossings, heard from {:?} s to {:?} s",
            at(first),
            at(last)
        );
        assert!(peak > 6000, "heard too little: peak {peak}");
        assert!(
            (800..960).contains(&crossings),
            "not all of the tone: {crossings} crossings"
        );
    }

    /// Opens every microphone and speaker LiveKit lists by its id, and
    /// reads and writes a little on each.
    #[test]
    #[ignore = "needs YAPFAST_TEST_AUDIO and sound devices"]
    fn opens_every_listed_device() {
        let crate::voice::Devices {
            microphones,
            speakers,
            ..
        } = crate::voice::list_devices().unwrap();
        assert!(
            !microphones.is_empty() && !speakers.is_empty(),
            "no devices"
        );
        for microphone in &microphones {
            eprintln!("microphone {:?}: {}", microphone.name, microphone.id);
            let mut input = Input::<i16>::open(
                Some(&microphone.id),
                "Test input",
                RATE,
                1,
                Duration::from_millis(10),
            )
            .unwrap();
            input.read(&mut [0; RATE as usize / 100]).unwrap();
        }
        for speaker in &speakers {
            eprintln!("speakers {:?}: {}", speaker.name, speaker.id);
            let mut output = Output::<i16>::open(
                Some(&speaker.id),
                "Test silence",
                RATE,
                2,
                Some(Duration::from_millis(60)),
            )
            .unwrap();
            output.write(&[0; RATE as usize / 10 * 2]).unwrap();
            output.drain().unwrap();
        }
        let gone = if cfg!(windows) {
            "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}"
        } else {
            "name:Unplugged speakers"
        };
        assert!(Output::<i16>::open(Some(gone), "Test", RATE, 2, None).is_err());
    }

    fn tone(at: usize) -> f32 {
        0.25 * (at as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin()
    }

    /// Plays a second of a 440 Hz tone on the default speakers.
    fn play_tone() {
        let mut output =
            Output::<f32>::open(None, "Test tone", RATE, 2, Some(Duration::from_millis(60)))
                .unwrap();
        let mut frame = [0f32; RATE as usize / 50 * 2];
        for start in (0..RATE as usize).step_by(frame.len() / 2) {
            for (at, pair) in frame.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                pair.fill(tone(start + at));
            }
            output.write(&frame).unwrap();
        }
        output.drain().unwrap();
    }

    /// For [`hears_other_applications`], from another process.
    #[test]
    #[ignore = "plays a tone"]
    fn plays_a_tone() {
        play_tone();
    }

    /// Hears a tone another process plays, and not one this process plays.
    #[cfg(feature = "discord")]
    #[test]
    #[ignore = "needs YAPFAST_TEST_AUDIO and a sound server that hears other applications"]
    fn hears_other_applications() {
        use std::sync::{Mutex, atomic::Ordering};

        let heard = Arc::new(Mutex::new(Vec::<f32>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let into = heard.clone();
        let hearing = others(
            None,
            |_| false,
            move |heard| {
                if let Heard::Samples { samples, .. } = heard {
                    into.lock().unwrap().extend_from_slice(samples);
                }
            },
            stop.clone(),
        )
        .unwrap();
        let loudest = |heard: &[f32]| {
            heard
                .iter()
                .fold(0f32, |peak, sample| peak.max(sample.abs()))
        };
        play_tone();
        std::thread::sleep(Duration::from_millis(300));
        let own = loudest(&std::mem::take(&mut *heard.lock().unwrap()));
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "audio_io::tests::plays_a_tone",
                "--exact",
                "--ignored",
                "--quiet",
            ])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(child.success());
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::Relaxed);
        hearing.join().unwrap();
        let other = heard.lock().unwrap().clone();
        let crossings = other
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| pair[0])
            .collect::<Vec<_>>()
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count();
        eprintln!(
            "own tone peak {own}, other's peak {}, {crossings} crossings in {} frames",
            loudest(&other),
            other.len() / 2
        );
        assert!(own < 0.01, "heard its own tone");
        assert!(loudest(&other) > 0.2, "didn't hear the other's tone");
        assert!((800..960).contains(&crossings), "not all of the tone");
    }

    #[test]
    fn samples_are_their_bytes() {
        let samples = [1i16, -2];
        assert_eq!(
            bytes(&samples),
            [1i16.to_ne_bytes(), (-2i16).to_ne_bytes()].concat()
        );
        let mut floats = [0f32; 2];
        bytes_mut(&mut floats)[..4].copy_from_slice(&0.5f32.to_ne_bytes());
        assert_eq!(floats, [0.5, 0.0]);
    }
}
