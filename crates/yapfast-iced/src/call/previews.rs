//! Blurred previews of the call's streams that aren't watched: the stills
//! their streamers' clients send Discord, on the stage's tiles, in pop-outs
//! and on the Game Overlay's cards. Discord is asked for one only while
//! something shows it.

use iced::{
    Color, Element, Length, Size,
    advanced::image::Handle,
    widget::{Space, container, stack},
};
use yapfast_core::{chat::BLURRED, discord::stream_preview, voice::Participant};

use crate::{
    app::{App, Message},
    style::rounded,
    widgets::Pic,
};

/// How long after Discord was asked for a preview it's asked again, in
/// seconds: soon while there isn't one, and as often as streamers send them
/// (every 5 minutes) once there is.
const RETRY: u64 = 60;
const LASTS: u64 = 300;

/// A stream's preview, by when Discord was asked for it, in seconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Preview {
    asked: u64,
    /// The one that shows until that's here.
    before: Option<u64>,
}

/// Something shows the call's streams.
fn shown(app: &App) -> bool {
    super::stage::stage_shown(app) || !app.call.popouts.is_empty() || app.overlay.open
}

fn streams(app: &App) -> impl Iterator<Item = &Participant> {
    let voice = &app.client.state().voice;
    voice.participants.iter().filter(|person| {
        let watched = || voice.watching.iter().any(|stream| stream.user == person.id);
        person.streaming && !person.local && !watched()
    })
}

/// The previews are looked at again once in a while: a stream nobody here
/// watches shows somewhere.
pub fn waits(app: &App) -> bool {
    shown(app) && streams(app).next().is_some()
}

/// Asks for the previews of streams that are new, and again for those whose
/// time is up. Those of streams that ended or are watched go.
pub fn refresh(app: &mut App) {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    refresh_at(app, since.map_or(0, |since| since.as_secs()));
}

pub(crate) fn refresh_at(app: &mut App, now: u64) {
    if !shown(app) {
        return;
    }
    let kept = streams(app).map(|person| {
        let kept = app.call.previews.get(&person.id).copied();
        let preview = kept.map_or(
            Preview {
                asked: now,
                before: None,
            },
            |kept| {
                let came = came(app, &person.id, kept.asked);
                let lasts = if came { LASTS } else { RETRY };
                if now.saturating_sub(kept.asked) < lasts {
                    return kept;
                }
                Preview {
                    asked: now,
                    before: if came { Some(kept.asked) } else { kept.before },
                }
            },
        );
        (person.id.clone(), preview)
    });
    let kept = kept.collect();
    app.call.previews = kept;
}

fn address(app: &App, user: &str, asked: u64) -> Option<String> {
    let room = app.client.state().voice.room.as_deref()?;
    stream_preview(room, user, asked)
}

fn came(app: &App, user: &str, asked: u64) -> bool {
    address(app, user, asked).is_some_and(|url| app.client.state().pictures.contains_key(&url))
}

/// Where the preview of `user`'s stream comes from, the latest first.
fn addresses(app: &App, user: &str) -> impl Iterator<Item = String> {
    let preview = app.call.previews.get(user).copied();
    let asked = preview.map(|preview| preview.asked);
    let before = preview.and_then(|preview| preview.before);
    [asked, before]
        .into_iter()
        .flatten()
        .filter_map(|asked| address(app, user, asked))
}

/// The pictures of the previews that show, by address.
pub fn wanted(app: &App) -> Vec<String> {
    if !shown(app) {
        return Vec::new();
    }
    streams(app)
        .flat_map(|person| addresses(app, &person.id))
        .collect()
}

/// The preview of `user`'s stream to cover `size`, once there's one.
pub fn picture(app: &App, user: &str, size: Size) -> Option<Handle> {
    addresses(app, user).find_map(|url| cover(app, &url, size))
}

/// Someone's own picture, blurred, for where their stream has no preview.
pub fn blurred_avatar(person: &Participant) -> Option<String> {
    let avatar = person.avatar.as_deref()?;
    Some(format!("{avatar}{BLURRED}"))
}

pub fn cover(app: &App, url: &str, size: Size) -> Option<Handle> {
    let (width, height) = (size.width.round() as u32, size.height.round() as u32);
    app.ctx().picture(url, width.max(1), height.max(1), true)
}

/// `picture` with round corners, darkened so what's over it can be read.
pub fn ground<'a>(picture: Handle, size: Size, round: f32) -> Element<'a, Message> {
    let shade = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| rounded(Color::from_rgba(0.0, 0.0, 0.0, 0.35), round));
    stack![Pic::new(picture, size).radius(round), shade]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
