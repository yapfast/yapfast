//! A name and what follows it on its line (tags, badges, the crown), laid
//! out as Discord's member list lays out `nameAndDecorators`: the name
//! (`flex: 0 1 auto; min-width: 0`) is the part that gives way, cut with
//! "…", and what follows it keeps its own width (the bot tag, crown and
//! boost gem are `flex: 0 0 auto`, Vencord's decorators wrapper is as wide
//! as its badges) and follows the name, not the row's end.
//!
//! Discord's name can give way to nothing when what follows it is wider
//! than the row; its decorators then run past the row's end. Here the name
//! keeps its start ([`NameLine::keep`]), and what follows is cut at the
//! line's end instead.
//!
//! iced's row can't say this: a part that fills a row gets only what the
//! row's other parts leave, so a name that fills its row went to nothing
//! behind enough badges.

use iced::{
    Element, Length, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, renderer,
        widget::{Operation, Tree},
    },
};

use super::Renderer;

/// A name and what follows it, on one line.
pub struct NameLine<'a, M> {
    name: Element<'a, M>,
    after: Element<'a, M>,
    spacing: f32,
    keep: f32,
    whole: bool,
}

/// `name`, then `after` (a row of the line's tags and badges) beside it.
pub fn name_line<'a, M>(
    name: impl Into<Element<'a, M>>,
    after: impl Into<Element<'a, M>>,
) -> NameLine<'a, M> {
    NameLine {
        name: name.into(),
        after: after.into(),
        spacing: 0.0,
        keep: 0.0,
        whole: false,
    }
}

impl<'a, M> NameLine<'a, M> {
    /// The room between the name and what follows it.
    pub fn spacing(mut self, spacing: impl Into<iced::Pixels>) -> Self {
        self.spacing = spacing.into().0;
        self
    }

    /// How much of the name stays when what follows it takes the row: its
    /// start and the ellipsis this wide, or the whole name when shorter.
    pub fn keep(mut self, keep: impl Into<iced::Pixels>) -> Self {
        self.keep = keep.into().0;
        self
    }

    /// Cuts what follows the name between its parts, not through one: the
    /// parts (the row's children) that end inside the line show whole, the
    /// ones after them drop.
    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }

    fn children_ref(&self) -> [&Element<'a, M>; 2] {
        [&self.name, &self.after]
    }

    fn children_mut(&mut self) -> [&mut Element<'a, M>; 2] {
        [&mut self.name, &mut self.after]
    }

    /// Where what follows the name shows: the line's bounds from its start,
    /// or only as far as the last whole part that fits.
    fn shown_after(&self, layout: Layout<'_>) -> Option<Rectangle> {
        let line = layout.bounds();
        let after = layout.children().nth(1)?;
        let bounds = after.bounds();
        let right = line.x + line.width;
        if bounds.x + bounds.width <= right + 0.5 {
            return None;
        }
        let end = if self.whole {
            whole_end(
                bounds.x,
                after.children().map(|part| {
                    let part = part.bounds();
                    part.x + part.width
                }),
                right,
            )
        } else {
            right
        };
        Some(Rectangle {
            width: (end - bounds.x).max(0.0),
            ..bounds
        })
    }

    /// The pointer as what follows the name sees it: none over its cut part.
    fn after_cursor(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> mouse::Cursor {
        match self.shown_after(layout) {
            Some(shown) if cursor.position_over(shown).is_none() => mouse::Cursor::Unavailable,
            _ => cursor,
        }
    }
}

/// Where the shown part of what follows the name ends: the end of the last
/// part that ends by `right`, else where it starts.
fn whole_end(start: f32, ends: impl Iterator<Item = f32>, right: f32) -> f32 {
    ends.filter(|end| *end <= right + 0.5).fold(start, f32::max)
}

/// Where the name ends: its whole width when it fits beside `after`, else
/// what the row leaves it, never under `keep` (or the whole name, when
/// that is shorter), and never past the row's end: what sits after the row
/// there keeps its room.
fn name_room(room: f32, whole: f32, after: f32, gap: f32, keep: f32) -> f32 {
    let kept = whole.min(keep);
    whole.min(room - gap - after).max(kept).min(room.max(0.0))
}

impl<M> Widget<M, Theme, Renderer> for NameLine<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.children_ref().into_iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children_ref());
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max = limits.max();
        let room = max.width;
        // What follows the name, as wide as it is.
        let after = self.after.as_widget_mut().layout(
            &mut tree.children[1],
            renderer,
            &layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, max.height)),
        );
        let after_width = after.size().width;
        let gap = if after_width > 0.0 { self.spacing } else { 0.0 };
        let in_room = |width: f32| layout::Limits::new(Size::ZERO, Size::new(width, max.height));
        let whole =
            self.name
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &in_room(room));
        let width = name_room(room, whole.size().width, after_width, gap, self.keep);
        let name = if width + 0.5 < whole.size().width {
            self.name
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &in_room(width))
        } else {
            whole
        };
        let (name_size, after_size) = (name.size(), after.size());
        let height = name_size.height.max(after_size.height);
        let after_x = name_size.width + gap;
        let name = name.move_to(Point::new(0.0, (height - name_size.height) / 2.0));
        let after = after.move_to(Point::new(after_x, (height - after_size.height) / 2.0));
        let width = (after_x + after_size.width).min(room);
        layout::Node::with_children(Size::new(width, height), vec![name, after])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((child, state), layout) in self
            .children_mut()
            .into_iter()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(state, layout, renderer, operation);
        }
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
        let after_cursor = self.after_cursor(layout, cursor);
        for (((child, state), child_layout), cursor) in self
            .children_mut()
            .into_iter()
            .zip(&mut tree.children)
            .zip(layout.children())
            .zip([cursor, after_cursor])
        {
            child.as_widget_mut().update(
                state,
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let after_cursor = self.after_cursor(layout, cursor);
        self.children_ref()
            .into_iter()
            .zip(&tree.children)
            .zip(layout.children())
            .zip([cursor, after_cursor])
            .map(|(((child, state), layout), cursor)| {
                child
                    .as_widget()
                    .mouse_interaction(state, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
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
        use iced::advanced::Renderer as _;
        let mut children = layout.children();
        let (Some(name), Some(after)) = (children.next(), children.next()) else {
            return;
        };
        self.name.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            name,
            cursor,
            viewport,
        );
        let after_cursor = self.after_cursor(layout, cursor);
        match self.shown_after(layout) {
            None => self.after.as_widget().draw(
                &tree.children[1],
                renderer,
                theme,
                style,
                after,
                after_cursor,
                viewport,
            ),
            // Cut at the line's end, marks above or below it kept.
            Some(shown) if shown.width <= 0.0 => {}
            Some(shown) => {
                let across = Rectangle {
                    y: viewport.y,
                    height: viewport.height,
                    ..shown
                };
                let Some(clip) = across.intersection(viewport) else {
                    return;
                };
                renderer.with_layer(clip, |renderer| {
                    self.after.as_widget().draw(
                        &tree.children[1],
                        renderer,
                        theme,
                        style,
                        after,
                        after_cursor,
                        &clip,
                    );
                });
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, Renderer>> {
        let overlays: Vec<_> = self
            .children_mut()
            .into_iter()
            .zip(&mut tree.children)
            .zip(layout.children())
            .filter_map(|((child, state), layout)| {
                child
                    .as_widget_mut()
                    .overlay(state, layout, renderer, viewport, translation)
            })
            .collect();
        (!overlays.is_empty())
            .then(|| iced::advanced::overlay::Group::with_children(overlays).overlay())
    }
}

impl<'a, M: 'a> From<NameLine<'a, M>> for Element<'a, M> {
    fn from(line: NameLine<'a, M>) -> Self {
        Element::new(line)
    }
}

#[cfg(test)]
mod tests {
    use iced::{
        Element, Settings, Size,
        widget::{Row, Space, container, row},
    };
    use iced_test::{Simulator, selector::Candidate};

    use super::{name_line, name_room, whole_end};
    use crate::{elide::elide, testing::Message};

    const NAME: &str = "micechanthelongestnamehere";
    const KEEP: f32 = 48.0;

    /// A member row's name line `room` wide, `badges` chips 30 px wide after
    /// the name: where its name shows, and what it reads.
    fn shown_name(room: f32, badges: usize) -> (f32, f32, String) {
        crate::testing::install_fonts();
        let chips: Row<'_, Message> =
            row((0..badges).map(|_| Element::from(Space::new().width(30.0).height(16.0))))
                .spacing(4);
        let line: Element<'_, Message> =
            container(name_line(elide(NAME).size(16), chips).spacing(4).keep(KEEP))
                .width(room)
                .into();
        let mut ui = Simulator::with_size(Settings::default(), Size::new(600.0, 100.0), line);
        ui.find(|candidate: Candidate<'_>| match candidate {
            Candidate::Text {
                content, bounds, ..
            } => Some((bounds.x, bounds.width, content.to_owned())),
            _ => None,
        })
        .expect("the name shows")
    }

    #[test]
    fn a_narrow_row_with_many_badges_keeps_the_names_start_and_its_ellipsis() {
        // Ten badges (336 px) in a 170 px row: Discord's name would give
        // way to nothing.
        let (x, width, shown) = shown_name(170.0, 10);
        assert_eq!(x, 0.0);
        assert!((KEEP - 8.0..=KEEP).contains(&width), "{width} px of name");
        let start = shown.strip_suffix('…').expect("cut with an ellipsis");
        assert!(!start.is_empty() && NAME.starts_with(start), "{shown}");
    }

    #[test]
    fn the_name_gives_way_first_and_only_as_far_as_the_badges_need() {
        // Two badges (64 px) and the gap: the name has the rest, cut.
        let (_, width, shown) = shown_name(170.0, 2);
        assert!(width > KEEP && width <= 170.0 - 64.0 - 4.0, "{width} px");
        assert!(shown.ends_with('…'), "{shown}");
        // Room for it all: the whole name.
        let (_, _, shown) = shown_name(560.0, 2);
        assert_eq!(shown, NAME);
    }

    #[test]
    fn a_short_name_is_never_widened_or_cut() {
        assert_eq!(name_room(170.0, 30.0, 300.0, 4.0, KEEP), 30.0);
        assert_eq!(name_room(170.0, 30.0, 0.0, 0.0, KEEP), 30.0);
        assert_eq!(name_room(170.0, 200.0, 300.0, 4.0, KEEP), KEEP);
        assert_eq!(name_room(170.0, 200.0, 60.0, 4.0, KEEP), 106.0);
    }

    #[test]
    fn what_follows_is_cut_between_its_parts() {
        // Parts ending at 20, 50 and 90 in a line ending at 60: the first
        // two show, the third drops.
        assert_eq!(whole_end(10.0, [20.0, 50.0, 90.0].into_iter(), 60.0), 50.0);
        // The first one is cut already: none shows.
        assert_eq!(whole_end(10.0, [70.0, 90.0].into_iter(), 60.0), 10.0);
        // One ending at the line's end shows.
        assert_eq!(whole_end(10.0, [60.0].into_iter(), 60.0), 60.0);
    }

    #[test]
    fn the_name_never_runs_past_a_row_narrower_than_what_it_keeps() {
        // A row with 30 px left: its marks after it keep their room.
        assert_eq!(name_room(30.0, 200.0, 300.0, 4.0, KEEP), 30.0);
        assert_eq!(name_room(0.0, 200.0, 300.0, 4.0, KEEP), 0.0);
        assert_eq!(name_room(30.0, 20.0, 300.0, 4.0, KEEP), 20.0);
    }
}
