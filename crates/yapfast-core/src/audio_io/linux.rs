//! Select one Linux sound backend on first use. A missing PulseAudio client
//! library or server must not prevent the desktop from starting.

use std::{sync::OnceLock, time::Duration};

use anyhow::Result;

use super::{Format, alsa, pulse};

#[cfg(feature = "discord")]
pub use pulse::full_speed;
pub use pulse::raise_priority;

pub fn uses_alsa() -> bool {
    static ALSA: OnceLock<bool> = OnceLock::new();
    *ALSA.get_or_init(|| match pulse::available() {
        Ok(()) => false,
        Err(error) => {
            tracing::info!(%error, "PulseAudio unavailable, using ALSA");
            true
        }
    })
}

pub enum Output {
    Pulse(pulse::Output),
    Alsa(alsa::Stream),
}

impl Output {
    pub fn open(
        speaker: Option<&str>,
        name: &'static str,
        format: Format,
        queue: Option<Duration>,
    ) -> Result<Self> {
        if uses_alsa() {
            alsa::Stream::open(
                speaker,
                true,
                format,
                queue.unwrap_or(Duration::from_millis(100)),
            )
            .map(Self::Alsa)
        } else {
            pulse::Output::open(speaker, name, format, queue).map(Self::Pulse)
        }
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        match self {
            Self::Pulse(stream) => stream.write(bytes),
            Self::Alsa(stream) => stream.write(bytes),
        }
    }

    pub fn drain(&mut self) -> Result<()> {
        match self {
            Self::Pulse(stream) => stream.drain(),
            Self::Alsa(stream) => stream.drain(),
        }
    }

    pub fn flush(&mut self) {
        match self {
            Self::Pulse(stream) => stream.flush(),
            Self::Alsa(stream) => stream.flush(),
        }
    }

    pub fn latency(&self) -> Duration {
        match self {
            Self::Pulse(stream) => stream.latency(),
            Self::Alsa(stream) => stream.latency(),
        }
    }
}

pub enum Input {
    Pulse(pulse::Input),
    Alsa(alsa::Stream),
}

impl Input {
    pub fn open(
        microphone: Option<&str>,
        name: &'static str,
        format: Format,
        fragment: Duration,
    ) -> Result<Self> {
        if uses_alsa() {
            alsa::Stream::open(microphone, false, format, fragment.saturating_mul(2))
                .map(Self::Alsa)
        } else {
            pulse::Input::open(microphone, name, format, fragment).map(Self::Pulse)
        }
    }

    pub fn read(&mut self, bytes: &mut [u8]) -> Result<()> {
        match self {
            Self::Pulse(stream) => stream.read(bytes),
            Self::Alsa(stream) => stream.read(bytes),
        }
    }
}

#[cfg(feature = "discord")]
pub fn endpoint(device: Option<&str>, output: bool) -> String {
    if uses_alsa() {
        alsa::endpoint(device, output)
    } else {
        pulse::endpoint(device, output)
    }
}

#[cfg(feature = "discord")]
pub fn playback_apps(skip: fn(&str) -> bool) -> Result<Vec<crate::voice::PlaybackApp>> {
    if uses_alsa() {
        Ok(Vec::new())
    } else {
        pulse::playback_apps(skip)
    }
}

#[cfg(feature = "discord")]
pub fn others(
    only: Option<std::sync::Arc<crate::voice::PlaybackApp>>,
    skip: fn(&str) -> bool,
    heard: super::Hear,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<std::thread::JoinHandle<()>> {
    anyhow::ensure!(
        !uses_alsa(),
        "Capturing other applications' audio requires PulseAudio or PipeWire-Pulse"
    );
    pulse::others(only, skip, heard, stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires libasound and PULSE_SERVER pointing to a nonexistent socket"]
    fn falls_back_to_alsa_without_a_sound_server() {
        assert!(uses_alsa());
        let format = Format {
            rate: 48_000,
            channels: 2,
            float: false,
        };
        let mut output = Output::open(Some("alsa:null"), "Test", format, None).unwrap();
        assert!(matches!(output, Output::Alsa(_)));
        output.write(&[0; 1920]).unwrap();
        output.drain().unwrap();
        let mut input =
            Input::open(Some("alsa:null"), "Test", format, Duration::from_millis(20)).unwrap();
        assert!(matches!(input, Input::Alsa(_)));
        input.read(&mut [0; 1920]).unwrap();
    }
}
