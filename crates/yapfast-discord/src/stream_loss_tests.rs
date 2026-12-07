//! A Go Live stream across a lossy path, end to end: a fake stream server
//! does the voice handshake with a real [`StreamSender`] and a real
//! [`StreamReceiver`], then relays their UDP both ways as Discord's stream
//! server does, dropping packets in bursts and delaying them. The sender is
//! fed frames shaped like x264's (a keyframe when asked and every 3 s), and
//! what the viewer gets is checked as a decoder would take it: byte for byte,
//! and every frame that isn't a keyframe following the one before it.

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    net::{TcpListener, UdpSocket},
    sync::mpsc,
};
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::stream::StreamServer;

/// Loss in bursts (Gilbert-Elliott): a run of packets lost in a row, on
/// average `burst` long, and `average` of all packets lost.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Loss {
    pub average: f64,
    pub burst: f64,
    /// A policer on the path: bit/s, and the bytes it lets through at once.
    pub policer: Option<(u64, u64)>,
}

/// One direction of the path: its loss, delay, and the state of its bursts.
struct Path {
    loss: Loss,
    delay: Duration,
    losing: bool,
    seed: u64,
    sent: u64,
    dropped: u64,
    /// The policer's bytes to spend, as of `filled`.
    tokens: f64,
    filled: Instant,
}

impl Path {
    fn new(loss: Loss, delay: Duration, seed: u64) -> Self {
        Self {
            loss,
            delay,
            losing: false,
            seed: seed | 1,
            sent: 0,
            dropped: 0,
            tokens: loss.policer.map_or(0.0, |(_, bucket)| bucket as f64),
            filled: Instant::now(),
        }
    }

    /// xorshift64*: the same losses for the same seed, run after run.
    fn uniform(&mut self) -> f64 {
        self.seed ^= self.seed >> 12;
        self.seed ^= self.seed << 25;
        self.seed ^= self.seed >> 27;
        (self.seed.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Whether the next packet is lost.
    fn drops(&mut self, length: usize) -> bool {
        let Loss {
            average,
            burst,
            policer,
        } = self.loss;
        if let Some((rate, bucket)) = policer {
            let now = Instant::now();
            self.tokens = (self.tokens + (now - self.filled).as_secs_f64() * rate as f64 / 8.0)
                .min(bucket as f64);
            self.filled = now;
            let over = self.tokens < length as f64;
            if !over {
                self.tokens -= length as f64;
            }
            self.sent += 1;
            self.dropped += u64::from(over);
            if over {
                return true;
            }
            self.sent -= 1;
        }
        if average > 0.0 {
            let into = average / (burst * (1.0 - average));
            let out = 1.0 / burst;
            let roll = self.uniform();
            self.losing = if self.losing {
                roll >= out
            } else {
                roll < into
            };
        }
        self.sent += 1;
        self.dropped += u64::from(self.losing);
        self.losing
    }
}

/// Packets on their way down a path, sent from `from` once their delay is
/// over, in the order they came.
fn delay_line(from: Arc<UdpSocket>) -> mpsc::UnboundedSender<(Instant, Vec<u8>, SocketAddr)> {
    let (line, mut waiting) = mpsc::unbounded_channel::<(Instant, Vec<u8>, SocketAddr)>();
    tokio::spawn(async move {
        while let Some((due, packet, to)) = waiting.recv().await {
            tokio::time::sleep_until(due.into()).await;
            let _ = from.send_to(&packet, to).await;
        }
    });
    line
}

/// Answers an address discovery request from `from`, as Discord's server does.
fn discovery_answer(request: &[u8], from: SocketAddr) -> Option<[u8; 74]> {
    if request.len() != 74 || request[..2] != [0, 1] {
        return None;
    }
    let mut answer = [0u8; 74];
    answer[..2].copy_from_slice(&2u16.to_be_bytes());
    answer[2..4].copy_from_slice(&70u16.to_be_bytes());
    answer[4..8].copy_from_slice(&request[4..8]);
    let ip = from.ip().to_string();
    answer[8..8 + ip.len()].copy_from_slice(ip.as_bytes());
    answer[72..].copy_from_slice(&from.port().to_be_bytes());
    Some(answer)
}

const MODE: &str = "aead_aes256_gcm_rtpsize";
const STREAMER: u64 = 6;
const STREAMER_SSRC: u32 = 10;
const VIEWER_SSRC: u32 = 20;

/// The voice gateway's side of one connection: hello and ready, then the
/// session with `key` once the client selected its protocol, then what
/// `then` sends, and heartbeat acks until the test ends.
async fn gateway(
    listener: TcpListener,
    udp_port: u16,
    (ssrc, rtx): (u32, u32),
    key: [u8; 32],
    then: Vec<(u8, Value)>,
    heard: Arc<Mutex<Vec<(u64, Value)>>>,
) {
    let (tcp, _) = listener.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
    let send = |op: u8, data: Value| Message::text(json!({"op": op, "d": data}).to_string());
    let mut seq = 0u64;
    while let Some(Ok(message)) = ws.next().await {
        let Message::Text(text) = message else {
            continue;
        };
        let value: Value = serde_json::from_str(&text).unwrap();
        if let Some(op) = value["op"].as_u64().filter(|&op| op >= 5) {
            lock(&heard).push((op, value["d"].clone()));
        }
        match value["op"].as_u64() {
            Some(0) => {
                ws.send(send(8, json!({"heartbeat_interval": 41_250.0})))
                    .await
                    .unwrap();
                ws.send(send(
                    2,
                    json!({
                        "ssrc": ssrc, "ip": "127.0.0.1", "port": udp_port, "modes": [MODE],
                        "streams": [{"ssrc": ssrc + 1, "rtx_ssrc": rtx, "rid": "100"}],
                    }),
                ))
                .await
                .unwrap();
            }
            Some(1) => {
                ws.send(send(
                    4,
                    json!({"mode": MODE, "secret_key": key, "dave_protocol_version": 0, "video_codec": "H264"}),
                ))
                .await
                .unwrap();
                for (op, data) in &then {
                    seq += 1;
                    let mut message = json!({"op": op, "d": data});
                    message["seq"] = seq.into();
                    ws.send(Message::text(message.to_string())).await.unwrap();
                }
            }
            Some(3) => {
                ws.send(send(6, json!({"t": value["d"]["t"]})))
                    .await
                    .unwrap();
            }
            _ => {}
        }
    }
}

/// What the path did, both ways, and what the fake server made of the
/// viewer's transport-wide feedback.
#[derive(Debug, Default)]
pub(crate) struct PathCounts {
    pub down: (u64, u64),
    pub up: (u64, u64),
    /// Feedback packets from the viewer, and the bandwidth estimates (REMB)
    /// sent to the streamer, with the lowest of them.
    pub feedback: u64,
    pub estimates: u64,
    pub lowest_estimate: Option<u64>,
}

/// The fake server's leg to the viewer, as an SFU measures one from the
/// viewer's transport-wide feedback: what it sent, by the number it gave each
/// packet, and its estimate of what the leg carries.
///
/// The estimate is a small version of libwebrtc's send-side estimator
/// (GoogCC), which an SFU running libwebrtc's transport code has: on loss over
/// 10% or a queue building (one-way delay 60 ms over the lowest), 85% of what
/// the viewer said it received over the last half second; otherwise, with
/// under 2% lost and no queue, up 8% a second, to at most 1.5 times what was
/// received. The server sends it to the streamer as a REMB, the only way a
/// server that forwards one layer can slow a stream down for a viewer.
struct Downlink {
    origin: Instant,
    next: u16,
    /// By number, modulo its size: the number, when it went out, its size,
    /// and what feedback said of it so far: nothing (0), lost (1), arrived (2).
    sent: Vec<Option<(u16, Instant, usize, u8)>>,
    /// Arrivals reported over the last half second, on the viewer's clock, with
    /// their bytes; and the statuses reported, by when the feedback came.
    acked: std::collections::VecDeque<(i64, usize)>,
    statuses: std::collections::VecDeque<(Instant, bool)>,
    /// The one-way delays (viewer's arrival clock less the send clock) of the
    /// last 10 s, by when they were measured.
    offsets: std::collections::VecDeque<(Instant, i64)>,
    estimate: Option<u64>,
    held_until: Option<Instant>,
    updated: Instant,
}

const SENT_SLOTS: usize = 8192;

impl Downlink {
    fn new() -> Self {
        Self {
            origin: Instant::now(),
            next: 1,
            sent: vec![None; SENT_SLOTS],
            acked: Default::default(),
            statuses: Default::default(),
            offsets: Default::default(),
            estimate: None,
            held_until: None,
            updated: Instant::now(),
        }
    }

    /// Numbers a packet going out to the viewer, `bytes` long.
    fn number(&mut self, bytes: usize) -> u16 {
        let sequence = self.next;
        self.next = self.next.wrapping_add(1);
        self.sent[usize::from(sequence) % SENT_SLOTS] = Some((sequence, Instant::now(), bytes, 0));
        sequence
    }

    /// Takes one feedback packet from the viewer.
    fn feedback(&mut self, feedback: &rtp::Feedback, now: Instant) {
        let mut offsets = vec![];
        for &(sequence, arrival) in &feedback.packets {
            let Some((number, sent_at, bytes, reported)) =
                &mut self.sent[usize::from(sequence) % SENT_SLOTS]
            else {
                continue;
            };
            if *number != sequence {
                continue;
            }
            match arrival {
                Some(arrival) if *reported != 2 => {
                    *reported = 2;
                    self.acked.push_back((arrival, *bytes));
                    self.statuses.push_back((now, true));
                    let sent = sent_at.duration_since(self.origin).as_micros() as i64;
                    offsets.push(arrival - sent);
                }
                None if *reported == 0 => {
                    *reported = 1;
                    self.statuses.push_back((now, false));
                }
                _ => {}
            }
        }
        while self
            .statuses
            .front()
            .is_some_and(|&(at, _)| now - at > Duration::from_millis(500))
        {
            self.statuses.pop_front();
        }
        if let Some(&(newest, _)) = self.acked.back() {
            while self
                .acked
                .front()
                .is_some_and(|&(at, _)| newest - at > 500_000)
            {
                self.acked.pop_front();
            }
        }
        if let Some(average) = offsets
            .iter()
            .sum::<i64>()
            .checked_div(offsets.len() as i64)
        {
            self.offsets.push_back((now, average));
        }
        while self
            .offsets
            .front()
            .is_some_and(|&(at, _)| now - at > Duration::from_secs(10))
        {
            self.offsets.pop_front();
        }
        self.update(now);
    }

    /// What the viewer received over the last half second, in bit/s.
    fn received(&self) -> Option<u64> {
        let (first, last) = (self.acked.front()?.0, self.acked.back()?.0);
        let span = (last - first).max(0) as u64;
        (span >= 200_000).then(|| {
            self.acked
                .iter()
                .map(|&(_, bytes)| bytes as u64)
                .sum::<u64>()
                * 8
                * 1_000_000
                / span
        })
    }

    fn update(&mut self, now: Instant) {
        let elapsed = (now - self.updated).as_secs_f64();
        self.updated = now;
        let lost = self
            .statuses
            .iter()
            .filter(|&&(_, arrived)| !arrived)
            .count();
        let loss = lost as f64 / self.statuses.len().max(1) as f64;
        let lowest = self.offsets.iter().map(|&(_, offset)| offset).min();
        let queue = self
            .offsets
            .back()
            .zip(lowest)
            .map_or(0, |(&(_, offset), lowest)| offset - lowest);
        let received = self.received();
        let held = self.held_until.is_some_and(|until| now < until);
        if (loss > 0.10 || queue > 60_000) && !held {
            if let Some(received) = received {
                let lower = received * 85 / 100;
                self.estimate = Some(
                    self.estimate
                        .map_or(lower, |estimate| estimate.min(lower))
                        .max(100_000),
                );
                self.held_until = Some(now + Duration::from_millis(300));
            }
        } else if loss < 0.02
            && queue < 25_000
            && !held
            && let (Some(estimate), Some(received)) = (self.estimate, received)
        {
            let ceiling = received * 3 / 2 + 10_000;
            let higher = (estimate as f64 * (1.0 + 0.08 * elapsed)) as u64;
            self.estimate = Some(higher.min(ceiling.max(estimate)));
        }
    }
}

/// A REMB (RTCP 206/15) from `sender`: `bitrate` bit/s for `ssrcs`.
fn remb(sender: u32, bitrate: u64, ssrcs: &[u32]) -> Vec<u8> {
    let mut exponent = 0u32;
    while bitrate >> exponent > 0x3_ffff {
        exponent += 1;
    }
    let mantissa = (bitrate >> exponent) as u32;
    let mut packet = vec![0x8f, 206];
    packet.extend_from_slice(&(4 + ssrcs.len() as u16).to_be_bytes());
    packet.extend_from_slice(&sender.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(b"REMB");
    packet.push(ssrcs.len() as u8);
    packet.extend_from_slice(&((exponent << 18 | mantissa) & 0x00ff_ffff).to_be_bytes()[1..]);
    for ssrc in ssrcs {
        packet.extend_from_slice(&ssrc.to_be_bytes());
    }
    packet
}

/// The fake server's own SSRC, which its REMB comes from.
const SERVER_SSRC: u32 = 1;

/// How op 12 names the streamer's RTX SSRC to the viewer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NamesRtx {
    /// As Discord does: in the stream's entry in `streams`, not at the top
    /// (docs.discord.food, Example Video (Receive)).
    #[default]
    InStreams,
    /// Not at all.
    Unnamed,
}

/// What the fake stream server does besides relaying.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ServerDoes {
    pub names_rtx: NamesRtx,
    /// How far past the video's SSRC the streamer's RTX SSRC is: 1 as
    /// Discord assigns them, more to tell a guess from what was learnt.
    pub rtx_after_video: u32,
    /// From and to when, from the start, the server holds the streamer's
    /// packets back from the viewer, passing one in so many (none at
    /// `u64::MAX`): what a viewer's log of bug 3 showed (a video packet every
    /// few seconds, the numbers in between never sent).
    pub holds_back: Option<(Duration, Duration, u64)>,
    /// Padding of its own on the RTX SSRC ten times a second: empty in
    /// payload types 96 and the RTX type, and bytes in 96, which repair
    /// nothing.
    pub pads: bool,
}

impl ServerDoes {
    fn rtx(&self) -> u32 {
        STREAMER_SSRC + 1 + self.rtx_after_video.max(1)
    }
}

/// A fake stream server with one streamer and one viewer: the servers to
/// give each, and what its path dropped.
///
/// Down, it does what an SFU does with the streamer's packets: opens each,
/// numbers it on its own leg to the viewer (extension 5), seals it again and
/// sends it down the path. Up, it keeps the viewer's transport-wide feedback
/// for its estimate of that leg, and passes the rest of the viewer's RTCP on
/// to the streamer. On a policed path it sends the streamer a REMB of its
/// estimate every 250 ms once it has one. A path that loses packets at random
/// isn't a slow one, and whether Discord's server lowers a stream for random
/// loss, as libwebrtc's older loss-based estimate does, isn't known, so there
/// it estimates and doesn't send.
async fn fake_server(
    loss: Loss,
    delay: Duration,
    seed: u64,
    does: ServerDoes,
    heard: Arc<Mutex<Vec<(u64, Value)>>>,
) -> (StreamServer, StreamServer, Arc<Mutex<PathCounts>>) {
    let key: [u8; 32] = std::array::from_fn(|index| index as u8 * 7 + 1);
    let sender_udp = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let viewer_udp = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let sender_ws = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let viewer_ws = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = |listener: &TcpListener| StreamServer {
        stream_key: format!("call:5:{STREAMER}"),
        user_id: "1".into(),
        session_id: "session".into(),
        rtc_server_id: "100".into(),
        token: "token".into(),
        endpoint: format!("ws://{}", listener.local_addr().unwrap()),
    };
    let (sending, watching) = (server(&sender_ws), server(&viewer_ws));
    let rtx = does.rtx();
    tokio::spawn(gateway(
        sender_ws,
        sender_udp.local_addr().unwrap().port(),
        (STREAMER_SSRC, rtx),
        key,
        vec![],
        Arc::default(),
    ));
    let mut stream = json!({
        "ssrc": STREAMER_SSRC + 1, "rid": "100", "quality": 100, "active": true,
        "max_resolution": {"width": 0, "type": "source", "height": 0}, "max_framerate": 60,
    });
    if does.names_rtx == NamesRtx::InStreams {
        stream["rtx_ssrc"] = rtx.into();
    }
    let video = json!({
        "user_id": STREAMER.to_string(), "audio_ssrc": STREAMER_SSRC,
        "video_ssrc": STREAMER_SSRC + 1, "streams": [stream],
    });
    tokio::spawn(gateway(
        viewer_ws,
        viewer_udp.local_addr().unwrap().port(),
        (VIEWER_SSRC, VIEWER_SSRC + 2),
        key,
        vec![(12, video)],
        heard,
    ));
    let started = Instant::now();

    let counts = Arc::new(Mutex::new(PathCounts::default()));
    let clients: Arc<Mutex<(Option<SocketAddr>, Option<SocketAddr>)>> = Arc::default();
    let downlink = Arc::new(Mutex::new(Downlink::new()));
    let transport = || Arc::new(Mutex::new(rtp::Transport::new(MODE, &key).unwrap()));
    let (to_viewer, to_sender) = (transport(), transport());
    let sender_line = delay_line(sender_udp.clone());
    let estimates = loss.policer.is_some();
    // Down: the streamer's packets to the viewer, sent from the viewer's
    // server socket. Up: the viewer's RTCP to the streamer.
    for (from, to, down, seed) in [
        (sender_udp.clone(), viewer_udp.clone(), true, seed),
        (
            viewer_udp.clone(),
            sender_udp.clone(),
            false,
            seed.rotate_left(17) ^ 0x9e37_79b9,
        ),
    ] {
        let (clients, counts, downlink) = (clients.clone(), counts.clone(), downlink.clone());
        let (to_viewer, to_sender) = (to_viewer.clone(), to_sender.clone());
        let line = if down {
            delay_line(to)
        } else {
            sender_line.clone()
        };
        tokio::spawn(async move {
            let mut held_back = 0u64;
            let mut path = Path::new(loss, delay, seed);
            let mut datagram = vec![0u8; 2048];
            loop {
                let Ok((length, peer)) = from.recv_from(&mut datagram).await else {
                    return;
                };
                let packet = &mut datagram[..length];
                if let Some(answer) = discovery_answer(packet, peer) {
                    {
                        let mut known = lock(&clients);
                        if down {
                            known.0 = Some(peer);
                        } else {
                            known.1 = Some(peer);
                        }
                    }
                    let _ = from.send_to(&answer, peer).await;
                    continue;
                }
                let target = {
                    let known = lock(&clients);
                    if down { known.1 } else { known.0 }
                };
                let Some(target) = target else { continue };
                // Held back: the streamer's packets, but one in so many,
                // never numbered or sent.
                if down
                    && !rtp::is_rtcp(packet)
                    && let Some((from, to, one_in)) = does.holds_back
                    && (from..to).contains(&started.elapsed())
                {
                    held_back += 1;
                    if !held_back.is_multiple_of(one_in) {
                        continue;
                    }
                }
                let packet = if down {
                    renumber(packet, &to_viewer, &downlink)
                } else {
                    take_feedback(packet, &to_sender, &downlink, &counts)
                };
                let Some(packet) = packet else { continue };
                let dropped = path.drops(packet.len());
                {
                    let mut counts = lock(&counts);
                    let side = if down {
                        &mut counts.down
                    } else {
                        &mut counts.up
                    };
                    *side = (path.sent, path.dropped);
                }
                if !dropped {
                    let _ = line.send((Instant::now() + path.delay, packet, target));
                }
            }
        });
    }
    // The server's own padding on the RTX SSRC, numbered on the leg.
    if does.pads {
        let (clients, downlink, to_viewer) = (clients.clone(), downlink.clone(), to_viewer);
        let line = delay_line(viewer_udp.clone());
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_millis(100));
            let mut sequence = 0u16;
            loop {
                every.tick().await;
                let Some(viewer) = lock(&clients).1 else {
                    continue;
                };
                for (payload_type, payload) in [
                    (96, &[][..]),
                    (rtp::H264_RTX, &[]),
                    (96, &[0xff, 0xf0, 0x41, 9, 9]),
                ] {
                    sequence = sequence.wrapping_add(1);
                    let mut packet = vec![0x90, payload_type, 0, 0, 0, 0, 0, 0];
                    packet[2..4].copy_from_slice(&sequence.to_be_bytes());
                    packet.extend_from_slice(&rtx.to_be_bytes());
                    // Extension 5, the leg's number, as the server's packets carry.
                    let number = lock(&downlink).number(packet.len() + 8 + payload.len());
                    packet.extend_from_slice(&[0xbe, 0xde, 0, 1, 0x51]);
                    packet.extend_from_slice(&number.to_be_bytes());
                    packet.push(0);
                    packet.extend_from_slice(payload);
                    if payload.is_empty() {
                        // RTP padding: the padding bit, and its length last.
                        packet[0] |= 0x20;
                        packet.extend_from_slice(&[0, 0, 0, 4]);
                    }
                    let clear = rtp::rtp_clear_len(&packet).unwrap();
                    if lock(&to_viewer).seal(&mut packet, clear).is_ok() {
                        let _ = line.send((Instant::now() + delay, packet, viewer));
                    }
                }
            }
        });
    }
    // The estimate, to the streamer, four times a second once there is one.
    if estimates {
        let counts = counts.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_millis(250));
            loop {
                every.tick().await;
                let estimate = lock(&downlink).estimate;
                let (Some(estimate), Some(sender)) = (estimate, lock(&clients).0) else {
                    continue;
                };
                let mut packet = remb(SERVER_SSRC, estimate, &[STREAMER_SSRC + 1]);
                if lock(&to_sender).seal(&mut packet, rtp::RTCP_CLEAR).is_err() {
                    continue;
                }
                {
                    let mut counts = lock(&counts);
                    counts.estimates += 1;
                    counts.lowest_estimate = Some(
                        counts
                            .lowest_estimate
                            .map_or(estimate, |lowest| lowest.min(estimate)),
                    );
                }
                let _ = sender_line.send((Instant::now(), packet, sender));
            }
        });
    }
    (sending, watching, counts)
}

/// A streamer's packet on its way to the viewer: RTCP as it came, RTP
/// opened, numbered on the server's leg to the viewer, and sealed again.
fn renumber(
    packet: &mut [u8],
    transport: &Mutex<rtp::Transport>,
    downlink: &Mutex<Downlink>,
) -> Option<Vec<u8>> {
    if rtp::is_rtcp(packet) {
        return Some(packet.to_vec());
    }
    let length = packet.len();
    let clear = rtp::rtp_clear_len(packet)?;
    let mut plain = lock(transport).open(packet, clear)?.to_vec();
    if rtp::transport_sequence(&plain).is_some() {
        let sequence = lock(downlink).number(length);
        rtp::set_transport_sequence(&mut plain, sequence);
    }
    lock(transport).seal(&mut plain, clear).ok()?;
    Some(plain)
}

/// The viewer's RTCP on its way to the streamer: its transport-wide feedback
/// kept for the server's estimate, the rest passed on.
fn take_feedback(
    packet: &mut [u8],
    transport: &Mutex<rtp::Transport>,
    downlink: &Mutex<Downlink>,
    counts: &Mutex<PathCounts>,
) -> Option<Vec<u8>> {
    if !rtp::is_rtcp(packet) {
        return Some(packet.to_vec());
    }
    let rtcp = lock(transport).open(packet, rtp::RTCP_CLEAR)?.to_vec();
    let now = Instant::now();
    let mut rest = vec![];
    let mut left = &rtcp[..];
    while left.len() >= 4 {
        let length = (usize::from(u16::from_be_bytes([left[2], left[3]])) + 1) * 4;
        let one = &left[..length.min(left.len())];
        if one[1] == 205 && one[0] & 0x1f == 15 {
            for feedback in rtp::transport_feedback(one) {
                lock(counts).feedback += 1;
                lock(downlink).feedback(&feedback, now);
            }
        } else {
            rest.extend_from_slice(one);
        }
        left = left.get(length..).unwrap_or_default();
    }
    if rest.len() < rtp::RTCP_CLEAR {
        return None;
    }
    lock(transport).seal(&mut rest, rtp::RTCP_CLEAR).ok()?;
    Some(rest)
}

/// A frame as x264 lays one out, Annex B: an IDR or a slice NAL unit of
/// `length` bytes in all, which names its `index` and has no start code
/// inside.
fn make_frame(index: u64, keyframe: bool, length: usize) -> Vec<u8> {
    let mut frame = vec![0, 0, 0, 1, if keyframe { 0x65 } else { 0x41 }];
    frame.extend((0..16).map(|nibble| ((index >> (60 - nibble * 4)) & 0xf) as u8 + 1));
    let fill = (index % 250) as u8 + 1;
    frame.resize(length.max(frame.len()), fill);
    frame
}

fn frame_index(data: &[u8]) -> Option<u64> {
    let nibbles = data.get(5..21)?;
    nibbles.iter().try_fold(0u64, |index, &nibble| {
        Some(index << 4 | u64::from(nibble.checked_sub(1)?))
    })
}

/// How a stream went for its viewer.
#[derive(Debug)]
pub(crate) struct Watched {
    /// Frames the sender was handed, and those the viewer got.
    pub sent: u64,
    pub shown: u64,
    /// From the sender's first frame to the viewer's first picture.
    pub first_picture: Option<Duration>,
    /// The longest time no new picture came, once the first had.
    pub longest_freeze: Duration,
    /// Frames that came wrong: not what was sent, or a frame after one the
    /// viewer never got, which a decoder would smear.
    pub broken: u64,
    pub keyframes_sent: u64,
    pub received: ReceivedSoFar,
    pub path: PathCounts,
    /// The streamer's target each second, in kbit/s.
    pub targets: Vec<u64>,
    /// What the streamer sent: video packets and bytes, and resends.
    pub sent_so_far: SentSoFar,
    /// What the viewer told the server, op 5 and on.
    pub heard: Vec<(u64, Value)>,
    /// When each frame was shown, from the start.
    pub shown_at: Vec<Duration>,
}

/// Streams `seconds` of 1080p at `fps` across a path with `loss` each way
/// and `delay` each way, and reports how it went for the viewer.
pub(crate) fn stream_across(
    loss: Loss,
    delay: Duration,
    fps: u32,
    seconds: u64,
    seed: u64,
    feedback: bool,
) -> Watched {
    stream_through(
        ServerDoes::default(),
        loss,
        delay,
        fps,
        seconds,
        seed,
        feedback,
    )
}

/// As [`stream_across`], through a server that does what `does` says.
pub(crate) fn stream_through(
    does: ServerDoes,
    loss: Loss,
    delay: Duration,
    fps: u32,
    seconds: u64,
    seed: u64,
    feedback: bool,
) -> Watched {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let heard: Arc<Mutex<Vec<(u64, Value)>>> = Arc::default();
    let (sending, watching, counts) =
        runtime.block_on(fake_server(loss, delay, seed, does, heard.clone()));
    let sender = StreamSender::start(sending, 1920, 1080, fps, vec![Codec::H264]).unwrap();
    let receiver = StreamReceiver::start(watching, vec![Codec::H264]).unwrap();
    if !feedback {
        receiver.without_feedback();
    }
    let wait = Instant::now();
    while sender.link() != Link::Connected || receiver.link() != Link::Connected {
        assert!(
            wait.elapsed() < Duration::from_secs(10),
            "the stream didn't connect"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let sent: Arc<Mutex<HashMap<u64, (bool, usize)>>> = Arc::default();
    let started = Instant::now();
    let end = started + Duration::from_secs(seconds);
    let encoder = {
        let sent = sent.clone();
        std::thread::spawn(move || {
            let mut keyframes = 0;
            let mut since_keyframe = u64::MAX;
            let period = Duration::from_secs(1) / fps;
            let mut index = 0u64;
            let mut targets = vec![];
            let mut vbv = usize::MAX / 2;
            while Instant::now() < end {
                if index.is_multiple_of(u64::from(fps)) {
                    targets.push(sender.target() / 1000);
                }
                let keyframe =
                    sender.take_keyframe_request() || since_keyframe >= u64::from(fps) * 3;
                // x264 at the target, a keyframe twelve frames' worth, within
                // the VBV Yapfast gives it (h264.c: the target as the most,
                // half a second's worth as the buffer): a keyframe takes from
                // the buffer and the frames after it pay it back, down to an
                // eighth of a frame.
                let target = sender.target();
                let frame_bytes = (target / 8 / u64::from(fps)) as usize;
                let buffer = (target / 8 / 2) as usize;
                vbv = (vbv + frame_bytes).min(buffer);
                let wanted = if keyframe {
                    frame_bytes * 12
                } else {
                    frame_bytes
                };
                let length = wanted.min(vbv).max(frame_bytes / 8);
                vbv = vbv.saturating_sub(length);
                since_keyframe = if keyframe { 0 } else { since_keyframe + 1 };
                keyframes += u64::from(keyframe);
                lock(&sent).insert(index, (keyframe, length));
                sender.send(Frame {
                    data: make_frame(index, keyframe, length).into(),
                    codec: Codec::H264,
                    timestamp: (index * 90_000 / u64::from(fps)) as u32,
                    keyframe,
                });
                index += 1;
                std::thread::sleep(
                    (started + period * index as u32).saturating_duration_since(Instant::now()),
                );
            }
            (index, keyframes, sender, targets)
        })
    };
    let mut shown = 0;
    let mut shown_at = vec![];
    let mut broken = 0;
    let mut first_picture = None;
    let mut last: Option<(u64, Instant)> = None;
    let mut longest_freeze = Duration::ZERO;
    while Instant::now() < end {
        let Some(frame) = receiver.next(Duration::from_millis(20)) else {
            continue;
        };
        let now = Instant::now();
        let index = frame_index(&frame.data);
        let expected = index.and_then(|index| lock(&sent).get(&index).copied());
        let whole = index
            .zip(expected)
            .is_some_and(|(index, (keyframe, length))| {
                keyframe == frame.keyframe && frame.data == make_frame(index, keyframe, length)
            });
        let follows = frame.keyframe
            || last
                .zip(index)
                .is_some_and(|((before, _), index)| index == before + 1);
        if !whole || !follows {
            broken += 1;
        }
        shown += 1;
        shown_at.push(now - started);
        first_picture.get_or_insert(now - started);
        if let Some((_, at)) = last {
            longest_freeze = longest_freeze.max(now - at);
        }
        last = index.map(|index| (index, now));
    }
    if let Some((_, at)) = last {
        longest_freeze = longest_freeze.max(end.saturating_duration_since(at));
    }
    let (sent_frames, keyframes_sent, sender, targets) = encoder.join().unwrap();
    let sent_so_far = sender.sent();
    let received = receiver.received();
    let path = std::mem::take(&mut *lock(&counts));
    drop(receiver);
    runtime.shutdown_background();
    Watched {
        sent: sent_frames,
        shown,
        first_picture,
        longest_freeze,
        broken,
        keyframes_sent,
        received,
        path,
        targets,
        sent_so_far,
        heard: std::mem::take(&mut *lock(&heard)),
        shown_at,
    }
}

fn describe(name: &str, watched: &Watched) -> String {
    let loss = |(sent, dropped): (u64, u64)| 100.0 * dropped as f64 / sent.max(1) as f64;
    format!(
        "{name}: shown {}/{} frames ({:.0}%), first picture {:?} ms, longest freeze {} ms, broken {}, \
         keyframes {}, path lost {:.1}% down / {:.1}% up, viewer lost {} repaired {} asked {} keyframe requests {} behind {} unreadable {}, \
         feedback {} estimates {} lowest {:?} kbit/s, targets {:?}, sent {} kbit/s in {} packets and {} resent",
        watched.shown,
        watched.sent,
        100.0 * watched.shown as f64 / watched.sent.max(1) as f64,
        watched.first_picture.map(|first| first.as_millis()),
        watched.longest_freeze.as_millis(),
        watched.broken,
        watched.keyframes_sent,
        loss(watched.path.down),
        loss(watched.path.up),
        watched.received.lost,
        watched.received.repaired,
        watched.received.asked,
        watched.received.keyframe_requests,
        watched.received.behind,
        watched.received.unreadable,
        watched.path.feedback,
        watched.path.estimates,
        watched.path.lowest_estimate.map(|lowest| lowest / 1000),
        watched.targets,
        watched.sent_so_far.video_bytes * 8 / 1000 / watched.targets.len().max(1) as u64,
        watched.sent_so_far.video_packets,
        watched.sent_so_far.resent,
    )
}

/// 1080p60 for 10 s through a path that loses 5, 10 and 20% of packets
/// both ways in bursts of three on average, 50 ms each way, and 10% at
/// 120 ms each way, as a Go Live stream on a poor or far connection to
/// Discord's server: the viewer gets a picture within a second and a half
/// and never waits longer than a second for the next, at least 85% of frames
/// show, and none that shows is one a decoder would smear.
#[test]
fn a_stream_survives_bursty_loss() {
    let runs: Vec<_> = [
        (0.0, 50, 1),
        (0.05, 50, 2),
        (0.10, 50, 3),
        (0.20, 50, 4),
        (0.10, 120, 5),
    ]
    .into_iter()
    .map(|(average, delay, seed)| {
        std::thread::spawn(move || {
            let loss = Loss {
                average,
                burst: 3.0,
                policer: None,
            };
            let delay = Duration::from_millis(delay);
            (
                format!(
                    "{:.0}% loss, {} ms each way",
                    average * 100.0,
                    delay.as_millis()
                ),
                stream_across(loss, delay, 60, 10, seed * 0x5851_f42d, true),
            )
        })
    })
    .collect();
    let mut failures = vec![];
    for run in runs {
        let (name, watched) = run.join().unwrap();
        let line = describe(&name, &watched);
        eprintln!("{line}");
        let shown = watched.shown as f64 / watched.sent.max(1) as f64;
        if watched.broken > 0
            || watched
                .first_picture
                .is_none_or(|first| first > Duration::from_millis(1500))
            || watched.longest_freeze > Duration::from_secs(1)
            || shown < 0.85
        {
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "streams that fell apart:\n{}",
        failures.join("\n")
    );
}

/// 1080p60 for 15 s through a path policed at 1 and 2 Mbit/s, under the 2.5
/// Mbit/s a stream starts at, as a viewer's slow or throttled downlink: with
/// the viewer's transport-wide feedback the server's estimate brings the stream
/// under the policer, and the viewer gets a picture within 4 s, at least 75%
/// of frames, and never waits a second and a half for the next.
#[test]
fn a_stream_fits_a_policed_path() {
    let runs: Vec<_> = [(1_000_000, 7), (2_000_000, 8)]
        .into_iter()
        .map(|(rate, seed)| {
            std::thread::spawn(move || {
                let loss = Loss {
                    average: 0.0,
                    burst: 1.0,
                    policer: Some((rate, rate / 8 / 10)),
                };
                (
                    format!("policed at {} kbit/s", rate / 1000),
                    stream_across(loss, Duration::from_millis(50), 60, 15, seed, true),
                )
            })
        })
        .collect();
    let mut failures = vec![];
    for run in runs {
        let (name, watched) = run.join().unwrap();
        let line = describe(&name, &watched);
        eprintln!("{line}");
        let shown = watched.shown as f64 / watched.sent.max(1) as f64;
        if watched.broken > 0
            || watched
                .first_picture
                .is_none_or(|first| first > Duration::from_secs(4))
            || watched.longest_freeze > Duration::from_millis(1500)
            || shown < 0.75
            || watched.path.feedback == 0
        {
            failures.push(line);
        }
    }
    assert!(
        failures.is_empty(),
        "streams that didn't fit the policer:\n{}",
        failures.join("\n")
    );
}

/// A measurement, not a check: a stream through a policed path at 1, 2 and 4
/// Mbit/s, with the viewer's transport-wide feedback and without it, as before
/// Yapfast sent it. The fake server estimates its leg to the viewer from the
/// feedback and sends the streamer a REMB, as an SFU that forwards one layer
/// can; without feedback it has nothing to estimate from, and the streamer
/// goes by the viewer's receiver reports alone. Run with `--ignored
/// --nocapture`.
/// Bursty loss of 10% at 50 ms each way, as Discord's server tells a viewer
/// of the streamer's RTX SSRC (in `streams`, with its own padding on that
/// SSRC as well, some in a payload type that repairs nothing), and as it
/// may not: unnamed and the video's plus one, or unnamed and elsewhere. The
/// viewer repairs from RTX each time, and asks for the stream as Discord's
/// client does.
#[test]
fn a_viewer_repairs_from_rtx_however_the_server_names_it() {
    let loss = Loss {
        average: 0.10,
        burst: 3.0,
        policer: None,
    };
    let runs: Vec<_> = [
        (
            "named in streams, server padding",
            NamesRtx::InStreams,
            1,
            true,
            11,
        ),
        ("unnamed, video plus one", NamesRtx::Unnamed, 1, false, 12),
        ("unnamed, elsewhere", NamesRtx::Unnamed, 4, false, 13),
    ]
    .into_iter()
    .map(|(name, names_rtx, rtx_after_video, pads, seed)| {
        let does = ServerDoes {
            names_rtx,
            rtx_after_video,
            pads,
            ..ServerDoes::default()
        };
        std::thread::spawn(move || {
            let watched = stream_through(
                does,
                loss,
                Duration::from_millis(50),
                60,
                8,
                seed * 0x5851_f42d,
                true,
            );
            (name, watched)
        })
    })
    .collect();
    let mut failures = vec![];
    for run in runs {
        let (name, watched) = run.join().unwrap();
        let line = describe(name, &watched);
        eprintln!("{line}");
        let shown = watched.shown as f64 / watched.sent.max(1) as f64;
        let wants: Vec<_> = watched
            .heard
            .iter()
            .filter(|(op, _)| *op == 15)
            .map(|(_, d)| d)
            .collect();
        let video = (STREAMER_SSRC + 1).to_string();
        if watched.received.repaired == 0
            || watched.broken > 0
            || watched.longest_freeze > Duration::from_secs(1)
            || shown < 0.85
        {
            failures.push(line);
        }
        if wants.first().is_none_or(|first| {
            **first != json!({video.clone(): 100, "pixelCounts": {video.clone(): 0}})
        }) || wants.iter().any(|wants| wants.get("any").is_some())
        {
            failures.push(format!("{name}: asked {wants:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "streams that weren't repaired:\n{}",
        failures.join("\n")
    );
}

/// What a viewer's log of bug 3 showed: Discord's server passing on a video
/// packet only now and then and never sending those between, gaps of 500 to
/// 2000 packets. For 4 s the fake server sends none of the streamer's
/// packets, about 1200 to 1600 at this stream's rate: more than libwebrtc's
/// NackRequester asks for (over 1000 it clears its list and asks for a
/// keyframe), fewer than a viewer takes for a new start. Then it sends the
/// whole stream again: the viewer asks for none of the gap, and shows
/// pictures again within a second and a half.
#[test]
fn a_viewer_held_back_by_the_server_asks_for_little_and_comes_back() {
    let does = ServerDoes {
        holds_back: Some((Duration::from_secs(2), Duration::from_secs(6), u64::MAX)),
        ..ServerDoes::default()
    };
    let loss = Loss {
        average: 0.0,
        burst: 1.0,
        policer: None,
    };
    let watched = stream_through(
        does,
        loss,
        Duration::from_millis(30),
        60,
        10,
        0x1234_5678,
        true,
    );
    let line = describe("held back 2 s to 6 s", &watched);
    eprintln!("{line}");
    let back = watched
        .shown_at
        .iter()
        .find(|&&at| at > Duration::from_secs(6));
    assert_eq!(watched.broken, 0, "{line}");
    assert!(
        back.is_some_and(|&back| back < Duration::from_millis(7500)),
        "back at {back:?}: {line}"
    );
    assert!(watched.received.lost > 1000, "the gap is past 1000: {line}");
    assert!(watched.received.asked < 1000, "{line}");
}

#[test]
#[ignore = "a measurement"]
fn a_stream_through_a_policer() {
    let mut lines = vec![];
    // Three runs of each, six streams at once.
    for seed in 1..=3u64 {
        let runs: Vec<_> = [1_000_000, 2_000_000, 4_000_000]
            .into_iter()
            .flat_map(|rate| [(rate, false), (rate, true)])
            .map(|(rate, feedback)| {
                std::thread::spawn(move || {
                    let loss = Loss {
                        average: 0.0,
                        burst: 1.0,
                        policer: Some((rate, rate / 8 / 10)),
                    };
                    let name = format!(
                        "policed at {} kbit/s, {}, run {seed}",
                        rate / 1000,
                        if feedback { "feedback" } else { "no feedback" }
                    );
                    let watched = stream_across(
                        loss,
                        Duration::from_millis(50),
                        60,
                        20,
                        seed * 0x5851_f42d + rate,
                        feedback,
                    );
                    (name, watched)
                })
            })
            .collect();
        for run in runs {
            let (name, watched) = run.join().unwrap();
            lines.push(describe(&name, &watched));
        }
    }
    lines.sort();
    for line in lines {
        eprintln!("{line}");
    }
}
