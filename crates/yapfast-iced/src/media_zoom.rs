//! Zoom, as Discord's client has it, in two places.
//!
//! The picture viewer has one Zoom In / Zoom Out toggle: in, the picture
//! grows to 2.5 times its fitted size (about the point clicked, or its
//! middle from the button); a drag or the wheel moves it about, kept over
//! the room it shows in; a click without a drag, or the button again,
//! fits it back. Stepping to another picture fits it too.
//!
//! A stream or screen share shown large comes closer with the wheel, about
//! the pointer, 1.1 times a notch from its fitted size up to 5 times; a
//! drag moves it while it's closer, and it never leaves its tile. Cameras
//! and videos in messages don't zoom.

use std::time::{Duration, Instant};

use iced::{
    Event, Point, Rectangle, Size, Transformation, Vector,
    advanced::{Renderer as _, Shell},
    mouse, touch, window,
};

use crate::widgets::{At, Hooks, Inner, Renderer, Wrap};

// ---------------------------------------------------------------------------
// The picture viewer

/// How large a zoomed picture is, as Discord's media viewer zooms.
pub const PICTURE_SCALE: f32 = 2.5;
/// How long it takes to grow or fit back.
const PICTURE_MOVE: Duration = Duration::from_millis(180);
/// A press let go within this far of where it went down is a click.
const CLICK_SLOP: f32 = 20.0;
/// A wheel's notch, in the pixels a browser moves for one.
const NOTCH: f32 = 100.0;

/// The picture's fitted size and the room it may grow into.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub fitted: Size,
    pub room: Size,
}

/// What's done to a picture's zoom.
#[derive(Clone, Copy, Debug)]
pub enum Picture {
    /// Zoom in, keeping the point this far from the picture's middle
    /// where it is.
    In(Vector),
    Out,
    /// The bar's button: in about the middle, or out.
    Toggle,
    /// Moved by a drag or the wheel.
    Pan(Vector),
}

/// A picture's zoom in the viewer.
#[derive(Clone, Copy, Debug, Default)]
pub struct PictureZoom {
    zoomed: bool,
    /// How far the zoomed picture's middle is from the room's.
    offset: Vector,
    /// While it moves: since when, and the scale and offset it left.
    from: Option<(Instant, f32, Vector)>,
}

impl PictureZoom {
    pub fn zoomed(self) -> bool {
        self.zoomed
    }

    /// Zoomed, or still fitting back.
    pub fn active(self) -> bool {
        self.zoomed || self.from.is_some()
    }

    fn scale(self) -> f32 {
        if self.zoomed { PICTURE_SCALE } else { 1.0 }
    }

    /// The scale and offset it's drawn at, `now`.
    pub fn at(self, now: Instant) -> (f32, Vector) {
        let Some((start, scale, offset)) = self.from else {
            return (self.scale(), self.offset);
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= PICTURE_MOVE {
            return (self.scale(), self.offset);
        }
        let t = elapsed.as_secs_f32() / PICTURE_MOVE.as_secs_f32();
        let eased = 1.0 - (1.0 - t).powi(3);
        (
            scale + (self.scale() - scale) * eased,
            offset + (self.offset - offset) * eased,
        )
    }

    pub fn moving(self, now: Instant) -> bool {
        self.from
            .is_some_and(|(start, ..)| now.saturating_duration_since(start) < PICTURE_MOVE)
    }

    /// The move that began at `start` is over.
    pub fn settle(&mut self, start: Instant) {
        if self.from.is_some_and(|(began, ..)| began == start) {
            self.from = None;
        }
    }

    /// The box the picture shows in: its fitted size, or while zoomed (and
    /// as it fits back) as much of the room as the zoomed picture covers.
    pub fn viewport(self, room: Room) -> Size {
        let scale = match self.from {
            Some((_, from, _)) => self.scale().max(from),
            None => self.scale(),
        };
        Size::new(
            (room.fitted.width * scale)
                .min(room.room.width)
                .max(room.fitted.width),
            (room.fitted.height * scale)
                .min(room.room.height)
                .max(room.fitted.height),
        )
    }

    pub fn apply(&mut self, change: Picture, room: Room, animate: bool) {
        self.apply_at(change, room, animate, Instant::now());
    }

    fn apply_at(&mut self, change: Picture, room: Room, animate: bool, now: Instant) {
        let (zoomed, offset) = match change {
            Picture::Toggle => (!self.zoomed, Vector::ZERO),
            Picture::In(point) if !self.zoomed => (true, point * -(PICTURE_SCALE - 1.0)),
            Picture::Out if self.zoomed => (false, Vector::ZERO),
            Picture::Pan(by) if self.zoomed => {
                // A drag follows the pointer at once.
                self.offset = kept(self.offset + by, room, PICTURE_SCALE);
                self.from = None;
                return;
            }
            _ => return,
        };
        let (scale, from) = self.at(now);
        self.from = animate.then_some((now, scale, from));
        self.zoomed = zoomed;
        self.offset = kept(offset, room, self.scale());
    }

    /// The picture, which the viewer lays out at [`Self::viewport`] with
    /// the fitted picture in its middle, taking the clicks, drags and the
    /// wheel that zoom and move it.
    pub fn view<'a, M: 'a>(
        self,
        picture: impl Into<iced::Element<'a, M>>,
        room: Room,
        change: fn(Picture, Room) -> M,
        settled: fn(Instant) -> M,
    ) -> iced::Element<'a, M> {
        Wrap::new(
            picture,
            PictureArea {
                zoom: self,
                room,
                change,
                settled,
            },
        )
        .into()
    }
}

/// `offset` held so the picture at `scale` covers the room it shows in,
/// on each side it's larger than that room.
fn kept(offset: Vector, room: Room, scale: f32) -> Vector {
    let side = |offset: f32, fitted: f32, room: f32| {
        let grown = fitted * scale;
        let most = ((grown - grown.min(room)) / 2.0).max(0.0);
        offset.clamp(-most, most)
    };
    Vector::new(
        side(offset.x, room.fitted.width, room.room.width),
        side(offset.y, room.fitted.height, room.room.height),
    )
}

struct PictureArea<M> {
    zoom: PictureZoom,
    room: Room,
    change: fn(Picture, Room) -> M,
    settled: fn(Instant) -> M,
}

/// A press on the picture: where it went down, and where the pointer
/// was last.
#[derive(Default)]
struct Pressed(Option<(Point, Point)>);

impl<M> Hooks<M> for PictureArea<M> {
    type State = Pressed;

    fn update(
        &mut self,
        state: &mut Pressed,
        event: &Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some((start, ..)) = self.zoom.from
        {
            if self.zoom.moving(*now) {
                shell.request_redraw();
            } else {
                shell.publish((self.settled)(start));
            }
        }
        child.update(shell);
        if shell.is_event_captured() {
            return;
        }
        let (change, room) = (self.change, self.room);
        let over = |point: Point| at.bounds.contains(point) && at.viewport.contains(point);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(point) = at.cursor.position().filter(|point| over(*point)) {
                    state.0 = Some((point, point));
                    shell.capture_event();
                }
            }
            Event::Touch(touch::Event::FingerPressed { position, .. }) if over(*position) => {
                state.0 = Some((*position, *position));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                let point = match event {
                    Event::Touch(touch::Event::FingerMoved { position, .. }) => Some(*position),
                    _ => at.cursor.position(),
                };
                if let (Some((_, last)), Some(point)) = (state.0.as_mut(), point)
                    && self.zoom.zoomed
                {
                    let by = point - *last;
                    *last = point;
                    if by != Vector::ZERO {
                        shell.publish(change(Picture::Pan(by), room));
                    }
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                let Some((down, last)) = state.0.take() else {
                    return;
                };
                let point = match event {
                    Event::Touch(touch::Event::FingerLifted { position, .. }) => *position,
                    _ => at.cursor.position().unwrap_or(last),
                };
                if !self.zoom.zoomed {
                    shell.publish(change(Picture::In(point - at.bounds.center()), room));
                } else if down.distance(point) < CLICK_SLOP {
                    shell.publish(change(Picture::Out, room));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if self.zoom.zoomed && at.cursor.position().is_some_and(over) =>
            {
                let by = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => Vector::new(x, y) * NOTCH,
                    mouse::ScrollDelta::Pixels { x, y } => {
                        Vector::new(x, y) * (1.0 / crate::widgets::pixel_scale())
                    }
                };
                shell.publish(change(Picture::Pan(by), room));
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn interaction(&self, _: &Pressed, at: At, child: mouse::Interaction) -> mouse::Interaction {
        if !at.cursor.is_over(at.bounds) {
            child
        } else if self.zoom.zoomed {
            mouse::Interaction::ZoomOut
        } else {
            mouse::Interaction::ZoomIn
        }
    }

    fn draw(
        &self,
        _: &Pressed,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let (scale, offset) = self.zoom.at(Instant::now());
        if scale == 1.0 && offset == Vector::ZERO {
            child(renderer);
            return;
        }
        let middle = at.bounds.center();
        let transform = Transformation::translate(middle.x + offset.x, middle.y + offset.y)
            * Transformation::scale(scale)
            * Transformation::translate(-middle.x, -middle.y);
        renderer.with_layer(at.bounds, |renderer| {
            renderer.with_transformation(transform, child);
        });
    }
}

// ---------------------------------------------------------------------------
// A stream shown large

/// The most a stream comes closer, as Discord's client lets it.
pub const STREAM_MOST: f32 = 5.0;
/// How much closer or further a press of the zoom controls' magnifiers
/// brings it, as Discord's buttons step.
pub const STREAM_STEP: f32 = 0.25;
/// How much closer a wheel's notch brings it.
const STREAM_NOTCH: f32 = 1.1;

/// A stream's zoom: its scale, and how far its middle is moved from the
/// tile's, as a part of the tile's size so it holds as the tile grows to
/// full screen and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamZoom {
    scale: f32,
    offset: Vector,
}

impl Default for StreamZoom {
    fn default() -> Self {
        Self {
            scale: 1.0,
            offset: Vector::ZERO,
        }
    }
}

impl StreamZoom {
    pub fn scale(self) -> f32 {
        self.scale
    }

    pub fn zoomed(self) -> bool {
        self.scale > 1.0
    }

    /// The wheel turned `notches` (up is closer) with the pointer `at`,
    /// from the tile's middle as a part of its size: what's under the
    /// pointer stays there. As in Discord's client, a turn counts for a
    /// notch at most.
    pub fn wheel(&mut self, notches: f32, at: Vector) {
        let scale =
            (self.scale * STREAM_NOTCH.powf(notches.clamp(-1.0, 1.0))).clamp(1.0, STREAM_MOST);
        self.about(scale, at);
    }

    /// Brought to `scale` about the tile's middle, as the zoom controls'
    /// magnifiers and slider do.
    pub fn set(&mut self, scale: f32) {
        self.about(scale.clamp(1.0, STREAM_MOST), Vector::ZERO);
    }

    /// At `scale`, what's `at` (from the tile's middle, as a part of its
    /// size) kept where it is.
    fn about(&mut self, scale: f32, at: Vector) {
        if scale == self.scale {
            return;
        }
        let grown = scale / self.scale;
        self.offset = kept_in_tile(at + (self.offset - at) * grown, scale);
        self.scale = scale;
    }

    /// Moved by a drag, as a part of the tile's size.
    pub fn pan(&mut self, by: Vector) {
        self.offset = kept_in_tile(self.offset + by, self.scale);
    }

    /// The frame's `picture`, fitted in `tile`, as the zoom draws it.
    pub fn bounds(self, picture: Rectangle, tile: Rectangle) -> Rectangle {
        if !self.zoomed() {
            return picture;
        }
        let middle = tile.center();
        Rectangle::new(
            Point::new(
                middle.x + (picture.x - middle.x) * self.scale + self.offset.x * tile.width,
                middle.y + (picture.y - middle.y) * self.scale + self.offset.y * tile.height,
            ),
            Size::new(picture.width * self.scale, picture.height * self.scale),
        )
    }

    /// A large tile's stream, taking the wheel and, while it's closer,
    /// the drags.
    pub fn view<'a, M: Clone + 'a>(
        self,
        frame: impl Into<iced::Element<'a, M>>,
        wheel: impl Fn(f32, Vector) -> M + 'a,
        pan: impl Fn(Vector) -> M + 'a,
        click: Option<M>,
    ) -> iced::Element<'a, M> {
        Wrap::new(
            frame,
            StreamArea {
                zoomed: self.zoomed(),
                wheel: Box::new(wheel),
                pan: Box::new(pan),
                click,
            },
        )
        .into()
    }
}

/// `offset` held so the tile, grown `scale` times about its middle, still
/// covers itself.
fn kept_in_tile(offset: Vector, scale: f32) -> Vector {
    let most = (scale - 1.0) / 2.0;
    Vector::new(offset.x.clamp(-most, most), offset.y.clamp(-most, most))
}

/// How many notches the wheel turned, up counting as more.
pub fn notches(delta: mouse::ScrollDelta) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => y,
        mouse::ScrollDelta::Pixels { y, .. } => y / crate::widgets::pixel_scale() / NOTCH,
    }
}

struct StreamArea<'a, M> {
    zoomed: bool,
    wheel: Box<dyn Fn(f32, Vector) -> M + 'a>,
    pan: Box<dyn Fn(Vector) -> M + 'a>,
    click: Option<M>,
}

/// Where the pointer was last while the left button is down on it.
#[derive(Default)]
struct Dragged(Option<Point>, bool);

impl<M: Clone> Hooks<M> for StreamArea<'_, M> {
    type State = Dragged;

    fn update(
        &mut self,
        state: &mut Dragged,
        event: &Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        child.update(shell);
        let size = at.bounds.size();
        if size.width < 1.0 || size.height < 1.0 {
            return;
        }
        let part = |by: Vector| Vector::new(by.x / size.width, by.y / size.height);
        match event {
            // Not taken: the tile's double click still goes full screen.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.0 = at
                    .cursor
                    .position_over(at.bounds)
                    .filter(|_| !shell.is_event_captured());
                state.1 = false;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.0.take().is_some()
                    && !state.1
                    && !shell.is_event_captured()
                    && at.cursor.is_over(at.bounds)
                    && let Some(click) = &self.click
                {
                    shell.publish(click.clone());
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some(last), Some(point)) = (state.0.as_mut(), at.cursor.position()) {
                    let by = point - *last;
                    *last = point;
                    if self.zoomed && by != Vector::ZERO {
                        state.1 = true;
                        shell.publish((self.pan)(part(by)));
                    }
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if !shell.is_event_captured() => {
                let Some(point) = at.cursor.position_over(at.bounds) else {
                    return;
                };
                let notches = notches(*delta);
                if notches != 0.0 {
                    shell.publish((self.wheel)(notches, part(point - at.bounds.center())));
                }
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn interaction(
        &self,
        state: &Dragged,
        at: At,
        child: mouse::Interaction,
    ) -> mouse::Interaction {
        if !self.zoomed || !at.cursor.is_over(at.bounds) {
            child
        } else if state.0.is_some() {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::Grab
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        fitted: Size::new(400.0, 300.0),
        room: Size::new(800.0, 600.0),
    };

    #[test]
    fn a_picture_zooms_about_the_point_clicked_and_stays_over_its_room() {
        let mut zoom = PictureZoom::default();
        zoom.apply(Picture::In(Vector::new(40.0, -20.0)), ROOM, false);
        assert!(zoom.zoomed());
        // What was 40 right of the middle stays under the pointer.
        assert_eq!(zoom.at(Instant::now()), (2.5, Vector::new(-60.0, 30.0)));
        // 1000 by 750 in a room of 800 by 600: 100 by 75 to either side.
        zoom.apply(Picture::Pan(Vector::new(-500.0, 500.0)), ROOM, false);
        assert_eq!(zoom.at(Instant::now()).1, Vector::new(-100.0, 75.0));
        assert_eq!(zoom.viewport(ROOM), ROOM.room);
        zoom.apply(Picture::Out, ROOM, false);
        assert_eq!(zoom.at(Instant::now()), (1.0, Vector::ZERO));
        assert_eq!(zoom.viewport(ROOM), ROOM.fitted);
    }

    #[test]
    fn the_button_zooms_about_the_middle_and_a_drag_needs_a_zoom() {
        let mut zoom = PictureZoom::default();
        zoom.apply(Picture::Pan(Vector::new(10.0, 0.0)), ROOM, false);
        assert_eq!(zoom.at(Instant::now()), (1.0, Vector::ZERO));
        zoom.apply(Picture::Toggle, ROOM, false);
        assert_eq!(zoom.at(Instant::now()), (2.5, Vector::ZERO));
        zoom.apply(Picture::Toggle, ROOM, false);
        assert!(!zoom.zoomed());
    }

    #[test]
    fn a_picture_fitting_back_starts_where_it_was() {
        let start = Instant::now();
        let mut zoom = PictureZoom::default();
        zoom.apply_at(Picture::Toggle, ROOM, true, start);
        assert_eq!(zoom.at(start).0, 1.0);
        let middle = start + PICTURE_MOVE / 2;
        let (scale, _) = zoom.at(middle);
        assert!(scale > 2.0 && scale < 2.5);
        zoom.apply_at(Picture::Toggle, ROOM, true, middle);
        assert_eq!(zoom.at(middle).0, scale);
        // The room stays large until it has fitted back.
        assert_eq!(zoom.viewport(ROOM), ROOM.room);
        assert_eq!(zoom.at(middle + PICTURE_MOVE).0, 1.0);
        zoom.settle(middle);
        assert_eq!(zoom.viewport(ROOM), ROOM.fitted);
    }

    #[test]
    fn a_stream_comes_closer_a_notch_at_a_time_up_to_five_times() {
        let mut zoom = StreamZoom::default();
        zoom.wheel(-1.0, Vector::ZERO);
        assert!(!zoom.zoomed(), "no further out than fitted");
        zoom.wheel(3.0, Vector::ZERO);
        assert!(
            (zoom.scale() - 1.1).abs() < 1e-5,
            "a turn counts for a notch"
        );
        // From fitted, with the pointer on the tile's corner: the corner
        // stays under it, and the picture can move no further that way.
        let mut zoom = StreamZoom::default();
        for _ in 0..40 {
            zoom.wheel(1.0, Vector::new(0.5, 0.5));
        }
        assert_eq!(zoom.scale(), 5.0);
        let near = |a: Vector, b: Vector| (a - b).x.abs() < 1e-4 && (a - b).y.abs() < 1e-4;
        assert!(
            near(zoom.offset, Vector::new(-2.0, -2.0)),
            "{:?}",
            zoom.offset
        );
        zoom.pan(Vector::new(1.0, -1.0));
        assert!(
            near(zoom.offset, Vector::new(-1.0, -2.0)),
            "{:?}",
            zoom.offset
        );
    }

    #[test]
    fn the_zoom_controls_step_about_the_middle_within_fitted_and_five_times() {
        let mut zoom = StreamZoom::default();
        zoom.set(zoom.scale() + STREAM_STEP);
        assert_eq!(zoom.scale(), 1.25);
        assert_eq!(zoom.offset, Vector::ZERO, "about the middle");
        // Moved to a side, a step out keeps the picture over its tile.
        zoom.pan(Vector::new(0.125, 0.0));
        zoom.set(zoom.scale() - STREAM_STEP);
        assert!(!zoom.zoomed());
        assert_eq!(zoom.offset, Vector::ZERO);
        zoom.set(9.0);
        assert_eq!(zoom.scale(), STREAM_MOST);
    }

    #[derive(Clone, Debug, PartialEq)]
    enum Heard {
        Collapse,
        Wheel(f32, Vector),
        Pan(Vector),
        Double,
    }

    /// A tile of 200 by 100 holding a stream at `zoom`, its double click
    /// full screen's: what the pointer at `at` does to it.
    fn on_tile(
        zoom: StreamZoom,
        at: Point,
        act: impl FnOnce(&mut iced_test::Simulator<'_, Heard>),
    ) -> Vec<Heard> {
        let stream = zoom.view(
            iced::widget::Space::new().width(200).height(100),
            Heard::Wheel,
            Heard::Pan,
            None,
        );
        let tile = iced::widget::mouse_area(stream).on_double_click(Heard::Double);
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            Size::new(200.0, 100.0),
            tile,
        );
        ui.point_at(at);
        act(&mut ui);
        ui.into_messages().collect()
    }

    #[test]
    fn clicking_a_zoomed_stream_collapses_it_but_dragging_does_not() {
        use iced::{Event, mouse};
        let mut zoom = StreamZoom::default();
        zoom.set(2.0);
        let stream = zoom.view(
            iced::widget::Space::new().width(200).height(100),
            Heard::Wheel,
            Heard::Pan,
            Some(Heard::Collapse),
        );
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            Size::new(200.0, 100.0),
            stream,
        );
        let left = mouse::Button::Left;
        ui.point_at(Point::new(100.0, 50.0));
        ui.simulate([
            Event::Mouse(mouse::Event::ButtonPressed(left)),
            Event::Mouse(mouse::Event::ButtonReleased(left)),
            Event::Mouse(mouse::Event::ButtonPressed(left)),
        ]);
        let to = Point::new(110.0, 50.0);
        ui.point_at(to);
        ui.simulate([
            Event::Mouse(mouse::Event::CursorMoved { position: to }),
            Event::Mouse(mouse::Event::ButtonReleased(left)),
        ]);
        let messages: Vec<_> = ui.into_messages().collect();
        assert_eq!(
            messages.iter().filter(|m| **m == Heard::Collapse).count(),
            1
        );
        assert!(messages.iter().any(|m| matches!(m, Heard::Pan(_))));
    }

    #[test]
    fn the_wheel_zooms_a_stream_and_a_double_click_still_goes_full_screen() {
        let left = mouse::Button::Left;
        let heard = on_tile(StreamZoom::default(), Point::new(150.0, 50.0), |ui| {
            ui.simulate([
                Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
                }),
                Event::Mouse(mouse::Event::ButtonPressed(left)),
                Event::Mouse(mouse::Event::ButtonReleased(left)),
                Event::Mouse(mouse::Event::ButtonPressed(left)),
                Event::Mouse(mouse::Event::ButtonReleased(left)),
            ]);
        });
        assert_eq!(
            heard,
            [Heard::Wheel(1.0, Vector::new(0.25, 0.0)), Heard::Double]
        );
    }

    #[test]
    fn a_drag_moves_a_stream_only_while_its_closer() {
        let drag = |zoom: StreamZoom| {
            on_tile(zoom, Point::new(100.0, 50.0), |ui| {
                ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(
                    mouse::Button::Left,
                ))]);
                let to = Point::new(120.0, 40.0);
                ui.point_at(to);
                ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: to })]);
            })
        };
        assert!(drag(StreamZoom::default()).is_empty());
        let mut closer = StreamZoom::default();
        closer.wheel(1.0, Vector::ZERO);
        assert_eq!(drag(closer), [Heard::Pan(Vector::new(0.1, -0.1))]);
    }

    #[test]
    fn a_closer_stream_keeps_what_was_under_the_pointer() {
        let tile = Rectangle::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));
        let mut zoom = StreamZoom::default();
        assert_eq!(zoom.bounds(tile, tile), tile);
        // Halfway between the left edge and the middle.
        zoom.wheel(1.0, Vector::new(-0.25, 0.0));
        let drawn = zoom.bounds(tile, tile);
        let x = drawn.x + 0.25 * drawn.width;
        assert!((x - 50.0).abs() < 1e-3, "{x}");
    }
}
