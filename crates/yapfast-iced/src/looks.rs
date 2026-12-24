//! What people wear: the member list's lines with their group headings,
//! display name styles' fonts and colours, and the animated pictures of
//! decorations and nameplates; the chips a name wears beside it (server
//! tag, APP) are at the end.

use std::sync::Arc;

use crate::{
    app::Message,
    fonts::BOLD,
    style::{BLURPLE, faded, hex, rounded},
    widgets::Pic,
};
use iced::{
    Alignment, Color, Element, Font,
    widget::{Space, container, row, text},
};
use yapfast_core::{
    application::AppState,
    chat::{ChatMember, MemberRows, NameStyle, Presence, Role},
    i18n::{self, tr},
};

/// How long a member list stays as built while its people change: the first
/// change shows at once, those within the pause after it together at its
/// end.
pub const ROSTER_PAUSE: std::time::Duration = std::time::Duration::from_millis(500);

/// One line of the member list: a group's heading, a member, or a row of a
/// Discord server's list that Discord hasn't sent. Headings are lines of
/// their own.
#[derive(Clone, Debug, PartialEq)]
pub enum MemberLine {
    /// `Online — 12`, and the address of the group's role icon.
    Heading {
        text: String,
        icon: Option<Arc<str>>,
    },
    /// Shared, so a member who didn't change keeps the look made before.
    Member(Arc<MemberLook>),
    /// A member's row not sent yet, which Discord's client fills with a
    /// placeholder until its range comes.
    Placeholder,
}

/// A member's row in the member list.
#[derive(Clone, Debug, PartialEq)]
pub struct MemberLook {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    /// The still of the decoration around the avatar; [`animated_url`] gives
    /// what plays while the row is pointed at.
    pub decoration: Option<Arc<str>>,
    /// The nameplate's still and its palette's colour on the theme shown,
    /// dark or light.
    pub nameplate: Option<(Arc<str>, Option<u32>)>,
    /// The name's font, in a server, or its whole style elsewhere.
    pub style: Option<NameLook>,
    /// The name's colour, from their highest coloured role.
    pub color: Option<u32>,
    /// The role colour's second colour, and third for a holographic one,
    /// when the role's name is a gradient.
    pub color_end: Option<(u32, Option<u32>)>,
    pub role_icon: Option<Arc<str>>,
    /// The server tag's letters and its badge's address.
    pub tag: Option<(Arc<str>, Option<Arc<str>>)>,
    pub bot: bool,
    pub owner: bool,
    /// Timed out in the server, marked with a clock; boosting it, a gem
    /// whose tooltip says since when.
    pub timed_out: bool,
    pub boosting: Option<String>,
    pub presence: Option<Presence>,
    /// The line under the name.
    pub status: Status,
}

/// What someone is up to, on one line under their name: its words, the
/// address of a custom emoji's picture before them, the activity's icon
/// (0 none, 1 a controller, 2 a music note, 3 a screen), whether a bullet
/// follows the icon, and how many more activities there are ("+2").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub words: String,
    pub emoji: Option<String>,
    pub icon: u8,
    pub bullet: bool,
    pub more: u8,
}

impl<'a> From<&'a Status> for std::borrow::Cow<'a, Status> {
    fn from(status: &'a Status) -> Self {
        std::borrow::Cow::Borrowed(status)
    }
}

impl From<Status> for std::borrow::Cow<'_, Status> {
    fn from(status: Status) -> Self {
        std::borrow::Cow::Owned(status)
    }
}

impl Status {
    /// Words alone, such as a group DM's size.
    pub fn words(words: String) -> Self {
        Self {
            words,
            ..Self::default()
        }
    }

    /// A custom status or activity as the core keeps it, its emoji apart.
    pub fn of(activity: Option<&str>) -> Self {
        let (emoji, words) = activity.map_or((None, ""), yapfast_core::discord::status_parts);
        Self {
            words: one_line(words),
            emoji,
            ..Self::default()
        }
    }

    /// The line under someone's name as Discord's member list, DM list
    /// and account panel write it: the first activity's icon and words,
    /// "+N" for the rest, then a bullet and the custom status when
    /// `line` is one rather than an activity's own line.
    pub fn activity(activities: &[yapfast_core::chat::Activity], line: Option<&str>) -> Self {
        let subline = yapfast_core::yapfast_discord::activity::subline(activities, line);
        let mut status = Self::of(subline.name.as_deref().or(line));
        status.icon = subline.icon;
        status.bullet = subline.bullet;
        status.more = subline.more;
        status
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.emoji.is_none() && self.icon == 0
    }
}

/// `text` on one line, its runs of space as one.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl MemberLook {
    /// Offline members are faded: the avatar to 0.4, the rest to 0.5.
    pub fn offline(&self) -> bool {
        self.presence == Some(Presence::Offline)
    }
}

/// What every member's look in a list is made with besides the member:
/// a list made with others makes them all again.
#[derive(Clone, Debug, PartialEq)]
pub struct LooksMadeWith {
    pub owner: Option<String>,
    pub dark: bool,
    pub cosmetics: yapfast_core::application::Cosmetics,
    pub hide_nameplates: bool,
    pub in_server: bool,
}

impl LooksMadeWith {
    pub fn of(state: &AppState, owner: Option<String>, dark: bool) -> Self {
        Self {
            owner,
            dark,
            cosmetics: state.cosmetics,
            hide_nameplates: state.hide_nameplates,
            in_server: in_server(state.selected.as_deref()),
        }
    }
}

/// The member list's lines for `members`, with each group's heading; with
/// `rows`, a line for each row of a Discord server's list, sized to its full
/// count, a placeholder for each Discord hasn't sent. `owner` is the server
/// owner's id (`Client::server_owner`). Each look of `before` (the members
/// and lines shown, made with the same [`LooksMadeWith`]) whose member is as
/// it was is kept: under presence churn most of a list stays.
pub fn member_lines(
    state: &AppState,
    members: &[ChatMember],
    rows: Option<&MemberRows>,
    owner: Option<&str>,
    dark: bool,
    before: Option<(&[ChatMember], &[MemberLine])>,
) -> Vec<MemberLine> {
    let cosmetics = state.cosmetics;
    let in_server = in_server(state.selected.as_deref());
    let now = yapfast_core::clock::now_ms();
    // The looks before, in their members' order, and where each member was.
    let (old_members, old_looks): (&[ChatMember], Vec<&Arc<MemberLook>>) = match before {
        Some((members, lines)) => (
            members,
            lines
                .iter()
                .filter_map(|line| match line {
                    MemberLine::Member(look) => Some(look),
                    MemberLine::Heading { .. } | MemberLine::Placeholder => None,
                })
                .collect(),
        ),
        None => (&[], Vec::new()),
    };
    let old_members = if old_looks.len() == old_members.len() {
        old_members
    } else {
        &[]
    };
    // Found by id only when a member moved, made the first time one did.
    let old_at = std::cell::OnceCell::<std::collections::HashMap<&str, usize>>::new();
    let kept = |index: usize, member: &ChatMember| {
        // A timeout ends with the clock, not with a change.
        if member.timed_out_until.is_some() {
            return None;
        }
        let at = if old_members
            .get(index)
            .is_some_and(|old| old.id == member.id)
        {
            index
        } else {
            *old_at
                .get_or_init(|| {
                    old_members
                        .iter()
                        .enumerate()
                        .map(|(index, member)| (member.id.as_str(), index))
                        .collect()
                })
                .get(member.id.as_str())?
        };
        (old_members.get(at)? == member).then(|| old_looks[at].clone())
    };
    // One's own row shows what this account shares now, nothing when it
    // shares nothing, as Discord's client lists it (`SelfPresenceStore`,
    // never the list's presence): Discord's member list doesn't send back
    // what this session set (the Spotify it follows, the game it found).
    let live = state.online && !state.preview;
    let make = |index: usize, member: &ChatMember| {
        // Made again each time: what it shares isn't in the member.
        let own = (live && state.discord_user.as_deref() == Some(member.id.as_str()))
            .then_some(&state.discord_activities[..]);
        if own.is_none()
            && let Some(look) = kept(index, member)
        {
            return MemberLine::Member(look);
        }
        MemberLine::Member(Arc::new(MemberLook {
            id: member.id.clone(),
            name: member.name.clone(),
            avatar: member.avatar.clone(),
            decoration: cosmetics
                .decoration(member.decoration.as_deref())
                .map(Arc::from),
            nameplate: member
                .nameplate
                .as_ref()
                .filter(|_| !state.hide_nameplates)
                .map(|plate| {
                    let palette = plate.colors.map(|colors| colors[usize::from(!dark)]);
                    (plate.picture.clone(), palette)
                }),
            style: name_look(
                cosmetics.style(member.style.as_deref()),
                &member.name,
                in_server,
                dark,
            ),
            color: member.color,
            color_end: cosmetics.colours(member.color_end),
            role_icon: member.role_icon.clone(),
            tag: cosmetics
                .tag(member.tag.as_ref())
                .map(|tag| (tag.text.clone(), tag.badge.clone())),
            bot: member.bot,
            owner: owner == Some(member.id.as_str()),
            timed_out: member.timed_out_until.is_some_and(|until| until > now),
            boosting: member.boosting_since.map(|since| {
                i18n::fill(
                    tr("Server boosting since {}"),
                    &[&yapfast_core::clock::day(since / 1000)],
                )
            }),
            presence: member.presence,
            status: Status::activity(
                own.unwrap_or(&member.activities),
                member.activity.as_deref(),
            ),
        }))
    };
    if let Some(rows) = rows.filter(|rows| rows.members.len() == members.len()) {
        let mut lines = Vec::with_capacity(rows.total);
        let mut headings = rows.headings.iter().peekable();
        let mut placed = rows.members.iter().enumerate().peekable();
        for row in 0..rows.total {
            while placed.next_if(|(_, at)| **at < row).is_some() {}
            if let Some((_, text, icon)) = headings.next_if(|(at, ..)| *at == row) {
                lines.push(MemberLine::Heading {
                    text: text.clone(),
                    icon: icon.clone(),
                });
            } else if let Some((index, _)) = placed.next_if(|(_, at)| **at == row) {
                lines.push(make(index, &members[index]));
            } else {
                lines.push(MemberLine::Placeholder);
            }
        }
        return lines;
    }
    let mut lines = Vec::with_capacity(members.len() + 4);
    for (index, member) in members.iter().enumerate() {
        let heading = if let Some(group) = &member.group {
            (index == 0 || members[index - 1].group.as_ref() != Some(group)).then(|| group.clone())
        } else if index == 0 || members[index - 1].role != member.role {
            let count = members
                .iter()
                .filter(|other| other.role == member.role)
                .count();
            let role = match member.role {
                Role::Admin => tr("ADMINS"),
                Role::Moderator => tr("MODERATORS"),
                Role::Member => tr("MEMBERS"),
            };
            Some(format!("{role} — {count}"))
        } else {
            None
        };
        if let Some(text) = heading {
            lines.push(MemberLine::Heading {
                text,
                icon: member.group_icon.clone(),
            });
        }
        lines.push(make(index, member));
    }
    lines
}

/// Whether a room is in a Discord server rather than a DM: there names show
/// their style's font alone, in the row's own colour.
pub fn in_server(room: Option<&str>) -> bool {
    room.and_then(yapfast_core::discord::parse_room)
        .is_some_and(|(guild, _)| guild != yapfast_core::discord::DM_GUILD)
}

/// Who wrote the forum post the open thread is, whom Discord tags OP:
/// whoever wrote its first message, which has the thread's own id. None
/// outside a forum's post, or until that message is loaded.
pub fn post_author(state: &AppState) -> Option<&str> {
    let room = state.selected_room()?;
    let parent = room.parent.as_deref()?;
    if room.network != yapfast_core::network::Network::Discord
        || !state
            .rooms
            .iter()
            .any(|found| found.id == parent && found.forum)
    {
        return None;
    }
    let item = format!("d:{}", room.id.rsplit(':').next()?);
    state
        .messages
        .iter()
        .find(|message| message.item == item)
        .map(|message| message.sender.as_str())
}

/// The address of the animated picture of a decoration's or nameplate's
/// still, which plays while its row is pointed at (and on an open profile
/// card); other pictures, such as a banner, are their own.
pub fn animated_url(url: &str) -> String {
    match url.strip_suffix("/static") {
        Some(base) if url.contains("/collectibles-shop/") => format!("{base}/animated"),
        _ => url.to_owned(),
    }
}

/// The address of a Nitro avatar's GIF: Discord serves an avatar whose hash
/// starts with `a_` as a GIF beside its PNG, a person's own or one they set
/// for a server. None for any other picture, a still avatar's included.
pub fn moving_avatar(url: &str) -> Option<String> {
    url.contains("/avatars/")
        .then(|| yapfast_core::chat::moving_banner(url))
        .flatten()
}

/// A display name style, on a dark or a light theme.
#[derive(Clone, Debug, PartialEq)]
pub struct NameLook {
    /// 1 solid, 2 gradient, 3 neon, 4 toon, 5 pop, 6 glow, 7 prism, 8 gummy.
    /// In a server it's always 1 with no colours: the font alone, in the
    /// row's own colour.
    pub effect: u8,
    /// The font's family, `None` for the usual font, and its weight.
    pub family: Option<&'static str>,
    pub weight: u16,
    /// The colours picked, made readable; empty in a server.
    pub colors: Vec<u32>,
    /// Shades of the first colour, for solid, neon, toon and pop.
    pub main: u32,
    pub light1: u32,
    pub light2: u32,
    pub dark1: u32,
    pub dark2: u32,
    pub toon: u32,
    pub neon: u32,
    /// A gummy name's letters, each with its colour.
    pub letters: Vec<(char, u32)>,
}

impl NameLook {
    /// The name's own font, if its style sets one.
    pub fn font(&self) -> Option<crate::fonts::NameFont> {
        self.family.map(|family| crate::fonts::NameFont {
            family,
            weight: self.weight,
        })
    }
}

/// The style a name is drawn in, or none. In a server only its font counts;
/// profiles show it whole, its colours made readable on the theme's ground,
/// dark or light.
pub fn name_look(
    style: Option<&NameStyle>,
    name: &str,
    in_server: bool,
    dark: bool,
) -> Option<NameLook> {
    let style = style?;
    // A style without colours is its font alone, as in a server.
    if in_server || style.colors().is_empty() {
        return Some(NameLook {
            effect: 1,
            family: family(style.font),
            weight: weight(style.font),
            colors: Vec::new(),
            main: 0,
            light1: 0,
            light2: 0,
            dark1: 0,
            dark2: 0,
            toon: 0,
            neon: 0,
            letters: Vec::new(),
        });
    }
    let ground = if dark { DARK_GROUND } else { LIGHT_GROUND };
    Some(palette(style, name, ground))
}

/// The font family Discord's client draws a style's `font_id` in; none, the
/// usual font, for 11 and the retired ids.
pub fn family(font: u8) -> Option<&'static str> {
    Some(match font {
        3 => tr("Sakura"),
        4 => tr("Jellybean"),
        6 => tr("Modern"),
        7 => "Néo-castel",
        8 => tr("8Bit"),
        10 => "Sinistre",
        12 => tr("Tempo"),
        13 => tr("Monkey Bars"),
        14 => tr("Mainframe"),
        15 => tr("Headbang"),
        16 => tr("Journal"),
        _ => return None,
    })
}

/// The weight of that font's only face.
pub fn weight(font: u8) -> u16 {
    match font {
        6 | 8 => 500,
        10 => 548,
        12 => 600,
        13 | 14 | 16 => 700,
        _ => 400,
    }
}

/// The grounds a style's colours are made readable on.
const DARK_GROUND: u32 = 0x121214;
const LIGHT_GROUND: u32 = 0xfbfbfb;
const TOON_GROUND: u32 = 0x333333;

fn contrast_needed(effect: u8) -> f64 {
    match effect {
        2 | 6 | 7 => 2.5,
        _ => 3.0,
    }
}

type Rgb = (f64, f64, f64);

fn unpack(rgb: u32) -> Rgb {
    (
        f64::from((rgb >> 16) as u8),
        f64::from((rgb >> 8) as u8),
        f64::from(rgb as u8),
    )
}

fn pack((r, g, b): Rgb) -> u32 {
    let byte = |value: f64| u32::from(value.round().clamp(0., 255.) as u8);
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

fn to_hsl((r, g, b): Rgb) -> (f64, f64, f64) {
    let (r, g, b) = (r / 255., g / 255., b / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (max + min) / 2.;
    let delta = max - min;
    if delta == 0. {
        return (0., 0., lightness);
    }
    let saturation = delta / (1. - (2. * lightness - 1.).abs());
    let hue = if max == r {
        ((g - b) / delta).rem_euclid(6.)
    } else if max == g {
        (b - r) / delta + 2.
    } else {
        (r - g) / delta + 4.
    };
    (hue * 60., saturation, lightness)
}

fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> Rgb {
    let chroma = (1. - (2. * lightness - 1.).abs()) * saturation;
    let sector = hue.rem_euclid(360.) / 60.;
    let x = chroma * (1. - (sector % 2. - 1.).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, x, 0.),
        1 => (x, chroma, 0.),
        2 => (0., chroma, x),
        3 => (0., x, chroma),
        4 => (x, 0., chroma),
        _ => (chroma, 0., x),
    };
    let m = lightness - chroma / 2.;
    ((r + m) * 255., (g + m) * 255., (b + m) * 255.)
}

fn luminance((r, g, b): Rgb) -> f64 {
    let linear = |value: f64| {
        let value = value / 255.;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn readable(color: u32, ground: u32, ratio: f64) -> u32 {
    let ground = unpack(ground);
    let lighter = luminance(ground) <= 0.5;
    let mut color = unpack(color);
    for _ in 0..10 {
        if contrast(color, ground) >= ratio {
            break;
        }
        let (hue, saturation, lightness) = to_hsl(color);
        if lighter && lightness >= 0.95 || !lighter && lightness <= 0.05 {
            break;
        }
        let step = if lighter { 0.05 } else { -0.05 };
        color = unpack(pack(from_hsl(hue, saturation, lightness + step)));
    }
    pack(color)
}

fn palette(style: &NameStyle, name: &str, ground: u32) -> NameLook {
    let ratio = contrast_needed(style.effect);
    let ground = if style.effect == 4 {
        TOON_GROUND
    } else {
        ground
    };
    let colors: Vec<u32> = style
        .colors()
        .iter()
        .map(|rgb| readable(*rgb, ground, ratio))
        .collect();
    let main = colors[0];
    let (hue, saturation, lightness) = to_hsl(unpack(main));
    let with_lightness = |lightness: f64| pack(from_hsl(hue, saturation, lightness.clamp(0., 1.)));
    let letters = if style.effect == 8 {
        let mut turn = 0;
        name.chars()
            .map(|letter| {
                let color = colors[turn % colors.len()];
                if !letter.is_whitespace() {
                    turn += 1;
                }
                (letter, color)
            })
            .collect()
    } else {
        Vec::new()
    };
    NameLook {
        effect: if (1..=8).contains(&style.effect) {
            style.effect
        } else {
            1
        },
        family: family(style.font),
        weight: weight(style.font),
        main,
        light1: with_lightness((1.2 * lightness).min(1.)),
        light2: with_lightness((1.6 * lightness).min(1.)),
        dark1: with_lightness((0.6 * lightness).max(0.)),
        dark2: with_lightness((0.2 * lightness).max(0.)),
        toon: with_lightness((0.4 * lightness).max(0.12)),
        neon: pack(from_hsl(
            hue,
            (1.2 * saturation).min(1.),
            (lightness + 0.1).min(0.6),
        )),
        colors,
        letters,
    }
}

// ---------------------------------------------------------------------------
// The chips beside a name

/// How a server tag's chip is drawn where it shows: the letters' size and
/// font, the chip's height, side padding and corners, its ground and ink.
pub struct Chip {
    pub size: f32,
    pub font: Font,
    pub height: f32,
    pub pad: f32,
    pub radius: f32,
    pub fill: Color,
    pub ink: Color,
}

impl<'a> crate::ctx::Ctx<'a> {
    /// A server tag as Discord's client draws it: a grey chip, the badge,
    /// then up to four letters, all faded by `opacity`.
    pub fn tag_chip(
        self,
        letters: &str,
        badge: Option<&str>,
        chip: Chip,
        opacity: f32,
    ) -> Element<'a, Message> {
        let side = (chip.size + 2.0).round();
        let mut line = row![].spacing(2).align_y(Alignment::Center);
        if let Some(badge) = badge {
            // Its room is kept while the picture is on its way.
            line = line.push(match self.picture(badge, side as u32, side as u32, false) {
                Some(picture) => Element::from(Pic::square(picture, side).opacity(opacity)),
                None => Space::new().width(side).height(side).into(),
            });
        }
        line = line.push(
            text(letters.to_owned())
                .size(chip.size)
                .font(chip.font)
                .color(faded(chip.ink, opacity)),
        );
        let fill = faded(chip.fill, opacity);
        self.cover_any(
            &[
                crate::privacy::Detail::DisplayNames,
                crate::privacy::Detail::Servers,
            ],
            container(line)
                .padding([0.0, chip.pad])
                .height(chip.height)
                .align_y(Alignment::Center)
                .style(move |_| rounded(fill, chip.radius)),
        )
    }

    /// The APP tag a bot's name wears.
    pub fn bot_tag(self, opacity: f32) -> Element<'a, Message> {
        self.blurple_tag(tr("APP"), opacity)
    }

    /// Discord's white on blurple tag after a name: APP, or OP for the
    /// author of a forum post.
    pub fn blurple_tag(self, label: &'static str, opacity: f32) -> Element<'a, Message> {
        let fill = faded(
            self.look.theme.token_colour("app-badge", hex(BLURPLE)),
            opacity,
        );
        tag(text(label).color(faded(Color::WHITE, opacity)), fill)
    }
}

/// A tag after a name, as Discord's APP: 16 px tall, 4 px in from its 4 px
/// corners, its words 10 px bold, on `fill`. A plugin's solid and tinted
/// badges are drawn with it too, so they stand as the APP tag does.
pub fn tag<'a, M: 'a>(words: iced::widget::Text<'a>, fill: Color) -> Element<'a, M> {
    container(words.size(10).font(BOLD))
        .padding([0, 4])
        .height(16)
        .align_y(Alignment::Center)
        .style(move |_| rounded(fill, 4))
        .into()
}

/// A gradient role name's letters, each in the colour under it, as
/// Discord draws a role colour's gradient across a name: `first` to
/// `second` and back every 100 px, or for a holographic one with a
/// `third`, through it too (`.twoColorGradient` and `.threeColorGradient`,
/// `background-size: 100px`). Each letter is taken as `width` px.
pub fn gradient_letters(
    name: &str,
    [first, second]: [Color; 2],
    third: Option<Color>,
    width: f32,
) -> Vec<(String, Color)> {
    let stops: Vec<Color> = match third {
        Some(third) => vec![first, second, third, first],
        None => vec![first, second, first],
    };
    let mix = |a: Color, b: Color, share: f32| Color {
        r: a.r + (b.r - a.r) * share,
        g: a.g + (b.g - a.g) * share,
        b: a.b + (b.b - a.b) * share,
        a: a.a + (b.a - a.a) * share,
    };
    name.chars()
        .enumerate()
        .map(|(at, letter)| {
            // Where the middle of this letter lies in the 100 px pattern.
            let x = ((at as f32 + 0.5) * width).rem_euclid(100.0) / 100.0;
            let span = x * (stops.len() - 1) as f32;
            let index = (span.floor() as usize).min(stops.len() - 2);
            (
                letter.to_string(),
                mix(stops[index], stops[index + 1], span - index as f32),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use yapfast_core::{
        application::AppState,
        chat::{ChatMember, Presence, Role},
    };

    use super::{MemberLine, member_lines};

    /// A Nitro avatar's GIF is at its PNG's address, for a person's own
    /// avatar or a server's; a still avatar, a banner or a server icon has
    /// none.
    #[test]
    fn only_a_nitro_avatar_has_a_moving_one() {
        let cdn = "https://cdn.discordapp.com";
        assert_eq!(
            super::moving_avatar(&format!("{cdn}/avatars/5/a_abc.png?size=128")),
            Some(format!("{cdn}/avatars/5/a_abc.gif?size=128"))
        );
        assert_eq!(
            super::moving_avatar(&format!(
                "{cdn}/guilds/1/users/5/avatars/a_abc.png?size=128"
            )),
            Some(format!("{cdn}/guilds/1/users/5/avatars/a_abc.gif?size=128"))
        );
        for still in [
            format!("{cdn}/avatars/5/abc.png?size=128"),
            format!("{cdn}/embed/avatars/2.png"),
            format!("{cdn}/banners/5/a_abc.png?size=600"),
            format!("{cdn}/icons/1/a_abc.png?size=128"),
        ] {
            assert_eq!(super::moving_avatar(&still), None, "{still}");
        }
    }

    /// A gradient role name runs from its colour at the first letter to
    /// the second at the last.
    #[test]
    fn a_gradient_names_letters_run_from_one_colour_to_the_other() {
        use iced::Color;
        // 25 px letters: the middles at 12.5, 37.5, 62.5 and 87.5 px of
        // the 100 px pattern, black to white and back.
        let letters = super::gradient_letters("Abcd", [Color::BLACK, Color::WHITE], None, 25.0);
        let shades: Vec<f32> = letters.iter().map(|(_, ink)| ink.r).collect();
        assert_eq!(shades, [0.25, 0.75, 0.75, 0.25]);
        assert_eq!(letters[1].0, "b");
        // A holographic one passes through its third colour.
        let holo = super::gradient_letters(
            "Abc",
            [Color::BLACK, Color::WHITE],
            Some(Color::from_rgb(1.0, 0.0, 0.0)),
            100.0 / 3.0,
        );
        assert!(holo[1].1.g < 0.6 && holo[1].1.r > 0.9, "{:?}", holo[1].1);
        assert_eq!(
            super::gradient_letters("A", [Color::BLACK, Color::WHITE], None, 9.0).len(),
            1
        );
    }

    /// A style without colours is its font alone, everywhere a style
    /// shows: in a server and out of one.
    #[test]
    fn a_style_without_colours_draws_its_font() {
        let style = yapfast_core::chat::NameStyle::new(12, 1, &[]);
        for in_server in [false, true] {
            let look = super::name_look(Some(&style), "Ann", in_server, true).expect("its font");
            assert_eq!(look.family, Some("Tempo"));
            assert!(look.colors.is_empty());
        }
    }

    /// A role colour's gradient reaches the member list only while its
    /// switch is on; off, the name keeps one colour and one span.
    #[test]
    fn a_role_gradient_shows_only_with_its_switch_on() {
        let mut state = AppState::default();
        let mut ann = member("ann", Role::Member, None);
        ann.color = Some(0xff0000);
        ann.color_end = Some((0x00ff00, None));
        let end = |state: &AppState| {
            member_lines(state, std::slice::from_ref(&ann), None, None, true, None)
                .into_iter()
                .find_map(|line| match line {
                    MemberLine::Member(look) => Some(look.color_end),
                    MemberLine::Heading { .. } | MemberLine::Placeholder => None,
                })
                .expect("their row")
        };
        assert_eq!(end(&state), Some((0x00ff00, None)));
        state.cosmetics.name_colours = false;
        assert_eq!(end(&state), None, "one colour, no gradient");
    }

    fn member(id: &str, role: Role, group: Option<&str>) -> ChatMember {
        ChatMember {
            id: id.into(),
            bot: false,
            name: id.into(),
            username: None,
            role,
            avatar: None,
            decoration: None,
            nameplate: None,
            style: None,
            group: group.map(Into::into),
            group_icon: None,
            role_icon: None,
            presence: Some(Presence::Online),
            color: None,
            activity: None,
            activities: Default::default(),
            roles: Default::default(),
            timed_out_until: None,
            tag: None,
            boosting_since: None,
            color_end: None,
        }
    }

    fn headings(lines: &[MemberLine]) -> Vec<&str> {
        lines
            .iter()
            .filter_map(|line| match line {
                MemberLine::Heading { text, .. } => Some(text.as_str()),
                MemberLine::Member(_) | MemberLine::Placeholder => None,
            })
            .collect()
    }

    #[test]
    fn members_sit_under_their_roles_counted_or_their_hoisted_groups() {
        let state = AppState::default();
        let by_role = [
            member("ann", Role::Admin, None),
            member("bob", Role::Member, None),
            member("cat", Role::Member, None),
        ];
        let lines = member_lines(&state, &by_role, None, Some("ann"), true, None);
        assert_eq!(headings(&lines), ["ADMINS — 1", "MEMBERS — 2"]);
        assert_eq!(lines.len(), 5, "two headings and three rows");
        let owner: Vec<bool> = lines
            .iter()
            .filter_map(|line| match line {
                MemberLine::Member(look) => Some(look.owner),
                MemberLine::Heading { .. } | MemberLine::Placeholder => None,
            })
            .collect();
        assert_eq!(owner, [true, false, false], "the owner's crown on theirs");
        // Discord's groups come as the core names them, each once.
        let grouped = [
            member("ann", Role::Member, Some("Online — 2")),
            member("bob", Role::Member, Some("Online — 2")),
            member("cat", Role::Member, Some("Offline — 1")),
        ];
        let lines = member_lines(&state, &grouped, None, None, true, None);
        assert_eq!(headings(&lines), ["Online — 2", "Offline — 1"]);
    }

    #[test]
    fn ones_own_row_shows_what_this_account_shares() {
        fn icons(lines: &[MemberLine]) -> Vec<(&str, u8)> {
            lines
                .iter()
                .filter_map(|line| match line {
                    MemberLine::Member(look) => Some((look.id.as_str(), look.status.icon)),
                    MemberLine::Heading { .. } | MemberLine::Placeholder => None,
                })
                .collect()
        }
        let mut state = AppState::default();
        state.online = true;
        state.discord_user = Some("me".into());
        state.discord_activities = yapfast_core::yapfast_discord::activity::activities(
            &serde_json::json!([{"type": 2, "name": "Spotify", "details": "Les", "state": "Childish Gambino"}]),
        );
        let members = [
            member("me", Role::Member, None),
            member("bob", Role::Member, None),
        ];
        let lines = member_lines(&state, &members, None, None, true, None);
        // Listening's icon on one's own row, nothing on another's.
        assert_eq!(icons(&lines), [("me", 2), ("bob", 0)]);
        // The song stopped: the row made with it isn't kept.
        state.discord_activities = Default::default();
        let lines = member_lines(
            &state,
            &members,
            None,
            None,
            true,
            Some((&members[..], &lines[..])),
        );
        assert_eq!(icons(&lines), [("me", 0), ("bob", 0)]);
    }

    #[test]
    fn a_timeout_still_running_shows_its_clock_and_a_boost_says_since_when() {
        let state = AppState::default();
        let now = yapfast_core::clock::now_ms();
        let mut timed = member("ann", Role::Member, None);
        timed.timed_out_until = Some(now + 60_000);
        let mut over = member("bob", Role::Member, None);
        over.timed_out_until = Some(now - 60_000);
        over.boosting_since = Some(1_700_000_000_000);
        let lines = member_lines(&state, &[timed, over], None, None, true, None);
        let looks: Vec<_> = lines
            .iter()
            .filter_map(|line| match line {
                MemberLine::Member(look) => Some(look),
                MemberLine::Heading { .. } | MemberLine::Placeholder => None,
            })
            .collect();
        assert!(
            looks[0].timed_out && !looks[1].timed_out,
            "only while it runs"
        );
        assert!(
            looks[1]
                .boosting
                .as_deref()
                .is_some_and(|words| words.starts_with("Server boosting since ")),
            "{:?}",
            looks[1].boosting
        );
    }

    #[test]
    fn a_roster_change_keeps_the_looks_of_members_who_stayed_the_same() {
        let state = AppState::default();
        let before = [
            member("ann", Role::Member, None),
            member("bob", Role::Member, None),
            member("cat", Role::Member, None),
        ];
        let lines = member_lines(&state, &before, None, None, true, None);
        // Bob went idle, Dan came before Cat.
        let mut idle = member("bob", Role::Member, None);
        idle.presence = Some(Presence::Idle);
        let after = [
            member("ann", Role::Member, None),
            idle,
            member("dan", Role::Member, None),
            member("cat", Role::Member, None),
        ];
        let new = member_lines(&state, &after, None, None, true, Some((&before, &lines)));
        let look = |lines: &[MemberLine], id: &str| match lines
            .iter()
            .find(|line| matches!(line, MemberLine::Member(look) if look.id == id))
        {
            Some(MemberLine::Member(look)) => look.clone(),
            _ => panic!("{id} listed"),
        };
        assert!(std::sync::Arc::ptr_eq(
            &look(&lines, "ann"),
            &look(&new, "ann")
        ));
        assert!(
            std::sync::Arc::ptr_eq(&look(&lines, "cat"), &look(&new, "cat")),
            "moved down"
        );
        assert!(!std::sync::Arc::ptr_eq(
            &look(&lines, "bob"),
            &look(&new, "bob")
        ));
        assert_eq!(look(&new, "bob").presence, Some(Presence::Idle));
        assert_eq!(headings(&new), ["MEMBERS — 4"]);
        assert_eq!(
            new,
            member_lines(&state, &after, None, None, true, None),
            "as made anew"
        );
    }
}
