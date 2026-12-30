//! The window's state and what each message does to it. Its messages are
//! in `message`, what's open over it in `layers`, what it listens to in
//! `subscription`, and the layers the view stacks in `view`.

use std::{sync::Arc, time::Duration};

use iced::{Point, Size, Task, keyboard, widget::operation};
use yapfast_core::application::Action;

use crate::{
    after,
    client::Client,
    mfa,
    signin::{self, SignIn},
    theme::Theme,
    themes::Themes,
    video,
};

pub(crate) mod layers;
mod message;
mod screens;
mod settle;
mod subscription;
mod theme_fade;
mod view;
mod window;

pub use window::{Keep, Window};

pub use self::message::{Message, Messages, batches, settings};

/// What's under the pointer in each part of the window that shows it, by
/// id: set on entering, cleared on leaving ([`point`]).
#[derive(Default)]
pub struct Pointed {
    /// The rail's tile.
    pub rail: Option<String>,
    /// The sidebar's row.
    pub side: Option<String>,
    /// A reaction chip, by its message's item and the reaction's key.
    pub reaction: Option<(String, String)>,
    /// A member list's row.
    pub member: Option<String>,
    /// The timeline's message, by item.
    pub message: Option<Arc<str>>,
    /// A voice message's card, by item.
    pub voice: Option<String>,
    /// A video cell, by `{item}/{index}`.
    pub clip: Option<String>,
    /// A thread's card, by its message's item.
    pub thread: Option<Arc<str>>,
}

/// Nothing has this id: focusing it takes the keys from every field, as a
/// menu or the modal does while it's open.
pub const NOBODY: &str = "nobody";

/// The window's panes a plugin may hide (`ui.hide_parts`: `rail`,
/// `sidebar`, `header`, `account.panel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HiddenPane {
    Rail,
    Sidebar,
    Header,
    Account,
    Members,
}

pub struct App {
    pub client: Client,
    pub window: Size,
    /// The window itself, the tray and what goes on without the window.
    pub shell: crate::shell::Shell,
    /// The title bar's inbox, while open, and a press on it that may move
    /// the window (`window_bar.rs`).
    pub inbox: Option<crate::window_bar::Inbox>,
    /// The pings this account's open rooms hold, newest first, for the
    /// inbox's Mentions tab (`window_bar.rs`).
    pub mention_hits: std::collections::VecDeque<crate::window_bar::MentionHit>,
    /// Whether this account's recent mentions were asked for since Discord
    /// came online, or since the filter changed (`window_bar.rs` asks as
    /// the Mentions tab shows), and the room open when they last were
    /// (`sync.rs`).
    pub mentions_fetched: bool,
    pub mentions_room: Option<String>,
    /// The Discord account `mention_hits` are of, and the recent mentions
    /// last seen, to tell a new fetch (`window_bar.rs`).
    pub mentions_of: Option<String>,
    pub mentions_seen:
        std::sync::Arc<Vec<(String, std::sync::Arc<yapfast_core::chat::ChatMessage>)>>,
    pub bar_drag: crate::window_bar::Drag,
    /// A look at the releases nobody asked for is under way, whose newer
    /// release a notification tells of (`settings/updates.rs`).
    pub announce_updates: bool,
    /// A newer release is available and has not been skipped.
    pub update_available: bool,
    /// What lives only as long as the window, torn down with it.
    pub win: Window,
    /// What's under the pointer, part by part.
    pub pointed: Pointed,
    /// What the window keeps in `layout.json`: open folders, collapsed
    /// categories.
    pub layout: crate::layout::Layout,
    /// The changes enabled plugins make to the window, taken again
    /// whenever one starts or stops.
    #[cfg(feature = "plugins")]
    pub plugin_ui: Option<std::sync::Arc<yapfast_core::plugins::ui::UiOverrides>>,
    /// Whether the development folder's previews were shown, which happens
    /// once ([`App::refresh_plugins`]).
    #[cfg(feature = "plugins")]
    plugin_previews: bool,
    /// The folded categories last told to the core (`App::report_folds`),
    /// none before the first.
    pub folds_reported: Option<Vec<String>>,
    /// The rail's open folders last told to the core
    /// (`App::report_open_folders`), none before the first.
    #[cfg(feature = "plugins")]
    pub open_folders_reported: Option<Vec<String>>,
    /// A plugin's column beside the rail and its tab strip over the
    /// conversation: their rows, scroll and the person's hand on them.
    #[cfg(feature = "plugins")]
    pub plugin_column: crate::rail::Rail,
    #[cfg(feature = "plugins")]
    pub plugin_tabs: crate::plugin_tabs::Tabs,
    /// What the window keeps of what plugins draw between their draws: the
    /// text typed in their fields, their open tabs, their pictures.
    #[cfg(feature = "plugins")]
    pub plugin_kept: crate::plugin_slots::Kept,
    /// The person's theme, and it with the plugins' colours over it.
    #[cfg(feature = "plugins")]
    pub looks: crate::plugins_ui::Looks,
    /// The site question showing, by plugin and host, and when it first
    /// showed, which its denial after `dialogs::CONSENT_WAIT` counts from.
    #[cfg(feature = "plugins")]
    pub consent_since: Option<(String, std::time::Instant)>,
    /// What the person typed or pasted into a plugin's sign-in dialog.
    #[cfg(feature = "plugins")]
    pub sign_in_paste: String,
    /// Safe mode's question was closed without an answer: it stays hidden
    /// for this run and is asked again at the next start.
    #[cfg(feature = "plugins")]
    pub crash_later: bool,
    /// The thread beside's width as its edge was pressed, while it's dragged.
    pub aside_drag: Option<f32>,
    /// The minute now, as the clocks that show minutes read it, and the
    /// timers to the next minute and the next midnight, while armed.
    pub minute: u64,
    /// What the conversation's header shows of the open room.
    pub header: crate::header::Header,
    /// The channel's timeline: its rows, where it's scrolled, the selection.
    pub timeline: crate::timeline::Timeline,
    /// The previous timeline while an installed theme changes channels.
    pub theme_transition: crate::theme_transition::State,
    /// The server rail, the sidebar beside it and the member list.
    pub rail: crate::rail::Rail,
    pub sidebar: crate::sidebar::Sidebar,
    pub roster: crate::members::Roster,
    pub selected: Option<String>,
    /// What the rail, the sidebar, the header and the history's edge were
    /// made from last ([`crate::sync::lists_key`]); none to make them again.
    pub lists_shown: Option<u64>,
    /// A server is open, and the open room is in one.
    pub server: bool,
    pub in_server: bool,
    /// Who wrote the forum post that is open ([`looks::post_author`]),
    /// whom the timeline tags OP.
    pub post_author: Option<String>,
    /// The account's card, and whether the pointer is on its names.
    pub account: crate::account::Account,
    pub account_pointed: bool,
    /// The composer, the edit in its row and the suggestions over them.
    pub composer: crate::composer::Composer,
    /// Files waiting to go and dragged over the window.
    pub uploads: crate::uploads::Uploads,
    /// The keys held with a click: Shift puts a GIF in the composer.
    pub modifiers: keyboard::Modifiers,
    pub delete_held: bool,
    pub(crate) delete_on_release: Option<String>,
    /// The message added to one being forwarded.
    pub forward: crate::forward::Forward,
    /// The confirmation's focused button: Delete (true) or Cancel.
    pub confirm_focus: bool,
    pub delete_preview: crate::dialogs::DeletePreview,
    /// Whether a batch of pictures to ask for is due; what was asked for
    /// is the core's to know (`Application::picture_requested`).
    pub asking: bool,
    pub reporting: bool,
    /// The message the keyboard is stepping on (`timeline/keys.rs`), by item.
    pub keyed: Option<String>,
    /// What the timeline's voice messages and videos show of their playing.
    pub playback: crate::playback::Playback,
    /// A masked link clicked, while the question before it shows.
    pub leaving: Option<String>,
    /// A message whose embeds the `×` beside its card asks to remove, while
    /// the question before it shows.
    pub suppressing: Option<Arc<str>>,
    /// The plugin that asked for that link to open, named in the question;
    /// none for a link the person clicked.
    pub leaving_from: Option<String>,
    /// The profiles on screen.
    pub profiles: crate::profile::Profiles,
    /// Where in the window the last press was, for a menu its button opens.
    pub pressed: std::cell::Cell<Point>,
    /// The header's button last pressed, where it is: what it opens opens
    /// from it.
    pub header_spot: std::cell::Cell<iced::Rectangle>,
    /// Where the link last pressed in text is, or the sticker, from the
    /// press (`App::pressed_spot`): an emoji's or sticker's card opens
    /// under it.
    pub link_spot: std::cell::Cell<iced::Rectangle>,
    /// A role's or a mutual server's card, open where it was clicked.
    pub cards: crate::info_cards::Cards,
    /// The friends list's and the requests' own state, and Active Now's
    /// cards while the friends list shows.
    pub friends: crate::friends::Friends,
    pub active_now: Vec<crate::active_now::Card>,
    /// The core's people and lists changes Active Now's cards were made
    /// at, while they show.
    pub active_now_made: Option<(u64, u64)>,
    /// The Reactions window's scroll and pointer.
    pub reactions: crate::reactions::Reactions,
    /// The person dialog's field and tick.
    pub person: crate::person_menu::Dialog,
    /// Video: what [`video::frames`] looks at, and the newest frame of
    /// each camera (by participant id), of each watched stream ("stream:"
    /// and the streamer's id), of this account's screen and of a message's
    /// video, with its size, which `video::Video` draws.
    pub video: Arc<video::Shared>,
    /// The call's own state: what's large, what's open, the corner.
    pub call: crate::call::Call,
    /// What the screens' updates asked of the root, and whether they
    /// changed what the window shows: `settle` takes them after each
    /// message.
    pub requests: Vec<crate::ctx::Request>,
    pub dirty: bool,
    /// Whether the message being handled asked for the keys to go
    /// somewhere, for [`App::focus_backstop`].
    focus_asked: bool,
    /// The popups open, and when each opened, for their motion.
    opening: layers::Opening,
    /// Whether Settings tried a camera, and how many times it started or
    /// stopped, when the videos were last placed for it.
    videos_for: (bool, u32),
    /// A server's settings' own state while they're open.
    pub server_screen: crate::slot::Slot<crate::server_settings::Screen>,
    /// What's chosen or typed in the invite, join and channel dialogs.
    pub server_dialogs: crate::server_dialogs::Dialogs,
    /// What's chosen in an event's, gift's or authorization's dialog.
    pub link_dialogs: crate::link_dialogs::LinkDialogs,
    /// Whether Discord heard nobody is using Yapfast.
    pub away: crate::away::Away,
    /// What streamer mode found and holds (`privacy.rs`).
    pub privacy: crate::privacy::Privacy,
    pub channel_screen: crate::slot::Slot<crate::channel_settings::Screen>,
    /// The account's popover, and the custom status's dialog's draft.
    pub status: crate::status::Status,
    /// The quick switcher's places and the one Enter goes to.
    pub quick: crate::switcher::Quick,
    pub build: crate::settings::Build,
    /// The keybinds' watcher, and whether the key being handled ends a
    /// push to talk keybind, which types nothing during a call.
    pub keybinds: crate::keybinds::Keybinds,
    pub talk_pressed: bool,
    /// Where on the keyboard the key being handled is, while it's handled:
    /// a menu's quick reactions take the digits' keys whatever they type.
    pub pressed_physical: Option<keyboard::key::Physical>,
    /// The size the picture viewer opened at.
    pub viewer: crate::image_viewer::Viewed,
    /// The thread beside the channel, while it shows, the last message it
    /// had read, and the side composers' fields (`thread.rs`).
    pub aside: Option<Box<crate::thread::Aside>>,
    pub seen_aside: Option<String>,
    pub drafts: crate::thread::Drafts,
    pub popovers: crate::header_popovers::Popovers,
    /// The room peeked at while Alt is held over the sidebar.
    pub peek: crate::peek::Peeking,
    /// A row pressed while a plugin takes rows dragged beside
    /// (`row_drags`).
    pub row_drag: Option<crate::row_drag::RowDrag>,
    /// The panes a plugin folds, as the pointer and the pins left them.
    pub folds: crate::pane_fold::Folds,
    pub modal: crate::bot_modal::Shown,
    pub searching: crate::search::Searching,
    /// The forum's form for a post, as typed (`forum.rs`).
    pub forum_post: crate::forum::Post,
    /// The colours every part of the window paints with, and the themes
    /// the data folder offers.
    pub theme: Theme,
    pub themes: Themes,
    pub accent_started: std::time::Instant,
    theme_fade: theme_fade::Transition,
    /// Whether the window was last shown in the stock look because a
    /// protected screen was up ([`App::protected`]).
    pub shown_protected: bool,
    /// The sign-in screen's fields; the listeners of the backend's events
    /// and of linking's progress, which stop when dropped.
    pub sign_in: SignIn,
    pub backend_events: Option<iced::task::Handle>,
    /// The plugin system's notices, which outlive a session, so they have a
    /// listener of their own (`client.rs`).
    #[cfg(feature = "plugins")]
    pub plugin_events: Option<iced::task::Handle>,
    pub linking: Option<iced::task::Handle>,
    pub mfa: mfa::Mfa,
    /// Manage Accounts' Add Account step.
    pub accounts: crate::accounts::Accounts,
}

impl App {
    /// What views read besides their own state.
    /// The theme, icons and room the kit draws with.
    pub fn look(&self) -> crate::look::Look<'_> {
        // Icons are drawn at the window's pixels, as the zoom has them now.
        self.win.icons.set_scale(self.device_scale());
        crate::look::Look {
            theme: &self.theme,
            icons: &self.win.icons,
            window: self.window,
        }
    }

    /// Shows the theme's animated accent as it is at `now`. With `resting`,
    /// only when its tick has stopped (played out, or the window left
    /// still), so an accent that stopped mid-colour still lands.
    pub(crate) fn step_accent(&mut self, now: std::time::Instant, resting: bool) {
        let elapsed_ms = now
            .saturating_duration_since(self.accent_started)
            .as_secs_f32()
            * 1000.0;
        let Some((accent, every)) = crate::theme_effects::accent_animation(
            &self.themes,
            &self.theme.id,
            elapsed_ms,
            self.ctx().pace,
            self.ctx().plays,
        ) else {
            return;
        };
        // Stepped accents hold a colour for several ticks.
        if accent != self.theme.accent && !(resting && every.is_some()) {
            self.theme.accent = accent;
            self.theme = self.theme.clone().worked_out();
            #[cfg(feature = "plugins")]
            self.plugin_kept.forget_cards();
        }
    }

    pub fn new(client: Client, size: (u32, u32)) -> (Self, Task<Message>) {
        yapfast_core::startup::window();
        // No test reaches the speakers or the microphone.
        #[cfg(test)]
        yapfast_core::silence_audio();
        let (width, height) = (size.0 as f32, size.1 as f32);
        let layout = crate::layout::Layout::open(client.root(), &crate::build().version);
        let themes = Themes::at_start(client.root(), &layout, size);
        let shown = themes.shown();
        let see = layout.see_through.with_theme(themes.window(&shown.id));
        let theme = shown.see_through(see.clear());
        // The plugin devtools record from the start when they were left on.
        #[cfg(feature = "plugins")]
        yapfast_core::plugins::devtools::set_on(layout.plugin_devtools);
        crate::fonts::set_default_family(view::body_family(&theme));
        let theme_icons = themes.icons(&theme.id);
        crate::themes::register_cue_handler();
        themes.apply_sounds(&theme.id);
        let (fitter, fitted) = crate::pictures::Fitter::new();
        let mut client = client;
        for action in layout.actions() {
            client.dispatch(action);
        }
        layout.remember(&mut client.app);
        // Restore voice, language and clock settings before drawing the window.
        layout.voice.apply();
        layout.prefs.apply_language();
        yapfast_core::discord::set_custom_games(&layout.prefs.game_executables);
        layout.prefs.apply_blocked_games();
        client.share_typing = layout.prefs.share_typing.unwrap_or(true);
        // The window opens at its size in the desktop's pixels whatever the
        // zoom, and its layout gets fewer.
        let zoom = yapfast_core::zoom::saved(layout.zoom);
        let navigation = crate::conversation::themed_navigation(
            &layout,
            &theme,
            themes.package_layout(&theme.id),
            themes.chrome(&theme.id),
        );
        let shell = crate::shell::Shell {
            zoom,
            own_title_bar: crate::window_bar::own(layout.system_title_bar),
            bar_under_frame: !cfg!(test) && layout.discord_bar.unwrap_or(true),
            frame: Size::new(width / zoom, height / zoom),
            ..Default::default()
        };
        let mut app = Self {
            client,
            window: Size::new(width, height),
            shell,
            inbox: None,
            mention_hits: Default::default(),
            mentions_fetched: false,
            mentions_room: None,
            mentions_of: None,
            mentions_seen: Default::default(),
            bar_drag: Default::default(),
            announce_updates: false,
            update_available: false,
            win: Window::new(crate::pictures::Pictures::new(fitter), theme_icons),
            pointed: Pointed::default(),
            privacy: crate::privacy::Privacy::at_start(&layout.streamer_mode),
            layout,
            #[cfg(feature = "plugins")]
            plugin_ui: None,
            #[cfg(feature = "plugins")]
            plugin_previews: false,
            folds_reported: None,
            #[cfg(feature = "plugins")]
            open_folders_reported: None,
            #[cfg(feature = "plugins")]
            plugin_column: crate::rail::Rail::new(height),
            #[cfg(feature = "plugins")]
            plugin_tabs: Default::default(),
            #[cfg(feature = "plugins")]
            plugin_kept: Default::default(),
            #[cfg(feature = "plugins")]
            looks: crate::plugins_ui::Looks::new(theme.clone()),
            #[cfg(feature = "plugins")]
            consent_since: None,
            #[cfg(feature = "plugins")]
            sign_in_paste: String::new(),
            #[cfg(feature = "plugins")]
            crash_later: false,
            aside_drag: None,
            minute: yapfast_core::clock::now_ms() / 1000 / 60 * 60,
            header: Default::default(),
            timeline: crate::timeline::Timeline::new(height, width - navigation),
            theme_transition: Default::default(),
            rail: crate::rail::Rail::new(height),
            sidebar: crate::sidebar::Sidebar::new(height),
            roster: crate::members::Roster::new(height),
            selected: None,
            lists_shown: None,
            server: false,
            in_server: false,
            post_author: None,
            account: Default::default(),
            account_pointed: false,
            composer: Default::default(),
            uploads: Default::default(),
            modifiers: keyboard::Modifiers::default(),
            delete_held: false,
            delete_on_release: None,
            forward: Default::default(),
            confirm_focus: true,
            delete_preview: crate::dialogs::DeletePreview::default(),
            asking: false,
            reporting: false,
            keyed: None,
            playback: Default::default(),
            leaving: None,
            suppressing: None,
            leaving_from: None,
            profiles: Default::default(),
            pressed: Default::default(),
            link_spot: Default::default(),
            header_spot: Default::default(),
            cards: Default::default(),
            friends: Default::default(),
            active_now: Vec::new(),
            active_now_made: None,
            reactions: Default::default(),
            person: Default::default(),
            video: Default::default(),
            call: Default::default(),
            requests: Vec::new(),
            dirty: false,
            focus_asked: false,
            opening: Default::default(),
            videos_for: (false, 0),
            server_screen: Default::default(),
            server_dialogs: Default::default(),
            link_dialogs: Default::default(),
            away: Default::default(),
            channel_screen: Default::default(),
            status: Default::default(),
            quick: Default::default(),
            build: crate::build(),
            keybinds: Default::default(),
            talk_pressed: false,
            pressed_physical: None,
            viewer: Default::default(),
            aside: None,
            seen_aside: None,
            drafts: Default::default(),
            popovers: Default::default(),
            peek: Default::default(),
            row_drag: None,
            folds: Default::default(),
            modal: Default::default(),
            searching: Default::default(),
            forum_post: Default::default(),
            theme,
            themes,
            accent_started: std::time::Instant::now(),
            theme_fade: Default::default(),
            shown_protected: false,
            sign_in: SignIn::default(),
            backend_events: None,
            #[cfg(feature = "plugins")]
            plugin_events: None,
            linking: None,
            mfa: mfa::Mfa::default(),
            accounts: Default::default(),
        };
        crate::window_bar::fit_window(&mut app);
        app.follow_protected();
        app.sync_cues();
        app.follow_popups();
        let talk = crate::keybinds::watch_keybinds(&mut app);
        if app.layout.voice.noise_suppression != yapfast_core::noise::Suppressor::Off {
            app.call.noise_last = app.layout.voice.noise_suppression;
        }
        // Started on a saved account: see `SignIn::starting`.
        app.sign_in.starting = !crate::signin::workspace(&app) && app.client.state().busy;
        let frames = Task::batch([
            video::follow(app.video.clone(), Message::Frames),
            Task::run(fitted, Message::Fitted),
        ]);
        let sync = app.sync();
        // The sign-in screen's first field takes the keys.
        let focus = if crate::signin::workspace(&app) {
            Task::none()
        } else if signin::MATRIX {
            operation::focus(signin::USERNAME)
        } else {
            Task::none()
        };
        let away = crate::away::watch_away();
        // On Linux the subscription's first reading gives it; see
        // `system_theme`.
        let system_theme = if cfg!(target_os = "linux") {
            Task::none()
        } else {
            iced::system::theme().map(Message::SystemTheme)
        };
        let motion = if app.layout.sync_reduced_motion {
            crate::shell::read_system_motion()
        } else {
            Task::none()
        };
        (
            app,
            Task::batch([sync, frames, focus, away, talk, system_theme, motion]),
        )
    }

    /// Builds what the enabled plugins ask of the window again, after one was
    /// turned on or off, installed, updated or removed (the core's
    /// `Effect::Interface`): their changes to the interface, and their names
    /// in the slots, which is what lets their toasts, banners, dialogs,
    /// buttons and badges draw.
    ///
    /// The plugins of the development folder (`YAPFAST_PLUGINS_DIR`) come
    /// first, then the store's enabled ones; a plugin in both is the
    /// folder's. A plugin turned off keeps its place in the slots with nothing
    /// drawn, so what the others drew stays theirs.
    #[cfg(feature = "plugins")]
    pub fn refresh_plugins(&mut self) {
        let found = yapfast_core::plugins::load_from_environment();
        self.plugin_kept.folders = found
            .iter()
            .map(|found| (found.manifest.id.clone(), found.folder.clone()))
            .collect();
        // What a development folder's `slots.json` shows, once, as the
        // window's first build of them: a stand-in for what its module would
        // draw, for trying the widgets.
        let previews: Vec<_> = if self.plugin_previews {
            Vec::new()
        } else {
            self.plugin_previews = true;
            found
                .iter()
                .flat_map(yapfast_core::plugins::preview)
                .collect()
        };
        let mut manifests: Vec<yapfast_core::plugins::Manifest> =
            found.into_iter().map(|found| found.manifest).collect();
        let store: Vec<_> = self
            .client
            .app
            .plugin_interfaces()
            .into_iter()
            .filter(|manifest| !manifests.iter().any(|found| found.id == manifest.id))
            .collect();
        manifests.extend(store);
        let names = manifests
            .iter()
            .map(|manifest| yapfast_core::plugins::ui::PluginName {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
            })
            .collect();
        self.client.app.add_plugin_names(names);
        // A plugin whose changes to Yapfast's look the person turned off
        // keeps its rows and buttons.
        crate::plugins_ui::without_looks(&mut manifests, &self.layout.plugin_looks_off);
        // A menu row that follows one of its plugin's settings shows only
        // while the setting says so.
        for manifest in manifests
            .iter_mut()
            .filter(|manifest| manifest.menus_follow_settings())
        {
            if let Some(values) = self.client.app.plugin_setting_values(&manifest.id) {
                manifest.keep_menus_for(&values);
            }
        }
        // A plugin turned off where the person is changes nothing of the
        // window there: its colours, parts, rows and buttons come back when
        // they're somewhere it runs.
        if let Some(slots) = self.client.state().plugin_slots.as_deref() {
            for manifest in manifests
                .iter_mut()
                .filter(|manifest| slots.is_off_here(&manifest.id))
            {
                manifest.ui = None;
            }
        }
        let before = (
            self.plugin_ui
                .as_ref()
                .and_then(|ui| ui.size(yapfast_core::plugins::ui::Size::TextSize)),
            crate::plugins_ui::group_gap(),
        );
        self.plugin_ui = crate::plugins_ui::with_asked(
            crate::plugins_ui::overrides(&manifests),
            &self.client.app.plugin_hidden_parts(),
            &self.client.app.plugin_colours(),
            &self.layout.plugin_looks_off,
        );
        crate::plugins_ui::keep_sizes(self.plugin_ui.as_deref(), &mut self.layout);
        // The sidebar's header is built again, with or without its banner.
        self.lists_shown = None;
        let stock = self.looks.stock.clone();
        self.show_theme(stock);
        let after = (
            self.plugin_ui
                .as_ref()
                .and_then(|ui| ui.size(yapfast_core::plugins::ui::Size::TextSize)),
            crate::plugins_ui::group_gap(),
        );
        // Rows measured at another text size or gap are measured again.
        if before != after {
            let none = Messages::default();
            self.measure(&none, true);
            self.dirty = true;
        }
        for output in previews {
            self.client
                .apply(yapfast_core::chat::Event::PluginSlot(output));
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let layers_before: Vec<_> = self.layers().collect();
        // What's on top, only while the backstop's log is read.
        let top = tracing::enabled!(tracing::Level::DEBUG).then(|| self.layers().next());
        self.focus_asked = false;
        crate::timeline::keys::follow_press(self);
        crate::sidebar::tree::follow_press(self);
        // A menu built while handling this reads the plugins' rows' prefs.
        #[cfg(feature = "plugins")]
        crate::menus::keep_plugin_rows(&self.layout);
        let task = self.handle_message(message);
        let task = Task::batch([task, self.settle(), crate::call::fit_screen(self)]);
        // A protected screen opened or closed: the theme shown follows.
        #[cfg(feature = "plugins")]
        if self.looks.dressed.is_some() {
            crate::plugins_ui::dress(self);
        }
        if let Some(top) = top {
            self.focus_backstop(top);
        }
        self.follow_popups();
        let layers_after: Vec<_> = self.layers().collect();
        let menu_before = layers_before.contains(&layers::Layer::Menu);
        let menu_after = layers_after.contains(&layers::Layer::Menu);
        if menu_before != menu_after {
            self.cue(if menu_after {
                yapfast_core::themes::media::SoundSlot::MenuOpen
            } else {
                yapfast_core::themes::media::SoundSlot::MenuClose
            });
        }
        let popup_opened = layers_after
            .iter()
            .any(|layer| layer.cued_popup() && !layers_before.contains(layer));
        let popup_closed = layers_before
            .iter()
            .any(|layer| layer.cued_popup() && !layers_after.contains(layer));
        if popup_opened {
            self.cue(yapfast_core::themes::media::SoundSlot::PopupOpen);
        } else if popup_closed {
            self.cue(yapfast_core::themes::media::SoundSlot::PopupClose);
        }
        // The bar comes and goes with full screen, and the room under it
        // with it.
        crate::window_bar::fit_window(self);
        task
    }

    pub(crate) fn sync_cues(&self) {
        self.themes.sync_cue_runtime(
            &self.theme.id,
            interface_cue_allowed(self.shell.focused, self.client.state().do_not_disturb()),
            self.client.state().voice.speaker.as_deref(),
        );
    }

    /// Plays one installed theme interface cue only while this window is
    /// in front and the account is not in Do Not Disturb, on the same
    /// speakers and volume as the rest of the app.
    pub(crate) fn cue(&self, slot: yapfast_core::themes::media::SoundSlot) {
        if !interface_cue_allowed(self.shell.focused, self.client.state().do_not_disturb()) {
            return;
        }
        let Some((samples, volume)) = self.themes.cue(&self.theme.id, slot) else {
            return;
        };
        let voice = &self.client.state().voice;
        yapfast_core::sounds::play_decoded(
            samples,
            volume * yapfast_core::volume::speakers(),
            voice.speaker.as_deref(),
        );
    }

    fn handle_message(&mut self, message: Message) -> Task<Message> {
        crate::timeline::scroll::take_found(self);
        crate::thread::take_aside_found(self);
        match message {
            Message::Events(batch) => {
                let events = std::mem::take(&mut *batch.lock().expect("event batch"));
                let pictures_only = !events.is_empty()
                    && events.iter().all(|event| {
                        matches!(
                            event,
                            yapfast_core::chat::Event::Picture { .. }
                                | yapfast_core::chat::Event::GifPicture { .. }
                                | yapfast_core::chat::Event::StickerPicture { .. }
                        )
                    });
                for event in events {
                    self.client.apply(event);
                }
                self.sync_after_events(pictures_only)
            }
            Message::Stopped => {
                self.client.stopped();
                self.backend_events = None;
                self.sync()
            }
            Message::Linking(step) => {
                self.client.linking(step);
                self.sync()
            }
            Message::SignIn(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.sign_in.update(event, &mut cx)
            }
            Message::Mfa(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.mfa.update(event, &mut cx)
            }
            Message::Accounts(event) => crate::accounts::update(self, event),
            Message::Control(command) => crate::control_file::control(self, &command),
            Message::Timeline(event) => crate::timeline::update(self, event),
            Message::DismissNotice => crate::banners::dismiss_notice(self),
            #[cfg(feature = "plugins")]
            Message::Plugin(input) => {
                self.client
                    .dispatch(yapfast_core::application::Action::PluginInput(input));
                self.dirty = true;
                Task::none()
            }
            Message::LayoutFrame(now) => {
                self.composer.reply_frame(now);
                let done = |start| {
                    self.layout.reduced_motion()
                        || now.saturating_duration_since(start) >= crate::widgets::motion::FADE
                };
                if self
                    .sidebar
                    .folding
                    .as_ref()
                    .is_some_and(|fold| done(fold.started))
                {
                    self.sidebar.folding = None;
                }
                if self
                    .timeline
                    .departing
                    .as_ref()
                    .is_some_and(|gone| done(gone.started))
                {
                    self.timeline.departing = None;
                }
                Task::none()
            }
            #[cfg(feature = "plugins")]
            Message::PluginAct(scope, act) => {
                crate::plugin_slots::act(self, scope, act);
                self.dirty = true;
                Task::none()
            }
            #[cfg(feature = "plugins")]
            Message::PluginTabs(event) => crate::plugin_tabs::update(self, event),
            #[cfg(feature = "plugins")]
            Message::PluginStopAgent(plugin) => {
                self.client
                    .dispatch(yapfast_core::application::Action::Plugin(
                        yapfast_core::application::plugins::Action::StopAgent(plugin),
                    ));
                self.dirty = true;
                Task::none()
            }
            #[cfg(feature = "plugins")]
            Message::PluginRate(act) => crate::plugin_slots::rate_act(self, act),
            #[cfg(feature = "plugins")]
            Message::PluginCrash(answer) => crate::plugin_safe::act(self, answer),
            #[cfg(feature = "plugins")]
            Message::PluginCrashLater => crate::plugin_safe::later(self),
            #[cfg(feature = "plugins")]
            Message::PluginToast(act) => {
                crate::plugin_toasts::act(self, act);
                Task::none()
            }
            #[cfg(feature = "plugins")]
            Message::PluginKey(press) => crate::plugin_keys::update(self, press),
            #[cfg(feature = "plugins")]
            Message::PluginStopRecording => {
                self.client
                    .dispatch(yapfast_core::application::Action::Plugin(
                        yapfast_core::application::plugins::Action::StopRecording,
                    ));
                self.dirty = true;
                Task::none()
            }
            #[cfg(feature = "plugins")]
            Message::PluginOpened(plugin, call, opened) => {
                self.client
                    .dispatch(yapfast_core::application::Action::Plugin(
                        yapfast_core::application::plugins::Action::Opened {
                            plugin,
                            call,
                            opened,
                        },
                    ));
                self.dirty = true;
                Task::none()
            }
            #[cfg(feature = "plugins")]
            Message::PluginSaved(plugin, call, saved) => {
                self.client
                    .dispatch(yapfast_core::application::Action::Plugin(
                        yapfast_core::application::plugins::Action::Saved {
                            plugin,
                            call,
                            saved,
                        },
                    ));
                self.dirty = true;
                Task::none()
            }
            Message::Link(link, at) => crate::links::follow_link(self, &link, at),
            Message::Members(event) => crate::members::update(self, event),
            Message::Rail(event) => crate::rail::update(self, event),
            Message::Discover(event) => crate::discover::update(self, event),
            Message::Side(event) => crate::sidebar::update(self, event),
            Message::Arrange(event) => crate::arrange::update(self, event),
            Message::Account(event) => crate::account::update(self, event),
            Message::Minute => crate::timeline::clocks::minute_turned(self),
            Message::Day => crate::timeline::clocks::day_turned(self),
            Message::Write(event) => crate::composer::update(self, event),
            Message::OpenPicker(target, tab) => crate::picker::open_picker(self, target, tab),
            Message::Picker(event) => crate::picker::picker_event(self, event),
            Message::Forward(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.forward.update(event, &mut cx)
            }
            Message::Select(select) => {
                crate::timeline::selection::select(self, select);
                Task::none()
            }
            Message::SelectEnd => {
                crate::timeline::selection::select_end(self);
                Task::none()
            }
            Message::SelectClear => {
                self.timeline.selection = None;
                self.timeline.selecting = false;
                Task::none()
            }
            Message::Menu(event) => crate::menus::update(self, event),
            #[cfg(feature = "plugins")]
            Message::PluginRows(target, id) => crate::plugins_ui::open_rows_menu(self, target, &id),
            Message::PersonMenu(user, at) => crate::person_menu::open_person_menu(
                self,
                &user,
                at,
                crate::person_menu::CONTEXT_MENU,
            ),
            Message::Person(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.person.update(event, &mut cx)
            }
            Message::Dialog(event) => crate::dialogs::update(self, event),
            Message::Shortcut(shortcut, physical, modifiers, window) => {
                if (shortcut == crate::shortcuts::Shortcut::Fullscreen
                    && self.shell.window != Some(window))
                    || crate::shortcuts::custom_owns(self, physical, modifiers)
                {
                    Task::none()
                } else {
                    crate::shortcuts::update(self, shortcut)
                }
            }
            Message::Key(key, modifiers) => {
                let typed = yapfast_iced_kit::field::Typed::of(&key, modifiers);
                self.key(key, modifiers, typed)
            }
            Message::Pressed(key, modifiers, physical, typed) => {
                // Built-ins have a subscription of their own, including
                // captured presses. Do not also edit/step a focused message.
                if self.recording_keybind()
                    || crate::shortcuts::pressed(&key, physical, modifiers).is_some()
                {
                    return Task::none();
                }
                if key == keyboard::Key::Named(keyboard::key::Named::Delete)
                    && self.keyed.is_some()
                    && !self.keys_held()
                {
                    self.delete_on_release.clone_from(&self.keyed);
                    return Task::none();
                }
                self.talk_pressed = crate::keybinds::is_talk_key(self, physical);
                // A shortcut's letter, where the layout has no Latin ones
                // (Cyrillic, Greek, Thai), is the key's in a layout that does.
                let key = match key.to_latin(physical) {
                    Some(letter) if modifiers.command() => {
                        keyboard::Key::Character(letter.to_string().into())
                    }
                    _ => key,
                };
                self.pressed_physical = Some(physical);
                let task = self.key(key, modifiers, typed);
                self.talk_pressed = false;
                self.pressed_physical = None;
                task
            }
            Message::Modifiers(modifiers) => {
                self.modifiers = modifiers;
                crate::peek::follow(self)
            }
            Message::DeleteKey(held) => {
                self.delete_held = held;
                if !held
                    && let Some(item) = self.delete_on_release.take()
                    && self.keyed.as_deref() == Some(item.as_str())
                    && !self.keys_held()
                {
                    return self.key(
                        keyboard::Key::Named(keyboard::key::Named::Delete),
                        self.modifiers,
                        None,
                    );
                }
                Task::none()
            }
            Message::QuickDelete(item) => {
                self.delete_on_release = None;
                if self.delete_held && !self.keys_held() {
                    self.client.dispatch(Action::DeleteNow(item.to_string()));
                    self.sync()
                } else {
                    Task::none()
                }
            }
            Message::FontsLoaded => Task::none(),
            Message::SystemTheme(mode) => {
                let mode = match mode {
                    iced::theme::Mode::Light => yapfast_core::themes::Mode::Light,
                    iced::theme::Mode::None | iced::theme::Mode::Dark => {
                        yapfast_core::themes::Mode::Dark
                    }
                };
                if self.themes.system_mode_changed(mode) {
                    self.show_wanted_theme();
                }
                Task::none()
            }
            Message::ThemeTrialTick(now) => {
                if self.themes.expire_trial(now).is_some() {
                    self.layout.theme_sounds.remove("trial");
                    self.layout.theme_content.remove("trial");
                    self.show_wanted_theme();
                }
                // The countdown is only drawn: the view this message brings
                // shows it, with no sync of the window.
                Task::none()
            }
            Message::ThemeDevTick => {
                if self.themes.dev_saved(&self.layout) {
                    self.show_wanted_theme();
                }
                Task::none()
            }
            Message::ThemeTrial(keep) => {
                // Settings, when open, does it as its own Keep or Revert.
                if self.win.settings.get().is_some() {
                    let event = if keep {
                        crate::settings::theme_marketplace::Event::KeepTrial
                    } else {
                        crate::settings::theme_marketplace::Event::RevertTrial
                    };
                    return self.settings_event(crate::settings::Event::Marketplace(event));
                }
                let root = self.client.root().to_owned();
                let changed = if keep {
                    match crate::settings::theme_marketplace::keep_trial(
                        &mut self.themes,
                        &mut self.layout,
                        &root,
                    ) {
                        Ok(kept) => kept.is_some(),
                        Err(reason) => {
                            tracing::warn!(%reason, "the theme on trial couldn't be kept");
                            false
                        }
                    }
                } else {
                    crate::settings::theme_marketplace::revert_trial(
                        &mut self.themes,
                        &mut self.layout,
                    )
                };
                if changed {
                    self.show_wanted_theme();
                }
                Task::none()
            }
            Message::ThemeCaptured(token, screenshot) => {
                self.finish_theme_transition(token, screenshot)
            }
            Message::ThemeFadeFinished(started) => {
                self.theme_fade.finish_fade(started);
                Task::none()
            }
            Message::ThemeAccentTick(now) => {
                self.step_accent(now, false);
                Task::none()
            }
            Message::ThemeTransitionDone(started) => {
                self.theme_transition.finish(started);
                Task::none()
            }
            Message::Nothing => Task::none(),
            Message::Bell => {
                // Under the bell, 6 px down.
                let at = crate::header_popovers::header_button(self)
                    .map_or(self.pressed.get(), |bell| {
                        Point::new(bell.x, bell.y + bell.height + 6.0)
                    });
                crate::place_menus::open_bell(self, at)
            }
            Message::AskPictures => self.ask_now(),
            Message::Report => {
                self.reporting = false;
                self.report()
            }
            Message::Fitted(fitted) => {
                self.win.pictures.fitter.borrow_mut().made(fitted);
                Task::none()
            }
            Message::Poll(event) => crate::polls::update(self, event),
            Message::Voice(event) => crate::playback::voice_event(self, event),
            Message::Clip(clip) => crate::playback::clip_event(self, clip),
            Message::Image(event) => self.image_event(event),
            Message::Thread(event) => crate::thread::update(self, event),
            Message::Popover(event) => crate::header_popovers::popover_event(self, event),
            Message::Peek(event) => crate::peek::update(self, event),
            Message::RowDrag(event) => crate::row_drag::update(self, event),
            Message::Fold(event) => crate::pane_fold::update(self, event),
            Message::Modal(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.modal.update(event, &mut cx)
            }
            Message::Forum(event) => crate::forum::update(self, event),
            Message::BrowseChannels(event) => crate::browse_channels::update(self, event),
            // On Settings → Plugins, Ctrl+F searches the plugins listed
            // rather than the conversation.
            #[cfg(feature = "plugins")]
            Message::Search(crate::search::Event::Focus { .. })
                if let Some(field) = self
                    .win
                    .settings
                    .get()
                    .and_then(crate::settings::search_field) =>
            {
                operation::focus(field)
            }
            Message::Onboarding(event) => crate::onboarding::update(self, event),
            Message::Search(crate::search::Event::Focus { channel }) => {
                crate::search::focus(self, channel)
            }
            Message::Search(crate::search::Event::SortMenu) => {
                let at = self.pressed.get();
                crate::search::open_sort_menu(self, at)
            }
            Message::Search(crate::search::Event::Menu(index)) => {
                let at = self.pressed.get();
                crate::search::open_found_menu(self, index, at)
            }
            Message::Search(crate::search::Event::Filters(event)) => {
                crate::search_filters::update(self, event)
            }
            Message::Search(crate::search::Event::Popout(event)) => {
                crate::search_popout::event(self, event)
            }
            Message::Search(crate::search::Event::Field(crate::field::Event::Step(by))) => {
                crate::search_popout::step(self, by)
            }
            Message::Search(crate::search::Event::Field(crate::field::Event::Choose)) => {
                crate::search_popout::choose(self)
            }
            Message::Search(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.searching.update(event, &mut cx)
            }
            Message::Focus(id) => operation::focus(id),
            Message::BotSelect(event) => {
                let mut cx = crate::ctx::cx!(self);
                crate::bot_select::update(event, &mut cx)
            }
            Message::Info(event) => self.info_event(event),
            Message::TagCard(event) => self.tag_card_event(event),
            Message::PopupGone(popup) => {
                self.popup_gone(popup);
                Task::none()
            }
            Message::Profile(event) => self.profile_event(event),
            Message::Friends(event) => crate::friends::update(self, event),
            Message::Reactions(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.reactions.update(event, &mut cx)
            }
            Message::Frames(clip_time) => {
                crate::call::stage::frames_found(self, clip_time);
                Task::none()
            }
            Message::Call(event) => crate::call::update(self, event),
            Message::Privacy(event) => crate::privacy::update(self, event),
            Message::Settings(event) => self.settings_event(*event),
            Message::Updates(event) => crate::updates::update(self, event),
            Message::Keybinds(count, told) => crate::keybinds::keybinds_told(self, count, told),
            Message::TalkKey(key) => {
                crate::call::talk_key(self, key);
                Task::none()
            }
            Message::WindowKey(physical, held) => crate::keybinds::window_key(self, physical, held),
            Message::ServerSettings(event) => self.server_settings_event(event),
            Message::ServerDialog(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.server_dialogs.update(event, &mut cx)
            }
            Message::LinkDialog(event) => {
                let mut cx = crate::ctx::cx!(self);
                self.link_dialogs.update(event, &mut cx)
            }
            Message::Away(event) => crate::away::update(self, event),
            Message::ChannelSettings(event) => self.channel_settings_event(event),
            Message::Status(event) => self.status_event(event),
            Message::Switcher(event) => self.switcher_event(event),
            Message::Shell(event) => self.shell_event(event),
            Message::Bar(event) => crate::window_bar::update(self, event),
        }
    }

    /// The pointer came onto a reaction chip or left it: who reacted is
    /// asked for after half a second on it, as Discord's client waits.
    pub fn point_reaction(&mut self, item: String, key: String, entered: bool) -> Task<Message> {
        if entered {
            let same = self
                .client
                .state()
                .hovered_reaction
                .as_ref()
                .is_some_and(|(i, k)| *i == item && *k == key);
            if !same && self.client.state().hovered_reaction.is_some() {
                self.client.dispatch(Action::HoverReaction(None));
            }
            self.pointed.reaction = Some((item.clone(), key.clone()));
            if same {
                return Task::none();
            }
            let due = crate::timeline::Event::ReactionDue(item, key);
            return after(Duration::from_millis(500), Message::Timeline(due));
        }
        if self
            .pointed
            .reaction
            .as_ref()
            .is_some_and(|(i, k)| *i == item && *k == key)
        {
            self.pointed.reaction = None;
        }
        if self
            .client
            .state()
            .hovered_reaction
            .as_ref()
            .is_some_and(|(i, k)| *i == item && *k == key)
        {
            self.client.dispatch(Action::HoverReaction(None));
        }
        Task::none()
    }
}

fn interface_cue_allowed(focused: bool, do_not_disturb: bool) -> bool {
    focused && !do_not_disturb
}

/// Keeps the thing the pointer is on: set on entering, cleared on leaving
/// only if it's still the one left (the next one's entering may come first).
pub fn point<T: PartialEq>(pointed: &mut Option<T>, id: T, entered: bool) {
    if entered {
        *pointed = Some(id);
    } else if pointed.as_ref() == Some(&id) {
        *pointed = None;
    }
}

/// A row's key in a virtualized list, from its id.
pub fn key(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod theme_cue_tests {
    #[test]
    fn theme_interface_cues_rest_out_of_focus_and_in_do_not_disturb() {
        assert!(super::interface_cue_allowed(true, false));
        assert!(!super::interface_cue_allowed(false, false));
        assert!(!super::interface_cue_allowed(true, true));
    }
}
