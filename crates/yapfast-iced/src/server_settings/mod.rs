//! A Discord server's settings: on the settings frame (`sheet.rs`), the
//! pages this account may change down the left under Discord's groups,
//! headed by the server's name, with Delete Server last for its owner; the
//! open page on the right, and Discord's bar over its foot once its draft
//! differs from what Discord has. Leaving the page or the settings with
//! changes shakes the bar instead.
//!
//! What each page holds, and what this account may do there, is the core's
//! (`ServerSettings`, opened by `Action::OpenServerSettings`); the screen
//! keeps only what's its own while it's open ([`Screen`]: an open
//! dropdown, a multi-line text, the bar's shake) and lets go of it, and of
//! the pages' pictures, when the settings close. Each page's view and
//! controls are in its module.

mod expressions;
mod extras;
mod moderation;
mod ownership;
pub(crate) mod people;
mod profile;
pub(crate) mod roles;
mod soundboard;

use std::path::PathBuf;

use iced::{
    Element, Length, Task,
    widget::{column, operation},
};
use yapfast_core::{
    application::{
        Action, AppState, AuditInput, BanInput, EmojiInput, InviteInput, MemberInput,
        OwnershipInput, RoleInput, ServerExtraInput, ServerSettings, SettingsChoice, SettingsPage,
        SettingsText, SettingsToggle, SoundInput, StickerInput,
    },
    chat::{ServerPicture, SettingsSection},
    i18n::tr,
};

use crate::{
    app::Message,
    ctx::{Ctx, Cx, Focus, Request},
    field::{self, Draft},
    form,
    pictures::Icon,
    sheet::{Nav, sheet},
    slot::{Closes, Slot, Why},
};

/// The description's field on Server Profile.
const DESCRIPTION: &str = "server-description";

/// Which dropdown is open, at most one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    SystemChannel,
    AfkChannel,
    AfkTimeout,
    AuditUser,
    AuditAction,
    MembersSort,
    MembersPage,
    InviteAge,
    InviteUses,
    PauseHours,
    WebhookChannel,
}

/// The settings' own state while they're open.
#[derive(Default)]
pub struct Screen {
    /// The server whose settings these are.
    server: String,
    open: Option<Drop>,
    shake: form::Shake,
    /// Server Profile's description, which the field edits in place.
    description: Draft,
    /// Roles' own: the custom colour and the emoji being typed, a role's
    /// More menu, the row being dragged.
    roles: roles::Local,
    /// Members' row whose menu is open.
    people: people::Local,
    /// Emoji's own: a name being written, the list's viewport.
    expressions: expressions::Local,
    /// The open dialog's field that took the keys when it showed.
    focused: Option<&'static str>,
}

/// What's done in the settings.
#[derive(Clone, Debug)]
pub enum Event {
    Section(SettingsSection),
    /// Delete Server, from the column.
    DeleteServer,
    Close,
    Write(SettingsText, String),
    Description(field::Event),
    Toggle(SettingsToggle),
    Choose(SettingsChoice),
    Drop(Drop),
    /// A picture's button: the file dialog, then what was chosen.
    Pick(ServerPicture),
    Picked(ServerPicture, PathBuf),
    Remove(ServerPicture),
    Undo,
    Save,
    /// The bar's shake steps and its red ending.
    Shake(form::ShakeStep),
    Role(RoleInput),
    RoleLocal(roles::Event),
    Member(MemberInput),
    MemberLocal(people::Event),
    Invite(InviteInput),
    Ban(BanInput),
    Audit(AuditInput),
    Emoji(EmojiInput),
    Sticker(StickerInput),
    Soundboard(SoundInput),
    PickSound,
    ExpressionLocal(expressions::Event),
    Ownership(OwnershipInput),
    Extra(ServerExtraInput),
    Copy(String),
}

fn message(event: Event) -> Message {
    Message::ServerSettings(event)
}

impl Screen {
    /// The settings open on `server`.
    fn open(server: String, _cx: &mut Cx<'_>) -> Self {
        Self {
            server,
            ..Self::default()
        }
    }

    /// Takes in the core's settings: the description's field follows the
    /// core, a dialog's field takes the keys as it shows, and the bar
    /// shakes when leaving was refused.
    fn sync(&mut self, core: &ServerSettings) -> Task<Message> {
        // The description's field follows the core, as after Reset.
        if let Some(SettingsPage::Profile(page)) = &core.page
            && self.description.text() != page.description
        {
            self.description.reset(&page.description);
        }
        // A dialog's field takes the keys when it shows: Upload Emoji's
        // name, the server's name to delete it, the emailed code.
        let field = core
            .ownership
            .as_ref()
            .and_then(ownership::dialog_field)
            .or(match &core.page {
                Some(SettingsPage::Emoji(page)) => expressions::dialog_field(page),
                _ => None,
            });
        let mut tasks = vec![];
        if self.focused != field {
            self.focused = field;
            tasks.extend(field.map(|id| operation::focus(iced::widget::Id::new(id))));
        }
        tasks.push(
            self.shake
                .start(core.nudge, |step| message(Event::Shake(step))),
        );
        Task::batch(tasks)
    }

    /// The pictures the open page shows, its lists' in view of a window
    /// `height` tall.
    pub fn pictures(&self, state: &AppState, height: f32) -> Vec<String> {
        let Some(core) = state.server_settings.as_ref() else {
            return Vec::new();
        };
        let mut urls = Vec::new();
        match &core.page {
            Some(SettingsPage::Profile(page)) => {
                urls.extend(page.icon().0.map(str::to_owned));
            }
            Some(SettingsPage::BoostPerks(page)) => {
                for kind in [ServerPicture::Banner, ServerPicture::Splash] {
                    urls.extend(page.picture(kind).0.map(str::to_owned));
                }
            }
            Some(SettingsPage::Roles(page)) => urls.extend(roles::pictures(page)),
            Some(SettingsPage::Members(page)) => {
                urls.extend(people::member_pictures(page, &self.people, height));
            }
            Some(SettingsPage::Invites(page)) => urls.extend(people::invite_pictures(page)),
            Some(SettingsPage::Bans(page)) => urls.extend(moderation::ban_pictures(page)),
            Some(SettingsPage::AuditLog(page)) => urls.extend(moderation::audit_pictures(page)),
            Some(SettingsPage::Emoji(page)) => {
                urls.extend(expressions::emoji_pictures(page, &self.expressions, height));
            }
            Some(SettingsPage::Stickers(page)) => urls.extend(expressions::sticker_pictures(page)),
            Some(SettingsPage::Soundboard(page)) => urls.extend(soundboard::pictures(page)),
            _ => {}
        }
        if let Some(ownership) = &core.ownership {
            urls.extend(ownership::pictures(state, ownership));
        }
        urls
    }

    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        self.rename_written(&event, cx);
        let action = match event {
            Event::Section(section) => {
                self.open = None;
                cx.dispatch(Action::ServerSettingsSection(section));
                return operation::snap_to(
                    iced::widget::Id::new(crate::sheet::PAGE),
                    iced::widget::scrollable::RelativeOffset::START,
                );
            }
            Event::DeleteServer => Action::Ownership(OwnershipInput::Delete),
            Event::Close => Action::CloseServerSettings,
            Event::Write(field, text) => Action::WriteServerSetting { field, text },
            Event::Description(event) => match event {
                field::Event::Edited(text, _) => Action::WriteServerSetting {
                    field: SettingsText::Description,
                    text,
                },
                _ => return Task::none(),
            },
            Event::Toggle(toggle) => Action::ToggleServerSetting(toggle),
            Event::Choose(choice) => {
                self.open = None;
                Action::ChooseServerSetting(choice)
            }
            Event::Drop(drop) => {
                self.open = (self.open != Some(drop)).then_some(drop);
                return Task::none();
            }
            Event::Pick(kind) => return pick(kind),
            Event::Picked(kind, path) => Action::PickServerPicture { kind, path },
            Event::Remove(kind) => Action::RemoveServerPicture(kind),
            Event::Undo => Action::UndoServerSettings,
            Event::Save => Action::SaveServerSettings,
            Event::Shake(step) => {
                return self.shake.step(step, |step| message(Event::Shake(step)));
            }
            Event::Role(input) => {
                // Add members' search takes the keys as it opens.
                let focus = matches!(input, RoleInput::AddMembers);
                // A choice from a row's More menu is the end of it.
                self.roles.close_menu();
                cx.dispatch(Action::Roles(input));
                return if focus {
                    roles::focus_candidates()
                } else {
                    Task::none()
                };
            }
            Event::RoleLocal(event) => return self.roles_local(event, cx),
            Event::Member(input) => {
                self.open = None;
                Action::Members(input)
            }
            Event::MemberLocal(event) => return self.members_local(event, cx),
            Event::Invite(input) => {
                self.open = None;
                Action::Invites(input)
            }
            Event::Ban(input) => Action::Bans(input),
            Event::Audit(input) => {
                self.open = None;
                Action::AuditLog(input)
            }
            Event::Emoji(input) => Action::Emoji(input),
            Event::Sticker(input) => Action::Stickers(input),
            Event::Soundboard(input) => Action::Soundboard(input),
            Event::PickSound => return pick_sound(),
            Event::ExpressionLocal(event) => return self.expressions_local(event, cx),
            Event::Ownership(input) => Action::Ownership(input),
            Event::Extra(input) => {
                self.open = None;
                Action::ServerExtra(input)
            }
            Event::Copy(text) => return iced::clipboard::write(text),
        };
        cx.dispatch(action);
        Task::none()
    }

    /// Escape in the settings: an open dropdown or menu closes, then a
    /// dialog over the page, then the settings (unless they have changes,
    /// which shakes the bar). A member's menu or profile over them is the
    /// root's, which closes it first.
    pub fn escape(&mut self, cx: &mut Cx<'_>) -> Task<Message> {
        if self.open.take().is_some() || self.roles.close_menu() {
            return Task::none();
        }
        let close = dialog_cancel(cx.state().server_settings.as_ref()).unwrap_or(Event::Close);
        self.update(close, cx)
    }
}

impl Closes for Screen {
    /// The keys go back to where they were, unless the window went.
    fn close(&mut self, cx: &mut Cx<'_>, why: Why) {
        if why != Why::Window {
            cx.request(Request::Focus(Focus::Default));
        }
    }
}

/// The screen follows the core's settings: made as they open (or open on
/// another server), closed as they close.
pub fn follow(slot: &mut Slot<Screen>, cx: &mut Cx<'_>) -> Task<Message> {
    let key = cx
        .state()
        .server_settings
        .as_ref()
        .map(|core| core.server.clone());
    let Some(screen) = slot.follow(
        key,
        cx,
        |screen, server| screen.server == *server,
        Screen::open,
    ) else {
        return Task::none();
    };
    match cx.state().server_settings.as_ref() {
        Some(core) => screen.sync(core),
        None => Task::none(),
    }
}

/// What closes the dialog open over the page, if one is.
fn dialog_cancel(core: Option<&ServerSettings>) -> Option<Event> {
    let core = core?;
    if core.ownership.is_some() {
        return Some(Event::Ownership(OwnershipInput::Cancel));
    }
    match core.page.as_ref()? {
        SettingsPage::Roles(page) if page.confirm.is_some() => Some(Event::Role(RoleInput::Cancel)),
        SettingsPage::Roles(page) if page.adding.is_some() => {
            Some(Event::Role(RoleInput::CloseAdding))
        }
        SettingsPage::Bans(page) if page.open.is_some() => Some(Event::Ban(BanInput::Close)),
        SettingsPage::Invites(page) if page.security.is_some() => {
            Some(Event::Invite(InviteInput::CloseSecurity))
        }
        SettingsPage::Emoji(page) if page.upload.is_some() => {
            Some(Event::Emoji(EmojiInput::Cancel))
        }
        SettingsPage::Stickers(page) if page.draft.is_some() => {
            Some(Event::Sticker(StickerInput::Cancel))
        }
        SettingsPage::Soundboard(page) if page.confirm.is_some() || page.draft.is_some() => {
            Some(Event::Soundboard(SoundInput::Cancel))
        }
        SettingsPage::Integrations(page) if page.confirm.is_some() => {
            Some(Event::Extra(ServerExtraInput::Cancel))
        }
        SettingsPage::Template(page) if page.confirm => {
            Some(Event::Extra(ServerExtraInput::Cancel))
        }
        _ => None,
    }
}

/// The settings over the dimmed window, with what's open over them.
pub fn view<'a>(screen: &'a Screen, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let core = cx.state.server_settings.as_ref()?;
    Some(View { s: screen, cx }.view(core))
}

/// The settings' state and what they read, as their pages draw them.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub(crate) s: &'a Screen,
    pub(crate) cx: Ctx<'a>,
}

impl<'a> View<'a> {
    /// The settings over the dimmed window, with what's open over them.
    fn view(self, core: &'a ServerSettings) -> Element<'a, Message> {
        let screen = self.s;
        let theme = self.cx.look.theme;
        let mut page = column![].spacing(form::GAP).width(Length::Fill);
        let mut fill = false;
        if core.loading() {
            page = page.push(form::note(theme, tr("Loading...")));
        }
        if let Some(shown) = &core.page {
            let (view, fills) = match shown {
                SettingsPage::Profile(page) => {
                    (self.server_profile_page(core, page, screen), false)
                }
                SettingsPage::Engagement(page) => (self.engagement_page(core, page, screen), false),
                SettingsPage::BoostPerks(page) => (self.boost_page(core, page), false),
                SettingsPage::Roles(page) => self.roles_page(core, page, screen),
                SettingsPage::Safety(page) => (self.safety_page(core, page), false),
                SettingsPage::Bans(page) => (self.bans_page(core, page), true),
                SettingsPage::AuditLog(page) => (self.audit_page(page, screen), true),
                SettingsPage::Members(page) => (self.members_page(core, page, screen), true),
                SettingsPage::Invites(page) => (self.invites_page(core, page, screen), true),
                SettingsPage::Emoji(page) => (self.emoji_page(core, page, screen), true),
                SettingsPage::Stickers(page) => (self.stickers_page(core, page), false),
                SettingsPage::Soundboard(page) => (self.soundboard_page(core, page), false),
                SettingsPage::Integrations(page) => {
                    (self.integrations_page(core, page, screen), false)
                }
                SettingsPage::Template(page) => (self.template_page(page), false),
            };
            fill = fills;
            page = page.push(view);
        }
        if let Some(problem) = core.problem() {
            page = page.push(form::error(theme, problem));
        }
        if let Some(error) = &core.error {
            page = page.push(form::error(theme, error.as_str()));
        }
        let bar = ((core.changed() || core.saving) && !core.immediate()).then(|| {
            form::Unsaved {
                pad: 12.0,
                radius: crate::sheet::BAR_RADIUS,
                saving: core.saving,
                may_reset: true,
                may_save: core.ready(),
                shake: screen.shake,
                undo: message(Event::Undo),
                save: message(Event::Save),
            }
            .view(theme)
        });
        let frame = sheet(
            self.server_nav(core),
            page,
            message(Event::Close),
            tr("Server settings"),
        )
        .bar(bar)
        .fill(fill)
        .view(self.cx.look);
        let mut layers = iced::widget::stack![frame];
        for dialog in self.server_dialogs(core, screen) {
            layers = layers.push(dialog);
        }
        layers.into()
    }

    /// The dialogs a page opens over the settings.
    fn server_dialogs(
        self,
        core: &'a ServerSettings,
        screen: &'a Screen,
    ) -> Vec<Element<'a, Message>> {
        let mut dialogs = Vec::new();
        match &core.page {
            Some(SettingsPage::Roles(page)) => dialogs.extend(self.roles_dialogs(page, screen)),
            Some(SettingsPage::Bans(page)) => dialogs.extend(self.ban_dialog(core, page)),
            Some(SettingsPage::Invites(page)) => dialogs.extend(self.security_dialog(page, screen)),
            Some(SettingsPage::Emoji(page)) => dialogs.extend(self.emoji_dialog(page)),
            Some(SettingsPage::Stickers(page)) => dialogs.extend(self.sticker_dialog(core, page)),
            Some(SettingsPage::Soundboard(page)) => dialogs.extend(self.soundboard_dialog(page)),
            Some(SettingsPage::Integrations(_) | SettingsPage::Template(_)) => {
                dialogs.extend(self.extras_dialog(core));
            }
            _ => {}
        }
        if let Some(ownership) = &core.ownership {
            dialogs.push(self.ownership_dialog(&core.server, ownership));
        }
        dialogs
    }

    /// The pages' column: the server's name over the pages this account may
    /// change, under Discord's Expression, People, Apps and Moderation,
    /// then after a line Server Template and, for its owner, Delete Server. A heading with nothing
    /// under it goes, as the server's name does for someone who may only
    /// manage roles.
    fn server_nav(self, core: &'a ServerSettings) -> Vec<Nav<'a, Message>> {
        let app = &self.cx.app;
        let name = app
            .state
            .servers
            .iter()
            .find(|known| known.id == core.server)
            .map(|known| known.name.to_uppercase())
            .unwrap_or_default();
        let mut rows = vec![Nav::Heading(name.into())];
        let mut group = "";
        let mut lined = false;
        for section in app.settings_sections(&core.server) {
            let heading = match section {
                SettingsSection::Emoji
                | SettingsSection::Stickers
                | SettingsSection::Soundboard => tr("EXPRESSION"),
                SettingsSection::Members | SettingsSection::Roles | SettingsSection::Invites => {
                    tr("PEOPLE")
                }
                SettingsSection::Integrations => tr("APPS"),
                SettingsSection::Safety | SettingsSection::AuditLog | SettingsSection::Bans => {
                    tr("MODERATION")
                }
                _ => "",
            };
            if section == SettingsSection::Template {
                // After a line with no heading, over Delete Server, as
                // Discord's client has it.
                rows.push(Nav::Line);
                lined = true;
            } else if heading != group {
                group = heading;
                rows.push(Nav::Heading(heading.into()));
            }
            let (label, icon) = section_look(section);
            rows.push(Nav::Page {
                label: label.into(),
                icon,
                selected: core.section == section,
                danger: false,
                press: message(Event::Section(section)),
            });
        }
        if app.may_give_up(&core.server) {
            if !lined {
                rows.push(Nav::Line);
            }
            rows.push(Nav::Page {
                label: tr("Delete Server").into(),
                icon: Icon::Trash,
                selected: false,
                danger: true,
                press: message(Event::DeleteServer),
            });
        }
        let mut kept: Vec<Nav<'a, Message>> = Vec::with_capacity(rows.len());
        for row in rows {
            let heading = matches!(row, Nav::Heading(_) | Nav::Line);
            if heading
                && kept
                    .last()
                    .is_some_and(|last| matches!(last, Nav::Heading(_)))
            {
                kept.pop();
            }
            kept.push(row);
        }
        if kept
            .last()
            .is_some_and(|last| matches!(last, Nav::Heading(_) | Nav::Line))
        {
            kept.pop();
        }
        kept
    }
}

/// A page's name and icon in the column.
fn section_look(section: SettingsSection) -> (&'static str, Icon) {
    match section {
        SettingsSection::Profile => (tr("Server Profile"), Icon::Pencil),
        SettingsSection::Engagement => (tr("Engagement"), Icon::Bell),
        SettingsSection::BoostPerks => (tr("Boost Perks"), Icon::Pin),
        SettingsSection::Members => (tr("Members"), Icon::Users),
        SettingsSection::Roles => (tr("Roles"), Icon::Shield),
        SettingsSection::Invites => (tr("Invites"), Icon::Chain),
        SettingsSection::Integrations => (tr("Integrations"), Icon::Settings),
        SettingsSection::Safety => (tr("Safety Setup"), Icon::Lock),
        SettingsSection::AuditLog => (tr("Audit Log"), Icon::History),
        SettingsSection::Bans => (tr("Bans"), Icon::Gavel),
        SettingsSection::Emoji => (tr("Emoji"), Icon::Smile),
        SettingsSection::Stickers => (tr("Stickers"), Icon::StickyNote),
        SettingsSection::Soundboard => (tr("Soundboard"), Icon::Soundboard),
        SettingsSection::Template => (tr("Server Template"), Icon::Copy),
    }
}

/// The system's file dialog for a soundboard sound (MP3 or OGG).
fn pick_sound() -> Task<Message> {
    Task::perform(
        async move {
            rfd::AsyncFileDialog::new()
                .set_title(tr("Upload Sound"))
                .add_filter("Audio", &["mp3", "ogg"][..])
                .pick_file()
                .await
                .map(|file| file.path().to_owned())
        },
        move |path| match path {
            Some(path) => message(Event::Soundboard(SoundInput::PickFile(path))),
            None => Message::Nothing,
        },
    )
}

/// The system's file dialog for one of the server's pictures.
fn pick(kind: ServerPicture) -> Task<Message> {
    Task::perform(
        async move {
            rfd::AsyncFileDialog::new()
                .set_title(match kind {
                    ServerPicture::Icon => tr("Change Server Icon"),
                    ServerPicture::Banner => tr("Upload Server Banner"),
                    ServerPicture::Splash => tr("Upload Invite Background"),
                    ServerPicture::RoleIcon => tr("Choose Role Icon"),
                    ServerPicture::Emoji => tr("Upload Emoji"),
                    ServerPicture::Sticker => tr("Upload Sticker"),
                })
                .add_filter(
                    tr("Pictures"),
                    // Discord's stickers are PNG, APNG, JPEG or GIF.
                    if kind == ServerPicture::Sticker {
                        &["png", "apng", "jpg", "jpeg", "gif"][..]
                    } else {
                        &["png", "jpg", "jpeg", "gif", "webp"][..]
                    },
                )
                .pick_file()
                .await
                .map(|file| file.path().to_owned())
        },
        move |path| match path {
            Some(path) => message(Event::Picked(kind, path)),
            None => Message::Nothing,
        },
    )
}

/// A picture of the server's in a box: the one Discord has by its address,
/// or a new one's preview, cut to cover `width` by `height` with round
/// corners; `empty` without either.
fn picture_box<'a>(
    app: Ctx<'a>,
    url: Option<&str>,
    new: Option<&std::sync::Arc<yapfast_core::chat::Picture>>,
    width: f32,
    height: f32,
    radius: f32,
    empty: Element<'a, Message>,
) -> Element<'a, Message> {
    let handle = match (new, url) {
        (Some(picture), _) => app.fit(picture, width as u32, height as u32, true),
        (None, Some(url)) => app.picture(url, width as u32, height as u32, true),
        (None, None) => None,
    };
    match handle {
        Some(handle) => crate::widgets::Pic::new(handle, iced::Size::new(width, height))
            .radius(radius)
            .into(),
        None => {
            let sunken = app.look.theme.sunken;
            iced::widget::container(empty)
                .center_x(width)
                .center_y(height)
                .style(move |_| crate::style::rounded(sunken, radius))
                .into()
        }
    }
}
