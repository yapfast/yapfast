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
    ssrc: u32,
    key: [u8; 32],
    then: Vec<(u8, Value)>,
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
        match value["op"].as_u64() {
            Some(0) => {
                ws.send(send(8, json!({"heartbeat_interval": 41_250.0})))
                    .await
                    .unwrap();
                ws.send(send(
                    2,
                    json!({
                        "ssrc": ssrc, "ip": "127.0.0.1", "port": udp_port, "modes": [MODE],
                        "streams": [{"ssrc": ssrc + 1, "rtx_ssrc": ssrc + 2, "rid": "100"}],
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

/// What the path did, both ways.
#[derive(Debug, Default)]
pub(crate) struct PathCounts {
    pub down: (u64, u64),
    pub up: (u64, u64),
}

/// A fake stream server with one streamer and one viewer: the servers to
/// give each, and what its path dropped.
async fn fake_server(
    loss: Loss,
    delay: Duration,
    seed: u64,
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
    tokio::spawn(gateway(
        sender_ws,
        sender_udp.local_addr().unwrap().port(),
        STREAMER_SSRC,
        key,
        vec![],
    ));
    let video = json!({
        "user_id": STREAMER.to_string(), "audio_ssrc": STREAMER_SSRC,
        "video_ssrc": STREAMER_SSRC + 1, "rtx_ssrc": STREAMER_SSRC + 2,
    });
    tokio::spawn(gateway(
        viewer_ws,
        viewer_udp.local_addr().unwrap().port(),
        VIEWER_SSRC,
        key,
        vec![(12, video)],
    ));

    let counts = Arc::new(Mutex::new(PathCounts::default()));
    let clients: Arc<Mutex<(Option<SocketAddr>, Option<SocketAddr>)>> = Arc::default();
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
        let (clients, counts) = (clients.clone(), counts.clone());
        let line = delay_line(to);
        tokio::spawn(async move {
            let mut path = Path::new(loss, delay, seed);
            let mut datagram = vec![0u8; 2048];
            loop {
                let Ok((length, peer)) = from.recv_from(&mut datagram).await else {
                    return;
                };
                let packet = &datagram[..length];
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
                let dropped = path.drops(length);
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
                    let _ = line.send((Instant::now() + path.delay, packet.to_vec(), target));
                }
            }
        });
    }
    (sending, watching, counts)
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
}

/// Streams `seconds` of 1080p at `fps` across a path with `loss` each way
/// and `delay` each way, and reports how it went for the viewer.
pub(crate) fn stream_across(
    loss: Loss,
    delay: Duration,
    fps: u32,
    seconds: u64,
    seed: u64,
) -> Watched {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (sending, watching, counts) = runtime.block_on(fake_server(loss, delay, seed));
    let sender = StreamSender::start(sending, 1920, 1080, fps, vec![Codec::H264]).unwrap();
    let receiver = StreamReceiver::start(watching, vec![Codec::H264]).unwrap();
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
            while Instant::now() < end {
                let keyframe =
                    sender.take_keyframe_request() || since_keyframe >= u64::from(fps) * 3;
                // x264 at the target, a keyframe twelve frames' worth.
                let frame_bytes = (sender.target() / 8 / u64::from(fps)) as usize;
                let length = if keyframe {
                    frame_bytes * 12
                } else {
                    frame_bytes
                };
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
            (index, keyframes, sender)
        })
    };
    let mut shown = 0;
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
        first_picture.get_or_insert(now - started);
        if let Some((_, at)) = last {
            longest_freeze = longest_freeze.max(now - at);
        }
        last = index.map(|index| (index, now));
    }
    if let Some((_, at)) = last {
        longest_freeze = longest_freeze.max(end.saturating_duration_since(at));
    }
    let (sent_frames, keyframes_sent, _sender) = encoder.join().unwrap();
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
    }
}

fn describe(name: &str, watched: &Watched) -> String {
    let loss = |(sent, dropped): (u64, u64)| 100.0 * dropped as f64 / sent.max(1) as f64;
    format!(
        "{name}: shown {}/{} frames ({:.0}%), first picture {:?} ms, longest freeze {} ms, broken {}, \
         keyframes {}, path lost {:.1}% down / {:.1}% up, viewer lost {} repaired {} keyframe requests {} behind {} unreadable {}",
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
        watched.received.keyframe_requests,
        watched.received.behind,
        watched.received.unreadable,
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
                stream_across(loss, delay, 60, 10, seed * 0x5851_f42d),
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

/// A measurement, not a check: a stream through a policed path, which
/// Discord's clients adapt to with libwebrtc's congestion control on the
/// server's transport-wide feedback. This fake server relays only the
/// viewer's RTCP and sends none of its own, so what the sender does here
/// isn't what it does against Discord's. Run with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn a_stream_through_a_policer() {
    let runs: Vec<_> = [(1_000_000, 1), (2_000_000, 2), (4_000_000, 3)]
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
                    stream_across(loss, Duration::from_millis(50), 60, 20, seed),
                )
            })
        })
        .collect();
    for run in runs {
        let (name, watched) = run.join().unwrap();
        eprintln!("{}", describe(&name, &watched));
    }
}
