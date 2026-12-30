//! Streamer mode: what the window covers while it may be on someone else's
//! screen, and when.
//!
//! As Discord's, it comes on by hand (Settings, the keybind, the voice
//! panel's button) and by itself while this account shares its screen; and,
//! as Discord's detection of OBS, while a capture program runs, by the
//! names Settings lists. Plugins have a say too (`privacy.request`): one
//! holds it on as a capture program would, or keeps it off.
//!
//! Each detail has a switch. Messages, display names, avatars, statuses
//! and servers stay visible by default. Each detail takes one of four
//! levels ([`Level`]), the same for all
//! or its own: Soft and Strong blur, Hidden draws only shapes, Redacted
//! black bars and squares (`widgets::cover`). A peek shows what's under
//! the pointer while it rests there, off by default at Redacted.
//!
//! `layout.json` keeps the choices as `streamer_mode` ([`Prefs`]); the
//! window keeps what it found ([`Privacy`]); a view reads [`Shown`] from
//! its [`Ctx`].

use std::collections::BTreeMap;

use iced::{Color, Element, Task};

use crate::{app::App, app::Message, ctx::Ctx};
pub use yapfast_iced_kit::widgets::cover::Level;
use yapfast_iced_kit::widgets::cover::{self, Mark};

/// One detail streamer mode can hide, wherever it shows: a switch each in
/// Settings, with a level of its own when the person chose one for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Detail {
    /// A person's @username: on profile cards, in the reactions' list,
    /// the mention suggestions and the account card.
    Usernames,
    /// A person's display name, in the chat's author line, replies,
    /// mentions, the member and DM lists, the typing line and the header.
    DisplayNames,
    /// Avatars and the faces of DMs and groups.
    Avatars,
    /// What messages say, in DMs and in servers.
    Messages,
    /// A profile's bio, pronouns, connected accounts, notes, mutual
    /// servers and friends, member since and roles.
    Profiles,
    /// A person's custom status and what they're up to.
    Statuses,
    /// This account's email, phone number and details in Settings.
    Account,
    /// Invite links in messages and in the invite dialog.
    Invites,
    /// Server icons and names on the rail.
    Servers,
    /// What the DM list says under a name.
    DmPreviews,
    /// Desktop notifications' words and plugins' toasts.
    Notifications,
    /// What plugins mark private (a cell's `private`).
    Plugins,
}

impl Detail {
    pub const COUNT: usize = 12;
    pub const ALL: [Detail; Detail::COUNT] = [
        Detail::Usernames,
        Detail::DisplayNames,
        Detail::Avatars,
        Detail::Messages,
        Detail::Profiles,
        Detail::Statuses,
        Detail::Account,
        Detail::Invites,
        Detail::Servers,
        Detail::DmPreviews,
        Detail::Notifications,
        Detail::Plugins,
    ];

    /// Its name in `layout.json`, `privacy.state` and a cell's `private`.
    pub fn key(self) -> &'static str {
        match self {
            Detail::Usernames => "usernames",
            Detail::DisplayNames => "display_names",
            Detail::Avatars => "avatars",
            Detail::Messages => "messages",
            Detail::Profiles => "profiles",
            Detail::Statuses => "statuses",
            Detail::Account => "account",
            Detail::Invites => "invites",
            Detail::Servers => "servers",
            Detail::DmPreviews => "dm_previews",
            Detail::Notifications => "notifications",
            Detail::Plugins => "plugins",
        }
    }

    pub fn from_key(key: &str) -> Option<Detail> {
        Detail::ALL.into_iter().find(|detail| detail.key() == key)
    }

    /// Its switch's label in Settings.
    pub fn label(self) -> &'static str {
        match self {
            Detail::Usernames => "Usernames (@handle)",
            Detail::DisplayNames => "Display names",
            Detail::Avatars => "Avatars",
            Detail::Messages => "Messages",
            Detail::Profiles => "Profile details",
            Detail::Statuses => "Custom status",
            Detail::Account => "Email, phone and account",
            Detail::Invites => "Invite links",
            Detail::Servers => "Server names and icons",
            Detail::DmPreviews => "DM list previews",
            Detail::Notifications => "Notifications and toasts",
            Detail::Plugins => "What plugins mark private",
        }
    }

    /// What its switch says under the label.
    pub fn description(self) -> &'static str {
        match self {
            Detail::Usernames => {
                "Anyone's @username, on profiles, in reactions and suggestions, and yours on the account card. A display name that is the same as the username goes with it."
            }
            Detail::DisplayNames => {
                "Names and server tags in chat, previews, people lists and calls."
            }
            Detail::Avatars => {
                "People's pictures, and the faces of DMs and groups, drawn as a shape."
            }
            Detail::Messages => {
                "Messages, quotes, previews, edits, polls, files and media. New drafts stay visible."
            }
            Detail::Profiles => {
                "Bio, pronouns, connected accounts, notes, mutual servers and friends, member since and roles on profile cards."
            }
            Detail::Statuses => {
                "A person's custom status and what they're playing or listening to."
            }
            Detail::Account => {
                "Your email, phone number and account card in Settings, as Discord's Hide Personal Information does."
            }
            Detail::Invites => {
                "Invite links and codes. Plain previews and edits containing a link are covered in full."
            }
            Detail::Servers => "Server names, icons and tags in navigation. Off by default.",
            Detail::DmPreviews => "What the DM list says under each name.",
            Detail::Notifications => {
                "Desktop notifications say only that something came, and plugins' toasts are covered."
            }
            Detail::Plugins => "Anything a plugin draws and marks private.",
        }
    }

    /// Whether it is hidden when the person chose nothing: what points at
    /// a person or their private life, not what the chat says.
    fn on_by_default(self) -> bool {
        !matches!(
            self,
            Detail::DisplayNames
                | Detail::Avatars
                | Detail::Messages
                | Detail::Statuses
                | Detail::Servers
        )
    }

    fn place(self) -> usize {
        Detail::ALL
            .iter()
            .position(|detail| *detail == self)
            .unwrap_or_default()
    }
}

/// The capture programs looked for out of the box: OBS, Streamlabs,
/// XSplit and the common Linux recorders, by their process names.
pub const CAPTURE_APPS: [&str; 9] = [
    "obs",
    "obs64",
    "obs32",
    "streamlabs obs",
    "xsplit.core",
    "simplescreenrecorder",
    "kooha",
    "gpu-screen-recorder",
    "vokoscreenNG",
];

/// What `layout.json` keeps of streamer mode, as `streamer_mode`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Turned on by hand, and kept so until turned off.
    pub on: bool,
    /// On by itself while this account shares its screen.
    pub while_sharing: bool,
    /// On by itself while a program in [`Prefs::capture_apps`] runs.
    pub while_capturing: bool,
    pub capture_apps: Vec<String>,
    /// The level, 1 to 4, every surface without its own takes.
    pub level: u8,
    /// Each surface may take a level of its own ([`Prefs::levels`]).
    pub each: bool,
    /// Each surface's switch and own level, by its key; one absent takes
    /// its default and the shared level.
    pub covers: BTreeMap<String, bool>,
    pub levels: BTreeMap<String, u8>,
    /// The pointer resting on something covered shows it, and at Redacted
    /// too.
    pub peek: bool,
    pub peek_redacted: bool,
    /// How far Soft's and Strong's blurs reach, in pixels.
    pub soft_px: f32,
    pub strong_px: f32,
    /// Redacted's bars, `#rrggbb`.
    pub bar_colour: String,
    /// As Discord's Disable Sounds and Disable Notifications.
    pub silence_sounds: bool,
    pub silence_notifications: bool,
}

/// Soft's and Strong's default reach, and the most either takes.
pub const SOFT_PX: f32 = 4.0;
pub const STRONG_PX: f32 = 8.0;
pub const MOST_PX: f32 = 24.0;

impl Default for Prefs {
    fn default() -> Self {
        Self {
            on: false,
            while_sharing: true,
            while_capturing: false,
            capture_apps: CAPTURE_APPS.iter().map(|name| (*name).to_owned()).collect(),
            level: Level::Strong.number(),
            each: false,
            covers: BTreeMap::new(),
            levels: BTreeMap::new(),
            peek: true,
            peek_redacted: false,
            soft_px: SOFT_PX,
            strong_px: STRONG_PX,
            // A redacted document's ink: the owner's ask, and a setting.
            bar_colour: "#000000".to_owned(), // ytheme-ok the person picks it in Settings
            silence_sounds: false,
            silence_notifications: false,
        }
    }
}

impl Prefs {
    /// The shared level.
    pub fn level(&self) -> Level {
        Level::from_number(self.level).unwrap_or(Level::Strong)
    }

    /// Whether `surface` is covered while streamer mode is on.
    pub fn covers(&self, surface: Detail) -> bool {
        self.covers
            .get(surface.key())
            .copied()
            .unwrap_or_else(|| surface.on_by_default())
    }

    /// The level `surface` has of its own, if it has one and each may.
    pub fn own_level(&self, surface: Detail) -> Option<Level> {
        if !self.each {
            return None;
        }
        self.levels
            .get(surface.key())
            .and_then(|number| Level::from_number(*number))
    }

    /// The level `surface` is covered at.
    pub fn level_of(&self, surface: Detail) -> Level {
        self.own_level(surface).unwrap_or_else(|| self.level())
    }

    /// Redacted's ink, black when what's typed isn't a colour.
    pub fn bar(&self) -> Color {
        yapfast_core::themes::package::parse_colour(&self.bar_colour)
            .map_or(Color::BLACK, crate::themes::argb) // ytheme-ok the redaction ink's fallback
    }
}

/// What the window found and holds of streamer mode, beside the choices.
#[derive(Debug, Default)]
pub struct Privacy {
    /// The capture program found running, by its name.
    pub capturing: Option<String>,
    /// Turned off by hand while something turned it on by itself: off until
    /// none of those does any more.
    pub suppressed: bool,
    /// A scan for capture programs is under way.
    scanning: bool,
    /// Whether it was on when `settle` last looked, to tell when it turns
    /// on by itself.
    pub(crate) was_on: bool,
    /// The card saying it came on by itself, while it shows
    /// (`privacy_toast.rs`).
    pub toast: Option<crate::privacy_notice::Toast>,
    /// What the core was last told, as `privacy.state` says it.
    told: Option<serde_json::Value>,
}

impl Privacy {
    /// Check once before the first frame. Waiting for the periodic scan
    /// would show the unprotected window to an already running recorder.
    pub fn at_start(prefs: &Prefs) -> Self {
        Self {
            capturing: if prefs.while_capturing {
                running(&prefs.capture_apps)
            } else {
                None
            },
            ..Self::default()
        }
    }
}

/// Why streamer mode is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Why {
    pub hand: bool,
    pub sharing: bool,
    pub capturing: Option<String>,
    /// Plugins holding it on, and keeping it off: their names and reasons.
    pub plugins_on: Vec<(String, Option<String>)>,
    pub plugins_off: Vec<(String, Option<String>)>,
}

impl Why {
    /// Something other than the person's own switch turns it on.
    pub fn by_itself(&self) -> bool {
        self.sharing || self.capturing.is_some() || !self.plugins_on.is_empty()
    }

    /// Whether it's on: by hand always; by itself unless turned off by
    /// hand meanwhile or a plugin keeps it off.
    pub fn on(&self, suppressed: bool) -> bool {
        self.hand || (self.by_itself() && !suppressed && self.plugins_off.is_empty())
    }

    /// Its reasons, as `privacy.state` names them.
    fn names(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.hand {
            names.push("hand");
        }
        if self.sharing {
            names.push("sharing");
        }
        if self.capturing.is_some() {
            names.push("capture_app");
        }
        if !self.plugins_on.is_empty() {
            names.push("plugin");
        }
        names
    }
}

/// Why streamer mode would be on now.
pub fn why(app: &App) -> Why {
    let prefs = &app.layout.streamer_mode;
    #[cfg(feature = "plugins")]
    let (plugins_on, plugins_off) = {
        let asks = app.client.app.plugin_privacy();
        (asks.on, asks.off)
    };
    #[cfg(not(feature = "plugins"))]
    let (plugins_on, plugins_off) = (Vec::new(), Vec::new());
    Why {
        hand: prefs.on,
        sharing: prefs.while_sharing && app.client.state().voice.sharing.is_some(),
        capturing: app
            .privacy
            .capturing
            .clone()
            .filter(|_| prefs.while_capturing),
        plugins_on,
        plugins_off,
    }
}

/// Streamer mode as views read it: whether it's on and how each surface is
/// covered.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    pub on: bool,
    /// What turns it on now, whether it's on or not.
    pub reasons: Reasons,
    /// The drawing context is copied throughout the view. Store the common
    /// colours and blur settings once, with just a level per surface.
    base: Option<cover::Look>,
    peek_redacted: bool,
    levels: [Option<Level>; Detail::COUNT],
}

/// What turns streamer mode on, as Settings says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reasons {
    pub hand: bool,
    pub sharing: bool,
    pub capturing: bool,
    /// How many plugins hold it on, and keep it off.
    pub plugins_on: usize,
    pub plugins_off: usize,
    /// Turned off by hand while something turned it on by itself.
    pub suppressed: bool,
}

impl Shown {
    /// How `surface` is covered, if it is.
    pub fn look(&self, surface: Detail) -> Option<cover::Look> {
        let level = self.levels[surface.place()]?;
        let mut look = self.base?;
        look.level = level;
        if level == Level::Redacted {
            look.peek &= self.peek_redacted;
        }
        Some(look)
    }

    pub fn covers(&self, surface: Detail) -> bool {
        self.levels[surface.place()].is_some()
    }
}

thread_local! {
    /// The last [`shown`] worked out, for what draws without a [`Ctx`]
    /// (a plugin's cells, through `plugin_tree::Paint`).
    static CURRENT: std::cell::Cell<Shown> = std::cell::Cell::new(Shown::default());
}

/// Streamer mode as the window last worked it out.
#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only plugins' cells draw without a Ctx")
)]
pub fn current() -> Shown {
    CURRENT.with(std::cell::Cell::get)
}

/// What views read of streamer mode now; kept for [`current`].
pub fn shown(app: &App) -> Shown {
    let shown = work_out(app);
    CURRENT.with(|current| current.set(shown));
    shown
}

fn work_out(app: &App) -> Shown {
    let why = why(app);
    let reasons = Reasons {
        hand: why.hand,
        sharing: why.sharing,
        capturing: why.capturing.is_some(),
        plugins_on: why.plugins_on.len(),
        plugins_off: why.plugins_off.len(),
        suppressed: app.privacy.suppressed,
    };
    if !why.on(app.privacy.suppressed) {
        return Shown {
            reasons,
            ..Shown::default()
        };
    }
    let prefs = &app.layout.streamer_mode;
    Shown {
        on: true,
        reasons,
        base: Some(look(prefs, Level::Soft, &app.theme, app.device_scale())),
        peek_redacted: prefs.peek_redacted,
        levels: Detail::ALL.map(|surface| prefs.covers(surface).then(|| prefs.level_of(surface))),
    }
}

/// How a cover at `level` draws, by the choices.
pub fn look(prefs: &Prefs, level: Level, theme: &crate::theme::Theme, scale: f32) -> cover::Look {
    cover::Look {
        level,
        peek: prefs.peek && (level != Level::Redacted || prefs.peek_redacted),
        blurs: !crate::renderer::gpu(),
        scale,
        soft: prefs.soft_px.clamp(1.0, MOST_PX),
        strong: prefs.strong_px.clamp(1.0, MOST_PX),
        shape: crate::style::faded(theme.muted, 0.55),
        bar: prefs.bar(),
    }
}

impl<'a> Ctx<'a> {
    /// `child` under streamer mode's cover for `surface`, or as it is.
    pub fn cover(
        self,
        surface: Detail,
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        match self.privacy.look(surface) {
            Some(look) => cover::cover(child, look).into(),
            None => child.into(),
        }
    }

    /// Room names identify people in direct conversations.
    pub fn cover_dm(
        self,
        direct: bool,
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        if direct {
            self.cover(Detail::DisplayNames, child)
        } else {
            child.into()
        }
    }

    /// Room subtitles can be a server name or just a label like “Direct message”.
    pub fn cover_server(
        self,
        names_server: bool,
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        if names_server {
            self.cover(Detail::Servers, child)
        } else {
            child.into()
        }
    }

    /// Text and rich content belonging to a message, wherever it appears.
    pub fn cover_message(self, child: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        self.cover(Detail::Messages, child)
    }

    /// Plain previews have lost the markdown spans that hide invites and mentions.
    /// Keep the invite cover even if Messages is off or allows a peek.
    pub fn cover_preview(
        self,
        words: &str,
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        self.cover_message(self.cover_plain(words, child))
    }

    /// The same invite and name covers for a plain line inside a message
    /// that already has its own Messages cover.
    pub fn cover_plain(
        self,
        words: &str,
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let mut child = child.into();
        if self.privacy.covers(Detail::Invites) && contains_invite(words) {
            child = self.cover(Detail::Invites, child);
        }
        if self.privacy.covers(Detail::DisplayNames) && words.contains('@') {
            child = self.cover(Detail::DisplayNames, child);
        }
        child
    }

    /// The editor holds the original message, including any invite codes.
    pub fn cover_edit(self, field: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let mut field = field.into();
        if self.privacy.covers(Detail::Invites) && self.composer.edit.any_line(contains_invite) {
            field = self.private_shape(Detail::Invites, field, 4.0);
        }
        self.private_shape(Detail::Messages, field, 4.0)
    }

    /// A face or a picture under the cover for `detail`, which takes it
    /// whole, corners `radius` round, where it draws shapes; as it is
    /// otherwise.
    pub fn private_shape(
        self,
        detail: Detail,
        child: impl Into<Element<'a, Message>>,
        radius: f32,
    ) -> Element<'a, Message> {
        self.cover(detail, self.private_mark(detail, child, radius))
    }

    /// A face or a picture marked as a shape for a cover above it (the
    /// tile's, on the rail), while streamer mode covers `detail`.
    pub fn private_mark(
        self,
        detail: Detail,
        child: impl Into<Element<'a, Message>>,
        radius: f32,
    ) -> Element<'a, Message> {
        if self.privacy.covers(detail) {
            cover::mark(child, Mark::Shape(radius))
        } else {
            child.into()
        }
    }

    /// `child` under the cover of the first of `details` that is covered,
    /// or as it is.
    pub fn cover_any(
        self,
        details: &[Detail],
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        match details.iter().find(|detail| self.privacy.covers(**detail)) {
            Some(detail) => self.cover(*detail, child),
            None => child.into(),
        }
    }

    /// A person's name under the cover: their display name's, and their
    /// username's too when that is the name shown (a name that is the
    /// handle is the username).
    pub fn cover_name(
        self,
        name: &str,
        username: Option<&str>,
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        self.cover(self.name_detail(name, username), child)
    }

    /// Which detail covers `name`: display names, or usernames when the
    /// name is the person's username.
    pub fn name_detail(self, name: &str, username: Option<&str>) -> Detail {
        if self.privacy.covers(Detail::Usernames)
            && !self.privacy.covers(Detail::DisplayNames)
            && username.is_some_and(|handle| same_name(handle, name))
        {
            Detail::Usernames
        } else {
            Detail::DisplayNames
        }
    }
}

const INVITE_HOSTS: [&str; 3] = [
    "discord.gg/",
    "discord.com/invite/",
    "discordapp.com/invite/",
];

/// Quotes can include a bare URL anywhere, including inside punctuation.
pub fn contains_invite(words: &str) -> bool {
    words
        .as_bytes()
        .iter()
        .enumerate()
        .any(|(i, byte)| matches!(byte, b'd' | b'D') && starts_invite(&words.as_bytes()[i..]))
}

/// Whether a display name and a username are the same, as people write
/// them: no `@`, any case.
pub fn same_name(a: &str, b: &str) -> bool {
    let strip = |text: &str| text.trim().trim_start_matches('@').to_lowercase();
    !a.trim().is_empty() && strip(a) == strip(b)
}

/// A markdown link's target. Check the host without allocating a
/// lowercase copy of each text run on every frame.
pub fn is_invite(link: &str) -> bool {
    let mut bare = link.as_bytes();
    for prefix in ["https://", "http://", "www."] {
        if bare
            .get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix.as_bytes()))
        {
            bare = &bare[prefix.len()..];
        }
    }
    starts_invite(bare)
}

fn starts_invite(bytes: &[u8]) -> bool {
    INVITE_HOSTS.iter().any(|host| {
        bytes
            .get(..host.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(host.as_bytes()))
    })
}

// ---------------------------------------------------------------------------
// Changes

/// What changes streamer mode, from Settings, its buttons and the scan.
#[derive(Clone, Debug)]
pub enum Event {
    /// On by hand, or off (until whatever turned it on stops).
    Toggle,
    Set(Change),
    /// Time to look for capture programs, and what was found.
    Scan,
    Scanned(Option<String>),
    /// The pill on the account card: a menu to turn it off or open its
    /// settings.
    Menu,
    /// The toast's X, or its Turn off having been pressed.
    Dismiss,
    /// The toast's clock, and its frames while it comes or goes.
    Tick,
}

/// A choice in Settings.
#[derive(Clone, Debug)]
pub enum Change {
    WhileSharing(bool),
    WhileCapturing(bool),
    /// The capture programs' list, as typed, one per line or comma.
    CaptureApps(String),
    Level(Level),
    /// Each surface may have a level of its own.
    Each(bool),
    Cover(Detail, bool),
    /// A surface's own level, or none to take the shared one.
    SurfaceLevel(Detail, Option<Level>),
    Peek(bool),
    PeekRedacted(bool),
    /// A blur's reach as it's dragged, Soft's or Strong's.
    Reach {
        strong: bool,
        px: u32,
    },
    BarColour(String),
    SilenceSounds(bool),
    SilenceNotifications(bool),
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Toggle => {
            toggle(app);
            Task::none()
        }
        Event::Set(change) => {
            let capture = matches!(
                change,
                Change::WhileCapturing(true) | Change::CaptureApps(_)
            );
            set(app, change);
            // A look at once, not at the next tick.
            if capture { scan(app) } else { Task::none() }
        }
        Event::Scan => scan(app),
        Event::Scanned(found) => {
            app.privacy.scanning = false;
            app.privacy.capturing = found;
            Task::none()
        }
        Event::Menu => crate::privacy_notice::open_menu(app),
        Event::Dismiss => {
            crate::privacy_notice::dismiss(app);
            Task::none()
        }
        Event::Tick => {
            crate::privacy_notice::tick(app);
            Task::none()
        }
    }
}

/// Turns streamer mode on by hand, or off: a hand's off also holds it off
/// against whatever turned it on by itself, until that stops.
pub fn toggle(app: &mut App) {
    let why = why(app);
    let prefs = &mut app.layout.streamer_mode;
    if why.on(app.privacy.suppressed) {
        prefs.on = false;
        app.privacy.suppressed = why.by_itself();
    } else {
        prefs.on = true;
        app.privacy.suppressed = false;
    }
    keep(app);
}

fn keep(app: &App) {
    crate::layout::store(
        app.client.root(),
        "streamer_mode",
        &app.layout.streamer_mode,
    );
}

fn set(app: &mut App, change: Change) {
    let prefs = &mut app.layout.streamer_mode;
    match change {
        Change::WhileSharing(on) => prefs.while_sharing = on,
        Change::WhileCapturing(on) => {
            prefs.while_capturing = on;
            if !on {
                app.privacy.capturing = None;
            }
        }
        Change::CaptureApps(typed) => {
            prefs.capture_apps = typed
                .split([',', '\n'])
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect();
            if let Some(settings) = app.win.settings.get_mut() {
                settings.capture_names = typed;
            }
        }
        Change::Level(level) => prefs.level = level.number(),
        Change::Each(on) => prefs.each = on,
        Change::Cover(surface, on) => {
            if on == surface.on_by_default() {
                prefs.covers.remove(surface.key());
            } else {
                prefs.covers.insert(surface.key().to_owned(), on);
            }
        }
        Change::SurfaceLevel(surface, level) => match level {
            Some(level) => {
                prefs
                    .levels
                    .insert(surface.key().to_owned(), level.number());
            }
            None => {
                prefs.levels.remove(surface.key());
            }
        },
        Change::Peek(on) => prefs.peek = on,
        Change::PeekRedacted(on) => prefs.peek_redacted = on,
        Change::Reach { strong, px } => {
            let px = (px as f32).clamp(1.0, MOST_PX);
            if strong {
                prefs.strong_px = px;
            } else {
                prefs.soft_px = px;
            }
        }
        Change::BarColour(typed) => prefs.bar_colour = typed,
        Change::SilenceSounds(on) => prefs.silence_sounds = on,
        Change::SilenceNotifications(on) => prefs.silence_notifications = on,
    }
    keep(app);
}

// ---------------------------------------------------------------------------
// Capture programs

/// Looks for the capture programs off the window's thread, one look at a
/// time.
fn scan(app: &mut App) -> Task<Message> {
    let prefs = &app.layout.streamer_mode;
    if !prefs.while_capturing || app.privacy.scanning {
        return Task::none();
    }
    app.privacy.scanning = true;
    let names = prefs.capture_apps.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || running(&names))
                .await
                .ok()
                .flatten()
        },
        |found| Message::Privacy(Event::Scanned(found)),
    )
}

/// How often capture programs are looked for while that's on.
pub const SCAN_EVERY: std::time::Duration = std::time::Duration::from_secs(3); // ytheme-ok a polling interval, not motion

/// Whether a process named `process` is the capture program `name`: the
/// same name, any case, with or without `.exe`; Linux keeps only a name's
/// first 15 bytes, which match too.
fn is_named(process: &str, name: &str) -> bool {
    let strip = |name: &str| {
        let name = name.trim();
        name.strip_suffix(".exe")
            .or_else(|| name.strip_suffix(".EXE"))
            .unwrap_or(name)
            .to_lowercase()
    };
    let (process, name) = (strip(process), strip(name));
    if name.is_empty() {
        return false;
    }
    process == name || (process.len() == 15 && name.starts_with(&process))
}

/// The first of `names` running now, by the name it was listed under.
#[cfg(target_os = "linux")]
fn running(names: &[String]) -> Option<String> {
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let file = entry.file_name();
        if !file
            .to_str()
            .is_some_and(|pid| pid.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let Ok(process) = std::fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        if let Some(name) = names.iter().find(|name| is_named(&process, name)) {
            return Some(name.clone());
        }
    }
    None
}

/// The first of `names` running now, by the name it was listed under.
#[cfg(not(target_os = "linux"))]
fn running(names: &[String]) -> Option<String> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system.processes().values().find_map(|process| {
        let process = process.name().to_string_lossy();
        names.iter().find(|name| is_named(&process, name)).cloned()
    })
}

// ---------------------------------------------------------------------------
// Telling plugins

/// Streamer mode as `privacy.state` says it.
pub fn state(app: &App) -> serde_json::Value {
    let why = why(app);
    let on = why.on(app.privacy.suppressed);
    let prefs = &app.layout.streamer_mode;
    let surfaces: serde_json::Map<String, serde_json::Value> = Detail::ALL
        .into_iter()
        .filter(|surface| on && prefs.covers(*surface))
        .map(|surface| {
            (
                surface.key().to_owned(),
                serde_json::Value::from(prefs.level_of(surface).number()),
            )
        })
        .collect();
    serde_json::json!({
        "on": on,
        "why": if on { why.names() } else { Vec::new() },
        "level": prefs.level().number(),
        "surfaces": surfaces,
        "sounds_silenced": on && prefs.silence_sounds,
        "notifications_silenced": on && prefs.silence_notifications,
    })
}

/// After each message: when what plugins would hear of streamer mode
/// changed, the core is told, and tells them. A hand's off that held it off
/// lets go once nothing turns it on by itself.
pub fn settle(app: &mut App) {
    let why = why(app);
    if app.privacy.suppressed && !why.by_itself() {
        app.privacy.suppressed = false;
    }
    crate::privacy_notice::follow(app, &why);
    let state = state(app);
    if app.privacy.told.as_ref() == Some(&state) {
        return;
    }
    #[cfg(feature = "plugins")]
    app.client.app.plugins_privacy(state.clone());
    app.privacy.told = Some(state);
}

/// Whether sounds are silenced now, as Discord's Disable Sounds.
pub fn sounds_silenced(app: &App) -> bool {
    app.layout.streamer_mode.silence_sounds && why(app).on(app.privacy.suppressed)
}

/// Whether notifications are kept back now, as Discord's Disable
/// Notifications; and whether those shown say only that something came.
pub fn notifications(app: &App) -> (bool, bool) {
    let prefs = &app.layout.streamer_mode;
    if !why(app).on(app.privacy.suppressed) {
        return (false, false);
    }
    (
        prefs.silence_notifications,
        prefs.covers(Detail::Notifications),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_programs_match_by_name_any_case_and_cut_as_linux_cuts() {
        assert!(is_named("obs\n", "obs"));
        assert!(is_named("OBS64.exe", "obs64"));
        assert!(is_named("gpu-screen-reco", "gpu-screen-recorder"));
        assert!(!is_named("obsidian", "obs"));
        assert!(!is_named("kooha", ""));
    }

    #[test]
    fn a_hand_wins_and_a_plugin_keeping_it_off_wins_over_the_rest() {
        let sharing = Why {
            sharing: true,
            ..Why::default()
        };
        assert!(sharing.on(false));
        assert!(!sharing.on(true), "turned off by hand while sharing");
        let kept_off = Why {
            plugins_off: vec![("P".into(), None)],
            ..sharing
        };
        assert!(!kept_off.on(false));
        let by_hand = Why {
            hand: true,
            ..kept_off
        };
        assert!(by_hand.on(true));
        assert!(!Why::default().on(false));
    }

    /// What points at a person or their private life is hidden out of the
    /// box, and what the chat says, names, faces, statuses and the rail
    /// are not.
    #[test]
    fn details_default_to_what_points_at_a_person() {
        let prefs = Prefs::default();
        let hidden: Vec<&str> = Detail::ALL
            .into_iter()
            .filter(|detail| prefs.covers(*detail))
            .map(Detail::key)
            .collect();
        assert_eq!(
            hidden,
            [
                "usernames",
                "profiles",
                "account",
                "invites",
                "dm_previews",
                "notifications",
                "plugins"
            ]
        );
        for detail in Detail::ALL {
            assert_eq!(Detail::from_key(detail.key()), Some(detail));
            assert_eq!(prefs.level_of(detail), Level::Strong);
        }
        let prefs: Prefs = serde_json::from_str(
            r#"{ "level": 4, "each": true, "levels": { "profiles": 1 }, "covers": { "servers": true, "messages": true } }"#,
        )
        .unwrap();
        assert_eq!(prefs.level_of(Detail::Usernames), Level::Redacted);
        assert_eq!(prefs.level_of(Detail::Profiles), Level::Soft);
        assert!(prefs.covers(Detail::Servers) && prefs.covers(Detail::Messages));
        assert!(prefs.while_sharing, "defaults fill what's absent");
    }

    #[test]
    fn names_and_usernames_are_the_same_as_people_write_them() {
        assert!(same_name("riley.dev", "Riley.Dev"));
        assert!(same_name("@riley", "riley"));
        assert!(!same_name("Riley", "riley.dev"));
        assert!(!same_name("", ""));
    }

    #[test]
    fn invites_in_links_and_plain_previews() {
        assert!(is_invite("https://discord.gg/abc123"));
        assert!(is_invite("https://discord.com/invite/xyz"));
        assert!(!is_invite("https://example.com/discord.gg/x"));
        assert!(contains_invite("Join <https://DISCORD.GG/abc> today"));
        assert!(contains_invite("→ discordapp.com/invite/test"));
        assert!(!contains_invite("Join us on Discord."));
    }

    /// The marker's reach: covers stay covered whatever a person types.
    #[test]
    fn reaches_and_levels_are_held_to_what_draws() {
        let prefs: Prefs =
            serde_json::from_str(r#"{ "level": 9, "each": true, "levels": { "dms": 0 } }"#)
                .unwrap();
        assert_eq!(prefs.level(), Level::Strong);
        assert_eq!(prefs.level_of(Detail::Messages), Level::Strong);
        assert_eq!(prefs.bar(), Color::BLACK);
    }
}
