//! The dialogs over Settings → Plugins, drawn in the kit's frame over the
//! dimmed settings (as the themes marketplace's review is): installing from
//! a link, the question before an uninstall, an install's review, the review of everything ticked, the progress and summary of the
//! installs it started, and the question before uninstalling the ticked.
//!
//! A click on the dimmed window or Escape closes the one on top
//! (`Settings::escape`), which for a review is Cancel.

use iced::widget::{column, row};
use yapfast_core::plugins::page::{Bulk, BulkState, Review};

use super::detail::access_rows;
use super::*;

/// The field of the dialog that installs from a link, which opens with the
/// keys in it.
pub(in crate::settings) const URL_FIELD: &str = "plugin-url";

/// The widest a plugin dialog is, and what it leaves of the window.
const WIDTH: f32 = 520.0;

impl<'a> Page<'a> {
    /// The plugin dialogs open now, the first at the bottom.
    pub(in crate::settings) fn plugin_modals(self) -> Vec<Element<'a, Message>> {
        let theme = self.cx.look.theme;
        let view = self.s.plugins.view(self.cx.app);
        let mut layers = Vec::new();
        if self.s.plugins.adding_link
            && !matches!(view.find, Find::Review(_) | Find::Installing { .. })
        {
            layers.push(self.link_modal(theme, &view.find));
        }
        if let Some(plugin) = self
            .s
            .plugins
            .uninstalling
            .as_deref()
            .and_then(|id| view.plugin(id))
        {
            layers.push(self.uninstall_modal(theme, plugin));
        }
        if let Find::Review(review) = &view.find {
            layers.push(self.review_modal(theme, review));
        }
        if self.s.plugins.bulk_review {
            layers.push(self.bulk_review_modal(theme, &view));
        }
        if let Some(bulk) = &view.bulk {
            layers.push(self.bulk_run_modal(theme, bulk));
        }
        if self.s.plugins.bulk_uninstalling {
            layers.push(self.uninstall_many_modal(theme, &view));
        }
        layers
    }

    /// The frame every one of them shares: a head, a body that scrolls when
    /// the window is short, and the buttons at the foot.
    fn modal(
        self,
        theme: &Theme,
        head: Element<'a, Message>,
        body: Vec<Element<'a, Message>>,
        foot: Element<'a, Message>,
        outside: PluginEvent,
    ) -> Element<'a, Message> {
        let window = self.cx.look.window;
        let room = (window.height - 220.0).max(160.0);
        // Let the scrollbar sit in the right margin. The panel and buttons
        // then share an edge whether or not the review needs to scroll.
        let gutter = iced::Padding::ZERO.right(12);
        let list = column(body).spacing(12).padding(gutter);
        let scroll = container(
            crate::widgets::scroll_view(list)
                .style(crate::style::scrollbar(theme))
                .height(Length::Shrink),
        )
        .max_height(room);
        let card = column![
            container(head).padding(gutter),
            scroll,
            container(foot).padding(gutter)
        ]
        .spacing(14)
        .padding(iced::Padding::new(20.0).right(8));
        crate::theme_art::dialog(
            self.cx,
            card,
            (window.width - 32.0).min(WIDTH),
            plugin_message(outside),
        )
    }

    /// Installing from a link: the link, and what reading it came to.
    fn link_modal(self, theme: &Theme, find: &Find) -> Element<'a, Message> {
        let url = self.s.plugins.url.as_str();
        let reading = matches!(find, Find::Fetching { .. });
        let find_it =
            (!reading && !url.trim().is_empty()).then(|| plugin_message(PluginEvent::Find));
        let mut body: Vec<Element<'a, Message>> = vec![
            form::note(
                theme,
                "The address of a plugin's git repository. You see what it asks for before it's \
                 installed.",
            ),
            form::field(theme, URL_FIELD, "https://\u{2026}", url)
                .on_input(|text| plugin_message(PluginEvent::Url(text)))
                .on_submit_maybe(find_it.clone())
                .into(),
        ];
        match find {
            Find::Fetching { step, .. } => body.push(form::note(theme, step.text())),
            Find::Failed { error, .. } => body.push(form::error(theme, error.text()).into()),
            _ => {}
        }
        let foot = crate::dialog::buttons([
            controls::action(
                theme,
                "Cancel",
                ActionKind::Ghost,
                Some(plugin_message(PluginEvent::AddLink(false))),
            )
            .into(),
            controls::action(theme, "Continue", ActionKind::Primary, find_it).into(),
        ]);
        self.modal(
            theme,
            text("Add a plugin from a link")
                .size(20)
                .font(BOLD)
                .color(theme.text)
                .into(),
            body,
            foot,
            PluginEvent::AddLink(false),
        )
    }

    /// The question before uninstalling a plugin: whether its data goes too.
    fn uninstall_modal(self, theme: &Theme, plugin: &Installed) -> Element<'a, Message> {
        let uninstall = |label, kind, delete_data| {
            controls::action(
                theme,
                label,
                kind,
                Some(plugin_message(PluginEvent::Uninstall {
                    id: plugin.id.clone(),
                    delete_data,
                })),
            )
            .into()
        };
        let foot = crate::dialog::buttons([
            controls::action(
                theme,
                "Cancel",
                ActionKind::Ghost,
                Some(plugin_message(PluginEvent::AskUninstall(None))),
            )
            .into(),
            uninstall("Uninstall and delete its data", ActionKind::Plain, true),
            uninstall("Uninstall", ActionKind::Danger, false),
        ]);
        self.modal(
            theme,
            text(format!("Uninstall {}?", plugin.name))
                .size(20)
                .font(BOLD)
                .color(theme.text)
                .into(),
            vec![form::note(
                theme,
                "Its settings and data are kept for if you install it again, unless you delete \
                 them too.",
            )],
            foot,
            PluginEvent::AskUninstall(None),
        )
    }

    /// An install's review: who made it and what it is, what it can do as
    /// the marketplace's icons with their words, a red warning for a powerful
    /// permission, where it comes from, and Cancel and Install (Update for an
    /// update, with what changed).
    fn review_modal(self, theme: &Theme, review: &Review) -> Element<'a, Message> {
        let look = self.cx.look;
        let confirmed = self.s.plugins.powerful_confirmed;
        let icon = review
            .icon
            .as_deref()
            .and_then(|url| self.cx.picture(url, 48, 48, true));
        let name = row![
            text(review.name.clone())
                .size(20)
                .font(BOLD)
                .color(theme.text),
            theme_kit::tag(
                look,
                format!("v{}", review.version),
                theme.secondary,
                false,
                None
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut who = column![name].spacing(2).width(Length::Fill);
        if !review.authors.is_empty() {
            who = who.push(
                text(format!("by {}", review.authors.join(", ")))
                    .size(13)
                    .color(theme.muted),
            );
        }
        let head = row![face(theme, icon.as_ref(), &review.name, 48), who]
            .spacing(12)
            .align_y(Alignment::Center)
            .into();
        let mut body: Vec<Element<'a, Message>> = Vec::new();
        if !review.reviewed {
            body.push(review_source(look, review));
        }
        if let Some(replaces) = &review.replaces {
            body.push(
                text(format!("Update from {replaces} to {}", review.version))
                    .size(14)
                    .font(BOLD)
                    .color(theme.accent)
                    .into(),
            );
            if !review.changes.is_empty() {
                body.push(
                    text(format!("What changed: {}", review.changes))
                        .size(14)
                        .color(theme.secondary)
                        .width(Length::Fill)
                        .into(),
                );
            }
        }
        if !review.description.trim().is_empty() {
            body.push(
                text(review.description.trim().to_owned())
                    .size(14)
                    .color(theme.secondary)
                    .width(Length::Fill)
                    .into(),
            );
        }
        let (memory, tone) = page::memory(review.memory_pages);
        let mut title = row![text("Permissions").size(15).font(BOLD).color(theme.text)]
            .align_y(Alignment::Center);
        let mut notes = Vec::new();
        if tone == Tone::Normal {
            title = title
                .push(Space::new().width(Length::Fill))
                .push(text(memory).size(12).color(theme.muted));
        } else {
            notes.push((memory, tone));
        }
        let mut access = column![title].spacing(8);
        if let Some(warning) = review.message_risk() {
            access = access.push(
                text(warning)
                    .size(13)
                    .color(tone_colour(theme, Tone::Warning))
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }
        body.push(access.push(permission_panel(look, review)).into());
        if let Some(assets) = &review.assets {
            notes.push((assets.clone(), Tone::Muted));
        }
        if review.blocks {
            notes.push((page::HOLDS_MESSAGES.to_owned(), Tone::Warning));
        }
        if !review.dependencies.is_empty() {
            let needs: Vec<String> = review
                .dependencies
                .iter()
                .map(|dependency| {
                    format!(
                        "{} {}{}",
                        dependency.name,
                        dependency.version,
                        if dependency.installed {
                            ""
                        } else {
                            " (not installed)"
                        }
                    )
                })
                .collect();
            notes.push((format!("Needs {}.", needs.join(", ")), Tone::Normal));
        }
        for (line, tone) in notes {
            body.push(text(line).size(12).color(tone_colour(theme, tone)).into());
        }
        let powerful = !review.powerful.is_empty();
        if powerful {
            body.push(powerful_warning(
                theme,
                &[(review.name.clone(), review.powerful.clone())],
                "I understand what this plugin can do",
                confirmed,
            ));
        }
        if review.reviewed {
            body.push(review_source(look, review));
        }
        let verb = if review.replaces.is_some() {
            "Update"
        } else {
            "Install"
        };
        let foot = crate::dialog::buttons([
            controls::action(
                theme,
                "Cancel",
                ActionKind::Ghost,
                Some(plugin_message(PluginEvent::Cancel)),
            )
            .into(),
            controls::action(
                theme,
                verb,
                if powerful {
                    ActionKind::Danger
                } else {
                    ActionKind::Primary
                },
                (!powerful || confirmed).then(|| plugin_message(PluginEvent::Confirm)),
            )
            .into(),
        ]);
        self.modal(theme, head, body, foot, PluginEvent::Cancel)
    }

    /// Everything ticked in one review: each plugin with what it can do, the
    /// powerful permissions called out under the plugin that asks, the choice
    /// to turn them on afterwards, and Install all.
    fn bulk_review_modal(self, theme: &Theme, view: &page::View) -> Element<'a, Message> {
        let look = self.cx.look;
        let confirmed = self.s.plugins.powerful_confirmed;
        let Catalog::Ready(listings) = &view.catalog else {
            return self.modal(
                theme,
                text("Install plugins").size(20).font(BOLD).into(),
                vec![form::note(theme, "The marketplace hasn't loaded.")],
                crate::dialog::buttons([controls::action(
                    theme,
                    "Close",
                    ActionKind::Ghost,
                    Some(plugin_message(PluginEvent::BulkReview(false))),
                )
                .into()]),
                PluginEvent::BulkReview(false),
            );
        };
        let picked: Vec<&Listing> = matching_listings(listings, None, "", MarketSort::Name)
            .into_iter()
            .filter(|listing| self.s.plugins.picked.contains(&listing.id))
            .filter(|listing| pickable(view, &listing.id))
            .collect();
        let tiles = self.tiles(&picked, view);
        let count = tiles.len();
        let head = column![
            text(if count == 1 {
                "Install 1 plugin".to_owned()
            } else {
                format!("Install {count} plugins")
            })
            .size(20)
            .font(BOLD)
            .color(theme.text),
            form::note(
                theme,
                "Hover over the icons to review each plugin's permissions.",
            ),
        ]
        .spacing(4)
        .into();
        let mut body: Vec<Element<'a, Message>> = Vec::new();
        let mut asking: Vec<(String, Vec<String>)> = Vec::new();
        for tile in &tiles {
            let mut words = column![
                text(tile.name.clone())
                    .size(15)
                    .font(BOLD)
                    .color(theme.text)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(2)
            .width(Length::Fill);
            if !tile.byline.is_empty() {
                words = words.push(
                    crate::elide::elide(tile.byline.clone())
                        .size(12)
                        .color(theme.muted),
                );
            }
            let mut line = row![face(theme, tile.icon.as_ref(), &tile.name, 32), words]
                .spacing(10)
                .align_y(Alignment::Center);
            if let Some(icons) = tile.icons(look) {
                line = line.push(icons);
            }
            body.push(line.into());
            let powerful = page::powerful_lines(&tile.capabilities);
            if !powerful.is_empty() {
                asking.push((tile.name.clone(), powerful));
            }
        }
        if !asking.is_empty() {
            body.push(powerful_warning(
                theme,
                &asking,
                "I understand what these plugins can do",
                confirmed,
            ));
        }
        let turn_on = !self.s.plugins.bulk_leave_off;
        body.push(
            button(
                row![
                    look.checkbox(turn_on, false),
                    text("Turn them on after installing")
                        .size(14)
                        .color(theme.text),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(0)
            .on_press(plugin_message(PluginEvent::BulkTurnOn(!turn_on)))
            .style(controls::ink_style(Color::TRANSPARENT, Color::TRANSPARENT))
            .into(),
        );
        let risky = !asking.is_empty();
        let foot = crate::dialog::buttons([
            controls::action(
                theme,
                "Cancel",
                ActionKind::Ghost,
                Some(plugin_message(PluginEvent::BulkReview(false))),
            )
            .into(),
            controls::action(
                theme,
                format!("Install all ({count})"),
                if risky {
                    ActionKind::Danger
                } else {
                    ActionKind::Primary
                },
                (count > 0 && (!risky || confirmed))
                    .then(|| plugin_message(PluginEvent::BulkInstall)),
            )
            .into(),
        ]);
        self.modal(theme, head, body, foot, PluginEvent::BulkReview(false))
    }

    /// The run of installs a review started: each row says where it is while
    /// they go one after another, and the summary says how many went in, were
    /// passed over and failed, with why.
    fn bulk_run_modal(self, theme: &Theme, bulk: &Bulk) -> Element<'a, Message> {
        let finished = bulk.finished();
        let (installed, skipped, failed) = bulk.counts();
        let total = bulk.rows.len();
        let done = installed + skipped + failed;
        let title = if finished {
            "Done".to_owned()
        } else {
            format!("Installing {} of {total}", (done + 1).min(total))
        };
        let mut sums: Vec<String> = Vec::new();
        for (count, word) in [
            (installed, "installed"),
            (skipped, "skipped"),
            (failed, "failed"),
        ] {
            if count > 0 {
                sums.push(format!("{count} {word}"));
            }
        }
        let summary = if sums.is_empty() {
            "Nothing has been installed yet.".to_owned()
        } else {
            sums.join(" \u{b7} ")
        };
        let head = column![
            text(title).size(20).font(BOLD).color(theme.text),
            form::note(theme, summary),
        ]
        .spacing(4)
        .into();
        let mut body: Vec<Element<'a, Message>> = Vec::new();
        for each in &bulk.rows {
            let (words, ink): (String, Color) = match &each.state {
                BulkState::Waiting => ("Waiting".into(), theme.muted),
                BulkState::Fetching => ("Fetching\u{2026}".into(), theme.secondary),
                BulkState::Installing => ("Installing\u{2026}".into(), theme.secondary),
                BulkState::Installed => (
                    if bulk.turn_on {
                        "Installed and on".into()
                    } else {
                        "Installed".into()
                    },
                    theme.live,
                ),
                BulkState::Skipped(why) => (format!("Skipped: {why}"), theme.muted),
                BulkState::Failed(why) => (format!("Failed: {why}"), theme.danger),
            };
            body.push(
                column![
                    text(each.name.clone())
                        .size(14)
                        .font(BOLD)
                        .color(theme.text),
                    text(words).size(13).color(ink).width(Length::Fill),
                ]
                .spacing(2)
                .into(),
            );
        }
        let foot = crate::dialog::buttons([controls::action(
            theme,
            if finished { "Done" } else { "Stop" },
            if finished {
                ActionKind::Primary
            } else {
                ActionKind::Ghost
            },
            Some(plugin_message(PluginEvent::EndBulk)),
        )
        .into()]);
        self.modal(theme, head, body, foot, PluginEvent::EndBulk)
    }

    /// The question before uninstalling the ticked plugins: which, and
    /// whether their data goes too.
    fn uninstall_many_modal(self, theme: &Theme, view: &page::View) -> Element<'a, Message> {
        let names: Vec<String> = view
            .installed
            .iter()
            .filter(|plugin| self.s.plugins.picked.contains(&plugin.id))
            .map(|plugin| plugin.name.clone())
            .collect();
        let head = text(if names.len() == 1 {
            "Uninstall 1 plugin?".to_owned()
        } else {
            format!("Uninstall {} plugins?", names.len())
        })
        .size(20)
        .font(BOLD)
        .color(theme.text)
        .into();
        let body = vec![
            text(names.join(", "))
                .size(14)
                .color(theme.secondary)
                .width(Length::Fill)
                .into(),
            form::note(
                theme,
                "Their data is kept unless you choose to delete it with them: an uninstalled \
                 plugin installed again finds its settings where they were.",
            ),
        ];
        let foot = crate::dialog::buttons([
            controls::action(
                theme,
                "Cancel",
                ActionKind::Ghost,
                Some(plugin_message(PluginEvent::AskBulkUninstall(false))),
            )
            .into(),
            controls::action(
                theme,
                "Uninstall and delete data",
                ActionKind::Danger,
                Some(plugin_message(PluginEvent::BulkUninstall {
                    delete_data: true,
                })),
            )
            .into(),
            controls::action(
                theme,
                "Uninstall",
                ActionKind::Danger,
                Some(plugin_message(PluginEvent::BulkUninstall {
                    delete_data: false,
                })),
            )
            .into(),
        ]);
        self.modal(
            theme,
            head,
            body,
            foot,
            PluginEvent::AskBulkUninstall(false),
        )
    }

    /// The bar at the foot of the page while a pick mode has something
    /// ticked: how many, and what to do with them. It stays where it is as the
    /// list scrolls under it.
    pub(in crate::settings) fn plugin_select_bar(self) -> Option<Element<'a, Message>> {
        let plugins = &self.s.plugins;
        if self.s.section() != crate::settings::Section::Plugins
            || !plugins.selecting
            || plugins.picked.is_empty()
            || plugins.open.is_some()
        {
            return None;
        }
        let theme = self.cx.look.theme;
        let view = plugins.view(self.cx.app);
        let count = plugins.picked.len();
        let mut buttons: Vec<Element<'a, Message>> = Vec::new();
        let counted = format!("{count} selected");
        match plugins.tab {
            Tab::Browse => {
                buttons.push(
                    controls::action(
                        theme,
                        format!("Install {count}"),
                        ActionKind::Primary,
                        Some(plugin_message(PluginEvent::BulkReview(true))),
                    )
                    .into(),
                );
            }
            Tab::Installed => {
                let updates = view
                    .installed
                    .iter()
                    .filter(|plugin| plugins.picked.contains(&plugin.id))
                    .filter(|plugin| plugin.update.is_some())
                    .count();
                buttons.push(
                    controls::action(
                        theme,
                        "Turn on",
                        ActionKind::Plain,
                        Some(plugin_message(PluginEvent::BulkSet(true))),
                    )
                    .into(),
                );
                buttons.push(
                    controls::action(
                        theme,
                        "Turn off",
                        ActionKind::Plain,
                        Some(plugin_message(PluginEvent::BulkSet(false))),
                    )
                    .into(),
                );
                if updates > 0 {
                    buttons.push(
                        controls::action(
                            theme,
                            format!("Update {updates}"),
                            ActionKind::Primary,
                            Some(plugin_message(PluginEvent::BulkUpdate)),
                        )
                        .into(),
                    );
                }
                buttons.push(
                    controls::action(
                        theme,
                        "Uninstall",
                        ActionKind::Danger,
                        Some(plugin_message(PluginEvent::AskBulkUninstall(true))),
                    )
                    .into(),
                );
            }
            _ => return None,
        }
        buttons.push(
            controls::action(
                theme,
                "Cancel",
                ActionKind::Ghost,
                Some(plugin_message(PluginEvent::Select(false))),
            )
            .into(),
        );
        let ground = theme.raised;
        let edge = theme.edge;
        let bar = container(
            row![
                container(text(counted).size(14).font(BOLD).color(theme.text)).width(Length::Fill),
                row(buttons).spacing(8).align_y(Alignment::Center),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding([10, 14])
        .max_width(form::COLUMN)
        .style(move |_| container::Style {
            background: Some(ground.into()),
            border: iced::Border {
                color: edge,
                width: 1.0,
                radius: 10.0.into(),
            },
            shadow: iced::Shadow {
                color: Color {
                    a: 0.35,
                    ..Color::BLACK
                },
                offset: iced::Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
            ..Default::default()
        });
        Some(
            container(bar)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(iced::Padding {
                    bottom: 14.0,
                    left: form::PAGE_SIDE,
                    right: form::PAGE_SIDE,
                    top: 0.0,
                })
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .into(),
        )
    }
}

/// Keep the specific grants visible, including each host and any warnings.
fn permission_panel<'a>(look: crate::look::Look<'a>, review: &Review) -> Element<'a, Message> {
    let theme = look.theme;
    let mut rows = column![].spacing(10);
    for (index, kind) in access_rows(look, &review.capabilities, &review.network)
        .into_iter()
        .enumerate()
    {
        if index != 0 {
            rows = rows.push(form::rule(theme));
        }
        rows = rows.push(kind);
    }
    let background = theme.chat;
    let edge = crate::style::edge(theme.line, theme.radius(10.0));
    container(rows)
        .padding([12, 14])
        .width(Length::Fill)
        .style(move |_| {
            container::Style::default()
                .background(background)
                .border(edge)
        })
        .into()
}

/// A marketplace review says who reviewed the source. It doesn't certify the plugin.
fn review_source<'a>(look: crate::look::Look<'a>, review: &Review) -> Element<'a, Message> {
    use crate::pictures::Icon;
    let theme = look.theme;
    let (icon, label, ink) = if review.reviewed {
        (
            Icon::Shield,
            "Reviewed by marketplace maintainers",
            theme.secondary,
        )
    } else {
        (Icon::TriangleAlert, "Unreviewed source", theme.loud)
    };
    let mut origin = review.source.clone();
    if !review.path.is_empty() {
        origin.push_str(" · ");
        origin.push_str(&review.path);
    }
    if !review.commit.is_empty() {
        origin.push_str(" · ");
        origin.extend(review.commit.chars().take(12));
    }
    column![
        row![
            look.glyph(icon, 14, ink),
            text(label).size(13).font(crate::fonts::MEDIUM).color(ink)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        text(origin)
            .size(12)
            .color(theme.muted)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(3)
    .into()
}

pub(super) const POWERFUL_NOTICE: &str = "Only install plugins you trust. These permissions go beyond the sandbox. \
     They require “Allow powerful plugins” in Options. Yapfast asks before the first use of each permission.";

/// The red box a powerful permission is said in: for each plugin that asks,
/// its name and a sentence for each, and the box to tick that you understand.
fn powerful_warning<'a>(
    theme: &Theme,
    asking: &[(String, Vec<String>)],
    tick: &'a str,
    confirmed: bool,
) -> Element<'a, Message> {
    let danger = theme.danger;
    let mut warning = column![
        text("Powerful permissions")
            .size(15)
            .font(BOLD)
            .color(danger)
    ]
    .spacing(6);
    for (name, sentences) in asking {
        warning = warning.push(text(name.clone()).size(13).font(BOLD).color(theme.text));
        for sentence in sentences {
            warning = warning.push(text(sentence.clone()).size(13).color(theme.text));
        }
    }
    warning = warning.push(text(POWERFUL_NOTICE).size(12).color(theme.secondary));
    warning = warning.push(
        row![
            form::toggle(
                theme,
                confirmed,
                Some(plugin_message(PluginEvent::ConfirmPowerful(!confirmed))),
            ),
            text(tick).size(13).color(theme.text),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );
    container(warning)
        .padding(12)
        .width(Length::Fill)
        .style(move |_| {
            container::Style::default()
                .background(Color { a: 0.12, ..danger })
                .border(iced::Border {
                    color: danger,
                    width: 1.0,
                    radius: 8.0.into(),
                })
        })
        .into()
}
