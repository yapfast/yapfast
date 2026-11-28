//! Emoji and stickers: a guild's own, and the pictures they are made of.
//!
//! Each variant names an operation in [`super::catalog`], which is where the
//! method, the path and the permission live; nothing here spells a path.

use super::catalog::{self, Operation};
use crate::http::{Method, Request};
use crate::instance::Endpoints;

/// What can be done here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExpressionRoute {
    /// A guild's emoji.
    Emojis,
    /// Adding one.
    CreateEmoji,
    /// Changing one.
    UpdateEmoji,
    /// Removing one.
    DeleteEmoji,
    /// Adding several at once.
    CreateEmojis,
    /// Copying one from another guild.
    CloneEmoji,
    /// A guild's stickers.
    Stickers,
    /// Adding one.
    CreateSticker,
    /// Changing one.
    UpdateSticker,
    /// Removing one.
    DeleteSticker,
    /// Adding several at once.
    CreateStickers,
    /// Copying one from another guild.
    CloneSticker,
}

impl ExpressionRoute {
    /// Every operation of this kind.
    pub const ALL: &'static [Self] = &[
        Self::Emojis,
        Self::CreateEmoji,
        Self::UpdateEmoji,
        Self::DeleteEmoji,
        Self::CreateEmojis,
        Self::CloneEmoji,
        Self::Stickers,
        Self::CreateSticker,
        Self::UpdateSticker,
        Self::DeleteSticker,
        Self::CreateStickers,
        Self::CloneSticker,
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
            Self::Emojis => "GET /v1/guilds/{guild_id}/emojis",
            Self::CreateEmoji => "POST /v1/guilds/{guild_id}/emojis",
            Self::UpdateEmoji => "PATCH /v1/guilds/{guild_id}/emojis/{emoji_id}",
            Self::DeleteEmoji => "DELETE /v1/guilds/{guild_id}/emojis/{emoji_id}",
            Self::CreateEmojis => "POST /v1/guilds/{guild_id}/emojis/bulk",
            Self::CloneEmoji => "POST /v1/guilds/{guild_id}/emojis/clone",
            Self::Stickers => "GET /v1/guilds/{guild_id}/stickers",
            Self::CreateSticker => "POST /v1/guilds/{guild_id}/stickers",
            Self::UpdateSticker => "PATCH /v1/guilds/{guild_id}/stickers/{sticker_id}",
            Self::DeleteSticker => "DELETE /v1/guilds/{guild_id}/stickers/{sticker_id}",
            Self::CreateStickers => "POST /v1/guilds/{guild_id}/stickers/bulk",
            Self::CloneSticker => "POST /v1/guilds/{guild_id}/stickers/clone",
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
        for route in ExpressionRoute::ALL {
            assert!(
                catalog::find(route.key()).is_some(),
                "{} is not in the catalog",
                route.key()
            );
            assert!(route.method() == route.operation().method);
        }
    }
}
