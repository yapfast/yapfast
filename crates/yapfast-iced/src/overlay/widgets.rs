//! How the overlay looks: its widgets, the bar each is dragged by, the bar
//! of actions and new messages, in Yapfast's theme.

use iced::{
    Alignment, Color, Element, Length, Padding, Point, Rectangle, Size,
    widget::{
        Space, button, column, container, image, mouse_area, pin, responsive, row, sensor, stack,
        text,
    },
};
use yapfast_core::{i18n::tr, voice};

use super::{Event, FIELD, Part, Toast, over_game, parts, pinned, place, place_of, toasts_place};
use crate::{
    app::{App, Message},
    call::{Focus, stage},
    controls::{self, lights},
    elide::elide,
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    pictures::Icon,
    privacy::Detail,
    style::{self, faded},
    widgets::RightPress,
};
use place::Hold;

/// The room new messages take, at the monitor's bottom right.
pub const TOASTS_ROOM: Size = Size::new(340.0, 3.0 * (TOAST + 8.0));
const TOAST: f32 = 68.0;
/// How dark the game gets while the overlay is open.
const DIM: Color = Color::from_rgba(0.0, 0.0, 0.0, 0.55);
/// The most conversations to choose from.
const CONVERSATIONS: usize = 60;
/// The most messages the conversation shows.
const MESSAGES: usize = 40;

fn send(event: Event) -> Message {
    Message::Overlay(event)
}

/// The surface: nothing until the monitor's size is known, then what shows
/// where it goes, whichever part of the monitor the surface has.
pub fn view(app: &App, id: iced::window::Id) -> Element<'_, Message> {
    let board = responsive(move |size| match app.overlay.monitor {
        // A widget hears of a press in its own space, so where it was on the
        // surface is noted here.
        Some(monitor) => RightPress::spot(
            board(app, monitor, app.overlay.origin(size)),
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

fn board(app: &App, monitor: Size, origin: Point) -> Element<'_, Message> {
    let open = app.overlay.open;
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
    let put = |place, element| put(place, origin, element);
    for part in parts(app) {
        let place = place_of(app, part, monitor);
        layers = layers.push(put(place, widget(app, part, place.size())));
        if open {
            let bar = Rectangle {
                y: place.y - place::HEADER,
                height: place::HEADER,
                ..place
            };
            layers = layers.push(put(bar, header(app, part)));
            let grip = Rectangle {
                x: place.x + place.width - 18.0,
                y: place.y + place.height - 18.0,
                width: 18.0,
                height: 18.0,
            };
            layers = layers.push(put(grip, self::grip(app, part)));
        }
    }
    if !app.overlay.toasts.is_empty() && (open || over_game(app)) {
        layers = layers.push(put(toasts_place(monitor), toasts(app)));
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

/// `element` at `place` on the monitor, on a surface that starts at
/// `origin`.
fn put<'a>(place: Rectangle, origin: Point, element: Element<'a, Message>) -> Element<'a, Message> {
    pin(container(element).width(place.width).height(place.height))
        .x(place.x - origin.x)
        .y(place.y - origin.y)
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
        Part::Sounds => tr("Soundboard").to_owned(),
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

/// The bar over a widget while the overlay is open: its name, by which it's
/// dragged, its pin and its close button.
fn header(app: &App, part: Part) -> Element<'_, Message> {
    let theme = &app.theme;
    let look = app.look();
    let pinned = pinned(app, part);
    let (pin_icon, pin_label) = if pinned {
        (Icon::Pin, tr("Unpin from game"))
    } else {
        (Icon::PinOff, tr("Pin over game"))
    };
    let name = app.ctx().cover(
        Detail::DisplayNames,
        elide(name_of(app, part))
            .size(13)
            .font(SEMIBOLD)
            .color(theme.text),
    );
    let mut bar = row![container(name).width(Length::Fill)]
        .spacing(2)
        .align_y(Alignment::Center);
    if part == Part::Chat {
        bar = bar.push(
            look.icon_button(
                Icon::ChevronDown,
                tr("Choose a conversation"),
                send(Event::Choose),
            )
            .size(24.0, 15)
            .ink(if app.overlay.choosing {
                theme.accent
            } else {
                theme.muted
            }),
        );
    }
    let bar = bar
        .push(
            look.icon_button(pin_icon, pin_label, send(Event::Pin(part)))
                .size(24.0, 15)
                .ink(if pinned { theme.accent } else { theme.muted }),
        )
        .push(
            look.icon_button(Icon::X, tr("Close"), send(Event::Show(part)))
                .size(24.0, 15),
        );
    let ground = theme.panel;
    mouse_area(
        container(bar)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .padding(Padding::ZERO.left(10).right(3))
            .style(move |_| style::rounded(ground, style::corners([8.0, 8.0, 0.0, 0.0]))),
    )
    .on_press(send(Event::Grab(part, Hold::Move)))
    .interaction(iced::mouse::Interaction::Grab)
    .into()
}

/// The corner a widget is resized by.
fn grip(app: &App, part: Part) -> Element<'_, Message> {
    let ink = app.theme.secondary;
    mouse_area(
        container(
            container(Space::new().width(8).height(8)).style(move |_| container::Style {
                background: Some(ink.into()),
                border: style::round(style::corners([8.0, 0.0, 4.0, 0.0])),
                ..Default::default()
            }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .padding(3),
    )
    .on_press(send(Event::Grab(part, Hold::Resize)))
    .interaction(iced::mouse::Interaction::ResizingDiagonallyDown)
    .into()
}

fn widget(app: &App, part: Part, size: Size) -> Element<'_, Message> {
    let open = app.overlay.open;
    let filled = match part {
        Part::Voice => people(app),
        Part::Chat => chat(app),
        Part::Sounds => crate::call::soundboard(app.ctx()),
        Part::Tile(_) => return tile(app, part, size),
    };
    // Over a game the list of people is only as tall as they are.
    if part == Part::Voice && !open {
        return filled;
    }
    let ground = faded(app.theme.panel, solid(app));
    container(filled)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| style::rounded(ground, style::corners([0.0, 0.0, 8.0, 8.0])))
        .into()
}

/// Who is in the call. Over a game each is a chip of their own.
fn people(app: &App) -> Element<'_, Message> {
    let open = app.overlay.open;
    let voice = &app.client.state().voice;
    let speaking_only = app.layout.overlay.speaking_only && !open;
    if !voice.active() {
        return channels(app);
    }
    let mut list = column![].spacing(if open { 0 } else { 4 });
    for person in &voice.participants {
        if speaking_only && !stage::speaking(person) {
            continue;
        }
        list = list.push(person_row(app, voice, person));
    }
    if open {
        return crate::widgets::scroll_view(list.width(Length::Fill).padding(6))
            .height(Length::Fill)
            .into();
    }
    list.into()
}

/// The voice channels with people in them, to join one.
fn channels(app: &App) -> Element<'_, Message> {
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

/// The conversations to answer in: DMs, and channels with something unread.
fn conversations(app: &App) -> Element<'_, Message> {
    let state = app.client.state();
    let mut list = column![].spacing(2).width(Length::Fill).padding(6);
    let shown = state
        .rooms
        .iter()
        .filter(|room| !room.locked && !room.forum && !room.request)
        .filter(|room| {
            let called = state.voice.room.as_ref() == Some(&room.id);
            room.direct || called || room.mentions > 0 || (room.unread > 0 && !room.muted)
        });
    for room in shown.take(CONVERSATIONS) {
        let icon = if room.direct {
            Icon::MessageCircle
        } else if room.voice {
            Icon::Volume
        } else {
            Icon::Hash
        };
        let server = crate::window_bar::server_of(&room.id).and_then(|id| {
            let server = state.servers.iter().find(|server| server.id == id)?;
            Some(server.name.clone())
        });
        list = list.push(place_row(
            app,
            icon,
            room,
            server,
            Event::Chosen(room.id.clone()),
        ));
    }
    crate::widgets::scroll_view(list)
        .height(Length::Fill)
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
fn note<'a>(theme: &crate::theme::Theme, said: &'static str) -> Element<'a, Message> {
    container(text(said).size(13).color(theme.muted).center())
        .center(Length::Fill)
        .padding(12)
        .into()
}

/// Someone in the call: ringed while they speak, their marks, and, with
/// the overlay open, their stream and camera to put on it. A right click
/// opens their volume, Mute and the rest of their menu.
fn person_row<'a>(
    app: &'a App,
    voice: &'a voice::State,
    person: &'a voice::Participant,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let look = app.look();
    let open = app.overlay.open;
    let speaking = stage::speaking(person);
    let opacity = if person.connected { 1.0 } else { 0.5 };
    let name = shown_name(app, person);
    let ring = if speaking {
        theme.live
    } else {
        Color::TRANSPARENT
    };
    let avatar = container(app.ctx().avatar_animated(
        person.avatar.as_deref(),
        name,
        28.0,
        14.0,
        opacity,
        speaking,
    ))
    .padding(2)
    .style(move |_| container::Style {
        border: iced::Border {
            color: ring,
            width: 2.0,
            radius: 16.0.into(),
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
            .size(14)
            .font(if speaking { BOLD } else { MEDIUM })
            .color(faded(ink, opacity)),
    );
    let mut line = row![
        avatar,
        container(label).width(if open { Length::Fill } else { Length::Shrink }),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if person.muted || person.deafened || person.speaking_blocked {
        let ink = if person.server_muted || person.speaking_blocked {
            theme.danger
        } else {
            theme.muted
        };
        line = line.push(look.glyph(Icon::MicOff, 16, ink));
    }
    if person.deafened {
        let ink = if person.server_deafened {
            theme.danger
        } else {
            theme.muted
        };
        line = line.push(look.glyph(Icon::HeadphoneOff, 16, ink));
    }
    if !open {
        if person.streaming {
            line = line.push(controls::live_pill(theme, None));
        }
        let ground = faded(theme.panel, solid(app));
        return container(line)
            .padding(Padding::from([2, 10]).left(3))
            .style(move |_| style::rounded(ground, 18.0))
            .into();
    }
    let on = |shows: &Focus| app.overlay.tiles.iter().any(|tile| &tile.shows == shows);
    let put = |icon, label: &'static str, shows: Focus| {
        let ink = if on(&shows) {
            theme.accent
        } else {
            theme.secondary
        };
        look.icon_button(icon, label, send(Event::Tile(shows)))
            .size(26.0, 17)
            .ink(ink)
    };
    if stage::camera_shown(app, person) {
        let shows = Focus::Person(person.id.clone());
        line = line.push(put(Icon::Video, tr("Pin camera over game"), shows));
    }
    if person.streaming && !person.local {
        let shows = Focus::Stream(person.id.clone());
        line = line.push(put(Icon::ScreenShare, tr("Pin stream over game"), shows));
    }
    let hover = theme.hover;
    let face = button(line)
        .padding(Padding::from([2, 6]))
        .width(Length::Fill)
        .on_press(Message::Nothing)
        .style(move |_, status| button::Style {
            background: lights(status).then(|| hover.into()),
            border: style::round(6.0),
            ..Default::default()
        });
    let (room, user) = (voice.room.clone().unwrap_or_default(), person.id.clone());
    let pressed = app.ctx().pressed;
    RightPress::new(face, move |_| {
        let at = pressed.get();
        send(Event::Person(room.clone(), user.clone(), None, at))
    })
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
    // A stream's sound and its viewer's own controls are in the menu a
    // right click opens, as on the call's stage.
    match (voice.room.clone(), user.cloned()) {
        (Some(room), Some(user)) if app.overlay.open => {
            let shows = tile.shows.clone();
            let pressed = app.ctx().pressed;
            RightPress::new(
                mouse_area(face).on_press(send(Event::Grab(part, Hold::Move))),
                move |_| {
                    let (room, user) = (room.clone(), user.clone());
                    send(Event::Person(
                        room,
                        user,
                        Some(shows.clone()),
                        pressed.get(),
                    ))
                },
            )
            .into()
        }
        _ => face.into(),
    }
}

fn room(app: &App) -> Option<&yapfast_core::chat::ChatRoom> {
    let state = app.client.state();
    let id = state.selected.as_deref()?;
    let room = state.rooms.iter().find(|room| room.id == id)?;
    Some(room)
}

/// The conversation open in Yapfast: its last messages, and with the
/// overlay open a field to answer in.
fn chat(app: &App) -> Element<'_, Message> {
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
    let shown: Vec<_> = state
        .messages
        .iter()
        .filter(|message| !message.deleted && !message.blocked && !message.ignored)
        .collect();
    let mut list = column![].spacing(8).width(Length::Fill).padding(10);
    let mut before = None;
    for message in &shown[shown.len().saturating_sub(MESSAGES)..] {
        // As the timeline laid it out, its Markdown read.
        let laid = app
            .timeline
            .looks
            .iter()
            .rfind(|look| *look.item == *message.item);
        let body = if !message.body.is_empty() {
            laid.map_or_else(|| message.body.clone(), |look| plain(&look.body.body))
        } else if !message.attachments.is_empty() {
            tr("Attachment").to_owned()
        } else if !message.embeds.is_empty() {
            tr("Embed").to_owned()
        } else {
            continue;
        };
        let mut lines = column![].spacing(2);
        if before != Some(&message.author) {
            let ink = message.color.map_or(theme.text, style::hex);
            lines = lines.push(
                app.ctx().cover(
                    Detail::DisplayNames,
                    text(message.author.as_str())
                        .size(13)
                        .font(SEMIBOLD)
                        .color(ink)
                        .shaping(text::Shaping::Advanced),
                ),
            );
        }
        before = Some(&message.author);
        lines = lines.push(
            text(body)
                .size(14)
                .color(theme.secondary)
                .shaping(text::Shaping::Advanced),
        );
        list = list.push(lines);
    }
    let messages: Element<'_, Message> = if shown.is_empty() {
        note(theme, tr("No messages yet."))
    } else {
        crate::widgets::scroll_view(list)
            .anchor_bottom()
            .height(Length::Fill)
            .into()
    };
    let mut filled = column![messages];
    if app.overlay.open {
        let writes = state.can_write_in(&room.id);
        let mut field = controls::field(
            theme,
            FIELD,
            if writes {
                tr("Message")
            } else {
                tr("You can't write here")
            },
            &app.overlay.draft,
            false,
            writes,
        )
        .size(14);
        if writes {
            field = field
                .on_input(|text| send(Event::Draft(text)))
                .on_submit(send(Event::Send));
        }
        filled = filled.push(container(field).padding(8));
    }
    filled.into()
}

/// A message's words without their looks: a spoiler stays covered, and a
/// custom emoji goes by its name.
fn plain(body: &crate::markdown::Body) -> String {
    let mut words = String::new();
    for part in &body.parts {
        if !words.is_empty() {
            words.push('\n');
        }
        for run in &part.runs {
            match &run.emoji {
                _ if run.hidden => words.extend(run.text.chars().map(|_| '█')),
                Some((_, name)) => words.push_str(name),
                None => words.push_str(&run.text),
            }
        }
    }
    words
}

/// New messages, the last at the bottom. A click opens its conversation.
fn toasts(app: &App) -> Element<'_, Message> {
    let mut list = column![].spacing(8);
    for toast in &app.overlay.toasts {
        list = list.push(self::toast(app, toast));
    }
    container(list)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::End)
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
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let gap = || {
        let line = theme.overlay;
        container(Space::new().width(1).height(24)).style(move |_| style::fill(line))
    };
    if voice.active() {
        bar = bar
            .push(press(
                Icon::PhoneOff,
                tr("Disconnect"),
                theme.danger,
                Message::Call(crate::call::Event::Leave),
            ))
            .push(if voice.sharing.is_some() {
                press(
                    Icon::ScreenShareOff,
                    tr("Stop sharing"),
                    theme.danger,
                    Message::Call(crate::call::Event::StopSharing),
                )
            } else {
                press(
                    Icon::ScreenShare,
                    tr("Share your screen"),
                    theme.text,
                    send(Event::Share),
                )
            });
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
    container(bar)
        .padding(6)
        .style(move |_| style::rounded(ground, 14.0))
        .into()
}
