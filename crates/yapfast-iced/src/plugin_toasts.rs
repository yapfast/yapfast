//! Plugins' toasts: small cards floating in a corner of the window, over it,
//! never pushing anything, as Discord's own in-app notifications and the
//! toasts of Vencord, Equicord and BetterDiscord are.
//!
//! Each `ui.toast` is a card of its own (`Slots`' toast slot keeps one
//! drawing per toast): the picture (a person's avatar, or their initial on
//! a tint), the bold title, where it came from small and muted, and the first
//! lines of what it says. A click opens what it's about and closes it; its X
//! shows on hover. They stack a few apart, the newest nearest the corner
//! unless the person chose otherwise, as many as they chose with the rest
//! counted on a "+N more" chip, and each goes on its own after its time, the
//! clocks held while the pointer is on any of them. They come in and go out
//! in the theme's popup motion, a fade alone with Reduce motion.
//!
//! Everything a card is drawn with is the theme's: the menus' ground and
//! edge colour (as Yapfast's own popups), the `toast` surface's radius,
//! border and shadow, its art and glass (`theme_art::surface`), the text
//! roles' faces and sizes, and its popup motion. A tree a plugin draws in the toast slot
//! itself (`ui.set_slot("toast", …)`) is drawn as it is, in such a card.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{
    Alignment, Color, Element, Length, Padding, Rectangle, Size, Vector,
    widget::{Space, column, container, mouse_area, opaque, row, text},
};
use yapfast_core::plugins::{
    slots::{Drawn, Slot, Slots},
    ui::{Kind, PluginName, ToastCard},
};
use yapfast_iced_kit::widgets::{At, Hooks, Renderer, Stateless, Wrap};

use crate::{
    app::{App, Message},
    ctx::Ctx,
    fonts, plugin_tree,
    theme::Theme,
};

/// How long a toast shows when the person chose nothing, in seconds.
pub const SECONDS: u32 = 6;
/// The choices Settings offers, in seconds; 0 keeps toasts until closed.
pub const SECONDS_CHOICES: [u32; 6] = [3, 6, 10, 20, 60, 0];
/// How many toasts show at once when the person chose nothing.
pub const MOST: u32 = 3;
pub const MOST_CHOICES: [u32; 6] = [1, 2, 3, 4, 5, 8];

/// Stock sizes, which a theme's `toast` surface and text roles change: the
/// card's width, its inset, the picture's side, the space between cards and
/// from the window's edge, and the lines of words shown.
const WIDTH: f32 = 340.0;
const INSET: (f32, f32) = (12.0, 12.0);
const AVATAR: f32 = 36.0;
const GAP: f32 = 8.0;
const MARGIN: f32 = 16.0;
const LINES: usize = 3;
/// How far a card slides in from its edge.
const SLIDE: f32 = 16.0;
/// The X's side and glyph.
const CLOSE: (f32, u32) = (20.0, 14);

/// The corner (or edge's middle) toasts stack in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corner {
    #[default]
    BottomRight,
    BottomLeft,
    BottomCentre,
    TopRight,
    TopLeft,
    TopCentre,
}

impl Corner {
    pub const ALL: [Self; 6] = [
        Self::BottomRight,
        Self::BottomLeft,
        Self::BottomCentre,
        Self::TopRight,
        Self::TopLeft,
        Self::TopCentre,
    ];

    /// How `layout.json` keeps it.
    pub fn id(self) -> &'static str {
        match self {
            Self::BottomRight => "bottom-right",
            Self::BottomLeft => "bottom-left",
            Self::BottomCentre => "bottom",
            Self::TopRight => "top-right",
            Self::TopLeft => "top-left",
            Self::TopCentre => "top",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::BottomRight => "Bottom right",
            Self::BottomLeft => "Bottom left",
            Self::BottomCentre => "Bottom centre",
            Self::TopRight => "Top right",
            Self::TopLeft => "Top left",
            Self::TopCentre => "Top centre",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|corner| corner.id() == id)
            .unwrap_or_default()
    }

    fn top(self) -> bool {
        matches!(self, Self::TopRight | Self::TopLeft | Self::TopCentre)
    }

    fn align_x(self) -> Alignment {
        match self {
            Self::BottomLeft | Self::TopLeft => Alignment::Start,
            Self::BottomCentre | Self::TopCentre => Alignment::Center,
            Self::BottomRight | Self::TopRight => Alignment::End,
        }
    }
}

/// What the person chose in Settings › Plugins › Advanced › Toasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Corner(Corner),
    /// `None`: the newest nearest the corner's edge; else on top or not.
    NewestOnTop(Option<bool>),
    Most(u32),
    Seconds(u32),
}

/// What the person did with the toasts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// The pointer came onto a toast (its key) or left them all.
    Hover(Option<String>),
    /// Its X.
    Close(String),
    /// A click on it.
    Open(String),
    /// The "+N more" chip: show them all, or the chosen few again.
    Expand(bool),
    /// Clear all, from the chip's row.
    CloseAll,
    /// A quarter second passed: a toast shown for its time goes.
    Tick,
    /// A frame while one comes or goes.
    Frame,
}

/// One toast showing: its drawing as it was last drawn, whose it is, when it
/// came, and how long its clock has run (stopped while held).
#[derive(Debug)]
struct Shown {
    key: String,
    name: PluginName,
    drawn: Drawn,
    came: Instant,
    ran: Duration,
    /// Since when its clock runs; `None` while held.
    running: Option<Instant>,
}

impl Shown {
    fn ran(&self, now: Instant) -> Duration {
        self.ran
            + self
                .running
                .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    fn card(&self) -> Option<&ToastCard> {
        self.drawn.tree.toast.as_deref()
    }

    /// How long it shows: its plugin's own time, else the person's; none
    /// until closed.
    fn lasts(&self, seconds: u32) -> Option<Duration> {
        match self.card().and_then(|card| card.timeout_ms) {
            Some(0) => None,
            Some(ms) => Some(Duration::from_millis(ms)),
            None => (seconds > 0).then(|| Duration::from_secs(u64::from(seconds))),
        }
    }
}

/// A toast going: drawn fading out where it was, for the theme's closing
/// time.
#[derive(Debug)]
struct Leaving {
    shown: Shown,
    since: Instant,
    /// Its place among those showing when it went.
    place: usize,
}

/// The toasts the window shows, kept between draws.
#[derive(Debug, Default)]
pub struct Toasts {
    shown: Vec<Shown>,
    leaving: Vec<Leaving>,
    /// The toast under the pointer, whose X shows; while any is, every
    /// clock is held.
    hovered: Option<String>,
    /// All of them shown, past the chosen few.
    expanded: bool,
    /// Words cut to [`LINES`] lines, by their text, room and size.
    cut: RefCell<HashMap<(String, u32, u32), String>>,
}

/// The key a toast is kept by: its plugin and its name in the toast slot.
pub fn key(plugin: &str, subject: Option<&str>) -> String {
    match subject {
        Some(subject) => format!("{plugin}\u{1f}toast\u{1f}{subject}"),
        None => format!("{plugin}\u{1f}toast"),
    }
}

impl Toasts {
    /// Whether anything shows or is going.
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty() && self.leaving.is_empty()
    }

    /// Whether any toast's clock runs toward its time, for the tick.
    pub fn ticking(&self, seconds: u32) -> bool {
        self.shown
            .iter()
            .any(|shown| shown.running.is_some() && shown.lasts(seconds).is_some())
    }

    /// Whether one is coming in or going out, for the frames.
    pub fn moving(&self, motion: yapfast_iced_kit::theme::Motion, now: Instant) -> bool {
        !self.leaving.is_empty()
            || self
                .shown
                .iter()
                .any(|shown| now.saturating_duration_since(shown.came) < motion.duration(false))
    }

    /// Follows the toast slot: a new toast comes in, one drawn anew shows
    /// for its whole time again, one gone (its plugin took it back, or the
    /// person closed it) goes out.
    pub fn follow(&mut self, slots: &Slots, now: Instant) {
        let names = slots.names();
        let live: Vec<(String, &Drawn, &PluginName)> = slots
            .drawn(Slot::Toast)
            .filter_map(|drawn| {
                let name = names.get(drawn.plugin)?;
                Some((key(&name.id, drawn.tree.subject.as_deref()), drawn, name))
            })
            .collect();
        let mut place = 0;
        while place < self.shown.len() {
            if live.iter().any(|(key, ..)| *key == self.shown[place].key) {
                place += 1;
            } else {
                let shown = self.shown.remove(place);
                self.leaving.push(Leaving {
                    shown,
                    since: now,
                    place,
                });
            }
        }
        let held = self.hovered.is_some();
        for (key, drawn, name) in live {
            match self.shown.iter_mut().find(|shown| shown.key == key) {
                Some(shown) => {
                    if !Arc::ptr_eq(&shown.drawn.tree, &drawn.tree) {
                        shown.drawn = drawn.clone();
                        shown.ran = Duration::ZERO;
                        if shown.running.is_some() {
                            shown.running = Some(now);
                        }
                    }
                    shown.name = name.clone();
                }
                None => {
                    // One showing again as it goes comes back from there.
                    self.leaving.retain(|leaving| leaving.shown.key != key);
                    self.shown.push(Shown {
                        key,
                        name: name.clone(),
                        drawn: drawn.clone(),
                        came: now,
                        ran: Duration::ZERO,
                        running: (!held).then_some(now),
                    });
                }
            }
        }
        if self.shown.is_empty() {
            self.expanded = false;
        }
    }

    /// Takes a toast off the screen now, drawn going: what the core is told
    /// separately, so it doesn't wait for the next sync.
    fn go(&mut self, key: &str, now: Instant) -> Option<&Shown> {
        let place = self.shown.iter().position(|shown| shown.key == key)?;
        let shown = self.shown.remove(place);
        if self.hovered.as_deref() == Some(key) {
            self.hovered = None;
            self.hold(false, now);
        }
        self.leaving.push(Leaving {
            shown,
            since: now,
            place,
        });
        self.leaving.last().map(|leaving| &leaving.shown)
    }

    /// Holds every clock, or lets them run on.
    fn hold(&mut self, held: bool, now: Instant) {
        for shown in &mut self.shown {
            match (held, shown.running) {
                (true, Some(since)) => {
                    shown.ran += now.saturating_duration_since(since);
                    shown.running = None;
                }
                (false, None) => shown.running = Some(now),
                _ => {}
            }
        }
    }

    /// Every clock as if it had run `by` longer, for the tests.
    #[cfg(test)]
    pub fn age(&mut self, by: Duration) {
        for shown in &mut self.shown {
            shown.ran += by;
        }
    }

    /// Those going gone at once, for the tests.
    #[cfg(test)]
    pub fn finish(&mut self) {
        self.leaving.clear();
    }

    /// Drops what has finished going.
    fn settle(&mut self, motion: yapfast_iced_kit::theme::Motion, now: Instant) {
        let going = motion.duration(true);
        self.leaving
            .retain(|leaving| now.saturating_duration_since(leaving.since) < going);
    }
}

/// What the person did with the toasts.
pub fn act(app: &mut App, act: Act) {
    let now = Instant::now();
    let motion = app.theme.motion();
    let toasts = &mut app.plugin_kept.toasts;
    match act {
        Act::Hover(key) => {
            let held = key.is_some();
            if toasts.hovered.is_some() != held {
                toasts.hold(held, now);
            }
            toasts.hovered = key;
        }
        Act::Expand(all) => toasts.expanded = all,
        Act::Close(key) => {
            if let Some(shown) = toasts.go(&key, now) {
                let input = dismissed(shown);
                app.client
                    .dispatch(yapfast_core::application::Action::PluginInput(input));
            }
        }
        Act::CloseAll => {
            let keys: Vec<String> = toasts.shown.iter().map(|shown| shown.key.clone()).collect();
            for key in keys {
                if let Some(shown) = app.plugin_kept.toasts.go(&key, now) {
                    let input = dismissed(shown);
                    app.client
                        .dispatch(yapfast_core::application::Action::PluginInput(input));
                }
            }
            app.plugin_kept.toasts.expanded = false;
        }
        Act::Open(key) => {
            let click = toasts
                .shown
                .iter()
                .find(|shown| shown.key == key)
                .and_then(|shown| shown.drawn.tree.click.clone());
            if let Some(click) = click
                && let Some(shown) = toasts.go(&key, now)
            {
                let input = yapfast_core::plugins::Input::Clicked {
                    plugin: shown.name.id.clone(),
                    notification: false,
                    id: click.id,
                    room: click.room,
                    message: click.message,
                    toast: shown.drawn.tree.subject.clone(),
                };
                app.client
                    .dispatch(yapfast_core::application::Action::PluginInput(input));
            }
        }
        Act::Tick => {
            let seconds = app.layout.plugin_toast_seconds.unwrap_or(SECONDS);
            // Nothing goes while the pointer is on them.
            let held = toasts.hovered.is_some();
            let due: Vec<String> = toasts
                .shown
                .iter()
                .filter(|_| !held)
                .filter(|shown| {
                    shown
                        .lasts(seconds)
                        .is_some_and(|lasts| shown.ran(now) >= lasts)
                })
                .map(|shown| shown.key.clone())
                .collect();
            for key in due {
                if let Some(shown) = app.plugin_kept.toasts.go(&key, now) {
                    let input = dismissed(shown);
                    app.client
                        .dispatch(yapfast_core::application::Action::PluginInput(input));
                }
            }
            app.plugin_kept.toasts.settle(motion, now);
        }
        Act::Frame => toasts.settle(motion, now),
    }
    app.dirty = true;
}

/// What closing `shown` tells the core: that toast goes (a tree the plugin
/// drew itself, its whole slot).
fn dismissed(shown: &Shown) -> yapfast_core::plugins::Input {
    yapfast_core::plugins::Input::Dismissed {
        plugin: shown.name.id.clone(),
        slot: Slot::Toast,
        toast: shown.drawn.tree.subject.clone(),
    }
}

/// The subscriptions toasts need: a quarter-second tick while a clock runs,
/// and every frame while one comes or goes.
pub fn subscriptions(app: &App) -> Vec<iced::Subscription<Message>> {
    let toasts = &app.plugin_kept.toasts;
    let mut subscriptions = Vec::new();
    if toasts.is_empty() {
        return subscriptions;
    }
    let seconds = app.layout.plugin_toast_seconds.unwrap_or(SECONDS);
    if toasts.ticking(seconds) || !toasts.leaving.is_empty() {
        subscriptions.push(
            iced::time::every(Duration::from_millis(250)).map(|_| Message::PluginToast(Act::Tick)),
        );
    }
    if toasts.moving(app.theme.motion(), Instant::now()) {
        subscriptions.push(iced::window::frames().map(|_| Message::PluginToast(Act::Frame)));
    }
    subscriptions
}

/// One card in the stack, as it is drawn now.
struct Placed<'a> {
    shown: &'a Shown,
    /// How far in it is, 0 to 1, eased.
    shown_by: f32,
    going: bool,
}

/// The toasts over the window, in their corner; none while none show.
pub fn layer<'a>(ctx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let toasts = &ctx.plugin_kept.toasts;
    if toasts.is_empty() {
        return None;
    }
    let now = Instant::now();
    let theme = ctx.look.theme;
    let motion = theme.motion();
    let corner = ctx
        .layout
        .plugin_toast_corner
        .as_deref()
        .map(Corner::from_id)
        .unwrap_or_default();
    let most = ctx.layout.plugin_toast_most.unwrap_or(MOST).max(1) as usize;
    // Oldest first: the newest `most` show, the rest are counted.
    let hidden = if toasts.expanded {
        0
    } else {
        toasts.shown.len().saturating_sub(most)
    };
    let mut placed: Vec<Placed<'_>> = toasts.shown[hidden..]
        .iter()
        .map(|shown| {
            let opened = yapfast_iced_kit::widgets::motion::shown(motion, false, shown.came, now);
            Placed {
                shown,
                shown_by: opened,
                going: false,
            }
        })
        .collect();
    for leaving in &toasts.leaving {
        let gone = yapfast_iced_kit::widgets::motion::shown(motion, true, leaving.since, now);
        if gone >= 1.0 {
            continue;
        }
        let at = leaving.place.saturating_sub(hidden).min(placed.len());
        placed.insert(
            at,
            Placed {
                shown: &leaving.shown,
                shown_by: 1.0 - gone,
                going: true,
            },
        );
    }
    if placed.is_empty() {
        return None;
    }
    // The newest nearest the corner's edge unless the person chose.
    let newest_on_top = ctx
        .layout
        .plugin_toast_newest_on_top
        .unwrap_or(corner.top());
    if newest_on_top {
        placed.reverse();
    }
    let reduced = ctx.layout.reduced_motion();
    let width = card_width(theme).min((ctx.look.window.width - 2.0 * MARGIN).max(160.0));
    let mut stack = column![]
        .spacing(GAP)
        .width(width)
        .align_x(Alignment::Center);
    let chip = chip(ctx, toasts, hidden);
    // The chip lies at the stack's far end from the corner's edge.
    if !corner.top()
        && let Some(chip) = &chip
    {
        stack = stack.push(chip(()));
    }
    for one in placed {
        let card = card(
            ctx,
            one.shown,
            width,
            one.shown_by.clamp(0.0, 1.0),
            one.going,
        );
        // In from its edge (or only faded, with Reduce motion or a theme
        // that fades); a going card doesn't take the pointer.
        let slide = if reduced
            || matches!(
                motion.open,
                yapfast_iced_kit::theme::Transition::Fade
                    | yapfast_iced_kit::theme::Transition::None
            ) {
            0.0
        } else {
            (1.0 - one.shown_by) * SLIDE
        };
        let toward = if corner.top() { -slide } else { slide };
        let card = nudge(card, Vector::new(0.0, toward));
        stack = stack.push(card);
    }
    if corner.top()
        && let Some(chip) = &chip
    {
        stack = stack.push(chip(()));
    }
    let (align_y, padding) = if corner.top() {
        (Alignment::Start, Padding::new(MARGIN))
    } else {
        (Alignment::End, Padding::new(MARGIN))
    };
    Some(
        container(stack)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(padding)
            .align_x(corner.align_x())
            .align_y(align_y)
            .into(),
    )
}

/// The card's width: the theme's for the `toast` surface, else the stock.
fn card_width(theme: &Theme) -> f32 {
    theme.surface_widths("toast").0.unwrap_or(WIDTH)
}

/// The card's corners: the theme's `toast` radius, unless that is a pill's
/// (a zoom note's), which a card of lines takes from the theme's large
/// corner instead.
fn card_radius(theme: &Theme) -> f32 {
    let stock = 8.0;
    let radius = theme.surface_radius("toast", stock);
    if radius >= 2.0 * AVATAR {
        theme.radius(12.0)
    } else {
        radius
    }
}

/// `color` faded by `alpha`.
fn faded(color: Color, alpha: f32) -> Color {
    Color {
        a: color.a * alpha,
        ..color
    }
}

/// The "+N more" chip, or Show fewer and Clear all while all show; a
/// builder, as it goes in one of two places.
fn chip<'a>(
    ctx: Ctx<'a>,
    toasts: &'a Toasts,
    hidden: usize,
) -> Option<impl Fn(()) -> Element<'a, Message> + 'a> {
    let most = ctx.layout.plugin_toast_most.unwrap_or(MOST).max(1) as usize;
    let all = toasts.shown.len();
    if hidden == 0 && !(toasts.expanded && all > most) {
        return None;
    }
    let theme = ctx.look.theme;
    Some(move |()| {
        let pill = |words: String, message: Message| -> Element<'a, Message> {
            let ink = theme.surface_text("toast").unwrap_or(theme.text);
            let face = container(
                text(words)
                    .size(theme.type_size("small", 12.0))
                    .font(theme.font("labels", fonts::SEMIBOLD))
                    .color(ink),
            )
            .padding([4.0, 10.0])
            .style(move |_| iced::widget::container::Style {
                background: Some(ground(theme)),
                border: theme.surface_border("toast", 999.0, 1.0, theme.menu_line),
                shadow: theme.surface_shadow("toast", crate::style::pill_shadow()),
                ..Default::default()
            });
            iced::widget::button(face)
                .padding(0)
                .style(|_, _| iced::widget::button::Style::default())
                .on_press(message)
                .into()
        };
        let line: Element<'a, Message> = if toasts.expanded {
            row![
                pill(
                    "Show fewer".to_owned(),
                    Message::PluginToast(Act::Expand(false))
                ),
                pill("Clear all".to_owned(), Message::PluginToast(Act::CloseAll)),
            ]
            .spacing(GAP)
            .into()
        } else {
            row![
                pill(
                    format!("+{hidden} more"),
                    Message::PluginToast(Act::Expand(true))
                ),
                pill("Clear all".to_owned(), Message::PluginToast(Act::CloseAll)),
            ]
            .spacing(GAP)
            .into()
        };
        container(line).center_x(Length::Fill).into()
    })
}

/// The card's ground: the menus' (their colour or a theme's paint for them),
/// as Yapfast's own popups are; a theme's toast art and glass go over it.
fn ground(theme: &Theme) -> iced::Background {
    theme.surface_paint("menu")
}

/// One toast's card, `alpha` of the way shown.
fn card<'a>(
    ctx: Ctx<'a>,
    shown: &'a Shown,
    width: f32,
    alpha: f32,
    going: bool,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let surface = yapfast_core::themes::package::art::ArtSurface::Toast;
    let decorated = ctx.themes.decorates(&theme.id, surface);
    let radius = card_radius(theme);
    let (inset_x, inset_y) = theme.surface_inset("toast").unwrap_or(INSET);
    let hovered = !going && ctx.plugin_kept.toasts.hovered.as_deref() == Some(shown.key.as_str());
    let ink = theme.surface_text("toast").unwrap_or(theme.text);
    let close: Element<'a, Message> = if hovered {
        ctx.look
            .icon_button(
                crate::pictures::Icon::X,
                "Close",
                Some(Message::PluginToast(Act::Close(shown.key.clone()))),
            )
            .size(CLOSE.0, CLOSE.1)
            .radius(theme.radius(4.0))
            .into()
    } else {
        Space::new().width(CLOSE.0).height(CLOSE.0).into()
    };
    let inner = width - 2.0 * inset_x;
    let body: Element<'a, Message> = match shown.card() {
        Some(toast) => rich(ctx, shown, toast, inner, alpha, close),
        None => {
            // A tree the plugin drew itself, as it drew it.
            let tree = plugin_tree::draw(
                ctx.plugin_kept.paint(ctx, &shown.name, Slot::Toast),
                &shown.drawn.tree,
                {
                    let plugin = shown.name.id.clone();
                    move |act| {
                        Message::PluginAct(
                            crate::plugin_slots::Scope {
                                plugin: plugin.clone(),
                                slot: Slot::Toast,
                                subject: String::new(),
                            },
                            act,
                        )
                    }
                },
            );
            row![container(tree).width(Length::Fill).clip(true), close]
                .spacing(8)
                .align_y(Alignment::Start)
                .into()
        }
    };
    // Streamer mode covers what a toast says and who it's from; the card
    // itself still shows that one came.
    let body = ctx.cover(crate::privacy::Surface::Notifications, body);
    let shadow = theme.surface_shadow("toast", crate::style::raised_shadow());
    let border = theme.surface_border("toast", radius, 1.0, theme.menu_line);
    let face = container(body)
        .width(width)
        .padding([inset_y, inset_x])
        .style(move |_| iced::widget::container::Style {
            background: (!decorated).then(|| match ground(theme) {
                iced::Background::Color(colour) => faded(colour, alpha).into(),
                other => other,
            }),
            border: iced::Border {
                color: faded(border.color, alpha),
                radius: radius.into(),
                ..border
            },
            shadow: iced::Shadow {
                color: faded(shadow.color, alpha),
                ..shadow
            },
            text_color: Some(faded(ink, alpha)),
            snap: false,
        });
    // The theme's art and glass for toasts lie under it, as under its
    // other popups.
    let face = crate::theme_art::surface(face, ctx, surface);
    if going {
        return face;
    }
    let mut area = mouse_area(face)
        .on_enter(Message::PluginToast(Act::Hover(Some(shown.key.clone()))))
        .on_exit(Message::PluginToast(Act::Hover(None)));
    if shown.drawn.tree.click.is_some() {
        area = area
            .on_press(Message::PluginToast(Act::Open(shown.key.clone())))
            .interaction(iced::mouse::Interaction::Pointer);
    }
    opaque(area)
}

/// A toast `ui.toast` made: its picture, title, where it's from and words.
fn rich<'a>(
    ctx: Ctx<'a>,
    shown: &'a Shown,
    toast: &'a ToastCard,
    inner: f32,
    alpha: f32,
    close: Element<'a, Message>,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let ink = theme.surface_text("toast").unwrap_or(theme.text);
    let words = shown
        .drawn
        .tree
        .cells()
        .into_iter()
        .find(|cell| cell.kind == Kind::Text)
        .map_or("", |cell| cell.text.as_str());
    let avatar = AVATAR;
    let lead: Option<Element<'a, Message>> = if !toast.avatar.is_empty() {
        let at = plugin_tree::image_key(&shown.name.id, &toast.avatar);
        let radius = theme.avatar_radius(avatar, avatar / 2.0);
        let name = if toast.title.is_empty() {
            shown.name.name.as_str()
        } else {
            toast.title.as_str()
        };
        Some(match ctx.plugin_kept.images.get(&at) {
            Some(Some(handle)) => crate::widgets::Pic::square(handle.clone(), avatar)
                .radius(radius)
                .opacity(alpha)
                .into(),
            // Its initial on a tint while it comes, or when it can't.
            _ => crate::pictures::initial_face(theme, name, name, avatar, radius, alpha),
        })
    } else {
        plugin_tree::kit_icon(&toast.icon).map(|icon| {
            container(ctx.look.glyph(icon, 20, faded(theme.accent, alpha)))
                .center_x(28)
                .center_y(28)
                .into()
        })
    };
    let lead_room = lead.as_ref().map_or(0.0, |_| avatar + 12.0);
    let room = (inner - lead_room - CLOSE.0 - 8.0).max(40.0);
    let mut lines = column![].spacing(2).width(Length::Fill);
    if !toast.title.is_empty() {
        lines = lines.push(
            crate::elide::elide(toast.title.as_str())
                .size(theme.type_size("names", 15.0))
                .font(theme.font("names", fonts::SEMIBOLD))
                .color(faded(ink, alpha)),
        );
    }
    let from = if toast.from.is_empty() {
        shown
            .drawn
            .tree
            .click
            .as_deref()
            .and_then(|click| click.room.as_deref())
            .map(|room| place(ctx, room))
            .unwrap_or_default()
    } else {
        toast.from.clone()
    };
    if !from.is_empty() {
        lines = lines.push(
            crate::elide::elide(from)
                .size(theme.type_size("small", 12.0))
                .font(theme.font("small", fonts::MEDIUM))
                .color(faded(theme.muted, alpha)),
        );
    }
    if !words.is_empty() {
        let size = theme.type_size("body", 14.0);
        let font = theme.font("body", fonts::REGULAR);
        let cut = cut_to_lines(&ctx.plugin_kept.toasts, words, room, size, font);
        // A toast of words alone reads them in the title's ink.
        let colour = if toast.title.is_empty() {
            ink
        } else {
            theme.secondary
        };
        lines = lines.push(
            text(cut)
                .size(size)
                .font(font)
                .color(faded(colour, alpha))
                .width(Length::Fill),
        );
    }
    let mut line = row![].spacing(12).align_y(Alignment::Start);
    if let Some(lead) = lead {
        line = line.push(lead);
    }
    line.push(container(lines).width(Length::Fill).clip(true))
        .push(close)
        .into()
}

/// Where a room is, as a toast says it: the server and `#channel`, a group
/// DM's name, or "Direct message".
fn place(ctx: Ctx<'_>, room: &str) -> String {
    let state = ctx.state;
    let Some(listed) = state.rooms.iter().find(|listed| listed.id == room) else {
        return String::new();
    };
    if listed.direct {
        return if listed.person.is_some() || listed.name.is_empty() {
            "Direct message".to_owned()
        } else {
            listed.name.clone()
        };
    }
    match state
        .servers
        .iter()
        .find(|server| server.channels.iter().any(|channel| channel == room))
    {
        Some(server) => format!("{} \u{203a} #{}", server.name, listed.name),
        None => format!("#{}", listed.name),
    }
}

/// `words` cut to [`LINES`] lines `room` wide, ending in "…" when cut, as
/// the text would wrap them; kept by text, room and size.
fn cut_to_lines(toasts: &Toasts, words: &str, room: f32, size: f32, font: iced::Font) -> String {
    use iced::advanced::{
        graphics::text::Paragraph,
        text::{self, LineHeight, Paragraph as _, Shaping, Wrapping},
    };
    let at = (words.to_owned(), room.to_bits(), size.to_bits());
    if let Some(cut) = toasts.cut.borrow().get(&at) {
        return cut.clone();
    }
    let height = |content: &str| {
        Paragraph::with_text(text::Text {
            content,
            bounds: Size::new(room, f32::INFINITY),
            size: size.into(),
            line_height: LineHeight::default(),
            font,
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::WordOrGlyph,
        })
        .min_height()
    };
    let most = LineHeight::default().to_absolute(size.into()).0 * LINES as f32 + 1.0;
    let cut = if height(words) <= most {
        words.to_owned()
    } else {
        // The longest start that fits with its "…".
        let ends: Vec<usize> = words.char_indices().map(|(at, _)| at).collect();
        let (mut low, mut high) = (0, ends.len());
        while low + 1 < high {
            let middle = (low + high) / 2;
            let tried = format!("{}\u{2026}", words[..ends[middle]].trim_end());
            if height(&tried) <= most {
                low = middle;
            } else {
                high = middle;
            }
        }
        format!("{}\u{2026}", words[..ends[low]].trim_end())
    };
    let mut kept = toasts.cut.borrow_mut();
    if kept.len() > 64 {
        kept.clear();
    }
    kept.insert(at, cut.clone());
    cut
}

/// Its child drawn moved by `by`, for a card sliding in or out; where it
/// takes the pointer stays.
struct Nudge {
    by: Vector,
}

/// `child` drawn moved by `by` ([`Nudge`]).
fn nudge<'a, M: 'a>(child: impl Into<Element<'a, M>>, by: Vector) -> Element<'a, M> {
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
