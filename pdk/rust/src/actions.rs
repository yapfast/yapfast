//! A message's own actions a click on it may ask for: pinning
//! (`messages.pin`, with `messages.send` and a click, answered later) and
//! showing its spoilers (`messages.reveal_spoilers`, no capability). A click
//! on a message arrives as the `message_click` event, with `messages.read`.

use serde_json::json;

use crate::Error;
use crate::Result;
use crate::call::{self, HostReturn, Pending, method};

/// Pins `message` to its channel, or unpins it.
pub fn pin(room: &str, message: &str, pinned: bool) -> Result<Pending> {
    match call::send(
        method::MESSAGES_PIN,
        json!({ "room": room, "message": message, "pinned": pinned }),
    )? {
        HostReturn::Pending { tag } => Ok(Pending::from_tag(tag)),
        other => call::value(method::MESSAGES_PIN, other).and_then(|value| {
            Err(Error::msg(format!(
                "`messages.pin` answered at once: {value}"
            )))
        }),
    }
}

/// Shows the spoilers of `message`, or of every message of `room` on screen
/// when it is `None`.
pub fn reveal_spoilers(room: &str, message: Option<&str>) -> Result<()> {
    call::ok(
        method::MESSAGES_REVEAL_SPOILERS,
        json!({ "room": room, "message": message }),
    )
    .map(|_| ())
}

/// Who reacted to `message` with `emoji` (as Discord writes it, the emoji or
/// `name:id`), a page of up to 100 `after` a user's id, super reactions with
/// `burst`: answered later as `[{ id, name, username, avatar }]`, with
/// `messages.read`.
pub fn reaction_users(
    room: &str,
    message: &str,
    emoji: &str,
    burst: bool,
    after: Option<&str>,
) -> Result<Pending> {
    match call::send(
        method::DISCORD_REACTION_USERS,
        json!({ "room": room, "message": message, "emoji": emoji, "burst": burst, "after": after }),
    )? {
        HostReturn::Pending { tag } => Ok(Pending::from_tag(tag)),
        other => call::value(method::DISCORD_REACTION_USERS, other).and_then(|value| {
            Err(Error::msg(format!(
                "`discord.reaction_users` answered at once: {value}"
            )))
        }),
    }
}

/// The reply bar's @ in `room` on or off, for the reply being written there
/// (`composer.reply_ping`, with `messages.intercept`): what `reply_start`
/// hears of. `false` when no reply is being written there.
pub fn reply_ping(room: &str, ping: bool) -> Result<bool> {
    let answer = call::ok(
        method::COMPOSER_REPLY_PING,
        serde_json::json!({ "room": room, "ping": ping }),
    )?;
    Ok(answer.as_bool().unwrap_or(false))
}
