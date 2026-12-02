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
/// the person is asked to switch. `voice.control`, and a recent click;
/// `video` needs `voice.camera` too, asked about the first time.
pub fn join(room: &str, video: bool) -> Result<()> {
    call::ok(
        method::VOICE_JOIN,
        serde_json::json!({ "room": room, "video": video }),
    )?;
    Ok(())
}

/// Mutes or unmutes this account's own microphone, as the Mute button does
/// (unmuting undeafens too). `voice.control`.
pub fn set_muted(muted: bool) -> Result<()> {
    call::ok(method::VOICE_SET, serde_json::json!({ "muted": muted }))?;
    Ok(())
}

/// Deafens or undeafens this account, as the Deafen button does (deafening
/// mutes as well). `voice.control`.
pub fn set_deafened(deafened: bool) -> Result<()> {
    call::ok(
        method::VOICE_SET,
        serde_json::json!({ "deafened": deafened }),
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

/// `voice.decline`, with `voice.control`: declines the call ringing in
/// `room`, as the Decline button does. An error when nothing rings there.
pub fn decline(room: &str) -> Result<bool> {
    Ok(
        call::ok(method::VOICE_DECLINE, serde_json::json!({ "room": room }))?
            .as_bool()
            .unwrap_or(false),
    )
}

/// `voice.ignore_call`, with `voice.control`: `room`'s calls neither ring
/// nor notify on this device while Yapfast runs (`ignore`), or do again. The
/// room still shows its call and `call_incoming` is still told.
pub fn ignore_call(room: &str, ignore: bool) -> Result<bool> {
    Ok(call::ok(
        method::VOICE_IGNORE_CALL,
        serde_json::json!({ "room": room, "ignore": ignore }),
    )?
    .as_bool()
    .unwrap_or(false))
}

/// Plays the soundboard sound `sound` (its bare id) into the call this
/// account is in, as the soundboard's button does: everyone there hears it.
/// `server` is the sound's own server, `None` for Discord's own or any the
/// call offers. Refused out of a call, while deafened or muted by the
/// server, and for a sound the soundboard doesn't offer there.
/// `voice.soundboard`.
pub fn soundboard_play(sound: &str, server: Option<&str>) -> Result<()> {
    let mut payload = serde_json::json!({ "sound": sound });
    if let Some(server) = server {
        payload["server"] = server.into();
    }
    call::ok(method::VOICE_SOUNDBOARD_PLAY, payload)?;
    Ok(())
}
