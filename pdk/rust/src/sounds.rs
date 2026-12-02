//! The app's own sounds, replaced while the plugin runs (`sounds.replace`).
//!
//! A manifest's `sounds` replaces them from install; these change them at run
//! time, one event at a time, as a sound pack the person builds does. A plugin
//! that stops takes its replacements with it.

use crate::Result;
use crate::call::{self, method};

/// What plays in place of one of the app's sounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum With {
    /// The event's own sound, at the replacement's volume.
    Own,
    /// Another of the app's sounds, by the names `audio::play_builtin` takes.
    Builtin(String),
    /// A sound file's bytes (WAV, Ogg or MP3), inside the call.
    Bytes(Vec<u8>),
    /// One of the package's sound assets, by name.
    Asset(String),
    /// A kept body: `http.fetch`'s `body_id` or `files.open`'s `body`.
    Body(u64),
}

/// Plays `with` for `event` (one of `join`, `leave`, `mute`, `unmute`,
/// `deafen`, `undeafen`, `message`, `mention`, `viewer_join`,
/// `viewer_leave`, `stream_start`, `stream_stop`) from now on, at `volume`
/// percent of the event's loudness (0 to 100, 100 when `None`).
pub fn replace(event: &str, with: With, volume: Option<u8>) -> Result<()> {
    let mut payload = serde_json::json!({ "event": event });
    match with {
        With::Own => {}
        With::Builtin(name) => payload["builtin"] = name.into(),
        With::Bytes(bytes) => payload["sound_base64"] = crate::wire::base64::encode(&bytes).into(),
        With::Asset(name) => payload["asset"] = name.into(),
        With::Body(body) => payload["body"] = body.into(),
    }
    if let Some(volume) = volume {
        payload["volume"] = volume.into();
    }
    call::ok(method::SOUNDS_REPLACE, payload)?;
    Ok(())
}

/// Undoes [`replace`] for `event`, or for every event with `None`.
pub fn clear(event: Option<&str>) -> Result<()> {
    let payload = match event {
        Some(event) => serde_json::json!({ "event": event }),
        None => serde_json::json!({}),
    };
    call::ok(method::SOUNDS_CLEAR, payload)?;
    Ok(())
}
