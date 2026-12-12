//! A room: its settings, its people, and who may see it.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChannelRoute {
    /// One channel.
    Get,
    /// Changing its name, topic or settings.
    Update,
    /// Making a channel in a guild.
    Create,
    /// Deleting it.
    Delete,
    /// Saying that someone is typing.
    Typing,
    /// How long between messages here.
    Slowmode,
    /// Adding someone to a group message.
    AddRecipient,
    /// Taking them out.
    RemoveRecipient,
    /// Setting one role or person's permissions here.
    SetOverwrite,
    /// Removing that setting.
    ClearOverwrite,
    /// Following an announcement channel.
    Follow,
}

impl ChannelRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::Get,
        Self::Update,
        Self::Create,
        Self::Delete,
        Self::Typing,
        Self::Slowmode,
        Self::AddRecipient,
        Self::RemoveRecipient,
        Self::SetOverwrite,
        Self::ClearOverwrite,
        Self::Follow,
    ];

    /// The catalog key: method, base and template.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Get => "GET /v1/channels/{channel_id}",
            Self::Update => "PATCH /v1/channels/{channel_id}",
            Self::Create => "POST /v1/guilds/{guild_id}/channels",
            Self::Delete => "DELETE /v1/channels/{channel_id}",
            Self::Typing => "POST /v1/channels/{channel_id}/typing",
            Self::Slowmode => "GET /v1/channels/{channel_id}/slowmode",
            Self::AddRecipient => "PUT /v1/channels/{channel_id}/recipients/{user_id}",
            Self::RemoveRecipient => "DELETE /v1/channels/{channel_id}/recipients/{user_id}",
            Self::SetOverwrite => "PUT /v1/channels/{channel_id}/permissions/{overwrite_id}",
            Self::ClearOverwrite => "DELETE /v1/channels/{channel_id}/permissions/{overwrite_id}",
            Self::Follow => "POST /v1/channels/{channel_id}/followers",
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
