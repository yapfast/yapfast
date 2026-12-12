//! This account, other people, and what is between them.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UserRoute {
    /// This account.
    Me,
    /// Changing this account's name or avatar.
    UpdateMe,
    /// Someone else.
    Get,
    /// What their profile shows.
    Profile,
    /// Friends, blocks and requests.
    Relationships,
    /// Accepting, blocking or unblocking.
    UpdateRelationship,
    /// Removing a friend or a block.
    RemoveRelationship,
    /// The direct messages open with this account.
    PrivateChannels,
    /// Opening one with someone.
    OpenPrivateChannel,
    /// This account's settings.
    Settings,
    /// Changing them.
    UpdateSettings,
    /// The notes this account keeps about people.
    Notes,
    /// One note.
    Note,
    /// Writing it.
    SetNote,
    /// Signing this session out.
    Logout,
}

impl UserRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::Me,
        Self::UpdateMe,
        Self::Get,
        Self::Profile,
        Self::Relationships,
        Self::UpdateRelationship,
        Self::RemoveRelationship,
        Self::PrivateChannels,
        Self::OpenPrivateChannel,
        Self::Settings,
        Self::UpdateSettings,
        Self::Notes,
        Self::Note,
        Self::SetNote,
        Self::Logout,
    ];

    /// The catalog key: method, base and template.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Me => "GET /v1/users/@me",
            Self::UpdateMe => "PATCH /v1/users/@me",
            Self::Get => "GET /v1/users/{user_id}",
            Self::Profile => "GET /v1/users/{target_id}/profile",
            Self::Relationships => "GET /v1/users/@me/relationships",
            Self::UpdateRelationship => "PUT /v1/users/@me/relationships/{user_id}",
            Self::RemoveRelationship => "DELETE /v1/users/@me/relationships/{user_id}",
            Self::PrivateChannels => "GET /v1/users/@me/channels",
            Self::OpenPrivateChannel => "POST /v1/users/@me/channels",
            Self::Settings => "GET /v1/users/@me/settings",
            Self::UpdateSettings => "PATCH /v1/users/@me/settings",
            Self::Notes => "GET /v1/users/@me/notes",
            Self::Note => "GET /v1/users/@me/notes/{target_id}",
            Self::SetNote => "PUT /v1/users/@me/notes/{target_id}",
            Self::Logout => "POST /v1/auth/logout",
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
