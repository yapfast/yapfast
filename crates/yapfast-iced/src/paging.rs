//! Page Up and Page Down, Shift+Page Up and Escape's last step, as
//! Discord's binds are: wherever the keys are, a field's too, Page Up and
//! Down scroll the list opened last by 0.9 of its height (the settings'
//! page, the inbox's tab, the search's results, the thread beside the
//! channel, else the channel's messages); Shift+Page Up jumps to the
//! channel's oldest unread message; and an Escape (or Shift+Page Down,
//! the same bind) with nothing left to close brings the channel to its
//! newest messages and marks it and the thread beside it read, or closes
//! that thread, or the voice channel's chat, as Discord's does.

use iced::{
    Rectangle, Task, Vector,
    advanced::widget::{Id, Operation, operation::Scrollable},
    keyboard::{Key, Modifiers, key::Named},
    widget::scrollable::AbsoluteOffset,
};
use yapfast_core::application::{Action, MenuChoice};

use crate::{
    app::{App, Message, layers::Layer},
    timeline,
};

/// How much of a list's height a page is: Discord's `scrollPageUp`.
pub const PAGE: f32 = 0.9;

/// Page Up or Page Down, alone or with Shift, for what takes it; none for
/// other keys, and for a layer that takes the keys and has no list.
pub fn key(app: &mut App, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
    let up = match key {
        Key::Named(Named::PageUp) => true,
        Key::Named(Named::PageDown) => false,
        _ => return None,
    };
    if modifiers == Modifiers::SHIFT && up {
        return Some(jump_to_unread(app));
    }
    if !modifiers.is_empty() {
        return None;
    }
    if let Some(layer) = app.layers().find(|layer| layer.takes_keys()) {
        return (layer == Layer::Settings).then(|| page(crate::settings::PAGE, up, false));
    }
    // A voice message's volume open turns by a page.
    if app.playback.voice_volume.is_some() {
        return None;
    }
    if app.keyed.is_some() {
        return timeline::keys::browse_key(app, key, modifiers);
    }
    if let Some(list) = crate::window_bar::inbox_list(app) {
        return Some(page(list, up, false));
    }
    if crate::search::search_shown(app) {
        return Some(page(crate::search::RESULTS, up, false));
    }
    if thread_shown(app) {
        return Some(page(crate::thread::LIST, up, true));
    }
    if app.client.state().selected.is_some() && !app.timeline.messages.is_empty() {
        return Some(timeline::scroll::page(app, up));
    }
    None
}

/// Home and End in the conversation, after the focused controls have had
/// their keys. Home goes to the top of the loaded history.
pub fn chat_edge(app: &mut App, key: Option<Named>, modifiers: Modifiers) -> Option<Task<Message>> {
    if !modifiers.is_empty()
        || app.client.state().selected.is_none()
        || app.timeline.messages.is_empty()
    {
        return None;
    }
    match key {
        Some(Named::Home) => {
            let top = (app.timeline.total_height() - app.timeline.height).max(0.0);
            Some(timeline::scroll::move_to(app, top))
        }
        Some(Named::End) if app.client.state().detached => {
            Some(timeline::update(app, timeline::Event::JumpPresent))
        }
        Some(Named::End) => Some(timeline::scroll::go_to_end(app)),
        _ => None,
    }
}

/// The thread's messages beside the channel, not the New Thread form.
fn thread_shown(app: &App) -> bool {
    crate::thread::aside_shown(app)
        && app.aside.is_some()
        && app.client.state().new_thread().is_none()
}

/// Shift+Page Up: the channel's oldest unread message, as the unread
/// banner's jump; nothing while a dialog has the keys.
fn jump_to_unread(app: &mut App) -> Task<Message> {
    if app.keys_held() || app.client.state().first_unread.is_none() {
        return Task::none();
    }
    timeline::update(app, timeline::Event::JumpUnread)
}

/// Escape with nothing left to close (Discord's Mark Channel Read, which
/// Shift+Page Down is too): a window of older messages goes back to the
/// newest, and the channel and the thread beside it are marked read.
/// When neither needed it, the thread beside closes; else the voice
/// channel's chat closes if it's open at its newest, or the messages go
/// to their newest.
pub fn settle(app: &mut App) -> Task<Message> {
    let state = app.client.state();
    let Some(room) = state.selected.clone() else {
        return Task::none();
    };
    let detached = state.detached;
    let unread = |id: &str| state.menu_choices(id).contains(&MenuChoice::MarkRead);
    let room_unread = unread(&room);
    let thread = thread_shown(app)
        .then(|| app.aside.as_ref().map(|aside| aside.room.clone()))
        .flatten();
    let thread_unread = thread.as_deref().is_some_and(unread);
    let mut tasks = Vec::new();
    if detached {
        tasks.push(timeline::update(app, timeline::Event::JumpPresent));
    }
    if room_unread {
        app.client.dispatch(Action::MarkRead(room));
    }
    if let Some(thread) = thread.clone().filter(|_| thread_unread) {
        app.client.dispatch(Action::MarkRead(thread));
    }
    let room_settled = detached || room_unread;
    if thread.is_some() && !room_settled && !thread_unread {
        tasks.push(crate::thread::update(app, crate::thread::Event::Close));
    } else if !room_settled && app.timeline.at_end && app.header.voice_chat == Some(true) {
        tasks.push(crate::sidebar::update(
            app,
            crate::sidebar::Event::VoiceChat(false),
        ));
    } else if !detached && !app.timeline.messages.is_empty() {
        tasks.push(timeline::scroll::go_to_end(app));
    }
    tasks.push(app.sync());
    Task::batch(tasks)
}

/// Scrolls the list `id` by a page, up or down; `bottom` for a list
/// anchored to its end, whose offset counts up from there.
fn page(id: &'static str, up: bool, bottom: bool) -> Task<Message> {
    iced::advanced::widget::operate(Page {
        id: Id::new(id),
        up,
        bottom,
    })
    .discard()
}

struct Page {
    id: Id,
    up: bool,
    bottom: bool,
}

impl Operation for Page {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id != Some(&self.id) {
            return;
        }
        // The translation is the view's top from the content's; the
        // state's offset counts from the end the list is anchored to.
        let room = (content.height - bounds.height).max(0.0);
        let by = PAGE * bounds.height;
        let to = (translation.y + if self.up { -by } else { by }).clamp(0.0, room);
        let down = to - translation.y;
        state.scroll_by(
            AbsoluteOffset {
                x: 0.0,
                y: if self.bottom { -down } else { down },
            },
            bounds,
            content,
        );
    }
}
