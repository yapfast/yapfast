//! Fluxer: the accounts signed in on this computer, and adding one, with what
//! its instance said about itself before a password is asked for.

use iced::{
    Alignment, Element, Length,
    widget::{column, container, row, text},
};

use crate::{
    app::Message,
    controls::{Kind, action},
    fluxer::{Event, Fluxer, Section, Step},
    form,
    settings::Page,
};

/// The message an event becomes.
fn said(event: Event) -> Message {
    Message::Fluxer(event)
}

impl<'a> Page<'a> {
    pub(in crate::settings) fn fluxer_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let fluxer: &Fluxer = self.cx.fluxer;
        let section = &fluxer.section;
        let mut parts = vec![
            form::title(theme, "Fluxer"),
            form::note(
                theme,
                "Each Fluxer account is its own login, on fluxer.com or on any server you \
                 run, and two accounts never wait for each other.",
            ),
        ];
        if let Some(sign_in) = &section.sign_in {
            parts.push(self.fluxer_sign_in(section, sign_in));
        } else {
            if section.accounts.is_empty() {
                parts.push(form::note(
                    theme,
                    "No Fluxer account is signed in on this computer yet.",
                ));
            } else {
                parts.push(self.fluxer_list(section));
            }
            parts.push(self.fluxer_start(section));
            if let Some(sign_in) = &section.sign_in {
                parts.push(self.fluxer_sign_in(section, sign_in));
            }
            if !section.accounts.is_empty() {
                parts.push(self.fluxer_rooms(fluxer));
                parts.push(self.fluxer_search(fluxer));
                parts.push(self.fluxer_threads(section));
                parts.push(self.fluxer_expressions(fluxer));
                parts.push(self.fluxer_discovery(fluxer));
                parts.push(self.fluxer_gifs(fluxer));
            }
        }
        form::page(parts)
    }

    /// Searching the showing guild's messages, and what the search found.
    ///
    /// The term stays in the field after a search, so a second one narrows the
    /// first rather than starting again from nothing.
    fn fluxer_search(self, fluxer: &'a Fluxer) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let mut panel = column![text("Search").size(15).color(theme.text)]
            .spacing(8)
            .width(Length::Fill);
        panel = panel.push(
            row![
                form::entry(
                    theme,
                    "fluxer-search",
                    "Search this guild",
                    &fluxer.search_query
                )
                .on_input(|text| said(Event::Search(text)))
                .on_submit(said(Event::RunSearch)),
                action(
                    theme,
                    if fluxer.searching {
                        "Searching…"
                    } else {
                        "Search"
                    },
                    Kind::Primary,
                    (!fluxer.searching).then_some(said(Event::RunSearch)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        if fluxer.results.is_empty() {
            panel = panel.push(form::note(
                theme,
                "Nothing found: a search reads the guild whose rooms are shown.",
            ));
        }
        for row in &fluxer.results {
            let line = row![
                text(row.author.clone()).size(13).color(theme.secondary),
                text(row.body.clone())
                    .size(13)
                    .color(theme.text)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            panel = panel.push(line);
        }
        panel.into()
    }

    /// The guild's active threads, each openable as a room.
    ///
    /// A thread is a channel, so opening one is opening a room: the same
    /// timeline draws it, with the same bound of one room at a time.
    fn fluxer_threads(self, section: &'a Section) -> Element<'a, Message> {
        let theme = self.cx.look.theme;

        let mut panel = column![text("Threads").size(15).color(theme.text)]
            .spacing(8)
            .width(Length::Fill);

        if section.threads.is_empty() {
            panel = panel.push(form::note(
                theme,
                "No threads yet: they appear when a guild's own list arrives.",
            ));
        }

        for thread in &section.threads {
            let label = if thread.archived {
                format!("{} (archived)", thread.name)
            } else {
                thread.name.clone()
            };

            panel = panel.push(action(
                theme,
                label,
                Kind::Plain,
                Some(said(Event::Open(thread.id.clone()))),
            ));
        }

        if let Some(guild) = &section.guild {
            panel = panel.push(action(
                theme,
                "Refresh",
                Kind::Primary,
                Some(said(Event::Threads(guild.clone()))),
            ));
        }

        panel.into()
    }

    /// A guild's emoji and stickers, which a composer offers.
    ///
    /// A press puts the name in the draft, which is what a picker does: the
    /// draft is the message, so nothing else has to agree.
    fn fluxer_expressions(self, fluxer: &'a Fluxer) -> Element<'a, Message> {
        let theme = self.cx.look.theme;

        if fluxer.emoji.is_empty() && fluxer.stickers.is_empty() {
            return form::note(
                theme,
                "This guild has no emoji or stickers of its own, or none has arrived yet.",
            );
        }

        let mut panel = column![text("Emoji and stickers").size(15).color(theme.text)]
            .spacing(8)
            .width(Length::Fill);

        let mut line = row![].spacing(6);

        for expression in fluxer.emoji.iter().chain(&fluxer.stickers) {
            let label = if expression.sticker {
                format!("[{}]", expression.name)
            } else {
                format!(":{}:", expression.name)
            };

            let draft = format!("{} {}", fluxer.draft, expression.name);

            line = line.push(action(
                theme,
                label,
                Kind::Plain,
                Some(said(Event::Draft(draft))),
            ));
        }

        panel = panel.push(line);

        panel.into()
    }

    /// The guilds this account's instance lists for anybody to join.
    fn fluxer_discovery(self, fluxer: &'a Fluxer) -> Element<'a, Message> {
        let theme = self.cx.look.theme;

        let mut panel = column![text("Discover").size(15).color(theme.text)]
            .spacing(8)
            .width(Length::Fill);

        if fluxer.listed.is_empty() {
            panel = panel.push(form::note(
                theme,
                "Nothing listed yet: an instance's public guilds appear here.",
            ));
        }

        for (guild, name, _icon) in &fluxer.listed {
            let line = row![
                text(name.clone()).width(Length::Fill),
                action(
                    theme,
                    "Join",
                    Kind::Plain,
                    Some(said(Event::Join(guild.clone()))),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center);

            panel = panel.push(line);
        }

        panel = panel.push(action(
            theme,
            "Browse",
            Kind::Primary,
            Some(said(Event::Browse)),
        ));

        panel.into()
    }

    /// The GIF picker, which finds one and sends it.
    fn fluxer_gifs(self, fluxer: &'a Fluxer) -> Element<'a, Message> {
        let theme = self.cx.look.theme;

        let mut panel = column![text("GIFs").size(15).color(theme.text)]
            .spacing(8)
            .width(Length::Fill);

        if fluxer.gifs.is_empty() {
            panel = panel.push(form::note(
                theme,
                "No GIF yet: searching finds one on the instance's own provider.",
            ));
        }

        let mut line = row![].spacing(6);

        for item in &fluxer.gifs {
            let label = format!("GIF {}", item.id);

            line = line.push(action(
                theme,
                label,
                Kind::Plain,
                Some(said(Event::SendGif(item.url.clone()))),
            ));
        }

        if !fluxer.gifs.is_empty() {
            panel = panel.push(line);
        }

        panel = panel.push(action(
            theme,
            "Search",
            Kind::Primary,
            Some(said(Event::Gif(fluxer.gif_query.clone()))),
        ));

        panel.into()
    }

    /// The rooms an account's list gave, and the open one's timeline.
    ///
    /// This is the Fluxer timeline: a room is opened from here, its messages
    /// are drawn oldest first with their author and their reactions, and only
    /// the open room keeps any, which is the bound the core's tracker keeps too.
    fn fluxer_rooms(self, fluxer: &'a crate::fluxer::Fluxer) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let raised = theme.raised;
        let rooms = fluxer.rooms.all();
        let mut panel = column![].spacing(10).width(Length::Fill);
        if rooms.is_empty() {
            return form::note(
                theme,
                "No rooms yet: a room appears here once an account's server list arrives.",
            );
        }
        for (key, room) in &rooms {
            let open = fluxer.rooms.open_key() == Some(key.as_str());
            let name = if room.name.is_empty() {
                "a room".to_owned()
            } else {
                room.name.clone()
            };
            let pick = if open {
                said(Event::Close)
            } else {
                said(Event::Open((*key).clone()))
            };
            panel = panel.push(
                row![
                    text(name).size(14).color(theme.text).width(Length::Fill),
                    action(
                        theme,
                        if open { "Close" } else { "Open" },
                        if open { Kind::Plain } else { Kind::Primary },
                        Some(pick),
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        if let Some(room) = fluxer.rooms.open() {
            let mut timeline = column![].spacing(6).width(Length::Fill);
            if room.timeline.is_empty() {
                timeline = timeline.push(text("Nothing here yet.").size(13).color(theme.secondary));
            }
            for row in room.timeline.rows() {
                let mut line = column![
                    row![
                        text(row.author.clone()).size(13).color(theme.text),
                        text(if row.edited { "edited" } else { "" })
                            .size(11)
                            .color(theme.secondary),
                    ]
                    .spacing(6),
                    text(row.body.clone()).size(14).color(theme.text),
                ]
                .spacing(2)
                .width(Length::Fill);
                if row.attachments > 0 {
                    line = line.push(
                        text(format!(
                            "{} attachment{}",
                            row.attachments,
                            if row.attachments == 1 { "" } else { "s" }
                        ))
                        .size(12)
                        .color(theme.secondary),
                    );
                }
                if !row.reactions.is_empty() {
                    let chips: Vec<String> = row
                        .reactions
                        .iter()
                        .map(|(emoji, count)| format!("{emoji} {count}"))
                        .collect();
                    line = line.push(text(chips.join("  ")).size(12).color(theme.secondary));
                }
                timeline = timeline.push(
                    container(line)
                        .padding(8)
                        .width(Length::Fill)
                        .style(move |_| crate::style::fill(raised)),
                );
            }
            panel = panel.push(timeline);
        }
        panel.into()
    }

    /// The field an instance's address is typed into, and the way to the
    /// official one.
    fn fluxer_start(self, section: &'a Section) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let field = form::entry(
            theme,
            "fluxer-origin",
            "https://chat.example.com",
            &section.origin,
        )
        .on_input(|text| said(Event::Origin(text)))
        .on_submit(said(Event::Begin));
        let mut start = column![field].spacing(12).width(Length::Fill);
        if let Some(error) = &section.error {
            start = start.push(form::error(theme, error.clone()).width(Length::Fill));
        }
        start
            .push(
                row![
                    action(
                        theme,
                        "Use fluxer.com",
                        Kind::Plain,
                        Some(said(Event::Official(
                            yapfast_fluxer::instance::OFFICIAL_ORIGIN.to_owned()
                        ))),
                    ),
                    action(
                        theme,
                        "Add account",
                        Kind::Primary,
                        Some(said(Event::Begin)),
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .into()
    }

    /// The accounts already signed in, each with its origin and its state.
    fn fluxer_list(self, section: &'a Section) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let raised = theme.raised;
        let mut list = column![].spacing(8).width(Length::Fill);
        let shown = section.active();
        for (index, account) in section.accounts.iter().enumerate() {
            let current = Some(account.account) == shown;
            let mut buttons = row![].spacing(8).align_y(Alignment::Center);
            // Switching is what an account is for: the one being shown says so,
            // and every other offers to take its place rather than a sign-out.
            if current {
                buttons = buttons.push(text("Showing").size(13).color(theme.secondary));
            } else {
                buttons = buttons.push(action(
                    theme,
                    "Switch",
                    Kind::Primary,
                    Some(said(Event::Show(account.account))),
                ));
            }
            buttons = buttons.push(action(
                theme,
                "Sign out",
                Kind::Danger,
                Some(said(Event::Remove(index))),
            ));
            list = list.push(
                container(
                    row![
                        column![
                            text(account.username.clone())
                                .size(15)
                                .color(theme.text)
                                .width(Length::Fill),
                            text(format!(
                                "{} · {}",
                                account.origin,
                                account.status.describe()
                            ))
                            .size(13)
                            .color(theme.secondary)
                            .width(Length::Fill),
                        ]
                        .spacing(2),
                        buttons,
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding(12)
                .width(Length::Fill)
                .style(move |_| crate::style::fill(raised)),
            );
        }
        list.into()
    }

    /// A sign-in mid-way: the step's field and its buttons.
    fn fluxer_sign_in(
        self,
        section: &'a Section,
        sign_in: &'a crate::fluxer::SignIn,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let mut parts = column![
            form::title(theme, "Sign in to Fluxer"),
            form::note(
                theme,
                format!("{} · {}", sign_in.origin, sign_in.step.headline())
            ),
        ]
        .spacing(12)
        .width(Length::Fill);
        if let Some(error) = &sign_in.error {
            parts = parts.push(form::error(theme, error.clone()).width(Length::Fill));
        }
        if let Some(placeholder) = sign_in.step.field() {
            parts = parts.push(
                form::entry(theme, "fluxer-step", placeholder, &sign_in.text)
                    .on_input(|text| said(Event::Typed(text)))
                    .on_submit(said(Event::Continue)),
            );
        }
        // A password is asked for beside the name, and never shown again.
        if matches!(sign_in.step, Step::Credentials { .. }) {
            parts = parts.push(
                form::secret(theme, "fluxer-password", "Password", &sign_in.password)
                    .on_input(|text| said(Event::TypedPassword(text)))
                    .on_submit(said(Event::Continue)),
            );
        }
        if let Some(note) = sign_in.step.note() {
            parts = parts.push(form::note(theme, note));
        }
        if matches!(sign_in.step, Step::Failed(_)) && !section.accounts.is_empty() {
            parts = parts.push(form::note(theme, "The accounts above are still signed in."));
        }
        // The step's own button says what it is doing while the core has it:
        // solving an instance's challenge takes as long as that instance sizes
        // it for, and a button that looks dead reads as a button that broke.
        let label = if sign_in.busy {
            crate::fluxer::busy_action(&sign_in.step).to_owned()
        } else {
            sign_in.step.action().to_owned()
        };
        parts = parts.push(
            row![
                action(theme, "Cancel", Kind::Plain, Some(said(Event::Cancel))),
                action(
                    theme,
                    label,
                    if sign_in.step.takes_input() {
                        Kind::Primary
                    } else {
                        Kind::Plain
                    },
                    (!sign_in.busy).then_some(said(Event::Continue)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        parts.into()
    }
}
