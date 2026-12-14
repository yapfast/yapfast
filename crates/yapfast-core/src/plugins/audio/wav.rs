//! WAV files, read here in every build: the forms a browser's `Audio` plays
//! from a WAV, which is what a plugin's original handed it. PCM of 8 (unsigned),
//! 16, 24 and 32 bits, IEEE float of 32 and 64 bits, A-law and µ-law, each
//! plain or in the extensible header, at any rate from 8 to 192 kHz and 1 to
//! 8 channels. Stereo stays stereo; mono plays on both sides, and more
//! channels are folded into two.

use anyhow::{Result, anyhow, bail};

use super::LONGEST_SECONDS;
use crate::audio_io::RATE;

const BAD: &str = "this isn't a WAV file Yapfast can read";

/// How a sample is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coding {
    /// Integer PCM of this many bytes: 1 is unsigned, the rest signed.
    Pcm(usize),
    /// IEEE float of 4 or 8 bytes.
    Float(usize),
    ALaw,
    MuLaw,
}

impl Coding {
    fn bytes(self) -> usize {
        match self {
            Self::Pcm(bytes) | Self::Float(bytes) => bytes,
            Self::ALaw | Self::MuLaw => 1,
        }
    }

    /// One stored sample at the start of `bytes`, from -1 to 1.
    fn read(self, bytes: &[u8]) -> f32 {
        match self {
            Self::Pcm(1) => (f32::from(bytes[0]) - 128.0) / 128.0,
            Self::Pcm(2) => f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32_768.0,
            // Left-justified in a 32-bit word, so 24 bits and the 20 an
            // extensible header may say are valid both read as their top bits.
            Self::Pcm(3) => {
                i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) as f32 / 2_147_483_648.0
            }
            Self::Pcm(_) => {
                i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32
                    / 2_147_483_648.0
            }
            Self::Float(4) => {
                let value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                if value.is_finite() { value } else { 0.0 }
            }
            Self::Float(_) => {
                let value = f64::from_le_bytes([
                    bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                ]);
                if value.is_finite() { value as f32 } else { 0.0 }
            }
            Self::ALaw => alaw(bytes[0]),
            Self::MuLaw => mulaw(bytes[0]),
        }
    }
}

/// G.711 A-law, as ITU-T writes the expansion.
fn alaw(byte: u8) -> f32 {
    let byte = byte ^ 0x55;
    let exponent = (byte >> 4) & 0x07;
    let mantissa = i32::from(byte & 0x0f);
    let magnitude = if exponent == 0 {
        (mantissa << 4) + 8
    } else {
        ((mantissa << 4) + 0x108) << (exponent - 1)
    };
    let value = if byte & 0x80 != 0 {
        magnitude
    } else {
        -magnitude
    };
    value as f32 / 32_768.0
}

/// G.711 µ-law.
fn mulaw(byte: u8) -> f32 {
    let byte = !byte;
    let exponent = (byte >> 4) & 0x07;
    let mantissa = i32::from(byte & 0x0f);
    let magnitude = (((mantissa << 3) + 0x84) << exponent) - 0x84;
    let value = if byte & 0x80 != 0 {
        -magnitude
    } else {
        magnitude
    };
    value as f32 / 32_768.0
}

/// The coding a `fmt ` chunk's tag and container size name, none for a
/// coding not read here (ADPCM, GSM ...), or why a PCM or float one isn't.
fn coding(tag: u32, bytes: usize) -> Result<Option<Coding>> {
    Ok(Some(match (tag, bytes) {
        (1, 1..=4) => Coding::Pcm(bytes),
        (3, 4 | 8) => Coding::Float(bytes),
        (6, 1) => Coding::ALaw,
        (7, 1) => Coding::MuLaw,
        (1, _) => bail!("only WAV files of 8, 16, 24 or 32-bit PCM are read"),
        (3, _) => bail!("only WAV files of 32 or 64-bit float are read"),
        _ => return Ok(None),
    }))
}

/// A WAV file as 48 kHz interleaved stereo, at most [`LONGEST_SECONDS`] of
/// it; none when its sound is coded in a way not read here.
pub(super) fn decode(data: &[u8]) -> Result<Option<Vec<i16>>> {
    let small = |at: usize| -> Result<u32> {
        data.get(at..at + 2)
            .map(|bytes| u32::from(u16::from_le_bytes([bytes[0], bytes[1]])))
            .ok_or_else(|| anyhow!("{BAD}"))
    };
    let word = |at: usize| -> Result<u32> {
        data.get(at..at + 4)
            .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
            .map(u32::from_le_bytes)
            .ok_or_else(|| anyhow!("{BAD}"))
    };
    if data.get(8..12) != Some(b"WAVE".as_slice()) {
        bail!("{BAD}");
    }
    let mut format = None;
    let mut at = 12;
    while let Some(header) = data.get(at..at + 8) {
        // A chunk is its id and then its length, as RIFF writes one; the
        // `fmt ` chunk comes before `data`.
        let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let body = at + 8;
        match &header[0..4] {
            b"fmt " => {
                let mut tag = small(body)?;
                let channels = small(body + 2)?.max(1) as usize;
                let rate = word(body + 4)?.max(1);
                let align = small(body + 12)? as usize;
                let bits = small(body + 14)? as usize;
                // The extensible form names its coding by the first two bytes
                // of its sub-format GUID, after 8 bytes of its own.
                if tag == 0xfffe {
                    tag = small(body + 24)?;
                }
                // A plugin wrote this header. Each sample played reads every
                // channel, and the output is as long as the longest sound
                // whatever the rate, so 65,535 channels or a rate of 1 Hz made
                // one sound billions of steps of work on the thread that
                // decodes it.
                if channels > 8 || !(8_000..=192_000).contains(&rate) {
                    bail!("only WAV files of 1 to 8 channels at 8 to 192 kHz are played");
                }
                // The container, which the block size gives, rather than the
                // bits said to be valid: 20 or 24 valid bits sit in 3 or 4
                // bytes.
                let bytes = if align >= channels && align.is_multiple_of(channels) {
                    align / channels
                } else {
                    bits.div_ceil(8)
                };
                let Some(coding) = coding(tag, bytes)? else {
                    return Ok(None);
                };
                format = Some((coding, channels, rate));
            }
            b"data" => {
                let (coding, channels, rate) = format
                    .ok_or_else(|| anyhow!("this WAV file says what its sound is after it"))?;
                // A file cut short keeps what it has, as players read it.
                let samples = data
                    .get(body..(body + length).min(data.len()))
                    .ok_or_else(|| anyhow!("{BAD}"))?;
                return Ok(Some(wave(samples, coding, channels, rate)));
            }
            _ => {}
        }
        at = body + length + (length & 1);
    }
    if format.is_some() {
        bail!("this WAV file has no sound in it");
    }
    bail!("{BAD}")
}

/// One frame of any channels as stereo: mono on both sides, stereo as it is,
/// and surround's centre and backs folded in, as a video's sound is.
fn stereo(frame: &[f32]) -> [f32; 2] {
    match frame {
        [mono] => [*mono, *mono],
        [left, right] => [*left, *right],
        [left, right, centre, rest @ ..] => {
            let (back_left, back_right) = match rest {
                [_, back_left, back_right, ..] => (*back_left, *back_right),
                _ => (0.0, 0.0),
            };
            [
                (left + 0.7 * centre + 0.7 * back_left) * 0.6,
                (right + 0.7 * centre + 0.7 * back_right) * 0.6,
            ]
        }
        [] => [0.0, 0.0],
    }
}

/// Stored samples of `channels` at `rate`, as 48 kHz interleaved stereo.
fn wave(stored: &[u8], coding: Coding, channels: usize, rate: u32) -> Vec<i16> {
    let size = coding.bytes() * channels;
    let frames: Vec<[f32; 2]> = stored
        .chunks_exact(size)
        .take(LONGEST_SECONDS * rate as usize)
        .map(|frame| {
            let mut values = [0.0f32; 8];
            for (value, sample) in values.iter_mut().zip(frame.chunks_exact(coding.bytes())) {
                *value = coding.read(sample);
            }
            stereo(&values[..channels])
        })
        .collect();
    let Some(&last) = frames.last() else {
        return Vec::new();
    };
    let quantise = |value: f32| (value.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
    if rate == RATE {
        return frames
            .iter()
            .flat_map(|frame| frame.map(quantise))
            .collect();
    }
    // Frames between stored ones by a straight line, as Yapfast resamples a
    // video's sound: a plugin's sound is short, and the step is small.
    let step = f64::from(rate) / f64::from(RATE);
    let length = ((frames.len() as f64) / step).ceil() as usize;
    let mut out = Vec::with_capacity(length * 2);
    for index in 0..length {
        let at = index as f64 * step;
        let whole = at as usize;
        let between = (at - whole as f64) as f32;
        let from = frames.get(whole).copied().unwrap_or(last);
        let to = frames.get(whole + 1).copied().unwrap_or(last);
        for channel in 0..2 {
            out.push(quantise(
                from[channel] + (to[channel] - from[channel]) * between,
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV file: `tag`, `channels`, `bits` per sample in a container of
    /// `bytes`, the stored samples as given.
    fn file(tag: u16, channels: u16, rate: u32, bytes: u16, bits: u16, stored: &[u8]) -> Vec<u8> {
        let extensible = tag == 0xfffe;
        let mut format = Vec::new();
        format.extend_from_slice(&tag.to_le_bytes());
        format.extend_from_slice(&channels.to_le_bytes());
        format.extend_from_slice(&rate.to_le_bytes());
        format.extend_from_slice(&(rate * u32::from(channels * bytes)).to_le_bytes());
        format.extend_from_slice(&(channels * bytes).to_le_bytes());
        format.extend_from_slice(&bits.to_le_bytes());
        if extensible {
            format.extend_from_slice(&22u16.to_le_bytes());
            format.extend_from_slice(&bits.to_le_bytes());
            format.extend_from_slice(&3u32.to_le_bytes());
            // KSDATAFORMAT_SUBTYPE_PCM: 1 and then the GUID's fixed tail.
            format.extend_from_slice(&1u16.to_le_bytes());
            format.extend_from_slice(&[
                0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
            ]);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(
            &(4 + 8 + format.len() as u32 + 8 + stored.len() as u32).to_le_bytes(),
        );
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&(format.len() as u32).to_le_bytes());
        out.extend_from_slice(&format);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
        out.extend_from_slice(stored);
        out
    }

    /// Stereo frames at half scale on the left and a quarter below zero on
    /// the right, in every coding, read back as the same 16-bit samples.
    #[test]
    fn every_common_coding_reads_as_the_same_sound() {
        let frames = 480;
        let left = 0.5f64;
        let right = -0.25f64;
        let stored = |write: &dyn Fn(f64) -> Vec<u8>| -> Vec<u8> {
            (0..frames)
                .flat_map(|_| {
                    let mut frame = write(left);
                    frame.extend(write(right));
                    frame
                })
                .collect()
        };
        let cases: Vec<(&str, Vec<u8>)> = vec![
            (
                "8-bit",
                file(
                    1,
                    2,
                    48_000,
                    1,
                    8,
                    &stored(&|value| vec![(value * 128.0 + 128.0) as u8]),
                ),
            ),
            (
                "16-bit",
                file(
                    1,
                    2,
                    48_000,
                    2,
                    16,
                    &stored(&|value| ((value * 32_768.0) as i16).to_le_bytes().to_vec()),
                ),
            ),
            (
                "24-bit",
                file(
                    1,
                    2,
                    48_000,
                    3,
                    24,
                    &stored(&|value| ((value * 8_388_608.0) as i32).to_le_bytes()[..3].to_vec()),
                ),
            ),
            (
                "24-bit extensible",
                file(
                    0xfffe,
                    2,
                    48_000,
                    3,
                    24,
                    &stored(&|value| ((value * 8_388_608.0) as i32).to_le_bytes()[..3].to_vec()),
                ),
            ),
            (
                "32-bit",
                file(
                    1,
                    2,
                    48_000,
                    4,
                    32,
                    &stored(&|value| ((value * 2_147_483_648.0) as i32).to_le_bytes().to_vec()),
                ),
            ),
            (
                "32-bit float",
                file(
                    3,
                    2,
                    48_000,
                    4,
                    32,
                    &stored(&|value| (value as f32).to_le_bytes().to_vec()),
                ),
            ),
            (
                "64-bit float",
                file(
                    3,
                    2,
                    48_000,
                    8,
                    64,
                    &stored(&|value| value.to_le_bytes().to_vec()),
                ),
            ),
        ];
        for (name, data) in cases {
            let decoded = decode(&data)
                .unwrap_or_else(|error| panic!("{name}: {error:#}"))
                .expect(name);
            assert_eq!(decoded.len(), frames * 2, "{name}");
            let (l, r) = (decoded[100], decoded[101]);
            assert!((i32::from(l) - 16_383).abs() <= 130, "{name}: left {l}");
            assert!((i32::from(r) + 8_192).abs() <= 130, "{name}: right {r}");
        }
    }

    #[test]
    fn mono_plays_on_both_sides() {
        let stored: Vec<u8> = (0..480).flat_map(|_| 8_000i16.to_le_bytes()).collect();
        let decoded = decode(&file(1, 1, 48_000, 2, 16, &stored))
            .unwrap()
            .unwrap();
        assert_eq!(decoded.len(), 960);
        assert!(
            decoded
                .iter()
                .all(|sample| (i32::from(*sample) - 8_000).abs() <= 1)
        );
    }

    #[test]
    fn the_companded_codings_read_as_their_tables() {
        // Silence and full scale in both, as G.711 has them.
        assert!(alaw(0xd5).abs() < 0.001 && mulaw(0xff).abs() < 0.001);
        assert!(alaw(0xaa) > 0.98 && alaw(0x2a) < -0.98);
        assert!(mulaw(0x80) > 0.97 && mulaw(0x00) < -0.97);
    }

    #[test]
    fn what_cant_be_read_says_why() {
        let odd = file(1, 2, 48_000, 5, 40, &[0; 40]);
        assert!(decode(&odd).unwrap_err().to_string().contains("PCM"));
        let adpcm = file(2, 2, 48_000, 2, 16, &[0; 40]);
        assert_eq!(decode(&adpcm).unwrap(), None, "for the media stack to read");
    }
}
