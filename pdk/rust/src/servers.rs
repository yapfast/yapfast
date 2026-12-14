//! A server's channels and invites, as its settings change them: a channel
//! made or deleted (`channels.create`, `channels.delete`), an invite made
//! (`invites.create`), invites paused for good (`servers.set_invites_disabled`),
//! all with `servers.manage` and a click; and what an invite leads to
//! (`invites.get`, `servers.read`). Answered later; Discord's own
//! permissions decide.

use serde_json::{Value, json};

use crate::Error;
use crate::Result;
use crate::call::{self, HostReturn, Pending, method};

fn ask(method: &str, payload: Value) -> Result<Pending> {
    match call::send(method, payload)? {
        HostReturn::Pending { tag } => Ok(Pending::from_tag(tag)),
        other => call::value(method, other)
            .and_then(|value| Err(Error::msg(format!("`{method}` answered at once: {value}")))),
    }
}

/// A channel of `kind` (`text`, `voice`, `category`, `announcement`, `stage`
/// or `forum`) named `name`, in the category `parent`, with `overwrites` as
/// `rooms.overwrites` gives them: answered as `{ room }`.
pub fn create_channel(
    server: &str,
    name: &str,
    kind: &str,
    parent: Option<&str>,
    overwrites: &[Value],
) -> Result<Pending> {
    ask(
        method::CHANNELS_CREATE,
        json!({ "server": server, "name": name, "kind": kind, "parent": parent, "overwrites": overwrites }),
    )
}

pub fn delete_channel(room: &str) -> Result<Pending> {
    ask(method::CHANNELS_DELETE, json!({ "room": room }))
}

/// An invite lasting `max_age` seconds (0 for ever) for `max_uses` people
/// (0 for any): answered as `{ code, url }`.
pub fn create_invite(room: &str, max_age: u32, max_uses: u32, temporary: bool) -> Result<Pending> {
    ask(
        method::INVITES_CREATE,
        json!({ "room": room, "max_age": max_age, "max_uses": max_uses, "temporary": temporary }),
    )
}

/// `{ code, server, server_name, features, channel, channel_name, inviter,
/// inviter_name, expires_at, members, online }`.
pub fn invite(code: &str) -> Result<Pending> {
    ask(method::INVITES_GET, json!({ "code": code }))
}

pub fn set_invites_disabled(server: &str, disabled: bool) -> Result<Pending> {
    ask(
        method::SERVERS_SET_INVITES_DISABLED,
        json!({ "server": server, "disabled": disabled }),
    )
}
