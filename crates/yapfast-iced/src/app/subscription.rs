//! What the window listens to besides its widgets: keys nothing took,
//! fonts the shaper wants, the window's size, timers, the test display.

use std::time::Duration;

use iced::{
    Subscription,
    futures::{Stream, StreamExt, stream},
    keyboard::{self, key},
};

use crate::{control_file, fonts};

use super::{App, Message};

impl App {
    /// Keys nothing in the window took, fonts the shaper wants, and the
    /// test display's commands.
    pub fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Delete),
                repeat: true,
                ..
            } => None,
            // Ctrl+Shift+T (⌘+Shift+T on macOS) held turns a theme off once.
            keyboard::Event::KeyPressed {
                key,
                modifiers,
                physical_key,
                repeat: true,
                ..
            } if turns_theme_off(&key, physical_key, modifiers) => None,
            keyboard::Event::KeyPressed {
                key,
                modifiers,
                physical_key,
                text,
                ..
            } => {
                let typed =
                    yapfast_iced_kit::field::Typed::from_key_text(&key, modifiers, text.as_deref());
                Some(Message::Pressed(key, modifiers, physical_key, typed))
            }
            keyboard::Event::ModifiersChanged(modifiers) => Some(Message::Modifiers(modifiers)),
            _ => None,
        });
        // The composer can consume Delete as a text edit. Still track the
        // key for a click in either timeline.
        let delete_key = iced::event::listen_with(|event, _, _| match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Delete),
                repeat: false,
                ..
            }) => Some(Message::DeleteKey(true)),
            iced::Event::Keyboard(keyboard::Event::KeyReleased {
                key: keyboard::Key::Named(key::Named::Delete),
                ..
            }) => Some(Message::DeleteKey(false)),
            _ => None,
        });
        let fonts = Subscription::run(fonts::wakes).map(|()| Message::FontsLoaded);
        let drops = iced::event::listen_with(|event, _, _| match event {
            iced::Event::Window(event) => crate::uploads::drops(&event),
            _ => None,
        });
        // Ctrl (⌘ on macOS) with + or - zooms wherever the keys are.
        let zooms = iced::event::listen_with(|event, _, _| match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                ..
            }) => zoom_press(key, physical_key, modifiers),
            _ => None,
        });
        let mut subscriptions = vec![fonts, system_theme(), drops, Self::shell_subscription()];
        // While the overlay has the keyboard, no key is the window's.
        let overlaid = crate::overlay::has_keys(self);
        if overlaid {
            subscriptions.push(crate::overlay::keys());
        } else {
            subscriptions.extend([keys, delete_key]);
        }
        if !self.recording_keybind() && !overlaid {
            subscriptions.extend([zooms, crate::window_bar::history_keys()]);
        }
        // `--theme-dev`: its folder looked at twice a second, as Slint's,
        // off the window's thread; a message comes only when it changed.
        if let Some(folder) = self.themes.dev_folder() {
            subscriptions.push(
                Subscription::run_with(folder.to_path_buf(), |folder| {
                    crate::themes::dev_saves(folder.clone())
                })
                .map(|()| Message::ThemeDevTick),
            );
        }
        if self.themes.trial().is_some() {
            subscriptions
                .push(iced::time::every(Duration::from_millis(250)).map(Message::ThemeTrialTick));
        }
        let ctx = self.ctx();
        if self
            .win
            .settings
            .get()
            .is_some_and(|settings| settings.section() == crate::settings::Section::Advanced)
        {
            subscriptions.push(
                iced::time::every(Duration::from_secs(2))
                    .map(|_| super::settings(crate::settings::Event::LogTick)),
            );
        }
        // A theme's status line or top bar with the time looks at the clock
        // every ten seconds, as Slint's does.
        if self.themes.chrome(&self.theme.id).is_some_and(shows_time) {
            subscriptions
                .push(iced::time::every(Duration::from_secs(10)).map(|_| Message::Nothing));
        }
        // Asked at the animation's own time, so a `repeat: once` accent
        // stops ticking once it has played.
        let accent_elapsed = self.accent_started.elapsed().as_secs_f32() * 1000.0;
        if let Some((_, Some(every))) = crate::theme_effects::accent_animation(
            &self.themes,
            &self.theme.id,
            accent_elapsed,
            ctx.pace,
            ctx.plays,
        ) {
            subscriptions.push(iced::time::every(every).map(Message::ThemeAccentTick));
        }
        // A look at the releases every six hours while the check is on.
        if self.layout.prefs.check_for_updates {
            subscriptions.push(
                iced::time::every(crate::updates::EVERY)
                    .map(|_| Message::Updates(crate::updates::Event::Due)),
            );
        }
        if crate::updates::updates_installing(self) {
            subscriptions.push(iced::time::every(Duration::from_millis(200)).map(|_| {
                Message::Shell(crate::shell::Event::Heard(crate::desktop::Heard::Updates))
            }));
        }
        // Ctrl+Shift+T (⌘+Shift+T on macOS) turns a theme off wherever the
        // keys are: a field (the composer has the keys from the start)
        // takes the press, and `keyboard::listen` hears only presses nothing
        // took.
        subscriptions.push(iced::event::listen_with(|event, status, _| match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                repeat: false,
                ..
            }) if status == iced::event::Status::Captured
                && turns_theme_off(&key, physical_key, modifiers) =>
            {
                Some(Message::Pressed(
                    keyboard::Key::Character("t".into()),
                    modifiers,
                    physical_key,
                    None,
                ))
            }
            _ => None,
        }));
        if !self.recording_keybind() && !overlaid {
            subscriptions.push(iced::event::listen_with(
                |event, status, window| match event {
                    iced::Event::Keyboard(keyboard::Event::KeyPressed {
                        key,
                        physical_key,
                        modifiers,
                        repeat: false,
                        ..
                    }) => crate::shortcuts::heard(&key, physical_key, modifiers, status, window),
                    _ => None,
                },
            ));
        }
        // Ctrl+K (⌘K on macOS) opens the quick switcher wherever the keys are, and Ctrl+F
        // or Ctrl+Shift+F goes to the conversation's search, as Discord's
        // binds are: Ctrl+F fills in a server channel's `in:` first.
        if crate::signin::workspace(self) && !self.recording_keybind() && !overlaid {
            subscriptions.push(iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key,
                    physical_key,
                    modifiers,
                    repeat: false,
                    ..
                }) => switcher_or_search(&key, physical_key, modifiers),
                _ => None,
            }));
        }
        // A dialog's field keeps Escape to itself, only letting go of the
        // keys: while a dialog with one is open, Escape closes the dialog.
        if self.field_keeps_escape() && !overlaid {
            subscriptions.push(iced::event::listen_with(|event, status, _| match event {
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key: key @ keyboard::Key::Named(key::Named::Escape),
                    modifiers,
                    ..
                }) if status == iced::event::Status::Captured => Some(Message::Key(key, modifiers)),
                _ => None,
            }));
        }
        // With the window closed to the tray, nothing shows.
        let shown = self.shell.window.is_some();
        // Settings: the push-to-talk key while it's recorded.
        if self.recording_keybind() {
            subscriptions.push(crate::settings::keybinds::record_keys());
        }
        // The connection's details, copied out each second while they or
        // the signal's tooltip show; the call's clock moves by itself.
        if shown && self.call.since.is_some() && crate::call::details::link_shown(self) {
            subscriptions.push(
                iced::time::every(Duration::from_secs(1))
                    .map(|_| Message::Call(crate::call::Event::Second)),
            );
        }
        // A stream not watched has its preview asked for again.
        if (shown || self.overlay.open) && crate::call::previews::waits(self) {
            subscriptions.push(
                iced::time::every(Duration::from_secs(30))
                    .map(|_| Message::Call(crate::call::Event::Previews)),
            );
        }
        // The recording bar's clock goes on while a plugin records.
        #[cfg(feature = "plugins")]
        if self.client.state().plugin_recording.is_some() {
            subscriptions.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Nothing));
        }
        // The site question's clock, and the devtools' view of a plugin, each
        // second while they show.
        #[cfg(feature = "plugins")]
        if self.client.state().plugin_consent.is_some() {
            subscriptions.push(
                iced::time::every(Duration::from_secs(1))
                    .map(|_| Message::Dialog(crate::dialogs::Event::ConsentTick)),
            );
        }
        #[cfg(feature = "plugins")]
        // The warning about a plugin and Discord's limits closes on its own.
        if self.client.state().plugin_rate_warning.is_some() {
            subscriptions.push(
                iced::time::every(Duration::from_secs(1))
                    .map(|_| Message::PluginRate(crate::plugin_slots::RateAct::Tick)),
            );
        }
        // Streamer mode looks for capture programs while it's to come on
        // with one.
        if self.layout.streamer_mode.while_capturing {
            subscriptions.push(
                iced::time::every(crate::privacy::SCAN_EVERY)
                    .map(|_| Message::Privacy(crate::privacy::Event::Scan)),
            );
        }
        subscriptions.extend(crate::privacy_notice::subscriptions(self));
        // A plugin's toast goes on its own after a while, and comes and goes
        // in the theme's motion.
        #[cfg(feature = "plugins")]
        subscriptions.extend(crate::plugin_toasts::subscriptions(self));
        // Every key, for the plugins that listen (`key_down`, `key_up`).
        #[cfg(feature = "plugins")]
        if !overlaid {
            subscriptions.extend(crate::plugin_keys::subscription(self));
        }
        // The Installed tab and a plugin's page show what each plugin costs
        // now, which moves every second.
        #[cfg(feature = "plugins")]
        if self.win.settings.get().is_some_and(|settings| {
            settings.section == Some(crate::settings::Section::Plugins)
                && (settings.plugins.open.is_some()
                    || settings.plugins.tab == crate::settings::PluginTab::Installed)
        }) {
            subscriptions.push(iced::time::every(Duration::from_secs(1)).map(|_| {
                crate::app::settings(crate::settings::Event::Plugin(
                    crate::settings::PluginEvent::Tick,
                ))
            }));
        }
        subscriptions.extend(crate::arrange::arrange_subscription(self));
        if !overlaid {
            subscriptions.extend(crate::keybinds::window_keys(self));
        }
        subscriptions.extend(crate::rail::drag_subscription(self));
        subscriptions.extend(crate::row_drag::subscription(self));
        subscriptions.extend(crate::pane_fold::subscription(self));
        subscriptions.extend(crate::members::pane_subscription(self));
        #[cfg(feature = "plugins")]
        subscriptions.extend(crate::plugin_tabs::drag_subscription(self));
        subscriptions.extend(crate::uploads::follow_subscription(self));
        if shown {
            subscriptions.extend(crate::typing::subscription(self));
        }
        subscriptions.push(crate::away::away_subscription(self));
        subscriptions.extend(crate::peek::subscription(self));
        subscriptions.extend(crate::menus::subscription(self));
        subscriptions.extend(crate::profile::editor::styles_subscription(self));
        subscriptions.push(crate::keybinds::window_talk_keys());
        if self.client.state().voice.active() {
            subscriptions.push(Subscription::run(talk_keys).map(Message::TalkKey));
        }
        if self.call.grab.is_some() || self.call.resize.is_some() {
            subscriptions.push(iced::event::listen_with(|event, _, _| match event {
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                    Some(Message::Call(crate::call::Event::DragTo(position)))
                }
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                    iced::mouse::Button::Left,
                )) => Some(Message::Call(crate::call::Event::Drop)),
                _ => None,
            }));
        }
        if let Some(path) = control_file::path() {
            subscriptions.push(
                Subscription::run_with(path, |path| control_file::commands(path.clone()))
                    .map(Message::Control),
            );
        }
        Subscription::batch(subscriptions)
    }
}

/// Ctrl (⌘ on macOS) with + or - zooms wherever the keys are, Alt not held.
fn zoom_press(
    key: keyboard::Key,
    physical: key::Physical,
    modifiers: keyboard::Modifiers,
) -> Option<Message> {
    (modifiers.command() && !modifiers.alt())
        .then_some(Message::Shell(crate::shell::Event::Zoom(key, physical)))
}

/// Ctrl+K (⌘K on macOS) opens the quick switcher wherever the keys are, and Ctrl+F or
/// Ctrl+Shift+F goes to the conversation's search, as Discord's binds are
/// (⌘ in place of Ctrl on macOS): Ctrl+F fills in a server channel's `in:`
/// first.
fn switcher_or_search(
    key: &keyboard::Key,
    physical: key::Physical,
    modifiers: keyboard::Modifiers,
) -> Option<Message> {
    if !(modifiers.command() && !modifiers.alt()) {
        return None;
    }
    if is_letter(key, physical, "k", key::Code::KeyK) && !modifiers.shift() {
        Some(Message::Switcher(crate::switcher::Event::Toggle))
    } else if is_letter(key, physical, "f", key::Code::KeyF) {
        Some(Message::Search(crate::search::Event::Focus {
            channel: !modifiers.shift(),
        }))
    } else {
        None
    }
}

/// Whether the keys are Ctrl+Shift+T (⌘+Shift+T on macOS), which turns a
/// theme package off.
fn turns_theme_off(
    key: &keyboard::Key,
    physical: key::Physical,
    modifiers: keyboard::Modifiers,
) -> bool {
    modifiers.command()
        && modifiers.shift()
        && !modifiers.alt()
        && is_letter(key, physical, "t", key::Code::KeyT)
}

/// The key of a shortcut's letter, `letter` in lower case: that letter in
/// the keyboard's layout, or in a layout without Latin letters (Cyrillic,
/// Greek, Thai), the key in its place, `code`.
fn is_letter(key: &keyboard::Key, physical: key::Physical, letter: &str, code: key::Code) -> bool {
    match key {
        keyboard::Key::Character(text)
            if text.chars().all(|letter| letter.is_ascii_alphabetic()) =>
        {
            text.eq_ignore_ascii_case(letter)
        }
        _ => physical == key::Physical::Code(code),
    }
}

/// Whether a theme's chrome shows the time anywhere: its status line or its
/// top bar.
fn shows_time(chrome: &yapfast_core::themes::chrome::Chrome) -> bool {
    chrome
        .status_line
        .as_ref()
        .is_some_and(|line| line.text.contains("{time}"))
        || chrome.topbar.as_ref().is_some_and(|bar| bar.shows_time())
}

/// Each press and release of the push-to-talk and push-to-mute keys.
fn talk_keys() -> impl Stream<Item = yapfast_core::push_to_talk::Key> {
    use tokio::sync::broadcast::error::RecvError;
    stream::unfold(yapfast_core::push_to_talk::keys(), |mut keys| async move {
        loop {
            match keys.recv().await {
                Ok(key) => return Some((key, keys)),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return None,
            }
        }
    })
}

/// The desktop's light or dark, as it is and as it changes: winit's, except
/// on Linux, where winit doesn't say and the desktop portal does.
fn system_theme() -> Subscription<Message> {
    if cfg!(target_os = "linux") {
        Subscription::run(desktop_color_schemes).map(Message::SystemTheme)
    } else {
        iced::system::theme_changes().map(Message::SystemTheme)
    }
}

fn desktop_color_schemes() -> impl Stream<Item = iced::theme::Mode> {
    crate::desktop::desktop()
        .color_schemes()
        .unwrap_or_else(|| stream::empty().boxed())
        .map(|mode| match mode {
            yapfast_core::themes::Mode::Light => iced::theme::Mode::Light,
            yapfast_core::themes::Mode::Dark => iced::theme::Mode::Dark,
        })
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{Key, Modifiers, key};
    use yapfast_core::themes::chrome::{Chrome, TopBar};

    use super::is_letter;

    #[test]
    fn a_shortcuts_letter_is_the_key_in_its_place_where_the_layout_has_no_latin_letters() {
        let is_k = |key: &Key, physical| is_letter(key, physical, "k", key::Code::KeyK);
        let k = key::Physical::Code(key::Code::KeyK);
        let r = key::Physical::Code(key::Code::KeyR);
        assert!(is_k(&Key::Character("k".into()), k));
        assert!(is_k(&Key::Character("K".into()), k), "with Shift");
        // Dvorak's K is where QWERTY's V is.
        assert!(is_k(
            &Key::Character("k".into()),
            key::Physical::Code(key::Code::KeyV)
        ));
        assert!(!is_k(&Key::Character("t".into()), k), "Dvorak's T, on K");
        assert!(is_k(&Key::Character("л".into()), k), "a Russian layout");
        assert!(
            !is_k(&Key::Character("к".into()), r),
            "its own K isn't K's key"
        );
        let f = key::Physical::Code(key::Code::KeyF);
        assert!(is_letter(
            &Key::Character("а".into()),
            f,
            "f",
            key::Code::KeyF
        ));
        assert!(!is_letter(
            &Key::Character("k".into()),
            k,
            "f",
            key::Code::KeyF
        ));
    }

    #[test]
    fn a_top_bar_with_the_time_keeps_the_clock_going() {
        let mut chrome = Chrome::default();
        assert!(!super::shows_time(&chrome));
        chrome.topbar = Some(TopBar {
            right: "{time}".into(),
            ..TopBar::default()
        });
        assert!(super::shows_time(&chrome));
    }

    #[test]
    fn the_zoom_keys_follow_the_command_key() {
        let (mut app, _folder) = crate::tests::preview();
        let physical = key::Physical::Code(key::Code::Equal);
        for (key, expected) in [("=", 1.05), ("+", 1.1)] {
            let message =
                super::zoom_press(Key::Character(key.into()), physical, Modifiers::COMMAND)
                    .unwrap_or_else(|| panic!("{key} zooms with Command"));
            let _ = app.update(message);
            assert!(
                (app.shell.zoom - expected).abs() < 0.001,
                "{key} zooms to {expected}, not {}",
                app.shell.zoom
            );
        }
        assert!(
            super::zoom_press(
                Key::Character("=".into()),
                physical,
                Modifiers::COMMAND | Modifiers::ALT
            )
            .is_none(),
            "Alt is not part of zooming"
        );
        #[cfg(target_os = "macos")]
        assert!(
            super::zoom_press(Key::Character("=".into()), physical, Modifiers::LOGO).is_some(),
            "Cmd zooms on macOS"
        );
    }

    #[test]
    fn switcher_search_and_theme_turnoff_follow_the_command_key() {
        let k = Key::Character("k".into());
        let f = Key::Character("f".into());
        let t = Key::Character("t".into());
        let on_k = key::Physical::Code(key::Code::KeyK);
        let on_f = key::Physical::Code(key::Code::KeyF);
        let on_t = key::Physical::Code(key::Code::KeyT);
        let command = Modifiers::COMMAND;
        let shifted = command | Modifiers::SHIFT;
        assert!(matches!(
            super::switcher_or_search(&k, on_k, command),
            Some(crate::app::Message::Switcher(
                crate::switcher::Event::Toggle
            ))
        ));
        assert!(matches!(
            super::switcher_or_search(&f, on_f, command),
            Some(crate::app::Message::Search(crate::search::Event::Focus {
                channel: true
            }))
        ));
        assert!(matches!(
            super::switcher_or_search(&f, on_f, shifted),
            Some(crate::app::Message::Search(crate::search::Event::Focus {
                channel: false
            }))
        ));
        assert!(super::switcher_or_search(&k, on_k, shifted).is_none());
        assert!(
            super::switcher_or_search(&k, on_k, command | Modifiers::ALT).is_none(),
            "Alt is not part of the switcher's keys"
        );
        assert!(super::turns_theme_off(&t, on_t, shifted));
        assert!(!super::turns_theme_off(&t, on_t, command));
        #[cfg(target_os = "macos")]
        assert!(
            super::turns_theme_off(&t, on_t, Modifiers::LOGO | Modifiers::SHIFT),
            "Cmd+Shift+T ends a theme on macOS"
        );
    }
}
