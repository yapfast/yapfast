//! Marks on the places Yapfast lists: a server, a folder or the DM home on the
//! rail, one of the plugin's own rail buttons, and a person's row on the
//! friends page (`ui.mark_place`, `ui.clear_places`).
//!
//! Badges and a tooltip need no capability. Hiding a place, renaming it, a
//! picture, the unread dot, a colour and an order change Yapfast's own list
//! and need `ui.modify`.

use serde::Serialize;
use serde_json::Value;

use crate::Result;
use crate::call::{self, method};

/// Which list a place is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Server,
    Folder,
    Home,
    /// One of the plugin's own `rail_items`, by its action.
    RailItem,
    Friend,
}

impl Place {
    pub fn id(self) -> &'static str {
        match self {
            Place::Server => "server",
            Place::Folder => "folder",
            Place::Home => "home",
            Place::RailItem => "rail_item",
            Place::Friend => "friend",
        }
    }
}

/// What a plugin puts on one place; build it with the methods and send it
/// with [`Mark::send`].
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Mark {
    place: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    badges: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tooltip: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unread: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    colour: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    order: Option<i32>,
}

impl Mark {
    /// A mark on `id` in `place`; the home takes an empty id.
    pub fn on(place: Place, id: impl Into<String>) -> Self {
        Mark {
            place: place.id(),
            id: id.into(),
            ..Mark::default()
        }
    }

    /// A badge in a member badge's shape: `{ text, tone, look, icon, colour,
    /// text_colour }`. On a rail tile the first is the pill at its corner.
    pub fn badge(mut self, badge: Value) -> Self {
        self.badges.push(badge);
        self
    }

    pub fn tooltip(mut self, words: impl Into<String>) -> Self {
        self.tooltip = Some(words.into());
        self
    }

    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// A Discord CDN picture for a server or folder, or one from a host the
    /// manifest's `network` lists with `images.web` (any other host is an
    /// error), or a kit icon's name for the home and a rail button.
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn unread(mut self, unread: bool) -> Self {
        self.unread = Some(unread);
        self
    }

    /// `#rrggbb`: a folder's colour.
    pub fn colour(mut self, colour: impl Into<String>) -> Self {
        self.colour = Some(colour.into());
        self
    }

    /// Where a friend's row sorts, lowest first.
    pub fn order(mut self, order: i32) -> Self {
        self.order = Some(order);
        self
    }

    /// Puts it on the place, in place of the plugin's last mark there; a mark
    /// of nothing takes it away.
    pub fn send(&self) -> Result<()> {
        call::ok(method::UI_MARK_PLACE, self).map(|_| ())
    }
}

/// Takes back the plugin's marks: on one place, every place of one list, or
/// all of them.
pub fn clear(place: Option<Place>, id: Option<&str>) -> Result<()> {
    let mut payload = serde_json::Map::new();
    if let Some(place) = place {
        payload.insert("place".into(), Value::from(place.id()));
    }
    if let Some(id) = id {
        payload.insert("id".into(), Value::from(id));
    }
    call::ok(method::UI_CLEAR_PLACES, Value::Object(payload)).map(|_| ())
}
