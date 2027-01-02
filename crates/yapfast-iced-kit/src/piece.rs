//! Text in the timeline that can be selected across messages: a press on a
//! message's text starts a selection, dragging over others extends it
//! through every author, time and text between, and Ctrl+C copies it.
//!
//! iced's text widgets can't be selected at all, so each piece (a message's
//! author, its time, its text) is a `Piece` holding its own shaped paragraph,
//! which hit-tests the pointer and draws the part of the selection that falls
//! in it. The selection itself is the app's: two `Mark`s, ordered by message,
//! piece, line and byte, so a piece is told only the range it shows.

use std::{
    borrow::Cow,
    hash::{Hash, Hasher},
    sync::Arc,
};

use iced::{
    Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget,
        graphics::text::{Paragraph, cosmic_text},
        layout, mouse, renderer,
        text::{self, LineHeight, Paragraph as _, Span, Wrapping},
        widget::{Operation, Tree, tree},
    },
};

use crate::fonts::REGULAR;

type Renderer = iced::Renderer;

/// Which piece of a row's text a mark is in: 0 its author, 1 its time,
/// then its body's parts from [`FIRST_PART`], then its embeds'.
pub type PartNo = u16;

/// Where a body's parts are in a selection: the piece its first part is
/// (0 and 1 are the author and time).
pub const FIRST_PART: PartNo = 2;
/// A place in the timeline's text: the message (by its place in the
/// timeline), the piece of it (0 author, 1 time, 2 text), and the line and
/// byte in that piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mark {
    pub row: usize,
    pub part: PartNo,
    pub line: usize,
    pub index: usize,
}

/// What a piece reports, with its message's item: the mark's row is the
/// message's place as the view was built, which a batch handled first may
/// have moved.
#[derive(Clone, Debug)]
pub enum Select {
    /// A press on text starts a selection at a point or over a range.
    Start(Mark, Mark, Arc<str>),
    /// The pointer, dragging, is over this place.
    To(Mark, Arc<str>),
}

/// A picture over a span that moves: a custom emoji that plays. The piece
/// tells it of each of the window's redraws while its span is laid out,
/// and draws it where the span is.
pub trait Moving {
    /// Whether it plays only under the pointer and `cursor` is over it,
    /// its top left at `at` and in `viewport`.
    fn hovered(&self, at: Point, viewport: &Rectangle, cursor: mouse::Cursor) -> bool;

    /// A redraw at `now`, with the picture's top left at `at`: the frame
    /// that fell due is made, if the picture is in `viewport`, and when
    /// the next falls due is said.
    fn redraw(
        &self,
        at: Point,
        viewport: &Rectangle,
        cursor: mouse::Cursor,
        now: std::time::Instant,
    ) -> Option<std::time::Instant>;

    /// Draws the frame showing, its top left at `at`.
    fn draw(&self, renderer: &mut Renderer, at: Point, viewport: &Rectangle, cursor: mouse::Cursor);
}

/// How a plugin's words move, a frame at a time while they're in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    /// Each letter bobs, a little after the one before it.
    Wiggle,
    /// The letters cycle through the rainbow's colours.
    Rainbow,
}

/// How long a moving span waits between frames: 20 a second, enough for
/// letters that bob and cheap beside a playing emoji.
const MOTION_FRAME: std::time::Duration = std::time::Duration::from_millis(50);

/// A hover line's ground and ink, as the window's tooltips are.
#[derive(Clone, Copy, Debug)]
pub struct TipLook {
    pub ground: Color,
    pub ink: Color,
}

/// The part of the selection within one piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    None,
    All,
    /// From and to, as line and byte.
    Range((usize, usize), (usize, usize)),
}

/// Extra copies behind shaped text for a theme's shadow, glow,
/// outline and embossed edge. This stays independent of the kit [`Theme`]
/// so package-only decoration does not enlarge Wired's theme boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextLight {
    pub shadow: Option<(Color, Vector)>,
    pub glow: Option<(Color, f32)>,
    pub outline: Option<(Color, f32)>,
    pub emboss: bool,
}

pub(crate) fn draw_light(
    renderer: &mut Renderer,
    paragraph: &Paragraph,
    at: Point,
    viewport: Rectangle,
    light: TextLight,
) {
    use iced::advanced::text::Renderer as _;

    let mut draw = |offset: Vector, color: Color| {
        renderer.fill_paragraph(paragraph, at + offset, color, viewport);
    };
    if let Some((color, offset)) = light.shadow {
        draw(offset, color);
    }
    if light.emboss {
        draw(
            Vector::new(-1.0, -1.0),
            Color::from_rgba8(255, 255, 255, 0.35),
        );
        draw(Vector::new(1.0, 1.0), Color::from_rgba8(0, 0, 0, 0.5));
    }
    let around = [
        Vector::new(-1.0, 0.0),
        Vector::new(1.0, 0.0),
        Vector::new(0.0, -1.0),
        Vector::new(0.0, 1.0),
        Vector::new(-0.707, -0.707),
        Vector::new(0.707, -0.707),
        Vector::new(-0.707, 0.707),
        Vector::new(0.707, 0.707),
    ];
    if let Some((color, reach)) = light.glow.filter(|(_, reach)| *reach > 0.0) {
        // Slint builds the soft edge from a wide and a half-wide stroked
        // copy in this colour (the theme's at a third of its alpha). Here
        // each stroke is eight shifted copies, which pile up where they
        // overlap: each takes the share that eight of them make up to it.
        let each = Color {
            a: 1.0 - (1.0 - color.a).powf(1.0 / around.len() as f32),
            ..color
        };
        for radius in [reach, reach / 2.0] {
            for direction in around {
                draw(direction * radius, each);
            }
        }
    }
    if let Some((color, width)) = light.outline.filter(|(_, width)| *width > 0.0) {
        for direction in around {
            draw(direction * width, color);
        }
    }
}

impl Part {
    /// The part of `from..to` (in order) in the piece `row`, `part`.
    pub fn of(from: Mark, to: Mark, row: usize, part: PartNo) -> Self {
        let here = (row, part);
        let (start, end) = ((from.row, from.part), (to.row, to.part));
        if here < start || here > end {
            return Part::None;
        }
        let first = if here == start {
            (from.line, from.index)
        } else {
            (0, 0)
        };
        let last = if here == end {
            (to.line, to.index)
        } else {
            (usize::MAX, usize::MAX)
        };
        if first == (0, 0) && last == (usize::MAX, usize::MAX) {
            Part::All
        } else if first == last {
            Part::None
        } else {
            Part::Range(first, last)
        }
    }
}

/// A link pressed says where it goes and where the press was
/// (`on_link`); a selection started or dragged over the piece says so
/// (`on_select`); a right press on a link names it (`on_link_menu`) and
/// leaves the press to what's round the piece, which opens the menu.
pub struct Piece<'a, M> {
    on_link: fn(String, Point) -> M,
    on_link_menu: Option<fn(String) -> M>,
    on_link_drag: Option<LinkDrag<M>>,
    on_select: fn(Select) -> M,
    /// Its text in runs, a link's naming where a click on it goes.
    spans: Vec<Span<'a, &'a str, Font>>,
    /// What the text is, so it's shaped again only when it changes.
    stamp: u64,
    row: usize,
    /// Its message's item; a piece of no message selects nothing.
    item: Option<Arc<str>>,
    part: PartNo,
    size: f32,
    line_height: f32,
    color: Color,
    light: TextLight,
    hover_effect: Option<crate::elide::HoverTextEffect>,
    fill: bool,
    /// Wraps at the width it's given though it takes only its own width
    /// (a bubble's words, which hug them).
    wraps: bool,
    /// A line that doesn't fit its room is cut to it, ending in "…" (see
    /// [`Piece::ellipsis`]).
    ellipsis: bool,
    /// A press here starts a selection; the author's starts a click instead.
    starts: bool,
    /// A selection is being dragged: the pointer's place over this piece is
    /// reported.
    dragging: bool,
    drag_inside: bool,
    selected: Part,
    highlight: Color,
    /// Pictures drawn over spans, by the span's place: custom emoji.
    pictures: Vec<(usize, iced::advanced::image::Handle)>,
    /// Pictures that move, drawn over spans the same way.
    moving: Vec<(usize, Box<dyn Moving + 'a>)>,
    /// Where the link last pressed is from the press, for a card that
    /// opens under it.
    spot: Option<&'a std::cell::Cell<Rectangle>>,
    /// Links that start so aren't underlined under the pointer.
    unlined: Option<&'static str>,
    /// Room left blank before its first line, read as it's laid out: a
    /// compact message's text starts after the time and name on its first
    /// line and wraps back under them, as CSS's negative `text-indent`.
    lead: Option<Lead>,
    decorations: Option<Box<Decorations<'a>>>,
}

/// Optional span effects. Plain text keeps just a pointer in the widget.
pub struct Decorations<'a> {
    /// Spans that move, each with its ink: the paragraph draws them clear
    /// and the piece draws each letter over its place.
    pub motions: Vec<(usize, Motion, Color)>,
    /// Lines shown over spans while the pointer is on them.
    pub tips: Vec<(usize, &'a str)>,
    pub tip_look: TipLook,
    /// Pictures drawn in a circle, by the span's place.
    pub rounded: Vec<usize>,
    /// Round places for pictures that haven't come: a span's place, the
    /// disc's colour and the letter on it.
    pub holders: Vec<(usize, Color, char)>,
}

/// The room a piece leaves before its first line, set by what lays out
/// beside it before the piece is laid out.
pub type Lead = std::rc::Rc<std::cell::Cell<f32>>;

/// An em wide in any font, as custom emoji's places are.
const EM_SPACE: &str = "\u{2003}";

impl<'a, M> Piece<'a, M> {
    pub fn new(
        spans: Vec<Span<'a, &'a str, Font>>,
        row: usize,
        part: PartNo,
        on_link: fn(String, Point) -> M,
        on_select: fn(Select) -> M,
    ) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for span in &spans {
            span.text.hash(&mut hasher);
            span.color.map(|color| color.into_rgba8()).hash(&mut hasher);
            span.font
                .map(|font| {
                    (
                        font.weight as u8,
                        font.style as u8,
                        font.family == Font::MONOSPACE.family,
                    )
                })
                .hash(&mut hasher);
            span.size.map(|size| size.0.to_bits()).hash(&mut hasher);
            span.line_height
                .map(|height| match height {
                    LineHeight::Relative(times) => (0u8, times.to_bits()),
                    LineHeight::Absolute(pixels) => (1, pixels.0.to_bits()),
                })
                .hash(&mut hasher);
        }
        Self {
            on_link,
            on_link_menu: None,
            on_link_drag: None,
            on_select,
            spans,
            stamp: hasher.finish(),
            row,
            item: None,
            part,
            size: 16.0,
            line_height: 22.0,
            color: Color::WHITE,
            light: TextLight::default(),
            hover_effect: None,
            fill: false,
            wraps: false,
            ellipsis: false,
            starts: true,
            dragging: false,
            drag_inside: false,
            selected: Part::None,
            pictures: Vec::new(),
            moving: Vec::new(),
            highlight: Color::TRANSPARENT,
            spot: None,
            unlined: None,
            lead: None,
            decorations: None,
        }
    }

    pub fn decorations(mut self, effects: Decorations<'a>) -> Self {
        if !effects.motions.is_empty()
            || !effects.tips.is_empty()
            || !effects.rounded.is_empty()
            || !effects.holders.is_empty()
        {
            self.decorations = Some(Box::new(effects));
        }
        self
    }

    fn motions(&self) -> &[(usize, Motion, Color)] {
        self.decorations.as_deref().map_or(&[], |d| &d.motions)
    }

    /// Leaves the room `lead` holds blank before the first line, which
    /// the rest wrap back from.
    pub fn lead(mut self, lead: Option<Lead>) -> Self {
        self.lead = lead;
        self
    }

    /// Says which link a right press was on, before the menu it opens is
    /// asked for.
    pub fn link_menu(mut self, on: fn(String) -> M) -> Self {
        self.on_link_menu = Some(on);
        self
    }

    /// Leaves links that start with `prefix` without the line the pointer
    /// draws under a link: those that open a card from a picture.
    pub fn unlined(mut self, prefix: &'static str) -> Self {
        self.unlined = Some(prefix);
        self
    }

    /// The message it's a piece of, which a selection started on it names.
    pub fn item(mut self, item: Option<Arc<str>>) -> Self {
        self.item = item;
        self
    }

    /// Keeps the place of a link pressed in `spot`, from the press
    /// (`App::pressed_spot` puts it in the window).
    pub fn spot(mut self, spot: &'a std::cell::Cell<Rectangle>) -> Self {
        self.spot = Some(spot);
        self
    }

    /// Pictures drawn over its spans, by the span's place, each square in
    /// the span's room on its line.
    pub fn pictures(mut self, pictures: Vec<(usize, iced::advanced::image::Handle)>) -> Self {
        self.pictures = pictures;
        self
    }

    /// Pictures that move, over its spans as [`Self::pictures`] are.
    pub fn moving(mut self, moving: Vec<(usize, Box<dyn Moving + 'a>)>) -> Self {
        self.moving = moving;
        self
    }

    /// Its text's size and line height. Text laid out at another size,
    /// as the text size setting changes, is laid out again.
    pub fn size(mut self, size: f32, line_height: f32) -> Self {
        self.size = size;
        self.line_height = line_height;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.stamp, size.to_bits(), line_height.to_bits()).hash(&mut hasher);
        self.stamp = hasher.finish();
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Draws theme light behind this shaped paragraph without changing its
    /// layout, links, selection or inline pictures.
    pub fn light(mut self, light: TextLight) -> Self {
        self.light = light;
        self
    }

    pub fn hover_effect(mut self, effect: crate::elide::HoverTextEffect) -> Self {
        self.hover_effect = Some(effect);
        self
    }

    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Wraps its words at the width it's given, while it takes only the
    /// width they need (see [`Piece::fill`] for one that takes it all).
    pub fn wraps(mut self) -> Self {
        self.wraps = true;
        self
    }

    /// A single line wider than its room is cut at the
    /// last glyph that leaves room for an "…" after it, as CSS's
    /// `text-overflow: ellipsis` does (a line that fits is as it was; a
    /// piece that [wraps](Piece::wraps) or [fills](Piece::fill) never needs
    /// it). What is cut stays in its copied text.
    pub fn ellipsis(mut self) -> Self {
        // A reused tree may still contain this same text without the cut.
        if !self.ellipsis {
            self.stamp = !self.stamp;
            self.ellipsis = true;
        }
        self
    }

    pub fn starts(mut self, starts: bool) -> Self {
        self.starts = starts;
        self
    }

    /// Restrict drag hit-testing to this piece when text is placed side by side.
    pub fn drag_inside(mut self, inside: bool) -> Self {
        self.drag_inside = inside;
        self
    }

    pub fn selection(mut self, selected: Part, dragging: bool, highlight: Color) -> Self {
        self.selected = selected;
        self.dragging = dragging;
        self.highlight = highlight;
        self
    }

    /// The moving picture under `cursor` that plays only under the
    /// pointer, by its place among the piece's and its span's region.
    fn moving_under(
        &self,
        state: &State,
        bounds: Rectangle,
        viewport: &Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<(usize, usize)> {
        if self.moving.is_empty() || !cursor.is_over(bounds) {
            return None;
        }
        self.moving
            .iter()
            .enumerate()
            .find_map(|(place, (index, moving))| {
                state
                    .paragraph
                    .span_bounds(*index + state.lead_spans)
                    .into_iter()
                    .enumerate()
                    .find(|(_, region)| {
                        region.x < bounds.width
                            && moving.hovered(
                                square_in(bounds, *region).position(),
                                viewport,
                                cursor,
                            )
                    })
                    .map(|(region, _)| (place, region))
            })
    }

    /// Export web links when dragged. A click follows the link on release.
    pub fn link_drag(
        mut self,
        address: fn(&str) -> Option<&str>,
        message: fn(String) -> M,
    ) -> Self {
        self.on_link_drag = Some(LinkDrag { address, message });
        self
    }

    /// The link under `at`, from the piece's top left.
    fn link_at(&self, state: &State, at: iced::Vector) -> Option<&'a str> {
        let index = state
            .paragraph
            .hit_span(Point::new(at.x, at.y))?
            .checked_sub(state.lead_spans)?;
        if state.kept.is_some_and(|kept| index >= kept) {
            return None;
        }
        self.spans.get(index)?.link
    }

    /// The span (of the piece's own, past any lead) whose link the
    /// pointer underlines.
    fn underlined_link(
        &self,
        state: &State,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        viewport: &Rectangle,
    ) -> Option<usize> {
        let at = cursor
            .position_over(bounds)
            .filter(|at| viewport.contains(*at))?;
        let index = state
            .paragraph
            .hit_span(Point::ORIGIN + (at - bounds.position()))?
            .checked_sub(state.lead_spans)?;
        if state.kept.is_some_and(|kept| index >= kept) {
            return None;
        }
        let link = self.spans.get(index)?.link?;
        self.unlined
            .is_none_or(|prefix| !link.starts_with(prefix))
            .then_some(index)
    }

    fn mark(&self, state: &State, at: Point, bounds: Rectangle) -> Mark {
        let buffer = state.paragraph.buffer();
        let x = (at.x - bounds.x).clamp(0.0, bounds.width);
        let y = at.y - bounds.y;
        let cursor = if y < 0.0 {
            cosmic_text::Cursor::new(0, 0)
        } else if y >= bounds.height {
            let last = buffer.lines.len().saturating_sub(1);
            cosmic_text::Cursor::new(
                last,
                buffer.lines.get(last).map_or(0, |line| line.text().len()),
            )
        } else {
            buffer.hit(x, y).unwrap_or_default()
        };
        // The lead's blanks are no part of the text.
        let index = if cursor.line == 0 {
            cursor.index.saturating_sub(state.lead_bytes)
        } else {
            cursor.index
        };
        Mark {
            row: self.row,
            part: self.part,
            line: cursor.line,
            index,
        }
    }
}

impl<M> Piece<'_, M> {
    /// Each letter of the spans that move, over its place, as it is this
    /// frame: a wave of letters bobbing, or the rainbow running through them.
    fn draw_motions(
        &self,
        state: &State,
        renderer: &mut Renderer,
        bounds: Rectangle,
        viewport: &Rectangle,
    ) {
        use iced::advanced::text::Renderer as _;
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let time = START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f32();
        for run in state.paragraph.buffer().layout_runs() {
            for (letter, glyph) in run.glyphs.iter().enumerate() {
                let Some((_, motion, ink)) = self
                    .motions()
                    .iter()
                    .find(|(index, _, _)| *index == glyph.metadata)
                else {
                    continue;
                };
                let Some(span) = self.spans.get(glyph.metadata) else {
                    continue;
                };
                let size = span.size.map_or(self.size, |size| size.0);
                let phase = letter as f32;
                let (lift, color) = match motion {
                    Motion::Wiggle => ((time * 7.0 + phase * 0.7).sin() * size * 0.1, *ink),
                    Motion::Rainbow => (0.0, hue((time * 0.35 + phase * 0.06).fract(), *ink)),
                };
                let Some(words) = run.text.get(glyph.start..glyph.end) else {
                    continue;
                };
                renderer.fill_text(
                    text::Text {
                        content: words.to_owned(),
                        bounds: Size::new(glyph.w + size, self.line_height),
                        size: Pixels(size),
                        line_height: LineHeight::Absolute(Pixels(self.line_height)),
                        font: span.font.unwrap_or(REGULAR),
                        align_x: text::Alignment::Default,
                        align_y: iced::alignment::Vertical::Top,
                        shaping: text::Shaping::Advanced,
                        wrapping: Wrapping::None,
                    },
                    Point::new(bounds.x + glyph.x, bounds.y + run.line_top + lift),
                    color,
                    *viewport,
                );
            }
        }
    }
}

/// A bright colour round the colour wheel at `turn` (0 to 1).
/// The rainbow's colour a `turn` of the way round, as light as the text's
/// `ink` asks: bright over a dark theme, and deeper where the text is dark
/// (a light theme), so its yellow still reads on a pale ground.
fn hue(turn: f32, ink: Color) -> Color {
    let dark_ink = 0.299 * ink.r + 0.587 * ink.g + 0.114 * ink.b < 0.5;
    let scale = if dark_ink { 0.45 } else { 1.0 };
    let channel = |offset: f32| {
        let k = (offset + turn * 6.0) % 6.0;
        (0.92 - 0.6 * (k.min(4.0 - k).clamp(0.0, 1.0))) * scale
    };
    Color {
        r: channel(5.0),
        g: channel(3.0),
        b: channel(1.0),
        a: ink.a,
    }
}

/// A span's hover line, drawn above it in the window's tooltip look (below
/// it when there's no room above).
struct Tip<'a> {
    words: &'a str,
    anchor: Rectangle,
    look: TipLook,
    paragraph: Paragraph,
}

const TIP_SIZE: f32 = 14.0;
const TIP_PAD: f32 = 10.0;
const TIP_HEIGHT: f32 = 32.0;

impl<M> iced::advanced::Overlay<M, Theme, Renderer> for Tip<'_> {
    fn layout(&mut self, _renderer: &Renderer, room: Size) -> layout::Node {
        self.paragraph = Paragraph::with_text(text::Text {
            content: self.words,
            bounds: Size::new(360.0, TIP_HEIGHT),
            size: Pixels(TIP_SIZE),
            line_height: LineHeight::Absolute(Pixels(TIP_HEIGHT)),
            font: crate::fonts::BOLD,
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: Wrapping::None,
        });
        let size = Size::new(
            self.paragraph.min_bounds().width.min(360.0) + TIP_PAD * 2.0,
            TIP_HEIGHT,
        );
        let x = self.anchor.x.min(room.width - size.width).max(0.0);
        let above = self.anchor.y - size.height - 4.0;
        let y = if above >= 0.0 {
            above
        } else {
            self.anchor.y + self.anchor.height + 4.0
        };
        layout::Node::new(size).move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
    ) {
        use iced::advanced::{Renderer as _, text::Renderer as _};
        let bounds = layout.bounds();
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::Border {
                    radius: 5.0.into(),
                    ..iced::Border::default()
                },
                shadow: iced::Shadow {
                    color: Color {
                        a: 0.5,
                        ..Color::BLACK
                    },
                    offset: iced::Vector::new(0.0, 3.0),
                    blur_radius: 8.0,
                },
                ..Default::default()
            },
            self.look.ground,
        );
        renderer.fill_paragraph(
            &self.paragraph,
            Point::new(bounds.x + TIP_PAD, bounds.y),
            self.look.ink,
            bounds,
        );
    }
}

/// Keep the text up to byte `at` and an unlinked ellipsis in the line's
/// base font, the same font used to measure it. A covered spoiler or a
/// link at the cut must not hide or colour the ellipsis.
fn cut_spans<'a>(spans: &mut Vec<Span<'a, &'a str, Font>>, at: usize, lead: usize) -> usize {
    let mut start = 0;
    for (place, span) in spans.iter_mut().enumerate() {
        let end = start + span.text.len();
        if end > at && place >= lead {
            let cut = span.text.floor_char_boundary(at.saturating_sub(start));
            truncate_text(&mut span.text, cut);
            spans.truncate(place + 1);
            break;
        }
        start = end;
    }
    // Whitespace can be a span of its own between two styled runs.
    while spans.len() > lead {
        let last = &mut spans.last_mut().expect("a span beyond the lead").text;
        let trimmed = last.trim_end().len();
        if trimmed > 0 {
            truncate_text(last, trimmed);
            break;
        }
        spans.pop();
    }
    let kept = spans.len() - lead;
    spans.push(Span::new("…"));
    kept
}

fn truncate_text(text: &mut Cow<'_, str>, end: usize) {
    match text {
        Cow::Borrowed(words) => *words = &words[..end],
        Cow::Owned(words) => words.truncate(end),
    }
}

struct LinkDrag<M> {
    address: fn(&str) -> Option<&str>,
    message: fn(String) -> M,
}

struct State {
    stamp: u64,
    /// The font system's version when shaped: a fallback font loaded since
    /// shapes the text again.
    version: iced::advanced::graphics::text::Version,
    width: f32,
    paragraph: Paragraph,
    /// The same glyph layout with every span's own colour cleared, so an
    /// theme light pass can tint links, mentions and ordinary runs as
    /// one silhouette without changing their shaping.
    light: Paragraph,
    /// The last place reported while dragging, so moving within a glyph
    /// reports nothing.
    reported: Option<Mark>,
    last_click: Option<mouse::Click>,
    pressed_link: Option<Box<(String, Point)>>,
    /// The span with a hover line the pointer is on.
    tip: Option<usize>,
    hovered: bool,
    hovered_link: Option<usize>,
    /// The moving picture under the pointer that plays only there, by its
    /// place among the piece's and its span's region.
    moving_hovered: Option<(usize, usize)>,
    started: Option<std::time::Instant>,
    hover_text: Option<String>,
    hover_paragraph: Option<Paragraph>,
    hover_light: Option<Paragraph>,
    /// The lead it was laid out with, in pixels; the spans that hold it
    /// before the text's (none or one) and their bytes.
    lead: f32,
    lead_spans: usize,
    lead_bytes: usize,
    /// How many of the piece's own spans show when its line is cut to its
    /// room: the span after them is the ellipsis, which links nowhere.
    kept: Option<usize>,
}

impl<'a, M> Widget<M, Theme, Renderer> for Piece<'a, M> {
    fn size(&self) -> Size<Length> {
        Size::new(
            if self.fill {
                Length::Fill
            } else {
                Length::Shrink
            },
            Length::Shrink,
        )
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            stamp: 0,
            version: Default::default(),
            width: -1.0,
            paragraph: Paragraph::default(),
            light: Paragraph::default(),
            reported: None,
            last_click: None,
            pressed_link: None,
            tip: None,
            hovered: false,
            hovered_link: None,
            moving_hovered: None,
            started: None,
            hover_text: None,
            hover_paragraph: None,
            hover_light: None,
            lead: 0.0,
            lead_spans: 0,
            lead_bytes: 0,
            kept: None,
        })
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let width = limits.max().width;
        let version = iced::advanced::graphics::text::font_system()
            .read()
            .expect("font system")
            .version();
        if state.stamp != self.stamp {
            state.last_click = None;
            state.pressed_link = None;
        }
        // What lays out beside it set its lead just before; a lead wider
        // than the piece leaves its text to start the next line.
        let lead = self
            .lead
            .as_ref()
            .map_or(0.0, |lead| lead.get().clamp(0.0, (width - 1.0).max(0.0)))
            .round();
        // A scramble left over from an effect now off (Readable text, an
        // unfocused window that rests), or from another author's text in a
        // reused slot, is dropped: the plain text shows.
        if (self.hover_effect.is_none() || state.stamp != self.stamp) && state.started.is_some() {
            state.started = None;
            state.hover_text = None;
            state.hover_paragraph = None;
            state.hover_light = None;
        }
        // A line cut to its room is cut again when the room changes.
        let cuts = self.ellipsis && !(self.fill || self.wraps);
        if state.stamp != self.stamp
            || state.version != version
            || state.lead != lead
            || (cuts && state.width != width)
        {
            // The lead is em spaces, each an em of its size at most the
            // text's, so it neither lifts the line nor moves its baseline.
            let mut spans = Vec::with_capacity(self.spans.len() + 1);
            if lead > 0.0 {
                let count = (lead / self.size.max(1.0)).ceil().max(1.0);
                spans.push(
                    Span::new(EM_SPACE.repeat(count as usize))
                        .size(lead / count)
                        .line_height(LineHeight::Absolute(Pixels(self.line_height))),
                );
                state.lead_spans = 1;
                state.lead_bytes = EM_SPACE.len() * count as usize;
            } else {
                state.lead_spans = 0;
                state.lead_bytes = 0;
            }
            spans.extend(self.spans.iter().cloned());
            let shape = |spans: &[Span<'a, &'a str, Font>]| {
                Paragraph::with_spans(text::Text {
                    content: spans,
                    bounds: Size::new(width, f32::INFINITY),
                    size: Pixels(self.size),
                    line_height: LineHeight::Absolute(Pixels(self.line_height)),
                    font: REGULAR,
                    align_x: text::Alignment::Default,
                    align_y: iced::alignment::Vertical::Top,
                    shaping: text::Shaping::Advanced,
                    wrapping: if self.fill || self.wraps {
                        Wrapping::WordOrGlyph
                    } else {
                        Wrapping::None
                    },
                })
            };
            state.paragraph = shape(&spans);
            state.kept = None;
            if cuts && state.paragraph.min_bounds().width > width {
                let tail = crate::elide::natural_width("…", self.size, REGULAR);
                let at = crate::elide::cut_at(&state.paragraph, width, tail);
                state.kept = Some(cut_spans(&mut spans, at, state.lead_spans));
                state.paragraph = shape(&spans);
            }
            // The paragraph owns its shaped text. Reuse the scratch spans
            // for the light pass, keeping covered spoilers invisible.
            for span in &mut spans {
                if span.color.is_none_or(|color| color.a > 0.0) {
                    span.color = None;
                }
            }
            state.light = shape(&spans);
            state.stamp = self.stamp;
            state.version = version;
            state.width = width;
            state.lead = lead;
        } else if state.width != width {
            state.paragraph.resize(Size::new(width, f32::INFINITY));
            state.light.resize(Size::new(width, f32::INFINITY));
            state.width = width;
        }
        let bounds = state.paragraph.min_bounds();
        let width = if self.fill {
            width
        } else {
            bounds.width.min(width)
        };
        layout::Node::new(Size::new(width, bounds.height))
    }

    /// Its text, for operations that look for text, as iced's own text
    /// widgets report theirs. A focus operation follows most messages and
    /// walks every piece in view, so one run's text goes as it is and
    /// several are joined in one buffer kept for it, not a new string each
    /// time.
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        // Where its glyphs lie, for streamer mode's cover, before its words.
        let mut found = Vec::new();
        crate::widgets::cover::runs(
            &tree.state.downcast_ref::<State>().paragraph,
            layout.bounds().position(),
            None,
            &mut found,
        );
        operation.custom(
            None,
            layout.bounds(),
            &mut crate::widgets::cover::Probe(found),
        );
        thread_local! {
            static JOINED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
        }
        if let [span] = &self.spans[..] {
            operation.text(None, layout.bounds(), &span.text);
            return;
        }
        JOINED.with_borrow_mut(|joined| {
            joined.clear();
            joined.extend(self.spans.iter().map(|span| &*span.text));
            operation.text(None, layout.bounds(), joined);
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        if matches!(
            event,
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
        ) {
            let hovered = self.underlined_link(state, cursor, bounds, viewport);
            if state.hovered_link != hovered {
                state.hovered_link = hovered;
                shell.request_redraw();
            }
        }
        if let Some(effects) = self.decorations.as_deref()
            && !effects.tips.is_empty()
            && matches!(
                event,
                Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
            )
        {
            let over = cursor
                .position_in(bounds)
                .filter(|_| cursor.position().is_some_and(|at| viewport.contains(at)))
                .and_then(|at| state.paragraph.hit_span(at)?.checked_sub(state.lead_spans))
                .filter(|index| effects.tips.iter().any(|(tipped, _)| tipped == index));
            if over != state.tip {
                state.tip = over;
                shell.request_redraw();
            }
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.reported = None;
                state.pressed_link = None;
                if let Some(at) = cursor.position_over(bounds)
                    && viewport.contains(at)
                {
                    if let Some(link) = self.link_at(state, at - bounds.position()) {
                        state.last_click = None;
                        // Where the pointer is in the window, for a card to open beside.
                        let window = cursor.land().position().unwrap_or(at);
                        if let Some(spot) = self.spot {
                            let local = Point::ORIGIN + (at - bounds.position());
                            if let Some(region) =
                                state.paragraph.hit_span(local).and_then(|index| {
                                    let regions = state.paragraph.span_bounds(index);
                                    regions
                                        .iter()
                                        .find(|region| region.contains(local))
                                        .or(regions.first())
                                        .copied()
                                })
                            {
                                // From the press, which the window knows the
                                // place of: a list scrolled has moved this.
                                spot.set(region - (local - Point::ORIGIN));
                            }
                        }
                        if self
                            .on_link_drag
                            .as_ref()
                            .is_some_and(|drag| (drag.address)(link).is_some())
                        {
                            state.pressed_link = Some(Box::new((link.to_owned(), window)));
                        } else {
                            shell.publish((self.on_link)(link.to_owned(), window));
                        }
                        shell.capture_event();
                        return;
                    }
                    let Some(item) = self.item.clone().filter(|_| self.starts) else {
                        return;
                    };
                    let mark = self.mark(state, at, bounds);
                    let click = mouse::Click::new(at, mouse::Button::Left, state.last_click);
                    state.last_click = Some(click);
                    // The line's text, past the lead on the first line, as
                    // its mark counts.
                    let line = state
                        .paragraph
                        .buffer()
                        .lines
                        .get(mark.line)
                        .map_or("", |line| line.text());
                    let line = if mark.line == 0 {
                        line.get(state.lead_bytes..).unwrap_or("")
                    } else {
                        line
                    };
                    let range = match click.kind() {
                        mouse::click::Kind::Single => mark.index..mark.index,
                        mouse::click::Kind::Double => {
                            crate::widgets::select::word_at(line, mark.index)
                        }
                        mouse::click::Kind::Triple => 0..line.len(),
                    };
                    let from = Mark {
                        index: range.start,
                        ..mark
                    };
                    let to = Mark {
                        index: range.end,
                        ..mark
                    };
                    state.reported = Some(mark);
                    shell.publish((self.on_select)(Select::Start(from, to, item)));
                    shell.capture_event();
                } else {
                    state.last_click = None;
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(pressed) = state.pressed_link.take() {
                    let (link, window) = *pressed;
                    if let Some(at) = cursor.position_over(bounds)
                        && viewport.contains(at)
                        && self.link_at(state, at - bounds.position()) == Some(link.as_str())
                    {
                        shell.publish((self.on_link)(link, window));
                    }
                    shell.capture_event();
                }
            }
            Event::Window(iced::window::Event::Unfocused) => {
                state.pressed_link = None;
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(on) = self.on_link_menu
                    && let Some(at) = cursor.position_over(bounds)
                    && viewport.contains(at)
                    && let Some(link) = self.link_at(state, at - bounds.position())
                {
                    shell.publish(on(link.to_owned()));
                }
            }
            Event::Window(iced::window::Event::RedrawRequested(now)) => {
                state.moving_hovered = self.moving_under(state, bounds, viewport, cursor);
                // Words that move ask for their next frame only while the
                // piece is in view: one scrolled away stops.
                if !self.motions().is_empty() && viewport.intersects(&bounds) {
                    shell.request_redraw_at(*now + MOTION_FRAME);
                }
                for (index, moving) in &self.moving {
                    for region in state.paragraph.span_bounds(*index + state.lead_spans) {
                        if region.x >= bounds.width {
                            continue;
                        }
                        let at = square_in(bounds, region).position();
                        if let Some(due) = moving.redraw(at, viewport, cursor, *now) {
                            shell.request_redraw_at(due);
                        }
                    }
                }
                if let (Some(effect), Some(started)) = (self.hover_effect, state.started)
                    && let Some(first) = self.spans.first()
                {
                    let elapsed = now.saturating_duration_since(started).as_secs_f32() * 1000.0;
                    let (shown, active) =
                        (effect.render)(&first.text, elapsed, effect.duration_ms, effect.seed);
                    if active {
                        if state.hover_text.as_deref() != Some(shown.as_str()) {
                            let mut h_span = first.clone();
                            h_span.text = std::borrow::Cow::Owned(shown.clone());
                            let mut l_span = h_span.clone();
                            l_span.color = None;
                            let h_spans = [h_span];
                            let l_spans = [l_span];
                            let make = |s| {
                                Paragraph::with_spans(text::Text {
                                    content: s,
                                    bounds: Size::new(state.width.max(1.0), f32::INFINITY),
                                    size: Pixels(self.size),
                                    line_height: LineHeight::Absolute(Pixels(self.line_height)),
                                    font: REGULAR,
                                    align_x: text::Alignment::Default,
                                    align_y: iced::alignment::Vertical::Top,
                                    shaping: text::Shaping::Advanced,
                                    wrapping: Wrapping::None,
                                })
                            };
                            state.hover_paragraph = Some(make(&h_spans));
                            state.hover_light = Some(make(&l_spans));
                            state.hover_text = Some(shown);
                        }
                        shell.request_redraw_at(*now + effect.every);
                    } else {
                        state.started = None;
                        state.hover_text = None;
                        state.hover_paragraph = None;
                        state.hover_light = None;
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                state.pressed_link = None;
                if state.moving_hovered.take().is_some() {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                // Leave room for the pointer to move slightly during a click.
                if let Some(drag) = &self.on_link_drag
                    && let Some(position) = cursor.land().position()
                    && state
                        .pressed_link
                        .as_ref()
                        .is_some_and(|pressed| position.distance(pressed.1) >= 5.0)
                    && let Some(pressed) = state.pressed_link.take()
                {
                    let (link, _) = *pressed;
                    if let Some(address) = (drag.address)(&link) {
                        let address = if address == link {
                            link
                        } else {
                            address.to_owned()
                        };
                        shell.publish((drag.message)(address));
                    }
                    shell.capture_event();
                    return;
                }
                // Repainted only when the pointer goes onto or off one.
                let moving_hovered = self.moving_under(state, bounds, viewport, cursor);
                if moving_hovered != state.moving_hovered {
                    state.moving_hovered = moving_hovered;
                    shell.request_redraw();
                }
                // A scramble redraws the first span alone, which a lead
                // would move: a led piece keeps still.
                if self.hover_effect.is_some() && state.lead_spans == 0 {
                    let over = cursor.is_over(bounds);
                    if over && !state.hovered {
                        state.hovered = true;
                        state.started = Some(std::time::Instant::now());
                        shell.request_redraw();
                    } else if !over && state.hovered {
                        state.hovered = false;
                    }
                }
                if self.dragging {
                    // The pointer as the scrollable translates it (the event's own
                    // position is the window's).
                    let Some(position) = cursor.land().position() else {
                        return;
                    };
                    // Over this piece, or beside it at its height: the text
                    // fills the row, so it takes the gutter and the margin; the
                    // author and time take only what's over them, and the time
                    // what's right of it.
                    let level = position.y >= bounds.y && position.y < bounds.y + bounds.height;
                    let beside = match self.part {
                        _ if self.drag_inside => {
                            position.x >= bounds.x && position.x < bounds.x + bounds.width
                        }
                        part if part >= FIRST_PART => true,
                        0 => position.x < bounds.x + bounds.width,
                        _ => position.x >= bounds.x,
                    };
                    if level
                        && beside
                        && viewport.contains(position)
                        && let Some(item) = &self.item
                    {
                        let mark = self.mark(state, position, bounds);
                        if state.reported != Some(mark) {
                            state.reported = Some(mark);
                            shell.publish((self.on_select)(Select::To(mark, item.clone())));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::{Renderer as _, text::Renderer as _};
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        // Inline code's and spoilers' grounds, struck and underlined text's
        // lines, and the line under the link the pointer is on, as iced's
        // rich text draws them.
        let hovered = self.underlined_link(state, cursor, bounds, viewport);
        let translation = bounds.position() - Point::ORIGIN;
        // Struck and underlined text's and the hovered link's lines go over
        // the selection, as a browser paints text decoration over
        // `::selection`.
        let mut lines: Vec<(Rectangle, Color)> = Vec::new();
        // The ellipsis occupies the first hidden span's index. Its
        // background and strike must not be drawn over the ellipsis.
        let shown = state.kept.unwrap_or(self.spans.len());
        for (index, span) in self.spans.iter().take(shown).enumerate() {
            let under = span.underline || hovered == Some(index);
            if span.highlight.is_none() && !span.strikethrough && !under {
                continue;
            }
            // Only what shows of the paragraph: one that doesn't wrap runs
            // on past the piece, which its container clips.
            let shown = bounds.expand(4.0);
            let regions: Vec<Rectangle> = state
                .paragraph
                .span_bounds(index + state.lead_spans)
                .into_iter()
                .filter_map(|region| {
                    (region + translation)
                        .intersection(&shown)
                        .map(|region| region - translation)
                })
                .collect();
            if let Some(highlight) = span.highlight {
                for region in &regions {
                    let region = Rectangle::new(
                        region.position() - iced::Vector::new(span.padding.left, span.padding.top),
                        region.size() + Size::new(span.padding.x(), span.padding.y()),
                    );
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: region + translation,
                            border: highlight.border,
                            ..Default::default()
                        },
                        highlight.background,
                    );
                }
            }
            let size = span.size.map_or(self.size, |size| size.0);
            let baseline = size + (self.line_height - size) / 2.0;
            let color = span.color.unwrap_or(self.color);
            for region in &regions {
                let mut line = |y: f32| {
                    lines.push((
                        Rectangle::new(
                            region.position() + translation + iced::Vector::new(0.0, y),
                            Size::new(region.width, 1.0),
                        ),
                        color,
                    ));
                };
                if under {
                    line(baseline - size * 0.08);
                }
                if span.strikethrough {
                    line(baseline - size / 2.0 + size * 0.2);
                }
            }
        }
        // Draw selection over span backgrounds so it shows on inline code.
        let range = match self.selected {
            Part::None => None,
            Part::All => Some((
                cosmic_text::Cursor::new(0, state.lead_bytes),
                cosmic_text::Cursor::new(usize::MAX, usize::MAX),
            )),
            Part::Range(from, to) => {
                // The text's places, past the lead on the first line.
                let led = |(line, index): (usize, usize)| {
                    cosmic_text::Cursor::new(
                        line,
                        if line == 0 {
                            index.saturating_add(state.lead_bytes)
                        } else {
                            index
                        },
                    )
                };
                Some((led(from), led(to)))
            }
        };
        if let Some((from, to)) = range {
            for run in state.paragraph.buffer().layout_runs() {
                if let Some((x, width)) = run.highlight(from, to) {
                    // An empty line in the middle of a selection shows a sliver.
                    let width = if width < 1.0 && run.glyphs.is_empty() {
                        4.0
                    } else {
                        width
                    };
                    let rect = Rectangle::new(
                        Point::new(bounds.x + x, bounds.y + run.line_top),
                        Size::new(width, run.line_height),
                    );
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: rect,
                            ..Default::default()
                        },
                        self.highlight,
                    );
                } else if run.glyphs.is_empty() && from.line < run.line_i && to.line > run.line_i {
                    let rect = Rectangle::new(
                        Point::new(bounds.x, bounds.y + run.line_top),
                        Size::new(4.0, run.line_height),
                    );
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: rect,
                            ..Default::default()
                        },
                        self.highlight,
                    );
                }
            }
        }
        for (bounds, color) in lines {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    ..Default::default()
                },
                color,
            );
        }
        let active_light = state.hover_light.as_ref().unwrap_or(&state.light);
        let active_para = state.hover_paragraph.as_ref().unwrap_or(&state.paragraph);
        draw_light(
            renderer,
            active_light,
            bounds.position(),
            *viewport,
            self.light,
        );
        renderer.fill_paragraph(active_para, bounds.position(), self.color, *viewport);
        for (index, picture) in &self.pictures {
            for region in state.paragraph.span_bounds(*index + state.lead_spans) {
                if region.x >= bounds.width {
                    continue;
                }
                let at = square_in(bounds, region);
                let radius = if self
                    .decorations
                    .as_ref()
                    .is_some_and(|d| d.rounded.contains(index))
                {
                    at.width / 2.0
                } else {
                    0.0
                };
                crate::widgets::draw_picture(renderer, picture, at, [radius; 4], 1.0);
            }
        }
        for (index, tint, letter) in self.decorations.iter().flat_map(|d| &d.holders) {
            for region in state.paragraph.span_bounds(*index) {
                if region.x >= bounds.width {
                    continue;
                }
                let at = square_in(bounds, region);
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: at,
                        border: iced::Border {
                            radius: (at.width / 2.0).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    *tint,
                );
                renderer.fill_text(
                    text::Text {
                        content: letter.to_string(),
                        bounds: at.size(),
                        size: Pixels((at.width * 0.5).round()),
                        line_height: LineHeight::Relative(1.0),
                        font: crate::fonts::BOLD,
                        align_x: text::Alignment::Center,
                        align_y: iced::alignment::Vertical::Center,
                        shaping: text::Shaping::Advanced,
                        wrapping: Wrapping::None,
                    },
                    at.center(),
                    Color::WHITE,
                    *viewport,
                );
            }
        }
        for (index, moving) in &self.moving {
            for region in state.paragraph.span_bounds(*index + state.lead_spans) {
                if region.x >= bounds.width {
                    continue;
                }
                moving.draw(
                    renderer,
                    square_in(bounds, region).position(),
                    viewport,
                    cursor,
                );
            }
        }
        if !self.motions().is_empty() {
            self.draw_motions(state, renderer, bounds, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _renderer: &Renderer,
        _viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, Renderer>> {
        let state = tree.state.downcast_ref::<State>();
        let index = state.tip?;
        let effects = self.decorations.as_deref()?;
        let (_, words) = effects.tips.iter().find(|(tipped, _)| *tipped == index)?;
        let region = *state.paragraph.span_bounds(index).first()?;
        let anchor = region + (layout.bounds().position() - Point::ORIGIN) + translation;
        Some(iced::advanced::overlay::Element::new(Box::new(Tip {
            words,
            anchor,
            look: effects.tip_look,
            paragraph: Paragraph::default(),
        })))
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<State>();
        if let Some(at) = cursor.position_in(bounds)
            && self.link_at(state, at - Point::ORIGIN).is_some()
        {
            return mouse::Interaction::Pointer;
        }
        if self.starts && cursor.is_over(bounds) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::default()
        }
    }
}

impl<'a, M: 'a> From<Piece<'a, M>> for Element<'a, M> {
    fn from(piece: Piece<'a, M>) -> Self {
        Element::new(piece)
    }
}

/// The square a span's picture fills: as wide as the span's room on its
/// line, in the middle of the line's height, in a piece at `bounds`.
fn square_in(bounds: Rectangle, region: Rectangle) -> Rectangle {
    let side = region.width;
    Rectangle::new(
        Point::new(
            bounds.x + region.x,
            bounds.y + region.y + (region.height - side) / 2.0,
        ),
        Size::new(side, side),
    )
}

/// The text a piece shows, as lines, for copying: the spans' text joined.
pub fn copied(text: &str, part: Part) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let (from, to) = match part {
        Part::None => return String::new(),
        Part::All => return text.to_owned(),
        Part::Range(from, to) => (from, to),
    };
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index < from.0 || index > to.0 {
            continue;
        }
        let start = if index == from.0 {
            from.1.min(line.len())
        } else {
            0
        };
        let end = if index == to.0 {
            to.1.min(line.len())
        } else {
            line.len()
        };
        if index > from.0 {
            out.push('\n');
        }
        if start < end && line.is_char_boundary(start) && line.is_char_boundary(end) {
            out.push_str(&line[start..end]);
        }
    }
    out
}

#[cfg(test)]
mod ellipsis_tests {
    use iced::advanced::renderer::Headless;

    use super::*;
    use crate::testing::{Message, install_fonts};

    fn piece<'a>(spans: Vec<Span<'a, &'a str, Font>>) -> Piece<'a, Message> {
        Piece::new(spans, 0, 0, |_, _| Message::Nothing, |_| Message::Nothing)
            .size(14.0, 18.0)
            .ellipsis()
    }

    /// The piece laid out in `room` px: its width, and what shows of its
    /// spans (none cut: `None`).
    fn laid_out(spans: Vec<Span<'_, &str, Font>>, room: f32) -> (f32, Option<usize>) {
        install_fonts();
        let mut piece = piece(spans);
        let mut tree = Tree::new(&piece as &dyn Widget<Message, Theme, Renderer>);
        let limits = layout::Limits::new(Size::ZERO, Size::new(room, 100.0));
        let renderer = iced_test::futures::futures::executor::block_on(Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            None,
        ))
        .expect("a headless renderer");
        let node = Widget::layout(&mut piece, &mut tree, &renderer, &limits);
        (node.size().width, tree.state.downcast_ref::<State>().kept)
    }

    fn words<'a>() -> Vec<Span<'a, &'a str, Font>> {
        vec![
            Span::new("the main room. talk about whatever. "),
            Span::new("movie night is fridays").link("https://example.com"),
            Span::new(" and then there is a good deal more to say"),
        ]
    }

    #[test]
    fn a_line_wider_than_its_room_is_cut_to_it_and_one_that_fits_is_not() {
        let (whole, kept) = laid_out(words(), 5000.0);
        assert_eq!(kept, None, "it fits");
        assert!(whole > 200.0, "it is a long line, {whole} px");
        for room in [120.0, 200.0, 333.0, whole - 1.0] {
            let (width, kept) = laid_out(words(), room);
            assert!(width <= room, "{width} px in {room}");
            assert!(kept.is_some(), "cut at {room}");
            assert!(width > room - 24.0, "it fills the room, {width} of {room}");
        }
    }

    #[test]
    fn a_cut_stays_visible_after_a_spoiler_and_separate_whitespace() {
        let mut cut = vec![
            Span::new("秘密").color(Color::TRANSPARENT),
            Span::new(" "),
            Span::new("link").link("https://example.com"),
        ];
        let kept = cut_spans(&mut cut, "秘密 ".len(), 0);
        assert_eq!(kept, 1);
        assert_eq!(cut[0].color, Some(Color::TRANSPARENT));
        assert_eq!(cut[1].text, "…");
        assert_eq!(cut[1].color, None);
    }

    #[test]
    fn a_right_to_left_topic_keeps_its_start() {
        let (width, kept) = laid_out(
            vec![Span::new("שלום עולם שלום עולם שלום עולם שלום עולם")],
            90.0,
        );
        assert_eq!(kept, Some(1));
        assert!(width > 45.0 && width <= 90.0, "{width}");
    }

    #[test]
    fn the_cut_ends_in_an_ellipsis_that_links_nowhere() {
        let spans = words();
        // In the middle of the link.
        let at = spans[0].text.len() + 5;
        let mut cut = words();
        let kept = cut_spans(&mut cut, at, 0);
        assert_eq!(kept, 2);
        assert_eq!(cut.len(), 3);
        assert_eq!(cut[1].text, "movie");
        assert_eq!(cut[1].link, Some("https://example.com"));
        assert_eq!(cut[2].text, "…");
        assert_eq!(cut[2].link, None);
        // After a space, which the ellipsis is not gapped by.
        let mut cut = words();
        cut_spans(&mut cut, spans[0].text.len(), 0);
        assert_eq!(cut[0].text, "the main room. talk about whatever.");
        // A lead's spans are kept and not counted.
        let lead = vec![Span::new("\u{2003}")];
        let mut cut: Vec<_> = lead.into_iter().chain(words()).collect();
        let kept = cut_spans(&mut cut, "\u{2003}".len() + 3, 1);
        assert_eq!((cut.len(), kept), (3, 1));
        assert_eq!(cut[1].text, "the");
    }
}
