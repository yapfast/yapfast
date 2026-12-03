//! Sounds a plugin plays: one of the app's own by name (`audio.play`).
//!
//! A plugin's own file plays with `audio.play`'s `sound_base64`, `asset` or
//! `body`, or once [`load`]ed, by name with [`play_loaded`]; [`play_builtin`]
//! plays the app's sounds as the app plays them, through the person's sound
//! set and Settings > Sounds' volume.

use crate::Result;
use crate::call::{self, method};

/// Plays one of the app's sounds by name, at `volume` percent of its loudness
/// (0 to 100, 100 when `None`): a name of
/// `yapfast_plugin_api::account::SOUND_EVENTS` (`join`, `stream_start`, ...)
/// or Discord's own name for it (`user_join`, `stream_started`,
/// `mention1`, ...), as `SoundUtils.playSound` takes. `audio.play`.
pub fn play_builtin(sound: &str, volume: Option<u8>) -> Result<()> {
    let mut payload = serde_json::json!({ "sound": sound });
    if let Some(volume) = volume {
        payload["volume"] = volume.into();
    }
    call::ok(method::AUDIO_PLAY_BUILTIN, payload)?;
    Ok(())
}

/// What [`load`] answers: the name [`play_loaded`] plays the sound by, and
/// how long it plays.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Loaded {
    pub sound: String,
    pub duration_ms: u64,
}

/// Decodes a sound file once and keeps it in Yapfast (`audio.load`), as a
/// browser's `Audio` with `preload` loads its file: [`play_loaded`] then plays
/// it by name, carrying no bytes. WAV, and MP3 and Ogg in a build with
/// Discord's media stack. `audio.play`.
pub fn load(file: &[u8]) -> Result<Loaded> {
    let payload = serde_json::json!({ "sound_base64": crate::wire::base64::encode(file) });
    let answer = call::ok(method::AUDIO_LOAD, payload)?;
    Ok(serde_json::from_value(answer)?)
}

/// Plays a sound [`load`] kept, by its name, at `volume` percent of its
/// loudness (100 when `None`). `audio.play`.
pub fn play_loaded(sound: &str, volume: Option<u8>) -> Result<()> {
    let mut payload = serde_json::json!({ "sound": sound });
    if let Some(volume) = volume {
        payload["volume"] = volume.into();
    }
    call::ok(method::AUDIO_PLAY, payload)?;
    Ok(())
}
