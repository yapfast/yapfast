//! Language & Time: the language the window reads in and the clock its
//! times read on, as Discord's page of that name offers them.

use iced::Element;
use yapfast_core::i18n::{Language, tr};

use super::{Pref, pref};
use crate::{
    app::Message,
    form,
    settings::{Drop, Event, Page},
    time_format::TimeFormat,
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn language_time_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let languages = std::iter::once(tr("System language").to_owned())
            .chain(
                Language::offered()
                    .into_iter()
                    .map(|language| language.name().to_owned()),
            )
            .collect();
        let formats = TimeFormat::ALL
            .iter()
            .map(|format| format.label().to_owned())
            .collect();
        let chosen_format = TimeFormat::ALL
            .iter()
            .position(|&format| format == prefs.time_format());
        form::page([
            form::title(theme, tr("Language & Time")),
            form::group([
                form::heading(theme, tr("LANGUAGE")),
                form::dropdown(
                    languages,
                    Some(prefs.language_place()),
                    self.s.open == Some(Drop::Language),
                    crate::app::settings(Event::Drop(Drop::Language)),
                    |place| pref(Pref::Language(place)),
                )
                .width(280.0)
                .view(self.cx.look),
            ]),
            form::group([
                form::heading(theme, tr("TIME FORMAT")),
                form::dropdown(
                    formats,
                    chosen_format,
                    self.s.open == Some(Drop::TimeFormat),
                    crate::app::settings(Event::Drop(Drop::TimeFormat)),
                    |place| pref(Pref::TimeFormat(TimeFormat::ALL[place])),
                )
                .width(280.0)
                .view(self.cx.look),
                form::note(
                    theme,
                    tr("Auto follows the clock your system's regional settings use."),
                ),
            ]),
        ])
    }
}
