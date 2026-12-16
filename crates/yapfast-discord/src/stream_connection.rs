//! A Go Live stream's media connection, to the server Discord assigned the
//! stream: sending this account's stream, or receiving someone else's. It's
//! a voice connection of its own (`voice_connection.rs`), identifying with
//! the stream's RTC server and video. Yapfast sends H264 and receives VP8 or
//! H264.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc as channel,
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::Instant,
};

use crate::{
    call_connection::{RECOVERY_WAIT, RETRIES, STEADY, closed, retryable_open, stops_recovery},
    call_stats::PING_EVERY,
    congestion::{self, Controller},
    rtp::{self, Assembler, Codec, Orientation, Packetizer},
    stream::{self, StreamServer},
    voice_connection::{Connection, Identity, lock, receive, send_json},
};

/// How often a stream asks for a keyframe while frames are lost, and how
/// often it makes one when asked: at most one a half second, whichever side
/// of the stream it is.
pub const KEYFRAME_REQUESTS: Duration = Duration::from_millis(500);
/// How often a streamer sends an RTCP sender report.
const SENDER_REPORTS: Duration = Duration::from_secs(1);
/// How often a viewer logs what it received while no picture comes through.
const LOG_EVERY: Duration = Duration::from_secs(5);
/// How long a withdrawn codec can leave the stream waiting for video.
const CODEC_SWITCH_TIMEOUT: Duration = Duration::from_secs(5);
/// The most packets resent for one NACK, which can name hundreds.
const RESENDS: usize = 128;
/// The most video SSRCs a watched stream puts frames together for.
const MAX_SSRCS: usize = 4;
/// Whole frames waiting for the decoder. A missing packet holds the frames
/// after it for up to [`rtp::GIVE_UP`], and once it comes they all go to the
/// decoder at once: 66 at 60 fps, 132 at 120. Only past that many is the
/// decoder behind, and then the frames after wait for a keyframe. They're
/// encoded frames, a few kilobytes each, and wait only while the decoder
/// catches up.
const DECODE_QUEUE: usize = 144;
/// A frame's packets past the first `BURST` go out paced, at
/// [`pacing_rate`]: a 1080p keyframe sent at once can overflow buffers on
/// the way, and fills the uplink's queue.
const BURST: usize = 8;
/// The sender reports the last round trips are measured against, by the
/// time in them a receiver report echoes.
const ECHOED: usize = 4;

/// The bit/s to pace a frame of `bytes` at, sending `fps` frames a second
/// at `target` bit/s: 2.5 times the target, as libwebrtc's pacer, but fast
/// enough to send the frame within two frames' time, so a keyframe doesn't
/// hold the frames after it until the queue before the encoder drops them.
fn pacing_rate(target: u64, bytes: usize, fps: u32) -> u64 {
    let within = bytes as u64 * 8 * u64::from(fps.max(1)) / 2;
    (target * 5 / 2).max(within).max(1)
}

/// The most of the target that resends take from the encoder, in hundredths:
/// libwebrtc's `FecControllerDefault` caps its protection overhead at half.
const MOST_RESENT: u64 = 50;

/// The bit/s the encoder gets of `target`: what the resends of the last half
/// second didn't take of what went out, as libwebrtc's FEC controller gives
/// its encoder the estimate less the share NACK resends took. Resends that
/// go out on top of a full encoder fill a path the target was set to fit.
fn encoder_rate(target: u64, resent: u64, sending: Option<u64>) -> u64 {
    let share = sending
        .filter(|&sending| sending > 0)
        .map_or(0, |sending| (resent * 100 / sending).min(MOST_RESENT));
    target * (100 - share) / 100
}

/// When each of a frame's packets is due, from `started`: the first
/// [`BURST`] at once, then the rest at `rate` bit/s.
fn schedule(
    started: Instant,
    packets: Vec<Vec<u8>>,
    rate: u64,
) -> impl Iterator<Item = (Instant, Vec<u8>)> {
    let mut paced = 0u64;
    packets.into_iter().enumerate().map(move |(index, packet)| {
        let due = if index < BURST {
            started
        } else {
            started + Duration::from_micros(paced * 8 * 1_000_000 / rate)
        };
        paced += packet.len() as u64;
        (due, packet)
    })
}

/// The most bit/s a stream of `height` lines may take, as Discord's client
/// decides it: 3.5 Mbit/s up to 720p, 9 Mbit/s above. Op 12 announces it.
pub fn max_bitrate(height: u32) -> u32 {
    if height > 720 { 9_000_000 } else { 3_500_000 }
}

/// Op 5's speaking flags for a stream's sound: shared sound, not a
/// microphone, as Discord's client marks it.
const SOUNDSHARE: u8 = 2;

/// The codec every Yapfast sender can stream in, as every other Go Live
/// sender known to work does. A GPU that encodes AV1 or H265 offers those
/// first.
pub const SEND_CODEC: Codec = Codec::H264;

/// One encoded frame to send, in `codec`, with its time in the 90 kHz clock.
/// Its bytes are its own until it's dropped, and go back to the encoder's
/// [`Pool`](crate::pool::Pool) then, so nothing copies them between the
/// encoder and the packetizer.
pub struct Frame {
    pub data: crate::pool::Encoded,
    pub codec: Codec,
    pub timestamp: u32,
    pub keyframe: bool,
}

/// One Opus frame of the stream's sound: 20 ms of stereo at 48 kHz, with
/// `timestamp` in samples.
pub struct Sound {
    pub opus: Vec<u8>,
    pub timestamp: u32,
}

/// One Opus frame of a watched stream's sound as it came: its payload, its
/// place in the sender's numbering, and when it reached Yapfast.
#[derive(Debug)]
pub struct ReceivedSound {
    pub opus: Vec<u8>,
    pub sequence: u16,
    pub timestamp: u32,
    pub ssrc: u32,
    /// When it arrived, on the monotonic clock that runs across threads in
    /// this process, which is what the player compares against.
    pub arrived: std::time::Instant,
}

/// Queues the stream's sound, from a thread of the sender's own.
#[derive(Clone)]
pub struct SoundSender(mpsc::Sender<Sound>);

impl SoundSender {
    /// Queues a frame of sound, dropping it if the network can't keep up.
    pub fn send(&self, sound: Sound) {
        let _ = self.0.try_send(sound);
    }
}

/// One whole frame received, decrypted and ready to decode.
pub struct ReceivedFrame {
    pub codec: Codec,
    pub data: Vec<u8>,
    pub keyframe: bool,
    /// How to turn the decoded picture upright, as the sender last said.
    pub orientation: Orientation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Connected,
    Ended(String),
}

struct Shared {
    link: Mutex<Link>,
    /// Sending: the next frame should be a keyframe. Receiving: ask the
    /// streamer for one.
    keyframe: AtomicBool,
    size: Mutex<(u32, u32)>,
    /// Sending: the bit/s to encode at, as [`Controller`] decides.
    target: AtomicU64,
    /// Sending: the codecs offered, most wanted first, and whether that
    /// changed since Discord was told. Receiving: the codecs decoded.
    offers: Mutex<Vec<Codec>>,
    offers_changed: Notify,
    /// Sending: the codec Discord chose, in op 4 and then op 14, once it
    /// said.
    chosen: Mutex<Option<Codec>>,
    /// Sending: the video's bytes sent so far, resent ones too, as UDP
    /// payloads; the keyframes viewers asked for; and the packets resent.
    video_bytes: AtomicU64,
    keyframe_requests: AtomicU64,
    resent: AtomicU64,
    /// Sending: the video's packets sent so far, not counting resends.
    video_packets: AtomicU64,
    /// Receiving: what came in so far, as of the last second.
    received: Mutex<ReceivedSoFar>,
    /// Receiving, in tests: no transport-wide feedback, as before it was sent.
    #[cfg(test)]
    no_feedback: AtomicBool,
}

impl Shared {
    fn new(size: (u32, u32)) -> Arc<Self> {
        Arc::new(Self {
            link: Mutex::new(Link::Connecting),
            keyframe: AtomicBool::new(true),
            size: Mutex::new(size),
            target: AtomicU64::new(congestion::start(max_bitrate(size.1).into())),
            offers: Mutex::new(vec![SEND_CODEC]),
            offers_changed: Notify::new(),
            chosen: Mutex::new(None),
            video_bytes: AtomicU64::new(0),
            keyframe_requests: AtomicU64::new(0),
            resent: AtomicU64::new(0),
            video_packets: AtomicU64::new(0),
            received: Mutex::default(),
            #[cfg(test)]
            no_feedback: AtomicBool::new(false),
        })
    }
}

/// Runs a connection on a thread of its own until it ends, recording why.
fn spawn(
    name: &str,
    shared: Arc<Shared>,
    run: impl FnOnce(Arc<Shared>) -> std::pin::Pin<Box<dyn Future<Output = Result<()>>>>
    + Send
    + 'static,
) -> Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(anyhow::Error::from)
                .and_then(|runtime| runtime.block_on(run(shared.clone())));
            let reason = match result {
                Ok(()) => "stopped".to_owned(),
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "the stream connection ended");
                    format!("{error:#}")
                }
            };
            *lock(&shared.link) = Link::Ended(reason);
        })
        .context("could not start the stream connection")?;
    Ok(())
}

/// The user and channel ids a stream key names, as numbers.
fn ids(server: &StreamServer) -> Result<(u64, u64, u64)> {
    let (_, channel, streamer) = stream::parse(&server.stream_key).context("not a stream key")?;
    Ok((
        server.user_id.parse().context("not a user id")?,
        channel.parse().context("not a channel id")?,
        streamer.parse().context("not a user id")?,
    ))
}

/// Sends frames on a thread of its own; dropping it ends the connection.
pub struct StreamSender {
    frames: mpsc::Sender<(Frame, (u32, u32), u32)>,
    initial: ((u32, u32), u32),
    sounds: mpsc::Sender<Sound>,
    shared: Arc<Shared>,
}

impl StreamSender {
    /// Connects to `server` and announces `width` by `height` video,
    /// offering to send in `offers`, most wanted first. Discord picks the
    /// first every viewer can decode; see [`Self::codec`].
    pub fn start(
        server: StreamServer,
        width: u32,
        height: u32,
        fps: u32,
        offers: Vec<Codec>,
    ) -> Result<Self> {
        let (user, channel, _) = ids(&server)?;
        let shared = Shared::new((width, height));
        *lock(&shared.offers) = offers;
        // A few frames of slack; beyond that the network can't keep up.
        let (frames, receiver) = mpsc::channel(4);
        // 160 ms of sound.
        let (sounds, heard) = mpsc::channel(8);
        spawn("yapfast-stream-send", shared.clone(), move |shared| {
            Box::pin(
                async move { send(&server, user, channel, fps, &shared, receiver, heard).await },
            )
        })?;
        Ok(Self {
            frames,
            initial: ((width, height), fps),
            sounds,
            shared,
        })
    }

    /// Where the stream's sound goes.
    pub fn sound(&self) -> SoundSender {
        SoundSender(self.sounds.clone())
    }

    /// Queues a frame. A full queue drops it and asks for a keyframe, so
    /// viewers recover once the network catches up.
    pub fn send(&self, frame: Frame) {
        let ((width, height), fps) = self.initial;
        self.send_at(frame, width, height, fps);
    }

    /// Queues the frame with its format so older queued frames keep theirs.
    pub fn send_at(&self, frame: Frame, width: u32, height: u32, fps: u32) {
        if self.frames.try_send((frame, (width, height), fps)).is_err() {
            self.shared.keyframe.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the next frame should be a keyframe: at the start, after
    /// dropped frames, or when a viewer asked for one.
    pub fn take_keyframe_request(&self) -> bool {
        self.shared.keyframe.swap(false, Ordering::Relaxed)
    }

    /// The bit/s to encode at: what keeps the uplink's queue short, within
    /// Discord's cap and its server's estimate. See [`congestion`].
    pub fn target(&self) -> u64 {
        self.shared.target.load(Ordering::Relaxed)
    }

    pub fn link(&self) -> Link {
        lock(&self.shared.link).clone()
    }

    /// Discord's choice while it is still offered. After a withdrawal,
    /// wait for the new choice before producing frames again.
    pub fn codec(&self) -> Option<Codec> {
        let chosen = (*lock(&self.shared.chosen))?;
        lock(&self.shared.offers)
            .contains(&chosen)
            .then_some(chosen)
    }

    /// What the stream sent so far, and what viewers asked of it.
    pub fn sent(&self) -> SentSoFar {
        let load = |count: &AtomicU64| count.load(Ordering::Relaxed);
        SentSoFar {
            video_bytes: load(&self.shared.video_bytes),
            video_packets: load(&self.shared.video_packets),
            keyframe_requests: load(&self.shared.keyframe_requests),
            resent: load(&self.shared.resent),
        }
    }

    /// Falls back past a failed GPU codec for the rest of this stream.
    /// Offers are in preference order, with H264 last.
    pub fn withdraw(&self, codec: Codec) {
        let mut offers = lock(&self.shared.offers);
        if let Some(index) = offers.iter().position(|&offered| offered == codec)
            && index + 1 < offers.len()
        {
            offers.drain(..=index);
            self.shared.offers_changed.notify_one();
        }
    }
}

/// A stream's video sent since it started, as [`StreamSender::sent`] says:
/// bytes as UDP payloads, resent ones too; keyframes viewers asked for; and
/// packets resent when a viewer reported them lost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SentSoFar {
    pub video_bytes: u64,
    /// The video's packets, sent once each: resends are in `resent`.
    pub video_packets: u64,
    pub keyframe_requests: u64,
    pub resent: u64,
}

/// What a watched stream's connection received since it started, as of the
/// last second, as [`StreamReceiver::received`] says: the picture's packets
/// and their bytes as RTP payloads, resends included; the packets never seen
/// even after asking again; those a resend brought back; the keyframes asked
/// for; frames that wouldn't decrypt; and frames dropped because the decoder
/// was behind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReceivedSoFar {
    pub video_packets: u64,
    pub video_bytes: u64,
    pub lost: u64,
    pub repaired: u64,
    pub keyframe_requests: u64,
    pub unreadable: u64,
    pub behind: u64,
}

/// Receives someone's stream on a thread of its own; dropping it ends the
/// connection.
pub struct StreamReceiver {
    frames: channel::Receiver<ReceivedFrame>,
    sounds: Option<channel::Receiver<ReceivedSound>>,
    shared: Arc<Shared>,
    _stop: oneshot::Sender<()>,
}

impl StreamReceiver {
    /// Watches the stream, telling Discord the viewer decodes `decodes`,
    /// most wanted first.
    pub fn start(server: StreamServer, decodes: Vec<Codec>) -> Result<Self> {
        let (user, channel, streamer) = ids(&server)?;
        let shared = Shared::new((0, 0));
        *lock(&shared.offers) = decodes;
        // Frames waiting to be decoded; more means decoding can't keep up.
        let (frames, receiver) = channel::sync_channel(DECODE_QUEUE);
        // Opus frames waiting to be played: 320 ms.
        let (sounds, heard) = channel::sync_channel(16);
        let (stop, stopped) = oneshot::channel();
        spawn("yapfast-stream-receive", shared.clone(), move |shared| {
            Box::pin(async move {
                receive_stream(
                    &server,
                    user,
                    channel,
                    streamer,
                    &shared,
                    (frames, sounds),
                    stopped,
                )
                .await
            })
        })?;
        Ok(Self {
            frames: receiver,
            sounds: Some(heard),
            shared,
            _stop: stop,
        })
    }

    /// The next whole frame, waiting at most `wait`.
    pub fn next(&self, wait: Duration) -> Option<ReceivedFrame> {
        self.frames.recv_timeout(wait).ok()
    }

    /// The stream's sound, decrypted Opus frames, for a player of its own.
    /// It ends with the connection.
    pub fn take_sounds(&mut self) -> Option<channel::Receiver<ReceivedSound>> {
        self.sounds.take()
    }

    /// Stops the transport-wide feedback, to measure a viewer without it.
    #[cfg(test)]
    pub(crate) fn without_feedback(&self) {
        self.shared.no_feedback.store(true, Ordering::Relaxed);
    }

    /// Asks the streamer for a keyframe, as after a frame that wouldn't decode.
    pub fn request_keyframe(&self) {
        self.shared.keyframe.store(true, Ordering::Relaxed);
    }

    pub fn link(&self) -> Link {
        lock(&self.shared.link).clone()
    }

    /// What came in so far, as of the last second.
    pub fn received(&self) -> ReceivedSoFar {
        *lock(&self.shared.received)
    }
}

pub(crate) fn video_attributes(
    ssrc: u32,
    video: u32,
    rtx: u32,
    (width, height): (u32, u32),
    fps: u32,
) -> Value {
    json!({
        "audio_ssrc": ssrc,
        "video_ssrc": video,
        "rtx_ssrc": rtx,
        "streams": [{
            "type": "video",
            "rid": rtp::STREAM_RID,
            "ssrc": video,
            "active": true,
            "quality": 100,
            "rtx_ssrc": rtx,
            "max_bitrate": max_bitrate(height),
            "max_framerate": fps,
            "max_resolution": {"type": "fixed", "width": width, "height": height},
        }],
    })
}

/// Select protocol's codecs for a sender: Opus, then each of `offers` by
/// priority, and `withdrawn` ones it can't encode any more. A sender
/// decodes nothing of its own stream.
fn send_codecs(offers: &[Codec], withdrawn: &[Codec]) -> Value {
    let video = offers
        .iter()
        .map(|&codec| (codec, true))
        .chain(withdrawn.iter().map(|&codec| (codec, false)));
    codecs(video.map(|(codec, encode)| (codec, encode, matches!(codec, Codec::Vp8 | Codec::H264))))
}

/// Select protocol's codecs for a viewer: Opus, then each of `decodes` by
/// priority, to decode only.
fn receive_codecs(decodes: &[Codec]) -> Value {
    codecs(decodes.iter().map(|&codec| (codec, false, true)))
}

/// Opus, then each video codec with whether it's encoded and decoded, most
/// wanted first.
fn codecs(video: impl Iterator<Item = (Codec, bool, bool)>) -> Value {
    let mut codecs =
        vec![json!({"name": "opus", "type": "audio", "priority": 1000, "payload_type": rtp::OPUS})];
    for (index, (codec, encode, decode)) in video.enumerate() {
        let (payload_type, rtx_payload_type) = codec.payload_types();
        codecs.push(json!({
            "name": codec.name(), "type": "video", "priority": 1000 * (index + 1),
            "payload_type": payload_type, "rtx_payload_type": rtx_payload_type,
            "encode": encode, "decode": decode,
        }));
    }
    Value::Array(codecs)
}

/// Who a stream's connection identifies as, and resumes as: the screen.
fn identity(server: &StreamServer, user: u64, channel: u64) -> Identity {
    // Discord made a stream's DAVE group id just before its RTC server id,
    // in the one stream seen so far; Dave moves to the id the voice server
    // uses if this guess is wrong.
    let group = server
        .rtc_server_id
        .parse::<u64>()
        .map_or(channel, |id| id.saturating_sub(1));
    Identity {
        endpoint: server.endpoint.clone(),
        server_id: server.rtc_server_id.clone(),
        user_id: server.user_id.clone(),
        session_id: server.session_id.clone(),
        token: server.token.clone(),
        streams: json!([{"type": "screen", "rid": rtp::STREAM_RID, "quality": 100}]),
        user,
        group,
    }
}

/// Connects to a stream's server with the screen identity and codec offer.
async fn open(server: &StreamServer, user: u64, channel: u64, codecs: Value) -> Result<Connection> {
    let identity = identity(server, user, channel);
    let streamer: Vec<u64> = stream::parse(&server.stream_key)
        .and_then(|(_, _, streamer)| streamer.parse().ok())
        .into_iter()
        .collect();
    let connection = Connection::open(&identity, codecs, &streamer, false).await?;
    tracing::info!(rtc_server = %server.rtc_server_id, channel, "connected to a Discord stream");
    Ok(connection)
}

/// Whether a keyframe is made for a request that came at `now`: the first
/// is, and then one a `KEYFRAME_REQUESTS` after the keyframe last made for
/// one, `answered`. A viewer asks at most that often while frames are lost,
/// and a streamer makes at most that often too, because every viewer who lost
/// the same packet asks at once and a keyframe is many times a frame: a run of
/// them at a rate that just dropped is lost in its turn, which asks again.
fn keyframe_due(answered: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    answered.is_none_or(|answered| now.duration_since(answered) >= KEYFRAME_REQUESTS)
}

/// The voice server's heartbeats, one an `interval` from now, and at least
/// every [`PING_EVERY`], as Discord's web client sends them: a heartbeat
/// still unanswered when the next is due means the server went silent.
fn beats(interval: Duration) -> tokio::time::Interval {
    let interval = interval.min(PING_EVERY);
    tokio::time::interval_at(Instant::now() + interval, interval)
}

/// Resumes a stream's connection after `error` ended its websocket, which
/// had held since `up`, as Discord's client does for a call and a stream
/// alike. `None` when it resumed, the error when it needs a new connection
/// ([`reconnect`]), and an error when the stream ends.
async fn resume(
    connection: &mut Connection,
    identity: &Identity,
    error: anyhow::Error,
    up: std::time::Instant,
    attempts: &mut u32,
) -> Result<Option<anyhow::Error>> {
    // A stream server that restarts or drains drops its connections, with
    // 4015 or without a word, or goes silent, and takes them back with a
    // resume.
    if stops_recovery(&error) || !retryable_open(&error) {
        return Err(error);
    }
    if up.elapsed() >= STEADY {
        *attempts = 0;
    }
    if *attempts >= RETRIES {
        return Err(error);
    }
    *attempts += 1;
    tracing::info!(
        error = format!("{error:#}"),
        "the stream connection dropped"
    );
    // The first try goes at once. Later tries give the server time.
    tokio::time::sleep(RECOVERY_WAIT * (*attempts - 1)).await;
    match connection.resume(identity).await {
        Ok(()) => Ok(None),
        Err(resume) if stops_recovery(&resume) => Err(resume),
        Err(resume) => Ok(Some(resume)),
    }
}

/// Connects to the stream's server again, offering `codecs`, when a resume
/// couldn't bring back the connection `dropped` ended.
async fn reconnect(
    server: &StreamServer,
    user: u64,
    channel: u64,
    codecs: Value,
    attempts: &mut u32,
    dropped: anyhow::Error,
) -> Result<Connection> {
    tracing::info!(
        error = format!("{dropped:#}"),
        "couldn't resume the stream; connecting again"
    );
    loop {
        let again = match open(server, user, channel, codecs.clone()).await {
            Ok(again) => return Ok(again),
            Err(again) => again,
        };
        if *attempts >= RETRIES || stops_recovery(&again) || !retryable_open(&again) {
            return Err(again.context(format!("{dropped:#}")));
        }
        *attempts += 1;
        tracing::info!(code = ?closed(&again), "retrying the stream connection");
        tokio::time::sleep(RECOVERY_WAIT * (*attempts - 1)).await;
    }
}

async fn send(
    server: &StreamServer,
    user: u64,
    channel: u64,
    mut fps: u32,
    shared: &Shared,
    mut frames: mpsc::Receiver<(Frame, (u32, u32), u32)>,
    mut sounds: mpsc::Receiver<Sound>,
) -> Result<()> {
    let identity = identity(server, user, channel);
    // Keep the exact offer sent in Select Protocol to validate Discord's reply.
    let offered = lock(&shared.offers).clone();
    let mut connection = open(server, user, channel, send_codecs(&offered, &[])).await?;
    let mut size = *lock(&shared.size);
    let mut pacing = Controller::new(max_bitrate(size.1).into());
    shared.target.store(pacing.target(), Ordering::Relaxed);
    let mut withdrawn = &offered[..0];
    let mut codec_deadline = None;
    // Recoveries close together; see `call_connection::RETRIES`.
    let mut attempts = 0;
    // Each connection: the first, and another when the stream's server
    // dropped one and couldn't resume it.
    loop {
        let (ssrc, video, rtx) = (connection.ssrc, connection.video, connection.rtx);
        send_json(
            &mut connection.ws,
            12,
            video_attributes(ssrc, video, rtx, size, fps),
        )
        .await?;
        send_json(
            &mut connection.ws,
            5,
            json!({"speaking": SOUNDSHARE, "delay": 0, "ssrc": ssrc}),
        )
        .await?;
        // Discord's choice, or the first offered while it hasn't said.
        let offers = &offered[withdrawn.len()..];
        let chosen = connection.codec.unwrap_or(offers[0]);
        if !offers.contains(&chosen) {
            bail!("Discord asked for {chosen:?} video, and Yapfast offered {offers:?}");
        }
        *lock(&shared.chosen) = Some(chosen);
        *lock(&shared.link) = Link::Connected;
        // A new connection's viewers start from a keyframe.
        shared.keyframe.store(true, Ordering::Relaxed);
        tracing::info!(codec = ?chosen, ?offers, "Discord chose the stream's codec");
        // When the last video sender reports went out, by the time in them.
        let mut echoed = [(0u32, std::time::Instant::now()); ECHOED];
        let mut reports_sent = 0usize;
        let mut packetizer = Packetizer::new(video, chosen);
        let mut history = rtp::History::default();
        // The packets viewers asked for again, waiting their turn on the wire.
        let mut again = rtp::Resends::default();
        // Resends at most at the target's rate, as libwebrtc's limiter keeps them.
        let mut resend_limit = rtp::ResendLimit::default();
        // When a keyframe was last made for a viewer, which is how often one may
        // be made; see `keyframe_due`.
        let mut answered: Option<std::time::Instant> = None;
        let mut heartbeat = beats(connection.interval);
        let mut datagram = vec![0u8; 1500];
        // For RTCP sender reports: packets and payload bytes sent so far.
        let (mut packets, mut octets) = (0u32, 0u32);
        let mut reported = Instant::now() - SENDER_REPORTS;
        // For the log: whether frames went out encrypted, and what came back.
        let mut encrypted = None;
        let mut sent = Sent::default();
        let mut log = tokio::time::interval_at(Instant::now() + LOG_EVERY, LOG_EVERY);
        // The sound's RTP numbering and sender report counts, on the audio SSRC.
        let mut sound_sequence: u16 = rand::random();
        let (mut sound_packets, mut sound_octets) = (0u32, 0u32);
        let mut sound_reported = Instant::now() - SENDER_REPORTS;
        // The packets of the frame going out, each with when it's due, and its
        // RTP timestamp. They go out from their own branch, so receiver reports
        // are timed as they come, and the next frame waits until they're out.
        let mut pending: VecDeque<(Instant, Vec<u8>)> = VecDeque::new();
        let mut pending_timestamp = 0u32;
        // Each websocket of this connection: the first, and each one resumed.
        let dropped = loop {
            let up = std::time::Instant::now();
            let ended: Result<()> = async {
                loop {
                    tokio::select! {
                        frame = frames.recv(), if pending.is_empty() => {
                            let Some((frame, wanted, wanted_fps)) = frame else {
                                let _ = connection.ws.close(None).await;
                                return Ok(());
                            };
                            if (wanted, wanted_fps) != (size, fps) {
                                size = wanted;
                                fps = wanted_fps;
                                send_json(&mut connection.ws, 12, video_attributes(ssrc, video, rtx, size, fps)).await?;
                                if let Some(reason) = pacing.set_cap(max_bitrate(size.1).into(), std::time::Instant::now()) {
                                    retarget(&pacing, reason, None);
                                }
                            }
                            let now = std::time::Instant::now();
                            shared.target.store(
                                encoder_rate(pacing.target(), resend_limit.rate(now), pacing.sending(now)),
                                Ordering::Relaxed,
                            );
                            let encrypting = connection.dave.encrypting();
                            if encrypted != Some(encrypting) {
                                encrypted = Some(encrypting);
                                tracing::info!(
                                    end_to_end = encrypting,
                                    dave = connection.dave.status(),
                                    "sending stream frames"
                                );
                            }
                            // Frames encoded before the encoder followed Discord's choice.
                            if Some(frame.codec) != *lock(&shared.chosen) || withdrawn.contains(&frame.codec) {
                                continue;
                            }
                            packetizer.set_codec(frame.codec);
                            let Some(payload) = connection.dave.encrypt(frame.codec, &frame.data) else {
                                continue;
                            };
                            sent.frames += 1;
                            sent.keyframes += u32::from(frame.keyframe);
                            let packets_of_frame = packetizer.packets(&payload, frame.timestamp, frame.keyframe);
                            let bytes: usize = packets_of_frame.iter().map(Vec::len).sum();
                            let rate = pacing_rate(pacing.target(), bytes, fps);
                            pending.extend(schedule(Instant::now(), packets_of_frame, rate));
                            pending_timestamp = frame.timestamp;
                        }
                        _ = tokio::time::sleep_until(pending.front().map_or_else(Instant::now, |&(due, _)| due)), if !pending.is_empty() => {
                            let now = Instant::now();
                            // One clock read for the batch: a packet's age is a coarse
                            // thing beside the window the history keeps it for.
                            let sent_at = std::time::Instant::now();
                            while pending.front().is_some_and(|&(due, _)| due <= now)
                                && let Some((_, mut packet)) = pending.pop_front()
                            {
                                history.remember(&packet, sent_at);
                                let clear = rtp::rtp_clear_len(&packet).unwrap_or(packet.len());
                                let payload_len = packet.len() - clear;
                                connection.transport.seal(&mut packet, clear)?;
                                if !sent.send(&connection.udp, &packet).await? {
                                    continue;
                                }
                                packets = packets.wrapping_add(1);
                                octets = octets.wrapping_add(payload_len as u32);
                                shared.video_bytes.fetch_add(packet.len() as u64, Ordering::Relaxed);
                                shared.video_packets.fetch_add(1, Ordering::Relaxed);
                                pacing.sent(std::time::Instant::now(), packet.len());
                            }
                            if pending.is_empty() && reported.elapsed() >= SENDER_REPORTS {
                                reported = Instant::now();
                                let mut report = rtp::sender_report(
                                    video,
                                    std::time::SystemTime::now(),
                                    pending_timestamp,
                                    packets,
                                    octets,
                                );
                                let middle = rtp::sender_reports(&report).first().map(|&(_, middle)| middle);
                                connection.transport.seal(&mut report, rtp::RTCP_CLEAR)?;
                                if sent.send(&connection.udp, &report).await?
                                    && let Some(middle) = middle
                                {
                                    echoed[reports_sent % ECHOED] = (middle, std::time::Instant::now());
                                    reports_sent += 1;
                                }
                            }
                        }
                        _ = heartbeat.tick() => connection.heartbeat().await?,
                        _ = tokio::time::sleep_until(codec_deadline.unwrap_or_else(Instant::now)), if codec_deadline.is_some() => {
                            bail!("Discord did not select a replacement video codec after the encoder failed");
                        }
                        _ = shared.offers_changed.notified() => {
                            // Withdrawal only removes a prefix of the original offer.
                            let remaining = lock(&shared.offers).len();
                            let (next, offers) = offered.split_at(offered.len() - remaining);
                            if next.len() != withdrawn.len() {
                                withdrawn = next;
                                let waiting = lock(&shared.chosen).is_some_and(|codec| withdrawn.contains(&codec));
                                if waiting {
                                    pending.clear();
                                    codec_deadline = Some(Instant::now() + CODEC_SWITCH_TIMEOUT);
                                }
                                tracing::info!(?offers, ?withdrawn, "offering fewer codecs");
                                let update = send_json(&mut connection.ws, 14, json!({"codecs": send_codecs(offers, withdrawn)}));
                                if let Some(deadline) = codec_deadline {
                                    tokio::time::timeout_at(deadline, update).await.context("Timed out sending the replacement video codecs to Discord")??;
                                } else {
                                    update.await?;
                                }
                            }
                        }
                        message = receive(&mut connection.ws, &mut connection.seq) => {
                            // Not heartbeat acks, nor the keys in the ready message and
                            // session description.
                            if let Some((op, data)) = connection.handle(message?).await?
                                && !matches!(op, 2 | 4 | 6)
                            {
                                let mut text = data.to_string();
                                text.truncate(400);
                                tracing::debug!(op, data = %text, "the stream server said");
                                // Session update: a viewer can't decode the codec, or the
                                // one who couldn't left.
                                if op == 14
                                    && let Some(codec) = data["video_codec"].as_str().and_then(Codec::from_name)
                                {
                                    if lock(&shared.offers).contains(&codec) {
                                        codec_deadline = None;
                                        tracing::info!(?codec, "Discord switched the stream's codec");
                                        let mut chosen = lock(&shared.chosen);
                                        if *chosen != Some(codec) {
                                            pending.clear();
                                        }
                                        shared.keyframe.store(true, Ordering::Relaxed);
                                        *chosen = Some(codec);
                                    } else {
                                        tracing::warn!(?codec, "Discord asked for a codec Yapfast didn't offer");
                                    }
                                }
                                // Tell whoever connected about the video again, in case
                                // the server doesn't pass it on to late viewers.
                                if op == 11 {
                                    send_json(&mut connection.ws, 12, video_attributes(ssrc, video, rtx, size, fps)).await?;
                                    send_json(&mut connection.ws, 5, json!({"speaking": SOUNDSHARE, "delay": 0, "ssrc": ssrc})).await?;
                                }
                            }
                        }
                        Some(sound) = sounds.recv() => {
                            let Some(payload) = connection.dave.encrypt_opus(&sound.opus) else {
                                continue;
                            };
                            let mut packet =
                                rtp::opus_packet(ssrc, sound_sequence, sound.timestamp, sound_packets == 0, &payload);
                            sound_sequence = sound_sequence.wrapping_add(1);
                            let clear = rtp::rtp_clear_len(&packet).unwrap_or(packet.len());
                            connection.transport.seal(&mut packet, clear)?;
                            if !sent.send(&connection.udp, &packet).await? {
                                continue;
                            }
                            sound_packets = sound_packets.wrapping_add(1);
                            sound_octets = sound_octets.wrapping_add(payload.len() as u32);
                            sent.sounds += 1;
                            if sound_reported.elapsed() >= SENDER_REPORTS {
                                sound_reported = Instant::now();
                                let mut report = rtp::sender_report(
                                    ssrc,
                                    std::time::SystemTime::now(),
                                    sound.timestamp,
                                    sound_packets,
                                    sound_octets,
                                );
                                connection.transport.seal(&mut report, rtp::RTCP_CLEAR)?;
                                sent.send(&connection.udp, &report).await?;
                            }
                        }
                        received = connection.udp.recv(&mut datagram) => {
                            let packet = &mut datagram[..received?];
                            if !rtp::is_rtcp(packet) {
                                sent.rtp_back += 1;
                                continue;
                            }
                            let Some(rtcp) = connection.transport.open(packet, rtp::RTCP_CLEAR) else {
                                sent.unopened += 1;
                                continue;
                            };
                            if tracing::enabled!(tracing::Level::DEBUG) {
                                for (kind, said) in rtp::rtcp_kinds(rtcp) {
                                    *sent.rtcp.entry(kind.clone()).or_default() += 1;
                                    if !said.is_empty() {
                                        sent.said.insert(kind, said);
                                    }
                                }
                            }
                            if rtp::wants_keyframe(rtcp) {
                                sent.requests += 1;
                                shared.keyframe_requests.fetch_add(1, Ordering::Relaxed);
                                let now = std::time::Instant::now();
                                if keyframe_due(answered, now) {
                                    answered = Some(now);
                                    shared.keyframe.store(true, Ordering::Relaxed);
                                }
                            }
                            if let Some(estimate) = rtp::bandwidth_estimate(rtcp, video)
                                && let Some(reason) = pacing.set_estimate(estimate, std::time::Instant::now())
                            {
                                retarget(&pacing, reason, None);
                            }
                            if let Some(reception) = rtp::reception(rtcp, video) {
                                let now = std::time::Instant::now();
                                let trip = echoed
                                    .iter()
                                    .find(|&&(middle, _)| reception.last_report != 0 && middle == reception.last_report)
                                    .and_then(|&(_, sent)| rtp::round_trip(sent, now, reception.delay));
                                if let Some(trip) = trip {
                                    sent.round_trip_ms = Some(trip.as_millis() as u32);
                                }
                                if let Some(reason) = pacing.report(now, trip, &reception) {
                                    retarget(&pacing, reason, Some((trip, reception.fraction_lost)));
                                }
                            }
                            // Answered when their turn comes, a batch a turn: a NACK names
                            // up to 128 packets because a burst left the path's queue
                            // full, and one burst back would fill it again. A request
                            // repeated while its answer is still on its way is the same
                            // lost packet, not another.
                            let now = std::time::Instant::now();
                            let in_flight = pacing.in_flight();
                            for lost in rtp::nacked(rtcp, video).into_iter().take(RESENDS) {
                                if again.ask(lost, now, in_flight) {
                                    sent.asked += 1;
                                } else {
                                    sent.repeats += 1;
                                }
                            }
                        }
                        // The packets viewers asked for again, a batch a turn, between the
                        // loop's other arms like one of its own.
                        _ = tokio::time::sleep_until(again.due(std::time::Instant::now()).into()), if again.waiting() => {
                            let now = std::time::Instant::now();
                            for _ in 0..again.batch(pacing.target(), congestion::PACE, now) {
                                let Some(lost) = again.next(now) else {
                                    break;
                                };
                                let Some(original) = history.get(lost, now) else {
                                    sent.too_late += 1;
                                    continue;
                                };
                                // Its RTX copy is two bytes longer.
                                if !resend_limit.allows(original.len() + 2, pacing.target(), now) {
                                    again.unsent(lost);
                                    sent.limited += 1;
                                    continue;
                                }
                                let Some(mut packet) = packetizer.retransmit(original, rtx) else {
                                    sent.too_late += 1;
                                    continue;
                                };
                                let clear = rtp::rtp_clear_len(&packet).unwrap_or(packet.len());
                                connection.transport.seal(&mut packet, clear)?;
                                if !sent.send(&connection.udp, &packet).await? {
                                    break;
                                }
                                shared.video_bytes.fetch_add(packet.len() as u64, Ordering::Relaxed);
                                // A resend is the stream's traffic as much as a first
                                // send, so the rate the controller reads includes it.
                                pacing.sent(now, packet.len());
                                shared.resent.fetch_add(1, Ordering::Relaxed);
                                sent.resent += 1;
                            }
                            again.wrote(std::time::Instant::now());
                        }
                        _ = log.tick() => {
                            let target_kbps = pacing.target() / 1000;
                            let sending_kbps = pacing.sending(std::time::Instant::now()).map(|sending| sending / 1000);
                            let received_kbps = pacing.received().map(|received| received / 1000);
                            tracing::debug!(?sent, packets, octets, target_kbps, sending_kbps, received_kbps, "stream sent");
                            sent = Sent::default();
                        }
                    }
                }
            }
            .await;
            let error = match ended {
                Ok(()) => return Ok(()),
                Err(error) => error,
            };
            match resume(&mut connection, &identity, error, up, &mut attempts).await? {
                None => {
                    heartbeat = beats(connection.interval);
                    // Frames went missing while it was away.
                    shared.keyframe.store(true, Ordering::Relaxed);
                }
                Some(dropped) => break dropped,
            }
        };
        let offers = &offered[withdrawn.len()..];
        let codecs = send_codecs(offers, withdrawn);
        connection = reconnect(server, user, channel, codecs, &mut attempts, dropped).await?;
        // The new connection's Discord chooses from the codecs offered now.
        codec_deadline = None;
    }
}

/// Logs why the controller's target changed, with what the receiver report
/// that changed it said: the round trip it measured, and the packets lost out
/// of 256. The encoder gets it, less what resends take, with the next frame.
fn retarget(
    pacing: &Controller,
    reason: congestion::Reason,
    report: Option<(Option<Duration>, u8)>,
) {
    tracing::debug!(
        kbps = pacing.target() / 1000,
        %reason,
        round_trip_ms = report.and_then(|(trip, _)| trip).map(|trip| trip.as_millis() as u64),
        lowest_ms = pacing.baseline().map(|trip| trip.as_millis() as u64),
        lost = report.map(|(_, lost)| lost),
        "changing the stream's bitrate"
    );
}

/// What a streamer sent and heard back since it last logged.
#[derive(Debug, Default)]
struct Sent {
    send_buffer_drops: u32,
    frames: u32,
    keyframes: u32,
    /// Opus frames of the stream's sound.
    sounds: u32,
    /// RTCP by packet type and feedback format, as `type/format`.
    rtcp: std::collections::BTreeMap<String, u32>,
    /// What the last of each kind said.
    said: std::collections::BTreeMap<String, String>,
    /// Keyframe requests among them.
    requests: u32,
    /// Packets viewers asked for again, and the requests among them that
    /// named a packet whose copy was still on its way.
    asked: u32,
    repeats: u32,
    /// Packets resent when a viewer reported them lost, and those already
    /// gone from the history or too old to be worth sending.
    resent: u32,
    too_late: u32,
    /// Resends not made because they'd have passed the target's rate.
    limited: u32,
    /// RTCP that wouldn't decrypt.
    unopened: u32,
    /// RTP, which a streamer isn't sent.
    rtp_back: u32,
    /// The last round trip a receiver report measured.
    round_trip_ms: Option<u32>,
}

impl Sent {
    async fn send(&mut self, udp: &tokio::net::UdpSocket, packet: &[u8]) -> std::io::Result<bool> {
        self.record_send(udp.send(packet).await)
    }

    fn record_send(&mut self, result: std::io::Result<usize>) -> std::io::Result<bool> {
        match result {
            Ok(_) => Ok(true),
            // Winsock's WSAENOBUFS: treat a full local queue as packet loss.
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(10055) => {
                self.send_buffer_drops += 1;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

/// What the server said about the streamer's video.
#[derive(Default)]
struct Streamer {
    video: Option<u32>,
    rtx: Option<u32>,
    codec: Option<Codec>,
}

impl Streamer {
    fn learn(&mut self, op: u64, data: &Value) {
        match op {
            // Video: the server puts the RTX SSRC in the matching stream.
            12 => {
                let ssrc = |value: &Value| {
                    value
                        .as_u64()
                        .and_then(|ssrc| u32::try_from(ssrc).ok())
                        .filter(|&ssrc| ssrc != 0)
                };
                let Some(video) = ssrc(&data["video_ssrc"]) else {
                    return;
                };
                let stream = data["streams"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|stream| ssrc(&stream["ssrc"]) == Some(video));
                self.rtx = stream
                    .and_then(|stream| ssrc(&stream["rtx_ssrc"]))
                    .or_else(|| ssrc(&data["rtx_ssrc"]))
                    .or_else(|| self.rtx.filter(|_| self.video == Some(video)));
                self.video = Some(video);
            }
            // Session update: the codec may change.
            14 => {
                if let Some(codec) = data["video_codec"].as_str().and_then(Codec::from_name) {
                    self.codec = Some(codec);
                }
            }
            _ => {}
        }
    }

    /// The codec of a packet, by its payload type or, from the streamer's
    /// video SSRC, by what Discord chose.
    fn codec(&self, packet: &rtp::Packet<'_>) -> Option<Codec> {
        if Some(packet.ssrc) == self.rtx {
            return None;
        }
        Codec::from_payload_type(packet.payload_type).or_else(|| {
            (Some(packet.ssrc) == self.video)
                .then_some(self.codec)
                .flatten()
        })
    }
}

/// What a viewer's connection has received, logged while no picture
/// reaches the decoder so a stuck stream shows where it stops.
#[derive(Debug, Default)]
struct Received {
    packets: u64,
    rtcp: u64,
    unopened: u64,
    unparsed: u64,
    /// Packets of a payload type that isn't the streamer's video.
    other: u64,
    video: u64,
    frames: u64,
    unreadable: u64,
    decoded: u64,
    /// Opus frames of the stream's sound, and those that wouldn't decrypt.
    sounds: u64,
    unheard: u64,
    /// Packets on the RTX SSRC: resent video, and padding.
    resent: u64,
    padding: u64,
    /// Video packets that came out of order, those that came after they
    /// were asked for again, those that came too late or twice, and those
    /// never seen.
    reordered: u64,
    recovered: u64,
    late: u64,
    given_up: u64,
    /// Packets asked for again (NACK), and keyframes asked for (PLI).
    asked: u64,
    keyframe_requests: u64,
    /// Frames dropped because the decoder was behind.
    behind: u64,
    /// The picture's bytes, as RTP payloads.
    video_bytes: u64,
    /// Packets that carried a transport-wide sequence number (extension 5),
    /// and the feedback packets sent about them.
    numbered: u64,
    feedback: u64,
    /// The header extension ids packets carried, as bits.
    extensions: u16,
    payload_types: std::collections::BTreeSet<u8>,
    ssrcs: std::collections::BTreeSet<u32>,
}

impl Received {
    fn so_far(&self) -> ReceivedSoFar {
        ReceivedSoFar {
            video_packets: self.video,
            video_bytes: self.video_bytes,
            lost: self.given_up,
            repaired: self.recovered,
            keyframe_requests: self.keyframe_requests,
            unreadable: self.unreadable,
            behind: self.behind,
        }
    }
}

/// Whether a viewer sends transport-wide feedback: always, outside the tests
/// that measure one that doesn't.
fn transport_feedback(shared: &Shared) -> bool {
    #[cfg(test)]
    if shared.no_feedback.load(Ordering::Relaxed) {
        return false;
    }
    let _ = shared;
    true
}

/// One SSRC's video on its way to frames.
struct Video {
    reorder: rtp::Reorder,
    assembler: Assembler,
    /// Until the first whole frame, keep one possible earlier start.
    earlier: Option<rtp::Held>,
    started: bool,
    /// For receiver reports: the counts at the last one.
    reported: (u32, u32),
    orientation: Orientation,
}

impl Video {
    fn new(codec: Codec) -> Self {
        Self {
            reorder: rtp::Reorder::default(),
            assembler: Assembler::new(codec),
            earlier: None,
            started: false,
            reported: (0, 0),
            orientation: Orientation::default(),
        }
    }

    fn insert(
        &mut self,
        packet: rtp::Held,
        codec: Codec,
        resent: bool,
        now: std::time::Instant,
    ) -> rtp::Arrival {
        if resent && !self.reorder.can_repair(packet.sequence) {
            return rtp::Arrival::Late;
        }
        if !self.started {
            if packet.payload.is_empty() && self.reorder.counts().is_none() {
                return rtp::Arrival::Late;
            }
            // A stray first packet can put the entire stream behind the
            // delivery point. Two consecutive media packets before that
            // start confirm a new one. Keep the first fragment of the pair.
            if !packet.payload.is_empty() && self.reorder.before_start(packet.sequence) {
                let Some(first) = self
                    .earlier
                    .take()
                    .filter(|first| first.sequence.wrapping_add(1) == packet.sequence)
                else {
                    self.earlier = Some(packet);
                    return rtp::Arrival::Late;
                };
                *self = Self::new(codec);
                self.reorder.insert(first, now);
            }
        }
        if self.assembler.codec() != codec {
            self.assembler = Assembler::new(codec);
        }
        self.reorder.insert(packet, now)
    }

    fn push(&mut self, packet: &rtp::Packet<'_>) -> rtp::Pushed {
        // CVO normally rides on the last packet of a frame. Absence means
        // keep the previous orientation; an explicit zero resets it.
        if let Some(orientation) = packet.orientation {
            self.orientation = orientation;
        }
        let pushed = self.assembler.push(packet);
        if !self.started && pushed.frame.is_some() {
            self.started = true;
            self.earlier = None;
        }
        pushed
    }
}

async fn receive_stream(
    server: &StreamServer,
    user: u64,
    channel: u64,
    streamer_id: u64,
    shared: &Shared,
    // Where whole video frames and the sound's Opus frames go.
    (frames, sounds): (
        channel::SyncSender<ReceivedFrame>,
        channel::SyncSender<ReceivedSound>,
    ),
    mut stopped: oneshot::Receiver<()>,
) -> Result<()> {
    let identity = identity(server, user, channel);
    let codecs = receive_codecs(&lock(&shared.offers));
    let mut connection = open(server, user, channel, codecs.clone()).await?;
    let mut received = Received::default();
    // Frames handed to the decoder when the log last looked.
    let mut flowing = 0;
    // Recoveries close together; see `call_connection::RETRIES`.
    let mut attempts = 0;
    // Each connection: the first, and another when the stream's server
    // dropped one and couldn't resume it.
    loop {
        let mut streamer = Streamer {
            codec: connection.codec,
            ..Streamer::default()
        };
        for (op, data) in std::mem::take(&mut connection.early) {
            streamer.learn(op, &data);
        }
        // Media sink wants: the server forwards video at the quality a client
        // asks for, here everything at full quality.
        send_json(&mut connection.ws, 15, json!({"any": 100})).await?;
        *lock(&shared.link) = Link::Connected;

        let mut incoming: HashMap<u32, Video> = HashMap::new();
        let mut asked = Instant::now() - KEYFRAME_REQUESTS;
        let mut heartbeat = beats(connection.interval);
        let mut keyframes = tokio::time::interval(KEYFRAME_REQUESTS);
        // Gives up on missing packets and asks for them again even while
        // nothing arrives.
        let mut repairs = tokio::time::interval(Duration::from_millis(20));
        let mut reports = tokio::time::interval(Duration::from_secs(1));
        // Transport-wide feedback: when each numbered packet arrived, sent every
        // 100 ms as libwebrtc's receivers send it, about the SSRC of the last
        // numbered packet, as theirs name it.
        let mut arrivals = rtp::Arrivals::default();
        let mut numbered_ssrc = None;
        let mut feedbacks = tokio::time::interval(rtp::FEEDBACK_EVERY);
        // The streamer's last sender report, as its NTP time's middle and when
        // it came, which receiver reports echo for the round trip.
        let mut last_report: Option<(u32, std::time::Instant)> = None;
        let mut datagram = vec![0u8; 2048];
        let mut log = tokio::time::interval_at(Instant::now() + LOG_EVERY, LOG_EVERY);
        // Each websocket of this connection: the first, and each one resumed.
        let dropped = loop {
            let up = std::time::Instant::now();
            let ended: Result<()> = async {
                loop {
                    let mut lost = false;
                    tokio::select! {
                        _ = &mut stopped => {
                            let _ = connection.ws.close(None).await;
                            return Ok(());
                        }
                        _ = heartbeat.tick() => connection.heartbeat().await?,
                        message = receive(&mut connection.ws, &mut connection.seq) => {
                            if let Some((op, data)) = connection.handle(message?).await? {
                                if !matches!(op, 2 | 4 | 6) {
                                    let mut text = data.to_string();
                                    text.truncate(400);
                                    tracing::debug!(op, data = %text, "the stream server said");
                                }
                                streamer.learn(op, &data);
                            }
                        }
                        _ = keyframes.tick() => {}
                        _ = repairs.tick() => {}
                        _ = feedbacks.tick() => {
                            let Some(media) = numbered_ssrc else { continue };
                            if !transport_feedback(shared) {
                                continue;
                            }
                            for mut feedback in arrivals.feedback(connection.ssrc, media) {
                                connection.transport.seal(&mut feedback, rtp::RTCP_CLEAR)?;
                                connection.udp.send(&feedback).await?;
                                received.feedback += 1;
                            }
                        }
                        _ = reports.tick() => {
                            *lock(&shared.received) = received.so_far();
                            let Some(media) = streamer.video else { continue };
                            let Some(video) = incoming.get_mut(&media) else { continue };
                            let Some((highest, lost)) = video.reorder.counts() else { continue };
                            let (expected, missed) = (
                                highest.wrapping_sub(video.reported.0),
                                lost.saturating_sub(video.reported.1),
                            );
                            let fraction = (u64::from(missed) * 256 / u64::from(expected.max(1))).min(255) as u8;
                            video.reported = (highest, lost);
                            let (middle, delay) = last_report.map_or((0, 0), |(middle, heard)| {
                                (middle, (heard.elapsed().as_secs_f64() * 65536.0) as u32)
                            });
                            let mut report = rtp::receiver_report(connection.ssrc, media, (highest, lost, fraction), (middle, delay));
                            connection.transport.seal(&mut report, rtp::RTCP_CLEAR)?;
                            connection.udp.send(&report).await?;
                        }
                        _ = log.tick() => {
                            tracing::debug!(?received, "stream received");
                            if received.decoded == flowing {
                                tracing::info!(
                                    ?received,
                                    dave = connection.dave.status(),
                                    unreadable = connection.dave.unreadable.as_deref(),
                                    streamer_video = ?streamer.video,
                                    streamer_codec = ?streamer.codec,
                                    "no stream frames reached the decoder lately"
                                );
                            } else if flowing == 0 {
                                tracing::info!(frames = received.decoded, "stream frames are reaching the decoder");
                            }
                            flowing = received.decoded;
                        }
                        length = connection.udp.recv(&mut datagram) => {
                            let packet = &mut datagram[..length?];
                            let arrived = std::time::Instant::now();
                            received.packets += 1;
                            if rtp::is_rtcp(packet) {
                                received.rtcp += 1;
                                let rtcp = connection.transport.open(packet, rtp::RTCP_CLEAR).unwrap_or_default();
                                for (sender, middle) in rtp::sender_reports(rtcp) {
                                    if Some(sender) == streamer.video {
                                        last_report = Some((middle, std::time::Instant::now()));
                                    }
                                }
                                continue;
                            }
                            let Some(clear) = rtp::rtp_clear_len(packet) else {
                                received.unparsed += 1;
                                continue;
                            };
                            let Some(plain) = connection.transport.open(packet, clear) else {
                                received.unopened += 1;
                                continue;
                            };
                            // Every numbered packet counts for the path, whatever it carries.
                            received.extensions |= rtp::extension_ids(plain);
                            if let Some(sequence) = rtp::transport_sequence(plain) {
                                arrivals.arrived(sequence, arrived);
                                received.numbered += 1;
                                numbered_ssrc = plain.get(8..12).map(|ssrc| u32::from_be_bytes([ssrc[0], ssrc[1], ssrc[2], ssrc[3]]));
                            }
                            let Some(packet) = rtp::parse(plain) else {
                                received.unparsed += 1;
                                continue;
                            };
                            received.payload_types.insert(packet.payload_type);
                            if received.ssrcs.len() < 64 {
                                received.ssrcs.insert(packet.ssrc);
                            }
                            if packet.payload_type == rtp::OPUS {
                                received.sounds += 1;
                                match connection.dave.decrypt_opus(streamer_id, packet.payload) {
                                    // A full queue drops sound the player can't keep up with.
                                    Some(opus) => drop(sounds.try_send(ReceivedSound {
                                        opus: opus.into_owned(),
                                        sequence: packet.sequence,
                                        timestamp: packet.timestamp,
                                        ssrc: packet.ssrc,
                                        arrived: std::time::Instant::now(),
                                    })),
                                    None => received.unheard += 1,
                                }
                                continue;
                            }
                            let held = if streamer.rtx.is_some() && Some(packet.ssrc) == streamer.rtx {
                                received.resent += 1;
                                match streamer.video.and_then(|video| rtp::Held::unwrap_rtx(&packet, video)) {
                                    Some(held) => held,
                                    None => {
                                        received.padding += 1;
                                        continue;
                                    }
                                }
                            } else {
                                rtp::Held::new(&packet)
                            };
                            let Some(codec) = streamer.codec(&held.packet()) else {
                                received.other += 1;
                                continue;
                            };
                            received.video += 1;
                            received.video_bytes += packet.payload.len() as u64;
                            streamer.video.get_or_insert(held.ssrc);
                            // Packets can name any SSRC: past a few, a new one isn't
                            // given buffers of its own.
                            if incoming.len() >= MAX_SSRCS && !incoming.contains_key(&held.ssrc) {
                                received.other += 1;
                                continue;
                            }
                            let video = incoming.entry(held.ssrc).or_insert_with(|| Video::new(codec));
                            let resent = Some(packet.ssrc) == streamer.rtx;
                            match video.insert(held, codec, resent, std::time::Instant::now()) {
                                rtp::Arrival::New if !resent => {}
                                rtp::Arrival::New | rtp::Arrival::Recovered if resent => received.recovered += 1,
                                rtp::Arrival::New | rtp::Arrival::Recovered => received.reordered += 1,
                                rtp::Arrival::Late => received.late += 1,
                            }
                        }
                    }
                    let now = std::time::Instant::now();
                    for (&ssrc, video) in &mut incoming {
                        let codec = video.assembler.codec();
                        let (ready, skipped) = video.reorder.ready(now);
                        received.given_up += skipped;
                        for held in ready {
                            let pushed = video.push(&held.packet());
                            lost |= pushed.lost;
                            let Some(frame) = pushed.frame else { continue };
                            received.frames += 1;
                            let Some(data) = connection.dave.decrypt(streamer_id, frame.data) else {
                                received.unreadable += 1;
                                continue;
                            };
                            received.decoded += 1;
                            let frame = ReceivedFrame {
                                codec,
                                data,
                                keyframe: frame.keyframe,
                                orientation: video.orientation,
                            };
                            if let Err(channel::TrySendError::Full(_)) = frames.try_send(frame) {
                                // The decoder is behind; the frames after this one
                                // need it, so wait for a keyframe.
                                received.behind += 1;
                                video.assembler.wait_for_keyframe();
                                lost = true;
                            }
                        }
                        let missing = video.reorder.to_ask(now);
                        if !missing.is_empty() {
                            received.asked += missing.len() as u64;
                            let mut request = rtp::nack(connection.ssrc, ssrc, &missing);
                            connection.transport.seal(&mut request, rtp::RTCP_CLEAR)?;
                            connection.udp.send(&request).await?;
                        }
                    }
                    // Ask for a keyframe after a loss, or when the decoder asked.
                    if (lost || shared.keyframe.load(Ordering::Relaxed))
                        && asked.elapsed() >= KEYFRAME_REQUESTS
                        && let Some(media) = streamer.video
                    {
                        shared.keyframe.store(false, Ordering::Relaxed);
                        asked = Instant::now();
                        received.keyframe_requests += 1;
                        let mut request = rtp::picture_loss(connection.ssrc, media);
                        connection.transport.seal(&mut request, rtp::RTCP_CLEAR)?;
                        connection.udp.send(&request).await?;
                    }
                }
            }
            .await;
            let error = match ended {
                Ok(()) => return Ok(()),
                Err(error) => error,
            };
            let resumed = tokio::select! {
                _ = &mut stopped => return Ok(()),
                resumed = resume(&mut connection, &identity, error, up, &mut attempts) => resumed?,
            };
            match resumed {
                None => {
                    heartbeat = beats(connection.interval);
                    // Ask for a keyframe, as packets went missing while it was away.
                    shared.keyframe.store(true, Ordering::Relaxed);
                }
                Some(dropped) => break dropped,
            }
        };
        connection = tokio::select! {
            _ = &mut stopped => return Ok(()),
            again = reconnect(server, user, channel, codecs.clone(), &mut attempts, dropped) => again?,
        };
        // The new connection's first frame to decode is a keyframe.
        shared.keyframe.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
#[path = "stream_loss_tests.rs"]
mod loss_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h265_failure_falls_back_to_h264_even_when_av1_was_offered() {
        let size = (320, 180);
        let shared = Shared::new(size);
        let (frames, _) = mpsc::channel(1);
        let (sounds, _) = mpsc::channel(1);
        let sender = StreamSender {
            frames,
            initial: (size, 30),
            sounds,
            shared,
        };
        *lock(&sender.shared.offers) = vec![Codec::Av1, Codec::H265, Codec::H264];
        *lock(&sender.shared.chosen) = Some(Codec::H265);

        sender.withdraw(Codec::H265);

        assert_eq!(lock(&sender.shared.offers).as_slice(), &[Codec::H264]);
        assert_eq!(sender.codec(), None);
        *lock(&sender.shared.chosen) = Some(Codec::H264);
        assert_eq!(sender.codec(), Some(Codec::H264));
    }

    #[cfg(windows)]
    #[test]
    fn windows_send_buffer_exhaustion_is_a_packet_drop() {
        let mut sent = Sent::default();
        assert!(
            !sent
                .record_send(Err(std::io::Error::from_raw_os_error(10055)))
                .unwrap()
        );
        assert!(sent.record_send(Ok(1200)).unwrap());
        assert_eq!(sent.send_buffer_drops, 1);
        let error = sent
            .record_send(Err(std::io::Error::from_raw_os_error(10051)))
            .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(10051));
    }

    #[test]
    fn stream_start_recovers_the_first_keyframe_after_a_stray_packet() {
        let now = std::time::Instant::now();
        let packet = |sequence, marker, payload: &[u8]| rtp::Held {
            payload_type: rtp::H265,
            marker,
            sequence,
            timestamp: 3000,
            ssrc: 7,
            payload: payload.to_vec(),
            orientation: None,
        };
        for first in [20_000u16, u16::MAX] {
            let mut video = Video::new(Codec::H265);
            let mut feed = |packet| {
                video.insert(packet, Codec::H265, false, now);
                let (ready, skipped) = video.reorder.ready(now);
                assert_eq!(skipped, 0);
                assert!(video.reorder.to_ask(now).is_empty());
                ready
                    .into_iter()
                    .find_map(|held| video.push(&held.packet()).frame)
            };
            // A stray first packet puts real media thousands of packets behind.
            assert!(feed(packet(30_000, false, &[2, 1, 0])).is_none());
            // Keep both fragments of the first real keyframe, even across wrap.
            let start = |seq| packet(seq, false, &[98, 1, 0x80 | 19, 7]);
            let end = |seq| packet(seq, true, &[98, 1, 0x40 | 19, 8]);
            assert!(feed(start(first)).is_none());
            let frame = feed(end(first.wrapping_add(1))).unwrap();
            assert_eq!(frame.data, [0, 0, 0, 1, 38, 1, 7, 8]);
            // A late pair cannot rewind a stream already playing.
            assert!(feed(start(first - 100)).is_none());
            assert!(feed(end(first - 99)).is_none());
            assert_eq!(video.reorder.counts(), Some((u32::from(first) + 1, 0)));
        }
    }

    #[test]
    fn stream_start_ignores_padding_and_unsolicited_retransmissions() {
        let now = std::time::Instant::now();
        let mut video = Video::new(Codec::Av1);
        let mut packet = rtp::Held {
            payload_type: rtp::AV1,
            marker: false,
            sequence: 30_000,
            timestamp: 0,
            ssrc: 7,
            payload: vec![],
            orientation: None,
        };
        video.insert(packet.clone(), Codec::Av1, false, now);
        packet.payload.push(1);
        video.insert(packet.clone(), Codec::Av1, true, now);
        assert_eq!(video.reorder.counts(), None);
        for sequence in [10, 12] {
            packet.sequence = sequence;
            video.insert(packet.clone(), Codec::Av1, false, now);
        }
        assert_eq!(video.reorder.to_ask(now), [11]);
        packet.sequence = 11;
        assert_eq!(
            video.insert(packet, Codec::Av1, true, now),
            rtp::Arrival::Recovered
        );
        assert_eq!(video.reorder.ready(now).0.len(), 3);
    }

    #[test]
    fn mobile_stream_orientation_changes_and_returns_upright() {
        let mut video = Video::new(Codec::H264);
        let mut packetizer = Packetizer::new(7, Codec::H264);
        let mut data = vec![0, 0, 0, 1, 0x65];
        data.resize(3000, 1); // Several RTP packets per frame.
        for (timestamp, update, expected) in [
            (0, Some(1), 1),
            (3000, None, 1),
            (6000, Some(3), 3),
            (9000, Some(0), 0),
            (12000, None, 0),
        ] {
            let packets = packetizer.packets(&data, timestamp, true);
            assert!(packets.len() > 1);
            for (index, bytes) in packets.iter().enumerate() {
                let mut packet = rtp::parse(bytes).unwrap();
                if index == packets.len() - 1 {
                    packet.orientation = update.map(Orientation::from_cvo);
                }
                let pushed = video.push(&packet);
                if index == packets.len() - 1 {
                    assert!(pushed.frame.is_some());
                    assert_eq!(video.orientation.turns, expected);
                } else {
                    assert!(pushed.frame.is_none());
                }
            }
        }
        assert_eq!(Video::new(Codec::H264).orientation, Orientation::default());
    }

    #[test]
    fn the_encoder_gets_what_resends_leave() {
        assert_eq!(encoder_rate(4_000_000, 0, Some(4_000_000)), 4_000_000);
        assert_eq!(
            encoder_rate(4_000_000, 1_000_000, Some(4_000_000)),
            3_000_000
        );
        assert_eq!(
            encoder_rate(4_000_000, 3_000_000, Some(4_000_000)),
            2_000_000,
            "half at most"
        );
        assert_eq!(encoder_rate(4_000_000, 1_000_000, None), 4_000_000);
    }

    #[test]
    fn paces_frames_by_the_target() {
        // A 40 kB frame at 4 Mbit/s goes out at 10 Mbit/s, in 32 ms.
        assert_eq!(pacing_rate(4_000_000, 40_000, 30), 10_000_000);
        // A 200 kB keyframe goes out within two frames, 67 ms at 30 fps,
        // not 160 ms at 2.5 times the target.
        assert_eq!(pacing_rate(4_000_000, 200_000, 30), 24_000_000);
        assert_eq!(pacing_rate(4_000_000, 200_000, 60), 48_000_000);
    }

    #[test]
    fn schedules_a_frame_past_its_burst() {
        let started = Instant::now();
        // Ten packets of 1000 bytes at 8 Mbit/s: a millisecond each past
        // the first eight, which go at once.
        let due: Vec<_> = schedule(started, vec![vec![0; 1000]; 10], 8_000_000)
            .map(|(due, _)| due - started)
            .collect();
        assert_eq!(due[..BURST], [Duration::ZERO; BURST]);
        assert_eq!(
            due[BURST..],
            [Duration::from_millis(8), Duration::from_millis(9)]
        );
    }

    #[test]
    fn learns_the_streamers_video() {
        let mut streamer = Streamer::default();
        streamer.learn(
            12,
            &json!({"user_id": "2", "audio_ssrc": 10, "video_ssrc": 11, "rtx_ssrc": 12}),
        );
        streamer.learn(14, &json!({"video_codec": "H264"}));
        let packet = |ssrc: u32, payload_type: u8| rtp::Packet {
            payload_type,
            marker: false,
            sequence: 0,
            timestamp: 0,
            ssrc,
            payload: &[],
            orientation: None,
        };
        assert_eq!(
            streamer.codec(&packet(11, rtp::VP8)),
            Some(Codec::Vp8),
            "by payload type"
        );
        assert_eq!(
            streamer.codec(&packet(11, 96)),
            Some(Codec::H264),
            "by Discord's choice"
        );
        assert_eq!(
            streamer.codec(&packet(12, rtp::VP8)),
            None,
            "retransmissions aren't frames"
        );
        assert_eq!(streamer.codec(&packet(30, 96)), None);
    }

    #[test]
    fn routes_hevc_retransmissions_from_the_matching_stream() {
        let mut streamer = Streamer::default();
        streamer.learn(
            12,
            &json!({
                "video_ssrc": 626714,
                "streams": [
                    {"ssrc": 626712, "rtx_ssrc": 626716},
                    {"ssrc": 626714, "rtx_ssrc": 626715}
                ]
            }),
        );
        let packet = rtp::Packet {
            payload_type: rtp::H265_RTX,
            marker: true,
            sequence: 90,
            timestamp: 3000,
            ssrc: 626715,
            payload: &[0, 42, 0x26, 1, 9],
            orientation: None,
        };
        assert_eq!(streamer.rtx, Some(packet.ssrc));
        let repaired = rtp::Held::unwrap_rtx(&packet, streamer.video.unwrap()).unwrap();
        assert_eq!(repaired.ssrc, 626714);
        assert_eq!(repaired.sequence, 42);
        assert_eq!(streamer.codec(&repaired.packet()), Some(Codec::H265));

        streamer.learn(12, &json!({"video_ssrc": 626714}));
        assert_eq!(streamer.rtx, Some(626715));
        streamer.learn(12, &json!({"video_ssrc": 626720}));
        assert_eq!(streamer.rtx, None);
    }

    #[test]
    fn answers_one_request_for_a_keyframe_a_half_second() {
        // Viewers who lost the same packet ask together, and a rate cut loses
        // what it sends, so requests come in runs. One keyframe a half second
        // answers them, the first at once: a run of keyframes at a cut's rate
        // would be lost in its turn, which asks for another.
        let start = std::time::Instant::now();
        let mut answered = None;
        let mut made = vec![];
        for at in [0u64, 1, 499, 500, 900, 1000, 1499, 1500] {
            let now = start + Duration::from_millis(at);
            if keyframe_due(answered, now) {
                answered = Some(now);
                made.push(at);
            }
        }
        assert_eq!(
            made,
            [0, 500, 1000, 1500],
            "one a half second, the first at once"
        );
        // A request a half second after the one before it is answered, so a
        // stream keeps up with a viewer asking as often as it may.
        let asked = start + Duration::from_millis(2000);
        assert!(keyframe_due(Some(asked), asked + KEYFRAME_REQUESTS));
        assert!(!keyframe_due(
            Some(asked),
            asked + KEYFRAME_REQUESTS - Duration::from_millis(1)
        ));
    }
}
