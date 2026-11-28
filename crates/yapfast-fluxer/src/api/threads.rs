//! Threads: a room's own conversations, their members and their archives.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadRoute {
    /// Starting a thread in a channel, or from a message.
    Create,
    /// Starting one from a message.
    CreateFromMessage,
    /// A guild's active threads.
    Active,
    /// A channel's archived public threads.
    ArchivedPublic,
    /// A channel's archived private threads.
    ArchivedPrivate,
    /// This account's archived private threads, in one channel.
    Mine,
    /// Searching a channel's threads.
    Search,
    /// Who is in a thread.
    Members,
    /// One member of a thread.
    Member,
    /// Joining one.
    Join,
    /// Adding someone to one.
    Add,
    /// Leaving one.
    Leave,
    /// Taking someone out of one.
    Remove,
    /// Changing this account's own settings for one.
    Settings,
}

impl ThreadRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::Create,
        Self::CreateFromMessage,
        Self::Active,
        Self::ArchivedPublic,
        Self::ArchivedPrivate,
        Self::Mine,
        Self::Search,
        Self::Members,
        Self::Member,
        Self::Join,
        Self::Add,
        Self::Leave,
        Self::Remove,
        Self::Settings,
    ];

    /// The catalog key: method, base and template.
    ///
    /// # Panics
    ///
    /// Never: every key is in the catalog, and `tests/coverage.rs` proves the
    /// catalog is the documented inventory.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Create => "POST /v1/channels/{channel_id}/threads",
            Self::CreateFromMessage => {
                "POST /v1/channels/{channel_id}/messages/{message_id}/threads"
            }
            Self::Active => "GET /v1/guilds/{guild_id}/threads/active",
            Self::ArchivedPublic => "GET /v1/channels/{channel_id}/threads/archived/public",
            Self::ArchivedPrivate => "GET /v1/channels/{channel_id}/threads/archived/private",
            Self::Mine => "GET /v1/channels/{channel_id}/users/@me/threads/archived/private",
            Self::Search => "GET /v1/channels/{channel_id}/threads/search",
            Self::Members => "GET /v1/channels/{channel_id}/thread-members",
            Self::Member => "GET /v1/channels/{channel_id}/thread-members/{user_id}",
            Self::Join => "PUT /v1/channels/{channel_id}/thread-members/@me",
            Self::Add => "PUT /v1/channels/{channel_id}/thread-members/{user_id}",
            Self::Leave => "DELETE /v1/channels/{channel_id}/thread-members/@me",
            Self::Remove => "DELETE /v1/channels/{channel_id}/thread-members/{user_id}",
            Self::Settings => "PATCH /v1/channels/{channel_id}/thread-members/@me/settings",
        }
    }

    /// The operation, from the catalog.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_route_is_in_the_catalog() {
        for route in ThreadRoute::ALL {
            assert!(
                catalog::find(route.key()).is_some(),
                "{} is not in the catalog",
                route.key()
            );
            assert!(route.method() == route.operation().method);
        }
    }
}
