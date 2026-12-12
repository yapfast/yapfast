use super::*;

/// A notification's buttons are checked whole, and a notification with
/// buttons and no id still takes its clicks.
#[test]
fn a_notifications_buttons_are_checked_and_reach_the_application() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        &action_manifest(&["notifications"]),
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let send = |buttons: serde_json::Value| HostCall {
        method: call::method::NOTIFY_SEND.to_owned(),
        payload: serde_json::json!({ "text": "Break time", "buttons": buttons }),
    };
    runtime().block_on(async {
        session.on_call(
            &shared,
            41,
            plugin.clone(),
            send(serde_json::json!([{ "id": "", "label": "Snooze" }])),
        );
    });
    let (_, answer) = returned(&next_frame(&written));
    assert!(matches!(answer, HostReturn::Error { .. }), "{answer:?}");
    runtime().block_on(async {
        session.on_call(
            &shared,
            42,
            plugin.clone(),
            send(serde_json::json!([{ "id": "snooze", "label": "Snooze" }])),
        );
    });
    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("the notification reaches the application");
    let Notice::Call {
        request: AppCall::Notify { click, buttons, .. },
        ..
    } = notice
    else {
        panic!("a notification: {notice:?}");
    };
    assert!(click.is_some(), "a button's press must reach the plugin");
    assert_eq!(buttons, vec![("snooze".to_owned(), "Snooze".to_owned())]);
}

/// `notify.send` posts to the desktop's notification daemon, which a burst
/// would flood: ten in ten seconds, and the rest are refused with the rate.
#[test]
fn notifications_are_held_to_ten_in_ten_seconds() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.alerts","name":"Alerts","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":["notifications"]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let notify = || HostCall {
        method: call::method::NOTIFY_SEND.to_owned(),
        payload: serde_json::json!({ "text": "ping" }),
    };
    for _ in 0..NOTIFY_LIMIT {
        runtime().block_on(async { session.on_call(&shared, 1, plugin.clone(), notify()) });
    }
    let forwarded = std::iter::from_fn(|| notices.try_recv().ok())
        .filter(|notice| matches!(notice, Notice::Call { .. }))
        .count();
    assert_eq!(
        forwarded, NOTIFY_LIMIT,
        "each of the ten reaches the window"
    );
    assert!(
        written.try_recv().is_err(),
        "a forwarded call is answered by the window, not here"
    );
    runtime().block_on(async { session.on_call(&shared, 2, plugin.clone(), notify()) });
    let answer = returned(
        &written
            .recv_timeout(Duration::from_secs(2))
            .expect("the eleventh is answered here"),
    )
    .1;
    match answer {
        HostReturn::Denied { reason } => {
            assert!(reason.contains("notifications in 10 seconds"), "{reason}");
        }
        other => panic!("denied, not {other:?}"),
    }
    assert!(
        notices.try_recv().is_err(),
        "the eleventh never reaches the window"
    );
}

/// A `notification_pre_show` answer may add buttons after Open, checked as
/// `notify.send`'s are, which are the answering plugin's; wrong ones are
/// left off and the rest of the answer stands.
#[test]
fn a_notification_answer_adds_the_plugins_buttons() {
    use crate::bridge::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::call::NotifyButton;
    use yapfast_plugin_api::hook::NotificationPending;
    const GATE: &str = r#"{"api":1,"id":"com.example.gate","name":"Gate",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["notifications.intercept"]}}"#;
    let pending = NotificationPending {
        room: "d:1/2".into(),
        title: "Ann".into(),
        body: "hi".into(),
        show: true,
        ..NotificationPending::default()
    };
    let button = |id: &str, label: &str| NotifyButton {
        id: id.into(),
        label: label.into(),
    };
    let with_buttons = NotificationPending {
        buttons: vec![button("split|d:1/2", "Open in split view")],
        ..pending.clone()
    };
    let shown = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Changed(HookSubject::Notification(with_buttons)),
    );
    assert_eq!(
        shown,
        Some(Notice::More(MoreNotice::Notification {
            id: 21,
            shown: Shown::Buttons(
                Box::new(pending.clone()),
                "com.example.gate".into(),
                vec![("split|d:1/2".into(), "Open in split view".into())],
            ),
        }))
    );
    let too_many = NotificationPending {
        buttons: (0..4).map(|n| button(&format!("b{n}"), "Go")).collect(),
        ..pending.clone()
    };
    let shown = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Changed(HookSubject::Notification(too_many)),
    );
    assert_eq!(
        shown,
        Some(Notice::More(MoreNotice::Notification {
            id: 21,
            shown: Shown::Changed(Box::new(pending)),
        })),
        "four buttons are left off, the answer stands"
    );
}

/// A notification's chain shows it as rewritten, through Do Not Disturb,
/// or keeps it back.
#[test]
fn a_notification_is_rewritten_shown_or_kept_back() {
    use crate::bridge::more_calls::{MoreNotice, Shown};
    use yapfast_plugin_api::hook::NotificationPending;
    const GATE: &str = r#"{"api":1,"id":"com.example.gate","name":"Gate",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["notifications.intercept"]}}"#;
    let pending = NotificationPending {
        room: "d:1/2".into(),
        title: "Ann".into(),
        body: "hi".into(),
        dnd: true,
        ..NotificationPending::default()
    };
    let rewritten = NotificationPending {
        title: "Ann (Friends)".into(),
        show: true,
        ..pending.clone()
    };
    let shown = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Changed(HookSubject::Notification(rewritten.clone())),
    );
    assert_eq!(
        shown,
        Some(Notice::More(MoreNotice::Notification {
            id: 21,
            shown: Shown::Changed(Box::new(rewritten)),
        }))
    );
    let kept = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending.clone()),
        HookOutcome::Block {
            reason: "silenced".into(),
        },
    );
    assert!(matches!(
        kept,
        Some(Notice::More(MoreNotice::Notification {
            shown: Shown::Dropped,
            ..
        }))
    ));
    let as_is = answer_more_hook(
        GATE,
        HookKind::NotificationPreShow,
        HookSubject::Notification(pending),
        HookOutcome::Unchanged,
    );
    assert!(matches!(
        as_is,
        Some(Notice::More(MoreNotice::Notification {
            shown: Shown::AsIs,
            ..
        }))
    ));
}

/// A toast one plugin posts waits on the plugin that gates toasts
/// (`toast_pre_show`), and is drawn as that one answers, or not at all; the
/// gating plugin's own toasts are drawn at once, and the poster is answered
/// as if drawn either way.
#[test]
fn another_plugins_toast_waits_on_the_plugin_that_gates_toasts() {
    use yapfast_plugin_api::hook::ToastPending;
    const TIMER: &str = r#"{"api":1,"id":"com.example.timer","name":"Timer","version":"1.0.0",
        "wasm":"plugin.wasm","permissions":{"capabilities":[]}}"#;
    const GATE: &str = r#"{"api":1,"id":"com.example.gate","name":"Gate","version":"1.0.0",
        "wasm":"plugin.wasm","activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["notifications.intercept"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let [timer, gate]: [PluginId; 2] = install_all(directory.path(), &[TIMER, GATE])
        .try_into()
        .expect("two plugins");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let toast = |text: &str| {
        HostCall::new(
            call::method::UI_TOAST,
            Line {
                text: text.into(),
                title: Some("Ann".into()),
                from: Some("Friends".into()),
                ..Line::default()
            },
        )
        .expect("a call")
    };
    // Every toast drawn since the last look: whose, and its title and words.
    let drawn = |session: &mut Session| -> Vec<(String, String, String)> {
        session.paint(&shared, Instant::now());
        std::iter::from_fn(|| notices.try_recv().ok())
            .filter_map(|notice| match notice {
                Notice::Slot(slots::Output::SetSlot {
                    plugin,
                    slot: Slot::Toast,
                    tree,
                }) => {
                    let words = tree
                        .rows
                        .iter()
                        .flat_map(|row| row.cells.iter())
                        .find(|cell| cell.kind == crate::ui::Kind::Text)
                        .map(|cell| cell.text.clone())
                        .unwrap_or_default();
                    let title = tree.toast.as_ref().map(|card| card.title.clone());
                    Some((plugin, title.unwrap_or_default(), words))
                }
                _ => None,
            })
            .collect()
    };
    // The hook frame the session writes, past the gate's own start.
    let asked = |written: &std::sync::mpsc::Receiver<Frame>| -> (u64, ToastPending) {
        loop {
            let frame = next_frame(written);
            if let ToHelper::Hook { chain, request, .. } = message(&frame) {
                assert_eq!(chain, vec![gate.clone()]);
                assert_eq!(request.hook, HookKind::ToastPreShow);
                let HookSubject::Toast(pending) = request.subject else {
                    panic!("a toast's chain is asked about the toast");
                };
                return (frame.id, pending);
            }
        }
    };

    // Held: nothing is drawn until the gate answers, and the gate sees the
    // toast as it would show, by the plugin that posts it.
    assert_eq!(
        session.answer(&shared, &timer, toast("is back")),
        answered(SlotDrawn::yes())
    );
    assert!(drawn(&mut session).is_empty(), "held for the gate");
    let (frame, pending) = asked(&written);
    assert_eq!(
        pending,
        ToastPending {
            plugin: timer.to_string(),
            kind: "toast".into(),
            title: "Ann".into(),
            text: "is back".into(),
            from: "Friends".into(),
            show: true,
            ..ToastPending::default()
        }
    );
    let rewritten = ToastPending {
        title: "Someone".into(),
        from: String::new(),
        ..pending
    };
    assert!(
        session
            .on_frame(
                &shared,
                hook_done(
                    frame,
                    HookOutcome::Changed(HookSubject::Toast(rewritten)),
                    Some(gate.clone()),
                ),
            )
            .is_none()
    );
    assert_eq!(
        drawn(&mut session),
        vec![(
            timer.to_string(),
            "Someone".to_owned(),
            "is back".to_owned()
        )]
    );

    // Blocked: nothing shows, and the poster was still told it drew.
    assert_eq!(
        session.answer(&shared, &timer, toast("again")),
        answered(SlotDrawn::yes())
    );
    let (frame, _) = asked(&written);
    session.on_frame(
        &shared,
        hook_done(
            frame,
            HookOutcome::Block {
                reason: "quiet hours".into(),
            },
            Some(gate.clone()),
        ),
    );
    assert!(drawn(&mut session).is_empty(), "kept back");

    // Unchanged: as posted. `show: false`: kept back too.
    assert_eq!(
        session.answer(&shared, &timer, toast("once more")),
        answered(SlotDrawn::yes())
    );
    let (frame, _) = asked(&written);
    session.on_frame(
        &shared,
        hook_done(frame, HookOutcome::Unchanged, Some(gate.clone())),
    );
    assert_eq!(
        drawn(&mut session),
        vec![(timer.to_string(), "Ann".to_owned(), "once more".to_owned())]
    );
    assert_eq!(
        session.answer(&shared, &timer, toast("hidden")),
        answered(SlotDrawn::yes())
    );
    let (frame, pending) = asked(&written);
    session.on_frame(
        &shared,
        hook_done(
            frame,
            HookOutcome::Changed(HookSubject::Toast(ToastPending {
                show: false,
                ..pending
            })),
            Some(gate.clone()),
        ),
    );
    assert!(drawn(&mut session).is_empty(), "shown off");

    // The gate's own toast asks nobody and is drawn at once; an empty one is
    // refused to the poster before any chain.
    assert_eq!(
        session.answer(&shared, &gate, toast("mine")),
        answered(SlotDrawn::yes())
    );
    assert_eq!(
        drawn(&mut session),
        vec![(gate.to_string(), "Ann".to_owned(), "mine".to_owned())]
    );
    let empty = HostCall::new(call::method::UI_TOAST, Line::default()).expect("a call");
    assert!(matches!(
        session.answer(&shared, &timer, empty),
        HostReturn::Error { .. }
    ));
}

/// A plugin's `notify.send` notification the application holds comes back
/// as the chain answered: changed, dropped, or as it was.
#[test]
fn a_plugins_notification_is_rewritten_dropped_or_shown_as_posted() {
    use crate::bridge::more_calls::{MoreNotice, ToastShown};
    use yapfast_plugin_api::hook::ToastPending;
    const GATE: &str = r#"{"api":1,"id":"com.example.gate","name":"Gate","version":"1.0.0",
        "wasm":"plugin.wasm","activation":{"on":["event:app_focus"]},
        "permissions":{"capabilities":["notifications.intercept"]}}"#;
    let pending = ToastPending {
        plugin: "com.example.timer".into(),
        kind: "notification".into(),
        title: "Timer plugin".into(),
        text: "time to go".into(),
        show: true,
        ..ToastPending::default()
    };
    let rewritten = ToastPending {
        text: "go".into(),
        ..pending.clone()
    };
    let shown = answer_more_hook(
        GATE,
        HookKind::ToastPreShow,
        HookSubject::Toast(pending.clone()),
        HookOutcome::Changed(HookSubject::Toast(rewritten.clone())),
    );
    assert_eq!(
        shown,
        Some(Notice::More(MoreNotice::Toast {
            id: 21,
            shown: ToastShown::Changed(Box::new(rewritten)),
        }))
    );
    let kept = answer_more_hook(
        GATE,
        HookKind::ToastPreShow,
        HookSubject::Toast(pending.clone()),
        HookOutcome::Block {
            reason: "quiet".into(),
        },
    );
    assert!(matches!(
        kept,
        Some(Notice::More(MoreNotice::Toast {
            shown: ToastShown::Dropped,
            ..
        }))
    ));
    let as_is = answer_more_hook(
        GATE,
        HookKind::ToastPreShow,
        HookSubject::Toast(pending),
        HookOutcome::Unchanged,
    );
    assert!(matches!(
        as_is,
        Some(Notice::More(MoreNotice::Toast {
            shown: ToastShown::AsIs,
            ..
        }))
    ));
}
