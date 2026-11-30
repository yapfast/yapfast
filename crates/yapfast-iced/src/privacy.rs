//! Streamer mode: what the window covers while it may be on someone else's
//! screen, and when.
//!
//! As Discord's, it comes on by hand (Settings, the keybind, the voice
//! panel's button) and by itself while this account shares its screen; and,
//! as Discord's detection of OBS, while a capture program runs, by the
//! names Settings lists. Plugins have a say too (`privacy.request`): one
//! holds it on as a capture program would, or keeps it off.
//!
//! What it covers are surfaces, each a switch (all on but the server rail,
//! which Discord leaves alone too): DM rows, what DMs say, the member list,
//! this account's own details, notifications and plugins' toasts, the
//! rail's servers, invite links, connected accounts, and what plugins mark
//! private. Each covers at one of four levels ([`Level`]), the same for all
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

/// Something streamer mode covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Surface {
    /// The DM list's rows: faces, names and what they're up to.
    Dms,
    /// What's said in DMs and group DMs: the messages and their authors.
    DmMessages,
    /// The member list's rows.
    Members,
    /// This account's email, phone and details in Settings, and its card.
    Account,
    /// Desktop notifications' words and plugins' toasts.
    Notifications,
    /// The server rail's icons and names.
    Servers,
    /// Invite links in messages and the invite dialog's link.
    Invites,
    /// Connected accounts on profiles.
    Connections,
    /// What plugins mark private (a cell's `private`).
    Plugins,
}

impl Surface {
    pub const ALL: [Surface; 9] = [
        Surface::Dms,
        Surface::DmMessages,
        Surface::Members,
        Surface::Account,
        Surface::Notifications,
        Surface::Servers,
        Surface::Invites,
        Surface::Connections,
        Surface::Plugins,
    ];

    /// Its name in `layout.json`, `privacy.state` and a cell's `private`.
    pub fn key(self) -> &'static str {
        match self {
            Surface::Dms => "dms",
            Surface::DmMessages => "dm_messages",
            Surface::Members => "members",
            Surface::Account => "account",
            Surface::Notifications => "notifications",
            Surface::Servers => "servers",
            Surface::Invites => "invites",
            Surface::Connections => "connections",
            Surface::Plugins => "plugins",
        }
    }

    pub fn from_key(key: &str) -> Option<Surface> {
        Surface::ALL
            .into_iter()
            .find(|surface| surface.key() == key)
    }

    /// Its switch's label in Settings.
    pub fn label(self) -> &'static str {
        match self {
            Surface::Dms => "DM list",
            Surface::DmMessages => "Messages in DMs",
            Surface::Members => "Member list",
            Surface::Account => "Your account details",
            Surface::Notifications => "Notifications and toasts",
            Surface::Servers => "Servers on the rail",
            Surface::Invites => "Invite links",
            Surface::Connections => "Connected accounts",
            Surface::Plugins => "What plugins mark private",
        }
    }

    /// What its switch says under the label.
    pub fn description(self) -> &'static str {
        match self {
            Surface::Dms => "Faces, names and what people are up to in the DM list.",
            Surface::DmMessages => {
                "What's said in DMs and group DMs, with who said it. Server channels stay as they are."
            }
            Surface::Members => "Faces and names in a server's member list.",
            Surface::Account => {
                "Your email, phone number and account card in Settings, as Discord's Hide Personal Information does."
            }
            Surface::Notifications => {
                "Desktop notifications say only that something came, and plugins' toasts are covered."
            }
            Surface::Servers => {
                "Server icons and their names on the rail. Off by default, as Discord leaves them."
            }
            Surface::Invites => {
                "Invite links in messages and in the invite dialog, as Discord's Hide Instant Invite Links does."
            }
            Surface::Connections => "The accounts people connected, on their profiles.",
            Surface::Plugins => "Anything a plugin draws and marks private.",
        }
    }

    fn on_by_default(self) -> bool {
        self != Surface::Servers
    }

    fn place(self) -> usize {
        Surface::ALL
            .iter()
            .position(|surface| *surface == self)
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
    /// The strip over the conversation saying it's on, with a button off.
    pub banner: bool,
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
            banner: true,
        }
    }
}

impl Prefs {
    /// The shared level.
    pub fn level(&self) -> Level {
        Level::from_number(self.level).unwrap_or(Level::Strong)
    }

    /// Whether `surface` is covered while streamer mode is on.
    pub fn covers(&self, surface: Surface) -> bool {
        self.covers
            .get(surface.key())
            .copied()
            .unwrap_or_else(|| surface.on_by_default())
    }

    /// The level `surface` has of its own, if it has one and each may.
    pub fn own_level(&self, surface: Surface) -> Option<Level> {
        if !self.each {
            return None;
        }
        self.levels
            .get(surface.key())
            .and_then(|number| Level::from_number(*number))
    }

    /// The level `surface` is covered at.
    pub fn level_of(&self, surface: Surface) -> Level {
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
    /// What the core was last told, as `privacy.state` says it.
    told: Option<serde_json::Value>,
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
    /// Each surface's look by its place in [`Surface::ALL`]; none for one
    /// shown as it is.
    looks: [Option<cover::Look>; 9],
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
    pub fn look(&self, surface: Surface) -> Option<cover::Look> {
        self.looks[surface.place()]
    }

    pub fn covers(&self, surface: Surface) -> bool {
        self.looks[surface.place()].is_some()
    }
}

thread_local! {
    /// The last [`shown`] worked out, for what draws without a [`Ctx`]
    /// (a plugin's cells, through `plugin_tree::Paint`).
    static CURRENT: std::cell::Cell<Shown> = const { std::cell::Cell::new(Shown {
        on: false,
        reasons: Reasons {
            hand: false,
            sharing: false,
            capturing: false,
            plugins_on: 0,
            plugins_off: 0,
            suppressed: false,
        },
        looks: [None; 9],
    }) };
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
    let theme = &app.theme;
    let mut shown = Shown {
        on: true,
        reasons,
        ..Shown::default()
    };
    for surface in Surface::ALL {
        if prefs.covers(surface) {
            shown.looks[surface.place()] = Some(look(
                prefs,
                prefs.level_of(surface),
                theme,
                app.device_scale(),
            ));
        }
    }
    shown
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
        surface: Surface,
        child: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        match self.privacy.look(surface) {
            Some(look) => cover::cover(child, look).into(),
            None => child.into(),
        }
    }

    /// A face or a picture the cover takes whole, corners `radius` round,
    /// while streamer mode is on; as it is otherwise.
    pub fn private_shape(
        self,
        child: impl Into<Element<'a, Message>>,
        radius: f32,
    ) -> Element<'a, Message> {
        if self.privacy.on {
            cover::mark(child, Mark::Shape(radius))
        } else {
            child.into()
        }
    }
}

/// An invite link as streamer mode shows it while it covers invites: the
/// address's start, the code gone.
pub fn hidden_invite(link: &str) -> Option<String> {
    let lower = link.to_ascii_lowercase();
    let bare = lower
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    let host = [
        "discord.gg/",
        "discord.com/invite/",
        "discordapp.com/invite/",
    ]
    .into_iter()
    .find(|host| bare.starts_with(host))?;
    Some(format!(
        "{host}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}"
    ))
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
    Cover(Surface, bool),
    /// A surface's own level, or none to take the shared one.
    SurfaceLevel(Surface, Option<Level>),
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
    Banner(bool),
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
        Change::Banner(on) => prefs.banner = on,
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
    let mut system = System::new();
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
    let surfaces: serde_json::Map<String, serde_json::Value> = Surface::ALL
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
    if app.privacy.suppressed && !why(app).by_itself() {
        app.privacy.suppressed = false;
    }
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
        prefs.covers(Surface::Notifications),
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

    #[test]
    fn surfaces_default_on_but_the_rail() {
        let prefs = Prefs::default();
        for surface in Surface::ALL {
            assert_eq!(prefs.covers(surface), surface != Surface::Servers);
            assert_eq!(Surface::from_key(surface.key()), Some(surface));
            assert_eq!(prefs.level_of(surface), Level::Strong);
        }
        let prefs: Prefs = serde_json::from_str(
            r#"{ "level": 4, "each": true, "levels": { "members": 1 }, "covers": { "servers": true } }"#,
        )
        .unwrap();
        assert_eq!(prefs.level_of(Surface::Dms), Level::Redacted);
        assert_eq!(prefs.level_of(Surface::Members), Level::Soft);
        assert!(prefs.covers(Surface::Servers));
        assert!(prefs.while_sharing, "defaults fill what's absent");
    }

    #[test]
    fn invite_links_lose_their_code() {
        assert_eq!(
            hidden_invite("https://discord.gg/abc123").as_deref(),
            Some("discord.gg/\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}")
        );
        assert!(hidden_invite("https://discord.com/invite/xyz").is_some());
        assert!(hidden_invite("https://example.com/discord.gg/x").is_none());
    }

    /// The marker's reach: covers stay covered whatever a person types.
    #[test]
    fn reaches_and_levels_are_held_to_what_draws() {
        let prefs: Prefs =
            serde_json::from_str(r#"{ "level": 9, "each": true, "levels": { "dms": 0 } }"#)
                .unwrap();
        assert_eq!(prefs.level(), Level::Strong);
        assert_eq!(prefs.level_of(Surface::Dms), Level::Strong);
        assert_eq!(prefs.bar(), Color::BLACK);
    }
}
