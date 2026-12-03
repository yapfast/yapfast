//! Windows HDR10 presentation for Go Live.

use std::ptr::NonNull;

use anyhow::{Result, bail};
use livekit::webrtc::video_frame::{I420Buffer, VideoBuffer};

use crate::{decode::Picture, picture::Turn, stream_worker::Source};

#[repr(C)]
struct RawWindow {
    _private: [u8; 0],
}

#[repr(C)]
struct RawCapture {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Default)]
struct RawFrame {
    pixels: *const u16,
    width: u32,
    height: u32,
    stride: u32,
}

unsafe extern "C" {
    fn yapfast_hdr_window_open(width: u32, height: u32, out: *mut *mut RawWindow) -> i32;
    fn yapfast_hdr_window_poll(window: *mut RawWindow) -> bool;
    fn yapfast_hdr_window_show(
        window: *mut RawWindow,
        pixels: *const u32,
        width: u32,
        height: u32,
    ) -> i32;
    fn yapfast_hdr_window_free(window: *mut RawWindow);
    fn yapfast_hdr_capture_open(id: usize, window: bool, out: *mut *mut RawCapture) -> i32;
    fn yapfast_hdr_capture_frame(capture: *mut RawCapture, frame: *mut RawFrame) -> i32;
    fn yapfast_hdr_capture_unmap(capture: *mut RawCapture);
    fn yapfast_hdr_capture_free(capture: *mut RawCapture);
}

pub(super) struct Capture {
    raw: NonNull<RawCapture>,
    bounds: (u32, u32),
    source_size: (u32, u32),
    sdr: Option<I420Buffer>,
    p010: Vec<u8>,
    what: &'static str,
}

impl Capture {
    pub(super) fn open(source: &Source, bounds: (u32, u32)) -> Result<Option<Self>> {
        let (id, is_window, what) = match *source {
            Source::Display(id) => (id, false, "HDR10 screen"),
            Source::Window(id) => (id, true, "HDR10 window"),
            _ => return Ok(None),
        };
        let mut raw = std::ptr::null_mut();
        // SAFETY: the constructor validates the source ID and writes to raw.
        let hr = unsafe { yapfast_hdr_capture_open(id as usize, is_window, &mut raw) };
        if hr == 0x887a_0004_u32 as i32 {
            // The selected source is on a display without HDR enabled.
            return Ok(None);
        }
        let Some(raw) = NonNull::new(raw) else {
            bail!("Windows Graphics Capture could not start HDR ({hr:#010x})");
        };
        Ok(Some(Self {
            raw,
            bounds,
            source_size: (0, 0),
            sdr: None,
            p010: Vec::new(),
            what,
        }))
    }

    pub(super) fn frame(
        &mut self,
        use_frame: impl FnOnce(&I420Buffer, &[u8], (&'static str, u32, u32)) -> Result<()>,
    ) -> Result<Option<(u32, u32)>> {
        let mut frame = RawFrame::default();
        // SAFETY: capture is owned here and native code fills frame.
        let hr = unsafe { yapfast_hdr_capture_frame(self.raw.as_ptr(), &mut frame) };
        if hr < 0 {
            bail!("HDR capture stopped ({hr:#010x})");
        }
        if hr == 0 {
            self.convert(&frame);
        }
        // Windows can skip unchanged frames. Reuse the last picture so a
        // stationary screen can start sending or answer a keyframe request.
        let Some(sdr) = &self.sdr else {
            return Ok(None);
        };
        let (width, height) = self.source_size;
        use_frame(sdr, &self.p010, (self.what, width, height))?;
        Ok(Some((sdr.width(), sdr.height())))
    }

    fn convert(&mut self, frame: &RawFrame) {
        let size = crate::picture::fit(frame.width, frame.height, self.bounds);
        let sdr = self
            .sdr
            .get_or_insert_with(|| I420Buffer::new(size.0, size.1));
        if (sdr.width(), sdr.height()) != size {
            *sdr = I420Buffer::new(size.0, size.1);
        }
        // SAFETY: the staging texture holds frame.height rows of frame.stride
        // u16 values and remains mapped until unmapped below.
        let pixels = unsafe {
            std::slice::from_raw_parts(frame.pixels, frame.height as usize * frame.stride as usize)
        };
        crate::decode::hdr::from_scrgb(
            pixels,
            frame.stride as usize,
            (frame.width as usize, frame.height as usize),
            sdr,
            &mut self.p010,
        );
        // SAFETY: the pixel slice is no longer used and the capture is live.
        unsafe { yapfast_hdr_capture_unmap(self.raw.as_ptr()) };
        self.source_size = (frame.width, frame.height);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: capture is owned here and dropped on its creating thread.
        unsafe { yapfast_hdr_capture_free(self.raw.as_ptr()) };
    }
}

struct Window(NonNull<RawWindow>);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the viewer owns the window on the thread that created it.
        unsafe { yapfast_hdr_window_free(self.0.as_ptr()) };
    }
}

/// A viewer owns its swap chain only while there is an HDR10 stream to show.
pub(super) struct Viewer {
    window: Option<Window>,
    enabled: bool,
    pixels: Vec<u32>,
}

pub(super) fn enabled() -> bool {
    std::env::var_os("YAPFAST_HDR10").is_some_and(|value| value == "1")
}

impl Viewer {
    pub(super) fn new() -> Self {
        Self {
            window: None,
            enabled: enabled(),
            pixels: Vec::new(),
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        if let Some(window) = &self.window {
            // SAFETY: executed on this window's owning thread.
            if unsafe { yapfast_hdr_window_poll(window.0.as_ptr()) } {
                return true;
            }
            self.disable();
        }
        false
    }

    fn disable(&mut self) {
        self.window = None;
        self.pixels = Vec::new();
        self.enabled = false;
    }

    pub(super) fn show(&mut self, picture: &Picture<'_>, turn: Turn, limit: (u32, u32)) {
        if !self.enabled {
            return;
        }
        if !picture.is_hdr10() {
            self.window = None;
            self.pixels = Vec::new();
            return;
        }
        let (width, height) = turn.upright(picture.width, picture.height);
        let (width, height) = crate::picture::fit(width, height, limit);
        if self.window.is_none() {
            let mut raw = std::ptr::null_mut();
            // SAFETY: raw is writable for the native constructor's output.
            let hr = unsafe { yapfast_hdr_window_open(width, height, &mut raw) };
            let Some(window) = NonNull::new(raw) else {
                tracing::info!(
                    hresult = format_args!("{hr:#010x}"),
                    "HDR output unavailable"
                );
                self.disable();
                return;
            };
            self.window = Some(Window(window));
        }
        let window = self.window.as_ref().expect("opened the HDR window");
        picture.to_hdr10_rgb(&mut self.pixels, (width, height), turn);
        // SAFETY: the window is live, and pixels has width × height values.
        let hr = unsafe {
            yapfast_hdr_window_show(window.0.as_ptr(), self.pixels.as_ptr(), width, height)
        };
        if hr < 0 {
            tracing::info!(hresult = format_args!("{hr:#010x}"), "HDR output stopped");
            self.disable();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::{
        decode::Decoder,
        encode::{Effort, Encoder},
        yapfast_discord::rtp::Codec,
    };

    #[test]
    #[ignore = "requires an active HDR display and an HDR10 hardware encoder"]
    fn captures_and_presents_on_an_hdr_display() {
        let mut capture = crate::stream_worker::shareable()
            .into_iter()
            .filter(|candidate| matches!(candidate.source, Source::Display(_)))
            .find_map(|candidate| Capture::open(&candidate.source, (320, 192)).unwrap())
            .expect("enable HDR in Windows on a display before running this test");
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut encoder: Option<Encoder> = None;
        let mut encoded = None;
        let mut pts = 0;
        while encoded.is_none() {
            capture
                .frame(|sdr, p010, _| {
                    let (width, height) = (sdr.width(), sdr.height());
                    if encoder.is_none() {
                        encoder = Some(
                            [Codec::Av1, Codec::H265]
                                .into_iter()
                                .find_map(|codec| {
                                    Encoder::new_hdr10(
                                        codec,
                                        width,
                                        height,
                                        30,
                                        2_000,
                                        Effort::Light,
                                    )
                                    .ok()
                                })
                                .expect("no HDR10 encoder opened"),
                        );
                        eprintln!("opened {}", encoder.as_ref().unwrap().engine());
                    }
                    let (y, uv) = p010.split_at(width as usize * height as usize * 2);
                    let encoder = encoder.as_mut().unwrap();
                    encoded = encoder.encode_hdr10(y, uv, [width * 2; 2], pts, pts == 0)?;
                    pts += 3_000;
                    Ok(())
                })
                .unwrap();
            if encoded.is_none() {
                assert!(
                    Instant::now() < deadline,
                    "capture and encoder did not deliver an HDR frame"
                );
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        drop(capture);

        let encoded = encoded.unwrap();
        let codec = encoder.as_ref().unwrap().codec();
        let mut decoder = Decoder::new(codec).unwrap();
        let picture = decoder.decode(encoded.data.as_ref()).unwrap().unwrap();
        assert!(picture.is_hdr10());
        let mut viewer = Viewer {
            enabled: true,
            ..Viewer::new()
        };
        viewer.show(&picture, Turn::default(), (320, 192));
        assert!(viewer.poll(), "DXGI did not open the HDR window");
    }
}
