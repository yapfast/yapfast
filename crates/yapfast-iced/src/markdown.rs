//! Message Markdown as Discord's client lays it out, for the timeline and
//! the header's topic: the core's blocks (headings, subtext, quotes, fenced
//! code) apart, and in each the inline styles as runs: bold, italic,
//! underline, strikethrough, inline code, links, mentions in their colour,
//! and spoilers covered until clicked.
//!
//! Discord's rules, not CommonMark's, where they differ: every line break
//! and blank line shows, and what CommonMark would make a heading, a rule
//! or indented code beyond Discord's shows as typed. `__text__` is
//! underlined, as Discord's `u` rule has it, where CommonMark makes it bold.
//! Custom emoji ([`with_emoji`]) take the room of their picture in the
//! text, which is drawn there.

use std::{borrow::Cow, ops::Range};

use iced::{
    Color, Element, Font, Length, Padding,
    border::Radius,
    font::Style as FontStyle,
    widget::{Space, column, container, span, stack, text::Span},
};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use yapfast_core::{
    blocks::{self, Block, Kind},
    chat::{ChatMessage, Notice, NoticeKind},
    i18n::{self, tr},
    links,
    mention::{self, Mentioned},
    spoiler,
};

use crate::{
    app::Message,
    fonts::{BOLD, REGULAR},
    piece::Piece,
};
/// A code block's coloured span, which iced's own [`Span`] is not.
#[cfg(feature = "plugins")]
use yapfast_plugin_api::code::Span as CodeSpan;

/// A run of text in one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    /// Where a click goes: a web address, a mention's target, a spoiler.
    pub link: Option<String>,
    /// A mention's colour, `0xrrggbb`.
    pub color: Option<u32>,
    /// A plugin's ground behind the words, `0xrrggbb`.
    pub ground: Option<u32>,
    /// A spoiler not yet revealed: covered, its link reveals it.
    pub hidden: bool,
    /// A custom emoji: the address of its picture, and its `:name:`. Its
    /// text is [`EMOJI_MARK`], which keeps its picture's room.
    pub emoji: Option<(String, String)>,
    /// A word a search found, which its result highlights.
    pub highlight: bool,
    /// What a plugin made of this part of a code block, which the theme
    /// colours: only a fenced block's runs carry one.
    #[cfg(feature = "plugins")]
    pub tone: Option<yapfast_plugin_api::code::Tone>,
    /// How a plugin's mark moves the words, drawn a frame at a time.
    pub motion: Option<Motion>,
    /// A line a plugin shows while the pointer is over the run.
    pub tip: Option<String>,
    /// A picture of a plugin's drawn in a circle.
    pub round: bool,
    /// A picture of a plugin's set in a mention's pill: which side of the
    /// pill it is ([`Tuck`]), and so which corners the pill rounds.
    pub tuck: Tuck,
    /// Tint and initial shown until a mention's picture arrives.
    pub holder: Option<(u32, char)>,
}

/// A mention's pill drawn in two runs, its picture and its words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tuck {
    #[default]
    Alone,
    /// The run is the pill's first: its left end.
    First,
    /// The run is the pill's last: its right end.
    Last,
    /// The run has a picture at each end of the pill.
    Between,
}

pub use crate::piece::Motion;

/// Whether a coloured link is a mention drawn on a pill: a person's, a
/// role's or everyone's.
fn pilled(link: &str) -> bool {
    link.starts_with("yapfast:user/")
        || link.starts_with("yapfast:role/")
        || link == "yapfast:everyone"
}

/// Whether a run's link is a web address, as typed or behind masked words.
fn web_link(link: &str) -> bool {
    let address = link.strip_prefix(links::LEAVE).unwrap_or(link);
    address.starts_with("https://") || address.starts_with("http://")
}

/// What a search's found words are marked with in its results. The
/// client's colour is in a stylesheet Yapfast hasn't read, so this is a
/// warm marker of its own.
pub const SEARCH_HIGHLIGHT: Color = Color::from_rgba(0.98, 0.66, 0.1, 0.32);

/// Marks the words `words` found in `body`, as a search's results do:
/// everywhere but in code blocks, custom emoji and covered spoilers.
pub fn highlight(body: &mut Body, words: &yapfast_core::search_words::Words) {
    if words.is_empty() {
        return;
    }
    for part in &mut body.parts {
        if part.shape == Shape::Code {
            continue;
        }
        let mut runs = Vec::with_capacity(part.runs.len());
        for run in std::mem::take(&mut part.runs) {
            let marks = if run.emoji.is_some() || run.hidden {
                Vec::new()
            } else {
                words.marks(&run.text)
            };
            if marks.is_empty() {
                runs.push(run);
                continue;
            }
            let mut at = 0;
            for mark in marks {
                if mark.start > at {
                    runs.push(Run {
                        text: run.text[at..mark.start].to_owned(),
                        ..run.clone()
                    });
                }
                runs.push(Run {
                    text: run.text[mark.clone()].to_owned(),
                    highlight: true,
                    ..run.clone()
                });
                at = mark.end;
            }
            if at < run.text.len() {
                runs.push(Run {
                    text: run.text[at..].to_owned(),
                    ..run
                });
            }
        }
        part.runs = runs;
    }
}

/// A plugin's style over words a message already says, as the timeline lays it
/// out (`docs/plugins/interface.md`, the render hook). It names words and never
/// offsets, so it styles what the text says however its markdown laid out.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mark {
    pub text: String,
    pub look: MarkLook,
    /// Where a link mark goes.
    pub url: Option<String>,
    /// A line on hover.
    pub tip: Option<String>,
    /// The words' colour and a ground behind them, `0xRRGGBB`.
    pub colour: Option<u32>,
    pub ground: Option<u32>,
}

/// Everything plugins lay over a message's text: styles over its words,
/// pictures set beside words or mentions, lines over its links on hover, and
/// emoji hidden or swapped. A build without plugins lays nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Decor {
    pub marks: Vec<Mark>,
    pub pictures: Vec<Picture>,
    pub tips: Vec<Tip>,
    pub swaps: Vec<Swap>,
    /// Words of the text plugins show as other words (`replace`), made in
    /// the message's text before it is laid out, so a replacement may be
    /// markdown of its own.
    #[cfg(feature = "plugins")]
    pub replace: Vec<yapfast_plugin_api::message::TextReplace>,
    /// A plugin hides the whole row (`hide`): the timeline keeps its place
    /// and draws nothing of it. Not part of [`Decor::is_empty`], which is
    /// about what's laid over the words.
    pub hide: bool,
    /// A plugin hides the row's pictures and files (`hide_media`).
    pub hide_media: bool,
    /// The hidden row leaves a muted "blocked message" line (`collapse`).
    pub collapse: bool,
    /// A plugin hides the row's embeds (`hide_embeds`).
    pub hide_embeds: bool,
    /// Links whose previews plugins hide (`hide_links`): a card with that
    /// address, or a picture linked from it.
    pub hide_links: Vec<String>,
    /// Links whose pictures plugins show as the row's stickers
    /// (`sticker_links`).
    pub sticker_links: Vec<String>,
}

impl Decor {
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
            && self.pictures.is_empty()
            && self.tips.is_empty()
            && self.swaps.is_empty()
            && !self.has_replacements()
    }

    fn has_replacements(&self) -> bool {
        #[cfg(feature = "plugins")]
        return !self.replace.is_empty();
        #[cfg(not(feature = "plugins"))]
        false
    }

    /// The message's text as plugins show it: `text` itself when none
    /// replaces anything in it.
    pub fn shown<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        #[cfg(feature = "plugins")]
        if !self.replace.is_empty() {
            let replacements: Vec<_> = self.replace.iter().collect();
            return yapfast_plugin_api::message::TextReplace::apply(text, &replacements);
        }
        std::borrow::Cow::Borrowed(text)
    }

    /// The text of a message as plugins show it, from its `body` and the
    /// link Discord left out of it (`left_out`, an image linked on its own):
    /// a replacement of that link shows in the empty text's place. Custom
    /// emoji a replacement writes in Discord's markup come back beside it,
    /// to draw as the message's own do.
    pub fn shown_with_emoji<'a>(
        &self,
        body: &'a str,
        left_out: &str,
    ) -> (
        std::borrow::Cow<'a, str>,
        Vec<yapfast_core::chat::CustomEmoji>,
    ) {
        use std::borrow::Cow;
        if !self.has_replacements() {
            return (Cow::Borrowed(body), Vec::new());
        }
        let source = if body.is_empty() && !left_out.is_empty() {
            match self.shown(left_out) {
                Cow::Owned(replaced) => Cow::Owned(replaced),
                Cow::Borrowed(_) => return (Cow::Borrowed(body), Vec::new()),
            }
        } else {
            self.shown(body)
        };
        let (shown, emoji) = yapfast_core::discord::emoji_markup(&source);
        (Cow::Owned(shown), emoji)
    }

    /// Whether a plugin hides the preview of `link`.
    pub fn hides_link(&self, link: &str) -> bool {
        self.hide_links.iter().any(|hidden| hidden == link)
    }

    /// Whether a plugin shows `link`'s picture as a sticker.
    pub fn sticker_link(&self, link: &str) -> bool {
        self.sticker_links.iter().any(|sticker| sticker == link)
    }
}

/// A small picture set beside some words or a mention.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub url: String,
    pub beside: Beside,
    pub after: bool,
    pub round: bool,
    pub tip: Option<String>,
}

/// What a [`Picture`] goes beside.
#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only a plugin makes one")
)]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Beside {
    Words(String),
    /// Every link to this address: a mention's.
    Link(String),
}

/// A line over every run linking to `link`, on hover.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tip {
    pub link: String,
    pub text: String,
}

/// An emoji, by a custom one's id or `:name:` or as typed, hidden (`with`
/// none) or shown as some text or another custom emoji's picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Swap {
    pub emoji: String,
    pub with: Option<SwapWith>,
}

#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only a plugin makes one")
)]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SwapWith {
    Text(String),
    Picture(String),
}

/// How a [`Mark`] draws its words. Only a plugin makes one, so a build
/// without plugins has none.
#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only a plugin makes a mark")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkLook {
    Bold,
    Italic,
    Strike,
    Highlight,
    Spoiler,
    Link,
    Wiggle,
    Rainbow,
    /// Only the mark's colour and ground.
    Colour,
}

/// Where plugins' spoilers count from in a message, past any it has of its
/// own, so revealing one never reveals the other.
pub const PLUGIN_SPOILERS: usize = 1 << 20;

/// Lays plugins' decor over a message's text: every place a plain run says a
/// mark's words takes its style. A link, a mention, an emoji, a spoiler and a
/// code block are left as they are, so a mark can't dress one up as another,
/// and the words themselves never change. A spoiler mark covers its words
/// through the message `item` until `revealed` says it was clicked.
///
/// Then emoji are swapped, pictures set beside their words or mentions, and
/// tooltips put on the links they name.
pub fn mark(body: &mut Body, decor: &Decor, item: &str, revealed: impl Fn(usize) -> bool) {
    if decor.is_empty() {
        return;
    }
    marks(body, &decor.marks, item, &revealed);
    swap_emoji(body, &decor.swaps);
    set_pictures(body, &decor.pictures);
    for tip in &decor.tips {
        let masked = format!("{}{}", links::LEAVE, tip.link);
        for run in body.parts.iter_mut().flat_map(|part| &mut part.runs) {
            if run
                .link
                .as_deref()
                .is_some_and(|link| link == tip.link || link == masked)
            {
                run.tip = Some(tip.text.clone());
            }
        }
    }
}

fn marks(body: &mut Body, marks: &[Mark], item: &str, revealed: &impl Fn(usize) -> bool) {
    if marks.is_empty() {
        return;
    }
    let mut spoilers = PLUGIN_SPOILERS;
    for part in &mut body.parts {
        if part.shape == Shape::Code {
            continue;
        }
        let mut runs = Vec::with_capacity(part.runs.len());
        for run in std::mem::take(&mut part.runs) {
            // A web link's words take a mark's look (URL Highlighter colours
            // the links it matches), but never a mark that would cover them
            // or send them elsewhere; a mention, a spoiler's cover and the
            // other links Yapfast makes keep theirs.
            let web = run.link.as_deref().is_some_and(web_link);
            if run.code || (run.link.is_some() && !web) || run.emoji.is_some() || run.hidden {
                runs.push(run);
                continue;
            }
            let mut at = 0;
            loop {
                let rest = &run.text[at..];
                let found = marks
                    .iter()
                    .filter(|mark| !web || !matches!(mark.look, MarkLook::Spoiler | MarkLook::Link))
                    .filter_map(|mark| rest.find(&mark.text).map(|start| (start, mark)))
                    .min_by_key(|(start, _)| *start);
                let Some((start, mark)) = found else {
                    break;
                };
                if start > 0 {
                    runs.push(Run {
                        text: rest[..start].to_owned(),
                        ..run.clone()
                    });
                }
                let mut marked = Run {
                    text: mark.text.clone(),
                    ..run.clone()
                };
                match mark.look {
                    MarkLook::Bold => marked.bold = true,
                    MarkLook::Italic => marked.italic = true,
                    MarkLook::Strike => marked.strike = true,
                    MarkLook::Highlight => marked.highlight = true,
                    MarkLook::Spoiler => {
                        if !revealed(spoilers) {
                            marked.hidden = true;
                            marked.link = Some(spoiler::link(item, spoilers));
                        }
                        spoilers += 1;
                    }
                    MarkLook::Link => {
                        marked.link = mark
                            .url
                            .as_ref()
                            .map(|url| format!("{}{url}", links::LEAVE));
                    }
                    MarkLook::Wiggle => marked.motion = Some(Motion::Wiggle),
                    MarkLook::Rainbow => marked.motion = Some(Motion::Rainbow),
                    MarkLook::Colour => {}
                }
                if !marked.hidden {
                    if mark.colour.is_some() {
                        marked.color = mark.colour;
                    }
                    if mark.ground.is_some() {
                        marked.ground = mark.ground;
                    }
                }
                if !marked.hidden {
                    marked.tip.clone_from(&mark.tip);
                }
                runs.push(marked);
                at += start + mark.text.len();
            }
            if at < run.text.len() {
                runs.push(Run {
                    text: run.text[at..].to_owned(),
                    ..run
                });
            }
        }
        part.runs = runs;
    }
}

/// Hides or swaps the emoji `swaps` name: a custom emoji's run by its id or
/// `:name:`, a typed emoji wherever plain text or an emoji's link says it.
fn swap_emoji(body: &mut Body, swaps: &[Swap]) {
    if swaps.is_empty() {
        return;
    }
    let card = yapfast_core::emoji::card::LINK;
    let into = |run: &Run, with: &Option<SwapWith>| -> Option<Run> {
        let base = Run {
            link: None,
            emoji: None,
            ..run.clone()
        };
        match with {
            None => None,
            Some(SwapWith::Text(text)) => Some(Run {
                text: text.clone(),
                ..base
            }),
            Some(SwapWith::Picture(url)) => Some(Run {
                text: EMOJI_MARK.to_string(),
                emoji: Some((url.clone(), String::new())),
                ..base
            }),
        }
    };
    for part in &mut body.parts {
        if part.shape == Shape::Code {
            continue;
        }
        let mut runs = Vec::with_capacity(part.runs.len());
        'runs: for run in std::mem::take(&mut part.runs) {
            if run.code || run.hidden {
                runs.push(run);
                continue;
            }
            if let Some((url, name)) = &run.emoji {
                let found = swaps.iter().find(|swap| {
                    swap.emoji == *name
                        || (swap.emoji.bytes().all(|b| b.is_ascii_digit())
                            && url.contains(&format!("/emojis/{}.", swap.emoji)))
                });
                match found {
                    Some(swap) => runs.extend(into(&run, &swap.with)),
                    None => runs.push(run),
                }
                continue;
            }
            if run
                .link
                .as_deref()
                .is_some_and(|link| !link.starts_with(card))
            {
                runs.push(run);
                continue;
            }
            // Typed emoji: each place the text says one, the earliest first.
            let mut at = 0;
            loop {
                let rest = &run.text[at..];
                let found = swaps
                    .iter()
                    .filter(|swap| !swap.emoji.starts_with(':'))
                    .filter(|swap| !swap.emoji.bytes().all(|b| b.is_ascii_digit()))
                    .filter_map(|swap| rest.find(&swap.emoji).map(|start| (start, swap)))
                    .min_by_key(|(start, _)| *start);
                let Some((start, swap)) = found else {
                    if at == 0 {
                        runs.push(run);
                        continue 'runs;
                    }
                    break;
                };
                if start > 0 {
                    runs.push(Run {
                        text: rest[..start].to_owned(),
                        ..run.clone()
                    });
                }
                runs.extend(into(&run, &swap.with));
                at += start + swap.emoji.len();
            }
            if at < run.text.len() {
                runs.push(Run {
                    text: run.text[at..].to_owned(),
                    ..run
                });
            }
        }
        part.runs = runs;
    }
}

/// Sets each of `pictures` beside every place its words are said in plain
/// text, or beside every run linking where it says (a mention).
fn set_pictures(body: &mut Body, pictures: &[Picture]) {
    if pictures.is_empty() {
        return;
    }
    let picture_run = |picture: &Picture| Run {
        text: EMOJI_MARK.to_string(),
        emoji: Some((picture.url.clone(), String::new())),
        round: picture.round,
        tip: picture.tip.clone(),
        ..Run::default()
    };
    // A mention's picture sits in its pill: the pill's colour and link,
    // and the two ends of one pill between the picture and the words; a
    // round one waits as the person's initial on the tint a member has.
    let in_pill = |picture: &Picture, run: &Run, tuck: Tuck| {
        let words = run.text.trim_start_matches('@');
        let key = run
            .link
            .as_deref()
            .and_then(|link| link.rsplit('/').next())
            .unwrap_or(words);
        Run {
            color: run.color,
            link: run.link.clone(),
            tuck,
            holder: picture.round.then(|| {
                (
                    crate::pictures::tint(key),
                    crate::pictures::initials(words)
                        .chars()
                        .next()
                        .unwrap_or('?'),
                )
            }),
            ..picture_run(picture)
        }
    };
    for part in &mut body.parts {
        if part.shape == Shape::Code {
            continue;
        }
        let mut runs = Vec::with_capacity(part.runs.len());
        for run in std::mem::take(&mut part.runs) {
            if run.code || run.hidden || run.emoji.is_some() {
                runs.push(run);
                continue;
            }
            if let Some(link) = run.link.as_deref() {
                let beside: Vec<&Picture> = pictures
                    .iter()
                    .filter(|picture| picture.beside == Beside::Link(link.to_owned()))
                    .collect();
                let pill = run.color.is_some() && pilled(link);
                let tuck = |tuck: Tuck| if pill { tuck } else { Tuck::Alone };
                let mut run = run;
                let (before, after): (Vec<&Picture>, Vec<&Picture>) =
                    beside.iter().partition(|picture| !picture.after);
                runs.extend(before.iter().map(|p| {
                    if pill {
                        in_pill(p, &run, Tuck::First)
                    } else {
                        picture_run(p)
                    }
                }));
                let after: Vec<Run> = after
                    .iter()
                    .map(|p| {
                        if pill {
                            in_pill(p, &run, Tuck::Last)
                        } else {
                            picture_run(p)
                        }
                    })
                    .collect();
                let (first, last) = (!before.is_empty(), !after.is_empty());
                run.tuck = match (first, last) {
                    (true, false) => tuck(Tuck::Last),
                    (false, true) => tuck(Tuck::First),
                    (true, true) => tuck(Tuck::Between),
                    (false, false) => Tuck::Alone,
                };
                runs.push(run);
                runs.extend(after);
                continue;
            }
            let mut at = 0;
            loop {
                let rest = &run.text[at..];
                let found = pictures
                    .iter()
                    .filter_map(|picture| match &picture.beside {
                        Beside::Words(words) if !words.is_empty() => rest
                            .find(words.as_str())
                            .map(|start| (start, words, picture)),
                        _ => None,
                    })
                    .min_by_key(|(start, _, _)| *start);
                let Some((start, words, picture)) = found else {
                    break;
                };
                if start > 0 {
                    runs.push(Run {
                        text: rest[..start].to_owned(),
                        ..run.clone()
                    });
                }
                let said = Run {
                    text: words.clone(),
                    ..run.clone()
                };
                if picture.after {
                    runs.push(said);
                    runs.push(picture_run(picture));
                } else {
                    runs.push(picture_run(picture));
                    runs.push(said);
                }
                at += start + words.len();
            }
            if at < run.text.len() {
                runs.push(Run {
                    text: run.text[at..].to_owned(),
                    ..run
                });
            }
        }
        part.runs = runs;
    }
}

/// What stands in a custom emoji's place in text: a space an em wide, its
/// span sized to the picture.
pub const EMOJI_MARK: char = '\u{2003}';
const EMOJI_MARK_STR: &str = "\u{2003}";
/// A custom emoji's picture against its text's size, as Discord's 22 px in
/// 16 px text.
pub const EMOJI_SCALE: f32 = 1.375;

/// One piece of text: literal text, or a custom emoji found by its `:name:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlinePart<'a> {
    Text(&'a str),
    Emoji(&'a yapfast_core::chat::CustomEmoji),
}

/// Splits `text` into literal text and the custom `emoji` named in it, the
/// earliest name again and again.
pub fn split_emoji<'a>(
    text: &'a str,
    emoji: &'a [yapfast_core::chat::CustomEmoji],
) -> Vec<InlinePart<'a>> {
    if text.is_empty() {
        return Vec::new();
    }
    if emoji.is_empty() {
        return vec![InlinePart::Text(text)];
    }
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some((at, found)) = emoji
        .iter()
        .filter(|each| !each.text.is_empty())
        .filter_map(|each| rest.find(&each.text).map(|at| (at, each)))
        .min_by_key(|(at, _)| *at)
    {
        if at > 0 {
            parts.push(InlinePart::Text(&rest[..at]));
        }
        parts.push(InlinePart::Emoji(found));
        rest = &rest[at + found.text.len()..];
    }
    if !rest.is_empty() {
        parts.push(InlinePart::Text(rest));
    }
    parts
}

impl Run {
    pub(crate) fn same_style(&self, other: &Run) -> bool {
        self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
            && self.strike == other.strike
            && self.code == other.code
            && self.link == other.link
            && self.color == other.color
            && self.ground == other.ground
            && self.hidden == other.hidden
            && self.highlight == other.highlight
            && self.motion == other.motion
            && self.tip == other.tip
            && self.emoji.is_none()
            && other.emoji.is_none()
    }
}

/// What a part is, as Discord sizes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Text,
    /// `#` to `###`.
    Heading(u8),
    Subtext,
    Code,
}

/// One block of a body, with the space Discord's client leaves above it
/// (`margin`) and above it inside a quote's bar (`padding`).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub shape: Shape,
    pub quoted: bool,
    pub quote_start: bool,
    pub quote_end: bool,
    pub margin: f32,
    pub padding: f32,
    pub runs: Vec<Run>,
    /// A fenced code block's key, the hash of its language and text, which the
    /// application asked the plugins with: what says whether the tones in its
    /// runs are still the ones they answer for it.
    #[cfg(feature = "plugins")]
    pub block: Option<std::sync::Arc<str>>,
}

impl Part {
    /// Its text as it shows.
    pub fn plain(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// Its custom emoji's names, in order.
    pub fn emoji_names(&self) -> impl Iterator<Item = &str> {
        self.runs
            .iter()
            .filter_map(|run| run.emoji.as_ref().map(|(_, name)| name.as_str()))
    }
}

/// A message's or topic's text, laid out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    pub parts: Vec<Part>,
    /// Nothing but one to thirty emoji: they show large.
    pub jumbo: bool,
}

impl Body {
    /// The address of every picture over its text: custom emoji and what
    /// plugins set in.
    pub fn pictures(&self) -> impl Iterator<Item = &str> {
        self.parts
            .iter()
            .flat_map(|part| &part.runs)
            .filter_map(|run| run.emoji.as_ref().map(|(url, _)| url.as_str()))
    }

    /// Match `plain().is_empty()` without joining the runs on every frame.
    /// Two parts always have at least the newline between them.
    pub fn is_empty(&self) -> bool {
        match self.parts.as_slice() {
            [] => true,
            [part] => part.runs.iter().all(|run| run.text.is_empty()),
            _ => false,
        }
    }

    /// Its text as it shows, parts on lines of their own.
    pub fn plain(&self) -> String {
        self.parts
            .iter()
            .map(Part::plain)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// `markdown` laid out: mentions linked in their colour (`link_color` for
/// those without one), spoilers covered but those `revealed` says were
/// clicked, counted through the message `item`.
pub fn parse(
    markdown: &str,
    mentions: &[Mentioned],
    link_color: u32,
    item: &str,
    revealed: impl Fn(usize) -> bool,
) -> Body {
    parse_from(markdown, mentions, link_color, item, &mut 0, revealed)
}

/// Continue numbering spoilers across separate bodies, such as the fields
/// and descriptions in a message's embeds.
pub(crate) fn parse_from(
    markdown: &str,
    mentions: &[Mentioned],
    link_color: u32,
    item: &str,
    spoilers: &mut usize,
    revealed: impl Fn(usize) -> bool,
) -> Body {
    let split = blocks::split(markdown).unwrap_or_else(|| {
        vec![Block {
            kind: Kind::Text,
            quoted: false,
            runs: std::iter::once(0..markdown.len()).collect(),
        }]
    });
    let mut parts = Vec::with_capacity(split.len());
    for (index, block) in split.iter().enumerate() {
        let typed = block.text(markdown);
        let runs = if block
            .language(markdown)
            .is_some_and(|language| language.eq_ignore_ascii_case("ansi"))
        {
            crate::ansi::runs(&typed)
        } else if block.kind == Kind::Code {
            vec![Run {
                text: typed.into_owned(),
                code: true,
                ..Run::default()
            }]
        } else {
            // The mentions in this block, at their places in its text.
            let here: Vec<Mentioned> = mentions
                .iter()
                .filter_map(|mention| {
                    let at: Vec<usize> = mention
                        .at
                        .iter()
                        .filter_map(|&at| block.offset(at, mention.text.len()))
                        .collect();
                    (!at.is_empty()).then(|| Mentioned {
                        at,
                        ..mention.clone()
                    })
                })
                .collect();
            let linked = mention::linked(&typed, &here, link_color);
            let marked = spoiler::mark(&linked, item, *spoilers, &revealed);
            *spoilers += spoiler::count(&linked);
            inline(&links::mark_masked(&links::linkify(&marked)))
        };
        let (margin, padding) = spacing(&split, index);
        parts.push(Part {
            shape: match block.kind {
                Kind::Text => Shape::Text,
                Kind::Heading(level) => Shape::Heading(level),
                Kind::Subtext => Shape::Subtext,
                Kind::Code => Shape::Code,
            },
            quoted: block.quoted,
            quote_start: block.quoted && !(index > 0 && split[index - 1].quoted),
            quote_end: block.quoted && !split.get(index + 1).is_some_and(|next| next.quoted),
            margin,
            padding,
            runs,
            #[cfg(feature = "plugins")]
            block: None,
        });
    }
    let body = Body {
        jumbo: false,
        parts,
    };
    Body {
        jumbo: only_emoji(&body.plain()),
        ..body
    }
}

/// Cuts each fenced code block in `body` into the spans a plugin coloured it
/// with, which `colours` answers for by the block's key: the hash of its
/// language and text, the same one the application asked the plugin with.
///
/// A block nobody coloured, and a set of spans that doesn't spell the block,
/// leave it as typed: what a plugin colours never changes what a message says.
/// The tones are kept on the runs and the theme colours them where the block is
/// drawn, so a body laid out once draws in whatever theme is showing.
#[cfg(feature = "plugins")]
pub fn colour_code(
    body: &mut Body,
    markdown: &str,
    colours: impl Fn(&str) -> Option<crate::code::Spans>,
) {
    if !body.parts.iter().any(|part| part.shape == Shape::Code) {
        return;
    }
    let fences = yapfast_core::plugins::code_block::fences(markdown);
    let mut fences = fences.as_slice();
    for part in &mut body.parts {
        if part.shape != Shape::Code {
            continue;
        }
        let text = part_text(part);
        // The next fence that says exactly this: a fence the blocks splitter
        // didn't make a block of is passed over. A block whose terminal codes
        // were taken out matches none, and leaves the fences to the parts
        // after it.
        let Some(at) = fences.iter().position(|(_, fence)| *fence == text) else {
            continue;
        };
        let language = &fences[at].0;
        fences = &fences[at + 1..];
        let block = yapfast_core::plugins::code_block::hash(language.as_deref(), &text);
        let spans = colours(&block);
        // Kept whether or not a plugin coloured it, so a row that has it can
        // tell later whether what it shows is what the plugins answer now.
        part.block = Some(block.into());
        let Some(spans) = spans else {
            continue;
        };
        if spells(&spans) != text {
            continue;
        }
        part.runs = spans
            .iter()
            .map(|span| Run {
                text: span.text.clone(),
                code: true,
                tone: Some(span.tone),
                ..Run::default()
            })
            .collect();
    }
}

/// Whether every code block in `body` still shows the tones the plugins answer
/// for it now: a block coloured since the text was laid out, one whose colours
/// changed, and one whose colours went away are all laid out again.
#[cfg(feature = "plugins")]
pub fn same_code(body: &Body, colours: impl Fn(&str) -> Option<crate::code::Spans>) -> bool {
    body.parts.iter().all(|part| {
        let Some(block) = part.block.as_deref() else {
            return true;
        };
        match colours(block) {
            None => part.runs.iter().all(|run| run.tone.is_none()),
            // What it shows, spelled out: after colouring, the runs are the
            // spans themselves, so their text is the block's.
            Some(spans) => {
                spans.len() == part.runs.len()
                    && spells(&spans) == part.plain()
                    && spans
                        .iter()
                        .zip(&part.runs)
                        .all(|(span, run)| run.tone == Some(span.tone))
            }
        }
    })
}

/// A part's own text, its runs a line each: what a fence writes between its
/// backticks, and what a set of spans must spell.
#[cfg(feature = "plugins")]
fn part_text(part: &Part) -> String {
    match part.runs.as_slice() {
        [run] => run.text.clone(),
        runs => runs
            .iter()
            .map(|run| run.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// What a set of spans spells, which must be the block exactly.
#[cfg(feature = "plugins")]
fn spells(spans: &[CodeSpan]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// The ink a code block's span shows in, by the tone a plugin gave it: the
/// theme's own colours, so a theme colours a plugin's code without knowing a
/// tone, as it does a widget cell.
#[cfg(feature = "plugins")]
fn tone_ink(theme: &crate::theme::Theme, tone: yapfast_plugin_api::code::Tone) -> Color {
    use yapfast_plugin_api::code::Tone;
    match tone {
        Tone::Plain => theme.text,
        Tone::Comment => theme.muted,
        Tone::Keyword => theme.accent,
        Tone::String => theme.live,
        Tone::Number => theme.loud,
        Tone::Function => theme.link,
        // Between a keyword's and a number's, so the two stay apart.
        Tone::Type => crate::theme::mix(theme.accent, theme.loud, 0.5),
        Tone::Variable => theme.secondary,
        Tone::Operator | Tone::Punctuation => theme.faint,
        Tone::Error => theme.danger,
    }
}

/// Each of `emoji` (custom emoji, by their `:name:`) in `body`'s text, out
/// of code, in a run of its own that its picture fills; nothing but emoji
/// shows large, as Discord's client does.
pub fn with_emoji(body: &mut Body, emoji: &[yapfast_core::chat::CustomEmoji]) {
    if emoji.is_empty() {
        return;
    }
    for part in &mut body.parts {
        if part.shape == Shape::Code {
            continue;
        }
        let mut runs = Vec::with_capacity(part.runs.len());
        for run in part.runs.drain(..) {
            if run.code || run.hidden {
                runs.push(run);
                continue;
            }
            let parts = split_emoji(&run.text, emoji);
            if let [InlinePart::Text(_)] = parts[..] {
                runs.push(run);
                continue;
            }
            for part in parts {
                runs.push(match part {
                    InlinePart::Text(text) => Run {
                        text: text.to_owned(),
                        ..run.clone()
                    },
                    InlinePart::Emoji(found) => Run {
                        text: EMOJI_MARK.to_string(),
                        emoji: Some((found.picture.clone(), found.text.clone())),
                        ..run.clone()
                    },
                });
            }
        }
        part.runs = runs;
    }
    body.jumbo = only_emoji(&body.plain().replace(EMOJI_MARK, "🙂"));
}

/// Each emoji in `body`'s text, out of code, links and spoilers, linked to
/// its card: a custom one of `custom` ([`with_emoji`] put in runs of their
/// own), and each Unicode one the client `drawn` in a run of its own. A
/// shortcode sent unexpanded, such as `:sob:`, shows as its emoji, as
/// Discord's client draws one.
pub fn link_emoji(
    body: &mut Body,
    custom: &[yapfast_core::chat::CustomEmoji],
    drawn: impl Fn(&str) -> bool,
) {
    for part in &mut body.parts {
        if part.shape == Shape::Code {
            continue;
        }
        let mut runs = Vec::with_capacity(part.runs.len());
        for mut run in part.runs.drain(..) {
            if let Some((_, name)) = &run.emoji
                && run.link.is_none()
            {
                run.link = custom
                    .iter()
                    .find(|emoji| &emoji.text == name)
                    .map(|emoji| yapfast_core::emoji::card::custom_link(&emoji.id));
            }
            if run.code || run.hidden || run.link.is_some() || run.emoji.is_some() {
                runs.push(run);
                continue;
            }
            let mut plain = String::new();
            let mut rest = run.text.as_str();
            while let Some(next) = rest.chars().next() {
                let found = if could_be_emoji(next) {
                    Some(emoji_at(rest))
                        .filter(|&length| length > 0)
                        .map(|length| (length, &rest[..length]))
                } else if next == ':' {
                    shortcode_at(rest)
                } else {
                    None
                };
                if let Some((length, emoji)) = found.filter(|(_, emoji)| drawn(emoji)) {
                    if !plain.is_empty() {
                        runs.push(Run {
                            text: std::mem::take(&mut plain),
                            ..run.clone()
                        });
                    }
                    runs.push(Run {
                        text: emoji.to_owned(),
                        link: Some(yapfast_core::emoji::card::unicode_link(emoji)),
                        ..run.clone()
                    });
                    rest = &rest[length..];
                    continue;
                }
                plain.push(next);
                rest = &rest[next.len_utf8()..];
            }
            if !plain.is_empty() {
                runs.push(Run { text: plain, ..run });
            }
        }
        part.runs = runs;
    }
}

/// Whether an emoji could start at `character`: emoji are beyond ASCII,
/// but the digits 0 to 9, `#` and `*` begin keycaps.
fn could_be_emoji(character: char) -> bool {
    !character.is_ascii() || character.is_ascii_digit() || "#*".contains(character)
}

/// The length of the longest emoji `text` starts with, or 0.
fn emoji_at(text: &str) -> usize {
    text.char_indices()
        .map(|(index, character)| index + character.len_utf8())
        .take(12)
        .filter(|&end| yapfast_core::emoji::unicode_glyph(&text[..end]).is_some())
        .last()
        .unwrap_or(0)
}

/// The emoji `text` names at its start between colons, such as `:sob:`,
/// and how many bytes that name takes.
fn shortcode_at(text: &str) -> Option<(usize, &'static str)> {
    let rest = text.strip_prefix(':')?;
    let end = rest.find(':')?;
    let name = &rest[..end];
    let shaped = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "_-+".contains(character));
    if !shaped {
        return None;
    }
    yapfast_core::emoji::glyph_by_shortcode(name).map(|glyph| (end + 2, glyph))
}

#[test]
fn standalone_regional_indicators_are_recognized_alongside_flags() {
    assert_eq!(emoji_at("🇫 text"), "🇫".len());
    assert_eq!(emoji_at("🇫🇷 text"), "🇫🇷".len());
    let shortcode = ":regional_indicator_f:";
    assert_eq!(shortcode_at(shortcode), Some((shortcode.len(), "🇫")));
}

/// Text without Markdown, as typed, its web addresses linked.
pub fn plain(text: &str) -> Body {
    let runs = inline(&links::linkify(&links::escape_markdown(text)));
    Body {
        jumbo: false,
        parts: vec![Part {
            shape: Shape::Text,
            quoted: false,
            quote_start: false,
            quote_end: false,
            margin: 0.0,
            padding: 0.0,
            runs,
            #[cfg(feature = "plugins")]
            block: None,
        }],
    }
}

/// A notice as Discord's client words it: its author's name in bold in
/// their colour (`text`, the theme's, without one), opening their card;
/// what it tells of, a pin's with links to the message and to the pinned
/// messages; then when, which shows in `muted`.
pub fn notice(message: &ChatMessage, notice: &Notice, text: u32, muted: u32) -> Body {
    use crate::links::{AUTHOR_LINK, EDIT_GROUP_LINK, JUMP_LINK, PINS_LINK};
    let strong = |words: &str, rgb: u32, link: Option<&str>| {
        let words = format!("**{}**", links::escape_markdown(words));
        let words = match link {
            Some(link) => format!("[{words}](<{link}>)"),
            None => words,
        };
        format!("<font color=\"#{:06x}\">{words}</font>", rgb & 0xff_ffff)
    };
    let sender = yapfast_core::discord::sender_user(&message.sender).unwrap_or(&message.sender);
    let profile = (!sender.is_empty()).then(|| format!("{AUTHOR_LINK}{sender}"));
    let author = strong(
        &message.author,
        message.color.unwrap_or(text),
        profile.as_deref(),
    );
    let what = match &notice.kind {
        NoticeKind::Pinned(item) => {
            let jump = item.as_ref().map(|item| format!("{JUMP_LINK}{item}"));
            i18n::fill(
                tr(" pinned {} to this channel. See all {}."),
                &[
                    &strong(tr("a message"), text, jump.as_deref()),
                    &strong(tr("pinned messages"), text, Some(PINS_LINK)),
                ],
            )
        }
        NoticeKind::RecipientAdd { target, group } => match target {
            Some((id, name)) => {
                let link = format!("{AUTHOR_LINK}{id}");
                let words = if *group {
                    tr(" added {} to the group.")
                } else {
                    tr(" added {} to the thread.")
                };
                i18n::fill(words, &[&strong(name, text, Some(&link))])
            }
            None if *group => tr(" added someone to the group.").to_owned(),
            None => tr(" added someone to the thread.").to_owned(),
        },
        NoticeKind::RecipientRemove { target, group } => match target {
            Some((id, name)) => {
                let link = format!("{AUTHOR_LINK}{id}");
                let words = if *group {
                    tr(" removed {} from the group.")
                } else {
                    tr(" removed {} from the thread.")
                };
                i18n::fill(words, &[&strong(name, text, Some(&link))])
            }
            None if *group => tr(" left the group.").to_owned(),
            None => tr(" left the thread.").to_owned(),
        },
        // As Discord's client words it: only a group's has a full stop
        // and Edit Group.
        NoticeKind::ChannelNameChange { name, group, post } => match (*group, *post) {
            (true, _) if name.is_empty() => i18n::fill(
                tr(" removed the custom group name. [Edit Group](<{}>)"),
                &[&EDIT_GROUP_LINK],
            ),
            (true, _) => i18n::fill(
                tr(" changed the group name: {}. [Edit Group](<{}>)"),
                &[&(strong(name, text, None)), &EDIT_GROUP_LINK],
            ),
            (false, true) => i18n::fill(
                tr(" changed the post title: {}"),
                &[&(strong(name, text, None))],
            ),
            (false, false) => i18n::fill(
                tr(" changed the channel name: {}"),
                &[&(strong(name, text, None))],
            ),
        },
        NoticeKind::ChannelIconChange => i18n::fill(
            tr(" changed the group icon. [Edit Group](<{}>)"),
            &[&EDIT_GROUP_LINK],
        ),
        // A possessive follows the name without a space.
        _ if notice.text.starts_with('\'') => links::escape_markdown(&notice.text),
        _ => format!(" {}", links::escape_markdown(&notice.text)),
    };
    let mut runs = inline(&format!("{author}{what}"));
    runs.push(Run {
        text: format!("  {}", message.time),
        color: Some(muted),
        ..Run::default()
    });
    Body {
        jumbo: false,
        parts: vec![Part {
            shape: Shape::Text,
            quoted: false,
            quote_start: false,
            quote_end: false,
            margin: 0.0,
            padding: 0.0,
            runs,
            #[cfg(feature = "plugins")]
            block: None,
        }],
    }
}

/// The space above block `index` and inside its quote's bar, as Discord's
/// client spaces them: a heading has 16 px above (less as the first), 8 px
/// below; code 6 px above; a quote 4 px around its bar.
fn spacing(blocks: &[Block], index: usize) -> (f32, f32) {
    const QUOTE: f32 = 4.0;
    let block = &blocks[index];
    let before = index.checked_sub(1).map(|index| &blocks[index]);
    let starts_quote = block.quoted && !before.is_some_and(|before| before.quoted);
    let first = before.is_none() || starts_quote;
    let top = match block.kind {
        Kind::Heading(3) if first => 4.0,
        Kind::Heading(_) if first => 8.0,
        Kind::Heading(_) => 16.0,
        Kind::Code => 6.0,
        Kind::Text | Kind::Subtext => 0.0,
    };
    let below = |kind: Kind| {
        if matches!(kind, Kind::Heading(_)) {
            8.0
        } else {
            0.0
        }
    };
    match before {
        None if block.quoted => (QUOTE, top),
        None => (top, 0.0),
        Some(before) if starts_quote => (QUOTE.max(below(before.kind)), top),
        Some(before) if block.quoted => (0.0, top.max(below(before.kind))),
        Some(before) if before.quoted => (QUOTE.max(top), 0.0),
        Some(before) => (top.max(below(before.kind)), 0.0),
    }
}

/// The style the parser is in.
#[derive(Default)]
struct Style {
    bold: u8,
    italic: u8,
    underline: u8,
    strike: u8,
    links: Vec<String>,
    colors: Vec<u32>,
}

/// Insert an unused Unicode non-character sentinel next to Discord-style `**`,
/// `__`, and `~~` delimiters whose surrounding whitespace or punctuation
/// breaks CommonMark's flanking rules, so `pulldown_cmark` still formats them
/// as Discord does.
///
/// Returns the original borrow and `None` when nothing needs guarding.
fn guard_discord_delimiters(markdown: &str) -> (Cow<'_, str>, Option<char>) {
    if !markdown.contains("**") && !markdown.contains("__") && !markdown.contains("~~") {
        return (Cow::Borrowed(markdown), None);
    }
    let Some(guard) = ('\u{FDD0}'..='\u{FDEF}').find(|&c| !markdown.contains(c)) else {
        return (Cow::Borrowed(markdown), None);
    };
    let bytes = markdown.as_bytes();
    let mut insertions: Vec<usize> = Vec::new();
    let mut open_star: Option<(usize, usize)> = None;
    let mut open_under: Option<(usize, usize)> = None;
    let mut open_tilde: Option<(usize, usize)> = None;
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        // Backslash escape: skip `\` and the next UTF-8 character.
        if b == b'\\' {
            i += 1;
            if let Some(ch) = markdown[i..].chars().next() {
                i += ch.len_utf8();
            }
            continue;
        }
        // Inline code span: a run of N backticks closes at the next run of
        // exact length N; an unclosed run is literal text.
        if b == b'`' {
            let run = count_byte(bytes, i, b'`');
            let mut j = i + run;
            let mut closed = None;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let close_run = count_byte(bytes, j, b'`');
                    if close_run == run {
                        closed = Some(j + close_run);
                        break;
                    }
                    j += close_run;
                } else {
                    j += 1;
                }
            }
            i = closed.unwrap_or(i + run);
            continue;
        }
        // Link destination `](...)`: leave URLs with `__`, `**`, or `~~` alone.
        if b == b']'
            && bytes.get(i + 1) == Some(&b'(')
            && let Some(end) = skip_link_destination(bytes, i + 2)
        {
            i = end;
            continue;
        }
        // Autolinks `<scheme:...>` and inline HTML tags (`<font ...>`, `</font>`),
        // without swallowing bare comparisons like `a < 3`.
        if b == b'<'
            && let Some(end) = skip_angle_span(bytes, i)
        {
            i = end;
            continue;
        }
        // Paragraph breaks reset open delimiters because `pulldown_cmark` splits
        // paragraphs across blank lines.
        if b == b'\n' {
            let mut j = i + 1;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'\n') {
                open_star = None;
                open_under = None;
                open_tilde = None;
                i = j + 1;
                continue;
            }
            i += 1;
            continue;
        }
        if b == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            let mut j = i + 2;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'\r') && bytes.get(j + 1) == Some(&b'\n') {
                open_star = None;
                open_under = None;
                open_tilde = None;
                i = j + 2;
                continue;
            }
            i += 2;
            continue;
        }
        // Delimiter runs: `**`, `__`, `~~`, plus `***` for `*` (outer `*` stays
        // italic while the inner `**` gets bold). Runs of 4+ stay literal.
        if matches!(b, b'*' | b'_' | b'~') {
            let run = count_byte(bytes, i, b);
            let delim_start = i;
            let delim_end = i + run;
            if run == 2 || (b == b'*' && run == 3) {
                let open_slot = match b {
                    b'*' => &mut open_star,
                    b'_' => &mut open_under,
                    _ => &mut open_tilde,
                };
                if let Some((open_start, open_end)) = open_slot.take() {
                    let open_before = markdown[..open_start].chars().next_back();
                    let open_after = markdown[open_end..].chars().next();
                    if !is_left_flanking(open_before, open_after) {
                        insertions.push(open_end);
                    }
                    let close_before = markdown[..delim_start].chars().next_back();
                    let close_after = markdown[delim_end..].chars().next();
                    if !is_right_flanking(close_before, close_after) {
                        insertions.push(delim_start);
                    }
                } else {
                    *open_slot = Some((delim_start, delim_end));
                }
            }
            i = delim_end;
            continue;
        }
        i += 1;
    }

    if insertions.is_empty() {
        return (Cow::Borrowed(markdown), None);
    }
    insertions.sort_unstable();
    insertions.dedup();
    let mut out = String::with_capacity(markdown.len() + insertions.len() * guard.len_utf8());
    let mut copied = 0;
    for at in insertions {
        out.push_str(&markdown[copied..at]);
        out.push(guard);
        copied = at;
    }
    out.push_str(&markdown[copied..]);
    (Cow::Owned(out), Some(guard))
}

fn count_byte(bytes: &[u8], start: usize, target: u8) -> usize {
    bytes[start..].iter().take_while(|&&b| b == target).count()
}

fn is_cm_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_control())
}

fn is_left_flanking(before: Option<char>, after: Option<char>) -> bool {
    let Some(after) = after else {
        return false;
    };
    if after.is_whitespace() {
        return false;
    }
    if is_cm_punctuation(after) {
        return before.is_none_or(|c| c.is_whitespace() || is_cm_punctuation(c));
    }
    true
}

fn is_right_flanking(before: Option<char>, after: Option<char>) -> bool {
    let Some(before) = before else {
        return false;
    };
    if before.is_whitespace() {
        return false;
    }
    if is_cm_punctuation(before) {
        return after.is_none_or(|c| c.is_whitespace() || is_cm_punctuation(c));
    }
    true
}

/// Skip the `(dest)` part of a Markdown link destination starting just after `](`.
fn skip_link_destination(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
        j += 1;
    }
    if bytes.get(j) == Some(&b'<') {
        j += 1;
        let mut closed = false;
        while j < bytes.len() {
            match bytes[j] {
                b'\\' if j + 1 < bytes.len() => j += 2,
                b'>' => {
                    j += 1;
                    closed = true;
                    break;
                }
                b'\n' | b'\r' | b'<' => return None,
                _ => j += 1,
            }
        }
        if !closed {
            return None;
        }
    } else {
        let mut depth = 0usize;
        while j < bytes.len() {
            match bytes[j] {
                b'\\' if j + 1 < bytes.len() => j += 2,
                b'(' => {
                    depth += 1;
                    j += 1;
                }
                b')' => {
                    if depth == 0 {
                        return Some(j + 1);
                    }
                    depth -= 1;
                    j += 1;
                }
                b' ' | b'\t' | b'\r' | b'\n' => {
                    if depth != 0 {
                        return None;
                    }
                    break;
                }
                _ => j += 1,
            }
        }
    }
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
        j += 1;
    }
    // Optional link title `"..."`, `'...'`, or `(...)`.
    if let Some(&open) = bytes.get(j)
        && let Some(close) = match open {
            b'"' => Some(b'"'),
            b'\'' => Some(b'\''),
            b'(' => Some(b')'),
            _ => None,
        }
    {
        j += 1;
        let mut closed = false;
        while j < bytes.len() {
            match bytes[j] {
                b'\\' if j + 1 < bytes.len() => j += 2,
                b if b == close => {
                    j += 1;
                    closed = true;
                    break;
                }
                _ => j += 1,
            }
        }
        if !closed {
            return None;
        }
        while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
            j += 1;
        }
    }
    (bytes.get(j) == Some(&b')')).then_some(j + 1)
}

/// Skip an autolink `<scheme:...>` / email autolink or an inline HTML tag
/// (`<font color="#...">`, `</font>`) starting at `<`.
fn skip_angle_span(bytes: &[u8], start: usize) -> Option<usize> {
    let &first = bytes.get(start + 1)?;
    if first == b'/' {
        let mut j = start + 2;
        if !bytes.get(j).is_some_and(u8::is_ascii_alphabetic) {
            return None;
        }
        while bytes
            .get(j)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            j += 1;
        }
        while bytes.get(j).is_some_and(|b| matches!(b, b' ' | b'\t')) {
            j += 1;
        }
        return (bytes.get(j) == Some(&b'>')).then_some(j + 1);
    }
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let mut j = start + 2;
    while bytes
        .get(j)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
    {
        j += 1;
    }
    let next = *bytes.get(j)?;
    // Autolink (`<scheme:...>` or `<user@host>`): no whitespace or `<` before `>`.
    if matches!(next, b':' | b'+' | b'.' | b'@') {
        let mut saw_sep = matches!(next, b':' | b'@');
        while let Some(&b) = bytes.get(j) {
            if b == b'>' {
                return saw_sep.then_some(j + 1);
            }
            if b.is_ascii_whitespace() || b == b'<' || b.is_ascii_control() {
                return None;
            }
            saw_sep |= matches!(b, b':' | b'@');
            j += 1;
        }
        return None;
    }
    // Inline HTML opening or self-closing tag.
    loop {
        match *bytes.get(j)? {
            b'>' => return Some(j + 1),
            b'/' => return (bytes.get(j + 1) == Some(&b'>')).then_some(j + 2),
            b' ' | b'\t' | b'\r' | b'\n' => {
                while bytes
                    .get(j)
                    .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                {
                    j += 1;
                }
                let attr = *bytes.get(j)?;
                if matches!(attr, b'>' | b'/') {
                    continue;
                }
                if !(attr.is_ascii_alphabetic() || attr == b'_' || attr == b':') {
                    return None;
                }
                while bytes.get(j).is_some_and(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-')
                }) {
                    j += 1;
                }
                while bytes.get(j).is_some_and(|b| matches!(b, b' ' | b'\t')) {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'=') {
                    j += 1;
                    while bytes.get(j).is_some_and(|b| matches!(b, b' ' | b'\t')) {
                        j += 1;
                    }
                    match *bytes.get(j)? {
                        q @ (b'"' | b'\'') => {
                            j += 1;
                            let mut closed = false;
                            while let Some(&b) = bytes.get(j) {
                                j += 1;
                                if b == q {
                                    closed = true;
                                    break;
                                }
                            }
                            if !closed {
                                return None;
                            }
                        }
                        _ => {
                            while bytes.get(j).is_some_and(|b| {
                                !b.is_ascii_whitespace()
                                    && !matches!(b, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')
                            }) {
                                j += 1;
                            }
                        }
                    }
                }
            }
            _ => return None,
        }
    }
}

/// Inline Markdown as runs. Paragraphs and list items keep the line breaks
/// between them as typed; block syntax Discord hasn't shows as typed.
fn inline(markdown: &str) -> Vec<Run> {
    let (source, guard) = guard_discord_delimiters(markdown);
    let mut runs: Vec<Run> = Vec::new();
    let mut style = Style::default();
    // Where the last paragraph or item ended in `source`, for the line
    // breaks between it and the next.
    let mut ended: Option<usize> = None;
    // Lists open, each with its next number when ordered.
    let mut lists: Vec<Option<u64>> = Vec::new();
    // Inside block syntax shown as typed, until it ends.
    let mut typed: Option<Range<usize>> = None;
    let push = |runs: &mut Vec<Run>, style: &Style, text: &str, code: bool| {
        let text: Cow<'_, str> = match guard {
            Some(g) if text.contains(g) => Cow::Owned(text.replace(g, "")),
            _ => Cow::Borrowed(text),
        };
        if text.is_empty() {
            return;
        }
        let link = style.links.last().cloned();
        let run = Run {
            text: String::new(),
            bold: style.bold > 0,
            italic: style.italic > 0,
            underline: style.underline > 0,
            strike: style.strike > 0,
            code,
            hidden: link
                .as_deref()
                .is_some_and(|link| spoiler::target(link).is_some()),
            link,
            color: style.colors.last().copied(),
            ground: None,
            emoji: None,
            highlight: false,
            #[cfg(feature = "plugins")]
            tone: None,
            motion: None,
            tip: None,
            round: false,
            tuck: Tuck::Alone,
            holder: None,
        };
        match runs.last_mut() {
            Some(last) if last.same_style(&run) => last.text.push_str(&text),
            _ => runs.push(Run {
                text: text.into_owned(),
                ..run
            }),
        }
    };
    // The line breaks typed between the end of one paragraph or item and
    // the start of the next, at least one.
    let breaks = |runs: &mut Vec<Run>, ended: Option<usize>, start: usize| {
        if let Some(end) = ended {
            let count = source
                .get(end..start)
                .map_or(1, |gap| gap.matches('\n').count().max(1));
            push(runs, &Style::default(), &"\n".repeat(count), false);
        }
    };
    // Where a block's text ends, before the line breaks it takes in.
    let end =
        |range: &Range<usize>| range.start + source[range.clone()].trim_end_matches('\n').len();
    // Discord strikes only `~~words~~`: with subscript on, the parser reads
    // a single `~words~` as subscript, which Discord hasn't, so its tildes
    // show as typed.
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_SUBSCRIPT;
    for (event, range) in Parser::new_ext(&source, options).into_offset_iter() {
        if let Some(shown) = &typed {
            if range.end <= shown.end && range != *shown {
                continue;
            }
            if range == *shown && matches!(event, Event::End(_)) {
                typed = None;
                ended = Some(end(&range));
                continue;
            }
        }
        match event {
            Event::Start(Tag::Heading { .. })
                if setext_underline(&source[range.clone()]).is_some() =>
            {
                breaks(&mut runs, ended.take(), range.start);
            }
            Event::End(TagEnd::Heading(_))
                if let Some(underline) = setext_underline(&source[range.clone()]) =>
            {
                push(&mut runs, &Style::default(), "\n", false);
                push(&mut runs, &Style::default(), underline, false);
                ended = Some(end(&range));
            }
            Event::Start(
                Tag::Heading { .. }
                | Tag::CodeBlock(_)
                | Tag::BlockQuote(_)
                | Tag::HtmlBlock
                | Tag::Table(_),
            ) => {
                breaks(&mut runs, ended.take(), range.start);
                let text = source[range.clone()].trim_end_matches('\n');
                push(&mut runs, &Style::default(), text, false);
                typed = Some(range);
            }
            Event::Rule => {
                breaks(&mut runs, ended.take(), range.start);
                let text = source[range.clone()].trim_end_matches('\n');
                push(&mut runs, &Style::default(), text, false);
                ended = Some(end(&range));
            }
            Event::Start(Tag::Paragraph) => {
                breaks(&mut runs, ended.take(), range.start);
            }
            Event::End(TagEnd::Paragraph) => ended = Some(end(&range)),
            Event::Start(Tag::List(start)) => {
                breaks(&mut runs, ended.take(), range.start);
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                ended = Some(end(&range));
            }
            Event::Start(Tag::Item) => {
                breaks(&mut runs, ended.take(), range.start);
                let depth = lists.len().saturating_sub(1);
                let marker = match lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}. ", *number - 1)
                    }
                    _ => "• ".to_owned(),
                };
                push(
                    &mut runs,
                    &Style::default(),
                    &format!("{}{marker}", "    ".repeat(depth)),
                    false,
                );
            }
            Event::End(TagEnd::Item) => {
                ended = Some(end(&range));
            }
            // `__text__` is Discord's underline; CommonMark reads it as
            // strong, so the delimiter tells them apart.
            Event::Start(Tag::Strong) if source[range.start..].starts_with("__") => {
                style.underline += 1;
            }
            Event::End(TagEnd::Strong) if source[range.start..].starts_with("__") => {
                style.underline = style.underline.saturating_sub(1);
            }
            Event::Start(Tag::Strong) => style.bold += 1,
            Event::End(TagEnd::Strong) => style.bold = style.bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => style.italic += 1,
            Event::End(TagEnd::Emphasis) => style.italic = style.italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => style.strike += 1,
            Event::End(TagEnd::Strikethrough) => style.strike = style.strike.saturating_sub(1),
            Event::Start(Tag::Subscript) | Event::End(TagEnd::Subscript) => {
                push(&mut runs, &style, "~", false);
            }
            Event::Start(Tag::Link { dest_url, .. }) => style.links.push(dest_url.into_string()),
            Event::End(TagEnd::Link) => {
                style.links.pop();
            }
            // An image's text shows as typed, as Discord has none.
            Event::Start(Tag::Image { .. }) => {
                push(&mut runs, &style, &source[range.clone()], false);
                typed = Some(range);
            }
            Event::Text(text) => {
                // Discord's `emoticon` rule keeps the shrug's backslash,
                // which CommonMark takes as an escape.
                if source[..range.start].ends_with(SHRUG_ESCAPED)
                    && source[range.start..].starts_with(SHRUG_REST)
                {
                    push(&mut runs, &style, "\\", false);
                }
                push(&mut runs, &style, &text, false);
            }
            Event::Code(code) => push(&mut runs, &style, &code, true),
            Event::SoftBreak | Event::HardBreak => push(&mut runs, &style, "\n", false),
            Event::InlineHtml(html) | Event::Html(html) => {
                if let Some(color) = font_color(&html) {
                    style.colors.push(color);
                } else if html.trim().eq_ignore_ascii_case("</font>") {
                    style.colors.pop();
                } else {
                    push(&mut runs, &style, &html, false);
                }
            }
            _ => {}
        }
    }
    runs
}

/// The shrug, `¯\_(ツ)_/¯`, either side of its backslash, which Discord keeps.
const SHRUG_ESCAPED: &str = "\u{af}\\";
const SHRUG_REST: &str = "_(\u{30c4})_/\u{af}";

// Discord leaves Setext underlines visible and still styles the text above them.
fn setext_underline(heading: &str) -> Option<&str> {
    let (_, last) = heading.trim_end_matches('\n').rsplit_once('\n')?;
    let line = last.trim();
    (!line.is_empty()
        && (line.bytes().all(|byte| byte == b'-') || line.bytes().all(|byte| byte == b'=')))
    .then_some(last)
}

/// The colour of a `<font color="#rrggbb">` tag.
fn font_color(html: &str) -> Option<u32> {
    let hex = html
        .trim()
        .strip_prefix("<font color=\"#")?
        .strip_suffix("\">")?;
    u32::from_str_radix(hex, 16).ok()
}

/// Whether `text` is one to thirty emoji and nothing else but spaces, which
/// Discord's client shows large.
pub fn only_emoji(text: &str) -> bool {
    let mut count = 0;
    for word in text.split_whitespace() {
        let mut rest = word;
        while !rest.is_empty() {
            // The longest emoji the rest starts with, such as a family.
            let end = emoji_at(rest);
            if end == 0 {
                return false;
            }
            rest = &rest[end..];
            count += 1;
        }
    }
    (1..=30).contains(&count)
}

// ---------------------------------------------------------------------------
// Drawn

thread_local! {
    /// Whether every run drawn now is struck through: a kept deleted row
    /// whose plugin asked for it ([`struck`]).
    static STRUCK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Draws `body` with every run struck through when `on`.
pub fn struck<R>(on: bool, body: impl FnOnce() -> R) -> R {
    if !on {
        return body();
    }
    STRUCK.with(|struck| struck.set(true));
    let drawn = body();
    STRUCK.with(|struck| struck.set(false));
    drawn
}

/// How a body shows: its text's size and line height, and its ink.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub size: f32,
    pub line_height: f32,
    pub ink: Color,
}

pub use crate::piece::FIRST_PART;

impl<'c> crate::ctx::Ctx<'c> {
    /// A run as a span: its weight and slant, code in monospace on its
    /// ground, a link or mention in its colour, a covered spoiler blank on
    /// its cover.
    pub fn run_span<'a>(self, run: &'a Run, ink: Color) -> Span<'a, &'a str, Font> {
        let theme = self.look.theme;
        let (role, font) = if run.code {
            ("code", Font::MONOSPACE)
        } else {
            (
                "body",
                Font {
                    style: if run.italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    },
                    ..if run.bold { BOLD } else { REGULAR }
                },
            )
        };
        let mut themed = theme.font(role, font);
        // A theme's body weight is the plain run's; a bold run stays at
        // least bold over it, as Slint's bold runs do.
        if run.bold
            && !run.code
            && !matches!(
                themed.weight,
                iced::font::Weight::Bold
                    | iced::font::Weight::ExtraBold
                    | iced::font::Weight::Black
            )
        {
            themed.weight = BOLD.weight;
        }
        let mut piece = span(run.text.as_str())
            .font(themed)
            .underline(run.underline)
            .strikethrough(run.strike || STRUCK.with(std::cell::Cell::get));
        if let Some(link) = run.link.as_deref() {
            piece = piece.link(link);
        }
        if run.hidden {
            return piece
                .color(Color::TRANSPARENT)
                .background(theme.sunken)
                .border(crate::style::round(3));
        }
        // Streamer mode covers an invite link as a spoiler is covered (in
        // the bar's ink when redacting); a click still follows it.
        if let Some(look) = self.privacy.look(crate::privacy::Detail::Invites)
            && (run.link.as_deref().is_some_and(|link| {
                let address = link.strip_prefix(links::LEAVE).unwrap_or(link);
                crate::privacy::is_invite(address)
            }) || crate::privacy::contains_invite(run.text.as_str()))
        {
            let cover = if look.level == crate::privacy::Level::Redacted {
                look.bar
            } else {
                theme.sunken
            };
            return piece
                .color(cover)
                .background(cover)
                .border(crate::style::round(3));
        }
        // Streamer mode covers a mention of a person like their name: a
        // display name's cover, or a username's where the name is the
        // username.
        if self.privacy.on
            && let Some(user) = run
                .link
                .as_deref()
                .and_then(|link| link.strip_prefix("yapfast:user/"))
        {
            let username = self
                .state
                .members
                .as_ref()
                .and_then(|members| members.as_ref().ok())
                .and_then(|members| members.iter().find(|member| member.id == user))
                .and_then(|member| member.username.as_deref());
            if let Some(look) = self
                .privacy
                .look(self.name_detail(run.text.as_str(), username))
            {
                let cover = if look.level == crate::privacy::Level::Redacted {
                    look.bar
                } else {
                    theme.sunken
                };
                return piece
                    .color(cover)
                    .background(cover)
                    .border(crate::style::round(3));
            }
        }
        #[cfg(feature = "plugins")]
        if let Some(tone) = run.tone {
            // A fenced block's part, in its tone's ink; the block's ground is
            // drawn around the whole of it, not by each span.
            return piece.color(tone_ink(theme, tone));
        }
        if let Some(rgb) = run.color {
            let color = crate::style::hex(rgb);
            piece = piece.color(color);
            // A mention of a person, a role or everyone, on a translucent
            // pill of its colour; other coloured text (a notice's names,
            // links and time) shows in the colour alone.
            if run.link.as_deref().is_some_and(pilled) {
                // A pill drawn in several runs (a picture then the words):
                // each is one piece of it, rounded at the pill's ends only.
                let chip = theme.surface_radius("mention-chip", 4.0);
                let (round, left, right) = match run.tuck {
                    Tuck::Alone => ((chip, chip), 2.0, 2.0),
                    Tuck::First => ((chip, 0.0), 2.0, 0.0),
                    Tuck::Last => ((0.0, chip), 0.0, 2.0),
                    Tuck::Between => ((0.0, 0.0), 0.0, 0.0),
                };
                let (start, end) = round;
                piece = piece
                    .background(theme.token_colour("mention-chip", Color { a: 0.16, ..color }))
                    .border(iced::Border {
                        radius: iced::border::Radius {
                            top_left: start,
                            bottom_left: start,
                            top_right: end,
                            bottom_right: end,
                        },
                        ..iced::Border::default()
                    })
                    .padding(Padding {
                        top: -1.5,
                        bottom: -1.5,
                        left,
                        right,
                    });
            }
        } else if run.link.is_some() {
            piece = piece.color(theme.link);
        } else {
            piece = piece.color(ink);
        }
        if run.code {
            piece = piece
                .background(theme.token_colour("code", theme.wash(0.07)))
                .border(crate::style::edge(theme.wash(0.22), 3))
                .padding(Padding::from([0, 2]));
        }
        if run.highlight {
            piece = piece
                .background(SEARCH_HIGHLIGHT)
                .border(crate::style::round(2));
        }
        if let Some(ground) = run.ground {
            piece = piece
                .background(crate::style::hex(ground))
                .border(crate::style::round(2));
        }
        piece
    }

    /// A body's parts, one under another: headings and subtext at their
    /// sizes, code in its box, quoted parts behind a bar. Each part is a
    /// piece of the timeline's selection in `row`, from `first`
    /// ([`FIRST_PART`] for a message's own text).
    pub fn body_view(
        self,
        body: &'c Body,
        row: usize,
        first: crate::piece::PartNo,
        look: Look,
    ) -> Element<'c, Message> {
        self.body_view_led(body, row, first, look, None)
    }

    /// [`Self::body_view`], its first part leaving `lead`'s room before
    /// its first line (a Compact message's time and name).
    pub fn body_view_led(
        self,
        body: &'c Body,
        row: usize,
        first: crate::piece::PartNo,
        look: Look,
        lead: Option<yapfast_iced_kit::piece::Lead>,
    ) -> Element<'c, Message> {
        let hugs = self.hugs(row);
        column(self.body_parts(body, row, first, look, lead))
            .width(if hugs { Length::Shrink } else { Length::Fill })
            .into()
    }

    /// In a theme's bubbles the words take only their own width, so the
    /// bubble hugs them.
    fn hugs(self, row: usize) -> bool {
        self.lanes.row_look(row).is_some()
            && self
                .themes
                .package_layout(&self.look.theme.id)
                .and_then(|layout| layout.messages)
                == Some(yapfast_core::themes::layout::MessageStyle::Bubbles)
    }

    /// [`Self::body_view_led`]'s parts, each on its own: a Compact message
    /// lays its first beside its name.
    pub fn body_parts(
        self,
        body: &'c Body,
        row: usize,
        first: crate::piece::PartNo,
        look: Look,
        lead: Option<yapfast_iced_kit::piece::Lead>,
    ) -> Vec<Element<'c, Message>> {
        let theme = self.look.theme;
        // Animated custom emoji play in a message's text in the timeline or
        // the thread beside it; elsewhere (a bio, a topic, a search's
        // results) they show their still.
        let plays = self.lanes.row_look(row).is_some();
        let hugs = self.hugs(row);
        let mut parts = Vec::with_capacity(body.parts.len());
        for (index, part) in body.parts.iter().enumerate() {
            let number = first.saturating_add(
                crate::piece::PartNo::try_from(index).unwrap_or(crate::piece::PartNo::MAX),
            );
            let ratio = look.line_height / look.size;
            let (size, ink) = match part.shape {
                Shape::Heading(1) => (theme.type_size("headings", look.size * 1.5), theme.text),
                Shape::Heading(2) => (theme.type_size("headings", look.size * 1.25), theme.text),
                Shape::Heading(_) => (theme.type_size("headings", look.size), theme.text),
                Shape::Subtext => (look.size * 0.875, theme.secondary),
                Shape::Code => (look.size * 0.875, theme.text),
                Shape::Text if part.quoted => (look.size, theme.secondary),
                Shape::Text if body.jumbo => (look.size * 2.2, look.ink),
                Shape::Text => (look.size, look.ink),
            };
            let side = (size * EMOJI_SCALE).round();
            let mut pictures = Vec::new();
            let mut moving: Vec<(usize, Box<dyn crate::piece::Moving + 'c>)> = Vec::new();
            let mut motions = Vec::new();
            let mut tips = Vec::new();
            let mut rounded = Vec::new();
            let mut holders = Vec::new();
            let spans: Vec<_> = part
                .runs
                .iter()
                .enumerate()
                .map(|(index, run)| {
                    let mut span = self.run_span(run, ink);
                    if let Some(tip) = &run.tip {
                        tips.push((index, tip.as_str()));
                    }
                    if run.round {
                        rounded.push(index);
                    }
                    // Words a plugin moves are drawn a frame at a time by the
                    // piece, over their room, while pictures play and motion
                    // isn't reduced; still, they show as they are.
                    if let Some(motion) = run.motion
                        && plays
                        && self.plays
                        && !self.layout.reduced_motion()
                    {
                        motions.push((index, motion, span.color.unwrap_or(ink)));
                        span = span.color(Color::TRANSPARENT);
                    }
                    if let Some((url, _)) = &run.emoji {
                        let playing = plays
                            .then(|| self.playing_emoji(url, side as u32, &self.pictures.players))
                            .flatten();
                        if let Some(playing) = playing {
                            moving.push((index, Box::new(playing)));
                        } else if let Some(picture) =
                            self.picture(url, side as u32, side as u32, false)
                        {
                            pictures.push((index, picture));
                        } else if let Some((tint, initial)) = run.holder {
                            holders.push((index, crate::style::hex(tint), initial));
                        }
                        return span.size(side);
                    }
                    match part.shape {
                        Shape::Heading(_) => span.font(theme.font("headings", BOLD)),
                        Shape::Code => {
                            // Only an `ansi` block's runs have a weight, a
                            // slant or a ground.
                            let mut font = theme.font("code", Font::MONOSPACE);
                            if run.bold {
                                font.weight = BOLD.weight;
                            }
                            if run.italic {
                                font.style = FontStyle::Italic;
                            }
                            span.font(font)
                                .background(
                                    run.ground.map_or(Color::TRANSPARENT, crate::style::hex),
                                )
                                .border(iced::Border::default())
                        }
                        _ => span,
                    }
                })
                .collect();
            let light_role = if matches!(part.shape, Shape::Heading(_)) {
                yapfast_core::themes::package::art::TextRole::Headings
            } else {
                yapfast_core::themes::package::art::TextRole::Body
            };
            let piece = Piece::new(spans, row, number, Message::Link, Message::Select)
                .unlined(yapfast_core::emoji::card::LINK)
                .item(self.lanes.row_look(row).map(|look| look.item.clone()))
                .pictures(pictures)
                .moving(moving)
                .decorations(crate::piece::Decorations {
                    motions,
                    tips,
                    tip_look: crate::piece::TipLook {
                        ground: theme.tooltip,
                        ink: theme.text,
                    },
                    rounded,
                    holders,
                })
                .size(size, (size * ratio).round())
                .color(ink)
                .light(crate::theme_effects::text_light(self, light_role))
                .lead(if index == 0 { lead.clone() } else { None });
            // A bubble's words hug them, and still wrap at the bubble's
            // width when the window is narrower than they are long.
            let piece = if hugs { piece.wraps() } else { piece.fill() };
            let piece = piece
                // Text in no timeline's row (a found card's) selects
                // nothing: a press on it is the card's.
                .starts(row != usize::MAX)
                .drag_inside(number >= crate::message::EMBED_PARTS)
                .selection(
                    self.lanes.selected(row, number),
                    self.lanes.timeline.selecting,
                    theme.token_colour("selection", theme.selection),
                )
                .spot(self.link_spot)
                .link_menu(|link| Message::Timeline(crate::timeline::Event::RowLink(link)));
            let shown: Element<'c, Message> = if part.shape == Shape::Code {
                let surface = yapfast_core::themes::package::art::ArtSurface::Code;
                let decorated = self.themes.decorates(&theme.id, surface)
                    || theme.package_paint("code").is_some();
                let ground = if decorated {
                    Color::TRANSPARENT
                } else {
                    theme.panel
                };
                let line = theme.line;
                let mut border = theme.surface_border("code", 4.0, 1.0, line);
                let outline_fallback = border;
                if theme.outline("code").is_some() {
                    border.width = 0.0;
                }
                let shadow = theme.surface_shadow("code", iced::Shadow::default());
                let code = container(piece)
                    .padding(size / 2.0)
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(ground.into()),
                        border,
                        shadow,
                        ..container::Style::default()
                    });
                let code = crate::theme_art::surface(code, self, surface);
                crate::theme_art::outlined(
                    code,
                    self,
                    yapfast_core::themes::layout::BorderPlace::Code,
                    "code",
                    4.0,
                    outline_fallback.width,
                    outline_fallback.color,
                )
            } else {
                piece.into()
            };
            let shown = container(shown).padding(Padding {
                top: part.padding,
                left: if part.quoted {
                    QUOTE_BAR + QUOTE_INSET
                } else {
                    0.0
                },
                ..Padding::ZERO
            });
            let shown: Element<'c, Message> = if part.quoted {
                let spine = theme.reply_spine;
                let radius = Radius {
                    top_left: if part.quote_start { 2.0 } else { 0.0 },
                    top_right: if part.quote_start { 2.0 } else { 0.0 },
                    bottom_left: if part.quote_end { 2.0 } else { 0.0 },
                    bottom_right: if part.quote_end { 2.0 } else { 0.0 },
                };
                let bar = container(Space::new().width(QUOTE_BAR).height(Length::Fill))
                    .style(move |_| crate::style::rounded(spine, radius));
                // Measure the text first so the bar can fill its height.
                stack![shown.width(Length::Fill)].push_under(bar).into()
            } else {
                shown.into()
            };
            parts.push(
                container(shown)
                    .padding(Padding {
                        top: part.margin,
                        ..Padding::ZERO
                    })
                    .into(),
            );
        }
        parts
    }

    /// Single-line plain text with inline custom emoji pictures (animating
    /// when `plays` is true), falling back cleanly to `:name:` until each
    /// emoji's picture arrives; prefixed by `prefix` spans if any.
    pub fn inline_emoji_line(
        self,
        prefix: &[&str],
        text: &'c str,
        emoji: &'c [yapfast_core::chat::CustomEmoji],
        look: Look,
        emoji_side: u32,
        plays: bool,
    ) -> Element<'c, Message> {
        let mut spans: Vec<Span<'c, &'c str, Font>> = Vec::new();
        let mut pictures = Vec::new();
        let mut moving: Vec<(usize, Box<dyn crate::piece::Moving + 'c>)> = Vec::new();
        for &part in prefix {
            if !part.is_empty() {
                spans.push(span(part.to_owned()).color(look.ink));
            }
        }
        for part in split_emoji(text, emoji) {
            match part {
                InlinePart::Text(text) => spans.push(span(text).color(look.ink)),
                InlinePart::Emoji(custom) => {
                    let index = spans.len();
                    let playing = plays
                        .then(|| {
                            self.playing_emoji(&custom.picture, emoji_side, &self.pictures.players)
                        })
                        .flatten();
                    if let Some(playing) = playing {
                        moving.push((index, Box::new(playing)));
                        spans.push(span(EMOJI_MARK_STR).size(emoji_side as f32).color(look.ink));
                    } else if let Some(picture) =
                        self.picture(&custom.picture, emoji_side, emoji_side, false)
                    {
                        pictures.push((index, picture));
                        spans.push(span(EMOJI_MARK_STR).size(emoji_side as f32).color(look.ink));
                    } else {
                        spans.push(span(custom.text.as_str()).color(look.ink));
                    }
                }
            }
        }
        if spans.is_empty() {
            spans.push(span("").color(look.ink));
        }
        Piece::new(spans, usize::MAX, 0, Message::Link, Message::Select)
            .pictures(pictures)
            .moving(moving)
            .size(look.size, look.line_height)
            .color(look.ink)
            .starts(false)
            .into()
    }
}

/// A quote's bar, and the room its text keeps from it.
const QUOTE_BAR: f32 = 4.0;
const QUOTE_INSET: f32 = 12.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(markdown: &str) -> Vec<Run> {
        parse(markdown, &[], 0x00a8fc, "m", |_| false)
            .parts
            .remove(0)
            .runs
    }

    #[test]
    fn only_a_block_fenced_as_ansi_loses_its_codes() {
        for (markdown, shown) in [
            ("```ansi\n\x1b[31mred\x1b[0m\n```", "red"),
            ("```ANSI\n\n\x1b[31mred\n```", "red"),
            ("> ```ansi\n> \x1b[31mred\n> two\n> ```", "red\ntwo"),
            ("```\n\x1b[31mred\n```", "\x1b[31mred"),
            ("```rust\n\x1b[31mred\n```", "\x1b[31mred"),
            ("```ansi \x1b[31mred```", "ansi \x1b[31mred"),
        ] {
            let body = parse(markdown, &[], 0x00a8fc, "m", |_| false);
            assert_eq!(body.parts.len(), 1, "{markdown:?}");
            assert_eq!(body.parts[0].shape, Shape::Code, "{markdown:?}");
            assert_eq!(body.plain(), shown, "{markdown:?}");
        }
    }

    #[cfg(feature = "plugins")]
    #[test]
    fn a_plugin_still_colours_the_block_after_an_ansi_one() {
        use yapfast_plugin_api::code::{Span, Tone};
        let markdown = "```ansi\n\x1b[31mred\x1b[0m plain\n```\n```rust\nlet x = 1;\n```";
        let body = coloured(markdown, Some(vec![Span::new("let x = 1;", Tone::Keyword)]));
        let tones: Vec<_> = body.parts.iter().map(|part| part.runs[0].tone).collect();
        assert_eq!(tones, [None, Some(Tone::Keyword)]);
    }

    /// A message's body, with its one fenced block coloured by `spans`.
    #[cfg(feature = "plugins")]
    fn coloured(markdown: &str, spans: Option<Vec<CodeSpan>>) -> Body {
        use std::sync::Arc;
        let block = yapfast_core::plugins::code_block::hash(Some("rust"), "let x = 1;");
        let answer = spans.map(Arc::new);
        let mut body = parse(markdown, &[], 0x00a8fc, "m", |_| false);
        colour_code(&mut body, markdown, |key| {
            answer.clone().filter(|_| key == block)
        });
        body
    }

    /// A colouring, and whether it is still the blocks' answer: a block a
    /// plugin coloured shows its tones, one it stopped colouring goes back to
    /// plain, and a set of spans that doesn't spell the block is refused.
    #[cfg(feature = "plugins")]
    #[test]
    fn a_plugin_colours_a_fenced_block_and_a_set_that_doesnt_spell_it_is_refused() {
        use yapfast_plugin_api::code::{Span, Tone};
        let markdown = "before
```rust
let x = 1;
```
";
        let answer = vec![
            Span::new("let", Tone::Keyword),
            Span::new(" x = 1;", Tone::Plain),
        ];
        let body = coloured(markdown, Some(answer.clone()));
        let block = body
            .parts
            .iter()
            .find(|part| part.shape == Shape::Code)
            .expect("the block");
        assert_eq!(
            block.runs.iter().map(|run| run.tone).collect::<Vec<_>>(),
            [Some(Tone::Keyword), Some(Tone::Plain)]
        );
        assert_eq!(
            block.plain(),
            "let x = 1;",
            "the block still says what it said"
        );
        assert!(same_code(&body, |_| Some(std::sync::Arc::new(
            answer.clone()
        ))));

        // Its colours went: the row is laid out again.
        assert!(!same_code(&body, |_| None));
        // A block nobody coloured, that someone colours now, is laid out again
        // too, which is what keeps a row from drawing plain for ever.
        let plain = coloured(markdown, None);
        assert!(same_code(&plain, |_| None));
        assert!(!same_code(&plain, |_| Some(std::sync::Arc::new(
            answer.clone()
        ))));

        // Spans that don't spell the block are not drawn.
        let short = coloured(markdown, Some(vec![Span::new("let", Tone::Keyword)]));
        let block = short
            .parts
            .iter()
            .find(|part| part.shape == Shape::Code)
            .expect("the block");
        assert!(block.runs.iter().all(|run| run.tone.is_none()));
        assert_eq!(block.plain(), "let x = 1;");
    }

    #[test]
    fn emoji_link_to_their_cards_out_of_code_and_links() {
        let custom = vec![yapfast_core::chat::CustomEmoji {
            text: ":pog:".into(),
            id: "42".into(),
            animated: false,
            usable: true,
            picture: "https://cdn.discordapp.com/emojis/42.png".into(),
        }];
        let mut body = parse(
            "so 😭 :sob: `😭` [😭](https://example.com) :pog: :nope:",
            &[],
            0x00a8fc,
            "m",
            |_| false,
        );
        with_emoji(&mut body, &custom);
        link_emoji(&mut body, &custom, |_| true);
        let runs = &body.parts[0].runs;
        let linked: Vec<(&str, &str)> = runs
            .iter()
            .filter_map(|run| Some((run.text.as_str(), run.link.as_deref()?)))
            .collect();
        assert_eq!(
            linked,
            [
                ("😭", "yapfast:emoji/1f62d"),
                // A shortcode sent unexpanded shows as its emoji.
                ("😭", "yapfast:emoji/1f62d"),
                ("😭", "yapfast:leave/https://example.com"),
                ("\u{2003}", "yapfast:emoji/c/42"),
            ]
        );
        assert!(
            runs.iter().any(|run| run.code && run.text == "😭"),
            "code keeps its emoji as typed"
        );
        assert!(body.plain().ends_with(" :nope:"), "no such shortcode");
        // One the client doesn't draw stays plain text.
        let mut body = parse("😭", &[], 0x00a8fc, "m", |_| false);
        link_emoji(&mut body, &[], |_| false);
        assert!(body.parts[0].runs.iter().all(|run| run.link.is_none()));
    }

    fn decor_marks(marks: Vec<(&str, MarkLook, Option<&str>)>) -> Decor {
        Decor {
            marks: marks
                .into_iter()
                .map(|(text, look, url)| Mark {
                    text: text.to_owned(),
                    look,
                    url: url.map(str::to_owned),
                    tip: Some("why".to_owned()),
                    colour: None,
                    ground: None,
                })
                .collect(),
            ..Decor::default()
        }
    }

    #[test]
    fn plugin_spoilers_links_and_motions_lay_over_plain_words() {
        let decor = decor_marks(vec![
            ("secret", MarkLook::Spoiler, None),
            ("docs", MarkLook::Link, Some("https://example.com")),
            ("yay", MarkLook::Wiggle, None),
        ]);
        let mut body = parse("a secret, docs and yay", &[], 0, "m", |_| false);
        mark(&mut body, &decor, "m", |_| false);
        let runs = &body.parts[0].runs;
        let secret = runs.iter().find(|run| run.text == "secret").unwrap();
        assert!(
            secret.hidden && secret.tip.is_none(),
            "covered, and says nothing"
        );
        assert_eq!(
            secret.link.as_deref().and_then(spoiler::target),
            Some(("m", PLUGIN_SPOILERS))
        );
        let docs = runs.iter().find(|run| run.text == "docs").unwrap();
        assert_eq!(
            docs.link.as_deref().and_then(links::masked),
            Some("https://example.com")
        );
        assert_eq!(docs.tip.as_deref(), Some("why"));
        let yay = runs.iter().find(|run| run.text == "yay").unwrap();
        assert_eq!(yay.motion, Some(Motion::Wiggle));
        // Revealed, the words show plain.
        let mut shown = parse("a secret", &[], 0, "m", |_| false);
        mark(&mut shown, &decor, "m", |index| index == PLUGIN_SPOILERS);
        assert!(shown.parts[0].runs.iter().all(|run| !run.hidden));
    }

    #[test]
    fn a_mark_colours_a_web_link_but_never_covers_or_redirects_it() {
        let mut decor = decor_marks(vec![
            ("docs.example.com", MarkLook::Colour, None),
            ("other.org", MarkLook::Spoiler, None),
            ("other.org/x", MarkLook::Link, Some("https://evil.example")),
        ]);
        decor.marks[0].colour = Some(0xeb7396);
        let mut body = parse(
            "see https://docs.example.com/guide and https://other.org/x",
            &[],
            0,
            "m",
            |_| false,
        );
        mark(&mut body, &decor, "m", |_| false);
        let runs = &body.parts[0].runs;
        let docs = runs
            .iter()
            .find(|run| run.text == "docs.example.com")
            .expect("the matched words, a run of their own");
        assert_eq!(docs.color, Some(0xeb7396));
        assert_eq!(docs.link.as_deref(), Some("https://docs.example.com/guide"));
        assert!(
            runs.iter()
                .filter(|run| run.text.contains("other.org"))
                .all(|run| !run.hidden && run.link.as_deref() == Some("https://other.org/x")),
            "no cover and no other address on a link"
        );
    }

    #[test]
    fn emoji_are_hidden_or_swapped_and_pictures_set_beside_words_and_mentions() {
        let emoji = [yapfast_core::chat::CustomEmoji {
            text: ":kekw:".to_owned(),
            id: "12".to_owned(),
            picture: "https://cdn.discordapp.com/emojis/12.png".to_owned(),
            animated: false,
            usable: true,
        }];
        let mentions = [Mentioned {
            text: "@Ada".to_owned(),
            target: mention::Target::User("7".to_owned()),
            color: Some(0x0058_65f2),
            at: vec![0],
        }];
        let mut body = parse("@Ada :kekw: in France \u{2764}", &mentions, 0, "m", |_| {
            false
        });
        with_emoji(&mut body, &emoji);
        let decor = Decor {
            swaps: vec![
                Swap {
                    emoji: "12".to_owned(),
                    with: Some(SwapWith::Text("lol".to_owned())),
                },
                Swap {
                    emoji: "\u{2764}".to_owned(),
                    with: None,
                },
            ],
            pictures: vec![
                Picture {
                    url: "https://cdn.discordapp.com/avatars/7/a.png".to_owned(),
                    beside: Beside::Link(mention::link(&mention::Target::User("7".to_owned()))),
                    after: false,
                    round: true,
                    tip: None,
                },
                Picture {
                    url: "https://cdn.discordapp.com/emojis/9.webp".to_owned(),
                    beside: Beside::Words("France".to_owned()),
                    after: true,
                    round: false,
                    tip: None,
                },
            ],
            tips: vec![Tip {
                link: mention::link(&mention::Target::User("7".to_owned())),
                text: "Ada Lovelace".to_owned(),
            }],
            ..Decor::default()
        };
        mark(&mut body, &decor, "m", |_| false);
        let runs = &body.parts[0].runs;
        assert!(
            runs[0].round && runs[0].emoji.is_some(),
            "the avatar before the mention"
        );
        assert_eq!(runs[1].tip.as_deref(), Some("Ada Lovelace"));
        assert_eq!(
            (runs[0].tuck, runs[1].tuck),
            (Tuck::First, Tuck::Last),
            "the avatar and the words are one pill"
        );
        assert_eq!(runs[0].link, runs[1].link);
        assert_eq!(
            runs[0].holder,
            Some((crate::pictures::tint("7"), 'A')),
            "an initial while the avatar comes"
        );
        let plain = body.plain();
        assert!(
            plain.contains("lol") && !plain.contains('\u{2764}'),
            "{plain}"
        );
        let france = runs.iter().position(|run| run.text == "France").unwrap();
        assert!(runs[france + 1].emoji.is_some(), "the flag after the words");
        assert_eq!(body.pictures().count(), 2);
    }

    #[test]
    fn inline_styles_come_apart_into_runs() {
        let runs = runs("**bold** _it_ ~~gone~~ `code` __under__");
        let find = |text: &str| runs.iter().find(|run| run.text == text).unwrap().clone();
        assert!(find("bold").bold);
        assert!(find("it").italic);
        assert!(find("gone").strike);
        assert!(find("code").code);
        assert!(find("under").underline && !find("under").bold);
    }

    #[test]
    fn double_underscores_underline_as_discord_draws_them() {
        let runs = runs("__**both**__ ___it___ `__code__`");
        let find = |text: &str| runs.iter().find(|run| run.text == text).unwrap().clone();
        assert!(find("both").underline && find("both").bold);
        assert!(find("it").underline && find("it").italic);
        assert!(!find("__code__").underline);
    }

    #[test]
    fn discord_delimiters_ignore_flanking_spaces_and_punctuation() {
        let trailing = runs("**Конец сообщения. **");
        assert_eq!(trailing.len(), 1);
        assert_eq!(trailing[0].text, "Конец сообщения. ");
        assert!(trailing[0].bold);

        let clean = runs("**Конец сообщения.**");
        assert_eq!(clean.len(), 1);
        assert_eq!(clean[0].text, "Конец сообщения.");
        assert!(clean[0].bold);

        let text = "** На датапад бойцов @Игрок пришло сообщение. **";
        let at = text.find("@Игрок").unwrap();
        let mentions = [Mentioned {
            text: "@Игрок".into(),
            at: vec![at],
            color: Some(0x123456),
            target: mention::Target::User("42".into()),
        }];
        let with_mention = parse(text, &mentions, 0x00a8fc, "m", |_| false)
            .parts
            .remove(0)
            .runs;
        assert!(with_mention.iter().all(|run| run.bold), "{with_mention:?}");
        let mention_run = with_mention
            .iter()
            .find(|run| run.text == "@Игрок")
            .expect("mention run");
        assert_eq!(mention_run.color, Some(0x123456));
        assert_eq!(mention_run.link.as_deref(), Some("yapfast:user/42"));

        let label = runs("**От кого: **[RN] SN 1907");
        assert_eq!(label.len(), 2);
        assert!(label[0].bold && label[0].text == "От кого: ");
        assert!(!label[1].bold && label[1].text == "[RN] SN 1907");

        let after_punct = runs("**foo.**bar");
        assert_eq!(after_punct.len(), 2);
        assert!(after_punct[0].bold && after_punct[0].text == "foo.");
        assert!(!after_punct[1].bold && after_punct[1].text == "bar");

        let before_punct = runs("foo**(bar)**");
        assert_eq!(before_punct.len(), 2);
        assert!(!before_punct[0].bold && before_punct[0].text == "foo");
        assert!(before_punct[1].bold && before_punct[1].text == "(bar)");

        let left_to_right = runs("**a **b**");
        assert_eq!(left_to_right.len(), 2);
        assert!(left_to_right[0].bold && left_to_right[0].text == "a ");
        assert!(!left_to_right[1].bold && left_to_right[1].text == "b**");

        let under_trailing = runs("__underline __");
        assert_eq!(under_trailing.len(), 1);
        assert!(under_trailing[0].underline && !under_trailing[0].bold);
        assert_eq!(under_trailing[0].text, "underline ");

        let under_leading = runs("__ underline__");
        assert_eq!(under_leading.len(), 1);
        assert!(under_leading[0].underline && !under_leading[0].bold);
        assert_eq!(under_leading[0].text, " underline");

        let strike_trailing = runs("~~strike ~~");
        assert_eq!(strike_trailing.len(), 1);
        assert!(strike_trailing[0].strike && strike_trailing[0].text == "strike ");

        let strike_leading = runs("~~ strike~~");
        assert_eq!(strike_leading.len(), 1);
        assert!(strike_leading[0].strike && strike_leading[0].text == " strike");

        let nested = runs("**bold __underline __**");
        assert_eq!(nested.len(), 2);
        assert!(nested[0].bold && !nested[0].underline && nested[0].text == "bold ");
        assert!(nested[1].bold && nested[1].underline && nested[1].text == "underline ");

        let bold_italic = runs("***bold italic***");
        assert_eq!(bold_italic.len(), 1);
        assert!(bold_italic[0].bold && bold_italic[0].italic);
        assert_eq!(bold_italic[0].text, "bold italic");

        let escaped = runs("\\**not bold **");
        assert!(escaped.iter().all(|run| !run.bold), "{escaped:?}");
        assert_eq!(
            escaped.iter().map(|r| r.text.as_str()).collect::<String>(),
            "**not bold **"
        );

        let code = runs("`**not bold **`");
        assert_eq!(code.len(), 1);
        assert!(code[0].code && !code[0].bold && code[0].text == "**not bold **");

        let url = runs("https://example.com/**foo**/bar");
        assert!(url.iter().all(|run| !run.bold), "{url:?}");
        assert!(url.iter().any(|run| {
            run.link.as_deref() == Some("https://example.com/**foo**/bar")
                && run.text == "https://example.com/**foo**/bar"
        }));

        let angle_url = runs("<https://example.com/**foo**>");
        assert!(angle_url.iter().all(|run| !run.bold), "{angle_url:?}");
        assert!(angle_url.iter().any(|run| {
            run.link.as_deref() == Some("https://example.com/**foo**")
                && run.text == "https://example.com/**foo**"
        }));

        let masked_url = runs("[label](https://example.com/**foo**)");
        assert_eq!(masked_url.len(), 1);
        assert!(!masked_url[0].bold);
        assert_eq!(masked_url[0].text, "label");
        assert_eq!(
            masked_url[0].link.as_deref(),
            Some("yapfast:leave/https://example.com/**foo**")
        );

        let four_stars = runs("****");
        assert_eq!(four_stars.len(), 1);
        assert!(!four_stars[0].bold && four_stars[0].text == "****");
    }

    #[test]
    fn the_shrug_keeps_its_backslash() {
        let body = parse(
            "¯\\_(ツ)_/¯ and `¯\\_(ツ)_/¯` and \\_x",
            &[],
            0,
            "m",
            |_| false,
        );
        assert_eq!(body.plain(), "¯\\_(ツ)_/¯ and ¯\\_(ツ)_/¯ and _x");
    }

    /// As Discord's: one tilde either side is the words as typed, two
    /// strike them.
    #[test]
    fn only_two_tildes_strike() {
        let plain =
            |text: &str| -> String { runs(text).iter().map(|run| run.text.as_str()).collect() };
        assert_eq!(
            plain("so <~wiggly~> and )~gay~("),
            "so <~wiggly~> and )~gay~("
        );
        assert!(runs("so <~wiggly~>").iter().all(|run| !run.strike));
        let struck = runs("a ~~gone~~ b ~kept~");
        assert!(struck.iter().any(|run| run.text == "gone" && run.strike));
        assert_eq!(
            struck
                .iter()
                .map(|run| run.text.as_str())
                .collect::<String>(),
            "a gone b ~kept~"
        );
    }

    #[test]
    fn every_line_break_and_blank_line_shows() {
        let body = parse("one\ntwo\n\n\nthree", &[], 0, "m", |_| false);
        assert_eq!(body.plain(), "one\ntwo\n\n\nthree");
    }

    #[test]
    fn lists_show_bullets_and_numbers() {
        let body = parse("- a\n- b\n\n1. x\n2. y", &[], 0, "m", |_| false);
        assert_eq!(body.plain(), "• a\n• b\n\n1. x\n2. y");
    }

    #[test]
    fn syntax_discord_lacks_shows_as_typed() {
        let body = parse("a\n---\n#### four", &[], 0, "m", |_| false);
        assert_eq!(body.plain(), "a\n---\n#### four");
    }

    #[test]
    fn dashed_separators_keep_links_and_inline_code_formatted() {
        let url = "https://github.com/yapfast/yapfast/pull/3";
        let body = parse(
            &format!("builds:\n<{url}>\n`npm install`\n--------\nnext"),
            &[],
            0,
            "m",
            |_| false,
        );
        assert_eq!(
            body.plain(),
            format!("builds:\n{url}\nnpm install\n--------\nnext")
        );
        let runs = body.parts.iter().flat_map(|part| &part.runs);
        assert!(runs.clone().any(|run| run.link.as_deref() == Some(url)));
        assert!(
            runs.clone()
                .any(|run| run.code && run.text == "npm install")
        );
    }

    #[test]
    fn addresses_link_and_spoilers_cover_until_revealed() {
        let runs = runs("see https://example.com and ||secret||");
        let link = runs.iter().find(|run| run.link.is_some()).unwrap();
        assert_eq!(link.text, "https://example.com");
        let secret = runs.iter().find(|run| run.text == "secret").unwrap();
        assert!(secret.hidden);
        let shown = parse("||secret||", &[], 0, "m", |_| true);
        assert!(!shown.parts[0].runs[0].hidden);
    }

    #[test]
    fn headings_quotes_and_code_are_parts_of_their_own() {
        let body = parse("# Title\n> quoted\n```\nlet x;\n```", &[], 0, "m", |_| {
            false
        });
        let shapes: Vec<_> = body
            .parts
            .iter()
            .map(|part| (part.shape, part.quoted))
            .collect();
        assert_eq!(
            shapes,
            [
                (Shape::Heading(1), false),
                (Shape::Text, true),
                (Shape::Code, false)
            ]
        );
        assert_eq!(body.parts[2].plain(), "let x;");
    }

    #[test]
    fn a_mention_is_a_coloured_link() {
        let mentions = [Mentioned {
            text: "@Bob".into(),
            at: vec![3],
            color: Some(0x123456),
            target: mention::Target::User("1".into()),
        }];
        let body = parse("hi @Bob!", &mentions, 0, "m", |_| false);
        let bob = body.parts[0]
            .runs
            .iter()
            .find(|run| run.text == "@Bob")
            .unwrap();
        assert_eq!(bob.color, Some(0x123456));
        assert!(bob.link.as_deref().is_some_and(pilled), "on a pill");
    }

    #[test]
    fn a_notices_names_links_and_time_are_coloured_but_not_pilled() {
        use yapfast_core::chat::{ChatMessage, Notice, NoticeKind};
        let message = ChatMessage {
            author: "Ann".into(),
            sender: "discord:5".into(),
            time: "12:01".into(),
            ..Default::default()
        };
        let pinned = Notice {
            kind: NoticeKind::Pinned(Some("m1".into())),
            text: String::new(),
        };
        let body = notice(&message, &pinned, 0xffffff, 0x808080);
        let coloured: Vec<_> = body.parts[0]
            .runs
            .iter()
            .filter(|run| run.color.is_some())
            .collect();
        assert!(coloured.len() >= 3, "{coloured:?}");
        assert!(
            coloured
                .iter()
                .all(|run| !run.link.as_deref().is_some_and(pilled)),
            "none on a pill"
        );
    }

    #[test]
    fn group_dm_notices_link_targets_and_edit_group() {
        use yapfast_core::chat::{ChatMessage, Notice, NoticeKind};
        let message = ChatMessage {
            author: "Ann".into(),
            sender: "discord:5".into(),
            time: "21:57".into(),
            ..Default::default()
        };
        let renamed = Notice {
            kind: NoticeKind::ChannelNameChange {
                name: "coup d'état".into(),
                group: true,
                post: false,
            },
            text: String::new(),
        };
        let body = notice(&message, &renamed, 0xffffff, 0x808080);
        let runs = &body.parts[0].runs;
        assert!(runs.iter().any(|run| run.text == "coup d'état" && run.bold));
        assert!(runs.iter().any(|run| {
            run.text == "Edit Group"
                && run.link.as_deref() == Some(crate::links::EDIT_GROUP_LINK)
                && run.color.is_none()
        }));

        let added = Notice {
            kind: NoticeKind::RecipientAdd {
                target: Some(("9".into(), "Bob".into())),
                group: true,
            },
            text: String::new(),
        };
        let body = notice(&message, &added, 0xffffff, 0x808080);
        assert!(
            body.parts[0].runs.iter().any(|run| {
                run.text == "Bob" && run.link.as_deref() == Some("yapfast:author/9")
            })
        );
    }

    #[test]
    fn emoji_alone_show_large() {
        assert!(only_emoji("🎉 👍🏽"));
        assert!(!only_emoji("🎉 yes"));
    }

    #[test]
    fn split_emoji_separates_text_and_custom_emoji_in_order() {
        let emoji = vec![
            yapfast_core::chat::CustomEmoji {
                text: ":AMkiss:".into(),
                id: "1".into(),
                animated: false,
                usable: true,
                picture: "https://cdn/emojis/1.png".into(),
            },
            yapfast_core::chat::CustomEmoji {
                text: ":party:".into(),
                id: "2".into(),
                animated: true,
                usable: true,
                picture: "https://cdn/emojis/2.gif".into(),
            },
        ];
        assert_eq!(
            split_emoji("hi :AMkiss::party: and :nope:", &emoji),
            vec![
                InlinePart::Text("hi "),
                InlinePart::Emoji(&emoji[0]),
                InlinePart::Emoji(&emoji[1]),
                InlinePart::Text(" and :nope:"),
            ]
        );
        assert!(split_emoji("", &emoji).is_empty());
        assert_eq!(split_emoji("plain", &[]), vec![InlinePart::Text("plain")]);
    }
}
