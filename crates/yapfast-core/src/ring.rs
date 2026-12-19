//! The sounds of a DM call ringing: an incoming call's ring, and the
//! ringback heard while ringing someone else. Each repeats until dropped,
//! on the speakers chosen for calls.

use std::{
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

static BUILTIN: std::sync::RwLock<SoundSet> = std::sync::RwLock::new(SoundSet::NewKalimba);

/// Selects the bundled ring and ringback for later calls and previews.
pub fn set_builtin(set: SoundSet) {
    if let Ok(mut builtin) = BUILTIN.write() {
        *builtin = set;
    }
}

fn pattern(set: SoundSet, tone: Tone) -> Arc<[i16]> {
    sounds::wav_samples(sounds::ring_file(set, tone)).collect()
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

/// The user's own files for the ring and ringback, as 48 kHz interleaved
/// stereo, ahead of a theme's; none rings as without them.
static CUSTOM: std::sync::RwLock<[Option<Arc<[i16]>>; 2]> = std::sync::RwLock::new([None, None]);

/// Rings with the user's own files, incoming then outgoing, from the next
/// ring or preview on.
pub fn set_custom(tones: [Option<Arc<[i16]>>; 2]) {
    if let Ok(mut custom) = CUSTOM.write() {
        *custom = tones;
    }
}

/// One repetition of what rings for `tone`, and the silence after it: the
/// user's file, padded to the tone's three seconds, a theme's sound, or the
/// tone.
fn repetition(tone: Tone) -> (Arc<[i16]>, usize) {
    if let Some(samples) = CUSTOM
        .read()
        .ok()
        .and_then(|custom| custom[tone as usize].clone())
    {
        let pause = (3 * RATE as usize * 2).saturating_sub(samples.len());
        return (samples, pause);
    }
    if let Some(samples) = THEMED
        .read()
        .ok()
        .and_then(|themed| themed[tone as usize].clone())
    {
        return (samples, 0);
    }
    let set = BUILTIN.read().map(|builtin| *builtin).unwrap_or_default();
    (pattern(set, tone), 0)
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
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn each_set_has_distinct_tones_that_end_quietly() {
        let mut tones = HashSet::new();
        for (set, tone) in SoundSet::ALL
            .into_iter()
            .flat_map(|set| Tone::ALL.map(|tone| (set, tone)))
        {
            assert!(
                tones.insert(sounds::ring_file(set, tone)),
                "{set:?} {tone:?}"
            );
            let samples = pattern(set, tone);
            assert_eq!(samples.len(), 3 * RATE as usize * 2);
            let peak = samples
                .iter()
                .map(|sample| f32::from(sample.unsigned_abs()) / f32::from(i16::MAX))
                .fold(0.0f32, f32::max);
            assert!(peak > 0.1 && peak < 1.0, "{tone:?} peaks at {peak}");
            let tail = &samples[samples.len() - RATE as usize * 2..];
            assert!(
                tail.iter().all(|sample| *sample == 0),
                "{tone:?} ends quiet"
            );
        }
    }
}
