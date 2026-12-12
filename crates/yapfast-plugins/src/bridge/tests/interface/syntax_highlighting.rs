use super::*;

/// A plugin that colours code blocks, which needs `messages.read`.
pub(super) const COLOURER_MANIFEST: &str = r#"{"api":1,"id":"com.example.colourer","name":"Colour",
        "version":"1.0.0","wasm":"plugin.wasm",
        "activation":{"on":["code"]},
        "permissions":{"capabilities":["messages.read"]}}"#;

#[test]
fn a_code_block_is_asked_about_by_its_hash_and_comes_back_coloured() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), COLOURER_MANIFEST, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();

    let text = "let x = 1;";
    let block = crate::code_block::hash(Some("rust"), text);
    let request = yapfast_plugin_api::code::CodeBlockRequest {
        block: block.clone(),
        language: Some("rust".to_owned()),
        text: text.to_owned(),
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::CodeBlock {
            plugin: plugin.clone(),
            request: request.clone(),
        },
    ));

    let activate = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { plugin: started, .. } if started == plugin
    ));
    let ask = next_frame(&written);
    let ToHelper::CodeBlock {
        plugin: asked,
        request: sent,
    } = message(&ask)
    else {
        panic!("the second frame is the code block");
    };
    assert_eq!(asked, plugin);
    assert_eq!(
        sent, request,
        "the block travels with its hash and language"
    );

    let spans = vec![
        yapfast_plugin_api::code::Span::new("let", yapfast_plugin_api::code::Tone::Keyword),
        yapfast_plugin_api::code::Span::new(" x = 1;", yapfast_plugin_api::code::Tone::Plain),
    ];
    assert!(
        session
            .on_frame(
                &shared,
                Frame::new(
                    FrameKind::Report,
                    ask.id,
                    serde_json::to_vec(&FromHelper::CodeBlock {
                        plugin: plugin.clone(),
                        block: block.clone(),
                        spans: Some(spans.clone()),
                    })
                    .expect("it serializes"),
                ),
            )
            .is_none()
    );
    let notice = notices
        .recv_timeout(Duration::from_secs(2))
        .expect("a notice");
    let Notice::CodeBlock {
        plugin: coloured_by,
        block: coloured,
        rank,
        spans: answered,
    } = notice
    else {
        panic!("colours for a block are their own notice: {notice:?}");
    };
    assert_eq!(coloured_by, plugin);
    assert_eq!(coloured, block);
    assert_eq!(rank, 0);
    assert_eq!(answered, Some(spans));
}
