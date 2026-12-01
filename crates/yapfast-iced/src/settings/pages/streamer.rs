//! Streamer Mode, as Discord's page under App Settings: whether it's on and
//! why, when it comes on by itself, how much it hides (four levels, each
//! previewed on a sample row, which is how one is chosen), what it covers,
//! the peek, the blur's reach and the bars' ink, and what else it does while
//! on (Discord's Disable Sounds and Disable Notifications).
// ytheme-ok-file: spaced as Settings' other pages are; the corners are the
// theme's (`theme.radius`).

use iced::{
    Alignment, Element, Length,
    widget::{button, column, container, row, text},
};

use crate::{
    app::Message,
    controls::{Kind, action, slider},
    fonts::{BOLD, MEDIUM},
    form::{self, switch},
    privacy::{self, Change, Event, Level, MOST_PX, Surface},
    settings::Page,
};
use yapfast_iced_kit::widgets::cover;

fn set(change: Change) -> Message {
    Message::Privacy(Event::Set(change))
}

impl<'a> Page<'a> {
    pub(in crate::settings) fn streamer_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.streamer_mode;
        let mut parts = vec![form::title(theme, "Streamer Mode"), self.status()];

        parts.push(form::group([
            form::heading(theme, "TURN ON BY ITSELF"),
            switch(
                "While you share your screen",
                prefs.while_sharing,
                Some(set(Change::WhileSharing(!prefs.while_sharing))),
            )
            .description("From Go Live's start to its end, in any call.")
            .view(self.cx.look),
            switch(
                "While a capture program runs",
                prefs.while_capturing,
                Some(set(Change::WhileCapturing(!prefs.while_capturing))),
            )
            .description(
                "As Discord finds OBS and XSplit: Yapfast looks every few seconds for the programs listed below, by their process names.",
            )
            .view(self.cx.look),
        ]));
        if prefs.while_capturing {
            parts.push(
                form::field(
                    theme,
                    "streamer-capture-apps",
                    "Program names, separated by commas",
                    &prefs.capture_apps.join(", "),
                )
                .on_input(|typed| set(Change::CaptureApps(typed)))
                .into(),
            );
        }
        parts.push(form::note(
            theme,
            "A Toggle Streamer Mode keybind (Keybinds) and the voice panel's button turn it on and off by hand.",
        ));

        parts.push(form::rule(theme));
        parts.push(form::group([
            form::heading(theme, "HOW MUCH IT HIDES"),
            self.levels(prefs.level()),
            form::note(theme, level_note(prefs.level())),
        ]));
        if crate::renderer::gpu() {
            parts.push(form::note(
                theme,
                "Drawing with the GPU, Soft and Strong draw as Hidden: only the CPU renderer blurs.",
            ));
        }

        parts.push(form::rule(theme));
        let mut covers = vec![
            form::heading(theme, "WHAT IT COVERS"),
            switch(
                "Choose a level for each",
                prefs.each,
                Some(set(Change::Each(!prefs.each))),
            )
            .description("Each surface below can then hide more or less than the rest.")
            .view(self.cx.look),
        ];
        for surface in Surface::ALL {
            let on = prefs.covers(surface);
            covers.push(
                switch(surface.label(), on, Some(set(Change::Cover(surface, !on))))
                    .description(surface.description())
                    .view(self.cx.look),
            );
            if on && prefs.each {
                covers.push(self.surface_level(surface, prefs.own_level(surface)));
            }
        }
        parts.push(form::group(covers));

        parts.push(form::rule(theme));
        parts.push(form::group([
            form::heading(theme, "PEEK"),
            switch(
                "Show what's under the pointer",
                prefs.peek,
                Some(set(Change::Peek(!prefs.peek))),
            )
            .description(
                "Resting the pointer on something covered shows it until the pointer leaves.",
            )
            .view(self.cx.look),
            switch(
                "Peek at Redacted too",
                prefs.peek_redacted,
                prefs
                    .peek
                    .then(|| set(Change::PeekRedacted(!prefs.peek_redacted))),
            )
            .description(
                "Off, a redacted surface never shows what's under its bars, pointer or not.",
            )
            .view(self.cx.look),
        ]));

        parts.push(form::rule(theme));
        let most = MOST_PX as u32;
        let soft = prefs.soft_px.round().clamp(1.0, MOST_PX) as u32;
        let strong = prefs.strong_px.round().clamp(1.0, MOST_PX) as u32;
        let bar = prefs.bar();
        let wrong = yapfast_core::themes::package::parse_colour(&prefs.bar_colour).is_none();
        parts.push(form::group([
            form::heading(theme, "LOOK"),
            slider("Soft blur", soft - 1, most - 1, |value| {
                set(Change::Reach {
                    strong: false,
                    px: value + 1,
                })
            })
            .step(1)
            .shown(format!("{soft} px"))
            .view(theme),
            slider("Strong blur", strong - 1, most - 1, |value| {
                set(Change::Reach {
                    strong: true,
                    px: value + 1,
                })
            })
            .step(1)
            .shown(format!("{strong} px"))
            .view(theme),
            form::colour_row(
                theme,
                "Redaction bars",
                bar,
                &prefs.bar_colour,
                wrong,
                |typed| set(Change::BarColour(typed)),
            )
            .view(),
        ]));

        parts.push(form::rule(theme));
        parts.push(form::group([
            form::heading(theme, "WHILE IT'S ON"),
            switch(
                "Silence sounds",
                prefs.silence_sounds,
                Some(set(Change::SilenceSounds(!prefs.silence_sounds))),
            )
            .description(
                "No message, call or other sound from Yapfast, as Discord's Disable Sounds.",
            )
            .view(self.cx.look),
            switch(
                "Keep notifications back",
                prefs.silence_notifications,
                Some(set(Change::SilenceNotifications(
                    !prefs.silence_notifications,
                ))),
            )
            .description("No desktop notifications at all, as Discord's Disable Notifications.")
            .view(self.cx.look),
            switch(
                "Say it's on over the conversation",
                prefs.banner,
                Some(set(Change::Banner(!prefs.banner))),
            )
            .description("A strip at the top with a button to turn it off.")
            .view(self.cx.look),
        ]));
        form::page(parts)
    }

    /// Whether it's on, why, and the button that turns it on or off.
    fn status(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let shown = self.cx.privacy;
        let reasons = shown.reasons;
        let mut why: Vec<String> = Vec::new();
        if reasons.hand {
            why.push("you turned it on".to_owned());
        }
        if reasons.sharing {
            why.push("you're sharing your screen".to_owned());
        }
        if reasons.capturing {
            why.push("a capture program is running".to_owned());
        }
        #[cfg(feature = "plugins")]
        {
            let asks = self.cx.app.plugin_privacy();
            for (name, reason) in &asks.on {
                why.push(match reason {
                    Some(reason) => format!("{name} asked: {reason}"),
                    None => format!("{name} asked"),
                });
            }
            for (name, reason) in &asks.off {
                why.push(match reason {
                    Some(reason) => format!("{name} keeps it off: {reason}"),
                    None => format!("{name} keeps it off"),
                });
            }
        }
        let said = if shown.on {
            format!("On: {}.", why.join(", "))
        } else if reasons.suppressed {
            "Off: you turned it off, until whatever turned it on stops.".to_owned()
        } else if reasons.plugins_off > 0 {
            format!("Off: {}.", why.join(", "))
        } else {
            "Off.".to_owned()
        };
        let label = if shown.on { "Turn off" } else { "Turn on" };
        let toggle = action(
            theme,
            label,
            if shown.on { Kind::Plain } else { Kind::Primary },
            Some(Message::Privacy(Event::Toggle)),
        );
        form::card(
            theme,
            row![
                self.cx.look.glyph(
                    crate::pictures::Icon::EyeOff,
                    24,
                    if shown.on { theme.accent } else { theme.muted }
                ),
                column![
                    text(if shown.on {
                        "Streamer mode is on"
                    } else {
                        "Streamer mode is off"
                    })
                    .size(16)
                    .font(BOLD)
                    .color(theme.text),
                    text(said).size(14).color(theme.muted),
                ]
                .spacing(2)
                .width(Length::Fill),
                toggle
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
    }

    /// The four levels, each a sample row under its cover: choosing one
    /// is a click on it.
    fn levels(self, chosen: Level) -> Element<'a, Message> {
        let mut levels = row![].spacing(8);
        for level in Level::ALL {
            levels =
                levels.push(self.level_card(level, level == chosen, set(Change::Level(level))));
        }
        levels.into()
    }

    fn level_card(self, level: Level, chosen: bool, choose: Message) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.streamer_mode;
        let mut look = privacy::look(prefs, level, theme, self.cx.scale);
        // A preview shows the cover as it stays, pointer or not.
        look.peek = false;
        // The blur fades into the card's ground round it (its bleed), as
        // it does into a row's padding in the lists.
        let sample = cover::cover(self.sample_row(), look);
        let (ring, width) = if chosen {
            (theme.accent, 2.0)
        } else {
            (theme.line, 1.0)
        };
        let radius = theme.radius(8.0);
        let ground = theme.wash(0.04);
        let face = container(
            column![
                text(format!("{} {}", level.number(), level.label()))
                    .size(13)
                    .font(MEDIUM)
                    .color(if chosen { theme.text } else { theme.muted }),
                sample,
            ]
            // Past the blur's bleed, so the label and the ring stay sharp.
            .spacing(12),
        )
        .padding(12)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(ground.into()),
            border: iced::Border {
                color: ring,
                width,
                radius: radius.into(),
            },
            ..Default::default()
        });
        button(face)
            .padding(0)
            .width(Length::FillPortion(1))
            .on_press(choose)
            .style(|_, _| button::Style::default())
            .into()
    }

    /// A DM row as the sample every level covers: a face, a name, a line.
    fn sample_row(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        row![
            cover::mark(
                self.cx.avatar(None, "Sam", 28.0, 14.0, 1.0),
                cover::Mark::Shape(14.0)
            ),
            column![
                text("Sam Rivers").size(14).font(MEDIUM).color(theme.text),
                text("see you at 8").size(12).color(theme.muted),
            ]
            .spacing(1),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    /// A surface's own level: the shared one, or one of the four.
    fn surface_level(self, surface: Surface, own: Option<Level>) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let current = own.map_or(0, |level| usize::from(level.number()));
        let options = ["Same as above", "Soft", "Strong", "Hidden", "Redacted"];
        container(crate::controls::choices_within(
            theme,
            &options,
            current,
            560.0,
            move |index| {
                set(Change::SurfaceLevel(
                    surface,
                    u8::try_from(index).ok().and_then(Level::from_number),
                ))
            },
        ))
        .padding(iced::Padding {
            left: 16.0,
            ..iced::Padding::ZERO
        })
        .into()
    }
}

/// What a level does, under the chooser.
fn level_note(level: Level) -> &'static str {
    match level {
        Level::Soft => "A light blur: the shapes of words and faces still read, the words don't.",
        Level::Strong => "A heavy blur: nothing reads, colours and lines still show.",
        Level::Hidden => {
            "No words drawn at all, not even blurred: a soft shape for each word and each face."
        }
        Level::Redacted => {
            "No words drawn at all: a solid bar over each line and a solid square or circle for each face, as a redacted document."
        }
    }
}
