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
    /// The colour that heading is drawn in, `#rrggbb`, as PinDMs shows a
    /// category's name in its colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_colour: Option<String>,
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

/// The slot of icon buttons in the head of a room in split view, before its
/// More (`ui.set_slot`): at most 3 a plugin, pressed as `widget` with this
/// slot and the room as the subject. `arrows-left-right` is Swap sides' icon.
pub const ASIDE_HEADER: &str = "aside.header";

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

/// Hides parts of the window while the plugin runs, with `ui.modify`, by the
/// ids a manifest's `ui.parts.hide` takes (`composer.gif`,
/// `composer.sticker`, `composer.emoji`, `composer.plus`, `timeline.typing`,
/// `sidebar.banner`, `message.actions.reply`, `message.actions.react`,
/// `message.actions.more`, and the panes `rail`, `sidebar`, `header`,
/// `account.panel`), in place of the last list; an empty list shows
/// them again. An id that isn't a part, or one no plugin may hide, is an
/// error and nothing changes.
pub fn hide_parts(parts: &[&str]) -> Result<()> {
    call::ok(method::UI_HIDE_PARTS, serde_json::json!({ "parts": parts }))?;
    Ok(())
}

/// Lays colours over the person's theme while the plugin runs, with
/// `ui.modify`: tokens as a manifest's `ui.colors` names them (`accent`,
/// `chat`, `text`, ...) to `#rgb`, `#rrggbb` or `#rrggbbaa`, in place of the
/// last set; an empty set takes them back. A colour that would leave text
/// hard to read is left out, and a token Yapfast has no colour by, a locked
/// one or a value that isn't a colour is an error.
pub fn set_colors(colors: &[(&str, &str)]) -> Result<()> {
    let colors: serde_json::Map<String, serde_json::Value> = colors
        .iter()
        .map(|(token, colour)| {
            (
                (*token).to_owned(),
                serde_json::Value::String((*colour).to_owned()),
            )
        })
        .collect();
    call::ok(method::UI_SET_COLORS, serde_json::Value::Object(colors))?;
    Ok(())
}

/// The person's theme's colours by token, each `#rrggbb` (`#rrggbbaa` with
/// an alpha), as the theme has them without any plugin's over it. No
/// capability.
pub fn colors() -> Result<std::collections::BTreeMap<String, String>> {
    let answer = call::ok(method::UI_COLORS, serde_json::json!({}))?;
    Ok(serde_json::from_value(answer)?)
}

/// One tab, or bookmark, of this plugin's strip (`ui.set_tabs`): `id` is the
/// plugin's own, what the `tab_*` inputs name; a tab that names a `room`
/// takes the room's face, unread dot and mention count from the window
/// unless given here; `icon` is a kit icon or a picture's `https://`
/// address; `compact` shows the face alone; one tab is `active`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compact: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

impl Tab {
    /// A tab for a room, labelled.
    pub fn room(id: impl Into<String>, label: impl Into<String>, room: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            room: Some(room.into()),
            ..Self::default()
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }
}

/// This plugin's tab strip: the tabs, a lower row of bookmarks, where it
/// sits (`top` over the header, the default, or `bottom` under the
/// composer), the plus button, the close buttons (on unless `Some(false)`),
/// number badges (`none`, `left` or `right`), whether a click opens the
/// tab's room (yes unless `Some(false)`) and the tabs' width in percent (50
/// to 200). At most 64 tabs and 64 bookmarks, ids unique.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabStrip {
    #[serde(default)]
    pub tabs: Vec<Tab>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<Tab>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_button: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_buttons: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbers: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens_rooms: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_percent: Option<u16>,
}

/// The slot the strip is, for `off_here` and the like.
pub const TABS: &str = "tabs";

/// Shows this plugin's tab strip over the conversation, in place of its last
/// (`ui.modify`). The window draws it and answers the person's clicks as
/// `tab_select`, `tab_close`, `tab_reorder` and `tab_add` inputs; a right
/// click opens this plugin's `tab` menu rows.
pub fn set_tabs(strip: &TabStrip) -> Result<()> {
    call::ok(method::UI_SET_TABS, strip)?;
    Ok(())
}

/// Takes this plugin's strip away.
pub fn clear_tabs() -> Result<()> {
    call::ok(method::UI_CLEAR_TABS, serde_json::json!({}))?;
    Ok(())
}

/// One entry of this plugin's column by the rail (`ui.set_column`): `kind`
/// is `folder` (its `id` the folder's, `discord-folder:<n>`; drawn open
/// over its servers), `server` (a server's bare id), `divider`, or `item`
/// (the plugin's own tile: `label`, an `icon` as a picture's address, a
/// `badge` of a few characters, `unread`, `selected`, `tooltip`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnEntry {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

impl ColumnEntry {
    /// A folder, open over its servers.
    pub fn folder(id: impl Into<String>) -> Self {
        Self {
            kind: "folder".into(),
            id: Some(id.into()),
            ..Self::default()
        }
    }

    /// One server, by its bare id.
    pub fn server(id: impl Into<String>) -> Self {
        Self {
            kind: "server".into(),
            id: Some(id.into()),
            ..Self::default()
        }
    }

    pub fn divider() -> Self {
        Self {
            kind: "divider".into(),
            ..Self::default()
        }
    }

    /// The plugin's own tile.
    pub fn item(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            kind: "item".into(),
            id: Some(id.into()),
            label: Some(label.into()),
            ..Self::default()
        }
    }
}

/// This plugin's column: its entries (at most 256), whether a folder's face
/// shows over its servers (yes unless `Some(false)`), and whether the
/// column stays with no entries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    #[serde(default)]
    pub items: Vec<ColumnEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_faces: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_open: Option<bool>,
}

/// The slot the column is.
pub const COLUMN: &str = "rail.column";

/// Shows this plugin's column between the rail and the channel list, in
/// place of its last (`ui.modify`): a folder listed stays closed in the
/// rail, its servers shown in the column; clicks come back as
/// `column_click` inputs.
pub fn set_column(column: &Column) -> Result<()> {
    call::ok(method::UI_SET_COLUMN, column)?;
    Ok(())
}

/// Takes this plugin's column away.
pub fn clear_column() -> Result<()> {
    call::ok(method::UI_CLEAR_COLUMN, serde_json::json!({}))?;
    Ok(())
}

/// Opens or closes one of the rail's folders (`discord-folder:<n>`) as a
/// click on it would (`ui.modify`); every plugin then hears `folder_toggle`.
pub fn open_folder(folder: &str, open: bool) -> Result<()> {
    call::ok(
        method::UI_OPEN_FOLDER,
        serde_json::json!({ "folder": folder, "open": open }),
    )?;
    Ok(())
}

/// Moves typing to the composer of the room in split view (`"beside"`), the
/// conversation's (`"main"`) or the other one (`"other"`), as Ctrl+Tab does
/// in the owner's split view. Needs a recent click or keybind; an error
/// while no room shows in split view.
pub fn focus_beside(to: &str) -> Result<()> {
    call::ok(method::UI_FOCUS_BESIDE, serde_json::json!({ "to": to }))?;
    Ok(())
}

/// A dot by the name of the room in split view, or none: `channels.decorate`.
/// The `beside_focus` event says when typing moves into or out of it.
pub fn mark_beside(dot: bool) -> Result<()> {
    call::ok(method::UI_MARK_BESIDE, serde_json::json!({ "dot": dot }))?;
    Ok(())
}

/// How one pane folds (`ui.fold_panes`); `None` is the owner's default:
/// 34 px for the channel list's sliver and 56 for the member list's, 120 ms
/// before it unrolls, 300 before it folds, over the chat with a shadow, a
/// 250 ms slide, every sliver mark and the pin.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneFold {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animate_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sliver: Option<FoldSliver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_button: Option<bool>,
    /// It starts pinned: the pin the plugin kept, restored at start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

/// What a folded channel list's sliver shows; `None` is on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldSliver {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_icon: Option<bool>,
}

/// Folds the channel list (`sidebar`) and the member list (`members`) while
/// the plugin runs, in place of its last ask; `None`s unfold them:
/// `ui.modify`. The answer names each pane the theme keeps from folding,
/// with why (`{ "refused": { pane: why } }`), or is `true`.
pub fn fold_panes(
    sidebar: Option<&PaneFold>,
    members: Option<&PaneFold>,
) -> Result<serde_json::Value> {
    call::ok(
        method::UI_FOLD_PANES,
        serde_json::json!({ "sidebar": sidebar, "members": members }),
    )
}

/// Pins a pane this plugin folds open (taking its room), or unpins it:
/// `ui.modify`, behind a recent click or keybind. The `pane_fold` event says
/// when the person pins or unpins it themselves.
pub fn pin_pane(pane: &str, pinned: bool) -> Result<()> {
    call::ok(
        method::UI_PIN_PANE,
        serde_json::json!({ "pane": pane, "pinned": pinned }),
    )?;
    Ok(())
}
