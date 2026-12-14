//! Check safe mode, UI cleanup on disable, and rejection of symbolic links
//! using the real application state. Network checks live in `plugins_gate.rs`.

#![cfg(feature = "plugins")]

#[cfg(unix)]
#[path = "plugin_support/git.rs"]
mod git;
mod plugin_support;
use plugin_support::{fixture, helper};
use std::path::Path;
use std::time::{Duration, Instant};

use yapfast_core::application::Application;
use yapfast_core::application::Effect as AppEffect;
use yapfast_core::application::plugins::{Effect as PluginEffect, News};
use yapfast_core::chat::Event;
use yapfast_core::cli;
use yapfast_core::plugins;
use yapfast_core::plugins::bridge::HelperState;
#[cfg(unix)]
use yapfast_core::plugins::installing;
use yapfast_core::plugins::slots::{Badge, Hidden, Output, Slot};
use yapfast_core::plugins::state::Notice;
use yapfast_core::plugins::store::{Package, Store};
use yapfast_core::plugins::ui::{PluginName, Tree};
use yapfast_plugin_api::PluginId;

/// The two plugins the interface is told about, as the page lists them.
const ONE: &str = "dev.local.one";
const TWO: &str = "dev.local.two";

/// How long the control is given to start the helper: a process, a pipe and the
/// module loaded into it, as `plugins_runtime.rs` allows for the same start.
const START: Duration = Duration::from_secs(30);

/// `--no-plugins` reads nothing and starts nothing: the flag is taken out of the
/// arguments before anything is opened, and the application that would own a
/// helper's process is left without one.
///
/// The same store without the flag is the control, so what this proves is that
/// the flag and not an empty store is what kept the plugin system shut. It is the
/// state that owns the helper rather than `pgrep` that is asked: the field's
/// absence is the application's own way of saying no process exists, and a scan
/// of the machine's processes would count the ones other test binaries are
/// running. The control waits for the helper it starts, so "starts nothing" is
/// proved against a run that did start one.
#[test]
fn a_run_started_with_no_plugins_starts_nothing() {
    let _environment = helper();
    let directory = tempfile::tempdir().expect("a data directory");
    // A plugin that runs at startup: the one kind that would ask for a helper
    // without a person touching anything.
    install_startup(directory.path());

    // What `yapfast --no-plugins` does before the window exists to be asked.
    let mut arguments = vec!["yapfast".to_owned(), cli::NO_PLUGINS.to_owned()];
    assert!(
        cli::parse_no_plugins(&mut arguments),
        "this run asked for none"
    );
    assert_eq!(arguments, ["yapfast".to_owned()], "nothing else changed");
    assert!(!cli::plugins_allowed());
    assert!(
        plugins::safe_mode(),
        "the interface's half of the same answer"
    );

    let (events, _listener) = tokio::sync::mpsc::unbounded_channel();
    let mut app = Application::default();
    let effects = app.open_plugins(directory.path(), "0.3.0", events);
    assert!(
        effects.is_empty(),
        "nothing was read, so no plugin reports a status"
    );
    assert!(
        app.state.plugins.is_none(),
        "and there is no plugin state, which is the one thing that starts a helper"
    );

    // The control: the same store, in a run that asked for no such thing. What
    // it has to reach is a running helper, not merely a plugin system: with only
    // the `Option` read, this half would pass for a run whose helper was
    // `Missing`, which is a run that could start nothing and so says nothing
    // about what the flag took away.
    assert!(!cli::parse_no_plugins(&mut Vec::<String>::new()));
    assert!(cli::plugins_allowed());
    let (events, _listener) = tokio::sync::mpsc::unbounded_channel();
    let mut app = Application::default();
    app.open_plugins(directory.path(), "0.3.0", events);
    let state = app
        .state
        .plugins
        .as_mut()
        .expect("the store opens when the flag is absent, so the flag is what stopped it");
    wait_running(state);
    state.shutdown();
}

/// Turning a plugin off takes away everything it changed, and nothing another
/// plugin drew: the runtime reports the removal of that plugin's own parts, and
/// the application forgets its trees in every slot, what it drew under messages
/// and the badges it put on people.
///
/// The store changing under the instances — an install, an uninstall, a roll
/// back — takes everything away, and says so once.
#[test]
fn disabling_a_plugin_takes_away_every_part_it_changed() {
    let mut app = Application::default();
    app.enable_plugins(names());
    draw(&mut app, ONE);
    draw(&mut app, TWO);
    let slots = app
        .state
        .plugin_slots
        .as_ref()
        .expect("the plugins are known");
    assert_eq!(slots.drawn(Slot::Banner).count(), 2, "both drew a banner");
    assert_eq!(slots.decorations("m-1").count(), 2, "and under a message");
    assert_eq!(slots.badges("person-1").count(), 2, "and beside a person");
    let banners = slots.changes(Slot::Banner);

    // What the runtime reports when the plugin is turned off.
    let effects = app.apply(Event::Plugin(News::Notice(Notice::SlotsGone(
        PluginId::parse(ONE).expect("a plugin id"),
    ))));
    assert!(
        asked_to_redraw(&effects),
        "the interface is told the slots moved"
    );
    let slots = app
        .state
        .plugin_slots
        .as_ref()
        .expect("the plugins are known");
    let drawn: Vec<&str> = slots
        .drawn(Slot::Banner)
        .map(|drawn| slots.names()[drawn.plugin].id.as_str())
        .collect();
    assert_eq!(drawn, [TWO], "one plugin's tree, and not the other's");
    let decorated: Vec<&str> = slots
        .decorations("m-1")
        .map(|kept| slots.names()[kept.plugin].id.as_str())
        .collect();
    assert_eq!(decorated, [TWO], "its decorations go with it");
    let badged: Vec<&str> = slots
        .badges("person-1")
        .map(|(name, _)| name.id.as_str())
        .collect();
    assert_eq!(badged, [TWO], "and the badge it put on a person");
    assert!(
        slots.changes(Slot::Banner) > banners,
        "the slot changed, which is what redraws it"
    );

    // A store that changed under the instances takes all of it away.
    let effects = app.apply(Event::Plugin(News::Notice(Notice::SlotsReset)));
    assert!(asked_to_redraw(&effects));
    let slots = app
        .state
        .plugin_slots
        .as_ref()
        .expect("the plugins are known");
    assert_eq!(slots.drawn(Slot::Banner).count(), 0, "every tree is gone");
    assert_eq!(slots.decorations("m-1").count(), 0, "and every decoration");
    assert_eq!(slots.badges("person-1").count(), 0, "and every badge");

    // Nothing left is no redraw, from a reset or from a plugin that never drew.
    let again = app.apply(Event::Plugin(News::Notice(Notice::SlotsReset)));
    assert!(!asked_to_redraw(&again), "an empty reset draws nothing");
    let quiet = app.apply(Event::Plugin(News::Notice(Notice::SlotsGone(
        PluginId::parse("dev.local.nothing").expect("a plugin id"),
    ))));
    assert!(!asked_to_redraw(&quiet), "and neither does a quiet plugin");
}

/// Turning a plugin off takes everything it floated or drew off the screen at
/// once, whatever surface it was on: its overlay (the cat that follows the
/// pointer), a toast, rows in the message and person menus, its composer and
/// hover-bar buttons, a profile section, a dialog. The window is told the
/// overlay moved, or the last frame would stay until something else redrew
/// it. Another plugin's overlay and trees stay.
#[test]
fn turning_a_plugin_off_clears_its_overlay_toasts_menu_rows_and_buttons() {
    let mut app = Application::default();
    app.enable_plugins(names());
    let tree = |words: &str| {
        Tree::parse(&format!(
            r#"{{ "rows": [{{ "cells": [{{ "kind": "button", "id": "a", "text": "{words}" }}] }}] }}"#
        ))
        .expect("a tree")
    };
    let cat = |fps: u8| -> yapfast_plugin_api::call::OverlaySet {
        serde_json::from_value(serde_json::json!({
            "fps": fps,
            "sprites": [{ "id": "neko", "image": "cat", "x": 10.0, "y": 20.0 }]
        }))
        .expect("an overlay")
    };
    let surfaces = [
        Slot::Toast,
        Slot::MenuMessage,
        Slot::MenuUser,
        Slot::Composer,
        Slot::HoverBar,
        Slot::ProfileSection,
        Slot::Dialog,
    ];
    for plugin in [ONE, TWO] {
        for slot in surfaces {
            app.apply(Event::Plugin(News::Notice(Notice::Slot(Output::SetSlot {
                plugin: plugin.to_owned(),
                slot,
                tree: tree(plugin),
            }))));
        }
        app.apply(Event::Plugin(News::Notice(Notice::Overlay {
            plugin: PluginId::parse(plugin).expect("a plugin id"),
            layer: Some(cat(12)),
        })));
    }
    assert_eq!(app.state.plugin_overlays.len(), 2, "both floated a cat");

    let effects = app.apply(Event::Plugin(News::Notice(Notice::SlotsGone(
        PluginId::parse(ONE).expect("a plugin id"),
    ))));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Plugin(PluginEffect::Overlay))),
        "the window is told the overlay moved"
    );
    let overlays: Vec<&String> = app.state.plugin_overlays.keys().collect();
    assert_eq!(overlays, [TWO], "its cat is gone and the other's stays");
    let slots = app
        .state
        .plugin_slots
        .as_ref()
        .expect("the plugins are known");
    for slot in surfaces {
        let by: Vec<&str> = slots
            .drawn(slot)
            .map(|drawn| slots.names()[drawn.plugin].id.as_str())
            .collect();
        assert_eq!(by, [TWO], "{slot:?}: only the other plugin's drawing stays");
    }

    // A reset takes the last cat too, and says so.
    let effects = app.apply(Event::Plugin(News::Notice(Notice::SlotsReset)));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Plugin(PluginEffect::Overlay)))
    );
    assert!(app.state.plugin_overlays.is_empty());
}

/// A symbolic link in a fetched repository is refused, not followed: a plugin's
/// files are real ones, so nothing in a repository can point the helper at a file
/// outside it — which is what a link whose bytes are a path is for.
///
/// Both places a tree can hold one are asked: where a plugin's module should be,
/// and where a folder its manifest names should be. The other way a tree names a
/// file it shouldn't — `..` in a path — is tested in the helper's own tests; this
/// goes through the parent the way an install does, so the sentence checked here
/// is the one a person installing it would read.
///
/// The test is Unix's alone: a link checked into a repository is mode 120000
/// there, while Git on Windows writes one as a plain file unless it was cloned
/// with symlinks, so there would be no link to refuse.
#[cfg(unix)]
#[test]
fn a_symbolic_link_in_a_repository_is_refused() {
    let _environment = helper();
    let source = tempfile::tempdir().expect("a repository's directory");
    // Where a plugin's module should be.
    let echo = source.path().join("plugins/echo");
    write_plugin(&echo, "dev.local.echo", "plugin.wasm");
    std::os::unix::fs::symlink("../../../outside.wasm", echo.join("plugin.wasm"))
        .expect("a symbolic link where the module should be");
    // And a folder in the path its manifest names.
    let linked = source.path().join("plugins/linked");
    write_plugin(&linked, "dev.local.linked", "sub/plugin.wasm");
    std::os::unix::fs::symlink("../../../outside", linked.join("sub"))
        .expect("a symbolic link where a folder should be");
    git::commit(source.path());

    for (path, named) in [("plugins/echo", "plugin.wasm"), ("plugins/linked", "`sub`")] {
        let url = format!("file://{}#path={path}", source.path().display());
        let error = installing::fetch(&url).expect_err("the link is refused, not read");
        assert!(error.contains("symbolic link"), "{path}: {error}");
        assert!(error.contains(named), "{path} names {named}: {error}");
    }
}

/// Whether the application was asked to draw the slots again.
fn asked_to_redraw(effects: &[AppEffect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, AppEffect::Plugin(PluginEffect::Slots)))
}

/// The plugins the interface knows, which is what the store's manifests give it.
fn names() -> Vec<PluginName> {
    vec![
        PluginName {
            id: ONE.to_owned(),
            name: "One".to_owned(),
        },
        PluginName {
            id: TWO.to_owned(),
            name: "Two".to_owned(),
        },
    ]
}

/// Shows what one plugin draws: a tree in a slot, one under a message and a badge
/// beside a person's name — every part of the interface a plugin changes that
/// outlives the call that asked for it.
fn draw(app: &mut Application, plugin: &str) {
    let tree = Tree::parse(&format!(
        r#"{{ "rows": [{{ "cells": [{{ "text": "{plugin}" }}] }}] }}"#
    ))
    .expect("a tree");
    let badge = Badge::parse(&serde_json::json!({ "text": "Link" })).expect("a badge");
    for output in [
        Output::SetSlot {
            plugin: plugin.to_owned(),
            slot: Slot::Banner,
            tree: tree.clone(),
        },
        Output::Decorate {
            plugin: plugin.to_owned(),
            message: "m-1".to_owned(),
            tree: Some(tree),
            hide: Hidden::default(),
            inline: Default::default(),
        },
        Output::MemberBadge {
            plugin: plugin.to_owned(),
            member: "person-1".to_owned(),
            badge: Some(badge),
        },
    ] {
        app.apply(Event::Plugin(News::Notice(Notice::Slot(output))));
    }
}

/// Installs a plugin that runs at startup into the store in `directory`, on.
fn install_startup(directory: &Path) {
    let manifest = format!(
        r#"{{
  "api": 1,
  "id": "{ONE}",
  "name": "One",
  "version": "0.1.0",
  "wasm": "plugin.wasm",
  "limits": {{ "memory_pages": 64 }},
  "activation": {{ "on": ["startup"] }},
  "permissions": {{ "capabilities": [], "network": [] }}
}}
"#
    );
    let module = std::fs::read(fixture("bad_answer.wasm")).expect("the fixture");
    let id = PluginId::parse(ONE).expect("a plugin id");
    let mut store = Store::open(directory).expect("a store");
    store
        .install(&Package {
            id: id.clone(),
            source: "https://example.org/ada/startup".to_owned(),
            path: String::new(),
            reference: "main".to_owned(),
            rev: "0".repeat(40),
            manifest,
            module,
            icon: None,
            assets: Vec::new(),
        })
        .expect("it installs");
    store.set_enabled(&id, true).expect("it is on");
}

/// Writes a plugin's folder: a manifest naming `wasm` as its module, and no
/// module of its own, which is what the links below stand in for.
#[cfg(unix)]
fn write_plugin(folder: &Path, id: &str, wasm: &str) {
    std::fs::create_dir_all(folder).expect("the plugin's folder");
    let manifest = format!(
        r#"{{
  "api": 1,
  "id": "{id}",
  "name": "Echo",
  "version": "0.1.0",
  "wasm": "{wasm}",
  "permissions": {{ "capabilities": [], "network": [] }}
}}
"#
    );
    std::fs::write(folder.join("yapfast-plugin.json"), manifest).expect("its manifest");
}

/// Waits until the plugin system has the helper an enabled startup plugin asked
/// for, and fails when it has none to start.
///
/// `Missing` ends the wait at once: nothing will put a process behind a state
/// that says the binary isn't there, so the thirty seconds would only say the
/// same thing later.
fn wait_running(state: &plugins::PluginState) {
    let started = Instant::now();
    loop {
        match state.helper() {
            HelperState::Running { .. } => return,
            HelperState::Missing => panic!(
                "there is no helper to start, so even a run without `--no-plugins` would start \
                 nothing, and the control proves nothing"
            ),
            stuck if started.elapsed() > START => panic!(
                "the control never got a helper running, so `--no-plugins` took nothing away: \
                 {stuck:?} after {START:?}"
            ),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}
