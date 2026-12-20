//! Updates: the desktop's `Updates` looks at the releases and installs one
//! (`desktop.rs`); this asks for a look when the check is turned on, on
//! Check now, once at start with the check on and every six hours after,
//! shows what it found, and tells of a newer release once in a
//! notification that opens About. Automatic updates wait for startup or an idle window.
//! It runs with Settings closed; About only shows it
//! (`settings/updates.rs`).

use std::time::Duration;

use iced::Task;

use crate::{
    app::{App, Message},
    desktop::{self, ABOUT, UpdateChannel, UpdateChoices, UpdateStatus, UpdatesShown},
    layout::Layout,
    settings::Section,
};
use yapfast_core::i18n::{self, tr};

/// How long between looks while Yapfast runs. GitHub allows an address 60
/// requests an hour without an account.
pub const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Debug)]
pub enum Event {
    /// Six hours went by.
    Due,
    CheckNow,
    Install,
    Cancel,
    Skip,
    /// The offered release's page, in the browser.
    View,
}

/// What the person chose of updates: nightlies or not, and the release
/// skipped.
pub fn choices(layout: &Layout) -> UpdateChoices {
    let default = desktop::desktop()
        .updates()
        .map_or(UpdateChannel::Stable, |u| u.default_channel());
    policy(layout, default)
}

pub fn saved_update_choices(root: &std::path::Path, default: UpdateChannel) -> UpdateChoices {
    policy(&Layout::read(root), default)
}

fn policy(layout: &Layout, default: UpdateChannel) -> UpdateChoices {
    let prefs = &layout.prefs;
    UpdateChoices {
        channel: prefs.update_channel.unwrap_or(
            if prefs.update_nightlies && default != UpdateChannel::Source {
                UpdateChannel::Nightly
            } else {
                default
            },
        ),
        automatic: prefs.check_for_updates
            && prefs.auto_install
            && prefs.update_channel.is_some_and(|channel| {
                (channel == UpdateChannel::Source) == (default == UpdateChannel::Source)
            }),
        idle: prefs.update_when_idle,
        skipped: prefs.skipped_update.clone(),
    }
}

/// What About shows of the updates, where the desktop offers them.
pub fn shown(layout: &Layout) -> Option<UpdatesShown> {
    Some(desktop::desktop().updates()?.shown(&choices(layout)))
}

pub fn update_choices(app: &App) -> UpdateChoices {
    choices(&app.layout)
}

/// Looks at the releases; `announce` tells of a newer one in a
/// notification, as a look nobody asked for does.
pub fn look_for_updates(app: &mut App, announce: bool) {
    let Some(updates) = desktop::desktop().updates() else {
        return;
    };
    app.announce_updates |= announce;
    updates.look(update_choices(app));
}

/// The look or the update went further: a release to tell of, or an
/// update ready to finish.
pub fn updates_heard(app: &mut App) -> Task<Message> {
    let Some(updates) = desktop::desktop().updates() else {
        return Task::none();
    };
    if updates.ready() {
        tracing::info!("the update is ready; ending to finish it");
        crate::exit_for(crate::Exit::Update);
        return app.quit();
    }
    let choices = update_choices(app);
    if updates.start_automatically() && choices.automatic {
        updates.install(&choices, true);
        app.announce_updates = false;
    }
    if updates.staged() && choices.automatic && choices.idle {
        let state = app.client.state();
        let voice = &state.voice;
        if can_restart(
            voice.room.is_some(),
            voice.sharing.is_some(),
            !voice.watching.is_empty(),
            !state.draft().is_empty() || !app.composer.draft.text().is_empty(),
            crate::away::quiet(),
        ) {
            return app.restart();
        }
    }
    if app.announce_updates && updates.shown(&choices).status != UpdateStatus::Checking {
        app.announce_updates = false;
        announce_update(app, updates.offered(&choices));
    }
    Task::none()
}

/// Tells of the newest release in a notification, once for each release,
/// unless notifications are off or the person skipped it.
fn announce_update(app: &mut App, offered: Option<desktop::Offered>) {
    let Some(offered) = offered.filter(|offered| !offered.skipped) else {
        return;
    };
    let prefs = &mut app.layout.prefs;
    if prefs.announced_update.as_deref() == Some(offered.tag.as_str()) {
        return;
    }
    prefs.announced_update = Some(offered.tag.clone());
    crate::layout::store(app.client.root(), "announced_update", &offered.tag);
    if !app.layout.prefs.notifications.unwrap_or(true) {
        return;
    }
    if let Some(notifier) = &app.shell.notifier {
        notifier.show(
            yapfast_core::chat::Alert {
                room: ABOUT.into(),
                title: i18n::fill(tr("Yapfast {} is available"), &[&offered.tag]),
                body: tr("Click to see what's new.").into(),
                picture: None,
                call: false,
                mention: false,
                quiet: false,
                volume: None,
                plugin: None,
            },
            true,
        );
    }
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let Some(updates) = desktop::desktop().updates() else {
        return Task::none();
    };
    let choices = update_choices(app);
    match event {
        Event::Due => {
            if app.layout.prefs.check_for_updates {
                look_for_updates(app, true);
            }
        }
        Event::CheckNow => look_for_updates(app, false),
        Event::Install => updates.install(&choices, false),
        Event::Cancel => updates.cancel(),
        Event::Skip => {
            updates.discard();
            if let Some(offered) = updates.offered(&choices).filter(|offered| !offered.skipped) {
                crate::layout::store(app.client.root(), "skipped_update", &offered.tag);
                app.layout.prefs.skipped_update = Some(offered.tag);
            }
        }
        Event::View => {
            if let Some(offered) = updates.offered(&choices) {
                crate::browser::open(&offered.page);
            }
        }
    }
    Task::none()
}

/// An update downloads: About shows how far, a few times a second.
pub fn updates_installing(app: &App) -> bool {
    app.win.settings.is_open()
        && desktop::desktop()
            .updates()
            .is_some_and(|updates| updates.installing())
}

fn can_restart(call: bool, sharing: bool, watching: bool, draft: bool, quiet: bool) -> bool {
    quiet && !(call || sharing || watching || draft)
}

pub fn waiting_for_idle(app: &App) -> bool {
    let prefs = &app.layout.prefs;
    prefs.check_for_updates
        && prefs.auto_install
        && prefs.update_when_idle
        && desktop::desktop().updates().is_some_and(|u| u.staged())
}

#[test]
fn installation_needs_checks_and_explicit_consent_for_the_build_kind() {
    use UpdateChannel::{Nightly, Source, Stable};
    let mut layout = Layout::default();
    for channel in [Stable, Nightly, Source] {
        let defaults = policy(&layout, channel);
        assert_eq!(defaults.channel, channel);
        assert!(!defaults.automatic && !defaults.idle);
    }
    layout.prefs.update_nightlies = true;
    assert_eq!(policy(&layout, Stable).channel, Nightly);
    layout.prefs.auto_install = true;
    layout.prefs.update_channel = Some(Source);
    assert!(!policy(&layout, Source).automatic);
    layout.prefs.check_for_updates = true;
    assert!(policy(&layout, Source).automatic);
    assert!(!policy(&layout, Stable).automatic);
    layout.prefs.update_channel = Some(Stable);
    assert!(!policy(&layout, Source).automatic);
    assert!(policy(&layout, Stable).automatic);
}

#[test]
fn only_an_idle_window_without_a_call_stream_or_draft_can_restart() {
    for flags in 0u8..32 {
        assert_eq!(
            can_restart(
                flags & 1 != 0,
                flags & 2 != 0,
                flags & 4 != 0,
                flags & 8 != 0,
                flags & 16 != 0
            ),
            flags == 16
        );
    }
}

/// Settings on About, as the release's notification opens it.
pub fn open_about(app: &mut App) -> Task<Message> {
    app.open_settings(Section::About)
}
