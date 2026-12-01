//! Yapfast's own interface, as a plugin may mark and move it: the channel
//! list's rows, and the panel beside the conversation.
//!
//! A plugin's own surfaces (slots, notices, dialogs) are drawn with
//! `ui.set_slot` and the rest of [`method`]; this module is for the calls
//! that act on what Yapfast draws.

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::call;
use crate::wire::method;

/// A badge on a row, as a member badge is: a few characters in a tone, or an
/// icon from the kit's set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Badge {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// `normal`, `muted`, `accent`, `success`, `warning` or `danger`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tone: String,
    /// `solid`, `tint` or `plain`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub look: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Its own colour, `#rrggbb`, in place of the tone's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_colour: Option<String>,
}

impl Badge {
    /// A badge of words in a tone.
    pub fn text(text: impl Into<String>, tone: impl Into<String>) -> Self {
        Badge {
            text: text.into(),
            tone: tone.into(),
            ..Badge::default()
        }
    }

    /// A badge that is an icon alone.
    pub fn icon(icon: impl Into<String>) -> Self {
        Badge {
            icon: icon.into(),
            ..Badge::default()
        }
    }
}

/// An icon button on a row, shown while the pointer is on it. Its press
/// arrives as an [`Input`](crate::input::Input) widget from the
/// `channel.rows` slot with this `id`, the room as its subject and, on a
/// person's row, the person as its value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowButton {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// What a plugin puts on one row of the channel list, or on someone's row
/// under a voice channel. `channels.decorate`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowMark {
    pub room: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<Badge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<RowButton>,
    /// Where a DM's row sorts on the DM home, lowest first, before the DMs
    /// no plugin orders: `ui.modify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i32>,
    /// Shown in place of the room's name in the list, or a category's by
    /// the category's id: `ui.modify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The plugin's words under a DM's name, in place of what the person is
    /// up to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// The colour the row's or a category's name is drawn in, `#rrggbb`:
    /// `ui.modify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// Drawn as a muted channel's row, faded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// The heading a DM's row is grouped under on the DM home: `ui.modify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl RowMark {
    /// A mark for a room's row.
    pub fn room(room: impl Into<String>) -> Self {
        RowMark {
            room: room.into(),
            ..RowMark::default()
        }
    }

    /// A mark for someone's row under a voice channel.
    pub fn person(room: impl Into<String>, person: impl Into<String>) -> Self {
        RowMark {
            room: room.into(),
            person: Some(person.into()),
            ..RowMark::default()
        }
    }
}

/// The friends list's Add Friend page's slot: a section under the
/// username's box, which `ui.set_slot` draws in.
pub const FRIENDS_ADD: &str = "friends.add";

/// Marks a row, in place of what this plugin marked it with before; a mark
/// of nothing takes it away.
pub fn mark_row(mark: &RowMark) -> Result<()> {
    call::ok(method::UI_MARK_ROW, mark)?;
    Ok(())
}

/// Takes away what this plugin marked on `room`'s row and the people under
/// it, or on every row with `None`.
pub fn clear_rows(room: Option<&str>) -> Result<()> {
    call::ok(method::UI_CLEAR_ROWS, serde_json::json!({ "room": room }))?;
    Ok(())
}

/// Shows a Discord channel, thread or DM in the panel beside the open
/// conversation, where a thread opens, and keeps it there while other rooms
/// show, as split view does. Needs a recent click (a widget, a menu row, a
/// keybind); the `beside_change` event says when it opens and closes.
pub fn open_beside(room: &str) -> Result<()> {
    call::ok(method::UI_OPEN_BESIDE, serde_json::json!({ "room": room }))?;
    Ok(())
}

/// Closes what shows beside the conversation; false when nothing did.
pub fn close_beside() -> Result<bool> {
    Ok(call::ok(method::UI_CLOSE_BESIDE, serde_json::json!({}))?
        .as_bool()
        .unwrap_or(false))
}

/// Swaps the room beside and the open one. Needs a recent click.
pub fn swap_beside() -> Result<()> {
    call::ok(method::UI_SWAP_BESIDE, serde_json::json!({}))?;
    Ok(())
}

/// A button on a notification: its id, which `clicked` carries back, and
/// its words.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyButton {
    pub id: String,
    pub label: String,
}

/// Shows an OS notification titled with the plugin; with `room` or `id` a
/// click on it reaches the plugin as `clicked` (and opens `room`), and each
/// of `buttons` (up to 3) does with its own id. `notifications`.
pub fn notify(
    text: &str,
    room: Option<&str>,
    id: Option<&str>,
    buttons: &[NotifyButton],
) -> Result<()> {
    call::ok(
        method::NOTIFY_SEND,
        serde_json::json!({ "text": text, "room": room, "id": id, "buttons": buttons }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_mark_leaves_out_what_it_doesnt_say() {
        let mut mark = RowMark::person("discord:1:2", "42");
        mark.badges.push(Badge::text("VIP", "accent"));
        assert_eq!(
            serde_json::to_value(&mark).unwrap(),
            serde_json::json!({
                "room": "discord:1:2",
                "person": "42",
                "badges": [{ "text": "VIP", "tone": "accent" }],
            })
        );
    }
}

/// How links open while the plugin runs, with `ui.modify`: `ask_masked`
/// `Some(false)` opens a masked link at once instead of asking first; `None`
/// takes the ask back.
pub fn link_options(ask_masked: Option<bool>) -> Result<()> {
    call::ok(
        method::UI_LINK_OPTIONS,
        serde_json::json!({ "ask_masked": ask_masked }),
    )?;
    Ok(())
}

/// Opens one of Yapfast's own pages, as a click on it does: `friends`,
/// `requests`, `dms`, `favorites`, `settings` or `settings/<section>`
/// (`account`, `voice`, `messages`, `accessibility`, `notifications`,
/// `discord`, `sounds`, `advanced`, `appearance`, `themes`, `games`,
/// `keybinds`, `plugins`, `about`). Behind a click, or once at start with
/// `startup.open`.
pub fn open_page(page: &str) -> Result<()> {
    call::ok(method::UI_OPEN_PAGE, serde_json::json!({ "page": page }))?;
    Ok(())
}
