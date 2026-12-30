//! Language and the formats used to show dates and times.

use iced::{Element, widget::container};
use yapfast_core::clock::DateFormat;
use yapfast_core::i18n::{Language, later, tr};

use super::{Page, Pref, pref};
use crate::{
    app::Message,
    controls, form,
    settings::{Card, Drop, Key},
};

const DATE_FORMATS: [&str; 3] = [
    later("Day/Month/Year"),
    later("Month/Day/Year"),
    later("Year-Month-Day"),
];
/// Auto, 12-hour and 24-hour, as `twelve_hour_clock` keeps them.
const TIME_FORMATS: [Option<bool>; 3] = [None, Some(true), Some(false)];

impl<'a> Page<'a> {
    pub(in crate::settings) fn language_time_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let prefs = &self.cx.layout.prefs;
        let date = prefs
            .date_format
            .and_then(|index| usize::try_from(index).ok())
            .filter(|&index| index < DATE_FORMATS.len())
            .unwrap_or_else(|| DateFormat::default_for(prefs.twelve_hour()) as usize);
        let time = TIME_FORMATS
            .iter()
            .position(|format| *format == prefs.twelve_hour_clock)
            .unwrap_or(0);
        let languages: Vec<&str> = std::iter::once(tr("System language"))
            .chain(Language::offered().map(Language::name))
            .collect();
        let language = self.card(Card::Language).push(
            self.row(Key::Language)
                .end(self.end_dropdown(
                    Drop::Language,
                    &languages,
                    prefs.language_place(),
                    |place| {
                        let choice = place
                            .checked_sub(1)
                            .and_then(|i| Language::offered().nth(i));
                        pref(Pref::Language(choice))
                    },
                ))
                .view(look),
        );
        let clock = self
            .card(Card::DateTime)
            .push(
                self.row(Key::TimeFormat)
                    .end(
                        container(controls::choices_within(
                            look.theme,
                            &[tr("Auto"), tr("12-hour"), tr("24-hour")],
                            time,
                            form::ROW_END,
                            |index| pref(Pref::TimeFormat(TIME_FORMATS[index])),
                        ))
                        .width(form::ROW_END),
                    )
                    .view(look),
            )
            .push(self.flip(Key::ClockSeconds, prefs.clock_seconds, Pref::Seconds))
            .push(
                self.row(Key::DateFormat)
                    .end(self.end_dropdown(
                        Drop::DateFormat,
                        &DATE_FORMATS.map(tr),
                        date,
                        |index| pref(Pref::DateFormat(index)),
                    ))
                    .view(look),
            );
        form::sections(language.view(look).into_iter().chain(clock.view(look)))
    }
}
