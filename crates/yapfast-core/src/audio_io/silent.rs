//! Stand-ins for the speakers and the microphone while [`super::silence_audio`]
//! holds: what's written is dropped and what's read is silence, each at the
//! pace a device would take or give it, so code waiting on a stream waits as
//! long as it would. Tests run on them, so a test is never heard and never
//! hears the room.

use std::time::{Duration, Instant};

use super::Format;

/// How long `bytes` of `format` play.
fn length(bytes: usize, format: Format) -> Duration {
    let frames = bytes / format.frame_bytes().max(1);
    Duration::from_secs_f64(frames as f64 / f64::from(format.rate.max(1)))
}

/// Speakers that play nothing.
pub struct Output {
    format: Format,
    /// How much may wait to play before a write waits.
    queue: Duration,
    /// When what's been written so far has played.
    played: Instant,
}

impl Output {
    pub fn open(format: Format, queue: Option<Duration>) -> Self {
        Self {
            format,
            queue: queue.unwrap_or(Duration::from_millis(40)),
            played: Instant::now(),
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let now = Instant::now();
        self.played = self.played.max(now) + length(bytes.len(), self.format);
        let waiting = self.played - now;
        if waiting > self.queue {
            std::thread::sleep(waiting - self.queue);
        }
    }

    pub fn drain(&self) {
        std::thread::sleep(self.latency());
    }

    pub fn flush(&mut self) {
        self.played = Instant::now();
    }

    pub fn latency(&self) -> Duration {
        self.played.saturating_duration_since(Instant::now())
    }
}

/// What tests know of the silent microphones.
#[cfg(test)]
pub mod microphones {
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    /// How many were ever opened, and closed again.
    pub static OPENED: AtomicUsize = AtomicUsize::new(0);
    pub static CLOSED: AtomicUsize = AtomicUsize::new(0);
    /// They hear beeps, loud enough to open the voice gate.
    pub static BEEPS: AtomicBool = AtomicBool::new(false);
}

/// 440 Hz, a quarter of a second in each 0.4 s, as 16-bit samples of
/// `format`, `from` its start.
#[cfg(test)]
fn beep(bytes: &mut [u8], format: Format, from: u64) {
    let rate = u64::from(format.rate.max(1));
    for (at, frame) in bytes.chunks_mut(format.frame_bytes().max(1)).enumerate() {
        let index = from + at as u64;
        let time = index as f32 / rate as f32;
        let on = index % (rate * 2 / 5) < rate / 4;
        let wave = (time * 440.0 * std::f32::consts::TAU).sin();
        let sample = if on { (8000.0 * wave) as i16 } else { 0 };
        for bytes in frame.as_chunks_mut::<2>().0 {
            *bytes = sample.to_ne_bytes();
        }
    }
}

#[cfg(test)]
impl Drop for Input {
    fn drop(&mut self) {
        microphones::CLOSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// A microphone that hears nothing.
pub struct Input {
    format: Format,
    /// When the next read's samples have been heard.
    heard: Instant,
    /// How many frames were read, for the beeps to go on from.
    #[cfg(test)]
    read: u64,
}

impl Input {
    pub fn open(format: Format) -> Self {
        #[cfg(test)]
        microphones::OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            format,
            heard: Instant::now(),
            #[cfg(test)]
            read: 0,
        }
    }

    pub fn read(&mut self, bytes: &mut [u8]) {
        bytes.fill(0);
        #[cfg(test)]
        if microphones::BEEPS.load(std::sync::atomic::Ordering::Relaxed) && !self.format.float {
            beep(bytes, self.format, self.read);
            self.read += (bytes.len() / self.format.frame_bytes().max(1)) as u64;
        }
        let now = Instant::now();
        self.heard = self.heard.max(now) + length(bytes.len(), self.format);
        std::thread::sleep(self.heard - now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_wait_as_a_device_would_and_reads_give_silence() {
        let format = Format {
            rate: 1000,
            channels: 1,
            float: false,
        };
        let mut output = Output::open(format, Some(Duration::from_millis(10)));
        let started = Instant::now();
        // 50 ms of samples, of which 10 ms may wait.
        output.write(&[0; 100]);
        assert!(started.elapsed() >= Duration::from_millis(35));
        assert!(output.latency() <= Duration::from_millis(10));
        output.drain();
        assert!(started.elapsed() >= Duration::from_millis(50));
        let mut input = Input::open(format);
        let mut heard = [1u8; 40];
        let started = Instant::now();
        input.read(&mut heard);
        assert!(started.elapsed() >= Duration::from_millis(18));
        assert_eq!(heard, [0; 40]);
    }
}
