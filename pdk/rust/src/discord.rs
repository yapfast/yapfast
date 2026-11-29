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
