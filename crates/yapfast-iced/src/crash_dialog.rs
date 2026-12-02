use std::path::Path;

const TITLE: &str = "Yapfast crashed";
const ISSUE: &str = "https://github.com/yapfast/yapfast/issues/new?template=bug_report.yml";

/// The crash reporter starts without the main application or GPU renderer.
pub fn show_crash_dialog(report: Option<&Path>) {
    let details = report.map_or_else(
        || "The crash report could not be saved.".to_owned(),
        |path| format!(
            "Crash report saved to:\n{}\n\nReview the report for private data before sharing it.",
            path.display()
        ),
    );
    show(details);
}

#[cfg(any(windows, target_os = "macos"))]
fn show(details: String) {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

    let answer = MessageDialog::new()
        .set_level(MessageLevel::Error)
        .set_title(TITLE)
        .set_description(format!("{details}\n\nOpen GitHub to create a bug report?"))
        .set_buttons(MessageButtons::YesNo)
        .show();
    if answer == MessageDialogResult::Yes {
        crate::browser::open(ISSUE);
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn show(details: String) {
    use iced::{
        Element, Task,
        widget::{button, column, row, scrollable, text},
    };

    #[derive(Debug, Clone)]
    enum Action {
        OpenIssue,
        Close,
    }

    struct CrashReport(String);

    fn view(report: &CrashReport) -> Element<'_, Action> {
        column![
            text(TITLE).size(24),
            scrollable(text(report.0.as_str())).height(iced::Fill),
            row![
                button("Open GitHub").on_press(Action::OpenIssue),
                button("Close").on_press(Action::Close),
            ]
            .spacing(8),
        ]
        .padding(20)
        .spacing(16)
        .into()
    }

    let update = |_: &mut CrashReport, action| {
        if matches!(action, Action::OpenIssue) {
            crate::browser::open(ISSUE);
        }
        iced::exit()
    };
    crate::renderer::choose(false);
    if let Err(error) = iced::application(
        move || (CrashReport(details.clone()), Task::none()),
        update,
        view,
    )
    .title(TITLE)
    .window_size((520.0, 270.0))
    .centered()
    .run()
    {
        eprintln!("Could not show the Yapfast crash dialog: {error}");
    }
}
