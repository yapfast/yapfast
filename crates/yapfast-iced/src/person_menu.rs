//! Someone's menu and the dialog it leads to: a right click on a member, a
//! friend or Active Now's card, or a profile's More, lists what the core
//! offers for them (`Application::person_choices`) in Discord's order, each
//! row with its icon. Unfriending, blocking, a note, a friend's
//! nickname, a call's question and a server's moderation ask first in the
//! person dialog. Roles, Invite to server, Mute and Apps open submenus
//! beside their rows: the server's roles to tick, the servers to invite
//! them to, how long to mute their DM, and the apps' user commands to run
//! on them.

use std::borrow::Cow;

use iced::{
    Element, Length, Point, Task,
    widget::{Space, column, operation, row, text},
};
use yapfast_core::application::{
    Action, AppState, BAN_HISTORY, CommandTarget, MenuChoice, OwnershipInput, PersonAsk,
    TIMEOUT_TIMES, network_id, network_link,
};
use yapfast_core::chat::RelationshipChange;
use yapfast_core::volume;

use crate::{
    app::{App, Message, NOBODY},
    controls::{Item, Kind, Light, action, field},
    ctx::{Ctx, Cx, Focus, Request},
    dialog::{CONFIRM_WIDTH, dialog},
    fonts::BOLD,
    menus::{Menu, MenuAct, MenuRow},
    pictures::Icon,
};
use yapfast_core::i18n::{self, tr};

/// Where Discord's client says a choice in someone's menu came from: a
/// right click, or a profile's More.
pub const CONTEXT_MENU: &str = "ContextMenu";
pub const PROFILE_OVERFLOW: &str = "user profile overflow menu";

/// The dialog's field.
pub const PERSON_FIELD: &str = "person-field";

/// What's done in the person dialog.
#[derive(Clone, Debug)]
pub enum Event {
    Text(String),
    Choose(usize),
    Tick,
    Answer,
    Close,
}

/// The dialog's own state: what's typed, and Don't ask again.
#[derive(Default)]
pub struct Dialog {
    pub text: String,
    pub ticked: bool,
    /// The core's text it was filled from, so it fills once it comes.
    pub filled: bool,
}

/// Opens `user`'s menu at `at`, said to come from `location`.
pub fn open_person_menu(
    app: &mut App,
    user: &str,
    at: Point,
    location: &'static str,
) -> Task<Message> {
    let core = &app.client.app;
    let state = &core.state;
    let mut choices = core.person_choices(user);
    if state.relation(user) != yapfast_core::application::Relation::Me {
        choices.push(if app.layout.user_nicknames.contains_key(user) {
            MenuChoice::EditLocalNickname
        } else {
            MenuChoice::AddLocalNickname
        });
    }
    choices.sort_by_key(|choice| discord_rank(*choice));
    let name = state
        .person(user)
        .map_or_else(|| "them".to_owned(), |person| person.name);
    let in_call = state
        .rooms
        .iter()
        .any(|room| room.direct && room.person.as_deref() == Some(user) && !room.people.is_empty());
    let developer = app.layout.developer_mode;
    let ticked = voice_ticks(app, user);
    let mut group = None;
    let rows: Vec<MenuRow> = choices
        .into_iter()
        .filter(|choice| developer || *choice != MenuChoice::CopyId)
        .map(|choice| {
            let label: Cow<'static, str> = match choice {
                MenuChoice::Timeout => i18n::fill(tr("Time out {}"), &[&name]).into(),
                MenuChoice::Kick => i18n::fill(tr("Kick {}"), &[&name]).into(),
                MenuChoice::Ban => i18n::fill(tr("Ban {}"), &[&name]).into(),
                MenuChoice::AddLocalNickname => tr("Add nickname").into(),
                MenuChoice::EditLocalNickname => tr("Change local nickname").into(),
                MenuChoice::Call if in_call => tr("Join call").into(),
                choice => crate::place_menus::label(choice).into(),
            };
            let starts = crate::place_menus::group_of(choice);
            let separated = group.replace(starts).is_some_and(|last| last != starts);
            let tick = ticked(choice);
            let mut row = MenuRow {
                icon: Some(crate::place_menus::icon(choice)),
                danger: danger(choice),
                separated,
                subtitle: (choice == MenuChoice::AddNote)
                    .then_some(tr("Only visible to you").into()),
                check: tick.map_or(crate::controls::Check::None, crate::controls::Check::Box),
                ..MenuRow::plain(MenuAct::Person(choice), label)
            };
            let selected = state.selected.as_deref();
            submenu(core, &mut row, choice, Some(user), selected, None);
            row.disabled = !(acts(choice)
                || tick.is_some()
                || matches!(
                    choice,
                    MenuChoice::Disconnect | MenuChoice::EditServerProfile
                )
                || !row.submenu.is_empty());
            row
        })
        .collect();
    // The rows plugins add extend it below, so it stays mutable in a build
    // with them and is only written here otherwise.
    #[cfg_attr(
        not(feature = "plugins"),
        allow(unused_mut, reason = "a build without the plugin system adds no row")
    )]
    let mut rows = rows;
    // The rows plugins add to a person's menu, after its own.
    #[cfg(feature = "plugins")]
    if !rows.is_empty()
        && let Some(overrides) = app.plugin_ui.clone()
    {
        use yapfast_core::plugins::ui::{NetworkName, Subject, Target};
        let granted = state
            .selected
            .as_deref()
            .map(|place| crate::plugins_ui::granted(app, place))
            .unwrap_or_default();
        let member = state.person(user);
        let subject = Subject {
            network: match state.selected_room().map(|room| room.network) {
                Some(yapfast_core::network::Network::Discord) => NetworkName::Discord,
                _ => NetworkName::Matrix,
            },
            // The account by its Discord id, as the menu's person is named.
            own: state.discord_user.as_deref() == Some(user)
                || state.account.as_deref() == Some(user),
            dm: state.selected_room().is_some_and(|room| room.direct),
            has_attachment: false,
            has_embeds: false,
            voice: false,
            is_bot: member.as_ref().is_some_and(|person| person.bot),
            roles: member.as_ref().map_or(&[][..], |person| &person.roles[..]),
            granted: &granted,
        };
        crate::plugins_ui::edit_rows(&overrides, Target::User, &subject, &mut rows);
        rows.extend(crate::plugins_ui::rows(
            &overrides,
            Target::User,
            &subject,
            user,
        ));
        // A profile's own menu also has the rows plugins add to profiles.
        if location == PROFILE_OVERFLOW {
            rows.extend(crate::plugins_ui::rows(
                &overrides,
                Target::UserProfile,
                &subject,
                user,
            ));
        }
    }
    // The rows a running plugin draws for a person's menu.
    #[cfg(feature = "plugins")]
    if !rows.is_empty() {
        rows.extend(crate::plugin_slots::menu_rows(
            state,
            yapfast_core::plugins::slots::Slot::MenuUser,
            user,
        ));
    }
    if rows.is_empty() {
        return Task::none();
    }
    app.win.menu = Some(Menu {
        place: Some(user.to_owned()),
        location,
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    });
    // Its Apps follow the permissions as they are now.
    app.client.dispatch(Action::AskAppCommands);
    Task::batch([operation::focus(NOBODY), app.sync()])
}

/// The voice checkboxes in someone's menu, including this account's local
/// preferences and the server's mute and deafen state.
fn voice_ticks<'a>(app: &App, user: &'a str) -> impl Fn(MenuChoice) -> Option<bool> + use<'a> {
    let core = &app.client.app;
    let disabled = app.layout.voice.video_disabled_people.contains(user);
    let voice = &core.state.voice;
    let listed = core
        .member_place(user)
        .and_then(|place| core.voice_person(place, user));
    let (server_muted, server_deafened) = listed.map_or((false, false), |person| {
        (person.server_muted, person.server_deafened)
    });
    let (muted, deafened) = (voice.muted, voice.deafened);
    move |choice| match choice {
        MenuChoice::LocalMute => Some(volume::muted(volume::Kind::Voice, user)),
        MenuChoice::SoundboardMute => Some(volume::soundboard_muted(user)),
        MenuChoice::DisableVideo => Some(disabled),
        MenuChoice::SelfMute => Some(muted),
        MenuChoice::SelfDeafen => Some(deafened),
        MenuChoice::ServerMute => Some(server_muted),
        MenuChoice::ServerDeafen => Some(server_deafened),
        _ => None,
    }
}

/// A row of someone's menu was chosen; `ticked` is a checkbox row's new
/// state where the menu showed one.
pub fn choose_person(
    app: &mut App,
    user: String,
    location: &'static str,
    choice: MenuChoice,
    ticked: Option<bool>,
) -> Task<Message> {
    let state = app.client.state();
    // Their DM, for what acts on the conversation.
    let room = state
        .rooms
        .iter()
        .find(|room| room.direct && room.person.as_deref() == Some(user.as_str()))
        .map(|room| room.id.clone());
    let place = app
        .client
        .app
        .member_place(&user)
        .map(str::to_owned)
        .or_else(|| state.selected.clone());
    let ask = |ask| Action::AskPerson {
        user: user.clone(),
        ask,
        location,
    };
    let change = |change| Action::ChangeRelationship {
        user: user.clone(),
        change,
        location,
    };
    let ask_member = |ask| {
        place.clone().map(|place| Action::AskMember {
            place,
            user: user.clone(),
            ask,
        })
    };
    // The voice rows act in the voice channel the menu is in, as its
    // call's own menu does. A checkbox's new state is the one its row
    // shows: the core's own changes only once Discord answers, so a second
    // click before then would send the first again. Chosen from elsewhere,
    // it's the other of what the core holds.
    if let Some(room) = place.clone().filter(|_| voice_row(choice)) {
        let ticked = ticked.or_else(|| voice_ticks(app, &user)(choice).map(|ticked| !ticked));
        return crate::call::popups::person::choose_voice(app, room, user, choice, ticked);
    }
    let action = match choice {
        MenuChoice::Profile => Some(Action::ShowProfile {
            user: user.clone(),
            large: true,
        }),
        MenuChoice::Message => Some(Action::MessagePerson(user.clone())),
        MenuChoice::Call => Some(ask(PersonAsk::Call)),
        MenuChoice::AddFriend | MenuChoice::AcceptFriend => Some(Action::Befriend(user.clone())),
        MenuChoice::CancelFriendRequest => Some(Action::RemoveFriendRequest(user.clone())),
        MenuChoice::AddNote => Some(ask(PersonAsk::Note)),
        MenuChoice::AddNickname | MenuChoice::EditNickname => Some(ask(PersonAsk::Nickname)),
        MenuChoice::AddLocalNickname | MenuChoice::EditLocalNickname => {
            Some(Action::AskLocalNickname {
                name: state
                    .person(&user)
                    .map(|person| person.name)
                    .or_else(|| {
                        state
                            .profile
                            .as_ref()
                            .filter(|view| view.profile.id == user)
                            .map(|view| view.profile.name.clone())
                    })
                    .unwrap_or_else(|| user.clone()),
                nickname: app
                    .layout
                    .user_nicknames
                    .get(&user)
                    .cloned()
                    .unwrap_or_default(),
                user: user.clone(),
            })
        }
        MenuChoice::Unfriend => Some(ask(PersonAsk::Unfriend)),
        MenuChoice::Block => Some(ask(PersonAsk::Block)),
        MenuChoice::Ignore => Some(change(RelationshipChange::Ignore)),
        MenuChoice::Unignore => Some(change(RelationshipChange::Unignore)),
        MenuChoice::Unblock => Some(change(RelationshipChange::Unblock)),
        MenuChoice::Pin | MenuChoice::Unpin => room.map(|room| Action::Pin {
            room,
            pinned: choice == MenuChoice::Pin,
        }),
        MenuChoice::AddFavorite | MenuChoice::RemoveFavorite => {
            room.map(|room| Action::FavoriteChannel {
                room,
                favorite: choice == MenuChoice::AddFavorite,
            })
        }
        MenuChoice::CloseDm => room.map(Action::CloseDm),
        MenuChoice::Unmute => room.map(|room| Action::MuteDm {
            room,
            muting: yapfast_core::chat::Muting::Off,
        }),
        MenuChoice::EditServerProfile => place.map(Action::EditServerProfile),
        MenuChoice::ServerNickname => ask_member(PersonAsk::ServerNickname),
        MenuChoice::Timeout => ask_member(PersonAsk::Timeout),
        MenuChoice::Kick => ask_member(PersonAsk::Kick),
        MenuChoice::Ban => ask_member(PersonAsk::Ban),
        // Offered only on Members, whose settings show the dialog.
        MenuChoice::TransferOwnership => {
            Some(Action::Ownership(OwnershipInput::Transfer(user.clone())))
        }
        // Discord's client removes them at once, with nothing asked first.
        MenuChoice::RemoveFromGroup => Some(Action::RemoveFromGroup(user.clone())),
        MenuChoice::TransferGroupOwnership => Some(ask(PersonAsk::TransferGroupOwnership)),
        MenuChoice::RemoveTimeout => place.map(|place| Action::ChangeMember {
            place,
            user: user.clone(),
            change: yapfast_core::chat::MemberChange::Timeout {
                until_ms: None,
                reason: String::new(),
            },
        }),
        MenuChoice::Mention => {
            app.client.dispatch(Action::MentionPerson(user));
            let draft = app.client.state().draft().to_owned();
            app.composer.draft.reset(&draft);
            app.composer.draft_known = draft;
            return Task::batch([app.sync(), operation::focus(crate::composer::COMPOSER)]);
        }
        MenuChoice::CopyLink => return iced::clipboard::write(network_link(&user)),
        MenuChoice::CopyId => return iced::clipboard::write(network_id(&user).to_owned()),
        _ => None,
    };
    let Some(action) = action else {
        return Task::none();
    };
    app.client.dispatch(action);
    keep_pins(app);
    let focus = app.person.focus(app.client.state());
    Task::batch([app.sync(), focus])
}

/// DMs pinned to the top are kept in `layout.json`.
pub fn keep_pins(app: &mut App) {
    let pinned = &app.client.state().pinned;
    if *pinned != app.layout.pinned {
        app.layout.pinned = pinned.clone();
        crate::layout::store(app.client.root(), "pinned", pinned);
    }
}

impl Dialog {
    /// The dialog opens: its field takes the keys when it has one, else
    /// nothing does, so Enter and Escape reach the dialog.
    pub fn focus(&mut self, state: &AppState) -> Task<Message> {
        let Some(dialog) = &state.person_dialog else {
            return Task::none();
        };
        self.filled = dialog.text.is_some();
        self.text = dialog.text.clone().unwrap_or_default();
        self.ticked = false;
        if prompt(state, dialog).field.is_empty() {
            operation::focus(NOBODY)
        } else {
            operation::focus(PERSON_FIELD)
        }
    }

    /// What's done in the person dialog.
    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        match event {
            Event::Text(text) => self.text = text,
            Event::Choose(index) => cx.dispatch(Action::ChoosePersonOption(index)),
            Event::Tick => self.ticked = !self.ticked,
            Event::Answer => {
                let Some(dialog) = &cx.state().person_dialog else {
                    return Task::none();
                };
                if dialog.text.is_none() || dialog.saving {
                    return Task::none();
                }
                let text = std::mem::take(&mut self.text);
                if dialog.ask == PersonAsk::LocalNickname {
                    let user = dialog.user.clone();
                    let text = text.trim();
                    if text.is_empty() {
                        cx.layout.user_nicknames.remove(&user);
                    } else {
                        cx.layout.user_nicknames.insert(user, text.to_owned());
                    }
                    cx.keep("user_nicknames", &cx.layout.user_nicknames);
                    cx.dispatch(Action::ClosePersonDialog);
                } else {
                    if dialog.ask == PersonAsk::Call && self.ticked {
                        cx.dispatch(Action::SkipCallPrompt(true));
                        cx.keep("skip_call_prompt", true);
                    }
                    cx.dispatch(Action::AnswerPerson(text));
                }
            }
            Event::Close => cx.dispatch(Action::ClosePersonDialog),
        }
        if cx.state().person_dialog.is_none() {
            cx.request(Request::Focus(Focus::Default));
        }
        Task::none()
    }

    /// The note or nickname the core was waiting for came: the field takes
    /// it, once.
    pub fn sync(&mut self, state: &AppState) {
        match &state.person_dialog {
            Some(dialog) if !self.filled => {
                if let Some(text) = &dialog.text {
                    self.text.clone_from(text);
                    self.filled = true;
                }
            }
            Some(_) => {}
            None => *self = Dialog::default(),
        }
    }

    /// The person dialog's keys: Enter answers one without a field, Escape
    /// closes it.
    pub fn key(
        &mut self,
        named: Option<iced::keyboard::key::Named>,
        cx: &mut Cx<'_>,
    ) -> Task<Message> {
        use iced::keyboard::key::Named;
        match named {
            Some(Named::Escape) => self.update(Event::Close, cx),
            Some(Named::Enter) => self.update(Event::Answer, cx),
            _ => Task::none(),
        }
    }
}

/// The person dialog over the dimmed window: its title and what it
/// explains, a timeout's or a ban's choices, the field, Don't ask again,
/// why it failed, Cancel and its button.
pub fn view<'a>(dialog: &'a Dialog, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View { s: dialog, cx }.view()
}

/// The dialog's state and what it reads, as its parts draw them.
#[derive(Clone, Copy)]
struct View<'a> {
    s: &'a Dialog,
    cx: Ctx<'a>,
}

impl<'a> View<'a> {
    /// The person dialog over the dimmed window: its title and what it
    /// explains, a timeout's or a ban's choices, the field, Don't ask
    /// again, why it failed, Cancel and its button.
    fn view(self) -> Option<Element<'a, Message>> {
        let dialog = self.cx.state.person_dialog.as_ref()?;
        let prompt = prompt(self.cx.state, dialog);
        let theme = self.cx.look.theme;
        let close = Message::Person(Event::Close);
        let mut body = column![self.cx.look.dialog_head(prompt.title, close.clone())]
            .spacing(12)
            .padding(20);
        if !prompt.text.is_empty() {
            body = body.push(text(prompt.text).size(15).color(theme.secondary));
        }
        if !prompt.options.is_empty() {
            let mut options =
                column![text(prompt.heading).size(12).font(BOLD).color(theme.muted)].spacing(2);
            for (index, option) in prompt.options.into_iter().enumerate() {
                let chosen = index == dialog.choice;
                options = options.push(self.choice_item(option, chosen, index));
            }
            body = body.push(options);
        }
        let loading = dialog.text.is_none();
        if !prompt.field.is_empty() {
            let placeholder = if loading {
                tr("Loading...")
            } else {
                prompt.field
            };
            let mut input = field(
                theme,
                PERSON_FIELD,
                placeholder,
                &self.s.text,
                false,
                !loading,
            )
            .size(15)
            .padding(10);
            if !loading {
                input = input
                    .on_input(|text| Message::Person(Event::Text(text)))
                    .on_submit(Message::Person(Event::Answer));
            }
            body = body.push(input);
        }
        if dialog.ask == PersonAsk::Call {
            body = body.push(self.cx.look.menu_item(
                Item {
                    label: tr("Don't ask again").into(),
                    icon: Some(if self.s.ticked {
                        Icon::Check
                    } else {
                        Icon::Square
                    }),
                    danger: false,
                    slot: true,
                    disabled: false,
                    subtitle: None,
                    check: crate::controls::Check::None,
                },
                Light::Pointer,
                Message::Person(Event::Tick),
            ));
        }
        if let Some(error) = &dialog.error {
            body = body.push(crate::form::error(theme, error.as_str()));
        }
        let kind = if prompt.danger {
            Kind::Danger
        } else {
            Kind::Primary
        };
        let answer = (!loading && !dialog.saving).then_some(Message::Person(Event::Answer));
        body = body.push(
            row![
                Space::new().width(Length::Fill),
                action(theme, tr("Cancel"), Kind::Ghost, Some(close.clone())),
                action(theme, prompt.confirm, kind, answer),
            ]
            .spacing(8),
        );
        Some(dialog_frame(theme, body.into(), close))
    }

    /// One of a timeout's or a ban's choices, ticked when chosen.
    fn choice_item(self, label: String, chosen: bool, index: usize) -> Element<'a, Message> {
        self.cx.look.menu_item(
            Item {
                label: label.into(),
                icon: chosen.then_some(Icon::Check),
                danger: false,
                slot: true,
                disabled: false,
                subtitle: None,
                check: crate::controls::Check::None,
            },
            Light::Pointer,
            Message::Person(Event::Choose(index)),
        )
    }
}

fn dialog_frame<'a>(
    theme: &crate::theme::Theme,
    body: Element<'a, Message>,
    close: Message,
) -> Element<'a, Message> {
    dialog(theme, body, CONFIRM_WIDTH, close)
}

/// What the person dialog says.
struct Prompt {
    title: String,
    text: String,
    heading: &'static str,
    options: Vec<String>,
    field: &'static str,
    confirm: &'static str,
    danger: bool,
}

fn prompt(state: &AppState, dialog: &yapfast_core::application::PersonDialog) -> Prompt {
    let name = &dialog.name;
    let me = state.relation(&dialog.user) == yapfast_core::application::Relation::Me;
    let (title, text, field, confirm, danger) = match dialog.ask {
        PersonAsk::Note => (
            i18n::fill(tr("Note on {}"), &[&name]),
            tr("Only you see your note, in Discord too.").to_owned(),
            tr("Note"),
            tr("Save"),
            false,
        ),
        PersonAsk::Call => (
            tr("Ready to start a call?").to_owned(),
            tr("Enjoy this moment. Then jump in when you're ready.").to_owned(),
            "",
            tr("Start Call"),
            false,
        ),
        PersonAsk::LocalNickname => (
            i18n::fill(tr("Nickname for {}"), &[&name]),
            tr("Only you see this nickname. Leave it empty to remove it.").to_owned(),
            tr("Nickname"),
            tr("Save"),
            false,
        ),
        PersonAsk::Nickname => (
            i18n::fill(tr("Nickname for {}"), &[&name]),
            tr("Only you see the nickname you give a friend. Leave it empty to remove it.")
                .to_owned(),
            tr("Nickname"),
            tr("Save"),
            false,
        ),
        PersonAsk::Unfriend => (
            i18n::fill(tr("Remove {} as a friend?"), &[&name]),
            i18n::fill(
                tr("You'll need to send {} a friend request to be friends again."),
                &[&name],
            ),
            "",
            tr("Remove friend"),
            true,
        ),
        PersonAsk::Block => (
            i18n::fill(tr("Block {}?"), &[&name]),
            i18n::fill(
                tr(
                    "Blocking {} also removes them as a friend. Their messages show collapsed, and they can't message you.",
                ),
                &[&name],
            ),
            "",
            tr("Block"),
            true,
        ),
        // Make Group Owner's confirmation, in Discord's words.
        PersonAsk::TransferGroupOwnership => (
            tr("Transfer Group Ownership").to_owned(),
            i18n::fill(tr("Transfer ownership of this group to {}?"), &[&name]),
            "",
            tr("Confirm"),
            true,
        ),
        PersonAsk::ServerNickname if me => (
            tr("Change your nickname").to_owned(),
            tr("Everyone in this server sees it. Leave it empty to go by your name.").to_owned(),
            tr("Nickname"),
            tr("Save"),
            false,
        ),
        PersonAsk::ServerNickname => (
            i18n::fill(tr("Change {}'s nickname"), &[&name]),
            tr("Everyone in this server sees it. Leave it empty to reset it to their name.")
                .to_owned(),
            tr("Nickname"),
            tr("Save"),
            false,
        ),
        PersonAsk::Timeout => (
            i18n::fill(tr("Time out {}"), &[&name]),
            i18n::fill(
                tr(
                    "Until it ends, {} can read the server but can't send messages, react, or join voice. The reason goes in the server's audit log.",
                ),
                &[&name],
            ),
            tr("Reason (optional)"),
            tr("Time out"),
            true,
        ),
        PersonAsk::Kick => (
            i18n::fill(tr("Kick {}?"), &[&name]),
            i18n::fill(
                tr(
                    "{} can join again with a new invite. The reason goes in the server's audit log.",
                ),
                &[&name],
            ),
            tr("Reason (optional)"),
            tr("Kick"),
            true,
        ),
        PersonAsk::Ban => (
            i18n::fill(tr("Ban {}?"), &[&name]),
            i18n::fill(
                tr(
                    "{} can't join again until unbanned. The reason goes in the server's audit log.",
                ),
                &[&name],
            ),
            tr("Reason (optional)"),
            tr("Ban"),
            true,
        ),
    };
    let (heading, options) = match dialog.ask {
        PersonAsk::Timeout => (tr("DURATION"), TIMEOUT_TIMES.map(span).to_vec()),
        PersonAsk::Ban => (
            tr("DELETE THEIR MESSAGES FROM"),
            // As Discord's: hours up to a day, then days.
            BAN_HISTORY
                .map(|seconds| match seconds / 3600 {
                    0 => tr("Don't delete any").to_owned(),
                    1 => tr("The last hour").to_owned(),
                    hours if hours <= 24 => i18n::fill(tr("The last {} hours"), &[&hours]),
                    hours => i18n::fill(tr("The last {} days"), &[&(hours / 24)]),
                })
                .to_vec(),
        ),
        _ => ("", Vec::new()),
    };
    Prompt {
        title,
        text,
        heading,
        options,
        field,
        confirm,
        danger,
    }
}

/// A timeout's length in words: "60 seconds", "1 hour", "1 week".
fn span(seconds: u32) -> String {
    let count = |per: u32| (seconds / per) as usize;
    match seconds {
        seconds if seconds % (7 * 86400) == 0 => {
            i18n::trn("{n} week", "{n} weeks", count(7 * 86400))
        }
        seconds if seconds % 86400 == 0 => i18n::trn("{n} day", "{n} days", count(86400)),
        seconds if seconds % 3600 == 0 => i18n::trn("{n} hour", "{n} hours", count(3600)),
        seconds if seconds % 60 == 0 && seconds > 60 => {
            i18n::trn("{n} minute", "{n} minutes", count(60))
        }
        seconds => i18n::trn("{n} second", "{n} seconds", seconds as usize),
    }
}

/// A row a voice channel's call offers for someone in it.
fn voice_row(choice: MenuChoice) -> bool {
    matches!(
        choice,
        MenuChoice::LocalMute
            | MenuChoice::SoundboardMute
            | MenuChoice::DisableVideo
            | MenuChoice::SelfMute
            | MenuChoice::SelfDeafen
            | MenuChoice::ServerMute
            | MenuChoice::ServerDeafen
            | MenuChoice::Disconnect
    )
}

/// A destructive choice, in the danger colours.
pub(crate) fn danger(choice: MenuChoice) -> bool {
    matches!(
        choice,
        MenuChoice::Unfriend
            | MenuChoice::Block
            | MenuChoice::Timeout
            | MenuChoice::Kick
            | MenuChoice::Ban
            | MenuChoice::ServerMute
            | MenuChoice::ServerDeafen
            | MenuChoice::Disconnect
            | MenuChoice::DeleteChannel
            | MenuChoice::LeaveServer
            | MenuChoice::LeaveGroup
            | MenuChoice::TransferOwnership
            | MenuChoice::RemoveFromGroup
            | MenuChoice::TransferGroupOwnership
            | MenuChoice::RemoveFavorite
    )
}

/// Whether this client acts on a choice of someone's menu yet; what opens
/// a submenu and a call's controls show greyed.
pub(crate) fn acts(choice: MenuChoice) -> bool {
    matches!(
        choice,
        MenuChoice::Profile
            | MenuChoice::Message
            | MenuChoice::Call
            | MenuChoice::AddFriend
            | MenuChoice::AcceptFriend
            | MenuChoice::CancelFriendRequest
            | MenuChoice::AddNote
            | MenuChoice::AddNickname
            | MenuChoice::EditNickname
            | MenuChoice::AddLocalNickname
            | MenuChoice::EditLocalNickname
            | MenuChoice::Unfriend
            | MenuChoice::Block
            | MenuChoice::Ignore
            | MenuChoice::Unignore
            | MenuChoice::Unblock
            | MenuChoice::Pin
            | MenuChoice::Unpin
            | MenuChoice::AddFavorite
            | MenuChoice::RemoveFavorite
            | MenuChoice::CloseDm
            | MenuChoice::Unmute
            | MenuChoice::ServerNickname
            | MenuChoice::Timeout
            | MenuChoice::Kick
            | MenuChoice::Ban
            | MenuChoice::RemoveTimeout
            | MenuChoice::TransferOwnership
            | MenuChoice::RemoveFromGroup
            | MenuChoice::TransferGroupOwnership
            | MenuChoice::Mention
            | MenuChoice::CopyLink
            | MenuChoice::CopyId
    )
}

/// Gives a row of someone's menu, or a conversation's, the submenu its
/// choice opens, built as the menu opens: the roles `user` may be given in
/// the open channel's server, the servers to invite them to, how long to
/// mute their DM for, the user commands `apps` (a room) offers, the voice
/// channels to move them to from `voice`'s. A row that has none to offer
/// keeps none.
pub(crate) fn submenu(
    app: &yapfast_core::application::Application,
    row: &mut MenuRow,
    choice: MenuChoice,
    user: Option<&str>,
    apps: Option<&str>,
    voice: Option<(&str, &str)>,
) {
    let state = &app.state;
    row.submenu = match choice {
        MenuChoice::Roles => match (state.selected.as_deref(), user) {
            (Some(place), Some(user)) => app
                .role_choices(place, user)
                .into_iter()
                // As Discord's list: a role this account can't give or take
                // shows only while the member holds it, and can't be changed.
                .filter(|choice| choice.grantable || choice.held)
                .map(|choice| MenuRow {
                    check: crate::controls::Check::Box(choice.held),
                    disabled: !choice.grantable,
                    ..MenuRow::plain(MenuAct::Role, choice.role.name).key(choice.role.id)
                })
                .collect(),
            _ => Vec::new(),
        },
        MenuChoice::InviteToServer => user
            .map(|user| {
                app.invite_servers(user)
                    .into_iter()
                    .map(|server| {
                        MenuRow::plain(MenuAct::InviteTo, server.name.clone()).key(&server.id)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        MenuChoice::Mute => {
            row.click = Some(MenuAct::MuteDm(yapfast_core::chat::Muting::Always));
            crate::place_menus::mute_times(MenuAct::MuteDm)
        }
        MenuChoice::Apps => apps
            .map(|room| {
                app.commands_for_target(room, CommandTarget::User)
                    .into_iter()
                    .map(|command| MenuRow {
                        subtitle: Some(command.app_name.into()),
                        ..MenuRow::plain(MenuAct::App, command.name).key(command.command)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        MenuChoice::MoveTo => voice
            .map(|(room, user)| {
                app.move_targets(room, user)
                    .into_iter()
                    .map(|(room, name)| MenuRow::plain(MenuAct::MoveTo, name).key(room))
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
}

/// Where a choice goes in Discord's member menu: Profile, Mention, Message,
/// Start call and Add note; then Invite to server and how this account
/// stands with them; then the server's nickname and roles; then what the
/// call and moderation offer; Copy ID last. What a DM adds as a
/// conversation comes before them all.
pub(crate) fn discord_rank(choice: MenuChoice) -> u8 {
    match choice {
        MenuChoice::MarkRead | MenuChoice::JoinVoice | MenuChoice::OpenChat => 0,
        MenuChoice::Profile => 1,
        MenuChoice::Mention => 2,
        MenuChoice::Message => 3,
        MenuChoice::Call => 4,
        MenuChoice::AddNote => 5,
        MenuChoice::AddNickname
        | MenuChoice::EditNickname
        | MenuChoice::AddLocalNickname
        | MenuChoice::EditLocalNickname => 6,
        MenuChoice::EditServerProfile => 7,
        // A group DM owner's, above Apps as in Discord's group DM menu.
        MenuChoice::RemoveFromGroup => 8,
        MenuChoice::TransferGroupOwnership => 9,
        MenuChoice::Apps => 10,
        MenuChoice::InviteToServer => 11,
        MenuChoice::AddFriend
        | MenuChoice::AcceptFriend
        | MenuChoice::CancelFriendRequest
        | MenuChoice::Unfriend => 12,
        MenuChoice::Ignore | MenuChoice::Unignore => 13,
        MenuChoice::Block | MenuChoice::Unblock => 14,
        MenuChoice::ServerNickname => 20,
        MenuChoice::Roles => 21,
        MenuChoice::CopyId => 100,
        MenuChoice::CopyLink => 99,
        _ => 50,
    }
}
