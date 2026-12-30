//! A message in Discord's Compact display, laid out as its CSS lays it:
//! the time first, then the avatar if shown and the name, then the text
//! on the same line, every line after it wrapping back to the text column
//! (`.compact .contents`' padding and negative `text-indent`), as do
//! its pictures, embeds and reactions. A reply's quote sits over the
//! line, from where the name starts, its spine reaching down from over the
//! time's middle.

use iced::{
    Element, Length, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};
use yapfast_iced_kit::piece::Lead;

use crate::app::Message;

/// Between the time and the name, and the name and the text: Discord's
/// `--custom-message-meta-space` and the name's `.25rem` margin.
pub const META_SPACE: f32 = 4.0;
/// From where the reply's quote starts to its avatar: the room the spine's
/// arm takes (`--custom-message-reply-indent`).
pub const REPLY_INDENT: f32 = 10.0;

const TIME: usize = 0;
const HEAD: usize = 1;
const BODY: usize = 2;
/// The text's first part, when it's a line of words.
const FIRST: usize = 3;
const REPLY: usize = 4;
const SPINE: usize = 5;

pub struct Line<'a> {
    /// The time, the avatar and name after it, all under the first line,
    /// the text's first part; then a reply's quote and its spine, when it
    /// has one.
    children: Vec<Element<'a, Message>>,
    /// The first part's lead, which this sets as it lays the part out
    /// after the name; none when the text doesn't start with a line of
    /// words (a code block, a quote, a picture), which then starts under
    /// the name.
    lead: Option<Lead>,
    /// Where the text column starts, from the line's start.
    indent: f32,
}

impl<'a> Line<'a> {
    /// `first` with its `lead` is the text's first part, beside the name.
    pub fn new(
        time: impl Into<Element<'a, Message>>,
        head: impl Into<Element<'a, Message>>,
        body: impl Into<Element<'a, Message>>,
        first: Option<(Element<'a, Message>, Lead)>,
        indent: f32,
    ) -> Self {
        let (first, lead) = match first {
            Some((first, lead)) => (first, Some(lead)),
            None => (iced::widget::Space::new().into(), None),
        };
        Self {
            children: vec![time.into(), head.into(), body.into(), first],
            lead,
            indent,
        }
    }

    /// A reply's (or a used command's) line over it, and the spine down
    /// from it.
    pub fn reply(
        mut self,
        line: impl Into<Element<'a, Message>>,
        spine: impl Into<Element<'a, Message>>,
    ) -> Self {
        self.children.push(line.into());
        self.children.push(spine.into());
        self
    }
}

impl Widget<Message, Theme, iced::Renderer> for Line<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let free = |across: f32| {
            layout::Limits::new(Size::ZERO, Size::new(across.max(0.0), f32::INFINITY))
        };
        let [time, head, body, first, rest @ ..] = &mut self.children[..] else {
            return layout::Node::new(Size::ZERO);
        };
        let [time_tree, head_tree, body_tree, first_tree, rest_trees @ ..] = &mut tree.children[..]
        else {
            return layout::Node::new(Size::ZERO);
        };
        let time_node = time
            .as_widget_mut()
            .layout(time_tree, renderer, &free(f32::INFINITY));
        let time_width = time_node.size().width;
        let after_time = time_width + META_SPACE;
        // The reply's quote over the line, from where the name starts.
        let mut above = 0.0;
        let mut extra = Vec::new();
        if let ([reply, spine], [reply_tree, spine_tree]) = (rest, rest_trees) {
            let at = after_time + REPLY_INDENT;
            let reply_node = reply
                .as_widget_mut()
                .layout(reply_tree, renderer, &free(width - at));
            above = reply_node.size().height;
            let spine_node =
                spine
                    .as_widget_mut()
                    .layout(spine_tree, renderer, &free(f32::INFINITY));
            // Its stem over the time's middle, its arm along the quote's.
            let spine_node =
                spine_node.move_to(Point::new(time_width / 2.0 - 1.0, above / 2.0 - 1.0));
            extra = vec![reply_node.move_to(Point::new(at, 0.0)), spine_node];
        }
        let head_node = head
            .as_widget_mut()
            .layout(head_tree, renderer, &free(width - after_time))
            .move_to(Point::new(after_time, above));
        let head_size = head_node.size();
        let line_end = after_time + head_size.width + META_SPACE;
        // The text runs on after the name, from the text column with room
        // for the name, or from the name's end when the name ends before
        // the column; or starts under the name.
        let first_node = match &self.lead {
            Some(lead) => {
                let left = line_end.min(self.indent);
                lead.set(line_end - left);
                first
                    .as_widget_mut()
                    .layout(first_tree, renderer, &free(width - left))
                    .move_to(Point::new(left, above))
            }
            None => layout::Node::new(Size::ZERO).move_to(Point::new(self.indent, above)),
        };
        let body_top = if self.lead.is_some() {
            above + first_node.size().height
        } else {
            above + head_size.height
        };
        let body_node = body
            .as_widget_mut()
            .layout(body_tree, renderer, &free(width - self.indent))
            .move_to(Point::new(self.indent, body_top));
        let line_height = head_size.height.max(time_node.size().height);
        let time_height = time_node.size().height;
        let time_node =
            time_node.move_to(Point::new(0.0, above + (line_height - time_height) / 2.0));
        let height = (above + line_height).max(body_top + body_node.size().height);
        let mut nodes = vec![time_node, head_node, body_node, first_node];
        nodes.extend(extra);
        layout::Node::with_children(Size::new(width, height), nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(tree, layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // The name and the reply hear before the text, whose first line
        // reaches under them.
        let layouts: Vec<Layout<'_>> = layout.children().collect();
        let order = [HEAD, REPLY, TIME, FIRST, BODY];
        for index in order {
            let (Some(child), Some(layout)) = (self.children.get_mut(index), layouts.get(index))
            else {
                continue;
            };
            child.as_widget_mut().update(
                &mut tree.children[index],
                event,
                *layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
            if shell.is_event_captured() {
                return;
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let layouts: Vec<Layout<'_>> = layout.children().collect();
        for index in [HEAD, REPLY, TIME, FIRST, BODY] {
            let (Some(child), Some(layout)) = (self.children.get(index), layouts.get(index)) else {
                continue;
            };
            if cursor.is_over(layout.bounds()) {
                let interaction = child.as_widget().mouse_interaction(
                    &tree.children[index],
                    *layout,
                    cursor,
                    viewport,
                    renderer,
                );
                if interaction != mouse::Interaction::default() || index == BODY {
                    return interaction;
                }
            }
        }
        mouse::Interaction::default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let layouts: Vec<Layout<'_>> = layout.children().collect();
        for (index, child) in self.children.iter().enumerate() {
            let Some(child_layout) = layouts.get(index) else {
                continue;
            };
            // The spine's arm ends where the quote's avatar starts.
            if index == SPINE
                && let Some(reply) = layouts.get(REPLY)
            {
                let bounds = child_layout.bounds();
                let clip = Rectangle::new(
                    bounds.position(),
                    Size::new((reply.bounds().x - bounds.x).max(0.0), bounds.height),
                );
                renderer.with_layer(clip, |renderer| {
                    child.as_widget().draw(
                        &tree.children[index],
                        renderer,
                        theme,
                        style,
                        *child_layout,
                        cursor,
                        &clip,
                    );
                });
                continue;
            }
            child.as_widget().draw(
                &tree.children[index],
                renderer,
                theme,
                style,
                *child_layout,
                cursor,
                viewport,
            );
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        overlay::from_children(
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a> From<Line<'a>> for Element<'a, Message> {
    fn from(line: Line<'a>) -> Self {
        Element::new(line)
    }
}
