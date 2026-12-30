//! Keybinds: push to talk's key (Voice's) and the Keybinds page's, watched
//! by the root crate's watcher where the desktop lets it watch keys in
//! every app, else in this window only (`window_talk_keys`). They run with
//! Settings closed; Settings records them and shows where they work. What
//! a keybind is, and how it's kept, is the core's
//! (`yapfast_core::keybinds`).

use std::sync::Mutex;

use iced::{
    Task,
    keyboard::{self, key},
};
use yapfast_core::keybinds::{Action, Status, TALK_SHORTCUT, Watched};

use crate::{
    app::{App, Message},
    ctx::{Pref, Request},
    layout::{InputMode, Layout},
};

/// The keybinds' watcher, what it watches and what it said of where they
/// work, and how many watches there have been, so a word from an old one
/// is let go.
#[derive(Default)]
pub struct Keybinds {
    pub watcher: Option<Box<dyn std::any::Any>>,
    pub watched: Vec<Watched>,
    pub status: Option<Status>,
    pub count: u64,
    /// The enabled plugins (their `interface_key`) when the keys their
    /// manifests suggest were last looked at ([`plugin_defaults`]).
    #[cfg(feature = "plugins")]
    pub plugins_seen: Option<u64>,
    /// The plugin actions whose keys work only in this window
    /// (`keybinds[].scope: "window"`), each with whether only while a room
    /// shows in split view: the desktop's watcher never has them, and the
    /// window hears their keys only while one of them may run.
    #[cfg(feature = "plugins")]
    pub window: Vec<(yapfast_core::keybinds::PluginAction, bool)>,
    /// They rest while one is recorded.
    pub paused: bool,
}

impl Keybinds {
    /// What Voice says under push to talk's key, while it's watched.
    pub fn talk_note(&self) -> String {
        self.status
            .as_ref()
            .filter(|_| {
                self.watched
                    .iter()
                    .any(|watched| watched.id == TALK_SHORTCUT)
            })
            .map(Status::talk_note)
            .unwrap_or_default()
    }

    /// What the Keybinds page says above the keybinds.
    pub fn page_note(&self) -> Option<String> {
        self.status.as_ref().map(Status::page_note)
    }

    /// What the desktop did with keybind `id`, while it's watched and the
    /// desktop runs them.
    pub fn given_note(&self, id: &str) -> Option<String> {
        self.status
            .as_ref()
            .filter(|_| self.watched.iter().any(|watched| watched.id == id))
            .and_then(|status| status.given_note(id))
    }
}

/// The keybinds to watch: push to talk's key and push to talk keybinds only
/// in push to talk, the overlay's only while it's on, and none unassigned or
/// without keys.
pub fn watched(layout: &Layout) -> Vec<Watched> {
    let talking = layout.voice.input_mode == InputMode::PushToTalk;
    let talk = layout
        .voice
        .push_to_talk_key
        .iter()
        .filter(|_| talking)
        .map(|keys| Watched {
            id: TALK_SHORTCUT.to_owned(),
            action: Action::PushToTalk,
            keys: keys.clone(),
        });
    let others = layout
        .keybinds
        .iter()
        .filter(|binding| binding.enabled)
        .filter_map(|binding| {
            let keys = binding.keys.clone()?;
            match binding.action {
                Action::Unassigned | Action::PluginBinding(_) => None,
                Action::Plugin => binding.plugin.as_ref().map(|_| Watched {
                    id: binding.shortcut_id(),
                    action: Action::PluginBinding(binding.id),
                    keys,
                }),
                Action::PushToTalk if !talking => None,
                Action::ToggleOverlay if !layout.overlay.on => None,
                action => Some(Watched {
                    id: binding.shortcut_id(),
                    action,
                    keys,
                }),
            }
        });
    talk.chain(others).collect()
}

/// What the watcher tells, from its own threads.
#[derive(Clone, Debug)]
pub enum Told {
    /// Where the keybinds work, and what the desktop gave each.
    Status(Status),
    /// A toggling keybind was pressed.
    Toggled(Action),
}

/// Whether a key, by where it is on the keyboard, ends a push to talk
/// keybind watched, so it doesn't also type.
pub fn is_talk_key(app: &App, physical: key::Physical) -> bool {
    let Some(code) = known_scancode(physical) else {
        return false;
    };
    app.keybinds.watched.iter().any(|watched| {
        watched.action == Action::PushToTalk
            && watched
                .keys
                .keys()
                .last()
                .is_some_and(|key| key.scancode == code)
    })
}

/// Watches the keybinds as they are now, if they changed: the old
/// watcher goes first, ending its portal session. What it tells comes
/// as a message (`Message::Keybinds`).
pub fn watch_keybinds(app: &mut App) -> Task<Message> {
    #[cfg_attr(
        not(feature = "plugins"),
        allow(unused_mut, reason = "only plugins have window keybinds")
    )]
    let mut wanted = watched(&app.layout);
    // A plugin's window keybinds are the window's to hear, never the
    // desktop's: their keys type everywhere else.
    #[cfg(feature = "plugins")]
    wanted.retain(|watched| match watched.action {
        Action::PluginBinding(id) => window_binding(app, id).is_none(),
        _ => true,
    });
    if wanted == app.keybinds.watched {
        return Task::none();
    }
    app.keybinds.watcher = None;
    app.keybinds.status = None;
    app.keybinds.count += 1;
    app.keybinds.watched.clone_from(&wanted);
    let (sender, told) = tokio::sync::mpsc::unbounded_channel();
    let toggles = sender.clone();
    let toggled: crate::Toggled = std::sync::Arc::new(move |action| {
        toggles.send(Told::Toggled(action)).ok();
    });
    let tell = Box::new(move |status| {
        sender.send(Told::Status(status)).ok();
    });
    app.keybinds.watcher =
        crate::desktop::desktop().watch_keybinds(wanted, app.client.runtime(), toggled, tell);
    if app.keybinds.watcher.is_none() {
        return Task::none();
    }
    // Ends as the watcher, which holds the senders, goes.
    let count = app.keybinds.count;
    Task::run(
        iced::futures::stream::unfold(told, |mut receiver| async move {
            let told = receiver.recv().await?;
            Some((told, receiver))
        }),
        move |told| Message::Keybinds(count, told),
    )
}

/// The watcher told something, by the watch's count: an old watch's
/// word is let go.
pub fn keybinds_told(app: &mut App, count: u64, told: Told) -> Task<Message> {
    if count != app.keybinds.count {
        return Task::none();
    }
    match told {
        Told::Status(status) => {
            app.keybinds.status = Some(status);
            Task::none()
        }
        Told::Toggled(action) => toggled(app, action),
    }
}

/// A toggling keybind went down.
fn toggled(app: &mut App, action: Action) -> Task<Message> {
    tracing::debug!(?action, "keybind toggled");
    match action {
        // As the account card's buttons: in a call they toggle; out of
        // one they say how the next starts.
        Action::ToggleMute => crate::account::update(app, crate::account::Event::Mute),
        Action::ToggleDeafen => crate::account::update(app, crate::account::Event::Deafen),
        Action::ToggleVoiceMode => {
            let voice = &mut app.layout.voice;
            voice.input_mode = match voice.input_mode {
                InputMode::PushToTalk => InputMode::VoiceActivity,
                InputMode::VoiceActivity => InputMode::PushToTalk,
            };
            yapfast_core::push_to_talk::set_on(voice.input_mode == InputMode::PushToTalk);
            crate::layout::store(app.client.root(), "input_mode", voice.input_mode);
            app.requests.push(Request::Changed(Pref::Keybinds));
            Task::none()
        }
        Action::ToggleOverlay => crate::overlay::update(app, crate::overlay::Event::Toggle),
        Action::ToggleStreamerMode => {
            crate::privacy::toggle(app);
            Task::none()
        }
        // A plugin's action: the plugin hears its name, never the keys. A
        // binding whose plugin went away does nothing.
        Action::PluginBinding(id) => {
            #[cfg(feature = "plugins")]
            if let Some(plugin) = app
                .layout
                .keybinds
                .iter()
                .find(|binding| binding.id == id)
                .and_then(|binding| binding.plugin.clone())
            {
                return Task::done(Message::Plugin(yapfast_core::plugins::Input::Keybind {
                    plugin: plugin.plugin,
                    action: plugin.action,
                }));
            }
            #[cfg(not(feature = "plugins"))]
            let _ = id;
            Task::none()
        }
        Action::Unassigned | Action::PushToTalk | Action::PushToMute | Action::Plugin => {
            Task::none()
        }
    }
}

/// The scan code winit gives the key: iced's codes are winit's by name.
pub(crate) fn scancode(physical: key::Physical) -> Option<u32> {
    use winit::platform::scancode::PhysicalKeyExtScancode;
    let key::Physical::Code(code) = physical else {
        return None;
    };
    let wanted = format!("{code:?}");
    let codes = if cfg!(windows) {
        (0..0x100).chain(0xE000..0xE100).collect::<Vec<u32>>()
    } else {
        (0..0x300).collect()
    };
    codes.into_iter().find(|&scancode| {
        matches!(
            winit::keyboard::PhysicalKey::from_scancode(scancode),
            winit::keyboard::PhysicalKey::Code(found) if format!("{found:?}") == wanted
        )
    })
}

/// The window's own keys for keybinds: each key's scan code and each side
/// button going down or up, and the focus going, to the root crate, which
/// runs keybinds by them only while nothing else hears the key. No message:
/// the filter calls the root crate and returns nothing.
pub fn window_talk_keys() -> iced::Subscription<Message> {
    iced::event::listen_with(|event, _, _| {
        let desktop = crate::desktop::desktop();
        let talk = |scancode, pressed| desktop.window_key(scancode, pressed);
        match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                physical_key,
                repeat: false,
                ..
            }) => {
                if let Some(code) = known_scancode(physical_key) {
                    talk(Some(code), true);
                }
            }
            iced::Event::Keyboard(keyboard::Event::KeyReleased { physical_key, .. }) => {
                if let Some(code) = known_scancode(physical_key) {
                    talk(Some(code), false);
                }
            }
            // Mouse 4 and 5, which keybinds hold on Windows and macOS.
            #[cfg(any(windows, target_os = "macos"))]
            iced::Event::Mouse(
                event @ (iced::mouse::Event::ButtonPressed(button)
                | iced::mouse::Event::ButtonReleased(button)),
            ) => {
                let code = match button {
                    iced::mouse::Button::Back => yapfast_core::keybinds::MOUSE_4,
                    iced::mouse::Button::Forward => yapfast_core::keybinds::MOUSE_5,
                    _ => return None,
                };
                let pressed = matches!(event, iced::mouse::Event::ButtonPressed(_));
                talk(Some(code), pressed);
            }
            iced::Event::Window(iced::window::Event::Unfocused) => talk(None, false),
            _ => {}
        }
        None
    })
}

/// [`scancode`], the last key's kept, as it searches winit's table.
pub(crate) fn known_scancode(physical: key::Physical) -> Option<u32> {
    static LAST: Mutex<Option<(key::Physical, Option<u32>)>> = Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((known, code)) = *last
        && known == physical
    {
        return code;
    }
    let code = scancode(physical);
    *last = Some((physical, code));
    code
}

/// The keys a plugin's manifest suggests for one of its keybind actions
/// (`keybinds[].default`, as `yapfast_plugin_api::keys::parse` names them),
/// as Settings would record them: each key's scan code, its name as the
/// Keybinds page shows it, and on Linux its keysym. A modifier is its left
/// side, which holds it as either does. `None` for a key with no scan code
/// here.
#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only a plugin's keybind action suggests its keys")
)]
pub fn suggested(names: &[&str]) -> Option<yapfast_core::keybinds::Shortcut> {
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::platform::scancode::PhysicalKeyExtScancode;
    let key = |name: &str| -> Option<yapfast_core::keybinds::Key> {
        let letter = |code, upper: &str| (code, upper.to_owned(), upper.to_lowercase());
        let (code, shown, keysym): (KeyCode, String, String) = match name {
            "Ctrl" => (KeyCode::ControlLeft, "Left Ctrl".into(), "Control_L".into()),
            "Shift" => (KeyCode::ShiftLeft, "Left Shift".into(), "Shift_L".into()),
            "Alt" => (KeyCode::AltLeft, "Left Alt".into(), "Alt_L".into()),
            "Super" => (KeyCode::SuperLeft, "Left Super".into(), "Super_L".into()),
            "Up" => (KeyCode::ArrowUp, "Up".into(), "Up".into()),
            "Down" => (KeyCode::ArrowDown, "Down".into(), "Down".into()),
            "Left" => (KeyCode::ArrowLeft, "Left".into(), "Left".into()),
            "Right" => (KeyCode::ArrowRight, "Right".into(), "Right".into()),
            "Enter" => (KeyCode::Enter, "Enter".into(), "Return".into()),
            "Escape" => (KeyCode::Escape, "Escape".into(), "Escape".into()),
            "Space" => (KeyCode::Space, "Space".into(), "space".into()),
            "Tab" => (KeyCode::Tab, "Tab".into(), "Tab".into()),
            "Backspace" => (KeyCode::Backspace, "Backspace".into(), "BackSpace".into()),
            "Delete" => (KeyCode::Delete, "Delete".into(), "Delete".into()),
            "Insert" => (KeyCode::Insert, "Insert".into(), "Insert".into()),
            "Home" => (KeyCode::Home, "Home".into(), "Home".into()),
            "End" => (KeyCode::End, "End".into(), "End".into()),
            "PageUp" => (KeyCode::PageUp, "PageUp".into(), "Prior".into()),
            "PageDown" => (KeyCode::PageDown, "PageDown".into(), "Next".into()),
            "Minus" => (KeyCode::Minus, "-".into(), "minus".into()),
            "Equal" => (KeyCode::Equal, "=".into(), "equal".into()),
            "Comma" => (KeyCode::Comma, ",".into(), "comma".into()),
            "Period" => (KeyCode::Period, ".".into(), "period".into()),
            "Slash" => (KeyCode::Slash, "/".into(), "slash".into()),
            "Backslash" => (KeyCode::Backslash, "\\".into(), "backslash".into()),
            "Semicolon" => (KeyCode::Semicolon, ";".into(), "semicolon".into()),
            "Quote" => (KeyCode::Quote, "'".into(), "apostrophe".into()),
            "Backquote" => (KeyCode::Backquote, "`".into(), "grave".into()),
            "BracketLeft" => (KeyCode::BracketLeft, "[".into(), "bracketleft".into()),
            "BracketRight" => (KeyCode::BracketRight, "]".into(), "bracketright".into()),
            other => {
                const LETTERS: [KeyCode; 26] = [
                    KeyCode::KeyA,
                    KeyCode::KeyB,
                    KeyCode::KeyC,
                    KeyCode::KeyD,
                    KeyCode::KeyE,
                    KeyCode::KeyF,
                    KeyCode::KeyG,
                    KeyCode::KeyH,
                    KeyCode::KeyI,
                    KeyCode::KeyJ,
                    KeyCode::KeyK,
                    KeyCode::KeyL,
                    KeyCode::KeyM,
                    KeyCode::KeyN,
                    KeyCode::KeyO,
                    KeyCode::KeyP,
                    KeyCode::KeyQ,
                    KeyCode::KeyR,
                    KeyCode::KeyS,
                    KeyCode::KeyT,
                    KeyCode::KeyU,
                    KeyCode::KeyV,
                    KeyCode::KeyW,
                    KeyCode::KeyX,
                    KeyCode::KeyY,
                    KeyCode::KeyZ,
                ];
                const DIGITS: [KeyCode; 10] = [
                    KeyCode::Digit0,
                    KeyCode::Digit1,
                    KeyCode::Digit2,
                    KeyCode::Digit3,
                    KeyCode::Digit4,
                    KeyCode::Digit5,
                    KeyCode::Digit6,
                    KeyCode::Digit7,
                    KeyCode::Digit8,
                    KeyCode::Digit9,
                ];
                const FUNCTIONS: [KeyCode; 24] = [
                    KeyCode::F1,
                    KeyCode::F2,
                    KeyCode::F3,
                    KeyCode::F4,
                    KeyCode::F5,
                    KeyCode::F6,
                    KeyCode::F7,
                    KeyCode::F8,
                    KeyCode::F9,
                    KeyCode::F10,
                    KeyCode::F11,
                    KeyCode::F12,
                    KeyCode::F13,
                    KeyCode::F14,
                    KeyCode::F15,
                    KeyCode::F16,
                    KeyCode::F17,
                    KeyCode::F18,
                    KeyCode::F19,
                    KeyCode::F20,
                    KeyCode::F21,
                    KeyCode::F22,
                    KeyCode::F23,
                    KeyCode::F24,
                ];
                let mut chars = other.chars();
                match (chars.next(), chars.next()) {
                    (Some(char @ 'A'..='Z'), None) => {
                        letter(LETTERS[usize::from(char as u8 - b'A')], other)
                    }
                    (Some(char @ '0'..='9'), None) => {
                        letter(DIGITS[usize::from(char as u8 - b'0')], other)
                    }
                    _ => {
                        let number: usize = other.strip_prefix('F')?.parse().ok()?;
                        let code = *FUNCTIONS.get(number.checked_sub(1)?)?;
                        (code, other.to_owned(), other.to_owned())
                    }
                }
            }
        };
        Some(yapfast_core::keybinds::Key {
            scancode: PhysicalKey::Code(code).to_scancode()?,
            name: shown,
            trigger: cfg!(target_os = "linux").then_some(keysym),
        })
    };
    let keys: Option<Vec<_>> = names.iter().map(|name| key(name)).collect();
    yapfast_core::keybinds::Shortcut::new(keys?)
}

/// Binds the keys the enabled plugins' manifests suggest for their keybind
/// actions (`keybinds[].default`), once for each action: a keybind of the
/// Keybinds page's own, which the person changes, turns off or removes as
/// any other, and which isn't made again once it was. Keys another keybind
/// or push to talk has are left for the person to choose; the action is
/// counted as offered all the same. Looked at again only when the enabled
/// plugins change.
#[cfg(feature = "plugins")]
pub fn plugin_defaults(app: &mut App) -> Task<Message> {
    use yapfast_core::keybinds::{Binding, PluginAction};
    let Some(plugins) = app.client.state().plugins.as_ref() else {
        return Task::none();
    };
    let key = plugins.interface_key();
    if app.keybinds.plugins_seen == Some(key) {
        return Task::none();
    }
    app.keybinds.plugins_seen = Some(key);
    let offered = plugins.keybind_actions();
    let window: Vec<(PluginAction, bool)> = offered
        .iter()
        .filter(|action| action.window)
        .map(|action| {
            (
                PluginAction {
                    plugin: action.plugin.to_string(),
                    action: action.action.clone(),
                },
                action.when_split,
            )
        })
        .collect();
    // Which keybinds the desktop watches changed: watch again.
    let rewatch = window != app.keybinds.window;
    app.keybinds.window = window;
    let mut changed = false;
    for action in offered
        .into_iter()
        .filter(|action| !action.default.is_empty())
    {
        let named = PluginAction {
            plugin: action.plugin.to_string(),
            action: action.action,
        };
        if app.layout.plugin_keybind_defaults.contains(&named) {
            continue;
        }
        app.layout.plugin_keybind_defaults.push(named.clone());
        changed = true;
        let Some(keys) = suggested(&action.default) else {
            continue;
        };
        let layout = &app.layout;
        let others = layout
            .keybinds
            .iter()
            .filter_map(|binding| binding.keys.as_ref())
            .chain(layout.voice.push_to_talk_key.as_ref());
        let bound = layout
            .keybinds
            .iter()
            .any(|binding| binding.plugin.as_ref() == Some(&named));
        if bound || yapfast_core::keybinds::taken(&keys, others) {
            tracing::info!(
                plugin = %named.plugin,
                action = %named.action,
                "a plugin's suggested keys are taken or it is bound already"
            );
            continue;
        }
        let id = layout
            .keybinds
            .iter()
            .map(|binding| binding.id)
            .max()
            .unwrap_or(0)
            + 1;
        app.layout.keybinds.push(Binding {
            id,
            action: Action::Plugin,
            enabled: true,
            keys: Some(keys),
            plugin: Some(named),
        });
    }
    if !changed {
        return if rewatch {
            watch_keybinds(app)
        } else {
            Task::none()
        };
    }
    let root = app.client.root();
    crate::layout::store(root, "keybinds", &app.layout.keybinds);
    crate::layout::store(
        root,
        "plugin_keybind_defaults",
        &app.layout.plugin_keybind_defaults,
    );
    watch_keybinds(app)
}

/// The plugin action a keybind runs when it is one of a plugin's window
/// keybinds, and whether it waits for a room in split view.
#[cfg(feature = "plugins")]
fn window_binding(app: &App, id: u32) -> Option<(yapfast_core::keybinds::PluginAction, bool)> {
    let binding = app
        .layout
        .keybinds
        .iter()
        .find(|binding| binding.id == id)?;
    let plugin = binding.plugin.as_ref()?;
    app.keybinds
        .window
        .iter()
        .find(|(action, _)| action == plugin)
        .cloned()
}

/// The window keybinds that may run now: enabled, with keys, and their
/// `when` holding. Each with the binding's keys.
#[cfg(feature = "plugins")]
pub(crate) fn window_live(
    app: &App,
) -> Vec<(
    yapfast_core::keybinds::PluginAction,
    &yapfast_core::keybinds::Shortcut,
)> {
    if app.keybinds.window.is_empty() || app.keybinds.paused {
        return Vec::new();
    }
    let split = crate::thread::splits(app);
    app.layout
        .keybinds
        .iter()
        .filter(|binding| binding.enabled && binding.action == Action::Plugin)
        .filter_map(|binding| {
            let plugin = binding.plugin.as_ref()?;
            let keys = binding.keys.as_ref()?;
            let (_, needs_split) = app
                .keybinds
                .window
                .iter()
                .find(|(action, _)| action == plugin)?;
            (!needs_split || split).then(|| (plugin.clone(), keys))
        })
        .collect()
}

/// While a plugin's window keybind may run, the window's key presses, to
/// match against it ([`window_key`]); nothing is listened for otherwise.
#[cfg(feature = "plugins")]
pub fn window_keys(app: &App) -> Option<iced::Subscription<Message>> {
    if window_live(app).is_empty() {
        return None;
    }
    Some(iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            physical_key,
            modifiers,
            repeat: false,
            ..
        }) => Some(Message::WindowKey(physical_key, modifiers)),
        _ => None,
    }))
}

#[cfg(not(feature = "plugins"))]
pub fn window_keys(_: &App) -> Option<iced::Subscription<Message>> {
    None
}

/// A key went down in the window while a plugin's window keybind may run:
/// the binding whose last key it is, with exactly its modifiers held, runs,
/// and its plugin hears the action's name, never the keys.
pub fn window_key(app: &App, physical: key::Physical, held: keyboard::Modifiers) -> Task<Message> {
    #[cfg(feature = "plugins")]
    {
        let Some(code) = known_scancode(physical) else {
            return Task::none();
        };
        let found = window_live(app)
            .into_iter()
            .find(|(_, keys)| shortcut_pressed(keys, code, held))
            .map(|(plugin, _)| plugin);
        if let Some(plugin) = found {
            return Task::done(Message::Plugin(yapfast_core::plugins::Input::Keybind {
                plugin: plugin.plugin,
                action: plugin.action,
            }));
        }
        Task::none()
    }
    #[cfg(not(feature = "plugins"))]
    {
        let _ = (app, physical, held);
        Task::none()
    }
}

/// Whether `keys` is the key `code` going down with exactly the modifiers
/// `held`: its last key is that one, and the others are the modifiers held,
/// either side of each.
#[cfg_attr(
    not(feature = "plugins"),
    allow(dead_code, reason = "only a plugin's window keybind is matched here")
)]
pub(crate) fn shortcut_pressed(
    keys: &yapfast_core::keybinds::Shortcut,
    code: u32,
    held: keyboard::Modifiers,
) -> bool {
    use winit::keyboard::{KeyCode, PhysicalKey};
    use winit::platform::scancode::PhysicalKeyExtScancode;
    let Some((last, with)) = keys.keys().split_last() else {
        return false;
    };
    if last.scancode != code {
        return false;
    }
    let (mut ctrl, mut shift, mut alt, mut logo) = (false, false, false, false);
    for key in with {
        match PhysicalKey::from_scancode(key.scancode) {
            PhysicalKey::Code(KeyCode::ControlLeft | KeyCode::ControlRight) => ctrl = true,
            PhysicalKey::Code(KeyCode::ShiftLeft | KeyCode::ShiftRight) => shift = true,
            PhysicalKey::Code(KeyCode::AltLeft | KeyCode::AltRight) => alt = true,
            PhysicalKey::Code(KeyCode::SuperLeft | KeyCode::SuperRight) => logo = true,
            _ => return false,
        }
    }
    (ctrl, shift, alt, logo) == (held.control(), held.shift(), held.alt(), held.logo())
}
