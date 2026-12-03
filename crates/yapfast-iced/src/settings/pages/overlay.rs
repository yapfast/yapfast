//! Game Overlay, as Discord's settings page of that name: whether the
//! people in a call show over a game, where, and how. See "Game Overlay" in
//! docs/voice.md.

use iced::Element;

use super::{Pref, pref};
use crate::settings::Page;
use crate::{
    app::Message,
    controls::choices,
    form::{self, switch},
    layout::{OverlayCorner, OverlayShow},
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn overlay_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let on = prefs.overlay.unwrap_or(true);
        let mut parts = vec![
            form::title(theme, "Game Overlay"),
            switch("Enable in-game overlay", on, Some(pref(Pref::Overlay(!on))))
                .description(
                    "While you're in a call and playing a game, the people in the call show in a corner of the screen, ringed while they speak. It shows over games in a window or borderless window, not in exclusive full screen.",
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
        ]);
        form::page(parts)
    }
}
