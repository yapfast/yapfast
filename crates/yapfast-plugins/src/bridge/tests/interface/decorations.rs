use super::*;

/// A plugin that draws under messages on screen.
const DECORATOR_MANIFEST: &str = r#"{"api":1,"id":"com.example.decorator","name":"Decorator",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["decorate"]},
        "permissions":{"capabilities":[]}}"#;

/// A plugin that draws under messages and may hide them, which needs
/// `messages.filter` for the hiding half.
const FILTER_MANIFEST: &str = r#"{"api":1,"id":"com.example.filter","name":"Filter",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["decorate"]},
        "permissions":{"capabilities":["messages.filter"]}}"#;

fn answer_decorated(
    session: &mut Session,
    shared: &Arc<Shared>,
    ask: u64,
    plugin: &PluginId,
    tree: Option<serde_json::Value>,
    hide: bool,
    hide_media: bool,
) {
    assert!(
        session
            .on_frame(
                shared,
                Frame::new(
                    FrameKind::Report,
                    ask,
                    serde_json::to_vec(&FromHelper::Decorated {
                        plugin: plugin.clone(),
                        message: "message-1".to_owned(),
                        tree,
                        hide,
                        hide_media,
                        blur_media: false,
                        blur_label: String::new(),
                        collapse: false,
                        hide_embeds: false,
                        annotation: None,
                        marks: None,
                        author: None,
                        pictures: None,
                        tooltips: None,
                        emoji: None,
                        replace: None,
                        reactions: None,
                        hide_links: None,
                        sticker_links: None,
                    })
                    .expect("it serializes"),
                ),
            )
            .is_none()
    );
}

#[test]
fn a_decorator_is_asked_about_the_rows_on_screen_and_answers_with_a_tree() {
    let (_directory, plugin, shared, notices) = setup(DECORATOR_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    let row = yapfast_plugin_api::message::DecorateRequest {
        room: "room-1".to_owned(),
        message: "message-1".to_owned(),
        author: "person-1".to_owned(),
        body: "hi".to_owned(),
        own: false,
        pinned: false,
        stickers: Vec::new(),
        ..Default::default()
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Decorate {
            plugin: plugin.clone(),
            request: row.clone(),
        },
    ));

    // The instance comes up first, then the decoration is asked for.
    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { plugin: started, .. } if started == plugin
    ));
    let ask = next_frame(&written);
    let ToHelper::Decorate {
        plugin: asked,
        request,
    } = message(&ask)
    else {
        panic!("the second frame is the decoration");
    };
    assert_eq!(asked, plugin);
    assert_eq!(request, row, "the row travels as the plugin reads it");

    let tree = serde_json::json!({ "rows": [
            { "cells": [{ "kind": "text", "text": "Decorated" }] }
        ] });
    answer_decorated(
        &mut session,
        &shared,
        ask.id,
        &plugin,
        Some(tree),
        false,
        false,
    );
    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("a notice");
    let Notice::Slot(slots::Output::Decorate {
        plugin: drawn_by,
        message: drawn_for,
        tree: some,
        hide,
        ..
    }) = notice
    else {
        panic!("a decoration is a slot notice: {notice:?}");
    };
    assert_eq!(drawn_by, plugin.to_string());
    assert_eq!(drawn_for, "message-1");
    assert!(some.is_some(), "the tree arrives as the plugin drew it");
    assert!(hide.none(), "a plugin that hid nothing hid nothing");
}

#[test]
fn a_decoration_that_doesnt_check_out_draws_nothing() {
    let (_directory, plugin, shared, notices) = setup(DECORATOR_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    let ask = decorate_ask(&mut session, &shared, &written, &plugin);
    // A button with no id is what the widget set refuses: it could not
    // report a click, and the row would look interactive and do nothing.
    let tree = serde_json::json!({ "rows": [
            { "cells": [{ "kind": "button", "text": "No id" }] }
        ] });
    answer_decorated(
        &mut session,
        &shared,
        ask,
        &plugin,
        Some(tree),
        false,
        false,
    );
    assert!(
        notices.try_recv().is_err(),
        "a tree Yapfast refuses draws nothing at all"
    );
}

#[test]
fn hiding_a_row_and_its_media_requires_messages_filter() {
    for manifest in [DECORATOR_MANIFEST, FILTER_MANIFEST] {
        let (_directory, plugin, shared, notices) = setup(manifest);
        let (mut session, written, _inbound) = session_stub();
        let ask = decorate_ask(&mut session, &shared, &written, &plugin);
        answer_decorated(&mut session, &shared, ask, &plugin, None, true, true);
        if manifest == DECORATOR_MANIFEST {
            assert!(
                notices.try_recv().is_err(),
                "a hide without messages.filter hides nothing"
            );
            continue;
        }
        let Notice::Slot(slots::Output::Decorate { hide, tree, .. }) =
            notices.try_recv().expect("a decoration")
        else {
            panic!("a hide is a decoration");
        };
        assert!(hide.row && hide.media);
        assert_eq!(tree, None);
    }
}

/// What the person did with something a plugin drew reaches that plugin.
///
/// The row was drawn from the manifest, so the click had somewhere to happen;
/// this is the other half, which for a while was a log line: the session turns
/// the interface's `Input` into a request the helper answers with `yf_input`.
/// Nothing comes back, so there is no answer to wait for — only the frame that
/// says it was handed over.
#[test]
fn a_click_reaches_the_plugin_that_drew_the_row() {
    let (_directory, plugin, shared, _notices) = setup(PAINTER_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    runtime().block_on(session.on_command(
        &shared,
        Request::Input {
            plugin: plugin.clone(),
            input: yapfast_plugin_api::message::InputEvent::Menu {
                action: "wave".to_owned(),
                target: "person-1".to_owned(),
                room: None,
                emoji: None,
            },
        },
    ));

    // The plugin is activated first, as anything addressed to it is, and then
    // the input goes: no id, because nothing answers it.
    assert!(matches!(
        message(&next_frame(&written)),
        ToHelper::Activate { .. }
    ));
    let handed = next_frame(&written);
    let ToHelper::Input { plugin: to, input } = message(&handed) else {
        panic!("an input is its own message");
    };
    assert_eq!(to, plugin);
    assert_eq!(
        input,
        yapfast_plugin_api::message::InputEvent::Menu {
            action: "wave".to_owned(),
            target: "person-1".to_owned(),
            room: None,
            emoji: None,
        }
    );
    assert_eq!(handed.kind, FrameKind::Request);
    assert_eq!(handed.id, 0, "nothing answers an input");
}

/// Asked again (a setting changed, `ui.redecorate`), a plugin that now draws
/// nothing on a row takes back what it drew there: the empty answer reaches
/// the interface, and the row's decoration goes.
#[test]
fn a_decoration_the_plugin_takes_back_leaves_the_row() {
    let (_directory, plugin, shared, notices) = setup(FILTER_MANIFEST);
    let mut session = session_stub().0;
    let said = || crate::bridge::session_decorate::Said {
        blur_label: String::new(),
        annotation: None,
        marks: None,
        author: None,
        pictures: None,
        tooltips: None,
        emoji: None,
        replace: None,
        reactions: None,
        hide_links: None,
        sticker_links: None,
    };
    let hidden = slots::Hidden {
        row: true,
        ..slots::Hidden::default()
    };
    session.on_decorated(&shared, &plugin, "message-1", None, hidden, said());
    session.on_decorated(
        &shared,
        &plugin,
        "message-1",
        None,
        slots::Hidden::default(),
        said(),
    );
    session.paint(&shared, Instant::now());
    let outputs: Vec<slots::Output> = notices
        .try_iter()
        .filter_map(|notice| match notice {
            Notice::Slot(output @ slots::Output::Decorate { .. }) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(
        outputs.len(),
        2,
        "the hide, then the empty answer: {outputs:?}"
    );

    // As the interface applies them: hidden, then shown again.
    let mut drawn = slots::Slots::new(vec![crate::ui::PluginName {
        id: plugin.to_string(),
        name: "Filter".into(),
    }]);
    let mut applied = outputs.into_iter();
    drawn.apply(applied.next().expect("the hide"));
    assert!(drawn.hidden("message-1").row, "hidden at first");
    drawn.apply(applied.next().expect("the empty answer"));
    assert!(
        drawn.hidden("message-1").none(),
        "shown again once taken back"
    );
    assert_eq!(drawn.all_decorations().count(), 0);

    // A row it never drew on stays quiet when it answers nothing.
    session.on_decorated(
        &shared,
        &plugin,
        "message-2",
        None,
        slots::Hidden::default(),
        said(),
    );
    assert!(
        notices.try_recv().is_err(),
        "nothing to take back, nothing announced"
    );
}

#[test]
fn replacing_words_and_hiding_link_previews_require_messages_filter() {
    for (capabilities, kept) in [
        (r#"["messages.read"]"#, false),
        (r#"["messages.read","messages.filter"]"#, true),
    ] {
        let (_directory, plugin, shared, notices) = setup(&format!(
            r#"{{"api":1,"id":"com.example.clean","name":"Clean","version":"1.0.0",
            "wasm":"plugin.wasm","activation":{{"on":["decorate"]}},
            "permissions":{{"capabilities":{capabilities}}}}}"#
        ));
        let mut session = session_stub().0;
        session.on_decorated(
            &shared,
            &plugin,
            "message-1",
            None,
            slots::Hidden::default(),
            crate::bridge::session_decorate::Said {
                blur_label: String::new(),
                annotation: None,
                marks: None,
                author: None,
                pictures: None,
                tooltips: None,
                emoji: None,
                replace: Some(serde_json::json!([{ "from": "teh", "to": "the" }])),
                reactions: None,
                hide_links: Some(serde_json::json!([
                    "https://cdn.discordapp.com/emojis/1.webp?size=48&name=pog"
                ])),
                sticker_links: Some(serde_json::json!(["not a link"])),
            },
        );
        session.paint(&shared, Instant::now());
        let inline = notices.try_iter().find_map(|notice| match notice {
            Notice::Slot(slots::Output::Decorate { inline, .. }) => Some(inline),
            _ => None,
        });
        let (replaced, hidden, stickers) = inline
            .map(|i| (i.replace.len(), i.hide_links.len(), i.sticker_links.len()))
            .unwrap_or_default();
        assert_eq!(replaced, usize::from(kept), "{capabilities}");
        assert_eq!(hidden, usize::from(kept), "{capabilities}");
        assert_eq!(stickers, 0, "a link that isn't a web address is refused");
    }
}
