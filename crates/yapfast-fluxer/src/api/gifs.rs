//! The instance's own GIF search, which it proxies rather than a third party.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GifRoute {
    /// Searching for a GIF.
    Search,
    /// What is trending.
    Trending,
    /// The instance's own picks.
    Featured,
    /// Suggestions for what this account is typing.
    Suggest,
    /// Saying that a GIF was sent, which the provider asks for.
    RegisterShare,
}

impl GifRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::Search,
        Self::Trending,
        Self::Featured,
        Self::Suggest,
        Self::RegisterShare,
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
            Self::Search => "GET /v1/gifs/search",
            Self::Trending => "GET /v1/gifs/trending",
            Self::Featured => "GET /v1/gifs/featured",
            Self::Suggest => "GET /v1/gifs/suggest",
            Self::RegisterShare => "POST /v1/gifs/register-share",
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
        for route in GifRoute::ALL {
            assert!(
                catalog::find(route.key()).is_some(),
                "{} is not in the catalog",
                route.key()
            );
            assert!(route.method() == route.operation().method);
        }
    }
}
