//! Expressions, discovery listings and GIFs: the three shapes the newer areas
//! read that are not a guild, a channel or a message.
//!
//! Each follows the same rules as the rest of `model`: a snowflake is a decimal
//! string, and a field's four cases — required, optional, nullable and
//! optional-nullable — are each their own type.

use serde::{Deserialize, Serialize};

use super::Id;

/// An emoji or a sticker, which a composer offers and a message carries.
///
/// The two are one type because Fluxer gives them the same fields: what differs
/// is where they came from, which [`Expression::kind`] says.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Expression {
    /// The expression.
    pub id: Id,
    /// Its name, which is what `:name:` spells in a message.
    pub name: String,
    /// Whether it is animated.
    #[serde(default)]
    pub animated: bool,
    /// The guild it belongs to, which a global one has none of.
    #[serde(default)]
    pub guild_id: Option<Id>,
    /// Whether anyone may use it, or only members of its guild.
    #[serde(default)]
    pub available: Option<bool>,
    /// What sort of expression it is.
    #[serde(default)]
    pub kind: ExpressionKind,
}

/// Which sort of expression a name names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionKind {
    /// An emoji, which is inline in text.
    #[default]
    Emoji,
    /// A sticker, which is a picture on its own.
    Sticker,
}

impl Expression {
    /// What a message spells, which is the name between two colons for an
    /// emoji and the sticker's own for anything else.
    #[must_use]
    pub fn markup(&self) -> String {
        format!(":{}:", self.name)
    }
}

/// One category a discovery listing sorts its guilds into.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Category {
    /// The category.
    pub id: Id,
    /// What it is called.
    pub name: String,
    /// The guilds in it, when the instance lists them beside it.
    #[serde(default)]
    pub guilds: Vec<Id>,
}

/// One GIF the instance's provider knows.
///
/// The provider is proxied by the instance, so a URL here is the instance's and
/// not a third party's.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Gif {
    /// The GIF, as the provider names it.
    pub id: Id,
    /// What it is called.
    #[serde(default)]
    pub title: Option<String>,
    /// Where the full picture is.
    pub url: String,
    /// Where the small one is, which a picker shows.
    #[serde(default)]
    pub preview: Option<String>,
    /// How big it is, which a preview needs before it loads.
    #[serde(default)]
    pub width: Option<u32>,
    /// Its height.
    #[serde(default)]
    pub height: Option<u32>,
}

impl Gif {
    /// The picture a picker draws, which is the preview when there is one.
    #[must_use]
    pub fn preview_or_self(&self) -> &str {
        self.preview.as_deref().unwrap_or(&self.url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_expression_spells_its_own_name() {
        let emoji: Expression = serde_json::from_value(json!({
            "id": "1",
            "name": "yay",
        }))
        .unwrap();
        assert_eq!(emoji.kind, ExpressionKind::Emoji);
        assert_eq!(emoji.markup(), ":yay:");

        let sticker: Expression = serde_json::from_value(json!({
            "id": "2",
            "name": "wave",
            "kind": "sticker",
            "animated": true,
        }))
        .unwrap();
        assert_eq!(sticker.kind, ExpressionKind::Sticker);
        assert!(sticker.animated);
        // A sticker that says nothing about who may use it is usable by
        // anyone, which is the safe reading: hiding it would be worse.
        assert!(sticker.available.unwrap_or(true));
        assert_eq!(sticker.guild_id, None);
    }

    #[test]
    fn a_gif_previews_with_its_small_picture_when_it_has_one() {
        let gif: Gif = serde_json::from_value(json!({
            "id": "3",
            "url": "https://fluxer.example/gifs/3.gif",
            "preview": "https://fluxer.example/gifs/3-small.gif",
            "width": 480,
            "height": 270,
        }))
        .unwrap();
        assert_eq!(
            gif.preview_or_self(),
            "https://fluxer.example/gifs/3-small.gif"
        );
        assert_eq!(gif.width, Some(480));

        // One with no preview draws itself rather than nothing.
        let bare: Gif = serde_json::from_value(json!({
            "id": "4",
            "url": "https://fluxer.example/gifs/4.gif",
        }))
        .unwrap();
        assert_eq!(bare.preview_or_self(), "https://fluxer.example/gifs/4.gif");
        assert_eq!(bare.title, None);
        assert_eq!(bare.height, None);
    }

    #[test]
    fn a_category_keeps_the_guilds_it_lists() {
        let category: Category = serde_json::from_value(json!({
            "id": "5",
            "name": "Gaming",
            "guilds": ["6", "7"],
        }))
        .unwrap();
        assert_eq!(category.name, "Gaming");
        assert_eq!(category.guilds.len(), 2);

        // A category listed without its guilds is empty, not refused.
        let bare: Category = serde_json::from_value(json!({
            "id": "8",
            "name": "Music",
        }))
        .unwrap();
        assert!(bare.guilds.is_empty());
    }

    #[test]
    fn a_snowflake_stays_a_string_so_a_large_one_keeps_every_digit() {
        let gif: Gif = serde_json::from_value(json!({
            "id": "9223372036854775807",
            "url": "https://fluxer.example/gifs/x.gif",
        }))
        .unwrap();
        assert_eq!(gif.id.as_str(), "9223372036854775807");
    }
}
