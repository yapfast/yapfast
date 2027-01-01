//! The conversations opened or heard from last, which the chat's strip shows
//! as Discord's overlay does: each DM, and for each server the channel last
//! used there. `layout.json` keeps them.

use std::sync::Arc;

use yapfast_core::{
    application::AppState,
    chat::{Alert, ChatRoom, ChatServer},
};

use super::keep;
use crate::{app::App, ctx::cx};

/// The most kept, and the DMs it starts with.
const KEPT: usize = 20;
const FIRST: usize = 6;

/// One of the strip's conversations.
pub struct Recent<'a> {
    pub room: &'a ChatRoom,
    /// None for a DM.
    pub server: Option<&'a ChatServer>,
}

/// The server a channel or a thread is in.
fn server<'a>(state: &'a AppState, room: &str) -> Option<&'a ChatServer> {
    let id = crate::window_bar::server_of(room);
    let server = state.servers.iter().find(|server| match &id {
        Some(id) => &server.id == id,
        None => server.channels.iter().any(|channel| channel == room),
    });
    server.map(Arc::as_ref)
}

fn find<'a>(state: &'a AppState, id: &str) -> Option<&'a ChatRoom> {
    let room = state.rooms.iter().find(|room| room.id == id)?;
    (!room.locked && !room.forum && !room.request).then_some(room)
}

/// Those there are, the latest first. One left or closed since is left out,
/// and comes back if it does.
pub fn recents(app: &App) -> Vec<Recent<'_>> {
    let state = app.client.state();
    let kept = app.layout.overlay.recent.iter();
    kept.filter_map(|id| {
        Some(Recent {
            room: find(state, id)?,
            server: server(state, id),
        })
    })
    .collect()
}

/// Puts a conversation first, in place of its server's last one. While the
/// overlay is open those already there stay where they are, so that going
/// through them with Ctrl+Tab reaches them all.
fn note(app: &mut App, id: &str) {
    let state = app.client.state();
    if find(state, id).is_none() {
        return;
    }
    let of = |id: &str| server(state, id).map_or(id.to_owned(), |server| server.id.clone());
    let place = of(id);
    let mut recent = app.layout.overlay.recent.clone();
    match recent.iter().position(|kept| of(kept) == place) {
        Some(at) if app.overlay.open => id.clone_into(&mut recent[at]),
        at => {
            if let Some(at) = at {
                recent.remove(at);
            }
            recent.insert(0, id.to_owned());
        }
    }
    recent.truncate(KEPT);
    if recent != app.layout.overlay.recent {
        app.layout.overlay.recent = recent;
        keep(&cx!(app));
    }
}

/// Another conversation opened, in Yapfast's window or here.
pub fn opened(app: &mut App) {
    if app.layout.overlay.on
        && let Some(room) = app.client.state().selected.clone()
    {
        note(app, &room);
    }
}

/// A DM or a mention came.
pub fn pinged(app: &mut App, alert: &Alert) {
    let direct = || {
        let rooms = &app.client.state().rooms;
        rooms
            .iter()
            .any(|room| room.id == alert.room && room.direct)
    };
    if app.layout.overlay.on && alert.plugin.is_none() && !alert.call && (alert.mention || direct())
    {
        note(app, &alert.room);
    }
}

/// The overlay opens or closes: the conversation open comes first. The
/// first time, the newest DMs follow it.
pub fn settle(app: &mut App) {
    if app.layout.overlay.recent.is_empty() {
        let rooms = &app.client.state().rooms;
        let direct = rooms.iter().filter(|room| room.direct && !room.request);
        app.layout.overlay.recent = direct.take(FIRST).map(|room| room.id.clone()).collect();
    }
    let open = std::mem::replace(&mut app.overlay.open, false);
    opened(app);
    app.overlay.open = open;
}

/// The conversation after the one open, or before it, around the ends.
pub fn next(app: &App, back: bool) -> Option<String> {
    let recents = recents(app);
    let open = app.client.state().selected.as_ref();
    let at = recents
        .iter()
        .position(|recent| Some(&recent.room.id) == open);
    let next = match (at, back) {
        (Some(at), false) => (at + 1) % recents.len(),
        (Some(at), true) => (at + recents.len() - 1) % recents.len(),
        (None, false) => 0,
        (None, true) => recents.len().checked_sub(1)?,
    };
    recents.get(next).map(|recent| recent.room.id.clone())
}

/// The pictures the strip shows, by address.
pub fn wanted(app: &App) -> Vec<String> {
    let mut urls = Vec::new();
    for recent in recents(app) {
        match recent.server {
            Some(server) => urls.extend(server.icon.clone()),
            None => {
                urls.extend(recent.room.avatar.clone());
                let pair = recent.room.group_avatars.iter().flatten();
                urls.extend(pair.map(|one| one.avatar.clone()));
            }
        }
    }
    urls
}
