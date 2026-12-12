//! Messages, their pins, their reactions and their paging.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessageRoute {
    /// A channel's messages, newest first unless a cursor says otherwise.
    List,
    /// One message.
    Get,
    /// Sending a message.
    Send,
    /// Changing a message's text.
    Edit,
    /// Deleting a message.
    Delete,
    /// Adding a reaction.
    React,
    /// Taking a reaction away.
    Unreact,
    /// Who reacted, paged after an id.
    Reactors,
    /// A channel's pins.
    Pins,
    /// Pinning a message.
    Pin,
    /// Unpinning it.
    Unpin,
    /// Marking the channel read up to a message.
    Ack,
    /// Marking the whole channel read.
    AckLatest,
    /// Deleting several messages.
    BulkDelete,
    /// Publishing an announcement.
    Crosspost,
    /// Searching a guild's messages.
    Search,
}

impl MessageRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::List,
        Self::Get,
        Self::Send,
        Self::Edit,
        Self::Delete,
        Self::React,
        Self::Unreact,
        Self::Reactors,
        Self::Pins,
        Self::Pin,
        Self::Unpin,
        Self::Ack,
        Self::AckLatest,
        Self::BulkDelete,
        Self::Crosspost,
        Self::Search,
    ];

    /// The catalog key: method, base and template.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::List => "GET /v1/channels/{channel_id}/messages",
            Self::Get => "GET /v1/channels/{channel_id}/messages/{message_id}",
            Self::Send => "POST /v1/channels/{channel_id}/messages",
            Self::Edit => "PATCH /v1/channels/{channel_id}/messages/{message_id}",
            Self::Delete => "DELETE /v1/channels/{channel_id}/messages/{message_id}",
            Self::React => "PUT /v1/channels/{channel_id}/messages/{message_id}/reactions/{}/@me",
            Self::Unreact => {
                "DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions/{}/@me"
            }
            Self::Reactors => {
                "GET /v1/channels/{channel_id}/messages/{message_id}/reactions/{}/users"
            }
            Self::Pins => "GET /v1/channels/{channel_id}/messages/pins",
            Self::Pin => "PUT /v1/channels/{channel_id}/pins/{message_id}",
            Self::Unpin => "DELETE /v1/channels/{channel_id}/pins/{message_id}",
            Self::Ack => "POST /v1/channels/{channel_id}/messages/{message_id}/ack",
            Self::AckLatest => "DELETE /v1/channels/{channel_id}/messages/ack",
            Self::BulkDelete => "POST /v1/channels/{channel_id}/messages/bulk-delete",
            Self::Crosspost => "POST /v1/channels/{channel_id}/messages/{message_id}/crosspost",
            Self::Search => "POST /v1/search/messages",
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
