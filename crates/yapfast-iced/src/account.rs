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
/// The card's parts across: the avatar's column (its inset included) and
/// that column when a theme leaves the avatar out, a button, a device's
/// caret, the gap between parts and the right edge's inset.
const FACE: f32 = 50.0;
const FACE_HIDDEN: f32 = 14.0;
/// The avatar's column under the narrowest margins: its inset and the avatar.
const FACE_TIGHT: f32 = 48.0;
const BUTTON: f32 = 32.0;
const CARET: f32 = 20.0;
const GAP: f32 = 5.0;
const EDGE: f32 = 14.0;
const EDGE_TIGHT: f32 = 4.0;
/// The least room the name column is worth while the avatar is on the card:
/// the 6 px of padding the column has at its left and at its right, and 36 px
/// of text, about four letters of the 15 px bold name (or three and its "...").
const NAME: f32 = 48.0;
/// What the name column keeps while there is no avatar: then it is the only
/// part of the card that opens the status popover. Its padding and a letter
/// with its cut mark ("W..."), as the card showed it before the avatar came first.
const NAME_LEAST: f32 = 30.0;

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

/// The card, inset from the rail's and the sidebar's edges: the avatar,
/// the name over its status line, then the mic, the headphones and
/// Settings. As Discord's, the buttons keep their carets at every width
/// and the name is cut with "…" to what they leave.
pub fn view<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let ground = theme.token_colour("account", theme.panel);
    // The card is laid out at the width it is given (`fit`), so Settings
    // stays on it at every width a theme or a drag leaves.
    let card: Element<'a, Message> =
        iced::widget::responsive(move |size| card(ctx, size.width)).into();
    let card: Element<'a, Message> = container(card).height(HEIGHT).into();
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

/// What the card keeps at one width. The name is cut to what the buttons
/// leave, but a narrow card (a theme's narrow sidebar, a dragged one: the
/// sidebar goes down to 180) gives up, in this order: the name column, when
/// it would show under three letters; the streamer pill; the carets (the
/// menus stay on the right click); the right margin; and, last of all, the
/// avatar. The mic, the headphones and Settings always stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fit {
    pill: bool,
    carets: bool,
    avatar: bool,
    /// Less margin at the right end, given up before the avatar.
    tight: bool,
    /// The name and status column, while it has room for a few letters, and
    /// always when the avatar is not on the card.
    name: bool,
}

impl Fit {
    const ALL: Fit = Fit {
        pill: true,
        carets: true,
        avatar: true,
        tight: false,
        name: true,
    };

    fn face(self) -> f32 {
        match (self.avatar, self.tight) {
            (true, false) => FACE,
            (true, true) => FACE_TIGHT,
            (false, false) => FACE_HIDDEN,
            (false, true) => EDGE_TIGHT,
        }
    }

    fn edge(self) -> f32 {
        if self.tight { EDGE_TIGHT } else { EDGE }
    }
}

/// The `Fit` for a card `width` across, with `pill` across when streamer
/// mode is on, and Reconnect among the buttons while offline.
fn fit(width: f32, avatar_hidden: bool, offline: bool, pill: Option<f32>) -> Fit {
    let needs = |fit: Fit| {
        let mut parts = vec![fit.face()];
        // With no avatar the name column has room kept, to open the popover by.
        parts.extend((!fit.avatar).then_some(NAME_LEAST));
        if let Some(pill) = pill.filter(|_| fit.pill) {
            parts.push(pill);
        }
        // Two devices (each a button and, kept, its caret), Reconnect when
        // offline, and Settings.
        let devices = if fit.carets { BUTTON + CARET } else { BUTTON };
        parts.extend([devices, devices]);
        parts.extend(offline.then_some(BUTTON));
        parts.push(BUTTON);
        parts.iter().sum::<f32>() + GAP * (parts.len() - 1) as f32 + fit.edge()
    };
    let avatar = !avatar_hidden;
    let full = Fit { avatar, ..Fit::ALL };
    let no_pill = Fit {
        pill: false,
        ..full
    };
    let bare = Fit {
        carets: false,
        ..no_pill
    };
    let tight = Fit {
        tight: true,
        ..bare
    };
    let faceless = Fit {
        avatar: false,
        ..tight
    };
    // The name is cut to what is left, and goes under `NAME`, before a step
    // is given up, as Discord's card keeps its carets; the avatar goes last.
    let tiers = [full, no_pill, bare, tight, faceless];
    let fit = tiers
        .into_iter()
        .find(|fit| needs(*fit) <= width)
        .unwrap_or(faceless);
    // The name, with what is left over: a column of one or two letters
    // says nothing, so it goes, before the avatar does. Without the avatar
    // (a theme's, or given up above) the name column is the only thing on
    // the card that opens the status popover, so it stays at any width, as
    // Discord's one button over the avatar and the name does.
    Fit {
        name: !fit.avatar || width - needs(fit) - GAP >= NAME,
        ..fit
    }
}

/// The card's row, in `width`.
fn card<'a>(ctx: crate::ctx::Ctx<'a>, width: f32) -> Element<'a, Message> {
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
    let state = ctx.state;
    let offline = !state.preview && !state.online;
    let fit = fit(
        width,
        hide_avatar,
        offline,
        ctx.privacy.on.then_some(crate::privacy_notice::PILL.0),
    );
    let hide_avatar = hide_avatar || !fit.avatar;
    let (face_width, edge) = (fit.face(), fit.edge());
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
        // The username is personal information to streamer mode, as
        // Discord's panel hides it; the name shown stays.
        ctx.cover(
            crate::privacy::Detail::Usernames,
            text(account.username.as_str())
                .size(theme.type_size("small", 13.0))
                .font(theme.font("small", crate::fonts::REGULAR))
                .color(theme.muted)
                .wrapping(text::Wrapping::None),
        )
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
                // the card is narrow, as Discord's. Streamer mode covers it
                // with the display names.
                ctx.cover_name(
                    account.name.as_str(),
                    Some(account.username.as_str()),
                    crate::elide::elide(account.name.as_str())
                        .size(15.0)
                        .font(if theme.packaged() {
                            theme.font("body", BOLD)
                        } else {
                            BOLD
                        })
                        .color(theme.text),
                ),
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
    // A plugin that replaces the account's name draws in its place; the
    // picture, the status menu and the call buttons stay Yapfast's.
    #[cfg(feature = "plugins")]
    let names = match crate::plugin_slots::replaced(
        ctx,
        yapfast_core::plugins::slots::Slot::AccountIdentity,
        state.account.as_deref().unwrap_or_default(),
        false,
    ) {
        Some(drawn) => mouse_area(
            container(drawn)
                .padding([0, 6])
                .height(Length::Fill)
                .width(Length::Fill)
                .align_y(Alignment::Center)
                .clip(true),
        ),
        None => names,
    };
    let names = match open.clone() {
        Some(open) => names
            .on_press(open)
            .interaction(iced::mouse::Interaction::Pointer),
        None => names,
    };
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
    let caret = |label, popup| -> Element<'a, Message> {
        ctx.spot(
            ctx.look
                .icon_button(
                    Icon::ChevronDown,
                    label,
                    Message::Call(crate::call::Event::Open(popup)),
                )
                .size(CARET, 16),
        )
        .into()
    };
    let alert = |on: bool| if on { theme.danger } else { theme.text };
    // A muted or deafened device keeps a dark ground as Discord's does:
    // measured over a nameplate, 20% of a near-black red, which on the
    // plain panel reads as the same step down, with the faint seam
    // Discord draws between the toggle and its caret.
    let dimmed = |on: bool, pair: iced::widget::Row<'a, Message>| -> Element<'a, Message> {
        let dark = iced::Color::from_rgba8(0x1e, 0, 0, if on { 0.2 } else { 0.0 });
        let seam = iced::Color::from_rgba8(0, 0, 0, if on && fit.carets { 0.15 } else { 0.0 });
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
        gel.unwrap_or_else(|| {
            let face = ctx.look.device_glyph(icon, glyph, alert(on), false);
            ctx.look.face_button(face, 32.0, label, message).into()
        })
    };
    let controls = row![
        dimmed(
            account.shown_muted(join),
            row![ctx.popup_on_right_click(
                device(mic, mic_label, account.shown_muted(join), 20, Event::Mute),
                crate::call::Popup::Input
            ),]
            .extend(
                fit.carets
                    .then(|| caret("Input options", crate::call::Popup::Input))
            )
            .align_y(Alignment::Center),
        ),
        dimmed(
            account.shown_deafened(join),
            row![ctx.popup_on_right_click(
                device(
                    ear,
                    ear_label,
                    account.shown_deafened(join),
                    21,
                    Event::Deafen
                ),
                crate::call::Popup::Output
            ),]
            .extend(
                fit.carets
                    .then(|| caret("Output options", crate::call::Popup::Output))
            )
            .align_y(Alignment::Center),
        ),
    ]
    .spacing(5)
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
    let ground = theme.token_colour("account", theme.panel);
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
    // Without the name column the avatar's takes the room, so the
    // buttons stay at the right end and no gap goes to an empty column.
    let card = row![
        container(face)
            .width(if fit.name {
                Length::Fixed(face_width)
            } else {
                Length::Fill
            })
            .padding(Padding {
                left: face_width.min(8.0),
                ..Padding::ZERO
            })
            .align_y(Alignment::Center)
    ];
    let card = if fit.name {
        card.push(container(names).padding([6, 0]).height(Length::Fill))
    } else {
        card
    };
    // Streamer mode's pill, while it's on (`privacy_notice`) and the card
    // has the room.
    let card = match crate::privacy_notice::pill(ctx).filter(|_| fit.pill) {
        Some(pill) => card.push(pill),
        None => card,
    }
    .push(controls)
    .spacing(5)
    .padding(Padding {
        right: edge,
        ..Padding::ZERO
    })
    .height(HEIGHT)
    .align_y(Alignment::Center);
    // The account's nameplate fills the card, brighter and playing
    // under the pointer.
    let card: Element<'a, Message> =
        match crate::members::account_plate(ctx, HEIGHT, pointed, pointed) {
            Some((plate, palette)) => PlateRow::new(card, Some(plate), palette, ground, 0.0, 1.0)
                .account()
                .into(),
            None => card.into(),
        };
    card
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
        layers = layers.push_under(crate::widgets::Overhang::new(
            container(Space::new())
                .width(side)
                .height(side)
                .style(move |_| iced::widget::container::Style {
                    border: iced::Border {
                        color: ring,
                        width: 2.0,
                        radius: (side / 2.0).into(),
                    },
                    ..Default::default()
                }),
            -3.0,
            -3.0,
        ));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The sidebar goes down to 180 px and the card is inset 8 px each side.
    const NARROWEST: f32 = 180.0 - INSET * 2.0;

    #[test]
    fn a_card_as_wide_as_the_stock_sidebar_keeps_everything() {
        // The pill takes the room the name would have: the name is gone, the
        // avatar and the carets stay.
        let pilled = fit(304.0 - INSET * 2.0, false, false, Some(26.0));
        assert!(pilled.pill && pilled.carets && pilled.avatar && !pilled.name);
        let plain = fit(304.0 - INSET * 2.0, false, false, None);
        assert!(plain.carets && plain.avatar && plain.name && !plain.tight);
    }

    #[test]
    fn the_narrowest_stock_card_keeps_its_carets() {
        // The stock rail (72 px) and the narrowest sidebar (180 px), the
        // card 8 px in at both ends: the name is cut to nothing, the
        // carets stay.
        let fit = fit(180.0 + 72.0 - INSET * 2.0, false, false, None);
        assert!(fit.carets && fit.avatar);
    }

    #[test]
    fn a_narrow_card_gives_up_its_extras_in_order() {
        let mut last = Fit {
            name: true,
            ..fit(1000.0, false, false, Some(26.0))
        };
        let mut seen = vec![last];
        let mut width = 1000.0;
        while width > 40.0 {
            width -= 1.0;
            // The name comes and goes with the room left over; the steps
            // are the rest.
            let now = Fit {
                name: true,
                ..fit(width, false, false, Some(26.0))
            };
            // Nothing given up comes back as the card narrows.
            assert!(!now.pill || last.pill);
            assert!(!now.carets || last.carets);
            assert!(!now.avatar || last.avatar);
            if now != last {
                seen.push(now);
                last = now;
            }
        }
        // The pill, the carets, the margin, then the avatar.
        assert_eq!(seen.len(), 5, "{seen:?}");
        assert!(!seen[1].pill && seen[1].carets);
        assert!(!seen[2].carets && seen[2].avatar && !seen[2].tight);
        assert!(seen[3].avatar && seen[3].tight);
        assert!(!seen[4].avatar);
    }

    #[test]
    fn a_name_of_under_three_letters_goes_before_the_avatar() {
        // At every width where the avatar is still on the card, the name
        // column either has room for a few letters or is gone.
        let mut width = 1000.0;
        while width > 40.0 {
            width -= 1.0;
            let now = fit(width, false, false, None);
            if now.avatar {
                let used = if now.carets { 52.0 } else { 32.0 };
                let row = now.face() + used * 2.0 + BUTTON + GAP * 3.0 + now.edge();
                assert!(!now.name || width - row - GAP >= NAME, "{width}: {now:?}");
            }
        }
        // The narrowest sidebar's card, with the stock rail beside it: no
        // name, the avatar.
        let narrow = fit(180.0 - INSET * 2.0, false, false, None);
        assert!(!narrow.name && narrow.avatar);
    }

    #[test]
    fn the_name_stays_wherever_the_avatar_is_not_on_the_card() {
        // Without the avatar the name column is what opens the status
        // popover: it stays at every width, a theme's hiding or the fit's.
        for hidden in [false, true] {
            for pill in [None, Some(26.0)] {
                let mut width = 1000.0;
                while width > 40.0 {
                    width -= 1.0;
                    let now = fit(width, hidden, false, pill);
                    assert!(now.avatar || now.name, "{width} {hidden} {pill:?}: {now:?}");
                    assert!(!hidden || !now.avatar, "{width}: {now:?}");
                }
            }
        }
    }

    #[test]
    fn the_buttons_fit_the_narrowest_sidebar() {
        for (offline, pill, hidden) in [
            (false, None, false),
            (true, None, false),
            (true, Some(26.0), false),
            (true, Some(26.0), true),
        ] {
            let fit = fit(NARROWEST, hidden, offline, pill);
            let devices = BUTTON * 3.0 + GAP * 2.0 + if offline { BUTTON + GAP } else { 0.0 };
            let row = fit.face() + GAP + devices + fit.edge();
            assert!(row <= NARROWEST, "offline {offline}: {row} > {NARROWEST}");
        }
    }

    #[test]
    fn a_theme_that_hides_the_avatar_stays_hidden() {
        assert!(!fit(1000.0, true, false, None).avatar);
    }
}
