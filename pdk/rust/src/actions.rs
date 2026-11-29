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
