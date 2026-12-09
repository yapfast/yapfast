//! Language and the formats used to show dates and times.

use iced::{Element, widget::container};

use super::{Page, Pref, pref};
use crate::{
    app::Message,
    controls, form,
    settings::{Card, Drop, Event, Key},
};

const DATE_FORMATS: [&str; 3] = ["Day/Month/Year", "Month/Day/Year", "Year-Month-Day"];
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
            .unwrap_or_else(|| usize::from(prefs.twelve_hour()));
        let time = TIME_FORMATS
            .iter()
            .position(|format| *format == prefs.twelve_hour_clock)
            .unwrap_or(0);
        let language = self.card(Card::Language).push(
            self.row(Key::Language)
                .end(self.end_dropdown(Drop::Language, &["English"], 0, |_| {
                    crate::app::settings(Event::Drop(Drop::Language))
                }))
                .view(look),
        );
        let clock = self
            .card(Card::DateTime)
            .push(
                self.row(Key::TimeFormat)
                    .end(
                        container(controls::choices_within(
                            look.theme,
                            &["Auto", "12-hour", "24-hour"],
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
                    .end(
                        self.end_dropdown(Drop::DateFormat, &DATE_FORMATS, date, |index| {
                            pref(Pref::DateFormat(index))
                        }),
                    )
                    .view(look),
            );
        form::sections(language.view(look).into_iter().chain(clock.view(look)))
    }
}
