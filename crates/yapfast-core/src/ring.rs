//! The sounds of a DM call ringing: an incoming call's ring, and the
//! ringback heard while ringing someone else. Each repeats until dropped,
//! on the speakers chosen for calls.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result};

use crate::{
    audio_io::{Output, RATE},
    sounds::{self, SoundSet},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Someone is calling this account.
    Incoming,
    /// This account is ringing someone who hasn't answered yet.
    Outgoing,
}

impl Tone {
    pub const ALL: [Self; 2] = [Self::Incoming, Self::Outgoing];
}

/// How long a repetition lasts at least, in seconds: its notes, then quiet.
const REPETITION: usize = 3;

/// The sound set a tone plays in while neither the user nor the theme has
/// one.
static SET: std::sync::RwLock<SoundSet> = std::sync::RwLock::new(SoundSet::NewKalimba);

/// Rings with `set`'s instrument from the next ring or preview on.
pub fn set_sound_set(set: SoundSet) {
    if let Ok(mut current) = SET.write() {
        *current = set;
    }
}

/// One repetition of a tone on `set`'s instrument, stereo at 48 kHz.
fn pattern(set: SoundSet, tone: Tone) -> Arc<[i16]> {
    sounds::render_ring(set, tone)
        .into_iter()
        .map(|sample| (sample * f32::from(i16::MAX)) as i16)
        .collect()
}

/// A theme's own ring and ringback, as 48 kHz interleaved stereo, in place
/// of the tones; none plays the tone.
static THEMED: std::sync::RwLock<[Option<Arc<[i16]>>; 2]> = std::sync::RwLock::new([None, None]);

/// Rings with a theme's sound for `tone` from the next ring on, or with the
/// tone again for none.
pub fn set_themed(tone: Tone, samples: Option<Arc<[i16]>>) {
    if let Ok(mut themed) = THEMED.write() {
        themed[tone as usize] = samples;
    }
}

/// A file of 48 kHz interleaved stereo 16-bit little-endian samples to ring
/// with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Custom {
    pub file: PathBuf,
    /// It repeats as soon as it ends, rather than every [`REPETITION`].
    pub gapless: bool,
}

/// The user's own files for the ring and ringback, ahead of a theme's; none
/// rings as without them. Each is read as it rings.
static CUSTOM: std::sync::RwLock<[Option<Custom>; 2]> = std::sync::RwLock::new([None, None]);

/// Rings with the user's own files, incoming then outgoing, from the next
/// ring or preview on.
pub fn set_custom(tones: [Option<Custom>; 2]) {
    if let Ok(mut custom) = CUSTOM.write() {
        *custom = tones;
    }
}

/// One repetition of what rings for `tone`, and the silence after it: the
/// user's file, a theme's sound, or the tone in the sound set.
fn repetition(tone: Tone) -> (Arc<[i16]>, usize) {
    let padded = |samples: Arc<[i16]>| {
        let pause = (REPETITION * RATE as usize * 2).saturating_sub(samples.len());
        (samples, pause)
    };
    let custom = CUSTOM
        .read()
        .ok()
        .and_then(|custom| custom[tone as usize].clone());
    if let Some(Custom { file, gapless }) = custom {
        match std::fs::read(&file) {
            Ok(bytes) if bytes.len() >= 4 => {
                let samples = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|sample| i16::from_le_bytes(*sample))
                    .collect();
                return if gapless {
                    (samples, 0)
                } else {
                    padded(samples)
                };
            }
            Ok(_) => tracing::warn!(?tone, "the call tone's file is empty"),
            Err(error) => tracing::warn!(?tone, %error, "could not read the call tone's file"),
        }
    }
    if let Some(samples) = THEMED
        .read()
        .ok()
        .and_then(|themed| themed[tone as usize].clone())
    {
        return (samples, 0);
    }
    let set = SET.read().map(|set| *set).unwrap_or_default();
    padded(pattern(set, tone))
}

/// Plays a tone over and over until dropped.
pub struct Ringer {
    stop: Arc<AtomicBool>,
}

impl Ringer {
    /// Starts ringing on `speaker`, a device id as in [`crate::voice::State`],
    /// or the default output.
    pub fn start(tone: Tone, speaker: Option<&str>) -> Result<Self> {
        Self::spawn(tone, speaker, true)
    }

    /// Plays one repetition, which stops early if the preview is dropped.
    pub fn preview(tone: Tone, speaker: Option<&str>) -> Result<Self> {
        Self::spawn(tone, speaker, false)
    }

    fn spawn(tone: Tone, speaker: Option<&str>, repeat: bool) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let speaker = speaker.map(str::to_owned);
        std::thread::Builder::new()
            .name("yapfast-ring".into())
            .spawn(move || {
                // Little queued, so the ring stops soon after it's answered.
                let output = Output::<i16>::open_or_default(
                    speaker.as_deref(),
                    "Ringing",
                    RATE,
                    2,
                    Some(Duration::from_millis(100)),
                );
                match output {
                    Ok(output) => {
                        let (samples, pause) = repetition(tone);
                        if let Err(error) = play(&samples, pause, output, &stopped, repeat) {
                            tracing::warn!(error = format!("{error:#}"), "stopped ringing");
                        }
                    }
                    Err(error) => tracing::warn!(
                        error = format!("{error:#}"),
                        "could not open the speakers to ring"
                    ),
                }
            })
            .context("could not start ringing")?;
        Ok(Self { stop })
    }
}

impl Drop for Ringer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// 20 ms at a time.
const CHUNK: usize = RATE as usize / 50 * 2;

fn play(
    samples: &[i16],
    pause: usize,
    mut output: Output<i16>,
    stop: &AtomicBool,
    repeat: bool,
) -> Result<()> {
    const QUIET: [i16; CHUNK] = [0; CHUNK];
    let pause = if repeat { pause } else { 0 };
    loop {
        let silence = (0..pause)
            .step_by(CHUNK)
            .map(|at| &QUIET[..(pause - at).min(CHUNK)]);
        let chunks = samples.chunks(CHUNK).chain(silence);
        for chunk in chunks {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            output.write(chunk)?;
        }
        if !repeat {
            return output.drain().context("could not finish the ring preview");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_set_rings_then_pauses_without_clipping() {
        for set in SoundSet::ALL {
            for tone in Tone::ALL {
                let samples = pattern(set, tone);
                let seconds = samples.len() as f32 / 2.0 / RATE as f32;
                assert!(
                    seconds > 0.5 && seconds < REPETITION as f32 - 0.5,
                    "{set:?} {tone:?} lasts {seconds} s"
                );
                let peak = samples
                    .iter()
                    .map(|sample| f32::from(sample.unsigned_abs()) / f32::from(i16::MAX))
                    .fold(0.0f32, f32::max);
                assert!(peak > 0.1 && peak < 0.5, "{set:?} {tone:?} peaks at {peak}");
            }
        }
    }

    #[test]
    fn a_missing_file_rings_with_the_tone() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("ring.pcm");
        let custom = |gapless| {
            let file = file.clone();
            set_custom([Some(Custom { file, gapless }), None]);
            repetition(Tone::Incoming)
        };
        assert!(custom(false).0.len() > 4, "the tone");
        std::fs::write(&file, [1, 0, 255, 255]).unwrap();
        let (samples, pause) = custom(false);
        assert_eq!(*samples, [1, -1]);
        assert_eq!(pause, REPETITION * RATE as usize * 2 - 2);
        assert_eq!(custom(true).1, 0);
        set_custom([None, None]);
    }
}
