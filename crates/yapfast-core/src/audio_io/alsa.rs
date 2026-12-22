//! Native ALSA PCM streams, loaded only on machines without a PulseAudio server.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void},
    ptr::{self, NonNull},
    sync::OnceLock,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use libloading::Library;

use super::Format;
use crate::voice::Device;

const PREFIX: &str = "alsa:";

type Pcm = c_void;

// ALSA's stable C ABI. Keeping the library here makes it optional at startup
// and keeps its functions valid for the lifetime of every PCM handle.
macro_rules! api {
    ($($name:ident($($parameter:ident: $ty:ty),*) -> $ret:ty;)*) => {
        struct Api {
            _library: Library,
            $($name: unsafe extern "C" fn($($ty),*) -> $ret,)*
        }

        impl Api {
            fn load() -> Result<Self> {
                // SAFETY: these are the documented signatures of libasound.so.2.
                unsafe {
                    let library = Library::new("libasound.so.2")?;
                    Ok(Self {
                        $($name: *library.get(concat!(stringify!($name), "\0").as_bytes())?,)*
                        _library: library,
                    })
                }
            }
        }
    }
}

api! {
    snd_pcm_open(pcm: *mut *mut Pcm, name: *const c_char, stream: c_int, mode: c_int) -> c_int;
    snd_pcm_nonblock(pcm: *mut Pcm, nonblock: c_int) -> c_int;
    snd_pcm_close(pcm: *mut Pcm) -> c_int;
    snd_pcm_format_value(name: *const c_char) -> c_int;
    snd_pcm_set_params(pcm: *mut Pcm, format: c_int, access: c_int, channels: c_uint, rate: c_uint, soft_resample: c_int, latency: c_uint) -> c_int;
    snd_pcm_writei(pcm: *mut Pcm, buffer: *const c_void, frames: c_ulong) -> c_long;
    snd_pcm_readi(pcm: *mut Pcm, buffer: *mut c_void, frames: c_ulong) -> c_long;
    snd_pcm_recover(pcm: *mut Pcm, error: c_int, silent: c_int) -> c_int;
    snd_pcm_drain(pcm: *mut Pcm) -> c_int;
    snd_pcm_drop(pcm: *mut Pcm) -> c_int;
    snd_pcm_prepare(pcm: *mut Pcm) -> c_int;
    snd_pcm_delay(pcm: *mut Pcm, delay: *mut c_long) -> c_int;
    snd_strerror(error: c_int) -> *const c_char;
    snd_device_name_hint(card: c_int, interface: *const c_char, hints: *mut *mut *mut c_void) -> c_int;
    snd_device_name_get_hint(hint: *const c_void, id: *const c_char) -> *mut c_char;
    snd_device_name_free_hint(hints: *mut *mut c_void) -> c_int;
}

fn api() -> Result<&'static Api> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| Api::load().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(|error| anyhow::anyhow!("ALSA is unavailable: {error}"))
}

fn check(api: &Api, result: c_int) -> Result<()> {
    if result < 0 {
        // SAFETY: ALSA returns a static NUL-terminated error message.
        let message = unsafe { CStr::from_ptr((api.snd_strerror)(result)) };
        bail!("ALSA: {}", message.to_string_lossy());
    }
    Ok(())
}

fn pcm_name(device: Option<&str>) -> Result<&str> {
    match device {
        None => Ok("default"),
        Some(id) if id.starts_with("name:default: ") => Ok("default"),
        Some(id) => id.strip_prefix(PREFIX).context("ALSA device not found"),
    }
}

#[cfg(feature = "discord")]
pub fn endpoint(device: Option<&str>, _: bool) -> String {
    pcm_name(device)
        .ok()
        .filter(|name| *name != "default")
        .unwrap_or_default()
        .to_owned()
}

pub fn devices(output: bool) -> Result<Vec<Device>> {
    let api = api()?;
    let mut hints = ptr::null_mut();
    // SAFETY: ALSA allocates a null-terminated array, freed below.
    check(api, unsafe {
        (api.snd_device_name_hint)(-1, c"pcm".as_ptr(), &mut hints)
    })?;
    let mut devices = vec![Device {
        id: format!("{PREFIX}default"),
        name: "Default".into(),
    }];
    if hints.is_null() {
        return Ok(devices);
    }
    let mut cursor = hints;
    // SAFETY: each entry remains valid until snd_device_name_free_hint.
    unsafe {
        while !(*cursor).is_null() {
            let hint = *cursor;
            cursor = cursor.add(1);
            let direction = hint_value(api, hint, c"IOID");
            if direction.as_deref() == Some(if output { "Input" } else { "Output" }) {
                continue;
            }
            let Some(name) = hint_value(api, hint, c"NAME") else {
                continue;
            };
            if matches!(name.as_str(), "default" | "null" | "pulse" | "pipewire") {
                continue;
            }
            let id = format!("{PREFIX}{name}");
            if devices.iter().any(|device| device.id == id) {
                continue;
            }
            let description = hint_value(api, hint, c"DESC").unwrap_or(name);
            devices.push(Device {
                id,
                name: description.replace('\n', " - "),
            });
        }
        (api.snd_device_name_free_hint)(hints);
    }
    Ok(devices)
}

unsafe fn hint_value(api: &Api, hint: *const c_void, key: &CStr) -> Option<String> {
    // SAFETY: hint is live, and ALSA returns an owned malloc string or null.
    let value = unsafe { (api.snd_device_name_get_hint)(hint, key.as_ptr()) };
    if value.is_null() {
        return None;
    }
    // SAFETY: the non-null value is an allocated NUL-terminated string.
    let text = unsafe { CStr::from_ptr(value) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: ALSA specifies that hint strings must be freed with free().
    unsafe { libc::free(value.cast()) };
    Some(text)
}

pub struct Stream {
    api: &'static Api,
    pcm: NonNull<Pcm>,
    format: Format,
}

// SAFETY: a PCM is exclusively owned by one stream, which may move between
// threads. All I/O uses an exclusive borrow and the handle is closed once.
unsafe impl Send for Stream {}

impl Stream {
    pub fn open(
        device: Option<&str>,
        output: bool,
        format: Format,
        queue: Duration,
    ) -> Result<Self> {
        let name = pcm_name(device)?;
        match Self::open_pcm(name, output, format, queue) {
            Err(error) if name == "default" => {
                // A distribution can configure its default PCM to use PulseAudio.
                // Try ALSA's system PCM if that configured default cannot open.
                Self::open_pcm("sysdefault", output, format, queue)
                    .with_context(|| format!("ALSA default also failed: {error:#}"))
            }
            result => result,
        }
    }

    fn open_pcm(name: &str, output: bool, format: Format, queue: Duration) -> Result<Self> {
        let api = api()?;
        ensure!(format.rate > 0 && format.channels > 0, "Invalid PCM format");
        let name = CString::new(name)?;
        let mut pcm = ptr::null_mut();
        // SND_PCM_STREAM_PLAYBACK = 0, SND_PCM_STREAM_CAPTURE = 1.
        // Open with SND_PCM_NONBLOCK (1), so a busy hardware PCM cannot
        // hold up a sound thread while it tries to open the device.
        // SAFETY: all pointers are valid and ALSA writes the new owned handle.
        check(api, unsafe {
            (api.snd_pcm_open)(&mut pcm, name.as_ptr(), i32::from(!output), 1)
        })
        .with_context(|| format!("could not open ALSA PCM {}", name.to_string_lossy()))?;
        let stream = Self {
            api,
            pcm: NonNull::new(pcm).context("ALSA returned no PCM")?,
            format,
        };
        // SAFETY: switch the live PCM back to blocking I/O for playback/capture.
        check(api, unsafe { (api.snd_pcm_nonblock)(pcm, 0) })?;
        let sample = match (format.float, cfg!(target_endian = "little")) {
            (true, true) => c"FLOAT_LE",
            (true, false) => c"FLOAT_BE",
            (false, true) => c"S16_LE",
            (false, false) => c"S16_BE",
        };
        let latency = u32::try_from(queue.as_micros().max(1))?;
        // SAFETY: live PCM, native-endian interleaved samples, allowing ALSA's
        // plug layer to resample. SND_PCM_ACCESS_RW_INTERLEAVED = 3.
        check(api, unsafe {
            (api.snd_pcm_set_params)(
                pcm,
                (api.snd_pcm_format_value)(sample.as_ptr()),
                3,
                u32::from(format.channels),
                format.rate,
                1,
                latency,
            )
        })?;
        Ok(stream)
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.transfer(bytes.as_ptr().cast_mut(), bytes.len(), true)
    }

    pub fn read(&mut self, bytes: &mut [u8]) -> Result<()> {
        self.transfer(bytes.as_mut_ptr(), bytes.len(), false)
    }

    fn transfer(&mut self, buffer: *mut u8, length: usize, output: bool) -> Result<()> {
        let frame = self.format.frame_bytes();
        ensure!(length.is_multiple_of(frame), "Incomplete ALSA PCM frame");
        let mut offset = 0;
        let mut recovered = false;
        while offset < length {
            let frames = c_ulong::try_from((length - offset) / frame)?;
            // SAFETY: offset is within the buffer, and the count is in frames.
            // The write function reads, and the read function writes, this region.
            let result = unsafe {
                let data = buffer.add(offset).cast();
                if output {
                    (self.api.snd_pcm_writei)(self.pcm.as_ptr(), data, frames)
                } else {
                    (self.api.snd_pcm_readi)(self.pcm.as_ptr(), data, frames)
                }
            };
            if result < 0 {
                if recovered {
                    // The device failed again without transferring anything.
                    // Let the caller's existing reconnect logic reopen it.
                    check(self.api, result as c_int)?;
                }
                // SAFETY: recover an interrupted or underrun/overrun PCM.
                check(self.api, unsafe {
                    (self.api.snd_pcm_recover)(self.pcm.as_ptr(), result as c_int, 1)
                })?;
                recovered = true;
                continue;
            }
            ensure!(
                result > 0 && result as c_ulong <= frames,
                "ALSA PCM made no progress"
            );
            offset += result as usize * frame;
            recovered = false;
        }
        Ok(())
    }

    pub fn drain(&mut self) -> Result<()> {
        // SAFETY: the PCM is live and exclusively owned.
        check(self.api, unsafe {
            (self.api.snd_pcm_drain)(self.pcm.as_ptr())
        })?;
        // SAFETY: the PCM remains open after a drain and can be prepared again.
        check(self.api, unsafe {
            (self.api.snd_pcm_prepare)(self.pcm.as_ptr())
        })
    }

    pub fn flush(&mut self) {
        // SAFETY: drop pending samples and prepare the same live PCM again.
        unsafe {
            (self.api.snd_pcm_drop)(self.pcm.as_ptr());
            (self.api.snd_pcm_prepare)(self.pcm.as_ptr());
        }
    }

    pub fn latency(&self) -> Duration {
        let mut frames = 0;
        // SAFETY: live PCM and valid out pointer.
        if unsafe { (self.api.snd_pcm_delay)(self.pcm.as_ptr(), &mut frames) } < 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(frames.max(0) as f64 / f64::from(self.format.rate))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: this is the sole owner of the open PCM.
        unsafe { (self.api.snd_pcm_close)(self.pcm.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_native_and_default_device_ids() {
        assert_eq!(pcm_name(None).unwrap(), "default");
        assert_eq!(
            pcm_name(Some("name:default: USB Headset")).unwrap(),
            "default"
        );
        assert!(pcm_name(Some("name:USB Headset")).is_err());
        assert_eq!(
            pcm_name(Some("alsa:plughw:CARD=USB")).unwrap(),
            "plughw:CARD=USB"
        );
    }

    #[test]
    #[ignore = "requires libasound and its built-in null PCM"]
    fn null_pcm_plays_and_records_native_samples() {
        for float in [false, true] {
            let format = Format {
                rate: 48_000,
                channels: 2,
                float,
            };
            let queue = Duration::from_millis(20);
            let mut output = Stream::open(Some("alsa:null"), true, format, queue).unwrap();
            let mut input = Stream::open(Some("alsa:null"), false, format, queue).unwrap();
            let mut samples = vec![0; format.bytes(queue)];
            output.write(&samples).unwrap();
            output.drain().unwrap();
            output.flush();
            assert!(output.latency() <= queue);
            input.read(&mut samples).unwrap();
            assert!(output.write(&samples[..1]).is_err());
            assert!(input.read(&mut samples[..1]).is_err());
        }
    }
}
