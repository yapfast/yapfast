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
        account: String::new(),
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

fn with_plugin(id: &str) -> (Application, yapfast_plugin_api::PluginId) {
    use crate::plugins::{slots::Slots, ui::PluginName};
    let plugin = yapfast_plugin_api::PluginId::parse(id).expect("an id");
    let mut app = connected();
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![PluginName {
        id: plugin.to_string(),
        name: "Split".into(),
    }])));
    (app, plugin)
}

fn split_beside(app: &mut Application) {
    app.state.aside = Some(crate::application::aside::Aside {
        room: "beside".into(),
        split: true,
        ..Default::default()
    });
}

/// `ui.focus_beside` is refused while no room shows in split view, and with
/// one it is kept for the window to take once; `ui.mark_beside` keeps a dot
/// while the plugin runs, which goes with it.
#[test]
fn focus_and_the_dot_go_to_the_window_while_a_split_shows() {
    use crate::plugins::bridge::more_calls::MoreCall;
    use yapfast_plugin_api::call::{HostReturn, UiFocusBeside, UiMarkBeside};
    let (mut app, plugin) = with_plugin("com.example.split");
    let focus = |app: &mut Application, to: &str| {
        app.plugins_more_call(
            &plugin,
            MoreCall::UiFocusBeside(UiFocusBeside { to: to.into() }),
        )
    };
    let (_, answer) = focus(&mut app, "beside");
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    split_beside(&mut app);
    let (_, answer) = focus(&mut app, "other");
    assert!(matches!(answer, HostReturn::Ok(_)), "{answer:?}");
    let slots = app.state.plugin_slots.as_deref_mut().expect("slots");
    assert_eq!(slots.take_focus_acts(), ["other"]);
    assert!(slots.take_focus_acts().is_empty(), "taken once");
    let (effects, answer) =
        app.plugins_more_call(&plugin, MoreCall::UiMarkBeside(UiMarkBeside { dot: true }));
    assert!(matches!(answer, HostReturn::Ok(_)));
    assert!(!effects.is_empty(), "the window is told");
    assert!(
        app.state
            .plugin_slots
            .as_deref()
            .is_some_and(|slots| slots.beside_dot())
    );
    app.plugins_more_call(&plugin, MoreCall::UiMarkBeside(UiMarkBeside { dot: false }));
    assert!(
        !app.state
            .plugin_slots
            .as_deref()
            .is_some_and(|slots| slots.beside_dot())
    );
    // Where typing is reaches the state as the window says it.
    app.dispatch(Action::BesideFocus(true));
    assert!(app.state.beside_focus);
}

/// `ui.fold_panes` fills in the owner's defaults (34 and 56 px, 120 and
/// 300 ms, over the chat with a shadow, a 250 ms slide, every sliver mark,
/// the pin), names a pane the theme keeps, and `{}` unfolds both;
/// `ui.pin_pane` is refused for a pane nobody folds, and kept for the window
/// otherwise.
#[test]
fn a_fold_is_filled_in_refused_by_the_theme_and_pinned() {
    use crate::plugins::bridge::more_calls::MoreCall;
    use crate::plugins::prefs::FoldPane;
    use yapfast_plugin_api::call::{FoldSliver, HostReturn, PaneFoldAsk, UiFoldPanes, UiPinPane};
    let (mut app, plugin) = with_plugin("com.example.fold");
    let pin = |app: &mut Application, pane: &str| {
        app.plugins_more_call(
            &plugin,
            MoreCall::UiPinPane(UiPinPane {
                pane: pane.into(),
                pinned: true,
            }),
        )
        .1
    };
    assert!(matches!(pin(&mut app, "sidebar"), HostReturn::Error { .. }));
    let (effects, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiFoldPanes(UiFoldPanes {
            sidebar: Some(PaneFoldAsk {
                sliver: Some(FoldSliver {
                    voice: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            members: Some(PaneFoldAsk {
                width: Some(60),
                over: Some(false),
                ..Default::default()
            }),
        }),
    );
    assert_eq!(answer, HostReturn::Ok(serde_json::Value::Bool(true)));
    assert!(!effects.is_empty(), "the window is told");
    let slots = app.state.plugin_slots.as_deref().expect("slots");
    let (_, sidebar) = slots.fold(FoldPane::Sidebar).expect("the list folds");
    assert_eq!(
        (
            sidebar.width,
            sidebar.open_ms,
            sidebar.close_ms,
            sidebar.animate_ms
        ),
        (34.0, 120, 300, 250)
    );
    assert!(sidebar.over && sidebar.shadow && sidebar.unread && sidebar.server_icon);
    assert!(!sidebar.voice && sidebar.pin_button && !sidebar.pinned);
    let (_, members) = slots.fold(FoldPane::Members).expect("the members fold");
    assert_eq!(members.width, 60.0);
    assert!(!members.over);
    assert!(matches!(pin(&mut app, "members"), HostReturn::Ok(_)));
    let slots = app.state.plugin_slots.as_deref_mut().expect("slots");
    assert_eq!(slots.take_pin_acts(), [(FoldPane::Members, true)]);
    // The theme keeps the member list on the left: the answer says so.
    app.dispatch(Action::FixedPanes(vec![(
        "members".into(),
        "the theme puts the member list on the left".into(),
    )]));
    let (_, answer) = app.plugins_more_call(
        &plugin,
        MoreCall::UiFoldPanes(UiFoldPanes {
            sidebar: Some(PaneFoldAsk::default()),
            members: Some(PaneFoldAsk::default()),
        }),
    );
    assert_eq!(
        answer,
        HostReturn::Ok(serde_json::json!({
            "refused": { "members": "the theme puts the member list on the left" }
        }))
    );
    app.plugins_more_call(&plugin, MoreCall::UiFoldPanes(UiFoldPanes::default()));
    let slots = app.state.plugin_slots.as_deref().expect("slots");
    assert!(slots.fold(FoldPane::Sidebar).is_none() && slots.fold(FoldPane::Members).is_none());
}
