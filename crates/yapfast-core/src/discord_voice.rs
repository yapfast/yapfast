//! Discord voice: a call over Yapfast's voice connection with its own audio, from asking
//! Discord to join until leaving.
use std::{
    future::Future,
    path::Path,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use tokio::sync::{mpsc, watch};
use yapfast_discord::{
    ready::PRIVATE,
    service::{Discord, GatewayLost, Live, Snapshot, Status, VoiceServer},
    stream::{self, StreamServer},
    voice::{Call as DiscordCall, invalid_session, live_microphone},
};

use crate::{
    camera::{self, Opening},
    discord_audio::{self, Capture, Hearing, Speakers, VoiceEnd},
    discord_video::{Filming, Watching as Cameras},
    ring::{Ringer, Tone},
    soundboard::Soundboard,
    stream_worker::{self, Report, Worker},
    voice::{
        CameraPhase, Chosen, Command, Link, LinkStats, Participant, Phase, Quality, SharePhase,
        Sharing, State, StreamQuality, StreamStats, WatchStats, Watching, devices, said,
    },
};

/// How long the call's details show a shared screen's last report: the
/// worker sends one each second while the stream is live.
const SENDING_STALE: Duration = Duration::from_secs(3);

/// Going live: the worker capturing the screen, then the stream Discord
/// started for it.
struct Share {
    worker: Worker,
    reports: mpsc::UnboundedReceiver<Report>,
    /// The stream's key once Discord was asked to start it, so stopping ends
    /// it even before Discord answers.
    key: Option<String>,
    /// Uploading the stream's latest preview.
    preview: Option<tokio::task::JoinHandle<()>>,
}

impl Share {
    /// Starts the worker; Discord hears of the stream once there's something
    /// to show, so a cancelled dialog shares nothing.
    fn start(state: &mut State, quality: StreamQuality) -> Result<Self> {
        // Tests and screenshots share colour bars instead of a screen.
        let source = if std::env::var_os("YAPFAST_STREAM_TEST_PATTERN").is_some() {
            stream_worker::Source::TestPattern
        } else {
            stream_worker::Source::Screen
        };
        let (worker, frames, reports) = Worker::share(source, quality, state.stream_audio.clone())?;
        state.sharing = Some(Sharing {
            phase: SharePhase::Choosing,
            resolution: quality.resolution,
            source_size: None,
            source_title: None,
            gpu_encoding_fallback: false,
            frames: Arc::new(frames),
            viewers: vec![],
        });
        Ok(Self {
            worker,
            reports,
            key: None,
            preview: None,
        })
    }

    /// Uploads a preview of the stream, in place of one still uploading.
    /// A failed upload is tried again a minute later, as Discord's client
    /// does, up to three times.
    fn show_preview(&mut self, discord: &Discord, thumbnail: String) {
        let Some(key) = self.key.clone() else { return };
        if let Some(older) = self.preview.take() {
            older.abort();
        }
        let discord = discord.clone();
        self.preview = Some(tokio::spawn(async move {
            for attempt in 1..=3 {
                if attempt > 1 {
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
                match discord.stream_preview(&key, &thumbnail).await {
                    Ok(()) => {
                        tracing::debug!("uploaded the stream's preview");
                        return;
                    }
                    Err(error) => {
                        tracing::warn!(
                            error = format!("{error:#}"),
                            attempt,
                            "could not upload the stream's preview"
                        );
                    }
                }
            }
        }));
    }

    /// Ends the stream on Discord, and the worker with it.
    fn stop(self, discord: &Discord, state: &mut State) {
        if let Some(preview) = &self.preview {
            preview.abort();
        }
        if let Some(key) = &self.key {
            discord.end_stream(key);
        }
        drop(self.worker);
        state.sharing = None;
    }
}

/// The next report from the share's worker, or never without a share.
async fn next_report(share: &mut Option<Share>) -> Option<Report> {
    match share {
        Some(share) => share.reports.recv().await,
        None => std::future::pending().await,
    }
}

/// Asking Discord to start the stream, once frames flow.
type Starting = Option<Pin<Box<dyn Future<Output = Result<StreamServer>>>>>;

/// Discord's answer to going live, or never while it isn't asked.
async fn started(starting: &mut Starting) -> Result<StreamServer> {
    match starting {
        Some(starting) => starting.await,
        None => std::future::pending().await,
    }
}

/// How long the join sound may wait for the sounds to come.
const JOIN_SOUND_WAIT: Duration = Duration::from_secs(10);

/// How long a one-to-one DM call may have nobody else in it before Yapfast
/// leaves, as Discord's client's `CallIdleManager` waits.
const IDLE_DISCONNECT: Duration = Duration::from_secs(180);

/// Clyde's note in the DM as Yapfast leaves, in Discord's client's words.
const IDLE_NOTE: &str = "It appears you've been by yourself in this call for more than 3 \
    minutes. The bandwidth patrol has asked me to disconnect you to save bandwidth. That stuff \
    doesn't grow on trees!";

/// [`IDLE_DISCONNECT`], or the shorter wait a test sets.
fn idle_wait() -> Duration {
    #[cfg(test)]
    if let Some(wait) = *tests::IDLE_WAIT.lock().unwrap() {
        return wait;
    }
    IDLE_DISCONNECT
}

/// Whether Discord's client would leave this call once it has been so for
/// [`IDLE_DISCONNECT`]: a DM, or a group DM of one other person, where
/// nobody else is in the call. Someone it rings counts only once they
/// answer; a group of more is never left.
fn idle(snapshot: &Snapshot, guild: &str, channel: &str) -> bool {
    guild == PRIVATE
        && snapshot
            .conversations
            .iter()
            .find(|found| found.id == channel)
            .is_some_and(|found| found.people <= 2)
        && snapshot.voice.get(channel).map_or(0, Vec::len) <= 1
}

/// What the soundboard's requests came to.
enum SoundEvent {
    /// Discord's own sounds.
    Defaults(Result<Arc<[yapfast_discord::soundboard::Sound]>>),
    /// The account's favourite sounds.
    Favorites(Result<Vec<String>>),
    /// Discord didn't play a sound for the others.
    Refused(String),
}

/// Joining the call: Discord's voice server, then connecting to it.
type Joining<'a> =
    Pin<Box<dyn Future<Output = Result<(VoiceServer, DiscordCall), (Step, anyhow::Error)>> + 'a>>;

/// Where joining a call failed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Asking Discord's gateway to join, until it names a voice server.
    Asking,
    /// Connecting to that voice server.
    Connecting,
}

/// Logs why joining failed, and gives the error the call ends with, which
/// the UI shows: the gateway's own sentence, or the voice server's step.
fn join_failed(guild: &str, step: Step, error: anyhow::Error) -> anyhow::Error {
    tracing::warn!(
        error = format!("{error:#}"),
        kind = kind(guild),
        ?step,
        "could not join the Discord call"
    );
    match step {
        Step::Asking => error,
        Step::Connecting => {
            let shown = format!("Couldn't connect to Discord voice: {error}.");
            error.context(shown)
        }
    }
}

/// A server's voice channel or a DM's call, for the log.
fn kind(guild: &str) -> &'static str {
    if guild == PRIVATE { "DM" } else { "server" }
}

/// Connects to the voice server Discord assigned for `channel`.
fn connect<'a>(
    server: VoiceServer,
    guild: &'a str,
    channel: String,
    hearing: Arc<Hearing>,
) -> Joining<'a> {
    Box::pin(async move {
        match DiscordCall::connect(&server, guild, &channel, hearing).await {
            Ok(call) => Ok((server, call)),
            Err(error) => Err((Step::Connecting, error)),
        }
    })
}

/// Ringing the others for a DM call this account started: whether Discord
/// let it ring them.
type Ringing = Option<Pin<Box<dyn Future<Output = Result<bool>> + Send>>>;

/// Whether ringing worked, or never while nothing is being rung.
async fn rung(ringing: &mut Ringing) -> Result<bool> {
    match ringing {
        Some(ringing) => ringing.await,
        None => std::future::pending().await,
    }
}

/// Watching someone's stream: Discord's answer, then a worker showing it.
struct Watch {
    key: String,
    /// Whose stream it is, by Discord user id.
    user: String,
    opening: Starting,
    worker: Option<(Worker, mpsc::UnboundedReceiver<Report>)>,
}

impl Watch {
    /// Plays the streams' sound, or not, as being deafened changes.
    fn hear(watches: &mut [Self], hearing: bool) {
        for (worker, _) in watches.iter_mut().filter_map(|watch| watch.worker.as_mut()) {
            if let Err(error) = worker.hear(hearing) {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "could not tell the stream worker"
                );
            }
        }
    }

    /// Plays each stream's sound at the volume chosen for it, times the
    /// speakers'.
    fn volume(watches: &mut [Self]) {
        for watching in watches {
            if let Some((worker, _)) = watching.worker.as_mut()
                && let Err(error) = worker.volume(crate::volume::heard(
                    crate::volume::Kind::Stream,
                    &watching.user,
                ))
            {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "could not tell the stream worker"
                );
            }
        }
    }

    fn start(discord: &Discord, guild: &str, channel: &str, user: &str, state: &mut State) -> Self {
        let key = stream::key(guild, channel, user);
        let name = state
            .participants
            .iter()
            .find(|person| person.id == user)
            .map_or_else(|| "Someone".into(), |person| person.user.clone());
        state.watching.push(Watching {
            user: user.to_owned(),
            name,
            opening: true,
            frames: None,
            viewers: vec![],
        });
        let (discord, asked) = (discord.clone(), key.clone());
        Self {
            key,
            user: user.to_owned(),
            opening: Some(Box::pin(async move { discord.watch(&asked).await })),
            worker: None,
        }
    }

    /// What the call shows of this stream.
    fn shown<'a>(&self, state: &'a mut State) -> Option<&'a mut Watching> {
        state
            .watching
            .iter_mut()
            .find(|watching| watching.user == self.user)
    }

    /// Shows the stream from `server`, in place of a worker showing it from
    /// the server it was on before.
    fn open(&mut self, server: &StreamServer, state: &mut State) -> Result<()> {
        self.opening = None;
        let volume = crate::volume::heard(crate::volume::Kind::Stream, &self.user);
        let (worker, frames, reports) =
            Worker::watch(server, state.speaker.clone(), state.deafened, volume)?;
        self.worker = Some((worker, reports));
        if let Some(shown) = self.shown(state) {
            shown.frames = Some(Arc::new(frames));
        }
        Ok(())
    }

    /// Stops watching on Discord, and the worker with it.
    fn stop(self, discord: &Discord, state: &mut State) {
        discord.end_stream(&self.key);
        drop(self.worker);
        state.watching.retain(|watching| watching.user != self.user);
    }
}

enum WatchEvent {
    Opened(Result<StreamServer>),
    Report(Option<Report>),
}

/// Discord's answer, then the worker's reports, for one stream.
fn poll_watch(watch: &mut Watch, context: &mut Context<'_>) -> Poll<WatchEvent> {
    if let Some(opening) = watch.opening.as_mut() {
        return opening.as_mut().poll(context).map(WatchEvent::Opened);
    }
    match watch.worker.as_mut() {
        Some((_, reports)) => reports.poll_recv(context).map(WatchEvent::Report),
        None => Poll::Pending,
    }
}

/// The next event of any stream watched, with the stream's place in
/// `watches`; never without a watch.
async fn watch_event(watches: &mut [Watch]) -> (usize, WatchEvent) {
    std::future::poll_fn(|context| {
        watches
            .iter_mut()
            .enumerate()
            .find_map(|(index, watch)| match poll_watch(watch, context) {
                Poll::Ready(event) => Some((index, event)),
                Poll::Pending => None,
            })
            .map_or(Poll::Pending, Poll::Ready)
    })
    .await
}

fn gateway_lost(snapshot: &Snapshot, epoch: u64) -> bool {
    snapshot.status != Status::Online || snapshot.gateway_epoch != epoch
}

/// Whether a fresh assignment may carry on a call that ended with `error`.
fn renewable(error: &anyhow::Error) -> bool {
    error.is::<GatewayLost>()
        || invalid_session(error)
        || matches!(error.downcast_ref::<VoiceEnd>(), Some(VoiceEnd::Expired))
}

/// Shows a call that had connected as reconnecting. The mute and deafening
/// stay as the user had them, as in Discord's client, and so do the people,
/// whose return would sound like joining.
fn reconnecting(state: &mut State) {
    let room = state.room.take();
    let mut participants = std::mem::take(&mut state.participants);
    for person in &mut participants {
        person.speaking = false;
        person.streaming &= !person.local;
        person.video = None;
    }
    let (muted, deafened) = (state.muted, state.deafened);
    let unmute_on_undeafen = state.unmute_on_undeafen;
    state.disconnected();
    state.room = room;
    state.participants = participants;
    state.muted = muted;
    state.deafened = deafened;
    state.unmute_on_undeafen = unmute_on_undeafen;
    state.phase = Phase::Reconnecting;
    state.error = None;
}

/// Takes a mute or deafen while the call reconnects and has no microphone
/// or sound open; it holds once the call is back.
fn mute_while_reconnecting(state: &mut State, command: &Command) {
    match command {
        Command::Mute(true) => {
            state.muted = true;
            state.unmute_on_undeafen = false;
        }
        Command::Mute(false) | Command::Deafen(false) => {
            state.deafened = false;
            if std::mem::take(&mut state.unmute_on_undeafen)
                || matches!(command, Command::Mute(false))
            {
                state.muted = false;
            }
        }
        Command::Deafen(true) | Command::DeafenUnmuted => {
            state.unmute_on_undeafen |= !state.muted || matches!(command, Command::DeafenUnmuted);
            state.muted = true;
            state.deafened = true;
        }
        _ => {}
    }
}

/// A Discord voice call, from asking Discord to join until leaving. Commands
/// stay responsive throughout, as in a Matrix call.
#[allow(
    clippy::too_many_arguments,
    reason = "the call's parts, each its own, as it starts"
)]
pub(crate) async fn call(
    discord: &Discord,
    guild: &str,
    channel: &str,
    state: &mut State,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    snapshots: &watch::Sender<State>,
    remembered: Option<&Path>,
    ring: Option<Vec<String>>,
) -> Result<()> {
    let mut target = channel.to_owned();
    let mut gateway = discord.snapshots();
    let account = gateway.borrow().user_id.clone();
    let mut retried = false;
    loop {
        let epoch = gateway.borrow().gateway_epoch;
        // Drop the entire attempt (including its media, listeners and
        // credentials) before asking the gateway for a new assignment.
        let Err(error) = attempt(
            discord,
            guild,
            &target,
            state,
            commands,
            snapshots,
            remembered,
            !retried,
            ring.clone(),
        )
        .await
        else {
            return Ok(());
        };
        let changed = error.is::<GatewayLost>();
        if retried || !renewable(&error) {
            return Err(error);
        }
        retried = true;
        if let Some((_, moved)) = state.room.as_deref().and_then(crate::discord::parse_room) {
            moved.clone_into(&mut target);
        }
        tracing::info!(
            gateway_changed = changed,
            attempt = 1,
            "requesting a fresh Discord voice session"
        );
        let mut live = discord.live();
        let ready = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let Ok(Ok(next)) = tokio::time::timeout(
                Duration::from_secs(35),
                gateway.wait_for(|s| {
                    matches!(s.status, Status::Stopped { .. })
                        || (s.status == Status::Online && (!changed || s.gateway_epoch != epoch))
                }),
            )
            .await
            else {
                return false;
            };
            next.status == Status::Online && next.user_id == account
        };
        tokio::pin!(ready);
        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    match command {
                        None | Some(Command::Leave) => return Ok(()),
                        Some(Command::Microphone(id)) => state.microphone = Some(id),
                        Some(Command::Speaker(id)) => state.speaker = Some(id),
                        Some(Command::Camera(id)) => state.camera = Some(id),
                        Some(command) if state.phase == Phase::Reconnecting => {
                            mute_while_reconnecting(state, &command);
                        }
                        _ => {}
                    }
                    snapshots.send_replace(state.clone());
                }
                Ok(event) = live.recv() => {
                    if matches!(event, Live::VoiceElsewhere { .. }) {
                        return Ok(());
                    }
                }
                online = &mut ready => {
                    ensure!(online, "Lost the connection to Discord. Join again when it's back.");
                    break;
                }
            }
        }
    }
}

/// One assignment's worth of [`call`]: a join, or in [`Phase::Reconnecting`]
/// the return to a call that had connected. With `renews`, a connected call
/// a fresh assignment can carry on ends as reconnecting rather than leaving.
#[allow(
    clippy::too_many_arguments,
    reason = "the call's parts, each its own, as it starts"
)]
async fn attempt(
    discord: &Discord,
    guild: &str,
    channel: &str,
    state: &mut State,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    snapshots: &watch::Sender<State>,
    remembered: Option<&Path>,
    renews: bool,
    ring: Option<Vec<String>>,
) -> Result<()> {
    let returning = state.phase == Phase::Reconnecting;
    ensure!(
        discord_audio::AVAILABLE,
        "Discord voice has no sound on this system yet."
    );
    let mut discord_states = discord.snapshots();
    let epoch = discord_states.borrow_and_update().gateway_epoch;
    let me = discord_states.borrow().user_id.clone().unwrap_or_default();
    call_name(&discord_states.borrow(), guild, channel)
        .unwrap_or(if guild == PRIVATE {
            "Discord call"
        } else {
            "Discord voice"
        })
        .clone_into(&mut state.name);
    snapshots.send_replace(state.clone());

    let (ended, mut endings) = mpsc::unbounded_channel();
    let hearing = Arc::new(Hearing::new(ended));
    // From before joining, so that a move while connecting is heard.
    let mut live = discord.live();
    let mut joining: Joining<'_> = Box::pin(async {
        let server = discord
            .join(guild, channel)
            .await
            .map_err(|error| (Step::Asking, error))?;
        connect(server, guild, channel.to_owned(), hearing.clone()).await
    });
    // Where this account is, which someone such as a bot may move it from.
    let mut channel = channel.to_owned();
    let deadline = tokio::time::sleep(Duration::from_secs(35));
    tokio::pin!(deadline);
    let joined = loop {
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                None | Some(Command::Leave) => {
                    discord.leave(guild);
                    return Ok(());
                }
                // Used once the call connects.
                Some(Command::Microphone(id)) => state.microphone = Some(id),
                Some(Command::Speaker(id)) => state.speaker = Some(id),
                Some(Command::Camera(id)) => state.camera = Some(id),
                Some(Command::Devices) => { let _ = devices(state); }
                Some(command) if returning => {
                    mute_while_reconnecting(state, &command);
                    snapshots.send_replace(state.clone());
                }
                _ => {}
            },
            () = &mut deadline => {
                tracing::warn!(kind = kind(guild), "Discord voice took too long to connect");
                discord.leave(guild);
                bail!("Discord voice took too long to connect. Try again.");
            }
            changed = discord_states.changed() => {
                if changed.is_err() || gateway_lost(&discord_states.borrow(), epoch) {
                    discord.leave(guild);
                    return Err(GatewayLost.into());
                }
            }
            result = &mut joining => break result,
            Ok(event) = live.recv() => match event {
                // Joined on another client meanwhile, which has the call now.
                Live::VoiceElsewhere { .. } => {
                    tracing::info!("joined voice on another client while the call connected");
                    return Ok(());
                }
                Live::VoiceChannel { guild: moved, channel: to } if moved == guild && to != channel => {
                    channel = to;
                    moved_to(state, &discord_states.borrow(), guild, &channel);
                    snapshots.send_replace(state.clone());
                }
                // Someone moved this account while it connected, as a bot
                // does from a channel that makes rooms. The connection under
                // way would end in Discord's "session is no longer valid".
                Live::VoiceMoved { guild: moved, server } if moved == guild => {
                    tracing::info!("Discord moved the call while it connected");
                    joining = connect(server, guild, channel.clone(), hearing.clone());
                }
                _ => {}
            },
        }
    };
    let (mut server, mut call) = match joined {
        Ok(joined) => joined,
        Err((step, error)) => {
            discord.leave(guild);
            let lost = gateway_lost(&discord_states.borrow(), epoch);
            let error = join_failed(guild, step, error);
            return Err(if lost {
                error.context(GatewayLost)
            } else {
                error
            });
        }
    };
    // The call goes on at full speed with Yapfast's window minimized or
    // hidden, behind a game or a shared screen.
    let _full_speed = crate::audio_io::FullSpeed::hold();
    let (played, reverse) = std::sync::mpsc::sync_channel(8);
    let reverse = std::sync::Arc::new(std::sync::Mutex::new(reverse));
    let (microphone, input) = live_microphone();
    let track = call.play(input);
    let _ = track.pause();
    let mut capture: Option<Capture> = None;
    let microphone_thread = discord_audio::MicrophoneThread::default();
    let mut filming: Option<Filming> = None;
    let mut opening: Opening = None;
    let mut cameras = Cameras::start(call.video_frames());
    let mut share: Option<Share> = None;
    let mut starting: Starting = None;
    let mut watches: Vec<Watch> = Vec::new();
    // Ringing the others while they haven't come, with the ringback heard meanwhile.
    let mut ringing: Ringing = None;
    let mut ringback: Option<Ringer> = None;
    // Discord wouldn't ring them, which the call says until someone comes.
    let mut unrung = false;
    // How the shared screen last said it goes out, and the watched stream
    // how it comes in, and when.
    let sending: Arc<std::sync::Mutex<Option<(std::time::Instant, StreamStats)>>> = Arc::default();
    let receiving: Arc<std::sync::Mutex<Option<(std::time::Instant, WatchStats)>>> = Arc::default();
    let mut soundboard = Soundboard::start(discord, guild);
    // The soundboard sounds sent to Discord and not yet answered, which a
    // leave waits for.
    let mut sending_sounds: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    let (sound_events, mut sounds) = mpsc::unbounded_channel();
    {
        let (discord, events) = (discord.clone(), sound_events.clone());
        tokio::spawn(async move {
            let _ = events.send(SoundEvent::Defaults(discord.default_sounds().await));
            let _ = events.send(SoundEvent::Favorites(discord.favorite_sounds().await));
        });
    }
    // What ringing or stopping a ring in the call heard back, when it failed.
    let (ring_events, mut rings) = mpsc::unbounded_channel::<String>();
    // The join sound plays once its sound has come, as the call connects,
    // with Nitro, outside stage channels, as Discord's client does; it gives
    // up after a while.
    let mut join_sound = {
        let snapshot = discord_states.borrow();
        (!returning
            && crate::soundboard::nitro(&snapshot)
            && !on_stage(&snapshot, guild, &channel).unwrap_or(false))
        .then(|| std::time::Instant::now() + JOIN_SOUND_WAIT)
    };

    let result = async {
        let mut speakers = Some(open_discord_speakers(state, &played, &hearing)?);
        Chosen::write(remembered, state);
        state.can_film = cfg!(any(target_os = "linux", windows));
        if state.deafened {
            hearing.set_deafened(true);
            discord.set_self(guild, &channel, true, true, false);
        }
        state.phase = Phase::Connected;
        state.server_host = Some(voice_server_host(&server.endpoint).into());
        let link = call.stats();
        state.link = Some(Link::new({
            let (link, sending, receiving) = (link.clone(), sending.clone(), receiving.clone());
            move || {
                let read = link.read();
                let sending = sending.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let receiving = receiving.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                LinkStats {
                    pings: read.pings.into(),
                    loss: read.loss,
                    privacy_code: read.privacy_code,
                    // The worker says each second while the stream is live.
                    stream: sending
                        .as_ref()
                        .filter(|(said, _)| said.elapsed() < SENDING_STALE)
                        .map(|(_, stats)| stats.clone()),
                    // And while a stream is watched.
                    watching: receiving
                        .as_ref()
                        .filter(|(said, _)| said.elapsed() < SENDING_STALE)
                        .map(|(_, stats)| stats.clone()),
                }
            }
        }));
        if guild == PRIVATE && !returning && alone(&discord_states.borrow(), &channel, &me) {
            // Starting a DM call, rather than joining one, rings the others,
            // once Discord has the call: it rings only in one. The choice
            // made before starting names who to ring; none rings everyone.
            let (discord, channel) = (discord.clone(), channel.clone());
            let recipients = ring.clone();
            ringing = Some(Box::pin(async move {
                let mut states = discord.snapshots();
                let started = states.wait_for(|snapshot| {
                    snapshot.conversations.iter().any(|found| found.id == channel && found.call)
                });
                if tokio::time::timeout(Duration::from_secs(5), started).await.is_err() {
                    tracing::warn!("Discord hasn't reported the DM call; ringing anyway");
                }
                discord.ring_recipients(&channel, recipients).await
            }));
        }
        // Who the voice server says is connected goes to the gateway's
        // snapshots, which list there anyone its voice states miss.
        let connected = call.connected();
        let mut heard = 0;
        let mut ticks = tokio::time::interval(Duration::from_millis(150));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut volumes = crate::volume::changes();
        // Alone in a one-to-one call since the last time this became so,
        // and the call ends when `alone_until` comes.
        let mut by_myself = false;
        // Someone moved this account, which shows with the people there: the
        // last channel's going after it would sound like one leaving.
        let mut moved_here = false;
        let alone_until = tokio::time::sleep(IDLE_DISCONNECT);
        tokio::pin!(alone_until);
        loop {
            if connected.changes() != heard {
                let (changes, users) = connected.read();
                heard = changes;
                discord.heard_in_call(guild, &channel, &users);
            }
            let idle_now = idle(&discord_states.borrow(), guild, &channel);
            if idle_now && !by_myself {
                alone_until.as_mut().reset(tokio::time::Instant::now() + idle_wait());
            }
            by_myself = idle_now;
            // Only a stage's speakers have their microphone open.
            if in_audience(&discord_states.borrow(), guild, &channel, &me) {
                capture = None;
            } else if !state.muted && capture.is_none() {
                capture = open_or_mute(state, &reverse, &microphone, &track, &microphone_thread);
                discord.set_self(guild, &channel, state.muted, state.deafened, state.camera_phase == CameraPhase::On);
                snapshots.send_replace(state.clone());
            }
            let talking = capture.as_ref().is_some_and(Capture::talking);
            let participants = discord_participants(
                &discord_states.borrow(),
                &channel,
                &me,
                state,
                &hearing.speaking(),
                talking,
                filming.as_ref().map(|filming| &filming.feed),
                &cameras,
            );
            cameras.ask(&mut call, participants.iter().filter(|person| !person.local).count());
            if participants != state.participants || std::mem::take(&mut moved_here) {
                state.participants = participants;
                snapshots.send_replace(state.clone());
            }
            if let Some(groups) = soundboard.groups(&discord_states.borrow(), &me, guild, &channel) {
                state.soundboard = groups;
                snapshots.send_replace(state.clone());
            }
            if let Some(until) = join_sound {
                let snapshot = discord_states.borrow().clone();
                // Discord's client also keeps the soundboard from one it suppresses.
                let server_muted = state.participants.iter().any(|person| person.local && (person.server_muted || person.speaking_blocked));
                let found = crate::soundboard::join_sound(&snapshot, guild).map(|join| {
                    soundboard
                        .find(&snapshot, &me, guild, &channel, &join.sound)
                        .filter(|sound| sound.guild == join.guild)
                });
                match found {
                    // None chosen, or not to be played here.
                    None => join_sound = None,
                    Some(Some(sound)) => {
                        join_sound = None;
                        if !state.deafened && !server_muted {
                            soundboard.play(discord, &hearing, &sound.id, sound.volume * crate::soundboard::gain(&snapshot));
                            let (discord, channel) = (discord.clone(), channel.clone());
                            tokio::spawn(async move {
                                if let Err(error) = discord.play_join_sound(&channel).await {
                                    tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "Discord didn't play the join sound");
                                }
                            });
                        }
                    }
                    Some(None) if std::time::Instant::now() > until => {
                        tracing::info!("the join sound's sound didn't come; not playing it");
                        join_sound = None;
                    }
                    Some(None) => {}
                }
            }
            // The signal icon and the encryption it says change seldom; the
            // pings themselves the UI reads only while it shows them.
            let (ping, loss, end_to_end) = link.summary();
            let quality = Quality::of(ping, loss);
            if (quality, end_to_end) != (state.link_quality, state.end_to_end) {
                state.link_quality = quality;
                state.end_to_end = end_to_end;
                snapshots.send_replace(state.clone());
            }
            if unrung && !alone(&discord_states.borrow(), &channel, &me) {
                unrung = false;
                state.warning = None;
                snapshots.send_replace(state.clone());
            }
            let calling = guild == PRIVATE
                && !state.deafened
                && alone(&discord_states.borrow(), &channel, &me)
                && state.participants.iter().any(|person| !person.connected);
            if calling != ringback.is_some() {
                ringback = calling
                    .then(|| Ringer::start(Tone::Outgoing, state.speaker.as_deref()))
                    .and_then(|started| started.inspect_err(|error| tracing::warn!(%error, "could not play the ringback")).ok());
            }
            tokio::select! {
                command = commands.recv() => {
                    match command {
                        None | Some(Command::Leave) => break,
                        Some(Command::Join(_)) => state.error = Some("Leave your current voice channel before joining another.".into()),
                        Some(Command::Mute(true)) => {
                            capture = None;
                            state.muted = true;
                            state.unmute_on_undeafen = false;
                        }
                        Some(command @ (Command::Mute(false) | Command::Deafen(false))) => {
                            // Unmuting while deafened means wanting to talk, which needs hearing too.
                            // Undeafening unmutes only one who wasn't muted when deafening.
                            let unmute = std::mem::take(&mut state.unmute_on_undeafen)
                                || matches!(command, Command::Mute(false));
                            if state.deafened {
                                state.deafened = false;
                                hearing.set_deafened(false);
                                Watch::hear(&mut watches, true);
                            }
                            if unmute && in_audience(&discord_states.borrow(), guild, &channel, &me) {
                                state.muted = false;
                            } else if unmute {
                                capture = open_or_mute(state, &reverse, &microphone, &track, &microphone_thread);
                            }
                        }
                        Some(command @ (Command::Deafen(true) | Command::DeafenUnmuted)) => {
                            // The user's own mute stays as it was beneath the deafening, as in Discord's client.
                            state.unmute_on_undeafen |= !state.muted || matches!(command, Command::DeafenUnmuted);
                            capture = None;
                            state.muted = true;
                            state.deafened = true;
                            hearing.set_deafened(true);
                            Watch::hear(&mut watches, false);
                        }
                        Some(Command::Devices) => { let _ = devices(state); }
                        Some(Command::Microphone(id)) => {
                            state.microphone = Some(id);
                            Chosen::write(remembered, state);
                            if capture.take().is_some() {
                                match open_discord_microphone(state, &reverse, &microphone, &track, &microphone_thread) {
                                    Ok(opened) => capture = Some(opened),
                                    Err(_) => {
                                        state.muted = true;
                                        state.error = Some("Could not switch microphone. Refresh devices and choose another.".into());
                                    }
                                }
                            }
                        }
                        Some(Command::Speaker(id)) => {
                            state.speaker = Some(id);
                            Chosen::write(remembered, state);
                            speakers = None;
                            match open_discord_speakers(state, &played, &hearing) {
                                Ok(opened) => speakers = Some(opened),
                                Err(_) => state.error = Some("Could not switch speakers. Refresh devices and choose another.".into()),
                            }
                        }
                        Some(Command::Camera(id)) => {
                            if let Some(filming) = &mut filming {
                                opening = Some(Box::pin(filming.open(Some(&id))));
                            }
                            state.camera = Some(id);
                            Chosen::write(remembered, state);
                        }
                        Some(Command::Video(true)) => {
                            if filming.is_none() {
                                let started = filming.insert(Filming::start(&mut call));
                                opening = Some(Box::pin(started.open(state.camera.as_deref())));
                                state.camera_phase = CameraPhase::Starting;
                                state.error = None;
                            }
                        }
                        Some(Command::Video(false)) => {
                            opening = None;
                            if let Some(stopped) = filming.take() {
                                stopped.stop(&mut call);
                                crate::voice::trim_after_call();
                            }
                            state.camera_phase = CameraPhase::Off;
                        }
                        Some(Command::StreamAudio(audio)) => {
                            state.share_audio(audio.clone());
                            Chosen::write(remembered, state);
                            if let Some(going) = share.as_mut()
                                && let Err(error) = going.worker.tell(&stream_worker::Control::Audio(audio))
                            {
                                state.error = Some(format!("Could not change stream audio: {error:#}"));
                            }
                        }
                        Some(command @ (Command::StreamResolution(_) | Command::StreamFps(_))) => {
                            if let (Some(going), Some(sharing)) = (&mut share, &mut state.sharing)
                                && sharing.phase == SharePhase::Live
                            {
                                let (resolution, fps) = match command {
                                    Command::StreamResolution(resolution)
                                        if resolution == crate::voice::Resolution::Source
                                            || sharing.source_size.is_none_or(|(_, height)| resolution.bounds().1 <= height) =>
                                    {
                                        (resolution, state.quality.fps)
                                    }
                                    Command::StreamFps(fps) if StreamQuality::FRAME_RATES.contains(&fps) => {
                                        (sharing.resolution, fps)
                                    }
                                    _ => continue,
                                };
                                if (resolution, fps) != (sharing.resolution, state.quality.fps) {
                                    match going.worker.tell(&stream_worker::Control::Quality { resolution, fps }) {
                                        Ok(()) => {
                                            if matches!(command, Command::StreamResolution(_)) {
                                                state.quality.resolution = resolution;
                                            }
                                            sharing.resolution = resolution;
                                            state.quality.fps = fps;
                                            Chosen::write(remembered, state);
                                        }
                                        Err(error) => state.error = Some(format!("Could not change stream quality: {error:#}")),
                                    }
                                }
                            }
                        }
                        Some(Command::GoLive { quality, effective_resolution }) => {
                            if share.is_none() {
                                state.quality = quality;
                                Chosen::write(remembered, state);
                                match Share::start(state, StreamQuality {
                                    resolution: effective_resolution,
                                    ..quality
                                }) {
                                    Ok(started) => {
                                        share = Some(started);
                                        state.error = None;
                                    }
                                    Err(error) => state.error = Some(said(&format!("{error:#}"), "Could not share your screen.", "Could not share your screen.")),
                                }
                            }
                        }
                        // Not while the first dialog is open, which would open another.
                        Some(Command::SwitchLive) => {
                            let choosing = state.sharing.as_ref().is_none_or(|sharing| sharing.phase == SharePhase::Choosing);
                            if let Some(going) = share.as_mut()
                                && !choosing
                                && let Err(error) = going.worker.switch(stream_worker::Source::Screen)
                            {
                                tracing::warn!(error = format!("{error:#}"), "could not switch what's shared");
                            }
                        }
                        Some(Command::StopLive) => {
                            if let Some(stopped) = share.take() {
                                stopped.stop(discord, state);
                            }
                            starting = None;
                        }
                        Some(Command::Watch(user)) => {
                            if user != me && !watches.iter().any(|watch| watch.user == user) {
                                state.error = None;
                                watches.push(Watch::start(discord, guild, &channel, &user, state));
                            }
                        }
                        Some(Command::StopWatching(user)) => {
                            if let Some(at) = watches.iter().position(|watch| watch.user == user) {
                                watches.remove(at).stop(discord, state);
                            }
                        }
                        // Ringing again, or stopping a ring, in a DM or group
                        // DM call this account is in.
                        Some(Command::Ring(recipients)) => {
                            if guild == PRIVATE {
                                let (discord, channel, events) = (discord.clone(), channel.clone(), ring_events.clone());
                                tokio::spawn(async move {
                                    match discord.ring_recipients(&channel, recipients).await {
                                        Ok(true) => {}
                                        Ok(false) => {
                                            let _ = events.send("Discord doesn't let you ring them.".into());
                                        }
                                        Err(error) => {
                                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not ring the DM call");
                                            let _ = events.send(format!("Couldn't ring them: {error}"));
                                        }
                                    }
                                });
                            }
                        }
                        Some(Command::StopRinging(recipients)) => {
                            if guild == PRIVATE {
                                let (discord, channel, events) = (discord.clone(), channel.clone(), ring_events.clone());
                                tokio::spawn(async move {
                                    if let Err(error) = discord.stop_ringing_recipients(&channel, &recipients).await {
                                        tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not stop ringing the DM call");
                                        let _ = events.send(format!("Couldn't stop ringing them: {error}"));
                                    }
                                });
                            }
                        }
                        // Played here at once, as Discord's client does,
                        // which leaves out the effect Discord sends back.
                        Some(Command::Soundboard(id)) => {
                            let server_muted = state.participants.iter().any(|person| person.local && (person.server_muted || person.speaking_blocked));
                            let found = soundboard.find(&discord_states.borrow(), &me, guild, &channel, &id);
                            if let Some(sound) = found.filter(|_| !state.deafened && !server_muted) {
                                let gain = crate::soundboard::gain(&discord_states.borrow());
                                soundboard.play(discord, &hearing, &sound.id, sound.volume * gain);
                                let (discord, channel, events) = (discord.clone(), channel.clone(), sound_events.clone());
                                sending_sounds.retain(|sent| !sent.is_finished());
                                sending_sounds.push(tokio::spawn(async move {
                                    if let Err(error) = discord.send_sound(&channel, &sound).await {
                                        tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "Discord didn't play a soundboard sound");
                                        let _ = events.send(SoundEvent::Refused(format!("Discord didn't play {}: {error}", sound.name)));
                                    }
                                }));
                            }
                            continue;
                        }
                        // Heard here only; Discord never hears of it.
                        Some(Command::PreviewSound(id)) => {
                            let snapshot = discord_states.borrow().clone();
                            if let Some(sound) = soundboard.find(&snapshot, &me, guild, &channel, &id) {
                                soundboard.play(discord, &hearing, &sound.id, sound.volume * crate::soundboard::gain(&snapshot));
                            }
                            continue;
                        }
                        Some(Command::FavoriteSound(id, favorite)) => {
                            if let Some(favorites) = soundboard.favorite(&id, favorite) {
                                let (discord, events) = (discord.clone(), sound_events.clone());
                                tokio::spawn(async move {
                                    if let Err(error) = discord.set_favorite_sounds(&favorites).await {
                                        tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not change the favourite sounds");
                                        let _ = events.send(SoundEvent::Refused(format!("Couldn't change your favorite sounds: {error}")));
                                    }
                                });
                            }
                            continue;
                        }
                        Some(Command::LeaveStale) => {}
                    }
                    discord.set_self(guild, &channel, state.muted, state.deafened, state.camera_phase == CameraPhase::On);
                    snapshots.send_replace(state.clone());
                }
                result = camera::opened(&mut opening) => {
                    opening = None;
                    match (result, filming.as_mut()) {
                        (Ok(camera), Some(going)) => {
                            going.opened(camera);
                            state.camera_phase = CameraPhase::On;
                        }
                        (Ok(_), None) => {}
                        (Err(error), _) => {
                            if let Some(stopped) = filming.take() {
                                stopped.stop(&mut call);
                            }
                            state.camera_phase = CameraPhase::Off;
                            state.error = Some(said(&error.to_string(), "Could not start your camera.", "No camera found. Connect one and try again."));
                        }
                    }
                    discord.set_self(guild, &channel, state.muted, state.deafened, state.camera_phase == CameraPhase::On);
                    snapshots.send_replace(state.clone());
                }
                report = next_report(&mut share) => {
                    match report {
                        Some(Report::AudioError(error)) => state.error = Some(error),
                        Some(Report::GpuEncodingFallback { active }) => {
                            if let Some(sharing) = state.sharing.as_mut() {
                                sharing.gpu_encoding_fallback = active;
                            }
                        }
                        Some(Report::Ready) => {
                            if let Some(sharing) = &state.sharing {
                                sharing.frames.unlink();
                            }
                        }
                        Some(Report::SourceTitle(title)) => {
                            if let Some(sharing) = &mut state.sharing {
                                sharing.source_title = Some(title.into());
                            }
                        }
                        Some(Report::SourceSize { width, height }) => {
                            if let Some(sharing) = &mut state.sharing {
                                sharing.source_size = Some((width, height));
                            }
                        }
                        Some(Report::Sharing { .. }) => {
                            if let Some(sharing) = state.sharing.as_mut()
                                && sharing.phase == SharePhase::Choosing
                            {
                                sharing.phase = SharePhase::Starting;
                                if let Some(going) = share.as_mut() {
                                    going.key = Some(stream::key(guild, &channel, &me));
                                }
                                let (discord, guild, channel) = (discord.clone(), guild.to_owned(), channel.clone());
                                starting = Some(Box::pin(async move { discord.go_live(&guild, &channel).await }));
                            }
                        }
                        Some(Report::Streaming) => {
                            if let Some(sharing) = state.sharing.as_mut() {
                                sharing.phase = SharePhase::Live;
                            }
                        }
                        Some(Report::Preview { thumbnail }) => {
                            if let Some(going) = share.as_mut() {
                                going.show_preview(discord, thumbnail);
                            }
                        }
                        // For the call's details, which read it when they
                        // show; nothing else changed.
                        Some(Report::Sending(stats)) => {
                            *sending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                                Some((std::time::Instant::now(), stats));
                            continue;
                        }
                        // Only a video's worker, or a watching one, reports these.
                        Some(
                            Report::Receiving(_)
                            | Report::Opened { .. }
                            | Report::Needs { .. }
                            | Report::Finished
                            | Report::Played { .. }
                            | Report::Screen { .. },
                        ) => {}
                        Some(Report::Ended { error }) => {
                            if let Some(stopped) = share.take() {
                                stopped.stop(discord, state);
                            }
                            starting = None;
                            state.error = error.map(|error| said(&error, "Screen sharing stopped.", "Screen sharing stopped."));
                        }
                        // The reports end with Ended, so this is a worker gone quietly.
                        None => {
                            if let Some(stopped) = share.take() {
                                stopped.stop(discord, state);
                            }
                            starting = None;
                        }
                    }
                    snapshots.send_replace(state.clone());
                }
                result = started(&mut starting) => {
                    starting = None;
                    match result {
                        // The worker sends the video there, then reports it streaming.
                        Ok(server) => {
                            if let Some(going) = share.as_mut()
                                && let Err(error) = going.worker.send(&server)
                                && let Some(stopped) = share.take()
                            {
                                stopped.stop(discord, state);
                                state.error = Some(said(&error.to_string(), "Screen sharing stopped.", "Screen sharing stopped."));
                            }
                        }
                        Err(error) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), kind = kind(guild), "could not start the stream");
                            if let Some(stopped) = share.take() {
                                stopped.stop(discord, state);
                            }
                            state.error = Some(said(&error.to_string(), "Could not share your screen.", "Could not share your screen."));
                        }
                    }
                    snapshots.send_replace(state.clone());
                }
                result = rung(&mut ringing) => {
                    ringing = None;
                    let warning = match result {
                        Ok(true) => None,
                        Ok(false) => Some(format!(
                            "Discord doesn't let you ring {}. They'll see the call when they open the DM.",
                            state.name
                        )),
                        Err(error) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not ring the DM call");
                            Some(format!("Discord didn't ring them: {error}"))
                        }
                    };
                    if warning.is_some() && alone(&discord_states.borrow(), &channel, &me) {
                        unrung = true;
                        state.warning = warning;
                        snapshots.send_replace(state.clone());
                    }
                }
                Some(event) = sounds.recv() => {
                    match event {
                        SoundEvent::Defaults(Ok(defaults)) => soundboard.set_defaults(defaults),
                        SoundEvent::Defaults(Err(error)) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not list Discord's soundboard sounds");
                        }
                        SoundEvent::Favorites(Ok(favorites)) => soundboard.set_favorites(favorites),
                        SoundEvent::Favorites(Err(error)) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not read the favourite sounds");
                        }
                        SoundEvent::Refused(error) => {
                            state.error = Some(error);
                            snapshots.send_replace(state.clone());
                        }
                    }
                }
                Some(error) = rings.recv() => {
                    state.error = Some(error);
                    snapshots.send_replace(state.clone());
                }
                Ok(()) = volumes.changed() => Watch::volume(&mut watches),
                (at, event) = watch_event(&mut watches) => {
                    let mut stop = None;
                    match event {
                        WatchEvent::Opened(Ok(server)) => {
                            if let Err(error) = watches[at].open(&server, state) {
                                tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not watch the stream");
                                stop = Some(Some(format!("{error:#}")));
                            }
                        }
                        WatchEvent::Opened(Err(error)) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), kind = kind(guild), "could not watch the stream");
                            stop = Some(Some(error.to_string()));
                        }
                        WatchEvent::Report(Some(Report::Ready)) => {
                            if let Some(frames) = watches[at].shown(state).and_then(|watching| watching.frames.as_ref()) {
                                frames.unlink();
                            }
                        }
                        WatchEvent::Report(Some(Report::Streaming)) => {
                            if let Some(watching) = watches[at].shown(state) {
                                watching.opening = false;
                            }
                        }
                        // The call's details show the first stream watched,
                        // rather than whichever reported last.
                        WatchEvent::Report(Some(Report::Receiving(stats))) => {
                            if at == 0 {
                                *receiving.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                                    Some((std::time::Instant::now(), stats));
                            }
                        }
                        WatchEvent::Report(Some(Report::Ended { error })) => stop = Some(error),
                        WatchEvent::Report(Some(
                            Report::AudioError(_)
                            | Report::GpuEncodingFallback { .. }
                            | Report::Sharing { .. }
                            | Report::SourceSize { .. }
                            | Report::SourceTitle(_)
                            | Report::Sending(_)
                            | Report::Preview { .. }
                            | Report::Opened { .. }
                            | Report::Needs { .. }
                            | Report::Finished
                            | Report::Played { .. }
                            | Report::Screen { .. },
                        )) => {}
                        WatchEvent::Report(None) => stop = Some(None),
                    }
                    if let Some(error) = stop {
                        watches.remove(at).stop(discord, state);
                        state.error = error.map(|error| said(&error, "The stream stopped.", "The stream stopped."));
                    }
                    snapshots.send_replace(state.clone());
                }
                Ok(event) = live.recv() => match event {
                    Live::SoundboardSounds { guild, sounds } => soundboard.set_server(guild, sounds),
                    Live::SoundboardSound(sound) => soundboard.changed(sound),
                    Live::SoundboardSoundDeleted { guild, sound } => soundboard.deleted(&guild, &sound),
                    Live::FavoriteSounds(favorites) => soundboard.set_favorites(favorites),
                    // Someone else played a sound here, unless muted for
                    // the soundboard; this account's own played as it was
                    // sent.
                    Live::SoundPlayed(played) => {
                        if played.channel == channel
                            && played.user != me
                            && !state.deafened
                            && !crate::volume::soundboard_muted(&played.user)
                        {
                            let gain = crate::soundboard::gain(&discord_states.borrow());
                            soundboard.play(discord, &hearing, &played.sound, played.volume * gain);
                        }
                    }
                    // Joined on another client, which takes the call over, as
                    // in Discord. Leaving below sends nothing then.
                    Live::VoiceElsewhere { .. } => {
                        tracing::info!("joined voice on another client; ending the call here");
                        break;
                    }
                    // Who watches this account's stream, or one it watches.
                    Live::StreamUpdated { stream_key, viewers, .. } => {
                        let shown = if share.as_ref().is_some_and(|share| share.key.as_ref() == Some(&stream_key)) {
                            state.sharing.as_mut().map(|sharing| &mut sharing.viewers)
                        } else if let Some(watch) = watches.iter().find(|watch| watch.key == stream_key) {
                            watch.shown(state).map(|watching| &mut watching.viewers)
                        } else {
                            None
                        };
                        if let Some(shown) = shown
                            && *shown != viewers
                        {
                            *shown = viewers;
                            snapshots.send_replace(state.clone());
                        }
                    }
                    Live::StreamEnded { stream_key, reason } => {
                        // The streamer stopped, or Discord ended watching.
                        if let Some(at) = watches.iter().position(|watch| watch.key == stream_key) {
                            watches.remove(at).stop(discord, state);
                            snapshots.send_replace(state.clone());
                        }
                        if share.as_ref().is_some_and(|share| share.key.as_ref() == Some(&stream_key))
                            && let Some(stopped) = share.take()
                        {
                            stopped.stop(discord, state);
                            if reason.as_deref() != Some("user_requested") {
                                state.error = Some("Discord ended your stream.".into());
                            }
                            snapshots.send_replace(state.clone());
                        }
                    }
                    // Someone moved this account to another channel of the
                    // server; Discord names its voice server next.
                    Live::VoiceChannel { guild: moved, channel: to } if moved == guild && to != channel => {
                        channel = to;
                        moved_to(state, &discord_states.borrow(), guild, &channel);
                        moved_here = true;
                        // Those connected in the last channel aren't in
                        // this one; the call's connection there says who is.
                        discord.heard_in_call(guild, &channel, &[]);
                        heard = connected.changes();
                    }
                    // Discord moved the call to another voice server: the
                    // call carries on there.
                    Live::VoiceMoved { guild: moved, server: next } if moved == guild => {
                        if next.endpoint != server.endpoint || next.token != server.token || next.session_id != server.session_id {
                            tracing::info!("Discord moved the call to another voice server");
                            match tokio::time::timeout(MOVE_TIMEOUT, call.move_to(&next, &channel)).await {
                                Ok(Ok(())) => {
                                    state.server_host = Some(voice_server_host(&next.endpoint).into());
                                    server = next;
                                    snapshots.send_replace(state.clone());
                                }
                                Ok(Err(error)) => {
                                    if invalid_session(&error) {
                                        return Err(error);
                                    }
                                    tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not follow the call to its new voice server");
                                    bail!("Discord moved the call to another voice server, and Yapfast couldn't connect to it. Join again.");
                                }
                                Err(_) => bail!("Discord moved the call to another voice server, which took too long to answer. Join again."),
                            }
                        }
                    }
                    // Or a stream this account shares or watches.
                    Live::StreamMoved(next) => {
                        if starting.is_none()
                            && let Some(going) = share.as_mut().filter(|going| going.key.as_ref() == Some(&next.stream_key))
                            && let Err(error) = going.worker.send(&next)
                            && let Some(stopped) = share.take()
                        {
                            stopped.stop(discord, state);
                            state.error = Some(said(&error.to_string(), "Screen sharing stopped.", "Screen sharing stopped."));
                        }
                        if let Some(at) = watches.iter().position(|watching| watching.key == next.stream_key && watching.opening.is_none()) {
                            if let Some(shown) = watches[at].shown(state) {
                                shown.opening = true;
                            }
                            if let Err(error) = watches[at].open(&next, state) {
                                watches.remove(at).stop(discord, state);
                                state.error = Some(said(&format!("{error:#}"), "The stream stopped.", "The stream stopped."));
                            }
                        }
                        snapshots.send_replace(state.clone());
                    }
                    _ => {}
                },
                Some(reason) = endings.recv() => {
                    tracing::warn!(?reason, kind = kind(guild), "Discord voice disconnected");
                    return Err(reason.into());
                }
                // Discord's client says why in the DM, then leaves.
                () = &mut alone_until, if by_myself => {
                    if idle(&discord_states.borrow(), guild, &channel) {
                        tracing::info!("alone in a DM call for too long; leaving it");
                        discord.bot_message(&channel, IDLE_NOTE);
                        break;
                    }
                    by_myself = false;
                }
                changed = discord_states.changed() => {
                    if changed.is_err() || gateway_lost(&discord_states.borrow(), epoch) {
                        return Err(GatewayLost.into());
                    }
                    // A channel made for the call may be named only now.
                    if let Some(name) = call_name(&discord_states.borrow(), guild, &channel)
                        && name != state.name
                    {
                        name.clone_into(&mut state.name);
                        snapshots.send_replace(state.clone());
                    }
                }
                () = cameras.shown.notified() => {}
                _ = ticks.tick() => {}
            }
        }
        drop(speakers);
        Ok(())
    }
    .await;
    // A sound sent just before leaving reaches the call first: Discord plays
    // it only for someone still there, and ExitSounds awaits its request
    // before it disconnects. Discord answers in a fraction of a second; one
    // that doesn't is left behind.
    let deadline = tokio::time::Instant::now() + SOUND_SEND_WAIT;
    for sent in sending_sounds.drain(..) {
        let _ = tokio::time::timeout_at(deadline, sent).await;
    }
    if let Some(stopped) = share.take() {
        stopped.stop(discord, state);
    }
    for stopped in watches.drain(..) {
        stopped.stop(discord, state);
    }
    let result = match result {
        Err(error) if gateway_lost(&discord_states.borrow(), epoch) => {
            Err(error.context(GatewayLost))
        }
        result => result,
    };
    if renews && result.as_ref().is_err_and(renewable) {
        reconnecting(state);
    } else {
        state.phase = Phase::Leaving;
    }
    snapshots.send_replace(state.clone());
    drop(ringback);
    drop(capture);
    drop(opening);
    if let Some(stopped) = filming.take() {
        stopped.stop(&mut call);
    }
    drop(cameras);
    hearing.set_output(None);
    call.leave();
    discord.heard_in_call(guild, &channel, &[]);
    discord.leave(guild);
    result
}

/// How long a leave waits for the soundboard sounds sent before it.
const SOUND_SEND_WAIT: Duration = Duration::from_secs(3);

/// How long connecting to the voice server a call moved to may take.
const MOVE_TIMEOUT: Duration = Duration::from_secs(15);

/// Opens the chosen speakers, or the system default if they're gone.
fn open_discord_speakers(
    state: &State,
    played: &std::sync::mpsc::SyncSender<Vec<i16>>,
    hearing: &Hearing,
) -> Result<Speakers> {
    let (speakers, output) = match discord_audio::speakers(state.speaker.as_deref(), played.clone())
    {
        Ok(opened) => opened,
        Err(error) if state.speaker.is_some() => {
            tracing::warn!(%error, "using the default speakers");
            discord_audio::speakers(None, played.clone())?
        }
        Err(error) => return Err(error),
    };
    hearing.set_output(Some(output));
    Ok(speakers)
}

/// Opens the chosen microphone, or the system default if it's gone.
fn open_discord_microphone(
    state: &State,
    reverse: &discord_audio::Reverse,
    microphone: &yapfast_discord::voice::Microphone,
    track: &yapfast_discord::voice::Track,
    thread: &discord_audio::MicrophoneThread,
) -> Result<Capture> {
    let open = |id: Option<&str>| {
        discord_audio::capture(
            thread,
            id,
            reverse.clone(),
            microphone.clone(),
            track.clone(),
        )
    };
    match open(state.microphone.as_deref()) {
        Ok(capture) => Ok(capture),
        Err(error) if state.microphone.is_some() => {
            tracing::warn!(%error, "using the default microphone");
            open(None)
        }
        Err(error) => Err(error),
    }
}

/// Opens the microphone for one unmuting, or mutes them and says why it can't.
fn open_or_mute(
    state: &mut State,
    reverse: &discord_audio::Reverse,
    microphone: &yapfast_discord::voice::Microphone,
    track: &yapfast_discord::voice::Track,
    thread: &discord_audio::MicrophoneThread,
) -> Option<Capture> {
    match open_discord_microphone(state, reverse, microphone, track, thread) {
        Ok(opened) => {
            state.muted = false;
            state.error = None;
            Some(opened)
        }
        Err(error) => {
            state.muted = true;
            state.error = Some(said(
                &error.to_string(),
                "Could not open your microphone. Check permissions or choose another device.",
                "Your microphone isn't connected. Choose another in Voice settings.",
            ));
            None
        }
    }
}

/// Everyone in the Discord voice channel, this account first, with a feed
/// for each camera on: this account's `own`, and the others' from
/// `cameras`, which keeps one for each who films.
#[allow(
    clippy::too_many_arguments,
    reason = "each says something about a different person"
)]
fn discord_participants(
    snapshot: &yapfast_discord::service::Snapshot,
    channel: &str,
    me: &str,
    state: &State,
    speaking: &[u64],
    talking: bool,
    own: Option<&crate::picture::Feed>,
    cameras: &Cameras,
) -> Vec<Participant> {
    let members = snapshot.voice.get(channel).into_iter().flatten();
    let filming: Vec<u64> = members
        .clone()
        .filter(|member| member.video && member.user_id != me)
        .filter_map(|member| member.user_id.parse().ok())
        .collect();
    cameras.film(&filming);
    let mut participants: Vec<Participant> = members
        .map(|member| {
            let local = member.user_id == me;
            let video = if local {
                own.cloned()
            } else {
                member
                    .user_id
                    .parse()
                    .ok()
                    .and_then(|user| cameras.feed(user))
            };
            Participant {
                id: member.user_id.clone(),
                user: member.name.clone(),
                person: member.user_id.clone(),
                local,
                muted: if local {
                    state.muted || member.server_muted
                } else {
                    member.muted
                },
                deafened: if local {
                    state.deafened || member.server_deafened
                } else {
                    member.deafened
                },
                server_muted: member.server_muted,
                speaking_blocked: member.speaking_blocked,
                server_deafened: member.server_deafened,
                speaking: !member.speaking_blocked
                    && if local {
                        talking && !state.muted
                    } else {
                        member
                            .user_id
                            .parse()
                            .is_ok_and(|user: u64| speaking.contains(&user))
                    },
                connected: true,
                problem: None,
                avatar: Some(member.avatar.clone()),
                // This account's own stream is live once its worker reports
                // it, before Discord's voice state says so, if it does.
                streaming: member.streaming
                    || (local
                        && state
                            .sharing
                            .as_ref()
                            .is_some_and(|sharing| sharing.phase == SharePhase::Live)),
                video,
            }
        })
        .collect();
    // Those a DM call rings, until they answer or it stops ringing them.
    let ringing = snapshot
        .conversations
        .iter()
        .find(|conversation| conversation.id == channel)
        .map_or(&[][..], |conversation| conversation.ringing.as_slice());
    for member in ringing {
        if member.user_id != me
            && !participants
                .iter()
                .any(|person| person.id == member.user_id)
        {
            participants.push(Participant {
                id: member.user_id.clone(),
                user: member.name.clone(),
                person: member.user_id.clone(),
                local: false,
                muted: false,
                deafened: false,
                server_muted: false,
                speaking_blocked: false,
                server_deafened: false,
                speaking: false,
                connected: false,
                problem: Some("Calling...".into()),
                avatar: Some(member.avatar.clone()),
                streaming: false,
                video: None,
            });
        }
    }
    participants.sort_by_key(|person| std::cmp::Reverse(person.local));
    participants
}

/// Shows the call in `channel`, where someone moved this account.
fn moved_to(state: &mut State, snapshot: &Snapshot, guild: &str, channel: &str) {
    tracing::info!("moved to another voice channel");
    state.room = Some(crate::discord::room_id(guild, channel));
    if let Some(name) = call_name(snapshot, guild, channel) {
        name.clone_into(&mut state.name);
    }
}

/// Whether `channel` is a stage channel, once Discord has named it.
fn on_stage(snapshot: &Snapshot, guild: &str, channel: &str) -> Option<bool> {
    if guild == PRIVATE {
        return Some(false);
    }
    snapshot
        .servers
        .iter()
        .find(|server| server.id == guild)?
        .voice_channels
        .iter()
        .find(|found| found.id == channel)
        .map(|found| found.stage)
}

/// Whether this account may only listen on the stage in `channel`, also until
/// Discord has said.
fn in_audience(snapshot: &Snapshot, guild: &str, channel: &str, me: &str) -> bool {
    on_stage(snapshot, guild, channel).unwrap_or(true)
        && snapshot
            .voice
            .get(channel)
            .and_then(|members| members.iter().find(|member| member.user_id == me))
            .is_none_or(|member| member.speaking_blocked || member.elsewhere)
}

/// The name of the voice channel or DM call, once Discord said it.
fn call_name<'a>(snapshot: &'a Snapshot, guild: &str, channel: &str) -> Option<&'a str> {
    if guild == PRIVATE {
        snapshot
            .conversations
            .iter()
            .find(|found| found.id == channel)
            .map(|found| found.name.as_str())
    } else {
        snapshot
            .servers
            .iter()
            .flat_map(|server| &server.voice_channels)
            .find(|found| found.id == channel)
            .map(|found| found.name.as_str())
    }
}

/// Whether nobody but this account is in a call.
fn alone(snapshot: &yapfast_discord::service::Snapshot, channel: &str, me: &str) -> bool {
    snapshot
        .voice
        .get(channel)
        .into_iter()
        .flatten()
        .all(|member| member.user_id == me)
}

#[cfg(test)]
mod tests;

fn voice_server_host(endpoint: &str) -> &str {
    let endpoint = endpoint
        .strip_prefix("wss://")
        .or_else(|| endpoint.strip_prefix("ws://"))
        .unwrap_or(endpoint);
    let authority = endpoint.split('/').next().unwrap_or(endpoint);
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| port.parse::<u16>().is_ok())
        .map_or(authority, |(host, _)| host);
    host.strip_suffix(".discord.media")
        .or_else(|| host.strip_suffix(".discord.gg"))
        .unwrap_or(host)
}
