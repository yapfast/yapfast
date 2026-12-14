//! A plugin's tab strip over (or under) the conversation (`ui.set_tabs`,
//! `Slot::Tabs`): a browser's tabs in Yapfast's own look. The plugin lists
//! the tabs; the window draws them, scrolls them, lights the open one, closes
//! on the X or a middle click, reorders by drag, numbers them for keybinds
//! and tells the plugin what the person did (`tab_select`, `tab_close`,
//! `tab_reorder`, `tab_add`). A right click opens the plugin's rows on the
//! `tab` menu target.

use iced::{
    Element, Length, Point, Task,
    widget::{Space, column, container, mouse_area, row, text, tooltip},
};
use yapfast_core::plugins::prefs::{Numbers, StripPlace, Tab, TabStrip};
use yapfast_core::plugins::ui::PluginName;
use yapfast_core::plugins::{Input, TabAct};

use crate::app::{App, Message};
use crate::controls::{self, RAIL_COUNT, count_badge};
use crate::ctx::Ctx;
use crate::elide::elide;
use crate::fonts::{BOLD, MEDIUM};
use crate::pictures::Icon;
use crate::style::rounded;
use crate::widgets::{Drags, Pic, RightPress, scroll_view};

/// The strip's height, as the original's 32 px strip with its tabs; the
/// bookmarks row under it is lower.
pub const HEIGHT: f32 = 32.0;
const TAB_HEIGHT: f32 = 26.0;
const BOOKMARKS_HEIGHT: f32 = 28.0;
const PILL_HEIGHT: f32 = 22.0;
/// The most a tab grows to at 100 percent: a tab is as wide as its icon and
/// name, and a long name is cut with an ellipsis at this width.
const TAB_MAX: f32 = 200.0;
/// The gap between a tab's parts.
const INNER_GAP: f32 = 6.0;
/// A tab's padding on its right, when it has words.
const END_PAD: f32 = 4.0;
const GAP: f32 = 4.0;
const PAD: f32 = 8.0;
const ICON: u32 = 18;
const AVATAR: f32 = 18.0;
const CLOSE: f32 = 20.0;
const CLOSE_GLYPH: u32 = 12;
const DOT: f32 = 8.0;

/// What the person is doing with the strip: the tab under the pointer, and
/// a drag in progress.
#[derive(Debug, Default)]
pub struct Tabs {
    pub pointed: Option<String>,
    dragging: Option<Drag>,
}

/// A tab being dragged: which, from where, where the pointer is, and where
/// the strip's left edge was when the drag began.
#[derive(Clone, Debug)]
struct Drag {
    id: String,
    from: usize,
    at: Point,
    left: f32,
}

#[derive(Clone, Debug)]
pub enum Event {
    Point(String, bool),
    Select(String, bool),
    Close(String),
    Add,
    Drag(String, usize, f32, Point, Point),
    DragAt(Point),
    Drop,
    CancelDrag,
    Menu(String),
}

/// The strip the window shows, with its plugin, when a plugin set one.
fn strip<'a>(ctx: Ctx<'a>) -> Option<(&'a PluginName, &'a TabStrip)> {
    ctx.state
        .plugin_slots
        .as_deref()?
        .tabs()
        .filter(|(_, strip)| !strip.is_empty())
}

/// Whether a strip shows at `place`.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the window's tests and yplug read the strip's state"
    )
)]
pub fn shown(app: &App, place: StripPlace) -> bool {
    strip(app.ctx()).is_some_and(|(_, strip)| strip.place == place)
}

/// How tall the strip at `place` is, for the window's geometry.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the window's tests and yplug read the strip's state"
    )
)]
pub fn height(app: &App, place: StripPlace) -> f32 {
    match strip(app.ctx()) {
        Some((_, strip)) if strip.place == place => {
            HEIGHT
                + if strip.bookmarks.is_empty() {
                    0.0
                } else {
                    BOOKMARKS_HEIGHT
                }
        }
        _ => 0.0,
    }
}

/// The most one tab grows to: the strip's percent of [`TAB_MAX`].
fn tab_max(strip: &TabStrip) -> f32 {
    TAB_MAX * f32::from(strip.width_percent) / 100.0
}

/// How wide `words` set, in the tab's own type.
fn words_width(ctx: Ctx<'_>, words: &str) -> f32 {
    use iced::advanced::{
        graphics::text::Paragraph,
        text::{self, LineHeight, Paragraph as _, Shaping, Wrapping},
    };
    let theme = ctx.look.theme;
    Paragraph::with_text(text::Text {
        content: words,
        bounds: iced::Size::new(f32::INFINITY, f32::INFINITY),
        size: theme.header_size(14.0).into(),
        line_height: LineHeight::default(),
        font: theme.font("body", MEDIUM),
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::Advanced,
        wrapping: Wrapping::None,
    })
    .min_width()
}

/// How wide one tab is, for the drag's slots: what its parts add up to, up
/// to the strip's most. The tab itself lays out by its content.
fn tab_width(ctx: Ctx<'_>, strip: &TabStrip, tab: &Tab) -> f32 {
    let (unread, mentions) = marks(ctx, tab);
    let badge = RAIL_COUNT.height - 2.0 + INNER_GAP;
    let mark = if mentions > 0 {
        let words = count_badge(mentions).chars().count() as f32;
        INNER_GAP + (words * 7.0 + RAIL_COUNT.pad * 2.0).max(RAIL_COUNT.height)
    } else if unread && !tab.active {
        INNER_GAP + DOT
    } else {
        0.0
    };
    let numbered = |side: Numbers| {
        if strip.numbers == side { badge } else { 0.0 }
    };
    let mut width = PAD + numbered(Numbers::Left) + ICON as f32 + mark;
    if tab.compact {
        return width + PAD;
    }
    width += INNER_GAP + words_width(ctx, &tab.label) + numbered(Numbers::Right) + END_PAD;
    if strip.close_buttons && tab.closable {
        width += INNER_GAP + CLOSE;
    }
    width.min(tab_max(strip))
}

/// The strip at `place`, or nothing: the tabs' row, scrolling sideways when
/// they outgrow the window, with the plus button after them, and the
/// bookmarks' row under it.
pub fn view<'a>(ctx: Ctx<'a>, tabs: &'a Tabs, place: StripPlace) -> Option<Element<'a, Message>> {
    let (plugin, strip) = strip(ctx)?;
    if strip.place != place {
        return None;
    }
    let theme = ctx.look.theme;
    let mut tabs_row = row![].spacing(GAP).align_y(iced::Alignment::Center);
    let dragging = tabs.dragging.as_ref();
    let drop_at = dragging.and_then(|drag| drop_index(ctx, drag, strip));
    for (index, tab) in strip.tabs.iter().enumerate() {
        // The drop's mark: a bar in the accent before the slot the tab
        // would take.
        if drop_at == Some(index) && dragging.is_some_and(|drag| drag.from != index) {
            tabs_row = tabs_row.push(drop_mark(theme));
        }
        tabs_row = tabs_row.push(tab_view(ctx, tabs, plugin, strip, index, tab));
    }
    if drop_at == Some(strip.tabs.len()) {
        tabs_row = tabs_row.push(drop_mark(theme));
    }
    if strip.add_button {
        let add = ctx
            .look
            .icon_button(
                Icon::Plus,
                format!(
                    "New tab \u{b7} {}",
                    crate::plugin_slots::credit_line(&plugin.name)
                ),
                Message::PluginTabs(Event::Add),
            )
            .size(CLOSE + 6.0, ICON)
            .below();
        tabs_row = tabs_row.push(add);
    }
    // Across, with the kit's thin bar, as every list of Yapfast's scrolls.
    let tabs_row = scroll_view(
        container(tabs_row)
            .padding(iced::Padding::ZERO.left(PAD).right(PAD))
            .height(HEIGHT)
            .align_y(iced::Alignment::Center),
    )
    .across()
    .width(Length::Fill)
    .height(HEIGHT)
    .style(crate::style::scrollbar(theme));
    let mut strip_view = column![tabs_row].width(Length::Fill);
    if !strip.bookmarks.is_empty() {
        let mut pills = row![].spacing(GAP).align_y(iced::Alignment::Center);
        for bookmark in &strip.bookmarks {
            pills = pills.push(bookmark_view(ctx, tabs, plugin, bookmark));
        }
        let pills = scroll_view(
            container(pills)
                .padding(iced::Padding::ZERO.left(PAD).right(PAD))
                .height(BOOKMARKS_HEIGHT)
                .align_y(iced::Alignment::Center),
        )
        .across()
        .width(Length::Fill)
        .height(BOOKMARKS_HEIGHT)
        .style(crate::style::scrollbar(theme));
        strip_view = strip_view.push(pills);
    }
    // The strip sits on the chat's ground, with the header's line under it
    // (or over it, under the composer), so a theme colours it as the
    // header.
    let ground = theme.chat;
    let edge = theme.edge;
    let line = container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(move |_| crate::style::fill(edge));
    let body = container(strip_view)
        .width(Length::Fill)
        .style(move |_| crate::style::fill(ground));
    Some(match place {
        StripPlace::Top => column![body, line].width(Length::Fill).into(),
        StripPlace::Bottom => column![line, body].width(Length::Fill).into(),
    })
}

/// Where the dragged tab would land: the slot whose left edge the pointer
/// is nearest, among the strip's tabs.
fn drop_index(ctx: Ctx<'_>, drag: &Drag, strip: &TabStrip) -> Option<usize> {
    let mut left = drag.left;
    let x = drag.at.x;
    for (index, tab) in strip.tabs.iter().enumerate() {
        let width = tab_width(ctx, strip, tab) + GAP;
        if x < left + width / 2.0 {
            return Some(index);
        }
        left += width;
    }
    Some(strip.tabs.len())
}

/// The widths the strip's tabs take, in order, for the window's tests.
#[cfg(test)]
pub fn widths(app: &App) -> Vec<f32> {
    let ctx = app.ctx();
    strip(ctx)
        .map(|(_, strip)| {
            strip
                .tabs
                .iter()
                .map(|tab| tab_width(ctx, strip, tab))
                .collect()
        })
        .unwrap_or_default()
}

/// The most a tab grows to, for the window's tests.
#[cfg(test)]
pub fn most(app: &App) -> f32 {
    strip(app.ctx()).map_or(0.0, |(_, strip)| tab_max(strip))
}

fn drop_mark<'a>(theme: &crate::theme::Theme) -> Element<'a, Message> {
    let accent = theme.accent;
    container(Space::new())
        .width(2)
        .height(TAB_HEIGHT - 6.0)
        .style(move |_| rounded(accent, 1.0))
        .into()
}

/// The room a tab stands for, when the window lists it.
fn room<'a>(ctx: Ctx<'a>, tab: &Tab) -> Option<&'a yapfast_core::chat::ChatRoom> {
    let room = tab.room.as_deref()?;
    ctx.state
        .rooms
        .iter()
        .find(|held| held.id == room)
        .map(|room| &**room)
}

/// A tab's face: its own icon or picture when the plugin gave one, else the
/// room's (a DM's avatar, a voice channel's speaker, a channel's hash).
fn face<'a>(
    ctx: Ctx<'a>,
    plugin: &PluginName,
    tab: &Tab,
    ink: iced::Color,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    if let Some(icon) = tab.icon.as_deref() {
        if icon.starts_with("https://") {
            let at = crate::plugin_tree::image_key(&plugin.id, icon);
            if let Some(Some(handle)) = ctx.plugin_kept.images.get(&at) {
                return Pic::new(handle.clone(), iced::Size::new(AVATAR, AVATAR))
                    .radius(theme.radius(AVATAR / 2.0))
                    .into();
            }
            if let Some(handle) = ctx.picture(icon, AVATAR as u32, AVATAR as u32, true) {
                return Pic::new(handle, iced::Size::new(AVATAR, AVATAR))
                    .radius(theme.radius(AVATAR / 2.0))
                    .into();
            }
        } else if let Some(icon) = crate::plugin_tree::kit_icon(icon) {
            return ctx.look.glyph(icon, ICON, ink).into();
        }
    }
    let Some(room) = room(ctx, tab) else {
        return ctx.look.glyph(Icon::Hash, ICON, ink).into();
    };
    if room.direct {
        if let Some(handle) = room
            .avatar
            .as_deref()
            .and_then(|url| ctx.picture(url, AVATAR as u32, AVATAR as u32, true))
        {
            return Pic::new(handle, iced::Size::new(AVATAR, AVATAR))
                .radius(AVATAR / 2.0)
                .into();
        }
        return ctx.look.glyph(Icon::Dm, ICON, ink).into();
    }
    let icon = if room.voice {
        Icon::Voice
    } else if room.locked {
        Icon::HashLock
    } else {
        Icon::Hash
    };
    ctx.look.glyph(icon, ICON, ink).into()
}

/// A tab's unread dot and mention count: the plugin's say, else the room's.
fn marks<'a>(ctx: Ctx<'a>, tab: &Tab) -> (bool, u64) {
    let room = room(ctx, tab);
    let unread = tab
        .unread
        .unwrap_or_else(|| room.is_some_and(|room| room.unread > 0 && !room.muted));
    let mentions = tab
        .mentions
        .map_or_else(|| room.map_or(0, |room| room.mentions), u64::from);
    (unread, mentions)
}

fn mention_pill<'a>(theme: &crate::theme::Theme, count: u64) -> Element<'a, Message> {
    let ground = theme.danger;
    let ink = theme.on_danger;
    let words = count_badge(count);
    let radius = RAIL_COUNT.height / 2.0;
    let mut pill = container(
        text(words.clone())
            .size(RAIL_COUNT.size)
            .font(BOLD)
            .color(ink)
            .wrapping(text::Wrapping::None),
    )
    .padding([0.0, RAIL_COUNT.pad])
    .height(RAIL_COUNT.height)
    .align_x(iced::Alignment::Center)
    .align_y(iced::Alignment::Center);
    if words.chars().count() < 2 {
        pill = pill.width(RAIL_COUNT.height);
    }
    pill.style(move |_| rounded(ground, radius)).into()
}

fn unread_dot<'a>(colour: iced::Color) -> Element<'a, Message> {
    container(Space::new())
        .width(DOT)
        .height(DOT)
        .style(move |_| rounded(colour, DOT / 2.0))
        .into()
}

fn number_badge<'a>(theme: &crate::theme::Theme, number: usize) -> Element<'a, Message> {
    let ground = theme.raised;
    let ink = theme.secondary;
    let radius = theme.radius(4.0);
    container(
        text(number.to_string())
            .size(RAIL_COUNT.size - 1.0)
            .font(MEDIUM)
            .color(ink),
    )
    .width(RAIL_COUNT.height - 2.0)
    .height(RAIL_COUNT.height - 2.0)
    .align_x(iced::Alignment::Center)
    .align_y(iced::Alignment::Center)
    .style(move |_| rounded(ground, radius))
    .into()
}

/// One tab: the number badge, the face, the words, the dot or mention
/// count, the close button; lit while open, washed under the pointer.
fn tab_view<'a>(
    ctx: Ctx<'a>,
    tabs: &'a Tabs,
    plugin: &'a PluginName,
    strip: &'a TabStrip,
    index: usize,
    tab: &'a Tab,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let pointed = tabs.pointed.as_deref() == Some(tab.id.as_str());
    let dragged = tabs.dragging.as_ref().is_some_and(|drag| drag.id == tab.id);
    let width = tab_width(ctx, strip, tab);
    let (unread, mentions) = marks(ctx, tab);
    let ink = if tab.active || unread || mentions > 0 {
        theme.text
    } else {
        theme.secondary
    };
    let ink = tab.colour.map_or(ink, crate::style::hex);
    let mut inner = row![].spacing(INNER_GAP).align_y(iced::Alignment::Center);
    if strip.numbers == Numbers::Left && index < 9 {
        inner = inner.push(number_badge(theme, index + 1));
    }
    inner = inner.push(face(ctx, plugin, tab, ink));
    if !tab.compact {
        // The words, as wide as they are up to the tab's most, so the dot
        // or count follows the name and the tab hugs its content.
        inner = inner.push(
            elide(tab.label.clone())
                .size(theme.header_size(14.0))
                .font(theme.font("body", MEDIUM))
                .color(ink),
        );
        if mentions > 0 {
            inner = inner.push(mention_pill(theme, mentions));
        } else if unread && !tab.active {
            inner = inner.push(unread_dot(ink));
        }
        if strip.numbers == Numbers::Right && index < 9 {
            inner = inner.push(number_badge(theme, index + 1));
        }
        // The X on every tab, as the original's, so a tab doesn't change
        // width as the pointer passes and no gap is held for it.
        if strip.close_buttons && tab.closable {
            let close = ctx
                .look
                .icon_button(
                    Icon::X,
                    format!(
                        "Close tab \u{b7} {}",
                        crate::plugin_slots::credit_line(&plugin.name)
                    ),
                    Message::PluginTabs(Event::Close(tab.id.clone())),
                )
                .size(CLOSE, CLOSE_GLYPH)
                .ink(ink)
                .below();
            inner = inner.push(close);
        }
    } else if mentions > 0 {
        inner = inner.push(mention_pill(theme, mentions));
    } else if unread && !tab.active {
        inner = inner.push(unread_dot(ink));
    }
    // The open tab on the raised ground with the accent under it; the
    // others bare, washed under the pointer.
    let raised = theme.raised;
    let hover = theme.hover;
    let accent = theme.accent;
    let radius = theme.radius(6.0);
    let active = tab.active;
    let shell = container(inner)
        .max_width(tab_max(strip))
        .height(TAB_HEIGHT)
        .padding(
            iced::Padding::ZERO
                .left(PAD)
                .right(if tab.compact { PAD } else { END_PAD }),
        )
        .align_y(iced::Alignment::Center)
        .style(move |_| {
            let mut style = if active {
                rounded(raised, radius)
            } else if pointed && !dragged {
                rounded(hover, radius)
            } else {
                rounded(iced::Color::TRANSPARENT, radius)
            };
            if active {
                style.border = iced::Border {
                    color: accent,
                    width: 1.0,
                    radius: radius.into(),
                };
            }
            if dragged {
                style.background = Some(crate::style::faded(raised, 0.5).into());
            }
            style
        });
    let id = tab.id.clone();
    let hover_area = mouse_area(shell)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_enter(Message::PluginTabs(Event::Point(id.clone(), true)))
        .on_exit(Message::PluginTabs(Event::Point(id.clone(), false)))
        .on_middle_press(Message::PluginTabs(Event::Close(id.clone())));
    let tracking = tabs.dragging.is_some();
    let drag_id = id.clone();
    let tile: Element<'a, Message> = Drags::new(hover_area)
        .click(Message::PluginTabs(Event::Select(id.clone(), false)))
        .drag_at(move |at, grab| {
            Message::PluginTabs(Event::Drag(drag_id.clone(), index, width, at, grab))
        })
        .tracking(tracking, |_| Message::Nothing)
        .into();
    let menu_id = id;
    let tile: Element<'a, Message> = RightPress::new(tile, move |_| {
        Message::PluginTabs(Event::Menu(menu_id.clone()))
    })
    .into();
    if tracking {
        return tile;
    }
    let tip = tab.tooltip.clone().unwrap_or_else(|| tab.label.clone());
    let tip = if tab.compact || tab.tooltip.is_some() || tab.label.chars().count() > 18 {
        tip
    } else {
        return tile;
    };
    tooltip(tile, controls::tip(theme, tip), tooltip::Position::Bottom)
        .gap(4)
        .snap_within_viewport(true)
        .into()
}

/// One bookmark: a low pill with the face, the words and the unread dot.
fn bookmark_view<'a>(
    ctx: Ctx<'a>,
    tabs: &'a Tabs,
    plugin: &'a PluginName,
    bookmark: &'a Tab,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let pointed = tabs.pointed.as_deref() == Some(bookmark.id.as_str());
    let (unread, mentions) = marks(ctx, bookmark);
    let ink = bookmark.colour.map_or(theme.secondary, crate::style::hex);
    let mut inner = row![face(ctx, plugin, bookmark, ink)]
        .spacing(5)
        .align_y(iced::Alignment::Center);
    if !bookmark.compact && !bookmark.label.is_empty() {
        inner = inner.push(
            elide(bookmark.label.clone())
                .size(theme.header_size(12.0))
                .font(theme.font("body", MEDIUM))
                .color(ink),
        );
    }
    if mentions > 0 {
        inner = inner.push(mention_pill(theme, mentions));
    } else if unread {
        inner = inner.push(unread_dot(theme.text));
    }
    let raised = theme.raised;
    let hover = theme.hover;
    let radius = theme.radius(PILL_HEIGHT / 2.0);
    let shell = container(inner)
        .height(PILL_HEIGHT)
        .padding(iced::Padding::ZERO.left(PAD).right(PAD))
        .align_y(iced::Alignment::Center)
        .style(move |_| rounded(if pointed { hover } else { raised }, radius));
    let id = bookmark.id.clone();
    let tile: Element<'a, Message> = mouse_area(shell)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_enter(Message::PluginTabs(Event::Point(id.clone(), true)))
        .on_exit(Message::PluginTabs(Event::Point(id.clone(), false)))
        .on_press(Message::PluginTabs(Event::Select(id.clone(), true)))
        .into();
    let menu_id = id;
    let tile: Element<'a, Message> = RightPress::new(tile, move |_| {
        Message::PluginTabs(Event::Menu(menu_id.clone()))
    })
    .into();
    match &bookmark.tooltip {
        Some(tip) => tooltip(
            tile,
            controls::tip(theme, tip.clone()),
            tooltip::Position::Bottom,
        )
        .gap(4)
        .snap_within_viewport(true)
        .into(),
        None => tile,
    }
}

/// The plugin whose strip shows, for its inputs.
fn owner(app: &App) -> Option<String> {
    strip(app.ctx()).map(|(plugin, _)| plugin.id.clone())
}

/// Hands the plugin what the person did on its strip.
fn tell(app: &mut App, act: TabAct) {
    let Some(plugin) = owner(app) else {
        return;
    };
    app.client
        .dispatch(yapfast_core::application::Action::PluginInput(Input::Tab {
            plugin,
            act,
        }));
    app.dirty = true;
}

/// What's done on the strip.
pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Point(id, entered) => {
            crate::app::point(&mut app.plugin_tabs.pointed, id, entered);
            Task::none()
        }
        Event::Select(id, bookmark) => {
            // The room opens at once, as the strip said, so the switch is
            // as quick as the sidebar's; the plugin hears of it too.
            let opens = strip(app.ctx()).and_then(|(_, strip)| {
                strip
                    .opens_rooms
                    .then(|| strip.tab(&id).and_then(|tab| tab.room.clone()))
                    .flatten()
            });
            if let Some(room) = opens
                && app.client.state().selected.as_deref() != Some(room.as_str())
            {
                app.client
                    .dispatch(yapfast_core::application::Action::Open(room));
            }
            tell(app, TabAct::Select { id, bookmark });
            app.sync()
        }
        Event::Close(id) => {
            tell(app, TabAct::Close { id });
            Task::none()
        }
        Event::Add => {
            tell(app, TabAct::Add);
            Task::none()
        }
        Event::Drag(id, from, width, at, grab) => {
            // The strip's left edge, from where the tab was grabbed: the
            // tab's left less the tabs before it.
            let ctx = app.ctx();
            let before: f32 = strip(ctx)
                .map(|(_, strip)| {
                    strip
                        .tabs
                        .iter()
                        .take(from)
                        .map(|tab| tab_width(ctx, strip, tab) + GAP)
                        .sum()
                })
                .unwrap_or_default();
            // The tab's own width is the strip's to know; the drag keeps
            // the pointer and the strip's edge.
            let _ = width;
            app.plugin_tabs.dragging = Some(Drag {
                id,
                from,
                at,
                left: at.x - grab.x - before,
            });
            Task::none()
        }
        Event::DragAt(at) => {
            if let Some(drag) = &mut app.plugin_tabs.dragging {
                drag.at = at;
            }
            Task::none()
        }
        Event::CancelDrag => {
            app.plugin_tabs.dragging = None;
            Task::none()
        }
        Event::Drop => {
            let Some(drag) = app.plugin_tabs.dragging.take() else {
                return Task::none();
            };
            let ctx = app.ctx();
            let to = strip(ctx).and_then(|(_, strip)| drop_index(ctx, &drag, strip));
            if let Some(to) = to {
                // Dropped past itself: the slot after the tab's own counts
                // the tab's leaving.
                let to = if to > drag.from { to - 1 } else { to };
                if to != drag.from {
                    tell(app, TabAct::Reorder { id: drag.id, to });
                }
            }
            Task::none()
        }
        Event::Menu(id) => {
            if owner(app).is_none() {
                return Task::none();
            }
            crate::plugins_ui::open_rows_menu(app, yapfast_core::plugins::ui::Target::Tab, &id)
        }
    }
}

/// The window's pointer while a tab is dragged, as the rail follows its
/// own drag.
pub fn drag_subscription(app: &App) -> Option<iced::Subscription<Message>> {
    app.plugin_tabs.dragging.as_ref()?;
    Some(iced::event::listen_with(|event, _, _| {
        let event = match event {
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                Event::DragAt(position)
            }
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                Event::Drop
            }
            iced::Event::Mouse(iced::mouse::Event::CursorLeft)
            | iced::Event::Window(iced::window::Event::Unfocused)
            | iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }) => Event::CancelDrag,
            _ => return None,
        };
        Some(Message::PluginTabs(event))
    }))
}
