//! Keys pressed and let go anywhere in a Yapfast window, as a web page's
//! `keydown` and `keyup` listeners on `document` hear them: the `key_down`
//! and `key_up` events, with `keys.read` (shown in the danger tone at
//! install: "Sees which keys you press anywhere in Yapfast (not what you
//! type into other apps)").
//!
//! Told only while a Yapfast window has the keyboard, whatever has the
//! focus inside it, a text field that took the key too. A key is named as
//! the web names it, so code ported from a web client reads the same
//! strings: [`Key::code`] is `KeyboardEvent.code`, [`Key::key`] is
//! `KeyboardEvent.key` for a key that types nothing, and the character a
//! key types is never told.
//!
//! ```ignore
//! fn event(&mut self, _ctx: &Context<'_>, event: Event) -> Result<()> {
//!     if let Some(key) = keys::Key::from_event(&event) {
//!         if key.down && !key.repeat && key.code == "Enter" {
//!             // ...
//!         }
//!     }
//!     Ok(())
//! }
//! ```

use serde::Deserialize;

use crate::event::Event;

/// The event a key going down is.
pub const KEY_DOWN: &str = "key_down";
/// The event a key coming up is.
pub const KEY_UP: &str = "key_up";

/// One key going down or coming up.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Key {
    /// `key_down` (true) or `key_up`.
    #[serde(skip)]
    pub down: bool,
    /// The physical key, as the web's `KeyboardEvent.code` names it:
    /// `KeyA`, `Digit1`, `Backspace`, `CapsLock`, `Enter`, `ArrowUp`,
    /// `ShiftLeft`, `MetaLeft`, `Space`, `NumpadEnter`, ...; `Unidentified`
    /// for a key the system can't name.
    pub code: String,
    /// The web's `KeyboardEvent.key` for a key that types nothing: `Shift`,
    /// `Control`, `Alt`, `AltGraph`, `Meta`, `CapsLock`, `Enter`, `Tab`,
    /// `Backspace`, `ArrowUp`, `MediaPlayPause`, `AudioVolumeUp`, ... `None`
    /// for a key that types a character (Space included).
    #[serde(default)]
    pub key: Option<String>,
    /// The key held down repeating; false for `key_up`.
    #[serde(default)]
    pub repeat: bool,
}

impl Key {
    /// The key an event is, when it is `key_down` or `key_up`.
    pub fn from_event(event: &Event) -> Option<Self> {
        let down = match event.kind().as_str() {
            KEY_DOWN => true,
            KEY_UP => false,
            _ => return None,
        };
        let key: Key = serde_json::from_value(event.payload().clone()).ok()?;
        Some(Key { down, ..key })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{EventEnvelope, EventKind, Network};

    fn event(kind: &str, payload: serde_json::Value) -> Event {
        Event::from(EventEnvelope {
            kind: EventKind::from_name(kind),
            network: Network::Discord,
            at: 0,
            room: None,
            author: None,
            own: false,
            payload,
        })
    }

    #[test]
    fn a_key_reads_from_its_event() {
        let down = event(
            "key_down",
            serde_json::json!({ "code": "CapsLock", "key": "CapsLock", "repeat": true }),
        );
        assert_eq!(
            Key::from_event(&down),
            Some(Key {
                down: true,
                code: "CapsLock".into(),
                key: Some("CapsLock".into()),
                repeat: true,
            })
        );
        let up = event(
            "key_up",
            serde_json::json!({ "code": "KeyA", "repeat": false }),
        );
        assert_eq!(
            Key::from_event(&up),
            Some(Key {
                down: false,
                code: "KeyA".into(),
                key: None,
                repeat: false,
            })
        );
        assert_eq!(
            Key::from_event(&event("app_focus", serde_json::json!({ "focused": true }))),
            None
        );
    }
}
