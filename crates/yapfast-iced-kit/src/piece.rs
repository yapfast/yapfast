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
    /// A press here starts a selection; the author's starts a click instead.
    starts: bool,
    /// A selection is being dragged: the pointer's place over this piece is
    /// reported.
    dragging: bool,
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
}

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
            starts: true,
            dragging: false,
            selected: Part::None,
            pictures: Vec::new(),
            moving: Vec::new(),
            highlight: Color::TRANSPARENT,
            spot: None,
            unlined: None,
        }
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

    pub fn starts(mut self, starts: bool) -> Self {
        self.starts = starts;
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
                    .span_bounds(*index)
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

    /// The link under `at`, from the piece's top left.
    fn link_at(&self, state: &State, at: iced::Vector) -> Option<&'a str> {
        let index = state.hit_span(Point::new(at.x, at.y))?;
        self.spans.get(index)?.link
    }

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
        let index = state.hit_span(Point::ORIGIN + (at - bounds.position()))?;
        let link = self.spans.get(index)?.link?;
        self.unlined
            .is_none_or(|prefix| !link.starts_with(prefix))
            .then_some(index)
    }

    fn mark(&self, state: &State, at: Point, bounds: Rectangle) -> Mark {
        let y = at.y - bounds.y;
        let last = state.entries.len().saturating_sub(1);
        let (line, index) = if y < 0.0 {
            (0, 0)
        } else if y >= bounds.height {
            let index = state.entries.get(last).map_or(0, |entry| entry.text.len());
            (last, index)
        } else if let Some((line_i, entry)) = state.entry_at_y(y) {
            let local_x = at.x - bounds.x - entry.x(state.layout_width);
            let local_y = (y - entry.y).clamp(0.0, (entry.height - 0.1).max(0.0));
            let cursor = entry
                .paragraph
                .buffer()
                .hit(local_x, local_y)
                .unwrap_or_default();
            (line_i, cursor.index)
        } else {
            (0, 0)
        };
        Mark {
            row: self.row,
            part: self.part,
            line,
            index,
        }
    }
}

struct ParaEntry {
    /// Shaped rich-text paragraph for one `\n`-delimited logical line.
    paragraph: Paragraph,
    /// The same glyph layout with every span's own colour cleared, so an
    /// theme light pass can tint links, mentions and ordinary runs as
    /// one silhouette without changing their shaping.
    light: Paragraph,
    /// Original `Piece::spans` index for each local span in `paragraph`.
    span_map: Vec<usize>,
    /// Joined plain text of this logical line (used by double/triple click
    /// selection without reallocating per click).
    text: String,
    /// Base paragraph direction per UAX #9 (`true` => RTL).
    rtl: bool,
    /// Vertical offset of this paragraph from `Piece`'s top left.
    y: f32,
    /// Minimum laid-out width (`paragraph.min_bounds().width`).
    width: f32,
    /// Laid-out height of this paragraph.
    height: f32,
}

impl ParaEntry {
    /// Horizontal offset of this paragraph inside a `Piece` of `layout_width`.
    fn x(&self, layout_width: f32) -> f32 {
        if self.rtl && self.width < layout_width {
            layout_width - self.width
        } else {
            0.0
        }
    }
}

struct State {
    stamp: u64,
    /// The font system's version when shaped: a fallback font loaded since
    /// shapes the text again.
    version: iced::advanced::graphics::text::Version,
    width: f32,
    layout_width: f32,
    entries: Vec<ParaEntry>,
    /// The last place reported while dragging, so moving within a glyph
    /// reports nothing.
    reported: Option<Mark>,
    last_click: Option<mouse::Click>,
    hovered: bool,
    hovered_link: Option<usize>,
    /// The moving picture under the pointer that plays only there, by its
    /// place among the piece's and its span's region.
    moving_hovered: Option<(usize, usize)>,
    started: Option<std::time::Instant>,
    hover_text: Option<String>,
    hover_paragraph: Option<Paragraph>,
    hover_light: Option<Paragraph>,
}

impl State {
    fn entry_at_y(&self, y: f32) -> Option<(usize, &ParaEntry)> {
        if self.entries.is_empty() {
            return None;
        }
        let idx = self
            .entries
            .iter()
            .position(|entry| y < entry.y + entry.height)
            .unwrap_or(self.entries.len() - 1);
        Some((idx, &self.entries[idx]))
    }

    fn hit_span(&self, point: Point) -> Option<usize> {
        let (_, entry) = self.entry_at_y(point.y)?;
        let local = Point::new(point.x - entry.x(self.layout_width), point.y - entry.y);
        let local_span = crate::bidi::hit_span(entry.paragraph.buffer(), local)?;
        entry.span_map.get(local_span).copied()
    }

    fn span_bounds(&self, orig_span_index: usize) -> Vec<Rectangle> {
        let mut rects = Vec::new();
        for entry in &self.entries {
            let offset = Vector::new(entry.x(self.layout_width), entry.y);
            for (local_i, &mapped) in entry.span_map.iter().enumerate() {
                if mapped == orig_span_index {
                    for region in crate::bidi::span_bounds(entry.paragraph.buffer(), local_i) {
                        rects.push(region + offset);
                    }
                }
            }
        }
        rects
    }
}

struct SplitParagraph<'s> {
    text: String,
    spans: Vec<(usize, Span<'s, &'s str, Font>)>,
}

/// Splits `spans` at `\n` into per-paragraph slices, preserving the original
/// `Piece::spans` index for each slice so links, highlights, pictures, and
/// line-indexed selection marks match `copied()` 1:1.
fn split_paragraph_spans<'s, 'a>(spans: &'s [Span<'a, &'a str, Font>]) -> Vec<SplitParagraph<'s>> {
    let mut paragraphs = vec![SplitParagraph {
        text: String::new(),
        spans: Vec::new(),
    }];
    for (orig_index, span) in spans.iter().enumerate() {
        let mut segments = span.text.split('\n');
        let push_seg = |target: &mut SplitParagraph<'s>, seg: &'s str| {
            if seg.is_empty() {
                return;
            }
            target.text.push_str(seg);
            let mut slice_span = span.clone();
            slice_span.text = std::borrow::Cow::Borrowed(seg);
            slice_span.link = span.link;
            target.spans.push((orig_index, slice_span));
        };
        if let Some(first) = segments.next()
            && let Some(last) = paragraphs.last_mut()
        {
            push_seg(last, first);
        }
        for seg in segments {
            paragraphs.push(SplitParagraph {
                text: String::new(),
                spans: Vec::new(),
            });
            if let Some(last) = paragraphs.last_mut() {
                push_seg(last, seg);
            }
        }
    }
    paragraphs
}

impl<M> Widget<M, Theme, Renderer> for Piece<'_, M> {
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
            layout_width: 0.0,
            entries: Vec::new(),
            reported: None,
            last_click: None,
            hovered: false,
            hovered_link: None,
            moving_hovered: None,
            started: None,
            hover_text: None,
            hover_paragraph: None,
            hover_light: None,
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
        }
        // A scramble left over from an effect now off (Readable text, an
        // unfocused window that rests), or from another author's text in a
        // reused slot, is dropped: the plain text shows.
        if (self.hover_effect.is_none() || state.stamp != self.stamp) && state.started.is_some() {
            state.started = None;
            state.hover_text = None;
            state.hover_paragraph = None;
            state.hover_light = None;
        }
        let wrapping = if self.fill || self.wraps {
            Wrapping::WordOrGlyph
        } else {
            Wrapping::None
        };
        if state.stamp != self.stamp || state.version != version {
            state.entries.clear();
            let placeholder = [Span::new("")];
            for split in split_paragraph_spans(&self.spans) {
                let rtl = crate::bidi::is_rtl_paragraph(&split.text);
                let mut span_map = Vec::with_capacity(split.spans.len());
                let mut para_spans = Vec::with_capacity(split.spans.len());
                for (orig_index, span) in split.spans {
                    span_map.push(orig_index);
                    para_spans.push(span);
                }
                let mut light_spans = para_spans.clone();
                for span in &mut light_spans {
                    // Covered spoiler text stays invisible in the light passes.
                    if span.color.is_none_or(|color| color.a > 0.0) {
                        span.color = None;
                    }
                }
                let shape_slice = |slice: &[Span<'_, &str, Font>]| {
                    let content = if slice.is_empty() {
                        &placeholder[..]
                    } else {
                        slice
                    };
                    Paragraph::with_spans(text::Text {
                        content,
                        bounds: Size::new(width, f32::INFINITY),
                        size: Pixels(self.size),
                        line_height: LineHeight::Absolute(Pixels(self.line_height)),
                        font: REGULAR,
                        align_x: text::Alignment::Default,
                        align_y: iced::alignment::Vertical::Top,
                        shaping: text::Shaping::Advanced,
                        wrapping,
                    })
                };
                let paragraph = shape_slice(&para_spans);
                let light = shape_slice(&light_spans);
                state.entries.push(ParaEntry {
                    paragraph,
                    light,
                    span_map,
                    text: split.text,
                    rtl,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                });
            }
            state.stamp = self.stamp;
            state.version = version;
            state.width = width;
        } else if state.width != width {
            for entry in &mut state.entries {
                entry.paragraph.resize(Size::new(width, f32::INFINITY));
                entry.light.resize(Size::new(width, f32::INFINITY));
            }
            state.width = width;
        }
        let mut total_y = 0.0f32;
        let mut max_w = 0.0f32;
        for entry in &mut state.entries {
            let bounds = entry.paragraph.min_bounds();
            entry.width = bounds.width;
            entry.height = bounds.height.max(self.line_height);
            entry.y = total_y;
            total_y += entry.height;
            max_w = max_w.max(entry.width);
        }
        let layout_width = if self.fill { width } else { max_w.min(width) };
        state.layout_width = layout_width;
        layout::Node::new(Size::new(layout_width, total_y))
    }

    /// Its text, for operations that look for text, as iced's own text
    /// widgets report theirs. A focus operation follows most messages and
    /// walks every piece in view, so one run's text goes as it is and
    /// several are joined in one buffer kept for it, not a new string each
    /// time.
    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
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
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.reported = None;
                if let Some(at) = cursor.position_over(bounds)
                    && viewport.contains(at)
                {
                    // A press on a link follows it.
                    if let Some(link) = self.link_at(state, at - bounds.position()) {
                        state.last_click = None;
                        // Where the pointer is in the window, for a card to open beside.
                        let window = cursor.land().position().unwrap_or(at);
                        if let Some(spot) = self.spot {
                            let local = Point::ORIGIN + (at - bounds.position());
                            if let Some(region) = state.hit_span(local).and_then(|index| {
                                let regions = state.span_bounds(index);
                                regions
                                    .iter()
                                    .find(|region| region.contains(local))
                                    .or(regions.first())
                                    .copied()
                            }) {
                                // From the press, which the window knows the
                                // place of: a list scrolled has moved this.
                                spot.set(region - (local - Point::ORIGIN));
                            }
                        }
                        shell.publish((self.on_link)(link.to_owned(), window));
                        shell.capture_event();
                        return;
                    }
                    let Some(item) = self.item.clone().filter(|_| self.starts) else {
                        return;
                    };
                    let mark = self.mark(state, at, bounds);
                    let click = mouse::Click::new(at, mouse::Button::Left, state.last_click);
                    state.last_click = Some(click);
                    let line = state
                        .entries
                        .get(mark.line)
                        .map_or("", |entry| entry.text.as_str());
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
                for (index, moving) in &self.moving {
                    for region in state.span_bounds(*index) {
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
                if state.moving_hovered.take().is_some() {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                // Repainted only when the pointer goes onto or off one.
                let moving_hovered = self.moving_under(state, bounds, viewport, cursor);
                if moving_hovered != state.moving_hovered {
                    state.moving_hovered = moving_hovered;
                    shell.request_redraw();
                }
                if self.hover_effect.is_some() {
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
        // Inline code's and spoilers' grounds, struck text's line, and the
        // line under the link the pointer is on, as iced's rich text draws
        // them.
        let hovered = self.underlined_link(state, cursor, bounds, viewport);
        let translation = bounds.position() - Point::ORIGIN;
        // Struck text's and the hovered link's lines go over the selection,
        // as a browser paints text decoration over `::selection`.
        let mut lines: Vec<(Rectangle, Color)> = Vec::new();
        for (index, span) in self.spans.iter().enumerate() {
            let under = hovered == Some(index);
            if span.highlight.is_none() && !span.strikethrough && !under {
                continue;
            }
            // Only what shows of the paragraph: one that doesn't wrap runs
            // on past the piece, which its container clips.
            let shown = bounds.expand(4.0);
            let regions: Vec<Rectangle> = state
                .span_bounds(index)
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
                (0usize, 0usize),
                (usize::MAX, usize::MAX),
            )),
            Part::Range(from, to) => Some((from, to)),
        };
        if let Some((from, to)) = range {
            for (line_i, entry) in state.entries.iter().enumerate() {
                if line_i < from.0 || line_i > to.0 {
                    continue;
                }
                let local_from = cosmic_text::Cursor::new(
                    0,
                    if line_i == from.0 { from.1 } else { 0 },
                );
                let local_to = cosmic_text::Cursor::new(
                    0,
                    if line_i == to.0 { to.1 } else { usize::MAX },
                );
                let dx = entry.x(state.layout_width);
                let dy = entry.y;
                for run in entry.paragraph.buffer().layout_runs() {
                    if run.glyphs.is_empty() && from.0 < line_i && to.0 > line_i {
                        let rect = Rectangle::new(
                            Point::new(bounds.x + dx, bounds.y + dy + run.line_top),
                            Size::new(4.0, run.line_height),
                        );
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: rect,
                                ..Default::default()
                            },
                            self.highlight,
                        );
                        continue;
                    }
                    for rect in
                        crate::bidi::line_selection_rects(&run, local_from, local_to, false)
                    {
                        let rect = rect + Vector::new(bounds.x + dx, bounds.y + dy);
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
        if let (Some(hover_para), Some(hover_light)) =
            (&state.hover_paragraph, &state.hover_light)
        {
            draw_light(renderer, hover_light, bounds.position(), *viewport, self.light);
            renderer.fill_paragraph(hover_para, bounds.position(), self.color, *viewport);
        } else {
            for entry in &state.entries {
                let pos = Point::new(bounds.x + entry.x(state.layout_width), bounds.y + entry.y);
                draw_light(renderer, &entry.light, pos, *viewport, self.light);
                renderer.fill_paragraph(&entry.paragraph, pos, self.color, *viewport);
            }
        }
        for (index, picture) in &self.pictures {
            for region in state.span_bounds(*index) {
                if region.x >= bounds.width {
                    continue;
                }
                let at = square_in(bounds, region);
                crate::widgets::draw_picture(renderer, picture, at, [0.0; 4], 1.0);
            }
        }
        for (index, moving) in &self.moving {
            for region in state.span_bounds(*index) {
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
mod tests {
    use super::*;
    use crate::testing::{Message, install_fonts};
    use iced::advanced::renderer::Headless as _;
    use iced::widget::container;
    use iced::{Font, Pixels, Size};
    use iced_test::runtime::{UserInterface, user_interface::Cache};

    #[test]
    fn per_paragraph_bidi_aligns_rtl_right_and_ltr_left_with_exact_link_bounds() {
        install_fonts();
        let mut renderer = iced_test::futures::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            None,
        ))
        .expect("a headless renderer");

        let spans = vec![
            iced::advanced::text::Span::new("السلام عليكم\nHello world\n• "),
            iced::advanced::text::Span::new("رابط عربي").link("https://example.com"),
        ];
        let mut piece = Piece::new(
            spans,
            0,
            FIRST_PART,
            |_, _| Message::Nothing,
            |_| Message::Nothing,
        )
        .fill();
        let mut tree = Tree::new(&piece as &dyn Widget<Message, Theme, Renderer>);
        let node = piece.layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(500.0, 400.0)),
        );
        assert_eq!(node.size().width, 500.0);

        let state = tree.state.downcast_ref::<State>();
        assert_eq!(state.entries.len(), 3);
        assert!(state.entries[0].rtl);
        assert!(!state.entries[1].rtl);
        assert!(state.entries[2].rtl);

        // RTL paragraphs align flush to the right of the 500px lane.
        let x0 = state.entries[0].x(state.layout_width);
        assert!(x0 > 300.0, "Arabic paragraph should align right, got {x0}");
        assert!(((x0 + state.entries[0].width) - 500.0).abs() < 0.5);

        // LTR paragraph aligns flush left at x = 0.
        assert_eq!(state.entries[1].x(state.layout_width), 0.0);

        // Bullet item starting with "• رابط عربي" aligns right, and link bounds
        // sit accurately over span 1 on line 2 without overflowing rightward.
        let link_bounds = state.span_bounds(1);
        assert_eq!(link_bounds.len(), 1);
        assert!(link_bounds[0].y >= state.entries[2].y);
        assert!(link_bounds[0].x + link_bounds[0].width <= 500.0);
        let hit_pt = Point::new(link_bounds[0].x + 2.0, link_bounds[0].y + 5.0);
        assert_eq!(state.hit_span(hit_pt), Some(1));

        let _ = UserInterface::build(
            container(Piece::new(
                vec![iced::advanced::text::Span::new("نص")],
                0,
                FIRST_PART,
                |_, _| Message::Nothing,
                |_| Message::Nothing,
            ))
            .width(400),
            Size::new(400.0, 100.0),
            Cache::default(),
            &mut renderer,
        );
    }
}
