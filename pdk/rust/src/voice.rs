//! Calls: joining one and leaving it, as the person's own clicks do.
//!
//! Who is in any voice channel arrives as the `voice_join` and `voice_leave`
//! events (`voice.read`, opt-in); the call this account is in is
//! `voice.state` and `voice_state`.

use crate::Result;
use crate::call;
use crate::wire::method;

/// Joins a voice channel's call, or a DM's, as a click on it does, with the
/// camera on once it connects when `video` is true. In another call already,
/// the person is asked to switch. `voice.control`, and a recent click.
pub fn join(room: &str, video: bool) -> Result<()> {
    call::ok(
        method::VOICE_JOIN,
        serde_json::json!({ "room": room, "video": video }),
    )?;
    Ok(())
}

/// Leaves the call this account is in; false when it was in none.
/// `voice.control`.
pub fn leave() -> Result<bool> {
    Ok(call::ok(method::VOICE_LEAVE, serde_json::json!({}))?
        .as_bool()
        .unwrap_or(false))
}
