//! What plugins ask of Yapfast's own surfaces that isn't a drawing or a mark:
//! how the expression picker and the `:` suggestions behave, and the like.
//! Each plugin's asks are kept apart and read together, the first plugin to
//! ask for a thing winning, and they go with the plugin.

/// What a plugin asks of the expression picker and the `:` suggestions
/// (`ui.picker_options`); `None` leaves a thing as Yapfast has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickerOptions {
    /// A picked GIF goes into the composer (`true`) instead of being sent.
    pub gif_insert: Option<bool>,
    /// A picked sticker's link goes into the composer instead of being sent.
    pub sticker_insert: Option<bool>,
    /// Emoji this account can't use here are left out of the picker and the
    /// suggestions.
    pub hide_unavailable: Option<bool>,
    /// Servers whose emoji and stickers are left out of the picker and the
    /// suggestions, by id.
    pub hide_servers: Vec<String>,
    /// Which emoji the `:` suggestions offer.
    pub suggest: Option<Suggest>,
    /// Favourite emoji first in the `:` suggestions.
    pub favourites_first: Option<bool>,
    /// The GIF tab opens on the favourites instead of the trending.
    pub gifs_favourites: Option<bool>,
}

/// Which emoji the `:` suggestions offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suggest {
    All,
    /// Unicode's alone.
    Unicode,
    /// Unicode's and the open server's own.
    Here,
}

impl Suggest {
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "all" => Self::All,
            "unicode" => Self::Unicode,
            "here" => Self::Here,
            _ => return None,
        })
    }
}

/// What a plugin asks of the picture viewer and the players
/// (`ui.media_options`); `None` leaves a thing as Yapfast has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaOptions {
    /// The viewer zooms with the wheel and pans with a drag.
    pub viewer_zoom: Option<bool>,
    /// How much one notch of the wheel zooms, as a share: 0.1 to 5.
    pub zoom_speed: Option<f32>,
    /// The most the viewer zooms in, 1 to 50 times.
    pub max_zoom: Option<f32>,
    /// The wheel zooms the other way.
    pub invert_scroll: Option<bool>,
    /// A video or a sound file starts again when it ends.
    pub video_loop: Option<bool>,
    /// A voice message starts again when it ends.
    pub voice_loop: Option<bool>,
    /// How fast a voice message plays, as Yapfast's own speed button
    /// offers: 0.5 to 2 times.
    pub voice_speed: Option<f32>,
}

/// How the account goes idle (`presence.idle_options`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleOptions {
    /// Minutes after the person's last input until Discord shows them idle;
    /// `Some(0)` never, `None` Yapfast's own.
    pub after_minutes: Option<u32>,
    /// They stay shown idle once they're back, until `presence.wake`.
    pub stay: bool,
}

/// What a plugin changes of Discord's Spotify rules
/// (`spotify.set_overrides`), each switch Vencord SpotifyCrack's patch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpotifyOverrides {
    pub premium: bool,
    pub no_auto_pause: bool,
    pub keep_activity_on_idle: bool,
}

/// How links open (`ui.link_options`); `None` leaves a thing as Yapfast has
/// it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkOptions {
    /// A masked link asks before it leaves (`Some(false)`: it opens at once).
    pub ask_masked: Option<bool>,
}

/// A plugin's say in streamer mode (`privacy.request`): held on, or kept
/// off, and the reason Settings shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrivacyAsk {
    pub on: bool,
    pub reason: Option<String>,
}

/// Every running plugin's say in streamer mode, with the plugins' names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrivacyAsks {
    /// Those holding it on: the plugin's name and its reason.
    pub on: Vec<(String, Option<String>)>,
    /// Those keeping it off.
    pub off: Vec<(String, Option<String>)>,
}

/// Whose cameras a plugin keeps from showing in the call (`voice.hide_video`):
/// everyone's, or these people's, by their bare ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HiddenVideo {
    pub all: bool,
    pub people: Vec<String>,
}

impl HiddenVideo {
    /// Whether the person any of `ids` names is hidden: a participant goes by
    /// more than one id (the call's, their user's), each bare or `discord:`.
    pub fn hides(&self, ids: &[&str]) -> bool {
        self.all
            || ids.iter().any(|id| {
                let bare = id.strip_prefix("discord:").unwrap_or(id);
                !bare.is_empty() && self.people.iter().any(|person| person == bare)
            })
    }

    /// Nobody is hidden.
    pub fn is_empty(&self) -> bool {
        !self.all && self.people.is_empty()
    }
}

/// The patterns a plugin gives a message's time in, by its day
/// (`ui.time_options`), moment.js's tokens; one left out keeps Yapfast's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeOptions {
    pub same_day: Option<String>,
    pub last_day: Option<String>,
    pub last_week: Option<String>,
    pub other: Option<String>,
}

/// A suggestion a plugin offers after `:` and a few letters, among Yapfast's
/// own: its name (what the typing matches), what choosing it writes, and a
/// line beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suggestion {
    pub name: String,
    pub insert: String,
    pub detail: String,
}

/// How many suggestions one plugin offers.
pub const SUGGESTIONS: usize = 512;

/// One tab, or bookmark, of a plugin's strip (`ui.set_tabs`), checked: its
/// colour read, its room as the plugin named it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tab {
    pub id: String,
    pub label: String,
    pub room: Option<String>,
    pub icon: Option<String>,
    pub unread: Option<bool>,
    pub mentions: Option<u32>,
    pub compact: bool,
    pub active: bool,
    pub closable: bool,
    pub tooltip: Option<String>,
    pub colour: Option<u32>,
}

impl Tab {
    /// The bridge's checked view, read.
    pub fn from_view(view: &yapfast_plugin_api::call::TabView) -> Self {
        Self {
            id: view.id.clone(),
            label: view.label.trim().to_owned(),
            room: view.room.clone().filter(|room| !room.is_empty()),
            icon: view.icon.clone(),
            unread: view.unread,
            mentions: view.mentions,
            compact: view.compact,
            active: view.active,
            closable: view.closable.unwrap_or(true),
            tooltip: view.tooltip.clone().filter(|tip| !tip.trim().is_empty()),
            colour: view
                .colour
                .as_deref()
                .and_then(yapfast_plugin_api::text::colour),
        }
    }
}

/// Where a plugin's strip sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StripPlace {
    #[default]
    Top,
    Bottom,
}

/// Where a tab's number badge sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Numbers {
    #[default]
    None,
    Left,
    Right,
}

/// A plugin's tab strip over (or under) the conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabStrip {
    pub tabs: Vec<Tab>,
    pub bookmarks: Vec<Tab>,
    pub place: StripPlace,
    pub add_button: bool,
    pub close_buttons: bool,
    pub numbers: Numbers,
    pub opens_rooms: bool,
    /// How wide a tab is, in percent of the window's own width.
    pub width_percent: u16,
}

impl TabStrip {
    /// The bridge's checked call, read.
    pub fn from_call(asked: &yapfast_plugin_api::call::UiSetTabs) -> Self {
        Self {
            tabs: asked.tabs.iter().map(Tab::from_view).collect(),
            bookmarks: asked.bookmarks.iter().map(Tab::from_view).collect(),
            place: match asked.position.as_deref() {
                Some("bottom") => StripPlace::Bottom,
                _ => StripPlace::Top,
            },
            add_button: asked.add_button.unwrap_or(false),
            close_buttons: asked.close_buttons.unwrap_or(true),
            numbers: match asked.numbers.as_deref() {
                Some("left") => Numbers::Left,
                Some("right") => Numbers::Right,
                _ => Numbers::None,
            },
            opens_rooms: asked.opens_rooms.unwrap_or(true),
            width_percent: asked.width_percent.unwrap_or(100),
        }
    }

    /// Nothing to draw: no tabs, no bookmarks and no plus button.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty() && self.bookmarks.is_empty() && !self.add_button
    }

    /// The tab, or bookmark, with `id`.
    pub fn tab(&self, id: &str) -> Option<&Tab> {
        self.tabs
            .iter()
            .chain(self.bookmarks.iter())
            .find(|tab| tab.id == id)
    }
}

/// What one entry of a plugin's column is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    /// A folder's face over its servers.
    Folder,
    /// One server.
    Server,
    /// A line.
    Divider,
    /// The plugin's own tile.
    Item,
}

impl ColumnKind {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Server => "server",
            Self::Divider => "divider",
            Self::Item => "item",
        }
    }
}

/// One entry of a plugin's column by the rail (`ui.set_column`), checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnEntry {
    pub kind: ColumnKind,
    pub id: String,
    pub label: String,
    pub icon: Option<String>,
    pub badge: String,
    pub unread: bool,
    pub selected: bool,
    pub tooltip: Option<String>,
    pub colour: Option<u32>,
}

impl ColumnEntry {
    /// The bridge's checked view, read; a server's id bare, as the rail
    /// names it with `discord:` in front.
    pub fn from_view(view: &yapfast_plugin_api::call::ColumnItem) -> Self {
        let kind = match view.kind.as_str() {
            "folder" => ColumnKind::Folder,
            "server" => ColumnKind::Server,
            "divider" => ColumnKind::Divider,
            _ => ColumnKind::Item,
        };
        let id = view.id.clone().unwrap_or_default();
        let id = match kind {
            ColumnKind::Server => yapfast_plugin_api::shapes::server(&id).to_owned(),
            _ => id,
        };
        Self {
            kind,
            id,
            label: view.label.as_deref().unwrap_or_default().trim().to_owned(),
            icon: view.icon.clone(),
            badge: view.badge.clone().unwrap_or_default(),
            unread: view.unread,
            selected: view.selected,
            tooltip: view.tooltip.clone().filter(|tip| !tip.trim().is_empty()),
            colour: view
                .colour
                .as_deref()
                .and_then(yapfast_plugin_api::text::colour),
        }
    }
}

/// A plugin's column between the rail and the channel list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideColumn {
    pub entries: Vec<ColumnEntry>,
    pub folder_faces: bool,
    pub keep_open: bool,
}

impl SideColumn {
    /// The bridge's checked call, read.
    pub fn from_call(asked: &yapfast_plugin_api::call::UiSetColumn) -> Self {
        Self {
            entries: asked.items.iter().map(ColumnEntry::from_view).collect(),
            folder_faces: asked.folder_faces.unwrap_or(true),
            keep_open: asked.keep_open.unwrap_or(false),
        }
    }

    /// Whether the column shows: it has entries, or was asked to stay.
    pub fn shows(&self) -> bool {
        !self.entries.is_empty() || self.keep_open
    }

    /// The folders it lists, which the rail keeps closed.
    pub fn folders(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|entry| entry.kind == ColumnKind::Folder)
            .map(|entry| entry.id.as_str())
    }
}

/// A pane of the window a plugin folds (`ui.fold_panes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoldPane {
    /// The channel list beside the rail.
    Sidebar,
    /// The member list beside the conversation.
    Members,
}

impl FoldPane {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "sidebar" => Some(Self::Sidebar),
            "members" => Some(Self::Members),
            _ => None,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Members => "members",
        }
    }
}

/// How a plugin folds one pane (`ui.fold_panes`), checked and filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    /// The sliver left while it's folded, in px.
    pub width: f32,
    /// How long the pointer rests on it before it unrolls, and how long
    /// after it leaves before it folds, in ms.
    pub open_ms: u32,
    pub close_ms: u32,
    /// Unrolled, it lies over the chat with the theme's shadow; otherwise
    /// it takes its room.
    pub over: bool,
    /// What the channel list's sliver shows.
    pub unread: bool,
    pub voice: bool,
    pub server_icon: bool,
    /// The pin at the top of the unrolled pane.
    pub pin_button: bool,
    /// Unrolled over the chat, it casts the theme's shadow on it.
    pub shadow: bool,
    /// How long it takes to unroll or fold, in ms; 0 snaps.
    pub animate_ms: u32,
    /// It starts pinned: open and taking its room, as the plugin kept it.
    pub pinned: bool,
}

/// One plugin's asks, by its place in the names.
#[derive(Clone, Debug, Default, PartialEq)]
struct Asked {
    plugin: usize,
    picker: Option<PickerOptions>,
    suggestions: Vec<Suggestion>,
    media: Option<MediaOptions>,
    time: Option<TimeOptions>,
    hidden_video: Option<HiddenVideo>,
    links: Option<LinkOptions>,
    privacy: Option<PrivacyAsk>,
    /// The parts of the window it hides (`ui.hide_parts`).
    hidden_parts: Vec<crate::ui::Part>,
    /// The colours it lays over the theme (`ui.set_colors`), by token.
    colours: Vec<(&'static str, u32)>,
    /// How the account goes idle (`presence.idle_options`).
    idle: Option<IdleOptions>,
    /// What it changes of Discord's Spotify rules (`spotify.set_overrides`).
    spotify: Option<SpotifyOverrides>,
    /// Its tab strip (`ui.set_tabs`).
    tabs: Option<TabStrip>,
    /// Its column by the rail (`ui.set_column`).
    column: Option<SideColumn>,
    /// The panes it folds (`ui.fold_panes`).
    fold_sidebar: Option<Fold>,
    fold_members: Option<Fold>,
    /// A dot by the name of the room in split view (`ui.mark_beside`).
    beside_dot: bool,
}

/// Every plugin's asks.
#[derive(Clone, Debug, Default)]
pub struct Prefs {
    asked: Vec<Asked>,
    changes: u64,
    /// Spoilers to show, for the window to take.
    reveals: Vec<(String, Option<String>)>,
    /// Folders to open or close, for the window to take.
    folder_acts: Vec<(String, bool)>,
    /// Where typing goes, beside the conversation or in it
    /// (`ui.focus_beside`), for the window to take.
    focus_acts: Vec<String>,
    /// Panes to pin or unpin (`ui.pin_pane`), for the window to take.
    pin_acts: Vec<(FoldPane, bool)>,
}

/// One of the things a plugin asks, as it arrives.
#[derive(Clone, Debug, PartialEq)]
pub enum Pref {
    Picker(Option<PickerOptions>),
    Suggestions(Vec<Suggestion>),
    Media(Option<MediaOptions>),
    Time(Option<TimeOptions>),
    /// Cameras kept from showing in the call; `None` shows them again.
    HideVideo(Option<HiddenVideo>),
    /// How links open; `None` takes the ask back.
    Links(Option<LinkOptions>),
    /// Streamer mode held on or kept off; `None` takes the say back.
    Privacy(Option<PrivacyAsk>),
    /// The parts of the window to hide; an empty list shows them again.
    HiddenParts(Vec<crate::ui::Part>),
    /// Colours over the theme, by token; an empty list takes them back.
    Colours(Vec<(&'static str, u32)>),
    /// How the account goes idle; `None` takes the ask back.
    Idle(Option<IdleOptions>),
    /// Discord's Spotify rules changed; `None` takes the ask back.
    Spotify(Option<SpotifyOverrides>),
    /// The plugin's tab strip; `None` takes it away.
    Tabs(Option<TabStrip>),
    /// The plugin's column by the rail; `None` takes it away.
    Column(Option<SideColumn>),
    /// Show a message's spoilers, or every message's in a room: an act, not
    /// a setting, which the window takes once.
    Reveal {
        room: String,
        message: Option<String>,
    },
    /// Open or close a folder of the rail: an act the window takes once.
    FolderOpen {
        folder: String,
        open: bool,
    },
    /// The panes it folds, in place of its last ask; `None`s unfold them.
    Folds {
        sidebar: Option<Fold>,
        members: Option<Fold>,
    },
    /// A dot by the name of the room in split view, or none.
    BesideDot(bool),
    /// Typing goes beside the conversation (`beside`), into it (`main`) or
    /// to the other side (`other`): an act the window takes once.
    FocusBeside(String),
    /// Pin a folded pane open, or unpin it: an act the window takes once.
    PinPane {
        pane: FoldPane,
        pinned: bool,
    },
}

impl Prefs {
    /// Takes a plugin's ask in place of its last of that kind; false when
    /// nothing changed.
    pub fn set(&mut self, plugin: usize, pref: Pref) -> bool {
        if let Pref::Reveal { room, message } = pref {
            if self.reveals.len() < 64 {
                self.reveals.push((room, message));
            }
            self.changes += 1;
            return true;
        }
        if let Pref::FolderOpen { folder, open } = pref {
            if self.folder_acts.len() < 64 {
                self.folder_acts.push((folder, open));
            }
            self.changes += 1;
            return true;
        }
        if let Pref::FocusBeside(to) = pref {
            if self.focus_acts.len() < 64 {
                self.focus_acts.push(to);
            }
            self.changes += 1;
            return true;
        }
        if let Pref::PinPane { pane, pinned } = pref {
            if self.pin_acts.len() < 64 {
                self.pin_acts.push((pane, pinned));
            }
            self.changes += 1;
            return true;
        }
        let place = match self.asked.iter().position(|asked| asked.plugin == plugin) {
            Some(place) => place,
            None => {
                self.asked.push(Asked {
                    plugin,
                    ..Asked::default()
                });
                self.asked.len() - 1
            }
        };
        let asked = &mut self.asked[place];
        let changed = match pref {
            Pref::Picker(picker) if asked.picker != picker => {
                asked.picker = picker;
                true
            }
            Pref::Suggestions(suggestions) if asked.suggestions != suggestions => {
                asked.suggestions = suggestions;
                true
            }
            Pref::Media(media) if asked.media != media => {
                asked.media = media;
                true
            }
            Pref::Time(time) if asked.time != time => {
                asked.time = time;
                true
            }
            Pref::HideVideo(hidden) if asked.hidden_video != hidden => {
                asked.hidden_video = hidden;
                true
            }
            Pref::Links(links) if asked.links != links => {
                asked.links = links;
                true
            }
            Pref::Privacy(privacy) if asked.privacy != privacy => {
                asked.privacy = privacy;
                true
            }
            Pref::HiddenParts(parts) if asked.hidden_parts != parts => {
                asked.hidden_parts = parts;
                true
            }
            Pref::Colours(colours) if asked.colours != colours => {
                asked.colours = colours;
                true
            }
            Pref::Idle(idle) if asked.idle != idle => {
                asked.idle = idle;
                true
            }
            Pref::Spotify(spotify) if asked.spotify != spotify => {
                asked.spotify = spotify;
                true
            }
            Pref::Tabs(tabs) if asked.tabs != tabs => {
                asked.tabs = tabs;
                true
            }
            Pref::Column(column) if asked.column != column => {
                asked.column = column;
                true
            }
            Pref::Folds { sidebar, members }
                if asked.fold_sidebar != sidebar || asked.fold_members != members =>
            {
                asked.fold_sidebar = sidebar;
                asked.fold_members = members;
                true
            }
            Pref::BesideDot(dot) if asked.beside_dot != dot => {
                asked.beside_dot = dot;
                true
            }
            _ => false,
        };
        self.asked.retain(|asked| {
            asked.picker.is_some()
                || !asked.suggestions.is_empty()
                || asked.media.is_some()
                || asked.time.is_some()
                || asked.hidden_video.is_some()
                || asked.links.is_some()
                || asked.privacy.is_some()
                || !asked.hidden_parts.is_empty()
                || !asked.colours.is_empty()
                || asked.idle.is_some()
                || asked.spotify.is_some()
                || asked.tabs.is_some()
                || asked.column.is_some()
                || asked.fold_sidebar.is_some()
                || asked.fold_members.is_some()
                || asked.beside_dot
        });
        if changed {
            self.changes += 1;
        }
        changed
    }

    /// Takes away everything a plugin asked; false when it asked nothing.
    pub fn forget(&mut self, plugin: usize) -> bool {
        let before = self.asked.len();
        self.asked.retain(|asked| asked.plugin != plugin);
        let changed = self.asked.len() != before;
        if changed {
            self.changes += 1;
        }
        changed
    }

    pub fn clear_all(&mut self) -> bool {
        let changed = !self.asked.is_empty();
        self.asked.clear();
        if changed {
            self.changes += 1;
        }
        changed
    }

    /// The picker's options from every plugin not in `off`, the first to
    /// set each one winning; the servers hidden are all of theirs together.
    pub fn picker(&self, off: &[usize]) -> PickerOptions {
        let mut options = PickerOptions::default();
        for picker in self
            .asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .filter_map(|asked| asked.picker.as_ref())
        {
            options.gif_insert = options.gif_insert.or(picker.gif_insert);
            options.sticker_insert = options.sticker_insert.or(picker.sticker_insert);
            options.hide_unavailable = options.hide_unavailable.or(picker.hide_unavailable);
            options.suggest = options.suggest.or(picker.suggest);
            options.favourites_first = options.favourites_first.or(picker.favourites_first);
            options.gifs_favourites = options.gifs_favourites.or(picker.gifs_favourites);
            for server in &picker.hide_servers {
                if !options.hide_servers.contains(server) {
                    options.hide_servers.push(server.clone());
                }
            }
        }
        options
    }

    /// The viewer's and the players' options from every plugin not in `off`,
    /// the first to set each one winning.
    pub fn media(&self, off: &[usize]) -> MediaOptions {
        let mut options = MediaOptions::default();
        for media in self
            .asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .filter_map(|asked| asked.media.as_ref())
        {
            options.viewer_zoom = options.viewer_zoom.or(media.viewer_zoom);
            options.zoom_speed = options.zoom_speed.or(media.zoom_speed);
            options.max_zoom = options.max_zoom.or(media.max_zoom);
            options.invert_scroll = options.invert_scroll.or(media.invert_scroll);
            options.video_loop = options.video_loop.or(media.video_loop);
            options.voice_loop = options.voice_loop.or(media.voice_loop);
            options.voice_speed = options.voice_speed.or(media.voice_speed);
        }
        options
    }

    /// Every say in streamer mode from plugins not in `off`, each with its
    /// plugin's place in the names, in the order they asked.
    pub fn privacy(&self, off: &[usize]) -> Vec<(usize, PrivacyAsk)> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .filter_map(|asked| Some((asked.plugin, asked.privacy.clone()?)))
            .collect()
    }

    /// How links open, from every plugin not in `off`, the first to set each
    /// thing winning.
    pub fn links(&self, off: &[usize]) -> LinkOptions {
        let mut options = LinkOptions::default();
        for links in self
            .asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .filter_map(|asked| asked.links.as_ref())
        {
            options.ask_masked = options.ask_masked.or(links.ask_masked);
        }
        options
    }

    /// Whose cameras plugins not in `off` keep from showing: everyone's if
    /// one hides all, else everyone any of them names.
    pub fn hidden_video(&self, off: &[usize]) -> HiddenVideo {
        let mut hidden = HiddenVideo::default();
        for asked in self
            .asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .filter_map(|asked| asked.hidden_video.as_ref())
        {
            hidden.all |= asked.all;
            for person in &asked.people {
                if !hidden.people.contains(person) {
                    hidden.people.push(person.clone());
                }
            }
        }
        hidden
    }

    /// The time patterns of the first plugin not in `off` that gave some.
    pub fn time(&self, off: &[usize]) -> Option<TimeOptions> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .find_map(|asked| asked.time.clone())
    }

    /// Every plugin's suggestions, with its place in the names.
    pub fn suggestions<'a>(
        &'a self,
        off: &'a [usize],
    ) -> impl Iterator<Item = (usize, &'a Suggestion)> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .flat_map(|asked| {
                asked
                    .suggestions
                    .iter()
                    .map(move |suggestion| (asked.plugin, suggestion))
            })
    }

    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// How the account goes idle, from the first plugin not in `off` that
    /// said.
    pub fn idle(&self, off: &[usize]) -> Option<IdleOptions> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .find_map(|asked| asked.idle)
    }

    /// Discord's Spotify rules as every plugin's asks change them together:
    /// a switch is on when any plugin turned it on. A plugin's look being
    /// off in one place doesn't count here, as these aren't drawn.
    pub fn spotify(&self) -> SpotifyOverrides {
        self.asked.iter().filter_map(|asked| asked.spotify).fold(
            SpotifyOverrides::default(),
            |all, one| SpotifyOverrides {
                premium: all.premium || one.premium,
                no_auto_pause: all.no_auto_pause || one.no_auto_pause,
                keep_activity_on_idle: all.keep_activity_on_idle || one.keep_activity_on_idle,
            },
        )
    }

    /// The parts every plugin not in `off` hides, each with its plugin's
    /// place in the names, so the window can leave out a plugin whose look
    /// the person turned off.
    pub fn hidden_parts(&self, off: &[usize]) -> Vec<(crate::ui::Part, usize)> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .flat_map(|asked| {
                asked
                    .hidden_parts
                    .iter()
                    .map(move |&part| (part, asked.plugin))
            })
            .collect()
    }

    /// The colours the plugins not in `off` lay over the theme, each token
    /// once, the first plugin to set it winning, with that plugin's place in
    /// the names.
    pub fn colours(&self, off: &[usize]) -> Vec<(&'static str, u32, usize)> {
        let mut colours: Vec<(&'static str, u32, usize)> = Vec::new();
        for asked in self
            .asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
        {
            for &(token, colour) in &asked.colours {
                if !colours.iter().any(|(set, _, _)| *set == token) {
                    colours.push((token, colour, asked.plugin));
                }
            }
        }
        colours
    }

    /// The tab strip the window shows: the first plugin not in `off` that
    /// set one, with its place in the names.
    pub fn tabs(&self, off: &[usize]) -> Option<(usize, &TabStrip)> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .find_map(|asked| asked.tabs.as_ref().map(|tabs| (asked.plugin, tabs)))
    }

    /// The column the window shows by the rail: the first plugin not in
    /// `off` that set one, with its place in the names.
    pub fn column(&self, off: &[usize]) -> Option<(usize, &SideColumn)> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .find_map(|asked| asked.column.as_ref().map(|column| (asked.plugin, column)))
    }

    /// How a pane folds: the first plugin not in `off` that folds it, with
    /// its place in the names.
    pub fn fold(&self, pane: FoldPane, off: &[usize]) -> Option<(usize, &Fold)> {
        self.asked
            .iter()
            .filter(|asked| !off.contains(&asked.plugin))
            .find_map(|asked| {
                match pane {
                    FoldPane::Sidebar => asked.fold_sidebar.as_ref(),
                    FoldPane::Members => asked.fold_members.as_ref(),
                }
                .map(|fold| (asked.plugin, fold))
            })
    }

    /// Whether a plugin not in `off` puts a dot by the room in split view.
    pub fn beside_dot(&self, off: &[usize]) -> bool {
        self.asked
            .iter()
            .any(|asked| asked.beside_dot && !off.contains(&asked.plugin))
    }

    /// Where plugins asked typing to go since the window last took it
    /// (`ui.focus_beside`), in order.
    pub fn take_focus_acts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.focus_acts)
    }

    /// The panes plugins asked to pin or unpin since the window last took
    /// them (`ui.pin_pane`), in order.
    pub fn take_pin_acts(&mut self) -> Vec<(FoldPane, bool)> {
        std::mem::take(&mut self.pin_acts)
    }

    /// The folders plugins asked to open or close since the window last took
    /// them (`ui.open_folder`), in order.
    pub fn take_folder_acts(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.folder_acts)
    }

    /// The spoilers plugins asked to show since the window last took them.
    pub fn take_reveals(&mut self) -> Vec<(String, Option<String>)> {
        std::mem::take(&mut self.reveals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_plugin_to_ask_wins_and_hidden_servers_add_up() {
        let mut prefs = Prefs::default();
        assert!(prefs.set(
            0,
            Pref::Picker(Some(PickerOptions {
                gif_insert: Some(true),
                hide_servers: vec!["a".into()],
                ..PickerOptions::default()
            }))
        ));
        assert!(prefs.set(
            1,
            Pref::Picker(Some(PickerOptions {
                gif_insert: Some(false),
                sticker_insert: Some(true),
                hide_servers: vec!["b".into(), "a".into()],
                ..PickerOptions::default()
            }))
        ));
        let options = prefs.picker(&[]);
        assert_eq!(options.gif_insert, Some(true));
        assert_eq!(options.sticker_insert, Some(true));
        assert_eq!(options.hide_servers, ["a", "b"]);
        assert_eq!(prefs.picker(&[0]).gif_insert, Some(false), "one off here");
        assert!(prefs.set(
            0,
            Pref::Suggestions(vec![Suggestion {
                name: "shrug".into(),
                insert: "¯\\_(ツ)_/¯".into(),
                detail: String::new(),
            }])
        ));
        assert_eq!(prefs.suggestions(&[]).count(), 1);
        assert!(prefs.set(0, Pref::Picker(None)));
        assert!(prefs.forget(0));
        assert!(!prefs.forget(0));
        assert_eq!(prefs.picker(&[]).gif_insert, Some(false));
    }
}
