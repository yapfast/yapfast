//! Bundled WAV cues for calls, streams and messages, in six sound sets.

use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use serde::{Deserialize, Serialize};

use crate::audio_io::Output;
pub use crate::audio_io::RATE;

/// The instrument every sound plays on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundSet {
    /// A recorded kalimba's pluck.
    #[default]
    NewKalimba,
    /// A muffled piano.
    Felt,
    /// A low marimba under a soft mallet.
    Marimba,
    /// A mellow electric piano.
    Rhodes,
    /// Three sine waves a little apart, which shimmer.
    Glow,
    /// A recorded breathy wooden flute, shaped into a struck note.
    Flute,
}

impl SoundSet {
    /// In the order Settings lists them, which `layout.json` doesn't depend on.
    pub const ALL: [Self; 6] = [
        Self::NewKalimba,
        Self::Felt,
        Self::Marimba,
        Self::Rhodes,
        Self::Glow,
        Self::Flute,
    ];
}

/// What a sound announces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    /// Someone, this account included, joined the call this account is in.
    Join,
    /// Someone else left that call.
    Leave,
    Mute,
    Unmute,
    Deafen,
    Undeafen,
    /// A message that notifies.
    Message,
    /// A message that mentions this account.
    Mention,
    /// Someone else started watching this account's stream, or the one it
    /// watches.
    ViewerJoin,
    /// Someone else stopped watching it.
    ViewerLeave,
    /// Someone else in the call started streaming.
    StreamStart,
    /// Someone else stopped streaming, staying in the call.
    StreamStop,
    /// Push-to-talk started transmitting.
    PttActivate,
    /// Push-to-talk stopped transmitting.
    PttDeactivate,
    ActivityStart,
    UserMoved,
    VoiceDisconnected,
    CurrentChannel,
}

/// One replacement supplied by the active theme. Several files take turns,
/// so repeated events do not always sound identical.
#[derive(Clone)]
pub struct ThemedSound {
    pub samples: Vec<Arc<[i16]>>,
    pub volume: f32,
}

static THEMED: LazyLock<RwLock<HashMap<Sound, ThemedSound>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static NEXT_THEMED: AtomicUsize = AtomicUsize::new(0);

/// Replaces Yapfast's event sounds with the active theme's decoded files.
/// An empty map restores the selected built-in sound set.
pub fn set_themed(sounds: HashMap<Sound, ThemedSound>) {
    if let Ok(mut themed) = THEMED.write() {
        *themed = sounds;
    }
}

fn themed(sound: Sound) -> Option<(Arc<[i16]>, f32)> {
    let themed = THEMED.read().ok()?;
    let choice = themed.get(&sound)?;
    if choice.samples.is_empty() {
        return None;
    }
    let index = NEXT_THEMED.fetch_add(1, Ordering::Relaxed) % choice.samples.len();
    Some((choice.samples[index].clone(), choice.volume))
}

impl Sound {
    pub const ALL: [Self; 18] = [
        Self::Join,
        Self::Leave,
        Self::Mute,
        Self::Unmute,
        Self::Deafen,
        Self::Undeafen,
        Self::Message,
        Self::Mention,
        Self::ViewerJoin,
        Self::ViewerLeave,
        Self::StreamStart,
        Self::StreamStop,
        Self::PttActivate,
        Self::PttDeactivate,
        Self::ActivityStart,
        Self::UserMoved,
        Self::VoiceDisconnected,
        Self::CurrentChannel,
    ];
}

macro_rules! bundled_wav {
    ($set:expr, $file:literal) => {
        match $set {
            SoundSet::NewKalimba => {
                include_bytes!(concat!("../../../assets/sounds/new-kalimba/", $file))
            }
            SoundSet::Felt => include_bytes!(concat!("../../../assets/sounds/felt/", $file)),
            SoundSet::Marimba => include_bytes!(concat!("../../../assets/sounds/marimba/", $file)),
            SoundSet::Rhodes => include_bytes!(concat!("../../../assets/sounds/rhodes/", $file)),
            SoundSet::Glow => include_bytes!(concat!("../../../assets/sounds/glow/", $file)),
            SoundSet::Flute => include_bytes!(concat!("../../../assets/sounds/flute/", $file)),
        }
    };
}

fn builtin_file(set: SoundSet, sound: Sound) -> &'static [u8] {
    match sound {
        Sound::Join => bundled_wav!(set, "user-join.wav"),
        Sound::Leave => bundled_wav!(set, "user-leave.wav"),
        Sound::Mute => bundled_wav!(set, "mute.wav"),
        Sound::Unmute => bundled_wav!(set, "unmute.wav"),
        Sound::Deafen => bundled_wav!(set, "deafen.wav"),
        Sound::Undeafen => bundled_wav!(set, "undeafen.wav"),
        Sound::Message => bundled_wav!(set, "message.wav"),
        Sound::Mention => bundled_wav!(set, "mention.wav"),
        Sound::ViewerJoin => bundled_wav!(set, "viewer-join.wav"),
        Sound::ViewerLeave => bundled_wav!(set, "viewer-leave.wav"),
        Sound::StreamStart => bundled_wav!(set, "screen-share-on.wav"),
        Sound::StreamStop => bundled_wav!(set, "screen-share-off.wav"),
        Sound::PttActivate => bundled_wav!(set, "ptt-start.wav"),
        Sound::PttDeactivate => bundled_wav!(set, "ptt-stop.wav"),
        Sound::ActivityStart => bundled_wav!(set, "activity-start.wav"),
        Sound::UserMoved => bundled_wav!(set, "user-moved.wav"),
        Sound::VoiceDisconnected => bundled_wav!(set, "voice-disconnected.wav"),
        Sound::CurrentChannel => bundled_wav!(set, "current-channel.wav"),
    }
}

pub(crate) fn ring_file(set: SoundSet, tone: crate::ring::Tone) -> &'static [u8] {
    match tone {
        crate::ring::Tone::Incoming => bundled_wav!(set, "incoming-ring.wav"),
        crate::ring::Tone::Outgoing => bundled_wav!(set, "outgoing-ring.wav"),
    }
}

/// Bundled files use a 44-byte PCM WAV header and 48 kHz stereo i16 samples.
pub(crate) fn wav_samples(file: &[u8]) -> impl ExactSizeIterator<Item = i16> + '_ {
    file[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
}

/// A volume slider's percentage, up to 200%, as a gain. Loudness is heard on a
/// log scale, so the square spreads quiet settings along more of the slider.
/// At 200% the loudest sounds reach full scale.
pub fn gain(percent: u8) -> f32 {
    (f32::from(percent.min(200)) / 100.0).powi(2)
}

/// Plays `sound` once on `speaker`, a device id as in [`crate::voice::State`],
/// or the default output, at `volume` from [`gain`]. It's played on a
/// thread of its own, and overlaps any sound still playing.
pub fn play(set: SoundSet, sound: Sound, volume: f32, speaker: Option<&str>) {
    if volume <= 0.0 {
        return;
    }
    if let Some((samples, themed_volume)) = themed(sound) {
        play_decoded(samples, volume * themed_volume, speaker);
        return;
    }
    let speaker: Option<Arc<str>> = speaker.map(Into::into);
    let started = std::thread::Builder::new()
        .name("yapfast-sound".into())
        .spawn(move || {
            let samples = wav_samples(builtin_file(set, sound))
                .map(|sample| f32::from(sample) / f32::from(i16::MAX) * volume);
            if let Err(error) = play_samples(samples, speaker.as_deref()) {
                tracing::warn!(
                    error = format!("{error:#}"),
                    ?sound,
                    "could not play a sound"
                );
            }
        });
    if let Err(error) = started {
        tracing::warn!(%error, "could not start a sound");
    }
}

/// How many decoded sounds play at once; more are dropped, so a pointer
/// sweeping across buttons can't pile up streams.
const MOST_AT_ONCE: usize = 4;

static PLAYING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Plays shared, decoded 48 kHz interleaved stereo at `volume` from [`gain`].
/// Dropped while [`MOST_AT_ONCE`] are still playing.
pub fn play_decoded(samples: Arc<[i16]>, volume: f32, speaker: Option<&str>) {
    use std::sync::atomic::Ordering;
    if volume <= 0.0 {
        return;
    }
    if PLAYING.fetch_add(1, Ordering::AcqRel) >= MOST_AT_ONCE {
        PLAYING.fetch_sub(1, Ordering::AcqRel);
        return;
    }
    let speaker: Option<Arc<str>> = speaker.map(Into::into);
    let started = std::thread::Builder::new()
        .name("yapfast-sound".into())
        .spawn(move || {
            let scaled = samples
                .iter()
                .map(|sample| f32::from(*sample) / f32::from(i16::MAX) * volume);
            if let Err(error) = play_samples(scaled, speaker.as_deref()) {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "could not play a decoded sound"
                );
            }
            PLAYING.fetch_sub(1, Ordering::AcqRel);
        });
    if let Err(error) = started {
        PLAYING.fetch_sub(1, Ordering::AcqRel);
        tracing::warn!(%error, "could not start a sound");
    }
}

/// Plays a sound file a plugin carries in place of one of these, at `volume`
/// from [`gain`] on `speaker`, as [`play`] plays its own: decoded and played
/// on a thread of its own, so the window never waits for either.
#[cfg(feature = "plugins")]
pub fn play_replaced(file: Vec<u8>, volume: f32, speaker: Option<&str>) {
    if volume <= 0.0 {
        return;
    }
    let speaker: Option<Arc<str>> = speaker.map(Into::into);
    let started = std::thread::Builder::new()
        .name("yapfast-sound".into())
        .spawn(move || {
            // Decoded once and kept, so a sound a plugin put in place of a
            // message's isn't decoded again for each message.
            let played = crate::plugins::audio::decoded(&file).and_then(|decoded| {
                let samples = decoded
                    .iter()
                    .map(|sample| f32::from(*sample) / f32::from(i16::MAX) * volume);
                play_samples(samples, speaker.as_deref())
            });
            if let Err(error) = played {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "could not play a plugin's sound"
                );
            }
        });
    if let Err(error) = started {
        tracing::warn!(%error, "could not start a sound");
    }
}

/// The name a manifest's `sounds` gives a sound, one of
/// `yapfast_plugin_api::account::SOUND_EVENTS`.
pub fn event_name(sound: Sound) -> &'static str {
    match sound {
        Sound::Join => "join",
        Sound::Leave => "leave",
        Sound::Mute => "mute",
        Sound::Unmute => "unmute",
        Sound::Deafen => "deafen",
        Sound::Undeafen => "undeafen",
        Sound::Message => "message",
        Sound::Mention => "mention",
        Sound::ViewerJoin => "viewer_join",
        Sound::ViewerLeave => "viewer_leave",
        Sound::StreamStart => "stream_start",
        Sound::StreamStop => "stream_stop",
        Sound::PttActivate => "ptt_activate",
        Sound::PttDeactivate => "ptt_deactivate",
        Sound::ActivityStart => "activity_start",
        Sound::UserMoved => "user_moved",
        Sound::VoiceDisconnected => "voice_disconnected",
        Sound::CurrentChannel => "current_channel",
    }
}

/// Plays interleaved stereo samples to the end.
fn play_samples(
    mut samples: impl ExactSizeIterator<Item = f32>,
    speaker: Option<&str>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    // Speakers that are gone play on the default ones.
    let mut output = Output::<i16>::open_or_default(speaker, "Sound", RATE, 2, None)
        .context("could not open the speakers")?;
    let mut chunk = [0i16; RATE as usize / 50 * 2];
    while samples.len() > 0 {
        let filled = samples.len().min(chunk.len());
        let part = &mut chunk[..filled];
        for (sample, value) in part.iter_mut().zip(&mut samples) {
            *sample = (value.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        }
        output.write(part).context("could not play")?;
    }
    output.drain().context("could not finish playing")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_short_quiet_and_fade_out() {
        let mut cues = std::collections::HashSet::new();
        for set in SoundSet::ALL {
            for tone in crate::ring::Tone::ALL {
                assert!(cues.insert(ring_file(set, tone)), "{set:?} {tone:?}");
            }
            for sound in Sound::ALL {
                let file = builtin_file(set, sound);
                assert!(cues.insert(file), "{set:?} {sound:?}");
                assert_eq!(&file[8..16], b"WAVEfmt ");
                assert_eq!(
                    &file[20..36],
                    &[1, 0, 2, 0, 128, 187, 0, 0, 0, 238, 2, 0, 4, 0, 16, 0]
                );
                assert_eq!(&file[36..40], b"data");
                let samples: Vec<_> = wav_samples(file)
                    .map(|s| f32::from(s) / f32::from(i16::MAX))
                    .collect();
                let seconds = samples.len() as f32 / 2.0 / RATE as f32;
                assert!(
                    (0.2..1.5).contains(&seconds),
                    "{set:?} {sound:?} lasts {seconds} s"
                );
                let peak = samples
                    .iter()
                    .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
                assert!(
                    (0.05..=0.251).contains(&peak),
                    "{set:?} {sound:?} peaks at {peak}"
                );
                assert!(
                    samples[samples.len() - 2..].iter().all(|s| s.abs() < 1e-4),
                    "{set:?} {sound:?} ends silent"
                );
                assert!(
                    samples[..2].iter().all(|s| s.abs() < 1e-3),
                    "{set:?} {sound:?} starts without a click"
                );
            }
        }
    }

    #[test]
    fn volume_follows_the_square_of_the_slider() {
        assert_eq!(gain(0), 0.0);
        assert_eq!(gain(100), 1.0);
        assert!((gain(50) - 0.25).abs() < 1e-6);
        assert_eq!(gain(200), 4.0);
        assert_eq!(gain(255), 4.0);
        // Twice as loud as their peak is full scale, and no further.
        let peak = wav_samples(builtin_file(SoundSet::Felt, Sound::Join))
            .map(|sample| f32::from(sample.unsigned_abs()) / f32::from(i16::MAX))
            .fold(0.0, f32::max);
        assert!(peak * gain(200) <= 1.0 + 1e-3);
    }
}

#[cfg(test)]
mod plugin_names {
    use super::*;

    #[test]
    fn every_sound_has_the_name_a_manifest_writes() {
        for sound in Sound::ALL {
            assert!(
                yapfast_plugin_api::account::SOUND_EVENTS.contains(&event_name(sound)),
                "{sound:?}"
            );
        }
        assert_eq!(
            yapfast_plugin_api::account::SOUND_EVENTS.len(),
            Sound::ALL.len()
        );
    }
}
