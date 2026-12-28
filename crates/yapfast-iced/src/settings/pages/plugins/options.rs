//! Settings → Plugins → Options: what holds for every plugin. What most
//! people come for is open; the runtime's numbers, the order of the hooks and
//! the developer's tools are folded.

use iced::widget::row;

use super::*;

/// How wide this tab's dropdowns are: "Nearest the edge" fits.
const CHOICES: f32 = 168.0;
const PERFORMANCE: &str = "performance";
const HOOK_ORDER: &str = "hook-order-part";
const DEVELOPER: &str = "developer";

impl<'a> Page<'a> {
    pub(super) fn options_tab(
        self,
        theme: &'a Theme,
        view: &page::View,
    ) -> Vec<Element<'a, Message>> {
        [
            self.installing(theme, &view.advanced),
            self.in_window(theme),
            self.toasts(theme),
            self.trouble_options(theme, view),
            self.performance(theme, view),
            self.hook_order(view),
            self.developer(theme, &view.advanced),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// A row with a dropdown at its end: `labels` with the one at `chosen`
    /// set, and what choosing another sends.
    fn choice(
        self,
        name: &'static str,
        label: &'static str,
        hint: &'static str,
        labels: Vec<String>,
        chosen: Option<usize>,
        choose: impl Fn(usize) -> PluginEvent + 'a,
    ) -> Element<'a, Message> {
        let look = self.cx.look;
        form::setting(label)
            .hint(hint)
            .end(
                form::dropdown(
                    labels,
                    chosen,
                    self.s.plugins.dropdown.as_deref() == Some(name),
                    toggle_menu(self.s, name),
                    move |index| plugin_message(choose(index)),
                )
                .width(Length::Fixed(CHOICES))
                .view(look),
            )
            .view(look)
    }

    /// A row with a switch, which sends `event` for the other way round.
    fn option(
        self,
        theme: &Theme,
        label: &'static str,
        hint: &'static str,
        on: bool,
        event: fn(bool) -> PluginEvent,
    ) -> Element<'a, Message> {
        form::setting(label)
            .hint(hint)
            .switch(theme, on, Some(plugin_message(event(!on))))
            .view(self.cx.look)
    }

    fn installing(self, theme: &Theme, advanced: &Advanced) -> Option<Element<'a, Message>> {
        let layout = self.cx.layout;
        form::section("Installing")
            .push(self.option(
                theme,
                "Turn a plugin on once it's installed",
                "Each permission that asks still asks the first time it's used.",
                layout.plugin_turn_on_installed.unwrap_or(true),
                PluginEvent::SetTurnOnInstalled,
            ))
            .push(self.option(
                theme,
                "Skip the review when nothing is risky",
                "For marketplace plugins that can't read messages, send, reach the network or \
                 touch your files.",
                layout.plugin_skip_review,
                PluginEvent::SetSkipReview,
            ))
            .push(self.option(
                theme,
                "Allow powerful plugins",
                "They can read your files, reach any website or send as you, once you allow \
                 each. Turn this on only for plugins whose authors you trust.",
                advanced.powerful,
                PluginEvent::SetPowerful,
            ))
            .view(self.cx.look)
    }

    /// How what plugins draw shows among Yapfast's own, and the menu rows
    /// pinned to show always (a right click on a plugin's row in a menu pins
    /// it), each with Unpin.
    fn in_window(self, theme: &Theme) -> Option<Element<'a, Message>> {
        const COUNTS: [u32; 6] = [3, 4, 6, 8, 12, 0];
        let look = self.cx.look;
        let layout = self.cx.layout;
        let shown = layout.plugin_menu_rows.unwrap_or(crate::menus::PLUGIN_ROWS);
        let pins = layout.plugin_menu_pins.iter().map(|key| {
            let (plugin, words) = key.split_once('\u{1f}').unwrap_or(("", key.as_str()));
            form::setting(words)
                .hint(plugin)
                .end(
                    controls::action(
                        theme,
                        "Unpin",
                        ActionKind::Ghost,
                        Some(plugin_message(PluginEvent::Unpin(key.clone()))),
                    )
                    .small(),
                )
                .view(look)
        });
        form::section("In the window")
            .push(self.option(
                theme,
                "Name the plugin over what it draws",
                "Off, pointing at what a plugin drew names it.",
                layout.plugin_credits,
                PluginEvent::SetCredits,
            ))
            .push(
                self.choice(
                    "menu-rows",
                    "Plugin rows in a menu",
                    "The rest fold under More from plugins. Right-click a plugin's row to pin it.",
                    COUNTS
                        .iter()
                        .map(|count| match count {
                            0 => "All".to_owned(),
                            count => count.to_string(),
                        })
                        .collect(),
                    COUNTS.iter().position(|count| *count == shown),
                    move |index| {
                        PluginEvent::SetMenuRows(COUNTS.get(index).copied().unwrap_or(shown))
                    },
                ),
            )
            .extend(pins)
            .view(look)
    }

    /// Where plugins' toasts stack, which is on top, how many show at once
    /// and how long each stays.
    fn toasts(self, _theme: &Theme) -> Option<Element<'a, Message>> {
        use crate::plugin_toasts::{Corner, MOST, MOST_CHOICES, SECONDS, SECONDS_CHOICES, Setting};
        const ORDERS: [Option<bool>; 3] = [None, Some(true), Some(false)];
        let layout = self.cx.layout;
        let corner = layout
            .plugin_toast_corner
            .as_deref()
            .map(Corner::from_id)
            .unwrap_or_default();
        let most = layout.plugin_toast_most.unwrap_or(MOST);
        let seconds = layout.plugin_toast_seconds.unwrap_or(SECONDS);
        form::section("Plugins' toasts")
            .push(
                self.choice(
                    "toast-corner",
                    "Where they show",
                    "",
                    Corner::ALL
                        .iter()
                        .map(|corner| corner.label().to_owned())
                        .collect(),
                    Corner::ALL.iter().position(|one| *one == corner),
                    |index| {
                        PluginEvent::SetToasts(Setting::Corner(
                            Corner::ALL.get(index).copied().unwrap_or_default(),
                        ))
                    },
                ),
            )
            .push(
                self.choice(
                    "toast-order",
                    "Newest toast",
                    "",
                    ["Nearest the edge", "On top", "At the bottom"]
                        .map(str::to_owned)
                        .to_vec(),
                    ORDERS
                        .iter()
                        .position(|order| *order == layout.plugin_toast_newest_on_top),
                    |index| {
                        PluginEvent::SetToasts(Setting::NewestOnTop(
                            ORDERS.get(index).copied().flatten(),
                        ))
                    },
                ),
            )
            .push(self.choice(
                "toast-most",
                "Shown at once",
                "The rest wait under a \"+N more\" chip.",
                MOST_CHOICES.iter().map(u32::to_string).collect(),
                MOST_CHOICES.iter().position(|count| *count == most),
                move |index| {
                    PluginEvent::SetToasts(Setting::Most(
                        MOST_CHOICES.get(index).copied().unwrap_or(most),
                    ))
                },
            ))
            .push(
                self.choice(
                    "toast-time",
                    "Each stays",
                    "Pointing at them holds them. A plugin may ask for its own time.",
                    SECONDS_CHOICES
                        .iter()
                        .map(|seconds| match seconds {
                            0 => "Until closed".to_owned(),
                            seconds => format!("{seconds} seconds"),
                        })
                        .collect(),
                    SECONDS_CHOICES.iter().position(|one| *one == seconds),
                    move |index| {
                        PluginEvent::SetToasts(Setting::Seconds(
                            SECONDS_CHOICES.get(index).copied().unwrap_or(seconds),
                        ))
                    },
                ),
            )
            .view(self.cx.look)
    }

    /// Finding out whether a plugin is to blame, and the warning over the
    /// conversation when one asks too much of Discord.
    fn trouble_options(self, theme: &Theme, view: &page::View) -> Option<Element<'a, Message>> {
        let on = view
            .installed
            .iter()
            .filter(|plugin| plugin.enabled)
            .count();
        let off = installed::restorable(view).len();
        let (label, hint, action, event) = if off > 0 {
            (
                "Turn plugins back on",
                "The ones that were on when you turned all of them off.",
                "Turn back on",
                Some(PluginEvent::TurnBackOn),
            )
        } else {
            (
                "Turn all plugins off",
                "To see whether a problem comes from one. Yapfast remembers which were on.",
                "Turn all off",
                (on > 0).then_some(PluginEvent::TurnAllOff),
            )
        };
        form::section("If something goes wrong")
            .push(
                form::setting(label)
                    .hint(hint)
                    .end(
                        controls::action(
                            theme,
                            action,
                            ActionKind::Plain,
                            event.map(plugin_message),
                        )
                        .small(),
                    )
                    .view(self.cx.look),
            )
            .push(self.option(
                theme,
                "Warn when a plugin nears Discord's limits",
                "Discord paces the plugin either way. Its page lists what it asked for.",
                self.cx.layout.plugin_rate_warnings != Some(false),
                PluginEvent::SetRateWarnings,
            ))
            .view(self.cx.look)
    }

    /// A folded part of the tab, closed until its title is pressed.
    fn part(self, title: &'static str, name: &'static str) -> form::Section<'a, Message> {
        form::section(title).fold(
            self.unfolded_part(name, false),
            plugin_message(PluginEvent::Fold(name)),
            false,
        )
    }

    fn performance(self, theme: &Theme, view: &page::View) -> Option<Element<'a, Message>> {
        let budgets = page::MEMORY_BUDGETS;
        let budget = view.advanced.memory_budget;
        let idle = page::IDLE_MINUTES;
        let idle_minutes = view.advanced.idle_minutes;
        let (cpu, memory) = self.heavy_marks();
        let marks = |steps: [u32; 7], unit: &str| -> Vec<String> {
            steps
                .iter()
                .map(|step| match *step {
                    u32::MAX => "Never".to_owned(),
                    step => format!("{step}{unit}"),
                })
                .collect()
        };
        let using = match view.helper {
            Helper::Running { memory: Some(used) } => Some(form::padded(form::note(
                theme,
                format!(
                    "The helper that runs plugins is using {}.",
                    page::bytes(used)
                ),
            ))),
            _ => None,
        };
        self.part("Performance", PERFORMANCE)
            .push(self.choice(
                "budget",
                "Memory budget",
                "The most plugins may hold together. The one idle longest goes first.",
                budgets.iter().map(|mib| format!("{mib} MiB")).collect(),
                budgets.iter().position(|&mib| mib == budget),
                move |index| {
                    PluginEvent::SetMemoryBudget(budgets.get(index).copied().unwrap_or(budget))
                },
            ))
            .push(
                self.choice(
                    "idle",
                    "Put an idle plugin away after",
                    "It comes back when something it waits for happens.",
                    idle.iter()
                        .map(|minutes| format!("{minutes} min"))
                        .collect(),
                    idle.iter().position(|&minutes| minutes == idle_minutes),
                    move |index| {
                        PluginEvent::SetIdleMinutes(
                            idle.get(index).copied().unwrap_or(idle_minutes),
                        )
                    },
                ),
            )
            .push(self.choice(
                "heavy-cpu",
                "Heavy on the processor above",
                "Of one core, over the last 10 seconds.",
                marks(HEAVY_CPU, "%"),
                HEAVY_CPU.iter().position(|step| *step == cpu),
                move |index| PluginEvent::SetHeavyCpu(HEAVY_CPU.get(index).copied().unwrap_or(cpu)),
            ))
            .push(self.choice(
                "heavy-memory",
                "Heavy on memory above",
                "",
                marks(HEAVY_MEMORY, " MiB"),
                HEAVY_MEMORY.iter().position(|step| *step == memory),
                move |index| {
                    PluginEvent::SetHeavyMemory(HEAVY_MEMORY.get(index).copied().unwrap_or(memory))
                },
            ))
            .push_maybe(using)
            .view(self.cx.look)
    }

    fn hook_order(self, view: &page::View) -> Option<Element<'a, Message>> {
        self.part("Which plugin runs first", HOOK_ORDER)
            .extend(
                hook_order::sections(self.cx.look, view, &self.s.plugins)
                    .into_iter()
                    .map(form::padded),
            )
            .view(self.cx.look)
    }

    /// The devtools, and what the plugin helper reported of its
    /// operating-system sandbox, to look at or copy to whoever asked for it.
    fn developer(self, theme: &Theme, advanced: &Advanced) -> Option<Element<'a, Message>> {
        let look = self.cx.look;
        let open = self.s.plugins.sandbox_check;
        let report = &advanced.sandbox_report;
        let copy = (!report.is_empty())
            .then(|| plugin_message(PluginEvent::CopySandboxCheck(report.clone())));
        let check = form::setting("Sandbox check")
            .hint(if advanced.sandbox_unavailable {
                "Some of the operating system's restrictions aren't available here."
            } else {
                "What the plugin helper confined itself with when it started."
            })
            .end(
                row![
                    controls::action(
                        theme,
                        if open { "Hide" } else { "Show" },
                        ActionKind::Plain,
                        Some(plugin_message(PluginEvent::ToggleSandboxCheck)),
                    )
                    .small(),
                    controls::action(theme, "Copy", ActionKind::Plain, copy).small(),
                ]
                .spacing(form::TIGHT),
            );
        let said = open.then(|| {
            form::padded(if report.is_empty() {
                form::note(
                    theme,
                    "The helper hasn't started in this session. Turn a plugin on first.",
                )
            } else {
                text(report.clone())
                    .size(12)
                    .font(iced::Font::MONOSPACE)
                    .color(theme.text)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .into()
            })
        });
        self.part("Developer", DEVELOPER)
            .push(self.option(
                theme,
                "Plugin devtools",
                "A plugin's page shows its console, the slots it draws in and its calls. \
                 Nothing is recorded while this is off.",
                self.cx.layout.plugin_devtools,
                PluginEvent::SetDevtools,
            ))
            .push(check.view(look))
            .push_maybe(said)
            .view(look)
    }
}
