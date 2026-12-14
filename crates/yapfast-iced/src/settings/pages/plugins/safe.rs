//! The Installed tab's safe-mode row: "Turn all plugins off", and once it was
//! pressed, "Turn them back on" with the set it remembered
//! (`yapfast_core::plugins::safe_mode`).

use iced::{
    Alignment, Element, Length,
    widget::{column, container, row, text},
};
use yapfast_core::plugins::page;

use super::{PluginEvent, list_card, plugin_message};
use crate::{
    app::Message,
    controls::{self, Kind as ActionKind},
    form,
    theme::Theme,
};

/// The plugins "Turn them back on" would turn on: remembered, still
/// installed, and off now. Empty when there is nothing to restore.
pub(super) fn restorable(view: &page::View) -> Vec<&page::Installed> {
    view.installed
        .iter()
        .filter(|plugin| !plugin.enabled && view.all_off.contains(&plugin.id))
        .collect()
}

/// The row over the installed list: the way back while a remembered set
/// waits, else the way to turn every plugin off while any is on.
pub(super) fn all_off_row<'a>(theme: &Theme, view: &page::View) -> Option<Element<'a, Message>> {
    let back = restorable(view);
    let on = view
        .installed
        .iter()
        .filter(|plugin| plugin.enabled)
        .count();
    let (title, note, button) = if !back.is_empty() {
        let names: Vec<&str> = back.iter().map(|plugin| plugin.name.as_str()).collect();
        let note = match names.as_slice() {
            [one] => format!("{one} was on."),
            [first, second] => format!("{first} and {second} were on."),
            [first, second, rest @ ..] => {
                format!("{first}, {second} and {} more were on.", rest.len())
            }
            [] => String::new(),
        };
        (
            "All plugins were turned off".to_owned(),
            format!("{note} Turning them back on restores exactly that set."),
            controls::action(
                theme,
                "Turn them back on",
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::TurnBackOn)),
            ),
        )
    } else if on > 0 {
        (
            "Something not working right?".to_owned(),
            "Turn every plugin off, then back on one at a time. Yapfast remembers \
             the set."
                .to_owned(),
            controls::action(
                theme,
                "Turn all plugins off",
                ActionKind::Plain,
                Some(plugin_message(PluginEvent::TurnAllOff)),
            ),
        )
    } else {
        return None;
    };
    let words = column![
        text(title)
            .size(theme.type_size("body", 15.0))
            .color(theme.text),
        form::note(theme, note),
    ]
    .spacing(form::TIGHT / 2.0);
    // The button takes the width its words need: a fixed column would cut
    // "Turn all plugins off".
    let line = row![container(words).width(Length::Fill), button.small()]
        .spacing(form::GAP)
        .align_y(Alignment::Center);
    Some(list_card(theme, vec![line.into()]))
}
