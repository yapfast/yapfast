//! Game Overlay, as Discord's client shows its voice widget over a game:
//! while enabled (opt-in, off by default), in a call, and playing a game with
//! Yapfast in the background, the people in the call show in a corner of the
//! screen, each by their avatar, ringed while they speak, and their name with
//! their mute and deafen marks.
//!
//! Discord's client draws it inside the game by hooking its graphics.
//! Yapfast never injects into games so it stays anti-cheat safe: the overlay
//! is a window of its own, see-through, kept over every other, out of the
//! taskbar and Alt+Tab. So it shows over games in a window or borderless
//! fullscreen, not in exclusive fullscreen.
//!
//! Two global keybinds control it while playing (Settings → Keybinds):
//! - `Toggle Game Overlay` hides or shows the HUD.
//! - `Toggle Overlay Lock` switches between click-through HUD mode and an
//!   interactive panel with quick chat and voice controls (Mute, Deafen,
//!   Disconnect), without Alt+Tabbing out of the game.
//!
//! Windows only, as Discord's.

use std::sync::{Arc, OnceLock};

use iced::{
    Alignment, Color, Element, Length, Padding, Point, Size, Task,
    widget::{Space, button, column, container, operation, row, stack, text},
    window,
};
use yapfast_core::application::Action;

use crate::{
    app::{App, Message},
    call::Event,
    controls,
    fonts::{BOLD, SEMIBOLD},
    layout::{OverlayCorner, OverlayShow},
    pictures::Icon,
    style,
};

/// The overlay's window: room for a dozen people at the large size, or a
/// compact interactive chat & voice card when unlocked.
pub const SIZE: Size = Size::new(320.0, 480.0);
/// How far it stays from the screen's edges.
const MARGIN: f32 = 16.0;
/// Base colour under a HUD name chip (its alpha follows `overlay_opacity`).
const CHIP: Color = Color::from_rgba(0.07, 0.07, 0.08, 1.0);
/// Quick-chat input field id in interactive mode.
const INPUT_ID: &str = "overlay-quick-chat";
/// Most recent messages shown in the interactive overlay's quick chat.
const CHAT_LIMIT: usize = 12;

/// The overlay's window while a call or interactive overlay has it.
pub struct Overlay {
    pub id: window::Id,
    /// The screen's size, once heard, and the corner it was put in.
    monitor: Option<Size>,
    placed: Option<OverlayCorner>,
    /// Whether the OS window is currently interactive (unlocked) rather than
    /// click-through.
    interactive: bool,
}

/// Configured overlay background opacity as a 0.0..=1.0 alpha factor.
pub fn opacity_alpha(app: &App) -> f32 {
    f32::from(app.layout.prefs.overlay_opacity()) / 100.0
}

/// Whether the overlay's window should be there: on Windows, when Game Overlay
/// is turned on, while in a call or unlocked interactively. Tests have it
/// everywhere.
pub fn wanted(app: &App) -> bool {
    (cfg!(windows) || cfg!(test))
        && app.layout.prefs.overlay_enabled()
        && (app.client.state().voice.active() || app.call.overlay_interactive)
}

/// Whether it shows anything now: unlocked interactively, or a game is being
/// played (as Game Activity detects it), not hidden by keybind, and Yapfast's
/// main window isn't in front.
pub fn showing(app: &App) -> bool {
    wanted(app)
        && (app.call.overlay_interactive
            || (!app.call.overlay_hidden
                && !app.shell.focused
                && app.client.state().discord_playing.is_some()))
}

pub fn find(app: &App, id: window::Id) -> bool {
    app.call
        .overlay
        .as_ref()
        .is_some_and(|overlay| overlay.id == id)
}

/// Global keybind `Toggle Game Overlay`: hides or restores the HUD. Hiding
/// while interactive also locks the overlay back into click-through mode.
pub fn toggle_visible(app: &mut App) -> Task<Message> {
    if !app.layout.prefs.overlay_enabled() {
        return Task::none();
    }
    if app.call.overlay_interactive {
        app.call.overlay_hidden = true;
        return set_interactive(app, false);
    }
    app.call.overlay_hidden = !app.call.overlay_hidden;
    Task::none()
}

/// Global keybind `Toggle Overlay Lock`: unlocks the overlay for interaction
/// (quick chat + call controls) or locks it back into click-through mode.
pub fn toggle_interactive(app: &mut App) -> Task<Message> {
    if !app.layout.prefs.overlay_enabled() {
        return Task::none();
    }
    let next = !app.call.overlay_interactive;
    set_interactive(app, next)
}

/// Switches interactive mode on or off, reclaiming draft memory when locking
/// and syncing the overlay window.
pub fn set_interactive(app: &mut App, interactive: bool) -> Task<Message> {
    if interactive && !app.layout.prefs.overlay_enabled() {
        return Task::none();
    }
    app.call.overlay_interactive = interactive;
    if interactive {
        app.call.overlay_hidden = false;
    } else {
        app.call.overlay_draft.clear();
        app.call.overlay_draft.shrink_to_fit();
    }
    let synced = sync(app);
    if interactive && selected_writable_room(app).is_some() {
        Task::batch([synced, operation::focus(INPUT_ID)])
    } else {
        synced
    }
}

/// Sends the interactive overlay's quick-chat draft to the currently selected
/// room without disturbing the main composer's draft, reply, or staged files.
pub(super) fn send(app: &mut App) -> Task<Message> {
    if app.call.overlay_draft.trim().is_empty() {
        return Task::none();
    }
    let Some(room) = selected_writable_room(app) else {
        return Task::none();
    };
    let text = std::mem::take(&mut app.call.overlay_draft);
    app.client.dispatch(Action::SendText { room, text });
    app.sync()
}

/// Makes the overlay's window or closes it as [`wanted`] says, puts it in the
/// corner chosen, and updates click-through vs interactive OS window flags.
pub fn sync(app: &mut App) -> Task<Message> {
    if !app.layout.prefs.overlay_enabled() && app.call.overlay_interactive {
        app.call.overlay_interactive = false;
        app.call.overlay_draft.clear();
        app.call.overlay_draft.shrink_to_fit();
    }
    let want = wanted(app);
    let interactive = app.call.overlay_interactive;
    match app.call.overlay.as_mut() {
        None if want => open(app),
        Some(overlay) if !want => {
            let id = overlay.id;
            app.call.overlay = None;
            window::close(id)
        }
        Some(overlay) => {
            let mut tasks = Vec::new();
            let corner = app.layout.prefs.overlay_corner;
            if let Some(monitor) = overlay.monitor {
                if overlay.placed != Some(corner) {
                    overlay.placed = Some(corner);
                    tasks.push(window::move_to(overlay.id, place(corner, monitor)));
                }
                if overlay.interactive != interactive {
                    overlay.interactive = interactive;
                    tasks.push(
                        window::run(overlay.id, move |window| {
                            #[cfg(windows)]
                            crate::desktop::desktop().float_overlay(window, interactive);
                            let _ = (window, interactive);
                        })
                        .discard(),
                    );
                }
            }
            Task::batch(tasks)
        }
        None => Task::none(),
    }
}

/// Makes the window, hidden, then asks for the screen's size to put it in
/// its corner ([`placed`]).
fn open(app: &mut App) -> Task<Message> {
    let (id, opened) = window::open(window::Settings {
        size: SIZE,
        position: window::Position::Specific(Point::ORIGIN),
        visible: false,
        resizable: false,
        decorations: false,
        transparent: true,
        level: window::Level::AlwaysOnTop,
        exit_on_close_request: false,
        platform_specific: platform(),
        ..window::Settings::default()
    });
    app.call.overlay = Some(Overlay {
        id,
        monitor: None,
        placed: None,
        interactive: false,
    });
    opened.then(|id| {
        window::monitor_size(id)
            .map(move |monitor| Message::Call(Event::OverlayPlaced(id, monitor)))
    })
}

fn platform() -> window::settings::PlatformSpecific {
    #[cfg(windows)]
    {
        window::settings::PlatformSpecific {
            skip_taskbar: true,
            ..Default::default()
        }
    }
    #[cfg(not(windows))]
    {
        Default::default()
    }
}

/// The screen's size heard: the window goes to its corner, then shows
/// click-through (or interactive if unlocked) via
/// [`crate::desktop::Desktop::float_overlay`].
pub(super) fn placed(app: &mut App, id: window::Id, monitor: Option<Size>) -> Task<Message> {
    let corner = app.layout.prefs.overlay_corner;
    let interactive = app.call.overlay_interactive;
    let writable = interactive && selected_writable_room(app).is_some();
    let Some(overlay) = app.call.overlay.as_mut().filter(|overlay| overlay.id == id) else {
        return Task::none();
    };
    let monitor = monitor.unwrap_or(SIZE);
    overlay.monitor = Some(monitor);
    overlay.placed = Some(corner);
    overlay.interactive = interactive;
    let shown = window::run(id, move |window| {
        #[cfg(windows)]
        crate::desktop::desktop().float_overlay(window, interactive);
        let _ = (window, interactive);
    });
    let task = window::move_to(id, place(corner, monitor)).chain(shown.discard());
    if writable {
        task.chain(operation::focus(INPUT_ID))
    } else {
        task
    }
}

/// Where the window goes for `corner` of a screen `monitor` big.
pub fn place(corner: OverlayCorner, monitor: Size) -> Point {
    let right = (monitor.width - SIZE.width - MARGIN).max(0.0);
    let bottom = (monitor.height - SIZE.height - MARGIN).max(0.0);
    match corner {
        OverlayCorner::TopLeft => Point::new(MARGIN, MARGIN),
        OverlayCorner::TopRight => Point::new(right, MARGIN),
        OverlayCorner::BottomLeft => Point::new(MARGIN, bottom),
        OverlayCorner::BottomRight => Point::new(right, bottom),
    }
}

/// The window closed by the desktop.
pub fn closed(app: &mut App, id: window::Id) {
    if find(app, id) {
        app.call.overlay = None;
        app.call.overlay_interactive = false;
        app.call.overlay_draft.clear();
        app.call.overlay_draft.shrink_to_fit();
    }
}

/// The theme the overlay's window is drawn in, by which its ground is
/// left see-through ([`is_theme`]).
pub fn theme() -> iced::Theme {
    static THEME: OnceLock<iced::Theme> = OnceLock::new();
    THEME
        .get_or_init(|| iced::Theme::custom("Yapfast Game Overlay", iced::theme::Palette::DARK))
        .clone()
}

pub fn is_theme(theme: &iced::Theme) -> bool {
    match (theme, &self::theme()) {
        (iced::Theme::Custom(this), iced::Theme::Custom(overlay)) => Arc::ptr_eq(this, overlay),
        _ => false,
    }
}

/// The people the overlay shows, as Display Users says: all of them, or
/// only those speaking.
pub fn shown_people(app: &App) -> Vec<&yapfast_core::voice::Participant> {
    let users = app.layout.prefs.overlay_users;
    app.client
        .state()
        .voice
        .participants
        .iter()
        .filter(|person| match users {
            OverlayShow::Always => true,
            OverlayShow::Speaking => crate::call::speaking(person),
            OverlayShow::Never => false,
        })
        .collect()
}

fn selected_room(app: &App) -> Option<&yapfast_core::chat::ChatRoom> {
    let state = app.client.state();
    let id = state.selected.as_deref()?;
    state
        .rooms
        .iter()
        .find(|room| room.id == id)
        .map(std::ops::Deref::deref)
}

fn selected_writable_room(app: &App) -> Option<String> {
    let state = app.client.state();
    let id = state.selected.as_deref()?;
    state.can_write_in(id).then(|| id.to_owned())
}

/// The window's view: nothing unless it's [`showing`], the interactive card
/// when unlocked, else the click-through voice HUD in its corner.
pub fn view(app: &App) -> Element<'_, Message> {
    if !showing(app) {
        return Space::new().into();
    }
    if app.call.overlay_interactive {
        return interactive_view(app);
    }
    let prefs = &app.layout.prefs;
    let corner = prefs.overlay_corner;
    let right = matches!(corner, OverlayCorner::TopRight | OverlayCorner::BottomRight);
    let bottom = matches!(
        corner,
        OverlayCorner::BottomLeft | OverlayCorner::BottomRight
    );
    let alpha = opacity_alpha(app);
    let mut people = column![].spacing(4).align_x(if right {
        Alignment::End
    } else {
        Alignment::Start
    });
    for person in shown_people(app) {
        people = people.push(person_row(app, person, alpha));
    }
    if let Some(watchers) = watchers_chip(app, alpha) {
        people = people.push(watchers);
    }
    container(people)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(if right {
            Alignment::End
        } else {
            Alignment::Start
        })
        .align_y(if bottom {
            Alignment::End
        } else {
            Alignment::Start
        })
        .into()
}

/// Interactive overlay card: channel header with Lock button, compact voice
/// controls (when in a call), recent messages, and a quick-chat composer.
fn interactive_view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let look = app.look();
    let alpha = opacity_alpha(app);
    let state = app.client.state();
    let voice = &state.voice;

    let room = selected_room(app);
    let title_label = match room {
        Some(room) if room.direct => room.name.clone(),
        Some(room) => format!("#{}", room.name),
        None => "Game Overlay".to_owned(),
    };

    let header = row![
        text(title_label)
            .size(14)
            .font(BOLD)
            .color(theme.text)
            .wrapping(text::Wrapping::None),
        Space::new().width(Length::Fill),
        overlay_icon_button(
            look.glyph(Icon::Lock, 15, theme.secondary),
            theme.raised,
            theme.wash(0.12),
            Message::Call(Event::OverlayLock),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut content = column![header].spacing(8).height(Length::Fill);

    if voice.active() {
        let mute_icon = if voice.muted { Icon::MicOff } else { Icon::Mic };
        let deafen_icon = if voice.deafened {
            Icon::HeadphoneOff
        } else {
            Icon::Headphones
        };
        let voice_bar = row![
            overlay_icon_button(
                look.glyph(
                    mute_icon,
                    16,
                    if voice.muted {
                        theme.danger
                    } else {
                        theme.text
                    }
                ),
                theme.raised,
                theme.wash(0.12),
                Message::Account(crate::account::Event::Mute),
            ),
            overlay_icon_button(
                look.glyph(
                    deafen_icon,
                    16,
                    if voice.deafened {
                        theme.danger
                    } else {
                        theme.text
                    }
                ),
                theme.raised,
                theme.wash(0.12),
                Message::Account(crate::account::Event::Deafen),
            ),
            Space::new().width(Length::Fill),
            overlay_icon_button(
                look.glyph(Icon::PhoneOff, 16, theme.on_danger),
                theme.danger,
                theme.danger_hover,
                Message::Call(Event::Leave),
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let mut voice_section = column![voice_bar].spacing(4);
        let people = shown_people(app);
        if !people.is_empty() {
            let mut strip = column![].spacing(2);
            for person in people.into_iter().take(6) {
                strip = strip.push(person_row(app, person, alpha));
            }
            voice_section = voice_section.push(strip);
        }
        if let Some(watchers) = watchers_chip(app, alpha) {
            voice_section = voice_section.push(watchers);
        }
        let voice_ground = Color {
            a: (alpha * 0.6).min(1.0),
            ..theme.raised
        };
        content = content.push(
            container(voice_section)
                .width(Length::Fill)
                .padding(Padding::from([6, 8]))
                .style(move |_| style::rounded(voice_ground, 8.0)),
        );
    }

    let messages_view: Element<'_, Message> = if room.is_none() {
        container(
            text("Select a channel in Yapfast to view or send messages here.")
                .size(12)
                .color(theme.muted),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_y(Length::Fill)
        .into()
    } else {
        let visible: Vec<_> = state
            .messages
            .iter()
            .filter(|msg| !msg.deleted && !msg.blocked && !msg.ignored)
            .collect();
        let start = visible.len().saturating_sub(CHAT_LIMIT);
        let recent = &visible[start..];
        if recent.is_empty() {
            container(text("No messages yet.").size(12).color(theme.muted))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else {
            let mut list = column![].spacing(6).width(Length::Fill);
            for msg in recent {
                let author_color = msg.color.map(style::hex).unwrap_or(theme.text);
                let body = if !msg.body.is_empty() {
                    msg.body.as_str()
                } else if !msg.attachments.is_empty() {
                    "[attachment]"
                } else if !msg.embeds.is_empty() {
                    "[embed]"
                } else {
                    ""
                };
                if body.is_empty() {
                    continue;
                }
                list = list.push(
                    column![
                        text(msg.author.as_str())
                            .size(12)
                            .font(SEMIBOLD)
                            .color(author_color),
                        text(body).size(12).color(theme.secondary),
                    ]
                    .spacing(1),
                );
            }
            crate::widgets::scroll_view(list)
                .barless()
                .anchor_bottom()
                .height(Length::Fill)
                .into()
        }
    };

    let chat_ground = Color {
        a: (alpha * 0.5).min(1.0),
        ..theme.sunken
    };
    content = content.push(
        container(messages_view)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(8)
            .style(move |_| style::rounded(chat_ground, 8.0)),
    );

    if selected_writable_room(app).is_some() {
        let input = controls::field(
            theme,
            INPUT_ID,
            "Quick message…",
            &app.call.overlay_draft,
            false,
            true,
        )
        .size(13)
        .padding([6, 10])
        .on_input(|text| Message::Call(Event::OverlayDraft(text)))
        .on_submit(Message::Call(Event::OverlaySend));

        let can_send = !app.call.overlay_draft.trim().is_empty();
        let send_btn = button(look.glyph(
            Icon::Send,
            15,
            if can_send {
                theme.on_accent
            } else {
                theme.faint
            },
        ))
        .padding([7, 9])
        .style({
            let (bg, hover, disabled) = (theme.accent, theme.accent_hover, theme.raised);
            move |_, status| button::Style {
                background: Some(
                    if !can_send {
                        disabled
                    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                        hover
                    } else {
                        bg
                    }
                    .into(),
                ),
                border: style::round(6.0),
                ..Default::default()
            }
        });
        let send_btn = if can_send {
            send_btn.on_press(Message::Call(Event::OverlaySend))
        } else {
            send_btn
        };
        content = content.push(row![input, send_btn].spacing(6).align_y(Alignment::Center));
    } else if room.is_some() {
        content = content.push(
            text("This channel is read-only.")
                .size(11)
                .color(theme.muted),
        );
    }

    content = content.push(
        text("Esc or Lock keybind to return to game")
            .size(11)
            .color(theme.faint),
    );

    let card_ground = Color {
        a: alpha,
        ..theme.panel
    };
    let card_border = Color {
        a: (alpha + 0.1).min(1.0),
        ..theme.menu_line
    };
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(10)
        .style(move |_| style::outlined(card_ground, card_border, 10.0))
        .into()
}

fn overlay_icon_button<'a>(
    glyph: impl Into<Element<'a, Message>>,
    rest: Color,
    hover: Color,
    message: Message,
) -> Element<'a, Message> {
    button(glyph)
        .padding([6, 8])
        .on_press(message)
        .style(move |_, status| button::Style {
            background: Some(
                if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    hover
                } else {
                    rest
                }
                .into(),
            ),
            border: style::round(6.0),
            ..Default::default()
        })
        .into()
}

/// Whether `person` is currently sharing their screen in `voice`.
pub fn is_streaming(
    voice: &yapfast_core::voice::State,
    person: &yapfast_core::voice::Participant,
) -> bool {
    person.streaming || (person.local && voice.sharing.is_some())
}

/// How many people (excluding the streamer) are currently known to be watching
/// `person`'s stream.
pub fn stream_viewer_count(
    voice: &yapfast_core::voice::State,
    person: &yapfast_core::voice::Participant,
) -> usize {
    if person.local {
        voice.sharing.as_ref().map_or(0, |sharing| {
            sharing
                .viewers
                .iter()
                .filter(|id| id.as_str() != person.id)
                .count()
        })
    } else {
        voice
            .watching
            .iter()
            .find(|watching| watching.user == person.id)
            .map_or(0, |watching| {
                watching
                    .viewers
                    .iter()
                    .filter(|id| id.as_str() != person.id)
                    .count()
            })
    }
}

/// Whether `person` is currently watching a stream in `voice` (your own share,
/// or a stream you are watching).
pub fn is_watching_stream(
    voice: &yapfast_core::voice::State,
    person: &yapfast_core::voice::Participant,
) -> bool {
    if person.local && !voice.watching.is_empty() {
        return true;
    }
    if voice
        .sharing
        .as_ref()
        .is_some_and(|sharing| !person.local && sharing.viewers.contains(&person.id))
    {
        return true;
    }
    voice
        .watching
        .iter()
        .any(|watching| watching.user != person.id && watching.viewers.contains(&person.id))
}

/// Display names of active stream watchers (for your own share when sharing,
/// otherwise for the stream(s) you're watching), in call order.
pub fn stream_watchers(voice: &yapfast_core::voice::State) -> Vec<&str> {
    if let Some(sharing) = &voice.sharing {
        return voice
            .participants
            .iter()
            .filter(|person| !person.local && sharing.viewers.contains(&person.id))
            .map(|person| person.user.as_str())
            .collect();
    }
    if voice.watching.is_empty() {
        return Vec::new();
    }
    voice
        .participants
        .iter()
        .filter(|person| {
            voice
                .watching
                .iter()
                .any(|watching| watching.user != person.id && watching.viewers.contains(&person.id))
        })
        .map(|person| person.user.as_str())
        .collect()
}

/// Compact chip listing who is watching the active stream, so watchers remain
/// visible even when Display Users is set to "Only while speaking".
fn watchers_chip(app: &App, alpha: f32) -> Option<Element<'_, Message>> {
    let voice = &app.client.state().voice;
    let names = stream_watchers(voice);
    if names.is_empty() {
        return None;
    }
    let small = app.layout.prefs.overlay_small;
    let glyph = if small { 12 } else { 13 };
    let label = if names.len() <= 3 {
        format!("Watching: {}", names.join(", "))
    } else {
        format!("Watching: {} +{}", names[..3].join(", "), names.len() - 3)
    };
    let chip_ground = Color { a: alpha, ..CHIP };
    let line = row![
        app.look().glyph(Icon::Eye, glyph, Color::WHITE),
        text(label)
            .size(if small { 11.0 } else { 12.0 })
            .font(SEMIBOLD)
            .color(Color::WHITE)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    Some(
        container(
            container(line)
                .padding([3.0, 7.0])
                .max_width(SIZE.width - 12.0)
                .clip(true)
                .style(move |_| style::rounded(chip_ground, 4.0)),
        )
        .padding([0, 3])
        .into(),
    )
}

/// Someone's row: their avatar, ringed green while they speak, then their
/// name and status marks (muted, deafened, LIVE streaming, stream watcher) on
/// a dark chip.
fn person_row<'a>(
    app: &'a App,
    person: &'a yapfast_core::voice::Participant,
    alpha: f32,
) -> Element<'a, Message> {
    let theme = &app.theme;
    let prefs = &app.layout.prefs;
    let voice = &app.client.state().voice;
    let small = prefs.overlay_small;
    let side = if small { 24.0 } else { 32.0 };
    let speaking = crate::call::speaking(person);
    let opacity = if person.connected { 1.0 } else { 0.5 };
    let avatar = app.ctx().avatar(
        person.avatar.as_deref(),
        &person.user,
        side,
        side / 2.0,
        opacity,
    );
    // The ring, round the avatar and outside it, as the channel list's.
    let avatar: Element<'a, Message> = if speaking {
        let ring = theme.live;
        let outer = side + 6.0;
        stack![
            avatar,
            crate::widgets::Overhang::new(
                container(Space::new())
                    .width(outer)
                    .height(outer)
                    .style(move |_| iced::widget::container::Style {
                        border: iced::Border {
                            color: ring,
                            width: 2.0,
                            radius: (outer / 2.0).into(),
                        },
                        ..Default::default()
                    }),
                -3.0,
                -3.0,
            ),
        ]
        .into()
    } else {
        avatar
    };
    let named = match prefs.overlay_names {
        OverlayShow::Always => true,
        OverlayShow::Speaking => speaking,
        OverlayShow::Never => false,
    };
    let look = app.look();
    let glyph: u32 = if small { 12 } else { 14 };
    let mut chip = row![].spacing(4).align_y(Alignment::Center);
    if named {
        chip = chip.push(
            text(person.user.as_str())
                .size(if small { 12.0 } else { 14.0 })
                .font(SEMIBOLD)
                .color(Color {
                    a: opacity,
                    ..Color::WHITE
                })
                .wrapping(text::Wrapping::None),
        );
    }
    let mut marked = false;
    if is_streaming(voice, person) {
        let live_bg = theme.danger;
        let live_pill = container(
            text("LIVE")
                .size(if small { 9.0 } else { 10.0 })
                .font(BOLD)
                .color(Color::WHITE),
        )
        .padding([1.0, 5.0])
        .style(move |_| style::rounded(live_bg, 3.0));
        chip = chip.push(live_pill);
        let viewers = stream_viewer_count(voice, person);
        if viewers > 0 {
            chip = chip.push(
                row![
                    look.glyph(Icon::Eye, glyph.saturating_sub(1), Color::WHITE),
                    text(viewers.to_string())
                        .size(if small { 10.0 } else { 11.0 })
                        .font(BOLD)
                        .color(Color::WHITE),
                ]
                .spacing(2)
                .align_y(Alignment::Center),
            );
        }
        marked = true;
    }
    if is_watching_stream(voice, person) {
        chip = chip.push(look.glyph(Icon::Eye, glyph, Color::WHITE));
        marked = true;
    }
    if person.speaking_blocked || person.muted || person.deafened {
        chip = chip.push(look.glyph(Icon::MicOff, glyph, theme.danger));
        marked = true;
    }
    if person.deafened {
        chip = chip.push(look.glyph(Icon::HeadphoneOff, glyph, theme.danger));
        marked = true;
    }
    let mut face = row![avatar].spacing(6).align_y(Alignment::Center);
    if named || marked {
        let chip_ground = Color { a: alpha, ..CHIP };
        face = face.push(
            container(chip)
                .padding([2.0, 6.0])
                .max_width(SIZE.width - side - 16.0)
                .clip(true)
                .style(move |_| style::rounded(chip_ground, 4.0)),
        );
    }
    // Room for the ring outside the avatar.
    container(face).padding(3).into()
}

/// The window's title, which no one sees but the desktop's lists.
pub const TITLE: &str = "Yapfast Game Overlay";
