use super::*;

#[test]
fn a_slot_is_drawn_once_a_frame_and_a_slot_that_isnt_there_is_refused() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), PAINTER_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let now = Instant::now();

    // A slot this build doesn't have, and the message slot, are refused with
    // a sentence that says what to use instead: a plugin's author reads it.
    let answer = session.answer(
        &shared,
        &plugin,
        slot_call("panel", serde_json::json!({ "rows": [] })),
    );
    let HostReturn::Denied { reason } = answer else {
        panic!("a slot that isn't there is refused");
    };
    assert!(reason.contains("no slot called `panel`"), "{reason}");
    assert!(reason.contains("banner"), "{reason}");
    let answer = session.answer(
        &shared,
        &plugin,
        slot_call("message", serde_json::json!({ "rows": [] })),
    );
    let HostReturn::Denied { reason } = answer else {
        panic!("the message slot is refused");
    };
    assert!(reason.contains("message.decorate"), "{reason}");

    // Three drawings of one slot are one frame, and it carries the last.
    for text in ["first", "second", "third"] {
        let answer = session.answer(&shared, &plugin, slot_call("banner", text_tree(text)));
        assert_eq!(answer, answered(SlotDrawn::yes()));
    }
    assert!(
        notices.try_recv().is_err(),
        "nothing is drawn before its frame"
    );
    session.paint(&shared, now);
    let Notice::Slot(slots::Output::SetSlot { slot, tree, .. }) =
        notices.recv().expect("the frame's drawing")
    else {
        panic!("a slot's tree");
    };
    assert_eq!(slot, Slot::Banner);
    assert_eq!(tree.rows[0].cells[0].text, "third", "the last one wins");
    assert!(notices.try_recv().is_err(), "one frame, one drawing");

    // A tree over the cap is refused, and nothing is drawn.
    let rows: Vec<serde_json::Value> = (0..65)
        .map(|_| serde_json::json!({ "cells": [] }))
        .collect();
    let answer = session.answer(
        &shared,
        &plugin,
        slot_call("toast", serde_json::json!({ "rows": rows })),
    );
    let HostReturn::Denied { reason } = answer else {
        panic!("a tree over the cap is refused");
    };
    assert!(reason.contains("over 64"), "{reason}");
    session.paint(&shared, now + PAINT_PERIOD);
    assert!(notices.try_recv().is_err(), "a refused tree draws nothing");
}

#[test]
fn a_line_is_drawn_in_the_banner_or_the_toast_and_an_empty_one_is_an_error() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), PAINTER_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();

    let empty = HostCall::new(
        call::method::UI_NOTICE,
        Line {
            text: "  ".into(),
            ..Line::default()
        },
    )
    .expect("a call");
    assert!(matches!(
        session.answer(&shared, &plugin, empty),
        HostReturn::Error { .. }
    ));

    let notice = HostCall::new(
        call::method::UI_NOTICE,
        Line {
            text: "**hi** there".into(),
            ..Line::default()
        },
    )
    .expect("a call");
    assert_eq!(
        session.answer(&shared, &plugin, notice),
        answered(SlotDrawn::yes())
    );
    let roomy = HostCall::new(
        call::method::UI_NOTICE,
        Line {
            text: "hi".into(),
            room: Some("dm".into()),
            ..Line::default()
        },
    )
    .expect("a call");
    assert!(
        matches!(
            session.answer(&shared, &plugin, roomy),
            HostReturn::Error { .. }
        ),
        "a notice takes no room"
    );
    let toast = |text: &str, key: Option<&str>| {
        HostCall::new(
            call::method::UI_TOAST,
            Line {
                text: text.into(),
                icon: Some("check".into()),
                id: Some("t1".into()),
                title: Some("Ann".into()),
                key: key.map(str::to_owned),
                timeout_ms: Some(10_000_000),
                ..Line::default()
            },
        )
        .expect("a call")
    };
    for (text, key) in [
        ("done", None),
        ("again", None),
        ("one", Some("k")),
        ("two", Some("k")),
    ] {
        assert_eq!(
            session.answer(&shared, &plugin, toast(text, key)),
            answered(SlotDrawn::yes())
        );
    }
    let titled = HostCall::new(
        call::method::UI_NOTICE,
        Line {
            text: "hi".into(),
            title: Some("a toast's".into()),
            ..Line::default()
        },
    )
    .expect("a call");
    assert!(
        matches!(
            session.answer(&shared, &plugin, titled),
            HostReturn::Error { .. }
        ),
        "a notice takes none of a toast's fields"
    );
    session.paint(&shared, Instant::now());
    let drawn: Vec<(Slot, crate::ui::Tree)> = std::iter::from_fn(|| notices.try_recv().ok())
        .filter_map(|notice| match notice {
            Notice::Slot(slots::Output::SetSlot { slot, tree, .. }) => Some((slot, tree)),
            _ => None,
        })
        .collect();
    // The notice, then a toast each, the keyed one once, as it was last.
    let toasts: Vec<(&str, &str)> = drawn
        .iter()
        .filter(|(slot, _)| *slot == Slot::Toast)
        .map(|(_, tree)| {
            (
                tree.subject.as_deref().unwrap_or_default(),
                tree.rows[0].cells[0].text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        toasts,
        [("n:1", "done"), ("n:2", "again"), ("key:k", "two")]
    );
    let (slot, tree) = &drawn[1];
    assert_eq!(*slot, Slot::Toast);
    let card = tree.toast.as_deref().expect("a toast's card");
    assert_eq!((card.title.as_str(), card.icon.as_str()), ("Ann", "check"));
    assert_eq!(card.timeout_ms, Some(Line::LONGEST_MS), "a minute at most");
    let click = crate::ui::Click {
        room: None,
        id: "t1".into(),
        message: None,
    };
    assert_eq!(tree.click.as_deref(), Some(&click));
    assert!(drawn[0].1.click.is_none(), "a notice takes no click");
}

#[test]
fn a_tree_is_drawn_as_a_part_its_manifest_names() {
    const NAMING: &str = r#"{"api":1,"id":"com.example.painter","name":"Painter",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]},
        "parts":[{"name":"digest","slot":"banner"},{"name":"ask","slot":"dialog"}]}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), NAMING, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();

    let named = |slot: &str, part: Option<&str>| {
        HostCall::new(
            call::method::UI_SET_SLOT,
            SetSlot {
                slot: slot.to_owned(),
                tree: text_tree("hi"),
                part: part.map(str::to_owned),
                person: None,
            },
        )
        .expect("a call")
    };
    assert_eq!(
        session.answer(&shared, &plugin, named("banner", None)),
        answered(SlotDrawn::yes())
    );
    assert_eq!(
        session.answer(&shared, &plugin, named("dialog", Some("ask"))),
        answered(SlotDrawn::yes())
    );
    for (slot, part) in [("toast", "digest"), ("banner", "nothing")] {
        assert!(
            matches!(
                session.answer(&shared, &plugin, named(slot, Some(part))),
                HostReturn::Denied { .. }
            ),
            "{part} in {slot} isn't a part the manifest gives that slot"
        );
    }
    let line = HostCall::new(
        call::method::UI_TOAST,
        Line {
            text: "done".into(),
            ..Line::default()
        },
    )
    .expect("a call");
    assert_eq!(
        session.answer(&shared, &plugin, line),
        answered(SlotDrawn::yes())
    );
    session.paint(&shared, Instant::now());
    let parts: Vec<(Slot, Option<String>)> = std::iter::from_fn(|| notices.try_recv().ok())
        .filter_map(|notice| match notice {
            Notice::Slot(slots::Output::SetSlot { slot, tree, .. }) => Some((slot, tree.part)),
            _ => None,
        })
        .collect();
    assert_eq!(
        parts,
        [
            (Slot::Banner, Some("com.example.painter/digest".to_owned())),
            (Slot::Dialog, Some("com.example.painter/ask".to_owned())),
            (Slot::Toast, None),
        ]
    );
}

#[test]
fn a_plugin_draws_at_most_ten_frames_a_second_and_a_quiet_one_wakes_nothing() {
    let now = Instant::now();
    let mut painting = Painting::default();
    let output = |text: &str| slots::Output::SetSlot {
        plugin: "com.example.painter".to_owned(),
        slot: Slot::Banner,
        tree: crate::ui::Tree::parse(&text_tree(text).to_string()).expect("a tree"),
    };

    painting.queue(now, output("one"));
    assert_eq!(painting.due, Some(now), "the first drawing goes at once");
    assert_eq!(painting.take(now).len(), 1);
    assert_eq!(painting.due, None, "nothing waits, so no timer wakes");

    // Drawing again in the same moment waits for the frame window.
    painting.queue(now + Duration::from_millis(1), output("two"));
    assert_eq!(painting.due, Some(now + PAINT_PERIOD));
    painting.queue(now + Duration::from_millis(2), output("three"));
    assert_eq!(painting.drawn.len(), 1, "the last tree for a place wins");
    assert_eq!(
        painting.take(now + PAINT_PERIOD).len(),
        1,
        "ten frames a second, not one per drawing"
    );
}

/// An overlay shows the package's own pictures, at a pace the plugin names, and
/// needs `overlay`.
#[test]
fn an_overlay_is_drawn_from_the_packages_pictures() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.cat","name":"Cat","version":"1.0.0",
            "wasm":"plugin.wasm","assets":{"cat":"cat.png"},
            "permissions":{"capabilities":["overlay"]}}"#,
        b"not a real module",
    );
    let elsewhere = tempfile::tempdir().expect("a temporary directory");
    let quiet = installed(
        elsewhere.path(),
        r#"{"api":1,"id":"com.example.quiet","name":"Quiet","version":"1.0.0",
            "wasm":"plugin.wasm","assets":{"cat":"cat.png"},
            "permissions":{"capabilities":[]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (quiet_wake, _quiet_notices) = notice_channel();
    let quiet_shared = super::shared(elsewhere.path(), quiet_wake);
    let ask_in = |shared: &Arc<Shared>, plugin: &PluginId, payload: serde_json::Value| {
        let (_session_directory, mut session, written, _inbound) = session_stub();
        let call = HostCall {
            method: call::method::OVERLAY_SET.to_owned(),
            payload,
        };
        runtime().block_on(async { session.on_call(shared, 9, plugin.clone(), call) });
        returned(
            &written
                .recv_timeout(Duration::from_secs(2))
                .expect("an answer"),
        )
        .1
    };
    let ask = |plugin: &PluginId, payload: serde_json::Value| ask_in(&shared, plugin, payload);
    let cat = serde_json::json!({ "fps": 12, "sprites": [
        { "id": "neko", "image": "cat", "x": 10.0, "y": 20.0, "crop": [0, 0, 32, 32] }
    ] });
    assert!(matches!(
        ask_in(&quiet_shared, &quiet, cat.clone()),
        HostReturn::Denied { .. }
    ));
    assert_eq!(
        ask(&plugin, cat),
        HostReturn::Ok(serde_json::Value::Bool(true))
    );
    let shown = notices
        .try_iter()
        .find_map(|notice| match notice {
            Notice::Overlay { plugin: by, layer } if by == plugin => layer,
            _ => None,
        })
        .expect("the layer");
    assert_eq!(shown.fps, 12);
    assert_eq!(shown.sprites[0].crop, Some([0, 0, 32, 32]));
    for wrong in [
        serde_json::json!({ "sprites": [{ "id": "a", "image": "dog", "x": 0.0, "y": 0.0 }] }),
        serde_json::json!({ "fps": 61 }),
    ] {
        assert!(
            matches!(ask(&plugin, wrong.clone()), HostReturn::Error { .. }),
            "{wrong}"
        );
    }
}

/// What a plugin that stopped still has in flight (an overlay frame, a toast, a
/// menu row, a decoration, a badge) is dropped, not drawn after the interface
/// cleared it: the cat that stayed on the screen after oneko was turned off.
/// It draws again once the plugin is turned on.
#[test]
fn what_a_stopped_plugin_still_had_in_flight_is_not_drawn() {
    use crate::slots::{Hidden, Output, Slot};
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.cat","name":"Cat","version":"1.0.0",
            "wasm":"plugin.wasm","assets":{"cat":"cat.png"},
            "permissions":{"capabilities":["overlay"]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let tree = || {
        crate::ui::Tree::parse(r#"{ "rows": [{ "cells": [{ "text": "hi" }] }] }"#).expect("a tree")
    };
    let late = |shared: &Arc<Shared>| {
        let layer: call::OverlaySet = serde_json::from_value(serde_json::json!({
            "fps": 12, "sprites": [{ "id": "neko", "image": "cat", "x": 1.0, "y": 2.0 }]
        }))
        .expect("an overlay");
        shared.announce(Notice::Overlay {
            plugin: plugin.clone(),
            layer: Some(layer),
        });
        for slot in [
            Slot::Toast,
            Slot::MenuMessage,
            Slot::Composer,
            Slot::HoverBar,
        ] {
            shared.announce(Notice::Slot(Output::SetSlot {
                plugin: plugin.to_string(),
                slot,
                tree: tree(),
            }));
        }
        shared.announce(Notice::Slot(Output::Decorate {
            plugin: plugin.to_string(),
            message: "m1".to_owned(),
            tree: Some(tree()),
            hide: Hidden::default(),
            inline: Default::default(),
        }));
        shared.announce(Notice::Slot(Output::MemberBadge {
            plugin: plugin.to_string(),
            member: "p1".to_owned(),
            badge: None,
        }));
    };
    let drawn = |notices: &std::sync::mpsc::Receiver<Notice>| {
        notices
            .try_iter()
            .filter(|notice| matches!(notice, Notice::Overlay { .. } | Notice::Slot(_)))
            .count()
    };

    // Running, everything draws.
    late(&shared);
    assert_eq!(drawn(&notices), 7, "a running plugin draws");

    // Turned off: the interface clears it, and the frames still in flight are
    // dropped. Clearing an overlay or a slot is still said.
    shared.announce(Notice::SlotsGone(plugin.clone()));
    late(&shared);
    shared.announce(Notice::Overlay {
        plugin: plugin.clone(),
        layer: None,
    });
    shared.announce(Notice::Slot(Output::ClearSlot {
        plugin: plugin.to_string(),
        slot: Slot::Toast,
        subject: None,
    }));
    let after: Vec<Notice> = notices.try_iter().collect();
    assert!(
        after
            .iter()
            .any(|notice| matches!(notice, Notice::SlotsGone(by) if *by == plugin)),
        "the plugin going is said"
    );
    assert!(
        !after.iter().any(|notice| matches!(
            notice,
            Notice::Overlay { layer: Some(_), .. } | Notice::Slot(_)
        )),
        "nothing it had in flight is drawn: {after:?}"
    );

    // Turned on again, it starts fresh.
    shared.unsilence(&plugin);
    late(&shared);
    assert_eq!(drawn(&notices), 7, "and draws again");
}

/// A plugin that faulted loses what it drew with its instance, and one that is
/// uninstalled too: the interface is told, which is what takes the overlay, the
/// toasts and the rows away.
#[test]
fn a_fault_takes_away_what_the_plugin_drew() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(
        directory.path(),
        r#"{"api":1,"id":"com.example.cat","name":"Cat","version":"1.0.0",
            "wasm":"plugin.wasm","permissions":{"capabilities":["overlay"]}}"#,
        b"not a real module",
    );
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    session.on_fault(
        &shared,
        plugin.clone(),
        yapfast_plugin_api::message::Fault {
            kind: yapfast_plugin_api::message::FaultKind::Trap,
            reason: "it trapped".to_owned(),
        },
    );
    let heard: Vec<Notice> = notices.try_iter().collect();
    assert!(
        heard
            .iter()
            .any(|notice| matches!(notice, Notice::SlotsGone(by) if *by == plugin)),
        "{heard:?}"
    );
}

/// `ui.hide_parts` and `ui.set_colors` need `ui.modify` and take only so
/// many; `ui.colors` is a read anyone makes.
#[test]
fn hiding_parts_and_setting_colours_need_ui_modify_and_reading_colours_does_not() {
    use crate::bridge::more_calls::{self, MoreCall};
    use yapfast_plugin_api::capability::Capability;
    let parse = |method: &str, payload: serde_json::Value| {
        let request = HostCall::new(method, payload).expect("a call");
        more_calls::parse(&request)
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
}
