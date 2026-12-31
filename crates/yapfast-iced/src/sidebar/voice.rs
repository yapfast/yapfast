//! Who is in a voice channel, under its row and on its card.

use iced::{
    Alignment, Color, Element, Length, Padding,
    widget::{Space, column, container, mouse_area, row, text, tooltip},
};
use yapfast_core::chat::VoicePerson;

use crate::{
    app::Message,
    controls::{self},
    elide::elide,
    fonts::{BOLD, MEDIUM},
    pictures::Icon,
    popover::{Popover, Side, Width},
    style::{faded, rounded},
    widgets::{Drags, RightPress},
};

use super::{Event, PERSON, STREAM_PREVIEW, VOICE_CARD_GAP, VOICE_CARD_PEOPLE, VOICE_CARD_WIDTH};
use yapfast_core::i18n::{self, tr};

/// A person's name size in voice.
const NAME_SIZE: f32 = 15.0;
/// What stays of the name when what follows it takes the row, in its size:
/// a letter or two and the ellipsis, as in the member list.
const NAME_KEPT: f32 = 3.0;
/// The room between the name and its tag and badges.
const NAME_GAP: f32 = 4.0;

/// Asks for the picture of the stream of whoever is pointed at under a
/// voice channel, if they're streaming.
pub(crate) fn ask_stream_preview(app: &mut crate::app::App) {
    let Some((room, user)) = app
        .pointed
        .side
        .as_deref()
        .and_then(|id| id.strip_prefix("person:")?.rsplit_once(':'))
    else {
        return;
    };
    let core = &app.client.app;
    if core
        .voice_person(room, user)
        .is_some_and(|person| person.streaming && !person.elsewhere)
    {
        let (room, user) = (room.to_owned(), user.to_owned());
        app.client
            .dispatch(yapfast_core::application::Action::PreviewStream { room, user });
    }
}

impl<'a> super::View<'a> {
    /// Who is in a busy voice channel, beside its row: a line summing them
    /// up, then each person with their camera and LIVE, the first eight
    /// and how many more. This account on another client is dimmed, without
    /// its marks.
    pub(super) fn voice_channel_card(self, people: &'a [VoicePerson]) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let summary = yapfast_core::voice_roster::Roster::of(people).summary();
        let mut card = column![
            elide(summary)
                .size(theme.type_size("small", 12.0))
                .font(theme.font("small", BOLD))
                .color(theme.secondary)
        ]
        .spacing(4)
        .padding(Padding {
            top: 10.0,
            ..Padding::new(12.0)
        })
        .width(VOICE_CARD_WIDTH);
        for person in people.iter().take(VOICE_CARD_PEOPLE) {
            let opacity = if person.elsewhere { 0.5 } else { 1.0 };
            let mut line = row![
                self.cx
                    .avatar(person.avatar.as_deref(), &person.name, 20.0, 10.0, opacity),
                self.cx.cover(
                    crate::privacy::Detail::DisplayNames,
                    elide(
                        self.cx
                            .layout
                            .display_name(self.cx.state, &person.id, &person.name)
                    )
                    .size(theme.type_size("names", 14.0))
                    .font(theme.font("names", MEDIUM))
                    .color(faded(theme.text, opacity))
                ),
            ]
            .spacing(8)
            .height(26)
            .align_y(Alignment::Center);
            if !person.elsewhere {
                if person.video {
                    line = line.push(self.cx.look.glyph(Icon::Video, 16, theme.muted));
                }
                if person.streaming {
                    let activity_themed = self
                        .cx
                        .themes
                        .content(&theme.id, self.cx.layout.theme_content.contains(&theme.id))
                        .is_some_and(|c| {
                            c.activity == yapfast_core::themes::content::Follow::Theme
                        });
                    line = line.push(controls::live_pill_in(theme, activity_themed, None));
                }
            }
            card = card.push(line);
        }
        let more = people.len().saturating_sub(VOICE_CARD_PEOPLE);
        if more > 0 {
            card = card.push(
                text(i18n::fill(tr("and {} more"), &[&more]))
                    .size(theme.type_size("small", 12.0))
                    .font(theme.font("small", crate::fonts::REGULAR))
                    .color(theme.muted),
            );
        }
        let tip = controls::tip_wrap(theme, container(card).style(controls::tip_style(theme)));
        controls::themed_outline(
            tip,
            theme,
            "tooltip",
            theme.line,
            1.0,
            theme.surface_radius("tooltip", 6.0),
        )
    }

    /// The picture of someone's stream, beside their row, over how long
    /// they've been in voice.
    fn stream_card(self, room: &str, person: &'a VoicePerson) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let small = |words: String| {
            text(words)
                .size(theme.type_size("small", 12.0))
                .font(theme.font("small", MEDIUM))
                .color(theme.secondary)
        };
        let kept = self
            .cx
            .state
            .stream_preview
            .as_ref()
            .filter(|kept| kept.room == room && kept.user == person.id);
        let picture: Element<'a, Message> = match kept {
            Some(kept) if kept.picture.is_some() => self.cx.shot(
                crate::media::Shot::new(kept.picture.as_ref(), STREAM_PREVIEW)
                    .fit(crate::media::Fit::Contain)
                    .radius(4.0),
            ),
            kept => container(small(
                if kept.is_some_and(|kept| kept.answered) {
                    tr("No preview available")
                } else {
                    tr("Loading preview...")
                }
                .to_owned(),
            ))
            .center_x(STREAM_PREVIEW.width)
            .center_y(STREAM_PREVIEW.height)
            .into(),
        };
        let mut card = column![picture].spacing(6).padding(8);
        if let Some(game) = kept.and_then(|kept| kept.game.as_deref()) {
            card = card.push(
                container(
                    elide(i18n::fill(tr("Playing {}"), &[&game]))
                        .size(theme.type_size("names", 14.0))
                        .font(theme.font("names", MEDIUM))
                        .color(theme.text),
                )
                .max_width(STREAM_PREVIEW.width),
            );
        }
        if let Some(joined) = person.joined {
            let now = yapfast_core::clock::now_ms() / 1000;
            card = card.push(small(i18n::fill(
                tr("In voice for {}"),
                &[&yapfast_core::clock::lasted(joined, now)],
            )));
        }
        controls::tip_wrap(theme, container(card).style(controls::tip_style(theme)))
    }

    /// Someone in a voice channel, under its row: their avatar and name, and
    /// their camera, LIVE (which watches their stream), and mic and
    /// headphone marks. In the call this account is in, `live` says who
    /// speaks, ringed and bold, and who lost their connection, faint. A
    /// right click opens their voice menu.
    pub(super) fn voice_person(
        self,
        room: &'a str,
        person: &'a VoicePerson,
        live: Option<&yapfast_core::voice::Participant>,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let id = format!("person:{room}:{}", person.id);
        let pointed = self.cx.pointed.side.as_deref() == Some(id.as_str());
        let marks = Marks::of(person, live);
        let opacity = if marks.elsewhere && !pointed {
            0.5
        } else {
            1.0
        };
        let speaking = live.is_some_and(crate::call::speaking);
        let ink = if speaking {
            theme.text
        } else if live.is_some_and(|live| !live.connected) {
            theme.muted
        } else {
            theme.secondary
        };
        // Still while they speak too, as in Discord's client.
        let avatar = self
            .cx
            .avatar(person.avatar.as_deref(), &person.name, 22.0, 11.0, opacity);
        // The ring of someone speaking, round the avatar, outside it.
        let avatar: Element<'a, Message> = if speaking {
            let ring = theme.live;
            iced::widget::stack![
                avatar,
                crate::widgets::Overhang::new(
                    container(Space::new())
                        .width(28)
                        .height(28)
                        .style(move |_| {
                            iced::widget::container::Style {
                                border: iced::Border {
                                    color: ring,
                                    width: 2.0,
                                    radius: 14.0.into(),
                                },
                                ..Default::default()
                            }
                        }),
                    -3.0,
                    -3.0,
                ),
            ]
            .into()
        } else {
            avatar
        };
        // The name takes the room and gives way first, cut with "…" but
        // keeping its start; what follows it (the server tag's chip, a
        // plugin's badges) follows it and is cut at the line's end, so the
        // row's own marks after it keep their room. In its display name
        // style's font alone, in the row's own colour, as names in a server
        // show.
        let mut after = row![].spacing(NAME_GAP).align_y(Alignment::Center);
        if let Some(tag) = self.cx.state.cosmetics.tag(person.tag.as_ref()) {
            after = after.push(self.cx.tag_chip(
                &tag.text,
                tag.badge.as_deref(),
                crate::looks::Chip {
                    size: 12.0,
                    font: crate::fonts::SEMIBOLD,
                    height: 16.0,
                    pad: 4.0,
                    radius: 4.0,
                    fill: crate::style::CHIP,
                    ink: theme.text,
                },
                opacity,
            ));
        }
        // What plugins mark the person with: badges after the name, their
        // buttons under the pointer, and the tooltip.
        #[cfg(feature = "plugins")]
        let plugged = crate::plugin_slots::row_marks(self.cx, room, Some(&person.id));
        #[cfg(feature = "plugins")]
        for badge in plugged.badges {
            after = after.push(badge);
        }
        let name = crate::widgets::name_line(
            person_name(self.cx, person, speaking, faded(ink, opacity)),
            after,
        )
        .spacing(NAME_GAP)
        .keep(NAME_SIZE * NAME_KEPT)
        .whole();
        // What LIVE and the card of their stream do: watch it, but for this
        // account's own.
        let watch = (!live.is_some_and(|live| live.local)).then(|| {
            Message::Call(crate::call::Event::ShowPerson(
                room.to_owned(),
                person.id.clone(),
            ))
        });
        let mut face = row![avatar, container(name).width(Length::Fill)]
            .spacing(8)
            .align_y(Alignment::Center);
        #[cfg(feature = "plugins")]
        if pointed {
            for button in plugged.buttons {
                face = face.push(button);
            }
        }
        if !marks.elsewhere {
            if marks.video {
                face = face.push(self.cx.look.glyph(Icon::Video, 16, theme.muted));
            }
            if marks.streaming {
                let activity_themed = self
                    .cx
                    .themes
                    .content(&theme.id, self.cx.layout.theme_content.contains(&theme.id))
                    .is_some_and(|c| c.activity == yapfast_core::themes::content::Follow::Theme);
                face = face.push(controls::live_pill_in(
                    theme,
                    activity_themed,
                    watch.clone(),
                ));
            }
            if marks.speaking_blocked {
                face = face.push(
                    tooltip(
                        self.cx.look.glyph(Icon::MicOff, 16, theme.danger),
                        controls::tip(theme, tr("Speaking is restricted in this channel")),
                        tooltip::Position::Top,
                    )
                    .gap(4),
                );
            } else if marks.muted || marks.deafened {
                let ink = if marks.server_muted {
                    theme.danger
                } else {
                    theme.muted
                };
                face = face.push(self.cx.look.glyph(Icon::MicOff, 16, ink));
            }
            if marks.deafened {
                let ink = if marks.server_deafened {
                    theme.danger
                } else {
                    theme.muted
                };
                face = face.push(self.cx.look.glyph(Icon::HeadphoneOff, 16, ink));
            }
        }
        let ground = if pointed {
            theme.hover
        } else {
            Color::TRANSPARENT
        };
        let streaming = marks.streaming && !marks.elsewhere;
        let leave = Message::Side(Event::Point(id.clone(), false));
        let mut area = mouse_area(
            container(face)
                .padding(Padding {
                    left: 4.0,
                    right: 8.0,
                    ..Padding::ZERO
                })
                .height(PERSON)
                .width(Length::Fill)
                .align_y(Alignment::Center)
                .style(move |_| rounded(ground, 4)),
        )
        .on_enter(Message::Side(Event::Point(id, true)));
        let stream = (pointed && streaming).then(|| {
            let card = mouse_area(self.stream_card(room, person));
            match watch {
                Some(watch) => card
                    .on_press(watch)
                    .interaction(iced::mouse::Interaction::Pointer),
                None => card,
            }
            .into()
        });
        // While the card is open, its own leave check closes it, so the
        // pointer can go from the row onto it.
        if stream.is_none() {
            area = area.on_exit(leave.clone());
        }
        let (room, user) = (room.to_owned(), person.id.clone());
        let spot = self.cx.pressed;
        let menu = {
            let (room, user) = (room.clone(), user.clone());
            RightPress::new(area, move |_| {
                Message::Call(crate::call::Event::Person(
                    room.clone(),
                    user.clone(),
                    spot.get(),
                ))
            })
        };
        // A click opens their card; pressed and moved, they're dragged
        // toward another voice channel, where their menu's Move to offers
        // one.
        let click = if marks.streaming
            && !marks.elsewhere
            && !live.is_some_and(|p| p.local)
            && self.cx.state.discord_user.as_ref() != Some(&user)
        {
            crate::call::Event::ClickStreamer(room.clone(), user.clone())
        } else {
            crate::call::Event::Profile(user.clone())
        };
        let drags = Drags::new(menu).click(Message::Call(click)).drag(move |_| {
            Message::Arrange(crate::arrange::Event::Take(room.clone(), user.clone()))
        });
        if streaming {
            return Popover::new(drags, stream, Side::Beside)
                .width(Width::Own(STREAM_PREVIEW.width + 32.0))
                .gap(VOICE_CARD_GAP)
                .on_leave(leave)
                .into();
        }
        #[cfg(feature = "plugins")]
        if let Some(tip) = plugged.tip.filter(|_| !marks.elsewhere) {
            return tooltip(drags, controls::tip(theme, tip), tooltip::Position::Right)
                .gap(4)
                .into();
        }
        if !marks.elsewhere {
            // How long they've been in the channel, from when Yapfast saw
            // them join; made only under the pointer, so no clock ticks
            // for it.
            let since = person.joined.filter(|_| pointed);
            return match since {
                Some(joined) => {
                    let now = yapfast_core::clock::now_ms() / 1000;
                    let words = i18n::fill(
                        tr("In voice for {}"),
                        &[&yapfast_core::clock::lasted(joined, now)],
                    );
                    tooltip(drags, controls::tip(theme, words), tooltip::Position::Top)
                        .gap(4)
                        .into()
                }
                None => drags.into(),
            };
        }
        // This account, in the call from another client.
        tooltip(
            drags,
            controls::tip(theme, tr("Connected on another client")),
            tooltip::Position::Top,
        )
        .gap(4)
        .into()
    }
}

/// What a person's row in a voice channel marks them with. This account's
/// own row, in the call it is in, takes its marks from the call itself: its
/// mute, deafening, camera and stream are known here before Discord's
/// listing says so, if it does, and it is in the call on this client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Marks {
    pub video: bool,
    pub streaming: bool,
    pub muted: bool,
    pub deafened: bool,
    pub server_muted: bool,
    pub server_deafened: bool,
    pub speaking_blocked: bool,
    pub elsewhere: bool,
}

impl Marks {
    pub(crate) fn of(
        person: &VoicePerson,
        live: Option<&yapfast_core::voice::Participant>,
    ) -> Self {
        let listed = Self {
            video: person.video,
            streaming: person.streaming,
            muted: person.muted,
            deafened: person.deafened,
            server_muted: person.server_muted,
            server_deafened: person.server_deafened,
            speaking_blocked: person.speaking_blocked,
            elsewhere: person.elsewhere,
        };
        match live.filter(|live| live.local) {
            Some(own) => Self {
                video: listed.video || own.video.is_some(),
                streaming: listed.streaming || own.streaming,
                // Its own choice, which Discord's listing may not have caught up with.
                muted: own.muted,
                deafened: own.deafened,
                server_muted: listed.server_muted || own.server_muted,
                server_deafened: listed.server_deafened || own.server_deafened,
                speaking_blocked: listed.speaking_blocked || own.speaking_blocked,
                elsewhere: false,
            },
            None => listed,
        }
    }
}

/// A person's name in voice: in their display name style's font alone,
/// shortened to fit, bold while they speak; the usual font with name
/// styles off or none.
pub(crate) fn person_name<'a>(
    cx: crate::ctx::Ctx<'a>,
    person: &'a VoicePerson,
    speaking: bool,
    ink: Color,
) -> Element<'a, Message> {
    let own = cx
        .state
        .cosmetics
        .style(person.style.as_deref())
        .and_then(|style| crate::looks::name_look(Some(style), &person.name, true, true))
        .and_then(|look| look.font());
    let weight = if speaking { 700 } else { 500 };
    let font = match own {
        Some(own) => crate::fonts::style_font(Some(own), weight),
        None if speaking => BOLD,
        None => MEDIUM,
    };
    cx.cover(
        crate::privacy::Detail::DisplayNames,
        elide(crate::fonts::shown_name(
            cx.layout.display_name(cx.state, &person.id, &person.name),
            own,
        ))
        .size(NAME_SIZE)
        .font(font)
        .color(ink),
    )
}
