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
