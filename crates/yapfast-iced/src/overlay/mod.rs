//! Game Overlay, as Discord's client shows over a game: who is in the call,
//! streams and cameras, the conversation, the soundboard and new messages,
//! each a widget with its own place on the monitor.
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
//! - `widgets.rs`, how they look.
//!
//! The surface is there only while something shows on it, and open covers
//! the monitor. Closed it's no larger than the pinned widgets, as the
//! compositor blends all of it over each of the game's frames.

pub mod place;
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
    chat::{Alert, Picture},
    keybinds::{self, Binding, Shortcut},
};

use crate::{
    app::{App, Message},
    call::{Focus, popout, stage},
    ctx::{Cx, cx},
    desktop::Front,
};
pub use place::Hold;

pub use widgets::view;

/// The application ID of the overlay's window, by which `vendor/winit`
/// makes it a layer surface; compositors' rules may name it.
pub const APP_ID: &str = "yapfast-overlay";
/// The message field's id.
const FIELD: &str = "overlay-message";
/// How long a new message shows, and the most shown at once.
const TOAST_LASTS: Duration = Duration::from_secs(6);
const TOASTS: usize = 3;
/// The games settings list, the last played first kept.
const GAMES: usize = 40;

/// A widget of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// Who is in the call.
    Voice,
    /// The conversation open in Yapfast.
    Chat,
    Sounds,
    /// A stream or camera, by the number its place is kept under.
    Tile(usize),
}

impl Part {
    /// The widgets the bar opens and closes, which stay as they were from
    /// one start to the next.
    pub const KEPT: [Self; 3] = [Self::Voice, Self::Chat, Self::Sounds];

    /// Its name in `layout.json`.
    fn key(self) -> String {
        match self {
            Self::Voice => "voice".to_owned(),
            Self::Chat => "chat".to_owned(),
            Self::Sounds => "sounds".to_owned(),
            Self::Tile(number) => format!("tile{number}"),
        }
    }

    fn least(self) -> Size {
        match self {
            Self::Voice => Size::new(180.0, 80.0),
            Self::Chat => Size::new(260.0, 200.0),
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
                Size::new(260.0, 360.0),
            ),
            // Beside the voice list.
            Self::Chat => (
                Point::new(margin * 2.0 + 260.0, monitor.height - 420.0 - margin),
                Size::new(380.0, 420.0),
            ),
            Self::Sounds => (
                Point::new(
                    (monitor.width - crate::call::SOUNDBOARD_WIDTH) / 2.0,
                    monitor.height - 560.0,
                ),
                Size::new(crate::call::SOUNDBOARD_WIDTH, 440.0),
            ),
            Self::Tile(number) => {
                let width = (monitor.width * 0.22).clamp(320.0, 640.0).round();
                let height = (width * 9.0 / 16.0).round();
                let step = height + place::HEADER + margin;
                let rows = (((monitor.height - under) / step) as usize).max(1);
                (
                    Point::new(
                        monitor.width - (width + margin) * (number / rows + 1) as f32,
                        under + step * (number % rows) as f32,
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
    /// New messages show over the game.
    pub messages: bool,
    /// Only those speaking show while the overlay is closed.
    pub speaking_only: bool,
    pub parts: BTreeMap<String, Left>,
    /// Each widget's place, for each size of monitor, as `x y width height`.
    pub places: BTreeMap<String, BTreeMap<String, [f32; 4]>>,
    pub games: Vec<Game>,
}

/// The least and the usual opacity.
pub const OPACITY_LEAST: u8 = 20;
pub const OPACITY: u8 = 80;

impl Default for Kept {
    fn default() -> Self {
        Self {
            on: false,
            opacity: OPACITY,
            messages: true,
            speaking_only: false,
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
        }
    }
}

impl Kept {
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

/// A stream or camera on the overlay, until its call ends.
#[derive(Clone, Debug)]
pub struct Tile {
    pub number: usize,
    pub shows: Focus,
    pub pinned: bool,
    /// The overlay asked for the stream, so closing the tile stops it.
    asked: bool,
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

/// Where the surface is on its monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Room {
    Monitor,
    Part(Rectangle),
}

#[derive(Default)]
pub struct Overlay {
    /// The surface, while there is one, and whether it takes the pointer
    /// and the keyboard.
    window: Option<window::Id>,
    takes: bool,
    /// The monitor's size, once the surface covered it, and where the
    /// surface was put last and before.
    monitor: Option<Size>,
    rooms: Option<[Room; 2]>,
    /// Opened with the shortcut.
    pub open: bool,
    /// The window in front, while the desktop tells which it is.
    front: Option<Front>,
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
    /// A stream or camera put on the overlay, or taken off.
    Tile(Focus),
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
    Chosen(String),
    /// Another channel's call.
    Join(String),
    /// Sharing the screen starts in Yapfast's window, as the desktop's own
    /// dialog would open under the overlay.
    Share,
    /// Someone right clicked, by the call's room and their id, on a stream
    /// or camera of theirs if one's given.
    Person(String, String, Option<Focus>, Point),
    /// Yapfast's own window, or its settings of the overlay.
    OpenYapfast,
}

/// Escape, whether or not a field took it.
pub fn keys() -> iced::Subscription<Message> {
    use iced::keyboard::{Event as Keyboard, Key, key::Named};
    iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(Keyboard::KeyPressed {
            key: Key::Named(Named::Escape),
            repeat: false,
            ..
        }) => Some(Message::Overlay(Event::Escape)),
        _ => None,
    })
}

/// Whether this desktop can show the overlay: Wayland with wlr-layer-shell,
/// which GNOME's hasn't, or X11 with a compositor.
pub fn supported() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(all(target_os = "linux", not(test)))]
    {
        winit::platform::wayland::layer_shell_available()
            || winit::platform::x11::over_games_available()
    }
    #[cfg(not(any(target_os = "linux", test)))]
    {
        false
    }
}

/// Names the overlay's windows to `vendor/winit`, before any window opens.
pub fn prepare() {
    #[cfg(target_os = "linux")]
    {
        winit::platform::wayland::set_layer_shell_app_id(APP_ID);
        winit::platform::x11::set_over_games_app_id(APP_ID);
    }
}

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

    /// Where the surface starts on its monitor when it's laid out at
    /// `size`: for a moment after it's asked to change it still has the
    /// room it had.
    fn origin(&self, size: Size) -> Point {
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        let fits = |room: &Room| match room {
            Room::Monitor => self
                .monitor
                .is_none_or(|m| near(m.width, size.width) && near(m.height, size.height)),
            Room::Part(area) => near(area.width, size.width) && near(area.height, size.height),
        };
        match self.rooms.iter().flatten().find(|room| fits(room)) {
            Some(Room::Part(area)) => area.position(),
            _ => Point::ORIGIN,
        }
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
            Part::Chat | Part::Tile(_) => true,
        };
        left.shown && filled && (overlay.open || left.pinned)
    });
    let tiles = overlay
        .tiles
        .iter()
        .filter(|tile| overlay.open || (tile.pinned && films(app, &tile.shows)))
        .map(|tile| Part::Tile(tile.number));
    let mut parts: Vec<_> = kept.chain(tiles).collect();
    // Those never held stay under, in the order above.
    parts.sort_by_key(|part| overlay.raised.iter().position(|raised| raised == part));
    parts
}

/// Whether a tile has a picture: over a game, someone's camera turned off
/// would only be in the way.
fn films(app: &App, shows: &Focus) -> bool {
    let Focus::Person(user) = shows else {
        return true;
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
    match &app.overlay.drag {
        Some(drag) if drag.part == part => drag.now,
        _ => app.layout.overlay.place(part, monitor),
    }
}

fn pinned(app: &App, part: Part) -> bool {
    match app.overlay.tile(part) {
        Some(tile) => tile.pinned,
        None => app.layout.overlay.left(part).pinned,
    }
}

/// Where new messages show.
fn toasts_place(monitor: Size) -> Rectangle {
    let size = widgets::TOASTS_ROOM;
    Rectangle::new(
        Point::new(
            monitor.width - size.width - place::MARGIN,
            monitor.height - size.height - place::MARGIN,
        ),
        size,
    )
}

/// The streams and cameras showing on the overlay, and each one's size in
/// pixels, for the frames to be made (`call::stage::place_videos`).
pub(crate) fn pictures(app: &App) -> Vec<(&Focus, (u32, u32))> {
    let Some(monitor) = app.overlay.monitor else {
        return Vec::new();
    };
    parts(app)
        .into_iter()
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
            return set_open(app, open);
        }
        Event::Close => return set_open(app, false),
        Event::Escape => {
            if app.win.menu.take().is_none() {
                return set_open(app, false);
            }
        }
        Event::Sized(id, size) => {
            if app.overlay.window == Some(id) {
                // It opens over the whole monitor, which nothing else tells
                // the size of.
                if matches!(app.overlay.rooms, None | Some([Room::Monitor, _]))
                    && app.overlay.monitor != Some(size)
                {
                    app.overlay.monitor = Some(size);
                    app.overlay.rooms = Some([Room::Monitor; 2]);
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
        }
        Event::Show(part) => match part {
            Part::Tile(number) => return close_tile(app, number),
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
                    return Task::batch([app.sync(), operation::focus(FIELD)]);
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
            return open_tile(app, shows);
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
                let Rectangle {
                    x,
                    y,
                    width,
                    height,
                } = drag.now;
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
                app.client.dispatch(Action::OpenChat(toast.room));
                let left = Left {
                    shown: true,
                    ..app.layout.overlay.left(Part::Chat)
                };
                keep_left(app, Part::Chat, left);
                return Task::batch([app.sync(), operation::focus(FIELD)]);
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
        Event::Choose => app.overlay.choosing = !app.overlay.choosing,
        Event::Chosen(room) => {
            app.overlay.choosing = false;
            app.overlay.draft.clear();
            app.client.dispatch(Action::OpenChat(room));
            return app.sync();
        }
        Event::Join(room) => {
            return Task::done(Message::Call(crate::call::Event::Join(room)));
        }
        Event::Share => {
            let closed = set_open(app, false);
            let window = app.open_window();
            let share = crate::call::Event::Open(crate::call::Popup::Share);
            return Task::batch([closed, window.chain(Task::done(Message::Call(share)))]);
        }
        Event::Person(room, user, tile, at) => {
            let place = app.overlay.window.zip(app.overlay.monitor);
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
    app.overlay.drag = None;
    app.overlay.choosing = false;
    close_menu(app);
    stage::place_videos(app);
    if open {
        app.overlay.toasts.clear();
        if app.layout.overlay.left(Part::Sounds).shown {
            crate::call::load_sound_pictures(app);
            return app.sync();
        }
    }
    Task::none()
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
    let Some(drag) = &mut app.overlay.drag else {
        return;
    };
    let by = at - *drag.from.get_or_insert(at);
    drag.now = match drag.hold {
        Hold::Move => place::moved(drag.was, by, &others, monitor),
        Hold::Resize => {
            let shaped = matches!(drag.part, Part::Tile(_));
            place::resized(drag.was, by, drag.part.least(), shaped, monitor)
        }
    };
}

fn open_tile(app: &mut App, shows: Focus) -> Task<Message> {
    let number = (0..)
        .find(|number| app.overlay.tiles.iter().all(|tile| tile.number != *number))
        .unwrap_or_default();
    let watch = match &shows {
        Focus::Stream(user) => {
            let watching = &app.client.state().voice.watching;
            (!watching.iter().any(|watching| &watching.user == user)).then(|| user.clone())
        }
        _ => None,
    };
    app.overlay.tiles.push(Tile {
        number,
        shows,
        // Put there to be seen while playing.
        pinned: true,
        asked: watch.is_some(),
    });
    raise(app, Part::Tile(number));
    stage::place_videos(app);
    if let Some(user) = watch {
        app.client.dispatch(Action::WatchAlongside(user));
        return app.sync();
    }
    Task::none()
}

fn close_tile(app: &mut App, number: usize) -> Task<Message> {
    let Some(at) = app
        .overlay
        .tiles
        .iter()
        .position(|tile| tile.number == number)
    else {
        return Task::none();
    };
    let tile = app.overlay.tiles.remove(at);
    stage::place_videos(app);
    if let (true, Focus::Stream(user)) = (tile.asked, tile.shows) {
        return crate::call::update(app, crate::call::Event::StopWatching(user));
    }
    Task::none()
}

/// The call changed: the tiles of those who left or stopped go.
pub fn call_changed(app: &mut App) {
    let gone: Vec<usize> = app
        .overlay
        .tiles
        .iter()
        .filter(|tile| !popout::shows(app, &tile.shows))
        .map(|tile| tile.number)
        .collect();
    if !gone.is_empty() {
        app.overlay
            .tiles
            .retain(|tile| !gone.contains(&tile.number));
    }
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
            app.overlay.open = false;
        }
    }
    let shows = on && (app.overlay.open || !parts(app).is_empty() || toasts_show(app));
    let Some(id) = app.overlay.window else {
        return if shows { make(app) } else { Task::none() };
    };
    if !shows {
        close_menu(app);
        app.overlay.window = None;
        return window::close(id);
    }
    let mut tasks = Vec::new();
    let open = app.overlay.open;
    if let Some(monitor) = app.overlay.monitor {
        let room = if open {
            Room::Monitor
        } else {
            let parts = parts(app)
                .into_iter()
                .map(|part| place_of(app, part, monitor));
            let toasts = toasts_show(app).then(|| toasts_place(monitor));
            place::around(parts.chain(toasts)).map_or(Room::Monitor, Room::Part)
        };
        let rooms = app.overlay.rooms.get_or_insert([Room::Monitor; 2]);
        if rooms[0] != room {
            *rooms = [room, rooms[0]];
            tasks.push(match room {
                Room::Monitor => window::maximize(id, true),
                Room::Part(area) => Task::batch([
                    window::move_to(id, area.position()),
                    window::resize(id, area.size()),
                ]),
            });
        }
    }
    if app.overlay.takes != open {
        app.overlay.takes = open;
        tasks.push(if open {
            window::disable_mouse_passthrough(id)
        } else {
            window::enable_mouse_passthrough(id)
        });
    }
    Task::batch(tasks)
}

fn toasts_show(app: &App) -> bool {
    !app.overlay.toasts.is_empty() && (app.overlay.open || over_game(app))
}

/// Makes the surface. It opens over the whole monitor in use, with nothing
/// drawn until its size is known, and lets everything through.
fn make(app: &mut App) -> Task<Message> {
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut settings = window::Settings {
        transparent: true,
        decorations: false,
        exit_on_close_request: false,
        ..window::Settings::default()
    };
    #[cfg(target_os = "linux")]
    {
        APP_ID.clone_into(&mut settings.platform_specific.application_id);
    }
    let (id, opened) = window::open(settings);
    let overlay = &mut app.overlay;
    overlay.window = Some(id);
    overlay.takes = false;
    overlay.rooms = None;
    overlay.monitor = None;
    opened.discard()
}

/// The surface as the tests lay it out, on a monitor of `size`.
#[cfg(test)]
pub(crate) fn laid_out(app: &mut App, size: Size) -> window::Id {
    let _ = settle(app);
    let id = app.overlay.window.expect("the overlay has a surface");
    let _ = app.update(Message::Overlay(Event::Sized(id, size)));
    id
}

/// The desktop closed the surface: its monitor went.
pub fn closed(app: &mut App, id: window::Id) {
    if is(app, id) {
        close_menu(app);
        app.overlay.window = None;
        app.overlay.open = false;
    }
}
