//! The composer under the timeline: the message request's answer in its
//! place, the reply's bar over it (with whether the reply mentions its
//! author), the field (`field::Field`) between the + and the emoji button,
//! suggestions over it (`suggest.rs`), and the strip over it all
//! (`typing.rs`). The draft is the core's, per channel
//! (`Action::SetDraft`), which tells the room this account is typing; the
//! field follows it when the core changes it, as when a sent message
//! empties it. A message of one's own is edited in its row (`edit.rs`), in
//! a field of its own beside the draft.

use iced::{
    Alignment, Element, Length, Padding, Task, keyboard,
    widget::{Id, Space, button, column, container, operation, row, text, tooltip},
};
use yapfast_core::{
    application::{Action, Compose},
    i18n::{self, tr},
    network::Network,
    themes::package::art::{KeySlot, MAX_KEY_TRAVEL},
};

use crate::{
    app::{App, Message, NOBODY},
    controls,
    field::{self, Field, MenuEdit},
    fonts::{BOLD, MEDIUM},
    menus::{Menu, MenuAct, MenuRow},
    picker::{Tab, Target},
    pictures::Icon,
    popover::{Popover, Side},
    style::{corners, faded, rounded},
    themes::ComposerKey,
};

/// The composer's field and the inline edit's, for the app's focus tasks.
pub const COMPOSER: &str = "composer";
pub const EDIT: &str = "edit";
/// The reply bar's height.
pub const BAR: f32 = 36.0;
/// The composer's least height (`ClientStyle.composer-height`), the room
/// over and under its text, beside it, and under its buttons.
pub const HEIGHT: f32 = 58.0;
pub const PAD: f32 = 17.0;
pub const GUTTER: f32 = 8.0;
pub const BUTTON_INSET: f32 = 13.0;
/// The room inside the box before its first button.
pub const INSET: f32 = 10.0;

/// Which field is written in: the room's draft, or a message's edit.
/// The composer, the edit in its row and the suggestions over them.
#[derive(Default)]
pub struct Composer {
    replying: bool,
    reply_height: f32,
    reply_start: Option<(std::time::Instant, f32)>,
    /// The composer's text and history: the core's draft for the open room.
    pub draft: crate::field::Draft,
    /// The draft the core last had, to tell its own changes from ours.
    pub draft_known: String,
    preview: Option<Preview>,
    /// The caret and selection the core was last told.
    #[cfg(feature = "plugins")]
    pub caret_known: Option<(usize, Option<(usize, usize)>)>,
    /// Whether the composer's field has the keys, which its outline shows.
    pub focused: bool,
    /// The message being edited in its row (the core's `edit`), and the
    /// edit's own field.
    pub editing: Option<String>,
    pub edit: crate::field::Draft,
    /// The suggestions over the field typed in last.
    pub suggest: crate::suggest::Suggest,
    /// The composer written in last, the channel's or the thread's.
    pub writing_last: Writing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Writing {
    #[default]
    Draft,
    Edit,
    /// The thread beside the channel's composer, the New Thread form's
    /// first message, and a new forum post's (`thread.rs`, `forum.rs`).
    Aside,
    NewThread,
    NewPost,
}

/// What the composer's parts send.
#[derive(Clone, Debug)]
pub enum Event {
    /// A field's keys and text.
    Field(Writing, field::Event),
    /// The clipboard's text, for a field's paste.
    Pasted(Writing, Option<String>),
    /// A suggestion clicked, by its place.
    Suggestion(usize),
    CancelReply,
    TogglePing,
    TogglePreview(Writing),
    /// The message request's Accept (true) or Ignore.
    Answer(bool),
    /// The +.
    Plus,
    /// The edit's hint: cancel or save; its emoji button.
    CancelEdit,
    SaveEdit,
    EditEmoji,
    /// A message of one's own that didn't go: send it again, or not; an
    /// answer only this account sees, dismissed.
    Retry(String),
    CancelSend(String),
    Dismiss(String),
    /// Files to go with the message.
    Uploads(crate::uploads::Event),
    /// An app command's pill clicked: its option, or a file option's file;
    /// the file chosen.
    CommandOption(usize),
    CommandFile(usize),
    CommandFileChosen(usize, String),
    /// The commands' list scrolled to this far down.
    CommandsScrolled(f32),
    /// Voice message recording controls in the composer.
    StartVoiceRecording,
    CancelVoiceRecording,
    SendVoiceRecording,
}

/// What the composer shows for the open room, from the core's state.
pub struct Look {
    pub enabled: bool,
    /// Discord's one bar in place of the composer, where this account may
    /// not write.
    pub locked: bool,
    /// The line on the strip over it: why it can't send, or nothing; in
    /// an end-to-end encrypted Matrix room, under a lock.
    pub hint: String,
    pub encrypted: bool,
    /// A message request's title, answered in place of the composer.
    pub request: Option<String>,
    pub attach: bool,
    /// The + opens a menu (threads or polls can start here).
    pub plus: bool,
}

/// What the reply bar over a composer shows: whom it replies to, the first
/// line's text and custom emoji, and whether it mentions them.
pub struct ReplyBar<'a> {
    pub author: &'a str,
    pub body: &'a str,
    pub has_image: bool,
    pub emoji: &'a [yapfast_core::chat::CustomEmoji],
    pub ping: bool,
}

/// A reply's bar over a composer: its author, first line, custom emoji, and
/// whether it mentions them.
pub fn reply_bar_info(compose: Option<&Compose>) -> Option<ReplyBar<'_>> {
    let Compose::Reply {
        author,
        body,
        has_image,
        emoji,
        ping,
        ..
    } = compose?;
    Some(ReplyBar {
        author,
        body: body.lines().next().unwrap_or_default(),
        has_image: *has_image,
        emoji,
        ping: *ping,
    })
}

/// The composer box's top in the window, where what opens over it sits.
/// The top of the composer's buttons, which stay on its last line:
/// the expression picker opens 8 px over them.
pub fn composer_buttons_top(app: &App) -> f32 {
    app.window.height - GUTTER - BUTTON_INSET - 32.0
}

pub fn composer_top(app: &App) -> f32 {
    let foot = GUTTER;
    let tray = if app.client.state().staged().is_empty() {
        0.0
    } else {
        crate::uploads::TRAY
    };
    app.window.height - foot - app.composer.draft.height().max(HEIGHT) - tray
}

impl Composer {
    pub(crate) fn sync_reply(&mut self, replying: bool, snap: bool) {
        if snap {
            self.reply_height = if replying { BAR } else { 0.0 };
            self.reply_start = None;
        } else if self.replying != replying {
            // Keep the reply text and toggle accessible from the first frame.
            if replying {
                self.reply_height = self.reply_height.max(18.0);
            }
            self.reply_start = Some((std::time::Instant::now(), self.reply_height));
        }
        self.replying = replying;
    }

    pub(crate) fn reply_animating(&self) -> bool {
        self.reply_start.is_some()
    }

    pub(crate) fn reply_frame(&mut self, now: std::time::Instant) {
        if let Some((start, from)) = self.reply_start {
            let t = (now.saturating_duration_since(start).as_secs_f32() / 0.14).min(1.0);
            let target = if self.replying { BAR } else { 0.0 };
            self.reply_height = target + (from - target) * (1.0 - t).powi(2);
            if t >= 1.0 {
                self.reply_start = None;
            }
        }
    }
}

#[test]
fn reply_motion_reverses_from_the_current_height_and_snaps_on_room_switch() {
    let mut composer = Composer::default();
    composer.sync_reply(true, false);
    assert!(composer.reply_height > 0.0 && composer.reply_height < BAR);
    composer.reply_height = 26.0;
    composer.sync_reply(false, false);
    assert_eq!(composer.reply_start.unwrap().1, 26.0);
    let (start, _) = composer.reply_start.unwrap();
    composer.reply_frame(start + std::time::Duration::from_millis(70));
    assert!(composer.reply_height > 0.0 && composer.reply_height < 26.0);
    composer.reply_frame(start + std::time::Duration::from_millis(140));
    assert!(!composer.reply_animating());
    assert_eq!(composer.reply_height, 0.0);
    composer.sync_reply(true, false);
    composer.sync_reply(false, true);
    assert!(composer.reply_start.is_none());
    assert_eq!(composer.reply_height, 0.0);
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Field(which, event) => {
            let task = field_event(app, which, event);
            #[cfg(feature = "plugins")]
            if which == Writing::Draft {
                report_caret(app);
            }
            task
        }
        Event::Pasted(which, pasted) => {
            if pasted.is_some() {
                let draft = writing(app.ctx(), which);
                draft.act(MenuEdit::Paste, pasted);
                let (text, caret) = (draft.text(), draft.caret());
                edited(app, which, text, caret);
            }
            Task::none()
        }
        Event::Suggestion(index) => {
            // The keys go back to the field the suggestion was for: a
            // side composer's, the form's, the edit's or the channel's.
            let which = app.composer.suggest.field;
            app.composer.suggest.set_index(index);
            Task::batch([
                crate::suggest::choose_suggestion(app, which),
                operation::focus(crate::thread::field_id(which)),
            ])
        }
        Event::CancelReply => {
            app.client.dispatch(Action::CancelCompose);
            Task::batch([app.sync(), refocus(app)])
        }
        Event::TogglePing => {
            app.client
                .dispatch(Action::ToggleReplyPing { aside: false });
            Task::batch([app.sync(), refocus(app)])
        }
        Event::TogglePreview(which) => {
            if !close_preview(&mut app.composer, which) {
                app.composer.preview = draft_preview(app, which, Vec::new());
            }
            operation::focus(crate::thread::field_id(which))
        }
        Event::Answer(accept) => {
            app.client.dispatch(Action::AnswerRequest(accept));
            Task::batch([app.sync(), refocus(app)])
        }
        Event::Plus => plus(app),
        Event::CancelEdit => {
            app.client.dispatch(Action::CancelEdit);
            Task::batch([app.sync(), operation::focus(COMPOSER)])
        }
        Event::SaveEdit => crate::edit::save_edit(app),
        Event::EditEmoji => crate::picker::open_picker(app, Target::Edit, Tab::Emoji),
        Event::Retry(item) => {
            app.client.dispatch(Action::Retry(item));
            app.sync()
        }
        Event::CancelSend(item) => {
            app.client.dispatch(Action::CancelSend(item));
            app.sync()
        }
        Event::Dismiss(item) => {
            app.client.dispatch(Action::DismissEphemeral(item));
            app.sync()
        }
        Event::Uploads(event) => crate::uploads::update(app, event),
        Event::StartVoiceRecording => {
            app.client.dispatch(Action::StartVoiceRecording);
            app.sync()
        }
        Event::CancelVoiceRecording => {
            app.client.dispatch(Action::CancelVoiceRecording);
            Task::batch([app.sync(), refocus(app)])
        }
        Event::SendVoiceRecording => {
            app.client.dispatch(Action::SendVoiceRecording);
            Task::batch([app.sync(), refocus(app)])
        }
        Event::CommandOption(index) => {
            Task::batch([crate::commands::focus_option(app, index), refocus(app)])
        }
        Event::CommandFile(index) => crate::commands::command_file(index),
        Event::CommandFileChosen(index, value) => {
            app.client
                .dispatch(Action::SetCommandOption { index, value });
            app.sync()
        }
        Event::CommandsScrolled(offset) => {
            app.composer.suggest.command_offset = offset;
            Task::none()
        }
    }
}

/// The keys go back to the field being written in: the edit while one
/// is open, else the composer; not while a server's or a channel's
/// settings cover it, as after a member's profile from Members.
pub fn refocus(app: &App) -> Task<Message> {
    // A screen or dialog over the window keeps the keys itself.
    if app.server_screen.is_open()
        || app.channel_screen.is_open()
        || crate::server_dialogs::is_open(app.client.state())
        || crate::link_dialogs::is_open(app.client.state())
    {
        return Task::none();
    }
    // The picture viewer and a video full screen keep them from the
    // fields under them.
    if app.viewer.is_open(app.client.state()) || app.playback.clip_full {
        return operation::focus(crate::app::NOBODY);
    }
    // A popover's field, while it's open.
    if app.client.state().thread_list().is_some() {
        return operation::focus(crate::header_popovers::THREADS_SEARCH);
    }
    if crate::header_popovers::popover_open(app) {
        return operation::focus(crate::header_popovers::PEOPLE_FIELD);
    }
    operation::focus(if app.composer.editing.is_some() {
        EDIT
    } else if writing_aside(app) {
        crate::thread::COMPOSER
    } else if app.client.state().new_post().is_some() {
        // A forum has no composer: its New Post's body has the keys.
        crate::forum::BODY
    } else {
        COMPOSER
    })
}

/// A key nothing took: one that writes goes on the end of the composer
/// written in last (the thread beside's or the channel's), which takes the
/// keys, as Discord's window sends typing anywhere to its composer; Tab
/// only gives it the keys. Ctrl+V pastes there as the composer's own does,
/// at its caret, as Discord's window hands a paste with no field focused
/// to its composer (`GLOBAL_CLIPBOARD_PASTE`). Not under a card or a
/// popup, nor push to talk's own key in a call; stepping through the
/// messages, only letters, digits and Ctrl+V leave them.
pub fn type_anywhere(
    app: &mut App,
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
    typed: Option<field::Typed>,
) -> Task<Message> {
    let tab = *key == keyboard::Key::Named(keyboard::key::Named::Tab)
        && !modifiers.command()
        && !modifiers.alt();
    // The key as the layout has it unmodified, so Shift or Caps Lock too.
    let pastes =
        modifiers.command() && !modifiers.alt() && key.as_ref() == keyboard::Key::Character("v");
    if (typed.is_none() && !tab && !pastes) || composer_covered(app) {
        return Task::none();
    }
    if app.keyed.is_some() {
        let letters = matches!(&typed, Some(field::Typed::Text(text))
            if text.chars().all(char::is_alphanumeric));
        if !letters && !pastes {
            return Task::none();
        }
        crate::timeline::keys::leave_messages(app);
    }
    // Holding the key to talk shouldn't also write it: only that key, by
    // where it is, while it sends.
    let voice = &app.client.state().voice;
    if app.talk_pressed && voice.active() && !voice.muted {
        return Task::none();
    }
    let (which, field) = if writing_aside(app) {
        let Some(aside) = &app.aside else {
            return Task::none();
        };
        if !app.client.state().can_write_in(&aside.room) {
            return Task::none();
        }
        (Writing::Aside, crate::thread::COMPOSER)
    } else {
        if !composer_look(app.ctx()).enabled || app.composer.editing.is_some() {
            return Task::none();
        }
        (Writing::Draft, COMPOSER)
    };
    if pastes {
        return Task::batch([paste(app, which), operation::focus(field)]);
    }
    if let Some(typed) = typed {
        let draft = writing(app.ctx(), which);
        draft.type_at_end(&typed);
        let (text, caret) = (draft.text(), draft.caret());
        edited(app, which, text, caret);
    }
    operation::focus(field)
}

/// Something over the window that keys typed with nothing focused
/// aren't for: a card, a popup, the picker or a full view.
fn composer_covered(app: &App) -> bool {
    let state = app.client.state();
    app.profiles.card.is_some()
        || app.profiles.shown.is_some()
        || app.cards.server.is_some()
        || app.cards.expression.is_some()
        || state.role.is_some()
        || app.win.picker.is_open()
        || app.call.popup.is_some()
        || app.playback.clip_full
        || crate::call::stage::full_shown(app)
        || app.inbox.is_some()
        || state.select_menu.is_some()
        || state.forwarding.is_some()
        || app.viewer.is_open(state)
}

/// The thread beside the channel's composer was written in last, and
/// shows: keys typed anywhere go to it, and Escape cancels its reply.
pub fn writing_aside(app: &App) -> bool {
    app.composer.writing_last == Writing::Aside
        && app.aside.is_some()
        && crate::thread::aside_shown(app)
}

fn field_event(app: &mut App, which: Writing, event: field::Event) -> Task<Message> {
    // The keys come back to the composer written in last: the thread's
    // or the channel's.
    if matches!(which, Writing::Draft | Writing::Aside) {
        app.composer.writing_last = which;
        // Plugins hear typing go into or out of a split (`beside_focus`).
        crate::thread::tell_beside_focus(app);
    }
    match event {
        field::Event::Edited(text, caret) => {
            edited(app, which, text, caret);
            Task::none()
        }
        field::Event::Moved(caret) => {
            let text = writing(app.ctx(), which).text();
            crate::suggest::caret_moved(app, which, &text, caret);
            Task::none()
        }
        field::Event::Send => match which {
            Writing::Draft => send(app),
            Writing::Edit => crate::edit::save_edit(app),
            Writing::Aside => crate::thread::update(app, crate::thread::Event::Send),
            Writing::NewThread => crate::thread::update(app, crate::thread::Event::Create),
            Writing::NewPost => crate::forum::update(app, crate::forum::Event::Create),
        },
        field::Event::Step(step) => {
            let count = crate::suggest::suggestion_count(app);
            app.composer.suggest.step(step, count);
            if which == Writing::Draft && crate::commands::command_list(app.ctx()).is_some() {
                let lit = app.composer.suggest.lit(count);
                return crate::commands::keep_lit_in_view(app, lit, count);
            }
            Task::none()
        }
        field::Event::Choose => crate::suggest::choose_suggestion(app, which),
        field::Event::Escape => {
            if crate::suggest::dismiss_suggestions(app) {
                return Task::none();
            }
            // With no list over it, Escape stops writing a command and
            // empties the composer.
            if which == Writing::Draft && crate::commands::close_command(app, false) {
                return app.sync();
            }
            // Under a server's or a channel's settings, Escape is
            // theirs: it comes to them as a key.
            if app.server_screen.is_open() || app.channel_screen.is_open() {
                return Task::none();
            }
            // Escape in the thread's composer cancels its reply first.
            if which == Writing::Aside && app.client.state().aside_compose().is_some() {
                return crate::thread::update(app, crate::thread::Event::CancelReply);
            }
            if matches!(
                which,
                Writing::Aside | Writing::NewThread | Writing::NewPost
            ) {
                return app.escape();
            }
            // Escape in the edit's field ends the edit.
            if which == Writing::Edit {
                app.client.dispatch(Action::CancelEdit);
                return Task::batch([app.sync(), operation::focus(COMPOSER)]);
            }
            app.escape()
        }
        field::Event::Emoji => match which {
            Writing::Draft => crate::picker::open_picker(app, Target::Composer, Tab::Emoji),
            Writing::Edit => crate::picker::open_picker(app, Target::Edit, Tab::Emoji),
            _ => Task::none(),
        },
        // Ctrl+G opens the GIFs, as Discord's; again, it closes them.
        field::Event::Gifs if which == Writing::Draft && app.client.state().can_pick_gifs() => {
            crate::picker::open_picker(app, Target::Composer, Tab::Gifs)
        }
        field::Event::Gifs => Task::none(),
        field::Event::Menu(at) => {
            let row = MenuRow::new;
            let mut rows = Vec::new();
            if writing(app.ctx(), which).selection().is_some() {
                rows.push(row(
                    MenuAct::Field(which, MenuEdit::Cut),
                    tr("Cut"),
                    Icon::Scissors,
                ));
                rows.push(row(
                    MenuAct::Field(which, MenuEdit::Copy),
                    tr("Copy"),
                    Icon::Copy,
                ));
            }
            rows.push(row(
                MenuAct::Field(which, MenuEdit::Paste),
                tr("Paste"),
                Icon::Paste,
            ));
            rows.push(row(
                MenuAct::Field(which, MenuEdit::SelectAll),
                tr("Select All"),
                Icon::TextSelect,
            ));
            // What plugins add to the composer's menu.
            #[cfg(feature = "plugins")]
            if which == Writing::Draft
                && let Some(room) = app.client.state().selected.clone()
            {
                rows.extend(crate::plugins_ui::rows_here(
                    app,
                    yapfast_core::plugins::ui::Target::Composer,
                    &room,
                ));
            }
            app.win.menu = Some(Menu::new(at, rows).width(crate::menus::FIELD_WIDTH));
            operation::focus(NOBODY)
        }
        // Up in an empty composer edits the last message of one's own: the
        // core's rule, which leaves Up to a command being written.
        field::Event::UpFromEmpty => {
            if which != Writing::Draft {
                return Task::none();
            }
            app.client.dispatch(Action::EditLast);
            crate::edit::take_edit(app)
        }
        field::Event::UpToMessages => crate::timeline::keys::step_into_messages(app),
        field::Event::Paste => paste(app, which),
        field::Event::Focus(focused) => {
            if which == Writing::Draft {
                app.composer.focused = focused;
            }
            if focused {
                crate::timeline::keys::leave_messages(app);
            }
            Task::none()
        }
        field::Event::Tab(back) => crate::commands::command_tab(app, back),
        field::Event::BackFromEmpty => {
            if crate::commands::close_command(app, true) {
                return app.sync();
            }
            Task::none()
        }
    }
}

/// Ctrl+V and the menu's Paste: in the channel's composer, the thread
/// beside's, a new forum post's message and the New Thread form's, files
/// copied in a file manager or a picture go with the message, and
/// otherwise the text is pasted; the edit's field takes text alone. The
/// clipboard is read for files even with the message full, so the core
/// says why they can't go; where files never go (the preview, a channel
/// not to write in), it's the text that is pasted.
fn paste(app: &App, which: Writing) -> Task<Message> {
    let state = app.client.state();
    let full =
        |staged: &[yapfast_core::chat::Staged]| staged.len() >= yapfast_core::chat::MAX_FILES;
    let files_go = match which {
        // A forum's files go with its post, as dropped ones do.
        Writing::Draft | Writing::NewPost => {
            state.can_attach()
                || state.can_write()
                    && !state.preview
                    && state.selected_room().is_some_and(|room| room.can_attach)
                    && full(state.staged())
        }
        Writing::Aside => {
            state.aside_can_attach()
                || state
                    .aside
                    .as_ref()
                    .is_some_and(|aside| state.can_write_in(&aside.room))
                    && !state.preview
                    && state.aside_room().is_some_and(|room| room.can_attach)
                    && full(state.aside_staged())
        }
        Writing::NewThread => {
            state.can_attach_first()
                || state.new_thread().is_some_and(|form| {
                    !form.starting
                        && !state.preview
                        && state
                            .rooms
                            .iter()
                            .any(|room| room.id == form.room && room.can_attach)
                        && full(&form.files)
                })
        }
        Writing::Edit => false,
    };
    if files_go && let Some(read) = crate::desktop::desktop().paste_reader() {
        return Task::perform(
            async move { tokio::task::spawn_blocking(read).await.ok().flatten() },
            move |files| {
                Message::Write(Event::Uploads(crate::uploads::Event::Clipboard(
                    which, files,
                )))
            },
        );
    }
    iced::clipboard::read().map(move |text| Message::Write(Event::Pasted(which, text)))
}

/// The + opens Discord's menu where threads or polls can start, and the
/// file dialog elsewhere. Without Attach Files the menu leaves Upload a
/// File out, as Discord's client does.
fn plus(app: &mut App) -> Task<Message> {
    let look = composer_look(app.ctx());
    if !look.plus {
        return crate::uploads::attach(app);
    }
    let mut rows = Vec::new();
    let state = app.client.state();
    if state.selected_room().is_some_and(|room| room.can_attach) {
        rows.push(MenuRow {
            disabled: !look.attach,
            subtitle: None,
            check: crate::controls::Check::None,
            ..MenuRow::new(MenuAct::Upload, tr("Upload a File"), Icon::File)
        });
    }
    if app.client.app.can_start_threads() {
        rows.push(MenuRow {
            disabled: false,
            subtitle: None,
            check: crate::controls::Check::None,
            ..MenuRow::new(MenuAct::NewThread, tr("Create Thread"), Icon::Thread)
        });
    }
    if app.client.app.can_create_polls() {
        rows.push(MenuRow {
            disabled: false,
            subtitle: None,
            check: crate::controls::Check::None,
            ..MenuRow::new(MenuAct::NewPoll, tr("Create Poll"), Icon::ChartBar)
        });
    }
    // What plugins add to the attach menu.
    #[cfg(feature = "plugins")]
    if let Some(room) = app.client.state().selected.clone() {
        rows.extend(crate::plugins_ui::rows_here(
            app,
            yapfast_core::plugins::ui::Target::Attach,
            &room,
        ));
    }
    let at = iced::Point::new(
        crate::conversation::chat_left(app)
            + app.theme.spacing().chat_padding.unwrap_or(GUTTER)
            + INSET,
        composer_top(app) - 8.0,
    );
    app.win.menu = Some(Menu::new(at, rows).anchor(crate::widgets::Anchor::Bottom));
    operation::focus(NOBODY)
}

/// Tells the core where the draft's caret is and what it selects, when that
/// changed, for a plugin's `composer.get_draft` with `detail`.
#[cfg(feature = "plugins")]
fn report_caret(app: &mut App) {
    let now = (app.composer.draft.caret(), app.composer.draft.span());
    if app.composer.caret_known == Some(now) {
        return;
    }
    app.composer.caret_known = Some(now);
    app.client.dispatch(Action::Plugin(
        yapfast_core::application::plugins::Action::Caret {
            caret: now.0,
            selection: now.1,
        },
    ));
}

/// Enter: the draft sent. The core empties the draft once the message is
/// sent; `sync` follows it.
fn send(app: &mut App) -> Task<Message> {
    if app.client.state().selected.is_none() {
        return Task::none();
    }
    if let Some(task) = crate::commands::command_enter(app) {
        return task;
    }
    let commanding = app.client.state().command_draft().is_some();
    if !commanding {
        app.client
            .dispatch(Action::SetDraft(app.composer.draft.text()));
    }
    // Sending goes to the newest message, as Discord does, so the sent
    // one shows; from a window of older messages, once the newest have
    // replaced it. A message the slowmode's wait holds back isn't sent,
    // so nothing moves.
    let mut to_end = Task::none();
    let state = app.client.state();
    let held = state
        .selected
        .as_ref()
        .is_some_and(|room| state.slowmode_wait(room, yapfast_core::clock::now_ms()) > 0);
    if state.can_send() && !held {
        if app.client.state().detached {
            app.timeline.latest_due = true;
        } else {
            to_end = crate::timeline::scroll::go_to_end(app);
        }
    }
    app.client.dispatch(Action::Send);
    app.cue(yapfast_core::themes::media::SoundSlot::Send);
    app.themes.particle_event(
        &app.theme.id,
        yapfast_core::themes::package::art::Trigger::MessageSent,
        None,
    );
    app.composer.suggest.clear(&mut app.client);
    Task::batch([to_end, app.sync()])
}

/// A field's menu chose Cut, Copy, Paste or Select All.
pub fn field_menu(app: &mut App, which: Writing, edit: MenuEdit) -> Task<Message> {
    app.win.menu = None;
    let focus = operation::focus(crate::thread::field_id(which));
    if edit == MenuEdit::Paste {
        return Task::batch([focus, paste(app, which)]);
    }
    let draft = writing(app.ctx(), which);
    let copied = draft.act(edit, None);
    if edit == MenuEdit::Cut {
        let (text, caret) = (draft.text(), draft.caret());
        edited(app, which, text, caret);
    }
    match copied {
        Some(copied) => Task::batch([focus, iced::clipboard::write(copied)]),
        None => focus,
    }
}

/// A field's text changed: the core's draft or edit follows, and so do the
/// suggestions. A draft changed tells the room this account is typing (the
/// core's).
pub fn edited(app: &mut App, which: Writing, text: String, caret: usize) {
    keep_text(app, which, text.clone());
    // The core may have kept something else: the field shows that.
    let kept = writing(app.ctx(), which).text();
    let caret = if kept == text {
        caret
    } else {
        writing(app.ctx(), which).caret()
    };
    crate::suggest::caret_moved(app, which, &kept, caret);
}

struct Preview {
    which: Writing,
    body: crate::markdown::Body,
    revealed: Vec<usize>,
}

pub(crate) const PREVIEW_ITEM: &str = "";

fn draft_preview(app: &App, which: Writing, revealed: Vec<usize>) -> Option<Preview> {
    let ctx = app.ctx();
    if which == Writing::Draft && ctx.state.command_draft().is_some() {
        return None;
    }
    let draft = writing(ctx, which).text();
    if draft.trim().is_empty() {
        return None;
    }
    // Laid out as the timeline lays out a sent message, by Discord's rules.
    let mut body = crate::markdown::parse(
        &draft,
        &[],
        crate::theme::rgb(app.theme.mention),
        PREVIEW_ITEM,
        |index| revealed.contains(&index),
    );
    crate::markdown::link_emoji(&mut body, &[], crate::picker::drawn);
    Some(Preview {
        which,
        body,
        revealed,
    })
}

impl Composer {
    fn preview_for(&self, which: Writing) -> Option<&Preview> {
        self.preview
            .as_ref()
            .filter(|preview| preview.which == which)
    }
}

pub(crate) fn close_preview(composer: &mut Composer, which: Writing) -> bool {
    if composer.preview_for(which).is_some() {
        composer.preview = None;
        return true;
    }
    false
}

pub(crate) fn update_preview(app: &mut App, which: Writing) {
    if app.composer.preview_for(which).is_some() {
        app.composer.preview = draft_preview(app, which, Vec::new());
    }
}

pub(crate) fn reveal_preview(app: &mut App, index: usize) {
    if let Some(mut preview) = app.composer.preview.take() {
        if preview.revealed.contains(&index) {
            app.composer.preview = Some(preview);
            return;
        }
        preview.revealed.push(index);
        app.composer.preview = draft_preview(app, preview.which, preview.revealed);
    }
}

pub(crate) fn preview_button(
    ctx: crate::ctx::Ctx<'_>,
    which: Writing,
    enabled: bool,
) -> Element<'static, Message> {
    let theme = ctx.look.theme;
    let shown = ctx.composer.preview_for(which).is_some();
    composer_button(
        ctx,
        if shown { Icon::EyeOff } else { Icon::Eye },
        if shown {
            tr("Hide preview")
        } else {
            tr("Preview formatting")
        },
        22,
        if shown { theme.text } else { theme.secondary },
        (enabled && !writing(ctx, which).is_empty())
            .then_some(Message::Write(Event::TogglePreview(which))),
    )
}

pub(crate) fn preview_view(ctx: crate::ctx::Ctx<'_>, which: Writing) -> Element<'_, Message> {
    let Some(preview) = ctx.composer.preview_for(which) else {
        return Space::new().into();
    };
    let theme = ctx.look.theme;
    let body = ctx.body_view(
        &preview.body,
        usize::MAX,
        crate::markdown::FIRST_PART,
        crate::markdown::Look {
            size: crate::message::text_size(ctx),
            line_height: crate::message::line_height(ctx),
            ink: theme.text,
        },
    );
    let content = container(
        crate::widgets::scroll_view(container(ctx.cover_message(body)).padding([4, 10]))
            .style(crate::style::scrollbar(theme)),
    )
    .max_height((ctx.look.window.height * 0.25).min(200.0));
    let panel = container(
        column![
            container(
                text(tr("Preview"))
                    .size(12)
                    .font(BOLD)
                    .color(theme.secondary)
            )
            .padding(Padding::ZERO.left(10)),
            content,
        ]
        .spacing(4),
    )
    .width(Length::Fill)
    .padding([8, 0])
    .style(move |_| crate::style::outlined(theme.sunken, theme.outline_field, 6.0));
    container(panel).padding([8, 10]).width(Length::Fill).into()
}

/// The core's draft or edit takes a field's text.
fn keep_text(app: &mut App, which: Writing, text: String) {
    match which {
        Writing::Edit => app.client.dispatch(Action::SetEditText(text)),
        Writing::Draft if app.client.state().selected.is_some() => {
            app.client.dispatch(Action::SetDraft(text.clone()));
            app.composer.draft_known = app.client.state().draft().to_owned();
            // The core took the text as something else, as a command's
            // name and a space picks it: the field shows what it kept.
            if app.composer.draft_known != text {
                app.composer.draft.reset(&app.composer.draft_known);
            }
        }
        Writing::Draft => {}
        Writing::Aside => {
            app.client.dispatch(Action::SetAsideDraft(text));
            app.drafts.aside_known = app.client.state().aside_draft().to_owned();
        }
        Writing::NewThread => {
            app.client.dispatch(Action::WriteNewThread {
                name: None,
                body: Some(text.clone()),
            });
            app.drafts.first_known = text;
        }
        Writing::NewPost => crate::forum::forum_body(app, text),
    }
    update_preview(app, which);
}

/// Puts `text` in a field with the caret at `caret`, and in the core's
/// draft or edit with it.
pub fn replace_text(app: &mut App, which: Writing, text: String, caret: usize) {
    writing(app.ctx(), which).replace(&text, caret);
    keep_text(app, which, text);
}

/// An emoji's text goes in at the field's caret.
pub fn insert(app: &mut App, which: Writing, inserted: &str) {
    let draft = writing(app.ctx(), which);
    let text = draft.text();
    let at = draft.caret().min(text.len());
    let text = format!("{}{inserted}{}", &text[..at], &text[at..]);
    let caret = at + inserted.len();
    replace_text(app, which, text.clone(), caret);
    crate::suggest::caret_moved(app, which, &text, caret);
}

/// A composer button, kept [`BUTTON_INSET`] off the box's foot, so it stays
/// on the last line as the field grows.
fn lift<'a>(button: Element<'a, Message>) -> Element<'a, Message> {
    container(button)
        .padding(Padding::ZERO.bottom(BUTTON_INSET))
        .into()
}

/// What the composer shows for the open room.
pub fn composer_look(ctx: crate::ctx::Ctx<'_>) -> Look {
    let state = ctx.state;
    let room = state.selected_room();
    let discord = room.is_some_and(|room| room.network == Network::Discord);
    let enabled = state.room_ready
        && !state.busy
        && state.shows_text()
        && room.is_some_and(|room| {
            if discord {
                state.writable(room)
            } else {
                state.preview || room.encrypted
            }
        });
    let timed_out = room
        .and_then(|room| room.timed_out_until)
        .filter(|_| discord)
        .map(|until| {
            i18n::fill(
                tr("You're timed out in this server until {}."),
                &[&crate::place_menus::until(
                    until / 1000,
                    ctx.layout.prefs.twelve_hour(),
                )],
            )
        });
    let request = room.filter(|room| room.request).map(|room| {
        if room.category == yapfast_core::discord::SPAM {
            i18n::fill(tr("Discord thinks {} may be spam"), &[&room.name])
        } else {
            i18n::fill(tr("{} wants to message you"), &[&room.name])
        }
    });
    let locked = timed_out.is_none()
        && !state.preview
        && discord
        && room.is_some_and(|room| !room.request && (room.read_only || room.locked));
    // Why this account can't send, or nothing. The Matrix device's
    // verification and a room's encryption say nothing of a Discord
    // channel.
    let hint = if room.is_none() {
        tr("Choose a DM or server channel to write a message.")
    } else if state.preview || request.is_some() || locked {
        ""
    } else if let Some(timed_out) = &timed_out {
        timed_out.as_str()
    } else if discord && !state.discord_online && state.discord_stopped.is_none() {
        tr("Discord is disconnected. Yapfast is reconnecting.")
    } else if discord {
        ""
    } else if !state.trusted {
        tr("Sending is locked until this device is verified.")
    } else if room.is_some_and(|room| !room.encrypted) {
        tr("Unencrypted room. Reading only in this build.")
    } else {
        ""
    };
    let hint = hint.to_owned();
    Look {
        enabled,
        locked,
        encrypted: room.is_some_and(|room| room.encrypted),
        hint,
        request,
        attach: state.can_attach(),
        plus: ctx.app.can_start_threads() || ctx.app.can_create_polls(),
    }
}

/// An icon button in `tint`, greyed without a message.
pub fn composer_button(
    ctx: crate::ctx::Ctx<'_>,
    icon: Icon,
    label: &'static str,
    glyph: u32,
    tint: iced::Color,
    message: Option<Message>,
) -> Element<'static, Message> {
    composer_face(ctx.look, icon, label, glyph, tint, message)
}

/// [`composer_button`] for any message: 32 px, `glyph` px of `icon` in
/// `tint` (faded without a message), the overlay's wash under the pointer,
/// `label` in its tooltip. A plugin's buttons beside the composer are drawn
/// with it.
pub fn composer_face<'a, M: Clone + 'a>(
    look: crate::look::Look<'_>,
    icon: Icon,
    label: impl text::IntoFragment<'a>,
    glyph: u32,
    tint: iced::Color,
    message: Option<M>,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let tint = if enabled { tint } else { faded(tint, 0.45) };
    let face = look.glyph(icon, glyph, tint).boxed(32);
    let face = button(face)
        .padding(0)
        .width(32)
        .height(32)
        .on_press_maybe(message)
        .style(|_, _| button::Style::default());
    let face = if enabled {
        composer_feedback(face, look.theme, look.theme.wash(0.1))
    } else {
        face.into()
    };
    crate::widgets::motion::hint(
        face,
        controls::tip(look.theme, label),
        tooltip::Position::Top,
        look.theme.reduced_motion,
    )
}

fn composer_feedback<'a, M: 'a>(
    face: impl Into<Element<'a, M>>,
    theme: &yapfast_iced_kit::theme::Theme,
    ink: iced::Color,
) -> Element<'a, M> {
    crate::widgets::motion::washed(face, theme.motion(), ink, 6.0)
}

/// The glyph size of the composer's own buttons (GIF, sticker, emoji).
pub const COMPOSER_GLYPH: u32 = 22;

/// The composer in two: the typing strip, and the rest under it (the
/// bars, the box and the foot), each in the composer's gutters. A theme's
/// composer ground lies under the rest alone, so the strip, as Discord's,
/// has no ground of its own.
pub fn parts<'a>(ctx: crate::ctx::Ctx<'a>) -> (Element<'a, Message>, Element<'a, Message>) {
    let look = composer_look(ctx);
    // The strip over it all, as Discord's: who else is typing, or why
    // this account can't send, and the slowmode's note.
    let hint = (!look.hint.is_empty()).then(|| {
        let ink = ctx.look.theme.secondary;
        let mut line = row![].spacing(6).align_y(Alignment::Center);
        if look.encrypted {
            line = line.push(ctx.look.glyph(Icon::Lock, 12, ink));
        }
        line = line.push(
            text(look.hint.clone())
                .size(crate::typing::SIZE)
                .font(MEDIUM)
                .color(ink)
                .wrapping(text::Wrapping::None),
        );
        container(line)
            .padding(Padding::ZERO.left(crate::typing::EDGE))
            .width(Length::Fill)
            .clip(true)
            .into()
    });
    let gutter = ctx.look.theme.spacing().chat_padding.unwrap_or(GUTTER);
    // A list of suggestions over the composer covers who's typing, as
    // Discord's does: the strip keeps its room without the typing line, so
    // it never shows cut in the gap under the list. Why this account can't
    // send still shows.
    let strip = if crate::suggest::shown(ctx, Writing::Draft) {
        match hint {
            Some(hint) => crate::typing::strip(ctx, Some(hint)),
            None => Space::new()
                .width(Length::Fill)
                .height(crate::typing::STRIP)
                .into(),
        }
    } else {
        crate::typing::strip(ctx, hint)
    };
    let strip = container(strip)
        .padding(Padding::ZERO.left(gutter).right(gutter))
        .into();
    let mut compose = column![];
    if let Some(title) = &look.request {
        compose = compose.push(request_bar(ctx, title));
    } else {
        if let Some(reply) = reply_bar_info(ctx.state.compose()) {
            let height = if ctx.composer.reply_start.is_some() {
                ctx.composer.reply_height
            } else {
                BAR
            };
            compose = compose.push(container(reply_bar(ctx, reply)).height(height).clip(true));
        } else if ctx.composer.reply_height > 0.0 {
            compose = compose.push(Space::new().height(ctx.composer.reply_height));
        }
        compose = compose.push(if look.locked {
            locked_bar(ctx)
        } else {
            composer_box(ctx, &look)
        });
    }
    let rest = container(compose.push(Space::new().height(gutter)))
        .padding(Padding::ZERO.left(gutter).right(gutter))
        .into();
    (strip, rest)
}

/// [`composer_button`] on a theme's key for `slot` (Bubblegum's candy
/// keys), when the theme draws one: the key lies under the glyph, rises a
/// pixel under the pointer and goes down while pressed, its pressed
/// picture shown and the glyph moved down its travel. Without a key it's
/// the plain button.
fn keyed_button(
    ctx: crate::ctx::Ctx<'_>,
    slot: KeySlot,
    icon: Icon,
    label: &'static str,
    glyph: u32,
    tint: iced::Color,
    message: Option<Message>,
) -> Element<'static, Message> {
    let Some(key) = ctx.themes.composer_key(&ctx.look.theme.id, slot).cloned() else {
        return composer_button(ctx, icon, label, glyph, tint, message);
    };
    let tint = if message.is_some() {
        tint
    } else {
        faded(tint, 0.45)
    };
    let face = ctx.look.glyph(icon, glyph, tint).boxed(32);
    // The key is the button's face: no hover wash over the candy.
    let face = button(face)
        .padding(0)
        .width(32)
        .height(32)
        .on_press_maybe(message)
        .style(|_, _| button::Style::default());
    let hover = if ctx.look.theme.motion().hover == yapfast_iced_kit::theme::Hover::None {
        0.0
    } else {
        -1.0
    };
    let face = crate::widgets::Wrap::new(face, KeyCap { key, hover });
    tooltip(
        face,
        controls::tip(ctx.look.theme, label),
        tooltip::Position::Top,
    )
    .gap(6)
    .into()
}

/// Draws a [`ComposerKey`] under a button and moves both with the pointer.
struct KeyCap {
    key: ComposerKey,
    /// Logical pixels the key and glyph move under the pointer (up is
    /// negative).
    hover: f32,
}

#[derive(Default)]
struct KeyState {
    pointed: bool,
    pressed: bool,
}

impl crate::widgets::Hooks<Message> for KeyCap {
    type State = KeyState;

    fn draw_viewport(&self, child: iced::Rectangle, viewport: iced::Rectangle) -> iced::Rectangle {
        // The key, centred on the button and as big as it's drawn, and
        // the few pixels it and the glyph move either way.
        let size = self.key.size;
        let over = ((size.width.max(size.height) - child.width.min(child.height)) / 2.0).max(0.0);
        child
            .expand(over + MAX_KEY_TRAVEL + 2.0)
            .intersection(&viewport)
            .unwrap_or(viewport)
    }

    fn update(
        &mut self,
        state: &mut KeyState,
        event: &iced::Event,
        at: crate::widgets::At,
        shell: &mut iced::advanced::Shell<'_, Message>,
        child: &mut crate::widgets::Inner<'_, '_, Message>,
    ) {
        child.update(shell);
        let iced::Event::Mouse(event) = event else {
            return;
        };
        let pointed = at.cursor.is_over(at.child);
        let pressed = match event {
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left) => pointed,
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)
            | iced::mouse::Event::CursorLeft => false,
            _ => state.pressed && pointed,
        };
        if (pointed, pressed) != (state.pointed, state.pressed) {
            state.pointed = pointed;
            state.pressed = pressed;
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        state: &KeyState,
        renderer: &mut crate::widgets::Renderer,
        at: crate::widgets::At,
        child: &mut dyn FnMut(&mut crate::widgets::Renderer),
    ) {
        use iced::advanced::{Renderer as _, image::Renderer as _};
        let lifted = if state.pointed { self.hover } else { 0.0 };
        let (picture, key_offset, glyph_offset) = match (&self.key.down, state.pressed) {
            (Some(down), true) => (down, 0.0, self.key.travel),
            (None, true) => (&self.key.up, self.key.travel, self.key.travel),
            (_, false) => (&self.key.up, lifted, lifted),
        };
        let centre = at.child.center();
        let size = self.key.size;
        renderer.draw_image(
            iced::advanced::image::Image {
                handle: picture.clone(),
                filter_method: iced::advanced::image::FilterMethod::Linear,
                rotation: iced::Radians(0.0),
                border_radius: Default::default(),
                opacity: 1.0,
                snap: false,
            },
            iced::Rectangle::new(
                iced::Point::new(
                    centre.x - size.width / 2.0,
                    centre.y - size.height / 2.0 + key_offset,
                ),
                size,
            ),
            at.viewport,
        );
        if glyph_offset == 0.0 {
            child(renderer);
        } else {
            renderer.with_transformation(iced::Transformation::translate(0.0, glyph_offset), child);
        }
    }
}

/// The composer's own buttons a plugin may hide (`composer.plus`,
/// `composer.gif`, `composer.sticker`, `composer.emoji`).
#[derive(Clone, Copy)]
enum Hidden {
    Plus,
    Gif,
    Sticker,
    Emoji,
}

/// Whether a plugin hides one of the composer's own buttons.
fn hides(ctx: crate::ctx::Ctx<'_>, which: Hidden) -> bool {
    #[cfg(feature = "plugins")]
    {
        use yapfast_core::plugins::ui::Part;
        let part = match which {
            Hidden::Plus => Part::ComposerPlus,
            Hidden::Gif => Part::ComposerGif,
            Hidden::Sticker => Part::ComposerSticker,
            Hidden::Emoji => Part::ComposerEmoji,
        };
        crate::plugins_ui::hides(ctx.plugins_ui, part)
    }
    #[cfg(not(feature = "plugins"))]
    {
        let _ = (ctx, which);
        false
    }
}

/// The box with the field and its buttons, and the suggestions over it.
fn composer_box<'a>(ctx: crate::ctx::Ctx<'a>, look: &Look) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let header = ctx.header;
    let replying = ctx.state.compose().is_some();
    // Discord's words: `Message @sam` in a DM, `Message #general` in a
    // channel, and a group's or thread's own name as it is.
    let name = &header.name;
    let placeholder = if replying {
        tr("Write a reply").to_owned()
    } else if header.direct && ctx.privacy.covers(crate::privacy::Detail::DisplayNames) {
        // Streamer mode keeps who a DM is with out of the field too.
        tr("Message").to_owned()
    } else {
        match (header.direct, header.one_to_one, header.thread) {
            (true, true, _) => i18n::fill(tr("Message @{}"), &[&name]),
            (false, _, false) => i18n::fill(tr("Message #{}"), &[&name]),
            _ => i18n::fill(tr("Message {}"), &[&name]),
        }
    };
    let placeholder = if replying {
        placeholder
    } else {
        ctx.themes.label(
            &theme.id,
            yapfast_core::themes::chrome::Label::Composer,
            placeholder,
            &[("channel", name.as_str())],
        )
    };
    let commanding = ctx.state.command_draft().is_some();
    let placeholder = crate::commands::command_placeholder(ctx).unwrap_or(placeholder);
    let field = Field::new(
        &ctx.composer.draft,
        Id::new(COMPOSER),
        placeholder,
        |event| Message::Write(Event::Field(Writing::Draft, event)),
        field::Colors {
            ground: iced::Color::TRANSPARENT,
            text: theme.text,
            placeholder: theme.token_colour("placeholder", theme.placeholder),
            selection: theme.token_colour("selection", theme.selection),
        },
    )
    .padding(Padding {
        // Under the pills, 10 px from them.
        top: if commanding { 10.0 } else { PAD },
        right: 6.0,
        bottom: PAD,
        left: 6.0,
    })
    .enabled(look.enabled)
    .message_height(ctx.look.window.height, crate::style::scrollbar(theme))
    .font(theme.font("body", crate::fonts::REGULAR))
    .pastes()
    .focus_messages()
    .tabs(commanding)
    .empty_edges(!commanding)
    .suggesting(crate::suggest::suggesting(ctx, Writing::Draft));
    // Always in a column after the same kind of widget, so the field
    // keeps its state (the keys) as the pills come and go.
    let pills = crate::commands::command_pills(ctx);
    let field = column![pills, field];
    // A tab's button is lit while its tab shows, the emoji's also while
    // the emoji picker alone is open over the composer.
    let shown = ctx
        .picker
        .filter(|picker| picker.target == Target::Composer)
        .map(|picker| picker.tab);
    let tint = |tab: Tab| {
        if shown == Some(tab) {
            theme.text
        } else {
            theme.secondary
        }
    };
    // A plugin may hide the composer's own buttons (`composer.plus`,
    // `composer.gif`, `composer.sticker`, `composer.emoji`); the field and
    // Send stay.
    let hidden = |which: Hidden| hides(ctx, which);
    let plus = (!hidden(Hidden::Plus)).then(|| {
        keyed_button(
            ctx,
            KeySlot::Plus,
            Icon::Add,
            if look.plus {
                tr("More options")
            } else {
                tr("Attach files")
            },
            27,
            theme.secondary,
            (look.attach || look.plus).then_some(Message::Write(Event::Plus)),
        )
    });
    let opens = |tab: Tab| {
        look.enabled
            .then_some(Message::OpenPicker(Target::Composer, tab))
    };
    // As Discord's: the GIFs, the stickers, then the emoji, in one
    // picker, in a Discord room.
    let mut buttons = row![].spacing(6).align_y(Alignment::End);
    // The formatting preview leads the row, the voice message after it.
    if !commanding {
        buttons = buttons.push(lift(preview_button(ctx, Writing::Draft, look.enabled)));
    }
    let can_voice = look.enabled && ctx.app.can_record_voice_messages();
    if can_voice {
        buttons = buttons.push(lift(
            ctx.look
                .icon_button(
                    Icon::Mic,
                    tr("Record voice message"),
                    Some(Message::Write(Event::StartVoiceRecording)),
                )
                .size(32.0, 22)
                .into(),
        ));
    }
    let state = ctx.state;
    // A theme can draw a key under each button (Bubblegum's candy keys);
    // the preview, which has no GIFs or stickers, still shows a button
    // with a key of its own, greyed, so no key is left without its glyph.
    let keyed = |slot: KeySlot| state.preview && ctx.themes.composer_key(&theme.id, slot).is_some();
    if (state.can_pick_gifs() || keyed(KeySlot::Gif)) && !hidden(Hidden::Gif) {
        buttons = buttons.push(lift(keyed_button(
            ctx,
            KeySlot::Gif,
            Icon::Gif,
            tr("Open GIF picker"),
            COMPOSER_GLYPH,
            tint(Tab::Gifs),
            opens(Tab::Gifs).filter(|_| state.can_pick_gifs()),
        )));
    }
    if (state.can_pick_stickers() || keyed(KeySlot::Sticker)) && !hidden(Hidden::Sticker) {
        buttons = buttons.push(lift(keyed_button(
            ctx,
            KeySlot::Sticker,
            Icon::Sticker,
            tr("Open sticker picker"),
            COMPOSER_GLYPH,
            tint(Tab::Stickers),
            opens(Tab::Stickers).filter(|_| state.can_pick_stickers()),
        )));
    }
    // A plugin's buttons sit with Yapfast's own, before the emoji's. They
    // answer about the open room, as the composer's `composer.*` calls do.
    #[cfg(feature = "plugins")]
    {
        let subject = ctx
            .state
            .selected_room()
            .map_or("", |room| room.id.as_str());
        if let Some(plugins) = crate::plugin_slots::composer_buttons(ctx, subject) {
            buttons = buttons.push(lift(plugins));
        }
    }
    if !hidden(Hidden::Emoji) {
        buttons = buttons.push(lift(keyed_button(
            ctx,
            KeySlot::Emoji,
            Icon::Smile,
            tr("Add an emoji"),
            COMPOSER_GLYPH,
            tint(Tab::Emoji),
            opens(Tab::Emoji),
        )));
    }
    let recording = state
        .voice_recording
        .as_ref()
        .filter(|rec| state.selected.as_deref() == Some(rec.room.as_str()));
    // A theme's prompt before the words, such as `$`.
    let prompt = ctx
        .themes
        .chrome(&theme.id)
        .and_then(|chrome| chrome.prompt.as_deref())
        .filter(|prompt| !prompt.is_empty())
        .map(|prompt| {
            container(
                text(prompt.to_owned())
                    .font(crate::theme_chrome::mono(ctx))
                    .size(theme.type_size("body", 15.0))
                    .color(theme.muted),
            )
            .padding(Padding::ZERO.bottom(12))
        });
    let line: Element<'a, Message> = if let Some(rec) = recording {
        let secs = rec.duration_ms / 1000;
        let clock = format!("{}:{:02}", secs / 60, secs % 60);
        let mut bars = row![].spacing(2).align_y(Alignment::Center);
        for &level in &rec.levels {
            let h = 4.0 + (f32::from(level) / 255.0) * 18.0;
            bars = bars.push(
                container(Space::new().width(3).height(h))
                    .style(move |_| crate::style::rounded(theme.accent, 1.5)),
            );
        }
        let status: Element<'a, Message> = if rec.sending {
            text("Sending voice message...")
                .size(14)
                .color(theme.muted)
                .into()
        } else {
            row![
                container(Space::new().width(10).height(10))
                    .style(move |_| crate::style::rounded(theme.danger, 5)),
                text(clock)
                    .size(14)
                    .font(crate::fonts::SEMIBOLD)
                    .color(theme.text),
                container(bars)
                    .width(Length::Fill)
                    .height(24)
                    .align_y(Alignment::Center)
                    .clip(true),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
        };
        row![
            ctx.look
                .icon_button(
                    Icon::Trash,
                    "Cancel recording",
                    (!rec.sending).then_some(Message::Write(Event::CancelVoiceRecording)),
                )
                .size(32.0, 20),
            container(status).width(Length::Fill),
            controls::action(
                theme,
                if rec.sending {
                    tr("Sending...")
                } else {
                    tr("Send")
                },
                controls::Kind::Primary,
                (!rec.sending).then_some(Message::Write(Event::SendVoiceRecording)),
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .padding([6, 10])
        .into()
    } else {
        let mut line = row![];
        if let Some(plus) = plus {
            line = line.push(lift(plus));
        }
        if let Some(prompt) = prompt {
            line = line.push(prompt);
        }
        line.push(field)
            .push(buttons)
            .spacing(6)
            .align_y(Alignment::End)
            .padding(Padding::ZERO.left(INSET).right(8))
            .into()
    };
    let ground = if look.enabled {
        theme.token_colour("composer", theme.composer)
    } else {
        theme.field
    };
    // Discord's outline: faint, and a notch lighter with the keys.
    let edge = if ctx.composer.focused {
        theme.token_colour("composer-focus", faded(theme.muted, 0.55))
    } else {
        theme.outline_field
    };
    let surface_radius = theme.surface_radius("composer", 10.0);
    let radius = if replying {
        corners([0.0, 0.0, surface_radius, surface_radius])
    } else {
        surface_radius.into()
    };
    let mut border = theme.surface_border("composer", 10.0, 1.0, edge);
    border.radius = radius;
    let outline_fallback = border;
    let animate_focus = !theme.packaged() && !ctx.layout.reduced_motion();
    if animate_focus {
        border.width = 0.0;
    }
    if theme.outline("composer").is_some() {
        border.width = 0.0;
    }
    let shadow = theme.surface_shadow("composer", iced::Shadow::default());
    let mut inside = column![preview_view(ctx, Writing::Draft)];
    if let Some(tray) = crate::uploads::tray(ctx) {
        inside = inside.push(tray);
    }
    // A theme's composer art lies over the field's ground, under its
    // words and buttons, as in Slint; a glass composer's field is the
    // glass (the blur under the theme's ground) rather than a solid ground.
    let surface = yapfast_core::themes::package::art::ArtSurface::Composer;
    let art = crate::theme_art::art_layers(ctx, surface, surface_radius);
    let glass = crate::theme_art::glass_under(ctx, surface, surface_radius);
    let solid = glass.is_none();
    let frame: Element<'a, Message> = if art.is_some() || glass.is_some() {
        let mut stack = iced::widget::Stack::with_children([container(inside.push(line))
            .width(Length::Fill)
            .into()]);
        if let Some(art) = art {
            stack = stack.push_under(art);
        }
        if let Some(glass) = glass {
            stack = stack.push_under(glass);
        }
        stack
            .push_under(
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: solid.then(|| ground.into()),
                        border,
                        shadow,
                        ..Default::default()
                    }),
            )
            .into()
    } else {
        container(inside.push(line))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(ground.into()),
                border,
                shadow,
                ..Default::default()
            })
            .into()
    };
    let frame = crate::theme_art::outlined(
        frame,
        ctx,
        yapfast_core::themes::layout::BorderPlace::Composer,
        "composer",
        10.0,
        outline_fallback.width,
        outline_fallback.color,
    );
    let frame = if animate_focus {
        let idle = theme.outline_field;
        let active = theme.token_colour("composer-focus", faded(theme.muted, 0.55));
        crate::widgets::motion::transition(
            frame,
            f32::from(ctx.composer.focused),
            theme.motion().hover_duration(ctx.composer.focused),
            theme.motion().curve,
            move |amount, renderer, at, draw| {
                use iced::advanced::Renderer as _;
                draw(renderer);
                renderer.fill_quad(
                    iced::advanced::renderer::Quad {
                        bounds: at.bounds,
                        border: iced::Border {
                            color: crate::theme::mix(active, idle, amount),
                            ..outline_fallback
                        },
                        ..Default::default()
                    },
                    iced::Color::TRANSPARENT,
                );
            },
        )
    } else {
        frame
    };
    Popover::new(
        frame,
        crate::suggest::suggestions_view(ctx, Writing::Draft),
        Side::Above,
    )
    .into()
}

/// The bar over the field while replying: who to, the mention's toggle,
/// and the cancel.
fn reply_bar<'a>(ctx: crate::ctx::Ctx<'a>, reply: ReplyBar<'a>) -> Element<'a, Message> {
    reply_bar_for(
        ctx,
        reply,
        Message::Write(Event::TogglePing),
        Message::Write(Event::CancelReply),
    )
}

/// A reply's bar over a composer: who to, the mention's toggle
/// (`toggle`) and the cancel (`cancel`).
pub fn reply_bar_for<'a>(
    ctx: crate::ctx::Ctx<'a>,
    reply: ReplyBar<'a>,
    toggle: Message,
    cancel: Message,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let ground = theme.sidebar;
    let ink = if reply.ping {
        theme.accent
    } else {
        theme.muted
    };
    let toggle = button(
        text(if reply.ping { tr("@ On") } else { tr("@ Off") })
            .size(13)
            .font(BOLD)
            .color(ink)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .padding([0, 8])
    .height(28)
    .on_press(toggle)
    .style(|_, _| button::Style::default());
    let toggle = composer_feedback(toggle, theme, theme.hover);
    let toggle = tooltip(
        container(toggle).height(28).align_y(Alignment::Center),
        controls::tip(theme, tr("Mention the person you reply to")),
        tooltip::Position::Top,
    )
    .gap(6);
    let icon = if reply.has_image {
        Icon::Image
    } else {
        Icon::Reply
    };
    // The translation's text up to where the first line goes, so it reads in
    // the language's own order. Without a line to show, the colon goes too.
    let prefix = i18n::fill(tr("Replying to {0}: {1}"), &[&reply.author, &""]);
    let prefix = if reply.body.is_empty() {
        prefix.trim_end_matches([':', ' ', '\u{a0}']).to_owned()
    } else {
        prefix
    };
    let look = crate::markdown::Look {
        size: theme.type_size("small", 14.0),
        line_height: 20.0,
        ink: theme.secondary,
    };
    let line =
        |prefix: &str| ctx.inline_emoji_line(&[prefix], reply.body, reply.emoji, look, 16, false);
    // Keep the normal single line unless the author and quote need
    // separate covers. Each can have its own level and peek setting.
    let preview = if ctx.privacy.on {
        let label = |words: &str| {
            text(words.to_owned())
                .size(look.size)
                .color(look.ink)
                .wrapping(text::Wrapping::None)
        };
        // Split the translated sentence around the author so each part
        // keeps the language's own wording.
        let template = i18n::fill(tr("Replying to {0}: {1}"), &[&"\u{1}", &"\u{2}"]);
        let (before, rest) = template.split_once('\u{1}').unwrap_or((&template, ""));
        let between = rest
            .split_once('\u{2}')
            .map_or(rest, |(between, _)| between);
        let between = if reply.body.is_empty() {
            between.trim_end_matches([':', ' ', '\u{a0}'])
        } else {
            between
        };
        row![
            label(before),
            ctx.cover(crate::privacy::Detail::DisplayNames, label(reply.author)),
            ctx.cover_preview(reply.body, line(between)),
        ]
        .align_y(Alignment::Center)
        .into()
    } else {
        line(&prefix)
    };
    container(
        row![
            ctx.look.glyph(icon, 16, theme.muted),
            container(preview).width(Length::Fill).clip(true),
            toggle,
            ctx.look
                .icon_button(Icon::X, tr("Cancel reply"), cancel)
                .size(28.0, 16),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(Padding::ZERO.left(14).right(4))
    .height(BAR)
    .clip(true)
    .align_y(Alignment::Center)
    .style(move |_| rounded(ground, corners([10.0, 10.0, 0.0, 0.0])))
    .into()
}

/// Discord's bar in place of the composer where this account may not
/// write.
fn locked_bar<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let (ground, edge) = (theme.field, theme.outline_field);
    container(
        text(tr(
            "You do not have permission to send messages in this channel.",
        ))
        .size(16)
        .color(theme.muted)
        .wrapping(text::Wrapping::None),
    )
    .padding(Padding::ZERO.left(16).right(16))
    .width(Length::Fill)
    .height(HEIGHT)
    .clip(true)
    .align_y(Alignment::Center)
    .style(move |_| crate::style::outlined(ground, edge, 10.0))
    .into()
}

/// A message request's answer.
fn request_bar<'a>(ctx: crate::ctx::Ctx<'a>, title: &str) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let ground = theme.field;
    let words = column![
        text(title.to_owned())
            .size(15)
            .font(BOLD)
            .color(theme.text)
            .wrapping(text::Wrapping::None),
        text(tr(
            "Accept to reply. Ignoring removes it without telling them."
        ))
        .size(14)
        .color(theme.secondary)
        .wrapping(text::Wrapping::None),
    ]
    .spacing(2)
    .width(Length::Fill)
    .clip(true);
    container(
        row![
            words,
            controls::action(
                theme,
                tr("Ignore"),
                controls::Kind::Plain,
                Some(Message::Write(Event::Answer(false)))
            ),
            controls::action(
                theme,
                tr("Accept"),
                controls::Kind::Primary,
                Some(Message::Write(Event::Answer(true)))
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding(Padding {
        top: 12.0,
        right: 12.0,
        bottom: 12.0,
        left: 16.0,
    })
    .width(Length::Fill)
    .style(move |_| rounded(ground, 10))
    .into()
}

/// The draft's or the edit's text field.
pub fn writing<'a>(ctx: crate::ctx::Ctx<'a>, which: Writing) -> &'a field::Draft {
    match which {
        Writing::Draft => &ctx.composer.draft,
        Writing::Edit => &ctx.composer.edit,
        Writing::Aside => &ctx.drafts.aside,
        Writing::NewThread => &ctx.drafts.first,
        Writing::NewPost => &ctx.forum_post.body,
    }
}
