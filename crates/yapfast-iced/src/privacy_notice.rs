//! What tells the person streamer mode is on, without a strip over the
//! conversation: a small pill on the account card for as long as it is on
//! (its click opens a menu with Turn off and Settings), and a toast card in
//! the corner, as plugins' toasts are, when it came on by itself (a screen
//! share, a capture program, a plugin).
//!
//! The card is drawn as a plugin's toast is: the menus' ground and edge,
//! the `toast` surface's width, inset, radius, border, shadow, art and glass,
//! the text roles' faces and sizes, and the theme's popup motion (a fade
//! alone with Reduce motion). It shows in the corner and for the time the
//! person chose for plugins' toasts, and goes at once when streamer mode
//! goes. Beside plugins' toasts it joins their stack
//! (`plugin_toasts::layer`), so the two never overlap.

use std::time::{Duration, Instant};

use iced::{
    Alignment, Element, Length, Padding, Point, Task,
    widget::{Space, column, container, mouse_area, opaque, row},
};

use crate::{
    app::{App, Message},
    controls::{Kind, action},
    ctx::Ctx,
    fonts,
    menus::{Menu, MenuAct, MenuRow},
    pictures::Icon,
    privacy::{Event, Why},
    theme::Theme,
};

/// How long the card shows when the person chose nothing for toasts, in
/// seconds; 0 keeps it until closed.
const SECONDS: u32 = 6;
/// Stock sizes, which a theme's `toast` surface changes, as plugins' toasts
/// have them: the card's width, its inset, and the space from the window's
/// edge.
const WIDTH: f32 = 340.0;
const INSET: (f32, f32) = (12.0, 12.0);
const MARGIN: f32 = 16.0;
/// How far the card slides in from its edge.
const SLIDE: f32 = 16.0;
/// The card's icon (glyph and box) and its X (side and glyph).
const ICON: (u32, f32) = (20, 28.0);
const CLOSE: (f32, u32) = (20.0, 14);
/// The pill's side and glyph on the account card.
pub(crate) const PILL: (f32, u32) = (26.0, 16);

/// The card saying streamer mode came on by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    /// What turned it on, in a line.
    pub reason: String,
    came: Instant,
    /// Since when it goes, once it does.
    leaving: Option<Instant>,
}

impl Toast {
    fn new(reason: String, now: Instant) -> Self {
        Self {
            reason,
            came: now,
            leaving: None,
        }
    }

    /// Whether it is going.
    pub fn going(&self) -> bool {
        self.leaving.is_some()
    }
}

/// What turned it on, in a line for the card.
fn reason(why: &Why) -> String {
    if why.sharing {
        "You're sharing your screen.".to_owned()
    } else if let Some(program) = &why.capturing {
        format!("{program} is running.")
    } else if let Some((plugin, reason)) = why.plugins_on.first() {
        match reason {
            Some(reason) if !reason.is_empty() => format!("{plugin}: {reason}"),
            _ => format!("{plugin} turned it on."),
        }
    } else {
        String::new()
    }
}

/// After each message: the card comes when streamer mode came on by
/// itself, and goes when it goes, or when the person turned it on by hand
/// instead.
pub fn follow(app: &mut App, why: &Why) {
    let on = why.on(app.privacy.suppressed);
    let came = on && !app.privacy.was_on && !why.hand;
    app.privacy.was_on = on;
    let now = Instant::now();
    if came {
        app.privacy.toast = Some(Toast::new(reason(why), now));
        app.dirty = true;
    } else if (!on || why.hand)
        && let Some(toast) = app.privacy.toast.as_mut()
        && toast.leaving.is_none()
    {
        toast.leaving = Some(now);
        app.dirty = true;
    }
}

/// The card's X: it goes.
pub fn dismiss(app: &mut App) {
    if let Some(toast) = app.privacy.toast.as_mut()
        && toast.leaving.is_none()
    {
        toast.leaving = Some(Instant::now());
    }
    app.dirty = true;
}

/// How long the card shows: the person's time for toasts, none until
/// closed.
fn lasts(app: &App) -> Option<Duration> {
    let seconds = app.layout.plugin_toast_seconds.unwrap_or(SECONDS);
    (seconds > 0).then(|| Duration::from_secs(u64::from(seconds)))
}

/// The clock: the card goes after its time, and is dropped once it has
/// finished going.
pub fn tick(app: &mut App) {
    let now = Instant::now();
    let lasts = lasts(app);
    let closing = app.theme.motion().duration(true);
    let Some(toast) = app.privacy.toast.as_mut() else {
        return;
    };
    match toast.leaving {
        None => {
            if lasts.is_some_and(|lasts| now.saturating_duration_since(toast.came) >= lasts) {
                toast.leaving = Some(now);
            }
        }
        Some(since) => {
            if now.saturating_duration_since(since) >= closing {
                app.privacy.toast = None;
            }
        }
    }
    app.dirty = true;
}

/// The clock's ticks while the card shows, and a frame each while it comes
/// or goes.
pub fn subscriptions(app: &App) -> Vec<iced::Subscription<Message>> {
    let Some(toast) = &app.privacy.toast else {
        return Vec::new();
    };
    let mut subscriptions =
        vec![iced::time::every(Duration::from_millis(250)).map(|_| Message::Privacy(Event::Tick))];
    let opening =
        Instant::now().saturating_duration_since(toast.came) < app.theme.motion().duration(false);
    if toast.going() || opening {
        subscriptions.push(iced::window::frames().map(|_| Message::Privacy(Event::Tick)));
    }
    subscriptions
}

// ---------------------------------------------------------------------------
// The pill and its menu

/// What a row of the pill's menu does, by its key.
const TURN_OFF: &str = "off";
const SETTINGS: &str = "settings";

/// The pill on the account card, while streamer mode is on: an eye with a
/// line through it on the accent's wash.
pub fn pill<'a>(ctx: Ctx<'a>) -> Option<Element<'a, Message>> {
    if !ctx.privacy.on {
        return None;
    }
    let theme = ctx.look.theme;
    Some(
        ctx.spot(
            ctx.look
                .icon_button(
                    Icon::EyeOff,
                    "Streamer mode is on",
                    Some(Message::Privacy(Event::Menu)),
                )
                .size(PILL.0, PILL.1)
                .ink(theme.accent)
                .fill(crate::style::faded(theme.accent, 0.18))
                .radius(PILL.0 / 2.0),
        ),
    )
}

/// Opens the pill's menu above the account card: Turn off, and the
/// settings.
pub fn open_menu(app: &mut App) -> Task<Message> {
    let rows = vec![
        MenuRow::new(MenuAct::Streamer, "Turn off streamer mode", Icon::Eye).key(TURN_OFF),
        MenuRow::new(MenuAct::Streamer, "Streamer mode settings", Icon::Settings).key(SETTINGS),
    ];
    let bottom = app.window.height - crate::account::HEIGHT - crate::account::INSET - 4.0;
    app.win.menu = Some(
        Menu::new(Point::new(crate::account::INSET, bottom), rows)
            .anchor(crate::widgets::Anchor::Bottom),
    );
    iced::widget::operation::focus(crate::app::NOBODY)
}

/// What a chosen row of the pill's menu does.
pub fn choose(key: &str) -> Message {
    match key {
        SETTINGS => crate::app::settings(crate::settings::Event::Open(
            crate::settings::Section::StreamerMode,
        )),
        _ => Message::Privacy(Event::Toggle),
    }
}

// ---------------------------------------------------------------------------
// The card

/// Where the corner puts the stack: whether it is at the top, and how it
/// lies across (`layout.json`'s toast corner, bottom right when none).
fn corner(ctx: Ctx<'_>) -> (bool, Alignment) {
    let id = ctx
        .layout
        .plugin_toast_corner
        .as_deref()
        .unwrap_or("bottom-right");
    let across = if id.ends_with("left") {
        Alignment::Start
    } else if id.ends_with("right") {
        Alignment::End
    } else if matches!(id, "top" | "bottom") {
        Alignment::Center
    } else {
        Alignment::End
    };
    (id.starts_with("top"), across)
}

/// The card's width: the theme's for the `toast` surface, else the stock,
/// held inside the window.
pub fn card_width(ctx: Ctx<'_>) -> f32 {
    ctx.look
        .theme
        .surface_widths("toast")
        .0
        .unwrap_or(WIDTH)
        .min((ctx.look.window.width - 2.0 * MARGIN).max(160.0))
}

/// The card's corners: the theme's `toast` radius, unless that is a pill's,
/// which a card of lines takes from the theme's large corner instead.
fn radius(theme: &Theme) -> f32 {
    let radius = theme.surface_radius("toast", 8.0);
    if radius >= 2.0 * ICON.1 {
        theme.radius(12.0)
    } else {
        radius
    }
}

/// How far in the card is, 0 to 1, eased.
fn shown_by(ctx: Ctx<'_>, toast: &Toast) -> f32 {
    let motion = ctx.look.theme.motion();
    let now = Instant::now();
    match toast.leaving {
        Some(since) => 1.0 - yapfast_iced_kit::widgets::motion::shown(motion, true, since, now),
        None => yapfast_iced_kit::widgets::motion::shown(motion, false, toast.came, now),
    }
    .clamp(0.0, 1.0)
}

/// The card, slid and faded as far in as it is, `width` wide; none while
/// there is none.
pub fn card<'a>(ctx: Ctx<'a>, width: f32) -> Option<Element<'a, Message>> {
    let toast = ctx.toast?;
    let alpha = shown_by(ctx, toast);
    if alpha <= 0.0 && toast.going() {
        return None;
    }
    let theme = ctx.look.theme;
    let motion = theme.motion();
    let (top, _) = corner(ctx);
    let ink = theme.surface_text("toast").unwrap_or(theme.text);
    let faded = move |colour| crate::style::faded(colour, alpha);

    let icon = container(ctx.look.glyph(Icon::EyeOff, ICON.0, faded(theme.accent)))
        .center_x(ICON.1)
        .center_y(ICON.1);
    let mut lines = column![
        crate::elide::elide("Streamer mode on")
            .size(theme.type_size("names", 15.0))
            .font(theme.font("names", fonts::SEMIBOLD))
            .color(faded(ink))
    ]
    .spacing(2)
    .width(Length::Fill);
    if !toast.reason.is_empty() {
        lines = lines.push(
            crate::elide::elide(toast.reason.as_str())
                .size(theme.type_size("small", 12.0))
                .font(theme.font("small", fonts::MEDIUM))
                .color(faded(theme.muted)),
        );
    }
    let turn_off: Element<'a, Message> = if toast.going() {
        Space::new().into()
    } else {
        action(
            theme,
            "Turn off",
            Kind::Plain,
            Some(Message::Privacy(Event::Toggle)),
        )
        .small()
        .into()
    };
    lines = lines.push(container(turn_off).padding(Padding::ZERO.top(8)));
    let close: Element<'a, Message> = ctx
        .look
        .icon_button(
            Icon::X,
            "Close",
            (!toast.going()).then_some(Message::Privacy(Event::Dismiss)),
        )
        .size(CLOSE.0, CLOSE.1)
        .radius(theme.radius(4.0))
        .into();
    let body = row![icon, container(lines).width(Length::Fill).clip(true), close]
        .spacing(12)
        .align_y(Alignment::Start);

    let surface = yapfast_core::themes::package::art::ArtSurface::Toast;
    let decorated = ctx.themes.decorates(&theme.id, surface);
    let radius = radius(theme);
    let (inset_x, inset_y) = theme.surface_inset("toast").unwrap_or(INSET);
    let ground = theme.surface_paint("menu");
    let shadow = theme.surface_shadow("toast", crate::style::raised_shadow());
    let border = theme.surface_border("toast", radius, 1.0, theme.menu_line);
    let face = container(body)
        .width(width)
        .padding([inset_y, inset_x])
        .style(move |_| iced::widget::container::Style {
            background: (!decorated).then(|| match ground {
                iced::Background::Color(colour) => faded(colour).into(),
                other => other,
            }),
            border: iced::Border {
                color: faded(border.color),
                radius: radius.into(),
                ..border
            },
            shadow: iced::Shadow {
                color: faded(shadow.color),
                ..shadow
            },
            text_color: Some(faded(ink)),
            snap: false,
        });
    let face = crate::theme_art::surface(face, ctx, surface);
    // In from its edge, or only faded with Reduce motion or a theme that
    // fades; a going card doesn't take the pointer.
    let slide = if ctx.layout.reduced_motion()
        || matches!(
            motion.open,
            yapfast_iced_kit::theme::Transition::Fade | yapfast_iced_kit::theme::Transition::None
        ) {
        0.0
    } else {
        (1.0 - alpha) * SLIDE
    };
    let toward = if top { -slide } else { slide };
    let face = crate::nudge::nudge(face, iced::Vector::new(0.0, toward));
    Some(if toast.going() {
        face
    } else {
        opaque(mouse_area(face))
    })
}

/// The card alone over the window, in its corner, for when no plugin's
/// toast shows; none while it doesn't.
pub fn layer<'a>(ctx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let card = card(ctx, card_width(ctx))?;
    let (top, across) = corner(ctx);
    Some(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(MARGIN)
            .align_x(across)
            .align_y(if top {
                Alignment::Start
            } else {
                Alignment::End
            })
            .into(),
    )
}
