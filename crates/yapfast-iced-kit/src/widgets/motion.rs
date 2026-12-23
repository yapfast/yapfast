//! The way a popup opens and closes: over [`DURATION`], eased out, its
//! card grows from [`FROM`] of its size to all of it about its centre
//! ([`Grow`]) and the window's dim under it fades in ([`dim`]), and closing
//! does the same the other way. A layer that opens is wrapped in
//! [`Motion`], which says how far open it is to what's drawn inside it
//! while it draws, and asks for the window's redraws until it's open;
//! nothing sends a message or builds the view anew for it. One closing
//! ([`leave`]) is drawn and takes nothing, neither the pointer nor the
//! keys, and says once it's gone. Outside a `Motion` a card is drawn as it
//! is.

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use iced::{
    Color, Element, Transformation,
    advanced::{Renderer as _, Shell, renderer, widget::Operation},
    mouse, window,
};

use super::{At, Hooks, Inner, Renderer, Stateless, Wrap};
use crate::theme::Motion as ThemeMotion;

/// State for a button or row whose installed theme lifts, grows, glows or
/// sinks it under the pointer. The animation repaints only; it does not
/// rebuild the view or move the widget's hit target.
#[derive(Default)]
struct InteractiveState {
    pointed: bool,
    pressed: bool,
    fill: Option<Color>,
    fill_from: Option<(Color, Instant)>,
    pressure: f32,
    press_from: f32,
    press_start: Option<Instant>,
    amount: f32,
    from: f32,
    target: f32,
    started: Option<Instant>,
}

/// Clip a shrinking list row instead of reflowing its text and icons.
pub fn reveal_height<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    full: f32,
    visible: f32,
) -> Element<'a, M> {
    Wrap::new(child, RevealHeight { full, visible }).into()
}

struct RevealHeight {
    full: f32,
    visible: f32,
}
impl<M> Hooks<M> for RevealHeight {
    type State = Stateless;
    const NESTS: bool = true;
    fn layout(
        &mut self,
        limits: &iced::advanced::layout::Limits,
        child: &mut dyn FnMut(&iced::advanced::layout::Limits) -> iced::advanced::layout::Node,
    ) -> iced::advanced::layout::Node {
        use iced::advanced::layout;
        let size = iced::Size::new(limits.max().width, self.full);
        let inner = child(&layout::Limits::new(size, size));
        layout::Node::with_children(iced::Size::new(size.width, self.visible), vec![inner])
    }
    fn draw(
        &self,
        _: &Stateless,
        renderer: &mut Renderer,
        at: At,
        draw: &mut dyn FnMut(&mut Renderer),
    ) {
        if let Some(bounds) = at.bounds.intersection(&at.viewport) {
            renderer.with_layer(bounds, draw);
        }
    }
}

/// Iced only draws the tip in its overlay. The anchor gets the events and
/// schedules the frames; the overlay reads the same progress.
pub fn hint<'a, M: 'a>(
    face: impl Into<Element<'a, M>>,
    tip: Element<'a, M>,
    side: iced::widget::tooltip::Position,
    reduced: bool,
) -> Element<'a, M> {
    if reduced {
        return iced::widget::tooltip(face, tip, side).gap(6).into();
    }
    let progress = std::rc::Rc::new(Cell::new(1.0));
    let tip = Wrap::new(tip, HintBody(progress.clone()));
    Wrap::new(
        iced::widget::tooltip(face, tip, side).gap(6),
        HintAnchor(progress),
    )
    .into()
}

struct HintAnchor(std::rc::Rc<Cell<f32>>);
struct HintBody(std::rc::Rc<Cell<f32>>);

impl<M> Hooks<M> for HintAnchor {
    type State = Option<Instant>;
    fn update(
        &mut self,
        start: &mut Self::State,
        event: &iced::Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        child.update(shell);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event {
            if at.cursor.is_over(at.bounds) {
                let elapsed = now.saturating_duration_since(*start.get_or_insert(*now));
                let t = (elapsed.as_secs_f32() / 0.12).min(1.0);
                self.0.set((1.0 - t).powi(2));
                if t < 1.0 {
                    shell.request_redraw();
                }
            } else {
                *start = None;
            }
        }
    }
}

impl<M> Hooks<M> for HintBody {
    type State = Stateless;
    fn draw(
        &self,
        _: &Stateless,
        renderer: &mut Renderer,
        at: At,
        draw: &mut dyn FnMut(&mut Renderer),
    ) {
        let remaining = self.0.get();
        if remaining <= 0.0 {
            return draw(renderer);
        }
        let centre = at.child.center();
        renderer.with_transformation(
            Transformation::translate(centre.x, centre.y + 3.0 * remaining)
                * Transformation::scale(1.0 - 0.04 * remaining)
                * Transformation::translate(-centre.x, -centre.y),
            draw,
        );
    }
}

/// A single pulse when an existing copy confirmation turns on.
pub fn copied<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    done: bool,
    reduced: bool,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Pop {
            count: u64::from(done),
            enabled: done && !reduced,
        },
    )
    .into()
}

/// The row measures translated labels, so both edges follow their actual widths.
pub fn tabs<'a, M: 'a>(
    row: impl Into<Element<'a, M>>,
    selected: usize,
    ink: Color,
    reduced: bool,
) -> Element<'a, M> {
    Wrap::new(
        row,
        TabLine {
            selected,
            ink,
            reduced,
            target: None,
        },
    )
    .into()
}

struct TabLine {
    selected: usize,
    ink: Color,
    reduced: bool,
    target: Option<iced::Rectangle>,
}

#[derive(Default)]
struct LineState {
    to: Option<iced::Rectangle>,
    moving: Option<(iced::Rectangle, Instant)>,
}

impl LineState {
    fn position(&self, now: Instant) -> Option<iced::Rectangle> {
        let to = self.to?;
        let Some((from, start)) = self.moving else {
            return Some(to);
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        let progress = 1.0 - (1.0 - t).powi(3);
        Some(iced::Rectangle {
            x: from.x + (to.x - from.x) * progress,
            width: from.width + (to.width - from.width) * progress,
            ..to
        })
    }
}

impl<M> Hooks<M> for TabLine {
    type State = LineState;
    fn layout(
        &mut self,
        limits: &iced::advanced::layout::Limits,
        child: &mut dyn FnMut(&iced::advanced::layout::Limits) -> iced::advanced::layout::Node,
    ) -> iced::advanced::layout::Node {
        let node = child(limits);
        self.target = node.children().get(self.selected).map(|tab| tab.bounds());
        node
    }
    fn update(
        &mut self,
        state: &mut LineState,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        child.update(shell);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event {
            if state.to != self.target {
                state.moving = state
                    .position(*now)
                    .filter(|from| self.target.is_some_and(|to| to.y == from.y))
                    .map(|from| (from, *now));
                state.to = self.target;
            }
            if let Some((_, start)) = state.moving {
                if self.reduced || now.saturating_duration_since(start) >= FADE {
                    state.moving = None;
                } else {
                    shell.request_redraw();
                }
            }
        }
    }
    fn draw(
        &self,
        state: &LineState,
        renderer: &mut Renderer,
        at: At,
        draw: &mut dyn FnMut(&mut Renderer),
    ) {
        draw(renderer);
        if let Some(tab) = state.position(Instant::now()).or(self.target) {
            rounded_quad(
                renderer,
                iced::Rectangle {
                    x: at.bounds.x + tab.x,
                    y: at.bounds.y + tab.y + tab.height - 2.0,
                    width: tab.width,
                    height: 2.0,
                },
                1.0,
                self.ink,
                1.0,
            );
        }
    }
}

/// Slide a newly mounted toolbar into place. Its hit area stays put.
pub fn rise<'a, M: 'a>(child: impl Into<Element<'a, M>>, enabled: bool) -> Element<'a, M> {
    if enabled {
        Wrap::new(child, Rise).into()
    } else {
        child.into()
    }
}

struct Rise;

impl<M> Hooks<M> for Rise {
    type State = Option<Instant>;

    fn update(
        &mut self,
        state: &mut Self::State,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event {
            let start = state.get_or_insert(*now);
            if now.saturating_duration_since(*start) < Duration::from_millis(150) {
                shell.request_redraw();
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &mut Renderer,
        _at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let t = state.map_or(0.0, |start| (start.elapsed().as_secs_f32() / 0.15).min(1.0));
        if t < 1.0 {
            renderer.with_transformation(
                Transformation::translate(0.0, 5.0 * (1.0 - t).powi(2)),
                child,
            );
        } else {
            child(renderer);
        }
    }
}

/// Colours painted behind the content, without changing its hit area.
pub struct Feedback {
    fill: [Color; 2],
    edge: [Color; 2],
    radius: f32,
}

impl Feedback {
    pub fn new(rest: Color, hover: Color, radius: f32) -> Self {
        Self {
            fill: [rest, hover],
            edge: [Color::TRANSPARENT; 2],
            radius,
        }
    }

    pub fn outlined(mut self, rest: Color, hover: Color) -> Self {
        self.edge = [rest, hover];
        self
    }

    pub fn wrap<'a, M: 'a>(
        self,
        child: impl Into<Element<'a, M>>,
        theme: &crate::theme::Theme,
    ) -> Element<'a, M> {
        self.cued(child, theme.motion(), theme.accent, false, false)
    }

    pub(crate) fn cued<'a, M: 'a>(
        self,
        child: impl Into<Element<'a, M>>,
        style: ThemeMotion,
        glow: Color,
        hover_cue: bool,
        press_cue: bool,
    ) -> Element<'a, M> {
        Wrap::new(
            child,
            Interactive {
                style,
                glow,
                radius: self.radius,
                hover_cue,
                press_cue,
                paint: Some(self),
            },
        )
        .into()
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        bounds: iced::Rectangle,
        rest: Color,
        hover: f32,
        press: f32,
    ) {
        let blend = |[a, b]: [Color; 2]| crate::theme::mix(b, a, hover);
        let mut fill = rest;
        if press > 0.0 {
            if fill.a < 0.5 {
                fill.a = (fill.a * (1.0 + 0.6 * press)).max(0.09 * press);
            } else {
                let ink = if fill.r + fill.g + fill.b > 1.5 {
                    Color::BLACK
                } else {
                    Color::WHITE
                };
                fill = crate::theme::mix(ink, fill, 0.1 * press);
            }
        }
        let edge = blend(self.edge);
        if fill.a > 0.0 || edge.a > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: iced::Border::default()
                        .rounded(self.radius)
                        .color(edge)
                        .width(f32::from(edge.a > 0.0)),
                    ..Default::default()
                },
                fill,
            );
        }
    }
}

impl InteractiveState {
    fn press(&mut self, down: bool, animated: bool) {
        if !animated {
            self.pressed = down;
            self.pressure = f32::from(down);
            self.press_start = None;
            return;
        }
        if !down && self.pressure < 0.65 {
            self.pressure = 0.65;
        }
        self.pressed = down;
        self.press_from = self.pressure;
        self.press_start = Some(Instant::now());
    }
}

struct Interactive {
    style: ThemeMotion,
    glow: Color,
    radius: f32,
    hover_cue: bool,
    press_cue: bool,
    paint: Option<Feedback>,
}

/// Applies the resolved hover and press motion to an ordinary interactive
/// surface. Rotation is deliberately not part of this widget.
pub fn interactive<'a, M: 'a>(
    surface: impl Into<Element<'a, M>>,
    style: ThemeMotion,
    glow: Color,
    radius: f32,
) -> Element<'a, M> {
    interactive_cued(surface, style, glow, radius, false, false)
}

/// Applies hover/press motion and optional interface sound cues.
pub fn interactive_cued<'a, M: 'a>(
    surface: impl Into<Element<'a, M>>,
    style: ThemeMotion,
    glow: Color,
    radius: f32,
    hover_cue: bool,
    press_cue: bool,
) -> Element<'a, M> {
    Wrap::new(
        surface,
        Interactive {
            style,
            glow,
            radius,
            hover_cue,
            press_cue,
            paint: None,
        },
    )
    .into()
}

/// Paint a fading background behind a transparent button. The same ink
/// supplies the halo for themes that request one.
pub fn washed<'a, M: 'a>(
    surface: impl Into<Element<'a, M>>,
    style: ThemeMotion,
    ink: Color,
    radius: f32,
) -> Element<'a, M> {
    Wrap::new(
        surface,
        Interactive {
            style,
            glow: ink,
            radius,
            hover_cue: false,
            press_cue: false,
            paint: Some(Feedback::new(Color::TRANSPARENT, ink, radius)),
        },
    )
    .into()
}

impl<M> Hooks<M> for Interactive {
    type State = InteractiveState;

    fn update(
        &mut self,
        state: &mut InteractiveState,
        event: &iced::Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        child.update(shell);
        if matches!(event, iced::Event::Mouse(_)) {
            let pointed = at.cursor.is_over(at.bounds);
            if pointed != state.pointed {
                if pointed && self.hover_cue {
                    crate::theme::emit_cue(crate::theme::CueEvent::Hover);
                }
                state.pointed = pointed;
                state.fill_from = None;
                state.from = state.amount;
                state.target = f32::from(pointed);
                state.started = Some(Instant::now());
                shell.request_redraw();
            }
        }
        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if state.pointed =>
            {
                if self.press_cue {
                    crate::theme::emit_cue(crate::theme::CueEvent::Press);
                }
                state.press(true, self.paint.is_some() && !self.style.quick.is_zero());
                shell.request_redraw();
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | iced::Event::Window(window::Event::Unfocused)
                if state.pressed =>
            {
                state.press(false, self.paint.is_some() && !self.style.quick.is_zero());
                shell.request_redraw();
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(face) = &self.paint {
                    let target = face.fill[usize::from(state.pointed)];
                    if let Some(previous) = state.fill.replace(target)
                        && previous != target
                        && state.started.is_none()
                    {
                        state.fill_from = Some((previous, *now));
                    }
                    if let Some((_, start)) = state.fill_from {
                        if now.saturating_duration_since(start) < self.style.hover_duration(true) {
                            shell.request_redraw();
                        } else {
                            state.fill_from = None;
                        }
                    }
                }
                if let Some(start) = state.press_start {
                    let ms = if state.pressed { 60.0 } else { 120.0 };
                    let t = if self.style.quick.is_zero() {
                        1.0
                    } else {
                        (now.saturating_duration_since(start).as_secs_f32() * 1000.0 / ms).min(1.0)
                    };
                    state.pressure = state.press_from
                        + (f32::from(state.pressed) - state.press_from) * (1.0 - (1.0 - t).powi(2));
                    if t < 1.0 {
                        shell.request_redraw();
                    } else {
                        state.press_start = None;
                    }
                }
                if let Some(started) = state.started {
                    let duration = self.style.hover_duration(state.target > state.from);
                    let t = if duration.is_zero() {
                        1.0
                    } else {
                        (now.saturating_duration_since(started).as_secs_f32()
                            / duration.as_secs_f32())
                        .min(1.0)
                    };
                    state.amount = state.from + (state.target - state.from) * self.style.ease(t);
                    if t < 1.0 {
                        shell.request_redraw();
                    } else {
                        state.amount = state.target;
                        state.started = None;
                    }
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        state: &InteractiveState,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let pressure = if state.pointed { state.pressure } else { 0.0 };
        let lift = self.style.lift(state.amount, state.pressed);
        let mut scale = self.style.grow(state.amount, state.pressed);
        if self.paint.is_some()
            && self.style.hover == crate::theme::Hover::Fade
            && self.style.press == crate::theme::Press::None
            && at.child.width <= 160.0
        {
            scale *= 1.0 - 0.04 * pressure;
        }
        let mut paint = |renderer: &mut Renderer| {
            if let Some(face) = &self.paint {
                let hover = state.amount.clamp(0.0, 1.0);
                let mut rest = crate::theme::mix(face.fill[1], face.fill[0], hover);
                let duration = self.style.hover_duration(true);
                if let Some((from, start)) = state.fill_from
                    && !duration.is_zero()
                {
                    let t = (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
                    rest = crate::theme::mix(rest, from, self.style.ease(t));
                }
                face.draw(renderer, at.child, rest, hover, pressure);
            }
            child(renderer);
        };
        let halo = self.style.halo(state.amount, self.glow);
        if lift == 0.0 && scale == 1.0 && halo == iced::Shadow::default() {
            paint(renderer);
            return;
        }
        renderer.with_layer(at.bounds.expand(20.0), |renderer| {
            if halo != iced::Shadow::default() {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: at.child,
                        border: iced::Border::default().rounded(self.radius),
                        shadow: halo,
                        ..Default::default()
                    },
                    Color::TRANSPARENT,
                );
            }
            if lift == 0.0 && scale == 1.0 {
                paint(renderer);
                return;
            }
            let centre = at.child.center();
            let transformation = Transformation::translate(0.0, lift)
                * Transformation::translate(centre.x, centre.y)
                * Transformation::scale(scale)
                * Transformation::translate(-centre.x, -centre.y);
            renderer.with_transformation(transformation, paint);
        });
    }
}

/// How long a popup takes to open.
pub const DURATION: Duration = Duration::from_millis(100);
/// How large a card opens from.
pub const FROM: f32 = 0.8;

thread_local! {
    /// How far open the layer being drawn is, eased, from 0 to 1: set by
    /// the [`Motion`] drawing it, 1 outside one.
    static SHOWN: Cell<f32> = const { Cell::new(1.0) };
    /// The resolved popup style of the layer currently being drawn.
    static STYLE: Cell<ThemeMotion> = Cell::new(ThemeMotion::default());
}

/// How far open a layer is that opened at `start`, at `now`, eased out
/// on a quadratic curve.
pub fn shown(style: ThemeMotion, closing: bool, start: Instant, now: Instant) -> f32 {
    let duration = style.duration(closing);
    if duration.is_zero() {
        return 1.0;
    }
    let t = (now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32()).min(1.0);
    if t == 0.0 || t == 1.0 {
        return t;
    }
    style.ease(t)
}

/// For a layer closing since `start`, when it would have started opening
/// to be as far open at `now` as it is: a popup opened again as it closes
/// grows on from there.
pub fn reopened(style: ThemeMotion, start: Instant, now: Instant) -> Instant {
    let open = 1.0 - shown(style, true, start, now);
    let duration = style.duration(false);
    if duration.is_zero() {
        return now;
    }
    // Invert any named curve closely enough that reopening continues at the
    // same visible amount instead of jumping.
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..20 {
        let middle = (low + high) / 2.0;
        if style.ease(middle) < open {
            low = middle;
        } else {
            high = middle;
        }
    }
    now - duration.mul_f32((low + high) / 2.0)
}

/// A layer opening or closing: `start` is when it was first drawn so,
/// kept by the one who keeps what's open, as the widget tree's state
/// would go with a layer opened or closed under it.
pub struct Motion<'a, M> {
    start: &'a Cell<Option<Instant>>,
    /// While it closes, what it says once it's closed.
    closed: Option<M>,
    style: ThemeMotion,
}

impl<M> Motion<'_, M> {
    /// How far open it is at `now`, its start set if it had none.
    fn shown(&self, now: Instant) -> f32 {
        let start = *self.start.get().get_or_insert(now);
        self.start.set(Some(start));
        let opened = shown(self.style, self.closed.is_some(), start, now);
        if self.closed.is_some() {
            1.0 - opened
        } else {
            opened
        }
    }
}

/// `layer`, opening since it was first drawn (`start`, empty until then).
pub fn motion<'a, M: Clone + 'a>(
    layer: impl Into<Element<'a, M>>,
    start: &'a Cell<Option<Instant>>,
    style: ThemeMotion,
) -> Element<'a, M> {
    Wrap::new(
        layer,
        Motion {
            start,
            closed: None,
            style,
        },
    )
    .into()
}

/// `layer`, closed and closing since it was first drawn so (`start`):
/// drawn, it takes nothing, and says `closed` as it's gone.
pub fn leave<'a, M: Clone + 'a>(
    layer: impl Into<Element<'a, M>>,
    start: &'a Cell<Option<Instant>>,
    closed: M,
    style: ThemeMotion,
) -> Element<'a, M> {
    Wrap::new(
        layer,
        Motion {
            start,
            closed: Some(closed),
            style,
        },
    )
    .into()
}

impl<M: Clone> Hooks<M> for Motion<'_, M> {
    type State = Stateless;

    fn update(
        &mut self,
        _state: &mut Stateless,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event {
            let start = *self.start.get().get_or_insert(*now);
            self.start.set(Some(start));
            if now.saturating_duration_since(start) < self.style.duration(self.closed.is_some()) {
                shell.request_redraw();
            } else if let Some(closed) = &self.closed {
                shell.publish(closed.clone());
            }
        }
        if self.closed.is_none() {
            child.update(shell);
        }
    }

    fn interaction(
        &self,
        _state: &Stateless,
        _at: At,
        child: mouse::Interaction,
    ) -> mouse::Interaction {
        // Closing, the pointer goes to what's under it.
        if self.closed.is_some() {
            mouse::Interaction::None
        } else {
            child
        }
    }

    fn draw(
        &self,
        _state: &Stateless,
        renderer: &mut Renderer,
        _at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let shown = self.shown(Instant::now());
        if shown <= 0.0 {
            return;
        }
        let outer = SHOWN.replace(shown);
        let outer_style = STYLE.replace(self.style);
        child(renderer);
        STYLE.set(outer_style);
        SHOWN.set(outer);
    }

    fn overlays(&self) -> bool {
        self.closed.is_none()
    }

    fn operate(
        &mut self,
        _state: &mut Stateless,
        operation: &mut dyn Operation,
        child: &mut dyn FnMut(&mut dyn Operation),
    ) {
        // Closing, no focus or scroll finds what's in it.
        if self.closed.is_none() {
            child(operation);
        }
    }
}

/// A popup's card, grown from [`FROM`] of its size about its centre as
/// the [`Motion`] it's drawn in opens.
pub struct Grow;

/// `card`, grown as its layer opens.
pub fn grow<'a, M: 'a>(card: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Wrap::new(card, Grow).into()
}

impl<M> Hooks<M> for Grow {
    type State = Stateless;

    fn draw(
        &self,
        _state: &Stateless,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let shown = SHOWN.get();
        if shown >= 1.0 {
            child(renderer);
            return;
        }
        let scale = STYLE.get().scale(shown);
        let centre = at.child.center();
        let transformation = Transformation::translate(centre.x, centre.y)
            * Transformation::scale(scale)
            * Transformation::translate(-centre.x, -centre.y);
        renderer.with_transformation(transformation, |renderer| child(renderer));
    }
}

/// The window dimmed by `color` under a popup, fading in as its layer
/// opens: `layer` (taking the clicks, holding the id) is drawn over it.
pub fn dim<'a, M: 'a>(layer: impl Into<Element<'a, M>>, color: Color) -> Element<'a, M> {
    Wrap::new(layer, Dim { color }).into()
}

/// What [`dim`] paints.
pub struct Dim {
    color: Color,
}

impl<M> Hooks<M> for Dim {
    type State = Stateless;

    fn draw(
        &self,
        _state: &Stateless,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let color = Color {
            a: self.color.a * STYLE.get().opacity(SHOWN.get()),
            ..self.color
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: at.bounds,
                ..Default::default()
            },
            color,
        );
        child(renderer);
    }
}

/// A scalar transition kept in the widget tree. Rebuilds only retarget it
/// when the input changes. Redraws stop when it reaches the target.
pub fn transition<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    target: f32,
    duration: Duration,
    curve: crate::theme::Curve,
    paint: impl Fn(f32, &mut Renderer, At, &mut dyn FnMut(&mut Renderer)) + 'a,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Transition {
            target,
            duration,
            curve,
            paint,
        },
    )
    .into()
}

#[derive(Default)]
struct TransitionState {
    from: f32,
    target: Option<f32>,
    start: Option<Instant>,
}

struct Transition<F> {
    target: f32,
    duration: Duration,
    curve: crate::theme::Curve,
    paint: F,
}

impl<F> Transition<F> {
    fn value(&self, state: &TransitionState, now: Instant) -> f32 {
        let Some(start) = state.start.filter(|_| !self.duration.is_zero()) else {
            return state.target.unwrap_or(self.target);
        };
        let t = now.saturating_duration_since(start).as_secs_f32() / self.duration.as_secs_f32();
        let target = state.target.unwrap_or(self.target);
        if t >= 1.0 {
            return target;
        }
        let progress = ThemeMotion {
            curve: self.curve,
            ..ThemeMotion::default()
        }
        .ease(t);
        state.from + (target - state.from) * progress
    }
}

impl<M, F> Hooks<M> for Transition<F>
where
    F: Fn(f32, &mut Renderer, At, &mut dyn FnMut(&mut Renderer)),
{
    type State = TransitionState;

    fn diff(&self, state: &mut Self::State) {
        if state.target != Some(self.target) {
            let now = Instant::now();
            state.from = self.value(state, now);
            state.start = state.target.map(|_| now);
            state.target = Some(self.target);
        }
        if self.duration.is_zero() {
            state.start = None;
        }
    }

    fn update(
        &mut self,
        state: &mut Self::State,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        <Self as Hooks<M>>::diff(self, state);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(start) = state.start
        {
            if now.saturating_duration_since(start) < self.duration {
                shell.request_redraw();
            } else {
                state.start = None;
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let value = if state.start.is_some() {
            self.value(state, Instant::now())
        } else {
            self.target
        };
        (self.paint)(value, renderer, at, child);
    }
}

/// Reveal a replacement in place, keeping scroll and focus on the live child.
pub fn changed<'a, M: 'a, K: Copy + Eq + 'static>(
    child: impl Into<Element<'a, M>>,
    key: K,
    ground: Color,
    enabled: bool,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Change {
            key,
            ground,
            enabled,
        },
    )
    .into()
}

struct Change<K> {
    key: K,
    ground: Color,
    enabled: bool,
}

impl<M, K: Copy + Eq + 'static> Hooks<M> for Change<K> {
    type State = (Option<K>, Option<Instant>);

    fn diff(&self, state: &mut Self::State) {
        let previous = state.0.replace(self.key);
        if !self.enabled {
            state.1 = None;
        } else if previous.is_some_and(|old| old != self.key) {
            state.1 = Some(Instant::now());
        }
    }

    fn update(
        &mut self,
        state: &mut Self::State,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        <Self as Hooks<M>>::diff(self, state);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(start) = state.1
        {
            if now.saturating_duration_since(start) < FADE {
                shell.request_redraw();
            } else {
                state.1 = None;
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        child(renderer);
        if let Some(start) = state.1 {
            let t = (start.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.0);
            cover(
                renderer,
                at.bounds,
                at.viewport,
                self.ground,
                0.75 * (1.0 - t).powi(2),
            );
        }
    }
}

pub const SPRING: Duration = Duration::from_millis(250);
pub const FADE: Duration = Duration::from_millis(180);

pub fn duration(enabled: bool, duration: Duration) -> Duration {
    if enabled { duration } else { Duration::ZERO }
}

pub fn pop<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    count: &str,
    enabled: bool,
) -> Element<'a, M> {
    let count = count.trim_end_matches('+').parse().unwrap_or(0);
    Wrap::new(child, Pop { count, enabled }).into()
}

struct Pop {
    count: u64,
    enabled: bool,
}

#[derive(Default)]
struct PopState {
    count: Option<u64>,
    decreasing: bool,
    start: Option<Instant>,
}

impl<M> Hooks<M> for Pop {
    type State = PopState;

    fn diff(&self, state: &mut Self::State) {
        if !self.enabled {
            state.start = None;
        } else if let Some(old) = state.count
            && self.count != old
        {
            state.decreasing = self.count < old;
            state.start = Some(Instant::now());
        }
        state.count = Some(self.count);
    }

    fn update(
        &mut self,
        state: &mut Self::State,
        event: &iced::Event,
        _at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        <Self as Hooks<M>>::diff(self, state);
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(start) = state.start
        {
            if now.saturating_duration_since(start) < FADE {
                shell.request_redraw();
            } else {
                state.start = None;
            }
        }
        child.update(shell);
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let Some(start) = state.start else {
            child(renderer);
            return;
        };
        let t = (start.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        let amplitude = if at.child.width > 52.0 {
            0.045
        } else if state.decreasing {
            -0.12
        } else {
            0.23
        };
        let scale = 1.0 + amplitude * (std::f32::consts::PI * t).sin();
        let centre = at.child.center();
        renderer.with_transformation(
            Transformation::translate(centre.x, centre.y)
                * Transformation::scale(scale)
                * Transformation::translate(-centre.x, -centre.y),
            child,
        );
    }
}

/// Reveals the new content after loading while preserving its layout.
pub fn loaded<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    ready: bool,
    ground: Color,
    enabled: bool,
    placeholder: impl Fn(&mut Renderer, iced::Rectangle, f32) + 'a,
) -> Element<'a, M> {
    transition(
        child,
        f32::from(ready),
        duration(enabled && ready, FADE),
        crate::theme::Curve::EaseOut,
        move |shown, renderer, at, child| {
            child(renderer);
            if ready && shown < 1.0 {
                cover(renderer, at.bounds, at.viewport, ground, 1.0 - shown);
                placeholder(renderer, at.bounds, 1.0 - shown);
            }
        },
    )
}

/// A static skeleton uses the same paint as the outgoing placeholder.
pub fn skeleton<'a, M: 'a>(
    paint: impl Fn(&mut Renderer, iced::Rectangle, f32) + 'a,
) -> Element<'a, M> {
    transition(
        iced::widget::Space::new()
            .width(iced::Length::Fill)
            .height(iced::Length::Fill),
        1.0,
        Duration::ZERO,
        crate::theme::Curve::Linear,
        move |_, renderer, at, _| paint(renderer, at.bounds, 1.0),
    )
}

pub fn rounded_quad(
    renderer: &mut Renderer,
    bounds: iced::Rectangle,
    radius: f32,
    ink: Color,
    opacity: f32,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: iced::Border::default().rounded(radius),
            ..Default::default()
        },
        Color {
            a: ink.a * opacity,
            ..ink
        },
    );
}

/// `ground` over what's drawn in `bounds` so far, where `viewport` shows
/// it, in a layer of its own: within a layer iced draws every quad before
/// the pictures and text, and a list in a scrollable draws in a layer of
/// its own, so a quad in the same layer would land under what it's meant
/// to cover. A layer clips to its own bounds only, hence the viewport.
pub fn cover(
    renderer: &mut Renderer,
    bounds: iced::Rectangle,
    viewport: iced::Rectangle,
    ground: Color,
    opacity: f32,
) {
    let Some(shown) = bounds.intersection(&viewport) else {
        return;
    };
    renderer.with_layer(shown, |renderer| {
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                ..Default::default()
            },
            Color {
                a: ground.a * opacity,
                ..ground
            },
        );
    });
}

/// A transition that starts when data changes rather than when a row enters
/// the widget tree. Retiring rows stop taking events immediately.
pub fn timed_fade<'a, M: Clone + 'a>(
    child: impl Into<Element<'a, M>>,
    started: Instant,
    ground: Color,
    leaving: bool,
    finished: Option<M>,
) -> Element<'a, M> {
    Wrap::new(
        child,
        TimedFade {
            started,
            ground,
            leaving,
            finished,
        },
    )
    .into()
}

struct TimedFade<M> {
    started: Instant,
    ground: Color,
    leaving: bool,
    finished: Option<M>,
}

impl<M: Clone> Hooks<M> for TimedFade<M> {
    type State = Stateless;

    fn update(
        &mut self,
        _: &mut Stateless,
        event: &iced::Event,
        _: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event {
            if now.saturating_duration_since(self.started) < FADE {
                shell.request_redraw();
            } else if let Some(finished) = self.finished.take() {
                shell.publish(finished);
            }
        }
        if !self.leaving {
            child.update(shell);
        }
    }

    fn draw(
        &self,
        _: &Stateless,
        renderer: &mut Renderer,
        at: At,
        draw: &mut dyn FnMut(&mut Renderer),
    ) {
        let t = (self.started.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        if self.leaving && t >= 1.0 {
            return;
        }
        draw(renderer);
        let opacity = if self.leaving { t } else { (1.0 - t).powi(2) };
        if opacity > 0.0 && self.ground.a > 0.0 {
            cover(renderer, at.bounds, at.viewport, self.ground, opacity);
        }
    }

    fn interaction(&self, _: &Stateless, _: At, child: mouse::Interaction) -> mouse::Interaction {
        if self.leaving {
            mouse::Interaction::None
        } else {
            child
        }
    }

    fn operate(
        &mut self,
        _: &mut Stateless,
        operation: &mut dyn Operation,
        child: &mut dyn FnMut(&mut dyn Operation),
    ) {
        if !self.leaving {
            child(operation);
        }
    }

    fn overlays(&self) -> bool {
        !self.leaving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underline_tracks_both_edges_of_different_width_tabs() {
        let start = Instant::now();
        let from = iced::Rectangle::with_size(iced::Size::new(44.0, 30.0));
        let to = iced::Rectangle {
            x: 60.0,
            width: 96.0,
            ..from
        };
        let line = LineState {
            to: Some(to),
            moving: Some((from, start)),
        };
        assert_eq!(line.position(start), Some(from));
        let mid = line.position(start + FADE / 2).unwrap();
        assert!(mid.x > from.x && mid.x < to.x);
        assert!(mid.width > from.width && mid.width < to.width);
        assert_eq!(line.position(start + FADE), Some(to));
    }

    #[test]
    fn counts_shrink_on_decrease_and_copy_only_pulses_on_success() {
        let mut state = PopState::default();
        let mut change = |count, enabled| {
            <Pop as Hooks<()>>::diff(&Pop { count, enabled }, &mut state);
            (state.start.is_some(), state.decreasing)
        };
        assert_eq!(change(8, true), (false, false));
        assert_eq!(change(3, true), (true, true));
        assert!(!change(0, false).0);
        assert_eq!(change(1, true), (true, false));
        assert!(!change(0, false).0);
    }

    #[test]
    fn a_click_between_frames_still_paints_and_reduced_motion_snaps() {
        let mut state = InteractiveState::default();
        state.press(true, true);
        state.press(false, true);
        assert!(state.pressure > 0.0);
        assert_eq!(state.press_from, state.pressure);
        state.press(true, false);
        assert_eq!(state.pressure, 1.0);
        state.press(false, false);
        assert_eq!(state.pressure, 0.0);
        assert!(state.press_start.is_none());
    }

    #[test]
    fn a_replacement_fades_only_on_a_new_key_and_stops_with_reduce_motion() {
        let mut change = Change {
            key: 1,
            ground: Color::BLACK,
            enabled: true,
        };
        let mut state = Default::default();
        <_ as Hooks<()>>::diff(&change, &mut state);
        assert!(state.1.is_none());
        change.key = 2;
        <_ as Hooks<()>>::diff(&change, &mut state);
        let started = state.1.expect("replacement");
        <_ as Hooks<()>>::diff(&change, &mut state);
        assert_eq!(state.1, Some(started));
        change.enabled = false;
        <_ as Hooks<()>>::diff(&change, &mut state);
        assert!(state.1.is_none());
    }

    #[test]
    fn a_scalar_remembers_its_target_and_snaps_with_reduce_motion() {
        let mut transition = Transition {
            target: 0.0,
            duration: SPRING,
            curve: crate::theme::Curve::Spring,
            paint: |_: f32, _: &mut Renderer, _: At, _: &mut dyn FnMut(&mut Renderer)| {},
        };
        let mut state = TransitionState::default();
        <_ as Hooks<()>>::diff(&transition, &mut state);
        assert!(state.start.is_none());

        transition.target = 1.0;
        <_ as Hooks<()>>::diff(&transition, &mut state);
        let start = state.start.expect("a changed target starts motion");
        assert_eq!(transition.value(&state, start), 0.0);
        assert!(transition.value(&state, start + SPRING * 2 / 3) > 1.0);
        assert_eq!(transition.value(&state, start + SPRING), 1.0);
        <_ as Hooks<()>>::diff(&transition, &mut state);
        assert_eq!(state.start, Some(start), "same target keeps its clock");

        transition.duration = Duration::ZERO;
        <_ as Hooks<()>>::diff(&transition, &mut state);
        assert!(state.start.is_none());
    }

    #[test]
    fn a_popup_opens_eased_out_over_its_duration() {
        let start = Instant::now();
        let style = ThemeMotion::default();
        assert_eq!(shown(style, false, start, start), 0.0);
        let half = shown(style, false, start, start + DURATION / 2);
        assert!(half > 0.5, "{half}");
        assert_eq!(shown(style, false, start, start + DURATION), 1.0);
        assert_eq!(shown(style, false, start, start + DURATION * 3), 1.0);
    }

    #[test]
    fn a_popup_opened_again_as_it_closes_grows_on_from_where_it_was() {
        let closing = Instant::now();
        let now = closing + DURATION / 4;
        let style = ThemeMotion::default();
        let open = 1.0 - shown(style, true, closing, now);
        let again = reopened(style, closing, now);
        assert!((shown(style, false, again, now) - open).abs() < 1e-3);
        // Closed all the way, it opens from the start.
        let gone = closing + DURATION;
        assert!(shown(style, false, reopened(style, closing, gone), gone) < 1e-3);
    }
}
