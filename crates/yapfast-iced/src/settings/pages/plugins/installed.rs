//! Settings → Plugins → Installed: a row a plugin with its switch, those that
//! need the person first, and what to do with several of them.

use iced::widget::{column, row};

use super::browse::about;
use super::*;

impl<'a> Page<'a> {
    pub(super) fn installed_tab(
        self,
        theme: &'a Theme,
        view: &page::View,
    ) -> Vec<Element<'a, Message>> {
        if view.installed.is_empty() {
            return vec![self.nothing_installed(theme, view)];
        }
        let query = self.s.plugins.installed_search.as_str();
        let matching: Vec<&Installed> = view
            .installed
            .iter()
            .filter(|plugin| installed_matches(plugin, query))
            .collect();
        let mut parts = vec![self.installed_bar(theme, view, matching.len())];
        parts.extend(back_on(theme, view));
        if matching.is_empty() {
            parts.push(theme_kit::notice(
                self.cx.look,
                Icon::Search,
                theme.secondary,
                format!("Nothing installed matches \u{201c}{}\u{201d}", query.trim()),
                None,
                vec![
                    controls::action(
                        theme,
                        "Search all plugins",
                        ActionKind::Primary,
                        Some(plugin_message(PluginEvent::SearchAll)),
                    )
                    .small()
                    .into(),
                    controls::action(
                        theme,
                        "Clear the search",
                        ActionKind::Ghost,
                        Some(plugin_message(PluginEvent::SearchInstalled(String::new()))),
                    )
                    .small()
                    .into(),
                ],
            ));
            return parts;
        }
        let easy = updates_to_take(&view.installed);
        let sort = Sort::of(&self.cx.layout.plugin_sort);
        for (at, (heading, group)) in ["Needs attention", "On", "Off"]
            .into_iter()
            .zip(grouped(matching, sort))
            .enumerate()
        {
            let update_all = (at == 0 && easy > 1 && !self.s.plugins.selecting).then(|| {
                controls::action(
                    theme,
                    format!("Update all ({easy})"),
                    ActionKind::Primary,
                    Some(plugin_message(PluginEvent::UpdateAll)),
                )
                .small()
            });
            parts.extend(
                form::section(format!("{heading} \u{b7} {}", group.len()))
                    .action(update_all)
                    .extend(group.into_iter().map(|plugin| self.installed_row(plugin)))
                    .view(self.cx.look),
            );
        }
        parts
    }

    /// The first thing anyone sees here: where plugins come from.
    fn nothing_installed(self, theme: &Theme, view: &page::View) -> Element<'a, Message> {
        let listed = listings(view)
            .iter()
            .filter(|listing| listing.kind == page::Kind::Plugin)
            .count();
        let browse = if listed == 0 {
            "Browse plugins".to_owned()
        } else {
            format!("Browse {listed} plugins")
        };
        let browse = controls::action(
            theme,
            browse,
            ActionKind::Primary,
            Some(plugin_message(PluginEvent::Tab(Tab::Browse))),
        );
        let import = controls::action(
            theme,
            "Import from another client",
            ActionKind::Plain,
            Some(plugin_message(PluginEvent::Tab(Tab::FromClient))),
        );
        let ways: Element<'a, Message> = if self.narrow() {
            column![browse, import]
                .spacing(8)
                .align_x(Alignment::Center)
                .into()
        } else {
            row![browse, import].spacing(8).into()
        };
        container(
            column![
                self.cx.look.glyph(Icon::Plugins, 36, theme.muted),
                text("No plugins yet").size(18).font(BOLD).color(theme.text),
                text(
                    "Plugins add to what Yapfast shows and does. You see what each one can do \
                     before you install it."
                )
                .size(14)
                .color(theme.secondary)
                .center(),
                ways,
            ]
            .spacing(12)
            .max_width(440)
            .align_x(Alignment::Center),
        )
        .padding([64, 16])
        .center_x(Length::Fill)
        .into()
    }

    /// The search, with a menu at its end of what is done to the whole list;
    /// while plugins are being ticked, what ends that instead.
    fn installed_bar(self, theme: &Theme, view: &page::View, shown: usize) -> Element<'a, Message> {
        let look = self.cx.look;
        let search = container(self.search_box(
            theme,
            INSTALLED_SEARCH,
            "Search installed plugins",
            &self.s.plugins.installed_search,
            PluginEvent::SearchInstalled,
        ))
        .width(Length::Fill);
        if self.s.plugins.selecting {
            return self.picking_bar(theme, search.into(), shown);
        }
        let easy = updates_to_take(&view.installed);
        let mut rows = Vec::new();
        if easy > 0 {
            rows.push(MenuRow::new(
                Icon::Refresh,
                format!("Update all ({easy})"),
                PluginEvent::UpdateAll,
            ));
        }
        rows.push(MenuRow::new(
            Icon::CheckDouble,
            "Select several",
            PluginEvent::Select(true),
        ));
        if view.installed.iter().any(|plugin| plugin.enabled) {
            rows.push(MenuRow::new(
                Icon::Ban,
                "Turn all off",
                PluginEvent::TurnAllOff,
            ));
        }
        let sort = Sort::of(&self.cx.layout.plugin_sort);
        for (at, each) in Sort::ALL.into_iter().enumerate() {
            let line = MenuRow::new(None, each.label(), PluginEvent::SortInstalled(each))
                .chosen(each == sort);
            rows.push(if at == 0 { line.apart() } else { line });
        }
        let more = menu(
            look,
            self.s.plugins.dropdown.as_deref() == Some(LIST_MENU),
            look.icon_button(Icon::Ellipsis, "More", toggle_menu(self.s, LIST_MENU))
                .size(36.0, 18),
            rows,
        );
        row![search, more]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
    }

    /// The search while plugins are being ticked: all that show at once, and
    /// the way out.
    pub(super) fn picking_bar(
        self,
        theme: &Theme,
        search: Element<'a, Message>,
        shown: usize,
    ) -> Element<'a, Message> {
        let rest = row![
            controls::action(
                theme,
                format!("Select all shown ({shown})"),
                ActionKind::Plain,
                (shown > 0).then(|| plugin_message(PluginEvent::PickShown)),
            ),
            controls::action(
                theme,
                "Done",
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::Select(false))),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        self.beside_search(search, rest)
    }

    /// One plugin: its icon, its name over a line that says what matters most
    /// about it now, what it needs done, and its switch. Pressing the row
    /// opens its page, or ticks it while plugins are being ticked.
    fn installed_row(self, plugin: &Installed) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let icon = self.cx.picture(&icon_url(&plugin.id), ICON, ICON, true);
        let mut name = row![
            crate::elide::elide(plugin.name.clone())
                .size(15)
                .font(BOLD)
                .color(theme.text)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        // A plugin with a powerful permission is marked wherever it is
        // listed, for as long as it is installed.
        if page::has_powerful(&plugin.capabilities) {
            name = name.push(theme_kit::tag(look, "Powerful", theme.danger, false, None));
        }
        let mut line = row![].spacing(6).align_y(Alignment::Center);
        let said = self.row_says(plugin);
        let alone = said.is_some() && plugin.status.trouble().is_some();
        if let Some((words, ink)) = said {
            line = line.push(if alone {
                Element::from(crate::elide::elide(words).size(13).color(ink))
            } else {
                text(words)
                    .size(13)
                    .color(ink)
                    .wrapping(text::Wrapping::None)
                    .into()
            });
        }
        if !alone && !plugin.description.is_empty() {
            line = line.push(
                crate::elide::elide(about(&plugin.description).to_owned())
                    .size(13)
                    .color(theme.secondary),
            );
        }
        let words = column![name, line].spacing(2).width(Length::Fill);
        let mut across = row![].spacing(12).align_y(Alignment::Center);
        let press = if self.s.plugins.selecting {
            across = across.push(look.checkbox(self.s.plugins.picked.contains(&plugin.id), false));
            PluginEvent::Pick(plugin.id.clone())
        } else {
            PluginEvent::Show(plugin.id.clone())
        };
        across = across
            .push(face(theme, icon.as_ref(), &plugin.name, ICON))
            .push(words);
        if !self.s.plugins.selecting {
            if let Some(action) = self.fix(theme, plugin) {
                across = across.push(action.small());
            }
            if !plugin.settings.schema.settings.is_empty() {
                across = across.push(
                    look.icon_button(
                        Icon::Settings,
                        "Settings",
                        plugin_message(PluginEvent::Show(plugin.id.clone())),
                    )
                    .size(32.0, 18),
                );
            }
            across = across.push(form::toggle(
                theme,
                plugin.enabled,
                Some(plugin_message(PluginEvent::SetEnabled {
                    id: plugin.id.clone(),
                    enabled: !plugin.enabled,
                })),
            ));
        }
        pressed_row(theme, across.into(), press)
    }

    /// What a plugin needs done: started again, or updated. While its update
    /// is on its way, a button that says so.
    pub(super) fn fix(
        self,
        theme: &Theme,
        plugin: &Installed,
    ) -> Option<controls::Action<'a, Message>> {
        let view = self.s.plugins.view(self.cx.app);
        if let Some(busy) = busy(view.progress.get(&plugin.id), true) {
            return Some(controls::action(theme, busy, ActionKind::Plain, None));
        }
        if suspended(plugin) {
            return Some(controls::action(
                theme,
                "Restart",
                ActionKind::Plain,
                Some(plugin_message(PluginEvent::Restart(plugin.id.clone()))),
            ));
        }
        plugin.update.as_ref()?;
        Some(controls::action(
            theme,
            "Update",
            ActionKind::Plain,
            Some(plugin_message(PluginEvent::Update(plugin.id.clone()))),
        ))
    }

    /// The one thing to know about a plugin now, before what it does: what
    /// went wrong, what everyone sees of it, that it has an update, that it
    /// takes a lot, or that it doesn't run everywhere.
    fn row_says(self, plugin: &Installed) -> Option<(String, Color)> {
        let theme = self.cx.look.theme;
        if let Some(trouble) = plugin.status.trouble() {
            return Some((trouble, theme.danger_text));
        }
        let view = self.s.plugins.view(self.cx.app);
        if let Some(Progress::Failed(why)) = view.progress.get(&plugin.id) {
            return Some((format!("Couldn't update: {why}"), theme.danger_text));
        }
        // The activity a plugin shows on the profile is seen by everyone.
        if let Some(shown) = self
            .cx
            .state
            .plugin_activity
            .as_ref()
            .filter(|shown| shown.plugin.as_str() == plugin.id)
        {
            return Some((
                format!("Shows \u{201c}{}\u{201d} on your profile", shown.name),
                theme.live,
            ));
        }
        if let Some(update) = &plugin.update {
            return Some((update_words(&plugin.version, update), theme.accent));
        }
        let (cpu, memory) = self.heavy_marks();
        if heavy(&plugin.usage, cpu, memory).is_some() {
            return Some((
                format!(
                    "Heavy: {} processor, {}",
                    percent(plugin.usage.recent_percent()),
                    page::bytes(plugin.usage.memory.unwrap_or_default())
                ),
                theme.loud,
            ));
        }
        Some((plugin.scope.summary()?, theme.muted))
    }
}

/// An update in a row's line: which version, and that it asks for more.
fn update_words(version: &str, update: &page::Update) -> String {
    let target = match update_target(version, update) {
        target if target == update.version => format!("Version {target}"),
        _ => "A new build".to_owned(),
    };
    if update.adds.is_empty() {
        format!("{target} is out")
    } else {
        format!("{target} asks for more access")
    }
}

/// A row of a list that opens something: lit under the pointer, its own
/// buttons and switch taking their presses first.
pub(super) fn pressed_row<'a>(
    theme: &Theme,
    body: Element<'a, Message>,
    press: PluginEvent,
) -> Element<'a, Message> {
    let hover = theme.hover;
    button(body)
        .padding([10, 16])
        .width(Length::Fill)
        .on_press(plugin_message(press))
        .style(move |_, status| button::Style {
            background: controls::lights(status).then(|| hover.into()),
            ..button::Style::default()
        })
        .into()
}

/// What an install or an update that is on its way is doing, for the button
/// that started it.
pub(super) fn busy(progress: Option<&Progress>, updating: bool) -> Option<&'static str> {
    match progress? {
        Progress::Fetching | Progress::Installing if updating => Some("Updating\u{2026}"),
        Progress::Fetching => Some("Fetching\u{2026}"),
        Progress::Installing => Some("Installing\u{2026}"),
        Progress::Waiting => Some("Reviewing\u{2026}"),
        Progress::Installed | Progress::Failed(_) => None,
    }
}

/// The plugins "Turn them back on" would turn on: remembered as "Turn all
/// off" was pressed, still installed, and off now.
pub(super) fn restorable(view: &page::View) -> Vec<&Installed> {
    view.installed
        .iter()
        .filter(|plugin| !plugin.enabled && view.all_off.contains(&plugin.id))
        .collect()
}

/// The way back after "Turn all off", over the list until it's taken.
fn back_on<'a>(theme: &Theme, view: &page::View) -> Option<Element<'a, Message>> {
    let names: Vec<&str> = restorable(view)
        .iter()
        .map(|plugin| plugin.name.as_str())
        .collect();
    let were = match names.as_slice() {
        [] => return None,
        [one] => format!("{one} was on."),
        [first, second] => format!("{first} and {second} were on."),
        [first, second, rest @ ..] => {
            format!("{first}, {second} and {} more were on.", rest.len())
        }
    };
    let line = row![
        labelled(theme, "All plugins were turned off", were),
        controls::action(
            theme,
            "Turn them back on",
            ActionKind::Primary,
            Some(plugin_message(PluginEvent::TurnBackOn)),
        )
        .small(),
    ]
    .spacing(form::GAP)
    .align_y(Alignment::Center);
    Some(form::card(theme, line))
}

/// How many updates Update all takes: those that ask for nothing new. The
/// rest are reviewed, each from its own row.
fn updates_to_take(installed: &[Installed]) -> usize {
    installed
        .iter()
        .filter_map(|plugin| plugin.update.as_ref())
        .filter(|update| update.adds.is_empty())
        .count()
}

/// The installed plugins in the groups the tab lists: those that failed or
/// have an update, those that are on and those that are off, each in `sort`'s
/// order. A sort by what they cost puts the most first, and ties keep the
/// view's order, by id.
pub(super) fn grouped(matching: Vec<&Installed>, sort: Sort) -> [Vec<&Installed>; 3] {
    let (needing, rest): (Vec<&Installed>, Vec<&Installed>) = matching
        .into_iter()
        .partition(|plugin| plugin.update.is_some() || plugin.status.trouble().is_some());
    let (on, off): (Vec<&Installed>, Vec<&Installed>) =
        rest.into_iter().partition(|plugin| plugin.enabled);
    let mut groups = [needing, on, off];
    for group in &mut groups {
        match sort {
            Sort::Name => group.sort_by_cached_key(|plugin| plugin.name.to_lowercase()),
            Sort::CpuNow => {
                group.sort_by_key(|plugin| std::cmp::Reverse(plugin.usage.recent_cpu));
            }
            Sort::Memory => group.sort_by_key(|plugin| std::cmp::Reverse(plugin.usage.memory)),
            Sort::CpuTotal => group.sort_by_key(|plugin| std::cmp::Reverse(plugin.usage.cpu)),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(id: &str, enabled: bool) -> Installed {
        Installed {
            id: id.into(),
            name: id.to_uppercase(),
            enabled,
            ..Installed::default()
        }
    }

    #[test]
    fn plugins_that_failed_or_have_an_update_come_first() {
        let mut updated = plugin("updated", false);
        updated.update = Some(page::Update::default());
        let mut crashed = plugin("crashed", true);
        crashed.status = page::Status::Suspended(page::Suspension::Crashed);
        let all = [
            plugin("b-on", true),
            updated,
            plugin("off", false),
            crashed,
            plugin("a-on", true),
        ];
        let ids = grouped(all.iter().collect(), Sort::Name)
            .map(|group| group.iter().map(|each| each.id.clone()).collect::<Vec<_>>());
        assert_eq!(
            ids,
            [
                vec!["crashed", "updated"],
                vec!["a-on", "b-on"],
                vec!["off"]
            ]
        );
    }

    #[test]
    fn update_all_leaves_out_the_updates_that_ask_for_more() {
        let mut easy = plugin("easy", true);
        easy.update = Some(page::Update::default());
        let mut asks = plugin("asks", true);
        asks.update = Some(page::Update {
            adds: vec!["messages.read".into()],
            ..page::Update::default()
        });
        assert_eq!(updates_to_take(&[easy, asks, plugin("none", true)]), 1);
    }

    /// A row's line says which version is out, and when it asks for more.
    #[test]
    fn a_row_says_what_its_update_is() {
        let update = |version: &str, adds: &[&str]| page::Update {
            version: version.into(),
            adds: adds.iter().map(|add| (*add).to_owned()).collect(),
            ..page::Update::default()
        };
        assert_eq!(
            update_words("1.0.0", &update("1.1.0", &[])),
            "Version 1.1.0 is out"
        );
        assert_eq!(
            update_words("1.0.0", &update("1.1.0", &["net.any"])),
            "Version 1.1.0 asks for more access"
        );
        assert_eq!(
            update_words("1.0.0", &update("1.0.0", &[])),
            "A new build is out"
        );
    }
}
