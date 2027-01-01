//! Accessibility, laid out as Discord's page: a preview, the text size in
//! chat, Discord's Chat Message Display and Space Between Message Groups,
//! and reduced motion with when GIFs, emoji and stickers play; and what
//! reduced motion changes as it comes and goes.

use iced::{
    Element,
    widget::{column, row, text},
};
use yapfast_core::i18n::tr;

use super::{ANIMATES, Pref, pref};
use crate::settings::{Card, Drop, Key, Page};
use crate::{
    app::Message,
    controls::slider,
    ctx::{Cx, Pref as Shown, Request},
    fonts::MEDIUM,
    form,
    layout::{AnimationKind, GROUP_SPACINGS, SCROLL_SPEEDS, TEXT_SIZES},
};
use yapfast_core::themes::layout::MessageStyle;

impl<'a> Page<'a> {
    pub(in crate::settings) fn accessibility_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let layout = self.cx.layout;
        let size = super::message_size(&layout.prefs);
        let preview = column![
            text(tr("Preview")).size(14).font(MEDIUM).color(theme.muted),
            self.sample(vec![
                text(tr("what happened to all the beans"))
                    .size(size)
                    .color(theme.text)
                    .into(),
                row![
                    text(tr("here's a link ")).size(size).color(theme.text),
                    text("https://discord.com/accessibility")
                        .size(size)
                        .color(theme.link),
                ]
                .wrap()
                .into(),
            ]),
        ]
        .spacing(8);
        // Discord's markers, from 12 px to 24 px; the slider's values start
        // at the smallest.
        let px = layout.prefs.text_px();
        let (least, most) = (TEXT_SIZES[0], TEXT_SIZES[TEXT_SIZES.len() - 1]);
        let marks = TEXT_SIZES
            .iter()
            .map(|&size| (u32::from(size - least), format!("{size}px")))
            .collect();
        let text_size = slider(
            tr("Text size in chat"),
            u32::from(px - least),
            u32::from(most - least),
            move |value| pref(Pref::TextPx(least.saturating_add(value as u8))),
        )
        .step(1)
        .marks(marks)
        .on_release(pref(Pref::KeepTextPx))
        .inline()
        .view(theme);
        let speed = layout.prefs.scroll_speed();
        let speed_index = SCROLL_SPEEDS.partition_point(|&stop| stop < speed);
        let speed_marks = SCROLL_SPEEDS
            .iter()
            .enumerate()
            .map(|(index, speed)| (index as u32, format!("{speed}%")))
            .collect();
        let scroll_speed = slider(
            tr("Scroll speed"),
            speed_index as u32,
            (SCROLL_SPEEDS.len() - 1) as u32,
            |index| pref(Pref::ScrollSpeed(index as usize)),
        )
        .step(1)
        .marks(speed_marks)
        .inline()
        .view(theme);
        // Discord's Chat Message Display (`messageDisplayCompact`) and
        // Space Between Message Groups, which sticks to its marks and,
        // unset, is the display's own: 16 px in Default, none in Compact.
        let compact = layout.prefs.message_display_compact;
        let spacing = layout
            .prefs
            .group_spacing()
            .unwrap_or(if compact { 0 } else { 16 });
        let group_spacing = slider(
            tr("Space between message groups"),
            u32::from(spacing),
            u32::from(GROUP_SPACINGS[GROUP_SPACINGS.len() - 1]),
            |value| {
                let nearest = GROUP_SPACINGS
                    .iter()
                    .copied()
                    .min_by_key(|mark| (i64::from(*mark) - i64::from(value)).abs())
                    .unwrap_or(0);
                pref(Pref::GroupSpacing(Some(nearest)))
            },
        )
        .step(1)
        .marks(
            GROUP_SPACINGS
                .iter()
                .map(|&px| (u32::from(px), format!("{px}px")))
                .collect(),
        )
        .inline()
        .view(theme);
        // A theme with its own message layout keeps it.
        let own_layout = compact
            && self
                .cx
                .themes
                .package_layout(&theme.id)
                .and_then(|layout| layout.messages)
                .is_some_and(|style| style != MessageStyle::Flat);
        let reduced = layout.reduced_motion();
        let sync = layout.sync_reduced_motion;
        let animate = ANIMATES
            .iter()
            .position(|kind| *kind == layout.animate())
            .unwrap_or(0);
        let look = self.cx.look;
        let value = |shown: String| text(shown).size(13).font(MEDIUM).color(theme.text);
        let reading = self
            .card(Card::Reading)
            .push(
                self.row(Key::TextSize)
                    .end(value(format!("{px}px")))
                    .below(text_size)
                    .view(look),
            )
            .push(
                self.row(Key::ScrollSpeed)
                    .end(value(format!("{speed}%")))
                    .below(scroll_speed)
                    .view(look),
            );
        let mut display = self.row(Key::ChatDisplay).end(self.end_dropdown(
            Drop::ChatDisplay,
            &[tr("Default"), tr("Compact")],
            usize::from(compact),
            |index| pref(Pref::CompactDisplay(index == 1)),
        ));
        if own_layout {
            display = display.hint(tr(
                "Your theme lays messages out its own way, so they keep its layout.",
            ));
        }
        let density = self.card(Card::Density).push(display.view(look)).push(
            self.row(Key::GroupSpacing)
                .end(value(format!("{spacing}px")))
                .below(group_spacing)
                .view(look),
        );
        let motion = self
            .card(Card::Motion)
            .push(self.flip(Key::ReducedMotion, reduced, Pref::ReducedMotion))
            .push(self.flip(Key::SyncReducedMotion, sync, Pref::SyncReducedMotion))
            .push(self.flip(Key::SmoothScroll, layout.smooth_scroll(), |on| {
                Pref::SmoothScroll(Some(on))
            }))
            .push(self.flip(
                Key::KineticScroll,
                layout.kinetic_scroll,
                Pref::KineticScroll,
            ));
        let stilled = layout.animate_stilled && reduced;
        let mut plays = self.card(Card::Animations).push(
            self.row(Key::Animations)
                .off(stilled.then_some(
                    tr("This setting has been automatically disabled because of your Reduced Motion setting."),
                ))
                .end(self.end_choice(
                    Drop::Animations,
                    &[tr("While Yapfast is focused"), tr("Always"), tr("Never"), tr("On hover")],
                    animate,
                    form::ROW_END,
                    true,
                    |index| pref(Pref::Animate(index)),
                ))
                .view(look),
        );
        for (kind, key) in [
            (AnimationKind::Gif, Key::AnimateGifs),
            (AnimationKind::Sticker, Key::AnimateStickers),
            (AnimationKind::Emoji, Key::AnimateEmoji),
            (AnimationKind::Other, Key::AnimateOther),
        ] {
            let enabled = kind.enabled(&layout.prefs);
            plays = plays.push(
                self.switch(key, enabled, Some(pref(Pref::AnimateKind(kind, !enabled))))
                    .view(look),
            );
        }
        form::sections(
            std::iter::once(preview.into())
                .chain(reading.view(look))
                .chain(density.view(look))
                .chain(motion.view(look))
                .chain(plays.view(look)),
        )
    }
}

/// Reduced motion turned on or off here or on Themes: the person's own
/// choice, which stops following the desktop, as Discord's switch does.
pub(in crate::settings) fn choose_reduced_motion(cx: &mut Cx<'_>, on: bool) {
    let before = cx.layout.reduced_motion();
    cx.layout.reduce_motion = on;
    cx.keep("reduce_motion", on);
    if cx.layout.sync_reduced_motion {
        cx.layout.sync_reduced_motion = false;
        cx.keep("sync_reduced_motion", false);
    }
    motion_changed(cx, before);
}

/// Following the desktop's reduced motion, or no longer: turned off, the
/// person's choice becomes what the desktop last said, so nothing moves
/// differently, as Discord's client does.
pub(super) fn sync_reduced_motion(cx: &mut Cx<'_>, on: bool) {
    let before = cx.layout.reduced_motion();
    cx.layout.sync_reduced_motion = on;
    cx.keep("sync_reduced_motion", on);
    if on {
        cx.request(Request::ReadSystemMotion);
    } else {
        let system = cx.layout.system_reduced_motion;
        cx.layout.reduce_motion = system;
        cx.keep("reduce_motion", system);
    }
    motion_changed(cx, before);
}

/// The desktop said whether it reduces motion: while synced to it, the
/// window follows.
pub fn system_motion(cx: &mut Cx<'_>, reduce: bool) {
    let before = cx.layout.reduced_motion();
    cx.layout.system_reduced_motion = reduce;
    motion_changed(cx, before);
}

/// What follows reduced motion, once it came or went: the themes' motion
/// and, as Discord's client overrides its animation settings, GIFs, emoji
/// and stickers, stilled as it comes and playing as chosen again as it
/// goes.
fn motion_changed(cx: &mut Cx<'_>, before: bool) {
    let now = cx.layout.reduced_motion();
    if now == before {
        return;
    }
    cx.themes.motion_changed(cx.layout.theme_performance, now);
    if cx.layout.animate_stilled != now {
        cx.layout.animate_stilled = now;
        cx.keep("animate_stilled", now);
    }
    cx.request(Request::Changed(Shown::Theme));
    cx.touch();
}
