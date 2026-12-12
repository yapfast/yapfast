//! A guild: its channels, members, roles, invites and bans.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GuildRoute {
    /// Making a guild.
    Create,
    /// The guilds this account is in.
    List,
    /// One guild.
    Get,
    /// Changing its name, icon or settings.
    Update,
    /// Deleting it.
    Delete,
    /// Leaving it.
    Leave,
    /// Its channels.
    Channels,
    /// Its members, paged.
    Members,
    /// One member.
    Member,
    /// Changing a member's nickname or roles.
    UpdateMember,
    /// Removing a member.
    Kick,
    /// Giving a member a role.
    AddRole,
    /// Taking it away.
    RemoveRole,
    /// Its invites.
    Invites,
    /// An invite to one of its channels.
    CreateInvite,
    /// Who is banned.
    Bans,
    /// Banning someone.
    Ban,
    /// Pardoning them.
    Unban,
    /// Its emoji.
    Emojis,
    /// Its audit log.
    AuditLog,
    /// Its own invite URL.
    VanityUrl,
}

impl GuildRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::Create,
        Self::List,
        Self::Get,
        Self::Update,
        Self::Delete,
        Self::Leave,
        Self::Channels,
        Self::Members,
        Self::Member,
        Self::UpdateMember,
        Self::Kick,
        Self::AddRole,
        Self::RemoveRole,
        Self::Invites,
        Self::CreateInvite,
        Self::Bans,
        Self::Ban,
        Self::Unban,
        Self::Emojis,
        Self::AuditLog,
        Self::VanityUrl,
    ];

    /// The catalog key: method, base and template.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Create => "POST /v1/guilds",
            Self::List => "GET /v1/users/@me/guilds",
            Self::Get => "GET /v1/guilds/{guild_id}",
            Self::Update => "PATCH /v1/guilds/{guild_id}",
            Self::Delete => "POST /v1/guilds/{guild_id}/delete",
            Self::Leave => "DELETE /v1/users/@me/guilds/{guild_id}",
            Self::Channels => "GET /v1/guilds/{guild_id}/channels",
            Self::Members => "GET /v1/guilds/{guild_id}/members",
            Self::Member => "GET /v1/guilds/{guild_id}/members/{user_id}",
            Self::UpdateMember => "PATCH /v1/guilds/{guild_id}/members/{user_id}",
            Self::Kick => "DELETE /v1/guilds/{guild_id}/members/{user_id}",
            Self::AddRole => "PUT /v1/guilds/{guild_id}/members/{user_id}/roles/{role_id}",
            Self::RemoveRole => "DELETE /v1/guilds/{guild_id}/members/{user_id}/roles/{role_id}",
            Self::Invites => "GET /v1/guilds/{guild_id}/invites",
            Self::CreateInvite => "POST /v1/channels/{channel_id}/invites",
            Self::Bans => "GET /v1/guilds/{guild_id}/bans",
            Self::Ban => "PUT /v1/guilds/{guild_id}/bans/{user_id}",
            Self::Unban => "DELETE /v1/guilds/{guild_id}/bans/{user_id}",
            Self::Emojis => "GET /v1/guilds/{guild_id}/emojis",
            Self::AuditLog => "GET /v1/guilds/{guild_id}/audit-logs",
            Self::VanityUrl => "GET /v1/guilds/{guild_id}/vanity-url",
        }
    }

    /// The operation, from the catalog.
    ///
    /// # Panics
    ///
    /// Never: every key above is in the catalog, and `tests/coverage.rs`
    /// proves it against the documented inventory.
    #[must_use]
    pub fn operation(self) -> &'static Operation {
        catalog::find(self.key()).unwrap_or_else(|| panic!("{} is not in the catalog", self.key()))
    }

    /// What it does.
    #[must_use]
    pub fn method(self) -> Method {
        self.operation().method
    }

    /// The request, with `segments` filled in where the template has one.
    pub fn request(
        self,
        endpoints: &Endpoints,
        segments: &[&str],
    ) -> Result<Request, crate::error::Error> {
        self.operation().request(endpoints, segments)
    }
}
