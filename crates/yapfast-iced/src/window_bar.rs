//! The title bar Yapfast draws in place of the desktop's, with its Discord
//! look: Back and Forward, where Yapfast is in the middle, Inbox and Help,
//! then minimize, maximize and close. Pressing and moving it moves the
//! window, a double click maximizes it, and its edges resize it. Where the
//! desktop draws the title bar, or none (a tiling compositor), the bar still
//! shows under it, as Discord's client always has one, without the window's
//! buttons, and neither moves nor resizes the window. The Inbox
//! opens its popout under it: Unreads lists the channels and conversations
//! with unread messages, and Mentions the messages that ping this account,
//! under Discord's own filter menu, each jumping to its message.
//!
//! Whether Yapfast draws it is the desktop's way (`frame.rs`) until
//! Appearance's "Use the system title bar" chooses. A window is made with
//! the frame or without; changing it makes the window again.

use crate::widgets::scroll_view;
use std::sync::Arc;

use iced::{
    Alignment, Element, Length, Point, Size, Task,
    mouse::Interaction,
    widget::{Space, button, column, container, mouse_area, row, stack, text, tooltip},
    window,
};
use yapfast_core::{application::DmScreen, chat::ChatMessage};

use crate::{
    app::{App, Message},
    controls::{self, lit_style},
    elide::elide,
    fonts::BOLD,
    pictures::{Face, GroupIcon, Icon, room_group_icon},
    style::{faded, scrollbar},
    widgets::Hover,
};
use yapfast_core::i18n::tr;

/// The bar's height, which moves the window's content down.
pub const HEIGHT: f32 = 32.0;
/// The bar Yapfast draws without Discord's parts: the window's buttons
/// and the update button, 22 px tall as Discord's Windows frame was before
/// its 2025 bar.
pub const SLIM: f32 = 22.0;

/// A caption button's width, and its glyph's size: Discord's frame draws
/// them as 1 px strokes in a 10 px square.
const CAPTION: f32 = 36.0;
const CAPTION_GLYPH: u32 = 10;

/// The inbox popout's width and its least, as Discord's (`container`
/// in its inbox's styles: 560 px, at least 480), and the share of the
/// window's height it takes at most (70%).
const INBOX_WIDTH: f32 = 560.0;
const INBOX_LEAST: f32 = 480.0;
const INBOX_TALL: f32 = 0.7;
const INBOX_MOST: f32 = 720.0;
const INBOX_ROW: f32 = 56.0;

/// Where Discord's help opens.
const HELP: &str = "https://support.discord.com";

/// How far the pointer moves with the button down before the window moves,
/// so a double click still maximizes it.
const DRAG_AFTER: f32 = 3.0;

/// The edges' and corners' widths that resize a window without a frame.
const EDGE: f32 = 5.0;
const CORNER: f32 = 8.0;

/// Whether Yapfast draws the title bar, as `system` (Appearance's choice)
/// or else the desktop's default. On Windows and macOS Yapfast draws its own.
pub fn own(system: Option<bool>) -> bool {
    offered() && !system.unwrap_or_else(system_by_default)
}

/// Where Yapfast can draw its own title bar.
pub fn offered() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos", windows))
}

/// Whether the desktop draws the title bar unless the person chose: on a
/// desktop not known to give windows one, it's the desktop's, which may be
/// none at all, as a tiling compositor's. The tests lay the window out
/// without a bar wherever they run, unless one asks for it.
fn system_by_default() -> bool {
    cfg!(test) || (!cfg!(any(windows, target_os = "macos")) && !crate::frame::desktop_frames())
}

#[derive(Clone, Debug)]
pub enum Event {
    Back,
    Forward,
    Inbox,
    InboxTab(Tab),
    /// The Mentions tab's Filter button: its menu opened.
    MentionsFilter,
    InboxOpen(String),
    /// A ping's own message opened: its room shows that message.
    InboxOpenMessage {
        room: String,
        item: String,
    },
    /// The open tab's list scrolled: where it is, and whether it's near its
    /// foot, where the Unreads tab asks for more.
    InboxScrolled(crate::sync::Scroll, bool),
    /// A room's Notification Settings, Mark As Read and fold in the
    /// Unreads tab.
    InboxBell(String),
    InboxMarkRead(String),
    InboxFold(String),
    /// Mark All as Read: pressed (`None`), which asks first unless Shift is
    /// held, then the question's answer.
    InboxMarkAll(Option<bool>),
    /// The head's View Friend Requests.
    InboxFriendRequests,
    CloseInbox,
    Help,
    /// The bar pressed, the pointer moved on it, the button let go.
    Press,
    Moved(Point),
    Release,
    Maximize,
    ToggleFullscreen,
    Minimize,
    Close,
    /// An edge or corner pressed, by the direction it resizes.
    Resize(window::Direction),
    /// Whether the window is maximized now, and full screen (as a kiosk
    /// makes it), read at the size `Shell::sized` counts so.
    State(bool, bool, u32),
    /// What the desktop says; `None` (Wayland can't tell) leaves what
    /// Yapfast knows, such as its own Minimize.
    Minimized(Option<bool>),
}

/// The inbox's tabs, as Discord's first two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Unreads,
    Mentions,
}

impl Tab {
    /// As `layout.json` keeps it.
    fn key(self) -> &'static str {
        match self {
            Tab::Unreads => "unreads",
            Tab::Mentions => "mentions",
        }
    }

    /// The tab a kept key names, or Unreads.
    fn of(key: Option<&str>) -> Tab {
        match key {
            Some("mentions") => Tab::Mentions,
            _ => Tab::Unreads,
        }
    }
}

/// The inbox popout while it's open: its tab, the Unreads tab's rooms and
/// their messages, and the Mentions tab's message cards and rooms with
/// mentions but no message kept.
#[derive(Default)]
pub struct Inbox {
    pub tab: Tab,
    pub rows: Vec<InboxRow>,
    pub mentions: Vec<MentionRow>,
    pub more: Vec<InboxRow>,
    /// Its list's viewport.
    pub scroll: crate::sync::Scroll,
    /// Where each tab's list was scrolled to, which switching back to it
    /// keeps.
    pub offsets: [f32; 2],
    /// The Unreads tab's rooms, in Discord's order, and the messages of
    /// those that came, laid out once.
    pub blocks: Vec<crate::unreads::Block>,
    pub shown: std::collections::HashMap<String, crate::unreads::Shown>,
    /// How many of `blocks` were asked for, and how many of those are on
    /// their way. A room's messages are asked for once while the tab is
    /// open: as Discord's, those that come after are left for the next.
    pub asked: usize,
    pub waiting: usize,
    /// The rooms folded, as `layout.json` keeps them.
    pub folded: std::collections::HashSet<String>,
    /// The room the keyboard is on, by its place in `blocks`.
    pub focus: Option<usize>,
    /// Mark All as Read's question shows.
    pub confirm_all: bool,
    /// The rooms marked read here, each with the item it was read up to
    /// then: it stays out of the list until Discord says it's read up to
    /// another (a new message after it).
    pub read: std::collections::HashMap<String, Option<String>>,
    /// The rooms marked read here, the last last, for Ctrl+Z: each room,
    /// the item it was read up to before, and its mentions.
    pub undo: Vec<(String, String, yapfast_core::mention::MentionKinds)>,
}

/// The tabs' lists' scrollables.
const UNREADS_LIST: &str = "inbox-unreads";
const MENTIONS_LIST: &str = "inbox-mentions";

impl Tab {
    fn index(self) -> usize {
        match self {
            Tab::Unreads => 0,
            Tab::Mentions => 1,
        }
    }

    fn list(self) -> &'static str {
        match self {
            Tab::Unreads => UNREADS_LIST,
            Tab::Mentions => MENTIONS_LIST,
        }
    }
}

/// One line of the inbox: a channel or conversation with something waiting.
#[derive(Clone, Debug, PartialEq)]
pub struct InboxRow {
    pub direct: bool,
    pub id: String,
    /// As the row shows it (a channel's with its `#`), and the name its
    /// avatar's initial and tint are taken from.
    pub name: String,
    pub avatar_name: String,
    pub place: String,
    pub picture: Option<String>,
    pub group_icon: Option<GroupIcon>,
    pub mentions: u64,
}

/// A message that pings this account, kept while the window runs: the room
/// it came in and the message itself.
#[derive(Clone, Debug)]
pub struct MentionHit {
    pub room: String,
    pub message: Arc<ChatMessage>,
}

/// How many pings the inbox keeps, newest first.
pub const MAX_MENTIONS: usize = 100;

/// The Mentions tab's filter, as Discord's menu (navId "mentions-filter")
/// sets it: whether @everyone and @here mentions count, whether role
/// mentions do, and whether, inside a server, those of all servers list or
/// only that server's. All on at first, as Discord's client starts; it
/// keeps them on the device (`recentMentionFilterSettings` there,
/// `layout.json` here), not with the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MentionFilter {
    pub everyone: bool,
    pub roles: bool,
    pub all_servers: bool,
}

impl Default for MentionFilter {
    fn default() -> Self {
        Self {
            everyone: true,
            roles: true,
            all_servers: true,
        }
    }
}

/// The filter menu's boxes, by their rows' keys, as Discord's client words
/// them.
pub const INCLUDE_EVERYONE: (&str, &str) = ("everyone", "Include @everyone mentions");
pub const INCLUDE_ROLES: (&str, &str) = ("roles", "Include @role mentions");
pub const INCLUDE_ALL_SERVERS: (&str, &str) = ("all-servers", "Include all servers");

impl MentionFilter {
    /// What Discord is asked for under it, `server` being the one the open
    /// room is in: that server only while "Include all servers" is off.
    pub fn query(self, server: Option<&str>) -> yapfast_core::chat::MentionsQuery {
        yapfast_core::chat::MentionsQuery {
            everyone: self.everyone,
            roles: self.roles,
            server: server.filter(|_| !self.all_servers).map(str::to_owned),
        }
    }

    /// Whether a ping (`message`, in `room`) shows under it, as Discord's
    /// client filters the pings it keeps: one in another server than
    /// `server` goes while only this server's list; then one that names
    /// this account (`me`) or replies to it always shows, and one that
    /// calls on it only with @everyone or @here, or only through a role,
    /// shows while that kind is included. The message's text says which it
    /// names; one that names none of them pinged it some other way, which
    /// counts as naming it.
    pub fn shows(
        self,
        message: &ChatMessage,
        room: &str,
        me: Option<&str>,
        server: Option<&str>,
    ) -> bool {
        use yapfast_core::mention::Target;
        if !message.mentions_me && !message.replies_to_me {
            return false;
        }
        if !self.all_servers
            && let Some(server) = server
            && server_of(room).as_deref() != Some(server)
        {
            return false;
        }
        let names = |wanted: &dyn Fn(&Target) -> bool| {
            message
                .mentions
                .iter()
                .any(|mentioned| wanted(&mentioned.target))
        };
        let everyone = names(&|target| matches!(target, Target::Everyone));
        let role = names(&|target| matches!(target, Target::Role(_)));
        let named =
            names(&|target| matches!(target, Target::User(user) if Some(user.as_str()) == me));
        named
            || message.replies_to_me
            || (!everyone && !role)
            || (everyone && self.everyone)
            || (role && self.roles)
    }
}

/// The Discord server a room is in; none for a DM or a Matrix room.
pub fn server_of(room: &str) -> Option<String> {
    use yapfast_core::discord;
    discord::parse_room(room)
        .filter(|(guild, _)| *guild != discord::DM_GUILD)
        .map(|(guild, _)| discord::server_id(guild))
}

/// The Discord server the open room is in, where the filter menu offers
/// "Include all servers".
pub fn open_server(app: &App) -> Option<String> {
    app.client.state().selected.as_deref().and_then(server_of)
}

/// One ping the Mentions tab shows: its message's card, and where it came
/// from. The card is laid out once, when the tab's rows are made.
pub struct MentionRow {
    pub direct: bool,
    pub room: String,
    pub message: Arc<ChatMessage>,
    /// The channel, with its `#`, and its server.
    pub name: String,
    pub place: String,
    pub card: crate::found::Found,
}

/// The press that may move the window, and where it was.
#[derive(Default)]
pub struct Drag {
    pub armed: Option<Option<Point>>,
}

/// Alt+Left and Alt+Right, and the mouse's back and forward buttons, go
/// back and forward through the conversations visited, as in Discord and
/// whichever bar the window has.
pub fn history_keys() -> iced::Subscription<Message> {
    use iced::keyboard::{self, Key, Modifiers, key::Named};
    iced::event::listen_with(|event, _, _| {
        let back = match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(named @ (Named::ArrowLeft | Named::ArrowRight)),
                modifiers: Modifiers::ALT,
                repeat: false,
                ..
            }) => named == Named::ArrowLeft,
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button)) => match button {
                iced::mouse::Button::Back => true,
                iced::mouse::Button::Forward => false,
                _ => return None,
            },
            _ => return None,
        };
        Some(Message::Bar(if back {
            Event::Back
        } else {
            Event::Forward
        }))
    })
}

/// The room under the title bar is what the window's content lays out
/// in (`Below`), so it's the window's size to everything under it.
pub fn fit_window(app: &mut App) {
    let frame = app.shell.frame;
    let room = Size::new(frame.width, (frame.height - bar_height(app)).max(0.0));
    if room != app.window {
        app.window = room;
    }
}

/// The room the title bar takes at the window's top: Yapfast's own, or
/// Discord's bar under the desktop's. Yapfast's own without Discord's
/// parts keeps the window's buttons and update button in a slim bar.
pub fn bar_height(app: &App) -> f32 {
    if full_screen(app) {
        0.0
    } else if discord_parts(app) {
        HEIGHT
    } else if app.shell.own_title_bar || app.update_available {
        SLIM
    } else {
        0.0
    }
}

/// Whether the bar holds Discord's parts (Back, Forward, the place, the
/// Inbox and Help), as Appearance's "Show Discord's bar" has it: in
/// Yapfast's own title bar or under the desktop's. Off, the Inbox and
/// Help are in the conversation's header ([`header_tools`]).
pub fn discord_parts(app: &App) -> bool {
    if app.shell.own_title_bar {
        app.layout.discord_bar.unwrap_or(true)
    } else {
        app.shell.bar_under_frame
    }
}

/// Whether the conversation's header holds the Inbox and Help, as
/// Discord's header did before its bar: while the bar leaves them out, and
/// lit while the inbox is open; None while the bar holds them.
pub fn header_tools(app: &App) -> Option<bool> {
    (!discord_parts(app) && !full_screen(app) && crate::signin::workspace(app))
        .then_some(app.inbox.is_some())
}

/// Something full screen covers the window and the bar, or the window
/// is full screen itself.
fn full_screen(app: &App) -> bool {
    app.shell.full_screen || app.playback.clip_full || crate::call::stage::full_shown(app)
}

/// Asks the window whether it's maximized or full screen, as its size
/// changed.
pub fn read_window_state(app: &App) -> Task<Message> {
    let Some(id) = app.shell.window else {
        return Task::none();
    };
    let sized = app.shell.sized;
    let state = window::is_maximized(id).then(move |maximized| {
        window::mode(id).map(move |mode| {
            Message::Bar(Event::State(
                maximized,
                mode == window::Mode::Fullscreen,
                sized,
            ))
        })
    });
    let minimized = window::is_minimized(id).map(|min| Message::Bar(Event::Minimized(min)));
    Task::batch([state, minimized])
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let id = app.shell.window;
    match event {
        Event::Back | Event::Forward
            if !crate::signin::workspace(app) || app.win.settings.is_open() =>
        {
            Task::none()
        }
        Event::Back | Event::Forward => {
            app.client.dispatch(match event {
                Event::Back => yapfast_core::application::Action::NavigateBack,
                _ => yapfast_core::application::Action::NavigateForward,
            });
            app.sync()
        }
        Event::Inbox => {
            app.inbox = match app.inbox.take() {
                Some(_) => None,
                None => Some(Inbox {
                    tab: Tab::of(app.layout.inbox_tab.as_deref()),
                    scroll: crate::sync::Scroll::new(INBOX_MOST),
                    folded: app.layout.inbox_folded.iter().cloned().collect(),
                    ..Inbox::default()
                }),
            };
            fetch_mentions(app);
            inbox_sync(app);
            Task::none()
        }
        Event::InboxTab(tab) => {
            let Some(inbox) = &mut app.inbox else {
                return Task::none();
            };
            let was = inbox.tab;
            inbox.offsets[was.index()] = inbox.scroll.offset;
            inbox.tab = tab;
            inbox.focus = None;
            let offset = inbox.offsets[tab.index()];
            inbox.scroll.offset = offset;
            app.layout.inbox_tab = Some(tab.key().into());
            crate::layout::store(app.client.root(), "inbox_tab", tab.key());
            fetch_mentions(app);
            inbox_sync(app);
            // Back where it was on that tab.
            iced::widget::operation::scroll_to(
                tab.list(),
                iced::widget::scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            )
        }
        Event::InboxBell(room) => crate::place_menus::open_bell_for(app, room, app.pressed.get()),
        Event::InboxMarkRead(room) => {
            mark_read(app, &room);
            Task::none()
        }
        Event::InboxFold(room) => {
            fold(app, &room, None);
            Task::none()
        }
        Event::InboxMarkAll(None) if app.modifiers.shift() => {
            mark_all_read(app);
            Task::none()
        }
        Event::InboxMarkAll(None) => {
            if let Some(inbox) = &mut app.inbox {
                inbox.confirm_all = true;
            }
            Task::none()
        }
        Event::InboxMarkAll(Some(yes)) => {
            if let Some(inbox) = &mut app.inbox {
                inbox.confirm_all = false;
            }
            if yes {
                mark_all_read(app);
            }
            Task::none()
        }
        Event::InboxFriendRequests => {
            app.inbox = None;
            app.client
                .dispatch(yapfast_core::application::Action::OpenDmScreen(
                    DmScreen::Requests,
                ));
            app.sync()
        }
        Event::MentionsFilter => open_filter_menu(app),
        Event::InboxOpen(room) => {
            app.inbox = None;
            app.client
                .dispatch(yapfast_core::application::Action::SwitchTo(room));
            app.sync()
        }
        Event::InboxOpenMessage { room, item } => {
            app.inbox = None;
            app.client
                .dispatch(yapfast_core::application::Action::JumpInRoom { room, item });
            app.sync()
        }
        Event::InboxScrolled(scroll, near_foot) => {
            let Some(inbox) = &mut app.inbox else {
                return Task::none();
            };
            inbox.scroll = scroll;
            if near_foot && inbox.tab == Tab::Unreads && inbox.asked < inbox.blocks.len() {
                ask_unreads(app, crate::unreads::ASK_MORE);
                inbox_sync(app);
            }
            Task::none()
        }
        Event::CloseInbox => {
            app.inbox = None;
            Task::none()
        }
        Event::Help => {
            crate::browser::open(HELP);
            Task::none()
        }
        Event::Press => {
            app.bar_drag.armed = Some(None);
            Task::none()
        }
        Event::Moved(at) => {
            let Some(armed) = &mut app.bar_drag.armed else {
                return Task::none();
            };
            let Some(from) = *armed else {
                *armed = Some(at);
                return Task::none();
            };
            if (at.x - from.x).abs() > DRAG_AFTER || (at.y - from.y).abs() > DRAG_AFTER {
                // The desktop takes the pointer for the move, and the
                // window may not hear the button let go.
                app.bar_drag.armed = None;
                return id.map_or_else(Task::none, window::drag);
            }
            Task::none()
        }
        Event::Release => {
            app.bar_drag.armed = None;
            Task::none()
        }
        Event::Maximize => {
            app.bar_drag.armed = None;
            id.map_or_else(Task::none, window::toggle_maximize)
        }
        Event::ToggleFullscreen => {
            let Some(id) = id else {
                return Task::none();
            };
            app.bar_drag.armed = None;
            // The call's large tile full screen goes back with the window:
            // left as it was, it would fill a window that isn't. A window it
            // made full screen `fit_screen` puts back.
            if crate::call::stage::full_shown(app) {
                let was_full = app.call.screen.is_some_and(|(_, already)| already);
                let left = crate::call::update(app, crate::call::Event::Full(false));
                return if was_full {
                    left.chain(window::set_mode(id, window::Mode::Windowed))
                } else {
                    left
                };
            }
            // Read again after: a maximized window that fills the monitor
            // already keeps its size, and no resize tells.
            window::mode(id)
                .then(move |mode| match mode {
                    window::Mode::Windowed => window::set_mode(id, window::Mode::Fullscreen),
                    window::Mode::Fullscreen => window::set_mode(id, window::Mode::Windowed),
                    window::Mode::Hidden => Task::none(),
                })
                .chain(read_window_state(app))
        }
        Event::Minimize => Task::batch([
            app.set_minimized(true),
            id.map_or_else(Task::none, |id| window::minimize(id, true)),
        ]),
        Event::Minimized(minimized) => {
            minimized.map_or_else(Task::none, |min| app.set_minimized(min))
        }
        // As the desktop's close button: to the tray, or quit.
        Event::Close => app.close_requested(),
        Event::Resize(direction) => {
            id.map_or_else(Task::none, |id| window::drag_resize(id, direction))
        }
        Event::State(maximized, full, sized) => {
            // Read before the window took the size it has now, as one
            // asked while it opened and answered once it maximized: it
            // would keep the maximized size as the one to go back to. The
            // read that size asked for follows.
            if sized != app.shell.sized {
                return Task::none();
            }
            app.shell.maximized = maximized;
            app.shell.full_screen = full;
            app.keep_placement();
            Task::none()
        }
    }
}

/// Appearance's "Show Discord's bar": under the desktop's title bar
/// Discord's bar shows or goes, and in Yapfast's own its parts do, the
/// window's buttons staying; the content takes the room. The Inbox and
/// Help move to the conversation's header and back, the inbox staying open.
pub fn show_discord_bar(app: &mut App, on: bool) {
    app.shell.bar_under_frame = on;
    fit_window(app);
}

/// Appearance's switch: the window is made again with the desktop's
/// frame or without it, where it was.
pub fn choose_title_bar(app: &mut App, system: bool) -> Task<Message> {
    let own = own(Some(system));
    if own == app.shell.own_title_bar {
        return Task::none();
    }
    app.shell.own_title_bar = own;
    app.inbox = None;
    if app.shell.window.is_none() {
        return Task::none();
    }
    // iced could take the frame off the window as it is, but where the
    // desktop draws none winit draws its own, and a maximized window
    // taking it or losing it grows or shrinks past the screen.
    // Settings, which the switch is in, stay open as they are.
    let closed = app.drop_window_keeping(crate::app::Keep { settings: true });
    let opened = app.open_window();
    Task::batch([closed, opened])
}

/// Asks for this account's recent mentions under the tab's filter, as
/// Discord's client does the first time its Mentions tab shows, again after
/// Discord went away and came back, as a box of its filter changes, and
/// while only one server's list, after another room opened (`sync.rs`).
/// Outside a server, only one server's turns back into all servers', as
/// Discord's client turns it back on asking without a server.
pub fn fetch_mentions(app: &mut App) {
    let shown = app
        .inbox
        .as_ref()
        .is_some_and(|inbox| inbox.tab == Tab::Mentions);
    if !shown || app.mentions_fetched || !app.client.state().discord_online {
        return;
    }
    let server = open_server(app);
    if !app.layout.mention_filter.all_servers && server.is_none() {
        app.layout.mention_filter.all_servers = true;
        store_filter(app);
    }
    app.mentions_fetched = true;
    let query = app.layout.mention_filter.query(server.as_deref());
    app.client
        .dispatch(yapfast_core::application::Action::LoadRecentMentions(query));
}

/// Keeps the filter in `layout.json`, as Discord's client keeps it on the
/// device.
fn store_filter(app: &App) {
    crate::layout::store(
        app.client.root(),
        MENTION_FILTER_KEY,
        app.layout.mention_filter,
    );
}

/// The filter's key in `layout.json`.
pub const MENTION_FILTER_KEY: &str = "recent_mention_filter";

/// Opens the Mentions tab's filter menu under its button, its right edge at
/// the button's: its boxes as the filter stands, "Include all servers" only
/// inside a server, as Discord's client offers them.
fn open_filter_menu(app: &mut App) -> Task<Message> {
    use crate::menus::{Menu, MenuAct, MenuRow};
    let filter = app.layout.mention_filter;
    let mut rows = vec![
        (INCLUDE_EVERYONE, filter.everyone),
        (INCLUDE_ROLES, filter.roles),
    ];
    if open_server(app).is_some() {
        rows.push((INCLUDE_ALL_SERVERS, filter.all_servers));
    }
    let rows = rows
        .into_iter()
        .map(|((key, label), on)| MenuRow {
            check: controls::Check::Box(on),
            ..MenuRow::plain(MenuAct::MentionsFilter, label).key(key)
        })
        .collect();
    // The button's top left, in the inbox's title row, left of View
    // Friend Requests at the panel's right.
    let (width, panel) = inbox_place(app);
    let right = panel.x + width - INBOX_SIDE - FILTER_BUTTON - 8.0;
    let at = Point::new(
        right - FILTER_MENU,
        panel.y + INBOX_SIDE + (TITLE_ROW - FILTER_BUTTON) / 2.0,
    );
    app.win.menu = Some(
        Menu::new(at, rows)
            .anchor(crate::widgets::Anchor::Span(FILTER_BUTTON))
            .width(FILTER_MENU),
    );
    iced::widget::operation::focus(crate::app::NOBODY)
}

/// One of the filter menu's boxes changed: the filter is kept, and the
/// mentions are asked for again under it, as Discord's client asks as soon
/// as its filter changes.
pub fn change_filter(app: &mut App, key: &str, on: bool) {
    let filter = &mut app.layout.mention_filter;
    match key {
        k if k == INCLUDE_EVERYONE.0 => filter.everyone = on,
        k if k == INCLUDE_ROLES.0 => filter.roles = on,
        k if k == INCLUDE_ALL_SERVERS.0 => filter.all_servers = on,
        _ => return,
    }
    store_filter(app);
    app.mentions_fetched = false;
    fetch_mentions(app);
    inbox_sync(app);
}

/// Asks for the messages of `more` rooms of the Unreads tab after those
/// asked for already.
fn ask_unreads(app: &mut App, more: usize) {
    if let Some(inbox) = &mut app.inbox {
        inbox.asked = (inbox.asked + more).min(inbox.blocks.len().max(inbox.asked));
    }
}

/// The Unreads tab's rooms from the rooms' unread marks, the messages of
/// those near its top asked for, and those that came laid out once.
fn unreads_sync(app: &mut App) {
    use yapfast_core::application::Action;
    let mut blocks = crate::unreads::blocks(app);
    let (mut shown, read, first) = {
        let inbox = app.inbox.as_mut().expect("open");
        let first = inbox.asked == 0;
        (std::mem::take(&mut inbox.shown), inbox.read.clone(), first)
    };
    // A room marked read here stays out until Discord's read mark moves.
    blocks.retain(|block| {
        read.get(&block.room)
            .is_none_or(|at| *at != block.last_read)
    });
    if first {
        app.inbox.as_mut().expect("open").asked = crate::unreads::ASK_FIRST;
    }
    let asked = app.inbox.as_ref().expect("open").asked.min(blocks.len());
    // First what to ask for: those never asked. Messages that come after
    // aren't asked for again while the tab is open, as Discord's shows those
    // up to the newest unread as it opened.
    let ask: Vec<String> = {
        let state = app.client.state();
        blocks[..asked]
            .iter()
            .filter(|block| block.fetches && !state.unreads.contains_key(&block.room))
            .map(|block| block.room.clone())
            .collect()
    };
    if !ask.is_empty() {
        app.client.dispatch(Action::LoadUnreads(ask));
    }
    // Then what came, laid out once; the preview's comes at once.
    let state = app.client.state();
    let mut waiting = 0;
    let mut made = std::collections::HashMap::with_capacity(asked);
    for block in &blocks[..asked] {
        match state.unreads.get(&block.room) {
            Some(Some(page)) => {
                let kept = shown.remove(&block.room);
                made.insert(block.room.clone(), crate::unreads::shown(app, page, kept));
            }
            Some(None) => waiting += 1,
            None => {}
        }
    }
    let inbox = app.inbox.as_mut().expect("open");
    inbox.waiting = waiting;
    inbox.shown = made;
    let visible = crate::unreads::visible(&blocks, &inbox.shown, &inbox.folded).count();
    // A short list asks for more by itself, as Discord's keeps loading:
    // at once, as nothing may be on its way to sync again for.
    let more = crate::unreads::wants_more(&blocks, inbox.asked, waiting, visible);
    if more {
        inbox.asked += crate::unreads::ASK_MORE;
    }
    if inbox.focus.is_some_and(|focus| focus >= blocks.len()) {
        inbox.focus = None;
    }
    if blocks != inbox.blocks {
        inbox.blocks = blocks;
    }
    if more {
        unreads_sync(app);
    }
}

/// Marks a room of the Unreads tab read, as its Mark As Read does: it
/// leaves the list at once, and Ctrl+Z can bring it back.
fn mark_read(app: &mut App, room: &str) {
    use yapfast_core::application::Action;
    let Some(listed) = app
        .client
        .state()
        .rooms
        .iter()
        .find(|listed| listed.id == room)
    else {
        return;
    };
    let (last_read, mentions) = (listed.last_read.clone(), listed.mention_kinds());
    app.client.dispatch(Action::MarkRead(room.to_owned()));
    if let Some(inbox) = &mut app.inbox {
        inbox.read.insert(room.to_owned(), last_read.clone());
        if let Some(last_read) = last_read {
            inbox.undo.push((room.to_owned(), last_read, mentions));
        }
    }
    inbox_sync(app);
}

/// Mark All as Read: every room the Unreads tab lists, loaded or not, as
/// Discord's marks all unmuted channels read.
fn mark_all_read(app: &mut App) {
    use yapfast_core::application::Action;
    let Some(inbox) = &app.inbox else {
        return;
    };
    let rooms: Vec<(String, Option<String>)> = inbox
        .blocks
        .iter()
        .map(|block| (block.room.clone(), block.last_read.clone()))
        .collect();
    for (room, _) in &rooms {
        app.client.dispatch(Action::MarkRead(room.clone()));
    }
    if let Some(inbox) = &mut app.inbox {
        inbox.read.extend(rooms);
        inbox.undo.clear();
        inbox.focus = None;
    }
    inbox_sync(app);
}

/// Ctrl+Z in the Unreads tab: the room marked read last is unread again
/// from where it was.
fn undo_mark_read(app: &mut App) -> bool {
    use yapfast_core::application::Action;
    let Some((room, last_read, mentions)) = app.inbox.as_mut().and_then(|inbox| inbox.undo.pop())
    else {
        return false;
    };
    if let Some(inbox) = &mut app.inbox {
        inbox.read.remove(&room);
    }
    app.client.dispatch(Action::UndoMarkRead {
        room,
        last_read,
        mentions,
    });
    inbox_sync(app);
    true
}

/// Folds a room of the Unreads tab, or unfolds it, or toggles it with
/// `to` none; `layout.json` keeps which are folded.
fn fold(app: &mut App, room: &str, to: Option<bool>) {
    let Some(inbox) = &mut app.inbox else {
        return;
    };
    let folded = to.unwrap_or(!inbox.folded.contains(room));
    if folded == inbox.folded.contains(room) {
        return;
    }
    if folded {
        inbox.folded.insert(room.to_owned());
    } else {
        inbox.folded.remove(room);
    }
    let mut kept: Vec<String> = inbox.folded.iter().cloned().collect();
    kept.sort();
    app.layout.inbox_folded.clone_from(&kept);
    crate::layout::store(app.client.root(), "inbox_folded", kept);
}

/// Ctrl+Shift+E, as Discord's: the Unreads tab's top room that isn't
/// folded is marked read, while the tab shows.
pub fn mark_top(app: &mut App) -> Task<Message> {
    if !inbox_shown(app) {
        return Task::none();
    }
    let Some(inbox) = &app.inbox else {
        return Task::none();
    };
    if inbox.tab != Tab::Unreads {
        return Task::none();
    }
    let top = crate::unreads::visible(&inbox.blocks, &inbox.shown, &inbox.folded)
        .find(|(_, block)| !inbox.folded.contains(&block.room))
        .map(|(_, block)| block.room.clone());
    if let Some(room) = top {
        mark_read(app, &room);
    }
    Task::none()
}

/// The keys the Unreads tab takes while it shows, as Discord's list does:
/// Up and Down go from room to room, Enter opens the one on, Left folds
/// and Right unfolds it, and Ctrl+Z brings back the room marked read
/// last. Mark All as Read's question takes Enter and Escape. Other keys go
/// where they went.
pub fn inbox_key(
    app: &mut App,
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<Task<Message>> {
    use iced::keyboard::{Key, key::Named};
    if !inbox_shown(app) {
        return None;
    }
    let held = app.keys_held();
    let inbox = app.inbox.as_mut()?;
    if inbox.confirm_all {
        return match key {
            Key::Named(Named::Enter) => Some(update(app, Event::InboxMarkAll(Some(true)))),
            Key::Named(Named::Escape) => Some(update(app, Event::InboxMarkAll(Some(false)))),
            _ => Some(Task::none()),
        };
    }
    // A menu over it, such as a room's Notification Settings, or a dialog
    // keeps its own keys.
    if inbox.tab != Tab::Unreads || held {
        return None;
    }
    if modifiers.command() && !modifiers.shift() && !modifiers.alt() {
        if key.as_ref() == Key::Character("z") && undo_mark_read(app) {
            return Some(Task::none());
        }
        return None;
    }
    if !modifiers.is_empty() {
        return None;
    }
    let order: Vec<usize> = crate::unreads::visible(&inbox.blocks, &inbox.shown, &inbox.folded)
        .map(|(index, _)| index)
        .collect();
    let at = inbox
        .focus
        .and_then(|focus| order.iter().position(|&index| index == focus));
    match key {
        Key::Named(Named::ArrowDown) => {
            let next = at.map_or(0, |at| (at + 1).min(order.len().saturating_sub(1)));
            inbox.focus = order.get(next).copied();
            Some(Task::none())
        }
        Key::Named(Named::ArrowUp) => {
            let next = at.map_or(0, |at| at.saturating_sub(1));
            inbox.focus = order.get(next).copied();
            Some(Task::none())
        }
        Key::Named(named @ (Named::ArrowLeft | Named::ArrowRight)) => {
            let room = inbox.blocks.get(inbox.focus?)?.room.clone();
            fold(app, &room, Some(*named == Named::ArrowLeft));
            Some(Task::none())
        }
        Key::Named(Named::Enter) => {
            let room = inbox.blocks.get(inbox.focus?)?.room.clone();
            Some(update(app, Event::InboxOpen(room)))
        }
        _ => None,
    }
}

/// The inbox's head, as Discord's: its padding, its title row's height,
/// the room under a tab's label, the Filter button's side and the filter
/// menu's width.
const INBOX_SIDE: f32 = 16.0;
const TITLE_ROW: f32 = 32.0;
const TAB_FOOT: f32 = 14.0;
const FILTER_BUTTON: f32 = 28.0;
const FILTER_MENU: f32 = 240.0;

/// Keeps the pings the open rooms hold for the inbox's Mentions tab, and
/// says whether its list changed: a ping kept or edited, or a fetch of
/// recent mentions. It runs on every sync, so it costs nothing when
/// nothing pinged.
pub fn mentions_sync(app: &mut App) -> bool {
    let state = app.client.state();
    let hits = &mut app.mention_hits;
    // Another account's pings go with it.
    if app.mentions_of != state.discord_user {
        app.mentions_of.clone_from(&state.discord_user);
        hits.clear();
    }
    let fetched = !Arc::ptr_eq(&app.mentions_seen, &state.recent_mentions);
    if fetched {
        app.mentions_seen = Arc::clone(&state.recent_mentions);
    }
    let live = state
        .selected
        .iter()
        .flat_map(|room| state.messages.iter().map(move |message| (room, message)))
        .chain(state.aside.iter().flat_map(|aside| {
            aside
                .messages
                .iter()
                .map(move |message| (&aside.room, message))
        }))
        // As Discord's Mentions inbox lists them: what pinged this account,
        // not a reply that didn't ping it, nor its own message.
        .filter(|(_, message)| message.mentions_me && !message.own);
    let mut added = false;
    let mut edited = false;
    for (room, message) in live {
        match hits.iter().position(|hit| hit.message.item == message.item) {
            Some(at) if Arc::ptr_eq(&hits[at].message, message) => {}
            Some(at) => {
                hits[at].message = Arc::clone(message);
                edited = true;
            }
            // When full, one older than all kept would only go again.
            None if hits.len() >= MAX_MENTIONS
                && hits
                    .back()
                    .is_some_and(|oldest| oldest.message.timestamp >= message.timestamp) => {}
            None => {
                hits.push_back(MentionHit {
                    room: room.clone(),
                    message: Arc::clone(message),
                });
                added = true;
            }
        }
    }
    if added {
        // Newest first, by when each was sent: a ping a newly opened
        // channel brings sorts under the newer ones.
        hits.make_contiguous().sort_by(|a, b| {
            b.message
                .timestamp
                .cmp(&a.message.timestamp)
                .then_with(|| mention_order(&b.message.item).cmp(&mention_order(&a.message.item)))
        });
        hits.truncate(MAX_MENTIONS);
    }
    added || edited || fetched
}

/// Where a kept ping falls, newest first: its message's snowflake.
fn mention_order(item: &str) -> u64 {
    item.split_once(':')
        .and_then(|(_, id)| id.parse().ok())
        .unwrap_or_default()
}

/// How many of the kept pings the Mentions tab shows.
const MENTION_ROWS: usize = 30;

/// The inbox's rows for its tab, from what the client already knows:
/// the channels and conversations with unread messages, muted ones only
/// for a mention, or those that mention this account.
pub fn inbox_sync(app: &mut App) {
    if app.inbox.is_none() {
        // The Unreads tab's messages go with it.
        if !app.client.state().unreads.is_empty() {
            app.client
                .dispatch(yapfast_core::application::Action::ForgetUnreads);
        }
        return;
    }
    // The cards laid out before, which a ping still showing keeps.
    let (tab, mut laid) = {
        let inbox = app.inbox.as_mut().expect("open");
        (inbox.tab, std::mem::take(&mut inbox.mentions))
    };
    let (filter, server) = (app.layout.mention_filter, open_server(app));
    let state = app.client.state();
    let mentions_only = tab == Tab::Mentions;
    // Each channel's server, found once.
    let places: std::collections::HashMap<&str, &str> = state
        .servers
        .iter()
        .flat_map(|server| {
            server
                .channels
                .iter()
                .map(|channel| (channel.as_str(), server.name.as_str()))
        })
        .collect();
    let rooms: std::collections::HashMap<&str, &yapfast_core::chat::ChatRoom> = state
        .rooms
        .iter()
        .map(|room| (room.id.as_str(), room.as_ref()))
        .collect();
    let row_of = |room: &yapfast_core::chat::ChatRoom| InboxRow {
        direct: room.direct,
        id: room.id.clone(),
        name: if room.direct {
            room.name.clone()
        } else {
            format!("#{}", room.name)
        },
        avatar_name: room.name.clone(),
        place: places
            .get(room.id.as_str())
            .map(|place| (*place).to_owned())
            .unwrap_or_default(),
        picture: room.direct.then(|| room.avatar.clone()).flatten(),
        group_icon: room.direct.then(|| room_group_icon(room)).flatten(),
        mentions: room.mentions,
    };
    let rows: Vec<InboxRow> = state
        .rooms
        .iter()
        .filter(|room| !room.request && !room.unlisted)
        .filter(|room| room.mentions > 0 || (!mentions_only && room.unread > 0 && !room.muted))
        .map(|room| row_of(room.as_ref()))
        .collect();
    // The Mentions tab's pings: those the open rooms brought and those
    // Discord's Mentions inbox sent, once each, the newest first, under its
    // filter, and where each came from.
    let mut pinged = Vec::new();
    let mut covered: std::collections::HashSet<&str> = Default::default();
    if mentions_only {
        // The open rooms' first, as they may hold a newer edit.
        let mut all: Vec<(&String, &Arc<ChatMessage>)> = app
            .mention_hits
            .iter()
            .map(|hit| (&hit.room, &hit.message))
            .chain(
                state
                    .recent_mentions
                    .iter()
                    .map(|(room, message)| (room, message)),
            )
            .collect();
        all.sort_by(|(_, a), (_, b)| {
            b.timestamp
                .cmp(&a.timestamp)
                .then_with(|| mention_order(&b.item).cmp(&mention_order(&a.item)))
        });
        let mut seen: std::collections::HashSet<&str> = Default::default();
        let me = state.discord_user.as_deref();
        for (room, message) in all {
            if !seen.insert(message.item.as_str()) {
                continue;
            }
            // What counts as kept doesn't depend on the filter: a filter
            // hides pings, it doesn't turn their rooms back into rows.
            covered.insert(room.as_str());
            if pinged.len() >= MENTION_ROWS {
                continue;
            }
            if !filter.shows(message, room, me, server.as_deref()) {
                continue;
            }
            let Some(listed) = rooms.get(room.as_str()) else {
                continue;
            };
            let row = row_of(listed);
            pinged.push((row.id, Arc::clone(message), row.name, row.place, row.direct));
        }
    }
    // Rooms with mentions but no message kept open below the pings, as
    // rows.
    let more: Vec<InboxRow> = if mentions_only {
        rows.iter()
            .filter(|row| row.mentions > 0 && !covered.contains(row.id.as_str()))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    // The pings' cards, laid out once rather than every frame or sync: one
    // already laid out for the same message stays.
    let mut mentions: Vec<MentionRow> = Vec::with_capacity(pinged.len());
    for (room, message, name, place, direct) in pinged {
        let card = match laid
            .iter()
            .position(|kept| kept.room == room && Arc::ptr_eq(&kept.message, &message))
        {
            Some(at) => laid.swap_remove(at).card,
            None => crate::found::found(app, Arc::clone(&message)),
        };
        mentions.push(MentionRow {
            direct,
            room,
            message,
            name,
            place,
            card,
        });
    }
    let inbox = app.inbox.as_mut().expect("open");
    if rows != inbox.rows {
        inbox.rows = rows;
    }
    inbox.mentions = mentions;
    if more != inbox.more {
        inbox.more = more;
    }
    if tab == Tab::Unreads {
        unreads_sync(app);
    } else {
        inbox.waiting = 0;
    }
}

pub(crate) fn server_icon(app: &App) -> Option<&str> {
    let icon = app.sidebar.header.icon.as_deref()?;
    (discord_parts(app)
        && crate::signin::workspace(app)
        && !app.ctx().privacy.covers(crate::privacy::Detail::Servers))
    .then_some(icon)
}

/// The bar across the window's top: Yapfast's frame, or Discord's bar
/// under the desktop's.
pub fn window_bar(app: &App) -> Option<Element<'_, Message>> {
    let height = bar_height(app);
    if height == 0.0 {
        return None;
    }
    let discord = discord_parts(app);
    let theme = &app.theme;
    let workspace = crate::signin::workspace(app);
    let state = app.client.state();
    let settings_open = app.win.settings.is_open();
    let place = if !workspace {
        "Yapfast".to_owned()
    } else if app.sidebar.header.server.is_none() {
        tr("Direct Messages").to_owned()
    } else if app.ctx().privacy.covers(crate::privacy::Detail::Servers) {
        tr("Server").to_owned()
    } else {
        app.sidebar.header.name.clone()
    };
    let ink = if !app.shell.focused {
        theme.faint
    } else if theme.dark {
        theme.nav_open
    } else {
        theme.secondary
    };
    // The Friends, Nitro, Shop and Quests pages name the bar after themselves.
    let (place, icon) = if !workspace || app.sidebar.header.server.is_some() {
        (place, Icon::Dm)
    } else if let Some(screen) = crate::friends::dm_screen(app) {
        match screen {
            DmScreen::Friends => (tr("Friends").to_owned(), Icon::Users),
            DmScreen::Requests => (tr("Direct Messages").to_owned(), Icon::Dm),
            DmScreen::Nitro => ("Nitro".to_owned(), Icon::Gem),
            DmScreen::Shop => ("Shop".to_owned(), Icon::Shop),
            DmScreen::Quests => ("Quests".to_owned(), Icon::Trophy),
            DmScreen::Discover => (place, Icon::Dm),
        }
    } else {
        (place, Icon::Dm)
    };
    let icon: Element<'_, Message> = match server_icon(app) {
        Some(url) => app
            .ctx()
            .avatar_drawn(Some(url), &place, &place, 16.0, 5.0, 1.0),
        None => app
            .look()
            .glyph(icon, 16, theme.secondary)
            .boxed(16.0)
            .into(),
    };
    let middle = row![icon, elide(place).size(12).font(BOLD).color(ink).shrink()]
        .spacing(8)
        .align_y(Alignment::Center);
    let back = workspace && !settings_open && state.can_go_back();
    let forward = workspace && !settings_open && state.can_go_forward();
    let left = row![
        bar_button(
            app,
            Icon::ArrowLeft,
            tr("Back"),
            back.then_some(Event::Back),
            false,
            BarSize::Arrow
        ),
        bar_button(
            app,
            Icon::ArrowRight,
            tr("Forward"),
            forward.then_some(Event::Forward),
            false,
            BarSize::Arrow
        ),
    ]
    .spacing(8)
    .padding(iced::Padding::ZERO.left(6))
    .align_y(Alignment::Center);
    let mut right = row![].align_y(Alignment::Center);
    let mut update = app.update_available.then(|| update_button(app, height));
    if workspace && discord {
        let mut tools = row![
            bar_button(
                app,
                Icon::Inbox,
                tr("Inbox"),
                Some(Event::Inbox),
                app.inbox.is_some(),
                BarSize::Tool
            ),
            bar_button(
                app,
                Icon::Help,
                tr("Help"),
                Some(Event::Help),
                false,
                BarSize::Tool
            ),
        ]
        .spacing(4);
        if let Some(update) = update.take() {
            tools = tools.push(update);
        }
        right = right.push(tools.padding(iced::Padding {
            right: 11.0,
            ..iced::Padding::ZERO
        }));
    }
    if let Some(update) = update {
        right = right.push(update);
    }
    // The window's buttons, and a ground that moves it, only while Yapfast
    // draws the frame; under the desktop's the bar is Discord's alone.
    let framed = app.shell.own_title_bar;
    if framed {
        if workspace && discord {
            right = right.push(controls::bar(theme.outline, 1, 20));
        }
        let maximized = app.shell.maximized;
        right = right
            .push(caption_button(
                app,
                Icon::CaptionMin,
                Event::Minimize,
                false,
                height,
            ))
            .push(caption_button(
                app,
                if maximized {
                    Icon::CaptionRestore
                } else {
                    Icon::CaptionMax
                },
                Event::Maximize,
                false,
                height,
            ))
            .push(caption_button(
                app,
                Icon::CaptionClose,
                Event::Close,
                true,
                height,
            ));
    } else if workspace || app.update_available {
        right = right.padding(iced::Padding {
            right: 4.0,
            ..iced::Padding::ZERO
        });
    }
    // The bar's ground moves the window; its buttons sit over it. Its
    // moves are messages only once pressed: a pointer passing over it
    // sends none.
    let ground: Element<'_, Message> = if framed {
        let mut ground = mouse_area(container(Space::new()).width(Length::Fill).height(height))
            .interaction(Interaction::Idle)
            .on_press(Message::Bar(Event::Press))
            .on_release(Message::Bar(Event::Release))
            .on_double_click(Message::Bar(Event::Maximize));
        if app.bar_drag.armed.is_some() {
            ground = ground.on_move(|at| Message::Bar(Event::Moved(at)));
        }
        ground.into()
    } else {
        container(Space::new())
            .width(Length::Fill)
            .height(height)
            .into()
    };
    let rail = theme.rail;
    let bar = if discord {
        stack![
            ground,
            container(middle)
                .center_x(Length::Fill)
                .height(height)
                .align_y(Alignment::Center)
                .padding([0, 230]),
            row![left, Space::new().width(Length::Fill), right]
                .height(height)
                .align_y(Alignment::Center),
        ]
    } else {
        stack![
            ground,
            row![Space::new().width(Length::Fill), right]
                .height(height)
                .align_y(Alignment::Center),
        ]
    };
    Some(
        container(bar)
            .width(Length::Fill)
            .height(height)
            .style(move |_| crate::style::fill(rail))
            .into(),
    )
}

/// The bar's buttons: Discord draws the back and forward arrows 16 px in
/// a 24 px box and the inbox and help 18 px in a 32 px one.
#[derive(Clone, Copy)]
enum BarSize {
    Arrow,
    Tool,
}

impl BarSize {
    fn width(self) -> f32 {
        match self {
            BarSize::Arrow => 24.0,
            BarSize::Tool => 32.0,
        }
    }

    fn glyph(self) -> u32 {
        match self {
            BarSize::Arrow => 16,
            BarSize::Tool => 18,
        }
    }
}

/// A button in the bar's own row: a glyph on a 4 px rounded ground, its
/// label in a tip below.
fn bar_button<'a>(
    app: &'a App,
    icon: Icon,
    label: &'static str,
    event: Option<Event>,
    active: bool,
    size: BarSize,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let enabled = event.is_some();
    let rest_ink = if !enabled {
        faded(theme.secondary, 0.3)
    } else if active {
        theme.text
    } else {
        theme.secondary
    };
    let glyph = size.glyph();
    let box_size = glyph as f32;
    let base = app.look().glyph(icon, glyph, rest_ink).boxed(box_size);
    let face: Element<'_, Message> = if enabled && !active {
        Hover::new(
            base,
            app.look().glyph(icon, glyph, theme.text).boxed(box_size),
        )
        .into()
    } else {
        base.into()
    };
    let rest = active.then(|| theme.wash(0.12));
    let lit = if !enabled {
        iced::Color::TRANSPARENT
    } else if active {
        theme.wash(0.12)
    } else {
        theme.wash(0.08)
    };
    let face = button(container(face).center(Length::Fill))
        .padding(0)
        .width(size.width())
        .height(24)
        .on_press_maybe(event.map(Message::Bar))
        .style(lit_style(rest, lit, 4.0));
    // What the click opens opens under the tip, which goes while it's open.
    if active {
        return face.into();
    }
    tooltip(face, controls::tip(theme, label), tooltip::Position::Bottom)
        .gap(6)
        .into()
}

/// The id of the bar's update button, by which the tests find it.
pub const UPDATE: &str = "bar-update";

/// A newer release is offered and not skipped: Discord's green download
/// (`GREEN_360`, 18 px as its bar's other tools) last of the bar's tools,
/// after Help. Discord's shows while its update downloads and once it's
/// ready; Yapfast's downloads only on Update and restart, so this tells
/// of the release and opens About, where that is.
fn update_button(app: &App, height: f32) -> Element<'_, Message> {
    let theme = &app.theme;
    let green = iced::Color::from_rgb8(0x23, 0xa5, 0x5a);
    let glyph = if height < HEIGHT {
        BarSize::Arrow.glyph()
    } else {
        BarSize::Tool.glyph()
    };
    let face = app
        .look()
        .glyph(Icon::Download, glyph, green)
        .boxed(glyph as f32);
    let face = button(container(face).center(Length::Fill))
        .padding(0)
        .width(BarSize::Tool.width())
        .height((height - 2.0).min(24.0))
        .on_press(crate::app::settings(crate::settings::Event::Open(
            crate::settings::Section::About,
        )))
        .style(lit_style(None, theme.wash(0.08), 4.0));
    tooltip(
        container(face).id(iced::widget::Id::new(UPDATE)),
        controls::tip(theme, tr("Update available")),
        tooltip::Position::Bottom,
    )
    .gap(6)
    .into()
}

/// The window's minimize, maximize and close: close lights red. The three
/// sit 2 px nearer the edge than their 36 px boxes put them, as Discord's
/// do, so the close box is 2 px narrower and its glyph keeps its place.
fn caption_button(
    app: &App,
    icon: Icon,
    event: Event,
    close: bool,
    height: f32,
) -> Element<'_, Message> {
    let theme = &app.theme;
    let size = CAPTION_GLYPH as f32;
    let base = app
        .look()
        .glyph(icon, CAPTION_GLYPH, theme.secondary)
        .boxed(size);
    let face: Element<'_, Message> = if close {
        Hover::new(
            base,
            app.look()
                .glyph(icon, CAPTION_GLYPH, theme.on_danger)
                .boxed(size),
        )
        .into()
    } else {
        base.into()
    };
    let lit = if close { theme.danger } else { theme.hover };
    let (width, inset) = if close {
        (CAPTION - 2.0, 2.0)
    } else {
        (CAPTION, 0.0)
    };
    button(container(face).center(Length::Fill).padding(iced::Padding {
        left: inset,
        ..iced::Padding::ZERO
    }))
    .padding(0)
    .width(width)
    .height(height)
    .on_press(Message::Bar(event))
    .style(lit_style(None, lit, 0.0))
    .into()
}

/// The edges and corners that resize a window without the desktop's
/// frame, while it isn't maximized: a layer over the window that only
/// they take the pointer in.
pub fn resize_edges(app: &App) -> Option<Element<'_, Message>> {
    // AppKit handles the edges of resizable windows. winit's drag resize is
    // unsupported on macOS.
    if cfg!(target_os = "macos")
        || !app.shell.own_title_bar
        || bar_height(app) == 0.0
        || app.shell.maximized
    {
        return None;
    }
    use window::Direction;
    let grip = |direction: Direction, width: Length, height: Length| -> Element<'_, Message> {
        let cursor = match direction {
            Direction::North | Direction::South => Interaction::ResizingVertically,
            Direction::East | Direction::West => Interaction::ResizingHorizontally,
            Direction::NorthWest | Direction::SouthEast => Interaction::ResizingDiagonallyDown,
            Direction::NorthEast | Direction::SouthWest => Interaction::ResizingDiagonallyUp,
        };
        mouse_area(container(Space::new()).width(width).height(height))
            .interaction(cursor)
            .on_press(Message::Bar(Event::Resize(direction)))
            .into()
    };
    let fill = Length::Fill;
    let top = row![
        grip(
            Direction::NorthWest,
            Length::Fixed(CORNER),
            Length::Fixed(CORNER)
        ),
        column![
            grip(Direction::North, fill, Length::Fixed(EDGE)),
            Space::new().height(CORNER - EDGE)
        ]
        .width(fill),
        grip(
            Direction::NorthEast,
            Length::Fixed(CORNER),
            Length::Fixed(CORNER)
        ),
    ]
    .height(CORNER);
    let sides = row![
        grip(Direction::West, Length::Fixed(EDGE), fill),
        Space::new().width(fill).height(fill),
        grip(Direction::East, Length::Fixed(EDGE), fill),
    ]
    .height(fill);
    let bottom = row![
        grip(
            Direction::SouthWest,
            Length::Fixed(CORNER),
            Length::Fixed(CORNER)
        ),
        column![
            Space::new().height(CORNER - EDGE),
            grip(Direction::South, fill, Length::Fixed(EDGE))
        ]
        .width(fill),
        grip(
            Direction::SouthEast,
            Length::Fixed(CORNER),
            Length::Fixed(CORNER)
        ),
    ]
    .height(CORNER);
    Some(column![top, sides, bottom].into())
}

/// How much lower the inbox hangs: its button in the conversation's
/// header, rather than in the bar, puts it the header's height lower.
fn inbox_drop(app: &App) -> f32 {
    if header_tools(app).is_some() {
        crate::header::HEIGHT
    } else {
        0.0
    }
}

/// The inbox popout's width and its top left: 560 px, or what the window
/// leaves, at least 480, at its right under its button.
fn inbox_place(app: &App) -> (f32, Point) {
    let width = INBOX_WIDTH
        .min(app.window.width - 16.0)
        .max(INBOX_LEAST.min(app.window.width));
    (
        width,
        Point::new(
            (app.window.width - width - 8.0).max(0.0),
            bar_height(app) + inbox_drop(app) + 4.0,
        ),
    )
}

/// Whether the inbox popout shows: open, under its button in the bar or in
/// the conversation's header, over the workspace.
/// The inbox's list of the tab it shows, while it shows: Page Up and Down
/// scroll it.
pub fn inbox_list(app: &App) -> Option<&'static str> {
    if !inbox_shown(app) {
        return None;
    }
    Some(match app.inbox.as_ref()?.tab {
        Tab::Unreads => UNREADS_LIST,
        Tab::Mentions => MENTIONS_LIST,
    })
}

pub fn inbox_shown(app: &App) -> bool {
    app.inbox.is_some()
        && (bar_height(app) > 0.0 && discord_parts(app) || header_tools(app).is_some())
        && crate::signin::workspace(app)
}

/// The inbox popout under the bar's Inbox button, as Discord's: 560 px
/// wide, its head with Unreads and Mentions. Unreads lists the rooms with
/// something waiting and their unread messages (`unreads.rs`); Mentions
/// its pings' own messages under a filter, a click jumping to the message,
/// and the rooms with mentions but no message kept below.
pub fn inbox_view(app: &App) -> Option<Element<'_, Message>> {
    let inbox = app.inbox.as_ref()?;
    if !inbox_shown(app) {
        return None;
    }
    let header = inbox_drop(app);
    let theme = &app.theme;
    let look = app.look();
    // Discord's tab bar ("top", "brand"): each tab an equal share, its
    // label over a 2 px underline in the accent while it's chosen.
    let tab = |label: &'static str, which: Tab| -> Element<'_, Message> {
        let selected = inbox.tab == which;
        let underline = if selected {
            theme.accent
        } else {
            iced::Color::TRANSPARENT
        };
        button(
            column![
                container(
                    text(label)
                        .size(16)
                        .font(theme.font("tabs", crate::fonts::MEDIUM))
                        .color(if selected {
                            theme.text
                        } else {
                            theme.secondary
                        }),
                )
                .center_x(Length::Fill)
                .padding(iced::Padding::ZERO.bottom(TAB_FOOT)),
                controls::bar(underline, Length::Fill, 2),
            ]
            .width(Length::Fill),
        )
        .padding(iced::Padding::ZERO.left(8).right(8))
        .width(Length::Fill)
        .on_press(Message::Bar(Event::InboxTab(which)))
        .style(lit_style(None, iced::Color::TRANSPARENT, 0.0))
        .into()
    };
    // The head's buttons, as Discord's: Mark All as Read on Unreads, the
    // Filter on Mentions, then View Friend Requests with how many wait.
    let mut buttons = row![].spacing(8).align_y(Alignment::Center);
    buttons = buttons.push(match inbox.tab {
        Tab::Unreads => look
            .icon_button(
                Icon::CheckDouble,
                crate::unreads::mark_all(),
                (!inbox.blocks.is_empty()).then_some(Message::Bar(Event::InboxMarkAll(None))),
            )
            .size(FILTER_BUTTON, 18),
        Tab::Mentions => look
            .icon_button(
                Icon::FiltersHorizontal,
                tr("Filter"),
                Message::Bar(Event::MentionsFilter),
            )
            .size(FILTER_BUTTON, 18),
    });
    let waiting = crate::friends::requests::waiting(app.client.state());
    let friends = look
        .icon_button(
            Icon::Users,
            tr("View Friend Requests"),
            Message::Bar(Event::InboxFriendRequests),
        )
        .size(FILTER_BUTTON, 16);
    buttons = buttons.push(if waiting > 0 {
        let count = controls::count_pill(
            theme,
            &controls::count_badge(waiting as u64),
            controls::INBOX_COUNT,
            None,
        );
        Element::from(row![friends, count].spacing(2).align_y(Alignment::Center))
    } else {
        friends.into()
    });
    let head = column![
        row![
            look.glyph(Icon::Inbox, 20, theme.text),
            text(tr("Inbox"))
                .size(16)
                .font(theme.font("headings", BOLD))
                .color(theme.text),
            Space::new().width(Length::Fill),
            buttons,
        ]
        .spacing(8)
        .height(TITLE_ROW)
        .align_y(Alignment::Center),
        row![
            tab(tr("Unreads"), Tab::Unreads),
            tab(tr("Mentions"), Tab::Mentions)
        ]
        .spacing(4),
    ]
    .spacing(16)
    .padding(iced::Padding {
        top: INBOX_SIDE,
        left: INBOX_SIDE,
        right: INBOX_SIDE,
        bottom: 0.0,
    });
    let on_scroll = |viewport: iced::widget::scrollable::Viewport| {
        let foot = viewport.content_bounds().height
            - viewport.absolute_offset().y
            - viewport.bounds().height;
        Message::Bar(Event::InboxScrolled(
            crate::sync::Scroll::of(viewport),
            foot < crate::unreads::MORE_WITHIN,
        ))
    };
    let body: Element<'_, Message> = if inbox.tab == Tab::Unreads {
        if inbox.blocks.is_empty() {
            crate::unreads::caught_up(app)
        } else {
            scroll_view(crate::unreads::list(app, inbox))
                .id(UNREADS_LIST)
                .on_scroll(on_scroll)
                .style(scrollbar(theme))
                .height(Length::Fill)
                .into()
        }
    } else {
        if inbox.mentions.is_empty() && inbox.more.is_empty() {
            // As Discord's tab says it with nothing to list.
            column![
                text(tr("You made it through everything!"))
                    .size(16)
                    .font(BOLD)
                    .color(theme.text),
                text(tr(
                    "Whenever someone mentions you it will be saved here for 7 days."
                ))
                .size(14)
                .color(theme.muted)
                .align_x(Alignment::Center),
            ]
            .spacing(8)
            .padding(iced::Padding {
                top: 32.0,
                left: 16.0,
                right: 16.0,
                bottom: 0.0,
            })
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .into()
        } else {
            let mut list = column![].spacing(8).width(Length::Fill);
            for ping in &inbox.mentions {
                list = list.push(mention_card(app, ping));
            }
            if !inbox.more.is_empty() {
                list = list.push(
                    text(tr("More channels with mentions"))
                        .size(12)
                        .color(theme.muted),
                );
                for entry in &inbox.more {
                    list = list.push(inbox_line(app, entry));
                }
            }
            scroll_view(container(list).padding(iced::Padding {
                top: 8.0,
                left: 8.0,
                right: 8.0,
                bottom: 8.0,
            }))
            .id(MENTIONS_LIST)
            .on_scroll(on_scroll)
            .style(scrollbar(theme))
            .height(Length::Fill)
            .into()
        }
    };
    let surface = yapfast_core::themes::package::art::ArtSurface::Popout;
    let decorated =
        app.themes.decorates(&theme.id, surface) || theme.package_paint(surface.ground()).is_some();
    let (raised, line) = (
        if decorated {
            iced::Color::TRANSPARENT
        } else {
            theme.raised
        },
        theme.line,
    );
    let (width, at) = inbox_place(app);
    let panel = container(column![
        head,
        controls::bar(theme.line, Length::Fill, 1),
        body
    ])
    .width(width)
    // `window` is the room under the bar already: the panel starts 4 px
    // under its button, in the bar or in the conversation's header, stops
    // 12 px over the window's foot, and takes at most 70% of the window's
    // height, as Discord's.
    .height(
        (app.window.height * INBOX_TALL)
            .min(app.window.height - header - 4.0 - 12.0)
            .min(INBOX_MOST),
    )
    .style(move |_| crate::style::surface_panel(theme, "popout", raised, line, 8.0));
    let panel = crate::theme_art::surface(panel, app.ctx(), surface);
    let mut layers = stack![
        controls::outside(Message::Bar(Event::CloseInbox), false),
        controls::placed(mouse_area(panel).on_press(Message::Nothing), at.x, at.y),
    ];
    if inbox.confirm_all {
        layers = layers.push(crate::unreads::confirm_all(app));
    }
    Some(layers.into())
}

/// A ping's message as the Mentions tab shows it: where it came from over
/// its card; a click jumps to it.
fn mention_card<'a>(app: &'a App, ping: &'a MentionRow) -> Element<'a, Message> {
    let ctx = app.ctx();
    let theme = &app.theme;
    let mut where_ = row![ctx.cover_dm(
        ping.direct,
        elide(ping.name.as_str()).size(12).color(theme.secondary)
    )];
    if !ping.place.is_empty() {
        where_ = where_
            .push(text("·").size(12).color(theme.muted))
            .push(ctx.cover(
                crate::privacy::Detail::Servers,
                elide(ping.place.as_str()).size(12).color(theme.muted),
            ));
    }
    let jump = Message::Bar(Event::InboxOpenMessage {
        room: ping.room.clone(),
        item: ping.message.item.clone(),
    });
    column![
        container(where_.spacing(4)).padding(iced::Padding {
            left: 12.0,
            right: 12.0,
            top: 0.0,
            bottom: 0.0,
        }),
        crate::found::found_view(ctx, &ping.card, jump),
    ]
    .spacing(2)
    .into()
}

fn inbox_line<'a>(app: &'a App, entry: &'a InboxRow) -> Element<'a, Message> {
    let ctx = app.ctx();
    let theme = &app.theme;
    let mut names = column![
        ctx.cover_dm(
            entry.direct,
            elide(entry.name.as_str())
                .size(14)
                .font(BOLD)
                .color(theme.text)
        )
    ];
    if !entry.place.is_empty() {
        names = names.push(ctx.cover(
            crate::privacy::Detail::Servers,
            elide(entry.place.as_str()).size(12).color(theme.muted),
        ));
    }
    let avatar = match &entry.group_icon {
        Some(group) => {
            ctx.face(Face::new(None, &entry.avatar_name, 32.0).group(Some(group.as_face())))
        }
        None => ctx.avatar_tinted(
            entry.picture.as_deref(),
            &entry.avatar_name,
            &entry.id,
            32.0,
            16.0,
            1.0,
        ),
    };
    let mut line = row![avatar, container(names.spacing(2)).width(Length::Fill)]
        .spacing(12)
        .align_y(Alignment::Center);
    if entry.mentions > 0 {
        line = line.push(controls::count_pill(
            theme,
            &controls::count_badge(entry.mentions),
            controls::INBOX_COUNT,
            None,
        ));
    }
    button(
        container(line)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .padding(8)
    .width(Length::Fill)
    .height(INBOX_ROW)
    .on_press(Message::Bar(Event::InboxOpen(entry.id.clone())))
    .style(lit_style(None, theme.wash(0.06), 4.0))
    .into()
}
