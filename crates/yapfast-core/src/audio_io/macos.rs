use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr::{self, NonNull},
    time::Duration,
};

use anyhow::{Result, anyhow, bail};

use super::Format;

unsafe extern "C" {
    fn yapfast_audio_open(
        device: *const c_char,
        output: bool,
        rate: u32,
        channels: u32,
        floating: bool,
        capacity: u32,
        error: *mut i32,
    ) -> *mut c_void;
    fn yapfast_audio_close(audio: *mut c_void);
    fn yapfast_audio_read(audio: *mut c_void, data: *mut u8, length: usize) -> i32;
    fn yapfast_audio_write(audio: *mut c_void, data: *const u8, length: usize) -> i32;
    fn yapfast_audio_drain(audio: *mut c_void) -> i32;
    fn yapfast_audio_pending(audio: *mut c_void) -> u32;
    fn yapfast_audio_device_uid(number: u32, buffer: *mut c_char, length: usize) -> bool;
    #[cfg(feature = "discord")]
    fn yapfast_audio_endpoint(
        device: *const c_char,
        output: bool,
        buffer: *mut c_char,
        length: usize,
    ) -> bool;
}

struct Queue(NonNull<c_void>);

// SAFETY: The queue's own callbacks synchronize their shared state, and
// only the owning Rust thread can drive or dispose the queue.
unsafe impl Send for Queue {}

impl Queue {
    fn open(
        device: Option<&CStr>,
        output: bool,
        format: Format,
        fragment: Duration,
    ) -> Result<Self> {
        let bytes = format.bytes(fragment).max(format.frame_bytes());
        let capacity = u32::try_from(bytes)?;
        let mut error = 0;
        // SAFETY: device is a terminated string or null. The native queue
        // looks up and retains its own device identifier.
        let raw = unsafe {
            yapfast_audio_open(
                device.map_or(ptr::null(), CStr::as_ptr),
                output,
                format.rate,
                u32::from(format.channels),
                format.float,
                capacity,
                &mut error,
            )
        };
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| anyhow!("Could not open the macOS audio device ({error})."))
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        // SAFETY: The queue belongs to this handle. Disposal waits for callbacks.
        unsafe { yapfast_audio_close(self.0.as_ptr()) };
    }
}

fn status(error: i32) -> Result<()> {
    if error != 0 {
        bail!("macOS audio queue failed ({error}).");
    }
    Ok(())
}

pub struct Input(Queue);

impl Input {
    pub fn open(
        device: Option<&str>,
        _: &'static str,
        format: Format,
        fragment: Duration,
    ) -> Result<Self> {
        let device = device.map(CString::new).transpose()?;
        Queue::open(device.as_deref(), false, format, fragment).map(Self)
    }

    pub fn read(&mut self, samples: &mut [u8]) -> Result<()> {
        // SAFETY: This queue is open for input and samples is writable for this call.
        status(unsafe {
            yapfast_audio_read(self.0.0.as_ptr(), samples.as_mut_ptr(), samples.len())
        })
    }
}

pub struct Output {
    queue: Option<Queue>,
    device: Option<CString>,
    format: Format,
    fragment: Duration,
}

impl Output {
    pub fn open(
        device: Option<&str>,
        _: &'static str,
        format: Format,
        queue: Option<Duration>,
    ) -> Result<Self> {
        let device = device.map(CString::new).transpose()?;
        let fragment = queue.unwrap_or(Duration::from_millis(30)) / 3;
        let queue = Some(Queue::open(device.as_deref(), true, format, fragment)?);
        Ok(Self {
            queue,
            device,
            format,
            fragment,
        })
    }

    pub fn write(&mut self, samples: &[u8]) -> Result<()> {
        if self.queue.is_none() {
            self.queue = Some(Queue::open(
                self.device.as_deref(),
                true,
                self.format,
                self.fragment,
            )?);
        }
        let queue = self.queue.as_ref().expect("output queue is open");
        // SAFETY: The bytes are readable until the native queue copies them.
        status(unsafe { yapfast_audio_write(queue.0.as_ptr(), samples.as_ptr(), samples.len()) })
    }

    pub fn drain(&mut self) -> Result<()> {
        match &self.queue {
            // SAFETY: The output queue is open and owned by self.
            Some(queue) => status(unsafe { yapfast_audio_drain(queue.0.as_ptr()) }),
            None => Ok(()),
        }
    }

    pub fn flush(&mut self) {
        self.queue = None;
    }

    pub fn latency(&self) -> Duration {
        let Some(queue) = &self.queue else {
            return Duration::ZERO;
        };
        // SAFETY: The native queue is live and reads its counter under its lock.
        let bytes = unsafe { yapfast_audio_pending(queue.0.as_ptr()) };
        Duration::from_secs_f64(
            f64::from(bytes) / self.format.frame_bytes() as f64 / f64::from(self.format.rate),
        )
    }
}

#[cfg(feature = "discord")]
pub fn endpoint(device: Option<&str>, output: bool) -> String {
    let Ok(device) = device.map(CString::new).transpose() else {
        return String::new();
    };
    let mut uid = [0; 1024];
    // SAFETY: The device pointer is a terminated string or null. The output
    // is writable for its specified size and is read only on success.
    let found = unsafe {
        yapfast_audio_endpoint(
            device.as_deref().map_or(ptr::null(), CStr::as_ptr),
            output,
            uid.as_mut_ptr(),
            uid.len(),
        )
    };
    if !found {
        return String::new();
    }
    // SAFETY: Core Foundation writes a terminated string on success.
    unsafe { CStr::from_ptr(uid.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

/// LiveKit's id for the system's default device.
const DEFAULT: &str = "default";

/// How an id names a device.
#[derive(Debug, PartialEq, Eq)]
enum DeviceId<'a> {
    /// The system's default device.
    Default,
    /// CoreAudio's device number, as LiveKit reports and older saves hold.
    Number(u32),
    /// The device's UID, which outlives its number.
    Uid(&'a str),
}

impl<'a> DeviceId<'a> {
    fn parse(id: &'a str) -> Self {
        if id == DEFAULT {
            return Self::Default;
        }
        match id.parse() {
            Ok(number) => Self::Number(number),
            Err(_) => Self::Uid(id),
        }
    }
}

/// Yapfast's id for the device LiveKit calls `guid`: its CoreAudio UID, which
/// outlives the device number LiveKit reports, or `guid` itself when it names
/// no device.
pub(crate) fn device_id(guid: &str) -> String {
    device_id_with(guid, |number| {
        let mut uid = [0; 1024];
        // SAFETY: The output is writable for its length and read only on success.
        let found = unsafe { yapfast_audio_device_uid(number, uid.as_mut_ptr(), uid.len()) };
        found.then(|| {
            // SAFETY: CoreAudio writes a terminated string on success.
            unsafe { CStr::from_ptr(uid.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })
    })
}

fn device_id_with(guid: &str, uid_of: impl FnOnce(u32) -> Option<String>) -> String {
    match DeviceId::parse(guid) {
        DeviceId::Number(number) => uid_of(number).unwrap_or_else(|| guid.to_owned()),
        DeviceId::Default | DeviceId::Uid(_) => guid.to_owned(),
    }
}

#[cfg_attr(
    not(feature = "discord"),
    allow(dead_code, reason = "called only with Discord")
)]
pub fn raise_priority(priority: super::Priority) -> Result<&'static str, String> {
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
    }
    // SAFETY: QOS_CLASS_USER_INTERACTIVE, at the highest relative priority
    // in the class for playback and one step below that for capture.
    let error = unsafe {
        pthread_set_qos_class_self_np(
            0x21,
            match priority {
                super::Priority::Playback => 0,
                super::Priority::Capture => -1,
            },
        )
    };
    if error == 0 {
        Ok("user interactive QoS")
    } else {
        Err(format!("pthread QoS ({error})"))
    }
}

#[cfg(feature = "discord")]
pub fn full_speed(_: bool) {}

#[cfg(feature = "discord")]
pub fn others(
    skip: fn(&str) -> bool,
    heard: super::Hear,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<std::thread::JoinHandle<()>> {
    capture(0, skip, heard, stop)
}

#[cfg(feature = "discord")]
pub fn window_audio(
    window: u64,
    heard: super::Hear,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<std::thread::JoinHandle<()>> {
    if window == 0 {
        bail!("No window was selected for audio capture.");
    }
    capture(window, |_| false, heard, stop)
}

#[cfg(feature = "discord")]
fn capture(
    window: u64,
    skip: fn(&str) -> bool,
    heard: super::Hear,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<std::thread::JoinHandle<()>> {
    use super::Heard;
    use std::sync::{atomic::Ordering, mpsc};

    struct Capture {
        skip: fn(&str) -> bool,
        heard: super::Hear,
    }

    unsafe extern "C" {
        fn yapfast_stream_audio_open(
            window: u64,
            samples: extern "C" fn(*mut c_void, *const f32, usize),
            skip: extern "C" fn(*mut c_void, *const c_char) -> bool,
            context: *mut c_void,
        ) -> *mut c_void;
        fn yapfast_stream_audio_close(handle: *mut c_void);
    }

    extern "C" fn samples(context: *mut c_void, samples: *const f32, len: usize) {
        // SAFETY: ScreenCaptureKit runs these callbacks on one serial queue.
        let capture = unsafe { &mut *context.cast::<Capture>() };
        // SAFETY: The buffer is aligned and readable for this callback.
        let samples = unsafe { std::slice::from_raw_parts(samples, len) };
        (capture.heard)(Heard::Samples { source: 1, samples });
    }

    extern "C" fn excluded(context: *mut c_void, name: *const c_char) -> bool {
        // SAFETY: Called during setup, before the queue can call samples.
        let capture = unsafe { &*context.cast::<Capture>() };
        // SAFETY: The app name or bundle identifier is a live, terminated string.
        let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
        (capture.skip)(&name.to_lowercase())
    }

    let (ready, result) = mpsc::sync_channel(1);
    let thread = std::thread::Builder::new()
        .name("yapfast-screen-audio".into())
        .spawn(move || {
            let mut state = Box::new(Capture { skip, heard });
            (state.heard)(Heard::Started {
                source: 1,
                process: None,
            });
            // SAFETY: State stays boxed until close has disabled and drained
            // the audio callback, or open reports failure without a callback.
            let handle = unsafe {
                yapfast_stream_audio_open(
                    window,
                    samples,
                    excluded,
                    std::ptr::from_mut(state.as_mut()).cast(),
                )
            };
            if handle.is_null() {
                (state.heard)(Heard::Stopped { source: 1 });
                let _ = ready.send(false);
                return;
            }
            if ready.send(true).is_ok() {
                while !stop.load(Ordering::Acquire) {
                    std::thread::park_timeout(Duration::from_millis(100));
                }
            }
            // SAFETY: This handle is live and closed only by its owner.
            unsafe { yapfast_stream_audio_close(handle) };
            (state.heard)(Heard::Stopped { source: 1 });
        })?;
    if !result.recv().unwrap_or(false) {
        let _ = thread.join();
        bail!(
            "Could not start macOS stream audio. Check Screen & System Audio Recording permission and the selected window."
        );
    }
    Ok(thread)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_uids_outlive_device_numbers() {
        // LiveKit's device number becomes its UID, which outlives it.
        assert_eq!(
            device_id_with("42", |number| (number == 42)
                .then(|| "BuiltInSpeakerDevice".into())),
            "BuiltInSpeakerDevice"
        );
        // A number that names no device is kept, as a legacy save holds it.
        assert_eq!(device_id_with("42", |_| None), "42");
        // Defaults and UIDs are already what Yapfast saves and looks up.
        assert_eq!(
            device_id_with(DEFAULT, |_| panic!("default is no device number")),
            DEFAULT
        );
        assert_eq!(
            device_id_with("BuiltInSpeakerDevice", |_| panic!(
                "a UID is no device number"
            )),
            "BuiltInSpeakerDevice"
        );
        assert_eq!(DeviceId::parse(DEFAULT), DeviceId::Default);
        assert_eq!(DeviceId::parse("42"), DeviceId::Number(42));
        assert_eq!(
            DeviceId::parse("BuiltInSpeakerDevice"),
            DeviceId::Uid("BuiltInSpeakerDevice")
        );
    }
}
