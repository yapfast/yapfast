//! Decoding a watched Go Live stream: VP8 with libvpx, AV1 with dav1d,
//! and H264 and H265 with FFmpeg or macOS VideoToolbox. Watched streams can use
//! D3D11VA on Windows or VA-API and NVDEC on Linux.

use std::ffi::{c_int, c_uchar, c_uint};
#[cfg(hwdec)]
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use yapfast_discord::rtp::Codec;

/// Transient hardware-decode errors tolerated before the first picture arrives
/// (e.g. Go Live frames received prior to the first keyframe).
const MAX_PRE_FIRST_HW_FAILURES: u32 = 180;

/// Consecutive hardware-decode errors tolerated after decoding has started
/// before falling back to software (e.g. driver EIO after a resolution change).
const MAX_CONSECUTIVE_HW_FAILURES: u32 = 15;

#[cfg(hwdec)]
static HWDEC_DISABLED: [AtomicBool; 3] = [
    AtomicBool::new(false),
    AtomicBool::new(false),
    AtomicBool::new(false),
];

#[cfg(hwdec)]
fn hwdec_slot(codec: Codec) -> Option<usize> {
    match codec {
        Codec::H264 => Some(0),
        Codec::H265 => Some(1),
        Codec::Av1 => Some(2),
        Codec::Vp8 => None,
    }
}

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

#[repr(C)]
struct RawPicture {
    width: c_int,
    height: c_int,
    y: *const c_uchar,
    u: *const c_uchar,
    v: *const c_uchar,
    y_stride: c_int,
    u_stride: c_int,
    v_stride: c_int,
}

impl RawPicture {
    fn zeroed() -> Self {
        Self {
            width: 0,
            height: 0,
            y: std::ptr::null(),
            u: std::ptr::null(),
            v: std::ptr::null(),
            y_stride: 0,
            u_stride: 0,
            v_stride: 0,
        }
    }
}

unsafe extern "C" {
    fn yapfast_decoder_new(codec: c_int, threads: c_uint) -> *mut Raw;
    fn yapfast_decoder_decode(
        decoder: *mut Raw,
        data: *const c_uchar,
        size: usize,
        picture: *mut RawPicture,
    ) -> c_int;
    fn yapfast_decoder_free(decoder: *mut Raw);
    fn yapfast_av1_new(threads: c_uint) -> *mut Raw;
    fn yapfast_av1_decode(
        decoder: *mut Raw,
        data: *const c_uchar,
        size: usize,
        picture: *mut RawPicture,
    ) -> c_int;
    fn yapfast_av1_free(decoder: *mut Raw);
}

#[cfg(all(hevcdec, not(target_os = "macos")))]
unsafe extern "C" {
    fn yapfast_hevc_new(threads: c_uint) -> *mut Raw;
    fn yapfast_hevc_decode(
        decoder: *mut Raw,
        data: *const c_uchar,
        size: usize,
        picture: *mut RawPicture,
    ) -> c_int;
    fn yapfast_hevc_free(decoder: *mut Raw);
}

#[cfg(hwdec)]
unsafe extern "C" {
    fn yapfast_hwdec_new(codec: c_int) -> *mut Raw;
    fn yapfast_hwdec_decode(
        decoder: *mut Raw,
        data: *const c_uchar,
        size: usize,
        picture: *mut RawPicture,
    ) -> c_int;
    #[cfg(windows)]
    fn yapfast_hwdec_output(
        decoder: *mut Raw,
        data: *const c_uchar,
        size: usize,
        picture: *mut RawPicture,
        target: *const SharedTarget,
    ) -> c_int;
    fn yapfast_hwdec_free(decoder: *mut Raw);
}

#[cfg(all(hwdec, target_os = "linux"))]
unsafe extern "C" {
    fn yapfast_nvdec_new(codec: c_int) -> *mut Raw;
    fn yapfast_nvdec_decode(
        decoder: *mut Raw,
        data: *const c_uchar,
        size: usize,
        picture: *mut RawPicture,
    ) -> c_int;
    fn yapfast_nvdec_free(decoder: *mut Raw);
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn yapfast_vt_decoder_new(hevc: bool) -> *mut Raw;
    fn yapfast_vt_decode(
        decoder: *mut Raw,
        data: *const c_uchar,
        size: usize,
        picture: *mut RawPicture,
    ) -> c_int;
    fn yapfast_vt_decoder_free(decoder: *mut Raw);
}

type DecodeFn = unsafe extern "C" fn(*mut Raw, *const c_uchar, usize, *mut RawPicture) -> c_int;
type FreeFn = unsafe extern "C" fn(*mut Raw);

/// The codecs a viewer tells Discord it decodes, most wanted first: AV1
/// everywhere, H265 through VideoToolbox on macOS or FFmpeg with assembly
/// on Windows and Linux x86-64. Linux aarch64 uses FFmpeg HEVC for files.
pub const DECODES: &[Codec] = if cfg!(any(
    target_os = "macos",
    all(hevcdec, not(target_arch = "aarch64"))
)) {
    &[Codec::Av1, Codec::H265, Codec::H264, Codec::Vp8]
} else {
    &[Codec::Av1, Codec::H264, Codec::Vp8]
};

#[cfg(windows)]
#[repr(C)]
struct SharedTarget {
    token: u64,
    slot: u32,
    width: u32,
    height: u32,
    input_width: u32,
    input_height: u32,
}

pub enum WatchFrame<'a> {
    Pixels(Picture<'a>),
    #[cfg(windows)]
    Shared,
}

pub struct Decoder {
    raw: *mut Raw,
    codec: Codec,
    threads: c_uint,
    /// What decodes on the graphics card, as the Stream tab names it.
    gpu: Option<&'static str>,
    decoded_any: bool,
    consecutive_failures: u32,
    /// Software took over from the graphics card and has shown nothing yet.
    restarting: bool,
    decode: DecodeFn,
    free: FreeFn,
}

// SAFETY: no library keeps thread-local state; one thread uses the decoder at a time.
unsafe impl Send for Decoder {}

/// A decoded picture, valid until the decoder's next frame.
/// Holds I420 (non-empty `v`, `strides[2] > 0`) or NV12 (`v` empty, `strides[2] == 0`).
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    y: &'a [u8],
    u: &'a [u8],
    v: &'a [u8],
    strides: [u32; 3],
}

fn open_software(codec: Codec, threads: c_uint) -> Result<(*mut Raw, DecodeFn, FreeFn)> {
    let (raw, decode, free): (_, DecodeFn, FreeFn) = match codec {
        Codec::Vp8 => (
            // SAFETY: plain values.
            unsafe { yapfast_decoder_new(0, threads) },
            yapfast_decoder_decode,
            yapfast_decoder_free,
        ),
        #[cfg(not(target_os = "macos"))]
        Codec::H264 => (
            // SAFETY: plain values.
            unsafe { yapfast_decoder_new(1, threads) },
            yapfast_decoder_decode,
            yapfast_decoder_free,
        ),
        #[cfg(target_os = "macos")]
        Codec::H264 | Codec::H265 => (
            // SAFETY: plain value.
            unsafe { yapfast_vt_decoder_new(codec == Codec::H265) },
            yapfast_vt_decode,
            yapfast_vt_decoder_free,
        ),
        #[cfg(all(hevcdec, not(target_os = "macos")))]
        Codec::H265 => (
            // SAFETY: plain values.
            unsafe { yapfast_hevc_new(threads) },
            yapfast_hevc_decode,
            yapfast_hevc_free,
        ),
        // Not in DECODES, so Discord sends this viewer H264.
        #[cfg(not(any(hevcdec, target_os = "macos")))]
        Codec::H265 => bail!("this build of Yapfast can't decode H265"),
        Codec::Av1 => (
            // SAFETY: plain values.
            unsafe { yapfast_av1_new(threads) },
            yapfast_av1_decode,
            yapfast_av1_free,
        ),
    };
    if raw.is_null() {
        bail!("could not start the {codec:?} decoder");
    }
    Ok((raw, decode, free))
}

/// Four threads, or as many as the machine has cores.
fn threads_for_a_large_stream() -> u32 {
    std::thread::available_parallelism().map_or(1, |cores| cores.get().min(4) as u32)
}

/// The graphics card's decoder for `codec`, with its name. On Linux VA-API comes first:
/// in a laptop with an NVIDIA card beside AMD or Intel graphics, that card
/// stays asleep.
#[cfg(hwdec)]
fn open_hardware(codec: Codec) -> Option<(&'static str, *mut Raw, DecodeFn, FreeFn)> {
    let slot = hwdec_slot(codec)?;
    if HWDEC_DISABLED[slot].load(Ordering::Relaxed) {
        return None;
    }
    // SAFETY: a plain codec id, the same for both; each returns NULL without
    // its driver or a card that decodes the codec.
    let raw = unsafe { yapfast_hwdec_new(slot as c_int) };
    if !raw.is_null() {
        let engine = if cfg!(windows) { "D3D11VA" } else { "VA-API" };
        return Some((engine, raw, yapfast_hwdec_decode, yapfast_hwdec_free));
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: as above.
        let raw = unsafe { yapfast_nvdec_new(slot as c_int) };
        (!raw.is_null()).then_some(("NVDEC", raw, yapfast_nvdec_decode, yapfast_nvdec_free))
    }
    #[cfg(windows)]
    None
}

impl Decoder {
    /// A decoder on up to four threads, for a stream shown large.
    pub fn new(codec: Codec) -> Result<Self> {
        Self::with_threads(codec, threads_for_a_large_stream())
    }

    /// A decoder on the graphics card, where it has one for `codec`, or as
    /// [`Self::new`]. When the card can't decode the stream, software takes
    /// over. For a stream worker alone: the driver takes tens of megabytes
    /// and time to open, and a crash in it ends the process.
    pub fn on_gpu(codec: Codec) -> Result<Self> {
        #[cfg(hwdec)]
        if let Some((engine, raw, decode, free)) = open_hardware(codec) {
            tracing::info!(?codec, engine, "decoding the stream on the GPU");
            return Ok(Self {
                raw,
                codec,
                threads: threads_for_a_large_stream(),
                gpu: Some(engine),
                decoded_any: false,
                consecutive_failures: 0,
                restarting: false,
                decode,
                free,
            });
        }
        Self::new(codec)
    }

    /// A decoder on `threads` threads; each keeps frames of its own.
    pub fn with_threads(codec: Codec, threads: u32) -> Result<Self> {
        let threads = threads.max(1) as c_uint;
        let (raw, decode, free) = open_software(codec, threads)?;
        Ok(Self {
            raw,
            codec,
            threads,
            gpu: None,
            decoded_any: false,
            consecutive_failures: 0,
            restarting: false,
            decode,
            free,
        })
    }

    pub fn codec(&self) -> Codec {
        self.codec
    }

    /// The library that decodes, as the Stream tab names it.
    pub fn engine(&self) -> &'static str {
        if let Some(engine) = self.gpu {
            return engine;
        }
        match self.codec {
            Codec::Vp8 => "libvpx",
            Codec::H264 | Codec::H265 if cfg!(target_os = "macos") => "VideoToolbox",
            Codec::H264 | Codec::H265 => "FFmpeg",
            Codec::Av1 => "dav1d",
        }
    }

    fn fallback_to_software(&mut self, disable_codec_for_process: bool) -> Result<()> {
        let (raw, decode, free) = open_software(self.codec, self.threads)?;
        // SAFETY: old `raw` came from the constructor paired with `self.free`
        // and is freed once here.
        unsafe { (self.free)(self.raw) };
        self.raw = raw;
        self.decode = decode;
        self.free = free;
        let engine = self.gpu.take();
        self.consecutive_failures = 0;
        self.restarting = true;
        #[cfg(hwdec)]
        if disable_codec_for_process && let Some(slot) = hwdec_slot(self.codec) {
            HWDEC_DISABLED[slot].store(true, Ordering::Relaxed);
        }
        #[cfg(not(hwdec))]
        let _ = disable_codec_for_process;
        tracing::warn!(
            codec = ?self.codec,
            engine,
            "the GPU can't decode the stream; decoding it in software"
        );
        Ok(())
    }

    /// Decodes a whole frame. None while the decoder holds it back.
    pub fn decode(&mut self, frame: &[u8]) -> Result<Option<Picture<'_>>> {
        match self.output(
            frame,
            #[cfg(windows)]
            None,
        )? {
            Some(WatchFrame::Pixels(picture)) => Ok(Some(picture)),
            None => Ok(None),
            #[cfg(windows)]
            Some(WatchFrame::Shared) => unreachable!("no shared texture offered"),
        }
    }

    /// A shared frame has already been published to the window. On a
    /// resize, the first frame uses pixels to negotiate a matching target.
    pub fn decode_watch(
        &mut self,
        frame: &[u8],
        _writer: &mut crate::frames::Writer,
        _input: (u32, u32),
        _maximum: (u32, u32),
        _turn: crate::picture::Turn,
    ) -> Result<Option<WatchFrame<'_>>> {
        #[cfg(windows)]
        let target = _writer
            .shared_target(self.gpu == Some("D3D11VA") && _turn == crate::picture::Turn::default())
            .map(|(slot, token)| {
                let (width, height) = crate::picture::fit(_input.0, _input.1, _maximum);
                SharedTarget {
                    slot,
                    token,
                    width,
                    height,
                    input_width: _input.0,
                    input_height: _input.1,
                }
            });
        let decoded = self.output(
            frame,
            #[cfg(windows)]
            target.as_ref(),
        )?;
        #[cfg(windows)]
        if let (Some(WatchFrame::Shared), Some(t)) = (&decoded, target) {
            _writer.write_shared(t.width, t.height, t.token);
        }
        Ok(decoded)
    }

    fn output(
        &mut self,
        frame: &[u8],
        #[cfg(windows)] target: Option<&SharedTarget>,
    ) -> Result<Option<WatchFrame<'_>>> {
        let mut raw = RawPicture::zeroed();
        // SAFETY: the frame outlives the call; the picture points into the
        // decoder, which `Picture` borrows.
        let mut decoded = unsafe {
            #[cfg(all(windows, hwdec))]
            if let Some(target) = target {
                // Only the D3D11VA decoder receives targets. The target
                // describes a texture, never an address in another process.
                yapfast_hwdec_output(self.raw, frame.as_ptr(), frame.len(), &mut raw, target)
            } else {
                (self.decode)(self.raw, frame.as_ptr(), frame.len(), &mut raw)
            }
            #[cfg(not(all(windows, hwdec)))]
            (self.decode)(self.raw, frame.as_ptr(), frame.len(), &mut raw)
        };
        if self.gpu.is_some() && decoded < 0 {
            self.consecutive_failures += 1;
            let limit = if self.decoded_any {
                MAX_CONSECUTIVE_HW_FAILURES
            } else {
                MAX_PRE_FIRST_HW_FAILURES
            };
            let fatal_hw = decoded == -2 || self.consecutive_failures >= limit;
            if fatal_hw {
                self.fallback_to_software(decoded == -2 || !self.decoded_any)?;
                raw = RawPicture::zeroed();
                // This frame decodes in software if it's a keyframe; else the
                // decoder fails until one comes, which the caller asks for.
                // SAFETY: the frame outlives the call; `self.raw` is the fresh
                // software decoder opened above.
                decoded = unsafe { (self.decode)(self.raw, frame.as_ptr(), frame.len(), &mut raw) };
            }
        }
        match decoded {
            ..0 => bail!("could not decode a {:?} frame ({decoded})", self.codec),
            // FFmpeg's HEVC decoder skips the frames before a keyframe without
            // an error, and nobody would ask for one.
            0 if self.restarting => bail!("the {:?} decoder waits for a keyframe", self.codec),
            0 => Ok(None),
            _ => {
                self.decoded_any = true;
                self.restarting = false;
                self.consecutive_failures = 0;
                #[cfg(windows)]
                if decoded == 2 && target.is_some() {
                    return Ok(Some(WatchFrame::Shared));
                }
                let nv12 = raw.v.is_null() && raw.v_stride == 0;
                if raw.width <= 0
                    || raw.height <= 0
                    || raw.y_stride <= 0
                    || raw.u_stride <= 0
                    || raw.y.is_null()
                    || raw.u.is_null()
                    || (!nv12 && (raw.v_stride <= 0 || raw.v.is_null()))
                {
                    bail!("the {:?} decoder gave an empty picture", self.codec);
                }
                let (width, height) = (raw.width as u32, raw.height as u32);
                let chroma = height.div_ceil(2) as usize;
                // SAFETY: the decoder's planes hold `height` rows of luma and
                // half as many of each chroma plane, at these strides.
                let plane = |data: *const c_uchar, stride: c_int, rows: usize| unsafe {
                    std::slice::from_raw_parts(data, stride as usize * rows)
                };
                Ok(Some(WatchFrame::Pixels(Picture {
                    width,
                    height,
                    y: plane(raw.y, raw.y_stride, height as usize),
                    u: plane(raw.u, raw.u_stride, chroma),
                    v: if nv12 {
                        &[]
                    } else {
                        plane(raw.v, raw.v_stride, chroma)
                    },
                    strides: [
                        raw.y_stride as u32,
                        raw.u_stride as u32,
                        if nv12 { 0 } else { raw.v_stride as u32 },
                    ],
                })))
            }
        }
    }
}

impl Picture<'_> {
    /// The picture's planes, as a feed's sink takes them.
    pub fn i420(&self) -> crate::picture::I420<'_> {
        crate::picture::I420 {
            width: self.width,
            height: self.height,
            y: self.y,
            u: self.u,
            v: self.v,
            strides: self.strides,
        }
    }

    /// Writes the picture as RGBA, `width * 4` bytes a row.
    pub fn to_rgba(&self, out: &mut [u8]) {
        self.i420()
            .to_rgba(&mut Vec::new(), out, self.width, self.height);
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: raw came from the constructor `free` belongs with, and
        // is freed once.
        unsafe { (self.free)(self.raw) };
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod fixtures {
    /// The first access unit of an Annex B recording: up to its second
    /// delimiter, whose NAL header starts with `delimiter`.
    pub fn first_unit(file: &[u8], delimiter: u8) -> &[u8] {
        let second = (1..file.len() - 4)
            .find(|&at| file[at..at + 5] == [0, 0, 0, 1, delimiter])
            .unwrap();
        &file[..second]
    }

    /// The first temporal unit of an AV1 recording: its OBUs, each giving
    /// its size, up to the second temporal delimiter (type 2).
    pub fn first_temporal_unit(file: &[u8]) -> Vec<u8> {
        let mut at = 0;
        loop {
            let (mut size, mut used) = (0, 0);
            while file[at + 1 + used] & 0x80 != 0 {
                size |= usize::from(file[at + 1 + used] & 0x7f) << (7 * used);
                used += 1;
            }
            size |= usize::from(file[at + 1 + used]) << (7 * used);
            let next = at + 2 + used + size;
            if at > 0 && (file[at] >> 3) & 0x0f == 2 {
                return file[..at].to_vec();
            }
            at = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{first_temporal_unit, first_unit};
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testing/fixtures")
                .join(name),
        )
        .unwrap()
    }

    fn check_with(mut decoder: Decoder, frame: &[u8]) {
        let codec = decoder.codec();
        let picture = decoder
            .decode(frame)
            .unwrap()
            .expect("a picture from a keyframe");
        assert_eq!((picture.width, picture.height), (320, 180), "{codec:?}");
        let mut rgba = vec![0; 320 * 180 * 4];
        picture.to_rgba(&mut rgba);
        assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        let colours: std::collections::HashSet<_> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0] / 32)
            .collect();
        assert!(
            colours.len() > 3,
            "{codec:?} decoded to a picture, not a flat colour"
        );
        assert!(decoder.decode(b"not video").is_err() || codec != Codec::Vp8);
    }

    fn check(codec: Codec, frame: &[u8]) {
        check_with(Decoder::new(codec).unwrap(), frame);
        check_with(Decoder::on_gpu(codec).unwrap(), frame);
    }

    #[test]
    fn falls_back_to_software_on_fatal_and_sustained_hw_errors() {
        unsafe extern "C" fn fail_unsupported(
            _: *mut Raw,
            _: *const c_uchar,
            _: usize,
            _: *mut RawPicture,
        ) -> c_int {
            -2
        }
        unsafe extern "C" fn fail_transient(
            _: *mut Raw,
            _: *const c_uchar,
            _: usize,
            _: *mut RawPicture,
        ) -> c_int {
            -1
        }
        unsafe extern "C" fn noop_free(_: *mut Raw) {}

        let file = fixture("stream-h264.h264");
        let h264 = first_unit(&file, 9);

        // Fatal -2 falls back on the very same frame and decodes it in software.
        let mut dec = Decoder {
            raw: std::ptr::null_mut(),
            codec: Codec::H264,
            threads: 1,
            gpu: Some("VA-API"),
            decoded_any: false,
            consecutive_failures: 0,
            restarting: false,
            decode: fail_unsupported,
            free: noop_free,
        };
        let pic = dec.decode(h264).unwrap().expect("decoded after fallback");
        assert_eq!((pic.width, pic.height), (320, 180));
        assert!(dec.gpu.is_none());
        assert_eq!(dec.engine(), "FFmpeg");

        // Sustained transient failures after a decoded picture fall back at MAX_CONSECUTIVE_HW_FAILURES.
        let mut dec = Decoder {
            raw: std::ptr::null_mut(),
            codec: Codec::H264,
            threads: 1,
            gpu: Some("VA-API"),
            decoded_any: true,
            consecutive_failures: 0,
            restarting: false,
            decode: fail_transient,
            free: noop_free,
        };
        for _ in 0..MAX_CONSECUTIVE_HW_FAILURES - 1 {
            assert!(dec.decode(h264).is_err());
            assert!(dec.gpu.is_some());
        }
        let pic = dec.decode(h264).unwrap().expect("decoded after threshold");
        assert_eq!((pic.width, pic.height), (320, 180));
        assert!(dec.gpu.is_none());

        // Taking over between keyframes, software says it needs one, for
        // every codec, until it has decoded a picture.
        #[cfg(hevcdec)]
        {
            let file = fixture("stream-h265.h265");
            let first = first_unit(&file, 35 << 1);
            let second = first_unit(&file[first.len()..], 35 << 1);
            let mut dec = Decoder {
                raw: std::ptr::null_mut(),
                codec: Codec::H265,
                threads: 1,
                gpu: Some("VA-API"),
                decoded_any: true,
                consecutive_failures: MAX_CONSECUTIVE_HW_FAILURES - 1,
                restarting: false,
                decode: fail_transient,
                free: noop_free,
            };
            assert!(dec.decode(second).is_err());
            assert!(dec.gpu.is_none());
            assert!(dec.decode(second).is_err());
            assert!(dec.decode(first).unwrap().is_some());
            assert!(dec.decode(second).unwrap().is_some());
        }
    }

    #[cfg(all(windows, hwdec))]
    #[test]
    #[ignore = "requires a D3D11 adapter with H264, HEVC and AV1 decoding"]
    fn d3d11va_decodes_without_software_fallback() {
        let h264 = fixture("stream-h264.h264");
        let hevc = fixture("stream-h265.h265");
        let av1 = first_temporal_unit(&fixture("stream-av1.obu"));
        for (codec, unit) in [
            (Codec::H264, first_unit(&h264, 9)),
            (Codec::H265, first_unit(&hevc, 35 << 1)),
            (Codec::Av1, av1.as_slice()),
        ] {
            // Exercise D3D11VA directly. The fallback test disables H264
            // for the process, and software must not satisfy this check.
            let slot = hwdec_slot(codec).unwrap() as c_int;
            // SAFETY: the codec slot is valid. Decoder owns the result and
            // calls the matching free function, even on assertion failure.
            let raw = unsafe { yapfast_hwdec_new(slot) };
            assert!(!raw.is_null(), "{codec:?}");
            let mut hw = Decoder {
                raw,
                codec,
                threads: 1,
                gpu: Some("D3D11VA"),
                decoded_any: false,
                consecutive_failures: 0,
                restarting: false,
                decode: yapfast_hwdec_decode,
                free: yapfast_hwdec_free,
            };
            let mut sw = Decoder::new(codec).unwrap();
            let mut expected = vec![0; 320 * 180 * 3 / 2];
            let mut actual = vec![0; expected.len()];
            let mut scratch = Vec::new();
            sw.decode(unit).unwrap().unwrap().i420().pack_yuv(
                &mut scratch,
                &mut expected,
                320,
                180,
            );
            // Reuse the staging texture. The 180 visible rows end before
            // the padded luma plane, so a wrong UV offset changes the pixels.
            for _ in 0..2 {
                let frame = hw.decode(unit).unwrap().unwrap();
                assert_eq!((frame.width, frame.height), (320, 180));
                assert!(frame.i420().is_nv12());
                frame.i420().pack_yuv(&mut scratch, &mut actual, 320, 180);
                assert_eq!(hw.engine(), "D3D11VA");
                assert!(actual == expected, "{codec:?} YUV differs from software");
            }
        }
    }

    #[test]
    fn decodes_the_recorded_streams() {
        let vp8 = fixture("stream-vp8.ivf");
        let header = usize::from(u16::from_le_bytes([vp8[6], vp8[7]]));
        let size = u32::from_le_bytes(vp8[header..header + 4].try_into().unwrap()) as usize;
        check(Codec::Vp8, &vp8[header + 12..header + 12 + size]);
        check(Codec::H264, first_unit(&fixture("stream-h264.h264"), 9));
        // AV1 as it comes, and as DAVE leaves it, the last OBU without its
        // size.
        let unit = first_temporal_unit(&fixture("stream-av1.obu"));
        check(Codec::Av1, &unit);
        let elements = yapfast_discord::rtp::obu_elements(&unit).unwrap();
        let last = elements.last().unwrap();
        // Its header, then a size of one LEB128 byte, or two from 128 on.
        let sized_last = 1 + last.len() + usize::from(last.len() > 128);
        check(
            Codec::Av1,
            &[&unit[..unit.len() - sized_last], last.as_slice()].concat(),
        );
        // H265's delimiter is NAL type 35.
        if cfg!(any(hevcdec, target_os = "macos")) {
            check(
                Codec::H265,
                first_unit(&fixture("stream-h265.h265"), 35 << 1),
            );
        }
    }
}
