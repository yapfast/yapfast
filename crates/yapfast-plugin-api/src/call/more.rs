//! The payloads of the calls added for the plugins ported from Vencord,
//! Equicord and BetterDiscord in round 14b, one section per call.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `ui.mark_place`: what a plugin puts on a place Yapfast lists that isn't a
/// channel's row. `place` is `server`, `folder`, `home` (no `id`),
/// `rail_item` (the plugin's own rail button, by its action) or `friend`.
///
/// `badges` are member badges' shapes (`text`, `tone`, `look`, `icon`,
/// `colour`, `text_colour`) and `tooltip` some lines on hover; both are the
/// plugin's own marks and need no capability. `hidden`, `name`, `icon`,
/// `unread`, `colour` and `order` change Yapfast's own list and need
/// `ui.modify`. A place marked with nothing takes the plugin's mark away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkPlace {
    pub place: String,
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The name shown in place of the place's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// An `https://` picture (Discord's CDN, or a host the plugin's
    /// `images.web` reaches) or one of the kit's icons, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The unread dot forced on (`true`) or off (`false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    /// A folder's colour, or a tile's ground: `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// Where it sorts in its list, lowest first: the friends page's rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i32>,
}

impl MarkPlace {
    /// How many badges one plugin puts on one place.
    pub const BADGES: usize = 3;
    /// The longest tooltip, in characters.
    pub const TOOLTIP_CHARS: usize = 200;
    /// The most lines a tooltip runs to.
    pub const TOOLTIP_LINES: usize = 4;
    /// The longest name, in characters: Discord's own for a server.
    pub const NAME_CHARS: usize = 100;
    /// The longest id or icon address, in bytes.
    pub const ID_BYTES: usize = 512;
}

/// `ui.clear_places`: everything the plugin marked, every place of one list,
/// or one place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearPlaces {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}
