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
    _: fn(&str) -> bool,
    _: super::Hear,
    _: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<std::thread::JoinHandle<()>> {
    bail!("Sharing other applications' sound is unavailable on macOS.")
}
