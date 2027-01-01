//! A plugin's own sound, and its words through the OS's speech.
//!
//! A plugin's sound plays as a browser plays an `Audio` element, which is what
//! the plugins ported here handed theirs to: decoded once and kept by its
//! contents ([`decoded`], and [`load`] for a sound a plugin names and plays
//! again), then mixed into one stream of the speakers that every plugin's
//! sounds share ([`mixer`]), so a sound per key press starts within a few
//! milliseconds and as many overlap as come. Nothing on the interface thread
//! waits for a sound to play.
//!
//! The sound is whatever the plugin brings: a WAV file read here in any of the
//! common codings, and, in a build with Discord's media stack, the MP3 and Ogg
//! the soundboard plays too. Speech is the operating system's own voice, so
//! there is nothing to ship and nothing to configure: `spd-say` on the desktop
//! Linux uses, `say` on macOS, and SAPI through PowerShell on Windows.

use std::{
    collections::HashMap,
    process::{Command, Stdio},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::audio_io::{Output, RATE};

mod mixer;
mod wav;

/// The longest a plugin's sound may play. A sound longer than this is cut
/// where it is: a plugin is a notification, not a player.
pub const LONGEST_SECONDS: usize = 10;

/// The most a plugin may hand over as speech, in characters, so `audio.speak`
/// cannot read a book aloud with one call.
pub const MAX_SPEECH_CHARS: usize = 1_000;

/// The decoded sound one plugin keeps loaded with `audio.load`: 32 MiB, about
/// 17 sounds of the 10 seconds a sound may last, or thousands of clicks. Past
/// it, the plugin's least lately played sound is let go, and its name is an
/// error until it is loaded again. A memory bound, not a policy: the sounds
/// sit in the app's memory, decoded.
pub const MOST_LOADED_BYTES: usize = 32 << 20;

/// The decoded sounds kept for files played without `audio.load`, from every
/// plugin together, so the same bytes played again aren't decoded again: the
/// least lately played go past 32 MiB.
const MOST_KEPT_BYTES: usize = 32 << 20;

/// A file's SHA-256: what a decoded sound is kept by, and, written in hex,
/// the name `audio.load` gives it.
type Hash = [u8; 32];

/// A decoded sound kept.
struct Kept {
    samples: Arc<[i16]>,
    /// The plugins that loaded it, for whom it stays while they run.
    loaded_by: Vec<String>,
    /// When it was last played or loaded, as [`Cache::clock`] counts.
    used: u64,
}

#[derive(Default)]
struct Cache {
    kept: HashMap<Hash, Kept>,
    clock: u64,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hash(data: &[u8]) -> Hash {
    Sha256::digest(data).into()
}

fn name(hash: &Hash) -> String {
    use std::fmt::Write;
    hash.iter()
        .fold(String::with_capacity(64), |mut name, byte| {
            let _ = write!(name, "{byte:02x}");
            name
        })
}

fn named(sound: &str) -> Option<Hash> {
    if sound.len() != 64 || !sound.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut hash = [0u8; 32];
    for (at, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&sound[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(hash)
}

impl Cache {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// Lets the least lately played go: each plugin's loaded sounds past
    /// [`MOST_LOADED_BYTES`], then the sounds no plugin loaded past
    /// [`MOST_KEPT_BYTES`].
    fn trim(&mut self) {
        let size = |kept: &Kept| kept.samples.len() * 2;
        let mut plugins: Vec<String> = self
            .kept
            .values()
            .flat_map(|kept| kept.loaded_by.iter().cloned())
            .collect();
        plugins.sort();
        plugins.dedup();
        for plugin in plugins {
            let mut own: Vec<(u64, Hash, usize)> = self
                .kept
                .iter()
                .filter(|(_, kept)| kept.loaded_by.contains(&plugin))
                .map(|(hash, kept)| (kept.used, *hash, size(kept)))
                .collect();
            own.sort_unstable();
            let mut total: usize = own.iter().map(|(_, _, size)| size).sum();
            for (_, hash, size) in own {
                if total <= MOST_LOADED_BYTES {
                    break;
                }
                if let Some(kept) = self.kept.get_mut(&hash) {
                    kept.loaded_by.retain(|by| *by != plugin);
                }
                total -= size;
            }
        }
        let mut loose: Vec<(u64, Hash, usize)> = self
            .kept
            .iter()
            .filter(|(_, kept)| kept.loaded_by.is_empty())
            .map(|(hash, kept)| (kept.used, *hash, size(kept)))
            .collect();
        loose.sort_unstable();
        let mut total: usize = loose.iter().map(|(_, _, size)| size).sum();
        for (_, hash, size) in loose {
            if total <= MOST_KEPT_BYTES {
                break;
            }
            self.kept.remove(&hash);
            total -= size;
        }
    }
}

/// `data` decoded, from the cache when the same bytes were decoded before,
/// and kept there, loaded for `plugin` when it is given.
fn kept(data: &[u8], plugin: Option<&str>) -> Result<(Hash, Arc<[i16]>)> {
    let hash = hash(data);
    let found = {
        let mut cache = cache();
        let used = cache.tick();
        cache.kept.get_mut(&hash).map(|kept| {
            kept.used = used;
            kept.samples.clone()
        })
    };
    // Decoded with the cache let go, so one plugin's long file doesn't hold
    // up another's click.
    let samples = match found {
        Some(samples) => samples,
        None => Arc::from(decode(data)?),
    };
    let mut cache = cache();
    let used = cache.tick();
    let kept = cache.kept.entry(hash).or_insert_with(|| Kept {
        samples: samples.clone(),
        loaded_by: Vec::new(),
        used,
    });
    if let Some(plugin) = plugin
        && !kept.loaded_by.iter().any(|by| by == plugin)
    {
        kept.loaded_by.push(plugin.to_owned());
    }
    cache.trim();
    Ok((hash, samples))
}

/// A sound file decoded into 48 kHz interleaved stereo, kept by its contents
/// so the same file played again is only mixed in: what a sound a plugin put
/// in place of one of the app's plays from too.
pub fn decoded(data: &[u8]) -> Result<Arc<[i16]>> {
    kept(data, None).map(|(_, samples)| samples)
}

/// Decodes a sound file into 48 kHz interleaved stereo.
pub fn decode(data: &[u8]) -> Result<Vec<i16>> {
    let samples = if data.starts_with(b"RIFF") {
        match wav::decode(data) {
            Ok(Some(samples)) => samples,
            // A WAV coded in a way only the media stack reads (ADPCM, GSM
            // ...), as a browser reads it through FFmpeg.
            Ok(None) => other(data)
                .context("this WAV file's sound is coded in a way Yapfast doesn't read")?,
            Err(error) => return Err(error),
        }
    } else {
        other(data)?
    };
    if samples.is_empty() {
        bail!("the sound is empty");
    }
    Ok(cut(samples))
}

/// A sound file that isn't a WAV: whatever the build's decoder reads.
#[cfg(feature = "discord")]
fn other(data: &[u8]) -> Result<Vec<i16>> {
    // The soundboard's own decoder, which is how a soundboard sound, an MP3 or
    // an Ogg becomes what the speakers take. FFmpeg's MP3 reader trims the
    // encoder's delay and padding its LAME or Xing header gives, as a
    // browser's does.
    crate::soundboard::decode(data)
}

#[cfg(not(feature = "discord"))]
fn other(_data: &[u8]) -> Result<Vec<i16>> {
    bail!("this build reads only WAV files: it carries no other sound decoder")
}

/// What `audio.load` answers: the sound's name for `audio.play`, and how long
/// it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub sound: String,
    pub duration_ms: u64,
}

/// Decodes a plugin's sound and keeps it for the plugin, which then plays it
/// by the name this answers, as a browser's `Audio` with `preload` loads its
/// file before the first play.
pub fn load(plugin: &str, data: &[u8]) -> Result<Loaded> {
    let (hash, samples) = kept(data, Some(plugin))?;
    Ok(Loaded {
        sound: name(&hash),
        duration_ms: (samples.len() / 2) as u64 * 1_000 / u64::from(RATE),
    })
}

/// A sound file, played at `volume` from [`crate::sounds::gain`], as it is
/// when that is absent.
///
/// The sound is decoded before this answers (unless the same bytes were),
/// so a plugin is told when what it brought isn't a sound Yapfast can play;
/// nothing waits for it to end.
pub fn play(plugin: &str, data: &[u8], volume: Option<u8>) -> Result<()> {
    let samples = decoded(data)?;
    start(plugin, samples, volume)
}

/// A sound [`load`] kept for `plugin`, by the name it answered.
pub fn play_loaded(plugin: &str, sound: &str, volume: Option<u8>) -> Result<()> {
    let samples = named(sound).and_then(|hash| {
        let mut cache = cache();
        let used = cache.tick();
        cache
            .kept
            .get_mut(&hash)
            .filter(|kept| kept.loaded_by.iter().any(|by| by == plugin))
            .map(|kept| {
                kept.used = used;
                kept.samples.clone()
            })
    });
    let Some(samples) = samples else {
        bail!("`{sound}` isn't a sound this plugin has loaded: `audio.load` it again");
    };
    start(plugin, samples, volume)
}

fn start(plugin: &str, samples: Arc<[i16]>, volume: Option<u8>) -> Result<()> {
    let gain = crate::sounds::gain(volume.unwrap_or(100));
    if gain <= 0.0 {
        return Ok(());
    }
    mixer::start(plugin, samples, gain)
}

/// A plugin that stopped: its sounds stop, as a page's do when it goes, and
/// what it loaded is let go.
pub fn forget(plugin: &str) {
    mixer::stop(plugin);
    let mut cache = cache();
    for kept in cache.kept.values_mut() {
        kept.loaded_by.retain(|by| by != plugin);
    }
    cache.trim();
}

/// Which listen-back plays now: each new one, and each stop, counts it on,
/// and a playing one that sees it move stops at its next piece.
static LISTENING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Plays one of a plugin's recordings to its end on the default output, so
/// the person hears it before it is sent (`microphone.play`), at `volume`
/// from 0 to 100. One plays at a time: a new one stops the last.
///
/// Unlike a plugin's sound it isn't cut at [`LONGEST_SECONDS`], and it isn't
/// held whole: an Opus recording is decoded a piece at a time as it plays,
/// and a WAV one is read a piece at a time from what Yapfast wrote.
pub fn play_recording(path: &std::path::Path, volume: Option<u8>) -> Result<()> {
    use std::sync::atomic::Ordering;
    let data = std::fs::read(path).context("the recording is gone")?;
    let gain = crate::sounds::gain(volume.unwrap_or(100));
    let turn = LISTENING.fetch_add(1, Ordering::Relaxed) + 1;
    if !data.starts_with(b"RIFF") && !cfg!(feature = "discord") {
        bail!("this build plays back only WAV recordings: it carries no Opus decoder");
    }
    std::thread::Builder::new()
        .name("yapfast-plugin-listen".into())
        .spawn(move || {
            let played = (|| -> Result<()> {
                let mut output = Output::<i16>::open(None, "Plugin recording", RATE, 2, None)
                    .context("no speakers")?;
                let mut write = |piece: &[i16]| -> bool {
                    if LISTENING.load(Ordering::Relaxed) != turn {
                        return false;
                    }
                    let loud: Vec<i16> = piece
                        .iter()
                        .map(|sample| (f32::from(*sample) * gain) as i16)
                        .collect();
                    output.write(&loud).is_ok()
                };
                if data.starts_with(b"RIFF") {
                    // Yapfast's own 16-bit mono WAV: past its header, each
                    // sample twice for the two channels.
                    for frame in data
                        .get(44..)
                        .unwrap_or_default()
                        .chunks(RATE as usize / 50 * 2)
                    {
                        let stereo: Vec<i16> = frame
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .flat_map(|pair| {
                                let sample = i16::from_le_bytes([pair[0], pair[1]]);
                                [sample, sample]
                            })
                            .collect();
                        if !write(&stereo) {
                            break;
                        }
                    }
                } else {
                    stream_other(&data, &mut write)?;
                }
                output.drain().context("could not finish playing")?;
                Ok(())
            })();
            if let Err(error) = played {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "could not play a plugin's recording"
                );
            }
        })
        .context("could not start the recording's thread")?;
    Ok(())
}

/// Stops the recording `play_recording` plays, if one does.
pub fn stop_recording_playback() {
    LISTENING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(feature = "discord")]
fn stream_other(data: &[u8], each: &mut impl FnMut(&[i16]) -> bool) -> Result<()> {
    crate::soundboard::stream(data, each)
}

#[cfg(not(feature = "discord"))]
fn stream_other(_data: &[u8], _each: &mut impl FnMut(&[i16]) -> bool) -> Result<()> {
    bail!("this build reads only WAV files: it carries no other sound decoder")
}

/// Says `text` in the operating system's own voice.
///
/// The text is never handed to a shell: it is one argument of the program, or,
/// where the program takes a script, a file the script reads. So nothing a
/// plugin writes can become a command.
/// How the words are said: a voice the system has, by name, a pace in percent
/// of the system's own (50 to 200), and a loudness from 0 to 100.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Voice {
    pub name: Option<String>,
    pub rate: Option<u16>,
    pub volume: Option<u8>,
}

impl Voice {
    /// The voice's name, if it is one a speech program can be handed as one
    /// argument: letters, digits, spaces, `-`, `_`, `.` and `+`, at most 64.
    fn checked_name(&self) -> Result<Option<&str>> {
        let Some(name) = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            return Ok(None);
        };
        if name.chars().count() > 64
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '+'))
        {
            bail!("`{name}` isn't the name of a voice");
        }
        Ok(Some(name))
    }

    /// The pace, held to half and twice the system's.
    fn rate(&self) -> Option<u16> {
        self.rate.map(|rate| rate.clamp(50, 200))
    }

    fn volume(&self) -> Option<u8> {
        self.volume.map(|volume| volume.min(100))
    }
}

pub fn speak(text: &str, voice: &Voice) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        bail!("there is nothing to say");
    }
    if text.chars().count() > MAX_SPEECH_CHARS {
        bail!("speech is at most {MAX_SPEECH_CHARS} characters");
    }
    voice.checked_name()?;
    let mut child = speech(format!("{text} "), voice)?;
    // Reaped by a thread, so no finished child is left behind and nothing here
    // waits on the one speaking.
    std::thread::Builder::new()
        .name("yapfast-plugin-speech".into())
        .spawn(move || {
            if let Err(error) = child.wait() {
                tracing::warn!(%error, "the speech program could not be waited for");
            }
        })
        .context("could not start the speech thread")?;
    Ok(())
}

/// The OS's speech program, given the words to say.
#[cfg(target_os = "linux")]
fn speech(text: String, voice: &Voice) -> Result<std::process::Child> {
    let mut command = Command::new("spd-say");
    if let Some(name) = voice.checked_name()? {
        command.arg("-y").arg(name);
    }
    // spd-say's pace and loudness run from -100 to 100, 0 being the default:
    // twice as fast is 100, half as fast -100.
    if let Some(rate) = voice.rate() {
        let rate = i32::from(rate);
        let scaled = if rate >= 100 {
            rate - 100
        } else {
            (rate - 100) * 2
        };
        command.arg("-r").arg(scaled.to_string());
    }
    if let Some(volume) = voice.volume() {
        command
            .arg("-i")
            .arg((i32::from(volume) * 2 - 100).to_string());
    }
    let started = command
        .arg("--")
        .arg(text)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("the speech dispatcher, `spd-say`, isn't on this computer")?;
    Ok(started)
}

#[cfg(target_os = "macos")]
fn speech(text: String, voice: &Voice) -> Result<std::process::Child> {
    let mut command = Command::new("say");
    if let Some(name) = voice.checked_name()? {
        command.arg("-v").arg(name);
    }
    // `say` paces in words a minute, about 175 by default.
    if let Some(rate) = voice.rate() {
        command
            .arg("-r")
            .arg((175 * u32::from(rate) / 100).to_string());
    }
    // Its loudness is an embedded command before the words.
    let text = match voice.volume() {
        Some(volume) => format!("[[volm {:.2}]] {text}", f32::from(volume) / 100.0),
        None => text,
    };
    let started = command
        .arg(text)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("macOS's `say` couldn't be started")?;
    Ok(started)
}

/// Windows speaks through SAPI, whose PowerShell call is a script: the words go
/// in a file the script reads, so nothing a plugin writes is ever parsed as
/// part of it.
#[cfg(target_os = "windows")]
fn speech(text: String, voice: &Voice) -> Result<std::process::Child> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "yapfast-speech-{}-{}.txt",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, text.as_bytes()).context("could not write the words to say")?;
    // The voice, pace and loudness go as variables the script reads, so
    // nothing a plugin chose is parsed as part of it. SAPI paces from -10 to
    // 10, 0 being the default.
    const SCRIPT: &str = "Add-Type -AssemblyName System.Speech; $speech = New-Object \
                          System.Speech.Synthesis.SpeechSynthesizer; \
                          if ($env:YAPFAST_VOICE) { $speech.SelectVoice($env:YAPFAST_VOICE) }; \
                          if ($env:YAPFAST_RATE) { $speech.Rate = [int]$env:YAPFAST_RATE }; \
                          if ($env:YAPFAST_VOLUME) { $speech.Volume = [int]$env:YAPFAST_VOLUME }; \
                          $speech.Speak([IO.File]::ReadAllText($env:YAPFAST_SPEECH))";
    let mut command = Command::new("powershell");
    if let Some(name) = voice.checked_name()? {
        command.env("YAPFAST_VOICE", name);
    }
    if let Some(rate) = voice.rate() {
        let rate = i32::from(rate);
        let scaled = if rate >= 100 {
            (rate - 100) / 10
        } else {
            (rate - 100) / 5
        };
        command.env("YAPFAST_RATE", scaled.to_string());
    }
    if let Some(volume) = voice.volume() {
        command.env("YAPFAST_VOLUME", volume.to_string());
    }
    let started = command
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("YAPFAST_SPEECH", &path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("PowerShell, which speaks on Windows, couldn't be started");
    if started.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    started
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn speech(_text: String, _voice: &Voice) -> Result<std::process::Child> {
    bail!("this system has no speech Yapfast knows how to ask")
}

/// A sound's samples, cut where [`LONGEST_SECONDS`] ends.
fn cut(mut samples: Vec<i16>) -> Vec<i16> {
    let longest = LONGEST_SECONDS * RATE as usize * 2;
    if samples.len() > longest {
        samples.truncate(longest);
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV file of `samples` mono frames at `rate`.
    fn wav_of(samples: &[i16], rate: u32) -> Vec<u8> {
        let mut pcm = Vec::new();
        for sample in samples {
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
        let mut file = Vec::new();
        file.extend_from_slice(b"RIFF");
        file.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        file.extend_from_slice(b"WAVEfmt ");
        file.extend_from_slice(&16u32.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&rate.to_le_bytes());
        file.extend_from_slice(&(rate * 2).to_le_bytes());
        file.extend_from_slice(&2u16.to_le_bytes());
        file.extend_from_slice(&16u16.to_le_bytes());
        file.extend_from_slice(b"data");
        file.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        file.extend_from_slice(&pcm);
        file
    }

    #[test]
    fn a_header_that_would_take_forever_to_decode_is_refused() {
        let samples = [0i16; 16];
        for rate in [1, 7_999, 192_001] {
            assert!(decode(&wav_of(&samples, rate)).is_err(), "{rate} Hz");
        }
        let mut many = wav_of(&samples, 48_000);
        // The channel count, two bytes after the format tag.
        many[22..24].copy_from_slice(&65_535u16.to_le_bytes());
        assert!(decode(&many).is_err(), "65,535 channels");
    }

    #[test]
    fn a_plugins_wav_becomes_what_the_speakers_take() {
        // A tenth of a second of 48 kHz mono, so the rate needs no change.
        let samples: Vec<i16> = (0..4_800).map(|at| (at % 100) as i16).collect();
        let decoded = decode(&wav_of(&samples, 48_000)).expect("a WAV file");
        assert_eq!(decoded.len(), 4_800 * 2, "stereo frames");
        assert!(decoded.iter().any(|sample| *sample != 0));
    }

    #[test]
    fn another_rate_is_moved_to_the_speakers_own() {
        let samples: Vec<i16> = vec![1_000; 2_400];
        let decoded = decode(&wav_of(&samples, 24_000)).expect("a WAV file");
        assert_eq!(decoded.len(), 4_800 * 2, "twice as many frames");
    }

    #[test]
    fn a_long_sound_is_cut_where_the_cap_is() {
        let samples = vec![100i16; 48_000 * 30];
        let decoded = decode(&wav_of(&samples, 48_000)).expect("a WAV file");
        assert_eq!(decoded.len(), LONGEST_SECONDS * RATE as usize * 2);
    }

    #[test]
    fn what_is_not_a_sound_is_refused() {
        assert!(decode(b"not a sound").is_err());
        assert!(decode(b"RIFF....WAVE").is_err());
        assert!(decode(&wav_of(&[], 48_000)).is_err(), "no sound in it");
        assert!(speak("   ", &Voice::default()).is_err());
        assert!(speak(&"a".repeat(MAX_SPEECH_CHARS + 1), &Voice::default()).is_err());
        let odd = Voice {
            name: Some("en; rm -rf".into()),
            ..Voice::default()
        };
        assert!(
            speak("hi", &odd).is_err(),
            "a voice is a name and never a command"
        );
        let paced = Voice {
            rate: Some(900),
            volume: Some(250),
            ..Voice::default()
        };
        assert_eq!((paced.rate(), paced.volume()), (Some(200), Some(100)));
    }

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testing/fixtures/keyboard-sounds")
                .join(name),
        )
        .unwrap()
    }

    /// A short WAV no other test plays, so the cache's counts are this
    /// test's own.
    fn unique_wav(seed: i16) -> Vec<u8> {
        let samples: Vec<i16> = (0..960).map(|at| (at as i16).wrapping_mul(seed)).collect();
        wav_of(&samples, 48_000)
    }

    /// The OperaGX pack is 24-bit PCM at 44.1 kHz stereo: read, moved to
    /// 48 kHz, its two sides kept.
    #[test]
    fn the_operagx_packs_24_bit_wav_files_play() {
        for (name, frames) in [
            ("operagx-click1.wav", 1_490),
            ("operagx-backspace.wav", 1_272),
        ] {
            let decoded =
                decode(&fixture(name)).unwrap_or_else(|error| panic!("{name}: {error:#}"));
            let expected = frames * 48_000 / 44_100;
            assert!(
                (decoded.len() / 2).abs_diff(expected) <= 1,
                "{name}: {} frames, {expected} expected",
                decoded.len() / 2
            );
            let peak = decoded
                .iter()
                .map(|sample| sample.unsigned_abs())
                .max()
                .unwrap();
            // The clicks peak at -28 and -22 dB: quiet, and not silence.
            assert!(peak > 800, "{name} peaks at {peak}");
            assert!(
                decoded
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .any(|[left, right]| left != right),
                "{name} stays stereo"
            );
        }
    }

    /// The osu! pack's MP3s carry a LAME tag of 576 samples of encoder
    /// delay and some padding. A browser (and FFmpeg) drops those and the
    /// decoder's own 529, so the key's attack is the sound's first
    /// millisecond, not its 25th; Yapfast plays the same samples.
    #[cfg(feature = "discord")]
    #[test]
    fn the_osu_packs_mp3_is_trimmed_as_a_browser_trims_it() {
        // 29 frames of 1,152 samples, less 576 + 529 at the start and 614 at
        // the end: 32,218 at 44.1 kHz, 35,067 at 48 kHz.
        for (name, frames) in [
            ("osu-key-press-1.mp3", 32_218),
            ("osu-key-delete.mp3", 11_728),
        ] {
            let decoded = decode(&fixture(name)).unwrap();
            let expected = frames * 48_000 / 44_100;
            assert!(
                (decoded.len() / 2).abs_diff(expected) <= 2,
                "{name}: {} frames, {expected} expected",
                decoded.len() / 2
            );
            let first = decoded
                .iter()
                .position(|sample| sample.unsigned_abs() > 100);
            assert!(
                first.is_some_and(|at| at / 2 < 48),
                "{name}: first sound at frame {:?}",
                first.map(|at| at / 2)
            );
        }
    }

    #[test]
    fn the_same_file_is_decoded_once() {
        let data = unique_wav(7);
        let first = decoded(&data).unwrap();
        let again = decoded(&data).unwrap();
        assert!(
            Arc::ptr_eq(&first, &again),
            "the second play is a cache hit"
        );
        // A load of the same bytes finds the same samples too.
        let loaded = load("com.example.once", &data).unwrap();
        let hash = named(&loaded.sound).unwrap();
        assert!(Arc::ptr_eq(&cache().kept[&hash].samples, &first));
        forget("com.example.once");
    }

    #[test]
    fn a_loaded_sound_plays_by_name_for_the_plugin_that_loaded_it() {
        let data = unique_wav(11);
        let loaded = load("com.example.keys", &data).unwrap();
        assert_eq!(loaded.sound.len(), 64);
        assert_eq!(loaded.duration_ms, 20, "960 frames at 48 kHz");
        play_loaded("com.example.keys", &loaded.sound, Some(50)).unwrap();
        assert!(play_loaded("com.example.other", &loaded.sound, None).is_err());
        assert!(play_loaded("com.example.keys", "not a name", None).is_err());
        forget("com.example.keys");
        assert!(
            play_loaded("com.example.keys", &loaded.sound, None).is_err(),
            "a plugin that stopped let its sounds go"
        );
    }

    /// A browser plays every `Audio` it is asked to: a burst of key presses
    /// is never refused.
    #[test]
    fn rapid_plays_are_never_refused() {
        let data = fixture("operagx-click1.wav");
        let loaded = load("com.example.rapid", &data).unwrap();
        for _ in 0..200 {
            play("com.example.rapid", &data, Some(100)).unwrap();
            play_loaded("com.example.rapid", &loaded.sound, Some(100)).unwrap();
        }
        forget("com.example.rapid");
    }

    #[test]
    fn a_plugin_past_its_loaded_bytes_lets_its_least_lately_played_go() {
        let mut cache = Cache::default();
        let big = |fill: i16| -> Arc<[i16]> { vec![fill; (9 << 20) / 2].into() };
        for at in 0..4u8 {
            let used = cache.tick();
            cache.kept.insert(
                [at; 32],
                Kept {
                    samples: big(i16::from(at)),
                    loaded_by: vec!["p".into()],
                    used,
                },
            );
        }
        cache.trim();
        assert!(
            cache.kept[&[0; 32]].loaded_by.is_empty(),
            "the oldest let go"
        );
        assert!((1..4).all(|at| cache.kept[&[at; 32]].loaded_by == ["p"]));
        assert_eq!(
            cache.kept.len(),
            4,
            "still kept, as a sound no plugin loaded"
        );
    }

    /// Measures, on a private PulseAudio of one null sink, the time from a
    /// play call to the first sound heard on that sink's monitor.
    #[test]
    #[ignore = "needs YAPFAST_TEST_AUDIO and a private PulseAudio whose default source is a null sink's monitor"]
    fn latency_from_the_call_to_the_first_sound_heard() {
        use std::time::{Duration, Instant};
        let files: Vec<(String, Vec<u8>)> = std::env::var("YAPFAST_LATENCY_FILES")
            .expect("YAPFAST_LATENCY_FILES")
            .split(',')
            .map(|path| (path.to_owned(), std::fs::read(path).unwrap()))
            .collect();
        let onsets = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Instant>::new()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader = {
            let (onsets, stop) = (onsets.clone(), stop.clone());
            std::thread::spawn(move || {
                let block = RATE as usize / 200;
                let mut input = crate::audio_io::Input::<i16>::open(
                    None,
                    "Latency",
                    RATE,
                    1,
                    Duration::from_millis(5),
                )
                .unwrap();
                let mut samples = vec![0i16; block];
                let mut quiet = usize::MAX;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    input.read(&mut samples).unwrap();
                    let now = Instant::now();
                    for (index, sample) in samples.iter().enumerate() {
                        if sample.unsigned_abs() > 100 {
                            if quiet > RATE as usize / 20 {
                                let after = (block - index) as f64 / f64::from(RATE);
                                onsets
                                    .lock()
                                    .unwrap()
                                    .push(now - Duration::from_secs_f64(after));
                            }
                            quiet = 0;
                        } else {
                            quiet = quiet.saturating_add(1);
                        }
                    }
                }
            })
        };
        std::thread::sleep(Duration::from_millis(500));
        for (name, data) in &files {
            let mut each = Vec::new();
            for _ in 0..8 {
                let called = Instant::now();
                press(data.clone());
                std::thread::sleep(Duration::from_millis(1_500));
                let heard = onsets
                    .lock()
                    .unwrap()
                    .iter()
                    .copied()
                    .find(|onset| *onset >= called);
                each.push(heard.map(|heard| (heard - called).as_secs_f64() * 1000.0));
            }
            eprintln!("LATENCY {name}: {each:.1?}");
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        reader.join().unwrap();
    }

    /// One play call, as a plugin's makes it.
    fn press(data: Vec<u8>) {
        play("latency", &data, Some(100)).unwrap();
    }
}
