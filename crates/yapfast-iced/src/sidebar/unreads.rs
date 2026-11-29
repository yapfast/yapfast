//! Discord's "New Unreads" and "New Mentions" pills over a server's channel
//! list: while an unread channel is scrolled out of view, a pill at that
//! edge says so, and a click scrolls the nearest one into view.
//!
//! Discord's client has two ways of choosing them, which this follows:
//!
//! - In a Community server, at most one pill shows. Mentions beat unreads
//!   and below beats above: mentions below, then mentions above, then
//!   unreads below, then unreads above. A mentions pill counts them ("3 New
//!   Mentions"), the unreads pill has a chevron towards them, and either
//!   goes to the nearest such channel. Mentions in view put the mentions
//!   pills away, an unread channel in view the unreads pills.
//! - In any other server each edge has its own pill: "New Mentions" while a
//!   mentioned channel is past it, else "New Unreads"; an unread channel in
//!   view puts the unreads pills away, and the top one also gives way to the
//!   bottom one. Either goes to the channel furthest past it, its mention
//!   first.
//!
//! A muted channel is never unread here; a voice channel only by its
//! mentions.

use iced::{
    Alignment, Element, Length, Padding, Task,
    widget::{button, container, operation, row, scrollable::AbsoluteOffset, text},
};

use crate::{app::Message, fonts::SEMIBOLD, pictures::Icon, sync::Scroll};

use super::{Event, LIST, SideRow};

/// The pill: 24 px tall inside a 1 px border, 8 px from the list's edge, as
/// Discord's `.bar` and its container.
const PILL: f32 = 26.0;
const EDGE: f32 = 8.0;

/// What a pill says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    Unreads,
    /// Mentions past it, counted in a Community server.
    Mentions(Option<u64>),
}

/// A pill at an edge of the list, and the channel it goes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub says: Says,
    pub below: bool,
    pub target: String,
    /// How far from the edge the channel is put: Discord's 32 px, or 8 in a
    /// server that isn't Community when the edge has only one kind past it.
    pub padding: f32,
}

/// A channel's row in the list: where it is, and what it has.
#[derive(Clone, Debug)]
pub struct Spot<'a> {
    pub id: &'a str,
    pub top: f32,
    pub bottom: f32,
    pub unread: bool,
    pub mentions: u64,
}

/// The channel rows of `rows` with where each lies in the list.
pub fn spots<'a>(rows: &'a [SideRow], theme: &crate::theme::Theme, gap: f32) -> Vec<Spot<'a>> {
    let mut top = 0.0;
    let mut spots = Vec::new();
    for row in rows {
        let height = row.height(theme, gap);
        if let SideRow::Room(room) = row {
            spots.push(Spot {
                id: &room.id,
                top,
                bottom: top + height,
                unread: room.unread && !room.muted && !room.voice,
                mentions: room.mentions,
            });
        }
        top += height;
    }
    spots
}

/// The pills for the list scrolled to `viewport`: the top one and the
/// bottom one.
pub fn pills(spots: &[Spot<'_>], viewport: Scroll, community: bool) -> [Option<Pill>; 2] {
    if viewport.height <= 0.0 {
        return [None, None];
    }
    let (start, end) = (viewport.offset, viewport.offset + viewport.height);
    // Past the top is cut by it or above it, past the bottom likewise;
    // whole rows between are in view.
    let above = |spot: &Spot<'_>| spot.top < start;
    let below = |spot: &Spot<'_>| spot.bottom > end;
    let in_view = |spot: &&Spot<'_>| !above(spot) && !below(spot);
    let unread_seen = spots.iter().filter(in_view).any(|spot| spot.unread);
    if community {
        let mention_seen = spots.iter().filter(in_view).any(|spot| spot.mentions > 0);
        let past = |past: &[&Spot<'_>]| -> Option<Pill> {
            let mentions: u64 = past.iter().map(|spot| spot.mentions).sum();
            if !mention_seen && mentions > 0 {
                let target = past.iter().find(|spot| spot.mentions > 0)?;
                return Some(Pill {
                    says: Says::Mentions(Some(mentions)),
                    below: false,
                    target: target.id.to_owned(),
                    padding: 32.0,
                });
            }
            let target = past
                .iter()
                .find(|spot| spot.unread)
                .filter(|_| !unread_seen)?;
            Some(Pill {
                says: Says::Unreads,
                below: false,
                target: target.id.to_owned(),
                padding: 32.0,
            })
        };
        // Each side nearest first.
        let over: Vec<&Spot<'_>> = spots.iter().rev().filter(|spot| above(spot)).collect();
        let under: Vec<&Spot<'_>> = spots.iter().filter(|spot| below(spot)).collect();
        let top = past(&over);
        let bottom = past(&under).map(|pill| Pill {
            below: true,
            ..pill
        });
        let mentions = |pill: &Option<Pill>| {
            matches!(
                pill,
                Some(Pill {
                    says: Says::Mentions(_),
                    ..
                })
            )
        };
        let top_shows =
            top.is_some() && (bottom.is_none() || (!mentions(&bottom) && mentions(&top)));
        let bottom_shows = bottom.is_some() && (mentions(&bottom) || !top_shows);
        return [top.filter(|_| top_shows), bottom.filter(|_| bottom_shows)];
    }
    let (top_mention, top_unread) = walk(spots.iter(), above);
    let (bottom_mention, bottom_unread) = walk(spots.iter().rev(), below);
    let pill = |mention: Option<&str>, unread: Option<&str>, below: bool| {
        let target = mention.or(unread)?;
        Some(Pill {
            says: if mention.is_some() {
                Says::Mentions(None)
            } else {
                Says::Unreads
            },
            below,
            target: target.to_owned(),
            padding: if mention.is_some() && unread.is_some() {
                32.0
            } else {
                8.0
            },
        })
    };
    let top_hidden = top_mention.is_none()
        && (unread_seen || bottom_unread.is_some() || bottom_mention.is_some());
    let bottom_hidden = bottom_mention.is_none() && unread_seen;
    [
        pill(top_mention, top_unread, false).filter(|_| !top_hidden),
        pill(bottom_mention, bottom_unread, true).filter(|_| !bottom_hidden),
    ]
}

/// From an end of the list to the first row in view at that end: the first
/// mentioned channel, and the first unread.
fn walk<'a>(
    from: impl Iterator<Item = &'a Spot<'a>>,
    past: impl Fn(&Spot<'_>) -> bool,
) -> (Option<&'a str>, Option<&'a str>) {
    let (mut mention, mut unread) = (None, None);
    for spot in from.take_while(|spot| past(spot)) {
        if mention.is_none() && spot.mentions > 0 {
            mention = Some(spot.id);
        }
        if unread.is_none() && spot.unread {
            unread = Some(spot.id);
        }
    }
    (mention, unread)
}

/// Scrolls the list so the channel `id` is in view, `padding` from the
/// edge it was past.
pub fn reveal(spots: &[Spot<'_>], viewport: Scroll, id: &str, padding: f32) -> Task<Message> {
    let Some(spot) = spots.iter().find(|spot| spot.id == id) else {
        return Task::none();
    };
    let to = if spot.top < viewport.offset + padding {
        spot.top - padding
    } else if spot.bottom > viewport.offset + viewport.height - padding {
        spot.bottom + padding - viewport.height
    } else {
        return Task::none();
    };
    operation::scroll_to(
        LIST,
        AbsoluteOffset {
            x: None,
            y: Some(to.max(0.0)),
        },
    )
}

/// A pill, at its edge of a layer as large as the list. Bonfire draws it in
/// Discord's inks (measured: #2c2d32 in a #414248 border, its words
/// #b3b4b6), other themes in their raised ground; mentions on the theme's
/// red.
pub fn view<'a>(pill: &Pill, look: crate::look::Look<'a>) -> Element<'a, Message> {
    let theme = look.theme;
    let mentions = matches!(pill.says, Says::Mentions(_));
    let (ground, edge, words) = if mentions {
        (theme.danger, theme.danger, theme.on_danger)
    } else if theme.bonfire {
        (
            crate::style::hex(0x2c2d32),
            crate::style::hex(0x414248),
            crate::style::hex(0xb3b4b6),
        )
    } else {
        (theme.raised, theme.edge, theme.secondary)
    };
    let label = match pill.says {
        Says::Unreads => "New Unreads".to_owned(),
        Says::Mentions(None) => "New Mentions".to_owned(),
        Says::Mentions(Some(1)) => "1 New Mention".to_owned(),
        Says::Mentions(Some(count)) => format!("{count} New Mentions"),
    };
    let words_shown = text(label.to_uppercase())
        .size(12)
        .font(SEMIBOLD)
        .color(words)
        .wrapping(text::Wrapping::None);
    let face: Element<'a, Message> = if mentions {
        words_shown.into()
    } else {
        let chevron = if pill.below {
            Icon::ChevronDown
        } else {
            Icon::ChevronUp
        };
        row![look.glyph(chevron, 14, words), words_shown]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
    };
    let shadow = crate::style::pill_shadow();
    let face = container(face)
        .height(Length::Fill)
        .align_y(Alignment::Center);
    let face = button(face)
        .padding([0.0, 8.0])
        .height(PILL)
        .on_press(Message::Side(Event::JumpUnread { below: pill.below }))
        .style(move |_, _| button::Style {
            background: Some(ground.into()),
            border: iced::Border {
                color: edge,
                width: 1.0,
                radius: (PILL / 2.0).into(),
            },
            shadow,
            ..button::Style::default()
        });
    container(face)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(if pill.below {
            Padding::ZERO.bottom(EDGE)
        } else {
            Padding::ZERO.top(EDGE)
        })
        .align_x(Alignment::Center)
        .align_y(if pill.below {
            Alignment::End
        } else {
            Alignment::Start
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten rows of 34 px, from `marks` (unread, mentions) by index.
    fn list(marks: &[(usize, bool, u64)]) -> Vec<Spot<'static>> {
        const IDS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
        (0..10)
            .map(|index| {
                let (unread, mentions) = marks
                    .iter()
                    .find(|mark| mark.0 == index)
                    .map_or((false, 0), |mark| (mark.1, mark.2));
                Spot {
                    id: IDS[index],
                    top: index as f32 * 34.0,
                    bottom: (index + 1) as f32 * 34.0,
                    unread,
                    mentions,
                }
            })
            .collect()
    }

    /// Rows 3 to 5 in view (and 6 cut at the bottom).
    const VIEW: Scroll = Scroll {
        offset: 102.0,
        height: 110.0,
    };

    fn says(pill: &Option<Pill>) -> Option<(Says, &str)> {
        pill.as_ref().map(|pill| (pill.says, pill.target.as_str()))
    }

    #[test]
    fn nothing_past_either_edge_shows_no_pill() {
        let spots = list(&[(4, true, 2)]);
        assert_eq!(pills(&spots, VIEW, true), [None, None]);
        assert_eq!(pills(&spots, VIEW, false), [None, None]);
    }

    #[test]
    fn a_community_server_shows_one_pill_mentions_first_then_below() {
        let spots = list(&[(0, true, 0), (8, true, 0)]);
        let [top, bottom] = pills(&spots, VIEW, true);
        assert_eq!(top, None);
        assert_eq!(says(&bottom), Some((Says::Unreads, "8")));
        // A cut row counts as past its edge.
        let spots = list(&[(0, true, 0), (6, true, 0), (8, true, 0)]);
        assert_eq!(
            says(&pills(&spots, VIEW, true)[1]),
            Some((Says::Unreads, "6"))
        );
        let spots = list(&[(0, true, 1), (1, true, 2), (8, true, 0)]);
        let [top, bottom] = pills(&spots, VIEW, true);
        // Counted, and the nearest.
        assert_eq!(says(&top), Some((Says::Mentions(Some(3)), "1")));
        assert_eq!(bottom, None);
        let spots = list(&[(0, true, 1), (9, true, 4)]);
        let [top, bottom] = pills(&spots, VIEW, true);
        assert_eq!(top, None);
        assert_eq!(says(&bottom), Some((Says::Mentions(Some(4)), "9")));
    }

    #[test]
    fn in_a_community_server_what_is_in_view_puts_its_kind_away() {
        let spots = list(&[(4, true, 0), (8, true, 0), (0, false, 1)]);
        let [top, bottom] = pills(&spots, VIEW, true);
        assert_eq!(says(&top), Some((Says::Mentions(Some(1)), "0")));
        assert_eq!(bottom, None);
        let spots = list(&[(4, true, 1), (8, true, 1)]);
        assert_eq!(pills(&spots, VIEW, true), [None, None]);
    }

    #[test]
    fn any_other_server_has_a_pill_at_each_edge_furthest_first() {
        let spots = list(&[(0, true, 0), (1, true, 0), (7, true, 0), (9, true, 2)]);
        let [top, bottom] = pills(&spots, VIEW, false);
        // The top gives way to the bottom's unreads.
        assert_eq!(top, None);
        let bottom = bottom.expect("the bottom pill");
        assert_eq!(
            (bottom.says, bottom.target.as_str()),
            (Says::Mentions(None), "9")
        );
        assert_eq!(bottom.padding, 32.0);
        let spots = list(&[(0, false, 1), (1, true, 0), (9, true, 0)]);
        let [top, bottom] = pills(&spots, VIEW, false);
        assert_eq!(says(&top), Some((Says::Mentions(None), "0")));
        assert_eq!(says(&bottom), Some((Says::Unreads, "9")));
        assert_eq!(bottom.map(|pill| pill.padding), Some(8.0));
        // An unread channel in view puts away the unreads, not mentions.
        let spots = list(&[(0, false, 1), (4, true, 0), (9, true, 0)]);
        let [top, bottom] = pills(&spots, VIEW, false);
        assert_eq!(says(&top), Some((Says::Mentions(None), "0")));
        assert_eq!(bottom, None);
    }
}
