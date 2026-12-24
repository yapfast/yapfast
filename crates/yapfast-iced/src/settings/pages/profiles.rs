//! Profiles: this account's profile as Discord's Settings has it, with a
//! Main Profile tab and a Per-server Profiles tab (pick a server, then its
//! nickname, avatar, banner, About Me and pronouns), and the card they make
//! as a preview beside the form. The form is the profile editor's
//! (`profile::editor::page`); this is its tabs, its server list, the bar
//! that asks to save, and what leaving it with changes does.

use iced::{
    Alignment, Element, Length, Task,
    widget::{column, container, row},
};
use yapfast_core::application::{Action, AppState};
use yapfast_core::i18n::tr;

use super::super::{Drop, Event, Page, Settings};
use crate::{
    app::Message,
    controls::{self, Tab as TabLook},
    ctx::Cx,
    fonts::SEMIBOLD,
    form,
};

/// The page's two tabs, as Discord names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Main,
    Servers,
}

/// What's done on the page.
#[derive(Clone, Debug)]
pub enum ProfilesEvent {
    Tab(Tab),
    /// A server chosen, by its id.
    Server(String),
    Shake(form::ShakeStep),
}

/// What the page keeps: the tab, and how the bar shakes.
#[derive(Default)]
pub struct Profiles {
    tab: Tab,
    nudge: u32,
    shake: form::Shake,
}

fn message(event: ProfilesEvent) -> Message {
    crate::app::settings(Event::Profiles(event))
}

/// The page's editor in the core, if it has one open.
fn editor(state: &AppState) -> Option<&yapfast_core::application::ProfileEditor> {
    state.profile_editor.as_ref().filter(|core| core.page)
}

/// Whether leaving the editor would lose what was written, or what's
/// being saved.
pub(in crate::settings) fn unsaved(state: &AppState) -> bool {
    editor(state).is_some_and(|core| core.change().is_some() || core.saving)
}

/// The tab to show: the open editor's, else the one chosen.
fn shown(state: &AppState, chosen: Tab) -> Tab {
    match editor(state) {
        Some(core) if core.main() => Tab::Main,
        Some(_) => Tab::Servers,
        None => chosen,
    }
}

impl Settings {
    /// Refuses to leave the editor with changes: the bar shakes, as
    /// Discord's does.
    pub(in crate::settings) fn refuse_leaving(&mut self, cx: &Cx<'_>) -> Option<Task<Message>> {
        if !unsaved(cx.state()) {
            return None;
        }
        self.profiles.nudge = self.profiles.nudge.wrapping_add(1);
        Some(self.profiles.shake.start(self.profiles.nudge, |step| {
            message(ProfilesEvent::Shake(step))
        }))
    }

    /// The page opens: on the tab of the editor open (a server's profile
    /// asked for from its menu), else on the main profile, which it asks for.
    pub(in crate::settings) fn enter_profiles(&mut self, cx: &mut Cx<'_>) {
        match editor(cx.state()) {
            Some(core) => {
                self.profiles.tab = if core.main() { Tab::Main } else { Tab::Servers };
            }
            None => {
                self.profiles.tab = Tab::Main;
                cx.dispatch(Action::EditProfileInSettings);
            }
        }
    }

    /// The page closes: what it has open goes.
    pub(in crate::settings) fn leave_profiles(&mut self, cx: &mut Cx<'_>) {
        if editor(cx.state()).is_some() {
            cx.dispatch(Action::CloseProfileEditor);
        }
        self.profiles = Profiles::default();
    }

    pub(in crate::settings) fn profiles_event(
        &mut self,
        event: ProfilesEvent,
        cx: &mut Cx<'_>,
    ) -> Task<Message> {
        match event {
            ProfilesEvent::Shake(step) => {
                return self
                    .profiles
                    .shake
                    .step(step, |step| message(ProfilesEvent::Shake(step)));
            }
            ProfilesEvent::Tab(tab) => {
                if let Some(refused) = self.refuse_leaving(cx) {
                    return refused;
                }
                self.open = None;
                self.profiles.tab = tab;
                let core = editor(cx.state());
                match tab {
                    Tab::Main if core.is_none_or(|core| !core.main()) => {
                        cx.dispatch(Action::EditProfileInSettings);
                    }
                    Tab::Servers if core.is_some_and(|core| core.main()) => {
                        cx.dispatch(Action::CloseProfileEditor);
                    }
                    _ => {}
                }
            }
            ProfilesEvent::Server(id) => {
                if let Some(refused) = self.refuse_leaving(cx) {
                    return refused;
                }
                self.open = None;
                cx.dispatch(Action::EditServerProfile(id));
            }
        }
        cx.touch();
        Task::none()
    }
}

impl<'a> Page<'a> {
    /// The tabs, over the form and its preview.
    pub(in crate::settings) fn profiles_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let state = self.cx.state;
        let tab = shown(state, self.s.profiles.tab);
        let tabs = row![
            self.tab_head(tr("Main Profile"), Tab::Main, tab),
            self.tab_head(tr("Per-server Profiles"), Tab::Servers, tab),
        ]
        .spacing(24);
        let mut parts: Vec<Element<'a, Message>> = vec![
            crate::widgets::motion::tabs(
                tabs,
                usize::from(tab == Tab::Servers),
                theme.accent,
                theme.reduced_motion,
            ),
            form::rule(theme),
        ];
        if tab == Tab::Servers {
            parts.push(self.server_choice());
        }
        let form_ = crate::profile::editor::profiles_form(self.cx);
        let preview = crate::profile::editor::preview_card(self.cx);
        match (form_, preview) {
            (Some(form_), Some(preview)) => {
                let preview =
                    column![form::heading(theme, tr("PREVIEW")), preview].spacing(form::TIGHT);
                if self.room_for_preview() {
                    parts.push(
                        row![
                            container(form_).width(Length::Fill),
                            container(preview).width(crate::profile::WIDTH)
                        ]
                        .spacing(32)
                        .into(),
                    );
                } else {
                    parts.push(preview.into());
                    parts.push(form_);
                }
            }
            _ if tab == Tab::Servers && editor(state).is_none() => {
                parts.push(form::note(
                    theme,
                    tr("Choose a server to change your nickname, avatar, banner and About Me there. What you leave alone stays as your main profile has it."),
                ));
            }
            _ => parts.push(form::note(theme, tr("Loading your profile..."))),
        }
        form::page(parts)
    }

    /// One tab's head, bold with a bar under it while chosen.
    fn tab_head(self, label: &'static str, tab: Tab, shown: Tab) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        controls::tab(
            TabLook {
                label,
                chosen: tab == shown,
                ink: theme.text,
                rest: theme.muted,
                bar: iced::Color::TRANSPARENT,
                height: 28.0,
                rest_font: SEMIBOLD,
                reduced_motion: self.cx.layout.reduced_motion(),
            },
            message(ProfilesEvent::Tab(tab)),
        )
    }

    /// Whether the page is wide enough for the preview to stand beside the
    /// form.
    fn room_for_preview(self) -> bool {
        self.cx.look.window.width - 2.0 * super::super::MARGIN - super::super::NAV
            >= crate::profile::WIDTH + 2.0 * form::PAGE_SIDE + 32.0 + 300.0
    }

    /// The servers' dropdown on the Per-server Profiles tab.
    fn server_choice(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let servers: Vec<_> = self
            .cx
            .state
            .servers
            .iter()
            .filter(|server| server.discord)
            .collect();
        let chosen = editor(self.cx.state)
            .and_then(|core| core.server.as_deref())
            .and_then(|id| servers.iter().position(|server| server.id == id));
        let names: Vec<String> = servers.iter().map(|server| server.name.clone()).collect();
        let ids: Vec<String> = servers.iter().map(|server| server.id.clone()).collect();
        let open = self.s.open == Some(Drop::ProfileServer);
        let dropdown = form::dropdown(
            names,
            chosen,
            open,
            crate::app::settings(Event::Drop(Drop::ProfileServer)),
            move |index| message(ProfilesEvent::Server(ids[index].clone())),
        )
        .placeholder(tr("Choose a server"))
        .view(self.cx.look);
        container(form::group([form::heading(theme, tr("SERVER")), dropdown]))
            .max_width(form::COLUMN / 2.0)
            .align_y(Alignment::Start)
            .into()
    }

    /// The bar that asks to save, over the page's foot once something
    /// changed.
    pub(in crate::settings) fn profiles_bar(self) -> Option<Element<'a, Message>> {
        let core = editor(self.cx.state)?;
        if core.change().is_none() && !core.saving {
            return None;
        }
        let ready = !core.loading() && !core.saving;
        let may_save =
            ready && core.reading.is_none() && core.too_long().is_none() && core.accent().is_ok();
        Some(
            form::Unsaved {
                pad: 12.0,
                radius: crate::sheet::BAR_RADIUS,
                saving: core.saving,
                may_reset: ready,
                may_save,
                shake: self.s.profiles.shake,
                undo: crate::profile::editor::message_undo(),
                save: crate::profile::editor::message_save(),
            }
            .view(self.cx.look.theme),
        )
    }
}
