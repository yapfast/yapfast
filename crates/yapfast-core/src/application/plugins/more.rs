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

impl Application {
    /// Whether a plugin gates notifications (`notification_pre_show`).
    pub(in crate::application) fn plugins_gate_notifications(&self) -> bool {
        self.plugins_on()
            && self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.gates_notifications())
    }

    /// Holds a notification while the plugins that gate them answer; it
    /// shows as Yapfast would when none is asked.
    pub(in crate::application) fn plugins_hold_alert(
        &mut self,
        notification: crate::chat::Notification,
    ) -> Vec<AppEffect> {
        let dnd = self.state.do_not_disturb();
        let direct = self
            .state
            .rooms
            .iter()
            .find(|room| room.id == notification.room)
            .is_some_and(|room| room.direct);
        let pending = yapfast_plugin_api::hook::NotificationPending {
            room: notification.room.clone(),
            message: notification.message.clone(),
            author: notification.author_id.clone(),
            author_name: notification.author.clone(),
            title: String::new(),
            body: notification.body.clone(),
            mention: notification.mention,
            direct,
            dnd,
            show: !dnd,
        };
        let alert = self.alert(notification);
        let pending = yapfast_plugin_api::hook::NotificationPending {
            title: alert.title.clone(),
            ..pending
        };
        let held = self
            .state
            .plugins
            .as_mut()
            .and_then(|plugins| plugins.notification(pending));
        match held {
            Some(id) => {
                if let Some(plugins) = self.state.plugins.as_mut() {
                    // A notification nobody answers goes when the chain's
                    // deadline does; these are only a few at a time.
                    if plugins.held_alerts.len() >= 64 {
                        plugins.held_alerts.remove(0);
                    }
                    plugins.held_alerts.push((id, alert, dnd));
                }
                Vec::new()
            }
            None if dnd => Vec::new(),
            None => vec![AppEffect::Notify(alert)],
        }
    }

    /// One of round 14b's notices from the bridge.
    pub(in crate::application) fn plugins_more_notice(
        &mut self,
        notice: crate::plugins::bridge::more_calls::MoreNotice,
    ) -> Vec<AppEffect> {
        use crate::plugins::bridge::more_calls::{MoreNotice, Shown};
        use yapfast_plugin_api::hook::NotificationPending;
        match notice {
            MoreNotice::Notification { id, shown } => {
                let Some(plugins) = self.state.plugins.as_mut() else {
                    return Vec::new();
                };
                let Some(place) = plugins
                    .held_alerts
                    .iter()
                    .position(|(held, ..)| *held == id)
                else {
                    return Vec::new();
                };
                let (_, mut alert, dnd) = plugins.held_alerts.remove(place);
                match shown {
                    Shown::AsIs if dnd => Vec::new(),
                    Shown::AsIs => vec![AppEffect::Notify(alert)],
                    Shown::Dropped => Vec::new(),
                    Shown::Changed(changed) if !changed.show => Vec::new(),
                    Shown::Changed(changed) => {
                        let words = |text: &str, most: usize| -> Option<String> {
                            let text = text.trim();
                            (!text.is_empty()).then(|| text.chars().take(most).collect())
                        };
                        if let Some(title) = words(&changed.title, NotificationPending::MAX_TITLE) {
                            alert.title = title;
                        }
                        if let Some(body) = words(&changed.body, NotificationPending::MAX_BODY) {
                            alert.body = body;
                        }
                        vec![AppEffect::Notify(alert)]
                    }
                }
            }
        }
    }
}

impl Application {
    /// Whether a plugin listens for clicks on messages, which the timeline
    /// asks before it listens for them itself.
    pub fn plugins_hear_clicks(&self) -> bool {
        self.plugins_on()
            && self
                .state
                .plugins
                .as_ref()
                .is_some_and(|plugins| plugins.subscribes(EventKind::MessageClick))
    }

    /// The person clicked (`clicks` 1) or double-clicked (2) a message with
    /// these keys held: the plugins subscribed to `message_click` are told,
    /// and it is their gesture.
    pub fn plugins_message_click(&mut self, item: &str, clicks: u8, keys: [bool; 4]) {
        if !self.plugins_hear_clicks() {
            return;
        }
        let Some(message) = self.state.message(item) else {
            return;
        };
        let own = message.own;
        let [ctrl, shift, alt, meta] = keys;
        let payload = serde_json::json!({
            "message": item,
            "clicks": clicks,
            "own": own,
            "ctrl": ctrl,
            "shift": shift,
            "alt": alt,
            "meta": meta,
        });
        let room = self.state.room_of(item).cloned();
        let event = envelope(
            EventKind::MessageClick,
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
