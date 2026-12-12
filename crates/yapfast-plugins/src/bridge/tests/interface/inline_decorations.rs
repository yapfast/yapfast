use super::*;

/// Answers one decoration with a line and marks, and says what reached the
/// interface.
fn decorated_with(capabilities: &[&str], annotation: serde_json::Value) -> Option<slots::Output> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed_with_assets(directory.path(), capabilities);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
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
    let version = decorate_cache::version_key("1.0.0", None);
    assert_eq!(
        shared.decorated().look(&plugin, version, &row),
        decorate_cache::Look::Ask
    );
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
                annotation: Some(annotation),
                marks: Some(serde_json::json!([{ "text": "hi", "style": "bold" }])),
                author: None,
                pictures: Some(serde_json::json!([{ "src": "emoji:12", "text": "hi" }])),
                tooltips: Some(serde_json::json!([{ "mention": "7", "text": "Ada" }])),
                emoji: Some(serde_json::json!([{ "emoji": ":kekw:", "with": "lol" }])),
                replace: None,
                reactions: None,
                hide_links: None,
                sticker_links: None,
            })
            .expect("it serializes"),
        ),
    );
    let drawn = match notices.recv_timeout(Duration::from_millis(200)) {
        Ok(Notice::Slot(output)) => Some(output),
        Ok(other) => panic!("a decoration is a slot notice: {other:?}"),
        Err(_) => None,
    };
    // The answer is kept, so the row coming back asks nobody.
    let kept = shared.decorated().look(&plugin, version, &row);
    assert_eq!(
        kept,
        decorate_cache::Look::Answered(drawn.clone().map(Box::new))
    );
    drawn
}

#[test]
fn a_line_needs_decorate_alone_and_the_marks_need_messages_read() {
    let line = serde_json::json!({ "text": "hello, translated" });
    // The line is the plugin's own words under the row and draws without
    // `messages.read`; what styles the text's words doesn't.
    let Some(slots::Output::Decorate { inline, .. }) = decorated_with(&[], line.clone()) else {
        panic!("the line draws without `messages.read`");
    };
    assert_eq!(
        inline.annotation.map(|line| line.text).as_deref(),
        Some("hello, translated")
    );
    assert!(
        inline.marks.is_empty()
            && inline.pictures.is_empty()
            && inline.tooltips.is_empty()
            && inline.emoji.is_empty(),
        "without `messages.read` nothing styles the words"
    );
    let Some(slots::Output::Decorate { plugin, inline, .. }) =
        decorated_with(&["messages.read"], line)
    else {
        panic!("with it, the line and the marks are drawn");
    };
    assert_eq!(plugin, "com.example.showcase", "named by its plugin");
    assert_eq!(
        inline.annotation.map(|line| line.text).as_deref(),
        Some("hello, translated")
    );
    assert_eq!(inline.marks.len(), 1);
    assert_eq!(inline.pictures.len(), 1, "a picture beside the words");
    assert_eq!(inline.tooltips[0].text, "Ada");
    assert_eq!(inline.emoji[0].with.as_deref(), Some("lol"));
}

#[test]
fn a_line_that_doesn_t_check_out_is_dropped_and_the_marks_stand() {
    let Some(slots::Output::Decorate { inline, .. }) = decorated_with(
        &["messages.read"],
        serde_json::json!({ "text": "official notice", "tone": "danger" }),
    ) else {
        panic!("the marks still draw");
    };
    assert!(inline.annotation.is_none(), "Yapfast's own tone is refused");
    assert_eq!(inline.marks.len(), 1);
}

/// A plugin that decorates messages and declares nothing else.
const DECORATOR: &str = r#"{"api":1,"id":"com.example.chips","name":"Chips","version":"1.0.0",
    "wasm":"plugin.wasm","activation":{"on":["decorate"]},"permissions":{"capabilities":[]}}"#;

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
