//! Where plugins' sounds play: one stream of the speakers, opened by the first
//! sound and kept while sounds come, which mixes every sound playing into it.
//!
//! A browser plays an `Audio` element the same way: its output stream is
//! shared and stays open for a few seconds after the last sound, and a new
//! sound is mixed into it rather than opening a connection to the sound
//! server and a stream of its own, as each plugin sound here used to, with a
//! thread of its own. While nothing plays, nothing is written, so a sound that
//! comes then starts at once instead of behind a queue of silence; one that
//! comes while others play is mixed in at the next piece.

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::Duration,
};

use crate::audio_io::{Output, RATE};

/// Frames mixed at a time: 5 ms, so a sound waits at most this long to be
/// mixed in.
pub(super) const PIECE: usize = RATE as usize / 200;

/// How much the stream keeps queued ahead of what plays while sounds play:
/// what a sound that comes then waits for after it is mixed in. 10 ms, two
/// pieces: a key's click lands with the key, and the thread runs at the
/// audio threads' priority so a busy machine doesn't leave a gap. A stream
/// that names no queue gets the sound server's default.
pub(super) const QUEUE: Duration = Duration::from_millis(10);

/// How long the stream stays open with nothing playing, as a browser keeps
/// its output open a few seconds after the last sound, so the next key press
/// doesn't open it again.
const LINGER: Duration = Duration::from_secs(5);

/// The most sounds of one plugin that play at once. A browser sets no number
/// on `Audio` elements a page plays; a plugin that asks for more than this
/// is playing a sound per event faster than they end, and its oldest stops
/// so the newest plays, as KeyboardSounds restarts a playing one when every
/// player of its pack is busy. KeyboardSounds itself keeps at most three of
/// each sound in its pack, 15 for osu!'s keys.
pub(super) const MOST_OF_ONE_PLUGIN: usize = 32;

/// The most sounds playing at once from every plugin together: the bound on
/// the work of mixing each 5 ms piece (each sound is one read of shared
/// samples, so 64 are well under a millisecond of work). Past it, the oldest
/// sound of all stops.
pub(super) const MOST_AT_ONCE: usize = 64;

/// One sound playing.
struct Voice {
    plugin: Arc<str>,
    samples: Arc<[i16]>,
    /// The next frame to play.
    at: usize,
    gain: f32,
}

#[derive(Default)]
struct Mixing {
    /// Oldest first.
    voices: VecDeque<Voice>,
    /// Whether the thread that writes the stream is running.
    running: bool,
}

static MIXING: Mutex<Mixing> = Mutex::new(Mixing {
    voices: VecDeque::new(),
    running: false,
});

/// Wakes the stream's thread when a sound comes while it waits.
static WOKEN: Condvar = Condvar::new();

fn mixing() -> std::sync::MutexGuard<'static, Mixing> {
    MIXING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Adds a sound to what plays, starting the stream when none is open.
pub(super) fn start(plugin: &str, samples: Arc<[i16]>, gain: f32) -> anyhow::Result<()> {
    let mut mixing = mixing();
    add(&mut mixing.voices, plugin, samples, gain);
    WOKEN.notify_one();
    if !mixing.running {
        mixing.running = true;
        let spawned = std::thread::Builder::new()
            .name("yapfast-plugin-sounds".into())
            .spawn(run);
        if let Err(error) = spawned {
            mixing.running = false;
            mixing.voices.clear();
            return Err(anyhow::Error::from(error).context("could not start the sounds' thread"));
        }
    }
    Ok(())
}

/// Puts a sound in `voices`, stopping the plugin's oldest when it already
/// plays [`MOST_OF_ONE_PLUGIN`], and the oldest of all at [`MOST_AT_ONCE`].
fn add(voices: &mut VecDeque<Voice>, plugin: &str, samples: Arc<[i16]>, gain: f32) {
    let own = voices
        .iter()
        .filter(|voice| &*voice.plugin == plugin)
        .count();
    if own >= MOST_OF_ONE_PLUGIN
        && let Some(oldest) = voices.iter().position(|voice| &*voice.plugin == plugin)
    {
        voices.remove(oldest);
    }
    if voices.len() >= MOST_AT_ONCE {
        voices.pop_front();
    }
    voices.push_back(Voice {
        plugin: plugin.into(),
        samples,
        at: 0,
        gain,
    });
}

/// Stops every sound `plugin` plays, as a page's sounds stop when it goes.
pub(super) fn stop(plugin: &str) {
    mixing().voices.retain(|voice| &*voice.plugin != plugin);
}

/// Mixes the next piece of every voice into `out`, interleaved stereo, and
/// lets the voices that ended go. Whether anything played.
fn mix(voices: &mut VecDeque<Voice>, out: &mut [f32]) -> bool {
    out.fill(0.0);
    let frames = out.len() / 2;
    for voice in voices.iter_mut() {
        let from = voice.at * 2;
        let to = (from + frames * 2).min(voice.samples.len());
        let scale = voice.gain / 32_768.0;
        for (out, sample) in out.iter_mut().zip(&voice.samples[from.min(to)..to]) {
            *out += f32::from(*sample) * scale;
        }
        voice.at += frames;
    }
    let playing = !voices.is_empty();
    voices.retain(|voice| voice.at * 2 < voice.samples.len());
    playing
}

/// The stream's thread: mixes a piece and writes it (which waits while
/// [`QUEUE`] is full, and so keeps time with the speakers) while sounds play;
/// waits for the next sound while none does, and ends once none has come for
/// [`LINGER`].
fn run() {
    crate::audio_io::raise_thread_priority("plugin sounds");
    let mut output = match Output::<f32>::open(None, "Plugin sounds", RATE, 2, Some(QUEUE)) {
        Ok(output) => output,
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "could not play a plugin's sound"
            );
            let mut mixing = mixing();
            mixing.voices.clear();
            mixing.running = false;
            return;
        }
    };
    let mut piece = [0.0f32; PIECE * 2];
    // A queue's worth of silence: written once as the last sound ends, so
    // a stream that waits for a full queue before it plays (PulseAudio's
    // prebuffer, WASAPI's start) plays a sound shorter than the queue too.
    let silence = vec![0.0f32; (RATE as usize * QUEUE.as_millis() as usize / 1_000) * 2];
    loop {
        let mut mixing = mixing();
        if mixing.voices.is_empty() {
            drop(mixing);
            if let Err(error) = output.write(&silence) {
                stopped(&error);
                return;
            }
            let (waited, _) = WOKEN
                .wait_timeout_while(self::mixing(), LINGER, |mixing| mixing.voices.is_empty())
                .unwrap_or_else(PoisonError::into_inner);
            mixing = waited;
            if mixing.voices.is_empty() {
                mixing.running = false;
                break;
            }
        }
        mix(&mut mixing.voices, &mut piece);
        drop(mixing);
        for sample in &mut piece {
            *sample = sample.clamp(-1.0, 1.0);
        }
        if let Err(error) = output.write(&piece) {
            stopped(&error);
            return;
        }
    }
    // What was written still plays out; nothing new came while it did.
    let _ = output.drain();
}

/// The stream failed: what played is dropped, and the next sound opens it
/// again.
fn stopped(error: &anyhow::Error) {
    tracing::warn!(
        error = format!("{error:#}"),
        "stopped playing plugins' sounds"
    );
    let mut mixing = mixing();
    mixing.voices.clear();
    mixing.running = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(frames: usize, value: i16) -> Arc<[i16]> {
        vec![value; frames * 2].into()
    }

    #[test]
    fn a_sound_is_mixed_in_from_the_next_piece() {
        let mut voices = VecDeque::new();
        let mut piece = [0.0f32; PIECE * 2];
        assert!(!mix(&mut voices, &mut piece), "nothing plays");
        add(&mut voices, "a", sound(PIECE + 10, 16_384), 1.0);
        assert!(mix(&mut voices, &mut piece));
        // Its first frame is the piece's first: no wait inside the mixer.
        assert!((piece[0] - 0.5).abs() < 0.001 && (piece[1] - 0.5).abs() < 0.001);
        assert!(mix(&mut voices, &mut piece));
        assert!(piece[19] > 0.4 && piece[20] == 0.0, "10 frames were left");
        assert!(voices.is_empty(), "an ended sound goes");
    }

    #[test]
    fn sounds_overlap_and_each_has_its_own_volume() {
        let mut voices = VecDeque::new();
        let mut piece = [0.0f32; PIECE * 2];
        add(&mut voices, "a", sound(PIECE, 8_192), 1.0);
        add(&mut voices, "a", sound(PIECE, 8_192), 0.5);
        mix(&mut voices, &mut piece);
        assert!((piece[0] - 0.375).abs() < 0.001, "{}", piece[0]);
    }

    /// Rapid plays are never refused: past what one plugin may play at once,
    /// its oldest stops for the newest; another plugin's sounds play on.
    #[test]
    fn a_plugin_past_its_most_loses_its_oldest_not_the_newest() {
        let mut voices = VecDeque::new();
        add(&mut voices, "other", sound(100, 1), 1.0);
        for press in 0..MOST_OF_ONE_PLUGIN + 5 {
            add(&mut voices, "keys", sound(100, press as i16), 1.0);
        }
        let keys: Vec<i16> = voices
            .iter()
            .filter(|voice| &*voice.plugin == "keys")
            .map(|voice| voice.samples[0])
            .collect();
        assert_eq!(keys.len(), MOST_OF_ONE_PLUGIN);
        assert_eq!(keys[0], 5, "the five oldest stopped");
        assert_eq!(*keys.last().unwrap(), MOST_OF_ONE_PLUGIN as i16 + 4);
        assert!(voices.iter().any(|voice| &*voice.plugin == "other"));
    }

    #[test]
    fn every_plugin_together_stays_under_the_bound() {
        let mut voices = VecDeque::new();
        for plugin in 0..MOST_AT_ONCE * 2 {
            add(&mut voices, &plugin.to_string(), sound(10, 1), 1.0);
        }
        assert_eq!(voices.len(), MOST_AT_ONCE);
        assert_eq!(&*voices[0].plugin, MOST_AT_ONCE.to_string());
    }
}
