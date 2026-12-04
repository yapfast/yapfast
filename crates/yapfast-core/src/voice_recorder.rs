//! Recording Discord voice messages directly from the chosen microphone into
//! an RFC 7845 Ogg Opus stream. Frames are Opus-encoded as they arrive so RAM
//! stays proportional to the compressed bitrate (~4 KB/s at 32 kbps) rather
//! than raw PCM.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use tokio::sync::mpsc::UnboundedSender;
use yapfast_discord::{
    ogg_opus::{OggOpusWriter, downsample_waveform},
    opus::{Application, Encoder},
};

use crate::{
    audio_io::{Input, RATE},
    chat::Event,
};

/// 20 ms mono frame at 48 kHz.
const FRAME_SAMPLES: usize = 960;
/// Bitrate for voice messages (32 kbps mono Opus).
const BITRATE: i32 = 32_000;
/// Maximum recording length: 5 minutes (~1.2 MB compressed).
const MAX_DURATION_MS: u64 = 5 * 60 * 1000;
/// How often the recording thread sends elapsed time and waveform bars.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// Number of recent live bars sent to the composer while recording.
const LIVE_BARS: usize = 32;
/// Discord's maximum waveform points.
const WAVEFORM_POINTS: usize = 256;

/// Finished voice message ready to upload to Discord.
pub struct RecordedVoice {
    pub ogg: Vec<u8>,
    pub duration_secs: f32,
    pub waveform: Vec<u8>,
}

/// Active microphone recording session.
struct Session {
    room: String,
    stop: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    handle: JoinHandle<Result<Option<RecordedVoice>>>,
}

static ACTIVE: Mutex<Option<Session>> = Mutex::new(None);

/// Starts recording from `device` (or the default microphone) for `room`.
/// Any previous recording is cancelled first.
pub fn start(room: String, device: Option<String>, events: UnboundedSender<Event>) -> Result<()> {
    cancel();
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::new(AtomicBool::new(false));
    let stop_flag = stop.clone();
    let cancel_flag = cancelled.clone();
    let room_for_thread = room.clone();

    let handle = std::thread::Builder::new()
        .name("yapfast-voice-record".into())
        .spawn(move || {
            let recorded = record_loop(
                room_for_thread,
                device,
                stop_flag,
                cancel_flag,
                events.clone(),
            );
            // A microphone that doesn't open or stops reading ends the
            // recording on screen at once, rather than at Send.
            if let Err(error) = &recorded {
                tracing::warn!(error = format!("{error:#}"), "voice recording failed");
                let _ = events.send(Event::VoiceRecordingEnded(Err(format!(
                    "Could not record: {error}"
                ))));
            }
            recorded
        })
        .context("could not start the voice recording thread")?;

    let mut guard = ACTIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Some(Session {
        room,
        stop,
        cancelled,
        handle,
    });
    Ok(())
}

/// Cancels any active recording and frees its resources.
pub fn cancel() {
    let session = ACTIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if let Some(session) = session {
        session.cancelled.store(true, Ordering::Relaxed);
        session.stop.store(true, Ordering::Relaxed);
        let _ = session.handle.join();
    }
}

/// Stops the active recording for `room` and returns the finalized Ogg Opus
/// recording, duration, and waveform.
pub fn finish(room: &str) -> Result<RecordedVoice> {
    let session = ACTIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    let Some(session) = session else {
        bail!("No voice recording is active.");
    };
    if session.room != room {
        session.cancelled.store(true, Ordering::Relaxed);
        session.stop.store(true, Ordering::Relaxed);
        let _ = session.handle.join();
        bail!("Voice recording belonged to another channel.");
    }
    session.stop.store(true, Ordering::Relaxed);
    match session.handle.join() {
        Ok(Ok(Some(recorded))) => Ok(recorded),
        Ok(Ok(None)) => bail!("Voice recording was empty."),
        Ok(Err(error)) => Err(error),
        Err(_) => bail!("Voice recording thread panicked."),
    }
}

fn record_loop(
    room: String,
    device: Option<String>,
    stop: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    events: UnboundedSender<Event>,
) -> Result<Option<RecordedVoice>> {
    let mut input = match Input::<f32>::open(
        device.as_deref(),
        "Yapfast Voice Message",
        RATE,
        1,
        Duration::from_millis(20),
    ) {
        Ok(input) => input,
        Err(error) if device.is_some() => {
            tracing::warn!(%error, "falling back to default microphone for voice message");
            Input::<f32>::open(
                None,
                "Yapfast Voice Message",
                RATE,
                1,
                Duration::from_millis(20),
            )?
        }
        Err(error) => return Err(error),
    };
    let mut encoder = Encoder::new(1, Application::Voice, BITRATE)?;
    let serial = rand::random::<u32>();
    let mut writer = OggOpusWriter::new(serial);
    let mut pcm = [0.0f32; FRAME_SAMPLES];
    let mut opus_buf = [0u8; 4000];
    let mut peaks: Vec<u8> = Vec::with_capacity(256);
    let mut frames: u64 = 0;
    let mut last_report = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        if let Err(error) = input.read(&mut pcm) {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            return Err(error.context("could not read from the microphone"));
        }
        let encoded = encoder.encode_float(&pcm, &mut opus_buf)?;
        writer.push_packet(&opus_buf[..encoded]);

        let rms = (pcm.iter().map(|&s| s * s).sum::<f32>() / FRAME_SAMPLES as f32).sqrt();
        // Perceptual curve matching voice levels cleanly across 0..=255.
        let level = ((rms * 3.2).clamp(0.0, 1.0).powf(0.6) * 255.0).round() as u8;
        peaks.push(level);
        frames += 1;

        let duration_ms = frames * 20;
        if last_report.elapsed() >= PROGRESS_EVERY {
            last_report = Instant::now();
            let recent: Vec<u8> = peaks
                .iter()
                .rev()
                .take(LIVE_BARS)
                .copied()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let _ = events.send(Event::VoiceRecordingProgress {
                room: room.clone(),
                duration_ms,
                levels: recent,
            });
        }
        if duration_ms >= MAX_DURATION_MS {
            break;
        }
    }

    if cancelled.load(Ordering::Relaxed) || frames == 0 {
        return Ok(None);
    }

    let ogg = writer.finish();
    let duration_secs = (frames as f32 * 0.02).max(0.1);
    let waveform = downsample_waveform(&peaks, WAVEFORM_POINTS);
    Ok(Some(RecordedVoice {
        ogg,
        duration_secs,
        waveform,
    }))
}
