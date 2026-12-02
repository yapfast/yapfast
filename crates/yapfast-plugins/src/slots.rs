//! What plugins draw in the interface's slots, as the application keeps
//! it: one widget tree per plugin and slot, which the plugin runtime sets
//! and clears through [`Output`], and the UI shows only when a slot's count
//! of changes moved; and what they draw under messages, kept for the
//! [`DECORATIONS`] messages decorated last.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use super::ui::{Limits, PluginName, Tone, Tree};

/// A place in the interface where plugins draw.
///
/// Each is named by a dotted id that says where it is (`menu.message`,
/// `voice.panel`), the way the theme system will name the window's parts, so
/// a slot and the part around it can share a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// A notice above the conversation.
    Banner,
    /// A toast in the window's corner, gone after a few seconds.
    Toast,
    /// Buttons beside the composer's.
    Composer,
    /// Buttons on a message's hover bar, acting on that message.
    HoverBar,
    /// Under a message, one tree for each message a plugin decorates.
    Message,
    /// A question a plugin asks, over the window until it's answered or
    /// dismissed. One per plugin: opening another replaces it.
    Dialog,
    /// What a plugin adds to the open person's profile card.
    ProfileBadges,
    /// Rows a plugin adds to a message's menu, each a button of its tree.
    MenuMessage,
    /// Rows a plugin adds to a person's menu.
    MenuUser,
    /// A section of its own on a person's card and full profile.
    ProfileSection,
    /// Buttons in the voice panel over the account, while in a call.
    VoicePanel,
    /// Buttons in a call's own controls, apart from Yapfast's.
    CallActions,
    /// A tab of its own in the emoji and sticker picker.
    PickerTab,
    /// The plugin's own page under Settings → Plugins.
    SettingsPage,
    /// What a plugin draws in place of the sidebar's banner, which its
    /// manifest replaces (`ui.parts.replace`). Until it draws, Yapfast's own
    /// shows.
    SidebarBanner,
    /// In place of the account's name and picture over the voice panel.
    AccountIdentity,
    /// In place of the welcome at the top of a conversation's history.
    TimelineIntro,
    /// Over the account, always shown, in or out of a call: a small player,
    /// a status, buttons.
    AccountPanel,
    /// A side panel of the plugin's own beside the conversation, where a
    /// thread or the member list shows, with its name and a close button
    /// over it: one plugin's at a time.
    Aside,
    /// The channel list's rows and the people under a voice channel, which a
    /// plugin marks with `ui.mark_row` rather than draws a tree in: badges,
    /// a tooltip, buttons, or a row kept out of the list. Its buttons' presses
    /// come from this slot.
    ChannelRows,
    /// A section of its own on the friends list's Add Friend page, under
    /// the username's box.
    FriendsAdd,
    /// A plugin's tab strip over (or under) the conversation, set with
    /// `ui.set_tabs` rather than drawn as a tree: the window draws its tabs
    /// as its own, and the plugin hears `tab_select`, `tab_close`,
    /// `tab_reorder` and `tab_add`. One plugin's at a time.
    Tabs,
    /// A plugin's column between the rail and the channel list, set with
    /// `ui.set_column`: folders, servers and the plugin's own tiles, drawn
    /// as the rail's. One plugin's at a time.
    Column,
    /// Icon buttons in the head of the pane beside the conversation while it
    /// shows a room in split view (`ui.open_beside`), before its More: Swap
    /// sides, say. Their presses come from this slot, about that room.
    AsideHeader,
}

impl Slot {
    pub const ALL: [Self; 24] = [
        Self::Banner,
        Self::Toast,
        Self::Composer,
        Self::HoverBar,
        Self::Message,
        Self::Dialog,
        Self::ProfileBadges,
        Self::MenuMessage,
        Self::MenuUser,
        Self::ProfileSection,
        Self::VoicePanel,
        Self::CallActions,
        Self::PickerTab,
        Self::SettingsPage,
        Self::SidebarBanner,
        Self::AccountIdentity,
        Self::TimelineIntro,
        Self::AccountPanel,
        Self::Aside,
        Self::ChannelRows,
        Self::FriendsAdd,
        Self::Tabs,
        Self::Column,
        Self::AsideHeader,
    ];

    /// Its name, as a plugin and its input name it.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Banner => "banner",
            Self::Toast => "toast",
            Self::Composer => "composer",
            Self::HoverBar => "message.actions",
            Self::Message => "message",
            Self::Dialog => "dialog",
            Self::ProfileBadges => "profile.badges",
            Self::MenuMessage => "menu.message",
            Self::MenuUser => "menu.user",
            Self::ProfileSection => "profile.section",
            Self::VoicePanel => "voice.panel",
            Self::CallActions => "call.actions",
            Self::PickerTab => "picker.tab",
            Self::SettingsPage => "settings.page",
            Self::SidebarBanner => "sidebar.banner",
            Self::AccountIdentity => "account.identity",
            Self::TimelineIntro => "timeline.intro",
            Self::AccountPanel => "account.panel",
            Self::Aside => "aside",
            Self::ChannelRows => "channel.rows",
            Self::FriendsAdd => "friends.add",
            Self::Tabs => "tabs",
            Self::Column => "rail.column",
            Self::AsideHeader => "aside.header",
        }
    }

    /// The built-in part this slot draws in place of, for the three a plugin
    /// may replace.
    pub fn replaces(self) -> Option<crate::ui::Part> {
        match self {
            Self::SidebarBanner => Some(crate::ui::Part::SidebarBanner),
            Self::AccountIdentity => Some(crate::ui::Part::AccountIdentity),
            Self::TimelineIntro => Some(crate::ui::Part::TimelineIntro),
            _ => None,
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.id() == id)
    }

    /// A person's profile shows it: each plugin keeps one drawing per person
    /// (`Tree::subject`), and one with no person for everyone else.
    pub const fn per_person(self) -> bool {
        matches!(self, Self::ProfileBadges | Self::ProfileSection)
    }

    /// A plugin keeps several drawings in it, each by its `Tree::subject`:
    /// one per person in a profile slot, one per toast in the toast slot
    /// (and one with no subject, a profile's for everyone or a toast tree the
    /// plugin drew itself).
    pub const fn keyed(self) -> bool {
        self.per_person() || matches!(self, Self::Toast)
    }

    /// The most drawings with a subject one plugin keeps in a [`keyed`]
    /// slot: the oldest goes past it.
    ///
    /// [`keyed`]: Self::keyed
    pub const fn most_keyed(self) -> usize {
        match self {
            Self::Toast => TOASTS_EACH,
            _ => yapfast_plugin_api::call::SetSlot::PEOPLE,
        }
    }

    /// It draws only a plugin's buttons, in a row (or a menu) of Yapfast's
    /// own.
    pub const fn buttons_only(self) -> bool {
        matches!(
            self,
            Self::Composer
                | Self::HoverBar
                | Self::MenuMessage
                | Self::MenuUser
                | Self::VoicePanel
                | Self::CallActions
                | Self::AsideHeader
        )
    }

    /// How large a tree it takes: the surfaces a person reads at length take
    /// a page's, the rest a small one's.
    pub const fn limits(self) -> Limits {
        match self {
            Self::Banner
            | Self::Dialog
            | Self::ProfileSection
            | Self::PickerTab
            | Self::Aside
            | Self::FriendsAdd
            | Self::SettingsPage => Limits::PAGE,
            _ => Limits::SMALL,
        }
    }

    /// The most buttons one plugin keeps in a slot of buttons: the rest of a
    /// tree is dropped, so no plugin crowds out Yapfast's own or another's.
    pub const fn buttons_each(self) -> usize {
        match self {
            Self::MenuMessage | Self::MenuUser => 4,
            Self::HoverBar | Self::CallActions => 2,
            _ => 3,
        }
    }

    /// The most plugins drawn in it at once, the first to draw first; the
    /// others' trees wait until one of those goes.
    pub const fn most_plugins(self) -> usize {
        match self {
            // Every toast is listed; the window shows as many as the person
            // chose and counts the rest.
            Self::Toast => usize::MAX,
            Self::Dialog => 3,
            Self::Banner | Self::ProfileBadges | Self::ProfileSection | Self::FriendsAdd => 4,
            Self::HoverBar | Self::CallActions | Self::AccountPanel => 2,
            // The pane's head has room for two plugins' buttons beside its
            // name and its own three.
            Self::AsideHeader => 2,
            Self::PickerTab => 4,
            // One page per plugin, which only its own page shows.
            Self::SettingsPage => usize::MAX,
            // A part has one replacement: the plugin that replaces it.
            Self::SidebarBanner | Self::AccountIdentity | Self::TimelineIntro => 1,
            // One side panel shows, as one thread does; the next waits.
            Self::Aside => 1,
            // One strip, one column: the first plugin to set one.
            Self::Tabs | Self::Column => 1,
            _ => 4,
        }
    }
}

/// What the plugin runtime asks of the interface, which reaches the
/// application as `Event::PluginSlot`. A plugin is named by its id.
#[derive(Clone, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one output crosses at a time, moved and not kept"
)]
pub enum Output {
    SetSlot {
        plugin: String,
        slot: Slot,
        tree: Tree,
    },
    ClearSlot {
        plugin: String,
        slot: Slot,
        /// A profile slot's person, or all of the plugin's drawings there.
        subject: Option<String>,
    },
    /// What a plugin draws under a message, by the message's id; `None`
    /// takes it away. The runtime decorates again a message that's edited.
    /// `hide` is what the plugin asked be kept out of sight.
    Decorate {
        plugin: String,
        message: String,
        tree: Option<Tree>,
        hide: Hidden,
        /// The line under the text and the styles over its words, checked.
        inline: Inline,
    },
    /// What a plugin puts beside a person's name in the member list; `None`
    /// takes it away. It is answered for the rows on screen as the list scrolls,
    /// so the parent keeps it until the list's snapshot changes.
    MemberBadge {
        plugin: String,
        member: String,
        badge: Option<Badge>,
    },
    /// What a plugin puts on a server, a folder, the DM home, one of its rail
    /// buttons or a friend's row (`places.rs`); `None` takes it away.
    MarkPlace {
        plugin: String,
        kind: crate::places::PlaceKind,
        id: String,
        mark: Option<crate::places::PlaceMark>,
    },
    /// Takes away a plugin's marks on one place, one list, or every list.
    ClearPlaces {
        plugin: String,
        kind: Option<crate::places::PlaceKind>,
        id: Option<String>,
    },
    /// What a plugin asks of Yapfast's own surfaces (`prefs.rs`).
    Pref {
        plugin: String,
        pref: crate::prefs::Pref,
    },
    /// What a plugin puts on a row of the channel list (`person` none) or on
    /// someone's row under a voice channel; `None` takes it away.
    MarkRow {
        plugin: String,
        room: String,
        person: Option<String>,
        mark: Option<RowMark>,
    },
    /// Takes away what a plugin marked on one room's rows, or on every row.
    ClearRows {
        plugin: String,
        room: Option<String>,
    },
}

/// How many rows plugins may mark at once, all of them together: more rows
/// than a large server lists with its voice channels full, and a bound on
/// what a plugin that marks in a loop holds in the window's memory.
pub const ROW_MARKS: usize = 4096;

/// What a plugin puts on one row of the channel list: badges after the name,
/// as a member's, words for a tooltip, icon buttons shown under the pointer,
/// whether the row is kept out of the list, and where a DM sorts in the DM
/// list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowMark {
    pub badges: Vec<Badge>,
    pub tooltip: String,
    pub hidden: bool,
    pub buttons: Vec<RowButton>,
    /// Where a DM's row sorts on the DM home, lowest first; DMs no plugin
    /// orders keep Yapfast's order after them.
    pub order: Option<i32>,
    /// The name shown in place of the room's, or a category's.
    pub name: Option<String>,
    /// Words under a DM's name, in place of what the person is up to.
    pub line: Option<String>,
    /// The colour the row's or a category's name is drawn in, `0xRRGGBB`.
    pub colour: Option<u32>,
    /// Drawn as a muted channel's row is.
    pub muted: bool,
    /// The heading a DM's row is grouped under on the DM home.
    pub section: Option<String>,
    /// The colour that heading is drawn in, `0xRRGGBB`.
    pub section_colour: Option<u32>,
}

impl RowMark {
    /// A mark that shows nothing, which is a mark taken away.
    pub fn is_empty(&self) -> bool {
        self.badges.is_empty()
            && self.tooltip.is_empty()
            && !self.hidden
            && self.buttons.is_empty()
            && self.order.is_none()
            && self.name.is_none()
            && self.line.is_none()
            && self.colour.is_none()
            && !self.muted
            && self.section.is_none()
            && self.section_colour.is_none()
    }
}

/// An icon button on a marked row; `icon` is one of `ui::ICONS` or empty, and
/// `label` is its tooltip, or the button's words without an icon.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowButton {
    pub id: String,
    pub icon: String,
    pub label: String,
}

/// One plugin's mark on one row, by the plugin's place in the names.
#[derive(Clone, Debug, PartialEq)]
struct Marked {
    plugin: usize,
    person: Option<String>,
    mark: RowMark,
}

/// How many messages' decorations are kept, the least recently decorated
/// going first; a message decorated again comes back when it's on screen.
pub const DECORATIONS: usize = 512;

/// How many people's badges are kept, the least recently asked about going
/// first: a scroll through a large server asks for each row once.
pub const BADGES: usize = 640;

/// How many plugins may badge one person. A name has room for a few, and the
/// rest of the list stays readable.
pub const BADGES_PER_MEMBER: usize = 3;

/// How many characters a badge may show: enough for a mark, not for a sentence.
const BADGE_CHARS: usize = 16;

/// A badge a plugin puts beside a person's name: a few characters and a tone,
/// not a widget tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub tone: Tone,
    /// Its own colour, `0xRRGGBB`, in place of the tone's, and its words'.
    pub colour: Option<u32>,
    pub text_colour: Option<u32>,
    pub look: yapfast_plugin_api::message::BadgeLook,
    /// One of `ui::ICONS`, or empty.
    pub icon: String,
    /// Pictures after its words, each with its own words on hover.
    pub images: Vec<yapfast_plugin_api::message::BadgePicture>,
    /// What it says on hover, before whose plugin it is; empty for none.
    pub tooltip: String,
    /// The same plugin's next badges, drawn after it.
    pub also: Vec<Badge>,
}

/// The most badges one answer carries, itself and the `also` after it.
pub const BADGES_PER_ANSWER: usize = 5;

impl Badge {
    /// This badge and those after it, in the order they are drawn.
    pub fn all(&self) -> impl Iterator<Item = &Badge> {
        std::iter::once(self).chain(self.also.iter())
    }

    /// A plugin's answer, checked: a few characters on one line and a tone the
    /// theme knows, refused with the reason as a tree is.
    pub fn parse(value: &serde_json::Value) -> Result<Self, String> {
        let badge: yapfast_plugin_api::message::MemberBadge =
            serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
        if badge.also.len() >= BADGES_PER_ANSWER {
            return Err(format!("it has more than {BADGES_PER_ANSWER} badges"));
        }
        let mut first = Self::one(&badge)?;
        for next in &badge.also {
            if !next.also.is_empty() {
                return Err("a badge after another has none after it".to_owned());
            }
            first.also.push(Self::one(next)?);
        }
        Ok(first)
    }

    fn one(badge: &yapfast_plugin_api::message::MemberBadge) -> Result<Self, String> {
        let text = badge.text.trim();
        let icon = if crate::ui::ICONS.contains(&badge.icon.as_str()) {
            badge.icon.clone()
        } else {
            String::new()
        };
        if text.is_empty() && icon.is_empty() && badge.images.is_empty() {
            return Err("its text is empty and it names no icon or picture".to_owned());
        }
        yapfast_plugin_api::message::BadgePicture::check_all(&badge.images)?;
        let look = yapfast_plugin_api::message::BadgeLook::named(
            &badge.look,
            &badge.tone,
            badge.colour.is_some(),
        )
        .ok_or_else(|| format!("its look `{}` isn't solid, tint or plain", badge.look))?;
        if text.chars().count() > BADGE_CHARS {
            return Err(format!("its text is longer than {BADGE_CHARS} characters"));
        }
        yapfast_plugin_api::text::check(text).map_err(|why| format!("its text: {why}"))?;
        let tone = match badge.tone.as_str() {
            "" => Tone::Normal,
            name => serde_json::from_value(serde_json::Value::String(name.to_owned()))
                .map_err(|_| format!("its tone `{name}` isn't one the theme knows"))?,
        };
        yapfast_plugin_api::text::check_colour("its colour", badge.colour.as_deref())?;
        yapfast_plugin_api::text::check_colour("its text colour", badge.text_colour.as_deref())?;
        Ok(Badge {
            text: text.to_owned(),
            tone,
            colour: badge
                .colour
                .as_deref()
                .and_then(yapfast_plugin_api::text::colour),
            text_colour: badge
                .text_colour
                .as_deref()
                .and_then(yapfast_plugin_api::text::colour),
            look,
            icon,
            images: badge.images.clone(),
            tooltip: badge
                .tooltip
                .chars()
                .filter(|letter| !letter.is_control() || *letter == '\n')
                .take(yapfast_plugin_api::message::Annotation::MAX_CHARS)
                .collect(),
            also: Vec::new(),
        })
    }
}

/// One plugin's badge for one person, with the plugin's index in the names;
/// `badge` is `None` for a person it answered for and badged nothing, which is
/// kept so scrolling back doesn't ask again.
#[derive(Clone, Debug, PartialEq)]
struct Badged {
    member: String,
    plugin: usize,
    badge: Option<Badge>,
    /// The plugin asked to be asked again (`ui.redecorate_members`): the badge
    /// still shows, and the member counts as not yet asked.
    stale: bool,
}

/// A plugin's tree under one message.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoration {
    pub message: String,
    pub plugin: usize,
    /// What the plugin draws under the row, when it drew something: a plugin
    /// that only filters a row answers a hide and no tree.
    pub tree: Option<Arc<Tree>>,
    /// The row is hidden from view, which `messages.filter` allows and which
    /// deletes nothing: turning the plugin off brings it back.
    pub hide: bool,
    /// The row's pictures and files are hidden, and its text is not.
    pub hide_media: bool,
    /// The row's pictures are covered until clicked.
    pub blur_media: bool,
    /// The row's embeds are hidden.
    pub hide_embeds: bool,
    /// The hidden row leaves a placeholder (see [`Hidden::collapse`]).
    pub collapse: bool,
    /// The line it adds under the text, and the styles it lays over its words.
    pub inline: Arc<Inline>,
}

/// What a plugin adds to a message's own text, checked where it arrived: a
/// line under it, and styles over words it already says. Neither reaches the
/// author, the time or Yapfast's own badges, and the interface draws both with
/// the plugin's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    pub annotation: Option<yapfast_plugin_api::message::Annotation>,
    pub marks: Vec<yapfast_plugin_api::message::Mark>,
    /// Badges on the author's line.
    pub author: Vec<yapfast_plugin_api::message::AuthorBadge>,
    /// Small pictures set into the text.
    pub pictures: Vec<yapfast_plugin_api::message::InlinePicture>,
    /// Lines over its links and mentions on hover.
    pub tooltips: Vec<yapfast_plugin_api::message::LinkTip>,
    /// Emoji hidden or shown as something else.
    pub emoji: Vec<yapfast_plugin_api::message::EmojiSwap>,
    /// Words of its text shown as other words.
    pub replace: Vec<yapfast_plugin_api::message::TextReplace>,
    /// Pictures and words on its reaction chips.
    pub reactions: Vec<yapfast_plugin_api::message::ReactionChip>,
    /// What the cover over the row's pictures says, in place of "SPOILER";
    /// empty for the spoiler's own word.
    pub cover: String,
    /// Links whose previews (a card, a linked picture) are hidden.
    pub hide_links: Vec<String>,
    /// Links whose pictures show as the row's stickers.
    pub sticker_links: Vec<String>,
}

impl Inline {
    /// Nothing added to the text.
    pub fn is_empty(&self) -> bool {
        self.annotation.is_none()
            && self.marks.is_empty()
            && self.author.is_empty()
            && self.pictures.is_empty()
            && self.tooltips.is_empty()
            && self.emoji.is_empty()
            && self.replace.is_empty()
            && self.reactions.is_empty()
            && self.cover.is_empty()
            && self.hide_links.is_empty()
            && self.sticker_links.is_empty()
    }
}

/// What a plugin asked be kept out of sight for one message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hidden {
    pub row: bool,
    pub media: bool,
    /// Pictures covered, blurred, until the person clicks one.
    pub blur: bool,
    /// Link previews and bots' embeds hidden.
    pub embeds: bool,
    /// With `row`: the row leaves a muted "blocked message" line in its
    /// place, with Show Message, instead of vanishing.
    pub collapse: bool,
}

impl Hidden {
    /// Nothing hidden, or nothing left to hide.
    pub fn none(self) -> bool {
        !self.row && !self.media && !self.blur && !self.embeds
    }
}

/// How many toasts one plugin keeps at once: past it, its oldest goes.
pub const TOASTS_EACH: usize = 16;

/// One plugin's tree in one slot; `plugin` is its index in the names.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub plugin: usize,
    pub slot: Slot,
    pub tree: Arc<Tree>,
}

/// Every plugin's trees, and a count of changes per slot.
#[derive(Clone, Debug, Default)]
pub struct Slots {
    names: Vec<PluginName>,
    drawn: Vec<Drawn>,
    changes: [u64; Slot::ALL.len()],
    /// The oldest first.
    decorations: VecDeque<Decoration>,
    /// What is hidden for each message a decoration is kept for, summed over
    /// the plugins that answered about it, so the timeline asks once per row
    /// and does not walk the decorations kept. A message nothing is hidden for
    /// isn't here, so a timeline no plugin filters holds none of it.
    hidden: HashMap<String, Hidden>,
    /// Messages whose placeholder the person clicked to show.
    revealed: std::collections::HashSet<String>,
    /// What plugins hide changed since the timeline built its rows, which it
    /// takes when it builds them again; see [`Slots::take_hidden_changed`].
    hidden_changed: bool,
    /// The messages whose decorations changed since the UI last took them.
    decorated: Vec<String>,
    /// What plugins badge people in the member list with, the least recently
    /// asked about first.
    badges: VecDeque<Badged>,
    /// The people whose badges changed since the UI last took them.
    badged: Vec<String>,
    /// The plugins turned off where the person is now, by their place in the
    /// names: nothing they draw shows here but their own settings page.
    off_here: Vec<usize>,
    /// What plugins mark the rail's places and the friends page's rows with.
    places: crate::places::Places,
    /// What plugins ask of the picker, the suggestions and the like.
    prefs: crate::prefs::Prefs,
    /// What plugins mark the channel list's rows with, by the room's id.
    rows: HashMap<String, Vec<Marked>>,
    /// How many marks `rows` holds.
    row_count: usize,
}

impl Slots {
    pub fn new(names: Vec<PluginName>) -> Self {
        Self {
            names,
            ..Self::default()
        }
    }

    pub fn names(&self) -> &[PluginName] {
        &self.names
    }

    /// Adds the plugins not already named, at the end, so what is drawn keeps
    /// its plugin: a tree is held by its plugin's place in the list. A plugin
    /// turned off keeps its place, with nothing drawn, and gets it back when it
    /// is turned on again. True when one was added.
    pub fn add_names(&mut self, names: impl IntoIterator<Item = PluginName>) -> bool {
        let before = self.names.len();
        for name in names {
            match self.names.iter_mut().find(|known| known.id == name.id) {
                // A rename in an update shows from now on.
                Some(known) => known.name = name.name,
                None => self.names.push(name),
            }
        }
        self.names.len() != before
    }

    fn index(&self, plugin: &str) -> Option<usize> {
        self.names.iter().position(|name| name.id == plugin)
    }

    /// Says which plugins are off where the person is now (`scopes.rs`): what
    /// they draw is kept and doesn't show until the person is somewhere they
    /// run. True when that changed, which counts as a change of every slot.
    pub fn set_off_here(&mut self, plugins: &[&str]) -> bool {
        let mut off: Vec<usize> = plugins
            .iter()
            .filter_map(|plugin| self.index(plugin))
            .collect();
        off.sort_unstable();
        if off == self.off_here {
            return false;
        }
        self.off_here = off;
        for slot in Slot::ALL {
            self.changes[slot as usize] += 1;
        }
        self.hidden_changed = true;
        true
    }

    /// Whether a plugin is off where the person is now.
    pub fn is_off_here(&self, plugin: &str) -> bool {
        self.index(plugin)
            .is_some_and(|plugin| self.off_here.contains(&plugin))
    }

    /// Whether what a plugin draws in a slot shows where the person is: its
    /// settings page shows wherever they are.
    fn shows(&self, plugin: usize, slot: Slot) -> bool {
        slot == Slot::SettingsPage || !self.off_here.contains(&plugin)
    }

    /// Shows a plugin's tree in a slot, in place of its last one there.
    /// False when nothing changed: the same tree, or a plugin not enabled.
    /// A slot of buttons keeps only its buttons (a menu's, its toggles too).
    pub fn set(&mut self, plugin: &str, slot: Slot, mut tree: Tree) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        if slot.buttons_only() {
            let mut kept = 0;
            for row in &mut tree.rows {
                row.cells.retain(|cell| {
                    // A menu's rows may be toggles too: a row with a
                    // checkbox, as Yapfast's own menus have.
                    let button = cell.kind == super::ui::Kind::Button
                        || (matches!(slot, Slot::MenuMessage | Slot::MenuUser)
                            && cell.kind == super::ui::Kind::Toggle);
                    kept += usize::from(button);
                    button && kept <= slot.buttons_each()
                });
            }
            tree.rows.retain(|row| !row.cells.is_empty());
        }
        let place = self.drawn.iter().position(|drawn| {
            drawn.plugin == plugin
                && drawn.slot == slot
                && (!slot.keyed() || drawn.tree.subject == tree.subject)
        });
        match place {
            Some(place) if *self.drawn[place].tree == tree => return false,
            Some(place) => self.drawn[place].tree = Arc::new(tree),
            None => {
                self.drawn.push(Drawn {
                    plugin,
                    slot,
                    tree: Arc::new(tree),
                });
                // A plugin keeps the people it drew for last (its last
                // toasts); the one with no person, its drawing for everyone
                // else, always stays.
                if slot.keyed() {
                    let mine = |drawn: &Drawn| {
                        drawn.plugin == plugin && drawn.slot == slot && drawn.tree.subject.is_some()
                    };
                    if self.drawn.iter().filter(|drawn| mine(drawn)).count() > slot.most_keyed()
                        && let Some(oldest) = self.drawn.iter().position(mine)
                    {
                        self.drawn.remove(oldest);
                    }
                }
            }
        }
        self.changes[slot as usize] += 1;
        true
    }

    /// [`Self::clear`], or for a profile slot one person's drawing alone (in
    /// the toast slot, one toast).
    pub fn clear_for(&mut self, plugin: &str, slot: Slot, subject: Option<&str>) -> bool {
        let Some(subject) = subject.filter(|_| slot.keyed()) else {
            return self.clear(plugin, slot);
        };
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let before = self.drawn.len();
        self.drawn.retain(|drawn| {
            !(drawn.plugin == plugin
                && drawn.slot == slot
                && drawn.tree.subject.as_deref() == Some(subject))
        });
        let cleared = self.drawn.len() != before;
        if cleared {
            self.changes[slot as usize] += 1;
        }
        cleared
    }

    /// What plugins draw on one person's profile in a profile slot: each
    /// plugin's drawing for them, else its drawing with no person, in the order
    /// the plugins first drew there, as many as the slot shows.
    pub fn drawn_for<'a>(&'a self, slot: Slot, person: &str) -> Vec<&'a Drawn> {
        let mut plugins: Vec<usize> = Vec::new();
        for drawn in self.drawn.iter().filter(|drawn| drawn.slot == slot) {
            if !plugins.contains(&drawn.plugin) && self.shows(drawn.plugin, slot) {
                plugins.push(drawn.plugin);
            }
        }
        plugins
            .into_iter()
            .filter_map(|plugin| {
                let theirs = self
                    .drawn
                    .iter()
                    .filter(|drawn| drawn.plugin == plugin && drawn.slot == slot);
                theirs
                    .clone()
                    .find(|drawn| drawn.tree.subject.as_deref() == Some(person))
                    .or_else(|| theirs.clone().find(|drawn| drawn.tree.subject.is_none()))
            })
            .take(slot.most_plugins())
            .collect()
    }

    /// Takes a plugin's tree out of a slot; false when it had none there.
    pub fn clear(&mut self, plugin: &str, slot: Slot) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let before = self.drawn.len();
        self.drawn
            .retain(|drawn| !(drawn.plugin == plugin && drawn.slot == slot));
        let cleared = self.drawn.len() != before;
        if cleared {
            self.changes[slot as usize] += 1;
        }
        cleared
    }

    /// What plugins draw in a slot, in the order they first drew there, as
    /// many as it shows at once ([`Slot::most_plugins`]).
    pub fn drawn(&self, slot: Slot) -> impl Iterator<Item = &Drawn> {
        self.drawn
            .iter()
            .filter(move |drawn| drawn.slot == slot && self.shows(drawn.plugin, slot))
            .take(slot.most_plugins())
    }

    /// One plugin's tree in a slot, shown or waiting.
    pub fn drawn_by(&self, plugin: &str, slot: Slot) -> Option<&Drawn> {
        let plugin = self.index(plugin)?;
        self.drawn
            .iter()
            .find(|drawn| drawn.plugin == plugin && drawn.slot == slot)
    }

    /// Everything plugins draw in slots, shown or waiting, for the slot
    /// inspector.
    pub fn all_drawn(&self) -> &[Drawn] {
        &self.drawn
    }

    /// Whether any plugin draws in `slot`: what a surface asks before it
    /// builds anything for plugins, so a window without them pays one test.
    pub fn any(&self, slot: Slot) -> bool {
        self.drawn
            .iter()
            .any(|drawn| drawn.slot == slot && self.shows(drawn.plugin, slot))
    }

    /// The slot a plugin's named part is drawn in, by its id
    /// (`<plugin-id>/<name>`), or `None` while no tree of that name is shown:
    /// how the application knows which of a plugin's parts is on screen.
    pub fn part(&self, id: &str) -> Option<Slot> {
        let named = |tree: &Tree| tree.part.as_deref() == Some(id);
        self.drawn
            .iter()
            .find(|drawn| named(&drawn.tree))
            .map(|drawn| drawn.slot)
            .or_else(|| {
                self.decorations
                    .iter()
                    .any(|kept| kept.tree.as_deref().is_some_and(named))
                    .then_some(Slot::Message)
            })
    }

    /// Takes away everything one plugin drew: its trees in every slot, and
    /// what it drew under messages, which is what disabling, suspending or
    /// uninstalling it does. False when it drew nothing.
    ///
    /// An instance evicted for being idle keeps its trees: it is still enabled,
    /// and the next time it runs it draws them again or doesn't.
    pub fn forget(&mut self, plugin: &str) -> bool {
        let Some(index) = self.index(plugin) else {
            return false;
        };
        let mut changed = false;
        for slot in Slot::ALL {
            let before = self.drawn.len();
            self.drawn
                .retain(|drawn| !(drawn.plugin == index && drawn.slot == slot));
            if self.drawn.len() != before {
                self.changes[slot as usize] += 1;
                changed = true;
            }
        }
        // Its marks on places are its own, as a slot's tree is.
        changed |= self.places.clear(index, None, None);
        changed |= self.prefs.forget(index);
        // What it marked in the channel list is its own, as a slot's tree is,
        // so it goes with the plugin and not with a change of where it runs.
        changed |= self.clear_rows(plugin, None);
        self.forget_decorations(plugin) || changed
    }

    /// Takes away what a plugin drew under messages and the badges it gave
    /// people, and keeps the trees it drew in slots: what changing where it
    /// runs does, since the rows are asked about again and its slots are its
    /// own to draw.
    pub fn forget_decorations(&mut self, plugin: &str) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let mut changed = false;
        let kept: VecDeque<Decoration> = self
            .decorations
            .iter()
            .filter(|kept| kept.plugin != plugin)
            .cloned()
            .collect();
        if kept.len() != self.decorations.len() {
            let gone: Vec<String> = self
                .decorations
                .iter()
                .filter(|kept| kept.plugin == plugin)
                .map(|kept| kept.message.clone())
                .collect();
            self.decorations = kept;
            // What it hid goes with it: a row it alone hid comes back, and a
            // row another plugin still filters keeps what that one asked.
            for message in &gone {
                self.note_hidden(message);
            }
            self.decorated.extend(gone);
            self.changes[Slot::Message as usize] += 1;
            changed = true;
        }
        let before = self.badges.len();
        if self.badges.iter().any(|kept| kept.plugin == plugin) {
            let gone: Vec<String> = self
                .badges
                .iter()
                .filter(|kept| kept.plugin == plugin)
                .map(|kept| kept.member.clone())
                .collect();
            self.badges.retain(|kept| kept.plugin != plugin);
            self.badged.extend(gone);
            self.changes[Slot::ProfileBadges as usize] += 1;
            changed = true;
        }
        debug_assert!(before >= self.badges.len());
        changed
    }
    /// Takes everything away, which is what an install, an uninstall or a roll
    /// back does: the instances that drew it are gone, and what is drawn next
    /// comes from the code the store holds now.
    pub fn clear_all(&mut self) -> bool {
        let drawn = !self.drawn.is_empty();
        let decorated = !self.decorations.is_empty();
        let badged = !self.badges.is_empty();
        let placed = self.places.clear_all() | self.prefs.clear_all();
        if !drawn && !decorated && !badged && self.rows.is_empty() {
            return placed;
        }
        self.drawn.clear();
        self.rows.clear();
        self.row_count = 0;
        if !self.hidden.is_empty() {
            self.hidden.clear();
            self.hidden_changed = true;
        }
        self.badged
            .extend(self.badges.drain(..).map(|gone| gone.member));
        self.decorated
            .extend(self.decorations.drain(..).map(|gone| gone.message));
        for slot in Slot::ALL {
            self.changes[slot as usize] += 1;
        }
        true
    }

    /// How many times a slot changed, for the UI to tell whether to show it
    /// again.
    pub fn changes(&self, slot: Slot) -> u64 {
        self.changes[slot as usize]
    }

    /// Draws a plugin's tree under a message, or takes it away; false when
    /// nothing changed.
    pub fn decorate(
        &mut self,
        plugin: &str,
        message: &str,
        tree: Option<Tree>,
        hide: Hidden,
    ) -> bool {
        self.decorate_with(plugin, message, tree, hide, Inline::default())
    }

    /// [`Self::decorate`], with a line under the text and styles over its
    /// words as well.
    pub fn decorate_with(
        &mut self,
        plugin: &str,
        message: &str,
        tree: Option<Tree>,
        hide: Hidden,
        inline: Inline,
    ) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let place = self
            .decorations
            .iter()
            .position(|kept| kept.plugin == plugin && kept.message == message);
        let old = place.and_then(|place| self.decorations.remove(place));
        let tree = tree.map(Arc::new);
        // Nothing to draw and nothing hidden is not an entry: a plugin that
        // answered nothing leaves the row as it was.
        if tree.is_none() && hide.none() && inline.is_empty() {
            if old.is_none() {
                return false;
            }
        } else {
            let unchanged = old.as_ref().is_some_and(|old| {
                old.hide == hide.row
                    && old.hide_media == hide.media
                    && old.blur_media == hide.blur
                    && old.hide_embeds == hide.embeds
                    && old.collapse == hide.collapse
                    && old.tree == tree
                    && *old.inline == inline
            });
            let (tree, inline) = match old.filter(|_| unchanged) {
                Some(old) => (old.tree, old.inline),
                None => (tree, Arc::new(inline)),
            };
            self.decorations.push_back(Decoration {
                message: message.to_owned(),
                plugin,
                tree,
                hide: hide.row,
                hide_media: hide.media,
                blur_media: hide.blur,
                hide_embeds: hide.embeds,
                collapse: hide.collapse,
                inline,
            });
            if self.decorations.len() > DECORATIONS {
                // The least recent one goes, and what it hid with it: the row
                // it filters is one the timeline draws again.
                if let Some(gone) = self.decorations.pop_front() {
                    self.note_hidden(&gone.message);
                    self.decorated.push(gone.message);
                }
            }
            if unchanged {
                return false;
            }
        }
        // The row's share of what's hidden is summed again from the kept
        // decorations, so the timeline's lookup for it stays one map read.
        self.note_hidden(message);
        self.decorated.push(message.to_owned());
        self.changes[Slot::Message as usize] += 1;
        true
    }

    /// Takes away what plugins answered about one message, which is what an
    /// edit does: the decoration was made for the message's old text, so it
    /// goes and the row is drawn plain until the plugins are asked again. The
    /// message is reported as changed, so the UI draws its row again; asking
    /// again is the caller's, which is what makes a decoration follow an edit
    /// while the row stays on screen.
    pub fn forget_message(&mut self, message: &str) -> bool {
        let before = self.decorations.len();
        self.decorations.retain(|kept| kept.message != message);
        if self.decorations.len() == before {
            return false;
        }
        // What they hid goes with what they drew: the message is another one
        // now, and the row it filtered is drawn as it is until it's answered
        // for again.
        self.note_hidden(message);
        self.decorated.push(message.to_owned());
        self.changes[Slot::Message as usize] += 1;
        true
    }

    /// Every decoration kept, of every message: what the window reads a
    /// card's pictures from.
    pub fn all_decorations(&self) -> impl Iterator<Item = &Decoration> {
        self.decorations.iter()
    }

    /// Every picture on Discord's own CDN that plugins draw (an avatar or an
    /// icon in a cell, in a place's mark, on a tab, on a reaction chip): the
    /// window fetches them through the core's picture store, and the store
    /// keeps them while a drawing names them, as it keeps the avatars on screen.
    pub fn discord_pictures(&self) -> Vec<String> {
        let drawn = self.drawn.iter().map(|drawn| drawn.tree.as_ref());
        let decorated = self
            .decorations
            .iter()
            .filter_map(|decoration| decoration.tree.as_deref());
        drawn
            .chain(decorated)
            .flat_map(|tree| tree.cells().into_iter().flat_map(super::ui::Cell::pictures))
            .chain(self.surface_pictures().map(|(_, src)| src))
            .chain(self.place_pictures())
            // A badge's pictures (Discord's profile badges beside a name): left
            // out, nothing asked the store for them and they never came, or
            // they came for a profile card and went when it closed.
            .chain(self.badge_pictures().map(|(_, src)| src))
            .filter_map(|src| match super::ui::source(src) {
                Some(source @ super::ui::Source::Web { url, .. }) if source.discord_cdn() => {
                    Some(url.to_owned())
                }
                _ => None,
            })
            .chain(self.reaction_pictures())
            .collect()
    }

    /// The pictures plugins put on messages' reaction chips, for the window to
    /// fetch with the avatars on screen.
    pub fn reaction_pictures(&self) -> impl Iterator<Item = String> + '_ {
        self.decorations
            .iter()
            .flat_map(|kept| kept.inline.reactions.iter())
            .flat_map(yapfast_plugin_api::message::ReactionChip::addresses)
    }

    /// What plugins draw under a message, in the order of the plugins (their
    /// place in the names), not of their last answers: a plugin answering
    /// again moves its decoration to the back of the kept list, and the row
    /// must not draw its plugins' badges in a new order each time one does.
    pub fn decorations<'a>(&'a self, message: &'a str) -> impl Iterator<Item = &'a Decoration> {
        let mut theirs: Vec<&Decoration> = self
            .decorations
            .iter()
            .filter(move |kept| kept.message == message && !self.off_here.contains(&kept.plugin))
            .collect();
        theirs.sort_by_key(|kept| kept.plugin);
        theirs.into_iter()
    }

    /// What is hidden for one message, across every plugin that asked: a row
    /// any of them hides is hidden, and so is one's media. The timeline asks
    /// this for each message it shows, so it is one lookup in the map kept
    /// beside the decorations, and a row nobody filtered costs that and
    /// nothing else.
    pub fn hidden(&self, message: &str) -> Hidden {
        self.hidden.get(message).copied().unwrap_or_default()
    }

    /// The words on the cover a plugin puts over a message's pictures, when
    /// it gave some.
    pub fn cover_words(&self, message: &str) -> Option<&str> {
        self.decorations
            .iter()
            .filter(|kept| kept.message == message && kept.blur_media)
            .map(|kept| kept.inline.cover.as_str())
            .find(|words| !words.is_empty())
    }

    /// The person showed a message a plugin hid behind a placeholder
    /// (Show Message): it draws as a message again.
    pub fn reveal(&mut self, message: &str) {
        if self.revealed.len() >= 512 {
            self.revealed.clear();
        }
        self.revealed.insert(message.to_owned());
        self.note_hidden(message);
    }

    /// Whether any plugin hides a row: while none does, the timeline builds
    /// its rows as they are and copies nothing.
    pub fn hides_rows(&self) -> bool {
        self.hidden.values().any(|hidden| hidden.row)
    }

    /// Whether what plugins hide changed since the timeline built its rows,
    /// which is what builds them again; see [`Slots::take_hidden_changed`].
    pub fn hidden_changed(&self) -> bool {
        self.hidden_changed
    }

    /// Whether what plugins hide changed since this was last called, which is
    /// what builds the timeline's rows again: a row that's hidden goes, and one
    /// whose pictures were hidden keeps them until it's built again.
    pub fn take_hidden_changed(&mut self) -> bool {
        std::mem::take(&mut self.hidden_changed)
    }

    /// Sums what the decorations kept for one message hide, after one of them
    /// changed or went. The map the timeline asks of is kept in step here and
    /// not rebuilt per row, and a call that leaves it as it was costs one
    /// comparison and says nothing changed.
    fn note_hidden(&mut self, message: &str) {
        let mut hidden = Hidden::default();
        let (mut hiding, mut collapsing) = (0, 0);
        for kept in self
            .decorations
            .iter()
            .filter(|kept| kept.message == message)
        {
            hidden.row |= kept.hide;
            hidden.media |= kept.hide_media;
            hidden.blur |= kept.blur_media;
            hidden.embeds |= kept.hide_embeds;
            if kept.hide {
                hiding += 1;
                collapsing += usize::from(kept.collapse);
            }
        }
        // A placeholder only when every plugin that hides the row asked for
        // one; a row the person showed is the row again.
        hidden.collapse = hidden.row && hiding == collapsing;
        if hidden.collapse && self.revealed.contains(message) {
            hidden.row = false;
            hidden.collapse = false;
        }
        let was = self.hidden.get(message).copied().unwrap_or_default();
        if hidden == was {
            return;
        }
        if hidden.none() {
            self.hidden.remove(message);
        } else {
            match self.hidden.get_mut(message) {
                Some(kept) => *kept = hidden,
                // The id is written down once, when an answer first hides
                // something, and read for each row the timeline shows.
                None => {
                    self.hidden.insert(message.to_owned(), hidden);
                }
            }
        }
        self.hidden_changed = true;
    }

    /// The messages whose decorations changed since this was last called.
    pub fn take_decorated(&mut self) -> Vec<String> {
        std::mem::take(&mut self.decorated)
    }

    /// Sets, changes or takes away a plugin's badge for one person; false when
    /// nothing changed. A person keeps at most [`BADGES_PER_MEMBER`] badges, and
    /// an answer beyond that is dropped.
    ///
    /// An answer of none is kept too: the person was asked, so scrolling back
    /// to them asks nothing again.
    pub fn badge(&mut self, plugin: &str, member: &str, badge: Option<Badge>) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let place = self
            .badges
            .iter()
            .position(|kept| kept.plugin == plugin && kept.member == member);
        let old = place.and_then(|place| self.badges.remove(place));
        if badge.is_some()
            && old.as_ref().is_none_or(|old| old.badge.is_none())
            && self
                .badges
                .iter()
                .filter(|kept| kept.member == member && kept.badge.is_some())
                .count()
                >= BADGES_PER_MEMBER
        {
            // The row keeps the badges it had: a person's name has room for a
            // few, and the plugin's answer is the one that came last.
            if let Some(old) = old {
                self.badges.push_back(old);
            }
            return false;
        }
        let was = old.as_ref().and_then(|old| old.badge.clone());
        self.badges.push_back(Badged {
            member: member.to_owned(),
            plugin,
            badge: badge.clone(),
            stale: false,
        });
        while self.badges.len() > BADGES {
            if let Some(gone) = self.badges.pop_front() {
                self.badged.push(gone.member);
            }
        }
        if was == badge {
            return false;
        }
        self.badged.push(member.to_owned());
        self.changes[Slot::ProfileBadges as usize] += 1;
        true
    }

    /// What plugins badge a person with, in the order of the plugins (as
    /// [`Self::decorations`]: an answer again doesn't reorder the row), each
    /// with its plugin's name for the row's screen reader.
    pub fn badges<'a>(
        &'a self,
        member: &'a str,
    ) -> impl Iterator<Item = (&'a PluginName, &'a Badge)> {
        let mut theirs: Vec<&Badged> = self
            .badges
            .iter()
            .filter(move |kept| kept.member == member && !self.off_here.contains(&kept.plugin))
            .collect();
        theirs.sort_by_key(|kept| kept.plugin);
        theirs
            .into_iter()
            .filter_map(|kept| Some((self.names.get(kept.plugin)?, kept.badge.as_ref()?)))
    }

    /// How many plugins have answered for a person, badged or not: a member the
    /// member list shows asks each of the rest again.
    pub fn members_asked(&self, member: &str) -> usize {
        self.badges
            .iter()
            .filter(|kept| kept.member == member && !kept.stale)
            .count()
    }

    /// Marks what one plugin said about every person as to be asked again
    /// (`ui.redecorate_members`), keeping it drawn until the new answer
    /// replaces it; false when it had said nothing.
    pub fn rebadge(&mut self, plugin: &str) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let mut any = false;
        for kept in self.badges.iter_mut().filter(|kept| kept.plugin == plugin) {
            kept.stale = true;
            any = true;
        }
        any
    }

    /// The people whose badges changed since this was last called.
    pub fn take_badged(&mut self) -> Vec<String> {
        std::mem::take(&mut self.badged)
    }

    /// Marks every badge as to be asked again, keeping each drawn until its
    /// plugin answers again: what a new snapshot of the same member list does
    /// (someone's roles or name may have changed). Forgetting them there drew
    /// every row of the list without its badges for the frames the plugins
    /// took to answer. False when none is kept.
    pub fn members_refreshed(&mut self) -> bool {
        for kept in &mut self.badges {
            kept.stale = true;
        }
        !self.badges.is_empty()
    }

    /// Forgets every badge, which is what another room's member list does:
    /// other people, or the same people in another server, so what a plugin
    /// said about them may not hold there.
    pub fn members_changed(&mut self) -> bool {
        if self.badges.is_empty() {
            return false;
        }
        self.badges.clear();
        true
    }

    /// What plugins put on a place, in the order they first marked it, each
    /// with its plugin's name; a plugin turned off here marks nothing.
    pub fn place_marks<'a>(
        &'a self,
        kind: crate::places::PlaceKind,
        id: &str,
    ) -> impl Iterator<Item = (&'a PluginName, &'a crate::places::PlaceMark)> {
        self.places
            .marks(kind, id)
            .filter(|(plugin, _)| !self.off_here.contains(plugin))
            .filter_map(|(plugin, mark)| Some((self.names.get(plugin)?, mark)))
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// Whether any plugin marked a place of this list: a list nobody marks
    /// pays one test.
    pub fn marks_places(&self, kind: crate::places::PlaceKind) -> bool {
        self.places.any(kind)
    }

    /// The pictures plugins put on places, for the window to fetch.
    pub fn place_pictures(&self) -> impl Iterator<Item = &str> {
        self.places.pictures()
    }

    /// The pictures from the web a plugin's tab strip and column show, with
    /// the plugin's name, for the window to fetch as it fetches a cell's.
    pub fn surface_pictures(&self) -> impl Iterator<Item = (&PluginName, &str)> {
        let tabs = self.tabs().into_iter().flat_map(|(plugin, strip)| {
            strip
                .tabs
                .iter()
                .chain(strip.bookmarks.iter())
                .filter_map(move |tab| Some((plugin, tab.icon.as_deref()?)))
        });
        let column = self.column().into_iter().flat_map(|(plugin, column)| {
            column
                .entries
                .iter()
                .filter_map(move |entry| Some((plugin, entry.icon.as_deref()?)))
        });
        tabs.chain(column)
            .filter(|(_, icon)| icon.starts_with("https://"))
    }

    /// The pictures plugins' badges carry, with the plugin's name, for the
    /// window to fetch as it fetches a cell's: the author line's, the member
    /// list's and the rows'.
    pub fn badge_pictures(&self) -> impl Iterator<Item = (&PluginName, &str)> {
        let author = self.decorations.iter().flat_map(move |kept| {
            kept.inline
                .author
                .iter()
                .flat_map(|badge| badge.images.iter())
                .filter_map(move |picture| {
                    Some((self.names.get(kept.plugin)?, picture.src.as_str()))
                })
        });
        let member = self.badges.iter().flat_map(move |kept| {
            kept.badge
                .iter()
                .flat_map(Badge::all)
                .flat_map(|badge| badge.images.iter())
                .filter_map(move |picture| {
                    Some((self.names.get(kept.plugin)?, picture.src.as_str()))
                })
        });
        let rows = self.rows.values().flatten().flat_map(move |kept| {
            kept.mark
                .badges
                .iter()
                .flat_map(Badge::all)
                .flat_map(|badge| badge.images.iter())
                .filter_map(move |picture| {
                    Some((self.names.get(kept.plugin)?, picture.src.as_str()))
                })
        });
        author.chain(member).chain(rows)
    }

    /// How many times the places' marks changed.
    pub fn place_changes(&self) -> u64 {
        self.places.changes()
    }

    /// The picker's options plugins asked for, the first to ask winning.
    pub fn picker_options(&self) -> crate::prefs::PickerOptions {
        self.prefs.picker(&self.off_here)
    }

    /// The picture viewer's and the players' options plugins asked for.
    pub fn media_options(&self) -> crate::prefs::MediaOptions {
        self.prefs.media(&self.off_here)
    }

    /// How links open, as plugins asked (`ui.link_options`).
    pub fn link_options(&self) -> crate::prefs::LinkOptions {
        self.prefs.links(&self.off_here)
    }

    /// What running plugins say of streamer mode (`privacy.request`), by
    /// their names.
    pub fn privacy_asks(&self) -> crate::prefs::PrivacyAsks {
        let mut asks = crate::prefs::PrivacyAsks::default();
        for (plugin, ask) in self.prefs.privacy(&self.off_here) {
            let name = self
                .names
                .get(plugin)
                .map_or_else(String::new, |name| name.name.clone());
            let said = (name, ask.reason);
            if ask.on {
                asks.on.push(said);
            } else {
                asks.off.push(said);
            }
        }
        asks
    }

    /// Discord's Spotify rules as the plugins change them
    /// (`spotify.set_overrides`).
    pub fn spotify_overrides(&self) -> crate::prefs::SpotifyOverrides {
        self.prefs.spotify()
    }

    /// How the account goes idle, as a plugin asked (`presence.idle_options`).
    pub fn idle_options(&self) -> Option<crate::prefs::IdleOptions> {
        self.prefs.idle(&self.off_here)
    }

    /// The parts of the window plugins hide while they run
    /// (`ui.hide_parts`), each with its plugin's id.
    pub fn hidden_parts(&self) -> Vec<(crate::ui::Part, String)> {
        self.prefs
            .hidden_parts(&self.off_here)
            .into_iter()
            .filter_map(|(part, plugin)| self.names.get(plugin).map(|name| (part, name.id.clone())))
            .collect()
    }

    /// The tab strip over the conversation, with the id of the plugin whose
    /// it is; none when no plugin set one (or the one that did is off here).
    pub fn tabs(&self) -> Option<(&PluginName, &crate::prefs::TabStrip)> {
        let (plugin, tabs) = self.prefs.tabs(&self.off_here)?;
        Some((self.names.get(plugin)?, tabs))
    }

    /// How a pane folds (`ui.fold_panes`), the first plugin to fold it
    /// winning.
    pub fn fold(&self, pane: crate::prefs::FoldPane) -> Option<(&PluginName, &crate::prefs::Fold)> {
        let (plugin, fold) = self.prefs.fold(pane, &self.off_here)?;
        Some((self.names.get(plugin)?, fold))
    }

    /// Whether a plugin puts a dot by the room in split view
    /// (`ui.mark_beside`).
    pub fn beside_dot(&self) -> bool {
        self.prefs.beside_dot(&self.off_here)
    }

    /// Where plugins asked typing to go (`ui.focus_beside`), for the window
    /// to take once.
    pub fn take_focus_acts(&mut self) -> Vec<String> {
        self.prefs.take_focus_acts()
    }

    /// The panes plugins asked to pin or unpin (`ui.pin_pane`), for the
    /// window to take once.
    pub fn take_pin_acts(&mut self) -> Vec<(crate::prefs::FoldPane, bool)> {
        self.prefs.take_pin_acts()
    }

    /// The column by the rail, with the plugin whose it is.
    pub fn column(&self) -> Option<(&PluginName, &crate::prefs::SideColumn)> {
        let (plugin, column) = self.prefs.column(&self.off_here)?;
        Some((self.names.get(plugin)?, column))
    }

    /// The colours plugins lay over the theme while they run
    /// (`ui.set_colors`): token, colour and the plugin's id.
    pub fn colours(&self) -> Vec<(&'static str, u32, String)> {
        self.prefs
            .colours(&self.off_here)
            .into_iter()
            .filter_map(|(token, colour, plugin)| {
                self.names
                    .get(plugin)
                    .map(|name| (token, colour, name.id.clone()))
            })
            .collect()
    }

    /// Whose cameras plugins keep from showing in the call
    /// (`voice.hide_video`).
    pub fn hidden_video(&self) -> crate::prefs::HiddenVideo {
        self.prefs.hidden_video(&self.off_here)
    }

    /// The patterns plugins give message times in (`ui.time_options`).
    pub fn time_options(&self) -> Option<crate::prefs::TimeOptions> {
        self.prefs.time(&self.off_here)
    }

    /// The `:` suggestions plugins offer, each with its plugin's name.
    pub fn plugin_suggestions(
        &self,
    ) -> impl Iterator<Item = (&PluginName, &crate::prefs::Suggestion)> {
        self.prefs
            .suggestions(&self.off_here)
            .filter_map(|(plugin, suggestion)| Some((self.names.get(plugin)?, suggestion)))
    }

    /// The spoilers plugins asked to show (`messages.reveal_spoilers`), by
    /// room and message, which the window takes once.
    pub fn take_reveals(&mut self) -> Vec<(String, Option<String>)> {
        self.prefs.take_reveals()
    }

    /// The folders plugins asked the rail to open or close (`ui.open_folder`),
    /// for the window to take once.
    pub fn take_folder_acts(&mut self) -> Vec<(String, bool)> {
        self.prefs.take_folder_acts()
    }

    /// How many times what plugins ask of Yapfast's surfaces changed.
    pub fn pref_changes(&self) -> u64 {
        self.prefs.changes()
    }

    fn mark_place(
        &mut self,
        plugin: &str,
        kind: crate::places::PlaceKind,
        id: &str,
        mark: Option<crate::places::PlaceMark>,
    ) -> bool {
        self.index(plugin)
            .is_some_and(|plugin| self.places.mark(plugin, kind, id, mark))
    }

    fn clear_places(
        &mut self,
        plugin: &str,
        kind: Option<crate::places::PlaceKind>,
        id: Option<&str>,
    ) -> bool {
        self.index(plugin)
            .is_some_and(|plugin| self.places.clear(plugin, kind, id))
    }

    /// Puts a plugin's mark on a row of the channel list, or on someone's row
    /// under a voice channel, in place of its last one there; `None`, or a
    /// mark of nothing, takes it away. False when nothing changed, or when the
    /// list holds [`ROW_MARKS`] marks already and this is a new one.
    pub fn mark_row(
        &mut self,
        plugin: &str,
        room: &str,
        person: Option<&str>,
        mark: Option<RowMark>,
    ) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let mark = mark.filter(|mark| !mark.is_empty());
        let marks = self.rows.entry(room.to_owned()).or_default();
        let place = marks
            .iter()
            .position(|kept| kept.plugin == plugin && kept.person.as_deref() == person);
        let changed = match (place, mark) {
            (Some(place), Some(mark)) if marks[place].mark == mark => false,
            (Some(place), Some(mark)) => {
                marks[place].mark = mark;
                true
            }
            (Some(place), None) => {
                marks.remove(place);
                self.row_count -= 1;
                true
            }
            (None, Some(mark)) if self.row_count < ROW_MARKS => {
                marks.push(Marked {
                    plugin,
                    person: person.map(str::to_owned),
                    mark,
                });
                self.row_count += 1;
                true
            }
            (None, _) => false,
        };
        if self.rows.get(room).is_some_and(Vec::is_empty) {
            self.rows.remove(room);
        }
        if changed {
            self.changes[Slot::ChannelRows as usize] += 1;
        }
        changed
    }

    /// Takes away what a plugin marked on one room's row and the people under
    /// it, or on every row with `None`; false when it had marked none.
    pub fn clear_rows(&mut self, plugin: &str, room: Option<&str>) -> bool {
        let Some(plugin) = self.index(plugin) else {
            return false;
        };
        let before = self.row_count;
        for (id, marks) in &mut self.rows {
            if room.is_none_or(|room| room == id) {
                let had = marks.len();
                marks.retain(|kept| kept.plugin != plugin);
                self.row_count -= had - marks.len();
            }
        }
        self.rows.retain(|_, marks| !marks.is_empty());
        if self.row_count == before {
            return false;
        }
        self.changes[Slot::ChannelRows as usize] += 1;
        true
    }

    /// What plugins put on a room's row (`person` none) or on someone's row
    /// under it, in the order they first marked it, each with its plugin's
    /// name; a plugin turned off here marks nothing.
    pub fn row_marks<'a>(
        &'a self,
        room: &str,
        person: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a PluginName, &'a RowMark)> {
        self.rows
            .get(room)
            .into_iter()
            .flatten()
            .filter(move |kept| {
                kept.person.as_deref() == person && !self.off_here.contains(&kept.plugin)
            })
            .filter_map(|kept| Some((self.names.get(kept.plugin)?, &kept.mark)))
    }

    /// Whether a plugin keeps a room's row, or someone's row under it, out of
    /// the channel list.
    pub fn row_hidden(&self, room: &str, person: Option<&str>) -> bool {
        self.row_marks(room, person).any(|(_, mark)| mark.hidden)
    }

    /// Where a plugin sorts a room's row, the first plugin's that orders it.
    pub fn row_order(&self, room: &str) -> Option<i32> {
        self.row_marks(room, None).find_map(|(_, mark)| mark.order)
    }

    /// The name a plugin shows for a room's or a category's row, the first
    /// plugin's that renames it.
    pub fn row_name(&self, room: &str) -> Option<&str> {
        self.row_marks(room, None)
            .find_map(|(_, mark)| mark.name.as_deref())
    }

    /// The words a plugin puts under a DM's name, the first plugin's.
    pub fn row_line(&self, room: &str) -> Option<&str> {
        self.row_marks(room, None)
            .find_map(|(_, mark)| mark.line.as_deref())
    }

    /// The colour a plugin draws a row's or a category's name in, the first
    /// plugin's that colours it.
    pub fn row_colour(&self, room: &str) -> Option<u32> {
        self.row_marks(room, None).find_map(|(_, mark)| mark.colour)
    }

    /// Whether a plugin draws a room's row as a muted channel's.
    pub fn row_muted(&self, room: &str) -> bool {
        self.row_marks(room, None).any(|(_, mark)| mark.muted)
    }

    /// The heading a plugin groups a DM's row under, the first plugin's.
    pub fn row_section(&self, room: &str) -> Option<&str> {
        self.row_marks(room, None)
            .find_map(|(_, mark)| mark.section.as_deref())
    }

    /// The colour a plugin draws the heading of `section` in, the first
    /// mark naming one.
    pub fn section_colour(&self, section: &str) -> Option<u32> {
        self.rows.values().flatten().find_map(|kept| {
            (kept.mark.section.as_deref() == Some(section) && !self.off_here.contains(&kept.plugin))
                .then_some(kept.mark.section_colour)
                .flatten()
        })
    }

    /// Whether any plugin groups DMs under headings of its own.
    pub fn sections_rows(&self) -> bool {
        self.rows
            .values()
            .flatten()
            .any(|kept| kept.mark.section.is_some() && !self.off_here.contains(&kept.plugin))
    }

    /// Whether any plugin marked any row: a list nobody marks pays one test.
    pub fn marks_rows(&self) -> bool {
        self.row_count > 0
    }

    pub fn apply(&mut self, output: Output) -> bool {
        match output {
            Output::SetSlot { plugin, slot, tree } => self.set(&plugin, slot, tree),
            Output::ClearSlot {
                plugin,
                slot,
                subject,
            } => self.clear_for(&plugin, slot, subject.as_deref()),
            Output::Decorate {
                plugin,
                message,
                tree,
                hide,
                inline,
            } => self.decorate_with(&plugin, &message, tree, hide, inline),
            Output::MemberBadge {
                plugin,
                member,
                badge,
            } => self.badge(&plugin, &member, badge),
            Output::MarkPlace {
                plugin,
                kind,
                id,
                mark,
            } => self.mark_place(&plugin, kind, &id, mark),
            Output::ClearPlaces { plugin, kind, id } => {
                self.clear_places(&plugin, kind, id.as_deref())
            }
            Output::Pref { plugin, pref } => self
                .index(&plugin)
                .is_some_and(|plugin| self.prefs.set(plugin, pref)),
            Output::MarkRow {
                plugin,
                room,
                person,
                mark,
            } => self.mark_row(&plugin, &room, person.as_deref(), mark),
            Output::ClearRows { plugin, room } => self.clear_rows(&plugin, room.as_deref()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::ui::Kind, *};

    fn tree(json: &str) -> Tree {
        Tree::parse(json).unwrap()
    }

    fn slots() -> Slots {
        Slots::new(vec![
            PluginName {
                id: "a.one".into(),
                name: "One".into(),
            },
            PluginName {
                id: "a.two".into(),
                name: "Two".into(),
            },
        ])
    }

    fn row(tooltip: &str, hidden: bool) -> RowMark {
        RowMark {
            tooltip: tooltip.into(),
            hidden,
            ..RowMark::default()
        }
    }

    /// A row's marks are each plugin's own, a person's row apart from its
    /// room's; the same mark again changes nothing, an empty one takes it
    /// away, and a plugin that goes or is off here marks nothing.
    #[test]
    fn plugins_mark_rows_of_the_channel_list() {
        let mut slots = slots();
        assert!(!slots.marks_rows());
        let changes = slots.changes(Slot::ChannelRows);
        assert!(slots.mark_row("a.one", "r", None, Some(row("one", false))));
        assert!(!slots.mark_row("a.one", "r", None, Some(row("one", false))));
        assert!(slots.mark_row("a.two", "r", None, Some(row("two", true))));
        assert!(slots.mark_row("a.one", "r", Some("p"), Some(row("person", true))));
        assert!(slots.changes(Slot::ChannelRows) > changes);
        let tips: Vec<&str> = slots
            .row_marks("r", None)
            .map(|(_, mark)| mark.tooltip.as_str())
            .collect();
        assert_eq!(tips, ["one", "two"]);
        assert!(slots.row_hidden("r", None) && slots.row_hidden("r", Some("p")));
        assert!(!slots.row_hidden("r", Some("q")) && !slots.row_hidden("s", None));
        assert!(slots.set_off_here(&["a.two"]));
        assert!(!slots.row_hidden("r", None), "Two is off here");
        assert!(slots.set_off_here(&[]));
        assert!(slots.mark_row("a.two", "r", None, Some(RowMark::default())));
        assert!(!slots.row_hidden("r", None), "an empty mark is none");
        assert!(slots.clear_rows("a.one", Some("r")));
        assert!(!slots.marks_rows());
        assert!(!slots.clear_rows("a.one", None));
        for room in 0..ROW_MARKS {
            assert!(slots.mark_row("a.one", &room.to_string(), None, Some(row("x", false))));
        }
        assert!(
            !slots.mark_row("a.two", "past", None, Some(row("x", false))),
            "past the cap a new mark waits"
        );
        assert!(slots.forget("a.one"));
        assert!(!slots.marks_rows());
    }

    #[test]
    fn what_a_plugin_off_here_drew_waits_and_its_settings_page_still_shows() {
        let mut slots = slots();
        let words = tree(r#"{ "rows": [{ "cells": [{ "text": "Hello" }] }] }"#);
        assert!(slots.set("a.one", Slot::Banner, words.clone()));
        assert!(slots.set("a.one", Slot::SettingsPage, words.clone()));
        assert!(slots.set("a.two", Slot::Banner, words));
        assert!(slots.set_off_here(&["a.one"]));
        assert!(!slots.set_off_here(&["a.one"]), "the same again");
        assert!(slots.is_off_here("a.one") && !slots.is_off_here("a.two"));
        let banners: Vec<usize> = slots
            .drawn(Slot::Banner)
            .map(|drawn| drawn.plugin)
            .collect();
        assert_eq!(banners, vec![1], "only Two's banner shows here");
        assert!(slots.drawn(Slot::SettingsPage).next().is_some());
        assert!(slots.set_off_here(&[]));
        assert_eq!(slots.drawn(Slot::Banner).count(), 2, "kept, and back");
        // Its decorations go and its slots stay when where it runs changes.
        assert!(slots.decorate(
            "a.one",
            "d:1",
            None,
            Hidden {
                row: true,
                ..Hidden::default()
            }
        ));
        assert!(slots.hidden("d:1").row);
        assert!(slots.forget_decorations("a.one"));
        assert!(!slots.hidden("d:1").row);
        assert_eq!(slots.drawn(Slot::Banner).count(), 2);
    }

    #[test]
    fn a_named_part_is_found_where_it_is_drawn() {
        let mut slots = slots();
        let mut named = tree(r#"{ "rows": [{ "cells": [{ "text": "Hello" }] }] }"#);
        named.part = Some("a.one/now-playing".into());
        assert_eq!(slots.part("a.one/now-playing"), None);
        assert!(slots.set("a.one", Slot::Banner, named.clone()));
        assert_eq!(slots.part("a.one/now-playing"), Some(Slot::Banner));
        assert_eq!(slots.part("a.two/now-playing"), None);
        // The same tree under another name is a change, as the theme may draw it
        // differently.
        let mut renamed = named.clone();
        renamed.part = Some("a.one/digest".into());
        assert!(slots.set("a.one", Slot::Banner, renamed));
        assert_eq!(slots.part("a.one/now-playing"), None);
        assert!(slots.clear("a.one", Slot::Banner));
        assert_eq!(slots.part("a.one/digest"), None);
        named.part = Some("a.one/flag".into());
        assert!(slots.decorate("a.one", "m1", Some(named), Hidden::default()));
        assert_eq!(slots.part("a.one/flag"), Some(Slot::Message));
    }

    #[test]
    fn a_slot_counts_only_real_changes() {
        let mut slots = slots();
        let hello = tree(r#"{ "rows": [{ "cells": [{ "text": "Hello" }] }] }"#);
        assert!(slots.set("a.one", Slot::Banner, hello.clone()));
        assert!(
            !slots.set("a.one", Slot::Banner, hello.clone()),
            "the same tree"
        );
        assert!(
            !slots.set("a.gone", Slot::Banner, hello.clone()),
            "not enabled"
        );
        assert!(slots.set("a.two", Slot::Banner, hello));
        assert_eq!(slots.changes(Slot::Banner), 2);
        assert_eq!(slots.changes(Slot::Toast), 0);
        let order: Vec<usize> = slots
            .drawn(Slot::Banner)
            .map(|drawn| drawn.plugin)
            .collect();
        assert_eq!(order, [0, 1]);
        assert!(slots.clear("a.one", Slot::Banner));
        assert!(!slots.clear("a.one", Slot::Banner));
        assert_eq!(slots.changes(Slot::Banner), 3);
        assert_eq!(slots.drawn(Slot::Banner).count(), 1);
    }

    /// A plugin turned on while the window is open draws from then on, and
    /// what the others drew stays with them.
    #[test]
    fn a_plugin_added_later_draws_and_the_others_keep_theirs() {
        let mut slots = slots();
        let hello = tree(r#"{ "rows": [{ "cells": [{ "text": "Hello" }] }] }"#);
        assert!(slots.set("a.two", Slot::Banner, hello.clone()));
        assert!(
            !slots.set("a.three", Slot::Banner, hello.clone()),
            "not enabled yet"
        );
        assert!(slots.add_names([
            PluginName {
                id: "a.two".into(),
                name: "Two, renamed".into(),
            },
            PluginName {
                id: "a.three".into(),
                name: "Three".into(),
            },
        ]));
        assert_eq!(slots.names().len(), 3, "a known plugin isn't added twice");
        assert_eq!(slots.names()[1].name, "Two, renamed");
        assert!(slots.set("a.three", Slot::Banner, hello));
        let drawn: Vec<&str> = slots
            .drawn(Slot::Banner)
            .map(|drawn| slots.names()[drawn.plugin].id.as_str())
            .collect();
        assert_eq!(drawn, ["a.two", "a.three"]);
        assert!(!slots.add_names([PluginName {
            id: "a.one".into(),
            name: "One".into(),
        }]));
    }

    #[test]
    fn decorations_follow_their_message_and_the_oldest_go() {
        let mut slots = slots();
        let badge = tree(r#"{ "rows": [{ "cells": [{ "kind": "badge", "text": "Link" }] }] }"#);
        assert!(slots.decorate("a.one", "m1", Some(badge.clone()), Hidden::default()));
        assert!(
            !slots.decorate("a.one", "m1", Some(badge.clone()), Hidden::default()),
            "the same"
        );
        assert!(slots.decorate("a.two", "m1", Some(badge.clone()), Hidden::default()));
        assert_eq!(slots.decorations("m1").count(), 2);
        assert_eq!(slots.take_decorated(), ["m1", "m1"]);
        assert!(slots.take_decorated().is_empty());
        assert!(slots.decorate("a.one", "m1", None, Hidden::default()));
        assert!(!slots.decorate("a.one", "m1", None, Hidden::default()));
        assert_eq!(slots.decorations("m1").count(), 1);
        for index in 0..DECORATIONS {
            slots.decorate(
                "a.one",
                &format!("x{index}"),
                Some(badge.clone()),
                Hidden::default(),
            );
        }
        assert_eq!(slots.decorations("m1").count(), 0, "the least recent went");
        assert!(slots.take_decorated().contains(&"m1".to_owned()));
    }

    #[test]
    fn a_row_is_hidden_when_any_plugin_says_so() {
        let mut slots = slots();
        let badge = tree(r#"{ "rows": [{ "cells": [{ "kind": "badge", "text": "Link" }] }] }"#);
        assert!(slots.hidden("m1").none(), "nothing is hidden to begin with");
        assert!(!slots.hides_rows(), "and no row is hidden");
        assert!(!slots.take_hidden_changed(), "which builds nothing again");
        slots.decorate(
            "a.one",
            "m1",
            Some(badge.clone()),
            Hidden {
                row: false,
                media: true,
                blur: false,
                embeds: false,
                collapse: false,
            },
        );
        assert_eq!(
            slots.hidden("m1"),
            Hidden {
                row: false,
                media: true,
                blur: false,
                embeds: false,
                collapse: false,
            }
        );
        assert!(!slots.hides_rows(), "the row stays and its media goes");
        assert!(
            slots.take_hidden_changed(),
            "what's hidden moved, so the rows are built again"
        );
        assert!(!slots.take_hidden_changed(), "and only once");
        slots.decorate(
            "a.two",
            "m1",
            None,
            Hidden {
                row: true,
                media: false,
                blur: false,
                embeds: false,
                collapse: false,
            },
        );
        assert_eq!(
            slots.hidden("m1"),
            Hidden {
                row: true,
                media: true,
                blur: false,
                embeds: false,
                collapse: false,
            },
            "one plugin's row and another's media"
        );
        assert!(slots.hides_rows(), "now the row goes too");
        assert!(slots.hidden("m2").none(), "another row is untouched");
        // A plugin turned off takes the hide it asked for with it.
        assert!(slots.forget("a.two"));
        assert_eq!(
            slots.hidden("m1"),
            Hidden {
                row: false,
                media: true,
                blur: false,
                embeds: false,
                collapse: false,
            },
            "the other plugin still filters its media"
        );
        assert!(!slots.hides_rows());
        assert!(slots.forget("a.one"));
        assert!(
            slots.hidden("m1").none(),
            "and with the last of them the row is as it was"
        );
    }

    #[test]
    fn an_edited_message_drops_what_was_answered_for_it() {
        let mut slots = slots();
        let badge = tree(r#"{ "rows": [{ "cells": [{ "kind": "badge", "text": "Link" }] }] }"#);
        slots.decorate("a.one", "m1", Some(badge.clone()), Hidden::default());
        slots.decorate("a.two", "m2", Some(badge.clone()), Hidden::default());
        let _ = slots.take_decorated();
        // The message was edited: what was drawn for its old text goes, and its
        // row is drawn again without it.
        assert!(slots.forget_message("m1"));
        assert_eq!(slots.decorations("m1").count(), 0);
        assert_eq!(
            slots.decorations("m2").count(),
            1,
            "another row keeps its own"
        );
        assert_eq!(slots.take_decorated(), ["m1"]);
        // The answer for the new text is one the message keeps until it's
        // edited again.
        assert!(slots.decorate("a.one", "m1", Some(badge), Hidden::default()));
        assert_eq!(slots.decorations("m1").count(), 1);
        assert!(
            !slots.forget_message("m3"),
            "a message nothing answered for changed nothing"
        );
    }

    #[test]
    fn a_decoration_that_goes_leaves_nothing_hidden_behind() {
        let mut slots = slots();
        slots.decorate(
            "a.one",
            "m1",
            None,
            Hidden {
                row: true,
                media: true,
                blur: false,
                embeds: false,
                collapse: false,
            },
        );
        assert!(slots.hides_rows());
        // The plugin answers again with nothing: what it hid goes with what it
        // drew, and the row comes back.
        assert!(!slots.decorate("a.two", "m2", None, Hidden::default()));
        assert!(slots.decorate("a.one", "m1", None, Hidden::default()));
        assert!(slots.hidden("m1").none());
        assert!(!slots.hides_rows());
        // And the decorations the least recent ones dropped hide nothing either.
        slots.decorate(
            "a.one",
            "m1",
            None,
            Hidden {
                row: true,
                media: false,
                blur: false,
                embeds: false,
                collapse: false,
            },
        );
        let badge = tree(r#"{ "rows": [{ "cells": [{ "kind": "badge", "text": "Link" }] }] }"#);
        for index in 0..DECORATIONS {
            slots.decorate(
                "a.one",
                &format!("x{index}"),
                Some(badge.clone()),
                Hidden::default(),
            );
        }
        assert!(
            slots.hidden("m1").none(),
            "the message whose decoration went is not hidden any more"
        );
        assert!(!slots.hides_rows());
    }

    #[test]
    fn a_slot_of_buttons_keeps_only_buttons() {
        let mut slots = slots();
        slots.set(
            "a.one",
            Slot::HoverBar,
            tree(
                r#"{ "rows": [{ "cells": [{ "text": "Words" }, { "kind": "button", "id": "pin", "text": "Keep" }] },
                              { "cells": [{ "kind": "toggle", "id": "t" }] }] }"#,
            ),
        );
        let drawn = slots.drawn(Slot::HoverBar).next().unwrap();
        assert_eq!(drawn.tree.rows.len(), 1);
        assert_eq!(drawn.tree.rows[0].cells.len(), 1);
        assert_eq!(drawn.tree.rows[0].cells[0].kind, Kind::Button);
    }

    /// Each new slot is named the way the window's parts will be, and a
    /// button slot keeps only so many of one plugin's buttons.
    #[test]
    fn every_slot_has_a_name_and_a_cap() {
        for slot in Slot::ALL {
            assert_eq!(Slot::from_id(slot.id()), Some(slot));
            assert!(slot.most_plugins() > 0);
        }
        let mut slots = slots();
        let five = tree(
            r#"{ "rows": [{ "cells": [
                { "kind": "button", "id": "a", "text": "A" },
                { "kind": "text", "text": "words" },
                { "kind": "button", "id": "b", "text": "B" },
                { "kind": "button", "id": "c", "text": "C" },
                { "kind": "button", "id": "d", "text": "D" },
                { "kind": "button", "id": "e", "text": "E" }
            ] }] }"#,
        );
        for slot in [
            Slot::MenuMessage,
            Slot::MenuUser,
            Slot::VoicePanel,
            Slot::CallActions,
        ] {
            assert!(slot.buttons_only(), "{slot:?}");
            assert!(slots.set("a.one", slot, five.clone()));
            let drawn = slots.drawn(slot).next().expect("drawn");
            let cells = &drawn.tree.rows[0].cells;
            assert_eq!(cells.len(), slot.buttons_each(), "{slot:?}");
            assert!(cells.iter().all(|cell| cell.kind == Kind::Button));
        }
        assert!(!Slot::ProfileSection.buttons_only());
        assert!(!Slot::PickerTab.buttons_only());
        assert_eq!(Slot::SettingsPage.limits(), Limits::PAGE);
        assert_eq!(Slot::Toast.limits(), Limits::SMALL);
    }

    /// A slot shows its first plugins and keeps the rest waiting, so a
    /// crowd of plugins can't push Yapfast's own controls away.
    #[test]
    fn a_slot_shows_so_many_plugins() {
        let names: Vec<PluginName> = (0..6)
            .map(|index| PluginName {
                id: format!("a.p{index}"),
                name: format!("P{index}"),
            })
            .collect();
        let mut slots = Slots::new(names);
        let button =
            tree(r#"{ "rows": [{ "cells": [{ "kind": "button", "id": "go", "text": "Go" }] }] }"#);
        for index in 0..6 {
            assert!(slots.set(&format!("a.p{index}"), Slot::HoverBar, button.clone()));
        }
        assert_eq!(
            slots.drawn(Slot::HoverBar).count(),
            Slot::HoverBar.most_plugins()
        );
        assert!(slots.any(Slot::HoverBar));
        assert!(!slots.any(Slot::CallActions));
        assert!(
            slots.drawn_by("a.p5", Slot::HoverBar).is_some(),
            "kept, waiting"
        );
        // One that shows goes, and the next waiting one shows.
        assert!(slots.clear("a.p0", Slot::HoverBar));
        assert!(slots.drawn(Slot::HoverBar).any(|drawn| drawn.plugin == 2));
    }

    #[test]
    fn each_toast_is_a_drawing_of_its_own() {
        let mut slots = slots();
        let toast = |text: &str, name: Option<&str>| {
            let mut drawn = tree(&format!(
                r#"{{ "rows": [{{ "cells": [{{ "text": "{text}" }}] }}] }}"#
            ));
            drawn.subject = name.map(str::to_owned);
            drawn
        };
        let words = |slots: &Slots| -> Vec<String> {
            slots
                .drawn(Slot::Toast)
                .map(|drawn| drawn.tree.rows[0].cells[0].text.clone())
                .collect()
        };
        assert!(slots.set("a.one", Slot::Toast, toast("first", Some("n:1"))));
        assert!(slots.set("a.one", Slot::Toast, toast("second", Some("n:2"))));
        assert!(slots.set("a.one", Slot::Toast, toast("drawn", None)));
        // A toast of the same name changes in place.
        assert!(slots.set("a.one", Slot::Toast, toast("first again", Some("n:1"))));
        assert_eq!(words(&slots), ["first again", "second", "drawn"]);
        // One goes alone; none named, all of them.
        assert!(slots.clear_for("a.one", Slot::Toast, Some("n:2")));
        assert_eq!(words(&slots), ["first again", "drawn"]);
        assert!(slots.clear_for("a.one", Slot::Toast, None));
        assert!(!slots.any(Slot::Toast));
        // A plugin keeps its last few.
        for index in 0..TOASTS_EACH + 4 {
            let name = format!("n:{index}");
            assert!(slots.set("a.one", Slot::Toast, toast("x", Some(&name))));
        }
        assert_eq!(slots.drawn(Slot::Toast).count(), TOASTS_EACH);
        assert_eq!(
            slots
                .drawn(Slot::Toast)
                .next()
                .and_then(|drawn| drawn.tree.subject.as_deref()),
            Some("n:4"),
            "the oldest went"
        );
    }

    #[test]
    fn a_profile_slot_keeps_one_drawing_per_person() {
        let mut slots = slots();
        let for_person = |text: &str, person: Option<&str>| {
            let mut drawn = tree(&format!(
                r#"{{ "rows": [{{ "cells": [{{ "text": "{text}" }}] }}] }}"#
            ));
            drawn.subject = person.map(str::to_owned);
            drawn
        };
        let words = |slots: &Slots, person: &str| -> Vec<String> {
            slots
                .drawn_for(Slot::ProfileSection, person)
                .iter()
                .map(|drawn| drawn.tree.rows[0].cells[0].text.clone())
                .collect()
        };
        assert!(slots.set(
            "a.one",
            Slot::ProfileSection,
            for_person("Ann's", Some("1"))
        ));
        assert!(slots.set("a.one", Slot::ProfileSection, for_person("Bo's", Some("2"))));
        assert!(slots.set("a.one", Slot::ProfileSection, for_person("anyone's", None)));
        assert_eq!(words(&slots, "1"), ["Ann's"]);
        assert_eq!(words(&slots, "2"), ["Bo's"], "not the last one drawn");
        assert_eq!(words(&slots, "3"), ["anyone's"]);
        assert!(slots.clear_for("a.one", Slot::ProfileSection, Some("2")));
        assert_eq!(words(&slots, "2"), ["anyone's"]);
        assert_eq!(words(&slots, "1"), ["Ann's"], "the others stay");
        for person in 0..40 {
            let person = person.to_string();
            slots.set(
                "a.one",
                Slot::ProfileSection,
                for_person("x", Some(&person)),
            );
        }
        let kept = slots
            .all_drawn()
            .iter()
            .filter(|drawn| drawn.tree.subject.is_some())
            .count();
        assert_eq!(kept, yapfast_plugin_api::call::SetSlot::PEOPLE);
        assert_eq!(
            words(&slots, "77"),
            ["anyone's"],
            "the one for everyone stays"
        );
    }

    #[test]
    fn a_badge_takes_a_look_and_an_icon_and_may_be_an_icon_alone() {
        use yapfast_plugin_api::message::BadgeLook;
        let parse = |value| Badge::parse(&value);
        let plain =
            parse(serde_json::json!({ "text": "3:42 PM", "tone": "muted" })).expect("a badge");
        assert_eq!(plain.look, BadgeLook::Plain, "a muted badge is words");
        let tag = parse(serde_json::json!({ "text": "MOD", "tone": "accent" })).expect("a badge");
        assert_eq!(tag.look, BadgeLook::Solid, "a coloured one is a tag");
        let tint = parse(serde_json::json!({ "text": "x", "look": "tint" })).expect("a badge");
        assert_eq!(tint.look, BadgeLook::Tint);
        let icon =
            parse(serde_json::json!({ "icon": "crown", "tone": "warning" })).expect("an icon");
        assert_eq!((icon.text.as_str(), icon.icon.as_str()), ("", "crown"));
        assert!(
            parse(serde_json::json!({ "icon": "no-such-icon" })).is_err(),
            "nothing to show"
        );
        assert!(parse(serde_json::json!({ "text": "x", "look": "round" })).is_err());
    }

    /// An icon badge carries its own tooltip and tone, and the badges after
    /// it (one icon per platform); a badge after another has none after it.
    #[test]
    fn a_badge_carries_a_tooltip_and_more_badges_after_it() {
        let parsed = Badge::parse(&serde_json::json!({
            "text": "", "icon": "platform-desktop", "tone": "status_online", "tooltip": "Online on Desktop",
            "also": [{ "text": "", "icon": "platform-mobile", "tone": "status_dnd", "tooltip": "Do not disturb on Mobile" }],
        }))
        .unwrap();
        assert_eq!(parsed.tooltip, "Online on Desktop");
        let all: Vec<_> = parsed
            .all()
            .map(|badge| (badge.icon.as_str(), badge.tone))
            .collect();
        assert_eq!(
            all,
            [
                ("platform-desktop", Tone::StatusOnline),
                ("platform-mobile", Tone::StatusDnd)
            ]
        );
        assert!(
            Badge::parse(&serde_json::json!({
                "icon": "platform-desktop",
                "also": [{ "icon": "globe", "also": [{ "icon": "gamepad" }] }],
            }))
            .is_err()
        );
    }

    #[test]
    fn a_badge_may_be_pictures_alone_and_they_are_listed_for_the_window() {
        let picture = serde_json::json!({ "images": [{ "src": "https://cdn.discordapp.com/badge-icons/a.png", "tooltip": "Staff" }] });
        let badge = Badge::parse(&picture).expect("pictures alone are a badge");
        assert_eq!(badge.images.len(), 1);
        assert!(
            Badge::parse(&serde_json::json!({ "images": [{ "src": "http://a.test/a.png" }] }))
                .is_err()
        );
        assert!(Badge::parse(&serde_json::json!({})).is_err());
        let mut slots = slots();
        assert!(slots.badge("a.one", "p1", Some(badge)));
        let listed: Vec<&str> = slots.badge_pictures().map(|(_, src)| src).collect();
        assert_eq!(listed, ["https://cdn.discordapp.com/badge-icons/a.png"]);
    }

    /// A badge's Discord pictures are asked of the core's picture store with
    /// the avatars on screen, and kept while a badge names them: one nothing
    /// asked for never came, and drew a gap after the name.
    #[test]
    fn badge_pictures_are_asked_for_and_kept_with_the_avatars() {
        let staff = "https://cdn.discordapp.com/badge-icons/staff.png";
        let nitro = "https://cdn.discordapp.com/badge-icons/nitro.png";
        let mut slots = slots();
        let author = yapfast_plugin_api::message::AuthorBadge::check_all(
            &serde_json::json!([{ "images": [{ "src": staff, "tooltip": "Discord Staff" }] }]),
        )
        .expect("a picture badge");
        assert!(slots.decorate_with(
            "a.one",
            "m1",
            None,
            Hidden::default(),
            Inline {
                author,
                ..Inline::default()
            }
        ));
        let member = Badge::parse(&serde_json::json!({ "images": [{ "src": nitro }] }))
            .expect("a picture badge");
        assert!(slots.badge("a.one", "p1", Some(member)));
        let wanted = slots.discord_pictures();
        assert!(wanted.iter().any(|url| url == staff), "{wanted:?}");
        assert!(wanted.iter().any(|url| url == nitro), "{wanted:?}");
    }

    /// A plugin answering again moves its entry to the back of the kept
    /// lists; what a row draws stays in the plugins' order, so the badges
    /// beside a name never trade places as answers come in.
    #[test]
    fn answers_again_keep_the_plugins_order_on_a_row() {
        let badge =
            |text: &str| Badge::parse(&serde_json::json!({ "text": text })).expect("a badge");
        let note = |text: &str| Inline {
            annotation: Some(
                yapfast_plugin_api::message::Annotation::check(
                    &serde_json::json!({ "text": text }),
                )
                .expect("an annotation"),
            ),
            ..Inline::default()
        };
        let mut slots = slots();
        slots.decorate_with("a.one", "m1", None, Hidden::default(), note("one"));
        slots.decorate_with("a.two", "m1", None, Hidden::default(), note("two"));
        slots.badge("a.one", "p1", Some(badge("ONE")));
        slots.badge("a.two", "p1", Some(badge("TWO")));
        let mut frames = Vec::new();
        for again in ["a.one", "a.two", "a.one"] {
            let text = if again == "a.one" { "one" } else { "two" };
            slots.decorate_with(again, "m1", None, Hidden::default(), note(text));
            slots.badge(again, "p1", Some(badge(&text.to_uppercase())));
            let under: Vec<usize> = slots.decorations("m1").map(|kept| kept.plugin).collect();
            let beside: Vec<&str> = slots
                .badges("p1")
                .map(|(_, badge)| badge.text.as_str())
                .collect();
            frames.push((under, beside.join(",")));
        }
        for (under, beside) in &frames {
            assert_eq!(under, &[0, 1], "{frames:?}");
            assert_eq!(beside, "ONE,TWO", "{frames:?}");
        }
    }

    /// A new snapshot of the same member list asks every plugin again and
    /// keeps what each said drawn until it answers.
    #[test]
    fn a_refreshed_member_list_keeps_its_badges_until_answered() {
        let badge = Badge::parse(&serde_json::json!({ "text": "Mod" })).expect("a badge");
        let mut slots = slots();
        slots.badge("a.one", "p1", Some(badge.clone()));
        slots.badge("a.two", "p1", None);
        assert_eq!(slots.members_asked("p1"), 2);
        assert!(slots.members_refreshed());
        assert_eq!(slots.members_asked("p1"), 0, "both asked again");
        assert_eq!(slots.badges("p1").count(), 1, "and the badge still shows");
        assert!(!slots.badge("a.one", "p1", Some(badge)), "the same answer");
        assert_eq!(slots.badges("p1").count(), 1);
        assert!(slots.members_changed(), "another room's list");
        assert_eq!(slots.badges("p1").count(), 0);
    }

    #[test]
    fn a_rebadge_keeps_the_badge_and_asks_again() {
        let mut slots = slots();
        let badge = Badge {
            text: "Mod".into(),
            tone: Tone::Normal,
            colour: None,
            text_colour: None,
            look: Default::default(),
            icon: String::new(),
            images: Vec::new(),
            tooltip: String::new(),
            also: Vec::new(),
        };
        assert!(slots.badge("a.one", "p1", Some(badge.clone())));
        assert!(!slots.badge("a.two", "p1", None));
        assert_eq!(slots.members_asked("p1"), 2);
        assert!(slots.rebadge("a.one"));
        assert!(!slots.rebadge("a.nobody"));
        assert_eq!(slots.members_asked("p1"), 1, "a.one is asked again");
        assert_eq!(slots.badges("p1").count(), 1, "and its badge still shows");
        assert!(!slots.badge("a.one", "p1", Some(badge)), "the same answer");
        assert_eq!(slots.members_asked("p1"), 2);
    }

    #[test]
    fn a_hidden_row_leaves_a_placeholder_when_every_hider_asks_and_shows_once_clicked() {
        let hide = |collapse| Hidden {
            row: true,
            collapse,
            ..Hidden::default()
        };
        let mut slots = slots();
        assert!(slots.decorate_with("a.one", "m1", None, hide(true), Inline::default()));
        let hidden = slots.hidden("m1");
        assert!(hidden.row && hidden.collapse, "a placeholder");
        // Another plugin hides it for good: nothing is left in its place.
        assert!(slots.decorate_with("a.two", "m1", None, hide(false), Inline::default()));
        assert!(slots.hidden("m1").row && !slots.hidden("m1").collapse);
        // Only the placeholder's message can be shown.
        assert!(slots.decorate_with("a.two", "m1", None, hide(true), Inline::default()));
        slots.reveal("m1");
        assert_eq!(slots.hidden("m1"), Hidden::default(), "the message again");
        assert!(slots.hidden_changed());
    }
}
