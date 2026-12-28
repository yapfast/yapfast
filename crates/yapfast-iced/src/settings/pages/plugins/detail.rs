//! A plugin's own page in Settings → Plugins, the same one before it's
//! installed and after: what it is, with Install or its switch; its settings;
//! where it runs; what it can do; and what it's made of. What only a problem
//! or a curious person needs (its log, what it costs) is folded.

use iced::widget::{column, row};
use yapfast_core::plugins::slots::Slot;

use super::browse::{about, byline, caution, reach_icon, reach_title};
use super::*;

/// Its icon on its page.
const HEAD_ICON: u32 = 64;
/// How wide About's column of names is.
const FACT: f32 = 120.0;
/// How many of its settings' names show before it's installed.
const LABELS: usize = 12;

impl<'a> Page<'a> {
    pub(super) fn plugin_detail(
        self,
        theme: &'a Theme,
        view: &page::View,
        id: &str,
    ) -> Vec<Element<'a, Message>> {
        let listing = listings(view).iter().find(|listing| listing.id == id);
        match (view.plugin(id), listing) {
            (Some(plugin), listing) => self.installed_detail(theme, view, plugin, listing),
            (None, Some(listing)) => self.listed_detail(theme, view, listing),
            (None, None) => vec![form::note(
                theme,
                match &view.catalog {
                    Catalog::Loading => "Reading the marketplace...".to_owned(),
                    Catalog::Failed(why) => format!("The marketplace couldn't be read: {why}"),
                    _ => "That plugin isn't installed, and the marketplace doesn't have it."
                        .to_owned(),
                },
            )],
        }
    }

    /// The page of a plugin that isn't installed: all that its listing says,
    /// so it can be judged without installing it.
    fn listed_detail(
        self,
        theme: &'a Theme,
        view: &page::View,
        listing: &Listing,
    ) -> Vec<Element<'a, Message>> {
        let look = self.cx.look;
        let progress = view.progress.get(&listing.id);
        let install = match installed::busy(progress, false) {
            Some(busy) => controls::action(theme, busy, ActionKind::Plain, None),
            None => controls::action(
                theme,
                "Install",
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::InstallRead(listing.id.clone()))),
            ),
        };
        let mut parts = vec![self.head(
            theme,
            &listing.id,
            &listing.name,
            [byline(listing), listing.version.clone()],
            install.into(),
        )];
        if let Some(Progress::Failed(why)) = progress {
            parts.push(theme_kit::notice(
                look,
                Icon::TriangleAlert,
                theme.danger,
                "It couldn't be installed",
                Some(why.clone()),
                Vec::new(),
            ));
        }
        parts.push(lead(theme, about(&listing.description)));
        let review = page::Review {
            capabilities: listing.capabilities.clone(),
            network: listing.network.clone(),
            ..page::Review::default()
        };
        parts.extend(
            review
                .message_risk()
                .map(|risk| caution(look, risk, Tone::Warning)),
        );
        let access = access_rows(look, &listing.capabilities, &listing.network);
        parts.extend(
            form::section("What it will be able to do")
                .extend(access.into_iter().map(form::padded))
                .view(look),
        );
        parts.extend(setting_names(look, &listing.setting_labels));
        parts.extend(
            form::section("About")
                .extend(self.about_listing(theme, listing))
                .view(look),
        );
        parts
    }

    /// The page of an installed plugin.
    fn installed_detail(
        self,
        theme: &'a Theme,
        view: &page::View,
        plugin: &Installed,
        listing: Option<&Listing>,
    ) -> Vec<Element<'a, Message>> {
        let look = self.cx.look;
        // A listing of the same id from elsewhere says nothing of this one.
        let listing = listing.filter(|_| plugin.origin == Origin::Marketplace);
        let mut parts = vec![self.head(
            theme,
            &plugin.id,
            &plugin.name,
            [
                listing.map(byline).unwrap_or_default(),
                plugin.version.clone(),
            ],
            self.head_controls(theme, plugin),
        )];
        parts.extend(self.trouble(theme, view, plugin));
        if !plugin.description.is_empty() {
            parts.push(lead(theme, about(&plugin.description)));
        }
        parts.extend(whats_new(look, plugin));
        parts.extend(self.settings_part(theme, plugin));
        parts.extend(self.sounds(theme, plugin));
        parts.extend(self.looks(theme, plugin));
        parts.extend(self.places(theme, plugin));
        parts.extend(
            plugin
                .message_risk()
                .map(|risk| caution(look, risk.text, risk.tone)),
        );
        parts.extend(
            form::section("What it can do")
                .extend(
                    plugin
                        .access()
                        .into_iter()
                        .map(|(reach, lines)| form::padded(access_row(look, plugin, reach, lines))),
                )
                .view(look),
        );
        parts.extend(self.endpoint(theme, plugin));
        parts.extend(self.rates_section(theme, plugin));
        parts.extend(
            form::section("About")
                .extend(self.about_installed(theme, plugin, listing))
                .view(look),
        );
        parts.extend(self.usage(theme, plugin));
        if self.cx.layout.plugin_devtools {
            parts.extend(self.devtools(theme, plugin));
        } else {
            parts.extend(self.log(theme, plugin));
        }
        parts.push(
            controls::action(
                theme,
                "Uninstall",
                ActionKind::Plain,
                Some(plugin_message(PluginEvent::AskUninstall(Some(
                    plugin.id.clone(),
                )))),
            )
            .small()
            .into(),
        );
        parts
    }

    /// Its icon and name over a small line of `facts`, and at the end what is
    /// done with it.
    fn head(
        self,
        theme: &Theme,
        id: &str,
        name: &str,
        facts: [String; 2],
        end: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let icon = self.cx.picture(&icon_url(id), HEAD_ICON, HEAD_ICON, true);
        let facts: Vec<String> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
        row![
            face(theme, icon.as_ref(), name, HEAD_ICON),
            column![
                text(name.to_owned())
                    .size(22)
                    .font(BOLD)
                    .color(theme.text)
                    .wrapping(text::Wrapping::WordOrGlyph),
                text(facts.join(" \u{b7} ")).size(13).color(theme.muted),
            ]
            .spacing(2)
            .width(Length::Fill),
            end,
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
    }

    /// An installed plugin's controls: Update or Restart when it needs one,
    /// a menu of the rest, and its switch.
    fn head_controls(self, theme: &Theme, plugin: &Installed) -> Element<'a, Message> {
        let look = self.cx.look;
        let id = &plugin.id;
        let mut rows = Vec::new();
        if plugin.enabled {
            rows.push(MenuRow::new(
                Icon::Refresh,
                "Restart",
                PluginEvent::Restart(id.clone()),
            ));
        }
        if let Some(previous) = &plugin.previous {
            rows.push(MenuRow::new(
                Icon::History,
                format!("Go back to {previous}"),
                PluginEvent::RollBack(id.clone()),
            ));
        }
        rows.push(MenuRow::new(
            Icon::Copy,
            "Copy details for a bug report",
            PluginEvent::CopyReport(id.clone()),
        ));
        rows.push(
            MenuRow::new(
                Icon::Trash,
                "Uninstall",
                PluginEvent::AskUninstall(Some(id.clone())),
            )
            .danger()
            .apart(),
        );
        let more = menu(
            look,
            self.s.plugins.dropdown.as_deref() == Some(PLUGIN_MENU),
            look.icon_button(Icon::Ellipsis, "More", toggle_menu(self.s, PLUGIN_MENU))
                .size(36.0, 18),
            rows,
        );
        row![]
            .push(self.fix(theme, plugin))
            .push(more)
            .push(form::toggle(
                theme,
                plugin.enabled,
                Some(plugin_message(PluginEvent::SetEnabled {
                    id: id.clone(),
                    enabled: !plugin.enabled,
                })),
            ))
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
    }

    /// What went wrong with it, over everything else on its page.
    fn trouble(
        self,
        theme: &Theme,
        view: &page::View,
        plugin: &Installed,
    ) -> Option<Element<'a, Message>> {
        let (title, words) = if let Some(why) = plugin.status.trouble() {
            let words = if suspended(plugin) {
                "Yapfast is fine, and leaves it off until you restart it. Its log below may say \
                 more."
            } else {
                "It runs again the next time something it waits for happens."
            };
            (why, words.to_owned())
        } else if let Some(Progress::Failed(why)) = view.progress.get(&plugin.id) {
            ("It couldn't be updated".to_owned(), why.clone())
        } else {
            return None;
        };
        Some(theme_kit::notice(
            self.cx.look,
            Icon::TriangleAlert,
            theme.danger,
            title,
            Some(words),
            Vec::new(),
        ))
    }

    /// Its settings: what the plugin draws for them, its cells named by its
    /// settings' keys showing and saving their values, or the form its
    /// manifest declares; and Reset, which asks first.
    fn settings_part(self, theme: &'a Theme, plugin: &Installed) -> Vec<Element<'a, Message>> {
        let look = self.cx.look;
        if let Some(why) = &plugin.settings_refused {
            return vec![theme_kit::notice(
                look,
                Icon::TriangleAlert,
                theme.danger,
                "Its settings couldn't be used",
                Some(format!(
                    "Yapfast refused the plugin's manifest: {why}. The plugin's author can fix it."
                )),
                Vec::new(),
            )];
        }
        let drawn = self
            .cx
            .state
            .plugin_slots
            .as_deref()
            .and_then(|slots| slots.drawn_by(&plugin.id, Slot::SettingsPage));
        let has_settings = !plugin.settings.schema.settings.is_empty();
        let resetting = self.s.plugins.resetting;
        let reset = (has_settings && !resetting).then(|| {
            controls::action(
                theme,
                "Reset to defaults",
                ActionKind::Ghost,
                Some(plugin_message(PluginEvent::AskReset(true))),
            )
            .small()
        });
        let mut section = form::section("Settings").action(reset);
        if resetting {
            section = section.push(form::padded(self.ask_reset(theme)));
        }
        let Some(drawn) = drawn else {
            return section
                .extend(self.setting_rows(theme, &[]).into_iter().map(form::padded))
                .view(look)
                .into_iter()
                .collect();
        };
        section
            .extend(self.drawn_settings(theme, &drawn.tree.rows))
            .view(look)
            .into_iter()
            .collect()
    }

    /// What a plugin drew for its settings, a part of the card for each run
    /// of its rows: a `settings_form` row is the manifest's form, drawn where
    /// it is.
    fn drawn_settings(
        self,
        theme: &'a Theme,
        rows: &'a [yapfast_core::plugins::ui::Row],
    ) -> Vec<Element<'a, Message>> {
        use yapfast_core::plugins::ui::Kind;
        let paint = plugin_tree::Paint {
            look: self.cx.look,
            local: &self.s.plugins.local,
            images: &self.cx.plugin_kept.images,
            plugin: self.s.plugins.open.as_deref().unwrap_or_default(),
            slot: Slot::SettingsPage,
            owner: "",
        };
        let draw = |rows: &'a [yapfast_core::plugins::ui::Row]| {
            plugin_tree::draw_rows(paint, rows, |act| {
                plugin_message(PluginEvent::Act { key: None, act })
            })
        };
        let mut parts: Vec<Element<'a, Message>> = Vec::new();
        let mut start = 0;
        for (at, row) in rows.iter().enumerate() {
            let Some(embedded) = row
                .cells
                .iter()
                .find(|cell| cell.kind == Kind::SettingsForm)
            else {
                continue;
            };
            // A caption right over the form heads the form, never ends what
            // is before it on its own.
            let captioned = at > start
                && rows[at - 1].cells.len() == 1
                && rows[at - 1].cells[0].kind == Kind::Caption;
            let end = if captioned { at - 1 } else { at };
            if start < end {
                parts.push(form::padded(draw(&rows[start..end])));
            }
            let mut shown = self.setting_rows(theme, &embedded.options);
            // A caption over a form that draws nothing heads nothing.
            if captioned && !shown.is_empty() {
                shown.insert(0, draw(&rows[end..at]));
            }
            parts.extend(shown.into_iter().map(form::padded));
            start = at + 1;
        }
        if start < rows.len() {
            parts.push(form::padded(draw(&rows[start..])));
        }
        // Embedded settings already show why a value was refused. Only
        // the plugin's own controls need it said here.
        for (at, refused) in self.s.plugins.form.iter().flat_map(|form| &form.refused) {
            let key = at.split('/').next().unwrap_or(at);
            let embedded = rows.iter().flat_map(|row| &row.cells).any(|cell| {
                cell.kind == Kind::SettingsForm
                    && (cell.options.is_empty() || cell.options.iter().any(|each| each == key))
            });
            if !embedded {
                parts.push(form::padded(form::error(theme, &refused.message)));
            }
        }
        parts
    }

    /// Reset asks first: a list's rows go with it.
    fn ask_reset(self, theme: &Theme) -> Element<'a, Message> {
        form::group([
            form::note(
                theme,
                "Put every setting of this plugin back to its default? Lists lose their rows.",
            ),
            form::buttons([
                controls::action(
                    theme,
                    "Reset",
                    ActionKind::Danger,
                    Some(plugin_message(PluginEvent::ResetSettings)),
                )
                .small()
                .into(),
                controls::action(
                    theme,
                    "Cancel",
                    ActionKind::Ghost,
                    Some(plugin_message(PluginEvent::AskReset(false))),
                )
                .small()
                .into(),
            ]),
        ])
    }

    /// Whether a folded part of the page shows: `open` is how it starts, and
    /// its title turns that round.
    pub(super) fn unfolded_part(self, part: &'static str, open: bool) -> bool {
        self.s.plugins.folds.contains(part) != open
    }

    /// Where a plugin runs: servers in a line, with each server's switch
    /// behind Choose, and direct messages. Off somewhere, it's off there
    /// completely: no events from there, no hooks, nothing it draws.
    fn places(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        use yapfast_core::plugins::scopes::{DMS, Place};
        const SERVERS: &str = "places";
        let look = self.cx.look;
        let scope = &plugin.scope;
        let place = |place: String| {
            let on = scope.allows(&Place::named(&place));
            let message = plugin_message(PluginEvent::SetPlaceOn {
                id: plugin.id.clone(),
                place,
                on: !on,
            });
            (on, message)
        };
        let servers: Vec<_> = self
            .cx
            .state
            .servers
            .iter()
            .filter(|server| server.discord)
            .collect();
        let on = servers
            .iter()
            .filter(|server| scope.allows(&Place::named(&server.id)))
            .count();
        let said = match (scope.only, on, servers.len()) {
            (false, on, all) if on == all => "All of them, and those you join later".to_owned(),
            (false, on, all) => format!("{on} of {all}, and those you join later"),
            (true, on, all) => format!("Only {on} of {all}"),
        };
        let open = self.unfolded_part(SERVERS, false);
        let mut section = form::section("Where it runs").push(
            form::setting("Servers")
                .hint(said)
                .end(
                    controls::action(
                        theme,
                        if open { "Done" } else { "Choose" },
                        ActionKind::Plain,
                        Some(plugin_message(PluginEvent::Fold(SERVERS))),
                    )
                    .small(),
                )
                .view(look),
        );
        if open {
            let later = plugin.id.clone();
            let only = scope.only;
            section = section.push(
                form::setting("Servers you join later")
                    .switch(
                        theme,
                        !only,
                        Some(plugin_message(PluginEvent::SetScopeOnly {
                            id: later,
                            only: !only,
                        })),
                    )
                    .view(look),
            );
            let list = column(servers.iter().map(|server| {
                let (on, message) = place(server.id.clone());
                let icon = server
                    .icon
                    .as_deref()
                    .and_then(|url| self.cx.picture(url, 48, 48, true));
                row![
                    server_face(theme, icon, &server.name),
                    text(server.name.clone())
                        .size(14)
                        .color(theme.text)
                        .width(Length::Fill)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    form::toggle(theme, on, Some(message)),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .into()
            }))
            .spacing(12);
            if !servers.is_empty() {
                section = section.push(form::padded(if servers.len() > 8 {
                    Element::from(
                        crate::widgets::scroll_view(
                            container(list).padding(iced::Padding::ZERO.right(12)),
                        )
                        .style(crate::style::scrollbar(theme))
                        .height(Length::Fixed(300.0)),
                    )
                } else {
                    list.into()
                }));
            }
        }
        let (dms, message) = place(DMS.to_owned());
        section
            .push(
                form::setting("Direct messages")
                    .switch(theme, dms, Some(message))
                    .view(look),
            )
            .view(look)
    }

    /// A local endpoint: where it listens, and the token an app sends, which
    /// is what a person pastes into Claude or another local app.
    fn endpoint(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        let id = yapfast_plugin_api::PluginId::parse(&plugin.id).ok()?;
        let endpoint = self.cx.app.state.plugins.as_ref()?.endpoint(&id)?;
        form::section("Local endpoint")
            .push(
                form::setting(format!("http://127.0.0.1:{}/", endpoint.port))
                    .hint(
                        "For apps on this computer only. They send the token as Authorization: \
                         Bearer <token>.",
                    )
                    .end(
                        controls::action(
                            theme,
                            "Copy token",
                            ActionKind::Plain,
                            Some(plugin_message(PluginEvent::CopyToken(endpoint.token))),
                        )
                        .small(),
                    )
                    .view(self.cx.look),
            )
            .view(self.cx.look)
    }

    /// Who made a listed plugin, who read it, and where it's from.
    fn about_listing(self, theme: &Theme, listing: &Listing) -> Vec<Element<'a, Message>> {
        let mut facts = Vec::new();
        if !listing.author.trim().is_empty() {
            facts.push(fact(theme, "Made by", listing.author.trim().to_owned()));
        }
        facts.push(fact(
            theme,
            "Checked",
            if listing.reviewed {
                "A marketplace maintainer read its source"
            } else {
                "Nobody has checked its source"
            }
            .to_owned(),
        ));
        facts.extend(originals(theme, listing));
        if !listing.license.is_empty() {
            facts.push(fact(theme, "License", listing.license.clone()));
        }
        facts.extend(source_link(theme, &listing.code));
        facts
    }

    /// The same of an installed one, whose own install says where it came
    /// from.
    fn about_installed(
        self,
        theme: &Theme,
        plugin: &Installed,
        listing: Option<&Listing>,
    ) -> Vec<Element<'a, Message>> {
        let mut facts = Vec::new();
        if !plugin.authors.is_empty() {
            facts.push(fact(theme, "Made by", plugin.authors.join(", ")));
        }
        facts.push(fact(
            theme,
            "Checked",
            match plugin.origin {
                Origin::Marketplace => "A marketplace maintainer read its source",
                Origin::Url | Origin::Folder => "Nobody has checked its source",
            }
            .to_owned(),
        ));
        facts.extend(listing.and_then(|listing| originals(theme, listing)));
        if !plugin.license.is_empty() {
            facts.push(fact(theme, "License", plugin.license.clone()));
        }
        let code = page::code_page(&plugin.source, &plugin.path, &plugin.commit);
        facts.push(source_link(theme, &code).unwrap_or_else(|| {
            let folder = plugin.source.trim_start_matches("file://");
            fact(
                theme,
                "Source",
                if folder.is_empty() {
                    "A file on this computer".to_owned()
                } else {
                    folder.to_owned()
                },
            )
        }));
        facts
    }

    /// What a plugin's code costs, folded unless it's heavy: the processor
    /// time and calls of the last ten seconds and since Yapfast started, and
    /// its memory against its cap.
    fn usage(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        const USAGE: &str = "usage";
        let usage = &plugin.usage;
        let (cpu, memory) = self.heavy_marks();
        let why = heavy(usage, cpu, memory);
        let cap = u64::from(plugin.memory_pages) * 65536;
        let mut rows = vec![
            fact(
                theme,
                "Last 10 seconds",
                format!(
                    "{} \u{b7} {} \u{b7} {} calls",
                    processor(usage.recent_cpu),
                    percent(usage.recent_percent()),
                    count(usage.recent_calls)
                ),
            ),
            fact(
                theme,
                "Since start",
                format!(
                    "{} \u{b7} {} calls",
                    processor(usage.cpu),
                    count(usage.calls)
                ),
            ),
            fact(
                theme,
                "Memory now",
                match usage.memory {
                    Some(bytes) => format!("{} of {}", page::bytes(bytes), page::bytes(cap)),
                    None => "Not measured here".to_owned(),
                },
            ),
        ];
        if let Some(peak) = usage.peak_memory {
            rows.push(fact(theme, "Most at once", page::bytes(peak)));
        }
        if let Some(why) = &why {
            rows.push(form::padded(form::note_in(
                format!("Heavy: {why}. Options, Performance says what counts as heavy."),
                theme.loud,
            )));
        }
        form::section("What it uses")
            .fold(
                self.unfolded_part(USAGE, why.is_some()),
                plugin_message(PluginEvent::Fold(USAGE)),
                false,
            )
            .extend(rows)
            .view(self.cx.look)
    }

    /// The last of what it logged, folded unless something is wrong with it.
    fn log(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        const LOG: &str = "log";
        if plugin.log.is_empty() {
            return None;
        }
        let lines = plugin.log.iter().rev().take(20).map(|line| {
            let ink = if line.error {
                theme.danger_text
            } else {
                theme.muted
            };
            text(format!("{} {}", line.at, line.text))
                .size(12)
                .color(ink)
                .width(Length::Fill)
                .into()
        });
        let height = if plugin.log.len() > 8 {
            Length::Fixed(200.0)
        } else {
            Length::Shrink
        };
        form::section("Log")
            .fold(
                self.unfolded_part(LOG, plugin.status.trouble().is_some()),
                plugin_message(PluginEvent::Fold(LOG)),
                false,
            )
            .push(form::padded(
                scrollable(column(lines).spacing(4)).height(height),
            ))
            .view(self.cx.look)
    }

    /// The Discord routes of a plugin's that came close to Discord's rate
    /// limits this session, reached them or went over, the worst first: how
    /// often it asked, how many requests Yapfast held back to stay inside
    /// the limit, and how many Discord refused. None while none did.
    fn rates_section(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        use yapfast_core::plugins::rates::Level;
        if plugin.rates.is_empty() {
            return None;
        }
        let rows = plugin
            .rates
            .iter()
            .map(|route| {
                let (said, tone) = match route.level {
                    Level::Refused => ("Refused", theme.danger),
                    Level::Reached => ("Reached the limit", theme.loud),
                    _ => ("Close to the limit", theme.secondary),
                };
                let mut facts = vec![format!(
                    "{} in the last minute, {} this session",
                    yapfast_core::plugins::rates::requests(route.recent),
                    count(route.requests)
                )];
                if let Some(limit) = route.limit {
                    facts.push(format!("Discord allows {limit} at a time"));
                }
                if route.held > 0 {
                    facts.push(format!(
                        "{} held back, {} in all",
                        count(route.held),
                        processor(route.held_for)
                    ));
                }
                if route.refused > 0 {
                    facts.push(format!("{} refused", count(route.refused)));
                }
                if let Some(ago) = route.ago {
                    facts.push(format!("last {} ago", processor(ago)));
                }
                column![
                    row![
                        text(route.route.clone())
                            .size(14)
                            .color(theme.text)
                            .width(Length::Fill)
                            .wrapping(text::Wrapping::WordOrGlyph),
                        text(said).size(12).font(BOLD).color(tone),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    form::note(theme, facts.join(" \u{b7} ")),
                ]
                .spacing(4)
            })
            .map(form::padded)
            .collect::<Vec<_>>();
        form::section("Discord's rate limits")
            .extend(rows)
            .push(form::padded(form::note(
                theme,
                format!(
                    "{} requests on Discord this session. Nothing is held back beyond what \
                     Discord's limits ask; too many refused requests can get your account \
                     blocked for a while.",
                    count(plugin.discord_requests)
                ),
            )))
            .view(self.cx.look)
    }

    /// The sounds a plugin replaces, each with the person's own file in
    /// place of the plugin's if they picked one: a file per event, and the
    /// way back to the plugin's.
    fn sounds(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        let id = yapfast_plugin_api::PluginId::parse(&plugin.id).ok()?;
        let sounds = self
            .cx
            .app
            .state
            .plugins
            .as_ref()
            .map(|plugins| plugins.replaced_sounds(&id))
            .unwrap_or_default();
        if sounds.is_empty() {
            return None;
        }
        let mut rows: Vec<Element<'a, Message>> = sounds
            .into_iter()
            .map(|(event, picked)| {
                let pick = controls::action(
                    theme,
                    if picked {
                        "Change file…"
                    } else {
                        "Choose file…"
                    },
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::PickSound {
                        id: plugin.id.clone(),
                        event: event.clone(),
                    })),
                )
                .small();
                let mut buttons = row![pick].spacing(8);
                if picked {
                    buttons = buttons.push(
                        controls::action(
                            theme,
                            "Use the plugin's",
                            ActionKind::Plain,
                            Some(plugin_message(PluginEvent::SetSound {
                                id: plugin.id.clone(),
                                event: event.clone(),
                                file: None,
                            })),
                        )
                        .small(),
                    );
                }
                form::setting(sound_label(&event))
                    .hint(if picked {
                        "Your own file"
                    } else {
                        "The plugin's sound"
                    })
                    .end(buttons)
                    .view(self.cx.look)
            })
            .collect();
        if let Some(problem) = &self.s.plugins.sound_problem {
            rows.push(form::padded(form::error(theme, problem.clone())));
        }
        form::section("Sounds").extend(rows).view(self.cx.look)
    }

    /// What the plugin changes in Yapfast's own interface, each change said
    /// in words, those refused with why, and the switch that turns them off
    /// while it keeps running.
    fn looks(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        let manifest = self
            .cx
            .app
            .plugin_interfaces()
            .into_iter()
            .find(|manifest| manifest.id == plugin.id)?;
        let checked = yapfast_core::plugins::ui::check(&manifest);
        if checked.changes.is_empty() && checked.refused.is_empty() {
            return None;
        }
        let on = !self.cx.layout.plugin_looks_off.contains(&plugin.id);
        let mut lines = column![].spacing(6);
        for change in &checked.changes {
            lines = lines.push(
                text(change.words())
                    .size(13)
                    .color(if on { theme.secondary } else { theme.muted })
                    .width(Length::Fill),
            );
        }
        for refused in &checked.refused {
            lines = lines.push(form::note(
                theme,
                format!("{}: not applied, as {}.", refused.what, refused.why),
            ));
        }
        form::section("Changes to Yapfast's look")
            .push(
                form::setting("Use its look")
                    .hint(
                        "Sign-in, dialogs that ask for your consent and this page always keep \
                         Yapfast's own.",
                    )
                    .switch(
                        theme,
                        on,
                        Some(plugin_message(PluginEvent::SetLooks {
                            id: plugin.id.clone(),
                            on: !on,
                        })),
                    )
                    .view(self.cx.look),
            )
            .push(form::padded(lines))
            .view(self.cx.look)
    }

    /// The devtools on a plugin's page, while they are on: its console, the
    /// slots it draws in, the calls it made with their timing and size, its
    /// processor time and memory, and Reload.
    fn devtools(self, theme: &'a Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        let kept = yapfast_core::plugins::devtools::snapshot(&plugin.id).unwrap_or_default();
        let cpu = kept.cpu.map_or_else(
            || "no processor time reported yet".to_owned(),
            |cpu| format!("{:.1} ms of processor time", cpu.as_secs_f64() * 1000.0),
        );
        let memory = yapfast_core::plugins::page::memory(plugin.memory_pages).0;
        let usage = format!(
            "{cpu} \u{b7} {} host calls \u{b7} {} in use, {memory}",
            kept.calls,
            plugin
                .usage
                .memory
                .map_or_else(|| "unknown".to_owned(), page::bytes),
        );
        let mut parts: Vec<Element<'a, Message>> = vec![
            row![
                text(usage)
                    .size(13)
                    .color(theme.secondary)
                    .width(Length::Fill),
                controls::action(
                    theme,
                    "Reload",
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::Restart(plugin.id.clone()))),
                )
                .small(),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        ];
        let mut tabs = row![].spacing(4);
        for (tab, label) in [
            (DevTab::Console, "Console"),
            (DevTab::Slots, "Slots"),
            (DevTab::Calls, "Calls"),
        ] {
            let chosen = self.s.plugins.dev_tab == tab;
            let ink = if chosen { theme.text } else { theme.muted };
            tabs = tabs.push(
                button(
                    container(text(label).size(13).font(BOLD).color(ink))
                        .padding([5, 10])
                        .style(move |_| {
                            if chosen {
                                crate::style::rounded(theme.raised, 6)
                            } else {
                                container::Style::default()
                            }
                        }),
                )
                .padding(0)
                .on_press(plugin_message(PluginEvent::DevTab(tab)))
                .style(controls::ink_style(Color::TRANSPARENT, Color::TRANSPARENT)),
            );
        }
        parts.push(tabs.into());
        let mono = |words: String, ink: Color| -> Element<'a, Message> {
            text(words)
                .size(12)
                .font(iced::Font::MONOSPACE)
                .color(ink)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph)
                .into()
        };
        let lines: Vec<Element<'a, Message>> = match self.s.plugins.dev_tab {
            DevTab::Console => {
                if plugin.log.is_empty() {
                    vec![form::note(theme, "It hasn't logged anything.")]
                } else {
                    plugin
                        .log
                        .iter()
                        .map(|line| {
                            mono(
                                format!("{} {}", line.at, line.text),
                                if line.error { theme.danger } else { theme.text },
                            )
                        })
                        .collect()
                }
            }
            DevTab::Slots => {
                let mut lines = Vec::new();
                if let Some(slots) = self.cx.state.plugin_slots.as_deref() {
                    for drawn in slots.all_drawn() {
                        let Some(name) = slots.names().get(drawn.plugin) else {
                            continue;
                        };
                        if name.id != plugin.id {
                            continue;
                        }
                        let shown = slots
                            .drawn(drawn.slot)
                            .any(|shown| shown.plugin == drawn.plugin);
                        let cells = drawn.tree.cells();
                        let kinds: Vec<String> = cells
                            .iter()
                            .take(12)
                            .map(|cell| format!("{:?}", cell.kind).to_lowercase())
                            .collect();
                        lines.push(mono(
                            format!(
                                "{}  {} cells{}{}  {}",
                                drawn.slot.id(),
                                cells.len(),
                                drawn
                                    .tree
                                    .part
                                    .as_deref()
                                    .map(|part| format!(", part {part}"))
                                    .unwrap_or_default(),
                                if shown {
                                    ""
                                } else {
                                    ", waiting: the slot is full"
                                },
                                kinds.join(" "),
                            ),
                            theme.text,
                        ));
                    }
                }
                if lines.is_empty() {
                    lines.push(form::note(theme, "It draws in no slot now."));
                }
                lines
            }
            DevTab::Calls => {
                if kept.records.is_empty() {
                    vec![form::note(
                        theme,
                        "No calls since the devtools were turned on.",
                    )]
                } else {
                    kept.records
                        .iter()
                        .rev()
                        .map(|record| {
                            let at = yapfast_core::clock::time_with_seconds(record.at_ms / 1000);
                            let took = record.took.map_or_else(
                                || "…".to_owned(),
                                |took| format!("{:.2} ms", took.as_secs_f64() * 1000.0),
                            );
                            let words = match record.way {
                                yapfast_core::plugins::devtools::Way::Call => format!(
                                    "{at}  \u{2192} {}  {} B sent, {} B back, {took}, {}",
                                    record.what,
                                    record.sent,
                                    record.answered.unwrap_or(0),
                                    record.outcome
                                ),
                                yapfast_core::plugins::devtools::Way::Handed => {
                                    format!("{at}  \u{2190} {}  {} B", record.what, record.sent)
                                }
                            };
                            let ink = match record.outcome {
                                "denied" | "error" => theme.danger,
                                "" => theme.muted,
                                _ => theme.text,
                            };
                            mono(words, ink)
                        })
                        .collect()
                }
            }
        };
        // A short console is as tall as what it holds; a long one scrolls,
        // kept at its newest line.
        let height = if lines.len() > 8 {
            Length::Fixed(240.0)
        } else {
            Length::Shrink
        };
        parts.push(
            scrollable(container(form::group(lines)).padding([0, 8]))
                .anchor_bottom()
                .height(height)
                .into(),
        );
        form::section("Devtools")
            .extend(parts.into_iter().map(form::padded))
            .view(self.cx.look)
    }
}

/// What a plugin does, under its head.
fn lead<'a>(theme: &Theme, words: &str) -> Element<'a, Message> {
    text(words.to_owned())
        .size(15)
        .color(theme.secondary)
        .width(Length::Fill)
        .into()
}

/// What its update brings, and that it is reviewed when it asks for more.
fn whats_new<'a>(look: crate::look::Look<'a>, plugin: &Installed) -> Option<Element<'a, Message>> {
    let update = plugin.update.as_ref()?;
    let theme = look.theme;
    let mut words = column![].spacing(4);
    if !update.changes.is_empty() {
        words = words.push(text(update.changes.clone()).size(14).color(theme.secondary));
    }
    if !update.adds.is_empty() {
        words = words.push(form::note_in(
            "It asks for more than it had, so you review it first.",
            theme.loud,
        ));
    }
    if update.changes.is_empty() && update.adds.is_empty() {
        return None;
    }
    form::section(format!(
        "What's new in {}",
        update_target(&plugin.version, update)
    ))
    .push(form::padded(words))
    .view(look)
}

/// A server's icon beside its switch, or its initials.
fn server_face<'a>(
    theme: &Theme,
    icon: Option<iced::widget::image::Handle>,
    name: &str,
) -> Element<'a, Message> {
    match icon {
        Some(handle) => iced::widget::image(handle)
            .width(24)
            .height(24)
            .border_radius(12.0)
            .into(),
        None => {
            let ground = theme.active;
            container(
                text(crate::rail::server_initials(name))
                    .size(10)
                    .font(BOLD)
                    .color(theme.secondary),
            )
            .center(24)
            .style(move |_| crate::style::rounded(ground, 12))
            .into()
        }
    }
}

/// The names of the settings a plugin would have, a few and how many more.
fn setting_names<'a>(look: crate::look::Look<'a>, labels: &str) -> Option<Element<'a, Message>> {
    let theme = look.theme;
    let ground = theme.button_default;
    let pill = |words: String| {
        container(text(words).size(13).color(theme.secondary))
            .padding([4, 8])
            .style(move |_| crate::style::rounded(ground, 6))
            .into()
    };
    let mut pills: Vec<Element<'a, Message>> = labels
        .lines()
        .take(LABELS)
        .map(|label| pill(label.to_owned()))
        .collect();
    if pills.is_empty() {
        return None;
    }
    let more = labels.lines().count().saturating_sub(LABELS);
    if more > 0 {
        pills.push(pill(format!("{more} more")));
    }
    form::section("Settings you can change")
        .push(form::padded(
            row(pills).spacing(6).wrap().vertical_spacing(6),
        ))
        .view(look)
}

/// What a plugin asks for, a row for each kind: its icon and its name over
/// the sentences.
pub(super) fn access_rows<'a>(
    look: crate::look::Look<'a>,
    capabilities: &[String],
    network: &[String],
) -> Vec<Element<'a, Message>> {
    let theme = look.theme;
    let groups = page::permission_groups(capabilities, network);
    if groups.is_empty() {
        return vec![
            text("Nothing outside its own drawings.")
                .size(13)
                .color(theme.secondary)
                .into(),
        ];
    }
    groups
        .into_iter()
        .map(|kind| {
            let danger = kind.danger();
            let lines = kind
                .lines
                .into_iter()
                .map(|(line, tone)| sentence(theme, line, tone));
            kind_row(look, kind.reach, danger, lines)
        })
        .collect()
}

/// A kind of what an installed plugin can do, each line the person was asked
/// about with its Revoke.
fn access_row<'a>(
    look: crate::look::Look<'a>,
    plugin: &Installed,
    reach: Reach,
    lines: Vec<page::Line>,
) -> Element<'a, Message> {
    let theme = look.theme;
    let danger = lines.iter().any(|line| line.tone == Tone::Danger);
    let lines = lines.into_iter().map(|line| {
        let words = sentence(theme, line.text, line.tone);
        let Some(permission) = line.permission else {
            return words;
        };
        row![
            words,
            controls::action(
                theme,
                "Revoke",
                ActionKind::Plain,
                Some(plugin_message(PluginEvent::Revoke {
                    id: plugin.id.clone(),
                    permission,
                })),
            )
            .small()
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
    });
    kind_row(look, reach, danger, lines)
}

fn kind_row<'a>(
    look: crate::look::Look<'a>,
    reach: Reach,
    danger: bool,
    lines: impl Iterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    let theme = look.theme;
    let ink = if danger {
        theme.danger
    } else {
        theme.secondary
    };
    let words = column![
        text(reach_title(reach))
            .size(14)
            .font(BOLD)
            .color(theme.text)
    ]
    .extend(lines)
    .spacing(2)
    .width(Length::Fill);
    row![look.glyph(reach_icon(reach), 18, ink), words]
        .spacing(12)
        .into()
}

fn sentence<'a>(theme: &Theme, words: String, tone: Tone) -> Element<'a, Message> {
    let sentence = text(words)
        .size(13)
        .width(Length::Fill)
        .wrapping(text::Wrapping::WordOrGlyph);
    match tone {
        Tone::Normal => sentence.color(theme.secondary),
        _ => sentence
            .font(crate::fonts::MEDIUM)
            .color(tone_colour(theme, tone)),
    }
    .into()
}

/// A row of About: what is said, and what it is.
fn fact<'a>(theme: &Theme, name: &'static str, value: String) -> Element<'a, Message> {
    fact_of(
        theme,
        name,
        text(value)
            .size(14)
            .color(theme.text)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
}

fn fact_of<'a>(
    theme: &Theme,
    name: &'static str,
    value: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    form::padded(
        row![
            text(name)
                .size(14)
                .color(theme.muted)
                .width(Length::Fixed(FACT)),
            value.into(),
        ]
        .spacing(12),
    )
}

/// The plugins it ports, by the names their own clients have for them.
fn originals<'a>(theme: &Theme, listing: &Listing) -> Option<Element<'a, Message>> {
    let names: Vec<String> = listing
        .ported_from
        .iter()
        .map(|original| match original.family {
            Some(family) => format!("{} for {}", original.name, family.name()),
            None => original.name.clone(),
        })
        .collect();
    (!names.is_empty()).then(|| fact(theme, "Port of", names.join(", ")))
}

/// Where its source is on the web, as a link to it.
fn source_link<'a>(theme: &Theme, code: &str) -> Option<Element<'a, Message>> {
    // The repository's address says enough: the commit makes a long one.
    let shown: String = code
        .strip_prefix("https://")?
        .split('/')
        .take(3)
        .collect::<Vec<_>>()
        .join("/");
    let ink = theme.link;
    Some(fact_of(
        theme,
        "Source",
        button(text(shown).size(14).color(ink))
            .padding(0)
            .on_press(plugin_message(PluginEvent::OpenCode(code.to_owned())))
            .style(|_, _| button::Style::default()),
    ))
}
