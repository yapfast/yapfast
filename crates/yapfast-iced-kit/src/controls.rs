//! The controls every screen shares, styled from the theme: the button of
//! dialogs and forms, the single-line field, the style of a button that
//! lights only under the pointer (icon buttons, menu and list rows), a
//! menu's row and panel, the layer that takes a click outside an overlay,
//! and the tooltip. A screen builds with these instead of styling its own.

use crate::widgets::motion::Feedback;
use iced::{
    Alignment, Border, Color, Element, Length, Shadow, Vector,
    widget::{Id, Space, button, column, container, mouse_area, opaque, row, text, text_input},
};

use crate::{
    fonts::{BOLD, MEDIUM},
    icons::Icon,
    style::{fill, rounded},
    theme::Theme,
};

/// How dark the window goes under a dialog.
pub const DIM: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.6,
};

/// A menu row's height and its icon's size.
pub const ITEM: f32 = 32.0;
pub const ITEM_ICON: u32 = 16;
/// The chevron at the end of a row that opens a submenu.
pub const SUBMENU_ARROW: u32 = 24;

/// What an [`action`] button is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The accent's, for the screen's main action.
    Primary,
    /// The neutral face.
    Plain,
    /// No face until the pointer is over it, in the secondary text colour.
    Ghost,
    /// Red, for an action that destroys.
    Danger,
    /// Green, as an app's success button.
    Success,
}

/// A transparent button whose background is painted by its feedback wrapper.
pub trait ButtonFeedback<'a, M> {
    fn feedback(self, theme: &Theme, paint: Feedback) -> Element<'a, M>;
}

impl<'a, M: Clone + 'a> ButtonFeedback<'a, M> for iced::widget::Button<'a, M> {
    fn feedback(self, theme: &Theme, paint: Feedback) -> Element<'a, M> {
        paint.wrap(self.style(|_, _| button::Style::default()), theme)
    }
}

/// A dialog's or form's button: 36 px tall, 15 px bold, its face and ink
/// by its [`Kind`], lit under the pointer; without a message it's
/// disabled. [`Action::wide`] stretches it across its column and
/// [`Action::ring`] rings it in the accent, as a focused one.
pub fn action<'a, M: Clone + 'a>(
    theme: &Theme,
    label: impl Into<std::borrow::Cow<'a, str>>,
    kind: Kind,
    message: Option<M>,
) -> Action<'a, M> {
    let enabled = message.is_some();
    let on_accent = theme.on_accent;
    let (disabled, rest, lit) = match kind {
        Kind::Primary => (
            Color {
                a: 0.3,
                ..theme.accent
            },
            theme.accent,
            theme.accent_hover,
        ),
        Kind::Plain => (
            theme.raised,
            theme.button_default,
            theme.button_default_hover,
        ),
        Kind::Ghost => (Color::TRANSPARENT, Color::TRANSPARENT, theme.wash(0.08)),
        Kind::Danger => (theme.raised, theme.danger, theme.danger_hover),
        Kind::Success => (
            Color {
                a: 0.3,
                ..theme.live
            },
            theme.live,
            crate::theme::mix(Color::WHITE, theme.live, 0.1),
        ),
    };
    let ink = match (kind, enabled) {
        (Kind::Primary | Kind::Success, false) => Color {
            a: 0.6,
            ..on_accent
        },
        (_, false) => theme.faint,
        (Kind::Primary | Kind::Success, true) => on_accent,
        (Kind::Danger, true) => theme.on_danger,
        (Kind::Ghost | Kind::Plain, true) => theme.text,
    };
    Action {
        label: label.into(),
        message,
        width: Length::Shrink,
        height: 36.0,
        faces: Faces {
            ground: if enabled { [rest, lit] } else { [disabled; 2] },
            ink: if kind == Kind::Ghost && enabled {
                [theme.secondary, ink]
            } else {
                [ink; 2]
            },
            ring: None,
        },
        accent: theme.token_colour("focus-ring", theme.accent),
        radius: theme.surface_radius("button", 6.0),
        border: theme.surface_border("button", 6.0, 0.0, Color::TRANSPARENT),
        // A ghost has no face, so no shadow either: a theme's hard button
        // shadow under its clear ground drew a dark pill behind its words.
        shadow: if kind == Kind::Ghost {
            Shadow::default()
        } else {
            theme.surface_shadow("button", Shadow::default())
        },
        motion: theme.motion(),
        small: false,
        icon: None,
        // As Slint's ActionButton: the window's own face, 14 or 15 px bold,
        // whatever the theme's labels are (Bubblegum's pixel caps read as
        // section titles, not buttons).
        label_font: BOLD,
        small_size: 14.0,
        large_size: 15.0,
        hover_cue: theme.has_hover_cue(),
        press_cue: theme.has_press_cue(),
    }
}

/// An [`action`] button being built.
pub struct Action<'a, M> {
    label: std::borrow::Cow<'a, str>,
    message: Option<M>,
    width: Length,
    height: f32,
    faces: Faces,
    accent: Color,
    radius: f32,
    border: Border,
    shadow: Shadow,
    motion: crate::theme::Motion,
    small: bool,
    /// An icon before its label, drawn in its ink.
    icon: Option<iced::advanced::image::Handle>,
    label_font: iced::Font,
    small_size: f32,
    large_size: f32,
    hover_cue: bool,
    press_cue: bool,
}

/// A button's ground and ink at rest and lit, and its ring.
#[derive(Clone, Copy)]
struct Faces {
    ground: [Color; 2],
    ink: [Color; 2],
    ring: Option<Color>,
}

impl<M: Clone> Action<'_, M> {
    /// As wide as its column, `height` tall.
    pub fn wide(mut self, height: f32) -> Self {
        self.width = Length::Fill;
        self.height = height;
        self
    }

    /// Ringed in the accent while `on`, as a focused button.
    pub fn ring(mut self, on: bool) -> Self {
        self.faces.ring = on.then_some(self.accent);
        self
    }

    /// An icon before the label (16 px small, else 18), drawn in its ink.
    pub fn icon(mut self, icon: iced::advanced::image::Handle) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The small one: 28 px tall, 14 px text, less room each side.
    pub fn small(mut self) -> Self {
        self.height = 28.0;
        self.small = true;
        self
    }

    /// `height` tall, in place of its kind's.
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// Uses another named surface's shape while keeping this action's
    /// colours and behavior, as buttons embedded in cards do.
    pub fn surface(mut self, theme: &Theme, surface: &str) -> Self {
        self.radius = theme.surface_radius(surface, 6.0);
        self.border = theme.surface_border(surface, 6.0, 0.0, Color::TRANSPARENT);
        self.shadow = theme.surface_shadow(surface, Shadow::default());
        self
    }
}

impl<'a, M: Clone + 'a> From<Action<'a, M>> for Element<'a, M> {
    fn from(action: Action<'a, M>) -> Self {
        let enabled = action.message.is_some();
        let faces = action.faces;
        let radius = action.radius;
        let base_border = action.border;
        let shadow = action.shadow;
        let motion = action.motion;
        let shown: Element<'a, M> = button(
            container({
                let label = text(action.label)
                    .size(if action.small {
                        action.small_size
                    } else {
                        action.large_size
                    })
                    .font(action.label_font);
                let side = if action.small { 16.0 } else { 18.0 };
                match action.icon {
                    Some(icon) => Element::from(
                        row![crate::widgets::Pic::square(icon, side), label]
                            .spacing(8)
                            .align_y(Alignment::Center),
                    ),
                    None => label.into(),
                }
            })
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .center_x(action.width),
        )
        .padding([0, if action.small { 10 } else { 16 }])
        .width(action.width)
        .height(action.height)
        .on_press_maybe(action.message)
        .style(move |_, status| {
            let lit = usize::from(lights(status));
            button::Style {
                background: (!enabled).then(|| faces.ground[lit].into()),
                text_color: faces.ink[lit],
                border: Border {
                    color: faces.ring.unwrap_or(base_border.color),
                    width: if faces.ring.is_some() {
                        2.0
                    } else {
                        base_border.width
                    },
                    radius: radius.into(),
                },
                shadow,
                ..Default::default()
            }
        })
        .into();
        if enabled {
            Feedback::new(faces.ground[0], faces.ground[1], radius).cued(
                shown,
                motion,
                action.accent,
                action.hover_cue,
                action.press_cue,
            )
        } else {
            shown
        }
    }
}

/// The style of a button with no face of its own, or `rest`, that shows
/// `lit` under the pointer: icon buttons, menu and list rows.
pub fn lit_style(
    rest: Option<Color>,
    lit: Color,
    radius: f32,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style + Copy {
    move |_, status| button::Style {
        background: if lights(status) {
            Some(lit.into())
        } else {
            rest.map(Into::into)
        },
        border: Border::default().rounded(radius),
        ..Default::default()
    }
}

/// The style of a card that's a button: `rest` in a 1 px `edge`, `lit`
/// in `edge_lit` under the pointer.
pub fn outlined_lit_style(
    rest: Color,
    lit: Color,
    edge: Color,
    edge_lit: Color,
    radius: f32,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        let lit_now = lights(status);
        button::Style {
            background: Some(if lit_now { lit } else { rest }.into()),
            border: crate::style::edge(if lit_now { edge_lit } else { edge }, radius),
            ..Default::default()
        }
    }
}

/// The style of a button that is only its text, in `rest`, brightening to
/// `lit` under the pointer: a link-like name, as a thread's channel in the
/// header.
pub fn ink_style(
    rest: Color,
    lit: Color,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style + Copy {
    move |_, status| button::Style {
        text_color: if lights(status) { lit } else { rest },
        ..Default::default()
    }
}

/// Whether a button shows lit: under the pointer, or pressed.
pub fn lights(status: button::Status) -> bool {
    matches!(status, button::Status::Hovered | button::Status::Pressed)
}

/// A single-line field: the sunken ground, ringed in the accent while it
/// has the keys ([`field_style`]). It takes no input until given
/// `on_input`, as a disabled field, and greys its text while not `enabled`.
pub fn field<'a, M: Clone + 'a>(
    theme: &Theme,
    id: impl Into<Id>,
    placeholder: &str,
    value: &str,
    secure: bool,
    enabled: bool,
) -> text_input::TextInput<'a, M> {
    text_input(placeholder, value)
        .id(id)
        .secure(secure)
        .size(16)
        .padding([9, 12])
        .style(field_style(theme, theme.sunken, enabled))
}

/// A single-line field's look on `ground`: ringed in the accent while it
/// has the keys, its text greyed while not `enabled`.
pub fn field_style(
    theme: &Theme,
    ground: Color,
    enabled: bool,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style + use<> {
    field_style_with_border(theme, ground, enabled, None)
}

pub(crate) fn field_style_with_border(
    theme: &Theme,
    ground: Color,
    enabled: bool,
    outline: Option<Color>,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style + use<> {
    let (ink, hint, faint, accent, selection) = (
        theme.text,
        theme.token_colour("placeholder", theme.muted),
        theme.faint,
        theme.token_colour("focus-ring", theme.accent),
        theme.token_colour("selection", theme.selection),
    );
    let radius = theme.surface_radius("field", 6.0);
    let focus_ink = Color { a: 0.8, ..accent };
    let idle = theme.surface_border(
        "field",
        6.0,
        f32::from(outline.is_some()),
        outline.unwrap_or(focus_ink),
    );
    move |_, status| text_input::Style {
        background: ground.into(),
        border: if matches!(status, text_input::Status::Focused { .. }) {
            Border {
                color: focus_ink,
                width: 1.0,
                radius: radius.into(),
            }
        } else {
            idle
        },
        icon: ink,
        placeholder: if enabled { hint } else { faint },
        value: if enabled { ink } else { faint },
        selection,
    }
}

/// The window's tooltip: 32 px tall, 14 px bold on the theme's tooltip
/// ground, with any theme `tooltip` art/glass under it.
pub fn tip<'a, M: Clone + 'a>(theme: &Theme, label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    let tip = container(
        // As Slint's tip: 14 px bold in the window's face (a theme's body
        // face stands in for it), not the theme's labels.
        text(label)
            .size(14.0)
            .font(BOLD)
            .color(theme.token_colour("on-tooltip", theme.text)),
    )
    .padding([0, 10])
    .height(32)
    .align_y(Alignment::Center)
    .style(tip_style(theme));
    let tip = tip_wrap(theme, tip);
    themed_outline(
        tip,
        theme,
        "tooltip",
        Color::TRANSPARENT,
        1.0,
        theme.surface_radius("tooltip", 6.0),
    )
}

/// Wraps a tooltip's body with the active package's `tooltip` art, glass and
/// reserve padding, when declared.
pub fn tip_wrap<'a, M: 'a>(theme: &Theme, content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let mut content = content.into();
    let Some(surface) = theme.tooltip_surface() else {
        return content;
    };
    if let Some([top, right, bottom, left]) = surface.reserve {
        content = container(content)
            .padding(iced::Padding {
                top,
                right,
                bottom,
                left,
            })
            .into();
    }
    let background = theme.surface_paint("tooltip");
    let base = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(background),
            ..Default::default()
        });
    let mut layers = iced::widget::Stack::with_children([content]);
    if !surface.layers.is_empty() {
        layers = layers.push_under(Element::new(TooltipArtWidget {
            surface: surface.clone(),
        }));
    }
    if let Some(glass) = surface.glass.clone() {
        layers = layers.push_under(Element::new(TooltipGlassWidget { glass }));
    }
    layers.push_under(base).into()
}

/// A tooltip's ground, round corners and shadow, for one with more in it
/// than a label (a reaction's).
pub fn tip_style(theme: &Theme) -> impl Fn(&iced::Theme) -> container::Style + use<> {
    let decorated = theme.tooltip_surface().is_some();
    let ground = theme.surface_paint("tooltip");
    let mut border = theme.surface_border("tooltip", 6.0, 0.0, Color::TRANSPARENT);
    if theme.outline("tooltip").is_some() {
        border.width = 0.0;
    }
    let shadow = theme.surface_shadow(
        "tooltip",
        Shadow {
            color: Color {
                a: 0.5,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 3.0),
            blur_radius: 12.0,
        },
    );
    move |_| container::Style {
        background: (!decorated).then_some(ground),
        shadow,
        border,
        ..Default::default()
    }
}

/// A full-window layer under an overlay that takes a click outside it, so
/// nothing under it gets one: clear under the picker or the card, dimmed by
/// [`DIM`] under a dialog. A context menu's is [`outside_menu`].
pub fn outside<'a, M: Clone + 'a>(message: M, dim: bool) -> Element<'a, M> {
    if dim {
        return dimmed(message, DIM);
    }
    let layer = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill);
    opaque(mouse_area(layer).on_press(message))
}

/// [`outside`]'s clear layer under a context menu: a right click outside it
/// closes it too, and goes on to what's under it, which may open its own.
pub fn outside_menu<'a, M: Clone + 'a>(message: M) -> Element<'a, M> {
    let layer = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill);
    crate::widgets::RightThrough::new(mouse_area(layer).on_press(message.clone()), message).into()
}

/// The id of every dimmed layer, by which the tests tell what's under one.
pub const DIMMED: &str = "dimmed";

/// The window dimmed by `dim` under a dialog or a settings card, which a
/// click on sends `message`; nothing under it takes one.
pub fn dimmed<'a, M: Clone + 'a>(message: M, dim: Color) -> Element<'a, M> {
    // The dim fades in as the popup over it opens (`widgets::motion`).
    let layer = container(Space::new())
        .id(Id::new(DIMMED))
        .width(Length::Fill)
        .height(Length::Fill);
    opaque(mouse_area(crate::widgets::motion::dim(layer, dim)).on_press(message))
}

/// `content` with an edge round it `radius` round, drawn over it last: a
/// card whose parts paint their own grounds out to its edge keeps its
/// outline (iced's `clip` cuts to a square, not to the corners).
pub fn edged<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    edge: Color,
    radius: f32,
) -> Element<'a, M> {
    iced::widget::stack![
        content.into(),
        Outline {
            edge,
            radius,
            width: 1.0,
            dash: None,
        }
    ]
    .into()
}

/// Draws a package layout outline over a surface. With no declaration it
/// leaves the surface's normal solid container border alone.
pub fn themed_outline<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    theme: &Theme,
    place: &str,
    edge: Color,
    width: f32,
    radius: f32,
) -> Element<'a, M> {
    let content = content.into();
    let Some(outline) = theme.outline(place) else {
        return content;
    };
    let width = outline.width.unwrap_or(width).max(1.0);
    let edge = outline.colour.unwrap_or(edge);
    let dash = match outline.stroke {
        crate::theme::OutlineStroke::Solid => None,
        crate::theme::OutlineStroke::Dashed => Some((outline.dash.max(width), outline.gap, false)),
        crate::theme::OutlineStroke::Dotted => Some((width, outline.gap, true)),
    };
    iced::widget::stack![
        content,
        Outline {
            edge,
            radius,
            width,
            dash,
        }
    ]
    .into()
}

/// An edge alone, over what it's stacked on: it takes no event and shows
/// to an operation as nothing, as it hides nothing.
struct Outline {
    edge: Color,
    radius: f32,
    width: f32,
    dash: Option<(f32, f32, bool)>,
}

impl<M> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for Outline {
    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        _renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _cursor: iced::advanced::mouse::Cursor,
        _viewport: &iced::Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let bounds = layout.bounds();
        if let Some((dash, gap, dotted)) = self.dash {
            let width = self.width;
            let inset = width / 2.0;
            outline_dashes(
                renderer,
                iced::Point::new(bounds.x + inset, bounds.y),
                (bounds.width - width).max(0.0),
                width,
                dash,
                gap,
                true,
                dotted,
                self.edge,
            );
            outline_dashes(
                renderer,
                iced::Point::new(bounds.x + inset, bounds.y + bounds.height - width),
                (bounds.width - width).max(0.0),
                width,
                dash,
                gap,
                true,
                dotted,
                self.edge,
            );
            outline_dashes(
                renderer,
                iced::Point::new(bounds.x, bounds.y + inset),
                (bounds.height - width).max(0.0),
                width,
                dash,
                gap,
                false,
                dotted,
                self.edge,
            );
            outline_dashes(
                renderer,
                iced::Point::new(bounds.x + bounds.width - width, bounds.y + inset),
                (bounds.height - width).max(0.0),
                width,
                dash,
                gap,
                false,
                dotted,
                self.edge,
            );
            return;
        }
        renderer.fill_quad(
            iced::advanced::renderer::Quad {
                bounds,
                border: Border {
                    color: self.edge,
                    width: self.width,
                    radius: self.radius.into(),
                },
                ..Default::default()
            },
            Color::TRANSPARENT,
        );
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "each part it draws is its own input"
)]
fn outline_dashes(
    renderer: &mut iced::Renderer,
    start: iced::Point,
    length: f32,
    width: f32,
    dash: f32,
    gap: f32,
    horizontal: bool,
    dotted: bool,
    colour: Color,
) {
    use iced::advanced::Renderer as _;
    let mut at = 0.0;
    while at < length {
        let run = dash.min(length - at);
        let origin = if horizontal {
            iced::Point::new(start.x + at, start.y)
        } else {
            iced::Point::new(start.x, start.y + at)
        };
        let size = if horizontal {
            iced::Size::new(run, width)
        } else {
            iced::Size::new(width, run)
        };
        renderer.fill_quad(
            iced::advanced::renderer::Quad {
                bounds: iced::Rectangle::new(origin, size),
                border: Border {
                    radius: if dotted { width / 2.0 } else { 0.0 }.into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            colour,
        );
        at += dash + gap.max(0.0);
    }
}

impl<'a, M: Clone + 'a> From<Outline> for Element<'a, M> {
    fn from(outline: Outline) -> Self {
        Element::new(outline)
    }
}

/// A menu's panel: the menu's ground in its outline, round corners, the
/// raised shadow.
pub fn menu_panel(theme: &Theme) -> impl Fn(&iced::Theme) -> container::Style + use<> {
    menu_panel_over(theme, false)
}

/// A menu panel whose ground can be left clear for the theme's art/glass
/// surface renderer. The ordinary form also keeps a package's own `menu`
/// paint, from the theme's metrics.
pub fn menu_panel_over(
    theme: &Theme,
    transparent: bool,
) -> impl Fn(&iced::Theme) -> container::Style + use<> {
    let ground = theme.surface_paint("menu");
    let stock_edge = if theme.bonfire {
        crate::style::hex(0x35353a)
    } else {
        theme.menu_line
    };
    let edge = theme.token_colour("menu-line", stock_edge);
    let mut border = theme.surface_border("menu", 8.0, 1.0, edge);
    if theme.outline("menu").is_some() {
        border.width = 0.0;
    }
    let shadow = theme.surface_shadow("menu", crate::style::raised_shadow());
    move |_| container::Style {
        background: (!transparent).then_some(ground),
        border,
        shadow,
        ..Default::default()
    }
}

/// A box of one colour: a line between parts of the window, a bar, a dot.
pub fn bar<'a, M: Clone + 'a>(
    color: Color,
    width: impl Into<Length>,
    height: impl Into<Length>,
) -> container::Container<'a, M> {
    container(Space::new())
        .width(width)
        .height(height)
        .style(move |_| fill(color))
}

/// The line between a menu's groups of rows.
pub fn separator<'a, M: Clone + 'a>(theme: &Theme) -> Element<'a, M> {
    container(bar(theme.line, Length::Fill, 1))
        .padding([4, 0])
        .into()
}

/// The line between a context menu's groups of rows as Discord draws it:
/// 17 px, its line 8 px down.
pub fn menu_separator<'a, M: Clone + 'a>(theme: &Theme) -> Element<'a, M> {
    let line = if theme.bonfire {
        crate::style::hex(0x35353a)
    } else {
        theme.line
    };
    container(bar(line, Length::Fill, 1))
        .padding(iced::Padding::ZERO.top(8).bottom(8))
        .into()
}

/// A row of a menu or of a list of choices, as [`App::menu_item`] draws it.
#[derive(Clone)]
pub struct Item<'a> {
    pub label: std::borrow::Cow<'a, str>,
    pub icon: Option<Icon>,
    /// A destructive choice, drawn in the danger colours.
    pub danger: bool,
    /// Room kept for an icon when it has none, so rows line up; a place's
    /// menu keeps none.
    pub slot: bool,
    /// Shown greyed, not to be chosen.
    pub disabled: bool,
    /// A second line under it, in the muted ink: what a device row has
    /// chosen, what a choice does.
    pub subtitle: Option<std::borrow::Cow<'a, str>>,
    pub check: Check,
}

/// What marks a row as chosen: nothing, a tick in the accent in its icon's
/// place with its label bold (the device in use), or a checkbox at its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    #[default]
    None,
    Current,
    Box(bool),
    /// One of a group of choices, shown at the end of the row.
    Radio(bool),
    /// It opens a submenu: a chevron at its end.
    Submenu,
    /// It folds rows open under itself, in the same menu: a chevron that
    /// points down while they're shut and up while they show.
    Fold(bool),
    /// Its submenu folds down under it, inside the menu: the chevron at its
    /// end turned this many hundredths of the way from right to down.
    Folds(u8),
}

/// Which light a menu row shows: under the pointer, or only while the menu
/// says (a context menu, whose light the arrow keys move too).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Light {
    Pointer,
    Lit(bool),
}

impl crate::look::Look<'_> {
    /// An empty screen's words, under its icon on a disc, and maybe a
    /// button.
    pub fn empty_screen<'a, M: Clone + 'a>(
        self,
        icon: Icon,
        heading: &'a str,
        words: &'a str,
        offer: Option<(&'a str, M)>,
    ) -> Element<'a, M> {
        let theme = self.theme;
        let raised = theme.raised;
        let mut page = column![
            container(self.glyph(icon, 36, theme.secondary))
                .center(80)
                .style(move |_| rounded(raised, 40)),
            text(heading).size(22).font(BOLD).color(theme.text),
            text(words)
                .size(14)
                .color(theme.secondary)
                .align_x(Alignment::Center),
        ]
        .spacing(10)
        .align_x(Alignment::Center);
        if let Some((label, message)) = offer {
            page = page.push(action(theme, label, Kind::Primary, Some(message)));
        }
        container(page).padding(32).center(Length::Fill).into()
    }

    /// A menu row: 32 px, its icon in a 16 px slot (kept empty without
    /// one, so rows line up), 14 px medium text; the overlay's wash when
    /// lit, or the danger colour with white ink for a destructive row.
    pub fn menu_item<'a, M: Clone + 'a>(
        self,
        item: Item<'a>,
        light: Light,
        press: M,
    ) -> Element<'a, M> {
        self.menu_item_sized(item, light, press, ITEM)
    }

    /// A context menu's row as Discord draws them: 32 px, 34 with an arrow,
    /// 36 with an icon or a tick, 51 with a second line, the plain ones
    /// with 2 px of room under them, so rows with no icon stand 34 apart.
    pub fn context_item<'a, M: Clone + 'a>(
        self,
        item: Item<'a>,
        light: Light,
        press: M,
    ) -> Element<'a, M> {
        self.context_item_keyed(item, None, light, press)
    }

    /// A context menu's row with the key that chooses it at its end, in the
    /// muted ink, as Slack's message menu shows them.
    pub fn context_item_keyed<'a, M: Clone + 'a>(
        self,
        item: Item<'a>,
        keys: Option<std::borrow::Cow<'a, str>>,
        light: Light,
        press: M,
    ) -> Element<'a, M> {
        let iconic = item.icon.is_some() || matches!(item.check, Check::Current | Check::Box(_));
        let height = if item.subtitle.is_some() {
            51.0
        } else if iconic {
            36.0
        } else if matches!(
            item.check,
            Check::Submenu | Check::Fold(_) | Check::Folds(_)
        ) {
            34.0
        } else {
            ITEM
        };
        let row = self.menu_row(item, None, keys, light, press, height);
        if iconic {
            row
        } else {
            container(row).padding(iced::Padding::ZERO.bottom(2)).into()
        }
    }

    /// A menu row `height` tall (44 px with a subtitle, or `height` if that
    /// is taller), as the account's popover's 40 px rows.
    pub fn menu_item_sized<'a, M: Clone + 'a>(
        self,
        item: Item<'a>,
        light: Light,
        press: M,
        height: f32,
    ) -> Element<'a, M> {
        self.menu_row(item, None, None, light, press, height)
    }

    /// A row that opens its choices, with the one chosen now after its
    /// label in the muted ink, cut off where it's longer than its room:
    /// `Audio    All applications >`.
    pub fn menu_item_valued<'a, M: Clone + 'a>(
        self,
        item: Item<'a>,
        value: std::borrow::Cow<'a, str>,
        light: Light,
        press: M,
    ) -> Element<'a, M> {
        self.menu_row(item, Some(value), None, light, press, ITEM)
    }

    fn menu_row<'a, M: Clone + 'a>(
        self,
        item: Item<'a>,
        value: Option<std::borrow::Cow<'a, str>>,
        keys: Option<std::borrow::Cow<'a, str>>,
        light: Light,
        press: M,
        height: f32,
    ) -> Element<'a, M> {
        let theme = self.theme;
        let lit = light == Light::Lit(true);
        // Discord tints a destructive row under the pointer reddish and
        // leaves its text red.
        let ink = |_: bool| {
            if item.danger {
                theme.danger_text
            } else {
                theme.text
            }
        };
        let icon_ink = match (item.danger, lit) {
            (false, false) => theme.secondary,
            _ => ink(lit),
        };
        let slot = ITEM_ICON as f32;
        let current = item.check == Check::Current;
        let tall = item.subtitle.is_some();
        let mut face = row![].spacing(8).align_y(Alignment::Center);
        match item.icon {
            _ if current => {
                face = face.push(self.glyph(Icon::Check, ITEM_ICON, theme.accent_text()));
            }
            Some(icon) => face = face.push(self.glyph(icon, ITEM_ICON, icon_ink)),
            None if item.slot => face = face.push(Space::new().width(slot).height(slot)),
            None => {}
        }
        // As Slint's menu row: 14 px in the window's face (a theme's body
        // face stands in for it), not the theme's labels.
        let label = text(item.label)
            .size(14.0)
            .font(if current { BOLD } else { MEDIUM })
            .wrapping(text::Wrapping::None);
        let words: Element<'a, M> = match item.subtitle {
            Some(subtitle) => column![
                label,
                text(subtitle)
                    .size(theme.type_size("small", 12.0))
                    .font(theme.font("small", crate::fonts::REGULAR))
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None)
            ]
            .spacing(3)
            .into(),
            None => label.into(),
        };
        let mut face = match value {
            None => face.push(container(words).width(Length::Fill).clip(true)),
            // The label whole, and the value in what's left.
            Some(value) => face.push(words).push(
                container(
                    text(value)
                        .size(14.0)
                        .color(theme.muted)
                        .wrapping(text::Wrapping::None),
                )
                .align_right(Length::Fill)
                .clip(true),
            ),
        };
        if let Some(keys) = keys {
            face = face.push(
                text(keys)
                    .size(12.0)
                    .font(MEDIUM)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None),
            );
        }
        if let Check::Box(ticked) = item.check {
            face = face.push(self.checkbox(ticked, lit));
        }
        if let Check::Radio(selected) = item.check {
            let ink = if selected { theme.accent } else { theme.muted };
            let dot = container(Space::new().width(6).height(6)).style(move |_| container::Style {
                background: selected.then(|| ink.into()),
                border: Border::default().rounded(3),
                ..Default::default()
            });
            face = face.push(container(dot).center_x(16).center_y(16).style(move |_| {
                container::Style {
                    border: Border {
                        color: ink,
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }
            }));
        }
        if item.check == Check::Submenu {
            face = face.push(self.glyph(Icon::ChevronRight, SUBMENU_ARROW, theme.text));
        }
        if let Check::Fold(open) = item.check {
            let chevron = if open {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            };
            face = face.push(self.glyph(chevron, SUBMENU_ARROW, theme.text));
        }
        if let Check::Folds(turned) = item.check {
            let turned = f32::from(turned.min(100)) / 100.0 * 90.0;
            face = face.push(
                self.glyph(Icon::ChevronRight, SUBMENU_ARROW, theme.text)
                    .turn(turned),
            );
        }
        let height = if tall { height.max(44.0) } else { height };
        let face = container(face)
            .height(Length::Fill)
            .align_y(Alignment::Center);
        let light_fill = match (item.danger, theme.bonfire) {
            (true, true) => crate::style::hex(0x34282d),
            (true, false) => crate::style::faded(theme.danger, 0.1),
            (false, _) => theme.wash(0.06),
        };
        let inks = [ink(false), ink(true)];
        // A disabled row: the whole of it at .45.
        let inks = if item.disabled {
            inks.map(|ink| crate::style::faded(ink, 0.45))
        } else {
            inks
        };
        let row_button: Element<'a, M> = button(face)
            .padding([0, 8])
            .width(Length::Fill)
            .height(height)
            .on_press_maybe((!item.disabled).then_some(press))
            .style(move |_, status| {
                let on = match light {
                    Light::Pointer => lights(status),
                    Light::Lit(lit) => lit,
                } && !matches!(status, button::Status::Disabled);
                button::Style {
                    background: on.then(|| light_fill.into()),
                    text_color: inks[usize::from(on)],
                    border: Border::default().rounded(4),
                    ..Default::default()
                }
            })
            .into();
        if !item.disabled && (theme.has_hover_cue() || theme.has_press_cue()) {
            crate::widgets::motion::interactive_cued(
                row_button,
                crate::theme::Motion {
                    hover: crate::theme::Hover::None,
                    press: crate::theme::Press::None,
                    ..theme.motion()
                },
                theme.accent,
                4.0,
                theme.has_hover_cue(),
                theme.has_press_cue(),
            )
        } else {
            row_button
        }
    }

    /// A menu row's checkbox: 18 px, the accent's with a tick in it while
    /// ticked, else an outline in the muted ink, or the text's while its
    /// row is lit.
    pub fn checkbox<'a, M: Clone + 'a>(self, ticked: bool, lit: bool) -> Element<'a, M> {
        let theme = self.theme;
        let (accent, edge) = (theme.accent, if lit { theme.text } else { theme.muted });
        let tick: Element<'a, M> = if ticked {
            self.glyph(Icon::Check, 12, theme.on_accent).into()
        } else {
            Space::new().into()
        };
        container(tick)
            .center(18)
            .style(move |_| container::Style {
                background: ticked.then(|| accent.into()),
                border: Border {
                    color: if ticked { Color::TRANSPARENT } else { edge },
                    width: if ticked { 0.0 } else { 1.5 },
                    radius: 4.0.into(),
                },
                ..Default::default()
            })
            .into()
    }
}

/// An icon button: a square face lit under the pointer, its label in the
/// window's tooltip (none for an empty label), greyed and faint without a
/// message. Made by
/// [`Look::icon_button`](crate::look::Look::icon_button), 28 px across with
/// an 18 px glyph in the secondary ink until told otherwise.
#[must_use]
pub struct IconButton<'a, M> {
    look: crate::look::Look<'a>,
    face: Face<'a, M>,
    ink: Option<Color>,
    label: std::borrow::Cow<'a, str>,
    message: Option<M>,
    side: f32,
    glyph: u32,
    ground: Ground,
    hover_wash: Option<Color>,
    radius: f32,
    below: bool,
}

enum Face<'a, M> {
    Icon(Icon),
    /// A face of its own, which shows once.
    Own(Option<Element<'a, M>>),
}

#[derive(Clone, Copy)]
enum Ground {
    /// None at rest, the overlay's wash under the pointer.
    Clear,
    /// Its own ground, a tenth of the overlay lighter under the pointer.
    Filled(Color),
    /// Destructive: red on a red wash under the pointer, on a ground at
    /// rest or none.
    Danger(Option<Color>),
}

impl<'a> crate::look::Look<'a> {
    /// An icon button showing `icon`; see [`IconButton`].
    pub fn icon_button<M: Clone>(
        self,
        icon: Icon,
        label: impl Into<std::borrow::Cow<'a, str>>,
        message: impl Into<Option<M>>,
    ) -> IconButton<'a, M> {
        IconButton {
            look: self,
            face: Face::Icon(icon),
            ink: None,
            label: label.into(),
            message: message.into(),
            side: 28.0,
            glyph: 18,
            ground: Ground::Clear,
            hover_wash: None,
            radius: 6.0,
            below: false,
        }
    }

    /// An icon button showing `face` of its own, `side` across.
    pub fn face_button<M: Clone>(
        self,
        face: impl Into<Element<'a, M>>,
        side: f32,
        label: impl Into<std::borrow::Cow<'a, str>>,
        message: impl Into<Option<M>>,
    ) -> IconButton<'a, M> {
        IconButton {
            face: Face::Own(Some(face.into())),
            side,
            ..self.icon_button(Icon::X, label, message)
        }
    }
}

impl<'a, M: Clone + 'a> IconButton<'a, M> {
    /// `side` across, its glyph `glyph` square.
    pub fn size(mut self, side: f32, glyph: u32) -> Self {
        self.side = side;
        self.glyph = glyph;
        self
    }

    /// The glyph in `ink` rather than the secondary ink.
    pub fn ink(mut self, ink: Color) -> Self {
        self.ink = Some(ink);
        self
    }

    /// On a ground of its own, as `IconButton` with a `fill`.
    pub fn fill(mut self, fill: Color) -> Self {
        self.ground = Ground::Filled(fill);
        self
    }

    /// Destructive, as `IconButton` with `danger`, on `fill` or no ground.
    pub fn danger(mut self, fill: Option<Color>) -> Self {
        self.ground = Ground::Danger(fill);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// Its tip below it, as the header's (`tip-side: 2`), not above.
    pub fn below(mut self) -> Self {
        self.below = true;
        self
    }

    pub fn hover_wash(mut self, color: Color) -> Self {
        self.hover_wash = Some(color);
        self
    }
}

impl<'a, M: Clone + 'a> From<IconButton<'a, M>> for Element<'a, M> {
    fn from(icon_button: IconButton<'a, M>) -> Self {
        let IconButton {
            look,
            mut face,
            ink,
            label,
            message,
            side,
            glyph,
            ground,
            hover_wash,
            radius,
            below,
        } = icon_button;
        let theme = look.theme;
        let radius = theme.surface_radius("button", radius);
        let enabled = message.is_some();
        let rest_ink = ink.unwrap_or(if enabled || matches!(ground, Ground::Clear) {
            theme.secondary
        } else {
            theme.faint
        });
        // A face of its own shows once: a destructive button, whose lit
        // face is its glyph again in red, has none.
        let mut face_in = |ink: Color| match &mut face {
            Face::Icon(icon) => look.glyph(*icon, glyph, ink).boxed(side),
            Face::Own(own) => {
                container(own.take().expect("a face of its own shows once")).center(side)
            }
        };
        let pressed = |face, style| {
            button(face)
                .padding(0)
                .width(side)
                .height(side)
                .on_press_maybe(message.clone())
                .style(style)
        };
        let (rest, lit) = match ground {
            Ground::Clear => (
                Color::TRANSPARENT,
                hover_wash.unwrap_or_else(|| theme.wash(0.1)),
            ),
            Ground::Filled(fill) => (fill, crate::theme::mix(fill, theme.overlay, 0.9)),
            Ground::Danger(fill) => (
                fill.unwrap_or(Color::TRANSPARENT),
                Color {
                    a: 0.16,
                    ..theme.danger
                },
            ),
        };
        let shown: Element<'a, M> = if enabled {
            let clear = lit_style(None, Color::TRANSPARENT, radius);
            let base = pressed(face_in(rest_ink), clear);
            let face: Element<'a, M> = if matches!(ground, Ground::Danger(_)) {
                crate::widgets::Hover::new(base, pressed(face_in(theme.danger), clear)).into()
            } else {
                base.into()
            };
            Feedback::new(rest, lit, radius).cued(
                face,
                theme.motion(),
                theme.accent,
                theme.has_hover_cue(),
                theme.has_press_cue(),
            )
        } else {
            let disabled = pressed(face_in(rest_ink), lit_style(Some(rest), rest, radius));
            if matches!(ground, Ground::Danger(_)) {
                return disabled.into();
            }
            disabled.into()
        };
        if label.is_empty() {
            return shown;
        }
        let side = if below {
            iced::widget::tooltip::Position::Bottom
        } else {
            iced::widget::tooltip::Position::Top
        };
        crate::widgets::motion::hint(shown, tip(theme, label), side, theme.reduced_motion)
    }
}

/// `child` at `x`, `y` from its layer's corner, for the layers of a stack.
pub fn placed<'a, M: Clone + 'a>(
    child: impl Into<Element<'a, M>>,
    x: f32,
    y: f32,
) -> Element<'a, M> {
    container(child)
        .padding(iced::Padding {
            top: y,
            left: x,
            ..iced::Padding::ZERO
        })
        .into()
}

/// A count pill's metrics: its height, its text's size, and the room each
/// side of the text.
#[derive(Clone, Copy)]
pub struct Count {
    pub height: f32,
    pub size: f32,
    pub pad: f32,
}

/// The mention count on a tile: 16 px, 12 px bold, on a 3 px ring.
pub const RAIL_COUNT: Count = Count {
    height: 16.0,
    size: 12.0,
    pad: 4.0,
};
/// A channel's count of mentions: 18 px, 11 px bold.
pub const ROW_COUNT: Count = Count {
    height: 18.0,
    size: 11.0,
    pad: 5.0,
};
/// An inbox row's count of mentions: 16 px, 11 px bold.
pub const INBOX_COUNT: Count = Count {
    height: 16.0,
    size: 11.0,
    pad: 5.0,
};

/// A count as a badge shows it: nothing for none, and at most "99+".
pub fn count_badge(count: u64) -> String {
    match count {
        0 => String::new(),
        count if count > 99 => "99+".into(),
        count => count.to_string(),
    }
}

/// A count in a red pill, as the rail's mentions (on a ring of the rail's
/// colour) and a channel's show; at least as wide as it's tall.
pub fn count_pill<'a, M: Clone + 'a>(
    theme: &Theme,
    count: &str,
    look: Count,
    ring: Option<Color>,
) -> Element<'a, M> {
    count_pill_in(theme, count, look, ring, theme.danger, theme.on_danger)
}

/// [`count_pill`] on `ground` with `ink`, for the colour a kind of mention
/// asks of the theme.
pub fn count_pill_in<'a, M: Clone + 'a>(
    theme: &Theme,
    count: &str,
    look: Count,
    ring: Option<Color>,
    ground: Color,
    ink: Color,
) -> Element<'a, M> {
    let number = text(count.to_owned())
        .size(look.size)
        .font(theme.font("small", BOLD))
        .color(ink)
        .wrapping(text::Wrapping::None);
    let pill = container(number)
        .padding([0.0, look.pad])
        .height(look.height)
        .align_y(Alignment::Center)
        .align_x(Alignment::Center);
    let pill = if count.chars().count() < 2 {
        pill.width(look.height)
    } else {
        pill
    };
    let radius = theme.surface_radius("chip", look.height / 2.0);
    let pill = pill.style(move |_| rounded(ground, radius));
    match ring {
        Some(ring) => container(pill)
            .padding(3)
            .style(move |_| rounded(ring, radius + 3.0))
            .into(),
        None => pill.into(),
    }
}

/// Discord's red LIVE tag, 16 px tall: beside someone in a voice channel,
/// on a tile's name, in the dock. With `press` it's a button that watches
/// the stream, lit under the pointer.
pub fn live_pill<'a, M: Clone + 'a>(theme: &Theme, press: Option<M>) -> Element<'a, M> {
    live_pill_in(theme, false, press)
}

/// [`live_pill`], switching to the theme's accent colours when `themed` is
/// set by an allowed package's `content.activity: theme`.
pub fn live_pill_in<'a, M: Clone + 'a>(
    theme: &Theme,
    themed: bool,
    press: Option<M>,
) -> Element<'a, M> {
    let (rest, lit, ink) = if themed {
        (theme.accent, theme.accent_hover, theme.on_accent)
    } else {
        (theme.danger, theme.danger_hover, theme.on_danger)
    };
    let face = container(
        text(crate::words::say("LIVE"))
            .size(10)
            .font(theme.font("small", BOLD))
            .color(ink),
    )
    .padding([0, 5])
    .height(16)
    .align_y(Alignment::Center);
    let border = theme.surface_border("chip", 8.0, 0.0, Color::TRANSPARENT);
    let shadow = theme.surface_shadow("chip", Shadow::default());
    match press {
        Some(press) => button(face)
            .padding(0)
            .on_press(press)
            .style(move |_, status| button::Style {
                background: Some(if lights(status) { lit } else { rest }.into()),
                border,
                shadow,
                ..Default::default()
            })
            .into(),
        None => face
            .style(move |_| container::Style {
                background: Some(rest.into()),
                border,
                shadow,
                ..Default::default()
            })
            .into(),
    }
}

/// A heading over a group of a menu's choices, as the share menu's
/// "SCREENS": 12 px bold in the muted ink.
pub fn heading<'a, M: Clone + 'a>(theme: &Theme, label: &'a str, top: f32) -> Element<'a, M> {
    container(text(label).size(12.0).font(BOLD).color(theme.muted))
        .padding(iced::Padding {
            top,
            right: 0.0,
            bottom: 4.0,
            left: 8.0,
        })
        .into()
}

/// A volume slider: its label and the value as a percentage over a 4 px
/// track, the accent filling it up to a round handle in the text's colour.
/// Past 100% (a `maximum` over it) it marks 100% and snaps to it within
/// four points, as Discord's does. With [`Slider::marks`] it marks those
/// values instead, each labelled under the track, and stops only on them,
/// as Discord's sliders that stick to their markers.
pub struct Slider<'a, M> {
    label: std::borrow::Cow<'a, str>,
    value: u32,
    maximum: u32,
    on_change: Box<dyn Fn(u32) -> M + 'a>,
    on_release: Option<M>,
    step: u32,
    shown: Option<String>,
    mark: Option<u32>,
    marks: Vec<(u32, String)>,
    inline: bool,
}

/// A [`Slider`] for `value` out of `maximum`.
pub fn slider<'a, M: Clone + 'a>(
    label: impl Into<std::borrow::Cow<'a, str>>,
    value: u32,
    maximum: u32,
    on_change: impl Fn(u32) -> M + 'a,
) -> Slider<'a, M> {
    Slider {
        label: label.into(),
        value: value.min(maximum),
        maximum,
        on_change: Box::new(on_change),
        on_release: None,
        step: 5,
        shown: None,
        mark: (maximum > 100).then_some(100),
        marks: Vec::new(),
        inline: false,
    }
}

impl<'a, M: Clone + 'a> Slider<'a, M> {
    /// What's sent when the drag or the keys let go of it, when it's kept.
    pub fn on_release(mut self, message: M) -> Self {
        self.on_release = Some(message);
        self
    }

    /// How far a step goes; 5 unless set.
    pub fn step(mut self, step: u32) -> Self {
        self.step = step;
        self
    }

    /// The value as shown, in place of its percentage.
    pub fn shown(mut self, shown: String) -> Self {
        self.shown = Some(shown);
        self
    }

    /// Whether 100% is marked and snapped to; past 100% unless set.
    pub fn mark(mut self, mark: bool) -> Self {
        self.mark = mark.then_some(100);
        self
    }

    /// Mark and snap to this track position instead of 100.
    pub fn mark_at(mut self, position: u32) -> Self {
        self.mark = Some(position);
        self
    }

    /// The only values it stops on, each marked on the track and labelled
    /// under it; a drag goes to the nearest. 100% is no longer marked.
    pub fn marks(mut self, marks: Vec<(u32, String)>) -> Self {
        self.marks = marks;
        self.mark = None;
        self
    }

    /// Without its name over it, for a setting's row that names it: the
    /// track, then the value, on one line; with marks, the track over
    /// their labels, and the value is the row's to show.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    pub fn view(self, theme: &Theme) -> Element<'a, M> {
        let Slider {
            label,
            value,
            maximum,
            on_change,
            on_release,
            step,
            shown,
            mark,
            marks,
            inline,
        } = self;
        let shown = text(shown.unwrap_or_else(|| format!("{value}%")))
            .size(13)
            .font(MEDIUM)
            .color(theme.text);
        // The rail past the handle in the buttons' ground, which shows on
        // a card, a menu and a page alike; the field's doesn't on all.
        let (field, accent, knob) = (theme.button_default, theme.accent, theme.text);
        let stops: Vec<u32> = marks.iter().map(|(at, _)| *at).collect();
        let track = iced::widget::slider(0..=maximum, value, move |value| {
            let value = if let Some(&stop) = stops.iter().min_by_key(|stop| stop.abs_diff(value)) {
                stop
            } else if let Some(at) = mark
                && value.abs_diff(at) <= 4
            {
                at
            } else {
                value
            };
            on_change(value)
        })
        .step(step)
        .height(18)
        .style(move |_, _| iced::widget::slider::Style {
            rail: iced::widget::slider::Rail {
                backgrounds: (accent.into(), field.into()),
                width: 4.0,
                border: Border::default().rounded(2),
            },
            handle: iced::widget::slider::Handle {
                shape: iced::widget::slider::HandleShape::Circle { radius: 7.0 },
                background: knob.into(),
                border_width: 0.0,
                border_color: Color::TRANSPARENT,
            },
        });
        let track = match on_release {
            Some(message) => track.on_release(message),
            None => track,
        };
        // The handle travels the track less its own width; a mark sits
        // where the handle's middle does at its value.
        let across =
            move |width: f32, at: u32| 7.0 + (width - 14.0) * at as f32 / maximum.max(1) as f32;
        let ticks: Vec<u32> = if marks.is_empty() {
            mark.into_iter().collect()
        } else {
            marks.iter().map(|(at, _)| *at).collect()
        };
        let track: Element<'a, M> = if ticks.is_empty() {
            track.into()
        } else {
            let secondary = theme.secondary;
            iced::widget::stack![
                iced::widget::responsive(move |size| {
                    iced::widget::Stack::with_children(ticks.iter().map(|&at| {
                        container(bar(secondary, 2, 10))
                            .padding(iced::Padding {
                                left: (across(size.width, at) - 1.0).max(0.0),
                                top: 4.0,
                                ..iced::Padding::ZERO
                            })
                            .into()
                    }))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
                })
                .height(18),
                track,
            ]
            .width(Length::Fill)
            .into()
        };
        if inline && marks.is_empty() {
            return row![track, shown.width(64).align_x(Alignment::End)]
                .spacing(8)
                .align_y(Alignment::Center)
                .into();
        }
        let head = row![
            text(label)
                .size(13)
                .font(MEDIUM)
                .color(theme.secondary)
                .width(Length::Fill),
            shown,
        ];
        if marks.is_empty() {
            return column![head, track].spacing(6).into();
        }
        // Each mark's label centred under it, in a box wide enough for
        // "24px" at 12 px.
        const LABEL: f32 = 40.0;
        let muted = theme.muted;
        let labels = iced::widget::responsive(move |size| {
            iced::widget::Stack::with_children(marks.iter().map(|(at, label)| {
                let left = (across(size.width, *at) - LABEL / 2.0)
                    .clamp(0.0, (size.width - LABEL).max(0.0));
                container(
                    text(label.clone())
                        .size(12)
                        .color(muted)
                        .width(LABEL)
                        .align_x(Alignment::Center),
                )
                .padding(iced::Padding {
                    left,
                    ..iced::Padding::ZERO
                })
                .into()
            }))
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        })
        .height(16);
        if inline {
            return column![track, labels].spacing(6).width(Length::Fill).into();
        }
        column![head, track, labels]
            .spacing(6)
            .width(Length::Fill)
            .into()
    }
}

/// A round control of the call's: 52 px across on `fill`, its glyph 22 px
/// in `ink`, lifted under the pointer; its label in a tooltip over it.
pub fn round_button<'a, M: Clone + 'a>(
    face: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
    fill: Color,
    theme: &Theme,
    message: Option<M>,
) -> Element<'a, M> {
    let lit = crate::theme::mix(fill, theme.overlay, 0.9);
    let enabled = message.is_some();
    let radius = theme.surface_radius("button", ROUND / 2.0);
    let border = theme.surface_border("button", ROUND / 2.0, 0.0, Color::TRANSPARENT);
    let shadow = theme.surface_shadow("button", Shadow::default());
    let face = button(container(face).center(ROUND))
        .padding(0)
        .width(ROUND)
        .height(ROUND)
        .on_press_maybe(message)
        .style(move |_, _| button::Style {
            background: (!enabled).then(|| fill.into()),
            border: Border {
                radius: radius.into(),
                ..border
            },
            shadow,
            ..Default::default()
        });
    let face = if enabled {
        Feedback::new(fill, lit, radius).wrap(face, theme)
    } else {
        face.into()
    };
    crate::widgets::motion::hint(
        face,
        tip(theme, label),
        iced::widget::tooltip::Position::Top,
        theme.reduced_motion,
    )
}

/// A call control's side and its glyph's.
pub const ROUND: f32 = 52.0;
pub const ROUND_GLYPH: u32 = 22;

/// A button with its label under it, as the one that answers a call: a 64
/// by 48 pill of `fill`, darker under the pointer, its icon in white.
pub fn call_button<'a, M: Clone + 'a>(
    face: crate::widgets::Pic,
    label: &'a str,
    fill: Color,
    theme: &Theme,
    message: Option<M>,
) -> Element<'a, M> {
    let lit = crate::theme::mix(fill, Color::BLACK, 0.85);
    let opacity = if message.is_some() { 1.0 } else { 0.5 };
    let radius = theme.surface_radius("button", 24.0);
    let border = theme.surface_border("button", 24.0, 0.0, Color::TRANSPARENT);
    let shadow = theme.surface_shadow("button", Shadow::default());
    let pill = button(face.boxed(Length::Fill))
        .padding(0)
        .width(64)
        .height(48)
        .on_press_maybe(message)
        .style(move |_, status| button::Style {
            background: Some(
                crate::style::faded(if lights(status) { lit } else { fill }, opacity).into(),
            ),
            border: Border {
                radius: radius.into(),
                ..border
            },
            shadow,
            ..Default::default()
        });
    column![
        pill,
        text(label)
            .size(13)
            .color(crate::style::faded(theme.secondary, opacity))
    ]
    .spacing(6)
    .align_x(Alignment::Center)
    .into()
}

/// One of the dock's wide buttons: 32 px tall, its icon in the middle, on
/// the raised ground, the live colour's wash while what it starts is on;
/// its label in a tooltip.
pub fn dock_button<'a, M: Clone + 'a>(
    face: crate::widgets::Pic,
    label: impl text::IntoFragment<'a>,
    on: bool,
    theme: &Theme,
    message: Option<M>,
) -> Element<'a, M> {
    let (rest, lit) = if on {
        (
            crate::style::faded(theme.live, 0.22),
            crate::style::faded(theme.live, 0.32),
        )
    } else {
        (theme.raised, theme.hover)
    };
    let enabled = message.is_some();
    let radius = theme.surface_radius("button", 8.0);
    let border = theme.surface_border("button", 8.0, 0.0, Color::TRANSPARENT);
    let shadow = theme.surface_shadow("button", Shadow::default());
    let face = button(face.boxed(Length::Fill))
        .padding(0)
        .width(Length::Fill)
        .height(32)
        .on_press_maybe(message)
        .style(move |_, _| button::Style {
            background: (!enabled).then(|| rest.into()),
            border: Border {
                radius: radius.into(),
                ..border
            },
            shadow,
            ..Default::default()
        });
    let face = if enabled {
        Feedback::new(rest, lit, radius).wrap(face, theme)
    } else {
        face.into()
    };
    crate::widgets::motion::hint(
        face,
        tip(theme, label),
        iced::widget::tooltip::Position::Top,
        theme.reduced_motion,
    )
}

/// How tall a line of [`choices`] is.
const CHOICE_LINE: f32 = 30.0;
/// The gap between [`choices`]' options, and between its lines.
const CHOICE_GAP: f32 = 3.0;
/// The sunken frame's padding round [`choices`]' lines.
const CHOICE_PAD: f32 = 3.0;
/// The room at each side of an option's words, inside its share.
const CHOICE_INSET: u16 = 4;
/// The size of [`choices`]' words.
const CHOICE_SIZE: f32 = 14.0;

/// A row of choices, one chosen: on the sunken ground, the chosen one
/// raised in the active colour and bold. Options whose words don't all fit
/// wrap onto even lines ([`choice_lines`]).
pub fn choices<'a, M: Clone + 'a>(
    theme: &Theme,
    options: &[&'a str],
    current: usize,
    on_choose: impl Fn(usize) -> M,
) -> Element<'a, M> {
    choices_within(theme, options, current, 360.0, on_choose)
}

/// [`choices`] at most `widest` across, for a row of many. The lines are
/// made for the width the row gets, which a narrow window may make less
/// than `widest`.
pub fn choices_within<'a, M: Clone + 'a>(
    theme: &Theme,
    options: &[&'a str],
    current: usize,
    widest: f32,
    on_choose: impl Fn(usize) -> M,
) -> Element<'a, M> {
    let inks = ChoiceInks {
        active: theme.active,
        hover: theme.hover,
        text: theme.text,
        secondary: theme.secondary,
        sunken: theme.sunken,
    };
    let options = options.to_vec();
    let presses: Vec<M> = (0..options.len()).map(on_choose).collect();
    // Capped as the row was, so a parent that centres or right-aligns it
    // places it as before.
    container(
        iced::widget::responsive(move |size| {
            choice_rows(inks, &options, current, size.width.min(widest), &presses)
        })
        .height(Length::Shrink),
    )
    .max_width(widest)
    .into()
}

/// The colours [`choices`] are drawn in.
#[derive(Clone, Copy)]
struct ChoiceInks {
    active: Color,
    hover: Color,
    text: Color,
    secondary: Color,
    sunken: Color,
}

/// [`choices`]' options on lines that fit `width`, in their sunken frame.
fn choice_rows<'a, M: Clone + 'a>(
    inks: ChoiceInks,
    options: &[&'a str],
    current: usize,
    width: f32,
    presses: &[M],
) -> Element<'a, M> {
    let shared = choice_lines(options, width);
    let more = shared.len().saturating_sub(1) as f32;
    let mut lines = column![].spacing(CHOICE_GAP).padding(CHOICE_PAD);
    for line in shared {
        let mut row = row![].spacing(CHOICE_GAP).height(CHOICE_LINE);
        for index in line {
            row = row.push(choice(
                inks,
                options[index],
                index == current,
                presses[index].clone(),
            ));
        }
        lines = lines.push(row);
    }
    let sunken = inks.sunken;
    container(lines)
        .height(2.0 * CHOICE_PAD + CHOICE_LINE + (CHOICE_LINE + CHOICE_GAP) * more)
        .max_width(width)
        .style(move |_| rounded(sunken, 8))
        .into()
}

/// One of [`choices`]' options, its share of its line as long as its words.
fn choice<'a, M: Clone + 'a>(
    inks: ChoiceInks,
    option: &'a str,
    chosen: bool,
    press: M,
) -> Element<'a, M> {
    let (active, hover) = (inks.active, inks.hover);
    let (ink, lit_ink) = if chosen {
        (inks.text, inks.text)
    } else {
        (inks.secondary, inks.text)
    };
    button(
        container(
            text(option)
                .size(CHOICE_SIZE)
                .font(if chosen { BOLD } else { MEDIUM })
                .wrapping(text::Wrapping::None),
        )
        .center_x(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .padding([0, CHOICE_INSET])
    .width(Length::FillPortion(choice_portion(option)))
    .height(Length::Fill)
    .on_press(press)
    .style(move |_, status| {
        let lit = lights(status);
        button::Style {
            background: if chosen {
                Some(active.into())
            } else {
                lit.then(|| hover.into())
            },
            text_color: if lit { lit_ink } else { ink },
            border: Border::default().rounded(6),
            ..Default::default()
        }
    })
    .into()
}

/// An option's share of its line, by its words' length.
fn choice_portion(option: &str) -> u16 {
    option.len() as u16 + 6
}

/// How wide an option's words are, bold as when it's chosen. Each is
/// measured once, as the rows are built on every view, and measured again
/// once the font system's version moves (a fallback face loaded).
pub fn choice_words(option: &str) -> f32 {
    use iced::advanced::graphics::text::{Version, font_system};
    use std::{cell::RefCell, collections::HashMap};
    thread_local! {
        static MEASURED: RefCell<(Version, HashMap<Box<str>, f32>)> = RefCell::default();
    }
    let version = font_system().read().expect("font system").version();
    MEASURED.with_borrow_mut(|(measured, widths)| {
        if *measured != version {
            widths.clear();
            *measured = version;
        }
        if let Some(&width) = widths.get(option) {
            return width;
        }
        let width = measure_choice(option);
        widths.insert(option.into(), width);
        width
    })
}

fn measure_choice(option: &str) -> f32 {
    use iced::advanced::{
        graphics::text::Paragraph,
        text::{self, LineHeight, Paragraph as _, Shaping, Wrapping},
    };
    Paragraph::with_text(text::Text {
        content: option,
        bounds: iced::Size::INFINITE,
        size: CHOICE_SIZE.into(),
        line_height: LineHeight::default(),
        font: BOLD,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    })
    .min_width()
}

/// [`choices`]' options as lines that each fit `widest`: one line when
/// they all do, as they're shared out; otherwise as few as hold every
/// option's words whole, each option given its share of its line as on one
/// line, with the options kept in order and the lines as even as they can
/// be (the first lines take one more where they don't share evenly).
pub fn choice_lines(options: &[&str], widest: f32) -> Vec<Vec<usize>> {
    // Inside the frame's padding, each option's words, then the gap. Its
    // inset at each side may take the words' last pixels, as it always
    // could; past that the row wraps.
    let room = widest - 2.0 * CHOICE_PAD;
    let words: Vec<f32> = options.iter().map(|option| choice_words(option)).collect();
    // A line fits when each option's share of it (by its words' length, as
    // `FillPortion` gives) holds its words.
    let fits = |line: &[usize]| {
        let portions: f32 = line
            .iter()
            .map(|&index| f32::from(choice_portion(options[index])))
            .sum();
        let free = room - CHOICE_GAP * line.len().saturating_sub(1) as f32;
        line.iter().all(|&index| {
            free * f32::from(choice_portion(options[index])) / portions >= words[index]
        })
    };
    let all: Vec<usize> = (0..options.len()).collect();
    if fits(&all) {
        return vec![all];
    }
    for count in 2..=options.len() {
        let (each, over) = (options.len() / count, options.len() % count);
        let mut lines = Vec::with_capacity(count);
        let mut from = 0;
        for line in 0..count {
            let take = each + usize::from(line < over);
            lines.push(all[from..from + take].to_vec());
            from += take;
        }
        if lines.iter().all(|line| fits(line)) {
            return lines;
        }
    }
    all.into_iter().map(|index| vec![index]).collect()
}

/// A tab with a bar under it while chosen (the full profile's, the voice
/// details'): its words `height` tall over a 2 px bar, `ink` while chosen
/// or under the pointer, `rest` otherwise, bold while chosen and in
/// `rest_font` otherwise.
pub struct Tab<'a> {
    pub label: &'a str,
    pub chosen: bool,
    pub ink: Color,
    pub rest: Color,
    pub bar: Color,
    pub height: f32,
    pub rest_font: iced::Font,
    pub reduced_motion: bool,
}

pub fn tab<'a, M: Clone + 'a>(tab: Tab<'a>, press: M) -> Element<'a, M> {
    let Tab {
        label,
        chosen,
        ink,
        rest,
        bar,
        height,
        rest_font,
        reduced_motion,
    } = tab;
    let words = text(label)
        .size(14)
        .font(if chosen { BOLD } else { rest_font })
        .wrapping(text::Wrapping::None);
    button(
        column![
            container(words).height(height).align_y(Alignment::Center),
            if bar.a == 0.0 {
                Space::new().width(Length::Fill).height(2).into()
            } else {
                tab_underline(chosen, bar, reduced_motion)
            },
        ]
        .width(Length::Shrink),
    )
    .padding(0)
    .on_press(press)
    .style(move |_, status| button::Style {
        text_color: if chosen || lights(status) { ink } else { rest },
        ..Default::default()
    })
    .into()
}

pub(crate) fn tab_underline<'a, M: 'a>(
    chosen: bool,
    bar: Color,
    reduced_motion: bool,
) -> Element<'a, M> {
    use crate::widgets::motion;
    motion::transition(
        Space::new().width(Length::Fill).height(2),
        f32::from(chosen),
        motion::duration(!reduced_motion, motion::SPRING),
        crate::theme::Curve::Spring,
        move |shown, renderer, at, _| {
            let width = at.bounds.width * shown.clamp(0.0, 1.08);
            if width > 0.0 {
                motion::rounded_quad(
                    renderer,
                    iced::Rectangle {
                        x: at.bounds.center_x() - width / 2.0,
                        width,
                        ..at.bounds
                    },
                    1.0,
                    bar,
                    shown.min(1.0),
                );
            }
        },
    )
}

struct TooltipArtWidget {
    surface: std::sync::Arc<crate::theme::TooltipSurface>,
}

/// A tooltip's art clock: time it has been shown while its art moves.
#[derive(Default)]
struct TooltipClock {
    elapsed: std::time::Duration,
    last: Option<std::time::Instant>,
}

impl<M> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for TooltipArtWidget {
    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(Length::Fill, Length::Fill)
    }

    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<TooltipClock>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(TooltipClock::default())
    }

    fn layout(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        _renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        _layout: iced::advanced::Layout<'_>,
        _cursor: iced::mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, M>,
        _viewport: &iced::Rectangle,
    ) {
        let clock = tree.state.downcast_mut::<TooltipClock>();
        match event {
            iced::Event::Window(iced::window::Event::Unfocused) => clock.last = None,
            iced::Event::Window(iced::window::Event::RedrawRequested(now))
                if self.surface.layers.iter().any(|layer| layer.moves) =>
            {
                if let Some(last) = clock.last {
                    clock.elapsed += now.saturating_duration_since(last);
                }
                clock.last = Some(*now);
                // The art's own pace: its frames' rate, else smooth drift
                // at 30 a second, as small as a tooltip is.
                let every = self
                    .surface
                    .layers
                    .iter()
                    .filter(|layer| layer.moves)
                    .map(|layer| {
                        if layer.frames.len() > 1 && layer.drift == (0.0, 0.0) {
                            (layer.period_ms / layer.frames.len() as f32).max(16.0)
                        } else {
                            33.0
                        }
                    })
                    .fold(f32::MAX, f32::min);
                shell.request_redraw_at(
                    *now + std::time::Duration::from_millis(every.round() as u64),
                );
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _cursor: iced::mouse::Cursor,
        _viewport: &iced::Rectangle,
    ) {
        use crate::theme::TooltipFit;
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let seconds = tree
            .state
            .downcast_ref::<TooltipClock>()
            .elapsed
            .as_secs_f32();
        renderer.with_layer(bounds, |renderer| {
            for layer in &self.surface.layers {
                let Some((natural_w, natural_h)) = (layer.width > 0 && layer.height > 0)
                    .then_some((layer.width as f32, layer.height as f32))
                else {
                    continue;
                };
                let drawn_size = if let Some((w, h)) = layer.size {
                    iced::Size::new(w * layer.scale, h * layer.scale)
                } else {
                    match layer.fit {
                        TooltipFit::Stretch => bounds.size(),
                        TooltipFit::Cover => {
                            let scale = (bounds.width / natural_w).max(bounds.height / natural_h)
                                * layer.scale;
                            iced::Size::new(natural_w * scale, natural_h * scale)
                        }
                        TooltipFit::Contain => {
                            let scale = (bounds.width / natural_w).min(bounds.height / natural_h)
                                * layer.scale;
                            iced::Size::new(natural_w * scale, natural_h * scale)
                        }
                        TooltipFit::Tile => {
                            iced::Size::new(natural_w * layer.scale, natural_h * layer.scale)
                        }
                    }
                };
                if drawn_size.width <= 0.0 || drawn_size.height <= 0.0 {
                    continue;
                }
                let (handle, drift) = if layer.moves {
                    let handle = if layer.frames.len() > 1 {
                        let period = layer.period_ms.max(1.0);
                        let index = ((seconds * 1000.0 / period * layer.frames.len() as f32).floor()
                            as usize)
                            % layer.frames.len();
                        &layer.frames[index]
                    } else {
                        &layer.handle
                    };
                    (
                        handle,
                        Vector::new(layer.drift.0 * seconds, layer.drift.1 * seconds),
                    )
                } else {
                    (&layer.handle, Vector::new(0.0, 0.0))
                };
                if layer.fit == TooltipFit::Tile {
                    // As the surfaces' tiler: drift wraps within a tile, and
                    // no more than 128 tiles a side, however small.
                    let start = iced::Point::new(
                        bounds.x - (bounds.x - drift.x).rem_euclid(drawn_size.width),
                        bounds.y - (bounds.y - drift.y).rem_euclid(drawn_size.height),
                    );
                    let across = ((bounds.width / drawn_size.width).ceil() as usize + 2).min(128);
                    let down = ((bounds.height / drawn_size.height).ceil() as usize + 2).min(128);
                    for y in 0..down {
                        for x in 0..across {
                            crate::widgets::draw_picture(
                                renderer,
                                handle,
                                iced::Rectangle::new(
                                    start
                                        + Vector::new(
                                            x as f32 * drawn_size.width,
                                            y as f32 * drawn_size.height,
                                        ),
                                    drawn_size,
                                ),
                                [0.0; 4],
                                layer.opacity,
                            );
                        }
                    }
                } else {
                    let pos = iced::Point::new(
                        bounds.x + (bounds.width - drawn_size.width) * layer.position.0,
                        bounds.y + (bounds.height - drawn_size.height) * layer.position.1,
                    ) + drift;
                    crate::widgets::draw_picture(
                        renderer,
                        handle,
                        iced::Rectangle::new(pos, drawn_size),
                        [0.0; 4],
                        layer.opacity,
                    );
                }
            }
        });
    }
}

struct TooltipGlassWidget {
    glass: crate::theme::TooltipGlass,
}

impl<M> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for TooltipGlassWidget {
    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut iced::advanced::widget::Tree,
        _renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _cursor: iced::mouse::Cursor,
        _viewport: &iced::Rectangle,
    ) {
        let glass = &self.glass;
        crate::widgets::draw_glass(
            renderer,
            layout.bounds(),
            &glass.blurred,
            &crate::widgets::GlassLook {
                ground: glass.ground.into(),
                opacity: glass.opacity,
                radii: [if glass.gap > 0.0 { glass.radius } else { 0.0 }; 4],
                rim: glass.rim,
                highlight: glass.highlight,
                inset: glass.inset,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{CHOICE_GAP, CHOICE_PAD, choice_lines, choice_portion, choice_words};

    /// The lines `names` take in `widest`, after checking they keep the
    /// options in order and give each option a share that holds its words.
    fn lines_of(names: &[&str], widest: f32, what: &str) -> Vec<Vec<usize>> {
        crate::testing::install_fonts();
        let lines = choice_lines(names, widest);
        let order: Vec<usize> = lines.iter().flatten().copied().collect();
        assert_eq!(order, (0..names.len()).collect::<Vec<_>>(), "{what}");
        for line in &lines {
            let portions: f32 = line
                .iter()
                .map(|&at| f32::from(choice_portion(names[at])))
                .sum();
            let free = widest - 2.0 * CHOICE_PAD - CHOICE_GAP * (line.len() - 1) as f32;
            for &at in line {
                let share = free * f32::from(choice_portion(names[at])) / portions;
                let words = choice_words(names[at]);
                assert!(share >= words, "{} in {what}: {share} < {words}", names[at]);
            }
        }
        lines
    }

    /// Messages' date formats, bold as when chosen, are each a little wider
    /// than their share of Settings' 360 px, so they take two lines, the
    /// first one more.
    #[test]
    fn choices_wrap_onto_even_lines_only_when_their_words_dont_fit() {
        let dates = ["Day/Month/Year", "Month/Day/Year", "Year-Month-Day"];
        assert_eq!(
            lines_of(&dates, 360.0, "Messages' date formats"),
            [vec![0, 1], vec![2]],
        );
        assert_eq!(
            lines_of(&dates, 600.0, "date formats with room"),
            [vec![0, 1, 2]],
        );
    }

    /// The other rows, at the width their screens draw them, stay one line.
    #[test]
    fn rows_that_fit_stay_on_one_line() {
        for (names, widest, what) in [
            (
                &[
                    "30 min", "1 hr", "6 hr", "12 hr", "1 day", "7 days", "Never",
                ][..],
                360.0,
                "an invite's expiry",
            ),
            (
                &["No limit", "1", "5", "10", "25", "50", "100"],
                360.0,
                "an invite's uses",
            ),
            (
                &[
                    "1 hour", "4 hours", "8 hours", "1 day", "3 days", "1 week", "2 weeks",
                ],
                460.0,
                "a poll's duration",
            ),
            (
                &[
                    "New Kalimba",
                    "Felt piano",
                    "Soft marimba",
                    "Mellow Rhodes",
                    "Glow",
                    "Flute",
                ],
                520.0,
                "Sounds' sets",
            ),
            (
                &["Never", "30 min", "1 hour", "4 hours", "Today"],
                360.0,
                "a status's clear after",
            ),
        ] {
            assert_eq!(lines_of(names, widest, what).len(), 1, "{what}");
        }
    }
}
