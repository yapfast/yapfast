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

impl Application {
    /// What plugins asked of the picture viewer and the players.
    pub fn plugin_media(&self) -> crate::plugins::prefs::MediaOptions {
        self.state
            .plugin_slots
            .as_deref()
            .map(crate::plugins::slots::Slots::media_options)
            .unwrap_or_default()
    }

    /// A message's picture opened in the viewer, or its video, sound file or
    /// voice message (`kind`) started: the plugins subscribed to
    /// `media_open` are told which, with its address and size.
    pub(in crate::application) fn plugins_media_open(
        &mut self,
        kind: &str,
        item: &str,
        index: usize,
    ) {
        if !self.plugins_on()
            || !self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.subscribes(EventKind::MediaOpen))
        {
            return;
        }
        let Some(message) = self.state.message(item) else {
            return;
        };
        let attachment = message.attachments.get(index);
        let mut payload = serde_json::json!({
            "kind": kind,
            "message": item,
            "index": index,
        });
        if let Some(attachment) = attachment {
            payload["name"] = Value::String(attachment.name.clone());
            if let Some(url) = &attachment.url {
                payload["url"] = Value::String(url.to_string());
            }
            if let Some((width, height)) = attachment.dimensions {
                payload["width"] = Value::from(width);
                payload["height"] = Value::from(height);
            }
        }
        let room = self.state.room_of(item).cloned();
        let event = envelope(
            EventKind::MediaOpen,
            self.on_screen_network(),
            room,
            None,
            true,
            payload,
        );
        self.plugins_observe(event);
    }
}

impl Application {
    /// One of round 14b's calls the application answers now; those Discord
    /// answers go by `plugins_ask`.
    pub(super) fn plugins_more_call(
        &self,
        _plugin: &PluginId,
        call: crate::plugins::bridge::more_calls::MoreCall,
    ) -> (Vec<AppEffect>, HostReturn) {
        let later = call.answered_later();
        debug_assert!(later, "every round 14b call so far is Discord's");
        (
            Vec::new(),
            HostReturn::Error {
                message: "this call is answered by Discord, later".to_owned(),
            },
        )
    }
}
