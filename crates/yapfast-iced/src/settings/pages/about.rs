//! About: the build, its updates and Yapfast's links.

use iced::{
    Element,
    widget::{column, row, text},
};

use super::{AccountEvent, Pref, account_message, pref};
use crate::settings::{Card, Event, Key, Page, build_tint};
use crate::{
    app::Message,
    controls::{Kind, action},
    fonts::BOLD,
    form,
    pictures::Icon,
};
use yapfast_core::i18n::tr;

/// About's links.
pub(super) const WEBSITE: &str = "https://yapfast.com";

pub(super) const GITHUB: &str = "https://github.com/yapfast/yapfast";

pub(super) const DISCORD: &str = "https://yapfast.com/discord-invite";

impl<'a> Page<'a> {
    pub(in crate::settings) fn about_page(self) -> Element<'a, Message> {
        let settings = self.s;
        let theme = self.cx.look.theme;
        let build = self.cx.build;
        let prefs = &self.cx.layout.prefs;
        let mut channel = row![
            text(tr(build.channel))
                .size(13)
                .font(BOLD)
                .color(build_tint(theme, build.tone))
        ];
        if !build.details.is_empty() {
            channel = channel.push(
                text(format!(" · {}", build.details))
                    .size(13)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None),
            );
        }
        let card = form::card(
            theme,
            form::beside(
                column![
                    text(build.headline.as_str())
                        .size(20)
                        .font(BOLD)
                        .color(theme.text)
                        .wrapping(text::Wrapping::None),
                    channel
                ]
                .spacing(4),
                crate::widgets::motion::copied(
                    action(
                        theme,
                        if settings.copied {
                            tr("Copied")
                        } else {
                            tr("Copy version")
                        },
                        Kind::Plain,
                        Some(crate::app::settings(Event::CopyVersion)),
                    ),
                    settings.copied,
                    theme.reduced_motion,
                ),
            ),
        );
        let look = self.cx.look;
        let updates = self
            .card(Card::Updates)
            .push(form::padded(
                column(self.updates_part()).spacing(form::TIGHT),
            ))
            .push(
                self.switch(
                    Key::CheckUpdates,
                    prefs.check_for_updates,
                    Some(pref(Pref::CheckUpdates(!prefs.check_for_updates))),
                )
                .view(look),
            )
            .push(
                self.switch(
                    Key::Nightlies,
                    prefs.update_nightlies,
                    prefs
                        .check_for_updates
                        .then(|| pref(Pref::Nightlies(!prefs.update_nightlies))),
                )
                .off((!prefs.check_for_updates).then_some(tr("Update checks are turned off.")))
                .view(look),
            )
            .push(
                form::setting(tr("Install updates automatically"))
                    .off(Some(tr("Not available yet.")))
                    .switch(theme, false, None)
                    .view(look),
            );
        let ink = crate::theme::rgb(theme.text);
        let link = |label, icon, page| -> Element<'a, Message> {
            action(
                theme,
                label,
                Kind::Plain,
                Some(account_message(AccountEvent::Open(page))),
            )
            .icon(look.icon(icon, 18, ink))
            .into()
        };
        let links = form::section(tr("Links")).push(form::padded(form::buttons([
            link(tr("Website"), Icon::Logo, WEBSITE),
            link("GitHub", Icon::GitHub, GITHUB),
            link("Discord", Icon::Discord, DISCORD),
        ])));
        let credits = text(
            tr("Icons from Solar by 480 Design (CC BY 4.0), many of them adapted, and from Lucide (ISC)."),
        )
        .size(12)
        .color(theme.faint);
        form::sections(
            std::iter::once(card)
                .chain(updates.view(look))
                .chain(links.view(look))
                .chain(std::iter::once(credits.into())),
        )
    }
}
