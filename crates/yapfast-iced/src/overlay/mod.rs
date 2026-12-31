//! Game Overlay, as Discord's client shows over a game: who is in the call,
//! streams and cameras, the conversation, friends, the soundboard and new
//! messages, each a widget with its own place on the monitor.
//!
//! A shortcut opens it over the game, which dims: every widget and the bar
//! of actions show and take the pointer and the keyboard. Closed, only the
//! pinned widgets stay, over games alone, and everything goes through them
//! to the game.
//!
//! Discord's client draws its overlay inside the game. This one never
//! touches the game: it's a surface of the desktop's own overlay layer
//! (`vendor/winit`, wlr-layer-shell), which the compositor keeps over every
//! window. Desktops without that layer don't have it ([`supported`]).
//!
//! - `place.rs`, where widgets go: dragging, snapping, resizing;
//! - `recent.rs`, the conversations the chat's strip goes through;
//! - `widgets.rs`, how they look, and `friends.rs`, how the friends do.
//!
//! The surface is there only while something shows on it, and open covers
//! the monitor. Closed it's no larger than the pinned widgets, as the
//! compositor blends all of it over each of the game's frames.

mod friends;
pub mod place;
mod recent;
mod widgets;

use std::{
    any::Any,
    collections::{BTreeMap, VecDeque},
    sync::{Arc, OnceLock},
    time::Duration,
};

use iced::{Point, Rectangle, Size, Task, widget::operation, window};
use yapfast_core::{
    application::Action,
    chat::{AccountPresence, Alert, Picture},
    keybinds::{self, Binding, Shortcut},
    stream_worker,
    voice::SharePhase,
};

use crate::{
    app::{App, Message},
    call::{Focus, Popup, popout, stage},
    ctx::{Cx, cx},
    desktop::Front,
};
pub use place::{Corner, Hold};

pub use friends::Tab;
pub use recent::{opened, pinged};
pub use widgets::view;

/// The application ID of the overlay's window, by which `vendor/winit`
/// makes it a layer surface; compositors' rules may name it.
pub const APP_ID: &str = "yapfast-overlay";
/// The message field's id.
const FIELD: &str = "overlay-message";
/// The conversation chooser's search field id.
const CHAT_SEARCH: &str = "overlay-chat-search";
/// The friends' search field's id.
const SEARCH: &str = "overlay-friends";
/// How long a new message shows, and the most shown at once.
const TOAST_LASTS: Duration = Duration::from_secs(6);
const TOASTS: usize = 3;
/// How long the desktop gets to share a screen it remembers before the
/// overlay makes way for its dialog, and how long when it's sure to ask.
const REMEMBERED: Duration = Duration::from_millis(2500);
const ASKED: Duration = Duration::from_millis(150);
/// The games settings list, the last played first kept.
const GAMES: usize = 40;

/// The friends' height until it's resized.
const FRIENDS: f32 = 480.0;
/// The voice list's width until it's resized.
const VOICE: f32 = 300.0;

/// A widget of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// Who is in the call.
    Voice,
    /// The conversation open in Yapfast.
    Chat,
    /// The account's status, friends, DMs and voice channels.
    Friends,
    Sounds,
    /// New messages, which show here over a game too.
    Notices,
    /// A stream or camera, by the number its place is kept under.
    Tile(usize),
}

impl Part {
    /// The widgets the bar opens and closes, which stay as they were from
    /// one start to the next.
    pub const KEPT: [Self; 4] = [Self::Voice, Self::Chat, Self::Friends, Self::Sounds];

    /// Its name in `layout.json`.
    fn key(self) -> String {
        match self {
            Self::Voice => "voice".to_owned(),
            Self::Chat => "chat".to_owned(),
            Self::Friends => "friends".to_owned(),
            Self::Sounds => "sounds".to_owned(),
            Self::Notices => "notices".to_owned(),
            Self::Tile(number) => format!("tile{number}"),
        }
    }

    fn least(self) -> Size {
        match self {
            Self::Voice => Size::new(180.0, 80.0),
            Self::Chat => Size::new(320.0, 200.0),
            Self::Friends => Size::new(260.0, 240.0),
            Self::Notices => Size::new(240.0, widgets::TOAST),
            Self::Sounds => Size::new(crate::call::SOUNDBOARD_WIDTH, 200.0),
            Self::Tile(_) => Size::new(192.0, 108.0),
        }
    }

    /// Where it goes until it's dragged.
    fn first_place(self, monitor: Size) -> Rectangle {
        let margin = place::MARGIN;
        let under = margin + place::HEADER;
        let (at, size) = match self {
            // From halfway down, where games keep little of their own.
            Self::Voice => (
                Point::new(margin, (monitor.height / 2.0).round()),
                Size::new(VOICE, 360.0),
            ),
            // Beside the voice list, over the bar of actions.
            Self::Chat => (
                Point::new(
                    margin * 2.0 + VOICE,
                    monitor.height - 420.0 - margin * 2.0 - 52.0,
                ),
                Size::new(460.0, 420.0),
            ),
            // At the right, over the first streams and cameras.
            Self::Friends => (
                Point::new(monitor.width - 340.0 - margin, under),
                Size::new(340.0, FRIENDS),
            ),
            Self::Notices => (Point::new(margin, under), widgets::TOASTS_ROOM),
            Self::Sounds => (
                Point::new(
                    (monitor.width - crate::call::SOUNDBOARD_WIDTH) / 2.0,
                    monitor.height - 560.0,
                ),
                Size::new(crate::call::SOUNDBOARD_WIDTH, 440.0),
            ),
            Self::Tile(number) => {
                // Up from the bottom right corner to the friends, then on in
                // the next column.
                let width = (monitor.width * 0.17).clamp(320.0, 560.0).round();
                let height = (width * 9.0 / 16.0).round();
                let step = height + place::HEADER + margin;
                let room = monitor.height - under - FRIENDS - margin;
                let rows = ((room / step) as usize).max(1);
                (
                    Point::new(
                        monitor.width - (width + margin) * (number / rows + 1) as f32,
                        monitor.height - step * (number % rows + 1) as f32 + place::HEADER,
                    ),
                    Size::new(width, height),
                )
            }
        };
        place::inside(Rectangle::new(at, size), monitor)
    }
}

/// How a widget was left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Left {
    pub shown: bool,
    pub pinned: bool,
}

impl Default for Left {
    fn default() -> Self {
        Self {
            shown: true,
            pinned: false,
        }
    }
}

/// A game seen in front, and whether the overlay stays off it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Game {
    /// What its windows are told by.
    pub id: String,
    pub name: String,
    pub off: bool,
}

/// What `layout.json` keeps of the overlay.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Kept {
    pub on: bool,
    /// How solid the widgets' grounds are over a game, in percent.
    pub opacity: u8,
    /// Size of the voice list (avatars and names), in percent.
    pub voice_scale: u8,
    /// New messages show over the game.
    pub messages: bool,
    /// Only those speaking show while the overlay is closed.
    pub speaking_only: bool,
    /// It opens only while a game is in front.
    pub games_only: bool,
    pub parts: BTreeMap<String, Left>,
    /// Each widget's place, for each size of monitor, as `x y width height`.
    pub places: BTreeMap<String, BTreeMap<String, [f32; 4]>>,
    pub games: Vec<Game>,
    /// The conversations opened or heard from last, the latest first, one
    /// for each server.
    pub recent: Vec<String>,
}

/// The least and the usual opacity.
pub const OPACITY_LEAST: u8 = 20;
pub const OPACITY: u8 = 80;
/// Voice list size bounds and default, in percent.
pub const VOICE_SCALE_LEAST: u8 = 50;
pub const VOICE_SCALE_MOST: u8 = 125;
pub const VOICE_SCALE: u8 = 100;

impl Default for Kept {
    fn default() -> Self {
        Self {
            on: false,
            opacity: OPACITY,
            voice_scale: VOICE_SCALE,
            messages: true,
            speaking_only: false,
            games_only: true,
            parts: BTreeMap::from([
                (
                    Part::Voice.key(),
                    Left {
                        shown: true,
                        pinned: true,
                    },
                ),
                (
                    Part::Sounds.key(),
                    Left {
                        shown: false,
                        pinned: false,
                    },
                ),
            ]),
            places: BTreeMap::new(),
            games: Vec::new(),
            recent: Vec::new(),
        }
    }
}

impl Kept {
    pub fn voice_scale(&self) -> f32 {
        f32::from(self.voice_scale.clamp(VOICE_SCALE_LEAST, VOICE_SCALE_MOST)) / 100.0
    }

    pub fn left(&self, part: Part) -> Left {
        self.parts.get(&part.key()).copied().unwrap_or_default()
    }

    pub(crate) fn place(&self, part: Part, monitor: Size) -> Rectangle {
        self.places
            .get(&size_key(monitor))
            .and_then(|places| places.get(&part.key()))
            .map_or_else(
                || part.first_place(monitor),
                |&[x, y, width, height]| {
                    let place = Rectangle::new(Point::new(x, y), Size::new(width, height));
                    place::inside(place, monitor)
                },
            )
    }

    /// How far down a widget was put.
    fn top(&self, part: Part, monitor: Size) -> Option<f32> {
        let places = self.places.get(&size_key(monitor))?;
        places.get(&part.key()).map(|place| place[1])
    }

    /// The overlay stays off this game.
    fn off(&self, front: &Front) -> bool {
        self.games
            .iter()
            .any(|game| game.off && game.id == front.id)
    }
}

fn size_key(monitor: Size) -> String {
    format!("{}x{}", monitor.width.round(), monitor.height.round())
}

/// A stream or camera on the overlay, until it ends. Every stream of the
/// call's has one: a card to watch it from until it's watched.
#[derive(Clone, Debug)]
pub struct Tile {
    pub number: usize,
    pub shows: Focus,
    pub pinned: bool,
}

/// A new message shown for a while.
pub struct Toast {
    pub id: u64,
    pub room: String,
    pub title: String,
    pub body: String,
    pub picture: Option<Arc<Picture>>,
}

/// A widget held by the pointer, and where it's now.
struct Drag {
    part: Part,
    hold: Hold,
    was: Rectangle,
    from: Option<Point>,
    now: Rectangle,
}

/// What the surface has of its monitor, always from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Room {
    Monitor,
    Part(Size),
}

#[derive(Default)]
pub struct Overlay {
    /// The surface, while there is one, and whether it takes the pointer
    /// and the keyboard.
    window: Option<window::Id>,
    takes: bool,
    /// The monitor's size, once the surface covered it, and what the
    /// surface was given last.
    monitor: Option<Size>,
    room: Option<Room>,
    /// Opened with the shortcut.
    pub open: bool,
    /// The window in front, while the desktop tells which it is.
    front: Option<Front>,
    /// Whether the desktop was told to keep the shortcut's keys for it.
    keys: Option<bool>,
    watcher: Option<Box<dyn Any>>,
    pub tiles: Vec<Tile>,
    drag: Option<Drag>,
    /// The widgets opened or held, the last over the others.
    raised: Vec<Part>,
    pub toasts: VecDeque<Toast>,
    toasts_made: u64,
    pub draft: String,
    /// The conversations to choose from show in place of the messages.
    pub choosing: bool,
    /// Filter typed in the conversation chooser.
    pub chat_filter: String,
    /// Server currently browsed in the conversation chooser, if any.
    pub chat_server: Option<String>,
    /// Its surface is away while the desktop's own dialog asks what to
    /// share, which would open under it; and whether that was seen to.
    away: bool,
    asking: bool,
    /// What the friends' widget shows, its search, and whether the statuses
    /// to choose from show.
    pub tab: Tab,
    pub filter: String,
    pub statuses: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Toggle,
    Close,
    /// Escape: a menu open on it closes, or it does.
    Escape,
    /// The surface laid out at this size.
    Sized(window::Id, Size),
    /// The window in front changed.
    Front(Option<Front>),
    /// A widget opened or closed from the bar or its header.
    Show(Part),
    Pin(Part),
    /// Someone's camera put on the overlay, or taken off.
    Tile(Focus),
    /// Watches someone's stream where its card is, by their id.
    Watch(String),
    Grab(Part, Hold),
    Drag(Point),
    Drop,
    ToastDone(u64),
    /// A message clicked: its conversation shows.
    Read(u64),
    Draft(String),
    Send,
    /// The conversations to choose from, and one chosen.
    Choose,
    ChatFilter(String),
    Server(Option<String>),
    Chosen(String),
    /// The next of the strip's conversations, or the one before.
    Cycle {
        back: bool,
    },
    /// Someone's DM, by their id.
    Write(String),
    Tab(Tab),
    Filter(String),
    /// The statuses to choose from, and one chosen.
    Statuses,
    Status(AccountPresence),
    /// The bar's menu of the microphones, speakers or cameras, or of what to
    /// share.
    Menu(Popup),
    /// Yapfast's settings, in its own window.
    Settings(crate::settings::Section),
    /// Another channel's call.
    Join(String),
    /// Goes live with the entire screen, or stops.
    Share,
    /// The desktop's dialog has had time to open: the overlay gets out of
    /// its way until it's answered.
    GiveWay,
    /// Someone right clicked, by the call's room and their id, on a stream
    /// or camera of theirs if one's given.
    Person(String, String, Option<Focus>, Point),
    /// Yapfast's own window, or its settings of the overlay.
    OpenYapfast,
}

/// Escape and Ctrl+Tab, whether or not a field took them.
pub fn keys() -> iced::Subscription<Message> {
    use iced::keyboard::{Event as Keyboard, Key, key::Named};
    iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(Keyboard::KeyPressed {
            key: Key::Named(Named::Escape),
            repeat: false,
            ..
        }) => Some(Message::Overlay(Event::Escape)),
        iced::Event::Keyboard(Keyboard::KeyPressed {
            key: Key::Named(Named::Tab),
            modifiers,
            ..
        }) if modifiers.control() => Some(Message::Overlay(Event::Cycle {
            back: modifiers.shift(),
        })),
        _ => None,
    })
}

/// Whether this desktop can show the overlay.
pub fn supported() -> bool {
    cfg!(any(windows, test))
}

/// Platform setup for the overlay's windows before any window opens.
pub fn prepare() {}

/// The theme the overlay's window has, by which its ground is left clear.
pub fn theme() -> iced::Theme {
    static THEME: OnceLock<iced::Theme> = OnceLock::new();
    THEME
        .get_or_init(|| iced::Theme::custom("Yapfast overlay", iced::theme::Palette::DARK))
        .clone()
}

pub fn is_theme(theme: &iced::Theme) -> bool {
    match (theme, &self::theme()) {
        (iced::Theme::Custom(this), iced::Theme::Custom(overlay)) => Arc::ptr_eq(this, overlay),
        _ => false,
    }
}

pub fn is(app: &App, id: window::Id) -> bool {
    app.overlay.window == Some(id)
}

/// It's open and has the keyboard.
pub fn has_keys(app: &App) -> bool {
    app.overlay.open && app.overlay.window.is_some()
}

/// A game the overlay may show over is in front. Where the desktop doesn't
/// tell which window is, a game running while Yapfast isn't in front.
fn over_game(app: &App) -> bool {
    match &app.overlay.front {
        Some(front) => front.game && !app.layout.overlay.off(front),
        None => !app.shell.focused && app.client.state().discord_playing.is_some(),
    }
}

/// Whether the shortcut opens it now.
fn can_open(app: &App) -> bool {
    !app.layout.overlay.games_only || over_game(app)
}

/// Another window than a game came in front of the open overlay. The
/// overlay itself, no window at all, which some desktops say while it has the
/// keyboard, and the desktop's dialog of what to share don't count.
fn left_the_game(app: &App) -> bool {
    let window = app.overlay.front.as_ref();
    window.is_some_and(|front| !front.id.is_empty() && front.id != APP_ID)
        && !app.overlay.asking
        && !can_open(app)
}

impl Overlay {
    /// Whether there's a surface.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> bool {
        self.window.is_some()
    }

    fn tile(&self, part: Part) -> Option<&Tile> {
        let Part::Tile(number) = part else {
            return None;
        };
        self.tiles.iter().find(|tile| tile.number == number)
    }

    /// It's open and has the whole monitor to draw on: a surface laid out
    /// at `size` keeps the room it had for a moment after it's asked to grow.
    fn spread(&self, size: Size) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        let whole = |m: Size| near(m.width, size.width) && near(m.height, size.height);
        self.open && self.monitor.is_none_or(whole)
    }
}

/// The widgets showing: all that are open while the overlay is, else the
/// pinned ones over a game. One with nothing to show doesn't.
pub(crate) fn parts(app: &App) -> Vec<Part> {
    let overlay = &app.overlay;
    if !overlay.open && !over_game(app) {
        return Vec::new();
    }
    let called = app.client.state().voice.active();
    let kept = Part::KEPT.into_iter().filter(|part| {
        let left = app.layout.overlay.left(*part);
        let filled = match part {
            // With the overlay open it has the channels to join.
            Part::Voice => called || overlay.open,
            Part::Sounds => called,
            _ => true,
        };
        left.shown && filled && (overlay.open || left.pinned)
    });
    let tiles = overlay
        .tiles
        .iter()
        .filter(|tile| overlay.open || (tile.pinned && films(app, &tile.shows)))
        .map(|tile| Part::Tile(tile.number));
    // Over a game they show without the box they're dragged by.
    let notices = (overlay.open && app.layout.overlay.messages).then_some(Part::Notices);
    let mut parts: Vec<_> = notices.into_iter().chain(kept).chain(tiles).collect();
    // Those never held stay under, in the order above.
    parts.sort_by_key(|part| overlay.raised.iter().position(|raised| raised == part));
    parts
}

/// Whether a tile has a picture: over a game, someone's camera turned off or
/// a stream not watched would only be in the way.
fn films(app: &App, shows: &Focus) -> bool {
    let user = match shows {
        Focus::Person(user) => user,
        Focus::Stream(user) => return watches(app, user),
        Focus::OwnScreen => return true,
    };
    let people = &app.client.state().voice.participants;
    let person = people.iter().find(|person| &person.id == user);
    person.is_some_and(|person| stage::camera_shown(app, person))
}

/// Puts a widget over the others.
fn raise(app: &mut App, part: Part) {
    let raised = &mut app.overlay.raised;
    raised.retain(|other| *other != part);
    raised.push(part);
}

/// Where a widget is now, held or not.
fn place_of(app: &App, part: Part, monitor: Size) -> Rectangle {
    let place = match &app.overlay.drag {
        Some(drag) if drag.part == part => drag.now,
        _ => app.layout.overlay.place(part, monitor),
    };
    match own_height(app, part) {
        Some(height) => {
            // From where it was put, which its kept height may not fit at.
            let y = match &app.overlay.drag {
                Some(drag) if drag.part == part => place.y,
                _ => app.layout.overlay.top(part, monitor).unwrap_or(place.y),
            };
            place::inside(Rectangle { y, height, ..place }, monitor)
        }
        None => place,
    }
}

/// The corner of a widget that's marked to resize it by: the one held, or the
/// one with the most room.
fn marked_corner(app: &App, part: Part, place: Rectangle, monitor: Size) -> Corner {
    if let Some(drag) = &app.overlay.drag
        && drag.part == part
        && let Hold::Resize(corner) = drag.hold
    {
        return corner;
    }
    let inner = Corner::inner(place, monitor);
    Corner {
        top: inner.top && own_height(app, part).is_none(),
        ..inner
    }
}

/// The height of a widget that's as tall as what's in it: the people in a
/// call.
fn own_height(app: &App, part: Part) -> Option<f32> {
    let voice = &app.client.state().voice;
    (part == Part::Voice && voice.active())
        .then(|| widgets::people_height(&voice.participants, app.layout.overlay.voice_scale()))
}

fn pinned(app: &App, part: Part) -> bool {
    match app.overlay.tile(part) {
        Some(tile) => tile.pinned,
        None => app.layout.overlay.left(part).pinned,
    }
}

/// The streams and cameras showing on the overlay, and each one's size in
/// pixels, for the frames to be made (`call::stage::place_videos`).
pub(crate) fn pictures(app: &App) -> Vec<(&Focus, (u32, u32))> {
    let Some(monitor) = app.overlay.monitor else {
        return Vec::new();
    };
    parts(app)
        .into_iter()
        .filter(|part| !offers(app, *part))
        .filter_map(|part| Some((part, app.overlay.tile(part)?)))
        .map(|(part, tile)| {
            let place = place_of(app, part, monitor);
            let side = |length: f32| (length.round() as u32).max(2);
            (&tile.shows, (side(place.width), side(place.height)))
        })
        .collect()
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Toggle => {
            if !app.layout.overlay.on {
                return Task::none();
            }
            let open = !app.overlay.open;
            if open && !can_open(app) {
                return Task::none();
            }
            return set_open(app, open);
        }
        Event::Close => return set_open(app, false),
        Event::Escape => {
            if app.call.popup.is_some() || app.call.share_listing.is_some() {
                if !crate::call::popups::share::close_side(app) {
                    crate::call::close_popup(app);
                }
            } else if app.win.menu.take().is_none() {
                return set_open(app, false);
            }
        }
        Event::Sized(id, size) => {
            if app.overlay.window == Some(id) {
                // It opens over the whole monitor, which nothing else tells
                // the size of.
                if matches!(app.overlay.room, None | Some(Room::Monitor))
                    && app.overlay.monitor != Some(size)
                {
                    app.overlay.monitor = Some(size);
                    app.overlay.room = Some(Room::Monitor);
                    stage::place_videos(app);
                }
            }
        }
        Event::Front(front) => {
            if let Some(game) = front.as_ref().filter(|front| front.game) {
                remember(app, game);
            }
            app.overlay.front = front;
            stage::place_videos(app);
            if app.overlay.open && left_the_game(app) {
                return set_open(app, false);
            }
        }
        Event::Show(part) => match part {
            Part::Tile(number) => return close_tile(app, number),
            // As the setting of new messages does.
            Part::Notices => {
                let kept = &mut app.layout.overlay;
                kept.messages = !kept.messages;
                keep(&cx!(app));
            }
            _ => {
                let mut left = app.layout.overlay.left(part);
                left.shown = !left.shown;
                let shown = left.shown;
                keep_left(app, part, left);
                raise(app, part);
                if part == Part::Sounds && shown {
                    crate::call::load_sound_pictures(app);
                }
                if part == Part::Chat && shown {
                    return show_chat(app);
                }
                return app.sync();
            }
        },
        Event::Pin(part) => {
            if let Part::Tile(number) = part {
                for tile in &mut app.overlay.tiles {
                    if tile.number == number {
                        tile.pinned = !tile.pinned;
                    }
                }
            } else {
                let mut left = app.layout.overlay.left(part);
                left.pinned = !left.pinned;
                keep_left(app, part, left);
            }
        }
        Event::Tile(shows) => {
            if let Some(number) = app
                .overlay
                .tiles
                .iter()
                .find(|tile| tile.shows == shows)
                .map(|tile| tile.number)
            {
                return close_tile(app, number);
            }
            open_tile(app, shows, true);
            stage::place_videos(app);
        }
        Event::Watch(user) => {
            let tiles = &app.overlay.tiles;
            if let Some(tile) = tiles.iter().find(|tile| streams(tile, &user)) {
                raise(app, Part::Tile(tile.number));
            }
            app.client.dispatch(Action::WatchAlongside(user));
            return app.sync();
        }
        Event::Grab(part, hold) => {
            raise(app, part);
            if let Some(monitor) = app.overlay.monitor {
                let was = place_of(app, part, monitor);
                app.overlay.drag = Some(Drag {
                    part,
                    hold,
                    was,
                    from: None,
                    now: was,
                });
            }
        }
        Event::Drag(at) => drag(app, at),
        Event::Drop => {
            if let (Some(drag), Some(monitor)) = (app.overlay.drag.take(), app.overlay.monitor) {
                let Rectangle { x, y, width, .. } = drag.now;
                // One as tall as what's in it keeps the height it has
                // otherwise.
                let height = match own_height(app, drag.part) {
                    Some(_) => app.layout.overlay.place(drag.part, monitor).height,
                    None => drag.now.height,
                };
                app.layout
                    .overlay
                    .places
                    .entry(size_key(monitor))
                    .or_default()
                    .insert(drag.part.key(), [x, y, width, height]);
                keep(&cx!(app));
                stage::place_videos(app);
            }
        }
        Event::ToastDone(id) => app.overlay.toasts.retain(|toast| toast.id != id),
        Event::Read(id) => {
            let Some(at) = app.overlay.toasts.iter().position(|toast| toast.id == id) else {
                return Task::none();
            };
            if let Some(toast) = app.overlay.toasts.remove(at) {
                return choose(app, toast.room);
            }
        }
        Event::Draft(text) => app.overlay.draft = text,
        Event::Send => {
            let room = app.client.state().selected.clone();
            if let Some(room) = room.filter(|room| app.client.state().can_write_in(room))
                && !app.overlay.draft.trim().is_empty()
            {
                let text = std::mem::take(&mut app.overlay.draft);
                app.client.dispatch(Action::SendText { room, text });
                return app.sync();
            }
        }
        Event::Choose => {
            app.overlay.choosing = !app.overlay.choosing;
            app.overlay.chat_filter.clear();
            app.overlay.chat_server = None;
            if app.overlay.choosing {
                return operation::focus(CHAT_SEARCH);
            }
        }
        Event::ChatFilter(filter) => {
            app.overlay.chat_filter = filter;
        }
        Event::Server(server) => {
            app.overlay.choosing = true;
            app.overlay.chat_server = server;
            app.overlay.chat_filter.clear();
            return show_chat(app);
        }
        Event::Chosen(room) => {
            return choose(app, room);
        }
        Event::Cycle { back } => {
            if let Some(room) = recent::next(app, back) {
                return choose(app, room);
            }
        }
        Event::Write(user) => {
            app.overlay.choosing = false;
            app.overlay.draft.clear();
            app.client.dispatch(Action::MessagePerson(user));
            return show_chat(app);
        }
        Event::Tab(tab) => app.overlay.tab = tab,
        Event::Filter(filter) => {
            app.overlay.filter = filter;
            // The pictures of those found.
            return app.sync();
        }
        Event::Statuses => app.overlay.statuses = !app.overlay.statuses,
        Event::Status(status) => {
            app.overlay.statuses = false;
            app.client.dispatch(Action::SetStatus(status));
            return app.sync();
        }
        Event::Menu(popup) => {
            close_menu(app);
            let opened = crate::call::update(app, crate::call::Event::Open(popup));
            // The devices are what it's opened for: listed at once.
            app.call.listing = matches!(app.call.popup, Some(Popup::Input | Popup::Output));
            return opened;
        }
        Event::Settings(section) => {
            let closed = set_open(app, false);
            let settings = crate::app::settings(crate::settings::Event::Open(section));
            return Task::batch([closed, app.open_window().chain(Task::done(settings))]);
        }
        Event::Join(room) => {
            return Task::done(Message::Call(crate::call::Event::Join(room)));
        }
        Event::Share => {
            if app.client.state().voice.sharing.is_some() {
                return crate::call::update(app, crate::call::Event::StopSharing);
            }
            return crate::call::go_live(app);
        }
        Event::GiveWay => {
            app.overlay.away = app.overlay.open && choosing(app);
        }
        Event::Person(room, user, tile, at) => {
            let place = app.overlay.window.zip(app.overlay.monitor);
            crate::call::close_popup(app);
            return crate::call::open_voice_menu(app, place, tile, room, user, at);
        }
        Event::OpenYapfast => {
            let closed = set_open(app, false);
            return Task::batch([closed, app.open_window()]);
        }
    }
    Task::none()
}

fn set_open(app: &mut App, open: bool) -> Task<Message> {
    if app.overlay.open == open {
        return Task::none();
    }
    app.overlay.open = open;
    app.client.dispatch(Action::MoveOwnBanner(open));
    app.overlay.drag = None;
    app.overlay.choosing = false;
    app.overlay.chat_filter.clear();
    app.overlay.chat_server = None;
    app.overlay.statuses = false;
    app.overlay.filter.clear();
    close_menu(app);
    crate::call::close_popup(app);
    recent::settle(app);
    stage::place_videos(app);
    if open {
        if app.layout.overlay.left(Part::Sounds).shown {
            crate::call::load_sound_pictures(app);
        }
        // The account's banner, over the friends.
        if app.client.state().account_profile.is_none() {
            app.client.dispatch(Action::LoadOwnProfile);
            app.client.dispatch(Action::CloseOwnProfile);
        }
        return app.sync();
    }
    Task::none()
}

/// A conversation opens in the chat.
fn choose(app: &mut App, room: String) -> Task<Message> {
    app.overlay.choosing = false;
    app.overlay.chat_filter.clear();
    app.overlay.chat_server = None;
    if app.client.state().selected.as_ref() != Some(&room) {
        app.overlay.draft.clear();
        app.client.dispatch(Action::OpenChat(room));
    }
    show_chat(app)
}

fn show_chat(app: &mut App) -> Task<Message> {
    let left = app.layout.overlay.left(Part::Chat);
    if !left.shown {
        keep_left(
            app,
            Part::Chat,
            Left {
                shown: true,
                ..left
            },
        );
    }
    raise(app, Part::Chat);
    Task::batch([app.sync(), operation::focus(FIELD)])
}

/// The desktop is being asked what to share.
fn choosing(app: &App) -> bool {
    let sharing = &app.client.state().voice.sharing;
    sharing
        .as_ref()
        .is_some_and(|sharing| sharing.phase == SharePhase::Choosing)
}

/// What's shared is being switched: the overlay closes when the desktop's
/// dialog asks for what, as nothing tells when it's answered.
pub fn give_way(app: &mut App) -> Task<Message> {
    if app.overlay.open && stream_worker::asks_desktop() == Some(false) {
        return set_open(app, false);
    }
    Task::none()
}

/// While the desktop's dialog asks what to share, the overlay is out of its
/// way, and back once it's answered. It isn't gone for a screen the desktop
/// remembers, unless it asks after all.
fn step_aside(app: &mut App) -> Task<Message> {
    let asks = choosing(app).then(stream_worker::asks_desktop).flatten();
    let asking = app.overlay.open && asks.is_some();
    if asking == app.overlay.asking {
        return Task::none();
    }
    app.overlay.asking = asking;
    app.overlay.away = false;
    if !asking {
        return Task::none();
    }
    let wait = if asks == Some(true) {
        REMEMBERED
    } else {
        ASKED
    };
    Task::perform(tokio::time::sleep(wait), |()| {
        Message::Overlay(Event::GiveWay)
    })
}

/// The pictures its widgets show while it's open, by address.
pub fn wanted(app: &App) -> Vec<String> {
    if !app.overlay.open {
        return Vec::new();
    }
    let mut urls = recent::wanted(app);
    urls.extend(friends::wanted(app));
    urls.extend(widgets::wanted(app));
    urls
}

fn close_menu(app: &mut App) {
    let window = app.overlay.window;
    if app
        .win
        .menu
        .as_ref()
        .and_then(|menu| menu.window)
        .is_some_and(|(id, _)| Some(id) == window)
    {
        app.win.menu = None;
    }
}

fn drag(app: &mut App, at: Point) {
    let Some(monitor) = app.overlay.monitor else {
        return;
    };
    let others: Vec<Rectangle> = {
        let held = app.overlay.drag.as_ref().map(|drag| drag.part);
        parts(app)
            .into_iter()
            .filter(|part| Some(*part) != held)
            .map(|part| place_of(app, part, monitor))
            .collect()
    };
    let part = app.overlay.drag.as_ref().map(|drag| drag.part);
    let own_height = part.is_some_and(|part| own_height(app, part).is_some());
    let Some(drag) = &mut app.overlay.drag else {
        return;
    };
    let mut by = at - *drag.from.get_or_insert(at);
    drag.now = match drag.hold {
        Hold::Move => place::moved(drag.was, by, &others, monitor),
        Hold::Resize(corner) => {
            let shaped = matches!(drag.part, Part::Tile(_));
            if own_height {
                by.y = 0.0;
            }
            place::resized(drag.was, by, corner, drag.part.least(), shaped, monitor)
        }
    };
}

fn open_tile(app: &mut App, shows: Focus, pinned: bool) {
    let number = (0..)
        .find(|number| app.overlay.tiles.iter().all(|tile| tile.number != *number))
        .unwrap_or_default();
    app.overlay.tiles.push(Tile {
        number,
        shows,
        pinned,
    });
}

/// A camera's tile goes; a stream is no longer watched, and its card is back.
fn close_tile(app: &mut App, number: usize) -> Task<Message> {
    let tiles = &mut app.overlay.tiles;
    let Some(at) = tiles.iter().position(|tile| tile.number == number) else {
        return Task::none();
    };
    if let Focus::Stream(user) = &tiles[at].shows {
        let user = user.clone();
        return crate::call::update(app, crate::call::Event::StopWatching(user));
    }
    tiles.remove(at);
    stage::place_videos(app);
    Task::none()
}

/// The call changed: the tiles of those who left or stopped go, and each new
/// stream gets one.
pub fn call_changed(app: &mut App) {
    let mut tiles = std::mem::take(&mut app.overlay.tiles);
    tiles.retain(|tile| popout::shows(app, &tile.shows));
    app.overlay.tiles = tiles;
    let people = &app.client.state().voice.participants;
    let new: Vec<_> = people
        .iter()
        .filter(|person| person.streaming && !person.local)
        .filter(|person| {
            let mut tiles = app.overlay.tiles.iter();
            !tiles.any(|tile| streams(tile, &person.id))
        })
        .map(|person| Focus::Stream(person.id.clone()))
        .filter(|shows| popout::shows(app, shows))
        .collect();
    for shows in new {
        open_tile(app, shows, false);
    }
}

/// Whether a tile is of `user`'s stream.
fn streams(tile: &Tile, user: &str) -> bool {
    matches!(&tile.shows, Focus::Stream(streamer) if streamer == user)
}

/// Whether `user`'s stream is watched, here or in the window.
fn watches(app: &App, user: &str) -> bool {
    let watching = &app.client.state().voice.watching;
    watching.iter().any(|watching| watching.user == user)
}

/// A tile of a stream that isn't watched: its card.
fn offers(app: &App, part: Part) -> bool {
    app.overlay
        .tile(part)
        .is_some_and(|tile| matches!(&tile.shows, Focus::Stream(user) if !watches(app, user)))
}

/// The rows of the timeline the chat shows: its last.
pub(crate) fn rows(app: &App) -> std::ops::Range<usize> {
    let last = app.timeline.messages.len();
    if app.overlay.window.is_none() || !parts(app).contains(&Part::Chat) {
        return last..last;
    }
    last.saturating_sub(widgets::MESSAGES)..last
}

/// A message the desktop would be notified of: over a game, or while the
/// overlay is open, it shows on the overlay instead, and says so.
pub fn told(app: &mut App, alert: &Alert, text: bool) -> Option<Task<Message>> {
    if !app.layout.overlay.on
        || !app.layout.overlay.messages
        || alert.plugin.is_some()
        || !supported()
        || !(app.overlay.open || over_game(app))
    {
        return None;
    }
    let overlay = &mut app.overlay;
    overlay.toasts_made += 1;
    let id = overlay.toasts_made;
    overlay.toasts.push_back(Toast {
        id,
        room: alert.room.clone(),
        title: alert.title.clone(),
        body: if text {
            alert.body.clone()
        } else {
            String::new()
        },
        picture: alert.picture.clone(),
    });
    while overlay.toasts.len() > TOASTS {
        overlay.toasts.pop_front();
    }
    Some(Task::perform(tokio::time::sleep(TOAST_LASTS), move |()| {
        Message::Overlay(Event::ToastDone(id))
    }))
}

/// Keeps a game seen in front for settings to list, the latest first.
fn remember(app: &mut App, front: &Front) {
    let games = &mut app.layout.overlay.games;
    let known = games.iter().position(|game| game.id == front.id);
    if known == Some(0) && games[0].name == front.name {
        return;
    }
    let off = known.is_some_and(|at| games.remove(at).off);
    games.insert(
        0,
        Game {
            id: front.id.clone(),
            name: front.name.clone(),
            off,
        },
    );
    games.truncate(GAMES);
    keep(&cx!(app));
}

fn keep_left(app: &mut App, part: Part, left: Left) {
    app.layout.overlay.parts.insert(part.key(), left);
    keep(&cx!(app));
}

pub fn keep(cx: &Cx<'_>) {
    cx.keep("overlay", &cx.layout.overlay);
}

/// Turned on without a shortcut to open it, it gets Discord's: Shift and
/// the key under Escape.
pub fn give_shortcut(cx: &mut Cx<'_>) {
    let binds = &mut cx.layout.keybinds;
    if binds
        .iter()
        .any(|binding| binding.action == keybinds::Action::ToggleOverlay)
    {
        return;
    }
    let key = |scancode, name: &str, trigger: &str| keybinds::Key {
        scancode,
        name: name.to_owned(),
        trigger: Some(trigger.to_owned()),
    };
    let id = binds.iter().map(|binding| binding.id).max().unwrap_or(0) + 1;
    binds.push(Binding {
        id,
        action: keybinds::Action::ToggleOverlay,
        enabled: true,
        keys: Shortcut::new(vec![key(42, "Shift", "Shift_L"), key(41, "`", "grave")]),
        plugin: None,
    });
    cx.keep("keybinds", &cx.layout.keybinds);
}

/// After each message: starts or stops watching the window in front, and
/// makes, places or closes the surface as what shows on it asks.
pub fn settle(app: &mut App) -> Task<Message> {
    let on = app.layout.overlay.on && supported();
    if on != app.overlay.watcher.is_some() {
        app.overlay.watcher = on
            .then(|| app.shell.tell.clone())
            .flatten()
            .and_then(|tell| crate::desktop::desktop().watch_front(tell));
        if !on {
            app.overlay.front = None;
            let _closed = set_open(app, false);
        }
    }
    // Its keys type as ever where they wouldn't open it.
    let keys = on && (app.overlay.open || can_open(app));
    if app.overlay.keys != Some(keys) {
        app.overlay.keys = Some(keys);
        crate::desktop::desktop().take_overlay_keys(keys);
    }
    let aside = step_aside(app);
    let shows =
        on && !app.overlay.away && (app.overlay.open || !parts(app).is_empty() || toasts_show(app));
    let Some(id) = app.overlay.window else {
        let made = if shows { make(app) } else { Task::none() };
        return Task::batch([aside, made]);
    };
    if !shows {
        close_menu(app);
        app.overlay.window = None;
        crate::desktop::desktop().release_overlay();
        return Task::batch([aside, window::close(id)]);
    }
    let mut tasks = vec![aside];
    let open = app.overlay.open;
    let mut resized = false;
    let mut part_size = None;
    if let Some(monitor) = app.overlay.monitor {
        let room = if open {
            Room::Monitor
        } else {
            let parts = parts(app)
                .into_iter()
                .map(|part| place_of(app, part, monitor));
            let toasts = toasts_show(app).then(|| place_of(app, Part::Notices, monitor));
            place::around(parts.chain(toasts), monitor).map_or(Room::Monitor, Room::Part)
        };
        if let Room::Part(size) = room {
            part_size = Some(size);
        }
        let had = app.overlay.room.replace(room).unwrap_or(Room::Monitor);
        if had != room {
            resized = true;
            #[cfg(not(windows))]
            tasks.push(match room {
                Room::Monitor => window::maximize(id, true),
                Room::Part(size) => window::resize(id, size),
            });
        }
    }
    let takes_changed = app.overlay.takes != open;
    if takes_changed {
        app.overlay.takes = open;
        #[cfg(not(windows))]
        tasks.push(if open {
            window::disable_mouse_passthrough(id)
        } else {
            window::enable_mouse_passthrough(id)
        });
    }
    #[cfg(windows)]
    if resized || takes_changed {
        let size = part_size.map(|size| [size.width, size.height]);
        tasks.push(
            window::run(id, move |window| {
                crate::desktop::desktop().place_overlay(window, open, size);
            })
            .discard(),
        );
    }
    #[cfg(not(windows))]
    let _ = (resized, part_size);
    Task::batch(tasks)
}

fn toasts_show(app: &App) -> bool {
    !app.overlay.toasts.is_empty() && (app.overlay.open || over_game(app))
}

/// Makes the surface. It opens over the whole monitor in use, with nothing
/// drawn until its size is known, and lets everything through.
fn make(app: &mut App) -> Task<Message> {
    #[cfg_attr(
        not(any(target_os = "linux", windows)),
        allow(unused_mut, reason = "Linux and Windows customize window settings")
    )]
    let mut settings = window::Settings {
        transparent: true,
        decorations: false,
        exit_on_close_request: false,
        #[cfg(windows)]
        visible: false,
        #[cfg(windows)]
        level: window::Level::AlwaysOnTop,
        ..window::Settings::default()
    };
    #[cfg(windows)]
    if let Some(([x, y], [width, height])) = crate::desktop::desktop().overlay_monitor() {
        settings.position = window::Position::Specific(Point::new(x, y));
        settings.size = Size::new(width, height);
    }
    #[cfg(target_os = "linux")]
    {
        APP_ID.clone_into(&mut settings.platform_specific.application_id);
    }
    let (id, opened) = window::open(settings);
    let overlay = &mut app.overlay;
    overlay.window = Some(id);
    overlay.room = None;
    overlay.monitor = None;
    #[cfg(windows)]
    {
        let open = overlay.open;
        overlay.takes = open;
        opened.then(move |id| {
            window::run(id, move |window| {
                crate::desktop::desktop().place_overlay(window, open, None);
            })
            .discard()
        })
    }
    #[cfg(not(windows))]
    {
        overlay.takes = false;
        opened.discard()
    }
}

/// The surface as the tests lay it out, on a monitor of `size`.
#[cfg(test)]
pub(crate) fn laid_out(app: &mut App, size: Size) -> window::Id {
    let _ = settle(app);
    let id = app.overlay.window.expect("the overlay has a surface");
    let _ = app.update(Message::Overlay(Event::Sized(id, size)));
    id
}

#[cfg(test)]
pub(crate) fn place_of_for_test(app: &App, part: Part, monitor: Size) -> Rectangle {
    place_of(app, part, monitor)
}

#[cfg(test)]
pub(crate) fn voice_bottom_for_test(place: Rectangle, monitor: Size) -> bool {
    widgets::voice_bottom(place, monitor)
}

#[cfg(test)]
pub(crate) fn voice_right_for_test(place: Rectangle, monitor: Size) -> bool {
    widgets::voice_right(place, monitor)
}

/// The desktop closed the surface: its monitor went.
pub fn closed(app: &mut App, id: window::Id) {
    if is(app, id) {
        close_menu(app);
        app.overlay.window = None;
        app.overlay.open = false;
        crate::desktop::desktop().release_overlay();
    }
}
