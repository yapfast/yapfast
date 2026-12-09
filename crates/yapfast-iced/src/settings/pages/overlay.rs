//! Game Overlay, as Discord's settings page of that name: whether the
//! people in a call show over a game, where, and how. What it shows is in
//! docs/client/calls.md.

use iced::{
    Element,
    widget::{container, text},
};

use super::{Pref, pref};
use crate::settings::{Card, Key, Page};
use crate::{
    app::Message,
    controls::{choices, choices_within, slider},
    fonts::MEDIUM,
    form,
    layout::{OVERLAY_OPACITY_MAX, OVERLAY_OPACITY_MIN, OverlayCorner, OverlayShow},
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn overlay_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let prefs = &self.cx.layout.prefs;
        let on = prefs.overlay_enabled();
        let mut enable = self.switch(Key::Overlay, on, Some(pref(Pref::Overlay(!on))));
        if on && !self.cx.state.discord_show_game {
            enable = enable.hint(
                "It shows while Game Activity detects the game you play: turn on Share the game you play there.",
            );
        }
        let overlay = self.card(Card::Overlay).push(enable.view(look));
        if !on {
            return form::sections(overlay.view(look));
        }
        let corner = OverlayCorner::ALL
            .iter()
            .position(|corner| *corner == prefs.overlay_corner)
            .unwrap_or(0);
        let names = OverlayShow::ALL
            .iter()
            .position(|show| *show == prefs.overlay_names)
            .unwrap_or(0);
        let users = usize::from(prefs.overlay_users != OverlayShow::Always);
        let opacity = prefs.overlay_opacity();
        let span = u32::from(OVERLAY_OPACITY_MAX - OVERLAY_OPACITY_MIN);
        let opacity_slider = slider(
            "Background opacity",
            u32::from(opacity - OVERLAY_OPACITY_MIN),
            span,
            |value| {
                pref(Pref::OverlayOpacity(
                    OVERLAY_OPACITY_MIN.saturating_add(value as u8),
                ))
            },
        )
        .step(5)
        .marks(vec![
            (0, "30%".into()),
            (20, "50%".into()),
            (45, "75%".into()),
            (span, "100%".into()),
        ])
        .on_release(pref(Pref::KeepOverlayOpacity))
        .inline()
        .view(theme);
        let within = |options: &'static [&'static str], current, make: fn(usize) -> Pref| {
            container(choices_within(
                theme,
                options,
                current,
                form::ROW_END,
                move |index| pref(make(index)),
            ))
            .width(form::ROW_END)
        };
        let display = self
            .card(Card::OverlayDisplay)
            .push(
                self.row(Key::OverlayCorner)
                    .below(choices(
                        theme,
                        &["Top left", "Top right", "Bottom left", "Bottom right"],
                        corner,
                        |index| pref(Pref::OverlayCorner(index)),
                    ))
                    .view(look),
            )
            .push(
                self.row(Key::OverlaySmall)
                    .end(within(
                        &["Large", "Small"],
                        usize::from(prefs.overlay_small),
                        |index| Pref::OverlaySmall(index == 1),
                    ))
                    .view(look),
            )
            .push(
                self.row(Key::OverlayOpacity)
                    .end(
                        text(format!("{opacity}%"))
                            .size(13)
                            .font(MEDIUM)
                            .color(theme.text),
                    )
                    .below(opacity_slider)
                    .view(look),
            )
            .push(
                self.row(Key::OverlayNames)
                    .below(choices(
                        theme,
                        &["Always", "Only while speaking", "Never"],
                        names,
                        |index| pref(Pref::OverlayNames(index)),
                    ))
                    .view(look),
            )
            .push(
                self.row(Key::OverlayUsers)
                    .end(within(
                        &["Always", "Only while speaking"],
                        users,
                        Pref::OverlayUsers,
                    ))
                    .view(look),
            );
        form::sections(overlay.view(look).into_iter().chain(display.view(look)))
    }
}
