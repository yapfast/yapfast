//! The expression picker and the `:` suggestions: how they behave while the
//! plugin runs (`ui.picker_options`, with `ui.modify`), and suggestions of
//! its own among the emoji (`ui.set_suggestions`, no capability). What the
//! person picks arrives as the `expression_pick` event, with `drafts.read`.

use serde::Serialize;

use crate::Result;
use crate::call::{self, method};

/// How the picker behaves; each field left `None` stays as Yapfast has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Options {
    /// `send` or `insert`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gif_pick: Option<String>,
    /// `send` or `insert`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sticker_pick: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_unavailable: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hide_servers: Vec<String>,
    /// `all`, `unicode` or `here`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favourites_first: Option<bool>,
    /// `trending` or `favourites`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gif_tab: Option<String>,
}

/// Sets the plugin's options in place of its last; `Options::default()`
/// takes them back.
pub fn options(options: &Options) -> Result<()> {
    call::ok(method::UI_PICKER_OPTIONS, options).map(|_| ())
}

/// One suggestion of the plugin's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    /// What `:` and the typing match: letters, digits, `_`, `-`, `+`.
    pub name: String,
    /// What choosing it writes.
    pub insert: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// Offers `items` after `:` in place of the plugin's last list; an empty one
/// takes them away.
pub fn suggestions(items: &[Suggestion]) -> Result<()> {
    call::ok(
        method::UI_SET_SUGGESTIONS,
        serde_json::json!({ "items": items }),
    )
    .map(|_| ())
}
