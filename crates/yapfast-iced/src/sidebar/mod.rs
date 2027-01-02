//! The sidebar beside the rail, with its Discord look: on the DM home the
//! search field, Friends and Requests, the "Direct Messages" heading and
//! each DM with its person's presence and what they're up to; in a server
//! its name (which opens its menu), then its channels under their
//! categories, which fold, with who is in each voice channel under it. The
//! list is virtualized: only rows near its viewport are built.

use std::collections::HashMap;

use crate::widgets::scroll_view;
use iced::{
    Alignment, Color, Element, Length, Padding, Point, Task,
    widget::{Space, column, container, row, stack},
};
use yapfast_core::application::{Action, DmScreen, MenuChoice, Navigation};

use crate::{
    app::{App, Message, key},
    controls::{self},
    style::{corners, rounded, scrollbar},
    sync::MARGIN,
    sync::Scroll,
    widgets::Rows,
};

pub(crate) mod boosts;
mod channels;
mod dms;
mod fold;
mod rows;
mod top;
pub mod tree;
mod unreads;
pub(crate) mod voice;

pub(crate) use channels::listed_row_face;
pub use rows::{Room, SideHeader, SideRow, VOICE_SHOWN, room_icon, side_header, sidebar};

/// The sidebar: its header and rows, its viewport, what's dragged in it,
/// and the filters typed into it and into Browse Channels.
pub struct Sidebar {
    pub header: SideHeader,
    pub rows: Vec<SideRow>,
    pub(crate) folding: Option<Folding>,
    pub scroll: crate::sync::Scroll,
    /// The regular list follows navigation. The combined tree has one position.
    scroll_in: Option<Navigation>,
    scroll_offsets: HashMap<Option<Navigation>, f32>,
    scroll_revision: u64,
    /// The busy voice channel's card under the pointer was put away by a
    /// click or its menu, until the pointer leaves the row.
    pub voice_card_off: bool,
    /// The rows' places to drag a channel or category among, and the drag
    /// going on.
    pub places: crate::arrange::Places,
    pub arranging: Option<crate::arrange::Arranging>,
    /// Someone being dragged from a voice channel to another.
    pub moving_person: Option<crate::arrange::Moving>,
    /// The width the sidebar had as its edge was pressed, while it's
    /// dragged.
    pub drag: Option<f32>,
    /// The DM search's filter, and where the rail went last, so the filter
    /// goes when it goes elsewhere.
    pub filter: String,
    pub filtered_in: Option<yapfast_core::application::Navigation>,
    /// Browse Channels' search.
    pub browse_filter: String,
    /// A theme's server tree: its rows, the row the keys are on while it
    /// has them, whether that row is outlined (once a key moved it), the
    /// press that gave it the keys, and the place and channel the window
    /// was last seen in, which it opens the way to as they change.
    pub tree: Vec<tree::TreeRow>,
    pub tree_cursor: Option<String>,
    pub tree_ring: bool,
    pub tree_press: Option<Point>,
    pub tree_seen: Option<(Navigation, Option<String>)>,
    /// The header's server's boosts dialog is open, from its Server Boosts
    /// row or its dropdown's Server Boost.
    pub boosts_open: bool,
}

/// Only the rooms that actually leave are kept. Unread and selected rooms
/// can stay in a folded category, interleaved with those that leave.
pub(crate) struct Folding {
    pub started: std::time::Instant,
    leaving: Vec<(usize, SideRow)>,
    entering: Vec<usize>,
}

impl Folding {
    fn between(old: Vec<SideRow>, new: &[SideRow]) -> Option<Self> {
        let mut leaving = Vec::new();
        let mut entering = Vec::new();
        let mut next = 0;
        let closing = old.len() > new.len();
        if old.len() == new.len() {
            return None;
        }
        for row in old {
            if closing
                && let SideRow::Room(room) = &row
                && !matches!(new.get(next), Some(SideRow::Room(other)) if other.id == room.id)
            {
                leaving.push((next, row));
                continue;
            }
            if !closing {
                while let Some(SideRow::Room(room)) = new.get(next) {
                    if matches!(&row,SideRow::Room(other) if other.id==room.id) {
                        break;
                    }
                    entering.push(next);
                    next += 1;
                }
            }
            next += 1;
        }
        if !closing {
            entering.extend(next..new.len());
        }
        Some(Self {
            started: std::time::Instant::now(),
            leaving,
            entering,
        })
    }
}

/// The sidebar beside the rail.
pub fn view<'a>(sidebar: &'a Sidebar, cx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    View { s: sidebar, cx }.sidebar_view()
}

/// The sidebar folded to a sliver by a plugin (`ui.fold_panes`): each row's
/// icon at its place, the pointer on it unrolling the list.
pub fn sliver_view<'a>(
    sidebar: &'a Sidebar,
    cx: crate::ctx::Ctx<'a>,
    fold: &'a crate::pane_fold::PaneFold,
) -> Element<'a, Message> {
    View { s: sidebar, cx }.sliver_view(fold)
}

/// A theme's server tree, in the sidebar under its header.
pub fn tree_view<'a>(sidebar: &'a Sidebar, cx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    View { s: sidebar, cx }.tree_view()
}

/// The sidebar's header alone: over a theme's server tree, Slint keeps it
/// above the tree.
pub fn header_view<'a>(sidebar: &'a Sidebar, cx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    View { s: sidebar, cx }.side_header_view()
}

/// The sidebar's view: its rows and what's dragged in it, and the view
/// context.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub(crate) s: &'a Sidebar,
    pub(crate) cx: crate::ctx::Ctx<'a>,
}

impl Sidebar {
    pub fn new(height: f32) -> Self {
        Self {
            header: SideHeader::default(),
            rows: Vec::new(),
            folding: None,
            scroll: crate::sync::Scroll::new(height),
            scroll_in: Some(Navigation::DirectMessages),
            scroll_offsets: HashMap::new(),
            scroll_revision: 0,
            voice_card_off: false,
            places: Default::default(),
            arranging: None,
            moving_person: None,
            drag: None,
            filter: String::new(),
            filtered_in: None,
            browse_filter: String::new(),
            tree: Vec::new(),
            tree_cursor: None,
            tree_ring: false,
            tree_press: None,
            tree_seen: None,
            boosts_open: false,
        }
    }

    pub(crate) fn follow_scroll(&mut self, navigation: &Navigation, tree: bool) {
        let next = (!tree).then_some(navigation);
        if self.scroll_in.as_ref() == next {
            return;
        }
        let previous = std::mem::replace(&mut self.scroll_in, next.cloned());
        if self.scroll.offset > 0.0 {
            self.scroll_offsets.insert(previous, self.scroll.offset);
        }
        self.scroll.offset = self.scroll_offsets.remove(&self.scroll_in).unwrap_or(0.0);
        self.scroll_revision = self.scroll_revision.wrapping_add(1);
    }

    fn scroll_list<'a>(
        &self,
        id: &'static str,
        rows: impl Into<Element<'a, Message>>,
    ) -> crate::widgets::ScrollView<'a, Message> {
        scroll_view(rows).positioned_vertical_viewport(
            id,
            self.scroll_revision,
            self.scroll.offset,
            |revision, offset, height| {
                Message::Side(Event::Scrolled(revision, Scroll { offset, height }))
            },
        )
    }
}

impl Sidebar {
    /// The rows that aren't the dragged one's kind dim: all of them under
    /// a category, and voice and text channels under each other; while
    /// someone is dragged, all but the voice channels they may drop on.
    pub fn arrange_dimmed(&self, room: Option<&str>, voice: bool) -> bool {
        if let Some(moving) = &self.moving_person {
            return !room.is_some_and(|room| moving.targets.contains(room));
        }
        self.arranging
            .as_ref()
            .is_some_and(|arranging| arranging.category || voice != arranging.voice)
    }

    /// Whether someone dragged would drop on this voice channel.
    pub fn move_aimed(&self, room: &str) -> bool {
        self.moving_person.as_ref().is_some_and(|moving| {
            moving.hovered.as_deref() == Some(room) && moving.targets.contains(room)
        })
    }

    /// A drag of either kind is on, and the rows follow it.
    pub fn dragging(&self) -> bool {
        self.arranging.is_some() || self.moving_person.is_some()
    }

    /// Whether the line showing where the dragged row would land is at the
    /// row at `place`, and whether below it (dragged down) or above.
    pub fn drop_line(&self, place: Option<usize>) -> Option<bool> {
        let arranging = self.arranging.as_ref()?;
        let place = place?;
        (arranging.hovered == Some(place)
            && place != arranging.dragged
            && arranging.droppable.get(place) == Some(&true))
        .then_some(place > arranging.dragged)
    }

    /// How tall the sidebar's top is over its list: the header (taller
    /// with a banner), the boost goal and the events row.
    /// Where the list of rows starts and ends in the window, `above` the
    /// content's top: under the header, as tall as its viewport.
    pub fn list_span(&self, above: f32) -> (f32, f32) {
        let top = above + self.top_height();
        (top, top + self.scroll.height)
    }

    pub fn top_height(&self) -> f32 {
        let head = &self.header;
        if head.server.is_none() {
            return HEADER;
        }
        HEADER
            + if head.banner.is_some() { BANNER } else { 0.0 }
            + if head.boosts.is_some() {
                BOOST_ROW
            } else {
                0.0
            }
            + links(head)
    }
}

/// The sidebar's width, as its Discord look sets it.
pub const WIDTH: f32 = 304.0;
/// The least and the most its edge drags it to.
const LEAST: f32 = 180.0;
const MOST: f32 = 380.0;

/// The sidebar's width: as its edge was dragged, else [`WIDTH`].
pub fn width(layout: &crate::layout::Layout, theme: &crate::theme::Theme) -> f32 {
    layout
        .sidebar_width
        .or(layout.plugin_sidebar_width)
        .or(theme.spacing().sidebar_width)
        .map_or(WIDTH, |width| width.clamp(LEAST, MOST))
}

/// `width` within what the sidebar may take: 180 to 380 px, and no more
/// than leaves the conversation 420 px.
fn room(app: &App, width: f32) -> f32 {
    let package = app.themes.package_layout(&app.theme.id);
    let navigation = crate::conversation::right_rail(package, app.themes.chrome(&app.theme.id));
    let beside = app.window.width - crate::conversation::chat_right(app) - navigation;
    let most =
        app.window.width - crate::rail::themed_width(package) - crate::thread::CHAT_KEPT - beside;
    width.clamp(LEAST, most.clamp(LEAST, MOST))
}
/// Its header, the line under it included.
pub const HEADER: f32 = crate::header::HEIGHT + 1.0;
/// A channel's row, a DM's, a category's heading, someone in a voice
/// channel, and the gap after each row.
pub const ROW: f32 = 32.0;

/// A channel row's height: a plugin's, while one sets it, else [`ROW`].
#[cfg(test)]
pub fn channel_row() -> f32 {
    #[cfg(feature = "plugins")]
    if let Some(height) = crate::plugins_ui::channel_row() {
        return height;
    }
    ROW
}
const DM_ROW: f32 = 42.0;
/// The Friends and Requests rows, taller than a channel's.
const NAV_ROW: f32 = 38.0;

/// A link row's height (Friends and Requests `tall`, Browse Channels not),
/// as it's drawn and measured: Discord's whatever a theme's channels take.
pub(crate) fn link_height(tall: bool) -> f32 {
    if tall { NAV_ROW } else { ROW }
}
/// A row's corners.
const ROW_RADIUS: f32 = 6.0;
const HEADING: f32 = 38.0;
/// A row's own small button: a voice channel's Open chat, a category's "+".
const CHAT_BUTTON: f32 = 24.0;
const PERSON: f32 = 30.0;
pub(crate) const GAP: f32 = 2.0;
/// The space the list leaves after its last row.
const END: f32 = 12.0;
/// The list's inset from the sidebar's sides.
const INSET: f32 = 8.0;
/// The search field's id, and the list's.
pub const FILTER: &str = "sidebar-filter";
pub const LIST: &str = "sidebar-list";
/// How much taller the header is with the server's banner behind it, and
/// how far down the banner's shade reaches.
const BANNER: f32 = 81.0;
/// The boost goal's row, and the pill in it: the pill 16 px under the
/// header and 12 px above the line below.
const BOOST_ROW: f32 = 55.0;
const BOOST_PILL: f32 = 26.0;
/// The boosts the goal counts to, as Discord's bar.
const BOOST_GOAL: u32 = 33;
/// Discord's boost pink, which the goal's fill fades in.
const BOOST_PINK: Color = Color {
    r: 1.0,
    g: 0x73 as f32 / 255.0,
    b: 0xfa as f32 / 255.0,
    a: 1.0,
};
/// The Events and Server Boosts rows: 8 px over and under them, 38 px
/// apart as channel rows are, then the line under them.
const LINKS_PAD: f32 = 8.0;
const LINKS_GAP: f32 = 6.0;

/// How tall a server's Events and Server Boosts rows are, with the line
/// under them: none where neither shows.
fn links(head: &SideHeader) -> f32 {
    let rows = usize::from(head.events.is_some()) + usize::from(head.boosts_row);
    if rows == 0 {
        return 0.0;
    }
    2.0 * LINKS_PAD + rows as f32 * (ROW + LINKS_GAP) + 1.0
}
/// A busy voice channel's card beside its row: its width, how far from
/// the row, and the people it names before "and N more".
const VOICE_CARD_WIDTH: f32 = 232.0;
const VOICE_CARD_GAP: f32 = 8.0;
const VOICE_CARD_PEOPLE: usize = 8;

/// The header's button that invites people, and the icon in it.
const INVITE: f32 = 32.0;

/// What's done in the sidebar.
#[derive(Clone, Debug)]
pub enum Event {
    Scrolled(u64, Scroll),
    /// The pointer came onto a row or left it, by its key.
    Point(String, bool),
    /// The sidebar's edge was dragged this far from where it was pressed,
    /// let go, or double-clicked, which gives it its own width back.
    Resize(f32),
    Resized,
    ResetWidth,
    Select(String),
    /// A room's row was middle-clicked, which a plugin may take
    /// (`row_clicks`); without one it does nothing, as before.
    Middle(String),
    /// A room in any place, such as a friend's voice channel from the DM
    /// home: goes to its place and shows it.
    Open(String),
    /// A voice channel: joins its call and shows it.
    Voice(String),
    /// A category's heading, by what it folds by.
    Toggle(String),
    Filter(String),
    /// The DM list's "Find or start a conversation" button, shown instead
    /// of the filter when the setting is on: the quick switcher.
    FindConversation,
    Friends,
    Requests,
    Browse,
    /// The server's name: its menu, below it.
    Header,
    /// The header's Invite people.
    Invite,
    /// A channel row's Create invite, by its room id.
    InviteTo(String),
    /// The Events row: the server's scheduled events, under it.
    Events,
    /// The Server Boosts row, or Server Boost in the header's dropdown:
    /// its dialog opens, or closes.
    Boosts(bool),
    /// A right click on a row, by its room id, where the pointer is.
    Menu(String, Point),
    /// Wave, in an empty DM, by its person.
    Wave(String),
    /// A DM's close button, by its room id.
    CloseDm(String),
    /// A voice channel's chat, without joining its call.
    OpenChat(String),
    /// The voice channel open shows its chat (true) or its call.
    VoiceChat(bool),
    /// A category's "+": a channel made in it.
    CreateIn(String),
    /// A server tree's row, by its key: its open and closed mark (or a
    /// category's line), and the rest of a place's line.
    TreeToggle(String),
    TreeActivate(String),
    /// The "New Unreads" pill at the list's bottom edge (or top): the
    /// channel it goes to scrolls into view.
    JumpUnread {
        below: bool,
    },
}

/// Step through the open sidebar's conversations without joining voice.
pub(crate) fn step_channel(app: &mut App, forward: bool) -> Task<Message> {
    let rows = &app.sidebar.rows;
    let selected = app.client.state().selected.as_deref();
    let current = rows
        .iter()
        .position(|row| matches!(row, SideRow::Room(room) if Some(room.id.as_str()) == selected));
    let candidate = |row: &SideRow| matches!(row, SideRow::Room(room) if !room.voice && Some(room.id.as_str()) != selected);
    let next = if forward {
        rows[current.map_or(0, |index| index + 1)..]
            .iter()
            .find(|row| candidate(row))
    } else {
        rows[..current.unwrap_or(rows.len())]
            .iter()
            .rfind(|row| candidate(row))
    };
    let Some(SideRow::Room(room)) = next else {
        return Task::none();
    };
    // These rows belong to the current place. Going through Event::Select
    // would send a plugin an Alt+click while the shortcut holds Alt.
    app.client.dispatch(Action::SelectRoom(room.id.clone()));
    app.sync()
}

/// What's done in the sidebar.
pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Scrolled(revision, viewport) => {
            if revision != app.sidebar.scroll_revision {
                return Task::none();
            }
            app.sidebar.scroll = viewport;
            return app.ask();
        }
        Event::Resize(by) => {
            let from = *app
                .sidebar
                .drag
                .get_or_insert(width(&app.layout, &app.theme));
            app.layout.sidebar_width = Some(room(app, from + by));
            return Task::none();
        }
        Event::Resized => {
            app.sidebar.drag = None;
            crate::layout::store(
                app.client.root(),
                "sidebar_width",
                width(&app.layout, &app.theme),
            );
            return app.ask();
        }
        Event::ResetWidth => {
            app.sidebar.drag = None;
            app.layout.sidebar_width = None;
            crate::layout::store(app.client.root(), "sidebar_width", None::<f32>);
            return app.ask();
        }
        Event::Point(id, entered) => {
            if !entered {
                app.sidebar.voice_card_off = false;
            }
            crate::app::point(&mut app.pointed.side, id, entered);
            // Where the pointer came onto the row, for a peek's height.
            app.peek.placing = entered && app.layout.peek_channels;
            // A DM's nameplate and moving decoration come as it's
            // pointed at; a peek follows the row.
            return Task::batch([app.ask(), crate::peek::follow(app)]);
        }
        // A click a plugin's manifest takes (Ctrl, Shift, Alt, the middle
        // button) goes to it in place of opening the room.
        Event::Select(id) | Event::Voice(id) if plugin_click(app, &id, None) => {}
        Event::Middle(id) => {
            plugin_click(app, &id, Some("middle"));
        }
        // A server tree lists other places' channels too, which go to
        // their place first.
        Event::Select(id) if !in_scope(app, &id) => app.client.dispatch(Action::Open(id)),
        Event::Select(id) => app.client.dispatch(Action::SelectRoom(id)),
        Event::Open(id) => app.client.dispatch(Action::Open(id)),
        // The core's `SelectRoom` joins a voice channel's call first, and
        // shows it once in it.
        Event::Voice(id) => {
            app.sidebar.voice_card_off = true;
            if !in_scope(app, &id) {
                app.client.dispatch(Action::Open(id.clone()));
            }
            app.client.dispatch(Action::SelectRoom(id));
        }
        Event::TreeToggle(key) => return tree::toggle(app, &key),
        Event::JumpUnread { below } => {
            let gap = row_gap(app.themes.channel_rows(&app.theme.id));
            let spots = unreads::spots(&app.sidebar.rows, &app.theme, gap);
            let viewport = app.sidebar.scroll;
            let pills = unreads::pills(&spots, viewport, app.sidebar.header.community);
            return match &pills[usize::from(below)] {
                Some(pill) => unreads::reveal(&spots, viewport, &pill.target, pill.padding),
                None => Task::none(),
            };
        }
        Event::TreeActivate(key) => return tree::activate(app, &key),
        Event::Toggle(fold) => {
            app.lists_shown = None;
            let navigation = app.client.state().navigation.clone();
            let navigation = match navigation {
                Navigation::Favorites => Navigation::Server("@favorites".into()),
                // A plugin's section heading on the DM home folds too.
                Navigation::DirectMessages => {
                    Navigation::Server(yapfast_core::discord::DM_GUILD.into())
                }
                navigation => navigation,
            };
            let Navigation::Server(server) = navigation else {
                return Task::none();
            };
            let category = fold != VOICE_SHOWN;
            let collapsed = app.layout.collapsed.entry(server.clone()).or_default();
            if !collapsed.remove(&fold) {
                collapsed.insert(fold);
            }
            if collapsed.is_empty() {
                app.layout.collapsed.remove(&server);
            }
            crate::layout::store(app.client.root(), "collapsed", &app.layout.collapsed);
            // Plugins read the folds with the rooms: told now, not at the
            // next sync some other change brings.
            app.report_folds();
            if category && !app.layout.reduced_motion() && !app.theme.packaged() {
                let old = std::mem::take(&mut app.sidebar.rows);
                let task = app.sync();
                app.sidebar.folding = Folding::between(old, &app.sidebar.rows);
                return task;
            }
        }
        Event::Filter(filter) => {
            app.lists_shown = None;
            app.sidebar.filter = filter;
        }
        Event::FindConversation => {
            return app.switcher_event(crate::switcher::Event::Toggle);
        }
        Event::Friends => app.client.dispatch(Action::OpenDmScreen(DmScreen::Friends)),
        Event::Requests => app
            .client
            .dispatch(Action::OpenDmScreen(DmScreen::Requests)),
        Event::Browse => app.client.dispatch(Action::BrowseChannels),
        Event::Header => {
            let Some(server) = app.sidebar.header.server.clone() else {
                return Task::none();
            };
            if app.win.menu.as_ref().is_some_and(|menu| menu.header) {
                app.win.menu = None;
                return Task::none();
            }
            let package = app.themes.package_layout(&app.theme.id);
            let left = crate::conversation::sidebar_left(package, app.themes.chrome(&app.theme.id))
                + app.themes.glass_gap(&app.theme.id);
            let at = Point::new(left + INSET, HEADER - 4.0);
            return crate::place_menus::open_place_menu(app, &server, at, true);
        }
        Event::Invite | Event::InviteTo(_) => {
            // A channel's invite is to that channel, the header's to the
            // open one or the server's first it may invite to.
            let place = match event {
                Event::InviteTo(room) => room,
                _ => match app.sidebar.header.server.clone() {
                    Some(server) => server,
                    None => return Task::none(),
                },
            };
            app.client.dispatch(Action::OpenInvite(place));
            return Task::batch([
                app.sync(),
                iced::widget::operation::focus(crate::app::NOBODY),
            ]);
        }
        Event::Events => {
            let Some(server) = app.sidebar.header.server.clone() else {
                return Task::none();
            };
            // Under the Events row, the first of the rows.
            let top = app.sidebar.top_height() - links(&app.sidebar.header) + LINKS_PAD + ROW;
            let package = app.themes.package_layout(&app.theme.id);
            let left = crate::conversation::sidebar_left(package, app.themes.chrome(&app.theme.id))
                + app.themes.glass_gap(&app.theme.id);
            let at = Point::new(left + INSET, top + 4.0);
            return crate::place_menus::open_events_menu(app, &server, at);
        }
        Event::Boosts(open) => {
            app.sidebar.boosts_open = open && app.sidebar.header.server.is_some();
            return Task::none();
        }
        Event::Menu(id, at) => {
            app.sidebar.voice_card_off = true;
            return crate::place_menus::open_place_menu(app, &id, at, false);
        }
        // A group's x leaves it, asking first, as Discord's does.
        Event::CloseDm(room) => {
            let leave = app
                .client
                .state()
                .menu_choices(&room)
                .contains(&MenuChoice::LeaveGroup);
            app.client.dispatch(if leave {
                Action::AskLeaveGroup(room)
            } else {
                Action::CloseDm(room)
            });
        }
        Event::Wave(user) => app.client.dispatch(Action::MessageFromProfile {
            user,
            text: "\u{1F44B}".to_owned(),
        }),
        Event::OpenChat(room) => app.client.dispatch(Action::OpenChat(room)),
        Event::VoiceChat(chat) => app.client.dispatch(Action::ShowVoiceChat(chat)),
        Event::CreateIn(category) => {
            return crate::place_menus::choose_place(app, category, MenuChoice::CreateChannel);
        }
    }
    app.sync()
}

/// The gap after each row: a theme's, else [`GAP`].
fn row_gap(rows: Option<&yapfast_core::themes::lists::ChannelRows>) -> f32 {
    rows.and_then(|rows| rows.gap).unwrap_or(GAP)
}

/// Whether room `id` is listed where the window is.
/// Hands a click on a room's row to the plugin that takes it (`row_clicks`):
/// `click`, or the one the held keys make; true when one took it. A plain
/// click is never a plugin's.
fn plugin_click(app: &mut App, room: &str, click: Option<&'static str>) -> bool {
    #[cfg(feature = "plugins")]
    {
        let held = app.modifiers;
        let click = click.or(match (held.command(), held.shift(), held.alt()) {
            (true, true, false) => Some("ctrl+shift"),
            (true, false, false) => Some("ctrl"),
            (false, true, false) => Some("shift"),
            (false, false, true) => Some("alt"),
            _ => None,
        });
        let state = app.client.state();
        let Some(taker) = click
            .zip(state.plugins.as_ref())
            .and_then(|(click, plugins)| plugins.row_click_taker(click))
        else {
            return false;
        };
        // A plugin turned off here doesn't take the room's clicks.
        if state
            .plugin_slots
            .as_deref()
            .is_some_and(|slots| slots.is_off_here(taker.as_str()))
        {
            return false;
        }
        app.client.dispatch(Action::PluginInput(
            yapfast_core::plugins::Input::RowClick {
                plugin: taker.to_string(),
                room: room.to_owned(),
                click: click.unwrap_or_default().to_owned(),
            },
        ));
        true
    }
    #[cfg(not(feature = "plugins"))]
    {
        let _ = (app, room, click);
        false
    }
}

fn in_scope(app: &App, id: &str) -> bool {
    let state = app.client.state();
    state
        .rooms
        .iter()
        .find(|room| room.id == id)
        .is_none_or(|room| state.in_scope(room))
}

impl<'a> View<'a> {
    fn server_rule(self, rule: yapfast_core::themes::lists::Rule) -> Element<'a, Message> {
        use yapfast_core::themes::lists::RuleStyle;

        let colour = crate::themes::argb(rule.colour);
        let available = (width(self.cx.layout, self.cx.look.theme) - rule.inset * 2.0).max(1.0);
        let line: Element<'a, Message> = match rule.style {
            RuleStyle::Solid => controls::bar(colour, Length::Fill, rule.width).into(),
            RuleStyle::Dashed | RuleStyle::Dotted => {
                let segment = if rule.style == RuleStyle::Dotted {
                    rule.width
                } else {
                    rule.width * 4.0
                };
                let gap = rule.width * 2.0;
                let count = (available / (segment + gap)).ceil().max(1.0) as usize;
                let mut pieces = row![].spacing(gap);
                for _ in 0..count {
                    pieces = pieces.push(
                        container(Space::new())
                            .width(segment)
                            .height(rule.width)
                            .style(move |_| {
                                rounded(
                                    colour,
                                    if rule.style == RuleStyle::Dotted {
                                        rule.width / 2.0
                                    } else {
                                        0.0
                                    },
                                )
                            }),
                    );
                }
                container(pieces).width(Length::Fill).clip(true).into()
            }
        };
        container(line)
            .padding(Padding {
                left: rule.inset,
                right: rule.inset,
                ..Padding::ZERO
            })
            .width(Length::Fill)
            .height(rule.width)
            .into()
    }

    pub fn sidebar_view(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let gap = row_gap(self.cx.themes.channel_rows(&theme.id));
        let reserve = self
            .cx
            .themes
            .channel_rows(&theme.id)
            .map_or(0.0, |rows| rows.reserve);
        let folding = self
            .s
            .folding
            .as_ref()
            .filter(|_| !self.cx.layout.reduced_motion());
        let progress = folding.map_or(1.0, |fold| {
            let t = (fold.started.elapsed().as_secs_f32()
                / crate::widgets::motion::FADE.as_secs_f32())
            .min(1.0);
            t * t * (3.0 - 2.0 * t)
        });
        let height_of = |i: usize, row: &SideRow| {
            let height = row.height(theme, gap);
            if folding.is_some_and(|fold| fold.entering.binary_search(&i).is_ok()) {
                (height * progress).round().max(1.0)
            } else {
                height
            }
        };
        let leaving = folding.map_or(&[][..], |fold| fold.leaving.as_slice());
        let closing_height = |row: &SideRow| (row.height(theme, gap) * (1.0 - progress)).round();
        let total: f32 = leaving
            .iter()
            .map(|(_, row)| closing_height(row))
            .sum::<f32>()
            + self
                .s
                .rows
                .iter()
                .enumerate()
                .map(|(i, row)| height_of(i, row))
                .sum::<f32>()
            + END
            - gap
            + reserve;
        let tree =
            crate::theme_chrome::tree(self.cx, yapfast_core::themes::chrome::TreeList::Channels);
        // As in Slint, a theme's art at the list's foot sits at the bottom
        // of the sidebar while the list is shorter than it.
        let total = if reserve > 0.0 {
            total.max(self.s.scroll.height)
        } else {
            total
        };
        let viewport = self.s.scroll.within(total);
        let mut rows = Rows::new(total);
        let mut marker = None;
        let mut top = 0.0;
        let mut retiring = leaving.iter().peekable();
        for index in 0..=self.s.rows.len() {
            while let Some((_, row)) = retiring.next_if(|(before, _)| *before == index) {
                let height = closing_height(row);
                if let Some(fold) = folding
                    && height > 0.0
                    && top + height >= viewport.offset
                    && top <= viewport.offset + viewport.height
                {
                    let content = self.side_row(row, None, false);
                    let retiring = crate::widgets::motion::timed_fade(
                        content,
                        fold.started,
                        theme.sidebar,
                        true,
                        None,
                    );
                    rows.push(
                        key(&row.key()),
                        top,
                        height,
                        crate::widgets::motion::reveal_height(
                            retiring,
                            row.height(theme, gap),
                            height,
                        ),
                    );
                }
                top += height;
            }
            let Some(row) = self.s.rows.get(index) else {
                break;
            };
            let height = height_of(index, row);
            if height == 0.0 {
                continue;
            }
            let at = top;
            if let SideRow::Room(room) = row
                && room.selected
            {
                marker = Some(at + room.row_height(theme) * 0.5);
            }
            top += height;
            if at + height < viewport.offset - MARGIN
                || at > viewport.offset + viewport.height + MARGIN
            {
                continue;
            }
            let place = self.s.places.of_row.get(index).copied().flatten();
            // As Slint, a list's separator lies over a row that follows
            // another, not under the last of a category.
            let after_room =
                index > 0 && matches!(self.s.rows.get(index - 1), Some(SideRow::Room(_)));
            let shown = self.side_row(row, place, after_room);
            // A theme's file tree: a channel after `├──`, or `└──` when
            // the next row isn't one of its category's.
            let shown = match row {
                SideRow::Room(room) if tree && !room.thread => {
                    let ends = !self.s.rows[index + 1..]
                        .iter()
                        .find(|next| !matches!(next, SideRow::Room(next) if next.thread))
                        .is_some_and(|next| matches!(next, SideRow::Room(_)));
                    crate::theme_chrome::tree_row(self.cx, ends, shown)
                }
                _ => shown,
            };
            let shown = if let Some(fold) = folding
                && fold.entering.binary_search(&index).is_ok()
            {
                crate::widgets::motion::reveal_height(
                    crate::widgets::motion::timed_fade(
                        shown,
                        fold.started,
                        theme.sidebar,
                        false,
                        None,
                    ),
                    row.height(theme, gap),
                    height,
                )
            } else {
                shown
            };
            rows.push(key(&row.key()), at, height, shown);
        }
        if reserve > 0.0
            && let Some(foot) = self
                .cx
                .themes
                .channel_rows(&theme.id)
                .and_then(|rows| rows.foot.as_ref())
            && let Some(art) = crate::theme_art::tile_art(
                self.cx,
                yapfast_core::themes::package::art::ArtSurface::Sidebar,
                foot,
                width(self.cx.layout, theme),
                reserve,
            )
        {
            rows.push(key("theme:channel-foot"), total - reserve, reserve, art);
        }
        let rows: Element<'a, Message> = if let Some(y) = marker
            && !theme.packaged()
        {
            let ink = theme.accent;
            let motion = theme.motion();
            crate::widgets::motion::transition(
                rows,
                y,
                motion.hover_duration(true),
                motion.curve,
                move |centre, renderer, at, draw| {
                    draw(renderer);
                    let mark = iced::Rectangle {
                        x: at.bounds.x + 1.0,
                        y: at.bounds.y + centre - 8.0,
                        width: 3.0,
                        height: 16.0,
                    };
                    if let Some(visible) = mark.intersection(&at.viewport) {
                        crate::widgets::motion::rounded_quad(renderer, visible, 1.5, ink, 1.0);
                    }
                },
            )
        } else {
            rows.into()
        };
        let list_height = Length::Fill;
        let list = self
            .s
            .scroll_list(LIST, rows)
            .height(list_height)
            .style(scrollbar(theme));
        // A server's unread channels out of view: Discord's pills at the
        // list's edges, over it.
        let pills = if self.s.header.server.is_some() && !self.s.dragging() {
            let spots = unreads::spots(&self.s.rows, theme, gap);
            unreads::pills(&spots, viewport, self.s.header.community)
        } else {
            [None, None]
        };
        // Always in the stack, pills or none, so the list keeps its place
        // in the tree and with it its scroll position.
        let mut layers = stack![list].width(Length::Fill).height(list_height);
        for pill in pills.iter().flatten() {
            layers = layers.push(unreads::view(pill, self.cx.look));
        }
        let list: Element<'a, Message> = layers.into();
        // What's dragged follows the pointer, faint, over the list;
        // someone dragged from a voice channel, below it.
        let list: Element<'a, Message> = match self.moving_view() {
            Some((ghost, y)) => stack![list, controls::placed(ghost, 40.0, y)].into(),
            None => list,
        };
        let list: Element<'a, Message> = match self.arranged_view() {
            Some((ghost, y)) => stack![
                list,
                controls::placed(
                    container(ghost).padding([0.0, INSET]),
                    0.0,
                    y.clamp(
                        0.0,
                        (viewport.height - theme.spacing().channel_row_height.unwrap_or(ROW))
                            .max(0.0),
                    )
                )
            ]
            .into(),
            None => list,
        };
        // A sidebar with a theme's art or glass shows it: its own ground is
        // the surface's, under the art (as Slint's transparent sidebar).
        let ground = if self.cx.themes.decorates(
            &theme.id,
            yapfast_core::themes::package::art::ArtSurface::Sidebar,
        ) || self
            .cx
            .themes
            .glass(
                &theme.id,
                yapfast_core::themes::package::art::ArtSurface::Sidebar,
            )
            .is_some()
        {
            Color::TRANSPARENT
        } else {
            theme.sidebar
        };
        let header = self.side_header_view();
        let header: Element<'a, Message> = match self
            .cx
            .themes
            .channel_rows(&theme.id)
            .and_then(|rows| rows.server_rule)
        {
            Some(rule) => stack![
                header,
                container(self.server_rule(rule))
                    .height(Length::Fill)
                    .align_y(Alignment::End)
            ]
            .into(),
            None => header,
        };
        let mut top = column![header];
        if let Some(boosts) = self
            .s
            .header
            .boosts
            .filter(|_| self.s.header.server.is_some())
        {
            top = top.push(self.boost_goal(boosts));
        }
        if self.s.header.server.is_some() && links(&self.s.header) > 0.0 {
            top = top.push(self.guild_links());
        }
        let corner = corner(self.cx.look.theme);
        container(column![top, list])
            .width(width(self.cx.layout, self.cx.look.theme))
            .height(list_height)
            .clip(true)
            // Its top corner by the theme's radii (square on Zine), as
            // Slint's `Look.radius`.
            .style(move |_| rounded(ground, corners([corner, 0.0, 0.0, 0.0])))
            .into()
    }
}

/// The sidebar's top-left corner: the theme's radius, or square while the
/// window is see-through, as no ground lies under the corner then for the
/// rounding to show against, and the desktop would show through it whole.
pub fn corner(theme: &crate::theme::Theme) -> f32 {
    if theme.clear > 0.0 {
        0.0
    } else {
        theme.radius(12.0)
    }
}
