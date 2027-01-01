//! The timeline's selection, as the app keeps it: by message rather than
//! by place, so it stays put as messages come and go, and what Ctrl+C
//! copies of it. The pieces that draw it and report presses and drags are
//! the kit's ([`crate::piece`]).

use yapfast_core::chat::ChatMessage;

use crate::piece::{Mark, Part, PartNo, Select, copied};
use crate::{
    markdown::FIRST_PART,
    message::EMBED_PARTS,
    timeline::{EmbedText, RowLook},
};

// ---------------------------------------------------------------------------
// The timeline's selection, as the app keeps it

/// A place in the timeline's text by message rather than by its place, so
/// it stays put as messages come and go around it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sel {
    /// In the thread beside the channel.
    aside: bool,
    item: String,
    part: PartNo,
    line: usize,
    index: usize,
}

/// A piece's report: a press starts a selection, a drag moves its end.
pub fn select(app: &mut crate::app::App, select: Select) {
    let (Select::Start(mark, _, item) | Select::To(mark, item)) = &select;
    // A selection stays in the timeline it started in.
    let aside = mark.row >= crate::timeline::ASIDE;
    if let (Select::To(..), Some((from, _))) = (&select, &app.timeline.selection)
        && from.aside != aside
    {
        return;
    }
    // By its item: the row may have moved since the view was built.
    if crate::timeline::row_of(app, item).is_none() {
        return;
    }
    let at = Sel {
        aside,
        item: item.to_string(),
        part: mark.part,
        line: mark.line,
        index: mark.index,
    };
    match select {
        Select::Start(_, end, _) => {
            let to = Sel {
                line: end.line,
                index: end.index,
                ..at.clone()
            };
            app.timeline.selection = Some((at, to));
            app.timeline.selecting = true;
        }
        Select::To(..) => {
            if app.timeline.selecting
                && let Some((_, to)) = &mut app.timeline.selection
            {
                *to = at;
            }
        }
    }
}

/// The button let go: a press that selected nothing selects nothing.
pub fn select_end(app: &mut crate::app::App) {
    app.timeline.selecting = false;
    if app
        .timeline
        .selection
        .as_ref()
        .is_some_and(|(from, to)| from == to)
    {
        app.timeline.selection = None;
    }
}

pub fn copied_selection(app: &crate::app::App) -> Option<String> {
    let show_embeds = app.layout.prefs.link_previews.unwrap_or(true)
        && !crate::privacy::shown(app).covers(crate::privacy::Detail::Messages);
    crate::timeline::lanes(app).copied(show_embeds)
}

impl crate::timeline::Lanes<'_> {
    /// The selection's two ends in timeline order, by the messages' places
    /// now.
    pub fn marks(self) -> Option<(Mark, Mark)> {
        let (a, b) = self.timeline.selection.as_ref()?;
        let place = |sel: &Sel| {
            let row = if sel.aside {
                crate::timeline::ASIDE
                    + self
                        .aside?
                        .messages
                        .iter()
                        .position(|message| message.item == sel.item)?
            } else {
                self.timeline
                    .messages
                    .iter()
                    .position(|message| message.item == sel.item)?
            };
            Some(Mark {
                row,
                part: sel.part,
                line: sel.line,
                index: sel.index,
            })
        };
        let (a, b) = (place(a)?, place(b)?);
        Some(if a <= b { (a, b) } else { (b, a) })
    }

    /// The part of the selection in a message's piece.
    pub fn selected(self, row: usize, part: PartNo) -> Part {
        self.marks()
            .map_or(Part::None, |(from, to)| Part::of(from, to, row, part))
    }

    /// The timeline's selection as text: each message's author and time on
    /// a line, then its text, as far as the selection reaches, and
    /// `[Picture]` on a line for each picture it runs through.
    fn copied(self, show_embeds: bool) -> Option<String> {
        let (from, to) = self.marks()?;
        let mut out = String::new();
        for row in from.row..=to.row {
            let (Some(message), Some(look)) = (self.row_message(row), self.row_look(row)) else {
                continue;
            };
            let line = copied_message(message, look, from, to, row, show_embeds);
            if !line.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&line);
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// What of one message the selection from `from` to `to` copies: its
/// author, time, text, attachments and visible embed text in timeline order.
fn copied_message(
    message: &ChatMessage,
    look: &RowLook,
    from: Mark,
    to: Mark,
    row: usize,
    show_embeds: bool,
) -> String {
    let mut line = String::new();
    for (part, text) in [(0, message.author.as_str()), (1, message.time.as_str())] {
        append_piece(&mut line, text, &[], Part::of(from, to, row, part), ' ');
    }
    let append_body = |line: &mut String, body: &crate::markdown::Body, first| {
        for (number, part) in (first..=PartNo::MAX).zip(&body.parts) {
            let shown = Part::of(from, to, row, number);
            if shown != Part::None {
                append_piece(
                    line,
                    &part.plain(),
                    &part.emoji_names().collect::<Vec<_>>(),
                    shown,
                    '\n',
                );
            }
        }
    };
    append_body(&mut line, &look.body, FIRST_PART);
    // Message pictures lie between the body and the first embed.
    let reaches_embeds = (to.row, to.part) >= (row, EMBED_PARTS);
    if reaches_embeds
        && (from.row, from.part) < (row, EMBED_PARTS)
        && !look.body.plugin_hidden
        && !look.body.media_hidden
    {
        let pictures = look.body.attachments(message).iter().filter(|attachment| {
            attachment.placement == yapfast_core::chat::Placement::Message
                && crate::media::pictured(attachment)
        });
        for _ in pictures {
            if !line.is_empty() {
                line.push('\n');
            }
            line.push_str("[Picture]");
        }
    }
    if reaches_embeds && show_embeds && !look.body.plugin_hidden {
        let mut next = EMBED_PARTS;
        for embed in look.body.embeds.iter().take(message.embeds.len()) {
            for body in std::iter::once(&embed.description)
                .chain(embed.fields.iter().flat_map(|(name, value)| [name, value]))
            {
                let first = EmbedText::number_body(&mut next, body);
                append_body(&mut line, body, first);
            }
        }
    }
    line
}

fn append_piece(out: &mut String, text: &str, names: &[&str], shown: Part, separator: char) {
    if shown == Part::None {
        return;
    }
    let piece = copied(text, shown);
    // A custom emoji copies as its name, those before the selection
    // counted out.
    let piece = if names.is_empty() {
        piece
    } else {
        let before = match shown {
            Part::Range(from, _) => {
                let start = text
                    .split('\n')
                    .take(from.0)
                    .map(|line| line.len() + 1)
                    .sum::<usize>()
                    + from.1;
                text.get(..start.min(text.len()))
                    .map_or(0, |head| head.matches(crate::markdown::EMOJI_MARK).count())
                    .min(names.len())
            }
            _ => 0,
        };
        let mut names = names[before..].iter();
        piece
            .chars()
            .map(|c| match c {
                crate::markdown::EMOJI_MARK => names
                    .next()
                    .map_or(c.to_string(), |name| (*name).to_owned()),
                c => c.to_string(),
            })
            .collect()
    };
    let piece = if piece.contains(['\u{2060}', '\u{00A0}']) {
        piece
            .chars()
            .filter_map(|c| match c {
                '\u{2060}' => None,
                '\u{00A0}' => Some(' '),
                c => Some(c),
            })
            .collect()
    } else {
        piece
    };
    if !piece.is_empty() {
        if !out.is_empty() {
            out.push(separator);
        }
        out.push_str(&piece);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use yapfast_core::chat::ChatMessage;

    use super::{EMBED_PARTS, Mark, PartNo, copied_message};
    use crate::timeline::{RowLook, body_of};

    #[test]
    fn a_message_of_hundreds_of_parts_copies_whole() {
        // Alternating quoted and plain lines, each a part of its own.
        let body: Vec<String> = (0..600)
            .map(|line| {
                if line % 2 == 0 {
                    format!("> quoted {line}")
                } else {
                    format!("plain {line}")
                }
            })
            .collect();
        let message = ChatMessage {
            author: "Sam".into(),
            body: body.join("\n"),
            formatted: true,
            ..Default::default()
        };
        let look = RowLook {
            item: Arc::from(""),
            first: true,
            day: None,
            unread_start: false,
            highlighted: false,
            last: true,
            group_end: true,
            group: Arc::from(""),
            body: Arc::new(body_of(
                &message,
                0,
                0,
                0,
                |_| false,
                |_| None,
                crate::timeline::undecorated,
                |_, _| None,
            )),
            date: None,
            time: Arc::default(),
            forward_time: None,
        };
        assert!(look.body.parts.len() > 300, "{}", look.body.parts.len());
        let start = Mark {
            row: 0,
            part: 0,
            line: 0,
            index: 0,
        };
        let end = Mark {
            row: 0,
            part: PartNo::MAX,
            line: usize::MAX,
            index: usize::MAX,
        };
        let copied = copied_message(&message, &look, start, end, 0, true);
        assert!(copied.contains("plain 599"), "{} bytes", copied.len());
    }

    #[test]
    fn embed_selection_copies_only_the_selected_markdown() {
        use yapfast_core::chat::{Embed, EmbedField};

        let message = ChatMessage {
            embeds: vec![
                Embed {
                    description: "Use this command".into(),
                    fields: vec![EmbedField {
                        name: "Command".into(),
                        value: "`/ping` now".into(),
                        inline: true,
                    }],
                    ..Embed::default()
                },
                Embed {
                    description: "Next card".into(),
                    ..Embed::default()
                },
            ],
            ..ChatMessage::default()
        };
        let look = RowLook {
            item: Arc::from(""),
            first: true,
            day: None,
            unread_start: false,
            highlighted: false,
            last: true,
            group_end: true,
            group: Arc::from(""),
            body: Arc::new(body_of(
                &message,
                0,
                0,
                0,
                |_| false,
                |_| None,
                crate::timeline::undecorated,
                |_, _| None,
            )),
            date: None,
            time: Arc::default(),
            forward_time: None,
        };
        let mark = |offset, index| Mark {
            row: 0,
            part: EMBED_PARTS + offset,
            line: 0,
            index,
        };
        assert_eq!(
            copied_message(&message, &look, mark(2, 0), mark(2, 5), 0, true),
            "/ping"
        );
        assert_eq!(
            copied_message(&message, &look, mark(1, 0), mark(3, 4), 0, true),
            "Command\n/ping now\nNext"
        );
        assert_eq!(
            copied_message(&message, &look, mark(2, 0), mark(2, 5), 0, false),
            ""
        );
    }

    #[test]
    fn a_selection_copies_the_pictures_it_runs_through() {
        let message = ChatMessage {
            author: "Sam".into(),
            time: "19:20".into(),
            body: "Look at this.".into(),
            embeds: vec![yapfast_core::chat::Embed {
                description: "A cat".into(),
                ..Default::default()
            }],
            attachments: vec![yapfast_core::chat::Attachment {
                name: "cat.png".into(),
                size: None,
                image: true,
                dimensions: Some((400, 300)),
                preview: None,
                preview_failed: false,
                placement: yapfast_core::chat::Placement::Message,
                from_embed: false,
                gif: None,
                spoiler: false,
                video: false,
                audio: false,
                url: None,
                description: None,
            }],
            ..Default::default()
        };
        let look = RowLook {
            item: Arc::from(""),
            first: true,
            day: None,
            unread_start: false,
            highlighted: false,
            last: true,
            group_end: true,
            group: Arc::from(""),
            body: Arc::new(body_of(
                &message,
                0,
                0,
                0,
                |_| false,
                |_| None,
                crate::timeline::undecorated,
                |_, _| None,
            )),
            date: None,
            time: Arc::default(),
            forward_time: None,
        };
        let mark = |row, part| Mark {
            row,
            part,
            line: if part == 0 { 0 } else { usize::MAX },
            index: if part == 0 { 0 } else { usize::MAX },
        };
        let embed = Mark {
            line: 0,
            index: 2,
            ..mark(0, EMBED_PARTS)
        };
        // Through the picture and into the embed.
        assert_eq!(
            copied_message(&message, &look, mark(0, 0), embed, 0, true),
            "Sam 19:20\nLook at this.\n[Picture]\nA "
        );
        // From the embed into the next message, starting below the picture.
        assert_eq!(
            copied_message(&message, &look, embed, mark(1, 0), 0, true),
            "cat"
        );
        // From its author into the next message: the picture and embed too.
        assert_eq!(
            copied_message(&message, &look, mark(0, 0), mark(1, 0), 0, true),
            "Sam 19:20\nLook at this.\n[Picture]\nA cat"
        );
        // To the end of its text and no further: the text alone.
        assert_eq!(
            copied_message(
                &message,
                &look,
                mark(0, 0),
                mark(0, super::FIRST_PART),
                0,
                true
            ),
            "Sam 19:20\nLook at this."
        );
    }
}
