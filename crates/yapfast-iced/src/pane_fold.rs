//! The channel list and the member list folded by a plugin
//! (`ui.fold_panes`), as the owner's folding panels did: a sliver of each
//! stays (the channel list's row icons beside the rail, the member list's
//! column of faces), and resting the pointer on it unrolls the whole pane
//! after a delay, over the chat with the theme's shadow, or taking its room.
//! Once open, the channel list stays while the pointer goes back over the
//! rail; it rolls up a delay after the pointer leaves. A pin at the top of
//! each keeps it open and taking its room, as `ui.pin_pane` does. The window
//! does the hover, the timing and the drawing; the plugin hears `pane_fold`
//! as a pane unrolls, folds, is pinned or unpinned.

use iced::Task;

use crate::app::{App, Message};

/// A pane a plugin folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Sidebar,
    Members,
}

impl Pane {
    /// Its name, as a plugin names it.
    pub const fn id(self) -> &'static str {
        match self {
            Pane::Sidebar => "sidebar",
            Pane::Members => "members",
        }
    }
}

/// Where the pointer is, for one pane's fold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// The folded sliver: resting here unrolls it.
    Sliver,
    /// The pane unrolled: over the chat, or in its room.
    Panel,
    /// What keeps an unrolled pane open without unrolling it: the rail,
    /// beside the channel list.
    Keep,
}

impl Area {
    const fn bit(self) -> u8 {
        match self {
            Area::Sliver => 1,
            Area::Panel => 2,
            Area::Keep => 4,
        }
    }
}

/// One folded pane as the window draws it: what the plugin asked, and
/// whether it is unrolled and pinned now. Kept in the layout (`folds`) for
/// the geometry that reads the layout alone, never written to the file.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneFold {
    /// The sliver's width.
    pub width: f32,
    pub open_ms: u32,
    pub close_ms: u32,
    /// Unrolled, it lies over the chat with the theme's shadow; otherwise it
    /// takes its room.
    pub over: bool,
    /// What the channel list's sliver shows: unread notches and mention
    /// counts, who's in voice channels, the server's icon over it.
    pub unread: bool,
    pub voice: bool,
    pub server_icon: bool,
    /// The pin at the top of the unrolled pane.
    pub pin_button: bool,
    /// Unrolled over the chat, it casts the theme's shadow on it.
    pub shadow: bool,
    /// How long it takes to unroll or fold, in ms; 0 snaps.
    pub animate_ms: u32,
    pub open: bool,
    pub pinned: bool,
    /// How far unrolled it is drawn now, 0 (its sliver) to 1 (all of it),
    /// moving toward `open` over `animate_ms`.
    pub reveal: f32,
}

impl PaneFold {
    /// Only its sliver shows.
    pub fn folded(&self) -> bool {
        self.reveal <= 0.0
    }

    /// It lies over the chat: unrolled or on its way, not pinned.
    pub fn overlays(&self) -> bool {
        self.over && !self.pinned && self.reveal > 0.0
    }

    /// How wide the whole pane is drawn now, `full` once unrolled.
    pub fn shown(&self, full: f32) -> f32 {
        self.width + (full - self.width).max(0.0) * self.reveal.clamp(0.0, 1.0)
    }

    /// How wide it stands in the window's row: the sliver's, unless it is
    /// pinned or unrolls into its room.
    pub fn docked(&self, full: f32) -> f32 {
        if self.pinned || !self.over {
            self.shown(full)
        } else {
            self.width
        }
    }
}

/// The folded panes as the window draws them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub sidebar: Option<PaneFold>,
    pub members: Option<PaneFold>,
}

impl Shown {
    pub fn of(&self, pane: Pane) -> Option<&PaneFold> {
        match pane {
            Pane::Sidebar => self.sidebar.as_ref(),
            Pane::Members => self.members.as_ref(),
        }
    }
}

/// One pane's fold as the pointer and the pin left it.
#[derive(Clone, Debug, Default)]
struct State {
    /// The areas the pointer is in ([`Area::bit`]).
    inside: u8,
    open: bool,
    pinned: bool,
    /// Counts the delays started, so only the last one acts.
    timer: u64,
    /// What the plugins were last told, open and pinned.
    #[cfg_attr(
        not(feature = "plugins"),
        allow(dead_code, reason = "only plugins are told")
    )]
    told: Option<(bool, bool)>,
    /// How far unrolled it was drawn, and since when it moves toward where
    /// `open` and `pinned` say.
    reveal: f32,
    moving: Option<(std::time::Instant, f32, bool)>,
    /// The plugin's ask's `pinned`, last taken in, so a pin restored at start
    /// is taken once and the person's pin then stands.
    asked_pin: Option<bool>,
}

/// Both panes' folds.
#[derive(Debug, Default)]
pub struct Folds {
    sidebar: State,
    members: State,
}

impl State {
    /// How far unrolled to draw it now, moving toward `open` over `ms`.
    fn step(&mut self, open: bool, ms: u32) -> f32 {
        let target = if open { 1.0 } else { 0.0 };
        if ms == 0 || (target - self.reveal).abs() <= f32::EPSILON {
            self.reveal = target;
            self.moving = None;
            return target;
        }
        let now = std::time::Instant::now();
        // A move turned round midway starts again from where it is.
        let (since, from) = match self.moving {
            Some((since, from, toward)) if toward == open => (since, from),
            _ => {
                self.moving = Some((now, self.reveal, open));
                (now, self.reveal)
            }
        };
        let done = now.duration_since(since).as_secs_f32() * 1000.0 / ms as f32;
        let eased = 1.0 - (1.0 - done.clamp(0.0, 1.0)).powi(3);
        self.reveal = from + (target - from) * eased;
        if done >= 1.0 {
            self.reveal = target;
            self.moving = None;
        }
        self.reveal
    }
}

impl Folds {
    /// A pane is unrolling or folding: the window needs frames.
    pub fn moving(&self) -> bool {
        self.sidebar.moving.is_some() || self.members.moving.is_some()
    }

    fn state(&mut self, pane: Pane) -> &mut State {
        match pane {
            Pane::Sidebar => &mut self.sidebar,
            Pane::Members => &mut self.members,
        }
    }

    #[cfg(all(test, feature = "plugins"))]
    fn get(&self, pane: Pane) -> &State {
        match pane {
            Pane::Sidebar => &self.sidebar,
            Pane::Members => &self.members,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The pointer came into an area of a pane, or left it.
    Enter(Pane, Area),
    Exit(Pane, Area),
    /// A delay started as the pointer came or went ran out; by its count.
    Due(Pane, u64),
    /// A frame while a pane unrolls or folds.
    Frame(std::time::Instant),
    /// The pin at the top of the pane was pressed.
    Pin(Pane),
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let task = match event {
        Event::Enter(pane, area) => {
            let Some(fold) = app.layout.folds.of(pane).cloned() else {
                return Task::none();
            };
            let state = app.folds.state(pane);
            state.inside |= area.bit();
            // Coming back in calls off the fold; resting on the sliver or the
            // pane unrolls it, after its delay. The rail only keeps it open.
            state.timer += 1;
            if state.open || state.pinned || area == Area::Keep {
                Task::none()
            } else {
                later(pane, state.timer, fold.open_ms)
            }
        }
        Event::Exit(pane, area) => {
            let Some(fold) = app.layout.folds.of(pane).cloned() else {
                return Task::none();
            };
            let state = app.folds.state(pane);
            state.inside &= !area.bit();
            state.timer += 1;
            if state.inside == 0 && state.open && !state.pinned {
                later(pane, state.timer, fold.close_ms)
            } else {
                Task::none()
            }
        }
        Event::Due(pane, timer) => {
            let state = app.folds.state(pane);
            if timer != state.timer || state.pinned {
                return Task::none();
            }
            let unrolls = state.inside & (Area::Sliver.bit() | Area::Panel.bit()) != 0;
            if !state.open && unrolls {
                state.open = true;
                // The unrolled pane takes the pointer from the sliver, which
                // may go without saying the pointer left it.
                state.inside = (state.inside & Area::Keep.bit()) | Area::Panel.bit();
            } else if state.open && state.inside == 0 {
                state.open = false;
            }
            Task::none()
        }
        Event::Frame(_) => Task::none(),
        Event::Pin(pane) => {
            let state = app.folds.state(pane);
            state.pinned = !state.pinned;
            // Unpinned, it stays unrolled while the pointer is on it.
            state.open = state.pinned || state.inside != 0;
            state.timer += 1;
            Task::none()
        }
    };
    show(app);
    task
}

/// Waits `ms`, then says so by `timer`.
fn later(pane: Pane, timer: u64, ms: u32) -> Task<Message> {
    if ms == 0 {
        return Task::done(Message::Fold(Event::Due(pane, timer)));
    }
    let wait = std::time::Duration::from_millis(u64::from(ms));
    Task::perform(async move { tokio::time::sleep(wait).await }, move |()| {
        Message::Fold(Event::Due(pane, timer))
    })
}

/// What the plugins ask of the panes, read with what the pointer and pins
/// did, into the layout's [`Shown`]; and the plugins told what changed.
/// Called as the window syncs and after every fold event.
pub fn show(app: &mut App) {
    // Pins plugins asked for (`ui.pin_pane`), once each.
    #[cfg(feature = "plugins")]
    {
        use yapfast_core::plugins::prefs::FoldPane;
        let pins = app
            .client
            .app
            .state
            .plugin_slots
            .as_deref_mut()
            .map(yapfast_core::plugins::slots::Slots::take_pin_acts)
            .unwrap_or_default();
        for (pane, pinned) in pins {
            let pane = match pane {
                FoldPane::Sidebar => Pane::Sidebar,
                FoldPane::Members => Pane::Members,
            };
            let state = app.folds.state(pane);
            state.pinned = pinned;
            state.open = pinned || state.inside != 0;
            state.timer += 1;
        }
    }
    let asked = asked(app);
    let reduced = app.layout.reduced_motion();
    for pane in [Pane::Sidebar, Pane::Members] {
        let ask = match pane {
            Pane::Sidebar => asked.0.clone(),
            Pane::Members => asked.1.clone(),
        };
        let state = app.folds.state(pane);
        let shown = match ask {
            Some((mut fold, pinned)) => {
                // The ask's pin, taken in as it changes (a plugin restoring
                // the pin it kept), and the person's pin after that.
                if state.asked_pin != Some(pinned) {
                    state.asked_pin = Some(pinned);
                    state.pinned = pinned;
                    state.open = pinned || state.open;
                    // A pin restored at start shows at once.
                    if pinned {
                        state.reveal = 1.0;
                    }
                }
                fold.open = state.open || state.pinned;
                fold.pinned = state.pinned;
                // Reduce motion snaps it, whatever the plugin asked.
                let ms = if reduced { 0 } else { fold.animate_ms };
                fold.reveal = state.step(fold.open, ms);
                Some(fold)
            }
            None => {
                *state = State::default();
                None
            }
        };
        match pane {
            Pane::Sidebar => app.layout.folds.sidebar = shown,
            Pane::Members => app.layout.folds.members = shown,
        }
    }
    tell(app);
}

/// A pane's fold as a plugin asked it, with the pin it asked for.
type Asked = Option<(PaneFold, bool)>;

/// Each pane a plugin folds, as it asked, with the pin it asked for.
#[cfg(feature = "plugins")]
fn asked(app: &App) -> (Asked, Asked) {
    use yapfast_core::plugins::prefs::FoldPane;
    let Some(slots) = app.client.state().plugin_slots.as_deref() else {
        return (None, None);
    };
    // A plugin whose look the person turned off on its page folds nothing,
    // as its hidden parts come back.
    let read = |pane: FoldPane| {
        slots
            .fold(pane)
            .filter(|(plugin, _)| !app.layout.plugin_looks_off.contains(&plugin.id))
            .map(|(_, fold)| {
                (
                    PaneFold {
                        width: fold.width,
                        open_ms: fold.open_ms,
                        close_ms: fold.close_ms,
                        over: fold.over,
                        unread: fold.unread,
                        voice: fold.voice,
                        server_icon: fold.server_icon,
                        pin_button: fold.pin_button,
                        shadow: fold.shadow,
                        animate_ms: fold.animate_ms,
                        open: false,
                        pinned: false,
                        reveal: 0.0,
                    },
                    fold.pinned,
                )
            })
    };
    let refused = crate::pane_fold::refused(app);
    (
        read(FoldPane::Sidebar).filter(|_| refused.0.is_none()),
        read(FoldPane::Members).filter(|_| refused.1.is_none()),
    )
}

#[cfg(not(feature = "plugins"))]
fn asked(_: &App) -> (Asked, Asked) {
    (None, None)
}

/// Why the theme keeps each pane from folding, if it does: a server tree in
/// place of the channel list, and a member list the theme hides or puts on
/// the left.
#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only a plugin folds a pane")
)]
pub fn refused(app: &App) -> (Option<&'static str>, Option<&'static str>) {
    use yapfast_core::themes::layout::{MembersSide, RailSide};
    let package = app.themes.package_layout(&app.theme.id);
    let sidebar = (package.and_then(|layout| layout.rail) == Some(RailSide::Tree))
        .then_some("the theme shows a server tree in place of the channel list");
    let members = match package.and_then(|layout| layout.members) {
        Some(MembersSide::Hidden) => Some("the theme hides the member list"),
        Some(MembersSide::Left) => Some("the theme puts the member list on the left"),
        _ => None,
    };
    (sidebar, members)
}

/// Tells the core what changed of a pane's fold (`pane_fold`), once each
/// change, and what the theme refuses, as it changes.
#[cfg_attr(
    not(feature = "plugins"),
    allow(clippy::needless_pass_by_ref_mut, reason = "only plugins are told")
)]
fn tell(app: &mut App) {
    #[cfg(feature = "plugins")]
    {
        let refused = refused(app);
        let refusals: Vec<(String, String)> =
            [(Pane::Sidebar, refused.0), (Pane::Members, refused.1)]
                .into_iter()
                .filter_map(|(pane, why)| why.map(|why| (pane.id().to_owned(), why.to_owned())))
                .collect();
        if app.client.state().fixed_panes != refusals {
            app.client
                .dispatch(yapfast_core::application::Action::FixedPanes(refusals));
        }
        let mut changed = Vec::new();
        for pane in [Pane::Sidebar, Pane::Members] {
            let now = app
                .layout
                .folds
                .of(pane)
                .map(|fold| (fold.open, fold.pinned));
            let state = app.folds.state(pane);
            match (now, state.told) {
                (None, _) => state.told = None,
                // A fold just asked for says nothing until it changes.
                (Some(now), None) => state.told = Some(now),
                (Some(now), Some(before)) if now != before => {
                    state.told = Some(now);
                    changed.push((pane, now));
                }
                _ => {}
            }
        }
        for (pane, (open, pinned)) in changed {
            app.client
                .dispatch(yapfast_core::application::Action::PaneFolded {
                    pane: pane.id().to_owned(),
                    open,
                    pinned,
                });
        }
    }
    #[cfg(not(feature = "plugins"))]
    let _ = app;
}

/// `content` with the pin at its top right: Pin keeps the pane open and
/// taking its room, Unpin lets it fold again.
pub fn with_pin<'a>(
    ctx: crate::ctx::Ctx<'a>,
    content: iced::Element<'a, Message>,
    pane: Pane,
    pinned: bool,
) -> iced::Element<'a, Message> {
    use iced::widget::{container, stack};
    let (icon, words) = if pinned {
        (crate::icons::Icon::PinOff, "Unpin")
    } else {
        (crate::icons::Icon::Pin, "Pin open")
    };
    let pin = ctx
        .look
        .icon_button(icon, words, Message::Fold(Event::Pin(pane)))
        .below();
    // In the header's height, at its right, clear of its own buttons.
    let pin = container(pin)
        .width(iced::Length::Fill)
        .height(crate::sidebar::HEADER)
        .padding(iced::Padding::ZERO.right(PIN_INSET))
        .align_x(iced::Alignment::End)
        .align_y(iced::Alignment::Center);
    stack![content, pin]
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .into()
}

/// How far in from the pane's right edge its pin stands.
const PIN_INSET: f32 = 8.0;

/// A folded pane unrolled over the chat: as far as it has unrolled of
/// `full`, its rows keeping their width (so nothing reflows as it moves), on
/// its ground with the theme's raised shadow when the plugin asked for one,
/// its pin at the top, and the pointer on it keeping it open. The member
/// list unrolls leftward, from the window's right.
pub fn unrolled<'a>(
    ctx: crate::ctx::Ctx<'a>,
    content: iced::Element<'a, Message>,
    pane: Pane,
    full: f32,
) -> iced::Element<'a, Message> {
    use iced::widget::{container, mouse_area};
    let theme = ctx.look.theme;
    let fold = ctx.layout.folds.of(pane);
    let content = match fold {
        Some(fold) if fold.pin_button => with_pin(ctx, content, pane, fold.pinned),
        _ => content,
    };
    let ground = match pane {
        Pane::Sidebar => theme.sidebar,
        Pane::Members => theme.chat,
    };
    let shadow = if fold.is_some_and(|fold| fold.shadow) {
        theme.surface_shadow("popout", crate::style::raised_shadow())
    } else {
        iced::Shadow::default()
    };
    let shown = fold.map_or(full, |fold| fold.shown(full));
    let inner = container(content).width(full).height(iced::Length::Fill);
    let panel = container(inner)
        .width(shown)
        .height(iced::Length::Fill)
        .align_x(match pane {
            Pane::Sidebar => iced::Alignment::Start,
            Pane::Members => iced::Alignment::End,
        })
        .clip(true)
        .style(move |_| iced::widget::container::Style {
            background: Some(ground.into()),
            shadow,
            ..Default::default()
        });
    mouse_area(panel)
        .on_enter(Message::Fold(Event::Enter(pane, Area::Panel)))
        .on_exit(Message::Fold(Event::Exit(pane, Area::Panel)))
        .into()
}

/// Frames while a pane unrolls or folds, to draw it on its way.
pub fn subscription(app: &App) -> Option<iced::Subscription<Message>> {
    app.folds
        .moving()
        .then(|| iced::window::frames().map(|at| Message::Fold(Event::Frame(at))))
}

/// The count of a pane's last delay, for tests to run it out.
#[cfg(all(test, feature = "plugins"))]
pub fn timer(app: &App, pane: Pane) -> u64 {
    app.folds.get(pane).timer
}
