//! A child drawn moved, for a card sliding in or out of its corner.

use iced::{Element, Rectangle, Vector};
use yapfast_iced_kit::widgets::{At, Hooks, Renderer, Stateless, Wrap};

/// Its child drawn moved by `by`, for a card sliding in or out; where it
/// takes the pointer stays.
struct Nudge {
    by: Vector,
}

/// `child` drawn moved by `by` ([`Nudge`]).
pub fn nudge<'a, M: 'a>(child: impl Into<Element<'a, M>>, by: Vector) -> Element<'a, M> {
    if by == Vector::ZERO {
        return child.into();
    }
    Wrap::new(child, Nudge { by }).into()
}

impl<M> Hooks<M> for Nudge {
    type State = Stateless;

    fn draw(
        &self,
        _: &Stateless,
        renderer: &mut Renderer,
        _: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        use iced::advanced::Renderer as _;
        renderer.with_transformation(
            iced::Transformation::translate(self.by.x, self.by.y),
            |renderer| child(renderer),
        );
    }

    fn draw_viewport(&self, _child: Rectangle, viewport: Rectangle) -> Rectangle {
        viewport
    }
}
