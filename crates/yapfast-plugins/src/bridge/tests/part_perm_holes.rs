//! Holes a review found, each closed: `ui.mark_place` showing a picture from
//! any host.
//!
//! The manifests and payloads are written as JSON, so each test reads the
//! same against the build before the fix, where it fails.

use super::*;
use crate::places::PlaceKind;

/// A place's picture from the web is Discord's CDN, or a host the manifest
/// lists with `images.web`, as its doc says and an image cell's is.
#[test]
fn a_place_picture_from_the_web_needs_images_web_and_a_listed_host() {
    const RENAMER: &str = r#"{"api":1,"id":"com.example.renamer","name":"Renamer",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    const PICTURES: &str = r#"{"api":1,"id":"com.example.pictures","name":"Pictures",
        "version":"1.0.0","wasm":"plugin.wasm",
        "permissions":{"capabilities":["ui.modify","images.web"],
            "network":["i.example.com"]}}"#;
    let mark = |icon: &str| {
        HostCall::new(
            call::method::UI_MARK_PLACE,
            serde_json::json!({ "place": "server", "id": "discord:1", "icon": icon }),
        )
        .expect("a call")
    };
    let directory = tempfile::tempdir().expect("a temporary directory");
    let [renamer, pictures]: [PluginId; 2] = install_all(directory.path(), &[RENAMER, PICTURES])
        .try_into()
        .expect("two plugins");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (_session_directory, mut session, _written, _inbound) = session_stub();
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));

    let cdn = "https://cdn.discordapp.com/icons/1/a.png";
    assert_eq!(session.answer(&shared, &renamer, mark(cdn)), yes);
    let tracker = "https://tracker.example/pixel.png?who=me";
    let answer = session.answer(&shared, &renamer, mark(tracker));
    assert!(
        matches!(&answer, HostReturn::Error { message } if message.contains("images.web")),
        "{answer:?}"
    );

    let listed = "https://i.example.com/folder.png";
    assert_eq!(session.answer(&shared, &pictures, mark(listed)), yes);
    let answer = session.answer(&shared, &pictures, mark(tracker));
    assert!(
        matches!(&answer, HostReturn::Error { message } if message.contains("tracker.example")),
        "{answer:?}"
    );
    assert_eq!(session.answer(&shared, &pictures, mark(cdn)), yes);

    session.paint(&shared, Instant::now());
    let icons: Vec<String> = notices
        .try_iter()
        .filter_map(|notice| match notice {
            Notice::Slot(slots::Output::MarkPlace {
                kind: PlaceKind::Server,
                mark: Some(mark),
                ..
            }) => mark.icon,
            _ => None,
        })
        .collect();
    assert!(
        !icons.iter().any(|icon| icon.contains("tracker.example")),
        "{icons:?}"
    );
}
