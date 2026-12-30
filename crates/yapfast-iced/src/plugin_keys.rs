//! Every key pressed and let go in the window, for the plugins that listen
//! (`key_down` and `key_up`, with `keys.read`), as a web page's `keydown`
//! and `keyup` listeners on `document` hear them: whatever has the focus
//! inside the window, a field that took the key too, and the key held down
//! repeating. Only while a Yapfast window has the keyboard: keys pressed in
//! other apps never reach the window, and none is passed on while it is in
//! the background.
//!
//! A key is named as the web names it, so a plugin ported from a web client
//! reads the same strings: `code` is `KeyboardEvent.code` (the physical key:
//! `KeyA`, `Backspace`, `CapsLock`, `Enter`, `ArrowUp`, `ShiftLeft`, ...),
//! and `key` is `KeyboardEvent.key` only for a key that types nothing
//! (`Shift`, `CapsLock`, `ArrowUp`, `Enter`, `AudioVolumeUp`, ...). The
//! character a key types is never passed on.

use iced::keyboard::{
    self, Key,
    key::{Code, Named, Physical},
};
use iced::{Subscription, Task};

use crate::app::{App, Message};

/// One key going down or coming up, named as the web names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    /// `keydown` (true) or `keyup`.
    pub down: bool,
    /// The physical key: `KeyboardEvent.code`.
    pub code: String,
    /// `KeyboardEvent.key` for a key that types nothing; none for a key that
    /// types a character.
    pub key: Option<String>,
    /// The key held down repeating; always false for `keyup`.
    pub repeat: bool,
}

/// Listens to every key while a plugin listens for them, and costs nothing
/// otherwise: no listener is made while no plugin subscribed.
pub fn subscription(app: &App) -> Option<Subscription<Message>> {
    app.client
        .app
        .plugins_hear_keys()
        .then(|| iced::event::listen_with(|event, _, _| heard(&event).map(Message::PluginKey)))
}

/// The key an event of the window is, captured by a widget or not, as the
/// listener on `document` hears a key a text field handled.
pub fn heard(event: &iced::Event) -> Option<Press> {
    match event {
        // `modified_key` is the key as the layout and Shift make it, which
        // is what the web's `key` is (Num Lock off makes Numpad4 ArrowLeft).
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key,
            physical_key,
            repeat,
            ..
        }) => Some(Press {
            down: true,
            code: code(*physical_key),
            key: key_name(modified_key),
            repeat: *repeat,
        }),
        iced::Event::Keyboard(keyboard::Event::KeyReleased {
            modified_key,
            physical_key,
            ..
        }) => Some(Press {
            down: false,
            code: code(*physical_key),
            key: key_name(modified_key),
            repeat: false,
        }),
        _ => None,
    }
}

/// Tells the plugins, while the window has the keyboard.
pub fn update(app: &mut App, press: Press) -> Task<Message> {
    tell(app, &press);
    Task::none()
}

/// Passes the key on to the plugins that listen, only while the window has
/// the keyboard (a key let go after the window lost it is not); whether it
/// was.
pub fn tell(app: &mut App, press: &Press) -> bool {
    if !app.shell.focused || !app.client.app.plugins_hear_keys() {
        return false;
    }
    app.client
        .app
        .plugins_key(press.down, &press.code, press.key.as_deref(), press.repeat);
    true
}

/// `KeyboardEvent.code` for a physical key. iced's codes are the web's
/// names but for the Windows/Command keys, which it calls `Super`.
pub fn code(physical: Physical) -> String {
    match physical {
        Physical::Code(Code::SuperLeft) => "MetaLeft".to_owned(),
        Physical::Code(Code::SuperRight) => "MetaRight".to_owned(),
        Physical::Code(code) => format!("{code:?}"),
        Physical::Unidentified(_) => "Unidentified".to_owned(),
    }
}

/// `KeyboardEvent.key` for a key that types nothing, which is what iced
/// calls a named key, but Space, which types a space. iced's names are the
/// web's but for the Windows/Command key, which the web calls `Meta`.
pub fn key_name(key: &Key) -> Option<String> {
    match key {
        Key::Named(Named::Space) | Key::Character(_) => None,
        Key::Named(Named::Super) => Some("Meta".to_owned()),
        Key::Named(named) => Some(format!("{named:?}")),
        Key::Unidentified => Some("Unidentified".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(key: Key, code: Code, repeat: bool) -> iced::Event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::default(),
            text: None,
            repeat,
        })
    }

    #[test]
    fn keys_are_named_as_the_web_names_them() {
        for (code_of, named) in [
            (Code::KeyA, "KeyA"),
            (Code::Digit1, "Digit1"),
            (Code::Backspace, "Backspace"),
            (Code::CapsLock, "CapsLock"),
            (Code::Enter, "Enter"),
            (Code::NumpadEnter, "NumpadEnter"),
            (Code::ArrowUp, "ArrowUp"),
            (Code::ArrowRight, "ArrowRight"),
            (Code::ArrowLeft, "ArrowLeft"),
            (Code::ArrowDown, "ArrowDown"),
            (Code::ShiftLeft, "ShiftLeft"),
            (Code::ControlRight, "ControlRight"),
            (Code::AltRight, "AltRight"),
            (Code::SuperLeft, "MetaLeft"),
            (Code::SuperRight, "MetaRight"),
            (Code::Space, "Space"),
            (Code::Quote, "Quote"),
            (Code::MediaPlayPause, "MediaPlayPause"),
            (Code::AudioVolumeUp, "AudioVolumeUp"),
            (Code::F12, "F12"),
        ] {
            assert_eq!(code(Physical::Code(code_of)), named);
        }
        assert_eq!(
            code(Physical::Unidentified(keyboard::key::NativeCode::Xkb(0))),
            "Unidentified"
        );
    }

    #[test]
    fn only_a_key_that_types_nothing_says_its_key() {
        for (key, named) in [
            (Named::Shift, "Shift"),
            (Named::CapsLock, "CapsLock"),
            (Named::Enter, "Enter"),
            (Named::Backspace, "Backspace"),
            (Named::ArrowUp, "ArrowUp"),
            (Named::AltGraph, "AltGraph"),
            (Named::Super, "Meta"),
            (Named::MediaPlayPause, "MediaPlayPause"),
            (Named::AudioVolumeDown, "AudioVolumeDown"),
        ] {
            assert_eq!(key_name(&Key::Named(key)).as_deref(), Some(named));
        }
        assert_eq!(
            key_name(&Key::Character("a".into())),
            None,
            "a typed letter"
        );
        assert_eq!(key_name(&Key::Named(Named::Space)), None, "a typed space");
        assert_eq!(
            key_name(&Key::Unidentified).as_deref(),
            Some("Unidentified")
        );
    }

    #[test]
    fn a_press_and_a_release_are_heard_whoever_took_them_with_the_repeat() {
        let down = heard(&pressed(Key::Character("q".into()), Code::KeyQ, false));
        assert_eq!(
            down,
            Some(Press {
                down: true,
                code: "KeyQ".into(),
                key: None,
                repeat: false
            })
        );
        let held = heard(&pressed(
            Key::Named(Named::Backspace),
            Code::Backspace,
            true,
        ));
        assert_eq!(held.as_ref().map(|press| press.repeat), Some(true));
        assert_eq!(
            held.and_then(|press| press.key).as_deref(),
            Some("Backspace")
        );
        let up = heard(&iced::Event::Keyboard(keyboard::Event::KeyReleased {
            key: Key::Named(Named::CapsLock),
            modified_key: Key::Named(Named::CapsLock),
            physical_key: Physical::Code(Code::CapsLock),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::default(),
        }));
        assert_eq!(
            up,
            Some(Press {
                down: false,
                code: "CapsLock".into(),
                key: Some("CapsLock".into()),
                repeat: false
            })
        );
        assert_eq!(
            heard(&iced::Event::Keyboard(keyboard::Event::ModifiersChanged(
                keyboard::Modifiers::SHIFT
            ))),
            None
        );
    }
}
