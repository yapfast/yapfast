use super::*;
use crate::places::PlaceKind;

const MARKER: &str = r#"{"api":2,"id":"com.example.marker","name":"Marker",
    "version":"1.0.0","script":"plugin.js",
    "rail_items":[{"label":"Friends online","action":"online"}]}"#;

fn mark(payload: serde_json::Value) -> HostCall {
    HostCall::new(call::method::UI_MARK_PLACE, payload).expect("a call")
}

#[test]
fn a_plugin_badges_the_rail_and_needs_ui_modify_to_change_it() {
    let (_directory, plugin, shared, notices) = setup(MARKER);
    let mut session = session_stub().0;

    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let badge = serde_json::json!({
        "place": "server", "id": "discord:1",
        "badges": [{ "text": "3", "tone": "accent" }], "tooltip": "3 online"
    });
    assert_eq!(session.answer(&shared, &plugin, mark(badge)), yes);
    let own = serde_json::json!({ "place": "rail_item", "id": "online", "name": "3 online" });
    assert!(
        matches!(session.answer(&shared, &plugin, mark(own)), HostReturn::Error { message } if message.contains("ui.modify")),
        "a label is a change of Yapfast's list"
    );
    let home_badge = serde_json::json!({ "place": "home", "badges": [{ "text": "…" }] });
    assert_eq!(session.answer(&shared, &plugin, mark(home_badge)), yes);
    for (wrong, why) in [
        (
            serde_json::json!({ "place": "channel", "id": "x" }),
            "no such place",
        ),
        (
            serde_json::json!({ "place": "home", "id": "x" }),
            "home takes no id",
        ),
        (
            serde_json::json!({ "place": "server" }),
            "a server needs its id",
        ),
        (
            serde_json::json!({ "place": "rail_item", "id": "theirs", "badges": [{ "text": "1" }] }),
            "not its rail button",
        ),
        (
            serde_json::json!({ "place": "friend", "id": "p", "badges": [{}] }),
            "an empty badge",
        ),
    ] {
        assert!(
            matches!(
                session.answer(&shared, &plugin, mark(wrong)),
                HostReturn::Error { .. }
            ),
            "{why}"
        );
    }
    let clear = HostCall::new(
        call::method::UI_CLEAR_PLACES,
        serde_json::json!({ "place": "home" }),
    )
    .expect("a call");
    assert_eq!(session.answer(&shared, &plugin, clear), yes);
    session.paint(&shared, Instant::now());
    let outputs: Vec<slots::Output> = notices
        .try_iter()
        .filter_map(|notice| match notice {
            Notice::Slot(output) => Some(output),
            _ => None,
        })
        .collect();
    assert!(outputs.iter().any(|output| matches!(
        output,
        slots::Output::MarkPlace { kind: PlaceKind::Server, id, mark: Some(mark), .. }
            if id == "discord:1" && mark.badges[0].text == "3" && mark.tooltip == "3 online"
    )));
    assert!(outputs.iter().any(|output| matches!(
        output,
        slots::Output::ClearPlaces {
            kind: Some(PlaceKind::Home),
            id: None,
            ..
        }
    )));
}

#[test]
fn with_ui_modify_a_plugin_hides_renames_and_orders() {
    const MODIFIER: &str = r#"{"api":2,"id":"com.example.marker","name":"Marker",
        "version":"1.0.0","script":"plugin.js",
        "permissions":{"capabilities":["ui.modify"]},
        "rail_items":[{"label":"Friends online","action":"online"}]}"#;
    let (_directory, plugin, shared, notices) = setup(MODIFIER);
    let mut session = session_stub().0;
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    for payload in [
        serde_json::json!({ "place": "server", "id": "discord:2", "hidden": true }),
        serde_json::json!({ "place": "folder", "id": "f1", "colour": "#ff0000",
                            "icon": "https://cdn.discordapp.com/icons/1/a.png" }),
        serde_json::json!({ "place": "rail_item", "id": "online", "name": "4 online", "icon": "users" }),
        serde_json::json!({ "place": "friend", "id": "p1", "order": -5 }),
    ] {
        assert_eq!(session.answer(&shared, &plugin, mark(payload)), yes);
    }
    let not_a_picture = serde_json::json!({ "place": "server", "id": "s", "icon": "ftp://x" });
    assert!(matches!(
        session.answer(&shared, &plugin, mark(not_a_picture)),
        HostReturn::Error { .. }
    ));
    session.paint(&shared, Instant::now());
    let marked = notices
        .try_iter()
        .filter(|notice| matches!(notice, Notice::Slot(slots::Output::MarkPlace { .. })))
        .count();
    assert_eq!(marked, 4);
}

#[test]
fn picker_options_need_ui_modify_and_suggestions_need_nothing() {
    let (_directory, plain, shared, notices) = setup(MARKER);
    let mut session = session_stub().0;
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let options = HostCall::new(
        call::method::UI_PICKER_OPTIONS,
        serde_json::json!({ "gif_pick": "insert" }),
    )
    .expect("a call");
    let answer = session.answer(&shared, &plain, options);
    assert!(matches!(answer, HostReturn::Denied { .. }), "{answer:?}");
    let suggest = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_SET_SUGGESTIONS, payload).expect("a call")
    };
    let shrug = serde_json::json!({ "items": [{ "name": "shrug", "insert": "¯\\_(ツ)_/¯", "detail": "a shrug" }] });
    assert_eq!(session.answer(&shared, &plain, suggest(shrug)), yes);
    for wrong in [
        serde_json::json!({ "items": [{ "name": "a", "insert": "x" }] }),
        serde_json::json!({ "items": [{ "name": "two words", "insert": "x" }] }),
        serde_json::json!({ "items": [{ "name": "empty", "insert": "" }] }),
    ] {
        assert!(matches!(
            session.answer(&shared, &plain, suggest(wrong)),
            HostReturn::Error { .. }
        ));
    }
    session.paint(&shared, Instant::now());
    let suggested = notices.try_iter().any(|notice| {
        matches!(notice, Notice::Slot(slots::Output::Pref {
            pref: crate::prefs::Pref::Suggestions(items), ..
        }) if items.len() == 1 && items[0].name == "shrug")
    });
    assert!(suggested);
}

#[test]
fn picker_options_are_checked_and_queued() {
    const PICKY: &str = r#"{"api":2,"id":"com.example.picky","name":"Picky",
        "version":"1.0.0","script":"plugin.js",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    let (_directory, picky, shared, notices) = setup(PICKY);
    let mut session = session_stub().0;
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let options = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_PICKER_OPTIONS, payload).expect("a call")
    };
    let gif =
        serde_json::json!({ "gif_pick": "insert", "suggest": "here", "gif_tab": "favourites" });
    assert_eq!(session.answer(&shared, &picky, options(gif)), yes);
    for wrong in [
        serde_json::json!({ "gif_pick": "throw" }),
        serde_json::json!({ "suggest": "some" }),
        serde_json::json!({ "gif_tab": "recent" }),
        serde_json::json!({ "unknown": true }),
    ] {
        assert!(!matches!(
            session.answer(&shared, &picky, options(wrong)),
            HostReturn::Ok(_)
        ));
    }
    session.paint(&shared, Instant::now());
    let asked = notices.try_iter().any(|notice| {
        matches!(notice, Notice::Slot(slots::Output::Pref {
            pref: crate::prefs::Pref::Picker(Some(options)), ..
        }) if options.gif_insert == Some(true)
            && options.suggest == Some(crate::prefs::Suggest::Here)
            && options.gifs_favourites == Some(true))
    });
    assert!(asked);
}

#[test]
fn media_options_are_checked_and_need_ui_modify() {
    const VIEWER: &str = r#"{"api":2,"id":"com.example.viewer","name":"Viewer",
        "version":"1.0.0","script":"plugin.js",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    let (_directory, viewer, shared, notices) = setup(VIEWER);
    let mut session = session_stub().0;
    let media = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_MEDIA_OPTIONS, payload).expect("a call")
    };
    let zoom = serde_json::json!({ "viewer_zoom": true, "max_zoom": 50, "voice_speed": 1.5, "video_loop": true });
    assert_eq!(
        session.answer(&shared, &viewer, media(zoom)),
        HostReturn::Ok(serde_json::Value::Bool(true))
    );
    for wrong in [
        serde_json::json!({ "max_zoom": 51 }),
        serde_json::json!({ "voice_speed": 3.5 }),
        serde_json::json!({ "zoom_speed": 0 }),
    ] {
        assert!(matches!(
            session.answer(&shared, &viewer, media(wrong)),
            HostReturn::Error { .. }
        ));
    }
    session.paint(&shared, Instant::now());
    let asked = notices.try_iter().any(|notice| {
        matches!(notice, Notice::Slot(slots::Output::Pref {
            pref: crate::prefs::Pref::Media(Some(options)), ..
        }) if options.viewer_zoom == Some(true) && options.voice_speed == Some(1.5)
            && options.video_loop == Some(true))
    });
    assert!(asked);

    let directory = tempfile::tempdir().expect("a temporary directory");
    let plain = installed(directory.path(), MARKER);
    let (wake, _notices) = notice_channel();
    let elsewhere = super::shared(directory.path(), wake);
    assert!(matches!(
        session.answer(
            &elsewhere,
            &plain,
            media(serde_json::json!({ "video_loop": true }))
        ),
        HostReturn::Denied { .. }
    ));
}

/// A place's picture from the web is Discord's CDN, or a host the manifest
/// lists with `images.web`, as its doc says and an image cell's is.
#[test]
fn a_place_picture_from_the_web_needs_images_web_and_a_listed_host() {
    const RENAMER: &str = r#"{"api":2,"id":"com.example.renamer","name":"Renamer",
        "version":"1.0.0","script":"plugin.js",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    const PICTURES: &str = r#"{"api":2,"id":"com.example.pictures","name":"Pictures",
        "version":"1.0.0","script":"plugin.js",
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
    let mut session = session_stub().0;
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

#[test]
fn locked_expressions_need_messages_intercept_and_the_rest_ui_modify() {
    const NITRO: &str = r#"{"api":2,"id":"com.example.nitro","name":"Nitro",
        "version":"1.0.0","script":"plugin.js",
        "permissions":{"capabilities":["messages.intercept"]}}"#;
    const PICKY: &str = r#"{"api":2,"id":"com.example.picky","name":"Picky",
        "version":"1.0.0","script":"plugin.js",
        "permissions":{"capabilities":["ui.modify"]}}"#;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let [nitro, picky] = install_all(directory.path(), &[NITRO, PICKY])
        .try_into()
        .expect("two plugins");
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (mut session, _written, _inbound) = session_stub();
    let yes = HostReturn::Ok(serde_json::Value::Bool(true));
    let options = |payload: serde_json::Value| {
        HostCall::new(call::method::UI_PICKER_OPTIONS, payload).expect("a call")
    };
    let unlock = serde_json::json!({ "locked_emoji": true, "locked_stickers": true });
    assert_eq!(
        session.answer(&shared, &nitro, options(unlock.clone())),
        yes
    );
    session.paint(&shared, Instant::now());
    let asked = std::iter::from_fn(|| notices.try_recv().ok()).any(|notice| {
        matches!(notice, Notice::Slot(slots::Output::Pref {
            pref: crate::prefs::Pref::Picker(Some(options)), ..
        }) if options.locked_emoji == Some(true) && options.locked_stickers == Some(true))
    });
    assert!(asked);
    let denied = |answer: HostReturn| matches!(answer, HostReturn::Denied { .. });
    assert!(denied(session.answer(&shared, &picky, options(unlock))));
    assert!(denied(session.answer(
        &shared,
        &nitro,
        options(serde_json::json!({ "locked_emoji": true, "gif_pick": "insert" }))
    )));
    assert!(denied(session.answer(
        &shared,
        &nitro,
        options(serde_json::json!({ "hide_unavailable": true }))
    )));
    // `{}` takes back what either asked.
    assert_eq!(
        session.answer(&shared, &nitro, options(serde_json::json!({}))),
        yes
    );
    assert_eq!(
        session.answer(&shared, &picky, options(serde_json::json!({}))),
        yes
    );
}
