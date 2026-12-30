//! A theme's `chrome`: the fixed words and small marks the window draws
//! around people's text, so a theme can make it read as a terminal, a zine or
//! a ledger without touching what anything does.
//!
//! Everything here is plain text from closed lists: labels with a few
//! placeholders, marks before and after names, which pictures to leave out,
//! the server rail as a list of names, the composer's prompt and caret, and a
//! status column in the member list. Screen readers keep hearing the stock
//! names, and nothing a theme writes is ever read as markup.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::layout::closed;
use super::package::{Error, Role, colour_at, named, number, object};

/// The longest a label is, in characters.
pub const MAX_LABEL: usize = 48;
/// The longest a mark before or after a name is.
pub const MAX_MARK: usize = 8;
/// The longest a status in the member list's column is.
pub const MAX_STATUS: usize = 12;
/// The longest the composer's prompt is.
pub const MAX_PROMPT: usize = 4;
/// The longest the console composer's prompt is.
pub const MAX_CONSOLE_PROMPT: usize = 24;
/// The most servers the top bar's workspaces show.
pub const MAX_WORKSPACES: u32 = 10;
/// What the top bar's centre and right labels may hold.
pub const TOPBAR_PLACEHOLDERS: [&str; 5] = ["name", "server", "channel", "now_playing", "time"];
/// The longest the status line is, in characters.
pub const MAX_STATUS_LINE: usize = 120;
/// The most marks by role a member list takes.
pub const MAX_ROLE_MARKS: usize = 8;
/// The longest a tree row's count is, such as `[{n}!]`.
pub const MAX_COUNT: usize = 16;
/// What a pane's box title may hold.
pub const BOX_PLACEHOLDERS: [&str; 2] = ["name", "n"];
/// The box frame's characters when a theme gives none: corners top left,
/// top right, bottom left, bottom right, then the across and down lines.
pub const BOX_CHARS: [char; 6] = ['┌', '┐', '└', '┘', '─', '│'];

/// What the status line's text may hold.
pub const STATUS_PLACEHOLDERS: [&str; 6] = [
    "time",
    "name",
    "channel",
    "server",
    "typing",
    "unread_channels",
];

closed! {
    /// A fixed string the window shows, which a theme may reword.
    Label {
        /// A line over the member list, such as `$ who`.
        MembersTitle => "members_title",
        /// Each group over the member list: `{role}` and `{n}`.
        MembersGroup => "members_group",
        /// A channel category's heading: `{name}`.
        Category => "category",
        /// The composer's hint in a channel: `{channel}`.
        Composer => "composer",
        /// The divider over the first unread message.
        New => "new",
        /// Who is typing: `{name}` (one name, or several joined) and `{n}`.
        Typing => "typing",
        /// The big line at the very start of a channel: `{channel}`.
        Welcome => "welcome",
        /// The small line at the start of a channel's history: `{channel}`.
        Start => "start",
        /// A line over the server rail in its text mode.
        RailTitle => "rail_title",
        /// A line under the servers in the rail's text mode: `{server}`.
        RailFooter => "rail_footer",
        /// The home row (direct messages) in the rail's text mode.
        RailHome => "rail_home",
        /// A reaction's count when reactions are text: `{n}`.
        Reaction => "reaction",
        /// The root line over a tree of channels: `{server}`.
        TreeRoot => "tree_root",
        /// The channel's topic in the bar over the messages: `{topic}`.
        Topic => "topic",
        /// How many are in the member list, after the topic: `{n}`.
        MemberCount => "member_count",
        /// The day divider between messages: `{date}`.
        Day => "day",
    }
}

impl Label {
    /// The placeholders it may use.
    pub fn placeholders(self) -> &'static [&'static str] {
        match self {
            Self::MembersGroup => &["role", "n"],
            Self::Category => &["name"],
            Self::Composer | Self::Welcome | Self::Start => &["channel"],
            Self::Typing => &["name", "n"],
            Self::RailFooter | Self::TreeRoot => &["server"],
            // The member list's title may count the members.
            Self::Reaction | Self::MemberCount | Self::MembersTitle => &["n"],
            Self::Topic => &["topic"],
            Self::Day => &["date"],
            Self::New | Self::RailTitle | Self::RailHome => &[],
        }
    }

    /// It stands where Yapfast shows people's words or a place's name, so it
    /// has to use one of its placeholders.
    pub fn stands_for_data(self) -> bool {
        matches!(
            self,
            Self::MembersGroup | Self::Category | Self::Composer | Self::Typing | Self::Topic
        )
    }
}

closed! {
    /// Where a mark goes before or after a name.
    Place {
        /// A channel's row in the channel list.
        Channel => "channel",
        /// A server's name in the rail's text mode.
        Server => "server",
        /// A person's row in the member list.
        Member => "member",
        /// The author of a message.
        Author => "author",
        /// The channel's name in the bar over the messages.
        Header => "header",
    }
}

closed! {
    /// What a theme may leave out. Nothing here takes an action away: each
    /// stays a click or a key away, and named for screen readers.
    Hide {
        /// Avatars in the member list.
        MemberAvatars => "member-avatars",
        /// The icon before a channel's name, in the list and the bar.
        ChannelIcons => "channel-icons",
        /// The icon buttons in the bar over the messages: they show while
        /// the pointer is on the bar or one has the keyboard.
        HeaderButtons => "header-buttons",
        /// Servers' icons in the rail: their names as text rows instead, the
        /// same as `rail.mode: "text"`.
        ServerIcons => "server-icons",
        /// Your own avatar in the account panel.
        AccountAvatar => "account-avatar",
        /// The Activity cards over the member list.
        ActivityCards => "activity-cards",
        /// Reactions' chips: each is its emoji and its count as text, such as
        /// `(+3)`.
        ReactionChips => "reaction-chips",
    }
}

closed! {
    /// A list a theme may draw as a file tree, as the `tree` command does:
    /// `├──` before each row, `└──` before a group's last, `│` carrying on
    /// past rows nested under it.
    TreeList {
        /// Channels under their categories, threads and who is in a voice
        /// channel under the channel.
        Channels => "channels",
        /// Members under their groups.
        Members => "members",
        /// The direct messages list.
        Dms => "dms",
        /// The server rail in its text mode.
        Rail => "rail",
        /// A reply's quote as `└─>` instead of the curved spine, and a
        /// thread under its first message as `├─ thread: name`.
        Replies => "replies",
    }
}

closed! {
    /// A pane a theme may frame with box-drawing characters.
    Pane {
        /// The conversation: the messages and the composer under them.
        Chat => "chat",
        /// The sidebar: the channels or the direct messages.
        Sidebar => "sidebar",
        /// The member list.
        Members => "members",
    }
}

closed! {
    /// The theme colour a row's counts take.
    CountInk {
        Danger => "danger",
        Loud => "loud",
        Accent => "accent",
        Text => "text",
        Secondary => "secondary",
        Muted => "muted",
    }
}

/// Panes drawn as a text terminal draws its windows: edges of box-drawing
/// characters, repeated along each side in the code face so they stay
/// crisp at any width, and a title in the top edge, such as
/// `┌─[ #general ]──┐`.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxFrame {
    /// Top left, top right, bottom left, bottom right, across, down.
    pub chars: [char; 6],
    /// The title in each pane's top edge, with `{name}` (the pane's name)
    /// and `{n}` (how many: the member list's people); empty for none.
    pub title: String,
    /// A pane's own title in place of `title`.
    pub titles: BTreeMap<Pane, String>,
    /// The panes framed.
    pub panes: BTreeSet<Pane>,
    /// The lines' colour: a theme colour by name (the tree's when unset),
    /// or ARGB.
    pub ink: Option<TreeInk>,
    pub colour: Option<u32>,
    /// The characters' size in pixels (10–24).
    pub size: f32,
}

impl Default for BoxFrame {
    fn default() -> Self {
        Self {
            chars: BOX_CHARS,
            title: "[ {name} ]".into(),
            titles: BTreeMap::new(),
            panes: Pane::ALL.iter().copied().collect(),
            ink: None,
            colour: None,
            size: 14.0,
        }
    }
}

impl BoxFrame {
    /// The title template for `pane`.
    pub fn title_for(&self, pane: Pane) -> &str {
        self.titles.get(&pane).unwrap_or(&self.title)
    }
}

/// Counts written after the names of rows in a tree, the text rail and the
/// tree sidebar, in place of the stock badge: `[{n}!]` for mentions (a
/// direct message's unread messages), and a mark for a row that is unread
/// without any, such as `(*)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// With `{n}`; empty keeps the stock badge.
    pub mentions: String,
    /// No placeholders; empty for none.
    pub unread: String,
    /// The mentions' colour; `danger` when unset.
    pub ink: Option<CountInk>,
}

closed! {
    /// The theme colour a tree's lines take.
    TreeInk {
        Faint => "faint",
        Muted => "muted",
        Secondary => "secondary",
        Text => "text",
        Accent => "accent",
    }
}

closed! {
    /// How the server rail shows servers.
    RailMode {
        Icons => "icons",
        Text => "text",
        /// The text rail with each row's icon before its name, as a
        /// vertical tab bar: the server's picture, else its initials.
        Hybrid => "hybrid",
    }
}

closed! {
    /// The ground of the text rail's selected row.
    RailSelected {
        /// The accent, its text on-accent.
        Accent => "accent",
        /// A faint card of the text colour, its text the text colour.
        Neutral => "neutral",
    }
}

/// The text rail's rows (`chrome.rail.rows`); each field left out keeps
/// the stock row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RailRows {
    /// A row's height (16–48).
    pub height: Option<f32>,
    /// Its ground's corners (0–24), at most half its height.
    pub radius: Option<f32>,
    /// Between rows (0–12).
    pub gap: Option<f32>,
    /// Inside a row, before and after what it shows (0–16).
    pub padding: Option<f32>,
    /// Between the icon and the name (0–16).
    pub spacing: Option<f32>,
    /// The hybrid rail's icon side (12–24).
    pub icon: Option<f32>,
    /// The name's size (11–18).
    pub text: Option<f32>,
    pub selected: Option<RailSelected>,
}

closed! {
    /// The composer's caret.
    Caret { Line => "line", Block => "block" }
}

closed! {
    /// What the top bar's workspaces are.
    Workspaces {
        /// The first servers in the rail's order, those in folders too.
        Servers => "servers",
        /// The rail's top level: each folder as one, and each server
        /// outside a folder.
        Folders => "folders",
    }
}

closed! {
    /// A text effect the top bar plays when what's playing changes.
    BarEffect { None => "none", Decrypt => "decrypt" }
}

/// A thin bar across the window's top, as a tiling desktop's: numbered
/// workspaces on the left, a label in the middle and one on the right.
#[derive(Clone, Debug, PartialEq)]
pub struct TopBar {
    /// How many workspaces (1–10), and what they are.
    pub workspaces: u32,
    pub from: Workspaces,
    /// The labels, with [`TOPBAR_PLACEHOLDERS`].
    pub centre: String,
    pub right: String,
    /// Pixels tall (18–40) and its text's size (9–16).
    pub height: f32,
    pub size: f32,
    /// ARGB; each follows a theme colour when not set: the ground `rail`,
    /// the text `muted`, the current workspace `text`, its underline
    /// `accent` and the hairline under the bar `line`.
    pub ground: Option<u32>,
    pub text: Option<u32>,
    pub current: Option<u32>,
    pub underline: Option<u32>,
    pub line: Option<u32>,
    /// Plays on the right label when what's playing changes.
    pub effect: BarEffect,
    /// A first workspace for the direct messages, its words such as `~`
    /// (at most 3 characters). A theme that hides the rail gets `~` when it
    /// sets none.
    pub home: Option<String>,
}

impl Default for TopBar {
    fn default() -> Self {
        Self {
            workspaces: 5,
            from: Workspaces::Servers,
            centre: String::new(),
            right: String::new(),
            height: 26.0,
            size: 12.0,
            ground: None,
            text: None,
            current: None,
            underline: None,
            line: None,
            effect: BarEffect::None,
            home: None,
        }
    }
}

impl TopBar {
    /// Whether a label asks for the time, so a clock runs.
    pub fn shows_time(&self) -> bool {
        self.centre.contains("{time}") || self.right.contains("{time}")
    }

    /// Whether a label asks for what's playing.
    pub fn shows_playing(&self) -> bool {
        self.centre.contains("{now_playing}") || self.right.contains("{now_playing}")
    }
}

/// The composer as a console's input line: no box, a hairline under it that
/// draws across in an accent while it has the keys, a prompt, a placeholder
/// that types itself and a coloured caret. Every button and function of the
/// composer stays.
#[derive(Clone, Debug, PartialEq)]
pub struct Console {
    /// The hairline at rest and while focused, ARGB; `line` and `accent`
    /// when not set.
    pub line: Option<u32>,
    pub focus: Option<u32>,
    /// Milliseconds the focused line takes to draw across (0–2000).
    pub draw: f32,
    /// The caret's colour, ARGB; the text's when not set.
    pub caret: Option<u32>,
    /// The placeholder types itself, once each time the empty composer
    /// takes the keys, at this many milliseconds a letter (0 for never).
    pub typing: f32,
}

impl Default for Console {
    fn default() -> Self {
        Self {
            line: None,
            focus: None,
            draw: 420.0,
            caret: None,
            typing: 38.0,
        }
    }
}

closed! {
    /// A presence the member list's status column names.
    Presence {
        Online => "online",
        Idle => "idle",
        Dnd => "dnd",
        Offline => "offline",
        Streaming => "streaming",
    }
}

/// The theme's words and marks around the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chrome {
    pub labels: BTreeMap<Label, String>,
    /// Marks before and after names, by place.
    pub prefix: BTreeMap<Place, String>,
    pub suffix: BTreeMap<Place, String>,
    /// What goes before and after a message's time, from a pattern such as
    /// `[HH:MM]`; the time itself follows the person's clock setting.
    pub time: Option<(String, String)>,
    pub hide: BTreeSet<Hide>,
    pub rail: Option<RailMode>,
    /// The id of the active slider that sets the text rail's width.
    pub rail_resize: Option<String>,
    /// Pixels of the rail in its text mode (96–320).
    pub rail_width: Option<f32>,
    /// The text rail's rows.
    pub rail_rows: RailRows,
    pub caret: Option<Caret>,
    /// Drawn before the composer's text, such as `$`.
    pub prompt: Option<String>,
    /// The member list's status column, by presence; `{n}` is the row's
    /// place in its group, from 0.
    pub status: BTreeMap<Presence, String>,
    /// The lists drawn as file trees.
    pub tree: BTreeSet<TreeList>,
    /// Their lines' colour: a theme colour by name, or ARGB.
    pub tree_ink: Option<TreeInk>,
    pub tree_colour: Option<u32>,
    /// Server folders in the text rail and channel categories as
    /// directories: the marks before an open and a closed one, and after
    /// the name, such as `▾`, `▸` and `/`.
    pub folders: Option<Folders>,
    /// The type role whose face the chrome's words take, such as `code`
    /// for monospaced labels.
    pub font: Option<Role>,
    /// A bar across the window's top.
    pub topbar: Option<TopBar>,
    /// The composer as a console's input line.
    pub console: Option<Console>,
    /// Marks before members' names by their group's place in the member
    /// list: the first group's, the second's, … the last repeating, such as
    /// `@` and `+`.
    pub member_by_role: Vec<String>,
    /// Marks before notices in the conversation, such as `-->` before a join.
    pub system: BTreeMap<SystemKind, String>,
    /// A line of text across the foot of the conversation, as a terminal's
    /// status bar.
    pub status_line: Option<StatusLine>,
    /// Panes framed with box-drawing characters.
    pub box_frame: Option<BoxFrame>,
    /// Counts after the names of tree rows.
    pub counts: Option<Counts>,
}

closed! {
    /// A kind of notice in the conversation.
    SystemKind {
        /// Someone joined.
        Join => "join",
        /// Someone left (for a later Yapfast: none are shown yet).
        Leave => "leave",
        /// Any other: a pin, a thread, a call, a poll's result.
        Notice => "notice",
    }
}

/// A line across the conversation's foot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusLine {
    /// Plain text with the placeholders of [`STATUS_PLACEHOLDERS`].
    pub text: String,
    /// Over the composer rather than under it.
    pub above: bool,
}

/// How a folder or category reads as a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    pub open: String,
    pub closed: String,
    pub suffix: String,
}

impl Default for Folders {
    fn default() -> Self {
        Self {
            open: "▾".into(),
            closed: "▸".into(),
            suffix: "/".into(),
        }
    }
}

impl Chrome {
    /// Whether it changes anything at all.
    #[cfg(test)]
    pub fn is_stock(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the rail lists servers as text.
    pub fn rail_text(&self) -> bool {
        matches!(self.rail, Some(RailMode::Text) | Some(RailMode::Hybrid))
            || self.hide.contains(&Hide::ServerIcons)
    }

    /// Whether the text rail shows each row's icon before its name.
    pub fn rail_hybrid(&self) -> bool {
        self.rail == Some(RailMode::Hybrid) && !self.hide.contains(&Hide::ServerIcons)
    }

    /// What it changes, in a few words each, for `yapfast theme check`.
    pub fn summary(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if !self.labels.is_empty() {
            parts.push(format!("{} labels", self.labels.len()));
        }
        let marks = self.prefix.len() + self.suffix.len() + usize::from(self.time.is_some());
        if marks > 0 {
            parts.push(format!("{marks} marks"));
        }
        for hidden in &self.hide {
            parts.push(format!("no {}", hidden.name()));
        }
        if self.rail_hybrid() {
            parts.push("hybrid rail".into());
        } else if self.rail_text() {
            parts.push("text rail".into());
        }
        if self.caret == Some(Caret::Block) {
            parts.push("block caret".into());
        }
        if self.prompt.is_some() {
            parts.push("prompt".into());
        }
        if !self.status.is_empty() {
            parts.push("status column".into());
        }
        if self.folders.is_some() {
            parts.push("folders".into());
        }
        if let Some(font) = self.font {
            parts.push(format!("{} face", font.name()));
        }
        if let Some(bar) = &self.topbar {
            parts.push(format!("top bar ({} workspaces)", bar.workspaces));
        }
        if self.console.is_some() {
            parts.push("console composer".into());
        }
        if !self.tree.is_empty() {
            let lists: Vec<&str> = self.tree.iter().map(|list| list.name()).collect();
            parts.push(format!("trees ({})", lists.join(", ")));
        }
        if !self.member_by_role.is_empty() {
            parts.push("marks by role".into());
        }
        if !self.system.is_empty() {
            parts.push("notice marks".into());
        }
        if self.status_line.is_some() {
            parts.push("status line".into());
        }
        if let Some(frame) = self
            .box_frame
            .as_ref()
            .filter(|frame| !frame.panes.is_empty())
        {
            let panes: Vec<&str> = frame.panes.iter().map(|pane| pane.name()).collect();
            parts.push(format!("box frames ({})", panes.join(", ")));
        }
        if self
            .counts
            .as_ref()
            .is_some_and(|counts| !counts.mentions.is_empty() || !counts.unread.is_empty())
        {
            parts.push("row counts".into());
        }
        parts
    }
}

/// Every placeholder a label may use.
pub const PLACEHOLDERS: [&str; 10] = [
    "channel",
    "server",
    "n",
    "role",
    "name",
    "topic",
    "date",
    "time",
    "typing",
    "unread_channels",
];

/// Fills a label's placeholders. A placeholder without a value stays empty.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let key = &after[..close];
                if let Some((_, value)) = values.iter().find(|(name, _)| *name == key) {
                    out.push_str(value);
                } else if !PLACEHOLDERS.contains(&key) {
                    // Not a placeholder at all: left as written.
                    out.push('{');
                    out.push_str(key);
                    out.push('}');
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// A member list group's heading, `Leads — 2` or `MEMBERS — 3`, split into
/// its name and count.
pub fn split_group(heading: &str) -> (&str, &str) {
    match heading.rsplit_once(" — ") {
        Some((role, count)) if count.chars().all(|c| c.is_ascii_digit()) && !count.is_empty() => {
            (role, count)
        }
        _ => (heading, ""),
    }
}

/// Who is typing, from the stock line, as names and how many.
pub fn split_typing(line: &str) -> (String, usize) {
    if line.starts_with("Several people") {
        return ("several people".into(), 4);
    }
    let names = line
        .strip_suffix(" is typing...")
        .or_else(|| line.strip_suffix(" are typing..."))
        .unwrap_or(line);
    let count = 1 + names.matches(", ").count() + names.matches(" and ").count();
    (names.to_owned(), count)
}

/// Plain text on one line: no control characters, and none of the marks that
/// turn text around, which would let a label reorder what's beside it.
fn plain(value: &Value, place: &str, most: usize) -> Result<String, Error> {
    let text = value
        .as_str()
        .ok_or_else(|| Error(format!("\"{place}\" has to be text")))?;
    if text.chars().count() > most || text.chars().any(super::refused_char) {
        return Err(Error(format!(
            "\"{place}\" is plain text, at most {most} characters, on one line"
        )));
    }
    Ok(text.to_owned())
}

/// Refuses a `{word}` the label doesn't take.
fn placeholders(text: &str, place: &str, allowed: &[&str]) -> Result<(), Error> {
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        let key = &after[..close];
        if !allowed.contains(&key) {
            let takes = if allowed.is_empty() {
                "none".to_owned()
            } else {
                allowed
                    .iter()
                    .map(|name| format!("{{{name}}}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            return Err(Error(format!(
                "\"{place}\" can't use {{{key}}}; it takes {takes}"
            )));
        }
        rest = &after[close + 1..];
    }
    Ok(())
}

fn marks(
    value: &Value,
    place: &str,
    into: &mut BTreeMap<Place, String>,
    by_role: Option<&mut Vec<String>>,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    let mut by_role = by_role;
    for (key, value) in object(value, place)? {
        let at = format!("{place}.{key}");
        if key == "member_by_role"
            && let Some(by_role) = by_role.as_deref_mut()
        {
            let items = value
                .as_array()
                .filter(|items| !items.is_empty() && items.len() <= MAX_ROLE_MARKS)
                .ok_or_else(|| {
                    Error(format!(
                        "\"{at}\" is a list of 1 to {MAX_ROLE_MARKS} marks, the first group's first"
                    ))
                })?;
            *by_role = items
                .iter()
                .enumerate()
                .map(|(index, item)| plain(item, &format!("{at}[{index}]"), MAX_MARK))
                .collect::<Result<_, _>>()?;
            continue;
        }
        match Place::named(key) {
            Some(spot) => {
                into.insert(spot, plain(value, &at, MAX_MARK)?);
            }
            None => notes.push(format!("\"{at}\" isn't a place for a mark; ignored")),
        }
    }
    Ok(())
}

/// Reads `chrome.rail.rows`: the text rail's row sizes and its selected
/// row's ground.
fn read_rail_rows(
    value: &Value,
    here: &str,
    rows: &mut RailRows,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    for (key, value) in object(value, here)? {
        let at = format!("{here}.{key}");
        match key.as_str() {
            "height" => rows.height = Some(number(value, &at, (16.0, 48.0))?),
            "radius" => rows.radius = Some(number(value, &at, (0.0, 24.0))?),
            "gap" => rows.gap = Some(number(value, &at, (0.0, 12.0))?),
            "padding" => rows.padding = Some(number(value, &at, (0.0, 16.0))?),
            "spacing" => rows.spacing = Some(number(value, &at, (0.0, 16.0))?),
            "icon" => rows.icon = Some(number(value, &at, (12.0, 24.0))?),
            "text" => rows.text = Some(number(value, &at, (11.0, 18.0))?),
            "selected" => {
                rows.selected = Some(named(value, &at, RailSelected::ALL, RailSelected::name)?);
            }
            _ => notes.push(format!(
                "\"{at}\" isn't something a rail row takes; ignored"
            )),
        }
    }
    Ok(())
}

fn read_composer(
    value: &Value,
    here: &str,
    chrome: &mut Chrome,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    let fields = object(value, here)?;
    // The style first: a console's prompt may be longer.
    if let Some(style) = fields.get("style") {
        match style.as_str() {
            Some("console") => {
                chrome.console.get_or_insert_with(Console::default);
            }
            Some("box") => chrome.console = None,
            _ => {
                return Err(Error(format!("\"{here}.style\" is \"box\" or \"console\"")));
            }
        }
    }
    for (key, value) in fields {
        let at = format!("{here}.{key}");
        let console = |chrome: &mut Chrome| -> Result<(), Error> {
            if chrome.console.is_none() {
                return Err(Error(format!(
                    "\"{at}\" is for the console composer: set \"style\": \"console\""
                )));
            }
            Ok(())
        };
        match key.as_str() {
            "style" => {}
            "caret" => chrome.caret = Some(named(value, &at, Caret::ALL, Caret::name)?),
            "prompt" => {
                let most = if chrome.console.is_some() {
                    MAX_CONSOLE_PROMPT
                } else {
                    MAX_PROMPT
                };
                chrome.prompt = Some(plain(value, &at, most)?);
            }
            "line" | "focus_line" | "caret_colour" => {
                console(chrome)?;
                let colour = colour_at(value, &at)?;
                let shown = chrome.console.as_mut().expect("checked");
                match key.as_str() {
                    "line" => shown.line = Some(colour),
                    "focus_line" => shown.focus = Some(colour),
                    _ => shown.caret = Some(colour),
                }
            }
            "draw" => {
                console(chrome)?;
                chrome.console.as_mut().expect("checked").draw = number(value, &at, (0.0, 2000.0))?;
            }
            "typing" => {
                console(chrome)?;
                chrome.console.as_mut().expect("checked").typing =
                    number(value, &at, (0.0, 400.0))?;
            }
            _ => notes.push(format!(
                "\"{at}\" isn't something the composer takes; ignored"
            )),
        }
    }
    Ok(())
}

fn read_topbar(
    value: &Value,
    here: &str,
    bar: &mut TopBar,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    for (key, value) in object(value, here)? {
        let at = format!("{here}.{key}");
        match key.as_str() {
            "workspaces" => {
                bar.workspaces = number(value, &at, (0.0, MAX_WORKSPACES as f32))? as u32;
            }
            "from" => bar.from = named(value, &at, Workspaces::ALL, Workspaces::name)?,
            "centre" | "center" | "right" => {
                let text = plain(value, &at, MAX_LABEL)?;
                placeholders(&text, &at, &TOPBAR_PLACEHOLDERS)?;
                if key == "right" {
                    bar.right = text;
                } else {
                    bar.centre = text;
                }
            }
            "height" => bar.height = number(value, &at, (18.0, 40.0))?,
            "size" => bar.size = number(value, &at, (9.0, 16.0))?,
            "ground" => bar.ground = Some(colour_at(value, &at)?),
            "colour" => bar.text = Some(colour_at(value, &at)?),
            "current" => bar.current = Some(colour_at(value, &at)?),
            "underline" => bar.underline = Some(colour_at(value, &at)?),
            "line" => bar.line = Some(colour_at(value, &at)?),
            "effect" => bar.effect = named(value, &at, BarEffect::ALL, BarEffect::name)?,
            "home" => bar.home = Some(plain(value, &at, 3)?),
            _ => notes.push(format!(
                "\"{at}\" isn't something the top bar takes; ignored"
            )),
        }
    }
    Ok(())
}

pub(super) fn read_chrome(
    value: &Value,
    place: &str,
    chrome: &mut Chrome,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    for (key, value) in object(value, place)? {
        let here = format!("{place}.{key}");
        match key.as_str() {
            "labels" => {
                for (key, value) in object(value, &here)? {
                    let at = format!("{here}.{key}");
                    let Some(label) = Label::named(key) else {
                        notes.push(format!("\"{at}\" isn't a label Yapfast shows; ignored"));
                        continue;
                    };
                    let text = plain(value, &at, MAX_LABEL)?;
                    placeholders(&text, &at, label.placeholders())?;
                    // A label that stands for people's words or a place's
                    // name has to show them, so it can't pass for Yapfast's.
                    if label.stands_for_data()
                        && !label
                            .placeholders()
                            .iter()
                            .any(|name| text.contains(&format!("{{{name}}}")))
                    {
                        return Err(Error(format!(
                            "\"{at}\" has to show {}",
                            label
                                .placeholders()
                                .iter()
                                .map(|name| format!("{{{name}}}"))
                                .collect::<Vec<_>>()
                                .join(" or ")
                        )));
                    }
                    chrome.labels.insert(label, text);
                }
            }
            "prefix" => marks(
                value,
                &here,
                &mut chrome.prefix,
                Some(&mut chrome.member_by_role),
                notes,
            )?,
            "suffix" => marks(value, &here, &mut chrome.suffix, None, notes)?,
            "system" => {
                for (key, value) in object(value, &here)? {
                    let at = format!("{here}.{key}");
                    match SystemKind::named(key) {
                        Some(kind) => {
                            chrome.system.insert(kind, plain(value, &at, MAX_MARK)?);
                        }
                        None => notes.push(format!("\"{at}\" isn't a kind of notice; ignored")),
                    }
                }
            }
            "status" => {
                let mut line = StatusLine {
                    text: String::new(),
                    above: false,
                };
                for (key, value) in object(value, &here)? {
                    let at = format!("{here}.{key}");
                    match key.as_str() {
                        "text" => {
                            line.text = plain(value, &at, MAX_STATUS_LINE)?;
                            placeholders(&line.text, &at, &STATUS_PLACEHOLDERS)?;
                        }
                        "position" => {
                            line.above = match value.as_str() {
                                Some("above") => true,
                                Some("below") => false,
                                _ => {
                                    return Err(Error(format!("\"{at}\" is above or below")));
                                }
                            }
                        }
                        _ => notes.push(format!(
                            "\"{at}\" isn't something the status line takes; ignored"
                        )),
                    }
                }
                if line.text.is_empty() {
                    return Err(Error(format!("\"{here}\" needs its \"text\"")));
                }
                chrome.status_line = Some(line);
            }
            "time" => {
                let pattern = plain(value, &here, 16)?;
                let Some((before, after)) = pattern.split_once("HH:MM") else {
                    return Err(Error(format!(
                        "\"{here}\" holds HH:MM where the time goes, such as \"[HH:MM]\""
                    )));
                };
                chrome.time = Some((before.to_owned(), after.to_owned()));
            }
            "hide" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| Error(format!("\"{here}\" is a list")))?;
                for (index, item) in items.iter().enumerate() {
                    let at = format!("{here}[{index}]");
                    match item.as_str().and_then(Hide::named) {
                        Some(hidden) => {
                            chrome.hide.insert(hidden);
                        }
                        None => notes.push(format!(
                            "\"{at}\" isn't something a theme can leave out; ignored"
                        )),
                    }
                }
            }
            "rail" => {
                for (key, value) in object(value, &here)? {
                    let at = format!("{here}.{key}");
                    match key.as_str() {
                        "mode" => {
                            chrome.rail = Some(named(value, &at, RailMode::ALL, RailMode::name)?);
                        }
                        "resize" => chrome.rail_resize = Some(plain(value, &at, 64)?),
                        "width" => chrome.rail_width = Some(number(value, &at, (96.0, 320.0))?),
                        "rows" => read_rail_rows(value, &at, &mut chrome.rail_rows, notes)?,
                        _ => {
                            notes.push(format!("\"{at}\" isn't something the rail takes; ignored"));
                        }
                    }
                }
            }
            "composer" => read_composer(value, &here, chrome, notes)?,
            "font" => chrome.font = Some(named(value, &here, &Role::ALL, Role::name)?),
            "topbar" => {
                let bar = chrome.topbar.get_or_insert_with(TopBar::default);
                read_topbar(value, &here, bar, notes)?;
            }
            "members" => {
                for (key, value) in object(value, &here)? {
                    let at = format!("{here}.{key}");
                    if key != "columns" {
                        notes.push(format!("\"{at}\" isn't something members takes; ignored"));
                        continue;
                    }
                    for (key, value) in object(value, &at)? {
                        let spot = format!("{at}.{key}");
                        let Some(presence) = Presence::named(key) else {
                            notes.push(format!("\"{spot}\" isn't a presence; ignored"));
                            continue;
                        };
                        let text = plain(value, &spot, MAX_STATUS)?;
                        placeholders(&text, &spot, &["n"])?;
                        chrome.status.insert(presence, text);
                    }
                }
            }
            "folders" => {
                let folders = chrome.folders.get_or_insert_with(Folders::default);
                for (key, value) in object(value, &here)? {
                    let at = format!("{here}.{key}");
                    match key.as_str() {
                        "open" => folders.open = plain(value, &at, MAX_PROMPT)?,
                        "closed" => folders.closed = plain(value, &at, MAX_PROMPT)?,
                        "suffix" => folders.suffix = plain(value, &at, MAX_PROMPT)?,
                        _ => notes.push(format!("\"{at}\" isn't something folders takes; ignored")),
                    }
                }
            }
            "tree" => {
                for (key, value) in object(value, &here)? {
                    let at = format!("{here}.{key}");
                    match key.as_str() {
                        "lists" => {
                            let items = value
                                .as_array()
                                .ok_or_else(|| Error(format!("\"{at}\" is a list")))?;
                            for (index, item) in items.iter().enumerate() {
                                match item.as_str().and_then(TreeList::named) {
                                    Some(list) => {
                                        chrome.tree.insert(list);
                                    }
                                    None => notes.push(format!(
                                        "\"{at}[{index}]\" isn't a list Yapfast draws as a tree; ignored"
                                    )),
                                }
                            }
                        }
                        "colour" => match value.as_str().and_then(TreeInk::named) {
                            Some(ink) => {
                                chrome.tree_ink = Some(ink);
                                chrome.tree_colour = None;
                            }
                            None => {
                                chrome.tree_colour = Some(colour_at(value, &at)?);
                                chrome.tree_ink = None;
                            }
                        },
                        "counts" => {
                            let counts = chrome.counts.get_or_insert_with(Counts::default);
                            read_counts(value, &at, counts, notes)?;
                        }
                        _ => notes.push(format!("\"{at}\" isn't something tree takes; ignored")),
                    }
                }
            }
            "box" => {
                let frame = chrome.box_frame.get_or_insert_with(BoxFrame::default);
                read_box(value, &here, frame, notes)?;
            }
            _ => notes.push(format!("\"{here}\" isn't something chrome takes; ignored")),
        }
    }
    Ok(())
}

fn read_counts(
    value: &Value,
    here: &str,
    counts: &mut Counts,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    for (key, value) in object(value, here)? {
        let at = format!("{here}.{key}");
        match key.as_str() {
            "mentions" => {
                let text = plain(value, &at, MAX_COUNT)?;
                placeholders(&text, &at, &["n"])?;
                if !text.is_empty() && !text.contains("{n}") {
                    return Err(Error(format!("\"{at}\" holds {{n}} where the count goes")));
                }
                counts.mentions = text;
            }
            "unread" => {
                let text = plain(value, &at, MAX_COUNT)?;
                placeholders(&text, &at, &[])?;
                counts.unread = text;
            }
            "colour" => counts.ink = Some(named(value, &at, CountInk::ALL, CountInk::name)?),
            _ => notes.push(format!("\"{at}\" isn't something counts takes; ignored")),
        }
    }
    Ok(())
}

fn read_box(
    value: &Value,
    here: &str,
    frame: &mut BoxFrame,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    let title = |value: &Value, at: &str| -> Result<String, Error> {
        let text = plain(value, at, MAX_LABEL)?;
        placeholders(&text, at, &BOX_PLACEHOLDERS)?;
        Ok(text)
    };
    for (key, value) in object(value, here)? {
        let at = format!("{here}.{key}");
        match key.as_str() {
            "chars" => {
                let text = plain(value, &at, 6)?;
                let chars: Vec<char> = text.chars().collect();
                frame.chars = chars
                    .try_into()
                    .ok()
                    .filter(|chars: &[char; 6]| chars.iter().all(|c| !c.is_whitespace()))
                    .ok_or_else(|| {
                        Error(format!(
                            "\"{at}\" is six characters: the corners top left, top right, bottom left and bottom right, then the across and down lines, such as \"┌┐└┘─│\""
                        ))
                    })?;
            }
            "title" => frame.title = title(value, &at)?,
            "titles" => {
                for (key, value) in object(value, &at)? {
                    let spot = format!("{at}.{key}");
                    match Pane::named(key) {
                        Some(pane) => {
                            frame.titles.insert(pane, title(value, &spot)?);
                        }
                        None => notes.push(format!("\"{spot}\" isn't a pane; ignored")),
                    }
                }
            }
            "panes" => {
                let items = value
                    .as_array()
                    .ok_or_else(|| Error(format!("\"{at}\" is a list of panes")))?;
                frame.panes.clear();
                for (index, item) in items.iter().enumerate() {
                    match item.as_str().and_then(Pane::named) {
                        Some(pane) => {
                            frame.panes.insert(pane);
                        }
                        None => notes.push(format!("\"{at}[{index}]\" isn't a pane; ignored")),
                    }
                }
            }
            "colour" => match value.as_str().and_then(TreeInk::named) {
                Some(ink) => {
                    frame.ink = Some(ink);
                    frame.colour = None;
                }
                None => {
                    frame.colour = Some(colour_at(value, &at)?);
                    frame.ink = None;
                }
            },
            "size" => frame.size = number(value, &at, (10.0, 24.0))?,
            _ => notes.push(format!("\"{at}\" isn't something box takes; ignored")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::package::{Mode, Package};

    fn theme(chrome: &str) -> Result<Package, Error> {
        Package::parse(&format!(
            r#"{{ "theme_api": 1, "id": "com.example.chrome", "name": "Chrome", "version": "1.0.0",
                "chrome": {chrome},
                "variants": {{ "dark": {{ "base": "yap" }} }} }}"#
        ))
    }

    #[test]
    fn reads_every_chrome_field() {
        let package = theme(
            r##"{
                "labels": { "members_title": "$ who", "members_group": "{role} ({n})",
                    "composer": "$ {channel}", "new": "-- new --", "typing": "{name} typing ({n})",
                    "rail_footer": "~ $ cd {server}", "reaction": "(+{n})" },
                "prefix": { "channel": "./", "author": "<" },
                "suffix": { "author": ">", "server": "/" },
                "time": "[HH:MM]",
                "hide": ["member-avatars", "header-buttons", "reaction-chips"],
                "rail": { "mode": "text", "width": 150 },
                "composer": { "caret": "block", "prompt": "$" },
                "members": { "columns": { "online": "pts/{n}", "idle": "idle" } },
                "tree": { "lists": ["channels", "members", "replies"], "colour": "faint" },
                "folders": { "closed": ">" }
            }"##,
        )
        .unwrap();
        assert!(package.notes.is_empty(), "{:?}", package.notes);
        let chrome = package.resolve(Mode::Dark).unwrap().chrome;
        assert_eq!(chrome.labels[&Label::MembersTitle], "$ who");
        assert_eq!(chrome.prefix[&Place::Channel], "./");
        assert_eq!(chrome.suffix[&Place::Author], ">");
        assert_eq!(chrome.time, Some(("[".into(), "]".into())));
        assert!(chrome.hide.contains(&Hide::HeaderButtons));
        assert!(chrome.rail_text());
        assert_eq!(chrome.rail_width, Some(150.0));
        assert_eq!(chrome.caret, Some(Caret::Block));
        assert_eq!(chrome.prompt.as_deref(), Some("$"));
        assert_eq!(chrome.status[&Presence::Online], "pts/{n}");
        assert!(chrome.tree.contains(&TreeList::Replies) && !chrome.tree.contains(&TreeList::Rail));
        assert_eq!(chrome.tree_ink, Some(TreeInk::Faint));
        let folders = chrome.folders.clone().unwrap();
        assert_eq!(
            (
                folders.open.as_str(),
                folders.closed.as_str(),
                folders.suffix.as_str()
            ),
            ("▾", ">", "/")
        );
        assert!(!chrome.is_stock());
    }

    #[test]
    fn a_theme_names_the_slider_its_text_rail_edge_drags() {
        let package = theme(r#"{ "rail": { "mode": "text", "resize": "width" } }"#).unwrap();
        assert!(package.notes.is_empty(), "{:?}", package.notes);
        let chrome = package.resolve(Mode::Dark).unwrap().chrome;
        assert_eq!(chrome.rail_resize.as_deref(), Some("width"));
        let stock = theme(r#"{ "rail": { "mode": "text" } }"#).unwrap();
        assert_eq!(stock.resolve(Mode::Dark).unwrap().chrome.rail_resize, None);
        assert!(theme(r#"{ "rail": { "resize": true } }"#).is_err());
    }

    #[test]
    fn refuses_unknown_placeholders_markup_breaks_and_long_text() {
        let error = theme(r#"{ "labels": { "new": "{n} new" } }"#).unwrap_err();
        assert!(
            error.0.contains("chrome.labels.new") && error.0.contains("none"),
            "{error}"
        );
        let error = theme(r#"{ "labels": { "composer": "{server}" } }"#).unwrap_err();
        assert!(error.0.contains("{channel}"), "{error}");
        assert!(theme(r#"{ "labels": { "new": "a\nb" } }"#).is_err());
        assert!(theme("{ \"prefix\": { \"author\": \"\\u202e<\" } }").is_err());
        assert!(theme(r#"{ "prefix": { "author": "123456789" } }"#).is_err());
        assert!(theme(r#"{ "time": "[HH]" }"#).is_err());
        assert!(theme(r#"{ "rail": { "width": 40 } }"#).is_err());
        assert!(theme(r#"{ "composer": { "prompt": "user@host $" } }"#).is_err());
        assert!(theme(r#"{ "tree": { "colour": "glow" } }"#).is_err());
        let hex = theme(r##"{ "tree": { "lists": ["rail"], "colour": "#2E7D45" } }"##).unwrap();
        assert_eq!(
            hex.resolve(Mode::Dark).unwrap().chrome.tree_colour,
            Some(0xff2e7d45)
        );
    }

    #[test]
    fn a_hybrid_rail_is_a_text_rail_with_icons() {
        let package = theme(r#"{ "rail": { "mode": "hybrid" } }"#).unwrap();
        assert!(package.notes.is_empty(), "{:?}", package.notes);
        let chrome = package.resolve(Mode::Dark).unwrap().chrome;
        assert!(chrome.rail_text() && chrome.rail_hybrid());
        assert!(chrome.summary().contains(&"hybrid rail".to_owned()));
        assert!(!chrome.summary().contains(&"text rail".to_owned()));
        let text = theme(r#"{ "rail": { "mode": "text" } }"#).unwrap();
        let chrome = text.resolve(Mode::Dark).unwrap().chrome;
        assert!(chrome.rail_text() && !chrome.rail_hybrid());
    }

    #[test]
    fn hiding_server_icons_keeps_text_rows_even_in_hybrid_mode() {
        let package =
            theme(r#"{ "hide": ["server-icons"], "rail": { "mode": "hybrid" } }"#).unwrap();
        let chrome = package.resolve(Mode::Dark).unwrap().chrome;
        assert!(chrome.rail_text() && !chrome.rail_hybrid());
    }

    #[test]
    fn rail_tiles_conflict_only_with_explicit_text_or_hybrid_modes() {
        let with_tiles = |mode: &str| {
            Package::parse(&format!(
                r#"{{ "theme_api": 1, "id": "com.example.rail", "name": "Rail", "version": "1.0.0",
                    "chrome": {{ "hide": ["server-icons"], "rail": {{ "mode": "{mode}" }} }},
                    "layout": {{ "rail_tiles": {{}} }},
                    "variants": {{ "dark": {{ "base": "yap" }} }} }}"#
            ))
        };
        with_tiles("icons").unwrap();
        assert!(with_tiles("text").is_err());
        assert!(with_tiles("hybrid").is_err());
    }

    #[test]
    fn a_theme_sizes_the_text_rail_rows_within_range() {
        let package = theme(
            r#"{ "rail": { "mode": "hybrid", "rows": { "height": 34, "radius": 17, "gap": 4,
                 "padding": 9, "spacing": 8, "icon": 16, "text": 14, "selected": "neutral" } } }"#,
        )
        .unwrap();
        assert!(package.notes.is_empty(), "{:?}", package.notes);
        let rows = package.resolve(Mode::Dark).unwrap().chrome.rail_rows;
        assert_eq!(
            rows,
            RailRows {
                height: Some(34.0),
                radius: Some(17.0),
                gap: Some(4.0),
                padding: Some(9.0),
                spacing: Some(8.0),
                icon: Some(16.0),
                text: Some(14.0),
                selected: Some(RailSelected::Neutral),
            }
        );
        assert!(theme(r#"{ "rail": { "rows": { "height": 60 } } }"#).is_err());
        assert!(theme(r#"{ "rail": { "rows": { "selected": "glow" } } }"#).is_err());
        let noted = theme(r#"{ "rail": { "rows": { "shadow": 2 } } }"#).unwrap();
        assert_eq!(noted.notes.len(), 1, "{:?}", noted.notes);
    }

    #[test]
    fn unknown_names_are_noted() {
        let package = theme(
            r#"{ "labels": { "footer": "x" }, "prefix": { "emoji": "x" }, "hide": ["everything"], "sparkle": 1 }"#,
        )
        .unwrap();
        assert_eq!(package.notes.len(), 4, "{:?}", package.notes);
        assert!(package.resolve(Mode::Dark).unwrap().chrome.is_stock());
    }

    #[test]
    fn a_variant_adds_to_the_shared_chrome() {
        let package = Package::parse(
            r##"{ "theme_api": 1, "id": "com.example.chrome", "name": "Chrome", "version": "1.0.0",
                "chrome": { "prefix": { "channel": "#" }, "labels": { "new": "new" } },
                "variants": { "dark": { "base": "yap", "chrome": { "prefix": { "channel": "./" } } } } }"##,
        )
        .unwrap();
        let chrome = package.resolve(Mode::Dark).unwrap().chrome;
        assert_eq!(chrome.prefix[&Place::Channel], "./");
        assert_eq!(chrome.labels[&Label::New], "new");
    }

    #[test]
    fn reads_the_top_bar_the_console_and_the_face() {
        let package = theme(
            r##"{
                "font": "code",
                "topbar": { "workspaces": 6, "from": "folders", "centre": "{name}@{server}",
                            "right": "{now_playing}  {time}", "height": 24, "size": 11,
                            "underline": "#9e263b", "effect": "decrypt" },
                "composer": { "style": "console", "prompt": "guest@hurt:~$", "caret": "block",
                              "caret_colour": "#9e263b", "focus_line": "#9e263b", "draw": 300, "typing": 40 }
            }"##,
        )
        .unwrap();
        assert!(package.notes.is_empty(), "{:?}", package.notes);
        let chrome = package.resolve(Mode::Dark).unwrap().chrome;
        assert_eq!(chrome.font, Some(Role::Code));
        let bar = chrome.topbar.clone().unwrap();
        assert_eq!((bar.workspaces, bar.from), (6, Workspaces::Folders));
        assert_eq!(bar.centre, "{name}@{server}");
        assert!(bar.shows_time() && bar.shows_playing());
        assert_eq!(bar.underline, Some(0xff9e263b));
        assert_eq!(bar.effect, BarEffect::Decrypt);
        let console = chrome.console.clone().unwrap();
        assert_eq!(console.caret, Some(0xff9e263b));
        assert_eq!((console.draw, console.typing), (300.0, 40.0));
        assert_eq!(chrome.prompt.as_deref(), Some("guest@hurt:~$"));
        let summary = chrome.summary().join(", ");
        assert!(
            summary.contains("code face") && summary.contains("top bar (6 workspaces)"),
            "{summary}"
        );
        assert!(summary.contains("console composer"), "{summary}");
    }

    #[test]
    fn refuses_a_long_prompt_without_the_console_and_bad_bars() {
        assert!(theme(r#"{ "composer": { "prompt": "guest@hurt:~$" } }"#).is_err());
        assert!(theme(r##"{ "composer": { "focus_line": "#fff" } }"##).is_err());
        assert!(theme(r#"{ "composer": { "style": "pill" } }"#).is_err());
        assert!(theme(r#"{ "topbar": { "workspaces": 12 } }"#).is_err());
        let error = theme(r#"{ "topbar": { "centre": "{topic}" } }"#).unwrap_err();
        assert!(error.0.contains("{now_playing}"), "{error}");
        assert!(theme(r#"{ "font": "fraktur" } "#).is_err());
    }

    #[test]
    fn fills_placeholders() {
        assert_eq!(
            fill("{role} — {n}", &[("role", "Leads"), ("n", "2")]),
            "Leads — 2"
        );
        assert_eq!(fill("$ {channel}", &[("channel", "general")]), "$ general");
        assert_eq!(fill("{x} {", &[("n", "1")]), "{x} {");
        assert_eq!(fill("pts/{n}", &[]), "pts/");
        assert_eq!(split_group("Leads — 2"), ("Leads", "2"));
        assert_eq!(split_group("Online"), ("Online", ""));
        assert_eq!(split_typing("Sam is typing..."), ("Sam".into(), 1));
        assert_eq!(
            split_typing("Sam, Riley and Jo are typing..."),
            ("Sam, Riley and Jo".into(), 3)
        );
        assert_eq!(split_typing("Several people are typing...").1, 4);
    }

    #[test]
    fn reads_box_frames_and_counts() {
        let package = theme(
            r##"{
                "box": { "chars": "++++-|", "title": "[ {name} ]", "titles": { "members": "[ who: {n} ]" },
                         "panes": ["chat", "members"], "colour": "#2E7D45", "size": 16 },
                "tree": { "lists": ["channels"], "counts": { "mentions": "[{n}!]", "unread": "(*)", "colour": "loud" } }
            }"##,
        )
        .unwrap();
        assert!(package.notes.is_empty(), "{:?}", package.notes);
        let chrome = package.resolve(Mode::Dark).unwrap().chrome;
        let frame = chrome.box_frame.clone().unwrap();
        assert_eq!(frame.chars, ['+', '+', '+', '+', '-', '|']);
        assert_eq!(frame.title_for(Pane::Chat), "[ {name} ]");
        assert_eq!(frame.title_for(Pane::Members), "[ who: {n} ]");
        assert!(frame.panes.contains(&Pane::Chat) && !frame.panes.contains(&Pane::Sidebar));
        assert_eq!(frame.colour, Some(0xff2e7d45));
        assert_eq!(frame.size, 16.0);
        let counts = chrome.counts.clone().unwrap();
        assert_eq!(counts.mentions, "[{n}!]");
        assert_eq!(counts.unread, "(*)");
        assert_eq!(counts.ink, Some(CountInk::Loud));
        assert!(
            chrome
                .summary()
                .iter()
                .any(|part| part == "box frames (chat, members)")
        );
        assert!(chrome.summary().iter().any(|part| part == "row counts"));
        // Left out, every pane is framed in the stock characters.
        let plain = theme(r#"{ "box": {} }"#).unwrap();
        let frame = plain.resolve(Mode::Dark).unwrap().chrome.box_frame.unwrap();
        assert_eq!(frame.chars, BOX_CHARS);
        assert_eq!(frame.panes.len(), 3);
        assert_eq!(
            fill(frame.title_for(Pane::Sidebar), &[("name", "Night Owls")]),
            "[ Night Owls ]"
        );
    }

    #[test]
    fn refuses_bad_box_frames_and_counts() {
        assert!(theme(r#"{ "box": { "chars": "┌┐└┘─" } }"#).is_err());
        assert!(theme(r#"{ "box": { "chars": "┌┐└┘ │" } }"#).is_err());
        assert!(theme(r#"{ "box": { "title": "[ {channel} ]" } }"#).is_err());
        assert!(theme(r#"{ "box": { "size": 40 } }"#).is_err());
        assert!(theme(r#"{ "box": { "colour": "glow" } }"#).is_err());
        assert!(theme(r#"{ "tree": { "counts": { "mentions": "(!)" } } }"#).is_err());
        assert!(theme(r#"{ "tree": { "counts": { "unread": "{n} new" } } }"#).is_err());
        assert!(
            theme(r#"{ "tree": { "counts": { "mentions": "[{n} mentions here]" } } }"#).is_err()
        );
        assert!(theme(r#"{ "tree": { "counts": { "colour": "pink" } } }"#).is_err());
        let noted = theme(r#"{ "box": { "panes": ["rail"], "glow": 1 } }"#).unwrap();
        assert_eq!(noted.notes.len(), 2, "{:?}", noted.notes);
    }

    #[test]
    fn the_template_reads_without_notes() {
        let package = Package::parse(include_str!(
            "../../../../assets/themes/template/theme.json"
        ))
        .unwrap();
        assert!(package.notes.is_empty(), "{:?}", package.notes);
        assert!(!package.resolve(Mode::Dark).unwrap().chrome.is_stock());
    }
}
