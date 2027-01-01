//! The root's side of the screen contract (`docs/client/structure.md`): the
//! screens' slots opened, updated and closed through a [`Cx`], and the one
//! pass after each message that does what their updates asked
//! ([`App::settle`]).

use iced::Task;

use super::{App, Message};
use crate::{
    ctx::{Ctx, Focus, Pref, Request, Screen, cx},
    settings::{Event, Section, Settings, SoundsEvent},
    slot::Why,
};

/// The most passes `settle` makes.
const PASSES: usize = 4;

impl App {
    /// The view's context: the look, the pictures, the core's state and
    /// the root's.
    pub fn ctx(&self) -> Ctx<'_> {
        Ctx {
            look: self.look(),
            pictures: &self.win.pictures,
            app: &self.client.app,
            state: self.client.state(),
            plays: crate::pictures::plays(self),
            layout: &self.layout,
            themes: &self.themes,
            pace: crate::themes::pace_of(
                self.shell.window.is_some(),
                self.shell.minimized,
                self.shell.focused,
                self.win.settings.get().is_some(),
                self.layout.theme_performance,
                self.layout.reduced_motion(),
                self.themes.unfocused(&self.theme.id),
            ),
            account: &self.account,
            build: &self.build,
            #[cfg(feature = "plugins")]
            plugins_ui: self.plugin_ui.as_deref(),
            #[cfg(feature = "plugins")]
            plugin_kept: &self.plugin_kept,
            #[cfg(feature = "plugins")]
            consent_since: self.consent_since.as_ref().map(|(_, since)| *since),
            video: &self.video,
            scale: self.device_scale(),
            keybinds: &self.keybinds,
            own_title_bar: self.shell.own_title_bar,
            gpu_notice: self.shell.gpu_notice,
            tray: self
                .shell
                .tray
                .as_ref()
                .is_some_and(|tray| tray.available()),
            sign_in: &self.sign_in,
            lanes: crate::timeline::lanes(self),
            link_spot: &self.link_spot,
            profiles: &self.profiles,
            minute: self.minute,
            pointed: &self.pointed,
            pressed: &self.pressed,
            menu: self.win.menu.as_ref(),
            picker: self.win.picker.get(),
            above: self.shell.frame.height - self.window.height,
            composer: &self.composer,
            playback: &self.playback,
            modifiers: self.modifiers,
            delete_held: self.delete_held,
            in_server: self.in_server,
            post_author: self.post_author.as_deref(),
            header: &self.header,
            drafts: &self.drafts,
            forum_post: &self.forum_post,
            uploads: &self.uploads,
            searching: &self.searching,
            call: &self.call,
            header_spot: &self.header_spot,
            friends: &self.friends,
            active_now: &self.active_now,
            account_pointed: self.account_pointed,
            browse_filter: &self.sidebar.browse_filter,
            aside_width: crate::thread::aside_width(self),
            open: crate::ctx::Open {
                members: crate::header::members_shown(self),
                aside: crate::thread::aside_shown(self),
                header_tools: crate::window_bar::header_tools(self),
            },
            privacy: crate::privacy::shown(self),
            toast: self.privacy.toast.as_ref(),
        }
    }

    /// Opens Settings on a section, or shows the section in Settings
    /// already open.
    pub fn open_settings(&mut self, section: Section) -> Task<Message> {
        let mut cx = cx!(self);
        let settings = self.win.settings.open(|| Settings::open(&mut cx));
        let task = settings.show(section, &mut cx);
        self.win.settings_section = section;
        Task::batch([task, self.settle()])
    }

    pub fn close_settings(&mut self) -> Task<Message> {
        self.close_settings_for(Why::User)
    }

    pub fn close_settings_for(&mut self, why: Why) -> Task<Message> {
        let mut cx = cx!(self);
        if !self.win.settings.close(&mut cx, why) {
            return Task::none();
        }
        self.settle()
    }

    pub fn settings_event(&mut self, event: Event) -> Task<Message> {
        // Open opens them where they're closed, as the update's notice and
        // a profile's Game Activity do.
        if let Event::Open(section) = event {
            return self.open_settings(section);
        }
        if let Event::Reopen = event {
            return self.open_settings(self.win.settings_section);
        }
        let nightlies = self.layout.prefs.update_nightlies;
        let mut cx = cx!(self);
        // The download goes on if Settings close.
        if let Event::Sounds(SoundsEvent::DiscordDownloaded(done)) = event {
            crate::settings::discords_downloaded(&mut cx, done);
            return self.settle();
        }
        let Some(settings) = self.win.settings.get_mut() else {
            return Task::none();
        };
        let task = settings.update(event, &mut cx);
        self.win.settings_section = settings.section();
        if nightlies != self.layout.prefs.update_nightlies {
            crate::updates::refresh_available(self);
        }
        Task::batch([task, self.settle()])
    }

    pub fn settings_escape(&mut self) -> Task<Message> {
        // A theme colour's pad open on Profiles' form closes first, as on
        // the card's editor.
        if let Some(editor) = self.profiles.editor.get_mut()
            && editor.page
            && let Some(closed) = editor.close_open()
        {
            return Task::batch([closed, self.settle()]);
        }
        let mut cx = cx!(self);
        let task = match self.win.settings.get_mut() {
            Some(settings) => settings.escape(&mut cx),
            None => Task::none(),
        };
        Task::batch([task, self.settle()])
    }

    /// Whether a keybind is being recorded, so the keys go to it.
    pub fn recording_keybind(&self) -> bool {
        self.win.settings.get().is_some_and(Settings::recording)
    }

    /// The camera Voice's settings try, for the window's video sources.
    pub fn camera_test(&self) -> Option<&yapfast_core::picture::Feed> {
        self.win.settings.get()?.camera_test().0
    }

    /// After each message: what the screens asked is done (a screen
    /// closed, menus and popups closed, a preference that others show
    /// heard, the title bar, a look at the releases), the window shows the
    /// theme chosen or previewed, the keys go where they were sent, the
    /// window syncs if anything changed, the videos are placed again if
    /// the camera being tried changed, and keybinds rest while one is
    /// recorded. It touches nothing while nothing was asked.
    pub fn settle(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        self.follow_protected();
        // A sync may close a screen the core closed, whose close asks
        // more; a few passes are enough for any chain the screens make.
        for _ in 0..PASSES {
            if self.requests.is_empty() && !self.dirty {
                break;
            }
            tasks.push(self.settle_pass());
        }
        // What the passes closed or opened may be a protected screen.
        if self.follow_protected() {
            tasks.push(self.settle_pass());
        }
        self.theme.reduced_motion = self.layout.reduced_motion();
        let videos = self
            .win
            .settings
            .get()
            .map(|settings| settings.camera_test())
            .map(|(feed, tries)| (feed.is_some(), tries))
            .unwrap_or_default();
        if videos != self.videos_for {
            self.videos_for = videos;
            crate::call::stage::place_videos(self);
        }
        // Keybinds rest while one is recorded, so pressing a toggle's keys
        // to record them doesn't toggle it.
        let recording = self.recording_keybind();
        if recording != self.keybinds.paused {
            self.keybinds.paused = recording;
            crate::desktop::desktop().pause_keybinds(recording);
        }
        // An accent whose tick stopped mid-colour (the window went still)
        // takes its colour as of now, so it never stays half way.
        self.step_accent(std::time::Instant::now(), true);
        // A resize's glass or a sound choice's cues reach the theme shown.
        self.themes.refresh_metrics(&mut self.theme);
        crate::members::settle_pane(self);
        self.sync_cues();
        crate::privacy::settle(self);
        crate::call::tell_settings(&self.layout);
        self.check_theme_transition();
        Task::batch(tasks)
    }

    /// One pass of [`App::settle`]: the requests, the preferences heard,
    /// the focus, then the sync.
    fn settle_pass(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        let mut focus = None;
        let mut heard: Vec<Pref> = Vec::new();
        let mut theme_applied = false;
        // A close may ask more of its own, so this runs until none is
        // left.
        while !self.requests.is_empty() {
            for request in std::mem::take(&mut self.requests) {
                match request {
                    Request::Close(screen) => self.close_screen(screen, Why::User),
                    Request::OpenSettings(section) => {
                        let mut cx = cx!(self);
                        let settings = self.win.settings.open(|| Settings::open(&mut cx));
                        tasks.push(settings.show(section, &mut cx));
                        self.win.settings_section = section;
                    }
                    Request::CloseMenus => self.win.menu = None,
                    Request::ClosePopups => {
                        crate::call::popups::close_popup(self);
                        // They cover the signal, whose touch says nothing
                        // as it's covered.
                        self.call.details.pointed = false;
                        crate::playback::close_volume_popups(self);
                    }
                    Request::Focus(to) => {
                        self.focus_asked = true;
                        focus = Some(to);
                    }
                    Request::Changed(pref) => {
                        if !heard.contains(&pref) {
                            heard.push(pref);
                        }
                    }
                    Request::ThemeApplied => {
                        theme_applied = true;
                        if !heard.contains(&Pref::Theme) {
                            heard.push(Pref::Theme);
                        }
                    }
                    Request::TitleBar(system) => {
                        tasks.push(crate::window_bar::choose_title_bar(self, system));
                    }
                    Request::DiscordBar(on) => crate::window_bar::show_discord_bar(self, on),
                    Request::SeeThrough => tasks.push(self.see_through_changed()),
                    Request::LookForUpdates(announce) => {
                        crate::updates::look_for_updates(self, announce);
                    }
                    Request::Ask => tasks.push(self.ask()),
                    Request::KeepEmoji { near, first } => {
                        crate::picker::keep_emoji(self, near, first);
                    }
                    Request::Restart => tasks.push(self.restart()),
                    Request::ReadSystemMotion => tasks.push(crate::shell::read_system_motion()),
                    #[cfg(feature = "plugins")]
                    Request::RefreshPlugins => self.refresh_plugins(),
                    Request::PlaceEmoji { target, key } => {
                        tasks.push(crate::picker::place_emoji(self, target, key));
                    }
                    Request::PersonMenu { user, location } => {
                        let at = self.pressed.get();
                        tasks.push(crate::person_menu::open_person_menu(
                            self, &user, at, location,
                        ));
                    }
                    Request::DetectedGamesMenu => {
                        let at = self.pressed.get();
                        tasks.push(crate::settings::open_detected_games_menu(self, at));
                    }
                }
            }
        }
        for pref in heard {
            if pref == Pref::Theme
                && theme_applied
                && let Some(capture) = self.capture_theme_transition()
            {
                tasks.push(capture);
                theme_applied = false;
                continue;
            }
            tasks.push(self.changed(pref));
        }
        if theme_applied {
            self.theme_applied();
        }
        // The keys go where they were sent before the sync, so a field
        // that what the sync opens focuses (the status editor's, as My
        // Account's Custom Status closes Settings) takes them after.
        match focus {
            Some(Focus::Default) => tasks.push(crate::composer::refocus(self)),
            Some(Focus::Nobody) => tasks.push(iced::widget::operation::focus(super::NOBODY)),
            Some(Focus::Id(id)) => tasks.push(iced::widget::operation::focus(id)),
            None => {}
        }
        if std::mem::take(&mut self.dirty) {
            tasks.push(self.sync());
        }
        Task::batch(tasks)
    }

    /// Where the keys go stays explicit (`Request::Focus`), since about a
    /// dozen updates refocus with nothing opened or closed and some
    /// layers keep the keys where they are on purpose. This is the
    /// derived rule's backstop: an update that changed what's on top and
    /// asked nothing through `Request::Focus` is logged at debug, for
    /// finding one that leaves the keys in a field that's gone. Updates
    /// not yet on the contract focus with a task of their own and show
    /// here too.
    pub(super) fn focus_backstop(&self, top: Option<super::layers::Layer>) {
        let now = self.layers().next();
        if now != top && !self.focus_asked {
            tracing::debug!(from = ?top, to = ?now, "the top layer changed with no focus asked");
        }
    }

    /// Closes a screen the window opened, running its close.
    fn close_screen(&mut self, screen: Screen, why: Why) {
        let mut cx = cx!(self);
        match screen {
            Screen::Settings => {
                self.win.settings.close(&mut cx, why);
            }
            Screen::Picker => {
                self.win.picker.close(&mut cx, why);
            }
            Screen::TagCard => {
                self.win.tag_card.close(&mut cx, why);
            }
        }
    }

    /// A preference others show changed: the root does its part, then each
    /// screen open hears of it.
    pub(super) fn changed(&mut self, pref: Pref) -> Task<Message> {
        let mut task = Task::none();
        match pref {
            Pref::Clock | Pref::Rows | Pref::Language => {
                let none = super::Messages::default();
                self.measure(&none, true);
                self.dirty = true;
            }
            Pref::Roster => self.show_roster(false),
            Pref::Sidebar => {
                // The header is made again only as the lists' key changes.
                self.lists_shown = None;
                self.dirty = true;
            }
            Pref::Keybinds => task = crate::keybinds::watch_keybinds(self),
            Pref::Idle => crate::away::idle_setting_changed(self),
            Pref::Theme => {
                self.shown_protected = self.protected();
                let before = self.theme.id.clone();
                self.show_wanted_theme();
                // Another theme may bring its own window look.
                if self.theme.id != before {
                    task = self.see_through_changed();
                }
                if self.theme_icon_changed() {
                    task = Task::batch([
                        task,
                        self.change_desktop_icon(crate::desktop::IconTarget::Application),
                    ]);
                }
            }
            Pref::DesktopIcon(target) => task = self.change_desktop_icon(target),
            Pref::Noise => {
                let suppressor = self.layout.voice.noise_suppression;
                if suppressor != yapfast_core::noise::Suppressor::Off {
                    self.call.noise_last = suppressor;
                }
            }
        }
        let cx = cx!(self);
        if let Some(settings) = self.win.settings.get_mut() {
            settings.changed(pref, &cx);
        }
        task
    }
}
