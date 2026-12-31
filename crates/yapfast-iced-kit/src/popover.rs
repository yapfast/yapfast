//! A widget with something that opens from it: suggestions over a field, a
//! dropdown under its button, a menu over the composer's +. The popup is
//! drawn in iced's overlay layer, over everything else, placed by the
//! widget's own bounds on screen (above it or below it, as wide as it or at
//! its own width, its left or right edge level with the widget's or centred
//! on it), and kept
//! inside the window. While it's open it takes the pointer over all of it,
//! from what's under it too; a press
//! outside both says so, for a popup that closes then, and goes no further.

use std::time::{Duration, Instant};

use iced::{
    Element, Length, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, tree},
    },
};

type Renderer = iced::Renderer;

/// Where the popup opens from the widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Over it, its foot `gap` above the widget's top; under it if there's
    /// no room.
    Above,
    /// Under it, unless there's more room over it.
    Below,
    /// Right of it, centred on its height; left of it if there's no room.
    Beside,
}

/// How wide the popup is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width {
    /// The widget's own width.
    Same,
    /// Its own, laid out at most this wide, with its left edge level with
    /// the widget's (or its right, `Popover::right`).
    Own(f32),
    /// At least the widget's own width, wider where its content needs it, up
    /// to this wide (and the window's): a list of long names.
    Fit(f32),
}

/// The space kept between a popup and the window's edges.
const MARGIN: f32 = 8.0;

/// How long the pointer may take from the widget to a popup beside it,
/// over what lies between.
const CROSSING: Duration = Duration::from_millis(500);

/// Where the pointer was last on the widget, from its corner, and when.
#[derive(Default)]
struct Last(Option<(Vector, Instant)>);

pub struct Popover<'a, M> {
    base: Element<'a, M>,
    popup: Option<Element<'a, M>>,
    side: Side,
    width: Width,
    gap: f32,
    right: bool,
    centred: bool,
    outside: Option<M>,
    on_leave: Option<M>,
}

impl<'a, M: Clone> Popover<'a, M> {
    pub fn new(base: impl Into<Element<'a, M>>, popup: Option<Element<'a, M>>, side: Side) -> Self {
        Self {
            base: base.into(),
            popup,
            side,
            width: Width::Same,
            gap: 8.0,
            right: false,
            centred: false,
            outside: None,
            on_leave: None,
        }
    }

    pub fn width(mut self, width: Width) -> Self {
        self.width = width;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// The popup's right edge level with the widget's.
    pub fn right(mut self) -> Self {
        self.right = true;
        self
    }

    /// The popup centred across the widget, as a slider wider than its
    /// button.
    pub fn centred(mut self) -> Self {
        self.centred = true;
        self
    }

    /// What a press outside the popup and the widget says.
    pub fn outside(mut self, message: M) -> Self {
        self.outside = Some(message);
        self
    }

    /// What leaving the widget, its popup, and the gap between them says:
    /// for an interactive tooltip or hover card that stays open as the
    /// pointer crosses from the widget into the popup.
    pub fn on_leave(mut self, message: M) -> Self {
        self.on_leave = Some(message);
        self
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Popover<'_, M> {
    fn size(&self) -> Size<Length> {
        self.base.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.base.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Last>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Last::default())
    }

    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.base)];
        if let Some(popup) = &self.popup {
            children.push(Tree::new(popup));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.popup {
            Some(popup) => tree.diff_children(&[&self.base, popup]),
            None => tree.diff_children(std::slice::from_ref(&self.base)),
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.base
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.base
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Some(at) = cursor.position_over(layout.bounds()) {
            tree.state.downcast_mut::<Last>().0 =
                Some((at - layout.bounds().position(), Instant::now()));
        }
        self.base.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.base.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.base.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let last = tree.state.downcast_ref::<Last>().0;
        let (base_tree, rest) = tree.children.split_first_mut()?;
        let inner =
            self.base
                .as_widget_mut()
                .overlay(base_tree, layout, renderer, viewport, translation);
        let popup = match (&mut self.popup, rest.first_mut()) {
            (Some(popup), Some(tree)) => Some(overlay::Element::new(Box::new(Open {
                popup,
                tree,
                base: layout.bounds() + translation,
                last,
                side: self.side,
                width: self.width,
                gap: self.gap,
                right: self.right,
                centred: self.centred,
                outside: self.outside.clone(),
                on_leave: self.on_leave.clone(),
            }))),
            _ => None,
        };
        match (inner, popup) {
            (None, None) => None,
            (Some(one), None) | (None, Some(one)) => Some(one),
            (Some(inner), Some(popup)) => {
                Some(overlay::Group::with_children(vec![inner, popup]).overlay())
            }
        }
    }
}

impl<'a, M: Clone + 'a> From<Popover<'a, M>> for Element<'a, M> {
    fn from(popover: Popover<'a, M>) -> Self {
        Element::new(popover)
    }
}

/// The open popup, in the overlay layer.
struct Open<'a, 'b, M> {
    popup: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    /// The widget's bounds in the window.
    base: Rectangle,
    last: Option<(Vector, Instant)>,
    side: Side,
    width: Width,
    gap: f32,
    right: bool,
    centred: bool,
    outside: Option<M>,
    on_leave: Option<M>,
}

/// The strip between the widget and its popup, across the larger of the
/// two, so crossing the gap from widget to popup doesn't close it.
fn bridge(base: Rectangle, popup: Rectangle) -> Rectangle {
    let x = base.x.min(popup.x);
    let right = (base.x + base.width).max(popup.x + popup.width);
    if popup.y + popup.height <= base.y {
        Rectangle {
            x,
            y: popup.y + popup.height,
            width: right - x,
            height: base.y - (popup.y + popup.height),
        }
    } else if base.y + base.height <= popup.y {
        Rectangle {
            x,
            y: base.y + base.height,
            width: right - x,
            height: popup.y - (base.y + base.height),
        }
    } else {
        // Side by side.
        let y = base.y.min(popup.y);
        let foot = (base.y + base.height).max(popup.y + popup.height);
        let (from, to) = if popup.x >= base.x + base.width {
            (base.x + base.width, popup.x)
        } else {
            (popup.x + popup.width, base.x)
        };
        Rectangle {
            x: from,
            y,
            width: (to - from).max(0.0),
            height: foot - y,
        }
    }
}

/// Whether `at` is on the way from `from` to a popup beside it: between the
/// lines to the ends of the popup's near edge, give or take a few pixels.
fn heading(from: Point, at: Point, popup: Rectangle) -> bool {
    const SLACK: f32 = 4.0;
    let edge = if from.x < popup.x {
        popup.x
    } else {
        popup.x + popup.width
    };
    let way = (at.x - from.x) / (edge - from.x);
    let top = from.y + (popup.y - from.y) * way;
    let foot = from.y + (popup.y + popup.height - from.y) * way;
    (0.0..=1.0).contains(&way) && at.y >= top - SLACK && at.y <= foot + SLACK
}

impl<M> Open<'_, '_, M> {
    /// Whether the pointer is between the widget and its popup: in the gap,
    /// or, for a popup beside it, lately off the widget and on its way.
    fn crossing(&self, cursor: mouse::Cursor, popup: Rectangle) -> bool {
        let gap = bridge(self.base, popup);
        (gap.height > 0.0 && cursor.is_over(gap))
            || (self.side == Side::Beside
                && self
                    .last
                    .zip(cursor.position())
                    .is_some_and(|((from, when), at)| {
                        when.elapsed() < CROSSING && heading(self.base.position() + from, at, popup)
                    }))
    }
}

impl<M: Clone> overlay::Overlay<M, Theme, Renderer> for Open<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let base = self.base;
        let above = base.y - self.gap - MARGIN;
        let below = bounds.height - (base.y + base.height + self.gap) - MARGIN;
        let over = match self.side {
            Side::Above => above >= below.min(120.0),
            Side::Below => below < 120.0 && above > below,
            Side::Beside => false,
        };
        let room = match self.side {
            Side::Beside => bounds.height - 2.0 * MARGIN,
            _ if over => above,
            _ => below,
        }
        .max(0.0);
        let (min, max) = match self.width {
            Width::Same => (base.width, base.width),
            Width::Own(width) => (0.0, width.min(bounds.width - 2.0 * MARGIN)),
            Width::Fit(width) => (
                base.width,
                width.min(bounds.width - 2.0 * MARGIN).max(base.width),
            ),
        };
        let limits = layout::Limits::new(Size::new(min, 0.0), Size::new(max, room));
        let node = self
            .popup
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let size = node.size();
        if self.side == Side::Beside {
            let right = base.x + base.width + self.gap;
            let x = if right + size.width <= bounds.width - MARGIN {
                right
            } else {
                (base.x - self.gap - size.width).max(MARGIN)
            };
            let y = (base.y + (base.height - size.height) / 2.0)
                .min(bounds.height - MARGIN - size.height)
                .max(MARGIN);
            return node.move_to(Point::new(x, y));
        }
        let x = if self.centred {
            base.x + (base.width - size.width) / 2.0
        } else if self.right {
            base.x + base.width - size.width
        } else {
            base.x
        };
        let x = x
            .min(bounds.width - MARGIN - size.width)
            .max(MARGIN.min(base.x));
        let y = if over {
            base.y - self.gap - size.height
        } else {
            base.y + base.height + self.gap
        };
        node.move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        self.popup
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.popup
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        if let Some(leave) = &self.on_leave {
            match event {
                iced::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                    if !cursor.is_over(self.base)
                        && !cursor.is_over(bounds)
                        && !self.crossing(cursor, bounds)
                    {
                        shell.publish(leave.clone());
                        return;
                    }
                }
                iced::Event::Mouse(mouse::Event::WheelScrolled { .. })
                    if !cursor.is_over(bounds) =>
                {
                    shell.publish(leave.clone());
                    return;
                }
                _ => {}
            }
        }
        if let iced::Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && let Some(outside) = &self.outside
            && !cursor.is_over(bounds)
            && !cursor.is_over(self.base)
        {
            // The press closes the popup and goes no further: a dialog
            // under the list stays, a switch under it doesn't flip.
            shell.publish(outside.clone());
            shell.capture_event();
            return;
        }
        self.popup.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        // The popup takes presses on it from what's under it.
        if let iced::Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && cursor.is_over(bounds)
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        let interaction = self
            .popup
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer);
        // iced hides the pointer from what's under an overlay only where the
        // overlay has an interaction: its padding too, or a button under it
        // would light up and show its tooltip.
        if interaction == mouse::Interaction::None
            && (cursor.is_over(bounds)
                || (self.on_leave.is_some()
                    && !cursor.is_over(self.base)
                    && self.crossing(cursor, bounds)))
        {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, Renderer>> {
        self.popup.as_widget_mut().overlay(
            self.tree,
            layout,
            renderer,
            &layout.bounds(),
            Vector::ZERO,
        )
    }
}

#[cfg(test)]
mod tests {
    use iced::{
        Event, Point, Settings, Size,
        widget::{Space, column, container, mouse_area},
    };
    use iced_test::Simulator;

    use super::{Popover, Side, Width};
    use crate::testing::{Message, install_fonts};

    /// A widget 100 px tall that says when the pointer comes onto it, then
    /// a button-sized base whose popup rises over its foot: a slider over
    /// a card's Save, its padding with nothing to point at.
    fn view() -> iced::Element<'static, Message> {
        let under = mouse_area(Space::new().width(100).height(100))
            .on_enter(Message::Copied("under".into()));
        let popup =
            container(Space::new().width(40).height(10)).padding(iced::Padding::ZERO.bottom(30));
        let base = Popover::new(
            Space::new().width(20).height(20),
            Some(popup.into()),
            Side::Above,
        )
        .width(Width::Own(40.0))
        .gap(0.0);
        column![under, base].into()
    }

    /// A 100 px base with a popup of `width` under it, which says when the
    /// pointer comes onto it.
    fn wide(width: Width) -> iced::Element<'static, Message> {
        let popup = mouse_area(container(Space::new().height(10)).width(iced::Length::Fill))
            .on_enter(Message::Copied("popup".into()));
        Popover::new(
            Space::new().width(100).height(20),
            Some(popup.into()),
            Side::Below,
        )
        .width(width)
        .gap(0.0)
        .into()
    }

    #[test]
    fn a_fitting_popup_is_as_wide_as_its_content_needs_and_never_narrower_than_its_base() {
        install_fonts();
        let entered = |width: Width, at: Point| {
            let mut ui =
                Simulator::with_size(Settings::default(), Size::new(400.0, 200.0), wide(width));
            ui.point_at(at);
            ui.simulate([Event::Mouse(iced::mouse::Event::CursorMoved {
                position: at,
            })]);
            ui.into_messages()
                .any(|message| matches!(message, Message::Copied(_)))
        };
        let beside = Point::new(200.0, 25.0);
        assert!(!entered(Width::Same, beside), "as wide as the base");
        assert!(entered(Width::Fit(250.0), beside), "as wide as it asks");
        assert!(
            entered(Width::Fit(40.0), Point::new(90.0, 25.0)),
            "the base's width at least"
        );
        assert!(!entered(Width::Fit(40.0), Point::new(120.0, 25.0)));
    }

    #[test]
    fn its_padding_hides_the_pointer_from_what_is_under_it() {
        install_fonts();
        let entered = |at: Point| {
            let mut ui = Simulator::with_size(Settings::default(), Size::new(200.0, 200.0), view());
            ui.point_at(at);
            ui.simulate([Event::Mouse(iced::mouse::Event::CursorMoved {
                position: at,
            })]);
            ui.into_messages()
                .any(|message| matches!(message, Message::Copied(_)))
        };
        assert!(entered(Point::new(80.0, 80.0)), "beside the popup");
        // In its padding, under its 10 px of content.
        assert!(!entered(Point::new(20.0, 80.0)), "under the popup");
    }

    #[test]
    fn on_leave_keeps_open_across_base_gap_and_popup_then_fires_outside() {
        install_fonts();
        let view = || -> iced::Element<'static, Message> {
            let popup = container(Space::new().width(60).height(20));
            let base = Popover::new(
                Space::new().width(20).height(20),
                Some(popup.into()),
                Side::Above,
            )
            .width(Width::Own(60.0))
            .gap(6.0)
            .centred()
            .on_leave(Message::Copied("left".into()));
            container(base)
                .padding(iced::Padding {
                    top: 130.0,
                    left: 60.0,
                    ..iced::Padding::ZERO
                })
                .into()
        };
        let left = |at: Point| {
            let mut ui = Simulator::with_size(Settings::default(), Size::new(200.0, 200.0), view());
            ui.point_at(at);
            ui.simulate([Event::Mouse(iced::mouse::Event::CursorMoved {
                position: at,
            })]);
            ui.into_messages()
                .any(|message| matches!(message, Message::Copied(_)))
        };
        // Base is at (60..80, 130..150); gap is (40..100, 124..130); popup is (40..100, 104..124).
        assert!(!left(Point::new(70.0, 140.0)), "on the base");
        assert!(
            !left(Point::new(70.0, 127.0)),
            "in the gap between base and popup"
        );
        assert!(!left(Point::new(70.0, 114.0)), "on the popup");
        assert!(left(Point::new(10.0, 10.0)), "outside all three");
        let mut ui = Simulator::with_size(Settings::default(), Size::new(200.0, 200.0), view());
        ui.point_at(Point::new(70.0, 140.0));
        ui.simulate([Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 },
        })]);
        assert!(
            ui.into_messages()
                .any(|message| matches!(message, Message::Copied(_))),
            "scrolling off the popup closes it"
        );
    }

    #[test]
    fn beside_its_base_a_popup_stays_open_across_the_gap() {
        install_fonts();
        // The base 20 px square at (x, 90), its popup 60 by 100 beside it.
        let left = |x: f32, at: Point| {
            let base = Popover::new(
                Space::new().width(20).height(20),
                Some(container(Space::new().width(60).height(100)).into()),
                Side::Beside,
            )
            .width(Width::Own(60.0))
            .on_leave(Message::Copied("left".into()));
            let view: iced::Element<'static, Message> = container(base)
                .padding(iced::Padding {
                    top: 90.0,
                    left: x,
                    ..iced::Padding::ZERO
                })
                .into();
            let mut ui = Simulator::with_size(Settings::default(), Size::new(200.0, 200.0), view);
            ui.point_at(at);
            ui.simulate([Event::Mouse(iced::mouse::Event::CursorMoved {
                position: at,
            })]);
            ui.into_messages().count() > 0
        };
        assert!(!left(20.0, Point::new(30.0, 100.0)), "on the base");
        assert!(!left(20.0, Point::new(44.0, 60.0)), "in the gap");
        assert!(!left(20.0, Point::new(100.0, 60.0)), "on the popup");
        assert!(left(20.0, Point::new(30.0, 60.0)), "over the base");
        assert!(left(20.0, Point::new(120.0, 100.0)), "past the popup");
        // No room at the right: the popup is at its left, from 72 to 132.
        assert!(!left(140.0, Point::new(100.0, 60.0)), "on the popup");
        assert!(!left(140.0, Point::new(136.0, 60.0)), "in the gap");
    }

    #[test]
    fn the_way_to_a_popup_beside_is_between_its_near_corners() {
        let popup = iced::Rectangle::new(Point::new(100.0, 0.0), Size::new(60.0, 100.0));
        let from = Point::new(20.0, 50.0);
        let on_way = |x, y| super::heading(from, Point::new(x, y), popup);
        assert!(on_way(60.0, 30.0) && on_way(60.0, 70.0), "slanting to it");
        assert!(on_way(20.0, 47.0), "a slow start");
        assert!(!on_way(24.0, 80.0), "down, to the next row");
        assert!(!on_way(5.0, 50.0), "away from it");
        // At the left of where the pointer was.
        let at_left = iced::Rectangle::new(Point::new(0.0, 0.0), Size::new(60.0, 100.0));
        let from = Point::new(140.0, 50.0);
        assert!(super::heading(from, Point::new(100.0, 30.0), at_left));
        assert!(!super::heading(from, Point::new(150.0, 50.0), at_left));
    }

    #[test]
    fn on_leave_popover_shows_when_scrolled_far_down_in_a_scrollable() {
        install_fonts();
        let view = || -> iced::Element<'static, Message> {
            let popup = container(iced::widget::text("tip text")).padding(4);
            let base = Popover::new(
                Space::new().width(40).height(20),
                Some(popup.into()),
                Side::Above,
            )
            .width(Width::Own(120.0))
            .gap(6.0)
            .centred()
            .on_leave(Message::Copied("left".into()));
            iced::widget::scrollable(column![Space::new().width(10).height(2000), base])
                .anchor_bottom()
                .height(iced::Length::Fill)
                .into()
        };
        let mut ui = Simulator::with_size(Settings::default(), Size::new(300.0, 300.0), view());
        assert!(
            ui.find("tip text").is_ok(),
            "tooltip overlay renders even when base layout.y exceeds viewport height"
        );
    }
}
