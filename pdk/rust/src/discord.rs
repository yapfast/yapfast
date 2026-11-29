//! Discord's own things a plugin asks about or acts on as the person: an
//! invite, and the person's own moderation and server folders.
//!
//! Each is something Yapfast already does for the person, with its own token,
//! its rate limiter and the person's own Discord permissions: a plugin names
//! what it wants and never reaches Discord itself.

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::call::{self, Pending};
use crate::wire::method;

/// What an invite shows before joining by it, as `discord.invite` answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub code: String,
    /// The server, by its id as `servers.list` names it.
    pub server: String,
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// The channel joining lands in, by its room id.
    pub room: String,
    pub channel: String,
    #[serde(default)]
    pub voice: bool,
    #[serde(default)]
    pub members: Option<u64>,
    #[serde(default)]
    pub online: Option<u64>,
    /// This account is in the server already.
    #[serde(default)]
    pub member: bool,
}

/// Looks up an invite by its code or a link holding one: `servers.read`,
/// answered later as an [`Invite`].
pub fn invite(code: &str) -> Result<Pending> {
    crate::account::ask(method::DISCORD_INVITE, serde_json::json!({ "code": code }))
}

/// Opens an invite as a click on its link does: the server for a member, else
/// Yapfast's Join a Server dialog showing it. Needs a recent click.
pub fn open_invite(code: &str) -> Result<()> {
    call::ok(method::UI_OPEN_INVITE, serde_json::json!({ "code": code }))?;
    Ok(())
}

/// A folder of servers on the rail: its id (none for one to make), name and
/// colour (`#rrggbb`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

/// One place in the rail's server list: a folder and its servers, or one
/// server on its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RailEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Folder>,
    pub servers: Vec<String>,
}

/// The rail's server list as Discord's settings keep it: `servers.read`.
pub fn folders() -> Result<Vec<RailEntry>> {
    let value = call::ok(method::SERVERS_FOLDERS, serde_json::json!({}))?;
    serde_json::from_value(value).map_err(|error| crate::Error::msg(error.to_string()))
}

/// Writes the whole server list back, moved, renamed or recoloured, as
/// Discord's settings keep it, everywhere the account is signed in; a server
/// left out keeps a place of its own at the end. `servers.arrange`, answered
/// later.
pub fn arrange(entries: &[RailEntry]) -> Result<Pending> {
    crate::account::ask(
        method::SERVERS_ARRANGE,
        serde_json::json!({ "entries": entries }),
    )
}

/// What `discord.moderate` does to a member, with what each needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moderation {
    Timeout { minutes: u64 },
    EndTimeout,
    Kick,
    Ban { delete_seconds: u32 },
    Unban,
    AddRole { role: String },
    RemoveRole { role: String },
    Mute(bool),
    Deafen(bool),
    Move { channel: String },
    Disconnect,
}

/// Moderates a member of `server` as the account: Discord's own permissions
/// decide whether it happens. `servers.manage`, answered later.
pub fn moderate(server: &str, person: &str, what: &Moderation, reason: &str) -> Result<Pending> {
    let mut payload = serde_json::json!({ "server": server, "person": person, "reason": reason });
    let action = match what {
        Moderation::Timeout { minutes } => {
            payload["minutes"] = (*minutes).into();
            "timeout"
        }
        Moderation::EndTimeout => "end_timeout",
        Moderation::Kick => "kick",
        Moderation::Ban { delete_seconds } => {
            payload["delete_seconds"] = (*delete_seconds).into();
            "ban"
        }
        Moderation::Unban => "unban",
        Moderation::AddRole { role } => {
            payload["role"] = role.as_str().into();
            "add_role"
        }
        Moderation::RemoveRole { role } => {
            payload["role"] = role.as_str().into();
            "remove_role"
        }
        Moderation::Mute(true) => "mute",
        Moderation::Mute(false) => "unmute",
        Moderation::Deafen(true) => "deafen",
        Moderation::Deafen(false) => "undeafen",
        Moderation::Move { channel } => {
            payload["channel"] = channel.as_str().into();
            "move"
        }
        Moderation::Disconnect => "disconnect",
    };
    payload["action"] = action.into();
    crate::account::ask(method::DISCORD_MODERATE, payload)
}
