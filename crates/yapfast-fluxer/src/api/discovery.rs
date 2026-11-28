//! Instances that list themselves, and the guilds on them anybody may join.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiscoveryRoute {
    /// The categories an instance sorts its guilds by.
    Categories,
    /// The guilds an instance lists.
    Guilds,
    /// One listed guild.
    Guild,
    /// Listing a guild, or changing how it is listed.
    UpdateGuild,
    /// Listing a guild that was not listed.
    ListGuild,
    /// Taking a guild off the list.
    UnlistGuild,
    /// The channels of a listed guild that a visitor may see.
    Channels,
    /// Joining a listed guild.
    Join,
    /// Looking at a listed guild before joining it.
    Visit,
}

impl DiscoveryRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::Categories,
        Self::Guilds,
        Self::Guild,
        Self::UpdateGuild,
        Self::ListGuild,
        Self::UnlistGuild,
        Self::Channels,
        Self::Join,
        Self::Visit,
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
            Self::Categories => "GET /v1/discovery/categories",
            Self::Guilds => "GET /v1/discovery/guilds",
            Self::Guild => "GET /v1/guilds/{guild_id}/discovery",
            Self::UpdateGuild => "PATCH /v1/guilds/{guild_id}/discovery",
            Self::ListGuild => "POST /v1/guilds/{guild_id}/discovery",
            Self::UnlistGuild => "DELETE /v1/guilds/{guild_id}/discovery",
            Self::Channels => "GET /v1/discovery/guilds/{guild_id}/channels/{channel_id}",
            Self::Join => "POST /v1/discovery/guilds/{guild_id}/join",
            Self::Visit => "POST /v1/discovery/guilds/{guild_id}/visit",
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
        for route in DiscoveryRoute::ALL {
            assert!(
                catalog::find(route.key()).is_some(),
                "{} is not in the catalog",
                route.key()
            );
            assert!(route.method() == route.operation().method);
        }
    }
}
