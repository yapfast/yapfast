use super::*;

/// A manifest for a plugin that intercepts sends, keeps storage and listens
/// to typing.
pub(super) const HOOK_MANIFEST: &str = r#"{"api":1,"id":"com.example.hook","name":"Hook","version":"1.0.0",
        "wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.intercept","storage","messages.read"]},
        "activation":{"on":["event:typing"]}}"#;

/// A manifest that may read what the application knows.
pub(super) const READ_MANIFEST: &str = r#"{"api":1,"id":"com.example.reader","name":"Reader",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["messages.read","people.read","servers.read"]}}"#;

/// A plugin that draws in the interface and needs no capability for it.
pub(super) const PAINTER_MANIFEST: &str = r#"{"api":1,"id":"com.example.painter","name":"Painter",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]}}"#;

/// One `ui.set_slot` call, as the helper hands one over.
pub(super) fn slot_call(slot: &str, tree: serde_json::Value) -> HostCall {
    HostCall::new(
        call::method::UI_SET_SLOT,
        serde_json::json!({ "slot": slot, "tree": tree }),
    )
    .expect("a call")
}

/// The tree of one text cell.
pub(super) fn text_tree(text: &str) -> serde_json::Value {
    serde_json::json!({ "rows": [{ "cells": [{ "text": text }] }] })
}

pub(super) const UPLOAD_MANIFEST: &str = r#"{"api":1,"id":"com.example.upload","name":"Upload","version":"1.0.0",
        "wasm":"plugin.wasm",
        "permissions":{"capabilities":["uploads.intercept"]}}"#;

/// The reply a chain sends for the request it was handed: the helper's own
/// frame id is the one the parent is waiting under.
pub(super) fn hook_done(id: u64, outcome: HookOutcome, by: Option<PluginId>) -> Frame {
    Frame::new(
        FrameKind::Reply,
        id,
        serde_json::to_vec(&FromHelper::HookDone {
            outcome,
            failures: Vec::new(),
            by,
        })
        .expect("it serializes"),
    )
}

/// Asks one plugin what it draws under a message, and answers the frames the
/// helper would write, so a test can get at the reply's id.
pub(super) fn decorate_ask(
    session: &mut Session,
    shared: &Arc<Shared>,
    written: &std::sync::mpsc::Receiver<Frame>,
    plugin: &PluginId,
) -> u64 {
    runtime().block_on(session.on_command(
        shared,
        Request::Decorate {
            plugin: plugin.clone(),
            request: yapfast_plugin_api::message::DecorateRequest {
                room: "room-1".to_owned(),
                message: "message-1".to_owned(),
                author: "person-1".to_owned(),
                body: "hi".to_owned(),
                own: false,
                pinned: false,
                stickers: Vec::new(),
                ..Default::default()
            },
        },
    ));
    let activate = next_frame(written);
    assert!(matches!(message(&activate), ToHelper::Activate { .. }));
    let ask = next_frame(written);
    assert!(matches!(message(&ask), ToHelper::Decorate { .. },));
    ask.id
}

/// A manifest that declares `capabilities` and nothing else.
pub(super) fn action_manifest(capabilities: &[&str]) -> String {
    let declared: Vec<String> = capabilities
        .iter()
        .map(|capability| format!("\"{capability}\""))
        .collect();
    format!(
        r#"{{"api":1,"id":"com.example.actions","name":"Actions","version":"1.0.0",
                "wasm":"plugin.wasm",
                "permissions":{{"capabilities":[{}]}}}}"#,
        declared.join(",")
    )
}

/// Runs one held hook through a session and answers it as the helper would,
/// returning the notice the bridge announced, if any.
pub(super) fn answer_hook(
    manifest: &str,
    hook: HookKind,
    subject: HookSubject,
    switcher: Option<SwitcherPending>,
    answer: HookOutcome,
) -> Option<Notice> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), manifest, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let body = match &subject {
        HookSubject::Link(link) => link.url.clone(),
        _ => String::new(),
    };
    let held = HeldSend {
        id: 21,
        draft: Draft {
            room: String::new(),
            body,
            reply_to: None,
            attachments: Vec::new(),
            reply_ping: None,
        },
        hook,
        chain: vec![plugin.clone()],
        deadline: Instant::now() + Duration::from_millis(500),
        switcher,
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(HookRequest { hook, subject }),
        },
    ));
    let _activate = next_frame(&written);
    let frame = next_frame(&written);
    assert!(
        session
            .on_frame(&shared, hook_done(frame.id, answer, Some(plugin)))
            .is_none()
    );
    notices.recv_timeout(Duration::from_millis(300)).ok()
}

pub(super) fn ask_app(
    shared: &Arc<Shared>,
    plugin: &PluginId,
    method: &str,
    payload: serde_json::Value,
) -> HostReturn {
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload,
    };
    runtime().block_on(async { session.on_call(shared, 9, plugin.clone(), call) });
    match written.recv_timeout(Duration::from_millis(100)) {
        Ok(frame) => returned(&frame).1,
        Err(_) => HostReturn::Pending {
            tag: "waiting".into(),
        },
    }
}

pub(super) fn answer_more_hook(
    manifest: &str,
    hook: HookKind,
    subject: HookSubject,
    answer: HookOutcome,
) -> Option<Notice> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), manifest, b"not a real module");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let held = HeldSend {
        id: 21,
        draft: Draft {
            room: String::new(),
            body: String::new(),
            reply_to: None,
            attachments: Vec::new(),
            reply_ping: None,
        },
        hook,
        chain: vec![plugin.clone()],
        deadline: Instant::now() + Duration::from_millis(500),
        switcher: None,
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Hook {
            held,
            request: Box::new(HookRequest { hook, subject }),
        },
    ));
    let _activate = next_frame(&written);
    let frame = next_frame(&written);
    assert!(
        session
            .on_frame(&shared, hook_done(frame.id, answer, Some(plugin)))
            .is_none()
    );
    notices.recv_timeout(Duration::from_millis(300)).ok()
}

/// A call as the helper hands it over, and the answer the session wrote, or
/// `pending` when it handed the call to the application or held it.
pub(super) fn ask_now(
    shared: &Arc<Shared>,
    plugin: &PluginId,
    method: &str,
    payload: serde_json::Value,
) -> HostReturn {
    let (_session_directory, mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload,
    };
    runtime().block_on(async { session.on_call(shared, 9, plugin.clone(), call) });
    match written.recv_timeout(Duration::from_millis(100)) {
        Ok(frame) => returned(&frame).1,
        Err(_) => HostReturn::Pending {
            tag: "handed or held".into(),
        },
    }
}

/// What the session told the application since the last look: the calls it
/// handed over, and the capabilities it asked the person about.
pub(super) fn told(notices: &std::sync::mpsc::Receiver<Notice>) -> (Vec<AppCall>, Vec<Capability>) {
    let (mut calls, mut asked) = (Vec::new(), Vec::new());
    for notice in notices.try_iter() {
        match notice {
            Notice::Call { request, .. } => calls.push(request),
            Notice::Powerful { capability, .. } => asked.push(capability),
            _ => {}
        }
    }
    (calls, asked)
}

pub(super) fn refused_for(answer: &HostReturn, needs: &str) {
    let HostReturn::Denied { reason } = answer else {
        panic!("should be refused for want of `{needs}`: {answer:?}");
    };
    assert!(reason.contains(needs), "{reason}");
}

/// A plugin carrying a sound and a picture, declaring `capabilities`, written
/// into the store the way an install writes it, assets beside the module.
pub(super) fn installed_with_assets(directory: &Path, capabilities: &[&str]) -> PluginId {
    let declared: Vec<String> = capabilities
        .iter()
        .map(|capability| format!("\"{capability}\""))
        .collect();
    let manifest = format!(
        r#"{{"api":1,"id":"com.example.showcase","name":"Showcase","version":"1.0.0",
            "wasm":"plugin.wasm","assets":{{"beep":"beep.wav","logo":"logo.png"}},
            "activation":{{"on":["decorate"]}},
            "permissions":{{"capabilities":[{}]}}}}"#,
        declared.join(",")
    );
    let plugin = installed(directory, &manifest, b"not a real module");
    let lock: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(directory.join("plugins").join("lock.json")).expect("a lock"),
    )
    .expect("a lock file");
    let sha = lock["plugins"][plugin.as_str()]["wasm_sha256"]
        .as_str()
        .expect("its digest")
        .to_owned();
    let assets = directory
        .join("plugins")
        .join("store")
        .join(sha)
        .join("assets");
    std::fs::create_dir_all(&assets).expect("an assets directory");
    std::fs::write(assets.join("beep"), BEEP).expect("a sound");
    std::fs::write(assets.join("logo"), LOGO).expect("a picture");
    plugin
}

pub(super) const BEEP: &[u8] = b"RIFF\0\0\0\0WAVEfmt a sound";

pub(super) const LOGO: &[u8] = b"\x89PNG\r\n\x1a\na picture";
