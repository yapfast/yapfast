//! Go Live runs in a worker process, `yapfast --stream-worker`, so screen
//! capture, video codecs and stream connections take memory only while
//! sharing or watching: the process exits when that stops and the memory
//! goes with it. Each worker shares this account's screen or shows one
//! other person's stream.
//!
//! Yapfast starts the worker with one [`Job`] as a JSON line on its standard
//! input, and reads [`Report`]s back from its standard output. Once Discord
//! has started the stream, a [`Control::Send`] line hands the worker the
//! stream's server, and it sends the video there; a [`Control::Switch`] line
//! shares another screen, window or camera on the same stream. A `stop` line, or
//! closing its input, ends the job. Frames go to the UI through [`crate::frames`].

use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc as channel,
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use yapfast_discord::{
    congestion,
    rtp::Codec,
    stream::StreamServer,
    stream_connection::{self, Link, ReceivedSoFar, StreamReceiver, StreamSender},
};

use livekit::webrtc::{
    desktop_capturer::DesktopFrame,
    native::yuv_helper,
    video_frame::{I420Buffer, VideoBuffer},
};

use crate::{
    decode::Decoder,
    encode::{self, Effort, Encoder},
    frames::{Frames, Writer},
    picture::{
        I420, Turn, fit,
        smooth::{Packed, Scaler},
    },
    stream_audio,
    voice::{Resolution, StreamAudio, StreamQuality, StreamStats, WatchStats},
};

/// The argument that starts Yapfast as a stream worker.
pub const ARGUMENT: &str = "--stream-worker";

/// Set for a worker whose UI wants to be woken for each frame: it then says
/// so on its reports' line ([`crate::frames::FRAME_LINE`]).
const FRAME_LINES: &str = "YAPFAST_FRAME_LINES";

/// The largest preview of the shared screen the UI shows.
pub const PREVIEW_WIDTH: u32 = 1280;
pub const PREVIEW_HEIGHT: u32 = 720;
/// The most frames a second a share is made at: what `voice.go_live` takes
/// (the encoders take as many), above the menu's highest preset.
pub const MOST_FPS: u32 = 120;

/// The frame rate a share runs at for the one asked: 1 to [`MOST_FPS`].
fn share_fps(asked: u32) -> u32 {
    asked.clamp(1, MOST_FPS)
}

/// The largest picture shown of someone else's stream; larger ones are
/// scaled down to it.
pub const WATCH_WIDTH: u32 = 1920;
pub const WATCH_HEIGHT: u32 = 1080;
/// The largest preview Discord shows of a stream, and how often its client
/// sends a new one.
const THUMBNAIL_WIDTH: u32 = 512;
const THUMBNAIL_HEIGHT: u32 = 288;
const THUMBNAIL_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long a shared stream whose connection ended waits for a server
/// Discord moved it to.
const MOVE_GRACE: Duration = Duration::from_secs(5);
/// How often a shared screen reports how it goes out, and a watched stream
/// how it comes in, for the call's details.
const SENDING_EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    /// Captures `source`, writing frames that fit `width` by `height` to the
    /// frames file at `frames`.
    Share {
        source: Source,
        #[serde(default)]
        hide_cursor: bool,
        #[serde(default)]
        audio: StreamAudio,
        frames: PathBuf,
        width: u32,
        height: u32,
        fps: u32,
        /// How hard the encoder works on each frame.
        #[serde(default)]
        effort: Effort,
        /// Encoding on the GPU's encoder, where it has one.
        #[serde(default)]
        hardware: bool,
        #[serde(default)]
        gpu_effort: Effort,
        #[serde(default)]
        enhanced_preview: bool,
    },
    /// Receives and decodes the stream at `server`, writing pictures that
    /// fit `width` by `height` to the frames file at `frames`.
    Watch {
        server: StreamServer,
        frames: PathBuf,
        width: u32,
        height: u32,
        /// Where the stream's sound plays: the call's speakers, or the
        /// default output.
        #[serde(default)]
        speakers: Option<String>,
        /// Deafened in the call, so the stream's sound stays quiet.
        #[serde(default)]
        deafened: bool,
        /// How loud its sound plays; see [`crate::volume`].
        #[serde(default = "as_it_comes")]
        volume: f32,
        /// Decoding on the graphics card, where it can.
        #[serde(default)]
        hardware: bool,
    },
    /// Plays the video file at `file`, which may still be downloading,
    /// writing pictures that fit `width` by `height` to the frames file at
    /// `frames`; see [`crate::video_player`]. With `audio`, it's a sound
    /// file, whose sound alone plays.
    Play {
        file: PathBuf,
        /// Its size, when known before it's downloaded.
        size: Option<u64>,
        frames: PathBuf,
        width: u32,
        height: u32,
        speakers: Option<String>,
        volume: f32,
        #[serde(default)]
        audio: bool,
    },
    /// Takes a picture of each screen and window, by the ids [`shareable`]
    /// listed them with, scaled down to fit `width` by `height`, for the
    /// share menu to show. Each comes as a [`Report::Screen`].
    Glance {
        screens: Vec<u64>,
        #[serde(default)]
        windows: Vec<u64>,
        width: u32,
        height: u32,
    },
}

impl Job {
    /// What the job is, for the log.
    fn kind(&self) -> &'static str {
        match self {
            Self::Share { .. } => "share",
            Self::Watch { .. } => "watch",
            Self::Play { .. } => "play",
            Self::Glance { .. } => "glance",
        }
    }

    /// The size its pictures fit in.
    fn bounds(&self) -> (u32, u32) {
        match *self {
            Self::Share { width, height, .. }
            | Self::Watch { width, height, .. }
            | Self::Play { width, height, .. }
            | Self::Glance { width, height, .. } => (width, height),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A screen or window the person picks in the system's dialog, or what
    /// they picked from [`shareable`] where there's none.
    Screen,
    /// A screen by the id [`shareable`] listed it with.
    Display(u64),
    /// A window by the id [`shareable`] listed it with.
    Window(u64),
    /// A camera by its id in [`crate::camera::list`], such as OBS's virtual
    /// camera.
    Camera(String),
    /// Moving colour bars, for testing without a screen to capture.
    TestPattern,
}

/// Whether the system's dialog, the screen sharing portal, picks the screen or
/// window to share, rather than Yapfast listing them: in a Wayland session.
/// libwebrtc captures through the portal only there, and through X11 in any
/// other Linux session, as it decides by the same variables; its X11
/// capturers list what there is, as Windows' do. XFCE, for one, has no
/// screen sharing portal on X11.
pub fn portal_picks() -> bool {
    cfg!(target_os = "linux")
        && wayland_session(
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
            std::env::var_os("WAYLAND_DISPLAY").is_some(),
        )
}

/// Whether a session of this `kind`, in `XDG_SESSION_TYPE`, with a Wayland
/// display named or not, is one libwebrtc captures through the portal in.
fn wayland_session(kind: Option<&str>, wayland_display: bool) -> bool {
    kind.is_some_and(|kind| kind.starts_with("wayland")) && wayland_display
}

/// A screen, window or camera [`shareable`] lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shareable {
    pub source: Source,
    pub title: String,
    /// The program a window belongs to, where the system names it
    /// ([`crate::audio_io::window_programs`]).
    pub program: Option<String>,
}

/// What Yapfast can share: the screens, then the windows, unless
/// [`portal_picks`], then the cameras. On Windows, Yapfast's own windows
/// aren't among them, nor its console's.
pub fn shareable() -> Vec<Shareable> {
    let mut listed = screens_and_windows();
    listed.extend(crate::camera::list().into_iter().map(|device| Shareable {
        source: Source::Camera(device.id),
        title: device.name,
        program: None,
    }));
    listed
}

fn display_title(index: usize, count: usize) -> String {
    if count == 1 {
        "Entire screen".to_owned()
    } else {
        format!("Screen {}", index + 1)
    }
}

fn screens_and_windows() -> Vec<Shareable> {
    if portal_picks() {
        return Vec::new();
    }
    use livekit::webrtc::desktop_capturer::DesktopCaptureSourceType;
    let screens = sources(DesktopCaptureSourceType::Screen);
    let count = screens.len();
    let screens = screens
        .into_iter()
        .enumerate()
        .map(|(index, screen)| Shareable {
            source: Source::Display(screen.id()),
            title: display_title(index, count),
            program: None,
        });
    // The console belongs to its host, so libwebrtc lists it as another
    // application's window.
    #[cfg(windows)]
    // SAFETY: no arguments; it only reads this process's console.
    let console = unsafe { windows::Win32::System::Console::GetConsoleWindow() }.0 as u64;
    #[cfg(not(windows))]
    let console = 0;
    let windows: Vec<(u64, String)> = sources(DesktopCaptureSourceType::Window)
        .into_iter()
        .filter_map(|window| {
            let title = window.title();
            (!title.trim().is_empty() && window.id() != console).then(|| (window.id(), title))
        })
        .collect();
    let ids: Vec<u64> = windows.iter().map(|(id, _)| *id).collect();
    let programs = crate::audio_io::window_programs(&ids);
    let windows = windows
        .into_iter()
        .zip(programs)
        .map(|((id, title), program)| Shareable {
            source: Source::Window(id),
            title,
            program,
        });
    screens.chain(windows).collect()
}

/// The options to capture `kind` with. On macOS a screen is captured by its
/// display id, which the patched webrtc-sys lists: libwebrtc's default there
/// is the system's picker, which asks before each capture and lists one
/// source under a new id every time.
fn capturer_options(
    kind: livekit::webrtc::desktop_capturer::DesktopCaptureSourceType,
) -> livekit::webrtc::desktop_capturer::DesktopCapturerOptions {
    #[cfg(target_os = "macos")]
    let system_picker = !matches!(
        kind,
        livekit::webrtc::desktop_capturer::DesktopCaptureSourceType::Screen
    );
    #[cfg_attr(
        not(target_os = "macos"),
        expect(unused_mut, reason = "Only macOS configures the system picker")
    )]
    let mut options = livekit::webrtc::desktop_capturer::DesktopCapturerOptions::new(kind);
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(system_picker);
    options
}

fn sources(
    kind: livekit::webrtc::desktop_capturer::DesktopCaptureSourceType,
) -> Vec<livekit::webrtc::desktop_capturer::CaptureSource> {
    livekit::webrtc::desktop_capturer::DesktopCapturer::new(capturer_options(kind))
        .map(|capturer| capturer.get_source_list())
        .unwrap_or_default()
}

/// What [`Source::Screen`] shares: the pick from [`shareable`] in the share
/// menu, until another. Where [`portal_picks`], the pick may be
/// [`Source::Screen`] itself, which the system's dialog picks.
static PICKED: Mutex<Source> = Mutex::new(Source::Screen);

/// Shares `source` from now on where [`Source::Screen`] is asked for.
pub fn pick(source: Source) {
    *PICKED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = source;
}

/// `source`, with [`Source::Screen`] as what was picked.
fn picked(source: Source) -> Source {
    match source {
        Source::Screen => PICKED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone(),
        source => source,
    }
}

/// What Yapfast tells a running job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// Send the video to the server Discord started the stream on.
    Send(StreamServer),
    /// Share this screen or window in place of the one shared, once it gives
    /// a picture; where [`portal_picks`], what the system's dialog picks. The
    /// stream goes on with the one shared until then, and when the dialog is
    /// cancelled.
    Switch(Source),
    /// Change outgoing audio independently of the picture.
    Audio(StreamAudio),
    Quality {
        resolution: Resolution,
        fps: u32,
    },
    /// Play a watched stream's sound, or not, as being deafened changes.
    Hear(bool),
    /// Play a watched stream's or a video's sound this loud.
    Volume(f32),
    /// Play the video, from the start once it has ended.
    Play,
    Pause,
    /// Move to this many milliseconds into the video.
    Seek(u64),
    /// Draw the video's pictures to fit this.
    Size {
        width: u32,
        height: u32,
    },
    /// These bytes of the video's file arrived, `from` up to `to`; `size`
    /// is the whole file's, once known.
    Arrived {
        from: u64,
        to: u64,
        size: Option<u64>,
    },
    /// The video's file finished downloading, with this size; none when the
    /// download failed.
    Downloaded {
        size: Option<u64>,
    },
}

fn as_it_comes() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    /// The worker opened the frames file.
    Ready,
    /// Audio could not be captured; video continues without it.
    AudioError(String),
    /// Whether the stream is on x264 after a GPU encoder it had failed, or
    /// gave way to an H264 the GPU doesn't encode.
    GpuEncodingFallback { active: bool },
    /// Frames are flowing, at this size after scaling.
    Sharing { width: u32, height: u32 },
    /// The source dimensions before scaling, for the live quality menu.
    SourceSize { width: u32, height: u32 },
    /// The current capture has produced its first frame.
    SourceTitle(String),
    /// Sharing: the video reaches the stream server. Watching: the first
    /// picture is on screen.
    Streaming,
    /// Sharing: how the stream goes out, once a second while it's live.
    Sending(StreamStats),
    /// Watching: how the stream comes in and shows, once a second.
    Receiving(WatchStats),
    /// Sharing: a preview of the stream for Discord to show, a JPEG as a
    /// data URI. The first comes once a picture isn't black, then one every
    /// 5 minutes, as Discord's client sends them.
    Preview { thumbnail: String },
    /// The video file opened: how long it plays, when it says, its
    /// pictures' size, and whether its sound plays.
    Opened {
        duration_ms: Option<u64>,
        width: u32,
        height: u32,
        sound: bool,
    },
    /// The video waits for this byte of its file, which hasn't arrived.
    Needs { at: u64 },
    /// The video played to its end, and waits there.
    Finished,
    /// A sound file, which has no pictures to carry its time, has played
    /// this far, a few times a second and after each move.
    Played { time_ms: u64 },
    /// A picture of the screen [`shareable`] listed by `id`, for
    /// [`Job::Glance`]: RGBA pixels, `width` by `height`.
    Screen {
        id: u64,
        source_width: u32,
        source_height: u32,
        /// A window thumbnail, rather than a display thumbnail.
        #[serde(default)]
        window: bool,
        width: u32,
        height: u32,
        #[serde(with = "base64_pixels")]
        rgba: Vec<u8>,
    },
    /// The job ended: without an error when it was told to stop.
    Ended { error: Option<String> },
}

/// Tells Windows this process works in the displays' own pixels. Windows
/// gives a process that doesn't say so the pointer's place, and the screens'
/// places, scaled down by the display's scale, while a shared screen's
/// pictures come at full size: at 150 % libwebrtc would draw the pointer two
/// thirds of the way to where it is. Yapfast's window says so through winit;
/// the worker has no window. Windows 10 before 1703 lacks the call, so it's
/// looked up rather than linked.
#[cfg(windows)]
fn see_real_pixels() {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::core::{s, w};
    type SetProcessDpiAwarenessContext = unsafe extern "system" fn(DPI_AWARENESS_CONTEXT) -> i32;
    // SAFETY: user32 stays loaded while the process runs, and the function
    // by that name has that signature. Static linking would prevent the
    // worker from starting on Windows versions without this entry point.
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
            return;
        };
        let Some(set) = GetProcAddress(user32, s!("SetProcessDpiAwarenessContext")) else {
            return;
        };
        let set: SetProcessDpiAwarenessContext = std::mem::transmute(set);
        if set(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            tracing::warn!("the stream worker works in scaled pixels");
        }
    }
}

/// Runs this process as a stream worker until its job ends.
pub fn run() -> Result<()> {
    #[cfg(windows)]
    see_real_pixels();
    // The stream connection uses TLS; nothing else here has started it.
    let _ = crate::init_tls();
    if std::env::var_os(FRAME_LINES).is_some() {
        crate::frames::tell_each_frame(|| {
            let mut output = std::io::stdout().lock();
            let _ = writeln!(output, "{}", crate::frames::FRAME_LINE);
            let _ = output.flush();
        });
    }
    let mut output = std::io::stdout();
    serve(Box::new(BufReader::new(std::io::stdin())), &mut |report| {
        // Yapfast is gone if this fails; the job ends when its input closes.
        let _ = writeln!(
            output,
            "{}",
            serde_json::to_string(&report).unwrap_or_default()
        );
        let _ = output.flush();
    });
    Ok(())
}

fn serve(mut input: Box<dyn BufRead + Send>, report: &mut dyn FnMut(Report)) {
    let mut line = String::new();
    let job = match input.read_line(&mut line) {
        Ok(_) => {
            serde_json::from_str::<Job>(&line).map_err(|error| anyhow!("unknown job: {error}"))
        }
        Err(error) => Err(error.into()),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stopper = stop.clone();
    let (controls, received) = channel::channel();
    // Reading stdin blocks, so a thread waits for controls, the stop line or the end.
    std::thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else { break };
            if line.trim() == "stop" {
                break;
            }
            match serde_json::from_str::<Control>(&line) {
                Ok(control) => {
                    let _ = controls.send(control);
                }
                Err(error) => tracing::warn!(%error, "unknown stream worker control"),
            }
        }
        stopper.store(true, Ordering::Relaxed);
    });
    let result = job.and_then(|job| match job {
        Job::Share {
            source,
            hide_cursor,
            audio,
            frames,
            width,
            height,
            fps,
            effort,
            hardware,
            gpu_effort,
            enhanced_preview,
        } => {
            let fps = share_fps(fps);
            let sink = Sink {
                writer: Writer::open(&frames)?,
                controls: received,
                server: None,
                sound: if source == Source::TestPattern {
                    StreamAudio::Off
                } else {
                    audio
                },
                audio_error: None,
                video: None,
                bounds: (width, height),
                fps,
                effort,
                hardware: hardware.then_some(gpu_effort),
                enhanced_preview,
                next_local_preview: None,
                preview_scratch: Vec::new(),
                preview_scaler: Scaler::default(),
                started: Instant::now(),
                streaming: false,
                preview_due: None,
                thumbnail: None,
                lost: None,
                captured: None,
            };
            report(Report::Ready);
            match source {
                Source::TestPattern => test_pattern(sink, &stop, report),
                source => capture_screen(source, sink, hide_cursor, &stop, report),
            }
        }
        Job::Watch {
            server,
            frames,
            width,
            height,
            speakers,
            deafened,
            volume,
            hardware,
        } => {
            let writer = Writer::open(&frames)?;
            report(Report::Ready);
            let hearing = Arc::new(AtomicBool::new(!deafened));
            let sound = Sound {
                speakers,
                hearing,
                volume: Arc::new(stream_audio::Volume::new(volume)),
                controls: received,
            };
            watch(
                server,
                writer,
                (width, height),
                sound,
                hardware,
                &stop,
                report,
            )
        }
        Job::Play {
            file,
            size,
            frames,
            width,
            height,
            speakers,
            volume,
            audio,
        } => {
            let writer = Writer::open(&frames)?;
            report(Report::Ready);
            let job = crate::video_player::Playing {
                path: file,
                size,
                width,
                height,
                sound: true,
                audio,
                speakers,
                volume,
            };
            crate::video_player::play(job, writer, received, &stop, report)
        }
        Job::Glance {
            screens,
            windows,
            width,
            height,
        } => {
            report(Report::Ready);
            glance(&screens, &windows, width, height, &stop, report);
            Ok(())
        }
    });
    report(Report::Ended {
        error: result.err().map(|error| format!("{error:#}")),
    });
}

/// Where each frame goes: the UI's preview, then Discord once the stream
/// has a server.
struct Sink {
    writer: Writer,
    controls: channel::Receiver<Control>,
    /// The server to send to from the next frame, which gives the stream its size.
    server: Option<StreamServer>,
    /// Outgoing audio, independent of the shared video source.
    sound: StreamAudio,
    audio_error: Option<String>,
    video: Option<Video>,
    bounds: (u32, u32),
    fps: u32,
    effort: Effort,
    hardware: Option<Effort>,
    enhanced_preview: bool,
    next_local_preview: Option<Instant>,
    preview_scratch: Vec<u8>,
    preview_scaler: Scaler,
    started: Instant,
    streaming: bool,
    /// When the stream's next preview is due: from when it starts.
    preview_due: Option<Instant>,
    /// A preview made but not reported yet.
    thumbnail: Option<String>,
    /// When the stream connection ended, while Discord may still name a
    /// server it moved the stream to.
    lost: Option<Instant>,
    /// What's shared ("screen") and its size before it's fitted to the
    /// stream, for the Stream tab.
    captured: Option<(&'static str, u32, u32)>,
}

struct Video {
    sender: StreamSender,
    /// None after a codec's encoder didn't open, until Discord chooses
    /// another: the one before it is closed by then, as [`Encoder::new`]
    /// asks.
    encoder: Option<Encoder>,
    /// Whether this share has had a GPU encoder: x264 after one is a
    /// fallback the voice panel warns about, x264 from the start is not.
    gpu_used: bool,
    /// Whether the voice panel was last told the stream fell back to x264.
    cpu_fallback: bool,
    /// Other applications' sound, while sharing a screen.
    sound: Option<stream_audio::Capture>,
    /// When the stream last reported how it goes out, and the bytes it had
    /// sent then.
    measured: (Instant, u64),
}

impl Video {
    /// How the stream goes out, with the kbit/s sent since it last said, or
    /// None while it has no encoder.
    fn sending(
        &mut self,
        fps: u32,
        captured: Option<(&'static str, u32, u32)>,
    ) -> Option<StreamStats> {
        let encoder = self.encoder.as_ref()?;
        let sent = self.sender.sent();
        let (since, before) = self.measured;
        let bits = sent.video_bytes.saturating_sub(before) * 8;
        let milliseconds = since.elapsed().as_millis().max(1) as u64;
        self.measured = (Instant::now(), sent.video_bytes);
        let (width, height) = encoder.size();
        Some(StreamStats {
            engine: encoder.engine().to_owned(),
            codec: encoder.codec().name().to_owned(),
            captured: captured.map_or_else(String::new, |(what, width, height)| {
                format!("{width}×{height} {what}")
            }),
            width,
            height,
            fps,
            target_kbps: encoder.bitrate(),
            sent_kbps: (bits / milliseconds) as u32,
            keyframe_requests: sent.keyframe_requests,
            packets: sent.video_packets,
            resent: sent.resent,
        })
    }
}

/// The codecs offered before H264 when advanced encoding is enabled and
/// an encoder opens for the requested size.
const ADVANCED_CODECS: &[Codec] = if cfg!(target_os = "macos") {
    // VideoToolbox encodes no AV1 for Yapfast, and libaom would take much more
    // of the processor than its H264 does for viewers without H265.
    &[Codec::H265]
} else {
    &[Codec::Av1, Codec::H265]
};

fn log_encoder(encoder: &Encoder) {
    let (width, height) = encoder.size();
    tracing::info!(
        engine = encoder.engine(),
        codec = ?encoder.codec(),
        width,
        height,
        "encoding the stream"
    );
}

#[derive(Clone, Copy)]
enum SourcePicture<'a> {
    Fitted(&'a I420Buffer),
    Desktop(&'a DesktopFrame),
}

/// A frame to send, which a desktop's is converted and scaled for only once
/// something needs its I420 picture.
struct Input<'a> {
    source: SourcePicture<'a>,
    /// The stream's size.
    size: (u32, u32),
    /// Holds the desktop as I420 at its own size once `converted`, and is
    /// kept for the next frame.
    buffer: &'a mut Option<I420Buffer>,
    converted: bool,
    /// The desktop's picture at the stream's size, when that isn't its own.
    fitted: Option<I420Buffer>,
}

impl<'a> Input<'a> {
    fn new(
        source: SourcePicture<'a>,
        size: (u32, u32),
        buffer: &'a mut Option<I420Buffer>,
    ) -> Self {
        Self {
            source,
            size,
            buffer,
            converted: false,
            fitted: None,
        }
    }

    /// Whether the source is the stream's size already.
    fn native(&self) -> bool {
        match self.source {
            SourcePicture::Fitted(_) => true,
            SourcePicture::Desktop(frame) => {
                (frame.width() as u32, frame.height() as u32) == self.size
            }
        }
    }

    /// The desktop as I420, at its own size.
    fn converted(&mut self, frame: &DesktopFrame) -> &mut I420Buffer {
        if !self.converted {
            desktop_picture(frame, self.buffer);
            self.converted = true;
        }
        self.buffer.as_mut().expect("converted above")
    }

    /// The picture as I420, at the stream's size.
    fn picture(&mut self) -> &I420Buffer {
        let frame = match self.source {
            SourcePicture::Fitted(picture) => return picture,
            SourcePicture::Desktop(frame) => frame,
        };
        if self.native() {
            return self.converted(frame);
        }
        if self.fitted.is_none() {
            let (width, height) = self.size;
            self.fitted = Some(self.converted(frame).scale(width as i32, height as i32));
        }
        self.fitted.as_ref().expect("scaled above")
    }
}

impl Sink {
    /// Standard previews need at most 30 frames a second, even on 60 fps streams.
    fn local_preview_due(&mut self, now: Instant) -> bool {
        if self.writer.preview_paused() || self.writer.unseen() {
            self.preview_scratch = Vec::new();
            self.preview_scaler = Scaler::default();
            return false;
        }
        if self.fps <= 30 {
            return true;
        }
        // A visible enhanced preview follows the stream while the window
        // keeps up. Refresh an outstanding frame at most every 33 ms.
        if self.enhanced_preview && self.writer.taken() {
            self.next_local_preview = Some(now + Duration::from_secs(1) / 30);
            return true;
        }
        if self.next_local_preview.is_some_and(|next| now < next) {
            return false;
        }
        let period = Duration::from_secs(1) / 30;
        let next = self.next_local_preview.unwrap_or(now) + period;
        self.next_local_preview = Some(if next > now { next } else { now + period });
        true
    }

    fn preview(&mut self, (width, height): (u32, u32), source: SourcePicture<'_>) {
        if self.local_preview_due(Instant::now()) {
            // At the size the window draws it: at most 720p, or the
            // stream's own size for the enhanced preview.
            let (w, h) = match self.writer.wanted() {
                Some(wanted) if self.enhanced_preview => fit(width, height, wanted),
                None if self.enhanced_preview => (width, height),
                wanted => {
                    let (wanted_width, wanted_height) =
                        wanted.unwrap_or((PREVIEW_WIDTH, PREVIEW_HEIGHT));
                    fit(
                        width,
                        height,
                        (
                            wanted_width.min(PREVIEW_WIDTH),
                            wanted_height.min(PREVIEW_HEIGHT),
                        ),
                    )
                }
            };
            self.writer.write(w, h, |pixels| {
                match source {
                    SourcePicture::Desktop(frame) => {
                        // The desktop's own pixels: the preview may be on the
                        // screen it shows, and each trip through YUV would shift
                        // its colours again.
                        let desktop = Packed {
                            pixels: frame.data(),
                            stride: frame.stride() as usize,
                            width: frame.width() as u32,
                            height: frame.height() as u32,
                        };
                        self.preview_scaler.swapped(
                            desktop,
                            (w, h),
                            [0, 0, w, h],
                            pixels,
                            w as usize * 4,
                        );
                    }
                    SourcePicture::Fitted(picture) => {
                        i420(picture).to_rgba(&mut self.preview_scratch, pixels, w, h);
                    }
                }
            });
        }
    }

    fn needs_picture(&self, now: Instant) -> bool {
        self.server.is_some()
            || self.preview_due.is_some_and(|due| due <= now)
            || self
                .video
                .as_ref()
                .is_some_and(|video| video.sender.codec().is_some())
    }

    fn frame(&mut self, picture: &I420Buffer) -> Result<()> {
        let size = (picture.width(), picture.height());
        self.preview(size, SourcePicture::Fitted(picture));
        self.send(Input::new(SourcePicture::Fitted(picture), size, &mut None))
    }

    fn desktop(
        &mut self,
        frame: &DesktopFrame,
        size: (u32, u32),
        buffer: &mut Option<I420Buffer>,
    ) -> Result<()> {
        let source = SourcePicture::Desktop(frame);
        self.preview(size, source);
        if !self.needs_picture(Instant::now()) {
            return Ok(());
        }
        self.send(Input::new(source, size, buffer))
    }

    fn send(&mut self, mut input: Input<'_>) -> Result<()> {
        let (width, height) = input.size;
        if self.preview_due.is_some_and(|due| due <= Instant::now()) && !is_black(input.picture()) {
            match thumbnail(input.picture()) {
                Ok(thumbnail) => self.thumbnail = Some(thumbnail),
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "could not make a preview");
                }
            }
            self.preview_due = Some(Instant::now() + THUMBNAIL_EVERY);
        }
        if let Some(server) = self.server.take() {
            // A stream that moved keeps its target, and closes its encoder
            // before the next opens.
            if let Some(video) = self.video.as_mut() {
                video.encoder = None;
            }
            let (offers, encoder) = self.offers(width, height)?;
            let sender = StreamSender::start(server, width, height, self.fps, offers)?;
            let sound = if self.sound != StreamAudio::Off {
                stream_audio::Capture::start(sender.sound(), self.sound.clone())
                    .inspect_err(|error| {
                        self.audio_error = Some(format!("Could not share stream audio: {error:#}"));
                        tracing::warn!(error = format!("{error:#}"), "sharing without sound");
                    })
                    .ok()
            } else {
                None
            };
            let gpu_used =
                encoder.hardware() || self.video.as_ref().is_some_and(|video| video.gpu_used);
            self.video = Some(Video {
                sender,
                encoder: Some(encoder),
                gpu_used,
                cpu_fallback: self.video.as_ref().is_some_and(|video| video.cpu_fallback),
                sound,
                measured: (Instant::now(), 0),
            });
        }
        let Some(video) = self.video.as_ref() else {
            return Ok(());
        };
        // Discord's choice of codec changes as viewers come and go.
        let Some(codec) = video.sender.codec() else {
            return Ok(());
        };
        let running = video
            .encoder
            .as_ref()
            .map(|encoder| (encoder.codec(), encoder.size()));
        if running != Some((codec, (width, height))) {
            // The running encoder closes before the next opens.
            self.video.as_mut().expect("checked above").encoder = None;
            let opened = self.encoder(codec, width, height);
            let video = self.video.as_mut().expect("checked above");
            match opened {
                Ok(encoder) => {
                    video.gpu_used |= encoder.hardware();
                    video.encoder = Some(encoder);
                }
                // A GPU codec that opened at the start may not open again,
                // or at another size: Discord then chooses another, which
                // the next frame opens.
                Err(error) if codec != stream_connection::SEND_CODEC => {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        ?codec,
                        "the GPU's encoder didn't open again"
                    );
                    video.sender.withdraw(codec);
                    return Ok(());
                }
                Err(error) => return Err(error),
            }
        }
        let Some(video) = self.video.as_mut() else {
            return Ok(());
        };
        let Some(encoder) = video.encoder.as_mut() else {
            return Ok(());
        };
        let cap = stream_connection::max_bitrate(height);
        let wanted = (video.sender.target().min(cap.into()) / 1000) as u32;
        let aimed = encoder.bitrate();
        // Not on every wobble, which would churn the rate control.
        if wanted.abs_diff(aimed) > aimed / 10 {
            match encoder.set_bitrate(wanted) {
                Ok(()) => tracing::debug!(kbps = wanted, "the encoder follows the stream's target"),
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "could not change the bitrate");
                }
            }
        }
        let pts = self.started.elapsed().as_micros() as u64 * encode::CLOCK / 1_000_000;
        let keyframe = video.sender.take_keyframe_request();
        let codec = encoder.codec();
        #[cfg(not(hwenc_desktop))]
        let encoded = encoder.encode_i420(input.picture(), pts, keyframe);
        #[cfg(hwenc_desktop)]
        let encoded = if let SourcePicture::Desktop(frame) = input.source
            && encoder.hardware()
            && !input.converted
            && (input.native() || encoder.engine().ends_with("_nvenc"))
        {
            let scaled_from = (!input.native()).then(|| &*input.converted(frame));
            match encoder.desktop(frame.data(), frame.stride(), scaled_from, keyframe) {
                Err(error) if codec == Codec::H264 => {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        engine = encoder.engine(),
                        "the GPU's encoder failed on the screen's pixels; encoding its I420 picture"
                    );
                    encoder.encode_i420(input.picture(), pts, true)
                }
                result => result,
            }
        } else {
            encoder.encode_i420(input.picture(), pts, keyframe)
        };
        match encoded {
            Ok(Some(frame)) => video.sender.send_at(
                stream_connection::Frame {
                    data: frame.data,
                    codec,
                    timestamp: pts as u32,
                    keyframe: frame.keyframe,
                },
                width,
                height,
                self.fps,
            ),
            Ok(None) => {}
            // Only the GPU encodes AV1 and H265: Discord chooses another
            // codec instead, which the next frame encodes.
            Err(error) if codec != stream_connection::SEND_CODEC => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    engine = encoder.engine(),
                    ?codec,
                    "the GPU's encoder failed"
                );
                video.sender.withdraw(codec);
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// The codecs to offer Discord, most wanted first, and an encoder for
    /// the first. Advanced codecs that open are offered before H264.
    /// Discord streams the first every viewer decodes. Each probe closes
    /// its encoder before the next opens, as [`Encoder::new`] requires.
    fn offers(&self, width: u32, height: u32) -> Result<(Vec<Codec>, Encoder)> {
        let mut offers: Vec<Codec> = ADVANCED_CODECS
            .iter()
            .copied()
            .filter(|&codec| self.hardware.is_some() && self.open(codec, width, height).is_ok())
            .collect();
        offers.push(stream_connection::SEND_CODEC);
        // A GPU codec that doesn't open a second time is no loss: H264 does.
        let encoder = self
            .open(offers[0], width, height)
            .or_else(|_| self.open(stream_connection::SEND_CODEC, width, height))?;
        log_encoder(&encoder);
        Ok((offers, encoder))
    }

    /// An encoder for the stream in `codec`, as [`Self::open`] opens it.
    fn encoder(&self, codec: Codec, width: u32, height: u32) -> Result<Encoder> {
        let encoder = self.open(codec, width, height)?;
        log_encoder(&encoder);
        Ok(encoder)
    }

    /// An encoder in `codec`, at the stream's target, or what a stream of
    /// `height` lines starts at before it has one.
    fn open(&self, codec: Codec, width: u32, height: u32) -> Result<Encoder> {
        let target = self.video.as_ref().map_or_else(
            || congestion::start(stream_connection::max_bitrate(height).into()),
            |video| {
                video
                    .sender
                    .target()
                    .min(stream_connection::max_bitrate(height).into())
            },
        );
        Encoder::new(
            codec,
            width,
            height,
            self.fps,
            (target / 1000) as u32,
            self.effort,
            self.hardware,
        )
    }

    /// Takes Yapfast's controls, reports the stream starting, and fails once
    /// its connection ended. Gives the source a [`Control::Switch`] asked for.
    fn check(&mut self, report: &mut dyn FnMut(Report)) -> Result<Option<Source>> {
        let mut switch = None;
        while let Ok(control) = self.controls.try_recv() {
            match control {
                Control::Send(server) => self.server = Some(server),
                Control::Switch(source) => switch = Some(source),
                Control::Quality { resolution, fps } => {
                    self.bounds = resolution.bounds();
                    let fps = share_fps(fps);
                    if self.fps != fps {
                        self.fps = fps;
                        if let Some(video) = &mut self.video {
                            video.encoder = None;
                        }
                    }
                }
                Control::Audio(audio) => {
                    self.sound.clone_from(&audio);
                    if let Some(video) = self.video.as_mut() {
                        // Stop capture and discard its buffered samples before switching.
                        video.sound = None;
                        if audio != StreamAudio::Off {
                            video.sound = stream_audio::Capture::start(video.sender.sound(), audio)
                                .inspect_err(|error| {
                                    self.audio_error =
                                        Some(format!("Could not share stream audio: {error:#}"));
                                })
                                .ok();
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(error) = self.audio_error.take() {
            report(Report::AudioError(error));
        }
        match self.video.as_ref().map(|video| video.sender.link()) {
            Some(Link::Connected) if !self.streaming => {
                self.streaming = true;
                self.preview_due = Some(Instant::now());
                report(Report::Streaming);
            }
            // Discord ends the connection when it moves the stream to
            // another server, which then arrives as another Send.
            Some(Link::Ended(reason)) => {
                let lost = *self.lost.get_or_insert_with(Instant::now);
                if lost.elapsed() >= MOVE_GRACE {
                    bail!("Lost the stream connection: {reason}");
                }
            }
            _ => self.lost = None,
        }
        if let Some(video) = self.video.as_mut()
            && let Some(encoder) = video.encoder.as_ref()
        {
            let cpu_fallback = video.gpu_used && !encoder.hardware();
            if cpu_fallback != video.cpu_fallback {
                video.cpu_fallback = cpu_fallback;
                report(Report::GpuEncodingFallback {
                    active: cpu_fallback,
                });
            }
        }
        if let Some(thumbnail) = self.thumbnail.take() {
            report(Report::Preview { thumbnail });
        }
        if let Some(video) = self.video.as_mut()
            && self.streaming
            && video.measured.0.elapsed() >= SENDING_EVERY
            && let Some(stats) = video.sending(self.fps, self.captured)
        {
            report(Report::Sending(stats));
        }
        Ok(switch)
    }
}

/// Whether a picture is black, as a screen is before what's shared draws:
/// Discord's client waits for one that isn't before sending a preview.
fn is_black(picture: &I420Buffer) -> bool {
    let (y, _, _) = picture.data();
    // Black's luma is 16; some of a picture of anything is brighter.
    y.iter().step_by(7).all(|&luma| luma <= 24)
}

/// A preview of a picture as Discord's client makes one: scaled down to fit
/// 512 by 288, a JPEG as a data URI.
fn thumbnail(picture: &I420Buffer) -> Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use image::{RgbaImage, codecs::jpeg::JpegEncoder};
    let (width, height) = fit(
        picture.width(),
        picture.height(),
        (THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT),
    );
    let mut rgba = RgbaImage::new(width, height);
    i420(picture).to_rgba(&mut Vec::new(), rgba.as_mut(), width, height);
    let mut jpeg = vec![];
    JpegEncoder::new_with_quality(&mut jpeg, 92).encode_image(&rgba)?;
    let mut url = String::from("data:image/jpeg;base64,");
    STANDARD.encode_string(jpeg, &mut url);
    Ok(url)
}

/// How a watched stream's sound plays, and Yapfast's word on hearing it.
struct Sound {
    speakers: Option<String>,
    hearing: Arc<AtomicBool>,
    volume: Arc<stream_audio::Volume>,
    controls: channel::Receiver<Control>,
}

fn show_stream_picture(
    writer: &mut Writer,
    picture: I420<'_>,
    turn: Turn,
    maximum: (u32, u32),
    scratch: &mut Vec<u8>,
    turned: &mut Vec<u8>,
) -> (u32, u32) {
    let (width, height) = turn.upright(picture.width, picture.height);
    let size = if writer.fits(width, height) && width <= maximum.0 && height <= maximum.1 {
        (width, height)
    } else {
        fit(width, height, maximum)
    };
    if turn == Turn::default()
        && size.0.is_multiple_of(2)
        && size.1.is_multiple_of(2)
        && size.0 <= 4096
        && size.1 <= 4096
        && writer.accepts_yuv()
    {
        writer.write_yuv(size.0, size.1, |pixels| {
            picture.pack_yuv(scratch, pixels, size.0, size.1);
        });
    } else {
        writer.write(size.0, size.1, |pixels| {
            picture.to_rgba_turned(scratch, turned, pixels, size, turn);
        });
    }
    size
}

/// How long a watched stream goes unseen before its frames are no longer
/// decoded: long enough that a tile scrolled past, or a glance at another
/// window, costs the streamer no keyframe.
const REST_AFTER: Duration = Duration::from_secs(5);

/// The connection asks on joining. A decoder can accept frames without
/// producing a picture or reporting an error. Retry until the first picture.
fn retry_first_picture(waiting: &mut Option<Instant>, now: Instant) -> bool {
    let Some(asked) = waiting else {
        return false;
    };
    if now.duration_since(*asked) < stream_connection::KEYFRAME_REQUESTS {
        return false;
    }
    *asked = now;
    true
}

/// Shows someone's stream: whole frames from the connection, decoded, then
/// scaled down if they don't fit, and plays its sound.
fn watch(
    server: StreamServer,
    mut writer: Writer,
    (max_width, max_height): (u32, u32),
    sound: Sound,
    hardware: bool,
    stop: &AtomicBool,
    report: &mut dyn FnMut(Report),
) -> Result<()> {
    let mut receiver = StreamReceiver::start(server, crate::decode::DECODES.to_vec())?;
    let _player = receiver.take_sounds().and_then(|sounds| {
        stream_audio::Player::start(
            sounds,
            sound.speakers,
            sound.hearing.clone(),
            sound.volume.clone(),
        )
        .inspect_err(|error| tracing::warn!(error = format!("{error:#}"), "watching without sound"))
        .ok()
    });
    let mut decoder: Option<Decoder> = None;
    // A frame that doesn't fit scales through this, a picture of the size
    // shown; one that does goes straight into the shared frame.
    let (mut scratch, mut turned) = (vec![], vec![]);
    let mut waiting = Some(Instant::now());
    let mut failures = 0u64;
    // Since when nothing has shown the pictures, and whether the decoder
    // rests meanwhile, with when it last asked for the keyframe to wake on.
    let (mut unseen_since, mut resting, mut asked) = (None::<Instant>, false, None::<Instant>);
    // For the Stream tab: what had come in at the last report, and the
    // pictures decoded and their size since.
    let mut measured = (Instant::now(), ReceivedSoFar::default());
    let (mut decoded, mut size) = (0u32, (0, 0));
    while !stop.load(Ordering::Relaxed) {
        while let Ok(control) = sound.controls.try_recv() {
            match control {
                Control::Hear(hearing) => sound.hearing.store(hearing, Ordering::Relaxed),
                Control::Volume(volume) => sound.volume.set(volume),
                _ => {}
            }
        }
        let now = Instant::now();
        if now.duration_since(measured.0) >= SENDING_EVERY {
            let received = receiver.received();
            let (since, before) = measured;
            let milliseconds = now.duration_since(since).as_millis().max(1) as u64;
            let bits = received.video_bytes.saturating_sub(before.video_bytes) * 8;
            report(Report::Receiving(WatchStats {
                decoder: decoder.as_ref().map_or("", Decoder::engine).to_owned(),
                codec: decoder
                    .as_ref()
                    .map_or("", |decoder| decoder.codec().name())
                    .to_owned(),
                width: size.0,
                height: size.1,
                fps: (u64::from(decoded) * 1000 / milliseconds) as u32,
                received_kbps: (bits / milliseconds) as u32,
                packets: received.video_packets,
                lost: received.lost,
                repaired: received.repaired,
                keyframe_requests: received.keyframe_requests,
                dropped: failures + received.unreadable + received.behind,
            }));
            measured = (now, received);
            decoded = 0;
        }
        if let Link::Ended(reason) = receiver.link() {
            bail!("Lost the stream: {reason}");
        }
        if retry_first_picture(&mut waiting, now) {
            receiver.request_keyframe();
        }
        let Some(frame) = receiver.next(Duration::from_millis(100)) else {
            continue;
        };
        // Once nothing has shown the stream for a while, its frames aren't
        // decoded either. When the window takes its last picture again, the
        // decoder starts again at a keyframe, which it asks for.
        if waiting.is_none() && writer.unseen() {
            let since = *unseen_since.get_or_insert_with(Instant::now);
            if !resting && since.elapsed() >= REST_AFTER {
                tracing::info!("nothing shows the stream; decoding stops until something does");
                resting = true;
            }
            if resting {
                continue;
            }
        } else {
            unseen_since = None;
            if resting && !frame.keyframe {
                if asked.is_none_or(|asked| asked.elapsed() >= Duration::from_secs(1)) {
                    receiver.request_keyframe();
                    asked = Some(Instant::now());
                }
                continue;
            }
            (resting, asked) = (false, None);
        }
        if decoder
            .as_ref()
            .is_none_or(|decoder| decoder.codec() != frame.codec)
        {
            decoder = Some(if hardware {
                Decoder::on_gpu(frame.codec)?
            } else {
                Decoder::new(frame.codec)?
            });
        }
        let Some(decoder) = decoder.as_mut() else {
            continue;
        };
        let picture = match decoder.decode(&frame.data) {
            Ok(Some(picture)) => {
                decoded += 1;
                size = (picture.width, picture.height);
                picture
            }
            Ok(None) => continue,
            Err(error) => {
                failures += 1;
                // The first of a run, and then now and again.
                if failures == 1 || failures.is_multiple_of(100) {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        failures,
                        keyframe = frame.keyframe,
                        size = frame.data.len(),
                        "a stream frame didn't decode"
                    );
                }
                receiver.request_keyframe();
                continue;
            }
        };
        // Decoded all the same until the decoder rests, since the frames
        // after it build on it, but not made into a picture nothing shows.
        if waiting.is_none() && writer.unseen() {
            continue;
        }
        // At the size the window draws it, which is mostly smaller than the
        // stream's: scaling the picture before it's made RGBA costs less than
        // the window scaling the RGBA.
        let most = match writer.wanted() {
            Some((width, height)) => (width.min(max_width), height.min(max_height)),
            None => (max_width, max_height),
        };
        let (width, height) = show_stream_picture(
            &mut writer,
            picture.i420(),
            Turn {
                turns: frame.orientation.turns,
                flip: frame.orientation.flip,
            },
            most,
            &mut scratch,
            &mut turned,
        );
        if waiting.take().is_some() {
            tracing::info!(width, height, codec = ?frame.codec, "showing the stream");
            report(Report::Streaming);
        }
    }
    Ok(())
}

/// Sleeps until the next frame is due, or returns false once told to stop.
fn next_frame(due: &mut Instant, fps: u32, stop: &AtomicBool) -> bool {
    if let Some(wait) = due.checked_duration_since(Instant::now()) {
        std::thread::sleep(wait);
    }
    *due = (*due + Duration::from_secs(1) / fps).max(Instant::now());
    !stop.load(Ordering::Relaxed)
}

fn test_pattern(mut sink: Sink, stop: &AtomicBool, report: &mut dyn FnMut(Report)) -> Result<()> {
    let (width, height) = (640, 360);
    let mut reported = None;
    let mut due = Instant::now();
    let mut frame = 0u64;
    let mut rgba = vec![0; (width * height * 4) as usize];
    let mut picture = I420Buffer::new(width, height);
    while next_frame(&mut due, sink.fps, stop) {
        let shift = (frame * 4) as u32;
        for (index, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (index as u32 % width, index as u32 / width);
            let bar = ((x + shift) * 8 / width) % 8;
            let level = 255 - (y * 128 / height) as u8;
            let on = |bit: u32| if bar & bit != 0 { level } else { 32 };
            pixel.copy_from_slice(&[on(4), on(2), on(1), 255]);
        }
        let (y_stride, u_stride, v_stride) = picture.strides();
        let (y, u, v) = picture.data_mut();
        // libyuv names formats by their order in a little-endian word: its
        // ABGR is R, G, B, A in memory.
        yuv_helper::abgr_to_i420(
            &rgba,
            width * 4,
            y,
            y_stride,
            u,
            u_stride,
            v,
            v_stride,
            width as i32,
            height as i32,
        );
        sink.captured = Some(("test pattern", width, height));
        let (w, h) = fit(width, height, sink.bounds);
        if reported != Some((w, h)) {
            report(Report::Sharing {
                width: w,
                height: h,
            });
            if reported.is_none() {
                report(Report::SourceSize { width, height });
            }
            reported = Some((w, h));
        }
        let scaled = ((w, h) != (width, height)).then(|| picture.scale(w as i32, h as i32));
        sink.frame(scaled.as_ref().unwrap_or(&picture))?;
        // Colour bars are all it shares.
        let previous_fps = sink.fps;
        let _switch = sink.check(report)?;
        if previous_fps != sink.fps {
            due = Instant::now() + Duration::from_secs(1) / sink.fps;
        }
        frame += 1;
    }
    Ok(())
}

fn i420(picture: &I420Buffer) -> I420<'_> {
    let (y, u, v) = picture.data();
    let (y_stride, u_stride, v_stride) = picture.strides();
    I420 {
        width: picture.width(),
        height: picture.height(),
        y,
        u,
        v,
        strides: [y_stride, u_stride, v_stride],
    }
}

// libwebrtc asks the screen sharing portal over D-Bus through GIO, but
// webrtc-sys only compiles against its headers.
#[cfg(target_os = "linux")]
#[link(name = "gio-2.0")]
#[link(name = "gobject-2.0")]
#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_main_context_iteration(
        context: *mut std::ffi::c_void,
        may_block: std::ffi::c_int,
    ) -> std::ffi::c_int;
}

/// Runs what's due on GLib's main context. The portal's D-Bus replies arrive
/// there, and nothing else runs it in this process: without this the
/// dialog never opens.
fn run_glib() {
    #[cfg(target_os = "linux")]
    // SAFETY: the default context; only the capture thread iterates it.
    while unsafe { g_main_context_iteration(std::ptr::null_mut(), 0) } != 0 {}
}

#[derive(Default)]
struct Captured {
    // Update both sizes together after a successful frame. A camera
    // can deliver its next frame while the worker is reading reports.
    size: Option<(u32, u32)>,
    source_size: Option<(u32, u32)>,
    /// Capture stopped for good, or a frame couldn't be sent.
    failed: Option<String>,
}

fn capture_screen(
    source: Source,
    sink: Sink,
    hide_cursor: bool,
    stop: &AtomicBool,
    report: &mut dyn FnMut(Report),
) -> Result<()> {
    let mut fps = sink.fps;
    let sink = Arc::new(Mutex::new(sink));
    let start = |source| Capture::start(source, &sink, !hide_cursor);
    let mut capture = start(source)?;
    // A screen, window or camera to share in its place, until it gives a
    // picture.
    let mut switching: Option<Capture> = None;
    let mut due = Instant::now();
    let mut reported = None;
    let mut reported_source = None;
    while next_frame(&mut due, fps, stop) {
        run_glib();
        #[cfg(all(windows, hwenc))]
        let direct = capture.try_direct(&sink, switching.is_none());
        #[cfg(not(all(windows, hwenc)))]
        let direct = false;
        if !direct {
            capture.capture_frame();
        }
        if let Some(next) = &mut switching {
            next.capture_frame();
        }
        let seen = capture.seen();
        if let Some(failure) = &seen.failed {
            bail!(if reported.is_none() && portal_picks() {
                "Screen sharing was cancelled, or this desktop has no screen sharing dialog."
                    .to_owned()
            } else {
                failure.clone()
            });
        }
        if seen.size != reported
            && let Some((width, height)) = seen.size
        {
            reported = seen.size;
            report(Report::Sharing { width, height });
        }
        let source_size = seen.source_size;
        drop(seen);
        if reported.is_some()
            && let Some(title) = capture.title.take()
        {
            report(Report::SourceTitle(title));
        }
        if source_size != reported_source
            && let Some((width, height)) = source_size
        {
            reported_source = source_size;
            report(Report::SourceSize { width, height });
        }
        if let Some(next) = &switching {
            let seen = next.seen();
            if let Some(failure) = &seen.failed {
                tracing::info!(failure, "sharing the same screen or window");
                drop(seen);
                switching = None;
            } else if seen.size.is_some() {
                drop(seen);
                capture = switching.take().expect("switching");
                // Discord shows what's shared now.
                let mut sink = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if sink.streaming {
                    sink.preview_due = Some(Instant::now());
                }
            }
        }
        let switch = {
            let mut sink = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let switch = sink.check(report)?;
            if fps != sink.fps {
                fps = sink.fps;
                due = Instant::now() + Duration::from_secs(1) / fps;
            }
            switch
        };
        if let Some(source) = switch {
            // A switch asked for while another waits replaces it.
            switching = None;
            match start(source) {
                Ok(next) => switching = Some(next),
                Err(error) => tracing::warn!(
                    error = format!("{error:#}"),
                    "sharing the same screen or window"
                ),
            }
        }
    }
    Ok(())
}

#[cfg(all(windows, hwenc))]
struct DirectCapture {
    id: usize,
    window: bool,
    last_frame: Option<Instant>,
    keyframe: bool,
}

/// A capturer sending a screen's, window's or camera's frames to the sink.
struct Capture {
    #[cfg(all(windows, hwenc))]
    direct: Option<DirectCapture>,
    /// A screen's or window's, which gives a frame when asked.
    capturer: Option<livekit::webrtc::desktop_capturer::DesktopCapturer>,
    /// A camera's, which sends its frames from its own thread.
    _camera: Option<crate::camera::Camera>,
    title: Option<String>,
    captured: Arc<Mutex<Captured>>,
}

impl Capture {
    /// Starts capturing `source`, or the screen or window chosen in the
    /// system's dialog where [`portal_picks`].
    fn start(source: Source, sink: &Arc<Mutex<Sink>>, include_cursor: bool) -> Result<Self> {
        if let Source::Camera(id) = &source {
            return Self::camera(id, sink);
        }
        use livekit::webrtc::desktop_capturer::{
            CaptureError, DesktopCaptureSourceType, DesktopCapturer,
        };
        let portal = portal_picks();
        let what = match source {
            _ if portal => "screen or window",
            Source::Window(_) => "window",
            _ => "screen",
        };
        let kind = match source {
            // The system's screen sharing dialog picks a screen or window.
            // libwebrtc has the generic capturer only on Linux and macOS, and
            // `portal_picks` is false elsewhere.
            #[cfg(target_os = "linux")]
            _ if portal => DesktopCaptureSourceType::Generic,
            Source::Window(_) => DesktopCaptureSourceType::Window,
            _ => DesktopCaptureSourceType::Screen,
        };
        let mut options = capturer_options(kind);
        options.set_include_cursor(include_cursor);
        let mut capturer = DesktopCapturer::new(options)
            .context("Screen sharing isn't available on this system.")?;
        let captured = Arc::new(Mutex::new(Captured::default()));
        let (into, seen) = (sink.clone(), captured.clone());
        let (source, title) = if portal {
            (None, "Screen or window".to_owned())
        } else {
            let listed = capturer.get_source_list();
            let count = listed.len();
            let (index, found) = listed
                .into_iter()
                .enumerate()
                .find(|(_, candidate)| match source {
                    Source::Display(id) | Source::Window(id) => candidate.id() == id,
                    _ => true,
                })
                .context("That screen or window is gone.")?;
            let title = if kind == DesktopCaptureSourceType::Window {
                let title = found.title();
                if title.trim().is_empty() {
                    "Application window".to_owned()
                } else {
                    title
                }
            } else {
                display_title(index, count)
            };
            (Some(found), title)
        };
        // WGC includes the cursor. Leave cursor-free shares on WebRTC.
        #[cfg(all(windows, hwenc))]
        let direct = source
            .as_ref()
            .filter(|_| include_cursor)
            .map(|s| DirectCapture {
                id: s.id() as usize,
                window: kind == DesktopCaptureSourceType::Window,
                last_frame: None,
                keyframe: true,
            });
        let mut buffer = None;
        capturer.start_capture(source, move |result| {
            let mut seen = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            match result {
                Ok(frame) => {
                    let (width, height) =
                        (frame.width().max(1) as u32, frame.height().max(1) as u32);
                    let (size, taken) = {
                        let mut sink = into.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                        let size = fit(width, height, sink.bounds);
                        sink.captured = Some((what, width, height));
                        (size, sink.desktop(&frame, size, &mut buffer))
                    };
                    match taken {
                        Ok(()) => {
                            seen.size = Some(size);
                            seen.source_size = Some((width, height));
                        }
                        Err(error) => seen.failed = Some(format!("{error:#}")),
                    }
                }
                // While the dialog is open, or between frames.
                Err(CaptureError::Temporary) => {}
                Err(CaptureError::Permanent) => {
                    seen.failed
                        .get_or_insert_with(|| "Screen sharing stopped.".into());
                }
            }
        });
        Ok(Self {
            #[cfg(all(windows, hwenc))]
            direct,
            capturer: Some(capturer),
            _camera: None,
            title: Some(title),
            captured,
        })
    }

    /// Films with the camera `id` into the sink, at the stream's size and
    /// frame rate at most. Each picture goes into a buffer kept for the next.
    fn camera(id: &str, sink: &Arc<Mutex<Sink>>) -> Result<Self> {
        let ((width, height), fps) = {
            let sink = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            (sink.bounds, sink.fps)
        };
        let mut next = Instant::now();
        let captured = Arc::new(Mutex::new(Captured::default()));
        let (into, seen) = (sink.clone(), captured.clone());
        let mut kept: Option<I420Buffer> = None;
        let camera = crate::camera::Camera::open_at(
            Some(id),
            (width, height, fps),
            Box::new(move |frame| {
                let mut sink = into.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let now = Instant::now();
                if now < next {
                    return;
                }
                let period = Duration::from_secs(1) / sink.fps;
                next = (next + period).max(now + period / 2);
                let size = (frame.width, frame.height);
                if kept
                    .as_ref()
                    .is_none_or(|picture| (picture.width(), picture.height()) != size)
                {
                    kept = Some(I420Buffer::new(frame.width, frame.height));
                }
                let picture = kept.as_mut().expect("made above");
                copy_planes(frame, picture);
                // The camera fits the stream already; an odd size, which
                // codecs can't take, loses a row or a column.
                let fitted = fit(size.0, size.1, sink.bounds);
                let scaled =
                    (fitted != size).then(|| picture.scale(fitted.0 as i32, fitted.1 as i32));
                sink.captured = Some(("camera", size.0, size.1));
                let taken = sink.frame(scaled.as_ref().unwrap_or(picture));
                drop(sink);
                let mut seen = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                match taken {
                    Ok(()) => {
                        seen.size = Some(fitted);
                        seen.source_size = Some(size);
                    }
                    Err(error) => seen.failed = Some(format!("{error:#}")),
                }
            }),
        )?;
        Ok(Self {
            #[cfg(all(windows, hwenc))]
            direct: None,
            capturer: None,
            _camera: Some(camera),
            title: Some("Camera".to_owned()),
            captured,
        })
    }

    /// Use the texture path only while no CPU picture is needed. Dropping
    /// the texture encoder makes the ordinary path negotiate the next one.
    #[cfg(all(windows, hwenc))]
    fn try_direct(&mut self, sink: &Mutex<Sink>, stable: bool) -> bool {
        let Some(direct) = self.direct.as_mut() else {
            return false;
        };
        let mut sink = sink.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let quality = sink.hardware;
        let fps = sink.fps;
        let start = sink.started;
        let eligible = stable
            && sink.streaming
            && sink.server.is_none()
            && (sink.writer.preview_paused() || sink.writer.unseen())
            && sink.preview_due.is_none_or(|due| due > now);
        let bounds = sink.bounds;
        let Some(video) = sink.video.as_mut() else {
            return false;
        };
        let Some(encoder) = video.encoder.as_mut() else {
            direct.last_frame = None;
            return false;
        };
        let size = encoder.size();
        let source = self
            .captured
            .try_lock()
            .ok()
            .and_then(|seen| seen.source_size);
        if !eligible
            || quality.is_none()
            || !encoder.hardware()
            || source.is_none_or(|(w, h)| fit(w, h, bounds) != size)
            || video.sender.codec() != Some(encoder.codec())
        {
            if direct.last_frame.take().is_some() {
                video.encoder = None;
            }
            return false;
        }
        let result = (|| -> Result<()> {
            if direct.last_frame.is_none() {
                encoder.capture(direct.id, direct.window, quality.expect("checked hardware"))?;
                direct.last_frame = Some(now);
                direct.keyframe = true;
            }
            let (width, height) = size;
            let cap = stream_connection::max_bitrate(height);
            let wanted = (video.sender.target().min(cap.into()) / 1000) as u32;
            if wanted.abs_diff(encoder.bitrate()) > encoder.bitrate() / 10 {
                encoder.set_bitrate(wanted)?;
            }
            direct.keyframe |= video.sender.take_keyframe_request();
            if let Some(frame) = encoder.texture(direct.keyframe)? {
                direct.last_frame = Some(now);
                direct.keyframe = false;
                video.sender.send_at(
                    stream_connection::Frame {
                        data: frame.data,
                        codec: encoder.codec(),
                        timestamp: (start.elapsed().as_micros() as u64 * encode::CLOCK / 1_000_000)
                            as u32,
                        keyframe: frame.keyframe,
                    },
                    width,
                    height,
                    fps,
                );
            } else if direct
                .last_frame
                .is_some_and(|last| last.elapsed() > Duration::from_millis(500))
            {
                bail!("no desktop texture available");
            }
            Ok(())
        })();
        match result {
            Ok(()) => true,
            Err(error) => {
                tracing::debug!(%error, "resuming desktop capture through WebRTC");
                video.encoder = None;
                self.direct = None;
                false
            }
        }
    }

    /// Asks a screen's or window's capturer for a frame; a camera sends its
    /// own.
    fn capture_frame(&mut self) {
        if let Some(capturer) = &mut self.capturer {
            capturer.capture_frame();
        }
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Captured> {
        self.captured
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Copies a camera's picture into `picture`, of the same size.
fn copy_planes(frame: &crate::picture::I420<'_>, picture: &mut I420Buffer) {
    debug_assert!(!frame.is_nv12(), "copy_planes requires planar I420");
    let (width, height) = (frame.width as usize, frame.height as usize);
    let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
    let (y_stride, u_stride, v_stride) = picture.strides();
    let into_strides = [y_stride, u_stride, v_stride];
    let (y, u, v) = picture.data_mut();
    for (plane, (from, into)) in [(frame.y, y), (frame.u, u), (frame.v, v)]
        .into_iter()
        .enumerate()
    {
        let (width, height) = if plane == 0 {
            (width, height)
        } else {
            (chroma_width, chroma_height)
        };
        let rows = from
            .chunks(frame.strides[plane] as usize)
            .zip(into.chunks_mut(into_strides[plane] as usize));
        for (from, into) in rows.take(height) {
            into[..width].copy_from_slice(&from[..width]);
        }
    }
}

/// A captured frame as an I420 picture of its size.
fn picture_of(frame: &DesktopFrame) -> I420Buffer {
    let mut buffer = None;
    desktop_picture(frame, &mut buffer);
    buffer.expect("filled desktop picture")
}

fn desktop_buffer(buffer: &mut Option<I420Buffer>, width: u32, height: u32) -> &mut I420Buffer {
    if buffer
        .as_ref()
        .is_some_and(|p| (p.width(), p.height()) != (width, height))
    {
        *buffer = None;
    }
    buffer.get_or_insert_with(|| I420Buffer::new(width, height))
}

fn desktop_picture<'a>(
    frame: &DesktopFrame,
    buffer: &'a mut Option<I420Buffer>,
) -> &'a mut I420Buffer {
    let (width, height) = (frame.width().max(1) as u32, frame.height().max(1) as u32);
    let picture = desktop_buffer(buffer, width, height);
    let (y_stride, u_stride, v_stride) = picture.strides();
    let (y, u, v) = picture.data_mut();
    // libyuv's ARGB is B, G, R, A in memory, as the capturer's frames are.
    yuv_helper::argb_to_i420(
        frame.data(),
        frame.stride(),
        y,
        y_stride,
        u,
        u_stride,
        v,
        v_stride,
        width as i32,
        height as i32,
    );
    picture
}

/// How long [`glance`] waits for a picture of a screen that isn't black,
/// before showing the last it took, or none.
const GLANCE_WAIT: Duration = Duration::from_millis(1500);

/// Takes one thumbnail per display or window. Unavailable sources are skipped
/// so a closed or minimized window does not prevent the remaining previews.
fn glance(
    screens: &[u64],
    windows: &[u64],
    max_width: u32,
    max_height: u32,
    stop: &AtomicBool,
    report: &mut dyn FnMut(Report),
) {
    let mut scratch = Vec::new();
    for (id, window) in screens
        .iter()
        .map(|&id| (id, false))
        .chain(windows.iter().map(|&id| (id, true)))
    {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match glance_at(id, window, stop) {
            Ok(Some(picture)) => {
                let (source_width, source_height) = (picture.width(), picture.height());
                let (width, height) = fit(source_width, source_height, (max_width, max_height));
                let mut rgba = vec![0; (width * height * 4) as usize];
                i420(&picture).to_rgba(&mut scratch, &mut rgba, width, height);
                report(Report::Screen {
                    id,
                    source_width,
                    source_height,
                    window,
                    width,
                    height,
                    rgba,
                });
            }
            Ok(None) => tracing::info!(id, "no picture of the screen came"),
            Err(error) => tracing::warn!(id, "no picture of the screen: {error:#}"),
        }
    }
}

/// A picture of the display or window listed by `id`, at its own size.
fn glance_at(id: u64, window: bool, stop: &AtomicBool) -> Result<Option<I420Buffer>> {
    use livekit::webrtc::desktop_capturer::{
        CaptureError, DesktopCaptureSourceType, DesktopCapturer,
    };
    let mut capturer = DesktopCapturer::new(capturer_options(if window {
        DesktopCaptureSourceType::Window
    } else {
        DesktopCaptureSourceType::Screen
    }))
    .context("Screen sharing isn't available on this system.")?;
    let source = capturer
        .get_source_list()
        .into_iter()
        .find(|listed| listed.id() == id)
        .context("That screen is gone.")?;
    // The last picture taken, and whether capture stopped for good.
    let taken = Arc::new(Mutex::new((None::<I420Buffer>, false)));
    let into = taken.clone();
    capturer.start_capture(Some(source), move |result| {
        let mut taken = into.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match result {
            Ok(frame) => taken.0 = Some(picture_of(&frame)),
            Err(CaptureError::Temporary) => {}
            Err(CaptureError::Permanent) => taken.1 = true,
        }
    });
    // A screen's first picture can come black, before the system has
    // drawn it for the capturer.
    let deadline = Instant::now() + GLANCE_WAIT;
    loop {
        capturer.capture_frame();
        let mut taken = taken
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let lit = taken.0.as_ref().is_some_and(|picture| !is_black(picture));
        if lit || taken.1 || Instant::now() >= deadline || stop.load(Ordering::Relaxed) {
            return Ok(taken.0.take());
        }
        drop(taken);
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Pixels in a report as base64: a third bigger than they are, where JSON's
/// array of numbers would be up to four times.
mod base64_pixels {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(pixels: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(pixels))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        // base64 has nothing JSON escapes, so the line lends it as it is.
        let text = <&str>::deserialize(deserializer)?;
        STANDARD.decode(text).map_err(serde::de::Error::custom)
    }
}

/// Whether streams encode on the GPU where it has an encoder: Settings'
/// choice, on until the UI says.
static HARDWARE: AtomicBool = AtomicBool::new(true);
/// Whether watched streams decode on the graphics card where it can: Settings'
/// choice, on until the UI says.
static HARDWARE_DECODING: AtomicBool = AtomicBool::new(true);
static ENHANCED_PREVIEW: AtomicBool = AtomicBool::new(false);
static HIDE_CURSOR: AtomicBool = AtomicBool::new(false);

/// Applies to the next stream and every source it switches to.
pub fn set_hide_cursor(hide: bool) {
    HIDE_CURSOR.store(hide, Ordering::Relaxed);
}

pub fn set_enhanced_preview(on: bool) {
    ENHANCED_PREVIEW.store(on, Ordering::Relaxed);
}

/// Encodes streams started from now on with the GPU's encoder, or not.
pub fn set_hardware_encoding(on: bool) {
    HARDWARE.store(on, Ordering::Relaxed);
}

/// Decodes streams watched from now on on the graphics card, or not.
pub fn set_hardware_decoding(on: bool) {
    HARDWARE_DECODING.store(on, Ordering::Relaxed);
}

/// Yapfast's handle on a running worker. Dropping it stops the worker.
pub struct Worker {
    /// Shared with the thread reading its reports, which waits on it when
    /// it ends without saying so.
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
}

impl Worker {
    /// Starts sharing `source`, with frames for the UI in a new [`Frames`].
    pub fn share(
        source: Source,
        quality: StreamQuality,
        audio: StreamAudio,
    ) -> Result<(Self, Frames, mpsc::UnboundedReceiver<Report>)> {
        let source = picked(source);
        let enhanced_preview = ENHANCED_PREVIEW.load(Ordering::Relaxed);
        let (width, height) = quality.resolution.bounds();
        let (preview_width, preview_height) = if enhanced_preview {
            Resolution::Source.bounds()
        } else {
            (PREVIEW_WIDTH, PREVIEW_HEIGHT)
        };
        let frames = Frames::create(preview_width, preview_height)?;
        frames.set_preview_paused(true);
        let hardware = HARDWARE.load(Ordering::Relaxed);
        // The menu shows the checkbox of the encoding Settings chose, so
        // x264 standing in for a GPU without an encoder follows the GPU's.
        let high_quality = if hardware {
            quality.gpu_high_quality
        } else {
            quality.high_quality
        };
        let job = Job::Share {
            source,
            hide_cursor: HIDE_CURSOR.load(Ordering::Relaxed),
            audio,
            frames: frames.path().context("the video frames file has no name")?,
            width,
            height,
            fps: quality.fps,
            effort: if high_quality {
                Effort::High
            } else {
                Effort::Light
            },
            hardware,
            gpu_effort: if quality.gpu_high_quality {
                Effort::High
            } else {
                Effort::Light
            },
            enhanced_preview,
        };
        let (worker, reports) = Self::start(&job)?;
        Ok((worker, frames, reports))
    }

    /// Starts taking pictures of `screens` for the share menu, each fitting
    /// `width` by `height`. They come as [`Report::Screen`]s, then
    /// [`Report::Ended`].
    pub fn glance(
        screens: Vec<u64>,
        windows: Vec<u64>,
        width: u32,
        height: u32,
    ) -> Result<(Self, mpsc::UnboundedReceiver<Report>)> {
        Self::start(&Job::Glance {
            screens,
            windows,
            width,
            height,
        })
    }

    /// Starts watching the stream at `server`, with pictures for the UI in a
    /// new [`Frames`].
    pub fn watch(
        server: &StreamServer,
        speakers: Option<String>,
        deafened: bool,
        volume: f32,
    ) -> Result<(Self, Frames, mpsc::UnboundedReceiver<Report>)> {
        let frames = Frames::create(WATCH_WIDTH, WATCH_HEIGHT)?;
        let job = Job::Watch {
            server: server.clone(),
            frames: frames.path().context("the video frames file has no name")?,
            width: WATCH_WIDTH,
            height: WATCH_HEIGHT,
            speakers,
            deafened,
            volume,
            hardware: HARDWARE_DECODING.load(Ordering::Relaxed),
        };
        let (worker, reports) = Self::start(&job)?;
        Ok((worker, frames, reports))
    }

    /// Starts playing the video file at `file`, which may still be
    /// downloading, with pictures that fit `width` by `height` for the UI in
    /// a new [`Frames`].
    pub fn play(
        file: PathBuf,
        size: Option<u64>,
        frame: Option<(u32, u32)>,
        speakers: Option<String>,
        volume: f32,
    ) -> Result<(Self, Frames, mpsc::UnboundedReceiver<Report>)> {
        // A sound file draws nothing, so its frames file holds a pixel.
        let (width, height) = frame.unwrap_or((1, 1));
        let frames = match frame {
            Some(_) => Frames::create(WATCH_WIDTH, WATCH_HEIGHT)?,
            None => Frames::create(1, 1)?,
        };
        let job = Job::Play {
            file,
            size,
            frames: frames.path().context("the video frames file has no name")?,
            width: width.min(WATCH_WIDTH),
            height: height.min(WATCH_HEIGHT),
            speakers,
            volume,
            audio: frame.is_none(),
        };
        let (worker, reports) = Self::start(&job)?;
        Ok((worker, frames, reports))
    }

    /// Tells a playing video worker what to do.
    pub fn tell(&mut self, control: &Control) -> Result<()> {
        self.control(control)
    }

    /// Tells a watching worker whether to play the stream's sound.
    pub fn hear(&mut self, hearing: bool) -> Result<()> {
        self.control(&Control::Hear(hearing))
    }

    /// Tells a watching worker how loud to play the stream's sound.
    pub fn volume(&mut self, volume: f32) -> Result<()> {
        self.control(&Control::Volume(volume))
    }

    /// Hands the worker the server Discord started the stream on.
    pub fn send(&mut self, server: &StreamServer) -> Result<()> {
        self.control(&Control::Send(server.clone()))
    }

    /// Tells a sharing worker to share `source` in place of what it shares.
    pub fn switch(&mut self, source: Source) -> Result<()> {
        self.control(&Control::Switch(picked(source)))
    }

    fn control(&mut self, control: &Control) -> Result<()> {
        let line = serde_json::to_string(control)?;
        let stdin = self
            .stdin
            .as_mut()
            .context("the stream worker has stopped")?;
        writeln!(stdin, "{line}").context("could not reach the stream worker")?;
        Ok(())
    }

    fn start(job: &Job) -> Result<(Self, mpsc::UnboundedReceiver<Report>)> {
        // Tests run from their own binary, so they name Yapfast's.
        let program = match std::env::var_os("YAPFAST_STREAM_WORKER") {
            Some(program) => PathBuf::from(program),
            None => running_yapfast()?,
        };
        let mut command = Command::new(program);
        command
            .arg(ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        crate::logging::configure_worker(&mut command);
        if crate::picture::wakes_for_frames() {
            command.env(FRAME_LINES, "1");
        }
        // NVIDIA's driver holds a card that decodes at the clocks it computes
        // at, about 115 W on an RTX 3090 for one stream. This leaves the
        // clocks to the work; a driver that doesn't know it ignores it.
        if matches!(job, Job::Watch { hardware: true, .. }) {
            command.env("CUDA_DISABLE_PERF_BOOST", "1");
        }
        let mut child = command
            .spawn()
            .context("could not start the stream worker")?;
        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take();
        if let Some(stderr) = child.stderr.take() {
            crate::logging::forward_worker_stderr(stderr)
                .context("could not read the stream worker's diagnostics")?;
        }
        let line = serde_json::to_string(job)?;
        if let Some(stdin) = stdin.as_mut() {
            writeln!(stdin, "{line}").context("could not reach the stream worker")?;
        }
        let (reports, receiver) = mpsc::unbounded_channel();
        let unexpected = match job {
            Job::Play { .. } => "The video stopped unexpectedly.",
            _ => "Screen sharing stopped unexpectedly.",
        };
        let child = Arc::new(Mutex::new(child));
        let mut last = Last::new(job);
        let waited = child.clone();
        // The caller's, so a test's logger hears this thread too.
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        std::thread::Builder::new()
            .name("yapfast-stream-reports".into())
            .spawn(move || {
                let _logging = tracing::dispatcher::set_default(&dispatch);
                let mut ended = false;
                for line in stdout
                    .into_iter()
                    .flat_map(|stdout| BufReader::new(stdout).lines().map_while(Result::ok))
                {
                    if line == crate::frames::FRAME_LINE {
                        crate::picture::frame_made();
                        continue;
                    }
                    match serde_json::from_str::<Report>(&line) {
                        Ok(report) => {
                            ended |= matches!(report, Report::Ended { .. });
                            last.saw(&report);
                            if reports.send(report).is_err() {
                                return;
                            }
                        }
                        Err(error) => tracing::warn!(%error, "unknown stream worker report"),
                    }
                }
                if !ended {
                    last.log(exited(&waited));
                    let _ = reports.send(Report::Ended {
                        error: Some(unexpected.into()),
                    });
                }
            })
            .context("could not start the stream worker")?;
        Ok((Self { child, stdin }, receiver))
    }
}

/// The Yapfast that's running, to start as the worker. On Linux that's
/// `/proc/self/exe`, which still opens after a rebuild or an update replaced
/// Yapfast's file, where its path names a deleted file; it also keeps the worker
/// the same version as the window it talks to.
fn running_yapfast() -> Result<PathBuf> {
    if cfg!(target_os = "linux") {
        return Ok(PathBuf::from("/proc/self/exe"));
    }
    std::env::current_exe().context("could not find Yapfast to start streaming")
}

/// What a worker's reports last said about its job, to log if it ends
/// without saying why.
struct Last {
    job: &'static str,
    /// The encoder's engine and codec, once a share reports how it goes out.
    encoder: Option<(String, String)>,
    /// The size reported, or the size the job fits in until one is.
    size: (u32, u32),
    reported: bool,
}

impl Last {
    fn new(job: &Job) -> Self {
        Self {
            job: job.kind(),
            encoder: None,
            size: job.bounds(),
            reported: false,
        }
    }

    fn saw(&mut self, report: &Report) {
        match report {
            Report::Sharing { width, height } | Report::Opened { width, height, .. } => {
                (self.size, self.reported) = ((*width, *height), true);
            }
            Report::Sending(stats) => {
                (self.size, self.reported) = ((stats.width, stats.height), true);
                self.encoder = Some((stats.engine.clone(), stats.codec.clone()));
            }
            _ => {}
        }
    }

    /// Warns that the worker ended without a [`Report::Ended`], and how.
    /// What it wrote to standard error before that is already in the log,
    /// through [`crate::logging::for_worker`].
    fn log(&self, exit: String) {
        let (width, height) = self.size;
        let (engine, codec) = self
            .encoder
            .as_ref()
            .map_or(("unknown", "unknown"), |(engine, codec)| {
                (engine.as_str(), codec.as_str())
            });
        let size = if self.reported {
            format!("{width}x{height}")
        } else {
            format!("up to {width}x{height}")
        };
        tracing::warn!(
            job = self.job,
            engine,
            codec,
            size,
            exit,
            "the stream worker ended without saying why"
        );
    }
}

/// How the worker ended, once its output closed: it has exited by then, or
/// is about to.
fn exited(child: &Mutex<Child>) -> String {
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let waited = child.lock().map(|mut child| child.try_wait());
        match waited {
            Ok(Ok(Some(status))) => return how(status),
            Ok(Ok(None)) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(Ok(None)) => return "still running".into(),
            Ok(Err(error)) => return format!("unknown ({error})"),
            Err(_) => return "unknown".into(),
        }
    }
}

/// An exit status for the log: the signal that killed it on Unix, such as
/// `signal=11 (SIGSEGV)`, or its exit code.
fn how(status: ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let core = if status.core_dumped() {
                ", core dumped"
            } else {
                ""
            };
            return match signal_name(signal) {
                Some(name) => format!("signal={signal} ({name}{core})"),
                None => format!("signal={signal}{core}"),
            };
        }
    }
    match status.code() {
        // Windows reports a crash as an NTSTATUS code, such as 0xC0000005
        // for an access violation.
        #[cfg(windows)]
        Some(code) if code < 0 => format!("code={code} ({:#010X})", code as u32),
        Some(code) => format!("code={code}"),
        None => status.to_string(),
    }
}

/// The name of a signal that commonly ends a process.
#[cfg(unix)]
fn signal_name(signal: i32) -> Option<&'static str> {
    Some(match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        #[cfg(target_os = "linux")]
        7 => "SIGBUS",
        #[cfg(not(target_os = "linux"))]
        10 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => return None,
    })
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "stop");
        }
        let Ok(mut child) = self.child.lock() else {
            return;
        };
        // The worker checks for the stop between frames.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        tracing::warn!("the stream worker didn't stop; ending it");
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::Resolution;

    #[test]
    fn desktop_storage_tracks_source_size() {
        let mut buffer = None;
        let y = desktop_buffer(&mut buffer, 321, 181).data().0.as_ptr();
        assert_eq!(desktop_buffer(&mut buffer, 321, 181).data().0.as_ptr(), y);
        let resized = desktop_buffer(&mut buffer, 1280, 720);
        assert_eq!((resized.width(), resized.height()), (1280, 720));
    }

    #[test]
    fn stream_start_retries_until_the_decoder_outputs_a_picture() {
        let start = Instant::now();
        let mut waiting = Some(start);
        // The decoder can consume a whole run of frames without a picture
        // or an error. Receiving frames must not postpone the next request.
        let requests: Vec<_> = (0..=1200)
            .step_by(10)
            .filter(|&ms| retry_first_picture(&mut waiting, start + Duration::from_millis(ms)))
            .collect();
        assert_eq!(requests, [500, 1000]);
        waiting = None;
        assert!(!retry_first_picture(
            &mut waiting,
            start + Duration::from_secs(2)
        ));
    }

    /// A plugin's share at 90 or 120 frames a second runs at that rate, not
    /// at the 60 Yapfast's menu stops at; what the encoder can't take is
    /// brought into 1 to 120.
    #[test]
    fn a_share_keeps_the_frame_rate_asked_up_to_the_encoders_most() {
        for fps in [1, 5, 15, 30, 60, 90, 120] {
            assert_eq!(share_fps(fps), fps);
        }
        assert_eq!(share_fps(0), 1);
        assert_eq!(share_fps(144), MOST_FPS);
    }

    #[test]
    fn gpu_frames_pack_chroma_side_by_side_and_keep_rotation_in_rgba() {
        let frames = Frames::create(8, 8).unwrap();
        let mut writer = Writer::open(&frames.path().unwrap()).unwrap();
        let picture = I420 {
            width: 8,
            height: 4,
            y: &[82; 32],
            u: &[90; 8],
            v: &[240; 8],
            strides: [8, 4, 4],
        };
        let mut draw = |turns, size| {
            show_stream_picture(
                &mut writer,
                picture,
                Turn { turns, flip: false },
                size,
                &mut vec![],
                &mut vec![],
            )
        };
        draw(0, (8, 4));
        frames.accept_yuv();
        assert_eq!(frames.take(|_, _, bytes| bytes.len()), Some(128));
        for size in [(8, 4), (4, 2)] {
            draw(0, size);
            frames
                .take(|w, h, p| {
                    let (y, uv) = p.split_at((w * h) as usize);
                    assert!(y.iter().all(|&v| v == 82));
                    assert_eq!(uv.len(), y.len() / 2);
                    for row in uv.chunks_exact(w as usize) {
                        let (u, v) = row.split_at(w as usize / 2);
                        assert!(u.iter().all(|&n| n == 90) && v.iter().all(|&n| n == 240));
                    }
                })
                .unwrap();
        }
        draw(1, (8, 8));
        assert_eq!(frames.take(|_, _, bytes| bytes.len()), Some(128));
    }

    #[test]
    fn shows_mobile_streams_upright_when_the_phone_turns() {
        // Left half dark, right half light, sent as landscape pixels.
        let y: Vec<_> = (0..32)
            .map(|index| if index % 8 < 4 { 16 } else { 235 })
            .collect();
        let (u, v) = ([128; 8], [128; 8]);
        let picture = I420 {
            width: 8,
            height: 4,
            y: &y,
            u: &u,
            v: &v,
            strides: [8, 4, 4],
        };
        for maximum in [(8, 8), (8, 4)] {
            let frames = Frames::create(maximum.0, maximum.1).unwrap();
            let mut writer = Writer::open(&frames.path().unwrap()).unwrap();
            let (mut scratch, mut turned) = (vec![], vec![]);
            // Landscape, both portrait directions, upside down, then back.
            for turns in [0, 1, 3, 2, 0] {
                let size = show_stream_picture(
                    &mut writer,
                    picture,
                    Turn { turns, flip: false },
                    maximum,
                    &mut scratch,
                    &mut turned,
                );
                let expected = if turns % 2 == 1 {
                    if maximum.1 == 4 { (2, 4) } else { (4, 8) }
                } else {
                    (8, 4)
                };
                assert_eq!(size, expected);
                let shown = frames
                    .take(|width, height, rgba| {
                        ((width, height), rgba[0] > 128, rgba[rgba.len() - 4] > 128)
                    })
                    .unwrap();
                assert_eq!(shown, (expected, turns >= 2, turns < 2));
            }
        }
    }

    /// A worker that dies without a [`Report::Ended`] logs a warning with
    /// how it ended and the job it had, and the UI still gets the popup's
    /// error.
    #[cfg(unix)]
    #[test]
    fn a_worker_that_dies_says_how() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let died = |script: &str| {
            let worker = directory.path().join("worker");
            std::fs::write(&worker, format!("#!/bin/sh\nread job\n{script}\n")).unwrap();
            std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o755)).unwrap();
            let logged = Arc::new(Mutex::new(Vec::new()));
            let writer = logged.clone();
            let logger = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_writer(move || Logged(writer.clone()))
                .finish();
            let _logging = tracing::subscriber::set_default(logger);
            // SAFETY: only this test starts a worker and reads the variable,
            // and no test running beside it changes the environment.
            unsafe { std::env::set_var("YAPFAST_STREAM_WORKER", &worker) };
            let (worker, mut reports) = Worker::start(&Job::Glance {
                screens: vec![],
                windows: vec![],
                width: 320,
                height: 180,
            })
            .unwrap();
            assert_eq!(
                reports.blocking_recv(),
                Some(Report::Ended {
                    error: Some("Screen sharing stopped unexpectedly.".into())
                })
            );
            drop(worker);
            String::from_utf8(logged.lock().unwrap().clone()).unwrap()
        };

        // No core file: the shell's would be in the way.
        let log = died("ulimit -c 0; kill -SEGV $$");
        assert!(log.contains("WARN"), "{log}");
        assert!(
            log.contains("the stream worker ended without saying why"),
            "{log}"
        );
        assert!(log.contains("exit=\"signal=11 (SIGSEGV"), "{log}");
        assert!(log.contains("job=\"glance\""), "{log}");
        assert!(log.contains("size=\"up to 320x180\""), "{log}");
        assert!(log.contains("engine=\"unknown\""), "{log}");

        let log = died("exit 3");
        assert!(log.contains("exit=\"code=3\""), "{log}");
    }

    /// Collects a test's log.
    #[cfg(unix)]
    struct Logged(Arc<Mutex<Vec<u8>>>);

    #[cfg(unix)]
    impl Write for Logged {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[cfg(unix)]
    #[test]
    fn says_which_signal_ended_it() {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(how(ExitStatus::from_raw(11)), "signal=11 (SIGSEGV)");
        assert_eq!(
            how(ExitStatus::from_raw(6 | 0x80)),
            "signal=6 (SIGABRT, core dumped)"
        );
        assert_eq!(how(ExitStatus::from_raw(1 << 8)), "code=1");
    }

    #[test]
    fn the_worker_is_the_running_yapfast() {
        // Here that's the test binary, which lists its tests and exits.
        let program = running_yapfast().unwrap();
        let status = std::process::Command::new(program)
            .args(["--list", "--format", "terse"])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn fits_frames_with_even_sizes() {
        assert_eq!(fit(1920, 1080, (1280, 720)), (1280, 720));
        assert_eq!(fit(3440, 1440, (1280, 720)), (1280, 534));
        assert_eq!(fit(801, 601, (1280, 720)), (800, 600), "never larger");
    }

    /// With the GPU, AV1 and H265 before H264 where they open, and an
    /// encoder for the first; without it, H264 alone, on x264.
    #[test]
    fn offers_the_gpus_codecs_first() {
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let (_controls, received) = channel::channel();
        let mut sink = Sink {
            writer: Writer::open(&frames.path().unwrap()).unwrap(),
            controls: received,
            server: None,
            sound: StreamAudio::Off,
            audio_error: None,
            video: None,
            bounds: Resolution::Source.bounds(),
            fps: 30,
            effort: Effort::Light,
            hardware: Some(Effort::Light),
            enhanced_preview: false,
            next_local_preview: None,
            preview_scratch: Vec::new(),
            preview_scaler: Scaler::default(),
            started: Instant::now(),
            streaming: false,
            preview_due: None,
            thumbnail: None,
            lost: None,
            captured: None,
        };
        let now = Instant::now();
        assert!(!sink.needs_picture(now));
        sink.preview_due = Some(now + THUMBNAIL_EVERY);
        assert!(!sink.needs_picture(now));
        assert!(sink.needs_picture(now + THUMBNAIL_EVERY));
        sink.preview_due = None;
        let (offers, encoder) = sink.offers(320, 180).unwrap();
        eprintln!("offering {offers:?}, encoding with {}", encoder.engine());
        assert_eq!(offers.last(), Some(&Codec::H264));
        let mut order = ADVANCED_CODECS.iter().chain([&Codec::H264]);
        assert!(
            offers.iter().all(|codec| order.any(|next| next == codec)),
            "in order"
        );
        assert_eq!(encoder.codec(), offers[0]);
        sink.hardware = None;
        let (offers, encoder) = sink.offers(320, 180).unwrap();
        assert_eq!((offers, encoder.engine()), (vec![Codec::H264], "x264"));
    }

    #[test]
    fn previews_what_it_sends_at_a_smaller_size() {
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let (_controls, received) = channel::channel();
        let mut sink = Sink {
            writer: Writer::open(&frames.path().unwrap()).unwrap(),
            controls: received,
            server: None,
            sound: StreamAudio::Off,
            audio_error: None,
            video: None,
            bounds: Resolution::Source.bounds(),
            fps: 30,
            effort: Effort::Light,
            hardware: None,
            enhanced_preview: false,
            next_local_preview: None,
            preview_scratch: Vec::new(),
            preview_scaler: Scaler::default(),
            started: Instant::now(),
            streaming: false,
            preview_due: None,
            thumbnail: None,
            lost: None,
            captured: None,
        };
        // A 1080p picture, mid-grey: luma and chroma halfway.
        let (share_width, share_height) = Resolution::P1080.bounds();
        let mut picture = I420Buffer::new(share_width, share_height);
        let (y, u, v) = picture.data_mut();
        y.fill(126);
        u.fill(128);
        v.fill(128);
        sink.frame(&picture).unwrap();
        let (width, height, first) = frames
            .take(|width, height, pixels| (width, height, pixels[..4].to_vec()))
            .unwrap();
        assert_eq!((width, height), (PREVIEW_WIDTH, PREVIEW_HEIGHT));
        assert!(
            first[..3].iter().all(|&level| level.abs_diff(128) < 4),
            "{first:?}"
        );
        assert_eq!(first[3], 255);

        frames.want(320, 180);
        sink.frame(&picture).unwrap();
        assert_eq!(frames.take(|w, h, _| (w, h)), Some((320, 180)));

        let frames = Frames::create(share_width, share_height).unwrap();
        frames.want(320, 180);
        sink.writer = Writer::open(&frames.path().unwrap()).unwrap();
        sink.fps = 60;
        let now = Instant::now();
        assert!(sink.local_preview_due(now));
        assert!(!sink.local_preview_due(now + Duration::from_millis(17)));
        assert!(sink.local_preview_due(now + Duration::from_millis(34)));

        sink.enhanced_preview = true;
        assert!(sink.local_preview_due(now + Duration::from_millis(51)));
        sink.writer.write(2, 2, |pixels| pixels.fill(0));
        assert!(!sink.local_preview_due(now + Duration::from_millis(68)));
        assert!(sink.local_preview_due(now + Duration::from_millis(85)));
        assert_eq!(frames.take(|w, h, _| (w, h)), Some((2, 2)));
        assert!(sink.local_preview_due(now + Duration::from_millis(86)));
        sink.frame(&picture).unwrap();
        assert_eq!(
            frames.take(|w, h, _| (w, h)),
            Some((320, 180)),
            "at the size the window draws it"
        );
        frames.want(2560, 1440);
        sink.frame(&picture).unwrap();
        assert_eq!(
            frames.take(|w, h, _| (w, h)),
            Some((share_width, share_height)),
            "past 720p, up to the stream's size"
        );
    }

    /// A preview the window has left untaken for a while, because it isn't
    /// on screen, isn't replaced: the frames after it skip the preview until
    /// the window takes it. One it's only slow to take is.
    #[test]
    fn previews_only_what_the_window_takes() {
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let (_controls, received) = channel::channel();
        let mut sink = Sink {
            writer: Writer::open(&frames.path().unwrap()).unwrap(),
            controls: received,
            server: None,
            sound: StreamAudio::Off,
            audio_error: None,
            video: None,
            bounds: Resolution::Source.bounds(),
            fps: 30,
            effort: Effort::Light,
            hardware: None,
            enhanced_preview: false,
            next_local_preview: None,
            preview_scratch: Vec::new(),
            preview_scaler: Scaler::default(),
            started: Instant::now(),
            streaming: false,
            preview_due: None,
            thumbnail: None,
            lost: None,
            captured: None,
        };
        let mut grey = |level: u8| {
            let mut picture = I420Buffer::new(PREVIEW_WIDTH, PREVIEW_HEIGHT);
            let (y, u, v) = picture.data_mut();
            y.fill(level);
            u.fill(128);
            v.fill(128);
            sink.frame(&picture).unwrap();
        };
        let level = || frames.take(|_, _, pixels| pixels[0]);
        grey(16);
        grey(235);
        let light = level().unwrap();
        assert!(light > 248, "the newest while the window keeps up: {light}");
        grey(16);
        std::thread::sleep(Duration::from_millis(300));
        grey(235);
        let dark = level().unwrap();
        assert!(dark < 8, "the one it left, not the one after it: {dark}");
        grey(235);
        let light = level().unwrap();
        assert!(light > 248, "a new one once the window took it: {light}");
    }

    #[test]
    fn changes_stream_audio_without_switching_or_stopping_video() {
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let (controls, received) = channel::channel();
        let mut sink = Sink {
            writer: Writer::open(&frames.path().unwrap()).unwrap(),
            controls: received,
            server: None,
            sound: StreamAudio::All,
            audio_error: None,
            video: None,
            bounds: Resolution::Source.bounds(),
            fps: 30,
            effort: Effort::Light,
            hardware: None,
            enhanced_preview: false,
            next_local_preview: None,
            preview_scratch: Vec::new(),
            preview_scaler: Scaler::default(),
            started: Instant::now(),
            streaming: false,
            preview_due: None,
            thumbnail: None,
            lost: None,
            captured: None,
        };
        for audio in [StreamAudio::Off, StreamAudio::Window(42), StreamAudio::All] {
            controls.send(Control::Audio(audio.clone())).unwrap();
            assert_eq!(
                sink.check(&mut |_| {}).unwrap(),
                None,
                "audio never switches video"
            );
            assert_eq!(
                sink.sound, audio,
                "applies before the server is connected too"
            );
            let picture = I420Buffer::new(320, 180);
            sink.frame(&picture).unwrap();
            assert!(frames.take(|width, height, _| (width, height)).is_some());
        }
    }

    #[test]
    fn switches_to_the_last_source_asked_for() {
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let (controls, received) = channel::channel();
        let mut sink = Sink {
            writer: Writer::open(&frames.path().unwrap()).unwrap(),
            controls: received,
            server: None,
            sound: StreamAudio::Off,
            audio_error: None,
            video: None,
            bounds: Resolution::Source.bounds(),
            fps: 30,
            effort: Effort::Light,
            hardware: None,
            enhanced_preview: false,
            next_local_preview: None,
            preview_scratch: Vec::new(),
            preview_scaler: Scaler::default(),
            started: Instant::now(),
            streaming: false,
            preview_due: None,
            thumbnail: None,
            lost: None,
            captured: None,
        };
        let mut report = |_| {};
        assert_eq!(sink.check(&mut report).unwrap(), None);
        controls.send(Control::Switch(Source::Display(1))).unwrap();
        controls.send(Control::Switch(Source::Window(2))).unwrap();
        assert_eq!(sink.check(&mut report).unwrap(), Some(Source::Window(2)));
        assert_eq!(sink.check(&mut report).unwrap(), None);
    }

    #[test]
    fn previews_a_stream_once_its_picture_shows() {
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        frames.set_preview_paused(true);
        let (_controls, received) = channel::channel();
        let mut sink = Sink {
            writer: Writer::open(&frames.path().unwrap()).unwrap(),
            controls: received,
            server: None,
            sound: StreamAudio::Off,
            audio_error: None,
            video: None,
            bounds: Resolution::Source.bounds(),
            fps: 30,
            effort: Effort::Light,
            hardware: None,
            enhanced_preview: false,
            next_local_preview: None,
            preview_scratch: Vec::new(),
            preview_scaler: Scaler::default(),
            started: Instant::now(),
            streaming: false,
            preview_due: Some(Instant::now()),
            thumbnail: None,
            lost: None,
            captured: None,
        };
        let (share_width, share_height) = Resolution::P1080.bounds();
        let mut picture = I420Buffer::new(share_width, share_height);
        let (y, u, v) = picture.data_mut();
        y.fill(16);
        u.fill(128);
        v.fill(128);
        sink.frame(&picture).unwrap();
        assert_eq!(sink.thumbnail, None, "not while the screen is black");
        picture.data_mut().0.fill(126);
        sink.frame(&picture).unwrap();
        let thumbnail = sink.thumbnail.take().expect("a preview");
        let jpeg = thumbnail
            .strip_prefix("data:image/jpeg;base64,")
            .map(|data| {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .unwrap()
            })
            .unwrap();
        let shown = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((shown.width(), shown.height()), (512, 288));
        assert!(
            frames.take(|_, _, _| ()).is_none(),
            "the local preview is paused"
        );
        frames.set_preview_paused(false);
        sink.frame(&picture).unwrap();
        assert_eq!(
            frames.take(|width, height, _| (width, height)),
            Some((PREVIEW_WIDTH, PREVIEW_HEIGHT)),
        );
        assert_eq!(sink.thumbnail, None, "the next one comes minutes later");
    }

    #[test]
    fn live_stream_quality_changes_the_size_of_a_running_test_pattern() {
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let job = Job::Share {
            audio: StreamAudio::All,
            source: Source::TestPattern,
            hide_cursor: false,
            frames: frames.path().unwrap(),
            width: 320,
            height: 180,
            fps: 60,
            effort: Effort::Light,
            hardware: false,
            gpu_effort: Effort::Light,
            enhanced_preview: false,
        };
        let (input, mut feed) = std::io::pipe().unwrap();
        writeln!(feed, "{}", serde_json::to_string(&job).unwrap()).unwrap();
        let (sender, reports) = std::sync::mpsc::channel();
        let serving = std::thread::spawn(move || {
            serve(Box::new(BufReader::new(input)), &mut |report| {
                sender.send(report).unwrap();
            });
        });
        assert_eq!(reports.recv().unwrap(), Report::Ready);
        assert_eq!(
            reports.recv().unwrap(),
            Report::Sharing {
                width: 320,
                height: 180
            }
        );
        assert_eq!(
            reports.recv().unwrap(),
            Report::SourceSize {
                width: 640,
                height: 360
            }
        );
        let quality = Control::Quality {
            resolution: Resolution::Source,
            fps: 5,
        };
        writeln!(feed, "{}", serde_json::to_string(&quality).unwrap()).unwrap();
        assert_eq!(
            reports.recv_timeout(Duration::from_secs(5)).unwrap(),
            Report::Sharing {
                width: 640,
                height: 360
            }
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let size = loop {
            if let Some(size) = frames.take(|width, height, pixels| (width, height, pixels.len()))
                && size.0 == 640
            {
                break size;
            }
            assert!(Instant::now() < deadline, "no resized frame arrived");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(size, (640, 360, 640 * 360 * 4));
        writeln!(feed, "stop").unwrap();
        serving.join().unwrap();
        assert_eq!(reports.recv().unwrap(), Report::Ended { error: None });
    }

    #[test]
    fn shares_a_camera_until_stopped() {
        // SAFETY: tests that read this variable all set it the same way.
        unsafe { std::env::set_var("YAPFAST_CAMERA_TEST_PATTERN", "1") };
        let listed = shareable();
        let camera = listed
            .iter()
            .find(|listed| listed.title == "Test pattern")
            .expect("the test pattern camera is listed");
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let job = Job::Share {
            audio: StreamAudio::All,
            source: camera.source.clone(),
            hide_cursor: true,
            frames: frames.path().unwrap(),
            width: PREVIEW_WIDTH,
            height: PREVIEW_HEIGHT,
            fps: 30,
            effort: Effort::Light,
            hardware: false,
            gpu_effort: Effort::Light,
            enhanced_preview: false,
        };
        let (input, mut feed) = std::io::pipe().unwrap();
        writeln!(feed, "{}", serde_json::to_string(&job).unwrap()).unwrap();
        let (sender, reports) = std::sync::mpsc::channel();
        let serving = std::thread::spawn(move || {
            serve(Box::new(BufReader::new(input)), &mut |report| {
                sender.send(report).unwrap();
            });
        });
        assert_eq!(reports.recv().unwrap(), Report::Ready);
        assert_eq!(
            reports.recv_timeout(Duration::from_secs(5)).unwrap(),
            Report::Sharing {
                width: 640,
                height: 360
            }
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let size = loop {
            if let Some(size) = frames.take(|width, height, pixels| (width, height, pixels.len())) {
                break size;
            }
            assert!(Instant::now() < deadline, "no frame arrived");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(size, (640, 360, 640 * 360 * 4));
        writeln!(feed, "stop").unwrap();
        serving.join().unwrap();
        assert_eq!(
            reports.recv().unwrap(),
            Report::SourceTitle("Camera".into())
        );
        assert_eq!(
            reports.recv().unwrap(),
            Report::SourceSize {
                width: 640,
                height: 360
            }
        );
        assert_eq!(reports.recv().unwrap(), Report::Ended { error: None });
    }

    /// The portal picks where libwebrtc captures through it: in a Wayland
    /// session, and not on X11, as on XFCE, nor where no Wayland display is
    /// named, where libwebrtc captures through X11.
    #[test]
    fn the_portal_picks_only_in_a_wayland_session() {
        assert!(wayland_session(Some("wayland"), true));
        assert!(!wayland_session(Some("x11"), false));
        assert!(!wayland_session(Some("x11"), true));
        assert!(!wayland_session(Some("tty"), false));
        assert!(!wayland_session(None, true));
        assert!(!wayland_session(Some("wayland"), false));
    }

    #[test]
    fn a_screen_picture_survives_its_report_line() {
        let report = Report::Screen {
            id: 7,
            source_width: 1920,
            source_height: 1080,
            window: false,
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let line = serde_json::to_string(&report).unwrap();
        assert!(line.contains(r#""rgba":"/wAA/wAA//8=""#), "{line}");
        assert_eq!(serde_json::from_str::<Report>(&line).unwrap(), report);
        let window = Report::Screen {
            id: 7,
            window: true,
            source_width: 640,
            source_height: 480,
            width: 2,
            height: 1,
            rgba: vec![255; 8],
        };
        assert_eq!(
            serde_json::from_str::<Report>(&serde_json::to_string(&window).unwrap()).unwrap(),
            window
        );
    }

    #[test]
    #[ignore = "needs a desktop with capturable application windows"]
    fn glances_at_the_listed_windows() {
        let windows: Vec<u64> = shareable()
            .into_iter()
            .filter_map(|listed| match listed.source {
                Source::Window(id) => Some(id),
                _ => None,
            })
            .take(8)
            .collect();
        assert!(!windows.is_empty(), "no application window is available");
        let job = Job::Glance {
            screens: vec![],
            windows: windows.clone(),
            width: 240,
            height: 135,
        };
        let (input, mut feed) = std::io::pipe().unwrap();
        writeln!(feed, "{}", serde_json::to_string(&job).unwrap()).unwrap();
        let mut pictured = vec![];
        serve(
            Box::new(BufReader::new(input)),
            &mut |report| match report {
                Report::Screen {
                    id,
                    window,
                    width,
                    height,
                    rgba,
                    ..
                } => {
                    assert!(window, "window previews must not be routed to displays");
                    assert!(windows.contains(&id));
                    assert!(width > 0 && width <= 240 && height > 0 && height <= 135);
                    assert_eq!(rgba.len(), (width * height * 4) as usize);
                    pictured.push(id);
                }
                Report::Ended { error } => assert!(error.is_none(), "{error:?}"),
                _ => {}
            },
        );
        eprintln!(
            "Captured {} of {} window thumbnails",
            pictured.len(),
            windows.len()
        );
        assert!(!pictured.is_empty(), "no application provided a preview");
    }

    /// Takes a picture of each listed screen, as the share menu shows them.
    /// On Linux, X11 lists them: a private X server, as from `env -u
    /// WAYLAND_DISPLAY XDG_SESSION_TYPE=x11 xvfb-run`, with a window as the
    /// next test says.
    #[test]
    #[ignore = "needs a desktop where Yapfast lists what to share"]
    fn glances_at_the_listed_screens() {
        let screens: Vec<u64> = shareable()
            .into_iter()
            .filter_map(|listed| match listed.source {
                Source::Display(id) => Some(id),
                _ => None,
            })
            .collect();
        assert!(!screens.is_empty(), "no screen");
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
            // SAFETY: reads a system metric without taking any pointers.
            let monitors = unsafe { GetSystemMetrics(SM_CMONITORS) };
            assert_eq!(screens.len(), monitors as usize, "missing monitors");
        }
        let job = Job::Glance {
            screens: screens.clone(),
            windows: vec![],
            width: 320,
            height: 180,
        };
        let (input, mut feed) = std::io::pipe().unwrap();
        writeln!(feed, "{}", serde_json::to_string(&job).unwrap()).unwrap();
        let mut reports = vec![];
        serve(Box::new(BufReader::new(input)), &mut |report| {
            reports.push(report);
        });
        let pictured: Vec<u64> = reports
            .iter()
            .filter_map(|report| match report {
                Report::Screen {
                    id,
                    window: false,
                    width,
                    height,
                    rgba,
                    ..
                } => {
                    eprintln!("screen {id}: {width}x{height}");
                    assert!(*width <= 320 && *height <= 180);
                    assert_eq!(rgba.len(), (width * height * 4) as usize);
                    Some(*id)
                }
                _ => None,
            })
            .collect();
        assert_eq!(pictured, screens);
        assert_eq!(reports.last(), Some(&Report::Ended { error: None }));
    }

    /// Lists what there is to share, shares the first screen and the first
    /// window for a moment each, then switches from the screen to the window.
    /// Under Xvfb, as above, it needs a window with a title, and the
    /// `WM_STATE` and `_NET_WM_WINDOW_TYPE` a window manager would give it:
    /// without them libwebrtc's X11 capturer lists no window, or asks for a
    /// property X doesn't know and Xlib ends the process.
    #[test]
    #[ignore = "needs a desktop where Yapfast lists what to share"]
    fn shares_a_listed_screen_and_window() {
        let listed = shareable();
        eprintln!("{listed:#?}");
        let first = |window: bool| {
            listed
                .iter()
                .find(|listed| matches!(listed.source, Source::Window(_)) == window)
                .map(|listed| listed.source.clone())
        };
        let sources = [
            first(false).expect("no screen"),
            first(true).expect("no window"),
        ];
        for source in sources.clone() {
            let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
            let job = Job::Share {
                audio: StreamAudio::All,
                source: source.clone(),
                hide_cursor: false,
                frames: frames.path().unwrap(),
                width: PREVIEW_WIDTH,
                height: PREVIEW_HEIGHT,
                fps: 30,
                effort: Effort::Light,
                hardware: false,
                gpu_effort: Effort::Light,
                enhanced_preview: false,
            };
            let (input, mut feed) = std::io::pipe().unwrap();
            writeln!(feed, "{}", serde_json::to_string(&job).unwrap()).unwrap();
            let (sender, reports) = std::sync::mpsc::channel();
            let serving = std::thread::spawn(move || {
                serve(Box::new(BufReader::new(input)), &mut |report| {
                    sender.send(report).unwrap();
                });
            });
            assert_eq!(reports.recv().unwrap(), Report::Ready);
            let sharing = reports.recv_timeout(Duration::from_secs(10)).unwrap();
            eprintln!("{source:?}: {sharing:?}");
            assert!(matches!(sharing, Report::Sharing { .. }), "{sharing:?}");
            // How much of the last picture isn't black, a second and a half
            // in: what's shared may still be drawing at first.
            let deadline = Instant::now() + Duration::from_millis(1500);
            let mut last = None;
            while Instant::now() < deadline {
                let taken = frames.take(|width, height, pixels| {
                    let lit = pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|pixel| pixel[..3] != [0; 3]);
                    (
                        width,
                        height,
                        lit.count() as f32 / (pixels.len() / 4).max(1) as f32,
                    )
                });
                last = taken.or(last);
                std::thread::sleep(Duration::from_millis(5));
            }
            let (width, height, lit) = last.expect("no frame arrived");
            eprintln!(
                "{source:?}: {width}x{height}, {:.0}% of it isn't black",
                lit * 100.0
            );
            writeln!(feed, "stop").unwrap();
            serving.join().unwrap();
            // The size may change as capture settles.
            let ended = reports
                .iter()
                .find(|report| matches!(report, Report::Ended { .. }));
            assert_eq!(ended, Some(Report::Ended { error: None }));
        }
        // Switching to the window while the screen is shared.
        let [screen, window] = sources;
        let frames = Frames::create(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap();
        let job = Job::Share {
            audio: StreamAudio::All,
            source: screen,
            hide_cursor: true,
            frames: frames.path().unwrap(),
            width: PREVIEW_WIDTH,
            height: PREVIEW_HEIGHT,
            fps: 30,
            effort: Effort::Light,
            hardware: false,
            gpu_effort: Effort::Light,
            enhanced_preview: false,
        };
        let (input, mut feed) = std::io::pipe().unwrap();
        writeln!(feed, "{}", serde_json::to_string(&job).unwrap()).unwrap();
        let (sender, reports) = std::sync::mpsc::channel();
        let serving = std::thread::spawn(move || {
            serve(Box::new(BufReader::new(input)), &mut |report| {
                sender.send(report).unwrap();
            });
        });
        assert_eq!(reports.recv().unwrap(), Report::Ready);
        let shared = reports.recv_timeout(Duration::from_secs(10)).unwrap();
        let switch = Control::Switch(window.clone());
        writeln!(feed, "{}", serde_json::to_string(&switch).unwrap()).unwrap();
        // The screen's size may still settle first.
        let switched = loop {
            let report = reports.recv_timeout(Duration::from_secs(10)).unwrap();
            if report != shared && matches!(report, Report::Sharing { .. }) {
                break report;
            }
        };
        eprintln!("{shared:?}, then {window:?}: {switched:?}");
        assert!(matches!(switched, Report::Sharing { .. }), "{switched:?}");
        assert_ne!(switched, shared);
        writeln!(feed, "stop").unwrap();
        serving.join().unwrap();
        // A window closed since it was listed.
        let frames = Frames::create(16, 16).unwrap();
        let gone = Job::Share {
            audio: StreamAudio::All,
            source: Source::Window(u64::MAX),
            hide_cursor: false,
            frames: frames.path().unwrap(),
            width: 16,
            height: 16,
            fps: 1,
            effort: Effort::Light,
            hardware: false,
            gpu_effort: Effort::Light,
            enhanced_preview: false,
        };
        let mut reports = Vec::new();
        let input = format!("{}\n", serde_json::to_string(&gone).unwrap());
        serve(Box::new(std::io::Cursor::new(input)), &mut |report| {
            reports.push(report);
        });
        assert_eq!(
            reports,
            [
                Report::Ready,
                Report::Ended {
                    error: Some("That screen or window is gone.".into())
                }
            ]
        );
    }
}
