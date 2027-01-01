//! A message's reaction chips, and the tooltip naming who reacted.

use iced::{
    Alignment, Color, Element, Length,
    widget::{Row, Space, container, mouse_area, row, text},
};
use yapfast_core::{
    chat::{ChatMessage, CustomEmoji, Reacts},
    emoji::shortcode,
};

use crate::{
    app::Message,
    controls,
    fonts::{BOLD, MEDIUM},
    popover::{Popover, Side, Width},
    widgets::Pic,
};

use super::REACTION_EMOJI;
use yapfast_core::i18n::{self, tr};

/// What a reaction's tooltip says, worded as Discord's client words it.
pub fn reaction_words(emoji: &str, names: &[String], count: usize) -> String {
    let others = count.saturating_sub(names.len());
    let more = i18n::trn("{n} other", "{n} others", others);
    let people = match (names, others) {
        ([one], 0) => one.clone(),
        ([one], _) => i18n::fill(tr("{0} and {1}"), &[&one, &more]),
        ([one, two], 0) => i18n::fill(tr("{0} and {1}"), &[&one, &two]),
        ([one, two], _) => i18n::fill(tr("{0}, {1}, and {2}"), &[&one, &two, &more]),
        ([one, two, three], 0) => i18n::fill(tr("{0}, {1}, and {2}"), &[&one, &two, &three]),
        ([one, two, three, ..], _) => {
            i18n::fill(tr("{0}, {1}, {2}, and {3}"), &[&one, &two, &three, &more])
        }
        _ => i18n::fill(tr("{} people"), &[&count]),
    };
    i18n::fill(tr("{0} reacted by {1}"), &[&emoji, &people])
}

/// What reacting this account may do in row `index`'s timeline: the
/// channel's, or the thread's beside it.
pub fn reacts(ctx: crate::ctx::Ctx<'_>, index: usize) -> Reacts {
    let room = if index >= crate::timeline::ASIDE {
        ctx.lanes.aside.map(|aside| &aside.room)
    } else {
        ctx.state.selected.as_ref()
    };
    room.map_or(Reacts::None, |room| ctx.state.reacts_in(room))
}

/// A reaction chip's emoji's size, as Slint's.
const CHIP_EMOJI: f32 = 16.0;

/// A reaction tooltip's emoji size, in logical pixels.
const TIP_EMOJI: u32 = 32;

/// A message's reaction chips, on as many lines as the message's width
/// asks. A click adds this account's reaction or takes it back, where it
/// may react at all. Half a second on one opens a tooltip above it once
/// the names come, which stays open while the pointer crosses into it.
pub(super) fn reactions<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let clicks = message.can_react && reacts(ctx, index) != Reacts::None;
    let radius = theme.surface_radius("chip", 8.0);
    let mut chips = Vec::with_capacity(message.reactions.len());
    for reaction in &message.reactions {
        // The accent's wash and edge when this account reacted.
        let (ground, edge, count) = if reaction.mine {
            (
                theme.accent_soft,
                Color {
                    a: 0.7,
                    ..theme.accent
                },
                theme.accent_text(),
            )
        } else {
            (theme.raised, Color::TRANSPARENT, theme.secondary)
        };
        // A custom emoji's picture, as the message's own emoji have it,
        // playing when it moves.
        let custom = message
            .emoji
            .iter()
            .find(|emoji| emoji.text == reaction.key);
        let playing = custom.and_then(|emoji| {
            ctx.playing_emoji(&emoji.picture, REACTION_EMOJI, &ctx.pictures.players)
        });
        let face: Element<'a, Message> = if let Some(playing) = playing {
            playing.into()
        } else if let Some(picture) = custom
            .and_then(|emoji| ctx.picture(&emoji.picture, REACTION_EMOJI, REACTION_EMOJI, false))
        {
            Pic::square(picture, REACTION_EMOJI as f32).into()
        } else {
            // Slint's 16 px emoji, centred in the chip's height so a tall
            // emoji face never reaches its edge.
            if theme.packaged() {
                text(reaction.key.as_str())
                    .size(CHIP_EMOJI)
                    .line_height(iced::widget::text::LineHeight::Absolute(CHIP_HEIGHT.into()))
                    .color(theme.text)
                    .into()
            } else {
                text(reaction.key.as_str()).color(theme.text).into()
            }
        };
        let count_words = reaction.count.to_string();
        let count_words = ctx.themes.label(
            &theme.id,
            yapfast_core::themes::chrome::Label::Reaction,
            count_words.clone(),
            &[("n", count_words.as_str())],
        );
        let count_font = ctx
            .themes
            .chrome(&theme.id)
            .and_then(|chrome| chrome.font)
            .map_or("body", yapfast_core::themes::package::Role::name);
        let inside = row![
            face,
            // iced's default size with no theme, as main's; a theme's
            // chips at Slint's 14 px.
            {
                let count = text(count_words)
                    .font(theme.font(count_font, BOLD))
                    .color(count);
                if theme.packaged() {
                    count.size(14)
                } else {
                    count
                }
            }
        ]
        // Main's 4 px with no theme; a theme's chips as Slint drew them.
        .spacing(if theme.packaged() { 6 } else { 4 })
        .align_y(Alignment::Center);
        // What plugins add after the count: who reacted, as small round
        // pictures stacked over one another, and a few words.
        #[cfg(feature = "plugins")]
        let inside = {
            let mut inside = inside;
            if let Some(slots) = ctx.state.plugin_slots.as_deref() {
                for (plugin, added) in
                    crate::plugin_slots::reaction_chips(slots, &message.item, &reaction.key)
                {
                    inside = inside.push(plugin_addition(ctx, plugin, added, count));
                }
            }
            inside
        };
        let chip = container(inside)
            .padding([0, 8])
            .height(CHIP_HEIGHT)
            .align_y(Alignment::Center)
            .style(move |_| crate::style::outlined(ground, edge, radius));
        let mut chip = mouse_area(chip);
        if clicks {
            chip = chip
                .on_press(Message::Menu(crate::menus::Event::React(
                    message.item.clone(),
                    reaction.key.clone(),
                )))
                .interaction(iced::mouse::Interaction::Pointer);
        }
        // What plugins add about the emoji: a custom one by its markup
        // (`<:name:id>`, `<a:name:id>`), from the message's own emoji, which
        // the menu hands on as `name:id`; a unicode one by its character.
        #[cfg(feature = "plugins")]
        let chip = chip.on_right_press(Message::PluginRows(
            yapfast_core::plugins::ui::Target::Emoji,
            message
                .emoji
                .iter()
                .find(|known| known.text == reaction.key)
                .map_or_else(
                    || reaction.key.clone(),
                    |known| {
                        let name = known.text.trim_matches(':');
                        let kind = if known.animated { "a" } else { "" };
                        format!("<{kind}:{name}:{}>", known.id)
                    },
                ),
        ));
        let tip = reaction_tip(ctx, &message.item, &reaction.key, custom, clicks);
        let has_tip = tip.is_some();
        let mut chip = chip.on_enter(Message::Timeline(crate::timeline::Event::PointReaction(
            message.item.clone(),
            reaction.key.clone(),
            true,
        )));
        // While the tooltip is open, the popover's leave check owns closing it
        // so moving across the gap from the chip into the tooltip keeps it up.
        if !has_tip {
            chip = chip.on_exit(Message::Timeline(crate::timeline::Event::PointReaction(
                message.item.clone(),
                reaction.key.clone(),
                false,
            )));
        }
        let mut chip_popover = Popover::new(
            crate::theme_effects::reaction_stamp(chip, ctx, reaction.mine),
            tip,
            Side::Above,
        )
        .width(Width::Own(288.0))
        .gap(6.0)
        .centred();
        if has_tip {
            chip_popover =
                chip_popover.on_leave(Message::Timeline(crate::timeline::Event::PointReaction(
                    message.item.clone(),
                    reaction.key.clone(),
                    false,
                )));
        }
        chips.push(chip_popover.into());
    }
    // Discord's button after the last reaction, which adds another.
    if message.can_react && reacts(ctx, index) == Reacts::Any {
        chips.push(add_chip(ctx, index, message));
    }
    // Main's 4 px between chips with no theme; a theme's 6 px, as Slint's.
    let gap = if ctx.look.theme.packaged() { 6 } else { 4 };
    Row::from_vec(chips)
        .spacing(gap)
        .wrap()
        .vertical_spacing(gap)
        .into()
}

/// The reaction chips' height.
pub const CHIP_HEIGHT: f32 = 30.0;

/// A plugin's pictures of who reacted, each round and set over the one before
/// it, and its words after them, in the chip's ink; its tooltip, or the
/// plugin's name, on hover.
#[cfg(feature = "plugins")]
fn plugin_addition<'a>(
    ctx: crate::ctx::Ctx<'a>,
    plugin: &'a str,
    added: &'a yapfast_plugin_api::message::ReactionChip,
    ink: Color,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    // The chip's emoji's size, the theme's avatar corner at that size.
    let side = CHIP_EMOJI;
    let radius = theme.avatar_radius(side, side / 2.0);
    let step = (side * 0.7).round();
    let mut layers: Vec<Element<'a, Message>> = Vec::new();
    for (place, url) in added.addresses().enumerate() {
        let shift = step * place as f32;
        let picture = ctx.picture(&url, side as u32, side as u32, true);
        let face: Element<'a, Message> = match picture {
            Some(handle) => Pic::square(handle, side).radius(radius).into(),
            // Its room until the picture comes, so the chip doesn't jump.
            None => container(iced::widget::Space::new())
                .width(side)
                .height(side)
                .style(move |_| crate::style::rounded(theme.raised, radius))
                .into(),
        };
        layers.push(
            container(face)
                .padding(iced::Padding::ZERO.left(shift))
                .into(),
        );
    }
    let mut parts = row![].spacing(4).align_y(Alignment::Center);
    if !layers.is_empty() {
        let width = side + step * (layers.len() - 1) as f32;
        parts = parts.push(
            iced::widget::Stack::with_children(layers)
                .width(width)
                .height(side),
        );
    }
    if !added.text.is_empty() {
        let words = text(added.text.as_str()).color(ink);
        parts = parts.push(if theme.packaged() {
            words.size(14)
        } else {
            words
        });
    }
    let tip = if added.tooltip.is_empty() {
        plugin.to_owned()
    } else {
        format!("{} ({plugin})", added.tooltip)
    };
    iced::widget::tooltip(
        parts,
        controls::tip(theme, tip),
        iced::widget::tooltip::Position::Top,
    )
    .gap(6)
    .delay(std::time::Duration::from_millis(500))
    .style(|_| container::Style::default())
    .into()
}

/// The button after a message's reactions, 34 by 30, which opens the
/// reaction picker; its edge shows under the pointer.
fn add_chip<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let (ground, hover) = (theme.raised, theme.wash(0.15));
    let at = super::hover_bar::bar_menu_at(ctx, index);
    let press = Message::Menu(crate::menus::Event::Act(
        Box::new(crate::menus::MenuAct::AddReaction),
        message.item.clone(),
        at,
    ));
    iced::widget::button(
        container(
            ctx.look
                .glyph(crate::pictures::Icon::SmilePlus, 16, theme.secondary),
        )
        .center(Length::Fill),
    )
    .padding(0)
    .width(34)
    .height(CHIP_HEIGHT)
    .on_press(press)
    .style(move |_, status| {
        let over = matches!(status, iced::widget::button::Status::Hovered);
        iced::widget::button::Style {
            background: Some(iced::Background::Color(ground)),
            border: iced::Border {
                color: if over { hover } else { Color::TRANSPARENT },
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        }
    })
    .into()
}

/// A reaction's tooltip, once the core has the names, for the chip the
/// pointer stays on. A click on it opens View Reactions on that reaction,
/// where the chip takes a click too: Discord's read-only tooltip takes none.
pub(super) fn reaction_tip<'a>(
    ctx: crate::ctx::Ctx<'a>,
    item: &str,
    key: &str,
    custom: Option<&'a CustomEmoji>,
    clicks: bool,
) -> Option<Element<'a, Message>> {
    let (tip_of, reaction) = ctx.state.reaction_tip()?;
    if tip_of.item != item || tip_of.key != key {
        return None;
    }
    let theme = ctx.look.theme;
    let names = tip_of
        .names
        .as_deref()
        .filter(|_| !ctx.privacy.covers(crate::privacy::Detail::DisplayNames))
        .unwrap_or_default();
    let words = reaction_words(&shortcode(key), names, reaction.count);
    let face: Element<'a, Message> = if let Some(emoji) = custom {
        if let Some(playing) = ctx.playing_emoji(&emoji.picture, TIP_EMOJI, &ctx.pictures.players) {
            playing.into()
        } else if let Some(picture) = ctx.picture(&emoji.picture, TIP_EMOJI, TIP_EMOJI, false) {
            Pic::square(picture, TIP_EMOJI as f32).into()
        } else {
            Space::new()
                .width(TIP_EMOJI as f32)
                .height(TIP_EMOJI as f32)
                .into()
        }
    } else if let Some(picture) =
        yapfast_core::emoji::unicode_glyph(key).and_then(|key| ctx.emoji_picture(key, TIP_EMOJI))
    {
        Pic::square(picture, TIP_EMOJI as f32).into()
    } else {
        text(key.to_owned()).size(26).into()
    };
    let tip = container(
        row![
            face,
            text(words)
                .size(14.0)
                .font(MEDIUM)
                .color(theme.token_colour("on-tooltip", theme.text))
                .width(Length::Shrink)
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(16)
    .max_width(288)
    .style(controls::tip_style(theme));
    let tip = controls::tip_wrap(theme, tip);
    let tip = controls::themed_outline(
        tip,
        theme,
        "tooltip",
        theme.line,
        1.0,
        theme.surface_radius("tooltip", 6.0),
    );
    if !clicks {
        return Some(tip);
    }
    Some(
        mouse_area(tip)
            .on_press(Message::Timeline(crate::timeline::Event::OpenReactions(
                item.to_owned(),
                key.to_owned(),
            )))
            .interaction(iced::mouse::Interaction::Pointer)
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reactions_tooltip_names_up_to_three_then_counts_the_others() {
        let names = ["Alice", "Bob", "Carol"].map(str::to_owned);
        for (known, count, people) in [
            (0, 4, "4 people"),
            (1, 1, "Alice"),
            (1, 2, "Alice and 1 other"),
            (2, 2, "Alice and Bob"),
            (2, 4, "Alice, Bob, and 2 others"),
            (3, 3, "Alice, Bob, and Carol"),
            (3, 4, "Alice, Bob, Carol, and 1 other"),
        ] {
            assert_eq!(
                reaction_words(":tada:", &names[..known], count),
                format!(":tada: reacted by {people}")
            );
        }
    }

    #[test]
    fn a_reactions_tooltip_reads_in_the_language_chosen() {
        // On a thread of its own, so the language stays out of other tests.
        std::thread::spawn(|| {
            i18n::pin_language(Some(i18n::Language::from_code("de").expect("German")));
            let names = ["Alice", "Bob", "Carol"].map(String::from);
            assert_eq!(
                reaction_words(":tada:", &names, 4),
                ":tada: reagierte, von Alice, Bob, Carol und 1 weitere Person"
            );
            assert_eq!(
                reaction_words(":tada:", &names, 5),
                ":tada: reagierte, von Alice, Bob, Carol und 2 weitere Personen"
            );
        })
        .join()
        .expect("the German reading");
    }
}
