//! Game Overlay, as Discord's settings page of that name: whether the
//! people in a call show over a game, where, and how. See "Game Overlay" in
//! docs/voice.md.

use iced::Element;

use super::{Pref, pref};
use crate::settings::Page;
use crate::{
    app::Message,
    controls::{choices, slider},
    form::{self, switch},
    layout::{OVERLAY_OPACITY_MAX, OVERLAY_OPACITY_MIN, OverlayCorner, OverlayShow},
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn overlay_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let on = prefs.overlay_enabled();
        let mut parts = vec![
            form::title(theme, "Game Overlay"),
            switch("Enable in-game overlay", on, Some(pref(Pref::Overlay(!on))))
                .description(
                    "Disabled by default. Shows a lightweight, click-through voice HUD over games in a window or borderless fullscreen (never injects into games, so it stays anti-cheat safe; exclusive fullscreen is not supported). Use a keybind to toggle visibility or unlock interactive chat and call controls without Alt+Tabbing.",
                )
                .view(self.cx.look),
        ];
        if on && !self.cx.state.discord_show_game {
            parts.push(form::note(
                theme,
                "It shows while Game Activity detects the game you play: turn on Share your detected activities there.",
            ));
        }
        if !on {
            return form::page(parts);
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
        let opacity_slider = slider(
            "Background opacity",
            u32::from(opacity - OVERLAY_OPACITY_MIN),
            u32::from(OVERLAY_OPACITY_MAX - OVERLAY_OPACITY_MIN),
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
            (
                u32::from(OVERLAY_OPACITY_MAX - OVERLAY_OPACITY_MIN),
                "100%".into(),
            ),
        ])
        .shown(format!("{opacity}%"))
        .on_release(pref(Pref::KeepOverlayOpacity))
        .view(theme);
        parts.extend([
            form::rule(theme),
            form::group([
                form::heading(theme, "OVERLAY POSITION"),
                choices(
                    theme,
                    &["Top left", "Top right", "Bottom left", "Bottom right"],
                    corner,
                    |index| pref(Pref::OverlayCorner(index)),
                ),
            ]),
            form::group([
                form::heading(theme, "AVATAR SIZE"),
                choices(
                    theme,
                    &["Large", "Small"],
                    usize::from(prefs.overlay_small),
                    |index| pref(Pref::OverlaySmall(index == 1)),
                ),
            ]),
            form::group([
                form::heading(theme, "OPACITY"),
                opacity_slider,
                form::note(
                    theme,
                    "Adjusts the opacity of the overlay chips and interactive panel. Appearance follows your active Yapfast theme.",
                ),
            ]),
            form::group([
                form::heading(theme, "DISPLAY NAMES"),
                choices(
                    theme,
                    &["Always", "Only while speaking", "Never"],
                    names,
                    |index| pref(Pref::OverlayNames(index)),
                ),
            ]),
            form::group([
                form::heading(theme, "DISPLAY USERS"),
                choices(theme, &["Always", "Only while speaking"], users, |index| {
                    pref(Pref::OverlayUsers(index))
                }),
            ]),
            form::rule(theme),
            form::group([
                form::heading(theme, "KEYBINDS"),
                form::note(
                    theme,
                    "Configure global shortcuts for Toggle Game Overlay (show/hide HUD) and Toggle Overlay Lock (interact with chat and voice controls) in Settings → Keybinds.",
                ),
            ]),
        ]);
        form::page(parts)
    }
}
