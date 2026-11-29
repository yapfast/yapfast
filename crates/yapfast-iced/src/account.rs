//! The account's card at the foot of the rail and the sidebar: the avatar
//! with its presence, the name and what the account is up to (its username
//! under the pointer), then the mic, the headphones and Settings.

use iced::{
    Alignment, Element, Length, Padding, Point,
    widget::{Space, column, container, mouse_area, row, stack, text},
};
use yapfast_core::{
    application::AppState,
    chat::{CustomStatus, Presence},
    voice,
};

use crate::{
    app::{App, Message},
    fonts::BOLD,
    looks::{Status, one_line},
    people::StatusInk,
    pictures::{Face, Icon},
    style::{fill, rounded},
    theme::rgb,
    widgets::{Pic, PlateRow},
};

/// The card's height and its inset from the window's edges.
pub const HEIGHT: f32 = 57.0;
pub const INSET: f32 = 8.0;
/// The avatar on the card.
const AVATAR: f32 = 40.0;
/// The least room the name and status get before the buttons' carets go.
const NAME_LEAST: f32 = 80.0;
/// A button of the card's, a device's caret, the gap between the parts
/// and between the devices, and the room after the last button.
const BUTTON: f32 = 32.0;
const CARET: f32 = 20.0;
const GAP: f32 = 5.0;
const CONTROLS_GAP: f32 = 5.0;
const RIGHT: f32 = 14.0;

/// The gaps between the card's buttons: mic, headphones, Reconnect when
/// offline, Settings.
fn controls_gap(offline: bool) -> f32 {
    CONTROLS_GAP * if offline { 3.0 } else { 2.0 }
}

/// What the card shows of the account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    pub name: String,
    pub username: String,
    pub avatar: Option<String>,
    pub presence: Option<Presence>,
    pub status: Status,
    /// In a call, and muted or deafened there; out of one, how calls are
    /// joined.
    pub in_call: bool,
    pub muted: bool,
    /// Discord won't let this account speak in the call's channel, so
    /// its mute shows on and does nothing.
    pub speaking_blocked: bool,
    pub deafened: bool,
    /// The call's voice is through, so its mute and deafen act; while it
    /// joins or leaves they wait.
    pub ready: bool,
    /// The microphone carries voice in the call.
    pub speaking: bool,
    /// Discord is linked, so the avatar and the name open the status's
    /// popover.
    pub linked: bool,
    /// The dot shown without a Discord presence: the preview's, or whether
    /// the account syncs.
    pub dot: Dot,
}

/// What the dot on an account with no Discord presence says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dot {
    #[default]
    Preview,
    Online,
    Offline,
}

impl Account {
    fn avatar_message(&self) -> Option<Message> {
        let url = self.avatar.as_ref().filter(|url| !url.is_empty())?;
        Some(Message::Image(crate::image_viewer::Event::OpenAvatar(
            self.name.clone(),
            url.clone(),
        )))
    }

    pub fn viewable_avatar<'a>(
        &self,
        face: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let face = face.into();
        match self.avatar_message() {
            Some(message) => mouse_area(face)
                .on_press(message)
                .interaction(iced::mouse::Interaction::Pointer)
                .into(),
            None => face,
        }
    }

    /// Shown muted: in a call, as it is; out of one, as calls are joined.
    fn shown_muted(&self, join: (bool, bool)) -> bool {
        if self.in_call {
            self.muted || self.speaking_blocked
        } else {
            !join.0 || join.1
        }
    }

    fn shown_deafened(&self, join: (bool, bool)) -> bool {
        if self.in_call { self.deafened } else { join.1 }
    }
}

/// What a custom status says, and its custom emoji's picture.
fn custom_words(status: &CustomStatus) -> (String, Option<String>) {
    let text = status.text.trim();
    match (&status.emoji, &status.emoji_id) {
        (_, Some(id)) => (one_line(text), yapfast_core::discord::emoji_picture(id)),
        (Some(emoji), None) if text.is_empty() => (emoji.clone(), None),
        (Some(emoji), None) => (one_line(&format!("{emoji} {text}")), None),
        (None, None) => (one_line(text), None),
    }
}

/// The card, from the core's state.
pub fn account(state: &AppState) -> Account {
    // The profile's name, else the account's id with a Matrix id's server
    // left off.
    let id = state.account.as_deref().unwrap_or("Preview");
    let name = state.account_name.as_deref().unwrap_or_else(|| {
        id.strip_prefix('@')
            .and_then(|rest| rest.split_once(':'))
            .map_or(id, |(local, _)| local)
    });
    let live = state.online && !state.preview;
    let custom = state
        .custom_status
        .as_ref()
        .filter(|_| live)
        .map(custom_words);
    // The game shown as playing: alone it names the game, before a custom
    // status it adds a bullet.
    let playing = state
        .discord_playing
        .as_ref()
        .filter(|_| live && state.discord_show_game);
    // What this account shares, as Discord's panel writes it: the first
    // activity's icon and words, or its icon, a bullet and the custom
    // status.
    let shared = (live && !state.discord_activities.is_empty()).then(|| {
        crate::looks::Status::activity(
            &state.discord_activities,
            custom.as_ref().map(|(words, _)| words.as_str()),
        )
    });
    let words = if state.preview {
        "Local only".to_owned()
    } else if let Some(shared) = shared.as_ref().filter(|shared| !shared.bullet) {
        shared.words.clone()
    } else if let Some((words, _)) = &custom {
        words.clone()
    } else if let Some(playing) = playing {
        playing.name.clone()
    } else if let Some(status) = &state.account_status {
        status.clone()
    } else if state.online {
        "Online".to_owned()
    } else {
        "Offline, sync paused".to_owned()
    };
    let presence = if cfg!(feature = "matrix") || state.preview {
        None
    } else if !state.discord_online {
        Some(Presence::Offline)
    } else {
        Some(match state.discord_presence.as_deref() {
            Some("idle") => Presence::Idle,
            Some("dnd") => Presence::DoNotDisturb,
            Some("invisible") => Presence::Offline,
            _ => Presence::Online,
        })
    };
    Account {
        name: name.to_owned(),
        username: state.account_username.clone().unwrap_or_default(),
        avatar: state.account_avatar.clone(),
        presence,
        status: match &shared {
            Some(shared) => Status {
                words,
                emoji: if shared.bullet {
                    custom.and_then(|(_, emoji)| emoji)
                } else {
                    None
                },
                icon: shared.icon,
                bullet: shared.bullet,
                more: shared.more,
            },
            None => Status {
                words,
                emoji: custom.and_then(|(_, emoji)| emoji),
                icon: u8::from(playing.is_some()),
                bullet: playing.is_some() && state.custom_status.is_some(),
                more: 0,
            },
        },
        in_call: state.voice.active(),
        muted: state.voice.muted,
        speaking_blocked: state.voice.speaking_blocked(),
        deafened: state.voice.deafened,
        ready: matches!(
            state.voice.phase,
            voice::Phase::Connected | voice::Phase::Reconnecting
        ),
        // As the account's own tile in the call rings.
        speaking: state.voice.active()
            && state
                .voice
                .participants
                .iter()
                .any(|person| person.local && crate::call::speaking(person)),
        linked: state.discord_linked || state.servers.iter().any(|server| server.discord),
        dot: if state.preview {
            Dot::Preview
        } else if state.online {
            Dot::Online
        } else {
            Dot::Offline
        },
    }
}

/// What's done on the card.
#[derive(Clone, Debug)]
pub enum Event {
    Point(bool),
    Mute,
    Deafen,
    /// Offline: connect again now, not when the backend next tries.
    Reconnect,
}

pub fn update(app: &mut App, event: Event) -> iced::Task<Message> {
    match event {
        Event::Point(pointed) => {
            app.account_pointed = pointed;
            return app.ask();
        }
        // In a call they toggle once its voice is through; out of one
        // they say how the next starts.
        Event::Mute | Event::Deafen if app.account.in_call && !app.account.ready => {
            return iced::Task::none();
        }
        Event::Mute if app.account.in_call => {
            app.client
                .dispatch(yapfast_core::application::Action::Voice(
                    voice::Command::Mute(!app.account.muted),
                ));
        }
        Event::Deafen if app.account.in_call => {
            app.client
                .dispatch(yapfast_core::application::Action::Voice(
                    voice::Command::Deafen(!app.account.deafened),
                ));
        }
        Event::Mute | Event::Deafen => {
            crate::call::toggle_on_join(app, matches!(event, Event::Deafen));
            return iced::Task::none();
        }
        Event::Reconnect if app.client.state().busy => return iced::Task::none(),
        Event::Reconnect => app
            .client
            .dispatch(yapfast_core::application::Action::RetrySync),
    }
    app.sync()
}

/// The card's row at `width`: the avatar, the name over its status line,
/// then the mic, the headphones and Settings. The name gets the room
/// first, as Discord's: where the buttons would leave it less than
/// [`NAME_LEAST`], the carets go (each device's menu stays on a right
/// click of its button).
fn card_row<'a>(ctx: crate::ctx::Ctx<'a>, width: f32) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let account = ctx.account;
    let pointed = ctx.account_pointed;
    let state = ctx.state;
    let decoration = state
        .cosmetics
        .decoration(state.account_decoration.as_deref());
    let face = ctx.face(
        Face::new(account.avatar.as_deref(), &account.name, AVATAR)
            .decoration(decoration, pointed)
            .dot(
                account
                    .presence
                    .map(|presence| (presence, rgb(theme.panel), Point::new(26.0, 26.0))),
            ),
    );
    let face = ring_and_dot(ctx, account, face);
    // A theme may leave the account's own avatar out.
    let hide_avatar =
        crate::theme_chrome::hides(ctx, yapfast_core::themes::chrome::Hide::AccountAvatar);
    let face: Element<'a, Message> = if hide_avatar {
        iced::widget::Space::new().width(0).into()
    } else {
        face
    };
    let face = crate::theme_effects::slot(
        face,
        ctx,
        yapfast_core::themes::package::Slot::OwnAvatar,
        Some(theme.panel),
    );
    let second: Element<'a, Message> = if pointed && !account.username.is_empty() {
        text(account.username.as_str())
            .size(theme.type_size("small", 13.0))
            .font(theme.font("small", crate::fonts::REGULAR))
            .color(theme.muted)
            .wrapping(text::Wrapping::None)
            .into()
    } else {
        ctx.status_line(&account.status, StatusInk::under_name(ctx.look.theme, 1.0))
    };
    let lit = theme.wash(0.08);
    let open = account
        .linked
        .then_some(Message::Status(crate::status::Event::Toggle));
    let names = mouse_area(
        container(
            column![
                // As Slint's dock: 15 px bold in the window's own face (a
                // theme's body), not the theme's names; cut with "…" where
                // the card is narrow, as Discord's.
                crate::elide::elide(account.name.as_str())
                    .size(15.0)
                    .font(if theme.packaged() {
                        theme.font("body", BOLD)
                    } else {
                        BOLD
                    })
                    .color(theme.text),
                second
            ]
            .width(Length::Fill),
        )
        .padding([0, 6])
        .height(Length::Fill)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .clip(true)
        .style(move |_| {
            if pointed {
                rounded(lit, 6)
            } else {
                Default::default()
            }
        }),
    )
    .on_enter(Message::Account(Event::Point(true)))
    .on_exit(Message::Account(Event::Point(false)));
    let names = match open.clone() {
        Some(open) => names
            .on_press(open)
            .interaction(iced::mouse::Interaction::Pointer),
        None => names,
    };
    // The whole name under the pointer, which a narrow card cuts short.
    let names: Element<'a, Message> = iced::widget::tooltip(
        names,
        crate::controls::tip(theme, account.name.as_str()),
        iced::widget::tooltip::Position::Top,
    )
    .gap(6)
    .into();
    // What the buttons take with their carets; narrower, the carets go.
    let offline = !ctx.state.preview && !ctx.state.online;
    let face_width = if hide_avatar { 14.0 } else { 50.0 };
    let buttons = if offline { 4.0 } else { 3.0 } * BUTTON + 2.0 * CARET;
    let carets =
        width - face_width - buttons - controls_gap(offline) - 2.0 * GAP - RIGHT >= NAME_LEAST;
    let join = (
        ctx.layout.unmute_on_join.unwrap_or(true),
        ctx.layout.deafen_on_join,
    );
    let (mic, mic_label) = if account.speaking_blocked {
        (Icon::MicOff, "Speaking is restricted in this channel")
    } else if account.shown_muted(join) {
        (
            Icon::MicOff,
            if account.in_call {
                "Unmute"
            } else {
                "Join calls unmuted"
            },
        )
    } else {
        (
            Icon::Mic,
            if account.in_call {
                "Mute"
            } else {
                "Join calls muted"
            },
        )
    };
    let (ear, ear_label) = if account.shown_deafened(join) {
        (
            Icon::HeadphoneOff,
            if account.in_call {
                "Undeafen"
            } else {
                "Join calls undeafened"
            },
        )
    } else {
        (
            Icon::Headphones,
            if account.in_call {
                "Deafen"
            } else {
                "Join calls deafened"
            },
        )
    };
    // Each device's toggle with the caret of its menu, at the toggle's
    // middle; the menu opens above it.
    let caret = |label, popup| {
        ctx.spot(
            ctx.look
                .icon_button(
                    Icon::ChevronDown,
                    label,
                    Message::Call(crate::call::Event::Open(popup)),
                )
                .size(20.0, 16),
        )
    };
    let alert = |on: bool| if on { theme.danger } else { theme.text };
    // A muted or deafened device keeps a dark ground as Discord's does:
    // measured over a nameplate, 20% of a near-black red, which on the
    // plain panel reads as the same step down, with the faint seam
    // Discord draws between the toggle and its caret.
    let dimmed =
        |on: bool, pair: iced::widget::Row<'a, Message>, seam: bool| -> Element<'a, Message> {
            if !on {
                return pair.into();
            }
            if !seam {
                let dark = iced::Color::from_rgba8(0x1e, 0, 0, 0.2);
                return container(pair)
                    .height(32)
                    .align_y(Alignment::Center)
                    .style(move |_| rounded(dark, 4))
                    .into();
            }
            let dark = iced::Color::from_rgba8(0x1e, 0, 0, 0.2);
            let seam = iced::Color::from_rgba8(0, 0, 0, 0.15);
            stack![
                container(pair)
                    .height(32)
                    .align_y(Alignment::Center)
                    .style(move |_| rounded(dark, 4)),
                row![
                    Space::new().width(32),
                    container(Space::new())
                        .width(1)
                        .height(32)
                        .style(move |_| fill(seam)),
                ],
            ]
            .into()
        };
    let toggles = !account.in_call || account.ready;
    let toggle = |event| toggles.then_some(Message::Account(event));
    // In a call, a gel theme's mute and deafen are gel buttons (the
    // as asked): the danger gel while on.
    let device = |icon, label: &'static str, on: bool, glyph, event| -> Element<'a, Message> {
        let message = if matches!(event, Event::Mute) && account.speaking_blocked {
            None
        } else {
            toggle(event)
        };
        let gel = if account.in_call {
            crate::theme_art::gel_call_button(
                ctx,
                icon,
                glyph - 2,
                label,
                if on {
                    crate::theme_art::GelTone::Danger
                } else {
                    crate::theme_art::GelTone::Plain
                },
                (30.0, 30.0),
                message.clone(),
            )
        } else {
            None
        };
        gel.unwrap_or_else(|| tinted_button(ctx, icon, label, alert(on), glyph, message))
    };
    let mut mic_pair = row![ctx.popup_on_right_click(
        device(mic, mic_label, account.shown_muted(join), 20, Event::Mute),
        crate::call::Popup::Input
    )]
    .align_y(Alignment::Center);
    let mut ear_pair = row![ctx.popup_on_right_click(
        device(
            ear,
            ear_label,
            account.shown_deafened(join),
            21,
            Event::Deafen
        ),
        crate::call::Popup::Output
    )]
    .align_y(Alignment::Center);
    if carets {
        mic_pair = mic_pair.push(caret("Input options", crate::call::Popup::Input));
        ear_pair = ear_pair.push(caret("Output options", crate::call::Popup::Output));
    }
    let controls = row![
        dimmed(account.shown_muted(join), mic_pair, carets),
        dimmed(account.shown_deafened(join), ear_pair, carets),
    ]
    .spacing(CONTROLS_GAP)
    .align_y(Alignment::Center);
    // Offline, Reconnect before Settings.
    let controls = if offline {
        controls.push(tinted_button(
            ctx,
            Icon::Refresh,
            "Reconnect",
            theme.secondary,
            20,
            (!state.busy).then_some(Message::Account(Event::Reconnect)),
        ))
    } else {
        controls
    };
    let controls = controls.push(tinted_button(
        ctx,
        Icon::Settings,
        "Settings",
        theme.text,
        24,
        Some(crate::app::settings(crate::settings::Event::Reopen)),
    ));
    let face: Element<'a, Message> = if hide_avatar {
        face
    } else {
        let view = account.avatar_message();
        let mut area = mouse_area(face);
        if let Some(open) = open.or_else(|| view.clone()) {
            area = area
                .on_press(open)
                .interaction(iced::mouse::Interaction::Pointer);
        }
        if let Some(view) = view {
            area = area.on_right_press(view);
        }
        area.into()
    };
    let card = row![
        container(face)
            .width(face_width)
            .padding(Padding {
                left: 8.0,
                ..Padding::ZERO
            })
            .align_y(Alignment::Center),
        container(names).padding([6, 0]).height(Length::Fill),
        controls,
    ]
    .spacing(GAP)
    .padding(Padding {
        right: RIGHT,
        ..Padding::ZERO
    })
    .height(HEIGHT)
    .align_y(Alignment::Center);
    card.into()
}

/// The card, inset from the rail's and the sidebar's edges.
pub fn view<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let pointed = ctx.account_pointed;
    let ground = theme.token_colour("account", theme.panel);
    let card = iced::widget::responsive(move |size| card_row(ctx, size.width)).height(HEIGHT);
    // The account's nameplate fills the card, brighter and playing
    // under the pointer.
    let card: Element<'a, Message> =
        match crate::members::account_plate(ctx, HEIGHT, pointed, pointed) {
            Some((plate, palette)) => PlateRow::new(card, Some(plate), palette, ground, 0.0, 1.0)
                .account()
                .into(),
            None => card.into(),
        };
    // A theme's glass account card floats as a pane of its own (see
    // `app::view`): the glass is its ground and edge, as in Slint, so the
    // card is bare and fills it.
    if ctx
        .themes
        .glass(
            &theme.id,
            yapfast_core::themes::package::art::ArtSurface::Account,
        )
        .is_some()
    {
        return card;
    }
    container(
        container(card)
            .clip(true)
            .style(move |_| rounded(ground, 8)),
    )
    .padding(Padding {
        left: INSET,
        right: INSET,
        bottom: INSET,
        top: 0.0,
    })
    .into()
}

/// The avatar in the green ring while the microphone carries voice, and,
/// with no Discord presence to show, a dot saying whether the account
/// syncs: the accent in the preview, green online, grey offline. The ring
/// goes under the avatar, so the presence dot and its cutout sit over it,
/// as in Discord.
fn ring_and_dot<'a>(
    ctx: crate::ctx::Ctx<'a>,
    account: &Account,
    face: Element<'a, Message>,
) -> Element<'a, Message> {
    use iced::widget::{Space, pin, stack};
    let theme = ctx.look.theme;
    let mut layers = stack![face];
    if account.speaking {
        let ring = theme.live;
        let side = AVATAR + 6.0;
        layers = layers.push_under(
            pin(container(Space::new())
                .width(side)
                .height(side)
                .style(move |_| iced::widget::container::Style {
                    border: iced::Border {
                        color: ring,
                        width: 2.0,
                        radius: (side / 2.0).into(),
                    },
                    ..Default::default()
                }))
            .x(-3.0)
            .y(-3.0),
        );
    }
    if account.presence.is_none() {
        let ink = match account.dot {
            Dot::Preview => theme.accent,
            Dot::Online => theme.live,
            Dot::Offline => theme.faint,
        };
        let ground = theme.token_colour("account", theme.panel);
        let dot = container(
            container(Space::new())
                .width(8)
                .height(8)
                .style(move |_| rounded(ink, 4)),
        )
        .width(14)
        .height(14)
        .center(14)
        .style(move |_| rounded(ground, 7));
        layers = layers.push(pin(dot).x(27.0).y(27.0));
    }
    layers.width(AVATAR).height(AVATAR).into()
}

/// An icon button of the card's, 32 px, its glyph in `ink`; greyed
/// without a message.
fn tinted_button<'a>(
    ctx: crate::ctx::Ctx<'a>,
    icon: Icon,
    label: &'static str,
    ink: iced::Color,
    glyph: u32,
    message: Option<Message>,
) -> Element<'a, Message> {
    let face = Pic::square(ctx.look.icon(icon, glyph, rgb(ink)), glyph as f32);
    ctx.look.face_button(face, 32.0, label, message).into()
}
