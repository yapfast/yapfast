//! Settings, with its Discord look: a card over the dimmed window, the
//! sections down its left under the account and a search, which build this
//! is at their foot, and the chosen section's page on the right under its
//! title and the close button. Escape, the close button or a click outside
//! closes it.
//!
//! It's a screen on the contract `docs/client/structure.md` describes: its
//! state ([`Settings`]) lives in the app's slot only while it's open, and
//! closing it lets go of the theme editor, the camera being tried, the
//! microphone's gate meter and whatever the pages made. Its updates work
//! through a [`Cx`]: what the pages change is kept at once in
//! `layout.json` and handed to the core; what others show of it is told
//! with [`Request::Changed`]. Its view reads a [`Ctx`]. The window's theme
//! follows [`Settings::preview`] while the editor is open, and its videos
//! the camera being tried. The pages are built of the form kit
//! (`form.rs`); each page's module holds its view and what its controls
//! do.

mod appearance;
mod catalog;
pub use catalog::{Card, Found, Key};
mod desktop_icons;
mod font;
pub mod keybinds;
mod pages;
#[cfg(test)]
pub use pages::AccountEvent;
pub(crate) mod theme_creator;
mod theme_keys;
pub(crate) mod theme_marketplace;
mod theme_page;
pub use theme_keys::ThemeKey;
pub use theme_page::trial_banner;
pub mod updates;

#[cfg(test)]
pub use pages::AppsEvent;
pub use pages::sounds::{Event as SoundsEvent, discords_downloaded};
pub use pages::{
    block_game, entrance_pictures, message_size, open_detected_games_menu, system_motion,
};
pub mod voice;

use crate::widgets::scroll_view;
use iced::{
    Alignment, Color, Element, Length, Task,
    widget::{Space, button, column, container, row, text},
};
use yapfast_core::application::{Action, AppState};
use yapfast_core::i18n::{self, later, tr};
use yapfast_core::new_tags::{self, Page as NewPage};

use crate::{
    app::Message,
    controls::{self, bar},
    ctx::{self, Ctx, Cx, Focus, Request, Screen},
    desktop::Autostart,
    fonts::BOLD,
    form,
    pictures::Icon,
    slot::{Closes, Why},
    style::scrollbar,
    theme::Theme,
};

use appearance::Editor;
#[cfg(all(test, feature = "plugins"))]
pub use pages::BringEvent;
#[cfg(all(test, feature = "plugins"))]
pub use pages::DevTab;
#[cfg(all(test, feature = "plugins"))]
pub use pages::MarketSort;
#[cfg(feature = "plugins")]
pub use pages::PluginEvent;
#[cfg(feature = "plugins")]
pub use pages::Tab as PluginTab;
#[cfg(all(test, feature = "plugins"))]
pub use pages::found_settings;
#[cfg(feature = "plugins")]
pub use pages::{page_pictures, search_field};

#[cfg(test)]
pub(crate) use appearance::{COLOUR_CODE as THEME_COLOUR_CODE, Event as ThemeEvent};
pub(crate) use font::FontEvent;

/// What a theme editor's change sends.
#[cfg(test)]
pub fn appearance_event(event: ThemeEvent) -> Message {
    crate::app::settings(Event::Theme(event))
}

/// What a preference's change sends.
#[cfg(test)]
pub fn pref_message(pref: Pref) -> Message {
    crate::app::settings(Event::Pref(pref))
}
#[cfg(test)]
pub(crate) use pages::Pref;

/// What a Font event sends.
#[cfg(test)]
pub fn font_message(event: FontEvent) -> Message {
    crate::app::settings(Event::Font(event))
}

/// How far the card sits in from the window's edges, and the sections'
/// column's width.
const MARGIN: f32 = 72.0;
const NAV: f32 = 266.0;
/// A section's row in the column, the page's header over it.
const NAV_ROW: f32 = 40.0;
const HEADER: f32 = 48.0;
/// The theme editor's column, wider than a page's, and Profiles', which has
/// its preview beside the form.
const EDITOR_COLUMN: f32 = 960.0;

/// The search's field, the page's scrollable, and the row a search led
/// to.
pub const SEARCH: &str = "settings-search";
pub const PAGE: &str = "settings-page";
const FOUND: &str = "settings-found";
/// A page's room over its first card, and over a found row scrolled to.
const PAGE_TOP: f32 = 24.0;
/// A dropdown at a row's end.
const END: f32 = 200.0;

/// The authorized apps' icons, while Connected Apps shows.
pub fn connected_apps_pictures(app: &crate::app::App) -> Vec<String> {
    let open = app
        .win
        .settings
        .get()
        .is_some_and(|settings| settings.section() == Section::ConnectedApps);
    if !open {
        return Vec::new();
    }
    app.client
        .state()
        .connected_apps
        .apps
        .iter()
        .filter_map(|app| app.icon.clone())
        .collect()
}

/// How many plugin settings the search lists before it says how many more.
#[cfg(feature = "plugins")]
const PLUGIN_RESULTS: usize = 40;

/// Scrolls the page's scrollable back to its top: a page that opens
/// starts there, as Discord's do.
fn to_top<T: Send + 'static>() -> Task<T> {
    iced::widget::operation::snap_to(
        iced::widget::Id::new(PAGE),
        iced::widget::scrollable::RelativeOffset::START,
    )
}

/// One of Settings' sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Account,
    Profiles,
    Voice,
    Messages,
    LanguageTime,
    Accessibility,
    Notifications,
    Discord,
    Sounds,
    Advanced,
    Appearance,
    Themes,
    Window,
    Games,
    Overlay,
    ConnectedApps,
    Keybinds,
    /// The plugin system: the plugins installed, and running them.
    Plugins,
    /// What streamer mode covers, how, and when it comes on.
    StreamerMode,
    About,
}

impl Section {
    /// The section by the name plugins give it (`ui.open_page`'s
    /// `settings/<section>`), none for a name that isn't one.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "account" => Section::Account,
            "voice" => Section::Voice,
            "messages" => Section::Messages,
            "accessibility" => Section::Accessibility,
            "notifications" => Section::Notifications,
            "discord" => Section::Discord,
            "sounds" => Section::Sounds,
            "advanced" => Section::Advanced,
            "appearance" => Section::Appearance,
            "themes" => Section::Themes,
            "games" => Section::Games,
            "overlay" => Section::Overlay,
            "keybinds" => Section::Keybinds,
            "plugins" => Section::Plugins,
            "about" => Section::About,
            _ => return None,
        })
    }

    /// The page as NEW tags name it, for those with tagged settings.
    fn page(self) -> Option<NewPage> {
        match self {
            Section::About => Some(NewPage::About),
            _ => None,
        }
    }

    /// The page's title in the header.
    fn title(self) -> &'static str {
        match self {
            Section::Account => tr("My Account"),
            Section::Profiles => tr("Profiles"),
            Section::Voice => tr("Voice & Video"),
            Section::Messages => tr("Messages"),
            Section::LanguageTime => tr("Language & Time"),
            Section::Accessibility => tr("Accessibility"),
            Section::Notifications => tr("Notifications"),
            Section::Discord => "Discord",
            Section::Sounds => tr("Sounds"),
            Section::Advanced => tr("Advanced"),
            Section::Appearance => tr("Appearance"),
            Section::Themes => tr("Themes"),
            Section::Window => tr("Window"),
            Section::Games => tr("Game Activity"),
            Section::Overlay => tr("Game Overlay"),
            Section::ConnectedApps => tr("Connected Apps"),
            Section::Keybinds => tr("Keybinds"),
            Section::Plugins => tr("Plugins"),
            Section::StreamerMode => tr("Streamer Mode"),
            Section::About => tr("About"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Section::Account => Icon::User,
            Section::Profiles => Icon::UserPen,
            Section::Voice => Icon::Mic,
            Section::Messages => Icon::MessageCircle,
            Section::LanguageTime => Icon::Clock,
            Section::Accessibility => Icon::Accessibility,
            Section::Notifications => Icon::Bell,
            Section::Discord => Icon::Discord,
            Section::Sounds => Icon::Volume,
            Section::Advanced => Icon::Settings,
            Section::Appearance => Icon::Palette,
            Section::Themes => Icon::Brush,
            Section::Window => Icon::Maximize,
            Section::Games => Icon::Play,
            Section::Overlay => Icon::Gamepad,
            Section::ConnectedApps => Icon::Chain,
            Section::Keybinds => Icon::Keyboard,
            Section::Plugins => Icon::Plugins,
            Section::StreamerMode => Icon::EyeOff,
            Section::About => Icon::Help,
        }
    }
}

/// The column's groups and their sections: the account and what Discord
/// keeps for it, how the app behaves, how it looks, and the computer's
/// side of it.
const GROUPS: [(&str, &[Section]); 4] = [
    (
        later("Account"),
        &[
            Section::Account,
            Section::Profiles,
            Section::Discord,
            Section::ConnectedApps,
            Section::Games,
            Section::Overlay,
        ],
    ),
    (
        later("Experience"),
        &[
            Section::Voice,
            Section::Messages,
            Section::Notifications,
            Section::Sounds,
            Section::Keybinds,
            Section::Accessibility,
            Section::LanguageTime,
        ],
    ),
    (
        later("Look and feel"),
        &[
            Section::Appearance,
            Section::Themes,
            Section::Window,
            Section::StreamerMode,
            Section::Plugins,
        ],
    ),
    (later("System"), &[Section::Advanced, Section::About]),
];

/// Which dropdown is open, at most one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    LogLevel,
    Animations,
    Microphone,
    Speaker,
    Camera,
    Entrance,
    Start,
    ThemeImport,
    FontSmoothing,
    NoiseSuppression,
    NoiseStrength,
    Language,
    DateFormat,
    Submenus,
    ChatDisplay,
    Performance,
    SoundSet,
    /// The server whose profile Profiles edits.
    ProfileServer,
    /// A keybind's action, by its row.
    Keybind(usize),
}

/// Settings while open.
#[derive(Default)]
pub struct Settings {
    pub section: Option<Section>,
    pub query: String,
    /// Preserve separators while the process names are being typed.
    pub capture_names: String,
    pub open: Option<Drop>,
    /// The setting whose longer explanation shows, the one a search led
    /// to, which its row shows until another page does, and the folded
    /// cards that are open.
    pub more: Option<Key>,
    pub found: Option<Found>,
    pub folds: Vec<Card>,
    theme_filter: appearance::ThemeFilter,
    /// The version was copied a moment ago, which the stamp and About say.
    pub copied: bool,
    /// Themes' editor while it's open, and the theme as edited,
    /// which the window shows meanwhile.
    pub editor: Option<Editor>,
    /// How the last theme import or export went, under Appearance's title,
    /// and whether it failed.
    pub theme_note: Option<(String, bool)>,
    /// The Slint build's guided, step-based creator. The palette editor above
    /// remains available as the legacy Advanced fallback while this flow is
    /// being ported.
    pub creator: Option<theme_creator::Creator>,
    /// Installed themes, marketplace, URL fetch and protected review state.
    pub marketplace: theme_marketplace::Marketplace,
    preview: Option<Theme>,
    icons: Option<desktop_icons::Icons>,
    /// Voice's state while it shows: the push-to-talk key being recorded,
    /// the camera being tried, the gate's meter, the entrance sounds.
    pub voice: voice::Voice,
    /// The source menu, file picker, and preview in Sounds.
    sound_editor: pages::sounds::Editor,
    /// What Appearance's Font says of the files just chosen that didn't
    /// load, until the next change; none shows the standing note
    /// (`custom_font::note`).
    pub font_note: Option<String>,
    /// Game Activity's draft of a game.
    pub game: pages::GameDraft,
    /// Plugins: which of its lists shows, and the plugin whose page is open.
    #[cfg_attr(
        not(feature = "plugins"),
        allow(
            dead_code,
            reason = "a build without the plugin system shows no plugin page"
        )
    )]
    pub plugins: pages::PluginPage,
    /// The keybind being recorded, and the keys pressed so far.
    pub record: Option<keybinds::Recording>,
    /// A plugin keybind's row whose keys were refused, because Yapfast uses
    /// them already.
    pub keybind_taken: Option<usize>,
    /// Connected Apps' search and the app opened there.
    pub apps: pages::AppsView,
    /// How many blocked or ignored accounts the Discord page lists.
    pub blocked_shown: usize,
    pub ignored_shown: usize,
    /// The "Change your username" dialog over My account, while open.
    pub username_draft: Option<pages::UsernameDraft>,
    /// What the desktop says of starting at sign-in and Discord's links,
    /// read as Settings opens and after each change.
    pub platform: Platform,
    logs: Option<Result<String, String>>,
    /// Profiles' tab and its bar's shake.
    profiles: pages::profiles::Profiles,
}

/// Starting at sign-in and opening Discord's links here, where the build and
/// the desktop can: none where they can't.
#[derive(Clone, Copy, Debug, Default)]
pub struct Platform {
    pub autostart: Option<Autostart>,
    pub discord_links: Option<bool>,
}

fn read_logs(root: &std::path::Path) -> Result<String, String> {
    match yapfast_core::logging::recent(root) {
        Ok(logs) => Ok(logs),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(i18n::fill(tr("Could not read the log: {}"), &[&error])),
    }
}

impl Settings {
    pub fn section(&self) -> Section {
        self.section.unwrap_or(Section::Account)
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Open(Section),
    /// Opens them on the section last shown, as the account card's cog
    /// does.
    Reopen,
    Close,
    Search(String),
    /// A dropdown opened or closed.
    Drop(Drop),
    /// A setting's info button: its longer explanation shows or goes.
    More(Key),
    /// A folded card's title: it opens or closes.
    Fold(Card),
    /// A card's Reset: its settings go back to their defaults.
    Reset(Card),
    /// A search's result: its page opens at the setting or shortcut,
    /// which shows found; then how far down the page its row is, to
    /// scroll there.
    Jump(Found),
    Reveal(f32),
    /// A search's result that isn't a row: its page opens, on its tab
    /// (its place in [`catalog::PLACES`]).
    Place(usize),
    CopyVersion,
    CopiedDone,
    LogTick,
    ClearLogs,
    CopyLogs,
    EditProfile,
    /// Profiles' tabs, server list and bar.
    Profiles(pages::profiles::ProfilesEvent),
    /// A preference changed: see [`pages::Pref`].
    Pref(pages::Pref),
    PlatformChanged,
    Sounds(pages::sounds::Event),
    /// My Account's and the Discord page's buttons.
    Account(pages::AccountEvent),
    Game(pages::GameEvent),
    /// Connected Apps' buttons, switches and search.
    Apps(pages::AppsEvent),
    Voice(voice::Event),
    /// Settings → Plugins: what the page sends.
    Plugin(pages::PluginEvent),
    Theme(appearance::Event),
    DesktopIcon(desktop_icons::Event),
    /// Appearance's Font: choosing the font files, removing one, going back
    /// to DM Sans.
    Font(FontEvent),
    Marketplace(theme_marketplace::Event),
    /// Recording a keybind starts or stops: push to talk's or a row's.
    Record(keybinds::Target, bool),
    /// A key went down or up, or the window lost the focus, while one is
    /// recorded.
    Heard(keybinds::Heard),
    Keybind(keybinds::Event),
    /// Advanced's Restart Yapfast, after the GPU setting changed.
    Restart,
    /// Tab, Shift+Tab, Enter or Space on Settings → Themes.
    ThemeKey(ThemeKey),
}

impl Settings {
    /// Settings as they open: the menus and the call's popups close under
    /// them, the keys go nowhere, and what the desktop says of the platform
    /// choices is read. [`Settings::show`] then shows a section.
    pub fn open(cx: &mut Cx<'_>) -> Self {
        cx.request(Request::CloseMenus);
        cx.request(Request::ClosePopups);
        cx.request(Request::Focus(Focus::Nobody));
        let mut settings = Self {
            blocked_shown: pages::BLOCKED_STEP,
            ignored_shown: pages::BLOCKED_STEP,
            ..Self::default()
        };
        // Installed shows its themes as cards until the list is chosen.
        settings.marketplace.gallery = true;
        settings.read_platform_choices(cx);
        settings
    }

    /// Shows a section: leaving Themes cancels the theme being edited,
    /// leaving Voice stops what it ran; Voice & video also lists the
    /// devices again.
    pub fn show(&mut self, section: Section, cx: &mut Cx<'_>) -> Task<Message> {
        let before = self.section;
        // Profiles with changes isn't left: its bar shakes instead.
        if before == Some(Section::Profiles)
            && section != Section::Profiles
            && let Some(refused) = self.refuse_leaving(cx)
        {
            return refused;
        }
        if section == Section::StreamerMode && before != Some(section) {
            self.capture_names = cx.layout.streamer_mode.capture_apps.join(", ");
        }
        self.section = Some(section);
        self.open = None;
        self.more = None;
        // A page shown ends a search; a search's result is found again
        // after (`Self::jump`).
        self.query.clear();
        self.found = None;
        self.record = None;
        self.logs = (section == Section::Advanced).then(|| read_logs(cx.client.root()));
        if let Some(before) = before.filter(|before| *before != section) {
            leave_new(cx, before);
        }
        if before == Some(Section::Profiles) && section != Section::Profiles {
            self.leave_profiles(cx);
        }
        if section == Section::Profiles && before != Some(Section::Profiles) {
            self.enter_profiles(cx);
        }
        if before == Some(Section::Sounds) && section != Section::Sounds {
            self.sound_editor = Default::default();
        }
        // The soundboard's sounds, for the entrance sound's choice.
        if section == Section::Sounds
            && before != Some(Section::Sounds)
            && discord_linked(cx.state())
        {
            cx.dispatch(Action::LoadSoundCatalog);
        }
        if before == Some(Section::Themes) && section != Section::Themes {
            self.cancel_theme(cx);
        }
        if before == Some(Section::Window) && section != Section::Window {
            self.icons = None;
        }
        if section == Section::Window && before != Some(Section::Window) {
            self.icons = desktop_icons::Icons::new(cx.client.root(), &cx.layout.prefs);
        }
        if before == Some(Section::Voice) && section != Section::Voice {
            self.end_mic_test(cx);
            self.voice = voice::Voice::default();
        }
        if section == Section::Voice && before != Some(Section::Voice) {
            self.enter_voice(cx);
        }
        if section == Section::ConnectedApps && before != Some(Section::ConnectedApps) {
            cx.dispatch(yapfast_core::application::Action::LoadConnectedApps);
        }
        if section == Section::Plugins && before != Some(Section::Plugins) {
            self.plugin(pages::PluginEvent::Opened(true), cx);
        }
        if before == Some(Section::Plugins) && section != Section::Plugins {
            self.plugin(pages::PluginEvent::Opened(false), cx);
        }
        cx.touch();
        // Another page starts at its top.
        to_top()
    }

    /// Opens the page `found` is on at its row, which shows found: a
    /// setting's folded card opens, Themes goes to Installed, where its
    /// settings are, and the page scrolls to the row once it's laid out.
    fn jump(&mut self, found: Found, cx: &mut Cx<'_>) -> Task<Message> {
        self.query.clear();
        if let Found::Setting(key) = found {
            let card = key.card();
            if card.folds() && !self.folds.contains(&card) {
                self.folds.push(card);
            }
        }
        let section = found.section();
        let mut shown = self.show(section, cx);
        // Profiles with changes isn't left.
        if self.section != Some(section) {
            return shown;
        }
        if section == Section::Themes {
            let installed = appearance::Event::Tab(theme_marketplace::Tab::Installed);
            shown = shown.chain(self.update(Event::Theme(installed), cx));
        }
        self.found = Some(found);
        shown.chain(
            iced::advanced::widget::operate(Find {
                content: None,
                row: None,
            })
            .map(|offset| crate::app::settings(Event::Reveal(offset))),
        )
    }

    /// Opens the page a [`catalog::Place`] is on, on its tab.
    fn place(&mut self, place: usize, cx: &mut Cx<'_>) -> Task<Message> {
        let Some(place) = catalog::PLACES.get(place) else {
            return Task::none();
        };
        let shown = self.show(place.section, cx);
        match place.tab {
            Some(tab) if self.section == Some(place.section) => {
                shown.chain(self.update(Event::Theme(appearance::Event::Tab(tab)), cx))
            }
            _ => shown,
        }
    }

    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        match event {
            Event::Open(section) => return self.show(section, cx),
            // The root opens them on the section kept, open or not.
            Event::Reopen => {}
            Event::Close => {
                // Profiles with changes isn't closed: its bar shakes.
                if let Some(refused) = self.refuse_leaving(cx) {
                    return refused;
                }
                cx.request(Request::Close(Screen::Settings));
            }
            Event::PlatformChanged => self.read_platform_choices(cx),
            Event::Search(query) => self.query = query,
            Event::More(key) => self.more = (self.more != Some(key)).then_some(key),
            Event::Fold(card) => match self.folds.iter().position(|open| *open == card) {
                Some(at) => {
                    self.folds.remove(at);
                }
                None => self.folds.push(card),
            },
            Event::Reset(card) => {
                let events: Vec<Event> = catalog::keys(card)
                    .flat_map(|key| catalog::restore(key, cx.layout, cx.state()))
                    .collect();
                let tasks: Vec<Task<Message>> = events
                    .into_iter()
                    .map(|event| self.update(event, cx))
                    .collect();
                return Task::batch(tasks);
            }
            Event::Jump(found) => return self.jump(found, cx),
            Event::Place(place) => return self.place(place, cx),
            Event::Reveal(offset) => {
                if offset.is_finite() {
                    return iced::widget::operation::scroll_to(
                        iced::widget::Id::new(PAGE),
                        iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: offset },
                    );
                }
            }
            Event::Drop(drop) => {
                self.open = (self.open != Some(drop)).then_some(drop);
                if self.open.is_some()
                    && let Some(editor) = self.editor.as_mut()
                {
                    editor.picker = None;
                }
                // What opened may show pictures, such as the entrance
                // sounds' soundboard.
                cx.touch();
            }
            Event::CopyVersion => {
                self.copied = true;
                return Task::batch([
                    iced::clipboard::write(cx.build.summary.clone()),
                    crate::after(
                        std::time::Duration::from_secs(2),
                        crate::app::settings(Event::CopiedDone),
                    ),
                ]);
            }
            Event::CopiedDone => self.copied = false,
            Event::LogTick => {
                if let Some(Ok(current)) = &self.logs {
                    let result = read_logs(cx.client.root());
                    if result.as_ref().ok() != Some(current) {
                        self.logs = Some(result);
                        cx.touch();
                    }
                }
            }
            Event::ClearLogs => {
                self.logs = Some(
                    yapfast_core::logging::clear(cx.client.root())
                        .map(|()| String::new())
                        .map_err(|error| i18n::fill(tr("Could not clear the log: {}"), &[&error])),
                );
                cx.touch();
            }
            Event::CopyLogs => {
                if let Some(Ok(logs)) = &self.logs {
                    return iced::clipboard::write(logs.clone());
                }
            }
            // Settings close as the editor opens (`profile::editor::follow`).
            Event::EditProfile => {
                // It replaces the page's editor, which changes would be lost to.
                if let Some(refused) = self.refuse_leaving(cx) {
                    return refused;
                }
                cx.dispatch(Action::EditProfile);
            }
            Event::Profiles(event) => return self.profiles_event(event, cx),
            Event::Restart => cx.request(Request::Restart),
            Event::Pref(pref) => self.pref(pref, cx),
            Event::Sounds(event) => return self.sound_event(event, cx),
            Event::Account(event) => {
                let editing = matches!(event, pages::AccountEvent::EditUsername);
                self.account_event(event, cx);
                if editing {
                    return iced::widget::operation::focus(iced::widget::Id::new(
                        pages::USERNAME_FIELD,
                    ));
                }
            }
            Event::Game(event) => return self.game_event(event, cx),
            Event::Apps(event) => self.apps_event(event, cx),
            Event::Voice(event) => self.voice_event(event, cx),
            Event::Plugin(event) => {
                #[cfg(feature = "plugins")]
                if let Some(task) = pages::plugin_dialog(&event) {
                    // The menu it was chosen from closes.
                    self.plugins.dropdown = None;
                    return task;
                }
                // The list keeps its place for when the person comes back:
                // how far it's scrolled is read before the plugin's page
                // takes its room.
                #[cfg(feature = "plugins")]
                if let pages::PluginEvent::Show(id) = &event {
                    let id = id.clone();
                    return iced_runtime::task::widget(Scrolled(0.0)).map(move |left_at| {
                        crate::app::settings(Event::Plugin(pages::PluginEvent::OpenFrom {
                            id: id.clone(),
                            left_at,
                        }))
                    });
                }
                // A plugin setting the search found: its plugin's page opens,
                // at its top first and then at the setting once laid out.
                #[cfg(feature = "plugins")]
                if let pages::PluginEvent::OpenSetting { key, .. } = &event {
                    let key = key.clone();
                    let shown = if self.section != Some(Section::Plugins) {
                        self.show(Section::Plugins, cx)
                    } else {
                        Task::none()
                    };
                    self.plugin(event, cx);
                    return Task::batch([shown, to_top().chain(pages::reveal_setting(&key))]);
                }
                // A plugin's own page, the list, or another tab is another
                // page: it starts at its top, not where the last one was.
                let moves = matches!(
                    event,
                    pages::PluginEvent::Open(_)
                        | pages::PluginEvent::OpenFrom { .. }
                        | pages::PluginEvent::SearchAll
                        | pages::PluginEvent::Tab(_)
                );
                // Leaving a plugin's page goes back to where its list was.
                let left = (self.plugins.open.is_some()
                    && matches!(
                        event,
                        pages::PluginEvent::Back | pages::PluginEvent::Uninstall { .. }
                    ))
                .then_some(self.plugins.left_at);
                #[cfg(feature = "plugins")]
                let typing = matches!(event, pages::PluginEvent::AddLink(true));
                // Said yes to an install: the write follows once the row has said
                // Installing.
                #[cfg(feature = "plugins")]
                let confirming = matches!(event, pages::PluginEvent::Confirm);
                self.plugin(event, cx);
                #[cfg(feature = "plugins")]
                if confirming {
                    return Task::perform(
                        async { tokio::time::sleep(std::time::Duration::from_millis(40)).await },
                        |()| crate::app::settings(Event::Plugin(pages::PluginEvent::Write)),
                    );
                }
                #[cfg(feature = "plugins")]
                if typing {
                    return iced::widget::operation::focus(iced::widget::Id::new(
                        pages::PLUGIN_URL_FIELD,
                    ));
                }
                if let Some(y) = left {
                    return iced::widget::operation::scroll_to(
                        iced::widget::Id::new(PAGE),
                        iced::widget::scrollable::AbsoluteOffset { x: 0.0, y },
                    );
                }
                if moves {
                    return to_top();
                }
            }
            Event::DesktopIcon(event) => return self.desktop_icon_event(event, cx),
            Event::ThemeKey(key) => return self.theme_key(key, cx),
            Event::Theme(event) => {
                // A click puts the keys back where they were before Tab.
                self.marketplace.focus = None;
                let tab = matches!(event, appearance::Event::Tab(_));
                let task = self.theme_event(event, cx);
                if self.section != Some(Section::Window) {
                    self.icons = None;
                }
                // Another tab of Themes is another page.
                return if tab {
                    Task::batch([task, to_top()])
                } else {
                    task
                };
            }
            Event::Marketplace(event) => {
                self.marketplace.focus = None;
                let tab = matches!(event, theme_marketplace::Event::Tab(_));
                let runtime = cx.client.shared_runtime();
                let root = cx.client.root().to_owned();
                let task = self
                    .marketplace
                    .update(event, runtime, &root, cx.layout, cx.themes)
                    .map(|event| crate::app::settings(Event::Marketplace(event)));
                self.marketplace.installed.take();
                if std::mem::take(&mut self.marketplace.theme_applied) {
                    cx.request(Request::ThemeApplied);
                    cx.touch();
                }
                if std::mem::take(&mut self.marketplace.theme_changed) {
                    cx.request(Request::Changed(ctx::Pref::Theme));
                    cx.touch();
                }
                return if tab {
                    Task::batch([task, to_top()])
                } else {
                    task
                };
            }
            Event::Font(event) => return self.font_event(event, cx),

            Event::Record(target, on) => self.record(target, on),
            Event::Heard(heard) => self.heard(heard, cx),
            Event::Keybind(event) => self.keybind_event(event, cx),
        }
        Task::none()
    }

    /// Escape closes an open dropdown or colour picker, stops recording a
    /// key, closes the username dialog, then closes Settings.
    pub fn escape(&mut self, cx: &mut Cx<'_>) -> Task<Message> {
        // The plugin dialogs are over everything on the page, and Escape
        // closes the top one: a review is cancelled, a run's last row waits.
        #[cfg(feature = "plugins")]
        if self.plugins.asking(&cx.client.app) {
            let event = if matches!(
                cx.client.app.plugin_page.find,
                yapfast_core::plugins::page::Find::Review(_)
            ) {
                pages::PluginEvent::Cancel
            } else if cx.client.app.plugin_page.bulk.is_some() {
                pages::PluginEvent::EndBulk
            } else if self.plugins.bulk_uninstalling {
                pages::PluginEvent::AskBulkUninstall(false)
            } else if self.plugins.uninstalling.is_some() {
                pages::PluginEvent::AskUninstall(None)
            } else if self.plugins.adding_link {
                pages::PluginEvent::AddLink(false)
            } else {
                pages::PluginEvent::BulkReview(false)
            };
            self.plugin(event, cx);
            return Task::none();
        }
        #[cfg(feature = "plugins")]
        if self.section == Some(Section::Plugins) && self.query.trim().is_empty() {
            // Then what is open on the page: a menu, picking several, and a
            // page over the list, which goes back to it.
            if self.plugins.dropdown.take().is_some() {
                return Task::none();
            }
            if self.plugins.selecting {
                self.plugins.leave_picking();
                return Task::none();
            }
            let back = if self.plugins.open.is_some() {
                Some(pages::PluginEvent::Back)
            } else {
                (self.plugins.tab == PluginTab::FromClient)
                    .then_some(pages::PluginEvent::Tab(PluginTab::Installed))
            };
            if let Some(event) = back {
                return self.update(Event::Plugin(event), cx);
            }
        }
        if self.open.take().is_some() {
            return Task::none();
        }
        if self.username_draft.is_some() {
            self.account_event(pages::AccountEvent::CancelUsername, cx);
            return Task::none();
        }
        if let Some(editor) = self.editor.as_mut()
            && editor.picker.take().is_some()
        {
            return Task::none();
        }
        if self.record.take().is_some() {
            return Task::none();
        }
        if let Some(refused) = self.refuse_leaving(cx) {
            return refused;
        }
        cx.request(Request::Close(Screen::Settings));
        Task::none()
    }

    /// A preference others show changed: Voice's gate meter follows the
    /// input mode.
    pub fn changed(&mut self, pref: ctx::Pref, cx: &Cx<'_>) {
        if pref == ctx::Pref::Keybinds {
            self.meter_gate(cx);
        }
    }

    /// The theme the window shows while the editor is open: the theme as
    /// edited, kept nowhere.
    pub fn preview(&self) -> Option<&Theme> {
        self.marketplace.protected_theme().or(self.preview.as_ref())
    }

    /// Lets go of the draft previewed, as Ctrl+Shift+T does. The editor or
    /// creator stays open on it.
    pub fn drop_preview(&mut self) {
        self.preview = None;
    }

    /// Whether a theme's review is open, which shows in the stock look.
    pub fn protected(&self) -> bool {
        self.marketplace.protected_theme().is_some()
    }

    /// Reads what the desktop says of starting at sign-in and Discord's
    /// links, for Advanced. A Discord build only offers the links. A startup
    /// entry that's on says whether Yapfast starts minimized, which is kept
    /// for when it's turned on again, after Task Manager or the installer
    /// changed it too.
    fn read_platform_choices(&mut self, cx: &mut Cx<'_>) {
        let desktop = crate::desktop::desktop();
        self.platform = Platform {
            autostart: desktop.autostart(),
            discord_links: desktop.discord_links(cx.client.root()),
        };
        let minimized = match self.platform.autostart {
            Some(Autostart::Tray) => true,
            Some(Autostart::Window) => false,
            Some(Autostart::Off) | None => return,
        };
        if cx.layout.prefs.start_minimized != minimized {
            cx.layout.prefs.start_minimized = minimized;
            cx.keep("start_minimized", minimized);
        }
    }
}

impl Closes for Settings {
    const LEAVES: bool = true;

    /// What its pages ran stops with it: the theme being edited shows no
    /// more, the mic test ends, the camera being tried, the gate's meter
    /// and the key's recording go with its state, and linking Discord from
    /// its page stops.
    fn close(&mut self, cx: &mut Cx<'_>, why: Why) {
        self.sound_editor = Default::default();
        // The mic test's call hears again, muted as it was.
        self.end_mic_test(cx);
        if let Some(section) = self.section {
            leave_new(cx, section);
        }
        if self.section == Some(Section::Profiles) {
            self.leave_profiles(cx);
        }
        // Closing Settings closes the plugin page too, as another section
        // does: the marketplace's registry and pictures go from memory.
        #[cfg(feature = "plugins")]
        if self.section == Some(Section::Plugins) {
            self.plugin(pages::PluginEvent::Opened(false), cx);
        }
        if self.preview.is_some() {
            cx.request(Request::Changed(ctx::Pref::Theme));
        }
        if cx.state().discord_link.is_some() {
            cx.dispatch(Action::CancelDiscordLink);
        }
        // The pictures only its pages showed go with it.
        cx.touch();
        if why != Why::Window {
            cx.request(Request::Focus(Focus::Default));
        }
    }
}

/// Finds how far down the page the row a search led to is: the row's top
/// from the page's, less the page's own room over its first card. Not a
/// number when either isn't there.
struct Find {
    content: Option<f32>,
    row: Option<f32>,
}

impl iced::advanced::widget::Operation<f32> for Find {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<f32>),
    ) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        _bounds: iced::Rectangle,
        content: iced::Rectangle,
        _translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::widget::Id::new(PAGE)) {
            self.content = Some(content.y);
        }
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::widget::Id::new(FOUND)) {
            self.row = Some(bounds.y);
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<f32> {
        iced::advanced::widget::operation::Outcome::Some(match (self.content, self.row) {
            (Some(content), Some(row)) => (row - content - PAGE_TOP).max(0.0),
            _ => f32::NAN,
        })
    }
}

/// Reads how far the page is scrolled.
#[cfg(feature = "plugins")]
struct Scrolled(f32);

#[cfg(feature = "plugins")]
impl iced::advanced::widget::Operation<f32> for Scrolled {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<f32>),
    ) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        _bounds: iced::Rectangle,
        _content: iced::Rectangle,
        translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::widget::Id::new(PAGE)) {
            self.0 = translation.y;
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<f32> {
        iced::advanced::widget::operation::Outcome::Some(self.0)
    }
}

/// Settings left `section`: what was new on it has been seen, kept in
/// `layout.json` so its tags don't come back.
fn leave_new(cx: &mut Cx<'_>, section: Section) {
    let Some(page) = section.page() else {
        return;
    };
    if new_tags::leave(&mut cx.layout.seen_new, page) {
        cx.keep("seen_new", &cx.layout.seen_new);
    }
}

/// Whether this account is linked to Discord, so its pages show.
fn discord_linked(state: &AppState) -> bool {
    state.discord_linked || state.servers.iter().any(|server| server.discord)
}

/// The card over the dimmed window, while Settings is open.
pub fn view<'a>(settings: &'a Settings, cx: Ctx<'a>) -> Element<'a, Message> {
    Page { s: settings, cx }.view()
}

/// Settings' state and what they read, as their pages draw them.
#[derive(Clone, Copy)]
struct Page<'a> {
    s: &'a Settings,
    cx: Ctx<'a>,
}

impl<'a> Page<'a> {
    /// A dropdown for a row's end.
    fn end_dropdown(
        self,
        drop: Drop,
        options: &[&str],
        current: usize,
        pick: impl Fn(usize) -> Message + 'a,
    ) -> Element<'a, Message> {
        self.end_choice(drop, options, current, END, true, pick)
    }

    /// A dropdown for a row's end, `width` wide, greyed while its setting
    /// rests.
    fn end_choice(
        self,
        drop: Drop,
        options: &[&str],
        current: usize,
        width: f32,
        enabled: bool,
        pick: impl Fn(usize) -> Message + 'a,
    ) -> Element<'a, Message> {
        crate::form::dropdown(
            options.iter().map(|option| (*option).to_owned()).collect(),
            Some(current),
            self.s.open == Some(drop),
            crate::app::settings(Event::Drop(drop)),
            pick,
        )
        .width(width)
        .enabled(enabled)
        .view(self.cx.look)
    }

    /// A slider for a row's end: its track, then its value.
    fn end_slider(self, slider: crate::controls::Slider<'a, Message>) -> Element<'a, Message> {
        container(slider.inline().view(self.cx.look.theme))
            .width(form::ROW_END)
            .into()
    }

    /// Whether the setting `key` is new to this person, for its NEW tag.
    fn fresh(self, key: &str) -> bool {
        new_tags::key_new(
            self.cx.layout.first_version.as_deref(),
            &self.cx.layout.seen_new,
            key,
        )
    }

    fn linked(self) -> bool {
        discord_linked(self.cx.state)
    }

    /// `key`'s row as the table has it: its name, what it does, the
    /// longer explanation behind its info button, its NEW tag, and
    /// whether a search led to it. The page gives it its control.
    fn row(self, key: Key) -> form::Row<'a, Message> {
        let entry = key.entry();
        let found = self.s.found == Some(Found::Setting(key));
        let row = form::setting(tr(entry.label))
            .hint(tr(entry.hint))
            .more(
                tr(entry.more),
                self.s.more == Some(key),
                crate::app::settings(Event::More(key)),
            )
            .fresh(key.tag().is_some_and(|tag| self.fresh(tag)))
            .found(found);
        if found { row.id(FOUND) } else { row }
    }

    /// `key`'s row with a switch that sends `message`; without one it
    /// can't change.
    fn switch(self, key: Key, on: bool, message: Option<Message>) -> form::Row<'a, Message> {
        self.row(key).switch(self.cx.look.theme, on, message)
    }

    /// A card as the table has it: its title, Reset at the title's end
    /// while one of its settings isn't at its default, and for a folded
    /// card its title opening and closing it, with a dot while something
    /// in it was changed.
    fn card(self, card: Card) -> form::Section<'a, Message> {
        self.card_actions(card, None)
    }

    /// A [`Self::card`] with a button of its own before Reset.
    fn card_with(
        self,
        card: Card,
        action: impl Into<Element<'a, Message>>,
    ) -> form::Section<'a, Message> {
        self.card_actions(card, Some(action.into()))
    }

    fn card_actions(
        self,
        card: Card,
        own: Option<Element<'a, Message>>,
    ) -> form::Section<'a, Message> {
        let theme = self.cx.look.theme;
        let changed = catalog::keys(card)
            .any(|key| !catalog::restore(key, self.cx.layout, self.cx.state).is_empty());
        let reset = changed.then(|| {
            Element::from(
                crate::controls::action(
                    theme,
                    tr("Reset"),
                    crate::controls::Kind::Ghost,
                    Some(crate::app::settings(Event::Reset(card))),
                )
                .small(),
            )
        });
        let actions =
            (own.is_some() || reset.is_some()).then(|| form::buttons(own.into_iter().chain(reset)));
        let section = form::section(tr(card.title())).action(actions);
        if card.folds() {
            section.fold(
                self.unfolded(card),
                crate::app::settings(Event::Fold(card)),
                changed,
            )
        } else {
            section
        }
    }

    /// Whether a folded card is open.
    fn unfolded(self, card: Card) -> bool {
        self.s.folds.contains(&card)
    }

    /// The tag on a row that only Discord's calls and servers use, in a
    /// build that has Matrix beside them.
    fn discord_only(self) -> Option<&'static str> {
        cfg!(feature = "matrix").then_some("Discord")
    }

    /// Whether the list of sections has `section`: Discord's own only
    /// outside the preview, and Profiles only with Discord linked.
    fn lists(self, section: Section) -> bool {
        match section {
            Section::Discord | Section::Games | Section::ConnectedApps => !self.cx.state.preview,
            Section::Overlay => crate::overlay::supported(),
            Section::Profiles => !self.cx.state.preview && self.linked(),
            _ => true,
        }
    }

    /// Whether `key` has a row on this build, desktop and account, which
    /// a search may then lead to.
    fn offers(self, key: Key) -> bool {
        let linked = self.linked();
        let platform = self.s.platform;
        // What the applied theme has for the person to set.
        let themes = self.cx.themes;
        let sounds = themes.has_sounds(themes.chosen_id()).unwrap_or_default();
        let has = match key {
            Key::Overlay => crate::overlay::supported(),
            Key::OverlayShortcut
            | Key::OverlayGamesOnly
            | Key::OverlayOpacity
            | Key::OverlayVoiceScale
            | Key::OverlaySpeaking
            | Key::OverlayMessages => crate::overlay::supported() && self.cx.layout.overlay.on,
            Key::ThemeContent => themes.content_phrase(themes.chosen_id()).is_some(),
            Key::ThemeNotificationSounds => sounds.0,
            Key::ThemeInterfaceSounds | Key::ThemeInterfaceVolume => sounds.1,
            Key::InputSensitivity
            | Key::NoiseSuppression
            | Key::NoiseStrength
            | Key::RoomEcho
            | Key::RawMicrophone
            | Key::StereoMicrophone
            | Key::Bitrate
            | Key::ConstantBitrate
            | Key::MicrophoneBoost
            | Key::SoundboardVolume
            | Key::EntranceSound
            | Key::HiddenChannels
            | Key::SyncReads
            | Key::ShowIdle
            | Key::HideBlocked => linked,
            Key::PacketPriority => linked && cfg!(any(windows, target_os = "linux")),
            Key::WindowsEffects => linked && cfg!(windows),
            Key::MicTest => yapfast_core::discord_audio::AVAILABLE,
            Key::FlashTaskbar => cfg!(windows),
            Key::GpuDecoding => cfg!(target_os = "linux"),
            Key::AppIcon if self.cx.layout.prefs.application_icon_follows_theme() => false,
            Key::AppIcon | Key::AppIconFollowsTheme | Key::TrayIcon => {
                crate::desktop::desktop().supports_desktop_icons()
            }
            Key::OpenOnStartup | Key::StartMinimized => platform.autostart.is_some(),
            Key::DiscordLinks => platform.discord_links.is_some(),
            Key::SystemTitleBar | Key::DiscordBar => crate::window_bar::offered(),
            Key::SubmenusSlide => crate::menus::folds(self.cx.layout),
            _ => true,
        };
        has && self.lists(key.section())
    }

    /// Whether a [`catalog::Place`] is there for this account.
    fn has_place(self, place: &catalog::Place) -> bool {
        self.lists(place.section) && (!place.linked || (self.linked() && !self.cx.state.preview))
    }

    /// Whether a search for `query` finds something on `section`: a
    /// setting it offers, a place, or one of Keybinds' shortcuts.
    fn finds(self, section: Section, query: &str) -> bool {
        catalog::found(query).any(|entry| entry.card.section() == section && self.offers(entry.key))
            || catalog::places(query)
                .any(|(_, place)| place.section == section && self.has_place(place))
            || (section == Section::Keybinds && !keybinds::shortcuts_found(query).is_empty())
    }

    /// What a search found, in place of a page, under the pages it's on:
    /// the settings that match, each a row that opens its page at it, the
    /// places, which open their page, and Keybinds' shortcuts with their
    /// keys.
    fn search_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let query = self.s.query.as_str();
        let chevron = || look.glyph(Icon::ChevronRight, 16, theme.muted);
        let mut parts: Vec<Element<'a, Message>> = Vec::new();
        for section in GROUPS.iter().flat_map(|(_, sections)| sections.iter()) {
            let mut card = form::section(section.title());
            for (index, place) in catalog::places(query) {
                if place.section != *section || !self.has_place(place) {
                    continue;
                }
                card = card.push(
                    form::setting(tr(place.label))
                        .hint(tr(place.hint))
                        .end(chevron())
                        .press(crate::app::settings(Event::Place(index)))
                        .view(look),
                );
            }
            for entry in catalog::found(query) {
                if entry.card.section() != *section || !self.offers(entry.key) {
                    continue;
                }
                card = card.push(
                    form::setting(tr(entry.label))
                        .hint(tr(entry.hint))
                        .badge(Some(tr(entry.card.title())))
                        .end(chevron())
                        .press(crate::app::settings(Event::Jump(Found::Setting(entry.key))))
                        .view(look),
                );
            }
            if *section == Section::Keybinds {
                for shortcut in keybinds::shortcuts_found(query) {
                    card = card.push(
                        form::setting(shortcut.label)
                            .badge(shortcut.group)
                            .end(
                                row![keybinds::chords(theme, shortcut.keys), chevron()]
                                    .spacing(12)
                                    .align_y(Alignment::Center),
                            )
                            .press(crate::app::settings(Event::Jump(shortcut.found)))
                            .view(look),
                    );
                }
            }
            parts.extend(card.view(look));
        }
        if parts.is_empty() {
            parts.push(form::note(
                theme,
                i18n::fill(tr("No settings match \"{}\"."), &[&self.s.query.trim()]),
            ));
        }
        form::sections(parts)
    }

    /// The header's title while a page is open inside a section: the section,
    /// which goes back to it, and then the page.
    fn crumbs(self, section: &'a str, name: String, back: Message) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let (rest, hover) = (theme.secondary, theme.text);
        let ground = theme.hover;
        let ink = move |status| {
            if crate::controls::lights(status) {
                hover
            } else {
                rest
            }
        };
        row![
            iced::widget::button(
                row![
                    self.cx.look.glyph(Icon::ChevronLeft, 16, rest),
                    text(section).size(15).font(BOLD),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding(iced::Padding::from([4, 8]).left(4))
            .on_press(back)
            .style(move |_, status| iced::widget::button::Style {
                background: crate::controls::lights(status).then(|| ground.into()),
                text_color: ink(status),
                border: iced::Border::default().rounded(6),
                ..Default::default()
            }),
            text("/").size(15).color(theme.muted),
            crate::elide::elide(name)
                .size(15)
                .font(BOLD)
                .color(theme.text),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
    }

    fn view(self) -> Element<'a, Message> {
        let settings = self.s;
        let theme = self.cx.look.theme;
        let section = settings.section();
        let searching = !settings.query.trim().is_empty();
        let page = match section {
            _ if searching => self.search_page(),
            Section::Account => self.account_page(),
            Section::Profiles => self.profiles_page(),
            Section::Voice => self.voice_page(),
            Section::Messages => self.messages_page(),
            Section::LanguageTime => self.language_time_page(),
            Section::Accessibility => self.accessibility_page(),
            Section::Notifications => self.notifications_page(),
            Section::Discord => self.discord_page(),
            Section::Sounds => self.sounds_page(),
            Section::Advanced => self.advanced_page(),
            Section::Appearance => self.appearance_page(),
            Section::Themes => self.themes_page(),
            Section::Window => self.window_page(),
            Section::Games => self.games_page(),
            Section::Overlay => self.overlay_page(),
            Section::ConnectedApps => self.connected_apps_page(),
            Section::Keybinds => self.keybinds_page(),
            Section::Plugins => self.plugins_page(),
            Section::StreamerMode => self.streamer_page(),
            Section::About => self.about_page(),
        };
        let line = bar(theme.line, Length::Fill, 1);
        let bar_over = (section == Section::Profiles && !searching)
            .then(|| self.profiles_bar())
            .flatten();
        #[cfg(feature = "plugins")]
        let crumb = (section == Section::Plugins && !searching)
            .then(|| self.plugin_crumb())
            .flatten();
        #[cfg(not(feature = "plugins"))]
        let crumb: Option<(String, Message)> = None;
        let title: Element<'a, Message> = match crumb {
            Some((name, back)) => self.crumbs(section.title(), name, back),
            None => text(if searching {
                tr("Search results")
            } else {
                section.title()
            })
            .size(15)
            .font(BOLD)
            .color(theme.text)
            .width(Length::Fill)
            .into(),
        };
        let header = column![
            row![
                title,
                self.cx
                    .look
                    .icon_button(
                        Icon::X,
                        tr("Close Settings"),
                        crate::app::settings(Event::Close)
                    )
                    .size(32.0, 18)
                    .below()
            ]
            .padding(iced::Padding {
                left: 16.0,
                right: 8.0,
                ..iced::Padding::ZERO
            })
            .height(HEADER - 1.0)
            .align_y(Alignment::Center),
            line
        ];
        // The theme editor fills the frame, wider and higher up, so its
        // preview stays in sight beside the controls, which scroll alone.
        let editing = !searching
            && section == Section::Themes
            && (settings.creator.is_some() || settings.editor.is_some());
        let body: Element<'a, Message> = if editing {
            container(
                container(page)
                    .max_width(EDITOR_COLUMN)
                    .height(Length::Fill),
            )
            .padding(iced::Padding {
                top: 22.0,
                right: form::PAGE_SIDE,
                bottom: 0.0,
                left: form::PAGE_SIDE,
            })
            .center_x(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            let profiles = section == Section::Profiles && !searching;
            scroll_view(
                container(container(page).max_width(if profiles {
                    EDITOR_COLUMN
                } else {
                    form::COLUMN
                }))
                .padding(iced::Padding {
                    top: if section == Section::Plugins {
                        form::PAGE_TOP_LIST
                    } else {
                        PAGE_TOP
                    },
                    right: form::PAGE_SIDE,
                    // The bar over the page's foot, once there is one.
                    bottom: if bar_over.is_some() {
                        crate::sheet::BOTTOM_BAR
                    } else {
                        form::PAGE_BOTTOM
                    },
                    left: form::PAGE_SIDE,
                })
                .center_x(Length::Fill),
            )
            .id(iced::widget::Id::new(PAGE))
            .style(scrollbar(theme))
            .height(Length::Fill)
            .into()
        };
        // The bar's layer is always there on Profiles, empty without the
        // bar, so a field being written keeps the keys as the bar comes.
        let body: Element<'a, Message> = if section == Section::Profiles && !searching {
            let layer: Element<'a, Message> = match bar_over {
                Some(bar_over) => container(iced::widget::opaque(
                    container(bar_over)
                        .max_width(crate::sheet::BAR)
                        .width(Length::Fill)
                        .style(|_| container::Style {
                            border: iced::Border::default().rounded(crate::sheet::BAR_RADIUS),
                            shadow: crate::style::card_shadow(),
                            ..Default::default()
                        }),
                ))
                .padding(iced::Padding {
                    left: crate::sheet::BAR_INSET,
                    right: crate::sheet::BAR_INSET,
                    bottom: crate::sheet::BAR_INSET,
                    ..iced::Padding::ZERO
                })
                .height(Length::Fill)
                .align_bottom(Length::Fill)
                .into(),
                None => iced::widget::Space::new().into(),
            };
            iced::widget::stack![body, layer].into()
        } else {
            body
        };
        let surface = yapfast_core::themes::package::art::ArtSurface::Settings;
        let decorated =
            self.cx.themes.decorates(&theme.id, surface) || theme.package_paint("panel").is_some();
        // Settings rise over the window: solid while it's see-through.
        let panel = if decorated {
            iced::Color::TRANSPARENT
        } else {
            theme.risen(theme.panel)
        };
        // Inside the card's 1 px edge, as the sheet's parts (see
        // `sheet::backdrop`).
        let radius = crate::sheet::inner_radius(theme);
        let content = container(column![header, body])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| {
                crate::style::rounded(panel, crate::style::corners([0.0, radius, radius, 0.0]))
            });
        // The bar a pick mode puts at the page's foot stays as the list
        // scrolls under it.
        #[cfg(feature = "plugins")]
        let content: Element<'a, Message> = {
            let mut layers = vec![content.into()];
            layers.extend(self.plugin_select_bar());
            iced::widget::Stack::with_children(layers).into()
        };
        // As Slint: the sections lie on the sidebar's paint unless the
        // settings are glass.
        let glass = self.cx.themes.glass(&theme.id, surface).is_some();
        let chat: iced::Background = if !decorated {
            theme.risen(theme.chat).into()
        } else if glass {
            iced::Color::TRANSPARENT.into()
        } else if theme.clear > 0.0 {
            theme.risen(theme.sidebar).into()
        } else {
            theme.surface_paint("sidebar")
        };
        let card = row![
            container(self.nav())
                .width(NAV)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(chat),
                    border: iced::Border {
                        radius: crate::style::corners([radius, 0.0, 0.0, radius]),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            content
        ];
        let card = crate::theme_art::surface(card, self.cx, surface);
        // As Slint's settings card: its art and glass clipped to its
        // rounded corners.
        let card = if decorated {
            crate::widgets::Wrap::new(card, crate::widgets::Pane { radius }).into()
        } else {
            card
        };
        let shown = crate::sheet::backdrop(theme, card, MARGIN, crate::app::settings(Event::Close));
        let mut layers = vec![shown];
        #[cfg(feature = "plugins")]
        layers.extend(self.plugin_modals());
        if let Some(review) = settings.marketplace.review_dialog(self.cx.look) {
            let review = review.map(|event| crate::app::settings(Event::Marketplace(event)));
            let stock = settings.marketplace.protected_theme().unwrap_or(theme);
            let width = (self.cx.look.window.width - 32.0).min(560.0);
            layers.push(crate::dialog::dialog(
                stock,
                review,
                width,
                crate::app::settings(Event::Marketplace(theme_marketplace::Event::CancelReview)),
            ));
        }
        if let Some(username) = self.username_dialog() {
            layers.push(username);
        }
        // Always a stack, even of one: the page's place (its scroll offset)
        // lives in the widget tree, and a dialog opening or closing must not
        // change the shape that holds it.
        iced::widget::Stack::with_children(layers).into()
    }

    /// The sections' column: the account with Edit Profile, the search,
    /// the sections under their groups (only those that match a search),
    /// and which build this is.
    fn nav(self) -> Element<'a, Message> {
        let settings = self.s;
        let theme = self.cx.look.theme;
        let account = self.cx.account;
        let linked = self.linked();
        let mut names = column![
            self.cx.cover_name(
                &account.name,
                Some(&account.username),
                text(account.name.as_str())
                    .size(15)
                    .font(BOLD)
                    .color(theme.text)
                    .wrapping(text::Wrapping::None)
            )
        ]
        .spacing(4);
        if linked {
            let (muted, ink) = (theme.muted, theme.text);
            names = names.push(
                button(
                    container(
                        row![
                            text(tr("Edit Profile")).size(13),
                            self.cx.look.glyph(Icon::Pencil, 12, theme.muted)
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .height(Length::Fill)
                    .align_y(Alignment::Center),
                )
                .padding(0)
                .height(20)
                .on_press(crate::app::settings(Event::EditProfile))
                .style(controls::ink_style(muted, ink)),
            );
        }
        let head = row![
            self.cx
                .avatar(account.avatar.as_deref(), &account.name, 48.0, 24.0, 1.0),
            container(names).width(Length::Fill).clip(true)
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .padding(iced::Padding {
            left: 24.0,
            right: 16.0,
            ..iced::Padding::ZERO
        })
        .height(56);
        let search = container(
            controls::field(
                theme,
                SEARCH,
                tr("Search settings"),
                &settings.query,
                false,
                true,
            )
            .size(14)
            .padding([11, 12])
            .on_input(|query| crate::app::settings(Event::Search(query))),
        )
        .padding([0, 16]);
        let query = settings.query.trim().to_lowercase();
        let mut entries = column![];
        for (index, (group, sections)) in GROUPS.iter().enumerate() {
            if query.is_empty() {
                entries = entries.push(
                    container(text(tr(group)).size(12).color(theme.muted))
                        .padding(iced::Padding {
                            top: if index == 0 { 0.0 } else { 16.0 },
                            left: 8.0,
                            ..iced::Padding::ZERO
                        })
                        .height(if index == 0 { 24.0 } else { 40.0 })
                        .align_y(Alignment::Center),
                );
            }
            for &section in *sections {
                if !self.lists(section) {
                    continue;
                }
                // A search keeps the sections it names and those with
                // something it found.
                let named = section.title().to_lowercase().contains(&query);
                if !query.is_empty() && !named && !self.finds(section, &query) {
                    continue;
                }
                let selected = query.is_empty() && settings.section() == section;
                entries = entries.push(self.nav_row(section, selected));
            }
        }
        #[cfg(feature = "plugins")]
        if !query.trim().is_empty() {
            entries = entries.extend(self.plugin_results(&query));
        }
        let list = scroll_view(container(entries).padding(iced::Padding {
            left: 16.0,
            right: 16.0,
            bottom: 16.0,
            ..iced::Padding::ZERO
        }))
        .style(scrollbar(theme))
        .height(Length::Fill);
        let mut nav = column![head, search, list];
        if let Some(notice) = self.update_notice() {
            nav = nav.push(notice);
        }
        nav.push(self.build_stamp(settings.copied))
            .spacing(16)
            .padding(iced::Padding {
                top: 16.0,
                ..iced::Padding::ZERO
            })
            .into()
    }

    /// A section's row as a theme's channel list draws its rows: Slint's
    /// settings sections are its `ChannelRow`s, each with seed 0 (the
    /// list's first frame), the selected frame or underline, the list's
    /// case, face, weight, inks and the selected words' shadow. `None`
    /// without a theme's channel list.
    fn themed_nav_row(self, section: Section, selected: bool) -> Option<Element<'a, Message>> {
        let theme = self.cx.look.theme;
        // A theme's sections are Slint's `ChannelRow`s with or without a
        // channel list of its own (Phosphor's plain rows); stock keeps
        // Wired's.
        if !theme.packaged() {
            return None;
        }
        let listed = self.cx.themes.channel_rows(&theme.id);
        let fallback = yapfast_core::themes::lists::ChannelRows::default();
        let rows = listed.unwrap_or(&fallback);
        let id = format!("settings:{}", section.title());
        let pointed = self.cx.pointed.side.as_deref() == Some(id.as_str());
        let stock = if selected {
            theme.token_colour("row-selected-text", theme.text)
        } else if pointed {
            theme.secondary
        } else {
            theme.muted
        };
        let ink = if selected {
            rows.ink.selected
        } else if pointed && rows.ink.hover.is_some() {
            rows.ink.hover
        } else {
            rows.ink.read
        }
        .map(crate::themes::argb)
        .unwrap_or(stock);
        let stock_icon = if selected { theme.text } else { theme.faint };
        let icon_ink = if rows.icon.follow_ink {
            ink
        } else if selected {
            rows.icon
                .selected
                .map(crate::themes::argb)
                .unwrap_or(stock_icon)
        } else if pointed && rows.icon.hover.is_some() {
            rows.icon
                .hover
                .map(crate::themes::argb)
                .unwrap_or(stock_icon)
        } else {
            rows.icon
                .colour
                .map(crate::themes::argb)
                .unwrap_or(stock_icon)
        };
        let themed_ink = rows.icon.follow_ink
            || if selected {
                rows.icon.selected.is_some()
            } else {
                rows.icon.colour.is_some()
            };
        let icon_size = rows.icon.size.unwrap_or(20.0);
        let glyph = if themed_ink {
            crate::look::Look::tinted_glyph
        } else {
            crate::look::Look::glyph
        };
        let role = rows
            .font
            .map_or("body", yapfast_core::themes::lists::FontRole::name);
        let font =
            crate::themes::list_font(theme, rows.font, "body", rows.weight, crate::fonts::MEDIUM);
        let shadow = if selected {
            crate::themes::offset_shadow(rows.ink.selected_shadow.map(|c| (c, 0.0, 1.0)))
        } else {
            crate::piece::TextLight::default()
        };
        let words = crate::themes::list_case(rows.case, section.title()).into_owned();
        let underlined = selected && rows.selected.underline.is_some();
        let hug = rows.fit_text || underlined;
        let name = crate::elide::elide(words)
            .size(rows.size.unwrap_or_else(|| theme.type_size(role, 15.0)))
            .font(font)
            .color(ink)
            .light(shadow);
        let name = if hug { name.shrink() } else { name };
        let mut name = column![name];
        if selected && let Some(underline) = rows.selected.underline {
            name = name.spacing(underline.offset).push(crate::controls::bar(
                crate::themes::argb(underline.colour),
                Length::Fill,
                underline.width,
            ));
        }
        let name = name.width(if hug { Length::Shrink } else { Length::Fill });
        let face = row![
            glyph(
                self.cx.look,
                section.icon(),
                icon_size.round() as u32,
                icon_ink
            ),
            name
        ]
        .spacing(rows.icon.gap.unwrap_or(8.0))
        .align_y(Alignment::Center);
        // Slint's settings sections are 40 px rows with no gap between
        // them (`settings-nav.slint`), whatever the channel list's own.
        let gap = 0.0;
        let height = 40.0;
        let row = crate::sidebar::listed_row_face(
            self.cx,
            id,
            face.into(),
            height,
            selected,
            Some(crate::app::settings(Event::Open(section))),
            None,
            listed.is_some(),
            Some(0),
        );
        Some(
            container(row)
                .padding(iced::Padding {
                    bottom: gap,
                    ..iced::Padding::ZERO
                })
                .into(),
        )
    }

    /// A section's row.
    /// The installed plugins' settings the search finds, under each plugin's
    /// name as their section, the plugins that are off muted and saying so.
    /// A row opens its plugin's page at that setting. The list stops at
    /// [`PLUGIN_RESULTS`] rows, saying how many more there are: a one-letter
    /// search would otherwise draw every setting of every plugin.
    #[cfg(feature = "plugins")]
    fn plugin_results(self, query: &str) -> Vec<Element<'a, Message>> {
        let theme = self.cx.look.theme;
        let view = self.s.plugins.view(self.cx.app);
        let found = pages::found_settings(&view, query);
        let mut rows: Vec<Element<'a, Message>> = Vec::new();
        let mut section: Option<&str> = None;
        for each in found.iter().take(PLUGIN_RESULTS) {
            if section != Some(each.plugin.as_str()) {
                section = Some(each.plugin.as_str());
                let heading = if each.on {
                    each.name.clone()
                } else {
                    format!("{} \u{b7} off", each.name)
                };
                rows.push(
                    container(
                        text(heading)
                            .size(theme.type_size("small", 12.0))
                            .color(if each.on { theme.muted } else { theme.faint })
                            .wrapping(text::Wrapping::None),
                    )
                    .padding(iced::Padding {
                        top: form::GAP,
                        left: form::TIGHT,
                        ..iced::Padding::ZERO
                    })
                    .clip(true)
                    .into(),
                );
            }
            let open = crate::app::settings(Event::Plugin(pages::PluginEvent::OpenSetting {
                id: each.plugin.clone(),
                key: each.key.clone(),
            }));
            rows.push(pages::found_row(
                self.cx.look,
                each.label.clone(),
                each.on,
                NAV_ROW,
                open,
            ));
        }
        if found.len() > PLUGIN_RESULTS {
            rows.push(
                container(form::note(
                    theme,
                    format!(
                        "{} more from plugins: type more to narrow it.",
                        found.len() - PLUGIN_RESULTS
                    ),
                ))
                .padding([form::TIGHT, form::TIGHT])
                .into(),
            );
        }
        rows
    }

    fn nav_row(self, section: Section, selected: bool) -> Element<'a, Message> {
        if let Some(row) = self.themed_nav_row(section, selected) {
            return row;
        }
        let fresh = section.page().is_some_and(|page| {
            new_tags::page_new(
                self.cx.layout.first_version.as_deref(),
                &self.cx.layout.seen_new,
                page,
            )
        });
        crate::sheet::nav_row(
            self.cx.look,
            section.icon(),
            section.title(),
            crate::sheet::NavState {
                selected,
                danger: false,
                fresh,
            },
            NAV_ROW,
            crate::app::settings(Event::Open(section)),
        )
    }

    /// Which build this is, under the sections: a click copies it as one
    /// line.
    fn build_stamp(self, copied: bool) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let build = self.cx.build;
        if build.headline.is_empty() {
            return Space::new().into();
        }
        let tint = build_tint(theme, build.tone);
        let mut second = row![
            text(if copied {
                tr("Copied")
            } else {
                tr(build.channel)
            })
            .size(12)
            .font(BOLD)
            .color(if copied { theme.text } else { tint })
        ];
        if !copied && !build.details.is_empty() {
            second = second.push(
                text(format!(" · {}", build.details))
                    .size(12)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None),
            );
        }
        let face = button(
            column![
                text(build.headline.as_str())
                    .size(12)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None),
                second
            ]
            .spacing(4),
        )
        .padding([4, 8])
        .width(Length::Fill)
        .on_press(crate::app::settings(Event::CopyVersion))
        .style(|_, _| button::Style::default());
        let face = iced::widget::tooltip(
            face,
            controls::tip(theme, tr("Click to copy")),
            iced::widget::tooltip::Position::Top,
        );
        column![bar(theme.line, Length::Fill, 1), face]
            .spacing(8)
            .padding(iced::Padding {
                left: 16.0,
                right: 16.0,
                bottom: 8.0,
                ..iced::Padding::ZERO
            })
            .height(62)
            .into()
    }
}

/// How loud a build's channel is drawn: a release's in the live colour, a
/// prerelease's in the accent, a development build's red.
fn build_tint(theme: &crate::theme::Theme, tone: i32) -> Color {
    match tone {
        0 => theme.live,
        1 => theme.accent,
        _ => theme.danger_text,
    }
}

/// Which build this is, as the root crate's `build_info` words it.
#[derive(Clone, Debug, Default)]
pub struct Build {
    pub headline: String,
    /// Stable, Nightly, Pre-release or Development build.
    pub channel: &'static str,
    /// The commit and day.
    pub details: String,
    /// 0 a release, 1 a prerelease, 2 a development build.
    pub tone: i32,
    /// Everything on one line, which a click copies.
    pub summary: String,
    /// Its version, such as `0.4.1` or `0.5.0-nightly.20261107.12`.
    pub version: String,
}
