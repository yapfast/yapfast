//! "Yapfast didn't close properly": safe mode's question about the last run
//! (`yapfast_core::plugins::safe_mode`), asked in a dialog over the dimmed
//! window, like Yapfast's other questions, until the person answers.

use iced::{
    Element, Length,
    widget::{column, text},
};
use yapfast_core::application::plugins::CrashAnswer;

use crate::{
    app::{App, Message},
    controls::{self, Kind as ActionKind},
    ctx::Ctx,
};

/// The dialog's width, as the other questions' are.
const WIDTH: f32 = crate::dialog::CONFIRM_WIDTH;

/// Whether the question is up: asked, and not closed for this run.
pub fn asking(app: &App) -> bool {
    app.client.state().plugin_crash.is_some() && !app.crash_later
}

/// The question as a dialog over the dimmed window, while there is one: what
/// happened and the plugin the evidence names, that plugins stay off until
/// the person chooses, and the three answers (the first only when a plugin
/// is named). Closing it, with its X, Escape or a click outside, is
/// `later`.
pub fn view<'a>(later: bool, ctx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let crash = ctx.state.plugin_crash.as_ref().filter(|_| !later)?;
    let theme = ctx.look.theme;
    let mut body: Vec<Element<'a, Message>> = vec![
        ctx.look
            .dialog_head("Yapfast didn't close properly", Message::PluginCrashLater),
        text(crash.sentence())
            .size(theme.type_size("body", 15.0))
            .font(theme.font("body", crate::fonts::REGULAR))
            .color(theme.text)
            .width(Length::Fill)
            .into(),
    ];
    if !crash.paused.is_empty() {
        body.push(crate::form::note(
            theme,
            "Plugins stay off until you choose.",
        ));
    }
    let answer = |label: String, kind: ActionKind, answer: CrashAnswer| -> Element<'a, Message> {
        controls::action(theme, label, kind, Some(Message::PluginCrash(answer)))
            .wide(36.0)
            .into()
    };
    let mut answers = column![].spacing(crate::form::TIGHT);
    if crash.plugin.is_some() {
        let name = if crash.name.is_empty() {
            "it".to_owned()
        } else {
            crash.name.clone()
        };
        answers = answers.push(answer(
            format!("Turn {name} off"),
            ActionKind::Primary,
            CrashAnswer::TurnOff,
        ));
    }
    answers = answers
        .push(answer(
            "Turn all plugins off".to_owned(),
            if crash.plugin.is_some() {
                ActionKind::Plain
            } else {
                ActionKind::Primary
            },
            CrashAnswer::AllOff,
        ))
        .push(answer(
            "Keep them".to_owned(),
            ActionKind::Ghost,
            CrashAnswer::Keep,
        ));
    body.push(answers.into());
    Some(crate::theme_art::framed_dialog(
        ctx,
        body,
        WIDTH.min(ctx.look.window.width - 48.0),
        Message::PluginCrashLater,
    ))
}

/// The question closed without an answer. With no plugin named and none held
/// off, nothing waits for one: it counts as "Keep them". Otherwise the
/// question stays down for this run, the plugins stay off, and the next
/// start asks again.
pub fn later(app: &mut App) -> iced::Task<Message> {
    if let Some(crash) = &app.client.state().plugin_crash
        && crash.plugin.is_none()
        && crash.paused.is_empty()
    {
        return act(app, CrashAnswer::Keep);
    }
    app.crash_later = true;
    app.dirty = true;
    iced::Task::none()
}

/// The person answered: the core turns plugins off or back on, and the
/// question goes.
pub fn act(app: &mut App, answer: CrashAnswer) -> iced::Task<Message> {
    app.client
        .dispatch(yapfast_core::application::Action::Plugin(
            yapfast_core::application::plugins::Action::Crash(answer),
        ));
    app.dirty = true;
    app.sync()
}
