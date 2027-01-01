//! Game Overlay, as Discord's settings page of that name: whether it's on,
//! its shortcut, how it looks over a game, and the games it stays off.

use iced::Element;
use yapfast_core::{
    i18n::{self, tr},
    keybinds,
};

use super::{Pref, pref};
use crate::{
    app::Message,
    controls::{Kind, action, slider},
    form,
    overlay::{OPACITY_LEAST, VOICE_SCALE_LEAST, VOICE_SCALE_MOST},
    settings::{Card, Event, Key, Page, Section},
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn overlay_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let kept = &self.cx.layout.overlay;
        if !crate::overlay::supported() {
            let why = self.card(Card::Overlay).push(
                form::setting(tr("Your desktop can't show it"))
                    .hint(tr("The Game Overlay isn't supported on this platform yet."))
                    .view(look),
            );
            return form::sections(why.view(look));
        }
        let mut card = self.card(Card::Overlay).push(
            self.switch(Key::Overlay, kept.on, Some(pref(Pref::Overlay(!kept.on))))
                .view(look),
        );
        if !kept.on {
            return form::sections(card.view(look));
        }
        card = card.push(
            self.row(Key::OverlayShortcut)
                .hint(self.overlay_shortcut())
                .end(action(
                    theme,
                    tr("Change"),
                    Kind::Plain,
                    Some(crate::app::settings(Event::Open(Section::Keybinds))),
                ))
                .view(look),
        );
        card = card.push(
            self.switch(
                Key::OverlayGamesOnly,
                kept.games_only,
                Some(pref(Pref::OverlayGamesOnly(!kept.games_only))),
            )
            .view(look),
        );
        let least = u32::from(OPACITY_LEAST);
        let opacity = u32::from(kept.opacity).max(least);
        let scale_least = u32::from(VOICE_SCALE_LEAST);
        let scale_most = u32::from(VOICE_SCALE_MOST);
        let voice_scale = u32::from(kept.voice_scale).clamp(scale_least, scale_most);
        let display = self
            .card(Card::OverlayDisplay)
            .push(
                self.row(Key::OverlayOpacity)
                    .below(
                        slider(
                            tr("Background opacity"),
                            opacity - least,
                            100 - least,
                            move |value| pref(Pref::OverlayOpacity((value + least) as u8, false)),
                        )
                        .step(5)
                        .on_release(pref(Pref::OverlayOpacity(opacity as u8, true)))
                        .shown(format!("{opacity}%"))
                        .inline()
                        .view(theme),
                    )
                    .view(look),
            )
            .push(
                self.row(Key::OverlayVoiceScale)
                    .below(
                        slider(
                            tr("Voice list size"),
                            voice_scale - scale_least,
                            scale_most - scale_least,
                            move |value| {
                                pref(Pref::OverlayVoiceScale((value + scale_least) as u8, false))
                            },
                        )
                        .step(5)
                        .on_release(pref(Pref::OverlayVoiceScale(voice_scale as u8, true)))
                        .shown(format!("{voice_scale}%"))
                        .inline()
                        .view(theme),
                    )
                    .view(look),
            )
            .push(
                self.switch(
                    Key::OverlaySpeaking,
                    kept.speaking_only,
                    Some(pref(Pref::OverlaySpeaking(!kept.speaking_only))),
                )
                .view(look),
            )
            .push(
                self.switch(
                    Key::OverlayMessages,
                    kept.messages,
                    Some(pref(Pref::OverlayMessages(!kept.messages))),
                )
                .view(look),
            );
        let mut games = self.card(Card::OverlayGames);
        if kept.games.is_empty() {
            games = games.push(
                form::setting(tr("No games yet"))
                    .hint(tr("Games you play with the overlay on are listed here."))
                    .view(look),
            );
        }
        for game in &kept.games {
            games = games.push(
                form::setting(game.name.as_str())
                    .switch(
                        theme,
                        !game.off,
                        Some(pref(Pref::OverlayGame(game.id.clone(), game.off))),
                    )
                    .view(look),
            );
        }
        form::sections(
            card.view(look)
                .into_iter()
                .chain(display.view(look))
                .chain(games.view(look)),
        )
    }

    /// The shortcut that opens it, and what the desktop did with it.
    fn overlay_shortcut(self) -> String {
        let bound =
            self.cx.layout.keybinds.iter().find(|binding| {
                binding.action == keybinds::Action::ToggleOverlay && binding.enabled
            });
        let Some((binding, keys)) = bound.and_then(|b| Some((b, b.keys.as_ref()?))) else {
            return tr("It has none. Add a keybind for Toggle Game Overlay.").to_owned();
        };
        let name = keys.name();
        let given = self
            .cx
            .keybinds
            .status
            .as_ref()
            .and_then(|status| status.given.get(&binding.shortcut_id()));
        match given {
            Some(given) if given.is_empty() => i18n::fill(
                tr(
                    "{}, but your desktop hasn't given it the keys. Allow it in your desktop's shortcut settings, or have a shortcut of your own run: yapfast --overlay toggle",
                ),
                &[&name],
            ),
            _ => name,
        }
    }
}
