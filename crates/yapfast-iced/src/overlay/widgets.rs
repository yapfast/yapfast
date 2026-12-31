//! How the overlay looks: its widgets, the bar each is dragged by, the bar
//! of actions and new messages, in Yapfast's theme.

use std::sync::Arc;

use iced::{
    Alignment, Color, Element, Length, Point, Rectangle, Size,
    widget::{
        Space, button, column, container, image, mouse_area, pin, responsive, row, sensor, stack,
        text, tooltip,
    },
};
use yapfast_core::{
    i18n::{self, tr},
    voice,
};

use super::{
    CHAT_SEARCH, Event, FIELD, Part, Toast, marked_corner, offers, over_game, parts, pinned, place,
    place_of, recent, recent::Recent,
};
use crate::{
    app::{App, Message},
    call::{Focus, Popup, previews, stage},
    controls::{self, lights},
    elide::elide,
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    pictures::{Face, Icon},
    privacy::Detail,
    style::{self, faded},
    theme::rgb,
    widgets::RightPress,
};
use place::{Corner, Hold};

/// The room new messages take until it's resized.
pub const TOASTS_ROOM: Size = Size::new(340.0, 3.0 * (TOAST + 8.0));
pub const TOAST: f32 = 68.0;
/// How dark the game gets while the overlay is open.
const DIM: Color = Color::from_rgba(0.0, 0.0, 0.0, 0.55);
/// The most conversations to choose from.
const CONVERSATIONS: usize = 60;
/// The most messages the conversation shows.
pub const MESSAGES: usize = 40;
/// The chat's strip of conversations, and an icon on it.
const STRIP: f32 = 60.0;
const TILE: f32 = 40.0;
/// Someone in the call: their picture with the ring round it, and the room
/// they take in the list.
const FACE: f32 = 36.0;
const PERSON: f32 = 44.0;
/// Round what the dashes frame.
const FRAME: f32 = 6.0;

fn send(event: Event) -> Message {
    Message::Overlay(event)
}

/// The surface: nothing until the monitor's size is known, then what shows
/// where it goes. Until the surface has grown over the monitor it shows what
/// it did closed.
pub fn view(app: &App, id: iced::window::Id) -> Element<'_, Message> {
    let board = responsive(move |size| match app.overlay.monitor {
        // A widget hears of a press in its own space, so where it was on the
        // surface is noted here.
        Some(monitor) => RightPress::spot(
            board(app, monitor, app.overlay.spread(size)),
            app.ctx().pressed,
        )
        .into(),
        None => Space::new().into(),
    });
    sensor(board)
        .on_show(move |size| send(Event::Sized(id, size)))
        .on_resize(move |size| send(Event::Sized(id, size)))
        .into()
}

fn board(app: &App, monitor: Size, open: bool) -> Element<'_, Message> {
    let mut layers = stack![].width(Length::Fill).height(Length::Fill);
    if open {
        layers = layers.push(
            // Takes what falls beside the widgets, so none of it lights
            // anything up under it.
            mouse_area(
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(|_| style::fill(DIM)),
            )
            .on_press(Message::Nothing),
        );
    }
    let shown = parts(app).into_iter();
    for part in shown.filter(|part| open || pinned(app, *part)) {
        let place = place_of(app, part, monitor);
        let mut shown = widget(app, part, place, monitor);
        if open {
            // What nothing in it takes a press on drags it, as its header does.
            shown = mouse_area(container(shown).width(Length::Fill).height(Length::Fill))
                .on_press(send(Event::Grab(part, Hold::Move)))
                .interaction(iced::mouse::Interaction::Grab)
                .into();
        }
        layers = layers.push(put(place, shown));
        if open {
            // A stream's card says whose it is itself.
            if !offers(app, part) {
                let bar = Rectangle {
                    y: place.y - place::HEADER,
                    height: place::HEADER,
                    ..place
                };
                layers = layers.push(put(bar, header(app, part)));
            }
            let marked = marked_corner(app, part, place, monitor);
            for corner in Corner::ALL {
                let mark = corner == marked;
                let side = if mark { 18.0 } else { 12.0 };
                let held = corner.square(place, side);
                layers = layers.push(put(held, grip(app, part, corner, mark)));
            }
        }
    }
    if !open && !app.overlay.toasts.is_empty() && over_game(app) {
        layers = layers.push(put(place_of(app, Part::Notices, monitor), toasts(app)));
    }
    if open {
        layers = layers.push(
            container(actions(app))
                .center_x(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::End)
                .padding(place::MARGIN),
        );
        if let Some(menu) = app.win.menu.as_ref()
            && menu
                .window
                .is_some_and(|(window, _)| super::is(app, window))
            && let Some(menu) = crate::menus::view(menu, app.ctx())
        {
            layers = layers
                .push(controls::outside_menu(Message::Menu(
                    crate::menus::Event::Close,
                )))
                .push(menu);
        }
        if let Some(popup) = crate::call::call_popup_view(app.ctx(), monitor.width) {
            // Settings are in Yapfast's window, under the overlay.
            let popup = popup.map(|message| match message {
                Message::Settings(event) => match *event {
                    crate::settings::Event::Open(section) => send(Event::Settings(section)),
                    event => crate::app::settings(event),
                },
                message => message,
            });
            layers = layers
                .push(controls::outside_menu(Message::Call(
                    crate::call::Event::Close,
                )))
                .push(popup);
        }
        // While a widget is held, the pointer is the drag's wherever it is.
        if app.overlay.drag.is_some() {
            layers = layers.push(
                mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                    .on_move(|at| send(Event::Drag(at)))
                    .on_release(send(Event::Drop))
                    .interaction(iced::mouse::Interaction::Grabbing),
            );
        }
    }
    layers.into()
}

/// `element` at `place` on the monitor.
fn put(place: Rectangle, element: Element<'_, Message>) -> Element<'_, Message> {
    pin(container(element).width(place.width).height(place.height))
        .x(place.x)
        .y(place.y)
        .into()
}

/// How solid grounds are: whole while the overlay is open.
fn solid(app: &App) -> f32 {
    if app.overlay.open {
        0.96
    } else {
        f32::from(app.layout.overlay.opacity) / 100.0
    }
}

fn name_of(app: &App, part: Part) -> String {
    match part {
        Part::Voice => {
            let voice = &app.client.state().voice;
            if voice.active() {
                voice.name.clone()
            } else {
                tr("Voice channels").to_owned()
            }
        }
        Part::Chat => room(app).map_or_else(
            || tr("Messages").to_owned(),
            |room| {
                if room.direct {
                    room.name.clone()
                } else {
                    format!("#{}", room.name)
                }
            },
        ),
        Part::Friends => tr("Friends").to_owned(),
        Part::Sounds => tr("Soundboard").to_owned(),
        Part::Notices => tr("Notifications").to_owned(),
        Part::Tile(_) => app
            .overlay
            .tile(part)
            .map(|tile| match &tile.shows {
                Focus::OwnScreen => tr("Your screen").to_owned(),
                Focus::Stream(user) | Focus::Person(user) => person(app, user)
                    .map(|person| shown_name(app, person).to_owned())
                    .unwrap_or_default(),
            })
            .unwrap_or_default(),
    }
}

fn person<'a>(app: &'a App, id: &str) -> Option<&'a voice::Participant> {
    let people = &app.client.state().voice.participants;
    people.iter().find(|person| person.id == id)
}

fn shown_name<'a>(app: &'a App, person: &'a voice::Participant) -> &'a str {
    app.layout
        .display_name(app.client.state(), &person.person, &person.user)
}

/// What's over a widget while the overlay is open: its name, by which it's
/// dragged, its pin and its close button, each on a ground of its own.
fn header(app: &App, part: Part) -> Element<'_, Message> {
    let theme = &app.theme;
    let look = app.look();
    let (ground, edge, lit) = (theme.panel, theme.line, theme.accent);
    let chip = move |on: bool| {
        move |_: &iced::Theme| container::Style {
            background: Some(ground.into()),
            border: iced::Border {
                color: if on { lit } else { edge },
                width: 1.0,
                radius: 13.0.into(),
            },
            ..Default::default()
        }
    };
    let round = |icon, label: &'static str, event, on: bool| {
        container(
            look.icon_button(icon, label, send(event))
                .size(24.0, 14)
                .radius(12.0)
                .ink(if on { theme.accent } else { theme.secondary }),
        )
        .padding(1)
        .style(chip(on))
    };
    let name = app.ctx().cover(
        Detail::DisplayNames,
        elide(name_of(app, part))
            .shrink()
            .size(12)
            .font(SEMIBOLD)
            .color(theme.text),
    );
    let mut bar = row![
        container(name)
            .height(26)
            .padding([0, 10])
            .align_y(Alignment::Center)
            .style(chip(false))
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if part == Part::Chat {
        bar = bar.push(round(
            Icon::ChevronDown,
            tr("Choose a conversation"),
            Event::Choose,
            app.overlay.choosing,
        ));
    }
    // New messages show over a game or not at all.
    if part != Part::Notices {
        let pinned = pinned(app, part);
        let (icon, label) = if pinned {
            (Icon::Pin, tr("Unpin from game"))
        } else {
            (Icon::PinOff, tr("Pin over game"))
        };
        bar = bar.push(round(icon, label, Event::Pin(part), pinned));
    }
    let streams = app.overlay.tile(part);
    let streams = streams.is_some_and(|tile| matches!(tile.shows, Focus::Stream(_)));
    let close = if streams {
        tr("Stop watching")
    } else {
        tr("Close")
    };
    bar = bar.push(round(Icon::X, close, Event::Show(part), false));
    mouse_area(
        container(bar)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .on_press(send(Event::Grab(part, Hold::Move)))
    .interaction(iced::mouse::Interaction::Grab)
    .into()
}

/// A corner a widget is resized by, with a mark in it or without.
fn grip(app: &App, part: Part, corner: Corner, marked: bool) -> Element<'_, Message> {
    let ink = if marked {
        app.theme.secondary
    } else {
        Color::TRANSPARENT
    };
    // Rounder towards the widget's middle; from the top left, clockwise.
    let rounds = match (corner.left, corner.top) {
        (true, true) => [4.0, 0.0, 8.0, 0.0],
        (false, true) => [0.0, 4.0, 0.0, 8.0],
        (false, false) => [8.0, 0.0, 4.0, 0.0],
        (true, false) => [0.0, 8.0, 0.0, 4.0],
    };
    let side = |start| {
        if start {
            Alignment::Start
        } else {
            Alignment::End
        }
    };
    mouse_area(
        container(
            container(Space::new().width(8).height(8)).style(move |_| container::Style {
                background: Some(ink.into()),
                border: style::round(style::corners(rounds)),
                ..Default::default()
            }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(side(corner.left))
        .align_y(side(corner.top))
        .padding(3),
    )
    .on_press(send(Event::Grab(part, Hold::Resize(corner))))
    .interaction(if corner.left == corner.top {
        iced::mouse::Interaction::ResizingDiagonallyDown
    } else {
        iced::mouse::Interaction::ResizingDiagonallyUp
    })
    .into()
}

fn widget(app: &App, part: Part, place: Rectangle, monitor: Size) -> Element<'_, Message> {
    let open = app.overlay.open;
    let size = place.size();
    let filled = match part {
        Part::Voice if app.client.state().voice.active() => return people(app, place, monitor),
        Part::Voice => channels(app),
        Part::Chat => chat(app, size.width),
        Part::Friends => super::friends::view(app, size),
        Part::Sounds => crate::call::soundboard(app.ctx()),
        Part::Notices => return notices(app),
        Part::Tile(_) => return tile(app, part, size),
    };
    let ground = faded(app.theme.panel, solid(app));
    let edge = if open {
        app.theme.line
    } else {
        Color::TRANSPARENT
    };
    container(filled)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(ground.into()),
            border: iced::Border {
                color: edge,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// Dashes round a widget without a ground of its own, while it can be
/// dragged.
fn framed<'a>(app: &App, filled: Element<'a, Message>) -> Element<'a, Message> {
    let ink = app.theme.faint;
    // Drawn as it is, with nothing to animate.
    let dashes = crate::widgets::gauge(std::time::Duration::from_secs(3600), move |to, bounds| {
        dashes(to, bounds, ink);
    })
    .height(Length::Fill);
    stack![filled, dashes]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// A rounded frame of dashes just inside `bounds`.
fn dashes(renderer: &mut crate::widgets::Renderer, bounds: Rectangle, ink: Color) {
    use iced::advanced::{Renderer as _, renderer::Quad};
    const DASH: f32 = 6.0;
    const GAP: f32 = 5.0;
    const WIDE: f32 = 1.5;
    const ROUND: f32 = 14.0;
    let mut fill = |x, y, width, height| {
        renderer.fill_quad(
            Quad {
                bounds: Rectangle {
                    x,
                    y,
                    width,
                    height,
                },
                ..Default::default()
            },
            ink,
        );
    };
    let (left, top) = (bounds.x, bounds.y);
    let (right, bottom) = (left + bounds.width, top + bounds.height);
    let dashes = |length: f32| {
        let room = (length - ROUND * 2.0).max(0.0);
        let count = (room / (DASH + GAP)) as usize;
        (0..count).map(|dash| ROUND + GAP / 2.0 + dash as f32 * (DASH + GAP))
    };
    for at in dashes(bounds.width) {
        fill(left + at, top, DASH, WIDE);
        fill(left + at, bottom - WIDE, DASH, WIDE);
    }
    for at in dashes(bounds.height) {
        fill(left, top + at, WIDE, DASH);
        fill(right - WIDE, top + at, WIDE, DASH);
    }
    // A corner's dash follows its curve, a point at a time.
    let round = ROUND - WIDE / 2.0;
    for step in 0..=12 {
        let angle = (25.0 + step as f32 * 40.0 / 12.0).to_radians();
        let (x, y) = (ROUND - round * angle.cos(), ROUND - round * angle.sin());
        let half = WIDE / 2.0;
        for (x, y) in [
            (left + x, top + y),
            (right - x, top + y),
            (left + x, bottom - y),
            (right - x, bottom - y),
        ] {
            fill(x - half, y - half, WIDE, WIDE);
        }
    }
}

/// Whether a placed widget sits in the bottom half of the monitor.
pub(crate) fn voice_bottom(place: Rectangle, monitor: Size) -> bool {
    place.y + place.height / 2.0 > monitor.height / 2.0
}

/// Whether a placed widget sits in the right half of the monitor.
pub(crate) fn voice_right(place: Rectangle, monitor: Size) -> bool {
    place.x + place.width / 2.0 > monitor.width / 2.0
}

/// Scaled row height for one person in the voice list.
fn person_row_height(scale: f32) -> f32 {
    (PERSON * scale).round().max(22.0)
}

/// Who is in the call: over a game, and framed by dashes with the overlay
/// open. Anchors to the bottom when placed in the bottom half of the screen
/// (growing upward from bottom to top while closed), and flips avatar/name
/// order when placed in the right half.
fn people(app: &App, place: Rectangle, monitor: Size) -> Element<'_, Message> {
    let open = app.overlay.open;
    let voice = &app.client.state().voice;
    let speaking_only = app.layout.overlay.speaking_only && !open;
    let bottom = voice_bottom(place, monitor);
    let right = voice_right(place, monitor);
    let mut visible: Vec<&voice::Participant> = voice
        .participants
        .iter()
        .filter(|person| !speaking_only || stage::speaking(person))
        .collect();
    if bottom && speaking_only {
        visible.reverse();
    }
    let mut list = column![].padding(FRAME).width(Length::Fill);
    for person in visible {
        list = list.push(person_row(
            app,
            voice,
            person,
            place.width - FRAME * 2.0,
            right,
        ));
    }
    if open {
        let list = crate::widgets::scroll_view(list).height(Length::Fill);
        return framed(app, list.into());
    }
    container(list)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(if bottom {
            Alignment::End
        } else {
            Alignment::Start
        })
        .into()
}

/// How tall the list of people in a call is.
pub fn people_height(people: &[voice::Participant], scale: f32) -> f32 {
    people.len().max(1) as f32 * person_row_height(scale) + FRAME * 2.0
}

/// The pictures of server tags beside names in the call, server icons on the
/// chat strip, and blurred avatars on stream cards, by address.
pub fn wanted(app: &App) -> Vec<String> {
    let state = app.client.state();
    let people = &state.voice.participants;
    let tags = people.iter().filter_map(|person| tag(app, person));
    let tags = tags.filter_map(|tag| tag.badge.as_deref().map(str::to_owned));
    let servers = state
        .servers
        .iter()
        .filter_map(|server| server.icon.clone());
    let tiles = &app.overlay.tiles;
    let cards = tiles
        .iter()
        .filter(|tile| offers(app, Part::Tile(tile.number)))
        .filter_map(|tile| match &tile.shows {
            Focus::Stream(user) => previews::blurred_avatar(person(app, user)?),
            _ => None,
        });
    tags.chain(servers).chain(cards).collect()
}

/// The server tag someone in the call wears.
fn tag<'a>(app: &'a App, person: &voice::Participant) -> Option<&'a yapfast_core::chat::ServerTag> {
    let state = app.client.state();
    let call = state.voice.room.as_ref()?;
    let room = state.rooms.iter().find(|room| &room.id == call)?;
    let listed = room.people.iter().find(|one| one.id == person.person)?;
    state.cosmetics.tag(listed.tag.as_ref())
}

/// Where new messages show, dragged while the overlay is open.
fn notices(app: &App) -> Element<'_, Message> {
    let filled = if app.overlay.toasts.is_empty() {
        container(app.look().glyph(Icon::Bell, 24, app.theme.faint))
            .center(Length::Fill)
            .into()
    } else {
        toasts(app)
    };
    framed(app, filled)
}

/// The voice channels with people in them, to join one.
pub fn channels(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    let mut list = column![].spacing(2).width(Length::Fill).padding(6);
    let mut any = false;
    for room in state.rooms.iter().filter(|room| {
        (room.voice || room.direct) && !room.people.is_empty() && state.can_join_voice(&room.id)
    }) {
        any = true;
        let names: Vec<_> = room.people.iter().map(|one| one.name.as_ref()).collect();
        list = list.push(place_row(
            app,
            Icon::Volume,
            room,
            Some(names.join(", ")),
            Event::Join(room.id.clone()),
        ));
    }
    if !any {
        return note(theme, tr("Nobody is in a voice channel."));
    }
    crate::widgets::scroll_view(list)
        .height(Length::Fill)
        .into()
}

/// The conversations to answer in: searchable across all DMs and every
/// server's channels, with server browsing when no search term is entered.
pub fn conversations(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    let query = app.overlay.chat_filter.trim().to_ascii_lowercase();
    let search = controls::field(
        theme,
        CHAT_SEARCH,
        tr("Search servers, channels, DMs"),
        &app.overlay.chat_filter,
        false,
        true,
    )
    .size(13)
    .on_input(|text| send(Event::ChatFilter(text)));
    let mut list = column![].spacing(2).width(Length::Fill).padding([0, 6]);
    let room_icon = |room: &yapfast_core::chat::ChatRoom| {
        if room.direct {
            Icon::MessageCircle
        } else if room.voice {
            Icon::Volume
        } else {
            Icon::Hash
        }
    };
    let server_name = |room_id: &str| {
        crate::window_bar::server_of(room_id)
            .and_then(|id| state.servers.iter().find(|server| server.id == id))
            .or_else(|| {
                state
                    .servers
                    .iter()
                    .find(|server| server.channels.iter().any(|ch| ch == room_id))
            })
            .map(|server| server.name.clone())
    };
    let accessible =
        |room: &&Arc<yapfast_core::chat::ChatRoom>| !room.locked && !room.forum && !room.request;
    if !query.is_empty() {
        let mut count = 0usize;
        for room in state.rooms.iter().filter(accessible) {
            let server = server_name(&room.id);
            let matches_name = room.name.to_ascii_lowercase().contains(&query);
            let matches_server = server
                .as_deref()
                .is_some_and(|name| name.to_ascii_lowercase().contains(&query));
            if !matches_name && !matches_server {
                continue;
            }
            list = list.push(place_row(
                app,
                room_icon(room),
                room,
                server,
                Event::Chosen(room.id.clone()),
            ));
            count += 1;
            if count >= CONVERSATIONS {
                break;
            }
        }
        if count == 0 {
            list = list.push(note(theme, tr("No conversations match.")));
        }
    } else if let Some(server_id) = app.overlay.chat_server.as_deref()
        && let Some(server) = state.servers.iter().find(|server| server.id == server_id)
    {
        let hover = theme.hover;
        let back = button(
            row![
                app.look().glyph(Icon::ChevronLeft, 16, theme.muted),
                text(tr("All conversations"))
                    .size(13)
                    .font(SEMIBOLD)
                    .color(theme.secondary),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([5, 8])
        .width(Length::Fill)
        .on_press(send(Event::Server(None)))
        .style(move |_, status| button::Style {
            background: lights(status).then(|| hover.into()),
            border: style::round(6.0),
            ..Default::default()
        });
        list = list.push(back).push(
            container(
                app.ctx().cover(
                    Detail::Servers,
                    elide(server.name.as_str())
                        .size(12)
                        .font(SEMIBOLD)
                        .color(theme.muted),
                ),
            )
            .padding(iced::Padding {
                top: 6.0,
                right: 8.0,
                bottom: 2.0,
                left: 8.0,
            }),
        );
        let mut any = false;
        for channel_id in &server.channels {
            let Some(room) = state
                .rooms
                .iter()
                .find(|room| &room.id == channel_id && accessible(room))
            else {
                continue;
            };
            any = true;
            list = list.push(place_row(
                app,
                room_icon(room),
                room,
                None,
                Event::Chosen(room.id.clone()),
            ));
        }
        if !any {
            list = list.push(note(theme, tr("No channels available.")));
        }
    } else {
        let shown = state.rooms.iter().filter(accessible).filter(|room| {
            let called = state.voice.room.as_ref() == Some(&room.id);
            room.direct || called || room.mentions > 0 || (room.unread > 0 && !room.muted)
        });
        for room in shown.take(CONVERSATIONS) {
            list = list.push(place_row(
                app,
                room_icon(room),
                room,
                server_name(&room.id),
                Event::Chosen(room.id.clone()),
            ));
        }
        if !state.servers.is_empty() {
            list = list.push(
                container(
                    text(tr("Servers"))
                        .size(12)
                        .font(SEMIBOLD)
                        .color(theme.muted),
                )
                .padding(iced::Padding {
                    top: 8.0,
                    right: 8.0,
                    bottom: 2.0,
                    left: 8.0,
                }),
            );
            for server in &state.servers {
                list = list.push(server_row(app, server));
            }
        }
    }
    column![
        container(search).padding(iced::Padding {
            top: 6.0,
            right: 6.0,
            bottom: 4.0,
            left: 6.0,
        }),
        crate::widgets::scroll_view(list).height(Length::Fill),
    ]
    .height(Length::Fill)
    .into()
}

/// A server row in the conversation chooser; clicking it lists all its channels.
fn server_row<'a>(
    app: &'a App,
    server: &'a yapfast_core::chat::ChatServer,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    let mentions: u64 = server
        .channels
        .iter()
        .filter_map(|id| state.rooms.iter().find(|room| &room.id == id))
        .map(|room| room.mentions)
        .sum();
    let unread = mentions > 0
        || server.channels.iter().any(|id| {
            state
                .rooms
                .iter()
                .find(|room| &room.id == id)
                .is_some_and(|room| room.unread > 0 && !room.muted)
        });
    let ctx = app.ctx();
    let face = ctx.avatar(server.icon.as_deref(), &server.name, 22.0, 6.0, 1.0);
    let face = ctx.private_shape(Detail::Servers, face, 6.0);
    let name = ctx.cover(
        Detail::Servers,
        elide(server.name.as_str())
            .size(14)
            .font(if unread { SEMIBOLD } else { MEDIUM })
            .color(if unread { theme.text } else { theme.secondary }),
    );
    let mut line = row![face, container(name).width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    if mentions > 0 {
        let ground = theme.danger;
        line = line.push(
            container(
                text(mentions.to_string())
                    .size(12)
                    .font(BOLD)
                    .color(Color::WHITE),
            )
            .padding([1, 6])
            .style(move |_| style::rounded(ground, 9.0)),
        );
    }
    line = line.push(app.look().glyph(Icon::ChevronRight, 14, theme.muted));
    let hover = theme.hover;
    button(line)
        .padding([6, 8])
        .width(Length::Fill)
        .on_press(send(Event::Server(Some(server.id.clone()))))
        .style(move |_, status| button::Style {
            background: lights(status).then(|| hover.into()),
            border: style::round(6.0),
            ..Default::default()
        })
        .into()
}

/// A channel or a DM to go to, with a line under its name and how many of
/// its messages mention this account.
fn place_row<'a>(
    app: &'a App,
    icon: Icon,
    room: &'a yapfast_core::chat::ChatRoom,
    under: Option<String>,
    event: Event,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let unread = room.unread > 0 || room.mentions > 0;
    let mut words = column![
        app.ctx().cover(
            Detail::DisplayNames,
            elide(room.name.as_str())
                .size(14)
                .font(if unread { SEMIBOLD } else { MEDIUM })
                .color(if unread { theme.text } else { theme.secondary }),
        )
    ]
    .spacing(2);
    if let Some(under) = under {
        words = words.push(app.ctx().cover(
            Detail::DisplayNames,
            elide(under).size(12).color(theme.muted),
        ));
    }
    let mut line = row![
        app.look().glyph(icon, 18, theme.muted),
        container(words).width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if room.mentions > 0 {
        let ground = theme.danger;
        line = line.push(
            container(
                text(room.mentions.to_string())
                    .size(12)
                    .font(BOLD)
                    .color(Color::WHITE),
            )
            .padding([1, 6])
            .style(move |_| style::rounded(ground, 9.0)),
        );
    }
    let hover = theme.hover;
    button(line)
        .padding([6, 8])
        .width(Length::Fill)
        .on_press(send(event))
        .style(move |_, status| button::Style {
            background: lights(status).then(|| hover.into()),
            border: style::round(6.0),
            ..Default::default()
        })
        .into()
}

/// What an empty widget says.
pub fn note<'a>(theme: &crate::theme::Theme, said: &'static str) -> Element<'a, Message> {
    container(text(said).size(13).color(theme.muted).center())
        .center(Length::Fill)
        .padding(12)
        .into()
}

/// Someone in the call: their picture, ringed while they speak, their name
/// and marks on a ground of their own beside it: muted, deafened, filming,
/// live or watching this account's stream. A right click opens their volume,
/// Mute and the rest of their menu.
fn person_row<'a>(
    app: &'a App,
    voice: &'a voice::State,
    person: &'a voice::Participant,
    width: f32,
    right: bool,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let look = app.look();
    let open = app.overlay.open;
    let scale = app.layout.overlay.voice_scale();
    let face = (FACE * scale).round().max(18.0);
    let row_h = person_row_height(scale);
    let ring_w = if scale < 0.75 { 1.5 } else { 2.0 };
    let font_size = (14.0 * scale).round().max(10.0);
    let pill_h = (28.0 * scale).round().max(16.0);
    let pad_x = (11.0 * scale).round().max(6.0);
    let gap = (6.0 * scale).round().max(3.0);
    let icon_size = (16.0 * scale).round().max(10.0) as u32;
    let tag_size = (12.0 * scale).round().max(9.0);
    let tag_h = (18.0 * scale).round().max(13.0);
    let speaking = stage::speaking(person);
    let opacity = if person.connected { 1.0 } else { 0.5 };
    let name = shown_name(app, person);
    let ring = if speaking {
        theme.live
    } else {
        Color::TRANSPARENT
    };
    let inner = (face - ring_w * 2.0).max(12.0);
    let avatar = container(app.ctx().avatar_animated(
        person.avatar.as_deref(),
        name,
        inner,
        inner / 2.0,
        opacity,
        speaking,
    ))
    .padding(ring_w)
    .style(move |_| container::Style {
        border: iced::Border {
            color: ring,
            width: ring_w,
            radius: (face / 2.0).into(),
        },
        ..Default::default()
    });
    let ink = if speaking {
        theme.text
    } else {
        theme.secondary
    };
    let label = app.ctx().cover(
        Detail::DisplayNames,
        elide(name)
            .shrink()
            .size(font_size)
            .font(if speaking { BOLD } else { MEDIUM })
            .color(faded(ink, opacity)),
    );
    let mut marks = row![].spacing(gap).align_y(Alignment::Center);
    let mut has_marks = false;
    // What the marks and the buttons leave the name.
    let mut left = width - face - (pad_x * 2.0 + 12.0);
    if let Some(tag) = tag(app, person) {
        has_marks = true;
        left -= (18.0 + 9.0 * tag.text.chars().count() as f32 + 16.0) * scale;
        marks = marks.push(app.ctx().tag_chip(
            &tag.text,
            tag.badge.as_deref(),
            crate::looks::Chip {
                size: tag_size,
                font: SEMIBOLD,
                height: tag_h,
                pad: (4.0 * scale).round().max(2.0),
                radius: 4.0,
                fill: style::CHIP,
                ink: theme.text,
            },
            opacity,
        ));
    }
    let mut mark = |marks: iced::widget::Row<'a, Message>, icon, ink| {
        has_marks = true;
        left -= icon_size as f32 + gap;
        marks.push(look.glyph(icon, icon_size, ink))
    };
    if person.muted || person.deafened || person.speaking_blocked {
        let ink = if person.server_muted || person.speaking_blocked {
            theme.danger
        } else {
            theme.muted
        };
        marks = mark(marks, Icon::MicOff, ink);
    }
    if person.deafened {
        let ink = if person.server_deafened {
            theme.danger
        } else {
            theme.muted
        };
        marks = mark(marks, Icon::HeadphoneOff, ink);
    }
    if stage::camera_shown(app, person) {
        marks = mark(marks, Icon::Video, theme.muted);
    }
    let sharing = voice.sharing.as_ref();
    if sharing.is_some_and(|sharing| sharing.viewers.contains(&person.person)) {
        marks = mark(marks, Icon::Eye, theme.muted);
    }
    if person.streaming {
        has_marks = true;
        left -= 44.0 * scale;
        marks = marks.push(controls::live_pill(theme, None));
    }
    let (ground, edge) = (
        faded(theme.panel, solid(app)),
        faded(theme.line, solid(app)),
    );
    let label_box = container(label).max_width(left.max(40.0));
    let pill_inner: Element<'a, Message> = match (right, has_marks) {
        (_, false) => label_box.into(),
        (false, true) => row![label_box, marks]
            .spacing(gap)
            .align_y(Alignment::Center)
            .into(),
        (true, true) => row![marks, label_box]
            .spacing(gap)
            .align_y(Alignment::Center)
            .into(),
    };
    let words = container(pill_inner)
        .height(pill_h)
        .padding([0.0, pad_x])
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(ground.into()),
            border: iced::Border {
                color: edge,
                width: 1.0,
                radius: (pill_h / 2.0).into(),
            },
            ..Default::default()
        });
    let pair = if right {
        row![words, avatar].spacing(4).align_y(Alignment::Center)
    } else {
        row![avatar, words].spacing(4).align_y(Alignment::Center)
    };
    let line = container(pair)
        .width(Length::Fill)
        .height(row_h)
        .align_x(if right {
            Alignment::End
        } else {
            Alignment::Start
        })
        .align_y(Alignment::Center);
    if !open {
        return line.into();
    }
    let (room, user) = (voice.room.clone().unwrap_or_default(), person.id.clone());
    let pressed = app.ctx().pressed;
    RightPress::new(line, move |_| {
        let at = pressed.get();
        send(Event::Person(room.clone(), user.clone(), None, at))
    })
    .into()
}

/// A stream not watched yet: its preview, blurred, or its streamer's picture
/// until there's one, with whose it is and a button to watch it.
fn card<'a>(app: &'a App, user: &'a str, size: Size) -> Element<'a, Message> {
    const ROUND: f32 = 12.0;
    let look = app.look();
    let someone = person(app, user);
    let name = someone.map_or("", |person| shown_name(app, person));
    let ctx = app.ctx();
    let picture = previews::picture(app, user, size)
        .or_else(|| previews::cover(app, &previews::blurred_avatar(someone?)?, size));
    let ground = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| style::rounded(Color::from_rgb8(0x1e, 0x1f, 0x22), ROUND));
    let mut layers = stack![ground].width(Length::Fill).height(Length::Fill);
    if let Some(picture) = picture {
        layers = layers.push(previews::ground(picture, size, ROUND));
    }
    let watch = button(
        row![
            look.glyph(Icon::Eye, 18, Color::WHITE),
            text(tr("Watch stream"))
                .size(14)
                .font(SEMIBOLD)
                .color(Color::WHITE)
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 14])
    .on_press(send(Event::Watch(user.to_owned())))
    .style(|_, status| button::Style {
        background: Some(faded(Color::BLACK, if lights(status) { 0.85 } else { 0.65 }).into()),
        border: style::round(18.0),
        ..Default::default()
    });
    let chip = ctx.cover(
        Detail::DisplayNames,
        crate::tile::chip(look, Vec::new(), name, true, None),
    );
    layers
        .push(container(watch).center(Length::Fill))
        .push(
            container(chip)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::End)
                .padding(10),
        )
        .into()
}

/// A stream or camera, or how it's coming.
fn tile(app: &App, part: Part, size: Size) -> Element<'_, Message> {
    let Some(tile) = app.overlay.tile(part) else {
        return Space::new().into();
    };
    let theme = &app.theme;
    let look = app.look();
    let voice = &app.client.state().voice;
    let (key, user) = match &tile.shows {
        Focus::OwnScreen => (stage::OWN_SCREEN.to_owned(), None),
        Focus::Stream(user) => (stage::stream_key(user), Some(user)),
        Focus::Person(user) => (user.clone(), Some(user)),
    };
    let someone = user.and_then(|user| person(app, user));
    let filled = stage::frame(app, &key, None).unwrap_or_else(|| match &tile.shows {
        Focus::Person(_) => {
            let side = (size.height * 0.4).clamp(32.0, 120.0).round();
            let avatar = someone.map(|person| {
                let name = shown_name(app, person);
                app.ctx()
                    .avatar(person.avatar.as_deref(), name, side, side / 2.0, 1.0)
            });
            container(avatar).center(Length::Fill).into()
        }
        _ => {
            let said = voice
                .watching
                .iter()
                .find(|watching| Some(&watching.user) == user)
                .map(|watching| stage::watch_status(app, watching))
                .unwrap_or_default();
            crate::tile::note(look, None, said)
        }
    });
    let speaking = someone.is_some_and(stage::speaking);
    let edge = if speaking {
        theme.live
    } else {
        Color::TRANSPARENT
    };
    let offered = match &tile.shows {
        Focus::Stream(user) if offers(app, part) => Some(card(app, user, size)),
        _ => None,
    };
    let face = container(filled)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(Color::BLACK.into()),
            border: iced::Border {
                color: edge,
                width: 2.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        });
    let face = offered.unwrap_or_else(|| face.into());
    // A stream's sound and its viewer's own controls are in the menu a
    // right click opens, as on the call's stage.
    match (voice.room.clone(), user.cloned()) {
        (Some(room), Some(user)) if app.overlay.open => {
            let shows = tile.shows.clone();
            let pressed = app.ctx().pressed;
            RightPress::new(face, move |_| {
                let (room, user) = (room.clone(), user.clone());
                send(Event::Person(
                    room,
                    user,
                    Some(shows.clone()),
                    pressed.get(),
                ))
            })
            .into()
        }
        _ => face,
    }
}

fn room(app: &App) -> Option<&yapfast_core::chat::ChatRoom> {
    let state = app.client.state();
    let id = state.selected.as_deref()?;
    let room = state.rooms.iter().find(|room| room.id == id)?;
    Some(room)
}

/// The chat, beside the strip of conversations while the overlay is open.
fn chat(app: &App, width: f32) -> Element<'_, Message> {
    if !app.overlay.open {
        return conversation(app, width);
    }
    let line = app.theme.line;
    row![
        strip(app),
        container(Space::new())
            .width(1)
            .height(Length::Fill)
            .style(move |_| style::fill(line)),
        container(conversation(app, width - STRIP - 1.0)).width(Length::Fill),
    ]
    .into()
}

/// The conversations opened or heard from last, as Discord's overlay has
/// them: the call's own first, then DMs by their picture and channels by
/// their server's, with what's unread.
fn strip(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    let mut list = column![].spacing(8).padding([10, 0]);
    let called = state.voice.room.as_ref().filter(|_| state.voice.active());
    if let Some(room) = called.and_then(|id| state.rooms.iter().find(|room| &room.id == id)) {
        let live = theme.live;
        let face = container(app.look().glyph(Icon::Volume, 20, live))
            .center(TILE)
            .style(move |_| container::Style {
                background: Some(faded(live, 0.25).into()),
                border: iced::Border {
                    color: live,
                    width: 2.0,
                    radius: 12.0.into(),
                },
                ..Default::default()
            });
        list = list
            .push(strip_tile(app, room, &room.name, face.into(), None))
            .push(container(controls::separator(theme)).padding([0, 14]));
    }
    for Recent { room, server } in recent::recents(app) {
        let ctx = app.ctx();
        let Some(server) = server else {
            let group = crate::pictures::room_group_icon(room);
            let dot = room
                .presence
                .map(|presence| (presence, rgb(theme.panel), Point::new(26.0, 26.0)));
            let face = ctx.face(
                Face::new(room.avatar.as_deref(), &room.name, TILE)
                    .group(group.as_ref().map(crate::pictures::GroupIcon::as_face))
                    .dot(dot),
            );
            list = list.push(strip_tile(app, room, &room.name, face, None));
            continue;
        };
        let face = ctx.avatar(server.icon.as_deref(), &server.name, TILE, 12.0, 1.0);
        let face = ctx.private_shape(Detail::Servers, face, 12.0);
        // The emoji channels' names often start with, else the kind's glyph.
        let first = room.name.chars().next();
        let mark: Element<'_, Message> = match first.filter(|first| emoji(*first)) {
            Some(emoji) => text(emoji.to_string())
                .size(10)
                .shaping(text::Shaping::Advanced)
                .into(),
            None => {
                let icon = if room.voice { Icon::Volume } else { Icon::Hash };
                app.look().glyph(icon, 12, theme.secondary).into()
            }
        };
        list = list.push(strip_tile(app, room, &server.name, face, Some(mark)));
    }
    if !state.servers.is_empty() {
        list = list.push(container(controls::separator(theme)).padding([0, 14]));
        for server in &state.servers {
            list = list.push(strip_server_tile(app, server));
        }
    }
    container(crate::widgets::scroll_view(list).height(Length::Fill))
        .width(STRIP)
        .into()
}

/// A server icon on the strip; clicking it opens all of that server's channels
/// in the conversation chooser.
fn strip_server_tile<'a>(
    app: &'a App,
    server: &'a yapfast_core::chat::ChatServer,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    let selected = app.overlay.choosing && app.overlay.chat_server.as_deref() == Some(&server.id);
    let mentions: u64 = server
        .channels
        .iter()
        .filter_map(|id| state.rooms.iter().find(|room| &room.id == id))
        .map(|room| room.mentions)
        .sum();
    let unread = mentions > 0
        || server.channels.iter().any(|id| {
            state
                .rooms
                .iter()
                .find(|room| &room.id == id)
                .is_some_and(|room| room.unread > 0 && !room.muted)
        });
    let high = match (selected, unread) {
        (true, _) => TILE - 6.0,
        (false, true) => 8.0,
        (false, false) => 0.0,
    };
    let ink = theme.text;
    let edge = container(Space::new())
        .width(4)
        .height(high)
        .style(move |_| style::rounded(ink, style::corners([0.0, 3.0, 3.0, 0.0])));
    let ctx = app.ctx();
    let face = ctx.avatar(server.icon.as_deref(), &server.name, TILE, 12.0, 1.0);
    let face = ctx.private_shape(Detail::Servers, face, 12.0);
    let mut layers = stack![
        container(edge)
            .width(STRIP)
            .height(TILE + 4.0)
            .align_y(Alignment::Center),
        container(face).center_x(STRIP).center_y(TILE + 4.0),
    ];
    if mentions > 0 {
        let ground = theme.panel;
        let badge = container(
            text(mentions.to_string())
                .size(11)
                .font(BOLD)
                .color(Color::WHITE),
        )
        .padding([1, 5])
        .style(move |_| container::Style {
            background: Some(theme.danger.into()),
            border: iced::Border {
                color: ground,
                width: 2.0,
                radius: 9.0.into(),
            },
            ..Default::default()
        });
        layers = layers.push(pin(badge).x(34).y(0));
    }
    let tile = button(layers)
        .padding(0)
        .on_press(send(Event::Server(Some(server.id.clone()))))
        .style(|_, _| button::Style::default());
    if crate::privacy::shown(app).covers(Detail::Servers) {
        return tile.into();
    }
    tooltip(
        tile,
        controls::tip(theme, server.name.clone()),
        tooltip::Position::Right,
    )
    .gap(4)
    .into()
}

fn emoji(first: char) -> bool {
    matches!(first, '\u{2190}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
}

/// A conversation on the strip: what's at the left edge says whether it's
/// open or unread, and the corners have its mentions and its channel.
fn strip_tile<'a>(
    app: &'a App,
    room: &'a yapfast_core::chat::ChatRoom,
    name: &'a str,
    face: Element<'a, Message>,
    channel: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    let selected = state.selected.as_ref() == Some(&room.id);
    let unread = room.mentions > 0 || (room.unread > 0 && !room.muted);
    let high = match (selected, unread) {
        (true, _) => TILE - 6.0,
        (false, true) => 8.0,
        (false, false) => 0.0,
    };
    let ink = theme.text;
    let edge = container(Space::new())
        .width(4)
        .height(high)
        .style(move |_| style::rounded(ink, style::corners([0.0, 3.0, 3.0, 0.0])));
    let mut layers = stack![
        container(edge)
            .width(STRIP)
            .height(TILE + 4.0)
            .align_y(Alignment::Center),
        container(face).center_x(STRIP).center_y(TILE + 4.0),
    ];
    let ground = theme.panel;
    if let Some(channel) = channel {
        let mark = container(channel)
            .center(18)
            .style(move |_| style::rounded(ground, 9.0));
        layers = layers.push(pin(mark).x(37).y(TILE - 13.0));
    }
    if room.mentions > 0 {
        let (count, kind) = crate::mention_badge::badge_for(room.mention_kinds());
        let badge = crate::mention_badge::pill(
            &app.ctx(),
            &count,
            kind,
            controls::RAIL_COUNT,
            Some(ground),
        );
        layers = layers.push(pin(badge).x(34).y(0));
    }
    let tile = button(layers)
        .padding(0)
        .on_press(send(Event::Chosen(room.id.clone())))
        .style(|_, _| button::Style::default());
    // Its name, unless streamer mode covers names.
    let detail = if room.direct {
        Detail::DisplayNames
    } else {
        Detail::Servers
    };
    if crate::privacy::shown(app).covers(detail) {
        return tile.into();
    }
    let label = if room.direct || name == room.name {
        name.to_owned()
    } else {
        format!("{name}  #{}", room.name)
    };
    tooltip(tile, controls::tip(theme, label), tooltip::Position::Right)
        .gap(4)
        .into()
}

/// The conversation open in Yapfast: its last messages, and with the
/// overlay open a field to answer in.
fn conversation(app: &App, width: f32) -> Element<'_, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    if app.overlay.open && app.overlay.choosing {
        return conversations(app);
    }
    let Some(room) = room(app).filter(|room| !room.forum) else {
        if app.overlay.open {
            return conversations(app);
        }
        return note(theme, tr("No conversation is open."));
    };
    // As the window's timeline draws them, by its display settings, at the
    // width there is here.
    let rows = super::rows(app);
    let mut ctx = app.ctx();
    ctx.lanes = crate::timeline::Lanes {
        keyed: None,
        width: Some(width),
        ..ctx.lanes
    };
    let messages: Element<'_, Message> = if rows.is_empty() {
        note(theme, tr("No messages yet."))
    } else {
        let rows = rows.map(|row| crate::timeline::view::timeline_row(ctx, row));
        let list = Element::from(column(rows).width(Length::Fill)).map(answered);
        crate::widgets::scroll_view(list)
            .anchor_bottom()
            .height(Length::Fill)
            .into()
    };
    let mut filled = column![messages];
    if app.overlay.open {
        let writes = state.can_write_in(&room.id);
        // As the window's field says it.
        let hidden = room.direct && ctx.privacy.covers(Detail::DisplayNames);
        let said = if !writes {
            tr("You can't write here").to_owned()
        } else if hidden {
            tr("Message").to_owned()
        } else if room.direct {
            i18n::fill(tr("Message {}"), &[&room.name])
        } else {
            i18n::fill(tr("Message #{}"), &[&room.name])
        };
        let mut field =
            controls::field(theme, FIELD, &said, &app.overlay.draft, false, writes).size(14);
        if writes {
            field = field
                .on_input(|text| send(Event::Draft(text)))
                .on_submit(send(Event::Send));
        }
        filled = filled.push(container(field).padding(8));
    }
    filled.into()
}

/// What a message's parts do on the overlay: what shows in the message
/// itself. The rest opens in Yapfast's window, which is under the game.
fn answered(message: Message) -> Message {
    use crate::timeline::Event as Row;
    match message {
        Message::Timeline(
            Row::Reveal(..) | Row::RevealCard(..) | Row::Unfold(_) | Row::ShowBlocked(_),
        )
        | Message::Menu(crate::menus::Event::React(..))
        | Message::Poll(_) => message,
        Message::Link(link, at) if yapfast_core::spoiler::target(&link).is_some() => {
            Message::Link(link, at)
        }
        _ => Message::Nothing,
    }
}

/// New messages, from the top, the last under the others. A click opens its conversation.
fn toasts(app: &App) -> Element<'_, Message> {
    let mut list = column![].spacing(8);
    for toast in &app.overlay.toasts {
        list = list.push(self::toast(app, toast));
    }
    container(list)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
}

fn toast<'a>(app: &'a App, toast: &'a Toast) -> Element<'a, Message> {
    let theme = &app.theme;
    let mut line = row![].spacing(10).align_y(Alignment::Center);
    if let Some(picture) = &toast.picture {
        line = line.push(
            image(crate::pictures::shared(picture))
                .width(40)
                .height(40)
                .border_radius(20),
        );
    }
    let mut words = column![
        elide(toast.title.as_str())
            .size(14)
            .font(SEMIBOLD)
            .color(theme.text)
    ]
    .spacing(3);
    if !toast.body.is_empty() {
        // One line: the rest is a click away.
        let first = toast.body.lines().next().unwrap_or_default();
        words = words.push(elide(first).size(13).color(theme.secondary));
    }
    line = line.push(container(words).width(Length::Fill));
    let ground = faded(theme.panel, solid(app).max(0.85));
    let lit = theme.raised;
    button(line)
        .padding(10)
        .width(Length::Fill)
        .height(TOAST)
        .on_press(send(Event::Read(toast.id)))
        .style(move |_, status| button::Style {
            background: Some(if lights(status) { lit } else { ground }.into()),
            border: style::round(10.0),
            ..Default::default()
        })
        .into()
}

/// The bar at the bottom while the overlay is open: the call's buttons, the
/// widgets to open and close, and back to the game.
fn actions(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let look = app.look();
    let voice = &app.client.state().voice;
    let press = |icon, label: &'static str, ink: Color, message: Message| {
        look.icon_button(icon, label, message)
            .size(40.0, 22)
            .radius(8.0)
            .ink(ink)
    };
    let red = |on: bool| if on { theme.danger } else { theme.text };
    let lit = |on: bool| if on { theme.accent } else { theme.text };
    let shown = |part| app.layout.overlay.left(part).shown;
    // Each device's button has its menu beside it, which opens above.
    let more = |label: &'static str, popup| {
        app.ctx().spot(
            look.icon_button(Icon::ChevronDown, label, send(Event::Menu(popup)))
                .size(20.0, 14)
                .radius(6.0)
                .ink(if app.call.popup == Some(popup) {
                    theme.accent
                } else {
                    theme.secondary
                }),
        )
    };
    let gap = || {
        let line = theme.overlay;
        container(Space::new().width(1).height(24)).style(move |_| style::fill(line))
    };
    let mut bar = row![
        press(
            if voice.muted { Icon::MicOff } else { Icon::Mic },
            if voice.muted {
                tr("Unmute")
            } else {
                tr("Mute")
            },
            red(voice.muted),
            Message::Account(crate::account::Event::Mute),
        ),
        more(tr("Input options"), Popup::Input),
        press(
            if voice.deafened {
                Icon::HeadphoneOff
            } else {
                Icon::Headphones
            },
            if voice.deafened {
                tr("Undeafen")
            } else {
                tr("Deafen")
            },
            red(voice.deafened),
            Message::Account(crate::account::Event::Deafen),
        ),
        more(tr("Output options"), Popup::Output),
    ]
    .spacing(2)
    .align_y(Alignment::Center);
    if voice.active() && voice.can_film {
        let on = voice.camera_phase != voice::CameraPhase::Off;
        bar = bar
            .push(press(
                if on { Icon::Video } else { Icon::VideoOff },
                if on {
                    tr("Turn off camera")
                } else {
                    tr("Turn on camera")
                },
                if on { theme.live } else { theme.text },
                Message::Call(crate::call::Event::Camera),
            ))
            .push(more(tr("Camera options"), Popup::Camera));
    }
    if voice.active() {
        bar = bar.push(press(
            Icon::PhoneOff,
            tr("Disconnect"),
            theme.danger,
            Message::Call(crate::call::Event::Leave),
        ));
        if voice.sharing.is_some() || stage::can_share(app.ctx()) {
            let live = voice.sharing.is_some();
            let ground = theme.live;
            let share = press(
                Icon::ScreenShare,
                if live {
                    tr("Stop streaming")
                } else {
                    tr("Go Live")
                },
                if live { Color::WHITE } else { theme.text },
                send(Event::Share),
            );
            // Lit for as long as it's on.
            bar = bar
                .push(container(share).style(move |_| {
                    if live {
                        style::rounded(ground, 8.0)
                    } else {
                        container::Style::default()
                    }
                }))
                .push(more(tr("Stream options"), Popup::Share));
        }
    }
    bar = bar.push(gap()).push(press(
        Icon::Users,
        if voice.active() {
            tr("Voice channel")
        } else {
            tr("Voice channels")
        },
        lit(shown(Part::Voice)),
        send(Event::Show(Part::Voice)),
    ));
    if voice.active() {
        bar = bar.push(press(
            Icon::Soundboard,
            tr("Soundboard"),
            lit(shown(Part::Sounds)),
            send(Event::Show(Part::Sounds)),
        ));
    }
    bar = bar
        .push(press(
            Icon::MessageCircle,
            tr("Messages"),
            lit(shown(Part::Chat)),
            send(Event::Show(Part::Chat)),
        ))
        .push(press(
            Icon::UserCircle,
            tr("Friends"),
            lit(shown(Part::Friends)),
            send(Event::Show(Part::Friends)),
        ))
        .push(press(
            Icon::Bell,
            tr("Notifications"),
            lit(app.layout.overlay.messages),
            send(Event::Show(Part::Notices)),
        ))
        .push(gap())
        .push(press(
            Icon::WindowReturn,
            tr("Open Yapfast"),
            theme.text,
            send(Event::OpenYapfast),
        ))
        .push(press(
            Icon::X,
            tr("Back to the game"),
            theme.text,
            send(Event::Close),
        ));
    let ground = theme.panel;
    let mut bar = column![
        container(bar)
            .padding(6)
            .style(move |_| style::rounded(ground, 14.0))
    ]
    .spacing(8)
    .align_x(Alignment::Center);
    // What went wrong, such as sharing that couldn't start.
    if let Some(error) = &voice.error {
        let said = text(error.as_str()).size(13).color(theme.danger);
        bar = column![
            container(said)
                .padding([6, 12])
                .style(move |_| style::rounded(ground, 10.0)),
            bar
        ]
        .spacing(8)
        .align_x(Alignment::Center);
    }
    bar.into()
}
