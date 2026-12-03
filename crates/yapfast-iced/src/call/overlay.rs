//! Game Overlay, as Discord's client shows its voice widget over a game:
//! while in a call and playing a game with Yapfast in the background, the
//! people in the call in a corner of the screen, each by their avatar,
//! ringed while they speak, and their name with their mute and deafen.
//!
//! Discord's client draws it inside the game, by hooking its graphics.
//! Yapfast doesn't touch the game: the overlay is a window of its own,
//! see-through, kept over every other, which never takes the focus or the
//! pointer and isn't in the taskbar or Alt+Tab. So it shows over games in
//! a window or borderless, not in exclusive full screen. It's made as the
//! call starts and goes with it; while it has nothing to show it draws
//! nothing. Windows only, as Discord's.

use std::sync::{Arc, OnceLock};

use iced::{
    Alignment, Color, Element, Length, Point, Size, Task,
    widget::{Space, column, container, row, stack, text},
    window,
};

use crate::{
    app::{App, Message},
    call::Event,
    fonts::SEMIBOLD,
    layout::{OverlayCorner, OverlayShow},
    pictures::Icon,
};

/// The overlay's window: room for a dozen people at the large size.
pub const SIZE: Size = Size::new(320.0, 480.0);
/// How far it stays from the screen's edges.
const MARGIN: f32 = 16.0;
/// The ground under a name, as Discord's dark chip.
const CHIP: Color = Color::from_rgba(0.07, 0.07, 0.08, 0.75);

/// The overlay's window while a call has it.
pub struct Overlay {
    pub id: window::Id,
    /// The screen's size, once heard, and the corner it was put in.
    monitor: Option<Size>,
    placed: Option<OverlayCorner>,
}

/// Whether the overlay's window should be there: on Windows, while in a
/// call, unless Game Overlay is off. Tests have it everywhere.
pub fn wanted(app: &App) -> bool {
    (cfg!(windows) || cfg!(test))
        && app.layout.prefs.overlay.unwrap_or(true)
        && app.client.state().voice.active()
}

/// Whether it shows anyone now: a game is being played (as Game Activity
/// detects it) and Yapfast's window isn't in front.
pub fn showing(app: &App) -> bool {
    wanted(app) && !app.shell.focused && app.client.state().discord_playing.is_some()
}

pub fn find(app: &App, id: window::Id) -> bool {
    app.call
        .overlay
        .as_ref()
        .is_some_and(|overlay| overlay.id == id)
}

/// Makes the overlay's window or closes it as [`wanted`] says, and puts it
/// in the corner chosen.
pub fn sync(app: &mut App) -> Task<Message> {
    let want = wanted(app);
    match app.call.overlay.as_mut() {
        None if want => open(app),
        Some(overlay) if !want => {
            let id = overlay.id;
            app.call.overlay = None;
            window::close(id)
        }
        Some(overlay) => {
            let corner = app.layout.prefs.overlay_corner;
            match overlay.monitor {
                Some(monitor) if overlay.placed != Some(corner) => {
                    overlay.placed = Some(corner);
                    window::move_to(overlay.id, place(corner, monitor))
                }
                _ => Task::none(),
            }
        }
        None => Task::none(),
    }
}

/// Makes the window, hidden, then asks for the screen's size to put it in
/// its corner ([`placed`]).
fn open(app: &mut App) -> Task<Message> {
    let (id, opened) = window::open(window::Settings {
        size: SIZE,
        position: window::Position::Specific(Point::ORIGIN),
        visible: false,
        resizable: false,
        decorations: false,
        transparent: true,
        level: window::Level::AlwaysOnTop,
        exit_on_close_request: false,
        platform_specific: platform(),
        ..window::Settings::default()
    });
    app.call.overlay = Some(Overlay {
        id,
        monitor: None,
        placed: None,
    });
    opened.then(|id| {
        window::monitor_size(id)
            .map(move |monitor| Message::Call(Event::OverlayPlaced(id, monitor)))
    })
}

fn platform() -> window::settings::PlatformSpecific {
    #[cfg(windows)]
    {
        window::settings::PlatformSpecific {
            skip_taskbar: true,
            ..Default::default()
        }
    }
    #[cfg(not(windows))]
    {
        Default::default()
    }
}

/// The screen's size heard: the window goes to its corner, then shows
/// without taking the focus, letting the pointer through
/// ([`crate::desktop::Desktop::float_overlay`]: winit's own pointer
/// passthrough leaves a layered window nothing draws in).
pub(super) fn placed(app: &mut App, id: window::Id, monitor: Option<Size>) -> Task<Message> {
    let corner = app.layout.prefs.overlay_corner;
    let Some(overlay) = app.call.overlay.as_mut().filter(|overlay| overlay.id == id) else {
        return Task::none();
    };
    let monitor = monitor.unwrap_or(SIZE);
    overlay.monitor = Some(monitor);
    overlay.placed = Some(corner);
    let shown = window::run(id, |window| {
        #[cfg(windows)]
        crate::desktop::desktop().float_overlay(window);
        let _ = window;
    });
    window::move_to(id, place(corner, monitor)).chain(shown.discard())
}

/// Where the window goes for `corner` of a screen `monitor` big.
pub fn place(corner: OverlayCorner, monitor: Size) -> Point {
    let right = (monitor.width - SIZE.width - MARGIN).max(0.0);
    let bottom = (monitor.height - SIZE.height - MARGIN).max(0.0);
    match corner {
        OverlayCorner::TopLeft => Point::new(MARGIN, MARGIN),
        OverlayCorner::TopRight => Point::new(right, MARGIN),
        OverlayCorner::BottomLeft => Point::new(MARGIN, bottom),
        OverlayCorner::BottomRight => Point::new(right, bottom),
    }
}

/// The window closed by the desktop.
pub fn closed(app: &mut App, id: window::Id) {
    if find(app, id) {
        app.call.overlay = None;
    }
}

/// The theme the overlay's window is drawn in, by which its ground is
/// left see-through ([`is_theme`]).
pub fn theme() -> iced::Theme {
    static THEME: OnceLock<iced::Theme> = OnceLock::new();
    THEME
        .get_or_init(|| iced::Theme::custom("Yapfast Game Overlay", iced::theme::Palette::DARK))
        .clone()
}

pub fn is_theme(theme: &iced::Theme) -> bool {
    match (theme, &self::theme()) {
        (iced::Theme::Custom(this), iced::Theme::Custom(overlay)) => Arc::ptr_eq(this, overlay),
        _ => false,
    }
}

/// The people the overlay shows, as Display Users says: all of them, or
/// only those speaking.
pub fn shown_people(app: &App) -> Vec<&yapfast_core::voice::Participant> {
    let users = app.layout.prefs.overlay_users;
    app.client
        .state()
        .voice
        .participants
        .iter()
        .filter(|person| match users {
            OverlayShow::Always => true,
            OverlayShow::Speaking => crate::call::speaking(person),
            OverlayShow::Never => false,
        })
        .collect()
}

/// The window's view: nothing unless it [`showing`], else the people in
/// its corner.
pub fn view(app: &App) -> Element<'_, Message> {
    if !showing(app) {
        return Space::new().into();
    }
    let prefs = &app.layout.prefs;
    let corner = prefs.overlay_corner;
    let right = matches!(corner, OverlayCorner::TopRight | OverlayCorner::BottomRight);
    let bottom = matches!(
        corner,
        OverlayCorner::BottomLeft | OverlayCorner::BottomRight
    );
    let mut people = column![].spacing(4).align_x(if right {
        Alignment::End
    } else {
        Alignment::Start
    });
    for person in shown_people(app) {
        people = people.push(person_row(app, person));
    }
    container(people)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(if right {
            Alignment::End
        } else {
            Alignment::Start
        })
        .align_y(if bottom {
            Alignment::End
        } else {
            Alignment::Start
        })
        .into()
}

/// Someone's row: their avatar, ringed green while they speak, then their
/// name and marks on a dark chip.
fn person_row<'a>(
    app: &'a App,
    person: &'a yapfast_core::voice::Participant,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let prefs = &app.layout.prefs;
    let small = prefs.overlay_small;
    let side = if small { 24.0 } else { 32.0 };
    let speaking = crate::call::speaking(person);
    let opacity = if person.connected { 1.0 } else { 0.5 };
    let avatar = app.ctx().avatar(
        person.avatar.as_deref(),
        &person.user,
        side,
        side / 2.0,
        opacity,
    );
    // The ring, round the avatar and outside it, as the channel list's.
    let avatar: Element<'a, Message> = if speaking {
        let ring = theme.live;
        let outer = side + 6.0;
        stack![
            avatar,
            crate::widgets::Overhang::new(
                container(Space::new())
                    .width(outer)
                    .height(outer)
                    .style(move |_| iced::widget::container::Style {
                        border: iced::Border {
                            color: ring,
                            width: 2.0,
                            radius: (outer / 2.0).into(),
                        },
                        ..Default::default()
                    }),
                -3.0,
                -3.0,
            ),
        ]
        .into()
    } else {
        avatar
    };
    let named = match prefs.overlay_names {
        OverlayShow::Always => true,
        OverlayShow::Speaking => speaking,
        OverlayShow::Never => false,
    };
    let look = app.look();
    let glyph = if small { 12 } else { 14 };
    let mut chip = row![].spacing(4).align_y(Alignment::Center);
    if named {
        chip = chip.push(
            text(person.user.as_str())
                .size(if small { 12.0 } else { 14.0 })
                .font(SEMIBOLD)
                .color(Color {
                    a: opacity,
                    ..Color::WHITE
                })
                .wrapping(text::Wrapping::None),
        );
    }
    let mut marked = false;
    if person.speaking_blocked || (person.muted && !person.deafened) {
        chip = chip.push(look.glyph(Icon::MicOff, glyph, theme.danger));
        marked = true;
    }
    if person.deafened {
        chip = chip.push(look.glyph(Icon::HeadphoneOff, glyph, theme.danger));
        marked = true;
    }
    let mut face = row![avatar].spacing(6).align_y(Alignment::Center);
    if named || marked {
        face = face.push(
            container(chip)
                .padding([2.0, 6.0])
                .max_width(SIZE.width - side - 16.0)
                .clip(true)
                .style(|_| crate::style::rounded(CHIP, 4.0)),
        );
    }
    // Room for the ring outside the avatar.
    container(face).padding(3).into()
}

/// The window's title, which no one sees but the desktop's lists.
pub const TITLE: &str = "Yapfast Game Overlay";
