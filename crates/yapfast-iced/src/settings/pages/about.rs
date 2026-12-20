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
            ),
        );
        let look = self.cx.look;
        use crate::desktop::UpdateChannel::{Nightly, Source, Stable};
        let choices = crate::updates::choices(self.cx.layout);
        let shown = crate::updates::shown(self.cx.layout).unwrap_or_default();
        let busy = shown.installing || shown.status == crate::desktop::UpdateStatus::Checking;
        let paused = if !prefs.check_for_updates {
            Some(tr("Update checks are turned off."))
        } else if !shown.supported {
            Some(tr("This channel cannot install updates for this copy."))
        } else {
            None
        };
        let channels = [
            (Stable, tr("Stable")),
            (Nightly, tr("Nightly")),
            (Source, tr("Source (git rebuild)")),
        ];
        let updates = self
            .card(Card::Updates)
            .push(form::padded(
                column(self.updates_part()).spacing(form::TIGHT),
            ))
            .push(
                self.switch(
                    Key::CheckUpdates,
                    prefs.check_for_updates,
                    (!shown.installing && shown.status != crate::desktop::UpdateStatus::Checking)
                        .then(|| pref(Pref::CheckUpdates(!prefs.check_for_updates))),
                )
                .view(look),
            )
            .push(
                form::setting(tr("Update channel"))
                    .id("update-nightlies")
                    .hint(tr("Changing channels turns off automatic installation."))
                    .below(form::buttons(channels.map(|(channel, name)| {
                        let selected = channel == choices.channel;
                        action(
                            theme,
                            name,
                            if selected { Kind::Primary } else { Kind::Plain },
                            (!selected && !busy).then(|| pref(Pref::Channel(channel))),
                        )
                        .into()
                    })))
                    .view(look),
            )
            .push(
                form::setting(tr("Install updates automatically"))
                    .id("auto-install")
                    .hint(if shown.staged {
                        tr("Update staged. It will apply on the next launch.")
                    } else if choices.channel == Source {
                        tr("Fast-forward a clean main checkout and run Cargo to rebuild Yapfast.")
                    } else {
                        tr("Download and install verified updates automatically.")
                    })
                    .off(paused)
                    .switch(
                        theme,
                        choices.automatic,
                        (paused.is_none() && !busy)
                            .then(|| pref(Pref::AutoInstall(!choices.automatic, choices.channel))),
                    )
                    .view(look),
            )
            .push(
                form::setting(tr("Apply timing"))
                    .id("apply-timing")
                    .hint(tr(
                        "Idle waits for a minute without input, calls, streams or a message draft.",
                    ))
                    .below(form::buttons(
                        [
                            (false, tr("On next launch")),
                            (true, tr("Automatically when idle")),
                        ]
                        .map(|(idle, name)| {
                            action(
                                theme,
                                name,
                                if idle == choices.idle {
                                    Kind::Primary
                                } else {
                                    Kind::Plain
                                },
                                (choices.automatic && idle != choices.idle)
                                    .then(|| pref(Pref::WhenIdle(idle))),
                            )
                            .into()
                        }),
                    ))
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
