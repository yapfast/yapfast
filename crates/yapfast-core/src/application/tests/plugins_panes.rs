//! The panes plugins move, in the application: a notification carrying a
//! plugin's buttons, the beside pane's focus and dot, and the lists that fold.

use super::*;

/// A plugin's buttons on Yapfast's own notification (`notification_pre_show`)
/// ride on it as that plugin's, the notification still Yapfast's own: its
/// room, its picture, a click on it opening the room.
#[test]
fn a_gating_plugins_buttons_go_on_yapfasts_own_notification() {
    use crate::plugins::bridge::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::hook::NotificationPending;
    let data = tempfile::tempdir().expect("a data folder");
    let mut app = connected();
    let wake: std::sync::Arc<dyn Fn(crate::plugins::state::Notice) + Send + Sync> =
        std::sync::Arc::new(|_| {});
    let plugins =
        crate::plugins::state::PluginState::open(data.path(), "0.1.0", wake).expect("plugins");
    app.state.plugins = Some(Box::new(plugins));
    let alert = chat::Alert {
        room: "dm".into(),
        title: "Ann".into(),
        body: "hi".into(),
        picture: None,
        call: false,
        mention: false,
        quiet: false,
        volume: None,
        plugin: None,
    };
    app.state
        .plugins
        .as_mut()
        .expect("plugins")
        .held_alerts
        .push((1, alert, false));
    let effects = app.plugins_more_notice(MoreNotice::Notification {
        id: 1,
        shown: Shown::Buttons(
            Box::new(NotificationPending {
                show: true,
                title: "Ann".into(),
                body: "hi".into(),
                ..NotificationPending::default()
            }),
            "com.example.split".into(),
            vec![("split|dm".into(), "Open in split view".into())],
        ),
    });
    let [Effect::Notify(shown)] = effects.as_slice() else {
        panic!("one notification");
    };
    assert_eq!(shown.room, "dm", "its own room");
    assert_eq!(
        shown.plugin,
        Some(chat::PluginAlert {
            plugin: "com.example.split".into(),
            click: true,
            id: String::new(),
            room: Some("dm".into()),
            buttons: vec![("split|dm".into(), "Open in split view".into())],
            own: true,
        })
    );
}
