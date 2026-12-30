//! A call's tile popped out into a window of its own, as Discord's client
//! pops one out from its menu (Pop Out Stream, Pop Out Video, Pop Out
//! User): the window shows that one tile and nothing else of the call,
//! named by whose it is, with Stay On Top and Return to Yapfast at its
//! corner under the pointer and, over a stream, its zoom. The call stays
//! in Yapfast's window without that tile. The window closes with its
//! tile (they leave, the stream ends) or the call, or by its Return or its
//! own close, and the tile is back in the call.

use iced::{
    Alignment, Color, Element, Length, Point, Size, Task, Vector,
    widget::{Space, column, container, row, stack},
    window,
};
use yapfast_core::{
    application::Action,
    i18n::{self, tr},
    voice::SharePhase,
};

use crate::{
    app::{App, Message},
    call::{
        Event, Focus, previews,
        stage::{self, OWN_SCREEN},
    },
    media_zoom::StreamZoom,
    pictures::Icon,
    tile::{self, NOTE, Tile},
};

/// The size a pop-out opens at, as Discord's (854 by 480), and the least
/// it may be made.
pub const OPENS: Size = Size::new(854.0, 480.0);
const LEAST: Size = Size::new(320.0, 180.0);

/// A tile in a window of its own.
pub struct Popout {
    pub id: window::Id,
    /// The tile it shows, which the call's stage leaves out.
    pub tile: Focus,
    /// Kept over other windows (Stay On Top).
    pub on_top: bool,
    /// Its stream's zoom, its own.
    pub zoom: StreamZoom,
    /// The pointer is over it: its buttons show.
    pub pointed: bool,
    /// Its room as last laid out: what its camera's frames are made at,
    /// and what a menu opened in it is kept inside.
    pub size: Size,
}

impl Popout {
    /// Its room in the window's pixels, as frames are made.
    pub fn pixels(&self, scale: f32) -> (u32, u32) {
        let side = |length: f32| ((length * scale).round() as u32).max(2);
        (side(self.size.width), side(self.size.height))
    }
}

/// The pop-out showing in window `id`.
pub fn find(app: &App, id: window::Id) -> Option<&Popout> {
    app.call.popouts.iter().find(|popout| popout.id == id)
}

pub(super) fn find_mut(app: &mut App, id: window::Id) -> Option<&mut Popout> {
    app.call.popouts.iter_mut().find(|popout| popout.id == id)
}

/// A tile as a menu row's key, and back.
pub fn key(tile: &Focus) -> String {
    match tile {
        Focus::OwnScreen => "own".to_owned(),
        Focus::Stream(id) => format!("stream:{id}"),
        Focus::Person(id) => format!("person:{id}"),
    }
}

pub fn tile_of_key(key: &str) -> Option<Focus> {
    if key == "own" {
        return Some(Focus::OwnScreen);
    }
    if let Some(id) = key.strip_prefix("stream:") {
        return Some(Focus::Stream(id.to_owned()));
    }
    key.strip_prefix("person:")
        .map(|id| Focus::Person(id.to_owned()))
}

/// The tile menu's row, in Discord's words: a stream's, a camera's, or
/// someone's without one.
pub fn pop_out_label(app: &App, tile: &Focus) -> &'static str {
    match tile {
        Focus::OwnScreen | Focus::Stream(_) => tr("Pop Out Stream"),
        Focus::Person(id) => {
            let filming = app
                .client
                .state()
                .voice
                .participants
                .iter()
                .any(|person| &person.id == id && stage::camera_shown(app, person));
            if filming {
                tr("Pop Out Video")
            } else {
                tr("Pop Out User")
            }
        }
    }
}

/// Pops `tile` out into a window of its own, or brings its window forward
/// if it's out already. Shown large in the call, it no longer is; a
/// stream not watched is watched, beside any others, as Discord's client
/// pops a stream out.
pub(super) fn open(app: &mut App, tile: Focus) -> Task<Message> {
    if let Some(popout) = app.call.popouts.iter().find(|popout| popout.tile == tile) {
        return window::gain_focus(popout.id);
    }
    if app.call.focus.as_ref() == Some(&tile) {
        app.call.focus = None;
        app.call.full = false;
        app.call.stream_zoom = StreamZoom::default();
    }
    let (id, opened) = window::open(window::Settings {
        size: OPENS,
        min_size: Some(LEAST),
        exit_on_close_request: false,
        icon: app.window_icon(),
        ..window::Settings::default()
    });
    let watch = match &tile {
        Focus::Stream(user)
            if !app
                .client
                .state()
                .voice
                .watching
                .iter()
                .any(|watching| &watching.user == user) =>
        {
            Some(user.clone())
        }
        _ => None,
    };
    app.call.popouts.push(Popout {
        id,
        tile,
        on_top: false,
        zoom: StreamZoom::default(),
        pointed: false,
        size: OPENS,
    });
    let opened = opened.map(|id| Message::Shell(crate::shell::Event::Opened(id)));
    if let Some(user) = watch {
        app.client.dispatch(Action::WatchAlongside(user));
        return Task::batch([opened, app.sync()]);
    }
    stage::place_videos(app);
    opened
}

/// The pop-out's window closed by Yapfast: Return, its close button, or
/// its tile gone.
pub(crate) fn close(app: &mut App, id: window::Id) -> Task<Message> {
    closed(app, id);
    window::close(id)
}

/// The pop-out's window gone: its tile back in the call, and a menu open
/// in it gone too.
pub(crate) fn closed(app: &mut App, id: window::Id) {
    let before = app.call.popouts.len();
    app.call.popouts.retain(|popout| popout.id != id);
    if app.call.popouts.len() == before {
        return;
    }
    if app
        .win
        .menu
        .as_ref()
        .is_some_and(|menu| menu.window.is_some_and(|(window, _)| window == id))
    {
        app.win.menu = None;
    }
    stage::place_videos(app);
}

/// The pop-outs whose tiles went (they left, their stream ended, the call
/// did) close, as Discord's do.
pub(super) fn close_gone(app: &mut App) -> Task<Message> {
    let mut closing = Vec::new();
    while let Some(id) = gone(app) {
        closing.push(close(app, id));
    }
    Task::batch(closing)
}

/// A pop-out whose tile went.
fn gone(app: &App) -> Option<window::Id> {
    app.call
        .popouts
        .iter()
        .find(|popout| !shows(app, &popout.tile))
        .map(|popout| popout.id)
}

/// The call still has what `tile` shows.
pub(crate) fn shows(app: &App, tile: &Focus) -> bool {
    let voice = &app.client.state().voice;
    voice.active()
        && match tile {
            Focus::OwnScreen => voice.sharing.is_some(),
            Focus::Stream(id) => voice
                .participants
                .iter()
                .any(|person| &person.id == id && person.streaming && !person.local),
            Focus::Person(id) => voice.participants.iter().any(|person| &person.id == id),
        }
}

/// Stay On Top, or Remove From Top.
pub(super) fn on_top(app: &mut App, id: window::Id) -> Task<Message> {
    let Some(popout) = find_mut(app, id) else {
        return Task::none();
    };
    popout.on_top = !popout.on_top;
    let level = if popout.on_top {
        window::Level::AlwaysOnTop
    } else {
        window::Level::Normal
    };
    window::set_level(id, level)
}

/// The window's title, as Discord's: their name, or their stream's.
pub fn title(app: &App, id: window::Id) -> String {
    if app
        .ctx()
        .privacy
        .covers(crate::privacy::Detail::DisplayNames)
    {
        return "Yapfast".to_owned();
    }
    let voice = &app.client.state().voice;
    let name_of = |found: Option<&yapfast_core::voice::Participant>| {
        found.map(|person| {
            app.layout
                .display_name(app.client.state(), &person.person, &person.user)
                .to_owned()
        })
    };
    let named = find(app, id).and_then(|popout| match &popout.tile {
        Focus::OwnScreen => name_of(voice.participants.iter().find(|person| person.local))
            .map(|name| i18n::fill(tr("{}'s Stream"), &[&name])),
        Focus::Stream(user) => name_of(voice.participants.iter().find(|person| &person.id == user))
            .map(|name| i18n::fill(tr("{}'s Stream"), &[&name])),
        Focus::Person(user) => name_of(voice.participants.iter().find(|person| &person.id == user)),
    });
    named.unwrap_or_else(|| "Yapfast".to_owned())
}

/// The window's view: its tile filling it, and a menu opened in it.
pub fn view(app: &App, id: window::Id) -> Element<'_, Message> {
    let Some(popout) = find(app, id) else {
        return Space::new().into();
    };
    let tile = iced::widget::responsive(move |size| tile_view(app, popout, size));
    let tile = iced::widget::sensor(tile)
        .on_show(move |size| Message::Call(Event::PopoutResized(id, size)))
        .on_resize(move |size| Message::Call(Event::PopoutResized(id, size)));
    let mut layers = stack![
        container(tile)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| crate::style::fill(Color::BLACK))
    ];
    if let Some(menu) = app.win.menu.as_ref()
        && menu.window.is_some_and(|(window, _)| window == id)
        && let Some(menu) = crate::menus::view(menu, app.ctx())
    {
        layers = layers
            .push(crate::controls::outside_menu(Message::Menu(
                crate::menus::Event::Close,
            )))
            .push(menu);
    }
    layers.width(Length::Fill).height(Length::Fill).into()
}

/// The tile at `size`, the window's room: as the stage's, square to the
/// window's edges.
fn tile_view<'a>(app: &'a App, popout: &'a Popout, size: Size) -> Element<'a, Message> {
    let theme = &app.theme;
    let look = app.look();
    let voice = &app.client.state().voice;
    let id = popout.id;
    let person_of = |user: &str| voice.participants.iter().find(|person| person.id == user);
    // A stream's picture, closer with the wheel and the zoom controls.
    let stream = |key: &str| {
        let framed = stage::zoomed_frame(app, key, None, popout.zoom)?;
        Some(popout.zoom.view(
            framed,
            move |notches, at| Message::Call(Event::PopoutZoom(id, notches, at)),
            move |by: Vector| Message::Call(Event::PopoutPan(id, by)),
            None,
        ))
    };
    let mut zooms = false;
    let mut viewers = None;
    let mut streamer = None;
    let mut on_press = None;
    let (tile, right) = match &popout.tile {
        Focus::OwnScreen => {
            let sharing = voice.sharing.as_ref();
            let live = sharing.is_some_and(|sharing| sharing.phase == SharePhase::Live);
            let status = stage::own_screen_status(app);
            let framed = stream(OWN_SCREEN);
            zooms = framed.is_some();
            let note = (!live && framed.is_some()).then_some(status);
            viewers =
                sharing.and_then(|sharing| stage::stream_viewers(app, &sharing.viewers, None));
            let content = framed.unwrap_or_else(|| stage::own_screen_note(app, size.height));
            if app.call.hide_own_screen {
                on_press = Some(Message::Call(Event::ToggleOwnScreen));
            }
            let local = voice.participants.iter().find(|person| person.local);
            (
                Tile::new(size, content, Some(Color::BLACK)).chip(tile::chip(
                    look,
                    Vec::new(),
                    tr("Your screen"),
                    live,
                    note,
                )),
                local.map(|person| person.id.clone()),
            )
        }
        Focus::Stream(user) => {
            let person = person_of(user);
            let name = person.map_or("", |person| {
                app.layout
                    .display_name(app.client.state(), &person.person, &person.user)
            });
            let content = match voice
                .watching
                .iter()
                .find(|watching| &watching.user == user)
            {
                Some(watching) => {
                    streamer = person;
                    viewers = stage::stream_viewers(app, &watching.viewers, Some(&watching.user));
                    let framed = stream(&stage::stream_key(user));
                    zooms = framed.is_some();
                    framed.unwrap_or_else(|| {
                        tile::note(look, None, stage::watch_status(app, watching))
                    })
                }
                // Not watched (stopped elsewhere): a click watches it, as
                // Discord's pop-out does.
                None => {
                    on_press = Some(Message::Call(Event::WatchAlongside(user.clone())));
                    let offer = container(
                        column![
                            look.glyph(Icon::ScreenShare, 30, NOTE),
                            tile::pill(tr("Watch Stream"), theme.danger, theme.on_danger),
                        ]
                        .spacing(10)
                        .align_x(Alignment::Center),
                    )
                    .center(Length::Fill);
                    match previews::picture(app, user, size) {
                        Some(picture) => stack![previews::ground(picture, size, 0.0), offer].into(),
                        None => offer.into(),
                    }
                }
            };
            (
                Tile::new(size, content, Some(Color::BLACK)).chip(app.ctx().cover(
                    crate::privacy::Detail::DisplayNames,
                    tile::chip(
                        look,
                        vec![(Icon::ScreenShare, Color::WHITE)],
                        name,
                        true,
                        None,
                    ),
                )),
                Some(user.clone()),
            )
        }
        Focus::Person(user) => {
            let Some(person) = person_of(user) else {
                return Space::new().into();
            };
            let name = app
                .layout
                .display_name(app.client.state(), &person.person, &person.user);
            let filmed = stage::camera_shown(app, person)
                .then(|| stage::frame(app, &person.id, None))
                .flatten();
            let (content, ground) = match filmed {
                Some(filmed) => (filmed, Color::BLACK),
                None => {
                    let side = (size.height * 0.3).clamp(40.0, 160.0).round();
                    let opacity = if person.connected { 1.0 } else { 0.5 };
                    let avatar = app.ctx().avatar_animated(
                        person.avatar.as_deref(),
                        name,
                        side,
                        side / 2.0,
                        opacity,
                        stage::speaking(person),
                    );
                    (container(avatar).center(Length::Fill).into(), theme.raised)
                }
            };
            let mut marks = Vec::new();
            if person.speaking_blocked || (person.muted && !person.deafened) {
                marks.push((Icon::MicOff, theme.danger));
            }
            if person.deafened {
                marks.push((Icon::HeadphoneOff, theme.danger));
            }
            let said = stage::status(person);
            let note = (![tr("Muted"), tr("Deafened"), tr("Speaking"), tr("Listening")]
                .contains(&said))
            .then_some(said);
            (
                Tile::new(size, content, Some(ground))
                    .ring(stage::speaking(person).then_some(theme.live))
                    .chip(app.ctx().cover(
                        crate::privacy::Detail::DisplayNames,
                        tile::chip_in(
                            look,
                            marks,
                            name,
                            stage::call_name_font(app, &person.person),
                            false,
                            note,
                            None,
                        ),
                    )),
                Some(person.id.clone()),
            )
        }
    };
    let mut tile = tile.square();
    let held = streamer.is_some_and(|person| stage::volume_open(app, &person.person));
    let zoom = zooms.then_some(popout.zoom);
    let volume = streamer.map(|person| stage::volume_room(app, person, size.width, 2, zoom));
    if let Some(viewers) = viewers {
        tile = tile.top_right(match volume {
            Some((_, true)) => Space::new().into(),
            _ => viewers,
        });
    }
    // Under the pointer, as Discord's: a stream's volume, its zoom, Stay On
    // Top and Return.
    if popout.pointed || held {
        if let (Some(person), Some((room, _))) = (streamer, volume) {
            let pointed = popout.pointed;
            tile = tile.top_right(stage::volume_control(app, &person.person, room, pointed));
        }
        if zooms {
            tile = tile.top_right(stage::zoom_controls(app, popout.zoom, Some(id)));
        }
        let (icon, label) = if popout.on_top {
            (Icon::PinOff, tr("Remove From Top"))
        } else {
            (Icon::Pin, tr("Stay On Top"))
        };
        tile = tile.top_right(
            row![
                tile::glass_button(look, icon, label, Message::Call(Event::PopoutOnTop(id))),
                tile::glass_button(
                    look,
                    Icon::WindowReturn,
                    tr("Return to Yapfast"),
                    Message::Call(Event::PopoutReturn(id)),
                ),
            ]
            .spacing(8)
            .into(),
        );
    }
    if let (Some(user), Some(room)) = (right, voice.room.clone()) {
        tile = tile.on_right(move |at: Point| {
            Message::Call(Event::PopoutMenu(id, room.clone(), user.clone(), at))
        });
    }
    if let Some(on_press) = on_press {
        tile = tile.on_press(on_press);
    }
    tile.on_point(
        Message::Call(Event::PopoutPoint(id, true)),
        Message::Call(Event::PopoutPoint(id, false)),
    )
    .into()
}
