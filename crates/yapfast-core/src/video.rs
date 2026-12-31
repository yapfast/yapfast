//! Video files, through native/video.c: MP4, MOV and WebM, with H264, VP8,
//! VP9, AV1 or HEVC (where `hevcdec` is available) pictures and AAC, Opus,
//! MP3, Vorbis or FLAC sound. Tenor and
//! Giphy GIFs reach Discord as MP4s, which Yapfast decodes into an animation as
//! it does a GIF's frames; [`crate::video_player`] plays the rest.

use std::{
    ffi::{c_int, c_uchar, c_uint, c_void},
    io::{Read, Seek, SeekFrom},
};

use anyhow::{Context, Result, bail};

pub use crate::chat::fit;
use crate::chat::{Animation, AnimationReader, Picture, Pixels};

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Default)]
struct Info {
    width: c_int,
    height: c_int,
    duration_ms: i64,
    sample_rate: c_int,
    channels: c_int,
}

type ReadFn = unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int;
type SeekFn = unsafe extern "C" fn(*mut c_void, i64, c_int) -> i64;

unsafe extern "C" {
    fn yapfast_video_open(
        source: *mut c_void,
        read: ReadFn,
        seek: SeekFn,
        threads: c_uint,
        sound: c_int,
        info: *mut Info,
    ) -> *mut Raw;
    fn yapfast_video_next(video: *mut Raw, time_ms: *mut i64, pictures: c_int) -> c_int;
    fn yapfast_video_picture(
        video: *mut Raw,
        rgba: *mut c_uchar,
        width: c_int,
        height: c_int,
    ) -> c_int;
    fn yapfast_video_sound(
        video: *const Raw,
        frames: *mut c_int,
        rate: *mut c_int,
        channels: *mut c_int,
    ) -> *const f32;
    fn yapfast_video_seek(video: *mut Raw, time_ms: i64) -> c_int;
    fn yapfast_video_free(video: *mut Raw);
}

/// FFmpeg's `AVSEEK_SIZE`: asks for the file's size rather than moving.
const SEEK_SIZE: c_int = 0x10000;

/// video.c's `SOUND_ONLY`: a file's sound, without pictures.
const SOUND_ONLY: c_int = 2;

/// How much of a video becomes an animation; the rest is left out.
const ANIMATION_MS: u64 = 60_000;
/// The most pictures such an animation keeps: a minute at 60 a second.
const ANIMATION_FRAMES: usize = 3600;

/// Whether the bytes start as a video file does: an MP4 or MOV's `ftyp`
/// box, or WebM's EBML header.
pub fn is_video(data: &[u8]) -> bool {
    data.get(4..8) == Some(b"ftyp") || data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
}

/// Where a video file is read from: memory, or a file still downloading.
pub trait Source: Read + Seek + Send {
    /// The file's whole size, once it's known.
    fn size(&mut self) -> Option<u64>;
}

impl<T: AsRef<[u8]> + Send> Source for std::io::Cursor<T> {
    fn size(&mut self) -> Option<u64> {
        Some(self.get_ref().as_ref().len() as u64)
    }
}

impl Source for AnimationReader {
    fn size(&mut self) -> Option<u64> {
        match self {
            Self::Memory(reader) => reader.size(),
            Self::Disk(reader) => reader.get_ref().metadata().ok().map(|kept| kept.len()),
            Self::Kept(reader) => reader.get_ref().length(),
        }
    }
}

unsafe extern "C" fn read_source(source: *mut c_void, buffer: *mut u8, size: c_int) -> c_int {
    // SAFETY: the source is the Video's, alive while FFmpeg reads; the
    // buffer holds `size` bytes.
    let (source, buffer) = unsafe {
        (
            &mut *source.cast::<Box<dyn Source + '_>>(),
            std::slice::from_raw_parts_mut(buffer, size.max(0) as usize),
        )
    };
    match source.read(buffer) {
        Ok(read) => read as c_int,
        Err(error) => {
            tracing::debug!(%error, "stopped reading a video");
            -1
        }
    }
}

unsafe extern "C" fn seek_source(source: *mut c_void, offset: i64, whence: c_int) -> i64 {
    // SAFETY: as in read_source.
    let source = unsafe { &mut *source.cast::<Box<dyn Source + '_>>() };
    let to = match whence {
        SEEK_SIZE => return source.size().map_or(-1, |size| size as i64),
        0 => SeekFrom::Start(offset.max(0) as u64),
        1 => SeekFrom::Current(offset),
        2 => match source.size() {
            Some(size) => SeekFrom::Start((size as i64 + offset).max(0) as u64),
            None => return -1,
        },
        _ => return -1,
    };
    source.seek(to).map_or(-1, |at| at as i64)
}

/// Decoded sound: interleaved samples, one a channel.
pub struct Sound<'a> {
    pub rate: u32,
    pub channels: usize,
    pub samples: &'a [f32],
}

/// What [`Video::decode`] decoded.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// A picture, which [`Video::picture`] writes out, showing at this time
    /// in milliseconds, when the file says.
    Picture(Option<u64>),
    /// Sound, which [`Video::sound`] gives, starting at this time.
    Sound(Option<u64>),
    End,
}

/// A video file being decoded.
pub struct Video<'a> {
    raw: *mut Raw,
    /// Boxed twice so FFmpeg holds a thin pointer that stays put.
    _source: Box<Box<dyn Source + 'a>>,
    pub width: u32,
    pub height: u32,
    /// How long it plays, when the file says.
    pub duration_ms: Option<u64>,
    /// Its sound's sample rate and channels, when it has sound and Yapfast was
    /// asked for it.
    pub sound: Option<(u32, usize)>,
}

// SAFETY: the decoders keep no thread-local state; one thread uses a video at
// a time, and its source is Send.
unsafe impl Send for Video<'_> {}

impl<'a> Video<'a> {
    /// Opens the file's first video, when it has one Yapfast can decode, and
    /// with `sound`, its sound.
    pub fn open(source: impl Source + 'a, sound: bool) -> Option<Self> {
        let threads = std::thread::available_parallelism().map_or(1, |cores| cores.get().min(4));
        Self::open_with(source, sound, threads)
    }

    /// Opens only the sound of a file, which needn't have pictures, such as
    /// an MP3 or an Ogg file; [`Self::decode_sound`] decodes it.
    pub fn open_sound(source: impl Source + 'a) -> Option<Self> {
        Self::open_as(source, SOUND_ONLY, 1)
    }

    /// As [`Self::open`], decoding on up to `threads` threads.
    fn open_with(source: impl Source + 'a, sound: bool, threads: usize) -> Option<Self> {
        Self::open_as(source, c_int::from(sound), threads)
    }

    /// Opens what `sound` asks for, as video.c's `yapfast_video_open` takes it.
    fn open_as(source: impl Source + 'a, sound: c_int, threads: usize) -> Option<Self> {
        let mut source: Box<Box<dyn Source + 'a>> = Box::new(Box::new(source));
        let mut info = Info::default();
        // SAFETY: the source stays boxed in the video for as long as FFmpeg reads it.
        let raw = unsafe {
            yapfast_video_open(
                (&mut *source as *mut Box<dyn Source + 'a>).cast(),
                read_source,
                seek_source,
                threads as c_uint,
                sound,
                &mut info,
            )
        };
        if raw.is_null() {
            return None;
        }
        Some(Self {
            raw,
            _source: source,
            width: info.width as u32,
            height: info.height as u32,
            duration_ms: u64::try_from(info.duration_ms).ok(),
            sound: (info.sample_rate > 0 && info.channels > 0)
                .then_some((info.sample_rate as u32, info.channels as usize)),
        })
    }

    /// Decodes up to the next picture or sound, in the order the file has them.
    pub fn decode(&mut self) -> Result<Next> {
        self.next(true)?
            .context("the video decoder stopped before returning a picture, sound or end of file")
    }

    /// Decodes up to the next sound, reading past pictures and keeping them
    /// for [`Self::decode`]: in a file, sound can trail the pictures it plays
    /// with by a second. None at the end of the sound, or when no more
    /// pictures can be kept.
    pub fn decode_sound(&mut self) -> Result<Option<Option<u64>>> {
        match self.next(false)? {
            Some(Next::Sound(time)) => Ok(Some(time)),
            None | Some(Next::End) => Ok(None),
            Some(Next::Picture(_)) => {
                bail!("the video decoder returned a picture in audio-only mode")
            }
        }
    }

    fn next(&mut self, pictures: bool) -> Result<Option<Next>> {
        let mut time_ms = -1;
        // SAFETY: the native decoder owns the live handle in `raw`. It
        // writes the timestamp through `time_ms` only during this call.
        let got = unsafe { yapfast_video_next(self.raw, &mut time_ms, c_int::from(pictures)) };
        let time = u64::try_from(time_ms).ok();
        match got {
            1 => Ok(Some(Next::Picture(time))),
            2 => Ok(Some(Next::Sound(time))),
            0 => Ok(Some(Next::End)),
            3 => Ok(None),
            -2 => bail!("the video's pictures are in a format Yapfast doesn't show"),
            _ => bail!("could not decode the video ({got})"),
        }
    }

    /// Writes the picture [`Self::decode`] gave last into `rgba` at `width` by
    /// `height`.
    pub fn picture(&mut self, rgba: &mut [u8], width: u32, height: u32) -> Result<()> {
        let needed = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if width == 0 || height == 0 || needed.is_none_or(|needed| needed > rgba.len()) {
            bail!(
                "a {width}×{height} picture doesn't fit {} bytes",
                rgba.len()
            );
        }
        let width = c_int::try_from(width).context("picture width exceeds the decoder's range")?;
        let height =
            c_int::try_from(height).context("picture height exceeds the decoder's range")?;
        // SAFETY: the native converter receives a live decoder and an output
        // slice large enough for all `height` rows of `width * 4` bytes.
        let done = unsafe { yapfast_video_picture(self.raw, rgba.as_mut_ptr(), width, height) };
        if done < 0 {
            bail!("could not convert the video's picture");
        }
        Ok(())
    }

    /// The sound [`Self::decode`] gave last. Its rate and channels can
    /// differ from what the file said when it opened.
    pub fn sound(&self) -> Sound<'_> {
        let (mut frames, mut rate, mut channels) = (0, 0, 0);
        // SAFETY: the samples stay in the video until the next call on it,
        // which borrowing self forbids meanwhile, and hold `frames` of
        // `channels` each.
        unsafe {
            let samples = yapfast_video_sound(self.raw, &mut frames, &mut rate, &mut channels);
            if samples.is_null() || frames <= 0 || rate <= 0 || channels <= 0 {
                return Sound {
                    rate: 0,
                    channels: 0,
                    samples: &[],
                };
            }
            Sound {
                rate: rate as u32,
                channels: channels as usize,
                samples: std::slice::from_raw_parts(samples, frames as usize * channels as usize),
            }
        }
    }

    /// Moves to the last keyframe at or before `time_ms`; what comes before
    /// that time is for the caller to skip.
    pub fn seek(&mut self, time_ms: u64) -> Result<()> {
        // SAFETY: raw is a live video.
        if unsafe { yapfast_video_seek(self.raw, time_ms as i64) } < 0 {
            bail!("could not move to {time_ms} ms in the video");
        }
        Ok(())
    }
}

impl Drop for Video<'_> {
    fn drop(&mut self) {
        // SAFETY: raw came from yapfast_video_open and is freed once, before its source.
        unsafe { yapfast_video_free(self.raw) };
    }
}

/// A video as an animation that fits `width` by `height`, as a GIF is:
/// silent, looping, at most a minute of it. Each picture shows until the
/// next one's time, and the last until the video's end, as a GIF's often
/// lingers; any without a time, and a last the file gives no end, as long as
/// the one before. A video that fails partway shows what came before.
pub fn decode_animation(data: &[u8], width: u32, height: u32) -> Option<Picture> {
    decode_kept_animation(data, width, height, None)
}

/// [`decode_animation`], reading the frames from `kept` when it's `data`'s
/// file, rather than from a copy of `data`.
pub(crate) fn decode_kept_animation(
    data: &[u8],
    width: u32,
    height: u32,
    kept: Option<&std::path::Path>,
) -> Option<Picture> {
    let mut video = Video::open(std::io::Cursor::new(data), false)?;
    let (width, height) = fit(video.width, video.height, width, height);
    let mut first = None;
    let mut delays = Vec::new();
    let (mut start, mut delay) = (None::<u64>, 100);
    let mut ended = false;
    loop {
        let time = match video.decode() {
            Ok(Next::Picture(time)) => time,
            Ok(Next::Sound(_)) => continue,
            Ok(Next::End) => {
                ended = true;
                break;
            }
            Err(error) => {
                tracing::debug!(%error, "could not decode a video's picture");
                break;
            }
        };
        if first.is_none() {
            let mut rgba = vec![0; width as usize * height as usize * 4];
            video.picture(&mut rgba, width, height).ok()?;
            first = Some(rgba);
        }
        let shows = match start {
            None => time.unwrap_or(0),
            Some(before) => {
                let time = time.unwrap_or(before + u64::from(delay));
                if time > before {
                    delay = (time - before).min(10_000) as u32;
                }
                delays.push(delay);
                time.max(before)
            }
        };
        start = Some(shows);
        // Pictures whose times don't move on would otherwise run to the end
        // of the file.
        if shows >= ANIMATION_MS || delays.len() >= ANIMATION_FRAMES {
            break;
        }
    }
    let last = start?;
    delays.push(match video.duration_ms {
        Some(end) if ended && end > last => (end - last).min(10_000) as u32,
        _ => delay,
    });
    let rgba = first?;
    let animation = (delays.len() > 1).then(|| Animation::video(data, kept, delays));
    Some(Picture {
        width,
        height,
        rgba: Pixels::new(width, height, rgba),
        animation,
    })
}

/// A video animation's pictures from the first, at `width` by `height`, each
/// decoded as it's taken. One thread decodes them: they're small, and come
/// one at a time.
pub(crate) fn frames(
    file: AnimationReader,
    width: u32,
    height: u32,
) -> Box<dyn Iterator<Item = Vec<u8>>> {
    let Some(mut video) = Video::open_with(file, false, 1) else {
        return Box::new(std::iter::empty());
    };
    Box::new(std::iter::from_fn(move || {
        loop {
            match video.decode().ok()? {
                Next::Picture(_) => {
                    let mut rgba = vec![0; width as usize * height as usize * 4];
                    video.picture(&mut rgba, width, height).ok()?;
                    return Some(rgba);
                }
                Next::Sound(_) => {}
                Next::End => return None,
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testing/fixtures")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn recognises_video_files() {
        assert!(is_video(b"\0\0\0\x20ftypisom"));
        assert!(is_video(&[0x1a, 0x45, 0xdf, 0xa3, 1]));
        assert!(!is_video(b"GIF89a"));
        assert!(!is_video(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn fits_without_enlarging() {
        assert_eq!(fit(498, 280, 360, 270), (360, 202));
        assert_eq!(fit(100, 50, 360, 270), (100, 50));
    }

    #[test]
    fn decodes_videos_into_animations() {
        // An animated AVIF, as vxtwitter makes of a GIF, is an AV1 video too.
        for name in [
            "gif-h264.mp4",
            "gif-vp9.webm",
            "gif-av1.mp4",
            "gif-animated.avif",
            #[cfg(hevcdec)]
            "gif-hevc-10bit.mp4",
        ] {
            let data = fixture(name);
            let picture =
                crate::chat::decode_picture(&data, 32, 32).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((picture.width, picture.height), (32, 18), "{name}");
            assert_eq!(
                picture.animation.as_ref().unwrap().delays,
                [100; 10],
                "{name}"
            );
            let frames: Vec<_> = picture.frames().collect();
            assert_eq!(frames.len(), 10, "{name}");
            assert_eq!(frames[0], *picture.rgba, "{name}");
            // The test pattern moves, so the pictures differ.
            assert_ne!(frames[0], frames[5], "{name}");
            assert!(
                picture
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[3] == 255)
            );
        }
        assert!(decode_animation(b"\0\0\0\x20ftypisom not really", 32, 32).is_none());
    }

    #[test]
    fn keeps_a_webms_transparency() {
        // The left half of each picture is see-through, the right half solid.
        let data = fixture("gif-vp9-alpha.webm");
        let picture = crate::chat::decode_picture(&data, 32, 18).unwrap();
        for frame in picture.frames() {
            let alpha = |x: usize, y: usize| frame[(y * 32 + x) * 4 + 3];
            assert!(alpha(4, 9) < 8, "left {}", alpha(4, 9));
            assert!(alpha(28, 9) > 247, "right {}", alpha(28, 9));
        }
    }

    #[test]
    fn applies_video_display_rotation() {
        fn first(video: &mut Video<'_>, width: u32, height: u32) -> Vec<u8> {
            loop {
                if matches!(video.decode().unwrap(), Next::Picture(_)) {
                    let mut rgba = vec![0; (width * height * 4) as usize];
                    video.picture(&mut rgba, width, height).unwrap();
                    return rgba;
                }
            }
        }
        let data = fixture("video-aac.mp4");
        for (width, height) in [(160, 90), (32, 18)] {
            let mut original = Video::open(std::io::Cursor::new(&data), false).unwrap();
            let pixels = first(&mut original, width, height);
            for degrees in [90, 180, 270] {
                let data = fixture(&format!("video-rotate-{degrees}.mp4"));
                let mut video = Video::open(std::io::Cursor::new(&data), true).unwrap();
                let (out_width, out_height) = if degrees == 180 {
                    assert_eq!((video.width, video.height), (160, 90));
                    (width, height)
                } else {
                    assert_eq!((video.width, video.height), (90, 160));
                    (height, width)
                };
                assert_eq!(video.sound, Some((44_100, 2)));
                let rotated = first(&mut video, out_width, out_height);
                for y in 0..height {
                    for x in 0..width {
                        // The metadata angle is counterclockwise.
                        let (rx, ry) = match degrees {
                            90 => (y, width - 1 - x),
                            180 => (width - 1 - x, height - 1 - y),
                            270 => (height - 1 - y, x),
                            _ => unreachable!(),
                        };
                        let from = ((y * width + x) * 4) as usize;
                        let to = ((ry * out_width + rx) * 4) as usize;
                        assert_eq!(&rotated[to..to + 4], &pixels[from..from + 4]);
                    }
                }
                video.seek(0).unwrap();
                assert_eq!(first(&mut video, out_width, out_height), rotated);
            }
        }
    }

    #[test]
    fn shows_deeper_and_less_subsampled_pictures() {
        let frames = |name: &str| -> Vec<Vec<u8>> {
            let data = fixture(name);
            let picture =
                crate::chat::decode_picture(&data, 32, 32).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((picture.width, picture.height), (32, 18), "{name}");
            picture.frames().collect()
        };
        // At its own size, a picture isn't scaled first.
        let first = |name: &str| -> Vec<u8> {
            let data = fixture(name);
            let mut video = Video::open(std::io::Cursor::new(&data[..]), false).unwrap();
            assert!(
                matches!(video.decode().unwrap(), Next::Picture(_)),
                "{name}"
            );
            let mut rgba = vec![0; 64 * 36 * 4];
            video.picture(&mut rgba, 64, 36).unwrap();
            rgba
        };
        let mean_difference = |a: &[u8], b: &[u8]| -> f64 {
            let sum: u64 = a
                .iter()
                .zip(b)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            sum as f64 / a.len() as f64
        };
        // Each made from gif-h264.mp4, so it should look the same as the
        // first file named with it, within the difference named. Made 4:2:2
        // or 4:4:4, its colours spread a little, so it's checked against the
        // H264 of its layout, which is checked loosely against the original.
        for (name, like, within) in [
            ("gif-av1-10bit.mp4", "gif-h264.mp4", 3.0),
            ("gif-av1-12bit.mp4", "gif-h264.mp4", 3.0),
            ("gif-vp9-10bit.webm", "gif-h264.mp4", 3.0),
            ("gif-h264-10bit.mp4", "gif-h264.mp4", 3.0),
            #[cfg(hevcdec)]
            ("gif-hevc-10bit.mp4", "gif-h264.mp4", 3.0),
            ("gif-h264-422.mp4", "gif-h264.mp4", 8.0),
            ("gif-h264-444.mp4", "gif-h264.mp4", 12.0),
            ("gif-vp9-422.webm", "gif-h264-422.mp4", 3.0),
            ("gif-av1-422-10bit.mp4", "gif-h264-422.mp4", 3.0),
            ("gif-vp9-444-10bit.webm", "gif-h264-444.mp4", 3.0),
            ("gif-av1-444.mp4", "gif-h264-444.mp4", 3.0),
        ] {
            let (pictures, expected) = (frames(name), frames(like));
            assert_eq!(pictures.len(), expected.len(), "{name}");
            for (picture, expected) in pictures.iter().zip(&expected) {
                let mean = mean_difference(picture, expected);
                assert!(mean < within, "{name}: off by {mean} a channel");
            }
            let mean = mean_difference(&first(name), &first(like));
            assert!(
                mean < within,
                "{name} at its own size: off by {mean} a channel"
            );
        }
    }

    /// Each picture's and sound's time, to the end, and how many samples
    /// of each channel the sound held.
    fn timeline(video: &mut Video<'_>) -> (Vec<u64>, Vec<u64>, usize) {
        let (mut pictures, mut sounds, mut samples) = (vec![], vec![], 0);
        let channels = video.sound.map_or(1, |(_, channels)| channels);
        loop {
            match video.decode().unwrap() {
                Next::Picture(time) => {
                    let mut rgba = vec![0; 16 * 9 * 4];
                    video.picture(&mut rgba, 16, 9).unwrap();
                    pictures.push(time.unwrap());
                }
                Next::Sound(time) => {
                    sounds.push(time.unwrap());
                    samples += video.sound().samples.len() / channels;
                }
                Next::End => return (pictures, sounds, samples),
            }
        }
    }

    #[cfg(hwdec)]
    #[test]
    #[ignore = "requires H264 hardware decoding"]
    fn hardware_attachment_timeline_and_seek() {
        for name in ["video-aac.mp4", "video-hevc-opus.mp4"] {
            let bytes = fixture(name);
            let open = || Video::open(std::io::Cursor::new(&bytes), true).unwrap();
            let expected = timeline(&mut open());
            let mut video = open();
            if name == "video-hevc-opus.mp4" {
                assert!(!video.accelerate(), "tiny HEVC uses software");
                assert_eq!(timeline(&mut video), expected);
                continue;
            }
            assert!(video.accelerate());
            for pass in 0..2 {
                let mut pictures = Vec::new();
                let mut sound = Vec::new();
                loop {
                    match video.decode().unwrap_or_else(|e| {
                        panic!("{name} pass {pass} frame {}: {e}", pictures.len())
                    }) {
                        Next::Picture(Some(time)) => {
                            assert!(video.surface().is_some());
                            pictures.push(time);
                        }
                        Next::Sound(time) => sound.push(time.unwrap()),
                        Next::End => break,
                        _ => panic!("missing presentation time"),
                    }
                }
                assert_eq!(pictures, expected.0);
                assert_eq!(sound, expected.1);
                video.seek(0).unwrap();
            }
            video.software();
            video.seek(0).unwrap();
            assert_eq!(timeline(&mut video).0, expected.0);
        }
    }

    #[test]
    fn plays_pictures_and_sound_and_moves_back() {
        for (name, rate, channels) in [
            ("video-aac.mp4", 44_100, 2),
            ("video-opus.webm", 48_000, 1),
            #[cfg(hevcdec)]
            ("video-hevc-opus.mp4", 48_000, 8),
        ] {
            let data = fixture(name);
            let mut video = Video::open(std::io::Cursor::new(&data[..]), true).unwrap();
            assert_eq!((video.width, video.height), (160, 90), "{name}");
            assert_eq!(video.sound, Some((rate, channels)), "{name}");
            assert!(
                video
                    .duration_ms
                    .is_some_and(|ms| (1900..=2100).contains(&ms)),
                "{name}"
            );
            let (pictures, sounds, samples) = timeline(&mut video);
            assert_eq!(pictures.len(), 50, "{name}: 2 s at 25 fps");
            assert!(
                pictures.windows(2).all(|pair| pair[1] - pair[0] == 40),
                "{name}: in order"
            );
            assert!(sounds.windows(2).all(|pair| pair[0] < pair[1]), "{name}");
            let seconds = samples as f64 / f64::from(rate);
            assert!(
                (1.9..2.2).contains(&seconds),
                "{name}: {seconds} s of sound"
            );
            // Back to a second in, from its keyframe, the first.
            video.seek(1000).unwrap();
            let (again, _, _) = timeline(&mut video);
            assert_eq!(again.first(), Some(&0), "{name}: from the keyframe before");
            assert_eq!(again.last(), pictures.last(), "{name}");
        }
        // Without sound asked for, there's none.
        let data = fixture("video-aac.mp4");
        let mut silent = Video::open(std::io::Cursor::new(&data[..]), false).unwrap();
        assert_eq!(silent.sound, None);
        assert_eq!(timeline(&mut silent).1, Vec::<u64>::new());
    }

    #[test]
    fn reads_on_to_sound_keeping_the_pictures() {
        // A second of pictures, then the second's sound.
        let data = fixture("video-fragmented.mp4");
        let mut video = Video::open(std::io::Cursor::new(&data[..]), true).unwrap();
        let (mut sounds, mut samples) = (vec![], 0);
        while let Some(time) = video.decode_sound().unwrap() {
            sounds.push(time.unwrap());
            samples += video.sound().samples.len() / 2;
        }
        assert!(sounds.windows(2).all(|pair| pair[0] < pair[1]));
        let seconds = samples as f64 / 44_100.0;
        assert!((1.9..2.2).contains(&seconds), "{seconds} s of sound");
        // The pictures kept come after, every one, in order.
        let (pictures, later, _) = timeline(&mut video);
        assert_eq!(pictures.len(), 50);
        assert!(pictures.windows(2).all(|pair| pair[1] - pair[0] == 40));
        assert_eq!(later, Vec::<u64>::new());
        // A move lets go of what was kept.
        video.seek(0).unwrap();
        for _ in 0..5 {
            video.decode_sound().unwrap().unwrap();
        }
        video.seek(0).unwrap();
        let (again, _, _) = timeline(&mut video);
        assert_eq!(again, pictures);
        // Without sound, there's none to read on to.
        let mut silent = Video::open(std::io::Cursor::new(&data[..]), false).unwrap();
        assert_eq!(silent.decode_sound().unwrap(), None);
        assert_eq!(timeline(&mut silent).0, pictures);
    }
}

#[cfg(hwdec)]
pub(crate) mod hardware {
    use super::*;
    use std::ptr::NonNull;

    unsafe extern "C" {
        fn yapfast_video_accelerate(video: *mut Raw) -> c_int;
        fn yapfast_video_software(video: *mut Raw);
        fn yapfast_video_surface(video: *mut Raw) -> *mut c_void;
        fn yapfast_surface_free(surface: *mut c_void);
        fn yapfast_surface_show(
            state: *mut *mut c_void,
            frame: *mut c_void,
            slot: u32,
            token: u64,
            width: c_int,
            height: c_int,
            pixels: *mut u8,
        ) -> c_int;
        fn yapfast_presenter_free(state: *mut c_void);
    }

    impl Video<'_> {
        pub(crate) fn accelerate(&mut self) -> bool {
            // SAFETY: the video is live and exclusively held by this decoder.
            unsafe { yapfast_video_accelerate(self.raw) != 0 }
        }

        pub(crate) fn software(&mut self) {
            // SAFETY: queued surfaces hold their own references to the device.
            unsafe { yapfast_video_software(self.raw) }
        }

        pub(crate) fn surface(&mut self) -> Option<Surface> {
            // SAFETY: the new reference outlives the decoder and is freed by Drop.
            NonNull::new(unsafe { yapfast_video_surface(self.raw) }).map(Surface)
        }
    }

    pub(crate) struct Surface(NonNull<c_void>);
    // SAFETY: this owns a reference to an immutable decoded picture.
    // The native presenter serializes immediate-context use with FFmpeg.
    unsafe impl Send for Surface {}

    impl Drop for Surface {
        fn drop(&mut self) {
            // SAFETY: releases our single retained AVFrame reference.
            unsafe { yapfast_surface_free(self.0.as_ptr()) }
        }
    }

    #[derive(Default)]
    pub(crate) struct Presenter(*mut c_void);

    impl Presenter {
        pub(crate) fn show(
            &mut self,
            frame: &Surface,
            writer: &mut crate::frames::Writer,
            width: u32,
            height: u32,
            time: u64,
        ) -> bool {
            let Some(ready) = self.prepare(frame, writer, width, height, time) else {
                return false;
            };
            writer.publish_surface(ready);
            true
        }

        pub(crate) fn prepare(
            &mut self,
            frame: &Surface,
            writer: &mut crate::frames::Writer,
            width: u32,
            height: u32,
            time: u64,
        ) -> Option<crate::frames::Prepared> {
            writer.prepare_surface(width, height, time, |slot, token, pixels| {
                // SAFETY: both handles are live. A null output requests sharing.
                // Otherwise the writer provides space for width * height RGBA.
                unsafe {
                    yapfast_surface_show(
                        &mut self.0,
                        frame.0.as_ptr(),
                        slot,
                        token,
                        width as i32,
                        height as i32,
                        pixels,
                    ) != 0
                }
            })
        }
    }

    impl Drop for Presenter {
        fn drop(&mut self) {
            // SAFETY: the state is exclusively owned here, including when null.
            unsafe { yapfast_presenter_free(self.0) }
        }
    }
}

#[cfg(all(hwdec, feature = "test-fixtures"))]
impl Video<'_> {
    /// Supply the cross-process renderer test with hardware frames. Keep
    /// the initial references alive through several subsequent decodes.
    pub fn test_attachment(&mut self, writer: &mut crate::frames::Writer) {
        use std::time::{Duration, Instant};
        let mut presenter = hardware::Presenter::default();
        assert!(self.accelerate());
        let mut queue = std::collections::VecDeque::new();
        for i in 0..30 {
            if i == 15 {
                queue.clear();
                self.seek(0).unwrap();
            }
            while queue.len() < 8 {
                let Next::Picture(Some(time)) = self.decode().unwrap() else {
                    panic!("expected video")
                };
                queue.push_back((time, self.surface().unwrap()));
            }
            let (time, surface) = queue.pop_front().unwrap();
            let (w, h) = if i < 15 { (320, 180) } else { (160, 90) };
            assert!(presenter.show(&surface, writer, w, h, time));
            let deadline = Instant::now() + Duration::from_secs(10);
            while !writer.taken() {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}
