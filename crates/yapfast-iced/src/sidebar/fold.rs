//! The channel list folded to a sliver beside the rail (`ui.fold_panes`),
//! as the owner's folding panels drew it: each row keeps its place and its
//! icon, an unread channel's bright with the unread notch at the sliver's
//! edge and its mentions counted on the icon's corner, a DM's picture at
//! 24 px, up to three faces of who's in a voice channel under its icon and
//! then "+N", the server's icon (or the logo, on the DM home) where the
//! header was; headings, the filter and thread lines go. It scrolls with the
//! list it stands for, so unrolling it moves nothing.

use iced::{
    Alignment, Element, Length, Point,
    widget::{Space, column, container, mouse_area, stack, text},
};

use crate::{
    app::{Message, key},
    controls::ROW_COUNT,
    fonts::BOLD,
    mention_badge,
    pane_fold::{Area, Event as Fold, Pane, PaneFold},
    pictures::{Face, Icon},
    style::{faded, rounded},
    widgets::{Pic, Rows},
};

use super::{END, Event, GAP, MARGIN, PERSON, Room, SideRow, View};

/// How large a DM's picture and a voice face are in the sliver.
const FACE: f32 = 24.0;
const VOICE_FACE: f32 = 16.0;
/// How many faces of a voice channel show before "+N".
const VOICE_FACES: usize = 3;

impl<'a> View<'a> {
    /// The sliver: the rows' icons at their places, the header's server
    /// icon, all `fold.width` wide; the pointer resting on it unrolls the
    /// list (`pane_fold`).
    pub(crate) fn sliver_view(self, fold: &'a PaneFold) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let gap = self
            .cx
            .themes
            .channel_rows(&theme.id)
            .and_then(|rows| rows.gap)
            .unwrap_or(GAP);
        let total: f32 = self
            .s
            .rows
            .iter()
            .map(|row| row.height(theme, gap))
            .sum::<f32>()
            + END
            - gap;
        let viewport = self.s.scroll.within(total);
        let mut rows = Rows::new(total);
        let mut top = 0.0;
        for row in &self.s.rows {
            let height = row.height(theme, gap);
            let at = top;
            top += height;
            if at + height < viewport.offset - MARGIN
                || at > viewport.offset + viewport.height + MARGIN
            {
                continue;
            }
            if let SideRow::Room(room) = row {
                rows.push(key(&row.key()), at, height, self.sliver_room(room, fold));
            }
        }
        let list = self
            .s
            .scroll_list("sidebar-sliver", rows)
            .height(Length::Fill)
            .style(crate::style::scrollbar(theme));
        let head = container(self.sliver_head(fold))
            .width(Length::Fill)
            .height(self.s.top_height())
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);
        let ground = theme.sidebar;
        let sliver = container(column![head, list])
            .width(fold.width)
            .height(Length::Fill)
            .clip(true)
            .style(move |_| crate::style::fill(ground));
        mouse_area(sliver)
            .on_enter(Message::Fold(Fold::Enter(Pane::Sidebar, Area::Sliver)))
            .on_exit(Message::Fold(Fold::Exit(Pane::Sidebar, Area::Sliver)))
            .into()
    }

    /// Where the header was: the open server's icon, or the logo on the DM
    /// home, when the plugin asked for it.
    fn sliver_head(self, fold: &PaneFold) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        if !fold.server_icon {
            return Space::new().into();
        }
        let side = (fold.width - 8.0).clamp(16.0, 32.0);
        let server = self
            .s
            .header
            .server
            .as_ref()
            .and_then(|id| self.cx.state.servers.iter().find(|server| server.id == *id));
        match server {
            Some(_) if self.cx.privacy.covers(crate::privacy::Detail::Servers) => {
                Space::new().into()
            }
            Some(server) => match server
                .icon
                .as_deref()
                .and_then(|url| self.cx.picture(url, side as u32, side as u32, true))
            {
                Some(picture) => Pic::square(picture, side)
                    .radius_each([theme.radius(side / 3.0); 4])
                    .into(),
                None => {
                    let raised = theme.raised;
                    let radius = theme.radius(side / 3.0);
                    container(
                        text(crate::rail::server_initials(&server.name))
                            .size(side * 0.4)
                            .font(BOLD)
                            .color(theme.text),
                    )
                    .center(side)
                    .style(move |_| rounded(raised, radius))
                    .into()
                }
            },
            None => self
                .cx
                .look
                .glyph(Icon::Logo, side as u32, theme.text)
                .into(),
        }
    }

    /// A room's row in the sliver: its icon (bright while unread, with the
    /// notch at the edge and its mentions on the icon's corner), a DM's
    /// picture, and a voice channel's faces under its icon.
    fn sliver_room(self, room: &'a Room, fold: &PaneFold) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let height = room.row_height(theme);
        let lit = room.selected || (fold.unread && room.unread && !room.muted);
        let ink = if lit { theme.text } else { theme.muted };
        let icon: Element<'a, Message> = if room.direct {
            self.cx.face(
                Face::new(room.avatar.as_deref(), &room.name, FACE)
                    .key(Some(&room.id))
                    .opacity(if lit { 1.0 } else { 0.7 })
                    .group(
                        room.group_icon
                            .as_ref()
                            .map(crate::pictures::GroupIcon::as_face),
                    )
                    .dot(room.presence.map(|presence| {
                        (
                            presence,
                            crate::theme::rgb(theme.sidebar),
                            Point::new(FACE * 0.62, FACE * 0.62),
                        )
                    })),
            )
        } else {
            self.cx.look.glyph(room.icon, 20, ink).into()
        };
        // The mentions on the icon's corner.
        let mut face = stack![container(icon).center(FACE + 8.0)];
        if fold.unread && !room.badge.is_empty() {
            face = face.push(
                container(mention_badge::pill(
                    &self.cx,
                    &room.badge,
                    room.badge_kind,
                    ROW_COUNT,
                    None,
                ))
                .width(FACE + 8.0)
                .height(FACE + 8.0)
                .align_x(Alignment::End)
                .align_y(Alignment::Start),
            );
        }
        let ground = if room.selected {
            theme.active
        } else {
            iced::Color::TRANSPARENT
        };
        let radius = theme.row_radius(6.0);
        let tile = container(face)
            .width(Length::Fill)
            .height(height)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| rounded(ground, radius));
        // The unread notch at the sliver's edge, as the rail's.
        let notch = (fold.unread && room.unread && !room.selected && !room.muted).then(|| {
            let ink = theme.text;
            container(
                container(Space::new())
                    .width(4)
                    .height(8)
                    .style(move |_| rounded(ink, 2.0)),
            )
            .height(height)
            .align_y(Alignment::Center)
        });
        let mut shown = stack![tile];
        if let Some(notch) = notch {
            shown = shown.push(notch);
        }
        let mut body = column![shown];
        if fold.voice && !room.people.is_empty() {
            body = body.push(self.sliver_voice(room));
        }
        mouse_area(body)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::Side(Event::Select(room.id.clone())))
            .into()
    }

    /// Who's in a voice channel, under its icon: up to three faces, then
    /// "+N", with a red dot on anyone sharing their screen (and beside "+N"
    /// when someone further down is).
    fn sliver_voice(self, room: &'a Room) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let live = theme.danger;
        let mut faces = column![]
            .spacing(PERSON - VOICE_FACE - 4.0)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .padding(iced::Padding::ZERO.top(GAP));
        for person in room.people.iter().take(VOICE_FACES) {
            let face = self.cx.face(Face::new(
                person.avatar.as_deref(),
                &person.name,
                VOICE_FACE,
            ));
            let face: Element<'a, Message> = if person.streaming {
                stack![
                    face,
                    container(
                        container(Space::new())
                            .width(6)
                            .height(6)
                            .style(move |_| rounded(live, 3.0)),
                    )
                    .width(VOICE_FACE)
                    .height(VOICE_FACE)
                    .align_x(Alignment::End)
                    .align_y(Alignment::End),
                ]
                .into()
            } else {
                face
            };
            faces = faces.push(face);
        }
        let more = room.people.len().saturating_sub(VOICE_FACES);
        if more > 0 {
            let streaming = room
                .people
                .iter()
                .skip(VOICE_FACES)
                .any(|person| person.streaming);
            let mut line = iced::widget::row![
                text(format!("+{more}"))
                    .size(11)
                    .font(BOLD)
                    .color(faded(theme.muted, 1.0))
            ]
            .spacing(2)
            .align_y(Alignment::Center);
            if streaming {
                line = line.push(
                    container(Space::new())
                        .width(6)
                        .height(6)
                        .style(move |_| rounded(live, 3.0)),
                );
            }
            faces = faces.push(line);
        }
        faces.into()
    }
}
