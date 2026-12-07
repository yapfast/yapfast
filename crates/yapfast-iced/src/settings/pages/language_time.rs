//! Language and the formats used to show dates and times.

use iced::{Element, widget::radio};

use super::{Page, Pref, pref};
use crate::{
    app::Message,
    form,
    settings::{Drop, Event},
};

const DATE_FORMATS: [&str; 3] = ["Day/Month/Year", "Month/Day/Year", "Year-Month-Day"];

impl<'a> Page<'a> {
    pub(in crate::settings) fn language_time_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let date = prefs
            .date_format
            .and_then(|index| usize::try_from(index).ok())
            .filter(|&index| index < DATE_FORMATS.len())
            .unwrap_or_else(|| usize::from(prefs.twelve_hour()));
        let formats = [
            ("Auto", None),
            ("12-hour", Some(true)),
            ("24-hour", Some(false)),
        ];
        let mut time = vec![form::heading(theme, "TIME FORMAT")];
        time.extend(formats.map(|(label, format)| -> Element<'a, Message> {
            radio(label, format, Some(prefs.twelve_hour_clock), |choice| {
                pref(Pref::TimeFormat(choice))
            })
            .text_size(14)
            .size(18)
            .style(move |_, _| radio::Style {
                background: iced::Color::TRANSPARENT.into(),
                dot_color: theme.accent,
                border_width: 1.0,
                border_color: theme.faint,
                text_color: Some(theme.text),
            })
            .into()
        }));
        time.push(form::note(theme, "Auto follows your system's time format."));
        time.push(
            form::switch(
                "Show seconds",
                prefs.clock_seconds,
                Some(pref(Pref::Seconds(!prefs.clock_seconds))),
            )
            .description("Include seconds in message timestamps.")
            .view(self.cx.look),
        );
        form::page([
            form::title(theme, "Language & Time"),
            form::group([
                form::heading(theme, "LANGUAGE"),
                self.dropdown(Drop::Language, &["English"], 0, |_| {
                    crate::app::settings(Event::Drop(Drop::Language))
                }),
            ]),
            form::group(time),
            form::group([
                form::heading(theme, "DATE FORMAT"),
                self.dropdown(Drop::DateFormat, &DATE_FORMATS, date, |index| {
                    pref(Pref::DateFormat(index))
                }),
            ]),
        ])
    }
}
