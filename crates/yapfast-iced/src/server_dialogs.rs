//! The dialogs a Discord server's, category's, channel's, rail folder's or
//! Events list's menu opens: the invite link, Join a Server and a clicked
//! invite's, making, copying or deleting a channel or category, which asks
//! before leaving a server or group too, a group's Edit Group, a folder's
//! Folder Settings, the scheduled-event editor, and whether a channel dragged
//! into a category takes its permissions. What each shows and does is the
//! core's (`state.invite`, `state.join`, `state.channel_dialog`,
//! `state.leave`, `state.group_edit`, `state.folder_settings`,
//! `state.event_editor`, `state.move_sync`);
//! the dialogs keep only what's being chosen or typed in them
//! ([`Dialogs`]), from when the core opens one to when it closes it. Each
//! is drawn in `dialog::dialog`'s frame; Escape or a click outside closes
//! it.

use iced::{
    Alignment, Element, Length, Task,
    keyboard::key,
    widget::{Id, Space, button, column, container, operation, row, stack, text, tooltip},
};
use yapfast_core::{
    application::{
        Action, AppState, ChannelAsk, EVENT_DESCRIPTION_LIMIT, EventField, FOLDER_COLORS,
        INVITE_AGES, INVITE_USES,
    },
    chat::{ChannelKind, ChannelSettings, EventKind, ServerPrivacy},
    i18n::{self, later, tr},
};

use crate::{
    app::{Message, NOBODY},
    controls::{self, Kind, action},
    ctx::{Ctx, Cx, Focus, Request},
    dialog::buttons,
    form,
    pictures::{Face, Icon},
    style::rounded,
};

/// The dialogs' widths: the invite's and the channel's, and Join a
/// Server's.
const WIDE: f32 = 460.0;
const NARROW: f32 = 440.0;
/// The invite link's box.
const LINK: f32 = 44.0;
/// The fields' ids.
const JOIN_FIELD: &str = "join-invite";
const CREATE_SERVER_FIELD: &str = "create-server-name";
const CHANNEL_FIELD: &str = "channel-name";
const FOLDER_FIELD: &str = "folder-name";
pub const GROUP_NAME_FIELD: &str = "group-edit-name";
/// The fields of the scheduled-event editor.
const EVENT_LOCATION_FIELD: &str = "event-location";
const EVENT_NAME_FIELD: &str = "event-name";
const EVENT_START_DATE: &str = "event-start-date";
const EVENT_START_TIME: &str = "event-start-time";
const EVENT_END_DATE: &str = "event-end-date";
const EVENT_END_TIME: &str = "event-end-time";
const EVENT_DESCRIPTION_FIELD: &str = "event-description";
/// Folder Settings' colour swatches: their side, and the gap between them.
const SWATCH: f32 = 28.0;
const SWATCH_GAP: f32 = 8.0;
/// Edit Group's icon, as Discord's dialog draws it, and the pencil on it.
const GROUP_ICON: f32 = 120.0;
const GROUP_PENCIL: f32 = 32.0;
/// The question before discarding Edit Group's changes.
const DISCARD_WIDTH: f32 = 400.0;

/// The choices for a new invite link, as Discord's dialog words them, in
/// the order of `INVITE_AGES` and `INVITE_USES`.
const AGES: [&str; 7] = [
    later("30 min"),
    later("1 hr"),
    later("6 hr"),
    later("12 hr"),
    later("1 day"),
    later("7 days"),
    later("Never"),
];
const USES: [&str; 7] = [later("No limit"), "1", "5", "10", "25", "50", "100"];

/// What's being chosen or typed in the open dialogs.
#[derive(Default)]
pub struct Dialogs {
    /// The invite dialog's next link (each an index into its list), and the
    /// link last copied, while it's open.
    invite: Option<InviteChoice>,
    /// Join a Server's field, while it's open.
    join: Option<String>,
    /// The channel dialog's name and kind, while it's open.
    channel: Option<ChannelDraft>,
    /// Whether the leave dialog showed at the last sync.
    leave_shown: bool,
    /// Whether the server privacy dialog showed at the last sync.
    privacy_shown: bool,
    /// Whether Create a Server showed at the last sync.
    create_shown: bool,
    /// Whether Edit Group showed at the last sync.
    group_shown: bool,
    /// Whether Folder Settings showed at the last sync.
    folder_shown: bool,
    /// The scheduled-event editor's description, which its area edits in
    /// place.
    event_description: crate::field::Draft,
    /// The channels the scheduled-event editor offers for its kind, by room
    /// id and name, as its last sync found them.
    event_channels: Vec<(String, String)>,
    /// Whether the scheduled-event editor showed at the last sync.
    event_shown: bool,
}

struct InviteChoice {
    age: usize,
    uses: usize,
    copied: Option<String>,
}

struct ChannelDraft {
    name: String,
    voice: bool,
    tags: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Event {
    InviteAge(usize),
    InviteUses(usize),
    Copy(String),
    Remake,
    CloseInvite,
    JoinLink(String),
    Find,
    /// Join Server's main button: find the invite, join, or open the form.
    Confirm,
    OpenCaptcha,
    CloseJoin,
    /// Switch between Join a Server and Create a Server, edit fields, or submit.
    SwitchToCreate,
    SwitchToJoin,
    CreateServerName(String),
    PickServerIcon,
    CreateServerIcon(Option<std::path::PathBuf>),
    CreateServer,
    CloseCreate,
    ChannelName(String),
    ChannelVoice(bool),
    ThreadTag(String),
    SaveChannel,
    CloseChannel,
    Leave,
    ToggleSilent,
    CloseLeave,
    SetPrivacy(ServerPrivacy),
    ClosePrivacy,
    /// The moved channel takes its category's permissions (true), keeps
    /// its own (false), or stays where it was (none).
    MoveSync(Option<bool>),
    /// Edit Group, for a group DM by room id: its name, its icon picked
    /// or removed, Save, and closing it, which asks first with changes
    /// unsaved, then discards them or goes back to them.
    EditGroup(String),
    GroupName(String),
    PickGroupIcon,
    GroupIcon(Option<std::path::PathBuf>),
    SaveGroup,
    CloseGroup,
    DiscardGroup,
    KeepEditingGroup,
    /// Folder Settings: its name typed, a colour picked (none for Discord's
    /// default), Done, Delete folder, or closed.
    FolderName(String),
    FolderColor(Option<u32>),
    SaveFolder,
    DeleteFolder,
    CloseFolder,
    /// The scheduled-event editor: a text field typed, its description area
    /// edited, its kind or channel picked, Save, Cancel Event, Keep Event, or
    /// closed.
    EditorText(EventField, String),
    EditorDescription(crate::field::Event),
    EditorKind(EventKind),
    EditorChannel(String),
    SaveScheduled,
    CancelScheduled,
    KeepScheduled,
    CloseEditor,
}

fn message(event: Event) -> Message {
    Message::ServerDialog(event)
}

/// Whether one of these dialogs is open, which takes the keys.
pub fn is_open(state: &AppState) -> bool {
    state.invite.is_some()
        || state.join.is_some()
        || state.create_server.is_some()
        || state.channel_dialog.is_some()
        || state.leave.is_some()
        || state.server_privacy.is_some()
        || state.move_sync.is_some()
        || state.group_edit.is_some()
        || state.folder_settings.is_some()
        || state.event_editor.is_some()
}

/// The pictures the dialogs show: the server an invite is to, and the
/// icon of the group Edit Group is for.
pub fn pictures(state: &AppState) -> Vec<String> {
    let group = state.group_edit.as_ref().and_then(|edit| {
        state
            .rooms
            .iter()
            .find(|room| room.id == edit.room)
            .and_then(|room| room.avatar.clone())
    });
    state
        .join
        .as_ref()
        .and_then(|join| join.preview.as_ref())
        .and_then(|preview| preview.icon.clone())
        .into_iter()
        .chain(group)
        .collect()
}

impl Dialogs {
    /// Takes in the core's dialogs: what's typed in one starts as it opens
    /// (a copy's name from its channel, Join's field empty) and goes when it
    /// closes. An opening dialog's field takes the keys, else nothing under
    /// it does.
    pub fn sync(&mut self, app: &yapfast_core::application::Application) -> Task<Message> {
        let state = &app.state;
        let local = &mut *self;
        let mut focus = None;
        match &state.invite {
            Some(invite) if local.invite.is_none() => {
                let index = |list: &[u32], value| {
                    list.iter().position(|known| *known == value).unwrap_or(0)
                };
                local.invite = Some(InviteChoice {
                    age: index(&INVITE_AGES, invite.max_age),
                    uses: index(&INVITE_USES, invite.max_uses),
                    copied: None,
                });
                focus = Some(NOBODY);
            }
            Some(_) => {}
            None => local.invite = None,
        }
        match &state.join {
            Some(join) if local.join.is_none() => {
                local.join = Some(String::new());
                focus = Some(if join.from_link { NOBODY } else { JOIN_FIELD });
            }
            Some(_) => {}
            None => local.join = None,
        }
        match &state.channel_dialog {
            Some(asked) if local.channel.is_none() => {
                local.channel = Some(ChannelDraft {
                    name: asked
                        .settings
                        .as_ref()
                        .map(|settings| settings.name.clone())
                        .unwrap_or_default(),
                    voice: asked.kind == ChannelKind::Voice,
                    tags: match &asked.ask {
                        ChannelAsk::EditThreadTags(room) => app
                            .thread_tags(room)
                            .map(|(_, tags)| tags)
                            .unwrap_or_default(),
                        _ => vec![],
                    },
                });
                let named = matches!(
                    asked.ask,
                    ChannelAsk::Create { .. }
                        | ChannelAsk::Duplicate(_)
                        | ChannelAsk::EditThread(_)
                );
                focus = Some(if named { CHANNEL_FIELD } else { NOBODY });
            }
            Some(_) => {}
            None => local.channel = None,
        }
        if state.leave.is_some() && !local.leave_shown {
            focus = Some(NOBODY);
        }
        local.leave_shown = state.leave.is_some();
        if state.server_privacy.is_some() && !local.privacy_shown {
            focus = Some(NOBODY);
        }
        local.privacy_shown = state.server_privacy.is_some();
        if state.create_server.is_some() && !local.create_shown {
            focus = Some(CREATE_SERVER_FIELD);
        }
        local.create_shown = state.create_server.is_some();
        // Its field takes the keys as it opens, as Discord's does.
        if state.group_edit.is_some() && !local.group_shown {
            focus = Some(GROUP_NAME_FIELD);
        }
        local.group_shown = state.group_edit.is_some();
        // Folder Settings' name field takes the keys too.
        if state.folder_settings.is_some() && !local.folder_shown {
            focus = Some(FOLDER_FIELD);
        }
        local.folder_shown = state.folder_settings.is_some();
        // The scheduled-event editor's description area follows the core, as
        // after Cancel Event's Keep Event or a reset, and takes no field's
        // keys as it opens: its first field is a choice.
        if let Some(editor) = &state.event_editor {
            if !local.event_shown {
                local.event_description.reset(&editor.description);
                focus = Some(NOBODY);
            } else if local.event_description.text() != editor.description {
                local.event_description.reset(&editor.description);
            }
            local.event_channels = app.event_channels(&editor.server, editor.kind);
        }
        local.event_shown = state.event_editor.is_some();
        match focus {
            Some(id) => operation::focus(Id::new(id)),
            None => Task::none(),
        }
    }

    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        let local = &mut *self;
        let action = match event {
            Event::InviteAge(age) => {
                if let Some(invite) = &mut local.invite {
                    invite.age = age;
                }
                return Task::none();
            }
            Event::InviteUses(uses) => {
                if let Some(invite) = &mut local.invite {
                    invite.uses = uses;
                }
                return Task::none();
            }
            Event::Copy(link) => {
                if let Some(invite) = &mut local.invite {
                    invite.copied = Some(link.clone());
                }
                return iced::clipboard::write(link);
            }
            Event::Remake => {
                let Some(invite) = &local.invite else {
                    return Task::none();
                };
                Action::MakeInvite {
                    max_age: INVITE_AGES[invite.age],
                    max_uses: INVITE_USES[invite.uses],
                }
            }
            Event::CloseInvite => Action::CloseInvite,
            Event::JoinLink(link) => {
                local.join = Some(link.clone());
                Action::EditInvite(link)
            }
            Event::Find => {
                let busy = cx
                    .state()
                    .join
                    .as_ref()
                    .is_some_and(|join| join.resolving || join.joining);
                match &local.join {
                    Some(link) if !busy => Action::FindInvite(link.clone()),
                    _ => return Task::none(),
                }
            }
            Event::Confirm => {
                let Some(join) = cx.state().join.as_ref() else {
                    return Task::none();
                };
                if join.preview.is_some() {
                    Action::JoinServer
                } else {
                    return self.update(Event::Find, cx);
                }
            }
            Event::OpenCaptcha => Action::OpenJoinCaptcha,
            Event::CloseJoin => Action::CloseJoin,
            Event::SwitchToCreate => Action::OpenCreateServer,
            Event::SwitchToJoin => Action::OpenJoinServer,
            Event::CreateServerName(name) => Action::CreateServerName(name),
            Event::PickServerIcon => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title(tr("Upload Server Icon"))
                            .add_filter(tr("Pictures"), &["png", "jpg", "jpeg", "gif", "webp"][..])
                            .pick_file()
                            .await
                            .map(|file| file.path().to_owned())
                    },
                    |path| match path {
                        Some(path) => message(Event::CreateServerIcon(Some(path))),
                        None => Message::Nothing,
                    },
                );
            }
            Event::CreateServerIcon(path) => Action::CreateServerIcon(path),
            Event::CreateServer => Action::CreateServer,
            Event::CloseCreate => Action::CloseCreateServer,
            Event::ChannelName(name) => {
                if let Some(draft) = &mut local.channel {
                    draft.name = name;
                }
                return Task::none();
            }
            Event::ChannelVoice(voice) => {
                if let Some(draft) = &mut local.channel {
                    draft.voice = voice;
                }
                return Task::none();
            }
            Event::ThreadTag(tag) => {
                if let Some(draft) = &mut local.channel {
                    if let Some(at) = draft.tags.iter().position(|picked| picked == &tag) {
                        draft.tags.remove(at);
                    } else if draft.tags.len() < yapfast_core::application::POST_TAGS {
                        draft.tags.push(tag);
                    }
                }
                *cx.dirty = true;
                return Task::none();
            }
            Event::SaveChannel => {
                let saving = cx
                    .state()
                    .channel_dialog
                    .as_ref()
                    .is_none_or(|asked| asked.saving);
                let Some(draft) = &local.channel else {
                    return Task::none();
                };
                if saving {
                    return Task::none();
                }
                if cx
                    .state()
                    .channel_dialog
                    .as_ref()
                    .is_some_and(|asked| matches!(asked.ask, ChannelAsk::EditThreadTags(_)))
                {
                    cx.dispatch(Action::SaveThreadTags(draft.tags.clone()));
                    return Task::none();
                }
                Action::SaveChannel {
                    kind: if draft.voice {
                        ChannelKind::Voice
                    } else {
                        ChannelKind::Text
                    },
                    settings: ChannelSettings {
                        name: draft.name.clone(),
                        ..Default::default()
                    },
                }
            }
            Event::CloseChannel => Action::CloseChannelDialog,
            Event::Leave => Action::Leave,
            Event::ToggleSilent => Action::ToggleSilentLeave,
            Event::CloseLeave => Action::CloseLeave,
            Event::SetPrivacy(privacy) => Action::SetServerPrivacy(privacy),
            Event::ClosePrivacy => Action::CloseServerPrivacy,
            Event::MoveSync(sync) => Action::AnswerMoveSync(sync),
            Event::EditGroup(room) => Action::OpenGroupEdit(room),
            Event::GroupName(name) => Action::GroupEditName(name),
            Event::PickGroupIcon => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title(tr("Edit Group Icon"))
                            .add_filter(tr("Pictures"), &["png", "jpg", "jpeg", "gif", "webp"][..])
                            .pick_file()
                            .await
                            .map(|file| file.path().to_owned())
                    },
                    |path| match path {
                        Some(path) => message(Event::GroupIcon(Some(path))),
                        None => Message::Nothing,
                    },
                );
            }
            Event::GroupIcon(icon) => Action::GroupEditIcon(icon),
            Event::SaveGroup => Action::SaveGroupEdit,
            Event::CloseGroup => Action::CloseGroupEdit,
            Event::DiscardGroup => Action::DiscardGroupEdit,
            Event::KeepEditingGroup => Action::KeepEditingGroup,
            Event::FolderName(name) => Action::FolderSettingsName(name),
            Event::FolderColor(color) => Action::FolderSettingsColor(color),
            Event::SaveFolder => Action::SaveFolderSettings,
            Event::DeleteFolder => Action::DeleteFolder,
            Event::CloseFolder => Action::CloseFolderSettings,
            Event::EditorText(field, text) => Action::EventText(field, text),
            Event::EditorDescription(event) => match event {
                crate::field::Event::Edited(text, _) => {
                    Action::EventText(EventField::Description, text)
                }
                _ => return Task::none(),
            },
            Event::EditorKind(kind) => Action::EventKind(kind),
            Event::EditorChannel(room) => Action::EventChannel(room),
            Event::SaveScheduled => Action::SaveEvent,
            Event::CancelScheduled => Action::CancelEvent,
            Event::KeepScheduled => Action::KeepEvent,
            Event::CloseEditor => Action::CloseEventEditor,
        };
        cx.dispatch(action);
        if !is_open(cx.state()) {
            cx.request(Request::Focus(Focus::Default));
        }
        Task::none()
    }

    /// The keys while one is open: Escape closes it, and Enter carries out
    /// a channel dialog or a leave without a field.
    pub fn key(&mut self, named: Option<key::Named>, cx: &mut Cx<'_>) -> Task<Message> {
        let state = cx.state();
        let (close, enter) = if let Some(editor) = &state.event_editor {
            // Escape closes the editor, or answers its Cancel Event question
            // with Keep Event; Enter saves from a field's own submit.
            if editor.confirming_cancel {
                (Event::KeepScheduled, None)
            } else {
                (Event::CloseEditor, None)
            }
        } else if let Some(dialog) = &state.folder_settings {
            (
                Event::CloseFolder,
                (!dialog.saving).then_some(Event::SaveFolder),
            )
        } else if let Some(edit) = &state.group_edit {
            if edit.discarding {
                (Event::KeepEditingGroup, None)
            } else {
                (Event::CloseGroup, Some(Event::SaveGroup))
            }
        } else if state.move_sync.is_some() {
            (Event::MoveSync(None), Some(Event::MoveSync(Some(true))))
        } else if state.server_privacy.is_some() {
            (Event::ClosePrivacy, None)
        } else if state.leave.is_some() {
            (Event::CloseLeave, Some(Event::Leave))
        } else if state.channel_dialog.is_some() {
            (Event::CloseChannel, Some(Event::SaveChannel))
        } else if state.create_server.is_some() {
            (Event::CloseCreate, None)
        } else if state.join.is_some() {
            (Event::CloseJoin, None)
        } else if state.invite.is_some() {
            (Event::CloseInvite, None)
        } else {
            return Task::none();
        };
        let busy = state.leave.as_ref().is_some_and(|leave| leave.leaving);
        match (named, enter) {
            (Some(key::Named::Escape), _) => self.update(close, cx),
            (Some(key::Named::Enter), Some(enter)) if !busy => self.update(enter, cx),
            _ => Task::none(),
        }
    }
}

/// The open one of these dialogs, if any.
pub fn view<'a>(dialogs: &'a Dialogs, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View { s: dialogs, cx }.view()
}

/// What's typed in the dialogs and what they read, as their parts draw
/// them.
#[derive(Clone, Copy)]
struct View<'a> {
    s: &'a Dialogs,
    cx: Ctx<'a>,
}

impl<'a> View<'a> {
    fn view(self) -> Option<Element<'a, Message>> {
        let state = self.cx.state;
        if state.event_editor.is_some() {
            return self.event_editor_view();
        }
        if state.folder_settings.is_some() {
            return self.folder_view();
        }
        if state.group_edit.is_some() {
            return self.group_edit_view();
        }
        if state.move_sync.is_some() {
            return self.move_sync_view();
        }
        if state.server_privacy.is_some() {
            return self.privacy_view();
        }
        if state.leave.is_some() {
            return self.leave_view();
        }
        if state.channel_dialog.is_some() {
            return self.channel_dialog_view();
        }
        if state.create_server.is_some() {
            return self.create_server_view();
        }
        if state.join.is_some() {
            return self.join_server_view();
        }
        self.invite_view()
    }

    /// The invite link to a server or channel: the link with Copy, how long
    /// it lasts and how often it works, and the choices for a new one.
    fn invite_view(self) -> Option<Element<'a, Message>> {
        let invite = self.cx.state.invite.as_ref()?;
        let choice = self.s.invite.as_ref()?;
        let theme = self.cx.look.theme;
        let place = if invite.voice {
            invite.channel.clone()
        } else {
            format!("#{}", invite.channel)
        };
        let link = invite.link.as_deref().unwrap_or_default();
        let copied = !link.is_empty() && choice.copied.as_deref() == Some(link);
        // Streamer mode covers the link itself; Copy still copies it.
        let shown: Element<'a, Message> = if invite.making {
            text(tr("Making a link..."))
                .color(theme.muted)
                .size(15)
                .wrapping(text::Wrapping::None)
                .into()
        } else {
            self.cx.cover(
                crate::privacy::Detail::Invites,
                text(link)
                    .color(theme.text)
                    .size(15)
                    .wrapping(text::Wrapping::None),
            )
        };
        let sunken = theme.sunken;
        let copy = action(
            theme,
            if copied { tr("Copied") } else { tr("Copy") },
            if copied { Kind::Plain } else { Kind::Primary },
            (!link.is_empty()).then(|| message(Event::Copy(link.to_owned()))),
        );
        let link_box = container(
            row![container(shown).width(Length::Fill).clip(true), copy]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .padding(iced::Padding {
            left: 12.0,
            right: 4.0,
            ..iced::Padding::ZERO
        })
        .height(LINK)
        .align_y(Alignment::Center)
        .style(move |_| rounded(sunken, 8));
        let mut body = vec![
            self.cx.look.dialog_head(
                i18n::fill(tr("Invite friends to {}"), &[&invite.server]),
                message(Event::CloseInvite),
            ),
            form::note(theme, i18n::fill(tr("They'll land in {}."), &[&place])),
            form::heading(theme, tr("INVITE LINK")),
            link_box.into(),
        ];
        if invite.link.is_some() {
            body.push(form::note(
                theme,
                i18n::fill(
                    tr("This link {0}{1}."),
                    &[&lasts(invite.max_age), &works(invite.max_uses)],
                ),
            ));
        }
        if let Some(error) = &invite.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        body.extend([
            form::heading(theme, tr("EXPIRE AFTER")),
            controls::choices(theme, &AGES.map(tr), choice.age, |index| {
                message(Event::InviteAge(index))
            }),
            form::heading(theme, tr("MAX NUMBER OF USES")),
            controls::choices(theme, &USES.map(tr), choice.uses, |index| {
                message(Event::InviteUses(index))
            }),
            buttons([
                action(
                    theme,
                    tr("Done"),
                    Kind::Ghost,
                    Some(message(Event::CloseInvite)),
                )
                .into(),
                action(
                    theme,
                    tr("Generate a new link"),
                    Kind::Plain,
                    (!invite.making).then(|| message(Event::Remake)),
                )
                .into(),
            ]),
        ]);
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDE,
            message(Event::CloseInvite),
        ))
    }

    /// Join a Server, or the dialog a clicked invite link opens: the field
    /// (Join's alone), the server once found, how joining goes, and its
    /// buttons.
    fn join_server_view(self) -> Option<Element<'a, Message>> {
        let join = self.cx.state.join.as_ref()?;
        let typed = self.s.join.as_deref()?;
        let theme = self.cx.look.theme;
        let preview = join.preview.as_ref();
        let busy = join.resolving || join.joining;
        let title = if join.from_link {
            tr("You've been invited to join a server")
        } else {
            tr("Join a Server")
        };
        let mut body = vec![
            self.cx
                .look
                .dialog_head(title.to_owned(), message(Event::CloseJoin)),
        ];
        if !join.from_link {
            body.extend([
                form::note(
                    theme,
                    tr("Paste an invite link or code to join a server you were invited to."),
                ),
                form::heading(theme, tr("INVITE LINK")),
                self.cx.private_shape(
                    crate::privacy::Detail::Invites,
                    form::field(theme, JOIN_FIELD, "https://discord.gg/yapfast", typed)
                        .padding([8.0, 10.0])
                        .on_input_maybe(
                            (!join.joining).then_some(|link| message(Event::JoinLink(link))),
                        )
                        .on_submit(message(Event::Find)),
                    4.0,
                ),
            ]);
        }
        if let Some(preview) = preview {
            let detail = match (preview.members, preview.online) {
                (Some(members), Some(online)) if members >= 5 || online > 0 => {
                    i18n::fill(tr("{0} online, {1} members"), &[&online, &members])
                }
                _ if preview.voice => preview.channel.clone(),
                _ => format!("#{}", preview.channel),
            };
            body.push(
                self.cx.look.found_card(
                    Some(
                        self.cx
                            .avatar(preview.icon.as_deref(), &preview.name, 48.0, 24.0, 1.0),
                    ),
                    preview.name.clone(),
                    [detail],
                ),
            );
        }
        let status = if join.captcha.is_some() {
            tr("Discord asks for a captcha first. Solve it in your browser.")
        } else if join.joining {
            tr("Joining...")
        } else if join.resolving {
            tr("Looking up the invite...")
        } else if join.member {
            tr("You're already in this server.")
        } else {
            ""
        };
        if !status.is_empty() {
            body.push(form::note(theme, status));
        }
        if let Some(error) = &join.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        let confirm = if join.member {
            tr("Open Server")
        } else if preview.is_some() {
            tr("Join in Browser")
        } else if join.from_link {
            ""
        } else {
            tr("Find Invite")
        };
        let mut row_ = vec![
            action(
                theme,
                if confirm.is_empty() {
                    tr("Close")
                } else {
                    tr("Cancel")
                },
                Kind::Ghost,
                Some(message(Event::CloseJoin)),
            )
            .into(),
        ];
        if join.captcha.is_some() {
            row_.push(
                action(
                    theme,
                    tr("Open the captcha again"),
                    Kind::Plain,
                    Some(message(Event::OpenCaptcha)),
                )
                .into(),
            );
        }
        if !join.from_link && self.cx.state.discord_online && !self.cx.state.preview {
            row_.push(
                action(
                    theme,
                    tr("Create a Server"),
                    Kind::Plain,
                    (!busy).then(|| message(Event::SwitchToCreate)),
                )
                .into(),
            );
        }
        if !confirm.is_empty() {
            row_.push(
                action(
                    theme,
                    confirm,
                    Kind::Primary,
                    (!busy).then(|| message(Event::Confirm)),
                )
                .into(),
            );
        }
        body.push(buttons(row_));
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            NARROW,
            message(Event::CloseJoin),
        ))
    }

    /// Create a Server, titled Customize Your Server as Discord's last step
    /// is: optional circular icon preview with Upload/Remove, server name
    /// field, and Create button.
    fn create_server_view(self) -> Option<Element<'a, Message>> {
        let dialog = self.cx.state.create_server.as_ref()?;
        let theme = self.cx.look.theme;
        let busy = dialog.creating || dialog.reading_icon;
        let icon: Element<'a, Message> = match dialog
            .icon
            .as_ref()
            .and_then(|picked| self.cx.fit(&picked.preview, 72, 72, true))
        {
            Some(handle) => crate::widgets::Pic::new(handle, iced::Size::new(72.0, 72.0))
                .radius(36.0)
                .into(),
            None => container(
                text(crate::pictures::initials(&dialog.name))
                    .size(22)
                    .font(crate::fonts::SEMIBOLD)
                    .color(theme.text),
            )
            .width(72)
            .height(72)
            .center_x(72)
            .center_y(72)
            .style(move |_| rounded(theme.raised, 36))
            .into(),
        };
        let mut icon_actions = row![action(
            theme,
            tr("Upload Icon"),
            Kind::Plain,
            (!busy).then(|| message(Event::PickServerIcon)),
        )]
        .spacing(8)
        .align_y(Alignment::Center);
        if dialog.icon.is_some() {
            icon_actions = icon_actions.push(action(
                theme,
                tr("Remove"),
                Kind::Danger,
                (!busy).then(|| message(Event::CreateServerIcon(None))),
            ));
        }
        let icon_row = row![icon, icon_actions]
            .spacing(14)
            .align_y(Alignment::Center);
        let can_create = !busy && dialog.name.trim().chars().count() >= 2;
        let name_field = form::field(theme, CREATE_SERVER_FIELD, tr("Server name"), &dialog.name)
            .padding([8.0, 10.0])
            .on_input(|name| message(Event::CreateServerName(name)));
        let name_field = if can_create {
            name_field.on_submit(message(Event::CreateServer))
        } else {
            name_field
        };
        let mut body = vec![
            self.cx.look.dialog_head(
                tr("Customize Your Server").to_owned(),
                message(Event::CloseCreate),
            ),
            form::note(
                theme,
                tr(
                    "Give your new server a personality with a name and an icon. You can always change it later.",
                ),
            ),
            icon_row.into(),
            form::heading(theme, tr("SERVER NAME")),
            name_field.into(),
        ];
        if dialog.reading_icon {
            body.push(form::note(theme, tr("Reading picture...")));
        } else if dialog.creating {
            body.push(form::note(theme, tr("Creating server...")));
        }
        if let Some(error) = &dialog.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        body.push(buttons([
            action(
                theme,
                tr("Join a Server"),
                Kind::Ghost,
                (!busy).then(|| message(Event::SwitchToJoin)),
            )
            .into(),
            action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                (!dialog.creating).then(|| message(Event::CloseCreate)),
            )
            .into(),
            action(
                theme,
                if dialog.creating {
                    tr("Creating...")
                } else {
                    tr("Create")
                },
                Kind::Primary,
                can_create.then(|| message(Event::CreateServer)),
            )
            .into(),
        ]));
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            NARROW,
            message(Event::CloseCreate),
        ))
    }

    /// The scheduled-event editor: Create Event for a new one, Update Event
    /// for one being changed. Where it happens (a voice channel, a stage
    /// channel or somewhere else), the channel or the place, its name, when
    /// it starts and ends, what it's about, and Cancel Event, Cancel and
    /// Create Event or Save Changes. Cancel Event asks first: the buttons
    /// become Keep Event and Cancel Event.
    fn event_editor_view(self) -> Option<Element<'a, Message>> {
        let editor = self.cx.state.event_editor.as_ref()?;
        let theme = self.cx.look.theme;
        let ready = !editor.saving;
        let creating = editor.event.is_none();
        let mut body = vec![
            self.cx.look.dialog_head(
                if creating {
                    tr("Create Event")
                } else {
                    tr("Update Event")
                }
                .to_owned(),
                message(Event::CloseEditor),
            ),
        ];

        // Where it happens: a voice channel, a stage channel or somewhere
        // else, then which channel or where.
        const KINDS: [(EventKind, &str); 3] = [
            (EventKind::Voice, "Voice Channel"),
            (EventKind::Stage, "Stage Channel"),
            (EventKind::External, "Somewhere Else"),
        ];
        let labels: Vec<&str> = KINDS.iter().map(|(_, label)| tr(label)).collect();
        let current = KINDS
            .iter()
            .position(|(kind, _)| *kind == editor.kind)
            .unwrap_or(0);
        body.push(form::heading(theme, tr("EVENT LOCATION")));
        body.push(controls::choices(theme, &labels, current, |index| {
            message(Event::EditorKind(KINDS[index].0))
        }));
        if editor.kind == EventKind::External {
            body.extend([
                form::heading(theme, tr("LOCATION")),
                form::field(
                    theme,
                    EVENT_LOCATION_FIELD,
                    tr("Where is your event?"),
                    &editor.location,
                )
                .padding([8.0, 10.0])
                .on_input(|text| message(Event::EditorText(EventField::Location, text)))
                .on_submit(message(Event::SaveScheduled))
                .into(),
            ]);
        } else {
            let heading = if editor.kind == EventKind::Stage {
                tr("STAGE CHANNEL")
            } else {
                tr("VOICE CHANNEL")
            };
            body.push(form::heading(theme, heading));
            let channels = &self.s.event_channels;
            if channels.is_empty() {
                body.push(form::note(
                    theme,
                    if editor.kind == EventKind::Stage {
                        tr("This server has no stage channels you can use.")
                    } else {
                        tr("This server has no voice channels you can use.")
                    },
                ));
            } else {
                let names: Vec<&str> = channels.iter().map(|(_, name)| name.as_str()).collect();
                let chosen = channels
                    .iter()
                    .position(|(room, _)| Some(room) == editor.channel.as_ref())
                    .unwrap_or(usize::MAX);
                let rooms: Vec<String> = channels.iter().map(|(room, _)| room.clone()).collect();
                body.push(controls::choices(theme, &names, chosen, move |index| {
                    message(Event::EditorChannel(rooms[index].clone()))
                }));
            }
        }

        // Its name.
        body.extend([
            form::heading(theme, tr("EVENT NAME")),
            form::field(theme, EVENT_NAME_FIELD, tr("Event Name"), &editor.name)
                .padding([8.0, 10.0])
                .on_input(|text| message(Event::EditorText(EventField::Name, text)))
                .on_submit(message(Event::SaveScheduled))
                .into(),
        ]);

        // When it starts and ends, as this machine writes dates and times.
        let date_time = |heading: &'static str,
                         date_id: &'static str,
                         time_id: &'static str,
                         date: &'a str,
                         time: &'a str,
                         date_field: EventField,
                         time_field: EventField|
         -> Element<'a, Message> {
            column![
                form::heading(theme, heading),
                row![
                    form::field(theme, date_id, "YYYY-MM-DD", date)
                        .padding([8.0, 10.0])
                        .on_input(move |text| message(Event::EditorText(date_field, text)))
                        .on_submit(message(Event::SaveScheduled)),
                    form::field(theme, time_id, "HH:MM", time)
                        .padding([8.0, 10.0])
                        .on_input(move |text| message(Event::EditorText(time_field, text)))
                        .on_submit(message(Event::SaveScheduled)),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .into()
        };
        body.push(date_time(
            tr("START DATE AND TIME"),
            EVENT_START_DATE,
            EVENT_START_TIME,
            &editor.start_date,
            &editor.start_time,
            EventField::StartDate,
            EventField::StartTime,
        ));
        body.push(date_time(
            if editor.kind == EventKind::External {
                tr("END DATE AND TIME")
            } else {
                tr("END DATE AND TIME (OPTIONAL)")
            },
            EVENT_END_DATE,
            EVENT_END_TIME,
            &editor.end_date,
            &editor.end_time,
            EventField::EndDate,
            EventField::EndTime,
        ));

        // What it's about.
        let left = EVENT_DESCRIPTION_LIMIT as i64 - editor.description.chars().count() as i64;
        body.push(form::heading(theme, tr("DESCRIPTION")));
        body.push(form::area(
            theme,
            &self.s.event_description,
            EVENT_DESCRIPTION_FIELD,
            tr("Tell people what the event is about."),
            left,
            ready,
            |event| message(Event::EditorDescription(event)),
        ));

        if editor.saving {
            body.push(form::note(theme, tr("Saving...")));
        }
        if let Some(error) = &editor.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        if editor.confirming_cancel {
            body.push(form::note(
                theme,
                tr("Are you sure you want to cancel this event?"),
            ));
            body.push(buttons([
                action(
                    theme,
                    tr("Keep Event"),
                    Kind::Ghost,
                    Some(message(Event::KeepScheduled)),
                )
                .into(),
                action(
                    theme,
                    tr("Cancel Event"),
                    Kind::Danger,
                    ready.then(|| message(Event::CancelScheduled)),
                )
                .into(),
            ]));
        } else {
            let mut row_: Vec<Element<'a, Message>> = Vec::new();
            if !creating {
                row_.push(
                    action(
                        theme,
                        tr("Cancel Event"),
                        Kind::Danger,
                        ready.then(|| message(Event::CancelScheduled)),
                    )
                    .into(),
                );
                row_.push(Space::new().width(Length::Fill).into());
            }
            row_.push(
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Ghost,
                    Some(message(Event::CloseEditor)),
                )
                .into(),
            );
            row_.push(
                action(
                    theme,
                    if creating {
                        tr("Create Event")
                    } else {
                        tr("Save Changes")
                    },
                    Kind::Primary,
                    ready.then(|| message(Event::SaveScheduled)),
                )
                .into(),
            );
            body.push(row(row_).spacing(8).align_y(Alignment::Center).into());
        }
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDE,
            message(Event::CloseEditor),
        ))
    }

    /// Folder Settings for a Discord rail folder: its name, its colour from
    /// Discord's 21 swatches (the first is its default), Delete folder to
    /// take it apart, Cancel and Done. A colour another client picked that
    /// isn't one of the swatches shows as a swatch of its own after them.
    fn folder_view(self) -> Option<Element<'a, Message>> {
        let dialog = self.cx.state.folder_settings.as_ref()?;
        let theme = self.cx.look.theme;
        let ready = !dialog.saving;
        let chosen = dialog.color.unwrap_or(FOLDER_COLORS[0]);
        let own = dialog.color.filter(|color| !FOLDER_COLORS.contains(color));
        let swatch = |rgb: u32, picked: bool, color: Option<u32>| -> Element<'a, Message> {
            let face: Element<'a, Message> = if picked {
                self.cx
                    .look
                    .glyph(Icon::Check, 14, iced::Color::WHITE)
                    .into()
            } else {
                Space::new().into()
            };
            button(container(face).center_x(SWATCH).center_y(SWATCH))
                .padding(0)
                .width(SWATCH)
                .height(SWATCH)
                .on_press_maybe(ready.then(|| message(Event::FolderColor(color))))
                .style(move |_, _| button::Style {
                    background: Some(crate::style::hex(rgb).into()),
                    border: crate::style::round(4),
                    ..Default::default()
                })
                .into()
        };
        let mut colours: Vec<Element<'a, Message>> = FOLDER_COLORS
            .iter()
            .enumerate()
            .map(|(index, rgb)| {
                // The first swatch is Discord's default colour, which the
                // settings leave out.
                let color = (index > 0).then_some(*rgb);
                swatch(*rgb, chosen == *rgb, color)
            })
            .collect();
        if let Some(rgb) = own {
            colours.push(swatch(rgb, true, Some(rgb)));
        }
        let swatches = iced::widget::Row::from_vec(colours)
            .spacing(SWATCH_GAP)
            .wrap()
            .vertical_spacing(SWATCH_GAP);
        let mut body = vec![
            self.cx.look.dialog_head(
                tr("Folder settings").to_owned(),
                message(Event::CloseFolder),
            ),
            form::heading(theme, tr("FOLDER NAME")),
            form::field(theme, FOLDER_FIELD, tr("Server Folder"), &dialog.name)
                .padding([8.0, 10.0])
                .on_input(|name| message(Event::FolderName(name)))
                .on_submit(message(Event::SaveFolder))
                .into(),
            form::heading(theme, tr("FOLDER COLOR")),
            swatches.into(),
        ];
        if dialog.saving {
            body.push(form::note(theme, tr("Saving...")));
        }
        if let Some(error) = &dialog.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        // Delete folder sits apart at the left; Cancel and Done at the right,
        // as the dialog's other action.
        body.push(
            row![
                action(
                    theme,
                    tr("Delete folder"),
                    Kind::Danger,
                    ready.then(|| message(Event::DeleteFolder)),
                ),
                Space::new().width(Length::Fill),
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Ghost,
                    Some(message(Event::CloseFolder)),
                ),
                action(
                    theme,
                    tr("Done"),
                    Kind::Primary,
                    ready.then(|| message(Event::SaveFolder)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        );
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            NARROW,
            message(Event::CloseFolder),
        ))
    }

    /// Discord's Edit Group: the group's icon, which a click changes, with
    /// Remove Icon under it while it has one, the name's field, empty with
    /// the members' names suggested for a group without a name of its own,
    /// then Cancel and Save, which waits for a change. Closing it with
    /// changes unsaved asks first, over it, in Discord's words.
    fn group_edit_view(self) -> Option<Element<'a, Message>> {
        let edit = self.cx.state.group_edit.as_ref()?;
        let theme = self.cx.look.theme;
        let room = self.cx.state.rooms.iter().find(|room| room.id == edit.room);
        let busy = edit.saving || edit.reading_icon;
        let placeholder = || -> Element<'a, Message> {
            container(self.cx.look.glyph(Icon::Users, 56, theme.muted))
                .center(GROUP_ICON)
                .style(move |_| rounded(theme.raised, GROUP_ICON / 2.0))
                .into()
        };
        let picture: Element<'a, Message> = match &edit.icon {
            Some(Some(picked)) => {
                let side = GROUP_ICON as u32;
                match self.cx.fit(&picked.preview, side, side, true) {
                    Some(handle) => {
                        crate::widgets::Pic::new(handle, iced::Size::new(GROUP_ICON, GROUP_ICON))
                            .radius(GROUP_ICON / 2.0)
                            .into()
                    }
                    None => placeholder(),
                }
            }
            Some(None) => placeholder(),
            None => match room.and_then(|room| room.avatar.as_deref().map(|url| (url, room))) {
                Some((url, room)) => self.cx.face(Face::new(Some(url), &room.name, GROUP_ICON)),
                None => placeholder(),
            },
        };
        let pencil = container(self.cx.look.glyph(Icon::Pencil, 16, theme.secondary))
            .center(GROUP_PENCIL)
            .style(move |_| rounded(theme.hover, GROUP_PENCIL / 2.0));
        let icon = stack![
            Space::new().width(GROUP_ICON).height(GROUP_ICON),
            picture,
            controls::placed(pencil, GROUP_ICON - GROUP_PENCIL, 0.0),
        ];
        let icon = tooltip(
            button(icon)
                .padding(0)
                .on_press_maybe((!busy).then(|| message(Event::PickGroupIcon)))
                .style(|_, _| button::Style::default()),
            controls::tip(theme, tr("Edit Group Icon")),
            tooltip::Position::Bottom,
        );
        let shows_icon = match &edit.icon {
            Some(icon) => icon.is_some(),
            None => edit.has_icon,
        };
        let mut icon_section = column![icon].spacing(12).align_x(Alignment::Center);
        if shows_icon {
            icon_section = icon_section.push(action(
                theme,
                tr("Remove Icon"),
                Kind::Danger,
                (!busy).then(|| message(Event::GroupIcon(None))),
            ));
        }
        let changed = edit.changed();
        let field = form::field(theme, GROUP_NAME_FIELD, &edit.placeholder, &edit.name)
            .padding([8.0, 10.0])
            .on_input(|name| message(Event::GroupName(name)));
        let field = if changed && !busy {
            field.on_submit(message(Event::SaveGroup))
        } else {
            field
        };
        let mut body = vec![
            self.cx
                .look
                .dialog_head(tr("Edit Group"), message(Event::CloseGroup)),
            container(icon_section).center_x(Length::Fill).into(),
            field.into(),
        ];
        if edit.reading_icon {
            body.push(form::note(theme, tr("Reading picture...")));
        } else if edit.saving {
            body.push(form::note(theme, tr("Saving...")));
        }
        if let Some(error) = &edit.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        body.push(buttons([
            action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                (!edit.saving).then(|| message(Event::CloseGroup)),
            )
            .into(),
            action(
                theme,
                tr("Save"),
                Kind::Primary,
                (changed && !busy).then(|| message(Event::SaveGroup)),
            )
            .into(),
        ]));
        let dialog =
            crate::theme_art::framed_dialog(self.cx, body, NARROW, message(Event::CloseGroup));
        if !edit.discarding {
            return Some(dialog);
        }
        let ask = crate::theme_art::framed_dialog(
            self.cx,
            [
                self.cx.look.dialog_head(
                    tr("Discard unsaved changes?"),
                    message(Event::KeepEditingGroup),
                ),
                form::note(
                    theme,
                    tr("You have unsaved changes. Are you sure you want to discard them?"),
                ),
                buttons([
                    action(
                        theme,
                        tr("Keep Editing"),
                        Kind::Ghost,
                        Some(message(Event::KeepEditingGroup)),
                    )
                    .into(),
                    action(
                        theme,
                        tr("Discard"),
                        Kind::Danger,
                        Some(message(Event::DiscardGroup)),
                    )
                    .into(),
                ]),
            ],
            DISCARD_WIDTH,
            message(Event::KeepEditingGroup),
        );
        Some(stack![dialog, ask].into())
    }

    /// Making, copying or deleting a channel or category: where it goes or
    /// what deleting does, a new channel's kind, the name, and the button.
    fn channel_dialog_view(self) -> Option<Element<'a, Message>> {
        let asked = self.cx.state.channel_dialog.as_ref()?;
        let draft = self.s.channel.as_ref()?;
        let theme = self.cx.look.theme;
        let category = asked.kind == ChannelKind::Category;
        let room = match &asked.ask {
            ChannelAsk::EditThread(room)
            | ChannelAsk::EditThreadTags(room)
            | ChannelAsk::ArchiveThread { room, .. }
            | ChannelAsk::Delete(room) => Some(room.as_str()),
            _ => None,
        };
        let thread = room.is_some_and(|room| self.cx.app.is_thread(room));
        let thing = if room.is_some_and(|room| thread && self.cx.app.is_forum_post(room)) {
            tr("post")
        } else if thread {
            tr("thread")
        } else if category {
            tr("category")
        } else {
            tr("channel")
        };
        let named = |name: &str| {
            if asked.kind == ChannelKind::Text && !thread {
                format!("#{name}")
            } else {
                name.to_owned()
            }
        };
        let (title, detail, confirm) = match &asked.ask {
            ChannelAsk::Create { .. } => (
                i18n::fill(tr("Create {}"), &[&thing]),
                if asked.name.is_empty() {
                    i18n::fill(tr("In {}"), &[&asked.server_name])
                } else {
                    i18n::fill(tr("In {}"), &[&asked.name])
                },
                i18n::fill(tr("Create {}"), &[&thing]),
            ),
            ChannelAsk::Duplicate(_) => (
                tr("Duplicate channel").to_owned(),
                i18n::fill(
                    tr("A copy of {}, with its settings and permissions, in the same category."),
                    &[&named(&asked.name)],
                ),
                tr("Create channel").to_owned(),
            ),
            ChannelAsk::EditThread(_) => (
                i18n::fill(tr("Edit {}"), &[&thing]),
                String::new(),
                tr("Save").to_owned(),
            ),
            ChannelAsk::EditThreadTags(_) => (
                tr("Edit tags").to_owned(),
                String::new(),
                tr("Save").to_owned(),
            ),
            ChannelAsk::ArchiveThread { archived, .. } => {
                let verb = if *archived {
                    tr("Close {}")
                } else {
                    tr("Reopen {}")
                };
                (
                    i18n::fill(verb, &[&thing]),
                    asked.name.clone(),
                    i18n::fill(verb, &[&thing]),
                )
            }
            ChannelAsk::Delete(_) => (
                i18n::fill(tr("Delete {}"), &[&thing]),
                i18n::fill(
                    tr("Are you sure you want to delete {}? This cannot be undone."),
                    &[&named(&asked.name)],
                ),
                i18n::fill(tr("Delete {}"), &[&thing]),
            ),
        };
        let deleting = matches!(asked.ask, ChannelAsk::Delete(_));
        let ready = !asked.saving;
        let mut body = vec![
            self.cx
                .look
                .dialog_head(title, message(Event::CloseChannel)),
        ];
        if !detail.is_empty() {
            body.push(form::note(theme, detail));
        }
        if matches!(asked.ask, ChannelAsk::Create { .. }) && !category {
            body.extend([
                form::heading(theme, tr("CHANNEL TYPE")),
                controls::choices(
                    theme,
                    &[tr("Text"), tr("Voice")],
                    usize::from(draft.voice),
                    |index| message(Event::ChannelVoice(index == 1)),
                ),
            ]);
        }
        if let ChannelAsk::EditThreadTags(room) = &asked.ask
            && let Some((info, _)) = self.cx.app.thread_tags(room)
        {
            let manages = self
                .cx
                .app
                .may(room, yapfast_core::chat::Permission::ManageThreads);
            let tags = info.tags.into_iter().map(|tag| {
                let selected = draft.tags.contains(&tag.id);
                let enabled = ready
                    && (manages || !tag.moderated)
                    && (selected || draft.tags.len() < yapfast_core::application::POST_TAGS);
                iced::widget::checkbox(selected)
                    .label(tag.name)
                    .on_toggle_maybe(
                        enabled.then_some(move |_| message(Event::ThreadTag(tag.id.clone()))),
                    )
                    .into()
            });
            body.push(
                container(iced::widget::scrollable(column(tags).spacing(8)))
                    .max_height(280)
                    .into(),
            );
        }
        if matches!(
            asked.ask,
            ChannelAsk::Create { .. } | ChannelAsk::Duplicate(_) | ChannelAsk::EditThread(_)
        ) {
            let (field, placeholder) = if thread {
                (tr("TITLE"), tr("Title"))
            } else if category {
                (tr("CATEGORY NAME"), tr("New Category"))
            } else {
                (tr("CHANNEL NAME"), "new-channel")
            };
            body.extend([
                form::heading(theme, field),
                form::field(theme, CHANNEL_FIELD, placeholder, &draft.name)
                    .padding([8.0, 10.0])
                    .on_input(|name| message(Event::ChannelName(name)))
                    .on_submit(message(Event::SaveChannel))
                    .into(),
            ]);
        }
        if let Some(error) = &asked.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        body.push(buttons([
            action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                Some(message(Event::CloseChannel)),
            )
            .into(),
            action(
                theme,
                confirm,
                if deleting {
                    Kind::Danger
                } else {
                    Kind::Primary
                },
                ready.then(|| message(Event::SaveChannel)),
            )
            .into(),
        ]));
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDE,
            message(Event::CloseChannel),
        ))
    }

    /// Asks before leaving a server or group DM, in red; a group's offers
    /// to leave without telling its other members.
    fn leave_view(self) -> Option<Element<'a, Message>> {
        let leave = self.cx.state.leave.as_ref()?;
        let theme = self.cx.look.theme;
        let what = if leave.group {
            tr("group")
        } else {
            tr("server")
        };
        let ready = !leave.leaving;
        let mut body = vec![
            self.cx.look.dialog_head(
                i18n::fill(tr("Leave '{}'"), &[&leave.name]),
                message(Event::CloseLeave),
            ),
            form::note(
                theme,
                i18n::fill(
                    // Two texts, not one with the kind slotted in: a language
                    // may word "this group" and "this server" differently.
                    if leave.group {
                        tr(
                            "Are you sure you want to leave {}? You won't be able to rejoin this group unless you are re-invited.",
                        )
                    } else {
                        tr(
                            "Are you sure you want to leave {}? You won't be able to rejoin this server unless you are re-invited.",
                        )
                    },
                    &[&leave.name],
                ),
            ),
        ];
        if leave.group {
            body.push(
                button(
                    row![
                        container(self.cx.look.checkbox(leave.silent, false)).padding(
                            iced::Padding {
                                top: 1.0,
                                ..iced::Padding::ZERO
                            }
                        ),
                        text(tr("Leave without notifying other members"))
                            .size(14)
                            .color(theme.secondary)
                            .width(Length::Fill)
                    ]
                    .spacing(10),
                )
                .padding(0)
                .width(Length::Fill)
                .on_press_maybe(ready.then(|| message(Event::ToggleSilent)))
                .style(|_, _| button::Style::default())
                .into(),
            );
        }
        if let Some(error) = &leave.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        body.push(buttons([
            action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                Some(message(Event::CloseLeave)),
            )
            .into(),
            action(
                theme,
                i18n::fill(tr("Leave {}"), &[&what]),
                Kind::Danger,
                ready.then(|| message(Event::Leave)),
            )
            .into(),
        ]));
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDE,
            message(Event::CloseLeave),
        ))
    }

    /// Per-server privacy settings: DMs, message requests, activity status,
    /// and activity joining, in Discord's client's words. Message requests
    /// show off and can't change while DMs are off, as there.
    fn privacy_view(self) -> Option<Element<'a, Message>> {
        let dialog = self.cx.state.server_privacy.as_ref()?;
        let theme = self.cx.look.theme;
        let privacy = dialog.privacy;
        let ready = !dialog.saving;
        let toggle = |label: &'static str,
                      description: &'static str,
                      on: bool,
                      enabled: bool,
                      next: ServerPrivacy| {
            form::switch(
                label,
                on,
                (ready && enabled).then(|| message(Event::SetPrivacy(next))),
            )
            .description(description)
            .view(self.cx.look)
        };
        let mut body = vec![
            self.cx.look.dialog_head(
                tr("Privacy settings").to_owned(),
                message(Event::ClosePrivacy),
            ),
            form::note(theme, dialog.name.as_str()),
            toggle(
                tr("Direct Messages"),
                tr("Allow DMs from other members in this server"),
                privacy.direct_messages,
                true,
                ServerPrivacy {
                    direct_messages: !privacy.direct_messages,
                    ..privacy
                },
            ),
            toggle(
                tr("Message requests"),
                tr("Filter messages from server members you may not know."),
                privacy.direct_messages && privacy.message_requests,
                privacy.direct_messages,
                ServerPrivacy {
                    message_requests: !privacy.message_requests,
                    ..privacy
                },
            ),
            toggle(
                tr("Share my activity"),
                "Share activity information from games and connected apps I use, \
                 including when and how I engage.",
                privacy.activity_status,
                true,
                ServerPrivacy {
                    activity_status: !privacy.activity_status,
                    ..privacy
                },
            ),
            toggle(
                tr("Activity joining"),
                tr("Allow users to join your activity in this server."),
                privacy.activity_joining,
                true,
                ServerPrivacy {
                    activity_joining: !privacy.activity_joining,
                    ..privacy
                },
            ),
        ];
        if let Some(error) = &dialog.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        body.push(buttons([action(
            theme,
            tr("Done"),
            Kind::Primary,
            Some(message(Event::ClosePrivacy)),
        )
        .into()]));
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDE,
            message(Event::ClosePrivacy),
        ))
    }
}

impl<'a> View<'a> {
    /// Asks whether a channel dragged into a category takes its
    /// permissions, as Discord's client does (the core's `MoveSync`):
    /// Sync Permissions, or Keep Current Permissions; closing it leaves
    /// the channel where it was.
    fn move_sync_view(self) -> Option<Element<'a, Message>> {
        let asked = self.cx.state.move_sync.as_ref()?;
        let theme = self.cx.look.theme;
        let body = vec![
            self.cx.look.dialog_head(
                tr("Sync permissions?").to_owned(),
                message(Event::MoveSync(None)),
            ),
            form::note(
                theme,
                i18n::fill(
                    tr("Would you like to sync {0} permissions with {1}?"),
                    &[&asked.channel, &asked.category],
                ),
            ),
            buttons([
                action(
                    theme,
                    tr("Keep Current Permissions"),
                    Kind::Ghost,
                    Some(message(Event::MoveSync(Some(false)))),
                )
                .into(),
                action(
                    theme,
                    tr("Sync Permissions"),
                    Kind::Primary,
                    Some(message(Event::MoveSync(Some(true)))),
                )
                .into(),
            ]),
        ];
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDE,
            message(Event::MoveSync(None)),
        ))
    }
}

/// How long an invite link lasts, as the dialog says it.
fn lasts(age: u32) -> String {
    match age {
        0 => tr("never expires").to_owned(),
        1800 => tr("expires in 30 minutes").to_owned(),
        3600 => tr("expires in an hour").to_owned(),
        86_400 => tr("expires in a day").to_owned(),
        age if age % 86_400 == 0 => i18n::trn(
            "expires in {n} day",
            "expires in {n} days",
            (age / 86_400) as usize,
        ),
        age => i18n::trn(
            "expires in {n} hour",
            "expires in {n} hours",
            (age / 3600) as usize,
        ),
    }
}

/// How often it works, after how long it lasts.
fn works(uses: u32) -> String {
    match uses {
        0 => String::new(),
        1 => tr(" and works once").to_owned(),
        uses => i18n::trn(" and works {n} time", " and works {n} times", uses as usize),
    }
}
