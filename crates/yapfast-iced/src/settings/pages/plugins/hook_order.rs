//! The order in which enabled plugins see each other's changes.
use iced::{
    Alignment, Element, Length,
    widget::{column, container, row, text},
};
use yapfast_core::{
    i18n::tr,
    plugins::{
        page::View,
        registry::{HookEdit, HookOrder},
    },
};
use yapfast_plugin_api::hook::HookKind;

use super::{PluginEvent, PluginPage, list_card_padded, plugin_message};
use crate::{
    app::Message,
    controls::{self, Kind},
    fonts::BOLD,
    form,
    look::Look,
    pictures::Icon,
    reorder::Reorder,
};

fn title(hook: HookKind) -> &'static str {
    match hook {
        HookKind::MessagePreSend => tr("Before sending a message"),
        HookKind::MessagePreEdit => tr("Before editing a message"),
        HookKind::TypingPreSend => tr("Before showing that you're typing"),
        HookKind::AttachmentPreUpload => tr("Before uploading a file"),
        HookKind::ActivityPrePublish => tr("Before sharing your activity"),
        HookKind::LinkOpen => tr("When opening a link"),
        HookKind::SwitcherRank => tr("Quick switcher results"),
        HookKind::NotificationPreShow => tr("Before showing a notification"),
        HookKind::ToastPreShow => tr("Before showing a plugin notification"),
        HookKind::VoicePreLeave => tr("Before leaving a call"),
    }
}

pub(super) fn sections<'a>(
    look: Look<'a>,
    view: &View,
    page: &PluginPage,
) -> Vec<Element<'a, Message>> {
    let theme = look.theme;
    let orders = &view.hook_orders;
    let current = orders
        .iter()
        .position(|order| Some(order.hook) == page.selected_hook)
        .unwrap_or(0);
    let Some(order) = orders.get(current) else {
        return vec![form::note(
            theme,
            tr(
                "When two or more enabled plugins can handle the same action, you can change their order here.",
            ),
        )];
    };
    let open = page.dropdown.as_deref() == Some("hook-order");
    let choices = std::sync::Arc::clone(orders);
    let selector = form::dropdown(
        orders
            .iter()
            .map(|order| title(order.hook).to_owned())
            .collect(),
        Some(current),
        open,
        plugin_message(PluginEvent::Dropdown(
            (!open).then(|| "hook-order".to_owned()),
        )),
        move |index| plugin_message(PluginEvent::SelectHook(choices[index].hook)),
    )
    .enabled(orders.len() > 1)
    .view(look);
    let header = row![
        selector,
        controls::action(
            theme,
            tr("Reset"),
            Kind::Ghost,
            order.custom.then(|| edit(HookEdit::Reset(order.hook))),
        )
        .small()
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let mut parts = vec![
        form::note(
            theme,
            tr(
                "Drag a handle or use the buttons to change which plugin runs first. Plugins always run after their dependencies.",
            ),
        ),
        header.into(),
    ];
    if order.hook == HookKind::SwitcherRank {
        parts.push(form::note(
            theme,
            tr("Only the first plugin ranks quick switcher results."),
        ));
    }
    parts.push(list_card_padded(theme, vec![rows(look, view, order)], 4));
    parts
}

fn edit(change: HookEdit) -> Message {
    plugin_message(PluginEvent::EditHook(change))
}

fn rows<'a>(look: Look<'a>, view: &View, order: &HookOrder) -> Element<'a, Message> {
    let theme = look.theme;
    let shown = order.clone();
    let moved = move |from, to| {
        edit(HookEdit::Move {
            shown: shown.clone(),
            from,
            to,
        })
    };
    let mut rows = Vec::with_capacity(order.rows.len());
    let mut movable = Vec::with_capacity(order.rows.len());
    for (i, plugin) in order.rows.iter().enumerate() {
        let can_move = plugin.first < plugin.last;
        movable.push(can_move);
        let id = plugin.id.as_str();
        let name = view.plugin(id).map_or(id, |p| &p.name);
        let label = column![
            text(name.to_owned())
                .size(14)
                .font(BOLD)
                .color(theme.text)
                .wrapping(text::Wrapping::None),
            text(id.to_owned())
                .width(Length::Fill)
                .size(12)
                .color(theme.muted)
                .wrapping(text::Wrapping::None)
        ]
        .spacing(2)
        .width(Length::Fill);
        let line = row![
            text(if can_move { "⠿" } else { "" })
                .size(18)
                .color(theme.muted)
                .width(20),
            text((i + 1).to_string())
                .size(13)
                .color(theme.muted)
                .width(24),
            container(label).clip(true).width(Length::Fill),
            look.icon_button(
                Icon::ChevronUp,
                tr("Move Up"),
                (i > plugin.first).then(|| moved(i, i - 1))
            )
            .fill(theme.button_default),
            look.icon_button(
                Icon::ChevronDown,
                tr("Move Down"),
                (i < plugin.last).then(|| moved(i, i + 1))
            )
            .fill(theme.button_default),
        ]
        .align_y(Alignment::Center)
        .spacing(6);
        rows.push(container(line).padding([8, 0]).width(Length::Fill).into());
    }
    Reorder::new(rows, movable, 26.0, moved)
        .lifted(theme.raised, 6.0)
        .into()
}
