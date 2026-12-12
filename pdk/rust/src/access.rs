//! Who may see and do what in a server's channels: a channel's permission
//! overwrites and the account's permissions there (`rooms.overwrites`), and
//! the channels the account can't see (`rooms.hidden`). Both with
//! `servers.read`, answered later.

use serde_json::json;

use crate::Error;
use crate::Result;
use crate::call::{self, HostReturn, Pending, method};

fn ask(method: &str, payload: serde_json::Value) -> Result<Pending> {
    match call::send(method, payload)? {
        HostReturn::Pending { tag } => Ok(Pending::from_tag(tag)),
        other => call::value(method, other)
            .and_then(|value| Err(Error::msg(format!("`{method}` answered at once: {value}")))),
    }
}

/// `{ overwrites: [{ id, kind, allow, deny }], permissions, hidden }`.
pub fn overwrites(room: &str) -> Result<Pending> {
    ask(method::ROOMS_OVERWRITES, json!({ "room": room }))
}

/// `[{ room, name, kind, parent?, position, voice }]`.
pub fn hidden(server: &str) -> Result<Pending> {
    ask(method::ROOMS_HIDDEN, json!({ "server": server }))
}
