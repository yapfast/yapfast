//! Sounds a plugin plays: one of the app's own by name (`audio.play`).
//!
//! A plugin's own file plays with `audio.play`'s `sound_base64`, `asset` or
//! `body`; this plays the app's sounds as the app plays them, through the
//! person's sound set and Settings > Sounds' volume.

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
