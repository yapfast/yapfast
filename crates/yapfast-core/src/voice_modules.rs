//! How Discord calls send the microphone beyond Discord's own settings, as
//! patched voice modules for Discord's app offer: a stereo microphone, the
//! Opus bitrate, a boost before anything else, and a raw microphone that
//! skips all of Yapfast's processing. One [`Modules`] holds them, kept in
//! `layout.json` under `voice_modules`, so whatever reads Yapfast's settings
//! (the window, a plugin) reads them in one place; [`get`] is what calls use
//! now.

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

/// The microphone's bitrate unless changed, in kbit/s.
pub const DEFAULT_KBPS: u32 = 128;
/// The bitrate's least, libopus's own floor rounded up, and its most,
/// past which libopus spends no more on a 20 ms frame.
pub const LEAST_KBPS: u32 = 8;
pub const MOST_KBPS: u32 = 512;
/// The most Discord's own app sends, on a server with three boosts.
pub const DISCORD_MOST_KBPS: u32 = 384;
/// The boost's most, in dB: about 100 times as loud.
pub const MOST_BOOST_DB: f32 = 40.0;

/// How Discord calls send the microphone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Modules {
    /// Sends the microphone as it comes, with none of Yapfast's processing:
    /// no echo cancellation or rumble filter, noise suppression or its click
    /// and reverb removal, gain control, evening out, or voice gate. Push to
    /// talk and push to mute still decide when it's sent.
    pub raw: bool,
    /// Records the microphone in stereo and sends both channels. Yapfast's
    /// processing hears one channel, so a stereo microphone goes out raw.
    pub stereo: bool,
    /// The Opus bitrate, in kbit/s.
    pub bitrate_kbps: u32,
    /// Spends the bitrate on every frame rather than on average.
    pub constant_bitrate: bool,
    /// Raises the microphone before anything else hears it, in dB.
    pub boost_db: f32,
}

impl Default for Modules {
    fn default() -> Self {
        Self {
            raw: false,
            stereo: false,
            bitrate_kbps: DEFAULT_KBPS,
            constant_bitrate: false,
            boost_db: 0.0,
        }
    }
}

impl Modules {
    /// Whether Yapfast's processing runs on the microphone.
    pub fn processed(&self) -> bool {
        !self.raw && !self.stereo
    }

    /// The channels the microphone is recorded in.
    pub fn channels(&self) -> u16 {
        if self.stereo { 2 } else { 1 }
    }

    /// The boost as a gain: 1 for none. A negative or unknown boost is none.
    pub fn boost(&self) -> f32 {
        let decibels = if self.boost_db.is_finite() {
            self.boost_db.clamp(0.0, MOST_BOOST_DB)
        } else {
            0.0
        };
        10f32.powf(decibels / 20.0)
    }

    /// The bitrate in bit/s, for libopus.
    pub fn bitrate(&self) -> i32 {
        self.bitrate_kbps.clamp(LEAST_KBPS, MOST_KBPS) as i32 * 1000
    }
}

static MODULES: RwLock<Modules> = RwLock::new(Modules {
    raw: false,
    stereo: false,
    bitrate_kbps: DEFAULT_KBPS,
    constant_bitrate: false,
    boost_db: 0.0,
});

/// Sets how every call sends the microphone; a call going on takes it at
/// its next block, and records again in the channels it needs.
pub fn set(modules: Modules) {
    *MODULES
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = modules;
    #[cfg(feature = "discord")]
    {
        yapfast_discord::voice::set_bitrate(modules.bitrate());
        yapfast_discord::voice::set_constant_bitrate(modules.constant_bitrate);
    }
}

/// How calls send the microphone now.
pub fn get() -> Modules {
    *MODULES
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_goes_out_raw() {
        let mut modules = Modules::default();
        assert!(modules.processed());
        assert_eq!(modules.channels(), 1);
        modules.stereo = true;
        assert!(!modules.processed(), "the processing is mono");
        assert_eq!(modules.channels(), 2);
        modules = Modules {
            raw: true,
            ..Modules::default()
        };
        assert!(!modules.processed());
        assert_eq!(modules.channels(), 1, "raw alone stays mono");
    }

    #[test]
    fn the_boost_and_bitrate_read_as_libopus_and_the_mixer_take_them() {
        let modules = Modules {
            boost_db: 20.0,
            bitrate_kbps: 510,
            ..Modules::default()
        };
        assert!((modules.boost() - 10.0).abs() < 1e-4);
        assert_eq!(modules.bitrate(), 510_000);
        let silly = Modules {
            boost_db: f32::NAN,
            bitrate_kbps: 0,
            ..Modules::default()
        };
        assert_eq!(silly.boost(), 1.0);
        assert_eq!(silly.bitrate(), 8_000);
        assert_eq!(Modules::default().bitrate(), 128_000);
    }

    #[cfg(feature = "discord")]
    #[test]
    fn the_default_is_what_calls_sent_before() {
        assert_eq!(
            Modules::default().bitrate(),
            yapfast_discord::voice::DEFAULT_BITRATE
        );
    }

    #[test]
    fn old_and_partial_settings_read_with_defaults() {
        let read: Modules = serde_json::from_str(r#"{"stereo": true}"#).unwrap();
        assert_eq!(
            read,
            Modules {
                stereo: true,
                ..Modules::default()
            }
        );
    }
}
