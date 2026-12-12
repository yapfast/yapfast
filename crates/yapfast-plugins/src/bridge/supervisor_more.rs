//! Round 14b's asks of the bridge from the application.

use super::*;

impl Bridge {
    /// Hands the plugins subscribed an event the person caused (a pick, a
    /// click), which is each one's gesture as a menu row is.
    pub fn observe_gesture(&mut self, event: EventEnvelope) {
        if self.shared.wanted.load(Ordering::Relaxed) & Subscriptions::bit(event.kind) == 0 {
            return;
        }
        for plugin in self.shared.registry().subscribers(&event) {
            self.shared.gesture(&plugin);
        }
        self.observe(event);
    }
}

impl Bridge {
    /// Holds the activities the account is about to publish while the
    /// `activity_pre_publish` chain answers; `None` when no plugin is in it.
    pub fn activities(&mut self, activities: serde_json::Value) -> Option<u64> {
        if !self.shared.enabled.load(Ordering::Relaxed) {
            return None;
        }
        self.hold_hook(
            HookKind::ActivityPrePublish,
            HookSubject::Activity(activities),
            "",
        )
    }

    /// Holds the person's leaving the call in `room` while the plugins with
    /// `voice_pre_leave` answer; the id its end comes back under as
    /// [`MoreNotice::VoiceLeave`], or `None` when no plugin there asks.
    ///
    /// [`MoreNotice::VoiceLeave`]: super::more_calls::MoreNotice::VoiceLeave
    pub fn voice_leaving(&mut self, room: &str) -> Option<u64> {
        if !self.shared.enabled.load(Ordering::Relaxed) {
            return None;
        }
        self.hold_hook(
            HookKind::VoicePreLeave,
            HookSubject::VoiceLeave(yapfast_plugin_api::hook::VoiceLeavePending {
                room: room.to_owned(),
            }),
            room,
        )
    }

    /// Whether an enabled plugin gates notifications, which every
    /// notification asks; one lookup when none does.
    pub fn gates_notifications(&self) -> bool {
        self.shared.enabled.load(Ordering::Relaxed)
            && !self
                .shared
                .registry()
                .chain(HookKind::NotificationPreShow)
                .is_empty()
    }

    /// Holds a notification while the plugins that gate them answer; the id
    /// its answer comes back under as [`MoreNotice::Notification`], or `None`
    /// when no plugin there gates one.
    ///
    /// [`MoreNotice::Notification`]: super::more_calls::MoreNotice::Notification
    pub fn notification(
        &mut self,
        pending: yapfast_plugin_api::hook::NotificationPending,
    ) -> Option<u64> {
        let room = pending.room.clone();
        self.hold_hook(
            HookKind::NotificationPreShow,
            HookSubject::Notification(pending),
            &room,
        )
    }

    /// Whether an enabled plugin other than `from` gates toasts and plugin
    /// notifications (`toast_pre_show`).
    pub fn gates_toasts(&self, from: &PluginId) -> bool {
        self.shared.enabled.load(Ordering::Relaxed)
            && self
                .shared
                .registry()
                .chain(HookKind::ToastPreShow)
                .iter()
                .any(|gate| gate != from)
    }

    /// Holds a plugin's notification (`notify.send`) while the plugins that
    /// gate toasts answer, the poster `from` left out of the chain; the id
    /// its answer comes back under as [`MoreNotice::Toast`], or `None` when
    /// no other plugin gates them.
    ///
    /// [`MoreNotice::Toast`]: super::more_calls::MoreNotice::Toast
    pub fn toast(
        &mut self,
        pending: yapfast_plugin_api::hook::ToastPending,
        from: &PluginId,
    ) -> Option<u64> {
        self.next_send += 1;
        let id = self.next_send;
        let mut held =
            super::types_session::held_hook(&self.shared, id, HookKind::ToastPreShow, "")?;
        held.chain.retain(|gate| gate != from);
        if held.chain.is_empty() {
            return None;
        }
        self.send(Request::Hook {
            held,
            request: Box::new(HookRequest {
                hook: HookKind::ToastPreShow,
                subject: HookSubject::Toast(pending),
            }),
        })
        .then_some(id)
    }
}
