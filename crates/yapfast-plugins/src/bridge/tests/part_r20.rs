//! Round 20's calls, answered by the bridge.

use super::*;

/// A plugin that marks rows, and one that may also change Yapfast's lists.
const ROWS: &str = r#"{"api":1,"id":"com.example.rows","name":"Rows","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate"]}}"#;
const ROWS_MODIFY: &str = r#"{"api":1,"id":"com.example.rows","name":"Rows","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate","ui.modify"]}}"#;

/// A plugin that decorates messages and declares nothing else.
const DECORATOR: &str = r#"{"api":1,"id":"com.example.chips","name":"Chips","version":"1.0.0",
    "wasm":"plugin.wasm","activation":{"on":["decorate"]},"permissions":{"capabilities":[]}}"#;

fn mark_row(payload: serde_json::Value) -> HostCall {
    HostCall {
        method: call::method::UI_MARK_ROW.to_owned(),
        payload,
    }
}

/// The mark the interface is handed for a `ui.mark_row` call.
fn marked(manifest: &str, payload: serde_json::Value) -> Result<Option<slots::RowMark>, String> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), manifest, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    match session.answer(&shared, &plugin, mark_row(payload)) {
        HostReturn::Denied { reason } | HostReturn::Error { message: reason } => {
            return Err(reason);
        }
        _ => {}
    }
    session.paint(&shared, Instant::now());
    Ok(std::iter::from_fn(|| notices.try_recv().ok())
        .find_map(|notice| match notice {
            Notice::Slot(slots::Output::MarkRow { mark, .. }) => Some(mark),
            _ => None,
        })
        .flatten())
}

/// A row's `colour` and `section` change Yapfast's own list and need
/// `ui.modify`; `muted` is the plugin's own look for the row and doesn't. A
/// colour is `#rrggbb`, a section one line of at most 32 characters.
#[test]
fn a_rows_colour_and_section_need_ui_modify_and_muted_does_not() {
    let room = "discord:1:2";
    let denied = marked(
        ROWS,
        serde_json::json!({ "room": room, "colour": "#ff0000" }),
    );
    assert!(
        denied.as_ref().is_err_and(|why| why.contains("ui.modify")),
        "{denied:?}"
    );
    let denied = marked(ROWS, serde_json::json!({ "room": room, "section": "Work" }));
    assert!(
        denied.as_ref().is_err_and(|why| why.contains("ui.modify")),
        "{denied:?}"
    );
    let muted = marked(ROWS, serde_json::json!({ "room": room, "muted": true }))
        .expect("muted needs only channels.decorate")
        .expect("a mark");
    assert!(muted.muted && muted.colour.is_none());

    let mark = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "colour": "#1E90FF", "section": " Work ", "muted": true }),
    )
    .expect("allowed")
    .expect("a mark");
    assert_eq!(mark.colour, Some(0x1e90ff));
    assert_eq!(mark.section.as_deref(), Some("Work"));
    assert!(mark.muted);

    let bad = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "colour": "red" }),
    );
    assert!(
        bad.as_ref().is_err_and(|why| why.contains("#rrggbb")),
        "{bad:?}"
    );
    let long = "s".repeat(call::MarkRow::SECTION_CHARS + 1);
    let bad = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "section": long }),
    );
    assert!(bad.as_ref().is_err_and(|why| why.contains("32")), "{bad:?}");
    // Nothing at all is the mark taken away.
    assert_eq!(
        marked(
            ROWS_MODIFY,
            serde_json::json!({ "room": room, "muted": false })
        )
        .expect("fine"),
        None
    );
}

/// Hands the bridge a decorator's answer with `reactions`, and returns what
/// the interface was told to draw, if anything.
fn chips_drawn(reactions: serde_json::Value) -> Option<slots::Output> {
    drawn(None, None, Some(reactions))
}

/// What the interface is handed for a decoration answered by a plugin that
/// declared nothing but `decorate`.
fn drawn(
    annotation: Option<serde_json::Value>,
    marks: Option<serde_json::Value>,
    reactions: Option<serde_json::Value>,
) -> Option<slots::Output> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), DECORATOR, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let ask = decorate_ask(&mut session, &shared, &written, &plugin);
    session.on_frame(
        &shared,
        Frame::new(
            FrameKind::Report,
            ask,
            serde_json::to_vec(&FromHelper::Decorated {
                plugin: plugin.clone(),
                message: "message-1".to_owned(),
                tree: None,
                hide: false,
                hide_media: false,
                blur_media: false,
                blur_label: String::new(),
                collapse: false,
                hide_embeds: false,
                annotation,
                marks,
                author: None,
                pictures: None,
                tooltips: None,
                emoji: None,
                replace: None,
                reactions,
                hide_links: None,
                sticker_links: None,
            })
            .expect("it serializes"),
        ),
    );
    match notices.recv_timeout(Duration::from_millis(200)) {
        Ok(Notice::Slot(output)) => Some(output),
        Ok(other) => panic!("a decoration is a slot notice: {other:?}"),
        Err(_) => None,
    }
}

/// A decoration's `annotation` is a line of the plugin's own under the text
/// and takes `decorate` alone (BetterBlockedUsers says "and 2 more blocked
/// messages" having read none of them); `marks` style the text's words and
/// still need `messages.read`.
#[test]
fn an_annotation_needs_no_messages_read_and_marks_do() {
    let output = drawn(
        Some(serde_json::json!({ "text": "and 2 more blocked messages" })),
        Some(serde_json::json!([{ "from": 0, "to": 3, "style": "bold" }])),
        None,
    )
    .expect("a decoration");
    let slots::Output::Decorate { inline, .. } = output else {
        panic!("a decoration, not {output:?}");
    };
    let annotation = inline.annotation.expect("the annotation drawn");
    assert_eq!(annotation.text, "and 2 more blocked messages");
    assert_eq!(annotation.tone, "muted", "the tone it takes unsaid");
    assert!(
        inline.marks.is_empty(),
        "marks without `messages.read` are dropped"
    );
    assert!(
        drawn(Some(serde_json::json!({ "text": "" })), None, None).is_none(),
        "an empty annotation is refused and draws nothing"
    );
}

/// A decoration's `reactions` reaches the interface checked, with no
/// capability beyond `decorate`: what goes on a chip is about who reacted. One
/// wrong chip refuses the list.
#[test]
fn a_decoration_decorates_a_reaction_chip() {
    let refused = chips_drawn(serde_json::json!([
        { "key": "\u{1f44d}", "avatars": ["emoji:12"], "text": "+3" },
        { "key": "bad", "avatars": ["https://example.com/x.png"] }
    ]));
    assert!(refused.is_none(), "{refused:?}");
    let Some(slots::Output::Decorate { inline, .. }) = chips_drawn(serde_json::json!([
        { "key": "\u{1f44d}", "avatars": ["emoji:12"], "text": "+3" }
    ])) else {
        panic!("a chip decoration draws");
    };
    assert_eq!(inline.reactions.len(), 1);
    assert_eq!(inline.reactions[0].text, "+3");
    assert_eq!(
        inline.reactions[0].addresses().collect::<Vec<_>>(),
        ["https://cdn.discordapp.com/emojis/12.webp?size=48"]
    );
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
            if let ToHelper::Hook { chain, request } = message(&frame) {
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
        ..pending.clone()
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
    use super::super::more_calls::{MoreNotice, ToastShown};
    use super::part_r14b::answer_more_hook;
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

/// `ui.hide_parts` and `ui.set_colors` need `ui.modify` and take only so
/// many; `ui.colors` is a read anyone makes.
#[test]
fn hiding_parts_and_setting_colours_need_ui_modify_and_reading_colours_does_not() {
    use super::super::more_calls::{self, MoreCall};
    use yapfast_plugin_api::capability::Capability;
    let parse = |method: &str, payload: serde_json::Value| {
        let request = HostCall::new(method, payload).expect("a call");
        more_calls::parse(method, &request)
    };
    let hide = parse(
        call::method::UI_HIDE_PARTS,
        serde_json::json!({ "parts": ["composer.gif"] }),
    )
    .expect("it parses");
    assert!(matches!(hide, MoreCall::UiHideParts(_)));
    assert_eq!(hide.capability(), Some(Capability::UiModify));
    let too_many: Vec<String> = (0..65).map(|n| format!("part.{n}")).collect();
    assert!(
        parse(
            call::method::UI_HIDE_PARTS,
            serde_json::json!({ "parts": too_many })
        )
        .is_err(),
        "65 parts are refused before the application sees them"
    );
    let colours = parse(
        call::method::UI_SET_COLORS,
        serde_json::json!({ "colors": { "accent": "#7aa2ff" } }),
    )
    .expect("it parses");
    assert_eq!(colours.capability(), Some(Capability::UiModify));
    let too_many: serde_json::Map<String, serde_json::Value> = (0..40)
        .map(|n| (format!("c{n}"), serde_json::Value::String("#000".into())))
        .collect();
    assert!(
        parse(
            call::method::UI_SET_COLORS,
            serde_json::json!({ "colors": too_many })
        )
        .is_err()
    );
    let read = parse(call::method::UI_COLORS, serde_json::json!({})).expect("it parses");
    assert!(matches!(read, MoreCall::UiColors(_)));
    assert_eq!(read.capability(), None);
    for method in [
        call::method::UI_HIDE_PARTS,
        call::method::UI_SET_COLORS,
        call::method::UI_COLORS,
    ] {
        assert!(more_calls::is_method(method));
    }
}

/// A locked dialog (`ui.open_dialog` `lock`) needs `ui.lock`; with it the
/// tree the window gets says so, and a dialog drawn with `ui.set_slot` never
/// locks.
#[test]
fn a_locked_dialog_needs_ui_lock() {
    const LOCKER: &str = r#"{"api":1,"id":"com.example.locker","name":"Locker","version":"1.0.0",
        "wasm":"plugin.wasm","permissions":{"capabilities":["ui.lock"]}}"#;
    let open = |lock: bool| {
        HostCall::new(
            call::method::UI_OPEN_DIALOG,
            OpenDialog {
                tree: text_tree("Enter your passcode"),
                subject: None,
                lock,
            },
        )
        .expect("a call")
    };
    let drawn_lock = |manifest: &str, call: HostCall| -> Result<bool, HostReturn> {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let plugin = installed(directory.path(), manifest, b"not a real module");
        let (wake, notices) = notice_channel();
        let shared = shared(directory.path(), wake);
        let (_session_directory, mut session, _written, _inbound) = session_stub();
        let answer = session.answer(&shared, &plugin, call);
        if answer != answered(SlotDrawn::yes()) {
            return Err(answer);
        }
        session.paint(&shared, Instant::now());
        Ok(std::iter::from_fn(|| notices.try_recv().ok())
            .find_map(|notice| match notice {
                Notice::Slot(slots::Output::SetSlot { tree, .. }) => Some(tree.lock),
                _ => None,
            })
            .expect("the dialog is drawn"))
    };
    let denied = drawn_lock(PAINTER_MANIFEST, open(true));
    assert!(
        denied.as_ref().is_err_and(
            |why| matches!(why, HostReturn::Denied { reason } if reason.contains("ui.lock"))
        ),
        "{denied:?}"
    );
    assert_eq!(drawn_lock(PAINTER_MANIFEST, open(false)), Ok(false));
    assert_eq!(drawn_lock(LOCKER, open(true)), Ok(true));
    let set = HostCall::new(
        call::method::UI_SET_SLOT,
        SetSlot {
            slot: Slot::Dialog.id().to_owned(),
            tree: text_tree("plain"),
            part: None,
            person: None,
        },
    )
    .expect("a call");
    assert_eq!(drawn_lock(LOCKER, set), Ok(false), "a set slot never locks");
}

/// A section's heading takes a colour (`section_colour`, `#rrggbb`), kept on
/// the mark for the window to draw the heading in.
#[test]
fn a_dm_sections_heading_takes_a_colour() {
    let room = "discord:@me:7";
    let mark = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "section": "Work", "section_colour": "#ff8800" }),
    )
    .expect("fine")
    .expect("a mark");
    assert_eq!(mark.section.as_deref(), Some("Work"));
    assert_eq!(mark.section_colour, Some(0xff8800));
    let bad = marked(
        ROWS_MODIFY,
        serde_json::json!({ "room": room, "section": "Work", "section_colour": "orange" }),
    );
    assert!(
        bad.as_ref().is_err_and(|why| why.contains("#rrggbb")),
        "{bad:?}"
    );
}
