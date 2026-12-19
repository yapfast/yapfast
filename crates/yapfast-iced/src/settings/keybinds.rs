//! Keybinds: compact custom rows with an action, inline recorder, delete
//! and enable controls, and the built-in shortcuts in grouped cards, which
//! Settings' search finds by name or keys.
//! What records a keybind's keys, push to talk's on
//! Voice's page among them. What a keybind is, how it's kept and how its
//! keys are recorded is the core's (`yapfast_core::keybinds`); the root
//! watches them (`crate::keybinds`).

use iced::{
    Alignment, Border, Element, Length, Padding,
    keyboard::{self, Key as Pressed, Location, key},
    widget::{button, column, container, row, text},
};
use yapfast_core::keybinds::{Action, Binding, Key, PluginAction, Recorder, Shortcut};

use super::{Drop, Event as SettingsEvent, Found, Page, Settings};
use crate::{
    app::Message,
    controls::{Kind, action},
    ctx::{Cx, Pref as Shown, Request},
    form,
    pictures::Icon,
    theme::Theme,
};
use yapfast_core::i18n::tr;

/// Which keybind records: push to talk's (Voice's), or a row's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Talk,
    Row(usize),
}

/// A keybind being recorded, and the keys pressed so far.
pub struct Recording {
    target: Target,
    recorder: Recorder,
}

/// What reaches a recording.
#[derive(Clone, Debug)]
pub enum Heard {
    /// A key went down or up; `escape` if it's Escape.
    Key {
        key: Key,
        pressed: bool,
        escape: bool,
    },
    /// The window lost the focus, so the keys' release won't come.
    Unfocused,
}

#[derive(Clone, Debug)]
pub enum Event {
    Enabled(usize, bool),
    Add,
    Remove(usize),
    /// A row's action chosen, by its place in [`Action::OFFERED`] and then in
    /// the plugins' actions ([`plugin_actions`]).
    Action(usize, usize),
}

/// The keybind actions the enabled plugins offer, each with the words the
/// Keybinds page shows for it: "<plugin>: <action>".
pub(super) fn plugin_actions(
    state: &yapfast_core::application::AppState,
) -> Vec<(PluginAction, String)> {
    #[cfg(feature = "plugins")]
    {
        state
            .plugins
            .as_ref()
            .map(|plugins| {
                plugins
                    .keybind_actions()
                    .into_iter()
                    .map(|offered| {
                        (
                            PluginAction {
                                plugin: offered.plugin.to_string(),
                                action: offered.action,
                            },
                            format!("{}: {}", offered.name, offered.label),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    #[cfg(not(feature = "plugins"))]
    {
        let _ = state;
        Vec::new()
    }
}

fn keybind_message(event: Event) -> Message {
    crate::app::settings(SettingsEvent::Keybind(event))
}

impl Settings {
    /// While `target` records, the keys pressed so far.
    pub(super) fn recorded(&self, target: Target) -> Option<String> {
        self.record
            .as_ref()
            .filter(|recording| recording.target == target)
            .map(|recording| recording.recorder.shown())
    }

    /// Whether a keybind is being recorded, while keybinds rest.
    pub fn recording(&self) -> bool {
        self.record.is_some()
    }

    pub(super) fn record(&mut self, target: Target, on: bool) {
        self.record = on.then(|| Recording {
            target,
            recorder: Recorder::default(),
        });
    }

    /// A key while recording: each key pressed joins the keybind, which is
    /// recorded once they're all up again; Escape, pressed first, stops
    /// without changing it; the focus going records what was pressed.
    pub(super) fn heard(&mut self, heard: Heard, cx: &mut Cx<'_>) {
        let Some(recording) = &mut self.record else {
            return;
        };
        let done = match heard {
            Heard::Key {
                escape: true,
                pressed: true,
                ..
            } if recording.recorder.is_empty() => None,
            Heard::Key { key, pressed, .. } => match recording.recorder.key(key, pressed) {
                Some(done) => Some(done),
                None => return,
            },
            Heard::Unfocused => recording.recorder.finish(),
        };
        let target = recording.target;
        self.record = None;
        let Some(keys) = done else {
            return;
        };
        match target {
            Target::Talk => {
                tracing::info!(keys = keys.name(), "push-to-talk keybind recorded");
                cx.keep("push_to_talk_key", &keys);
                cx.layout.voice.push_to_talk_key = Some(keys);
            }
            Target::Row(row) => {
                // A plugin's action never takes keys Yapfast already uses:
                // another keybind's, or push to talk's.
                let plugin_row = cx
                    .layout
                    .keybinds
                    .get(row)
                    .is_some_and(|binding| binding.action == Action::Plugin);
                if plugin_row {
                    let others = cx
                        .layout
                        .keybinds
                        .iter()
                        .enumerate()
                        .filter(|(other, _)| *other != row)
                        .filter_map(|(_, binding)| binding.keys.as_ref())
                        .chain(cx.layout.voice.push_to_talk_key.as_ref());
                    if yapfast_core::keybinds::taken(&keys, others) {
                        tracing::info!(keys = keys.name(), "a plugin keybind's keys are taken");
                        self.keybind_taken = Some(row);
                        cx.request(Request::Changed(Shown::Keybinds));
                        return;
                    }
                }
                self.keybind_taken = None;
                let Some(binding) = cx.layout.keybinds.get_mut(row) else {
                    return;
                };
                tracing::info!(keys = keys.name(), action = ?binding.action, "keybind recorded");
                binding.keys = Some(keys);
                cx.keep("keybinds", &cx.layout.keybinds);
            }
        }
        cx.request(Request::Changed(Shown::Keybinds));
    }

    pub(super) fn keybind_event(&mut self, event: Event, cx: &mut Cx<'_>) {
        let offered_plugins = plugin_actions(cx.state());
        let keybinds = &mut cx.layout.keybinds;
        match event {
            Event::Enabled(row, enabled) => {
                let Some(binding) = keybinds.get_mut(row) else {
                    return;
                };
                binding.enabled = enabled;
                self.record = None;
            }
            Event::Add => {
                let id = keybinds.iter().map(|binding| binding.id).max().unwrap_or(0) + 1;
                keybinds.push(Binding {
                    id,
                    action: Action::Unassigned,
                    enabled: true,
                    keys: None,
                    plugin: None,
                });
                self.keybind_taken = None;
            }
            Event::Remove(row) => {
                if row >= keybinds.len() {
                    return;
                }
                keybinds.remove(row);
                self.record = None;
                self.open = None;
            }
            Event::Action(row, index) => {
                self.open = None;
                let Some(binding) = keybinds.get_mut(row) else {
                    return;
                };
                let (action, plugin) = match Action::OFFERED.get(index) {
                    Some(&action) => (action, None),
                    None => match offered_plugins.get(index - Action::OFFERED.len()) {
                        Some((plugin, _)) => (Action::Plugin, Some(plugin.clone())),
                        None => return,
                    },
                };
                if binding.action == action && binding.plugin == plugin {
                    return;
                }
                binding.action = action;
                binding.plugin = plugin;
                if self.keybind_taken == Some(row) {
                    self.keybind_taken = None;
                }
            }
        }
        cx.keep("keybinds", &cx.layout.keybinds);
        cx.request(Request::Changed(Shown::Keybinds));
    }
}

impl<'a> Page<'a> {
    pub(super) fn keybinds_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let plugins = !plugin_actions(self.cx.state).is_empty();
        // Discord's page: the custom keybinds with Add a Keybind at their
        // title's end, then the default ones, the list's own shortcut
        // first, each group a card.
        let note = self.cx.keybinds.page_note().unwrap_or_else(|| {
            if plugins {
                "Keybinds mute, deafen, talk or run a plugin's action from any app. Add one, choose what it does, and record its keys.".to_owned()
            } else {
                tr("Keybinds mute, deafen or talk from any app. Add one, choose what it does, and record its keys.").to_owned()
            }
        });
        let add = action(
            theme,
            tr("Add a Keybind"),
            Kind::Plain,
            Some(keybind_message(Event::Add)),
        )
        .small();
        let mut custom = form::section(tr("Custom keybinds"))
            .action(Some(add))
            .push(form::padded(form::note(theme, note)));
        if self.cx.layout.keybinds.is_empty() {
            custom = custom.push(form::padded(form::note(
                theme,
                tr("You haven't added any custom keybinds yet."),
            )));
        }
        for (row, binding) in self.cx.layout.keybinds.iter().enumerate() {
            custom = custom.push(form::padded(self.keybind_row(row, binding)));
        }
        // A shortcut's row: its name and its keys, found when a search
        // led to it.
        let shortcut = |group: Option<usize>, index: usize, label: &'a str, keys: &'a str| {
            let found = self.s.found == Some(Found::Shortcut(group, index));
            let row = form::setting(label).end(chords(theme, keys)).found(found);
            if found { row.id(super::FOUND) } else { row }.view(look)
        };
        let defaults = &*crate::shortcuts::DEFAULTS;
        let help = &defaults.help;
        let mut parts: Vec<Element<'a, Message>> = custom.view(look).into_iter().collect();
        parts.extend(
            form::section(tr("Default keybinds"))
                .push(shortcut(None, 0, help.0.as_str(), help.1.as_str()))
                .view(look),
        );
        for (at, group) in defaults.groups.iter().enumerate() {
            let mut card = form::section(group.heading.as_str());
            if let Some(description) = group.description.as_deref() {
                card = card.push(form::padded(form::note(theme, description)));
            }
            for (index, (label, keys)) in group.shortcuts.iter().enumerate() {
                card = card.push(shortcut(Some(at), index, label.as_str(), keys.as_str()));
            }
            parts.extend(card.view(look));
        }
        form::sections(parts)
    }

    /// Compact action and recorder fields, delete and enable controls.
    fn keybind_row(self, row: usize, binding: &'a Binding) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let settings = self.s;
        let offered_plugins = plugin_actions(self.cx.state);
        let names: Vec<String> = Action::OFFERED
            .iter()
            .map(|action| action.label().to_owned())
            .chain(offered_plugins.iter().map(|(_, label)| label.clone()))
            .collect();
        let chosen = match (&binding.action, &binding.plugin) {
            (Action::Plugin, Some(plugin)) => offered_plugins
                .iter()
                .position(|(offered, _)| offered == plugin)
                .map(|index| Action::OFFERED.len() + index),
            (action, _) => Action::OFFERED.iter().position(|offered| offered == action),
        };
        let actions = form::dropdown(
            names,
            chosen,
            settings.open == Some(Drop::Keybind(row)),
            crate::app::settings(SettingsEvent::Drop(Drop::Keybind(row))),
            move |index| keybind_message(Event::Action(row, index)),
        )
        .height(38.0)
        .width(Length::FillPortion(1))
        .view(self.cx.look);
        let target = Target::Row(row);
        let recorded = settings.recorded(target);
        let recording = recorded.is_some();
        let keys = binding
            .keys
            .as_ref()
            .map(Shortcut::name)
            .unwrap_or_default();
        let shown = match recorded {
            Some(keys) if keys.is_empty() => tr("Press a key...").to_owned(),
            Some(keys) => keys,
            None if keys.is_empty() => tr("No Keybind Set").to_owned(),
            None => keys,
        };
        let (ground, edge, ink) = (
            theme.field,
            if recording {
                theme.accent
            } else {
                crate::theme::mix(theme.field, theme.muted, 0.35)
            },
            if binding.keys.is_none() && !recording {
                theme.muted
            } else {
                theme.text
            },
        );
        let (rest, hover, button_ink) = if recording {
            (theme.danger, theme.danger_hover, theme.on_danger)
        } else {
            (theme.button_default, theme.button_default_hover, theme.text)
        };
        let record = button(
            container(
                text(if recording { tr("Stop") } else { tr("Record") })
                    .size(13)
                    .font(crate::fonts::MEDIUM),
            )
            .height(Length::Fill)
            .align_y(Alignment::Center),
        )
        .height(28)
        .padding([0, 12])
        .on_press(crate::app::settings(SettingsEvent::Record(
            target, !recording,
        )))
        .style(move |_, status| button::Style {
            background: Some(
                if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    hover
                } else {
                    rest
                }
                .into(),
            ),
            text_color: button_ink,
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });
        let keys = container(
            row![
                container(
                    text(shown)
                        .size(14)
                        .color(ink)
                        .wrapping(text::Wrapping::None)
                )
                .width(Length::Fill)
                .clip(true),
                record,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding(Padding {
            top: 4.0,
            right: 4.0,
            bottom: 4.0,
            left: 12.0,
        })
        .height(38)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(1))
        .style(move |_| container::Style {
            background: Some(ground.into()),
            border: Border {
                color: edge,
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        });
        let remove = self
            .cx
            .look
            .icon_button(
                Icon::Trash,
                tr("Remove Keybind"),
                keybind_message(Event::Remove(row)),
            )
            .size(32.0, 16);
        let toggle = form::toggle(
            theme,
            binding.enabled,
            Some(keybind_message(Event::Enabled(row, !binding.enabled))),
        );
        // Discord's row: the action, its keys, delete and the switch, with
        // what the action does under them.
        let mut body = column![
            row![actions, keys, remove, toggle]
                .spacing(8)
                .align_y(Alignment::Center),
            form::note(theme, binding.action.description()),
        ]
        .spacing(12);
        if binding.action == Action::Plugin && chosen.is_none() {
            body = body.push(form::note(
                theme,
                "The plugin this keybind ran is off or gone, so it does nothing.",
            ));
        }
        if settings.keybind_taken == Some(row) {
            body = body.push(form::note(
                theme,
                "Yapfast already uses those keys, so a plugin can't have them. Record others.",
            ));
        }
        if let Some(given) = self.cx.keybinds.given_note(&binding.shortcut_id()) {
            body = body.push(form::note(theme, given));
        }
        body.into()
    }
}

/// One of the default shortcuts a search found: its name, its keys, its
/// group's heading and where it is on the page.
pub(super) struct FoundShortcut {
    pub label: &'static str,
    pub keys: &'static str,
    pub group: Option<&'static str>,
    pub found: Found,
}

/// The default shortcuts a search for `query` finds, by their names and
/// their keys ("ctrl k"), in the page's order.
pub(super) fn shortcuts_found(query: &str) -> Vec<FoundShortcut> {
    let defaults: &'static crate::shortcuts::Keymap = &crate::shortcuts::DEFAULTS;
    let own = std::iter::once((None, 0, None, &defaults.help));
    let grouped = defaults.groups.iter().enumerate().flat_map(|(at, group)| {
        group
            .shortcuts
            .iter()
            .enumerate()
            .map(move |(index, shortcut)| (Some(at), index, Some(group.heading.as_str()), shortcut))
    });
    own.chain(grouped)
        .filter(|(_, _, _, (label, keys))| super::catalog::matches(query, &[label, keys]))
        .map(|(at, index, group, (label, keys))| FoundShortcut {
            label,
            keys,
            group,
            found: Found::Shortcut(at, index),
        })
        .collect()
}

/// A shortcut's keys as keycaps, an alternative chord on a line of its
/// own.
pub(super) fn chords<'a>(theme: &Theme, keys: &str) -> Element<'a, Message> {
    let mut chords = column![keycaps(theme, keys.split(" / ").next().unwrap_or(keys))]
        .spacing(5)
        .align_x(Alignment::End);
    if let Some((first, second)) = keys.split_once(" / ") {
        // "Ctrl + Alt + Up / Down" shows the modifiers on both lines.
        let alternative = first.rsplit_once(" + ").map_or_else(
            || second.to_owned(),
            |(prefix, _)| format!("{prefix} + {second}"),
        );
        chords = chords.push(keycaps(theme, &alternative));
    }
    chords.into()
}

fn keycaps<'a>(theme: &Theme, chord: &str) -> Element<'a, Message> {
    let (ground, line, ink) = (theme.panel, theme.line, theme.secondary);
    row(chord.split(" + ").map(|key| {
        let label = match key {
            "Up" => "↑".to_owned(),
            "Down" => "↓".to_owned(),
            "Left" => "←".to_owned(),
            "Right" => "→".to_owned(),
            _ => key.to_uppercase(),
        };
        container(text(label).size(11).font(crate::fonts::SEMIBOLD).color(ink))
            .padding([3, 6])
            .style(move |_| container::Style {
                background: Some(ground.into()),
                border: Border {
                    color: line,
                    width: 1.0,
                    radius: 3.0.into(),
                },
                ..Default::default()
            })
            .into()
    }))
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

/// A keybind's recorder's button: Record keybind, Edit keybind, or Stop
/// recording while it records.
pub(super) fn record_button<'a>(
    theme: &Theme,
    target: Target,
    recording: bool,
    empty: bool,
) -> Element<'a, Message> {
    action(
        theme,
        if recording {
            tr("Stop recording")
        } else if empty {
            tr("Record keybind")
        } else {
            tr("Edit keybind")
        },
        if recording { Kind::Danger } else { Kind::Plain },
        Some(crate::app::settings(SettingsEvent::Record(
            target, !recording,
        ))),
    )
    .into()
}

/// A key as a keybind keeps it, from a key pressed or let go: its scan
/// code (evdev's on Linux, set 1's on Windows, as winit gives it), its
/// name as Settings shows it, and on Linux its keysym, which the desktop
/// portal takes; none for a key with no scan code.
pub fn recorded(key: &Pressed, physical: key::Physical, location: Location) -> Option<Key> {
    Some(Key {
        scancode: crate::keybinds::scancode(physical)?,
        name: key_name(key, physical, location),
        trigger: trigger(key, location),
    })
}

/// What a keyboard event says to a recording, if anything.
fn heard(
    key: &Pressed,
    physical: key::Physical,
    location: Location,
    pressed: bool,
) -> Option<Message> {
    let escape = *key == Pressed::Named(key::Named::Escape);
    let key = recorded(key, physical, location)?;
    Some(crate::app::settings(SettingsEvent::Heard(Heard::Key {
        key,
        pressed,
        escape,
    })))
}

/// While a keybind is recorded, every key goes to it, whatever has the
/// keys, including supported side buttons, and the focus going.
pub fn record_keys() -> iced::Subscription<Message> {
    iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            physical_key,
            location,
            repeat: false,
            ..
        }) => heard(&key, physical_key, location, true),
        iced::Event::Keyboard(keyboard::Event::KeyReleased {
            key,
            physical_key,
            location,
            ..
        }) => heard(&key, physical_key, location, false),
        #[cfg(any(windows, target_os = "macos"))]
        iced::Event::Mouse(
            iced::mouse::Event::ButtonPressed(button) | iced::mouse::Event::ButtonReleased(button),
        ) => mouse(
            button,
            matches!(
                event,
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_))
            ),
        ),
        iced::Event::Window(iced::window::Event::Unfocused) => {
            Some(crate::app::settings(SettingsEvent::Heard(Heard::Unfocused)))
        }
        _ => None,
    })
}

/// Mouse 4 (Back) or 5 (Forward), which keybinds may hold too.
#[cfg(any(windows, target_os = "macos"))]
fn mouse(button: iced::mouse::Button, pressed: bool) -> Option<Message> {
    let (scancode, name) = match button {
        iced::mouse::Button::Back => (yapfast_core::keybinds::MOUSE_4, "Mouse 4"),
        iced::mouse::Button::Forward => (yapfast_core::keybinds::MOUSE_5, "Mouse 5"),
        _ => return None,
    };
    let key = Key {
        scancode,
        name: name.to_owned(),
        trigger: None,
    };
    Some(crate::app::settings(SettingsEvent::Heard(Heard::Key {
        key,
        pressed,
        escape: false,
    })))
}

/// A key's name as Settings shows it, as the root crate's push to talk
/// names it: "V", "Right Ctrl", "Numpad 1".
fn key_name(key: &Pressed, physical: key::Physical, location: Location) -> String {
    let side = match location {
        Location::Left => "Left ",
        Location::Right => "Right ",
        Location::Numpad => "Numpad ",
        Location::Standard => "",
    };
    match key {
        Pressed::Character(text) => format!("{side}{}", text.to_uppercase()),
        Pressed::Named(named) => {
            let named = match named {
                key::Named::Control => "Ctrl".to_owned(),
                key::Named::Super | key::Named::Meta => "Super".to_owned(),
                key::Named::ArrowUp => "Up".to_owned(),
                key::Named::ArrowDown => "Down".to_owned(),
                key::Named::ArrowLeft => "Left".to_owned(),
                key::Named::ArrowRight => "Right".to_owned(),
                key::Named::Space => "Space".to_owned(),
                named => format!("{named:?}"),
            };
            format!("{side}{named}")
        }
        Pressed::Unidentified => match physical {
            key::Physical::Code(code) => format!("{code:?}"),
            key::Physical::Unidentified(_) => tr("Unknown key").to_owned(),
        },
    }
}

/// The key's keysym name, as the XDG shortcuts specification writes a
/// trigger; on Linux, where only the portal needs it.
fn trigger(key: &Pressed, location: Location) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let right = location == Location::Right;
    let side =
        |left: &str, right_name: &str| Some(if right { right_name } else { left }.to_owned());
    match key {
        Pressed::Character(text) => {
            let mut chars = text.chars();
            let (Some(char), None) = (chars.next(), chars.next()) else {
                return None;
            };
            let name = xkeysym::Keysym::from_char(char).name()?;
            Some(name.strip_prefix("XK_").unwrap_or(name).to_owned())
        }
        Pressed::Named(named) => match named {
            key::Named::Control => side("Control_L", "Control_R"),
            key::Named::Shift => side("Shift_L", "Shift_R"),
            key::Named::Alt => side("Alt_L", "Alt_R"),
            key::Named::Super | key::Named::Meta => side("Super_L", "Super_R"),
            key::Named::AltGraph => Some("ISO_Level3_Shift".to_owned()),
            key::Named::CapsLock => Some("Caps_Lock".to_owned()),
            key::Named::ScrollLock => Some("Scroll_Lock".to_owned()),
            key::Named::NumLock => Some("Num_Lock".to_owned()),
            key::Named::PageUp => Some("Prior".to_owned()),
            key::Named::PageDown => Some("Next".to_owned()),
            key::Named::Space => Some("space".to_owned()),
            key::Named::Enter => Some("Return".to_owned()),
            key::Named::Backspace => Some("BackSpace".to_owned()),
            key::Named::ArrowUp => Some("Up".to_owned()),
            key::Named::ArrowDown => Some("Down".to_owned()),
            key::Named::ArrowLeft => Some("Left".to_owned()),
            key::Named::ArrowRight => Some("Right".to_owned()),
            key::Named::Tab
            | key::Named::Insert
            | key::Named::Delete
            | key::Named::Home
            | key::Named::End
            | key::Named::Pause => Some(format!("{named:?}")),
            key::Named::ContextMenu => Some("Menu".to_owned()),
            named => {
                let name = format!("{named:?}");
                (name.starts_with('F') && name[1..].parse::<u8>().is_ok()).then_some(name)
            }
        },
        Pressed::Unidentified => None,
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn page_down_keeps_its_keysym_in_german() {
    use yapfast_core::i18n::{Language, pin_language};

    pin_language(Some(Language::from_code("de").unwrap()));
    assert_eq!(
        trigger(&Pressed::Named(key::Named::PageDown), Location::Standard).as_deref(),
        Some("Next")
    );
    pin_language(None);
}
