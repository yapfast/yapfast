//! Dragging a channel's, a thread's or a DM's row out of the sidebar onto
//! the conversation's right half, for the plugin whose manifest takes row
//! drags (`row_drags: ["beside"]`), as the owner's split view drags a row
//! into split view. A row whose press opens it arms the drag as it's
//! pressed (`Event::Press`); once the pointer has moved [`START`] px with the
//! button still down, a faint copy of the row follows it and the right half
//! lights as a drop zone while the pointer is over it. Let go there, the
//! plugin hears `row_drop { room, zone: "beside" }`, the person's gesture,
//! and answers it (`ui.open_beside`); let go anywhere else, or Escape, and
//! nothing happens. A row that drags to rearrange the channels goes the same
//! way once the pointer leaves the list: `arrange` asks [`over_zone`] as it's
//! let go. The window follows the pointer only while a drag is armed, and
//! draws all of it itself: the plugin never sees the pointer.

use iced::{
    Alignment, Element, Length, Point, Subscription, Task,
    widget::{Space, column, container, row, stack},
};

use crate::{
    app::{App, Message},
    controls::placed,
    elide::elide,
    fonts::{BOLD, MEDIUM},
    icons::Icon,
    style::{faded, rounded},
};

/// How far the pointer goes with the button down before a press is a drag.
pub const START: f32 = 8.0;
/// How faint the copy following the pointer is.
const GHOST: f32 = 0.7;
/// The one drop zone there is: beside the conversation.
#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only a plugin takes a drop")
)]
pub const BESIDE: &str = "beside";

/// A row pressed while a plugin takes rows dragged beside.
#[derive(Clone, Debug)]
pub struct RowDrag {
    pub room: String,
    name: String,
    icon: Icon,
    /// Where it was pressed, and where the pointer is now, in the window.
    from: Point,
    at: Point,
    /// It moved far enough to be a drag.
    pub dragging: bool,
}

#[derive(Clone)]
pub enum Event {
    /// The row of `room` was pressed: the drag is armed, and the press
    /// does what it did.
    Press(String, Box<Message>),
    /// The pointer moved, in the window.
    At(Point),
    /// The button went up.
    Drop,
    /// Escape: nothing happens.
    Cancel,
}

/// The enabled plugin that takes rows dragged beside the conversation, and
/// isn't turned off here.
#[cfg(feature = "plugins")]
pub fn taker(app: &App) -> Option<String> {
    let state = app.client.state();
    let taker = state.plugins.as_ref()?.row_drag_taker(BESIDE)?;
    if state
        .plugin_slots
        .as_deref()
        .is_some_and(|slots| slots.is_off_here(taker.as_str()))
    {
        return None;
    }
    Some(taker.to_string())
}

#[cfg(not(feature = "plugins"))]
pub fn taker(_: &App) -> Option<String> {
    None
}

/// Rows drag toward the conversation's right half: a plugin takes them.
pub fn drags(app: &App) -> bool {
    taker(app).is_some()
}

/// Whether a room's row may be dragged beside: a Discord channel, thread or
/// DM that can show beside the open room, or the open room itself (which
/// the plugin moves beside); not the one that shows beside already.
pub fn draggable(app: &App, room: &str) -> bool {
    let state = app.client.state();
    let beside = state
        .aside
        .as_ref()
        .is_some_and(|aside| aside.split && aside.room == room);
    !beside && (state.can_show_beside(room) || state.selected.as_deref() == Some(room))
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Press(room, then) => {
            if drags(app)
                && draggable(app, &room)
                && let Some(listed) = app
                    .client
                    .state()
                    .rooms
                    .iter()
                    .find(|listed| listed.id == room)
            {
                let at = app.pressed.get();
                app.row_drag = Some(RowDrag {
                    room: room.clone(),
                    name: listed.name.clone(),
                    icon: if listed.direct {
                        Icon::Dm
                    } else {
                        crate::sidebar::room_icon(listed)
                    },
                    from: at,
                    at,
                    dragging: false,
                });
            }
            return app.update(*then);
        }
        Event::At(at) => {
            if let Some(drag) = &mut app.row_drag {
                drag.at = at;
                drag.dragging |= drag.from.distance(at) >= START;
            }
        }
        Event::Drop => {
            let Some(drag) = app.row_drag.take() else {
                return Task::none();
            };
            if drag.dragging && over_zone(app, drag.at) {
                return dropped(app, drag.room);
            }
        }
        Event::Cancel => app.row_drag = None,
    }
    Task::none()
}

/// A room let go on the drop zone: the plugin that takes row drags hears it,
/// its gesture.
#[cfg_attr(
    not(feature = "plugins"),
    allow(
        clippy::needless_pass_by_ref_mut,
        reason = "only a plugin hears a drop"
    )
)]
pub fn dropped(app: &mut App, room: String) -> Task<Message> {
    #[cfg(feature = "plugins")]
    if let Some(plugin) = taker(app) {
        app.client
            .dispatch(yapfast_core::application::Action::PluginInput(
                yapfast_core::plugins::Input::RowDrop {
                    plugin,
                    room,
                    zone: BESIDE.to_owned(),
                },
            ));
        return app.sync();
    }
    #[cfg(not(feature = "plugins"))]
    let _ = (app, room);
    Task::none()
}

/// The conversation's right half, where a row dropped goes beside: left,
/// top, width and height in the window.
fn zone(app: &App) -> (f32, f32, f32, f32) {
    let left = crate::conversation::chat_left(app);
    let right = crate::conversation::chat_right(app).max(left);
    let middle = left + (right - left) / 2.0;
    let top = app.shell.frame.height - app.window.height;
    (middle, top, right - middle, app.window.height)
}

/// Whether `at`, in the window, is over the drop zone.
pub fn over_zone(app: &App, at: Point) -> bool {
    let (left, top, width, height) = zone(app);
    at.x >= left && at.x <= left + width && at.y >= top && at.y <= top + height
}

/// The pointer's moves and the button's release while a drag is armed, and
/// Escape.
pub fn subscription(app: &App) -> Option<Subscription<Message>> {
    app.row_drag.as_ref()?;
    Some(iced::event::listen_with(|event, _, _| match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::RowDrag(Event::At(position)))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::RowDrag(Event::Drop))
        }
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            ..
        }) => Some(Message::RowDrag(Event::Cancel)),
        _ => None,
    }))
}

/// While a row is dragged toward the conversation's right half: the drop
/// zone over it, lit while the pointer is over it, and the faint copy of the
/// row under the pointer. A channel dragged to rearrange shows the zone too
/// once the pointer leaves the sidebar (`arrange::beside_target`).
pub fn view(app: &App) -> Option<Element<'_, Message>> {
    let (at, name, icon) = match &app.row_drag {
        Some(drag) if drag.dragging => (drag.at, drag.name.as_str(), drag.icon),
        _ => crate::arrange::beside_target(app)?,
    };
    let ctx = app.ctx();
    let theme = ctx.look.theme;
    let lit = over_zone(app, at);
    let (left, top, width, height) = zone(app);
    let accent = theme.accent;
    let radius = theme.radius(8.0);
    let words = column![
        ctx.look.glyph(Icon::ArrowsLeftRight, 28, theme.text),
        elide("Open in split view")
            .size(16)
            .font(BOLD)
            .color(theme.text),
    ]
    .spacing(8)
    .align_x(Alignment::Center);
    let drop = container(words)
        .center_x(width)
        .center_y(height)
        .style(move |_| iced::widget::container::Style {
            border: iced::Border {
                color: accent,
                width: 2.0,
                radius: radius.into(),
            },
            ..rounded(faded(accent, if lit { 0.28 } else { 0.1 }), radius)
        });
    let ink = faded(theme.text, GHOST);
    let ground = faded(theme.active, GHOST);
    let ghost_radius = theme.radius(4.0);
    let ghost = container(
        row![
            ctx.look.glyph(icon, 18, ink),
            elide(name).size(15).font(MEDIUM).color(ink),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([0, 10])
    .height(30)
    .width(Length::Shrink)
    .align_y(Alignment::Center)
    .style(move |_| rounded(ground, ghost_radius));
    Some(
        stack![
            Space::new().width(Length::Fill).height(Length::Fill),
            placed(drop, left, top),
            placed(ghost, at.x + 12.0, at.y + 12.0),
        ]
        .into(),
    )
}
