//! Streamer mode's cover: what it wraps drawn blurred, as shapes, or under
//! solid bars, while the window may be on someone else's screen.
//!
//! A [`Cover`] lays its child out and hands it every event as it is, so
//! nothing moves and clicks still land; only the drawing changes, by
//! [`Level`]:
//!
//! - Soft and Strong draw the child, then blur what was drawn inside the
//!   cover's bounds. The CPU renderer has no way to read back a layer, so
//!   the blur is a 1 by 1 marker picture in a layer of its own, drawn after
//!   everything under it: the picture hook (`iced_tiny_skia::video`) sees
//!   the marker and blurs the frame's pixels under it in place
//!   ([`blur_frame`]), a box blur run three times (as near a gaussian as
//!   makes no difference) on a copy shrunk to a fraction of the reach, so
//!   a strong blur costs about what a soft one does. Nothing is kept: a
//!   frame that didn't change isn't drawn again at all.
//! - Hidden draws none of the child: each word it finds is a rounded shape
//!   in the shape ink, faces are their shape, and the whole is blurred
//!   softly where the renderer can.
//! - Redacted draws none of the child either: a solid bar over each line of
//!   text, from its first letter to its last, and a solid square or circle
//!   for each face, as a redacted document.
//!
//! Where the text lies is found as the cover is laid out ([`find`]): an
//! operation goes through the child, each widget handing it its children
//! with their own layouts; the kit's [`Elide`](crate::elide::Elide) and
//! [`Piece`](crate::piece::Piece) say where their glyphs lie ([`Probe`]),
//! and iced's text is measured by the shaped paragraph its tree keeps. A
//! face, a picture or anything else drawn as a whole is marked with
//! [`mark`], taken as one shape. Anything neither, at Hidden and Redacted,
//! is simply not drawn.
//!
//! The GPU renderer has no such hook, so there Soft and Strong draw as
//! Hidden ([`Look::blurs`] false).

use std::sync::LazyLock;

use iced::{
    Border, Color, Element, Event, Length, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget,
        graphics::text::Paragraph,
        image::Handle,
        layout, mouse, overlay, renderer,
        text::{Paragraph as _, paragraph::Plain},
        widget::{Operation, Tree, tree},
    },
};

use super::Renderer;

/// How much a cover hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// A light blur: the shapes of words, and a face's colours, still read.
    Soft,
    /// A heavy blur: nothing reads.
    Strong,
    /// No text drawn at all: a rounded shape for each word and face.
    Hidden,
    /// No text drawn at all: a solid bar over each line and a solid square
    /// or circle for each face, as a redacted document.
    Redacted,
}

impl Level {
    pub const ALL: [Level; 4] = [Level::Soft, Level::Strong, Level::Hidden, Level::Redacted];

    /// Its name in settings.
    pub fn label(self) -> &'static str {
        match self {
            Level::Soft => "Soft",
            Level::Strong => "Strong",
            Level::Hidden => "Hidden",
            Level::Redacted => "Redacted",
        }
    }

    /// Its number, 1 to 4, as settings and plugins count them.
    pub fn number(self) -> u8 {
        match self {
            Level::Soft => 1,
            Level::Strong => 2,
            Level::Hidden => 3,
            Level::Redacted => 4,
        }
    }

    pub fn from_number(number: u8) -> Option<Level> {
        Level::ALL.get(usize::from(number).checked_sub(1)?).copied()
    }
}

/// How a cover draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub level: Level,
    /// The pointer resting on it shows what's under, until it leaves.
    pub peek: bool,
    /// The renderer can blur the frame (the CPU one, with [`blur_frame`]
    /// as its picture hook); else Soft and Strong draw as Hidden.
    pub blurs: bool,
    /// The window's pixels to the display's, for the blur's reach.
    pub scale: f32,
    /// How far Soft's and Strong's blurs reach, in the window's pixels.
    pub soft: f32,
    pub strong: f32,
    /// Hidden's shapes, drawn at this colour (its alpha included).
    pub shape: Color,
    /// Redacted's bars and faces.
    pub bar: Color,
}

/// What a marked child is taken as by a cover, whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// A face or a picture: a square with corners this round (half its side
    /// for a circle).
    Shape(f32),
    /// Lines of text a cover can't measure, this tall each.
    Lines(f32),
}

/// Something a cover found to draw over, from the cover's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    /// One line of text: from its first letter to its last, the line's
    /// height.
    Line(Rectangle),
    /// One word on a line, the line's height.
    Word(Rectangle),
    /// A face or a picture, with its corners' radius.
    Shape(Rectangle, f32),
}

/// A child under a cover.
pub struct Cover<'a, M> {
    child: Element<'a, M>,
    look: Look,
}

/// Covers `child`.
pub fn cover<'a, M: 'a>(child: impl Into<Element<'a, M>>, look: Look) -> Cover<'a, M> {
    Cover {
        child: child.into(),
        look,
    }
}

impl<'a, M: 'a> From<Cover<'a, M>> for Element<'a, M> {
    fn from(cover: Cover<'a, M>) -> Self {
        Element::new(cover)
    }
}

/// Whether the pointer rests on it, for a peek.
#[derive(Default)]
struct CoverState {
    over: bool,
    /// What the last layout found to cover, from the cover's corner.
    found: Vec<Found>,
}

impl<M> Cover<'_, M> {
    fn peeking(&self, tree: &Tree) -> bool {
        self.look.peek && tree.state.downcast_ref::<CoverState>().over
    }
}

impl<M> Widget<M, Theme, Renderer> for Cover<'_, M> {
    fn size(&self) -> Size<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.child.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<CoverState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(CoverState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child = self
            .child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        // Where the text, faces and pictures lie: only the levels that
        // draw them as shapes or bars need it.
        let found =
            if matches!(self.look.level, Level::Hidden | Level::Redacted) || !self.look.blurs {
                find(
                    self.child.as_widget_mut(),
                    &mut tree.children[0],
                    Layout::new(&child),
                    renderer,
                )
            } else {
                Vec::new()
            };
        tree.state.downcast_mut::<CoverState>().found = found;
        layout::Node::with_children(child.size(), vec![child])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(child) = layout.children().next() {
            self.child
                .as_widget_mut()
                .operate(&mut tree.children[0], child, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if self.look.peek && matches!(event, Event::Mouse(_)) {
            let over = cursor.is_over(layout.bounds());
            let state = tree.state.downcast_mut::<CoverState>();
            if state.over != over {
                state.over = over;
                shell.request_redraw();
            }
        }
        if let Some(child) = layout.children().next() {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child,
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
        layout
            .children()
            .next()
            .map_or_else(Default::default, |child| {
                self.child.as_widget().mouse_interaction(
                    &tree.children[0],
                    child,
                    cursor,
                    viewport,
                    renderer,
                )
            })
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
        let Some(child) = layout.children().next() else {
            return;
        };
        let bounds = layout.bounds();
        if self.peeking(tree) {
            self.child.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                viewport,
            );
            return;
        }
        let Some(shown) = bounds.intersection(viewport) else {
            return;
        };
        let look = self.look;
        match look.level {
            Level::Soft | Level::Strong if look.blurs => {
                self.child.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    child,
                    cursor,
                    viewport,
                );
                let reach = if look.level == Level::Soft {
                    look.soft
                } else {
                    look.strong
                };
                blur(renderer, bleed(bounds, reach, viewport), reach * look.scale);
            }
            Level::Redacted => {
                let found = &tree.state.downcast_ref::<CoverState>().found;
                draw_bars(renderer, found, bounds.position(), shown, look.bar);
            }
            // Hidden, and Soft and Strong where nothing blurs.
            _ => {
                let found = &tree.state.downcast_ref::<CoverState>().found;
                draw_shapes(renderer, found, bounds.position(), shown, look.shape);
                if look.blurs {
                    blur(
                        renderer,
                        bleed(bounds, look.soft, viewport),
                        look.soft * look.scale,
                    );
                }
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
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        // A tooltip or a card from under the cover would show what it
        // hides: only a peek lets them out.
        if !self.peeking(tree) {
            return None;
        }
        let child = layout.children().next()?;
        self.child.as_widget_mut().overlay(
            &mut tree.children[0],
            child,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Solid bars over each line, and faces filled, in `ink`, `found` from
/// `at`.
fn draw_bars(renderer: &mut Renderer, found: &[Found], at: Point, shown: Rectangle, ink: Color) {
    use iced::advanced::Renderer as _;
    for found in found {
        let (rect, radius) = match found.moved(at) {
            Found::Line(line) => {
                // A redacted line's bar covers the letters' height, with a
                // gap to the next line's so the lines still count.
                let inset = (line.height * 0.08).round();
                (
                    Rectangle {
                        y: line.y + inset,
                        height: (line.height - inset * 2.0).max(1.0),
                        ..line
                    },
                    0.0,
                )
            }
            Found::Shape(rect, radius) => (rect, radius),
            Found::Word(_) => continue,
        };
        if !rect.intersects(&shown) {
            continue;
        }
        renderer.fill_quad(
            renderer::Quad {
                bounds: rect,
                border: Border::default().rounded(radius),
                ..Default::default()
            },
            ink,
        );
    }
}

/// A rounded shape for each word and each face, in `ink`, `found` from
/// `at`.
fn draw_shapes(renderer: &mut Renderer, found: &[Found], at: Point, shown: Rectangle, ink: Color) {
    use iced::advanced::Renderer as _;
    for found in found {
        let (rect, radius) = match found.moved(at) {
            Found::Word(word) => {
                let inset = (word.height * 0.2).round();
                let rect = Rectangle {
                    y: word.y + inset,
                    height: (word.height - inset * 2.0).max(1.0),
                    ..word
                };
                (rect, rect.height / 2.0)
            }
            Found::Shape(rect, radius) => (rect, radius),
            Found::Line(_) => continue,
        };
        if !rect.intersects(&shown) {
            continue;
        }
        renderer.fill_quad(
            renderer::Quad {
                bounds: rect,
                border: Border::default().rounded(radius),
                ..Default::default()
            },
            ink,
        );
    }
}

// ---------------------------------------------------------------------------
// Finding the text

impl Found {
    /// The same, `by` further right and down.
    fn moved(self, by: Point) -> Found {
        let shift = |rect: Rectangle| Rectangle {
            x: rect.x + by.x,
            y: rect.y + by.y,
            ..rect
        };
        match self {
            Found::Line(rect) => Found::Line(shift(rect)),
            Found::Word(rect) => Found::Word(shift(rect)),
            Found::Shape(rect, radius) => Found::Shape(shift(rect), radius),
        }
    }

    fn rect(self) -> Rectangle {
        match self {
            Found::Line(rect) | Found::Word(rect) | Found::Shape(rect, _) => rect,
        }
    }
}

/// What a kit widget that shapes its own text hands a cover's look
/// through `Operation::custom`: where its lines and words lie, worked out
/// from its paragraph (`Elide`, `Piece`).
pub struct Probe(pub Vec<Found>);

/// Everything in `widget` (laid out as `layout`) the cover draws over:
/// each line and word of text, and each marked face or picture.
///
/// Where each lies comes from an operation, which every widget hands its
/// children with their own layouts, so a wrapper that adds no layout of
/// its own (a mouse area, a tooltip) leads nowhere wrong. The kit's own
/// text widgets and marks say what they hold ([`Probe`], [`mark`]); iced's
/// text says only its words, which are matched to the shaped paragraphs
/// its tree keeps, so its lines are measured too; words with none to
/// match cover their whole bounds.
pub fn find<M>(
    widget: &mut dyn Widget<M, Theme, Renderer>,
    tree: &mut Tree,
    layout: Layout<'_>,
    renderer: &Renderer,
) -> Vec<Found> {
    let mut seen = Seen::default();
    widget.operate(tree, layout, renderer, &mut seen);
    let mut paragraphs = Vec::new();
    plains(tree, &mut paragraphs);
    let mut used = vec![false; paragraphs.len()];
    let mut found = seen.found;
    for (bounds, words) in &seen.texts {
        let matched = paragraphs
            .iter()
            .enumerate()
            .find(|(at, plain)| !used[*at] && plain.content() == words);
        match matched {
            Some((at, plain)) => {
                used[at] = true;
                let paragraph = plain.raw();
                let anchor = bounds.anchor(
                    paragraph.min_bounds(),
                    paragraph.align_x(),
                    paragraph.align_y(),
                );
                runs(paragraph, anchor, Some(*bounds), &mut found);
            }
            None => guess(*bounds, words, &mut found),
        }
    }
    // What lies inside a face (its initials) is the face's.
    let shapes: Vec<Rectangle> = found
        .iter()
        .filter_map(|found| match found {
            Found::Shape(rect, _) => Some(*rect),
            _ => None,
        })
        .collect();
    found.retain(|found| {
        matches!(found, Found::Shape(..))
            || !shapes
                .iter()
                .any(|shape| shape.contains(found.rect().center()))
    });
    found.retain(|found| found.rect().width > 0.0 && found.rect().height > 0.0);
    found
}

/// What an operation saw on its way through.
#[derive(Default)]
struct Seen {
    /// iced's texts: their bounds and words.
    texts: Vec<(Rectangle, String)>,
    found: Vec<Found>,
    /// The bounds the kit's widgets said they shaped themselves, whose
    /// own text then comes after and isn't counted again.
    probed: Vec<Rectangle>,
}

impl Operation for Seen {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, bounds: Rectangle, text: &str) {
        if !self.probed.contains(&bounds) && !text.trim().is_empty() {
            self.texts.push((bounds, text.to_owned()));
        }
    }

    fn custom(
        &mut self,
        _id: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        state: &mut dyn std::any::Any,
    ) {
        if let Some(Probe(found)) = state.downcast_mut::<Probe>() {
            self.probed.push(bounds);
            self.found.append(found);
        } else if let Some(MarkState(mark)) = state.downcast_ref::<MarkState>() {
            marked(*mark, bounds, &mut self.found);
        }
    }
}

/// The shaped paragraphs of iced's texts anywhere in `tree`.
fn plains<'t>(tree: &'t Tree, out: &mut Vec<&'t Plain<Paragraph>>) {
    if tree.tag == tree::Tag::of::<Plain<Paragraph>>() {
        out.push(tree.state.downcast_ref::<Plain<Paragraph>>());
    }
    for child in &tree.children {
        plains(child, out);
    }
}

/// Words with no paragraph to measure: a line for each line their bounds
/// hold at a usual height, its words shared out by their letters.
fn guess(bounds: Rectangle, words: &str, found: &mut Vec<Found>) {
    let line = bounds
        .height
        .min(bounds.height / (bounds.height / 20.0).round().max(1.0));
    let lines = (bounds.height / line).round().max(1.0) as usize;
    for at in 0..lines {
        let rect = Rectangle {
            y: bounds.y + at as f32 * line,
            height: line,
            ..bounds
        };
        found.push(Found::Line(rect));
    }
    let letters = words.chars().filter(|c| !c.is_whitespace()).count().max(1) as f32;
    let first = Rectangle {
        height: line,
        ..bounds
    };
    let mut x = first.x;
    let per = first.width / (letters + words.split_whitespace().count() as f32);
    for word in words.split_whitespace() {
        let width = word.chars().count() as f32 * per;
        found.push(Found::Word(Rectangle { x, width, ..first }));
        x += width + per;
    }
}

fn marked(mark: Mark, bounds: Rectangle, found: &mut Vec<Found>) {
    match mark {
        // A radius past half the shorter side is a circle (or a pill).
        Mark::Shape(radius) => found.push(Found::Shape(
            bounds,
            radius.clamp(0.0, bounds.width.min(bounds.height) / 2.0),
        )),
        Mark::Lines(height) => {
            let height = height.max(1.0);
            let count = (bounds.height / height).round().max(1.0) as usize;
            let height = bounds.height / count as f32;
            for line in 0..count {
                let rect = Rectangle {
                    y: bounds.y + line as f32 * height,
                    height,
                    ..bounds
                };
                found.push(Found::Line(rect));
                found.push(Found::Word(rect));
            }
        }
    }
}

/// The lines and words of a shaped paragraph drawn at `at`, kept inside
/// `within` when given (a paragraph laid out wider than its widget).
pub(crate) fn runs(
    paragraph: &Paragraph,
    at: Point,
    within: Option<Rectangle>,
    found: &mut Vec<Found>,
) {
    let first = found.len();
    for run in paragraph.buffer().layout_runs() {
        let top = at.y + run.line_top;
        let height = run.line_height;
        let mut line: Option<(f32, f32)> = None;
        let mut word: Option<(f32, f32)> = None;
        let push_word = |word: &mut Option<(f32, f32)>, found: &mut Vec<Found>| {
            if let Some((left, right)) = word.take() {
                found.push(Found::Word(Rectangle::new(
                    Point::new(at.x + left, top),
                    Size::new(right - left, height),
                )));
            }
        };
        for glyph in run.glyphs {
            let blank = run
                .text
                .get(glyph.start..glyph.end)
                .is_none_or(|cluster| cluster.chars().all(char::is_whitespace));
            if blank || glyph.w <= 0.0 {
                push_word(&mut word, found);
                continue;
            }
            let (left, right) = (glyph.x, glyph.x + glyph.w);
            word = Some(word.map_or((left, right), |(l, r)| (l.min(left), r.max(right))));
            line = Some(line.map_or((left, right), |(l, r)| (l.min(left), r.max(right))));
        }
        push_word(&mut word, found);
        if let Some((left, right)) = line {
            found.push(Found::Line(Rectangle::new(
                Point::new(at.x + left, top),
                Size::new(right - left, height),
            )));
        }
    }
    if let Some(within) = within {
        // A paragraph never draws outside its widget's row by much; what
        // was found beyond it is cut to it, so a bar can't spill.
        let across = Rectangle {
            x: within.x - 1.0,
            width: within.width + 2.0,
            y: f32::MIN / 4.0,
            height: f32::MAX / 2.0,
        };
        for found in &mut found[first..] {
            if let Found::Line(rect) | Found::Word(rect) = found {
                *rect = rect.intersection(&across).unwrap_or(Rectangle {
                    width: 0.0,
                    ..*rect
                });
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Marks

#[derive(Clone, Copy)]
struct MarkState(Mark);

/// A child the cover takes whole as `mark`: a face, a picture, or text it
/// can't read.
pub struct Marked<'a, M> {
    child: Element<'a, M>,
    mark: Mark,
}

/// Marks `child` for covers above it.
pub fn mark<'a, M: 'a>(child: impl Into<Element<'a, M>>, mark: Mark) -> Element<'a, M> {
    Element::new(Marked {
        child: child.into(),
        mark,
    })
}

impl<M> Widget<M, Theme, Renderer> for Marked<'_, M> {
    fn size(&self) -> Size<Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.child.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<MarkState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(MarkState(self.mark))
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        *tree.state.downcast_mut::<MarkState>() = MarkState(self.mark);
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child = self
            .child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(child.size(), vec![child])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        // A cover's look takes it whole, by its own bounds.
        operation.custom(None, layout.bounds(), &mut MarkState(self.mark));
        if let Some(child) = layout.children().next() {
            self.child
                .as_widget_mut()
                .operate(&mut tree.children[0], child, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Some(child) = layout.children().next() {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child,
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
        layout
            .children()
            .next()
            .map_or_else(Default::default, |child| {
                self.child.as_widget().mouse_interaction(
                    &tree.children[0],
                    child,
                    cursor,
                    viewport,
                    renderer,
                )
            })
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
        if let Some(child) = layout.children().next() {
            self.child.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                viewport,
            );
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let child = layout.children().next()?;
        self.child.as_widget_mut().overlay(
            &mut tree.children[0],
            child,
            renderer,
            viewport,
            translation,
        )
    }
}

// ---------------------------------------------------------------------------
// The blur

/// The most a blur reaches, in the display's pixels.
const MOST: usize = 64;

/// The marker pictures, one per reach in the display's pixels, and where
/// their one pixel lies in memory, which is how the hook knows them.
struct Markers {
    handles: Vec<Handle>,
    places: Vec<usize>,
}

static MARKERS: LazyLock<Markers> = LazyLock::new(|| {
    let handles: Vec<Handle> = (0..MOST)
        .map(|reach| Handle::from_rgba(1, 1, vec![reach as u8, 0, 0, 0]))
        .collect();
    let places = handles
        .iter()
        .map(|handle| match handle {
            Handle::Rgba { pixels, .. } => pixels.as_ptr() as usize,
            _ => 0,
        })
        .collect();
    Markers { handles, places }
});

/// Blurs what lies drawn in `bounds` by `reach` display pixels, through the
/// picture hook: a marker in a layer of its own, so it comes after
/// everything drawn under it.
/// What a blur of `reach` over `bounds` works on: them, and at most
/// [`BLEED`] round them. Details are covered one by one (a name beside a
/// covered line), so a blur stays inside its cover and never smears what
/// stands next to it.
fn bleed(bounds: Rectangle, reach: f32, viewport: &Rectangle) -> Rectangle {
    let by = reach.min(BLEED);
    let grown = Rectangle {
        x: bounds.x - by,
        y: bounds.y - by,
        width: bounds.width + by * 2.0,
        height: bounds.height + by * 2.0,
    };
    grown.intersection(viewport).unwrap_or(bounds)
}

/// The most a blur reaches past its cover, in the window's pixels.
const BLEED: f32 = 0.0;

fn blur(renderer: &mut Renderer, bounds: Rectangle, reach: f32) {
    use iced::advanced::Renderer as _;
    let reach = (reach.round().max(1.0) as usize).min(MOST - 1);
    let handle = &MARKERS.handles[reach];
    renderer.with_layer(bounds, |renderer| {
        super::draw_picture(renderer, handle, bounds, [0.0; 4], 1.0);
    });
}

/// The picture hook's part for covers: a marker's pixels under it blurred
/// in place, saying so; anything else is left to others (false).
pub fn blur_frame(draw: &mut iced_tiny_skia::video::Draw<'_>) -> bool {
    if draw.width != 1 || draw.height != 1 {
        return false;
    }
    let place = draw.source.as_ptr() as usize;
    let Some(reach) = MARKERS.places.iter().position(|marker| *marker == place) else {
        return false;
    };
    let [x, y, width, height] = draw.clip;
    if width == 0 || height == 0 || draw.target_width == 0 {
        return true;
    }
    let target_height = (draw.target.len() / (draw.target_width as usize * 4)) as u32;
    // What's read: the clip and a reach round it, inside the marker's own
    // rectangle (so nothing outside the cover bleeds in) and the frame.
    // Past the clip, the frame holds this frame's pixels already drawn,
    // blurred or not; the edge of a redrawn part matches its neighbours.
    let drawn = [
        draw.x.max(0) as u32,
        draw.y.max(0) as u32,
        (draw.x + draw.to_width as i32).clamp(0, draw.target_width as i32) as u32,
        (draw.y + draw.to_height as i32).clamp(0, target_height as i32) as u32,
    ];
    let grow = (reach * 3) as u32;
    let read = [
        x.saturating_sub(grow).max(drawn[0]),
        y.saturating_sub(grow).max(drawn[1]),
        (x + width + grow).min(drawn[2]),
        (y + height + grow).min(drawn[3]),
    ];
    if read[2] <= read[0] || read[3] <= read[1] {
        return true;
    }
    blur_region(
        draw.target,
        draw.target_width as usize,
        [
            read[0] as usize,
            read[1] as usize,
            (read[2] - read[0]) as usize,
            (read[3] - read[1]) as usize,
        ],
        [x as usize, y as usize, width as usize, height as usize],
        reach,
    );
    true
}

/// What a blur works with, kept between blurs: the shrunk copy and its
/// spare for the passes, two of its rows stretched across, and where each
/// written column takes its two shrunk pixels from.
///
/// A pixel's four channels are four 16-bit lanes of one `u64`, so one add
/// or one shift works on all four (none can carry into its neighbour:
/// see each step).
#[derive(Default)]
struct Scratch {
    small: Vec<u64>,
    spare: Vec<u64>,
    wide: [Vec<u64>; 2],
    /// Which shrunk rows `wide` holds stretched.
    held: [usize; 2],
    columns: Vec<(u32, u32, u32)>,
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::default();
}

/// The fixed-point step a stretch back samples by: 1/256 of a pixel.
const STEP: u32 = 256;
/// Each lane's low 14 bits, and low 8.
const LOW14: u64 = 0x3fff_3fff_3fff_3fff;
const LOW8: u64 = 0x00ff_00ff_00ff_00ff;

/// A pixel's bytes in four lanes.
fn spread(pixel: &[u8]) -> u64 {
    u64::from(pixel[0])
        | u64::from(pixel[1]) << 16
        | u64::from(pixel[2]) << 32
        | u64::from(pixel[3]) << 48
}

/// Where a written pixel `at` (from the read region's corner) samples the
/// copy shrunk by `factor` holding `length` pixels across: its two shrunk
/// pixels and how far it lies between them, in 1/256.
fn sample(at: usize, factor: usize, length: usize) -> (u32, u32, u32) {
    let centre = (at * 2 + 1) * STEP as usize / (factor * 2);
    let from = centre.saturating_sub(STEP as usize / 2);
    let first = (from / STEP as usize).min(length - 1);
    let next = (first + 1).min(length - 1);
    let weight = if centre < STEP as usize / 2 {
        0
    } else {
        (from % STEP as usize) as u32
    };
    (first as u32, next as u32, weight)
}

/// `a` and `b` (lanes of 8 bits) mixed `weight` 256ths of the way to `b`.
fn mix(a: u64, b: u64, weight: u32) -> u64 {
    // Each lane at most 255 times 256: no carry out of it.
    ((a * u64::from(STEP - weight) + b * u64::from(weight)) >> 8) & LOW8
}

/// Blurs the pixels of `frame` (4 bytes each, `stride` pixels a row) in
/// `read`, writing back only those in `write` (inside `read`), by `reach`.
///
/// The region is shrunk by a factor of at least two (each pixel the mean
/// of its block), blurred there by passes of a 1-2-1 kernel each way (a
/// gaussian's binomial stand-in, shifts and adds only), and stretched back
/// bilinearly in fixed point, a row of the shrunk copy at a time.
pub fn blur_region(
    frame: &mut [u8],
    stride: usize,
    read: [usize; 4],
    write: [usize; 4],
    reach: usize,
) {
    let [rx, ry, rw, rh] = read;
    let [wx, wy, ww, wh] = write;
    if rw == 0 || rh == 0 || ww == 0 || wh == 0 || reach == 0 {
        return;
    }
    // A shrink to about half the reach, at most 16 (whose block sums fit a
    // lane), and enough passes for the rest: k passes of 1-2-1 spread by
    // the square root of k/2 shrunk pixels.
    let factor = (reach / 2).clamp(2, 16);
    let rest = reach as f32 / factor as f32;
    let passes = ((rest * rest * 2.0 / 4.0).round() as usize).clamp(1, 6);
    let (sw, sh) = (rw.div_ceil(factor), rh.div_ceil(factor));
    SCRATCH.with(|scratch| {
        let scratch = &mut *scratch.borrow_mut();
        let Scratch {
            small,
            spare,
            wide,
            held,
            columns,
        } = scratch;
        small.clear();
        small.resize(sw * sh, 0);
        // Shrunk: each pixel the sum of its block (at most 255 times 256
        // a lane), then its mean times 16, which the passes keep to 14
        // bits.
        for sy in 0..sh {
            let (top, bottom) = (sy * factor, ((sy + 1) * factor).min(rh));
            let out = &mut small[sy * sw..(sy + 1) * sw];
            for y in top..bottom {
                let start = ((ry + y) * stride + rx) * 4;
                let pixels = &frame[start..start + rw * 4];
                for (block, sum) in pixels.chunks(factor * 4).zip(out.iter_mut()) {
                    for pixel in block.as_chunks::<4>().0 {
                        *sum += spread(pixel);
                    }
                }
            }
            let rows = (bottom - top) as u64;
            for (sx, sum) in out.iter_mut().enumerate() {
                let count = rows * (((sx + 1) * factor).min(rw) - sx * factor) as u64;
                let lane = |at: u32| ((*sum >> (16 * at)) & 0xffff) * 16 / count;
                *sum = lane(0) | lane(1) << 16 | lane(2) << 32 | lane(3) << 48;
            }
        }
        spare.clear();
        spare.resize(sw * sh, 0);
        for _ in 0..passes {
            // Across: a lane's 1-2-1 sum is at most 4 times 4080, 14
            // bits; the shift brings the lane above's low bits in at the
            // top, which the mask takes off.
            for (line, out) in small.chunks_exact(sw).zip(spare.chunks_exact_mut(sw)) {
                for (x, cell) in out.iter_mut().enumerate() {
                    let left = line[x.saturating_sub(1)];
                    let right = line[(x + 1).min(sw - 1)];
                    *cell = ((left + (line[x] << 1) + right) >> 2) & LOW14;
                }
            }
            // Down, a row at a time.
            for y in 0..sh {
                let (above, here, below) = (
                    &spare[y.saturating_sub(1) * sw..][..sw],
                    &spare[y * sw..][..sw],
                    &spare[(y + 1).min(sh - 1) * sw..][..sw],
                );
                let out = &mut small[y * sw..(y + 1) * sw];
                for (((cell, above), here), below) in out.iter_mut().zip(above).zip(here).zip(below)
                {
                    *cell = ((above + (here << 1) + below) >> 2) & LOW14;
                }
            }
        }
        // Back to 8 bits a lane, for the stretch.
        for cell in small.iter_mut() {
            *cell = (*cell >> 4) & LOW8;
        }
        columns.clear();
        columns.extend((wx..wx + ww).map(|x| sample(x - rx, factor, sw)));
        for row in wide.iter_mut() {
            row.clear();
            row.resize(ww, 0);
        }
        *held = [usize::MAX; 2];
        // A shrunk row stretched across the written columns, into `wide`'s
        // `slot`, unless it's there already.
        let stretch = |row: usize, slot: usize, wide: &mut [Vec<u64>; 2], held: &mut [usize; 2]| {
            if held[slot] == row {
                return;
            }
            let line = &small[row * sw..(row + 1) * sw];
            for (cell, &(left, right, across)) in wide[slot].iter_mut().zip(columns.iter()) {
                *cell = mix(line[left as usize], line[right as usize], across);
            }
            held[slot] = row;
        };
        for y in wy..wy + wh {
            let (first, next, down) = sample(y - ry, factor, sh);
            stretch(first as usize, 0, wide, held);
            stretch(next as usize, 1, wide, held);
            let start = (y * stride + wx) * 4;
            let pixels = &mut frame[start..start + ww * 4];
            for ((pixel, &above), &below) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(&wide[0])
                .zip(&wide[1])
            {
                let value = mix(above, below, down);
                pixel[0] = value as u8;
                pixel[1] = (value >> 16) as u8;
                pixel[2] = (value >> 32) as u8;
                pixel[3] = (value >> 48) as u8;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                frame.extend_from_slice(&pixel(x, y));
            }
        }
        frame
    }

    #[test]
    fn a_flat_colour_stays_as_it_is() {
        let mut pixels = frame(40, 30, |_, _| [10, 20, 30, 255]);
        blur_region(&mut pixels, 40, [0, 0, 40, 30], [0, 0, 40, 30], 6);
        assert!(pixels.chunks(4).all(|pixel| pixel == [10, 20, 30, 255]));
    }

    #[test]
    fn a_hard_edge_softens_and_only_the_written_part_changes() {
        // Black left half, white right half.
        let mut pixels = frame(
            64,
            16,
            |x, _| if x < 32 { [0, 0, 0, 255] } else { [255; 4] },
        );
        let before = pixels.clone();
        blur_region(&mut pixels, 64, [0, 0, 64, 16], [8, 0, 48, 8], 4);
        let at = |x: usize, y: usize| pixels[(y * 64 + x) * 4];
        // Beside the edge it's grey now, both sides.
        assert!(at(31, 2) > 20 && at(31, 2) < 235, "{}", at(31, 2));
        assert!(at(32, 2) > 20 && at(32, 2) < 235, "{}", at(32, 2));
        // Far from it nothing changed; outside what's written neither.
        assert_eq!(at(9, 2), 0);
        assert_eq!(at(55, 2), 255);
        assert_eq!(&pixels[(12 * 64) * 4..], &before[(12 * 64) * 4..]);
        assert_eq!(at(2, 2), 0);
    }

    #[test]
    fn markers_are_known_by_their_memory_alone() {
        let reach = 5;
        let Handle::Rgba { pixels, .. } = &MARKERS.handles[reach] else {
            panic!("an Rgba marker");
        };
        let mut target = frame(8, 8, |x, _| if x < 4 { [0, 0, 0, 255] } else { [255; 4] });
        let mut draw = iced_tiny_skia::video::Draw {
            source: pixels,
            width: 1,
            height: 1,
            x: 0,
            y: 0,
            to_width: 8,
            to_height: 8,
            clip: [0, 0, 8, 8],
            target: &mut target,
            target_width: 8,
        };
        assert!(blur_frame(&mut draw));
        assert!(target[3 * 4] > 0, "the edge blurred");
        // The same bytes elsewhere in memory aren't a marker.
        let copy = [reach as u8, 0, 0, 0];
        let mut target = frame(8, 8, |_, _| [9; 4]);
        let mut draw = iced_tiny_skia::video::Draw {
            source: &copy,
            width: 1,
            height: 1,
            x: 0,
            y: 0,
            to_width: 8,
            to_height: 8,
            clip: [0, 0, 8, 8],
            target: &mut target,
            target_width: 8,
        };
        assert!(!blur_frame(&mut draw));
    }

    /// Each text's lines are found where they're drawn, whatever wraps
    /// them (a mouse area adds no layout of its own, a tooltip's tree has
    /// more children than its layout), and one text's measure never cuts
    /// another's; a mark is one shape and what's inside it is its own.
    #[test]
    fn find_measures_each_text_where_it_lies() {
        use iced::advanced::renderer::Headless as _;
        use iced::widget::{column, mouse_area, row, text, tooltip};
        crate::testing::install_fonts();
        let renderer = iced_test::futures::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            None,
        ))
        .expect("a headless renderer");
        let mut element: Element<'_, ()> = column![
            row![
                mark(text("AB"), Mark::Shape(100.0)),
                mouse_area(crate::elide::elide("Bob")),
                tooltip(text("2"), text("tip"), tooltip::Position::Top),
            ]
            .spacing(20),
            text("second line"),
        ]
        .into();
        let mut tree = Tree::new(&element);
        let node = element.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(400.0, 200.0)),
        );
        let found = find(
            element.as_widget_mut(),
            &mut tree,
            Layout::new(&node),
            &renderer,
        );
        let lines: Vec<Rectangle> = found
            .iter()
            .filter_map(|found| match found {
                Found::Line(rect) => Some(*rect),
                _ => None,
            })
            .collect();
        let shapes = found
            .iter()
            .filter(|found| matches!(found, Found::Shape(..)))
            .count();
        assert_eq!(shapes, 1, "the mark: {found:?}");
        // Bob, 2, and the second line; the mark's AB is the mark's.
        assert_eq!(lines.len(), 3, "{found:?}");
        assert!(lines.iter().all(|line| line.width > 1.0), "{lines:?}");
        assert!(lines[0].x < lines[1].x, "side by side: {lines:?}");
        assert!(
            lines[2].y > lines[0].y + lines[0].height - 1.0,
            "under: {lines:?}"
        );
    }

    #[test]
    fn levels_count_one_to_four() {
        for level in Level::ALL {
            assert_eq!(Level::from_number(level.number()), Some(level));
        }
        assert_eq!(Level::from_number(0), None);
        assert_eq!(Level::from_number(5), None);
    }
}
