//! The call's dock above the account's card: what the connection is doing
//! and for how long, its channel's line (which opens the call), noise
//! suppression and leaving; who's in the call, with their marks, when
//! Settings turn the list on; while
//! sharing, that it's live; the soundboard, camera and share buttons; and
//! what went wrong, with a way to dismiss it.

use std::time::{Duration, Instant};

use iced::{
    Alignment, Color, Element, Length, Padding,
    widget::{button, column, container, mouse_area, row, text},
};
use yapfast_core::voice::{self, Phase};

use super::{Event, Popup, voice_ready};
use crate::{
    app::{App, Message},
    controls::{self, Kind, lights},
    elide::elide,
    fonts::{BOLD, MEDIUM},
    pictures::Icon,
    style::{faded, fill},
    widgets::{Pic, RightPress},
};
use yapfast_core::i18n::{self, tr};

/// The dock's left column, where its icons sit on the rail's axis.
const LEAD: f32 = 64.0;

/// The call's clock starts as it connects and stops as it ends, by
/// its room.
pub fn time_call(app: &mut App) {
    let voice = &app.client.state().voice;
    let timed = matches!(voice.phase, Phase::Connected | Phase::Reconnecting)
        .then(|| voice.room.clone())
        .flatten();
    let same = match (&app.call.since, &timed) {
        (Some((room, _)), Some(timed)) => room == timed,
        (None, None) => true,
        _ => false,
    };
    if !same {
        app.call.since = timed.map(|room| (room, Instant::now()));
    }
}

/// `0:42`, `12:05`, or `1:02:03`.
fn elapsed(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The dock, while there's a call or what went wrong with the last.
pub fn view<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let state = ctx.state;
    let voice = &state.voice;
    let active = voice.active();
    if !active && voice.error.is_none() {
        return None;
    }
    let theme = ctx.look.theme;
    let ready = voice_ready(voice);
    let tone = match voice.phase {
        Phase::Connected => theme.live,
        Phase::Disconnected => theme.danger,
        _ => theme.accent,
    };
    let status = match voice.phase {
        Phase::Disconnected => tr("Voice disconnected"),
        Phase::Joining => tr("Joining voice..."),
        Phase::Connected if state.preview => tr("Preview voice"),
        Phase::Connected => tr("Voice connected"),
        Phase::Reconnecting => tr("Reconnecting voice..."),
        Phase::Leaving => tr("Leaving voice..."),
    };
    let measured = active && voice.link.is_some() && ready;
    let lead: Pic = if measured {
        let quality = voice.link_quality;
        ctx.look.glyph(
            super::signal_icon(quality),
            24,
            super::signal_ink(theme, quality),
        )
    } else {
        ctx.look.glyph(Icon::Volume, 24, tone)
    };
    // In a narrow sidebar the status gives way to the clock, ending in an
    // ellipsis, rather than the clock being cut off the row's end.
    let mut head = row![elide(status).size(15).font(BOLD).color(tone)]
        .width(Length::Fill)
        .spacing(6)
        .align_y(Alignment::Center);
    // The clock moves by itself, each second: no message, no view.
    if let Some((_, since)) = &ctx.call.since {
        head = head.push(
            crate::widgets::live_text(Duration::from_secs(1), move || elapsed(since.elapsed()))
                .size(13)
                .color(theme.muted),
        );
    }
    // The status, as the signal, opens the connection's details.
    let mut words = column![crate::call::details::link_touch(ctx, head)];
    if active {
        words = words.push(detail_line(ctx));
    }
    let mut top = row![
        // The whole column is the signal's touch.
        crate::call::details::link_touch(
            ctx,
            container(lead)
                .width(LEAD)
                .padding(Padding {
                    left: 24.0,
                    ..Padding::ZERO
                })
                .align_y(Alignment::Center),
        ),
        container(words.width(Length::Fill))
            .width(Length::Fill)
            .clip(true),
    ]
    .align_y(Alignment::Center);
    let discord = voice.room.as_deref().is_some_and(|room| {
        yapfast_core::network::Network::of(room) == yapfast_core::network::Network::Discord
    });
    if active && discord {
        let on = ctx.layout.voice.noise_suppression != yapfast_core::noise::Suppressor::Off;
        // Off shows red, so it isn't forgotten.
        top = top.push(dock_icon(
            ctx,
            if on {
                Icon::NoiseBars
            } else {
                Icon::NoiseBarsOff
            },
            if on {
                tr("Turn off noise suppression")
            } else {
                tr("Turn on noise suppression")
            },
            if on { theme.secondary } else { theme.danger },
            false,
            Some(Message::Call(Event::Noise)),
        ));
    }
    // A gel theme's leave is the danger gel (as asked).
    let gel_leave = active
        .then(|| {
            crate::theme_art::gel_call_button(
                ctx,
                Icon::PhoneOff,
                18,
                tr("Leave voice"),
                crate::theme_art::GelTone::Danger,
                (32.0, 32.0),
                (voice.phase != Phase::Leaving).then_some(Message::Call(Event::Leave)),
            )
        })
        .flatten();
    if let Some(leave) = gel_leave {
        top = top.push(leave);
    } else if active {
        top = top.push(dock_icon(
            ctx,
            Icon::PhoneOff,
            tr("Leave voice"),
            theme.secondary,
            true,
            (voice.phase != Phase::Leaving).then_some(Message::Call(Event::Leave)),
        ));
    }
    let mut dock = column![].spacing(6).padding(Padding {
        top: 10.0,
        bottom: 8.0,
        right: 8.0,
        left: 0.0,
    });
    if active && let Some(sharing) = &voice.sharing {
        dock = dock.push(sharing_line(ctx, voice, sharing));
    }
    dock = dock.push(top);
    if active
        && ctx.layout.dock_people
        && let Some(people) = people(ctx, voice)
    {
        dock = dock.push(people);
    }
    let can_share = crate::call::stage::can_share(ctx);
    let sharing = voice.sharing.is_some();
    if active && (voice.can_film || can_share || sharing || voice.soundboard.is_some()) {
        let mut buttons = row![].spacing(8).padding(Padding {
            left: 8.0,
            ..Padding::ZERO
        });
        let when = |message: Message| ready.then_some(message);
        let face = |icon| ctx.look.glyph(icon, 20, theme.secondary);
        // A gel theme's are gel pills, lit while on.
        let gel = |icon, label: &'static str, on: bool, message: Option<Message>| {
            crate::theme_art::gel_call_button(
                ctx,
                icon,
                20,
                label,
                if on {
                    crate::theme_art::GelTone::Lit
                } else {
                    crate::theme_art::GelTone::Plain
                },
                (Length::Fill, 32.0),
                message,
            )
        };
        if voice.soundboard.is_some() {
            let message = when(Message::Call(Event::Open(Popup::Soundboard)));
            buttons = buttons.push(
                ctx.popup_on_right_click(
                    gel(
                        Icon::Soundboard,
                        tr("Open Soundboard"),
                        false,
                        message.clone(),
                    )
                    .unwrap_or_else(|| {
                        controls::dock_button(
                            face(Icon::Soundboard),
                            tr("Open Soundboard"),
                            false,
                            theme,
                            message,
                        )
                    }),
                    Popup::SoundboardVolume,
                ),
            );
        }
        if voice.can_film {
            let on = voice.camera_phase != voice::CameraPhase::Off;
            let label = if voice.camera_phase == voice::CameraPhase::Starting {
                tr("Starting camera...")
            } else if on {
                tr("Turn off camera")
            } else {
                tr("Turn on camera")
            };
            let icon = if on { Icon::Video } else { Icon::VideoOff };
            let message = when(Message::Call(Event::Camera));
            buttons = buttons.push(ctx.popup_on_right_click(
                gel(icon, label, on, message.clone()).unwrap_or_else(|| {
                    controls::dock_button(face(icon), label, on, theme, message)
                }),
                Popup::Camera,
            ));
        }
        if can_share || sharing {
            let (label, action) = if sharing {
                (tr("Stream Settings"), Event::StreamSettings)
            } else {
                (tr("Share your screen"), Event::Open(Popup::Share))
            };
            let message = ready.then_some(Message::Call(action));
            buttons = buttons.push(ctx.spot(
                gel(Icon::ScreenShare, label, sharing, message.clone()).unwrap_or_else(|| {
                    controls::dock_button(face(Icon::ScreenShare), label, sharing, theme, message)
                }),
            ));
        }
        // Streamer mode by hand, beside the share that may turn it on by
        // itself; lit while it's on, whatever turned it on.
        let private = ctx.privacy.on;
        let label = if private {
            "Turn off streamer mode"
        } else {
            "Turn on streamer mode"
        };
        let icon = if private { Icon::EyeOff } else { Icon::Eye };
        let message = Some(Message::Privacy(crate::privacy::Event::Toggle));
        buttons = buttons.push(
            gel(icon, label, private, message.clone()).unwrap_or_else(|| {
                controls::dock_button(face(icon), label, private, theme, message)
            }),
        );
        dock = dock.push(buttons);
    }
    // The buttons plugins add, on a line of their own under Yapfast's, about
    // the call's channel; each says whose it is (`voice.panel`).
    #[cfg(feature = "plugins")]
    if active
        && let Some(plugins) = crate::plugin_slots::dock_buttons(
            ctx,
            yapfast_core::plugins::slots::Slot::VoicePanel,
            voice.room.as_deref().unwrap_or_default(),
        )
    {
        dock = dock.push(container(plugins).padding(Padding {
            left: 8.0,
            ..Padding::ZERO
        }));
    }
    let indent = |child: Element<'static, Message>, left: f32| {
        container(child).padding(Padding {
            left,
            ..Padding::ZERO
        })
    };
    if let Some(error) = &voice.error {
        dock = dock.push(indent(
            text(error.clone()).size(14).color(theme.text).into(),
            LEAD,
        ));
    } else if let Some(warning) = &voice.warning {
        dock = dock.push(indent(
            text(warning.clone()).size(13).color(theme.accent).into(),
            LEAD,
        ));
    }
    if voice
        .sharing
        .as_ref()
        .is_some_and(|sharing| sharing.gpu_encoding_fallback)
    {
        dock = dock.push(indent(
            text(tr(
                "GPU encoding is unavailable for this stream. Using H.264 on the CPU.",
            ))
            .size(13)
            .color(theme.accent)
            .into(),
            LEAD,
        ));
    }
    if !active {
        let dismiss: Element<'a, Message> = controls::action(
            theme,
            tr("Dismiss"),
            Kind::Ghost,
            Some(Message::Call(Event::DismissError)),
        )
        .small()
        .into();
        dock = dock.push(container(dismiss).padding(Padding {
            left: 54.0,
            ..Padding::ZERO
        }));
    }
    let panel = theme.panel;
    Some(
        container(dock)
            .width(Length::Fill)
            .style(move |_| fill(panel))
            .into(),
    )
}

/// The call's channel and how it's secured; a click opens the call, as
/// Discord's link under "Voice Connected" does, underlined while the
/// pointer is on it.
fn detail_line<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let state = ctx.state;
    let voice = &state.voice;
    let detail = if state.preview {
        i18n::fill(tr("{} · Sample"), &[&voice.name])
    } else if voice.end_to_end {
        i18n::fill(tr("{} · End-to-end encrypted"), &[&voice.name])
    } else {
        i18n::fill(tr("{} · Secure connection"), &[&voice.name])
    };
    let (muted, lit) = (theme.muted, theme.text);
    let line = button(
        ctx.cover(
            crate::privacy::Detail::DisplayNames,
            text(detail)
                .size(13)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ),
    )
    .padding(0)
    .height(18)
    .on_press(Message::Call(Event::OpenCall))
    .style(move |_, status| iced::widget::button::Style {
        text_color: if lights(status) { lit } else { muted },
        ..Default::default()
    });
    let underline = ctx.call.detail_lit;
    let line: Element<'a, Message> = if underline {
        column![line, controls::bar(lit, Length::Fill, 1)]
            .width(Length::Shrink)
            .into()
    } else {
        line.into()
    };
    mouse_area(line)
        .on_enter(Message::Call(Event::DetailLit(true)))
        .on_exit(Message::Call(Event::DetailLit(false)))
        .into()
}

/// This account's screen in the dock: LIVE, or how it's starting, and
/// whom it streams to; and stopping it.
fn sharing_line<'a>(
    ctx: crate::ctx::Ctx<'a>,
    voice: &'a voice::State,
    sharing: &'a voice::Sharing,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let live = sharing.phase == voice::SharePhase::Live;
    let lead: Element<'a, Message> = if live {
        let activity_themed = ctx
            .themes
            .content(&theme.id, ctx.layout.theme_content.contains(&theme.id))
            .is_some_and(|c| c.activity == yapfast_core::themes::content::Follow::Theme);
        container(controls::live_pill_in(theme, activity_themed, None))
            .padding(Padding {
                left: 20.0,
                ..Padding::ZERO
            })
            .into()
    } else {
        container(ctx.look.glyph(Icon::ScreenShare, 20, theme.accent))
            .padding(Padding {
                left: 26.0,
                ..Padding::ZERO
            })
            .into()
    };
    let watchers = sharing.viewers.len();
    let words = if !live {
        super::stage::share_status(voice).to_owned()
    } else if watchers > 0 {
        i18n::fill(
            tr("Streaming to {0} · {1} watching"),
            &[&voice.name, &watchers],
        )
    } else {
        i18n::fill(tr("Streaming to {}"), &[&voice.name])
    };
    row![
        container(lead).width(LEAD).align_y(Alignment::Center),
        column![
            container(
                text(sharing.source_title.as_deref().unwrap_or(tr("Your screen")))
                    .size(14)
                    .font(BOLD)
                    .color(theme.text)
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true),
            ctx.cover(
                crate::privacy::Detail::DisplayNames,
                text(words)
                    .size(13)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None)
            ),
        ]
        .width(Length::Fill),
        dock_icon(
            ctx,
            Icon::ScreenShareOff,
            tr("Stop sharing"),
            theme.secondary,
            true,
            Some(Message::Call(Event::StopSharing)),
        ),
    ]
    .align_y(Alignment::Center)
    .into()
}

/// How many people the dock lists before "and N more".
pub(crate) const LISTED: usize = 8;

/// Who else is in the call, under the dock's status: the first eight and
/// how many more. The named list is Yapfast's own (Discord's panel has only
/// an opt-in row of faces); like that row it leaves this account out, and
/// alone in the call there's no list.
fn people<'a>(ctx: crate::ctx::Ctx<'a>, voice: &'a voice::State) -> Option<Element<'a, Message>> {
    let room = voice.room.as_deref()?;
    let others = || voice.participants.iter().filter(|person| !person.local);
    let count = others().count();
    if count == 0 {
        return None;
    }
    let mut list = column![].spacing(2);
    for person in others().take(LISTED) {
        list = list.push(person_row(ctx, room, person));
    }
    let more = count.saturating_sub(LISTED);
    if more > 0 {
        list = list.push(
            container(
                text(format!("and {more} more"))
                    .size(12)
                    .color(ctx.look.theme.muted),
            )
            .padding(Padding {
                left: 30.0,
                ..Padding::ZERO
            }),
        );
    }
    Some(
        container(list)
            .padding(Padding {
                left: 22.0,
                ..Padding::ZERO
            })
            .width(Length::Fill)
            .into(),
    )
}

/// Someone in the call: their picture, ringed while they speak, their
/// name, bold while they speak, and their mic and headphone marks, red
/// when a server set them; faint while their connection is gone. A click
/// opens their card, a right click their voice menu.
fn person_row<'a>(
    ctx: crate::ctx::Ctx<'a>,
    room: &str,
    person: &'a voice::Participant,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let speaking = super::speaking(person);
    let opacity = if person.connected { 1.0 } else { 0.5 };
    let ink = if speaking {
        theme.text
    } else {
        theme.secondary
    };
    let ring = if speaking {
        theme.live
    } else {
        Color::TRANSPARENT
    };
    let avatar = container(ctx.avatar_animated(
        person.avatar.as_deref(),
        &person.user,
        20.0,
        10.0,
        opacity,
        speaking,
    ))
    .padding(2)
    .style(move |_| iced::widget::container::Style {
        border: iced::Border {
            color: ring,
            width: 2.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    });
    let name = ctx.cover(
        crate::privacy::Detail::DisplayNames,
        elide(person.user.as_str())
            .size(14)
            .font(if speaking { BOLD } else { MEDIUM })
            .color(faded(ink, opacity)),
    );
    let mut line = row![avatar, container(name).width(Length::Fill)]
        .spacing(6)
        .height(28)
        .align_y(Alignment::Center);
    let mark = |icon, server: bool| {
        ctx.look
            .glyph(icon, 16, if server { theme.danger } else { theme.muted })
    };
    if person.speaking_blocked {
        line = line.push(mark(Icon::MicOff, true));
    } else if person.muted || person.deafened {
        line = line.push(mark(Icon::MicOff, person.server_muted));
    }
    if person.deafened {
        line = line.push(mark(Icon::HeadphoneOff, person.server_deafened));
    }
    let hover = theme.hover;
    let face = button(line)
        .padding(Padding {
            left: 2.0,
            right: 6.0,
            ..Padding::ZERO
        })
        .width(Length::Fill)
        .on_press(Message::Call(Event::Profile(person.person.clone())))
        .style(move |_, status| iced::widget::button::Style {
            background: lights(status).then(|| hover.into()),
            border: crate::style::round(4),
            ..Default::default()
        });
    let (room, user, spot) = (room.to_owned(), person.id.clone(), ctx.pressed);
    RightPress::new(face, move |_| {
        Message::Call(Event::Person(room.clone(), user.clone(), spot.get()))
    })
    .into()
}

/// One of the dock's 32 px icon buttons: `ink` at rest, the text's under
/// the pointer, or the danger colour on its faint wash for a `danger` one.
fn dock_icon<'a>(
    ctx: crate::ctx::Ctx<'a>,
    icon: Icon,
    label: &'static str,
    ink: Color,
    danger: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let enabled = message.is_some();
    let rest = if enabled { ink } else { theme.faint };
    let lit_ink = if danger { theme.danger } else { theme.text };
    let lit = if danger {
        faded(theme.danger, 0.16)
    } else {
        crate::theme::mix(theme.panel, theme.overlay, 0.9)
    };
    // The icon in both inks, the lit one shown under the pointer.
    let faces = iced::widget::stack![ctx.look.glyph(icon, 20, rest).boxed(32),];
    let lit_face = ctx.look.glyph(icon, 20, lit_ink).boxed(32);
    let face = crate::widgets::Hover::new(faces, lit_face);
    let face = button(face)
        .padding(0)
        .width(32)
        .height(32)
        .on_press_maybe(message)
        .style(move |_, status| iced::widget::button::Style {
            background: (enabled && lights(status)).then(|| lit.into()),
            border: crate::style::round(6),
            ..Default::default()
        });
    iced::widget::tooltip(
        face,
        controls::tip(theme, label),
        iced::widget::tooltip::Position::Top,
    )
    .gap(6)
    .into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_call_time_reads_as_a_clock() {
        use std::time::Duration;
        assert_eq!(super::elapsed(Duration::from_secs(42)), "0:42");
        assert_eq!(super::elapsed(Duration::from_secs(725)), "12:05");
        assert_eq!(super::elapsed(Duration::from_secs(3723)), "1:02:03");
    }
}
