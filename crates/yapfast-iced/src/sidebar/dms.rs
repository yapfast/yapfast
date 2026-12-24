//! A direct message's row: the person's face, styled name and tag, what
//! they're up to, and Wave on a new one.

use iced::{
    Alignment, Element, Length, Point,
    widget::{button, container, row, text},
};

use crate::{
    app::Message,
    controls::{self, ROW_COUNT, count_pill},
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    people::StatusInk,
    people::{NameInk, Person},
    pictures::{Face, GroupIcon, Icon},
    style::rounded,
};

use super::{CHAT_BUTTON, Event, ROW_RADIUS, Room};
use yapfast_core::i18n::tr;

impl<'a> super::View<'a> {
    /// A DM's row: the person's face with its decoration and presence, the
    /// name in its style with the server tag or OFFICIAL, what they're up
    /// to or the voice channel they're in, Wave for a DM nobody wrote in
    /// yet, the call, pin and mentions; the nameplate behind it while it's
    /// pointed at or selected, as Discord's client draws it only then.
    pub(super) fn dm_row(self, room: &'a Room) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let pointed = self.cx.pointed.side.as_deref() == Some(room.id.as_str());
        let (ink, opacity) = self.row_ink(room, pointed);
        let row_ground = if room.selected {
            theme.active
        } else if pointed {
            theme.hover
        } else {
            theme.sidebar
        };
        let face = Face::new(room.avatar.as_deref(), &room.name, 32.0)
            .key(Some(&room.id))
            .opacity(opacity)
            .decoration(room.decoration.as_deref(), pointed)
            .animate(pointed)
            .group(room.group_icon.as_ref().map(GroupIcon::as_face))
            .dot(room.presence.map(|presence| {
                (
                    presence,
                    crate::theme::rgb(row_ground),
                    Point::new(20.0, 20.0),
                )
            }))
            // Someone else typing here: Discord's dots where the dot goes,
            // a group DM's too, which has none.
            .typing(
                room.typing
                    .then(|| (crate::theme::rgb(row_ground), Point::new(20.0, 20.0))),
            );
        let display_name = room.person.as_deref().map_or(room.name.as_str(), |user| {
            self.cx.layout.display_name(self.cx.state, user, &room.name)
        });
        let marked = self.cx.themes.marked(
            &theme.id,
            yapfast_core::themes::chrome::Place::Channel,
            display_name,
        );
        let mut name = row![
            self.cx.person_name(
                marked,
                // As Slint's DM row: the window's face, not the theme's names.
                // The style's colours show while the row is pointed at or
                // selected; at rest its font alone, greyed with the row, as
                // Discord's.
                NameInk {
                    font_role: "small",
                    ..NameInk::new(15.0, 500, ink)
                }
                .style(room.style.as_ref())
                .key(&room.id)
                .plain(!pointed && !room.selected),
            )
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        if let Some((letters, badge)) = &room.tag {
            name = name.push(self.cx.tag_chip(
                letters,
                badge.as_deref(),
                crate::looks::Chip {
                    size: 12.0,
                    font: SEMIBOLD,
                    height: 16.0,
                    pad: 4.0,
                    radius: 4.0,
                    fill: crate::style::CHIP,
                    ink: theme.text,
                },
                opacity,
            ));
        }
        if room.official {
            name = name.push(self.official_tag());
        }
        // What plugins mark the row with (`ui.mark_row`): badges after the
        // name, as on a channel's row, then their buttons under the pointer
        // and the tooltip.
        #[cfg(feature = "plugins")]
        let marks = crate::plugin_slots::row_marks(self.cx, &room.id, None);
        #[cfg(feature = "plugins")]
        for badge in marks.badges {
            name = name.push(badge);
        }
        let mut person = Person::new(face, name);
        // Their voice channel in full when nothing else is said, else a
        // speaker before what is, as the friends list has it.
        let spot = room
            .voice_spot
            .as_ref()
            .map(|(id, channel, server)| (id.as_str(), channel.as_str(), server.as_str()));
        let mut line = row![].spacing(4).align_y(Alignment::Center);
        if let Some(spot) = spot {
            line = line.push(self.cx.voice_spot(spot, 12.0, !room.status.is_empty()));
        }
        if !room.status.is_empty() {
            line = line.push(self.cx.status_line(
                &room.status,
                StatusInk::under_name(self.cx.look.theme, opacity),
            ));
        } else if room.official && spot.is_none() {
            line = line.push(
                text(tr("Official Discord Message"))
                    .size(theme.type_size("small", 12.0))
                    .font(theme.font("small", crate::fonts::REGULAR))
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None),
            );
        }
        if spot.is_some() || !room.status.is_empty() || room.official {
            // What the row says under the name is a preview of the DM, or
            // the person's status: either switch covers it.
            person = person.sub(self.cx.cover_any(
                &[
                    crate::privacy::Detail::DmPreviews,
                    crate::privacy::Detail::Statuses,
                ],
                line,
            ));
        }
        let mut face = self.cx.person(person);
        #[cfg(feature = "plugins")]
        if pointed || room.selected {
            for button in marks.buttons {
                face = face.push(button);
            }
        }
        if let Some(user) = room
            .person
            .as_ref()
            .filter(|_| room.wave && (pointed || room.selected))
        {
            face = face.push(self.wave_button(user));
        }
        if let Some(label) = room.close.filter(|_| pointed || room.selected) {
            face = face.push(
                self.cx
                    .look
                    .icon_button(
                        Icon::X,
                        label,
                        Message::Side(Event::CloseDm(room.id.clone())),
                    )
                    .size(CHAT_BUTTON, 16),
            );
        }
        if room.call {
            face = face.push(self.cx.look.glyph(Icon::Phone, 16, theme.live));
        }
        if room.pinned {
            face = face.push(self.cx.look.glyph(Icon::Pin, 14, theme.faint));
        }
        if !room.badge.is_empty() {
            face = face.push(yapfast_iced_kit::widgets::motion::pop(
                count_pill(theme, &room.badge, ROW_COUNT, None),
                &room.badge,
                !self.cx.layout.reduced_motion(),
            ));
        }
        let select = Some(Message::Side(Event::Select(room.id.clone())));
        let height = room.row_height(theme);
        // Streamer mode covers the row's face, name and line; its ground
        // stays, and the nameplate behind (whose art may say who) goes.
        let covered = self.cx.privacy.covers(crate::privacy::Detail::Avatars)
            || self.cx.privacy.covers(crate::privacy::Detail::DisplayNames);
        let plate = room
            .nameplate
            .as_ref()
            .filter(|_| (pointed || room.selected) && !covered);
        let Some((url, palette)) = plate else {
            let row = self.row_face_listed(
                room.id.clone(),
                face.into(),
                height,
                room.selected,
                select,
                Some(room.id.clone()),
                false,
            );
            #[cfg(feature = "plugins")]
            return self.marked_tip(row, marks.tip);
            #[cfg(not(feature = "plugins"))]
            return row;
        };
        // The plate fills the row to its edges and corners, so the row's
        // inset is its face's own, and the plate lies behind all of it.
        let plate = crate::members::nameplate(
            self.cx,
            url,
            (height, ROW_RADIUS),
            pointed,
            room.selected,
            1.0,
        );
        let plated = crate::widgets::PlateRow::new(
            face.width(Length::Fill).padding([0, 8]).height(height),
            plate,
            crate::members::themed_nameplate_palette(self.cx, palette.map(crate::style::hex)),
            row_ground,
            crate::members::plate_end(pointed, room.selected),
            1.0,
        )
        .radius(ROW_RADIUS);
        let body = container(plated)
            .width(Length::Fill)
            .height(height)
            .clip(true)
            .style(move |_| rounded(row_ground, ROW_RADIUS));
        let row = self.row_presses(room.id.clone(), body.into(), select, Some(room.id.clone()));
        #[cfg(feature = "plugins")]
        return self.marked_tip(row, marks.tip);
        #[cfg(not(feature = "plugins"))]
        row
    }

    /// A row with the tooltip plugins marked it with, on the right as a
    /// channel row's is.
    #[cfg(feature = "plugins")]
    fn marked_tip(self, row: Element<'a, Message>, tip: Option<String>) -> Element<'a, Message> {
        let Some(tip) = tip else {
            return row;
        };
        iced::widget::tooltip(
            row,
            crate::controls::tip(self.cx.look.theme, tip),
            iced::widget::tooltip::Position::Right,
        )
        .gap(super::VOICE_CARD_GAP)
        .snap_within_viewport(true)
        .into()
    }

    /// Discord's OFFICIAL badge by its own account's name: blurple, a
    /// check and the word.
    pub(super) fn official_tag(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let accent = theme.accent;
        container(
            row![
                self.cx.look.glyph(Icon::Check, 12, theme.on_accent),
                text(tr("OFFICIAL"))
                    .size(10.0)
                    .font(BOLD)
                    .color(theme.on_accent),
            ]
            .spacing(2)
            .align_y(Alignment::Center),
        )
        .padding([0, 4])
        .height(16)
        .align_y(Alignment::Center)
        .style(move |_| rounded(accent, 4))
        .into()
    }

    /// Wave, which Discord offers in a DM nobody has written in yet: it
    /// sends a waving hand.
    pub(super) fn wave_button(self, user: &str) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let (rest, lit, on) = (theme.accent, theme.accent_hover, theme.on_accent);
        button(
            container(
                row![
                    self.cx.look.glyph(Icon::Hand, 14, on),
                    text(tr("Wave"))
                        .size(theme.type_size("body", 12.0))
                        .font(theme.font("body", MEDIUM))
                        .color(on),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([0, 8])
            .height(24)
            .align_y(Alignment::Center),
        )
        .padding(0)
        .on_press(Message::Side(Event::Wave(user.to_owned())))
        .style(controls::lit_style(Some(rest), lit, 4.0))
        .into()
    }
}
