//! One persistent voice connection, owned by a native thread rather than the UI.
//! Matrix calls live in `matrix_voice` and Discord calls in `discord_voice`;
//! this module runs whichever one is joined, and lists the devices both use.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

use anyhow::{Context, Result};
use livekit::PlatformAudio;
use tokio::sync::{mpsc, watch};
#[cfg(feature = "discord")]
use yapfast_discord::service::Discord;

#[cfg(feature = "matrix")]
use crate::session::SessionLease;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Disconnected,
    Joining,
    Connected,
    Reconnecting,
    Leaving,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub id: String,
    pub user: String,
    /// Who they are across calls, by Discord user id or Matrix user id, as
    /// [`crate::volume`] remembers them.
    pub person: String,
    pub local: bool,
    pub muted: bool,
    /// Not hearing the call. MatrixRTC doesn't share this, so in Yapfast calls
    /// only this account's own shows.
    pub deafened: bool,
    /// Muted or deafened by a Discord server, which shows in red; `muted`
    /// and `deafened` say so too.
    pub server_muted: bool,
    /// Suppressed by Discord or still waiting to accept a stage invitation.
    /// Never shown speaking, regardless of mute.
    pub speaking_blocked: bool,
    pub server_deafened: bool,
    pub speaking: bool,
    /// False after this participant's media connection disappeared, for
    /// example when their client crashed. Their membership stays listed until
    /// it expires. A participant who never unmuted shows no media connection.
    pub connected: bool,
    /// Why audio may not flow with this participant, if Yapfast can tell.
    pub problem: Option<String>,
    /// Sharing their screen.
    pub streaming: bool,
    /// Their camera, while it's on and the call can show it.
    pub video: Option<crate::picture::Feed>,
    /// The address of their avatar; see [`crate::chat::DiscordCommand::Pictures`].
    pub avatar: Option<String>,
}

/// Sharing this account's screen in the call.
#[derive(Clone, Debug)]
pub struct Sharing {
    pub phase: SharePhase,
    pub resolution: Resolution,
    pub source_size: Option<(u32, u32)>,
    /// The source confirmed by the capture worker.
    pub source_title: Option<Arc<str>>,
    /// The stream is using CPU H264 after GPU encoding failed.
    pub gpu_encoding_fallback: bool,
    /// What's being shared, as the UI previews it.
    pub frames: Arc<crate::frames::Frames>,
    /// Who watches it, by user id, as Discord lists them.
    pub viewers: Vec<String>,
}

/// Watching someone's stream in the call; a call watches any number at once.
#[derive(Clone, Debug)]
pub struct Watching {
    /// Their user id, as in [`Participant::id`].
    pub user: String,
    pub name: String,
    /// Until the first picture shows.
    pub opening: bool,
    /// Their stream's pictures, once the worker has started.
    pub frames: Option<Arc<crate::frames::Frames>>,
    /// Who watches it, this account included, by user id, as Discord lists
    /// them.
    pub viewers: Vec<String>,
}

/// How large a shared screen is sent, as Discord's client offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    P480,
    P720,
    #[default]
    P1080,
    P1440,
    /// The screen's own size, up to 4K.
    Source,
}

impl Resolution {
    /// The largest outgoing frame. A source of another shape fits inside it.
    pub const fn bounds(self) -> (u32, u32) {
        match self {
            Self::P480 => (854, 480),
            Self::P720 => (1280, 720),
            Self::P1080 => (1920, 1080),
            Self::P1440 => (2560, 1440),
            Self::Source => (3840, 2160),
        }
    }
}

/// A Linux playback application as the sound server identifies it. Several
/// programs can use the same binary (for example Electron), and several
/// playback streams can belong to one application.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize)]
pub struct PlaybackApp {
    pub name: String,
    pub program: Option<String>,
}

/// Audio shared with Go Live. A window's id means nothing after a restart,
/// so its application is remembered by its program ([`State::stream_app`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamAudio {
    Off,
    #[default]
    All,
    /// The application owning this window, including its child processes.
    Window(u64),
    /// Matching playback streams, even when they start after going live.
    Playback(Arc<PlaybackApp>),
}

/// How a screen is shared: chosen before going live, and remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct StreamQuality {
    pub resolution: Resolution,
    /// Frames a second. Plugins can choose rates outside the menu presets.
    pub fps: u32,
    /// A sharper picture from more of the encoder's work, at about twice
    /// the CPU.
    #[serde(default)]
    pub high_quality: bool,
    /// A quality-oriented preset on the hardware encoder when available.
    #[serde(default)]
    pub gpu_high_quality: bool,
}

impl StreamQuality {
    /// Rates offered before going live and when changing a running stream.
    pub const FRAME_RATES: [u32; 4] = [5, 15, 30, 60];
}

impl Default for StreamQuality {
    fn default() -> Self {
        Self {
            resolution: Resolution::P1080,
            fps: 30,
            high_quality: false,
            gpu_high_quality: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharePhase {
    /// The system's dialog is asking what to share.
    Choosing,
    /// Captured, while Discord starts the stream and the video connects.
    Starting,
    /// Others in the call can watch.
    Live,
}

/// How the call's connection is doing, as Discord's client shows it: the
/// pings over the last few minutes, oldest first, in milliseconds; the
/// percentage of this account's packets lost on the way; and the voice
/// privacy code, 30 digits, while the call is end-to-end encrypted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkStats {
    pub pings: Vec<u16>,
    pub loss: Option<f32>,
    pub privacy_code: Option<String>,
    /// The screen this account shares, while it's live.
    pub stream: Option<StreamStats>,
    /// The stream this account watches, while it shows.
    pub watching: Option<WatchStats>,
}

/// How this account's shared screen goes out, as its stream worker reports
/// it each second: the encoder ("h264_nvenc", "x264"), the codec Discord
/// chose ("H264"), the size and frame rate sent, the kbit/s aimed for and
/// sent in the last second, and the keyframes viewers asked for and the
/// packets resent to them since the stream started.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct StreamStats {
    pub engine: String,
    pub codec: String,
    /// What's shared and its size before it's scaled to fit the stream:
    /// "2560×1440 screen".
    pub captured: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub target_kbps: u32,
    pub sent_kbps: u32,
    pub keyframe_requests: u64,
    /// The picture's packets sent since the stream started, not counting
    /// those sent again: what `resent` is a share of.
    pub packets: u64,
    pub resent: u64,
}

/// How a stream this account watches comes in and shows, as its worker
/// reports it each second: the decoder ("FFmpeg's H264 decoder"), the codec,
/// the size and the pictures shown in the last second, the kbit/s received
/// in it, and since watching began, the picture's packets received, those
/// never seen even after asking again, those a resend brought back, the
/// keyframes asked for, and the frames dropped because they wouldn't decrypt
/// or decode or the decoder was behind.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct WatchStats {
    pub decoder: String,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub received_kbps: u32,
    pub packets: u64,
    pub lost: u64,
    pub repaired: u64,
    pub keyframe_requests: u64,
    pub dropped: u64,
}

/// Reads the call's [`LinkStats`], which the call measures all along and
/// the UI copies out only while it shows them.
#[derive(Clone)]
pub struct Link(Arc<dyn Fn() -> LinkStats + Send + Sync>);

impl Link {
    pub fn new(read: impl Fn() -> LinkStats + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }

    pub fn read(&self) -> LinkStats {
        (self.0)()
    }
}

impl std::fmt::Debug for Link {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Link")
    }
}

/// How good the call's connection is, as Discord's client grades it for its
/// signal icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    #[default]
    Unknown,
    Fine,
    Average,
    Bad,
}

impl Quality {
    /// Bad past 500 ms or 10% of packets lost, average past 250 ms or 5%.
    pub fn of(ping: Option<u16>, loss: Option<f32>) -> Self {
        let loss = loss.unwrap_or(0.0);
        match ping {
            None => Self::Unknown,
            Some(ping) if ping > 500 || loss > 10.0 => Self::Bad,
            Some(ping) if ping > 250 || loss > 5.0 => Self::Average,
            Some(_) => Self::Fine,
        }
    }
}

/// This account's camera in a call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraPhase {
    #[default]
    Off,
    /// Opening the camera, until its first picture.
    Starting,
    /// Filming into the call.
    On,
}

#[derive(Clone, Debug)]
pub struct State {
    pub phase: Phase,
    pub room: Option<String>,
    pub name: String,
    /// The microphone is off, by the user's own mute or by deafening.
    pub muted: bool,
    pub deafened: bool,
    /// Deafened with the user's own mute off: undeafening turns the
    /// microphone back on. Discord's client keeps the two apart the same
    /// way, so deafening and undeafening leaves the mute as it was.
    pub unmute_on_undeafen: bool,
    pub participants: Vec<Participant>,
    pub microphones: Vec<Device>,
    pub speakers: Vec<Device>,
    pub cameras: Vec<Device>,
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    /// The chosen camera's id; none for the first one.
    pub camera: Option<String>,
    pub error: Option<String>,
    /// A problem that leaves the call usable, such as a participant who has
    /// not received this device's audio key.
    pub warning: Option<String>,
    pub sharing: Option<Sharing>,
    pub watching: Vec<Watching>,
    /// How the next screen share is sent.
    pub quality: StreamQuality,
    pub stream_audio: StreamAudio,
    /// The application chosen for the stream's sound, by its program's
    /// name, which outlives its windows and Yapfast: `stream_audio` is one
    /// of its windows once the share menu finds one, and everything until
    /// then.
    pub stream_app: Option<String>,
    /// This account's camera, turned on or starting.
    pub camera_phase: CameraPhase,
    /// The call carries camera video, so the camera can be turned on.
    pub can_film: bool,
    /// The call's connection, while it measures how it's doing, and how
    /// good it is.
    pub link: Option<Link>,
    /// The Discord voice gateway host, while connected.
    pub server_host: Option<Arc<str>>,
    pub link_quality: Quality,
    /// Media leaves end-to-end encrypted.
    pub end_to_end: bool,
    /// The soundboard's sounds this account may play in the call, in
    /// groups; none where the call has no soundboard, and empty while they
    /// load.
    pub soundboard: Option<Arc<[SoundGroup]>>,
}

/// A join sound the Discord account's settings give.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinSound {
    /// The server it plays in; none for every server without its own.
    pub server: Option<String>,
    pub sound: String,
    /// The sound's own server; none for Discord's own.
    pub guild: Option<String>,
}

/// A group of soundboard sounds: the account's favourites, a server's, or
/// Discord's own.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundGroup {
    pub name: String,
    pub sounds: Vec<SoundChoice>,
}

/// A soundboard sound, as the soundboard offers it.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundChoice {
    pub id: String,
    pub name: String,
    /// Its Unicode emoji, or empty.
    pub emoji: String,
    /// Its custom emoji's picture.
    pub picture: Option<String>,
    /// Among the account's favourites.
    pub favorite: bool,
    /// The server it's from; none for Discord's own.
    pub guild: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            phase: Phase::Disconnected,
            room: None,
            name: String::new(),
            muted: true,
            deafened: false,
            unmute_on_undeafen: false,
            participants: vec![],
            microphones: vec![],
            speakers: vec![],
            cameras: vec![],
            microphone: None,
            speaker: None,
            camera: None,
            error: None,
            warning: None,
            sharing: None,
            watching: Vec::new(),
            quality: StreamQuality::default(),
            stream_audio: StreamAudio::default(),
            stream_app: None,
            camera_phase: CameraPhase::Off,
            can_film: false,
            link: None,
            server_host: None,
            link_quality: Quality::Unknown,
            end_to_end: false,
            soundboard: None,
        }
    }
}

impl State {
    pub fn speaking_blocked(&self) -> bool {
        self.participants
            .iter()
            .any(|person| person.local && person.speaking_blocked)
    }

    pub fn active(&self) -> bool {
        self.phase != Phase::Disconnected
    }

    /// Shares `audio` with the stream from now on: a window's application
    /// is remembered by its program, where the system names it.
    pub(crate) fn share_audio(&mut self, audio: StreamAudio) {
        self.stream_audio = audio;
        self.stream_app = match self.stream_audio {
            StreamAudio::Window(window) => {
                crate::audio_io::window_programs(&[window]).pop().flatten()
            }
            _ => None,
        };
    }

    pub(crate) fn disconnected(&mut self) {
        self.phase = Phase::Disconnected;
        self.room = None;
        self.participants.clear();
        self.muted = true;
        self.deafened = false;
        self.unmute_on_undeafen = false;
        self.warning = None;
        self.sharing = None;
        self.watching.clear();
        self.camera_phase = CameraPhase::Off;
        self.can_film = false;
        self.link = None;
        self.server_host = None;
        self.link_quality = Quality::Unknown;
        self.end_to_end = false;
        self.soundboard = None;
    }
}

#[derive(Clone)]
pub enum Command {
    Join(String),
    Leave,
    /// Unmuting while deafened undeafens too.
    Mute(bool),
    /// Deafening mutes as well; undeafening unmutes, unless the user had
    /// muted before.
    Deafen(bool),
    /// Deafens with the user's own mute off, as a call joined deafened and
    /// unmuted starts: the microphone stays off until undeafened.
    DeafenUnmuted,
    Devices,
    /// None for the system's own.
    Microphone(Option<String>),
    Speaker(Option<String>),
    /// Film with the camera with this id from now on.
    Camera(String),
    /// Turn this account's camera on or off in the call.
    Video(bool),
    /// Share a screen or window with Discord's Go Live.
    GoLive {
        /// The quality preference remembered for next time.
        quality: StreamQuality,
        /// The resolution applied to this source.
        effective_resolution: Resolution,
    },
    /// Change outgoing audio without restarting the video. The choice is
    /// remembered for next time.
    StreamAudio(StreamAudio),
    /// Change one quality setting on an active stream.
    StreamResolution(Resolution),
    StreamFps(u32),
    /// Share the screen or window picked last in place of the one shared,
    /// keeping the stream; in a Wayland session, what the system's dialog picks.
    SwitchLive,
    StopLive,
    /// Play the soundboard sound with this id for everyone in the call.
    Soundboard(String),
    /// Play the soundboard sound with this id here only, to hear it first.
    PreviewSound(String),
    /// Add the soundboard sound with this id to the account's favourites,
    /// or take it out.
    FavoriteSound(String, bool),
    /// Watch the participant with this id's stream.
    Watch(String),
    /// Stop watching the stream of the participant with this id.
    StopWatching(String),
    /// Remove memberships this device left in voice channels, for example
    /// after Yapfast was killed. Ignored during a call.
    LeaveStale,
}

/// The networks whose voice channels can be joined, one call at a time.
pub(crate) struct Calls {
    /// The session lease holds the SDK store lock until native departure finishes.
    #[cfg(feature = "matrix")]
    pub session: SessionLease,
    /// The linked Discord account, which linking or unlinking changes while
    /// Yapfast runs.
    #[cfg(feature = "discord")]
    pub discord: watch::Receiver<Option<Discord>>,
}

pub struct Controller {
    commands: Option<mpsc::UnboundedSender<Command>>,
    /// The same across restarts, so whoever follows it needn't know of them.
    pub states: watch::Receiver<State>,
    thread: Option<thread::JoinHandle<()>>,
    // What `restart` starts again with.
    #[cfg(any(feature = "matrix", test))]
    devices: Option<PathBuf>,
    #[cfg(any(feature = "matrix", test))]
    snapshots: watch::Sender<State>,
    #[cfg(all(feature = "matrix", feature = "discord"))]
    discord: watch::Receiver<Option<Discord>>,
}

impl Controller {
    #[cfg(all(test, feature = "matrix", target_os = "linux"))]
    pub(crate) fn start(session: SessionLease) -> Result<Self> {
        let calls = Calls {
            session,
            #[cfg(feature = "discord")]
            discord: watch::channel(None).1,
        };
        Self::start_remembering(calls, None)
    }

    /// Starts with the devices chosen earlier on this machine, and saves each
    /// new choice to `devices`, a file that never leaves it.
    pub(crate) fn start_remembering(calls: Calls, devices: Option<PathBuf>) -> Result<Self> {
        #[cfg(all(feature = "matrix", feature = "discord"))]
        let discord = calls.discord.clone();
        let (snapshots, states) = watch::channel(State::default());
        #[cfg(any(feature = "matrix", test))]
        let kept = (devices.clone(), snapshots.clone());
        let (commands, thread) = spawn(calls, devices, snapshots)?;
        Ok(Self {
            commands: Some(commands),
            states,
            thread: Some(thread),
            #[cfg(any(feature = "matrix", test))]
            devices: kept.0,
            #[cfg(any(feature = "matrix", test))]
            snapshots: kept.1,
            #[cfg(all(feature = "matrix", feature = "discord"))]
            discord,
        })
    }

    /// Starts the worker again after `stop`, as after a failed sign-out.
    #[cfg(feature = "matrix")]
    pub(crate) fn restart(&mut self, session: SessionLease) {
        let calls = Calls {
            session,
            #[cfg(feature = "discord")]
            discord: self.discord.clone(),
        };
        self.start_again(calls);
    }

    /// Starts a worker in place of the one that ran, which publishes where it
    /// did; it's stopped first, so only one does.
    #[cfg(any(feature = "matrix", test))]
    fn start_again(&mut self, calls: Calls) {
        self.commands.take();
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
        if let Ok((commands, thread)) = spawn(calls, self.devices.clone(), self.snapshots.clone()) {
            self.commands = Some(commands);
            self.thread = Some(thread);
        }
    }

    pub fn command(&self, command: Command) -> bool {
        self.commands
            .as_ref()
            .is_some_and(|sender| sender.send(command).is_ok())
    }

    pub async fn stop(&mut self) {
        self.commands.take();
        if let Some(worker) = self.thread.take() {
            let _ = tokio::task::spawn_blocking(move || worker.join()).await;
        }
    }
}

/// Starts the voice worker with the devices chosen earlier, publishing what
/// it does to `snapshots`.
fn spawn(
    calls: Calls,
    devices: Option<PathBuf>,
    snapshots: watch::Sender<State>,
) -> Result<(mpsc::UnboundedSender<Command>, thread::JoinHandle<()>)> {
    let (commands, receiver) = mpsc::unbounded_channel();
    let mut initial = State::default();
    if let Some(path) = &devices {
        let chosen = Chosen::read(path);
        initial.microphone = chosen.microphone;
        initial.speaker = chosen.speaker;
        initial.camera = chosen.camera;
        initial.quality = chosen.quality;
        (initial.stream_audio, initial.stream_app) = chosen.audio.restored();
    }
    snapshots.send_replace(initial.clone());
    let worker = thread::Builder::new()
        .name("yapfast-voice".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => runtime.block_on(
                    tokio::task::LocalSet::new()
                        .run_until(worker(calls, receiver, snapshots, initial, devices)),
                ),
                Err(_) => {
                    snapshots.send_modify(|state| {
                        state.error =
                            Some("Could not start voice. Restart Yapfast and try again.".into());
                    });
                }
            }
        })
        .context("could not start voice worker")?;
    Ok((commands, worker))
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.commands.take();
        // Shutdown is bounded by the join and departure deadlines. Keep the
        // process alive long enough to leave Matrix and release audio devices.
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

async fn worker(
    calls: Calls,
    mut commands: mpsc::UnboundedReceiver<Command>,
    snapshots: watch::Sender<State>,
    mut state: State,
    remembered: Option<PathBuf>,
) {
    while let Some(command) = commands.recv().await {
        match command {
            Command::Join(id) => {
                state.error = None;
                state.room = Some(id.clone());
                state.name.clear();
                state.phase = Phase::Joining;
                state.muted = true;
                state.deafened = false;
                state.unmute_on_undeafen = false;
                snapshots.send_replace(state.clone());
                let result = join(
                    &calls,
                    id,
                    &mut state,
                    &mut commands,
                    &snapshots,
                    remembered.as_deref(),
                )
                .await;
                if let Err(error) = result {
                    let ended = "Voice ended. Join again to reconnect.";
                    state.error = Some(said(&error.to_string(), ended, ended));
                }
                state.disconnected();
                trim_after_call();
            }
            Command::Devices => match devices(&mut state) {
                Ok(()) => state.error = None,
                Err(error) => state.error = Some(error.to_string()),
            },
            Command::Microphone(id) => {
                state.microphone = id;
                Chosen::write(remembered.as_deref(), &state);
            }
            Command::Speaker(id) => {
                state.speaker = id;
                Chosen::write(remembered.as_deref(), &state);
            }
            Command::StreamAudio(audio) => {
                state.share_audio(audio);
                Chosen::write(remembered.as_deref(), &state);
            }
            Command::Camera(id) => {
                state.camera = Some(id);
                Chosen::write(remembered.as_deref(), &state);
            }
            #[cfg(feature = "matrix")]
            Command::LeaveStale => crate::matrix_voice::leave_stale(&calls.session).await,
            _ => {}
        }
        snapshots.send_replace(state.clone());
    }
}

/// glibc keeps the heap a call freed for reuse, 17-20 MiB in a fake Discord
/// call with the microphone on, so Yapfast would stay at its size in the call.
/// Return it once the call has finished freeing it: its audio threads and
/// connections close on their own after it ends, and a Discord call had freed
/// everything 2 s after leaving. Turning a camera off frees its picture
/// buffers the same way.
pub(crate) fn trim_after_call() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    tokio::task::spawn_local(async {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: malloc_trim only returns unused allocator pages to the OS.
        unsafe { malloc_trim(0) };
    });
}

/// One call, from joining until leaving, on the network the channel is from.
#[allow(
    unused_variables,
    reason = "a build without one of the networks leaves some unused"
)]
async fn join(
    calls: &Calls,
    id: String,
    state: &mut State,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    snapshots: &watch::Sender<State>,
    remembered: Option<&Path>,
) -> Result<()> {
    #[cfg(feature = "discord")]
    if crate::network::Network::of(&id) == crate::network::Network::Discord {
        let discord = calls.discord.borrow().clone();
        return match (discord, crate::discord::parse_room(&id)) {
            (Some(discord), Some((guild, channel))) => {
                crate::discord_voice::call(
                    &discord, guild, channel, state, commands, snapshots, remembered,
                )
                .await
            }
            _ => Err(anyhow::anyhow!("Discord isn't linked on this device.")),
        };
    }
    #[cfg(feature = "matrix")]
    return crate::matrix_voice::call(&calls.session, id, state, commands, snapshots, remembered)
        .await;
    #[cfg(not(feature = "matrix"))]
    Err(anyhow::anyhow!(
        "This build of Yapfast has no Matrix voice."
    ))
}

/// The file in Yapfast's data folder that remembers the chosen devices.
pub const DEVICES: &str = "devices.json";

/// The devices, stream quality and stream audio chosen on this machine,
/// kept beside its other local files.
#[derive(Default, serde::Deserialize, serde::Serialize)]
pub(crate) struct Chosen {
    microphone: Option<String>,
    speaker: Option<String>,
    #[serde(default)]
    camera: Option<String>,
    #[serde(default)]
    quality: StreamQuality,
    #[serde(default)]
    audio: ChosenAudio,
}

/// Keep Linux playback identities and Windows program names across restarts.
/// A window's id is valid only for the life of that window.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum ChosenAudio {
    Off,
    #[default]
    All,
    Application(String),
    Playback(Arc<PlaybackApp>),
}

impl ChosenAudio {
    fn of(state: &State) -> Self {
        match (&state.stream_audio, &state.stream_app) {
            (StreamAudio::Playback(app), _) => Self::Playback(app.clone()),
            (StreamAudio::Off, _) => Self::Off,
            (_, Some(program)) => Self::Application(program.clone()),
            _ => Self::All,
        }
    }

    /// What a new start shares, and the application to look for: its sound
    /// alone once the share menu finds a window of it, and everything
    /// until then.
    fn restored(self) -> (StreamAudio, Option<String>) {
        match self {
            Self::Off => (StreamAudio::Off, None),
            Self::All => (StreamAudio::All, None),
            Self::Application(program) => (StreamAudio::All, Some(program)),
            Self::Playback(app) => (StreamAudio::Playback(app), None),
        }
    }
}

impl Chosen {
    pub(crate) fn read(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn write(path: Option<&Path>, state: &State) {
        let Some(path) = path else { return };
        let chosen = Self {
            microphone: state.microphone.clone(),
            speaker: state.speaker.clone(),
            camera: state.camera.clone(),
            quality: state.quality,
            audio: ChosenAudio::of(state),
        };
        let result = serde_json::to_vec_pretty(&chosen)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(path, bytes));
        if let Err(error) = result {
            tracing::warn!(%error, "could not remember the chosen devices and stream choices");
        }
    }
}

/// The system's microphones, speakers and cameras.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub microphones: Vec<Device>,
    pub speakers: Vec<Device>,
    pub cameras: Vec<Device>,
}

/// The system's devices, listed without opening any of them.
pub fn list_devices() -> Result<Devices> {
    let mut state = State::default();
    devices(&mut state)?;
    Ok(Devices {
        microphones: state.microphones,
        speakers: state.speakers,
        cameras: state.cameras,
    })
}

pub(crate) fn devices(state: &mut State) -> Result<()> {
    state.cameras = crate::camera::list();
    let audio = audio()?;
    collect_devices(&audio, state);
    Ok(())
}

pub(crate) fn audio() -> Result<PlatformAudio> {
    crate::leveling::install();
    PlatformAudio::new().map_err(|_| {
        anyhow::anyhow!(
            "Audio devices are unavailable. Check your system's audio service and permissions."
        )
    })
}

pub(crate) fn collect_devices(audio: &PlatformAudio, state: &mut State) {
    state.microphones = audio
        .recording_devices()
        .map(|device| Device {
            id: device_id(device.id.as_str(), &device.name),
            name: device.name,
        })
        .collect();
    state.speakers = audio
        .playout_devices()
        .map(|device| Device {
            id: device_id(device.id.as_str(), &device.name),
            name: device.name,
        })
        .collect();
}

/// WebRTC's PulseAudio devices have no GUID, and LiveKit selects only by GUID,
/// which would always pick the first device. Those devices go by name instead,
/// as `name:` and the name WebRTC reports. macOS goes by CoreAudio's device
/// UID instead of the device number LiveKit reports there.
pub(crate) fn device_id(guid: &str, name: &str) -> String {
    if guid.is_empty() {
        format!("{NAMED}{name}")
    } else {
        crate::audio_io::device_id(guid)
    }
}

/// Marks a device id made from the device's name.
pub const NAMED: &str = "name:";

/// What the voice panel says for `error`. Yapfast's own messages are
/// sentences and show as they are; a library's or the system's words, such
/// as PipeWire's "error input enum formats: No such file or directory" or
/// "No such file or directory (os error 2)", go to the log, and the panel
/// says `missing` when they name a device that isn't there, or `failed`.
pub fn said(error: &str, failed: &str, missing: &str) -> String {
    if is_sentence(error) {
        return error.to_owned();
    }
    let gone = [
        "No such file or directory",
        "No such device",
        "No such entity",
        "not found",
    ]
    .iter()
    .any(|words| error.contains(words));
    tracing::warn!(error, gone, "said plainly in the voice panel");
    if gone { missing } else { failed }.to_owned()
}

/// Whether `text` is one of Yapfast's messages: a capitalised sentence with
/// its stop, and no error code. A library's words start lowercase, as in
/// `context: cause` chains, or lack the stop.
fn is_sentence(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_uppercase)
        && text.ends_with(['.', '!', '?'])
        && !text.contains("(os error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_voice_panel_says_a_libraries_error_plainly() {
        let camera = |error| {
            said(
                error,
                "Could not start your camera.",
                "No camera found. Connect one and try again.",
            )
        };
        // Yapfast's own sentences stay as they are.
        assert_eq!(
            camera("Could not start your camera. It may be in use by another app."),
            "Could not start your camera. It may be in use by another app."
        );
        assert_eq!(
            camera("Lost the stream: the server went away."),
            "Lost the stream: the server went away."
        );
        // PipeWire's and the system's words don't reach the panel.
        assert_eq!(
            camera("error input enum formats: No such file or directory"),
            "No camera found. Connect one and try again."
        );
        assert_eq!(
            camera("could not open the video frames file: No such file or directory (os error 2)"),
            "No camera found. Connect one and try again."
        );
        assert_eq!(
            camera("No such entity"),
            "No camera found. Connect one and try again."
        );
        assert_eq!(
            camera("error alloc buffers: Invalid argument"),
            "Could not start your camera."
        );
        assert_eq!(camera("Input/output error"), "Could not start your camera.");
        assert_eq!(camera("task 12 panicked"), "Could not start your camera.");
        assert_eq!(camera(""), "Could not start your camera.");
    }

    #[test]
    fn devices_without_a_guid_are_known_by_name_and_choices_stay_on_disk() {
        assert_eq!(device_id("", "Null Output"), "name:Null Output");
        assert_eq!(device_id("{0.0.1}", "Speakers"), "{0.0.1}");
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(DEVICES);
        assert!(Chosen::read(&path).microphone.is_none());
        let state = State {
            microphone: Some("name:USB Microphone".into()),
            speaker: Some("name:Null Output".into()),
            camera: Some("usb-0000:00:14.0-1".into()),
            quality: StreamQuality {
                resolution: Resolution::Source,
                fps: 60,
                high_quality: true,
                gpu_high_quality: true,
            },
            ..Default::default()
        };
        Chosen::write(Some(&path), &state);
        let chosen = Chosen::read(&path);
        assert_eq!(chosen.microphone.as_deref(), Some("name:USB Microphone"));
        assert_eq!(chosen.speaker.as_deref(), Some("name:Null Output"));
        assert_eq!(chosen.camera.as_deref(), Some("usb-0000:00:14.0-1"));
        assert_eq!(chosen.quality, state.quality);
        // Choices saved before there was a quality or audio to choose still
        // load.
        std::fs::write(
            &path,
            br#"{"microphone": null, "speaker": "name:Null Output"}"#,
        )
        .unwrap();
        assert_eq!(Chosen::read(&path).quality, StreamQuality::default());
        assert_eq!(Chosen::read(&path).audio, ChosenAudio::All);
        let before_gpu: StreamQuality =
            serde_json::from_str(r#"{"resolution":"p1080","fps":30,"high_quality":true}"#).unwrap();
        assert!(before_gpu.high_quality && !before_gpu.gpu_high_quality);
        std::fs::write(&path, b"not json").unwrap();
        assert!(Chosen::read(&path).speaker.is_none());
    }

    /// The worker saves the stream's audio as it's chosen, in a call or
    /// not, and the next start shares the same.
    #[cfg(all(feature = "discord", not(feature = "matrix")))]
    #[test]
    fn the_streams_audio_chosen_is_there_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(DEVICES);
        let start = || {
            let calls = Calls {
                discord: watch::channel(None).1,
            };
            Controller::start_remembering(calls, Some(path.clone())).unwrap()
        };
        // Dropped, the worker ends once it has done what it was told.
        let stop = |voice: Controller| drop(voice);
        let voice = start();
        assert_eq!(voice.states.borrow().stream_audio, StreamAudio::All);
        assert!(voice.command(Command::StreamAudio(StreamAudio::Off)));
        stop(voice);
        let voice = start();
        assert_eq!(voice.states.borrow().stream_audio, StreamAudio::Off);
        assert!(voice.command(Command::StreamAudio(StreamAudio::All)));
        stop(voice);
        let voice = start();
        assert_eq!(voice.states.borrow().stream_audio, StreamAudio::All);
        stop(voice);
    }

    /// A worker started again publishes where the first did, which ended
    /// first: who followed the first, as Discord's RPC does, follows it.
    #[cfg(all(feature = "discord", not(feature = "matrix")))]
    #[test]
    fn a_worker_started_again_tells_who_followed_the_first() {
        let calls = || Calls {
            discord: watch::channel(None).1,
        };
        let mut voice = Controller::start_remembering(calls(), None).unwrap();
        let followed = voice.states.clone();
        voice.start_again(calls());
        assert!(voice.command(Command::StreamAudio(StreamAudio::Off)));
        // Dropped, the worker ends once it has done what it was told.
        drop(voice);
        assert_eq!(followed.borrow().stream_audio, StreamAudio::Off);
    }

    #[test]
    fn the_streams_audio_stays_on_disk_an_application_by_its_program() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(DEVICES);
        let kept = |state: &State| {
            Chosen::write(Some(&path), state);
            Chosen::read(&path).audio.restored()
        };
        let mut state = State::default();
        assert_eq!(kept(&state), (StreamAudio::All, None));
        state.share_audio(StreamAudio::Off);
        assert_eq!(kept(&state), (StreamAudio::Off, None));
        let music = StreamAudio::Playback(Arc::new(PlaybackApp {
            name: "Music".into(),
            program: Some("player".into()),
        }));
        state.share_audio(music.clone());
        assert_eq!(kept(&state), (music, None));

        // A window's id isn't kept: its application is, and until the share
        // menu finds a window of it everything is shared.
        state.stream_audio = StreamAudio::Window(42);
        state.stream_app = Some("game.exe".into());
        let restored = kept(&state);
        assert_eq!(restored, (StreamAudio::All, Some("game.exe".into())));
        // Still looked for after a start it wasn't running in.
        (state.stream_audio, state.stream_app) = restored;
        assert_eq!(kept(&state).1.as_deref(), Some("game.exe"));
        // A window whose program the system doesn't name is shared this
        // time only, and another choice forgets the application.
        state.stream_audio = StreamAudio::Window(7);
        state.stream_app = None;
        assert_eq!(kept(&state), (StreamAudio::All, None));
        state.stream_app = Some("game.exe".into());
        state.share_audio(StreamAudio::All);
        assert_eq!(kept(&state), (StreamAudio::All, None));
    }
}
