//! Round 20's calls, answered by the bridge.

use super::*;

/// A plugin that marks rows, and one that may also change Yapfast's lists.
const ROWS: &str = r#"{"api":1,"id":"com.example.rows","name":"Rows","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate"]}}"#;
const ROWS_MODIFY: &str = r#"{"api":1,"id":"com.example.rows","name":"Rows","version":"1.0.0",
    "wasm":"plugin.wasm","permissions":{"capabilities":["channels.decorate","ui.modify"]}}"#;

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
