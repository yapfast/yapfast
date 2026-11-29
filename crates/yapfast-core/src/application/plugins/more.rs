//! Round 14b in the application: what plugins asked of the picker, and the
//! events of what the person picked.

use super::*;

impl Application {
    /// What plugins asked of the expression picker and the suggestions.
    pub fn plugin_picker(&self) -> crate::plugins::prefs::PickerOptions {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::picker_options)
            .unwrap_or_default()
    }

    /// The person picked an emoji, a sticker or a GIF (`kind`), in the
    /// picker or the suggestions: the plugins subscribed to `expression_pick`
    /// are told what and where, which is their gesture. `inserted` says it
    /// went into the composer rather than being sent or reacted with.
    pub fn plugins_picked(
        &mut self,
        kind: &str,
        key: &str,
        name: &str,
        url: Option<&str>,
        inserted: bool,
    ) {
        if self.state.plugins.is_none() {
            return;
        }
        let room = self.state.selected.clone();
        let mut payload = serde_json::json!({
            "kind": kind,
            "id": key,
            "name": name,
            "inserted": inserted,
        });
        if let Some(url) = url {
            payload["url"] = Value::String(url.to_owned());
        }
        let event = envelope(
            EventKind::ExpressionPick,
            self.on_screen_network(),
            room,
            None,
            true,
            payload,
        );
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.observe_gesture(event);
        }
    }
}
