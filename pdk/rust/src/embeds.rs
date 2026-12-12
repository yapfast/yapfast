//! A message's embeds: hiding them for everyone or showing them again
//! (`messages.suppress_embeds`, with `messages.send` and a click), and the
//! embeds Discord would make for links (`discord.unfurl`, with `network` and
//! the links on hosts the manifest's `network` lists, or `net.any`: Discord's
//! servers open them as the account). Both are answered later; the [`Pending`] finds the
//! answer in a later batch. A plugin hides embeds for the person alone with a
//! decoration's `hide_embeds`.

use serde_json::json;

use crate::Error;
use crate::Result;
use crate::call::{self, HostReturn, Pending, method};

fn ask(method: &str, payload: serde_json::Value) -> Result<Pending> {
    match call::send(method, payload)? {
        HostReturn::Pending { tag } => Ok(Pending::from_tag(tag)),
        other => call::value(method, other).and_then(|value| {
            Err(Error::msg(format!(
                "`{method}` answered at once, with {value}, where an answer later was expected"
            )))
        }),
    }
}

/// Hides a message's embeds for everyone (`suppress`), or shows them again.
pub fn suppress(room: &str, message: &str, suppress: bool) -> Result<Pending> {
    ask(
        method::MESSAGES_SUPPRESS_EMBEDS,
        json!({ "room": room, "message": message, "suppress": suppress }),
    )
}

/// The embeds Discord makes for up to ten links: answered as
/// `{ links: [{ url, embeds }], other }`. Each link's host must be on the
/// manifest's `network` list (with `network`), or the plugin hold `net.any`;
/// one that isn't is `denied` and nothing is asked.
pub fn unfurl(urls: &[&str]) -> Result<Pending> {
    ask(method::DISCORD_UNFURL, json!({ "urls": urls }))
}
