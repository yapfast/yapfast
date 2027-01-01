//! Plugins in the window: an enabled plugin's buttons and slots draw, a
//! plugin's request for a site is asked about and answered, and a plugin's
//! link waits in the leaving dialog. Each runs the way iced does, with the
//! background runtime entered.

use std::path::Path;

use iced::Settings;
use iced_test::{Simulator, selector::Candidate};

use yapfast_core::application::{Effect, plugins::ConsentAsk};
use yapfast_core::plugins::{page::Request, slots::Slot, ui::Tree};

use super::{interact, local, present, preview, shows};
use crate::app::App;

/// A plugin in a folder of its own whose manifest adds a header button; its
/// module is a test fixture that is never asked for anything here.
fn folder_plugin() -> tempfile::TempDir {
    folder_plugin_with("")
}

/// The same, its manifest given `more` fields too (`"ui": {...}, `).
fn folder_plugin_with(more: &str) -> tempfile::TempDir {
    let source = tempfile::tempdir_in(local()).expect("plugin source");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/echo.js"),
        source.path().join("plugin.js"),
    )
    .expect("a module");
    std::fs::write(
        source.path().join("yapfast-plugin.json"),
        format!(
            r#"{{
            "api": 2, "id": "local.window-test", "name": "Window Test",
            "version": "0.1.0", "script": "plugin.js", {more}
            "header_buttons": [{{ "label": "Wave hello", "action": "wave" }}]
        }}"#
        ),
    )
    .expect("a manifest");
    source
}

/// The id the folder plugin has.
const PLUGIN: &str = "local.window-test";

/// Draws `json` as the folder plugin's tree in `slot`, as the runtime would,
/// checked as that slot checks it.
fn draw(app: &mut App, slot: Slot, json: &str) {
    let tree = Tree::parse_within(json, slot.limits()).expect("a tree");
    let slots = app
        .client
        .app
        .state
        .plugin_slots
        .as_mut()
        .expect("the plugin's slots");
    assert!(slots.set(PLUGIN, slot, tree));
    let _ = app.sync();
}

/// Loads `folder` as a development plugin from Settings, as a click inside
/// iced's `update` does, and syncs the window after it.
fn load(app: &mut App, folder: &Path) {
    let handle = app.client.runtime().handle();
    let _entered = handle.enter();
    app.client
        .plugin_request(Request::LoadFolder(folder.to_owned()));
    let _ = app.sync();
}

#[test]
fn plugins_read_the_mode_even_when_only_the_theme_mode_changes() {
    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let world = app.client.state().plugins.as_ref().unwrap().world().clone();
    let mut theme = app.looks.stock.clone();
    theme.dark = false;
    app.show_theme(theme.clone());
    assert_eq!(world.app().theme_mode, "light");
    theme.dark = true;
    app.show_theme(theme);
    assert_eq!(world.app().theme_mode, "dark");
}

/// The core's `Effect::Interface` reaches the window: the plugin's header
/// button draws, and its slots are known, so what it draws in them shows,
/// under its name.
#[test]
fn an_enabled_plugin_draws_its_buttons_and_slots() {
    let (mut app, _data) = preview();
    app.client.start_plugins();
    let _ = app.sync();
    assert!(app.client.state().plugins.is_none());
    assert!(app.plugin_events.is_none());
    let source = folder_plugin();
    assert!(!shows(&app, "Wave hello"));

    load(&mut app, source.path());

    assert!(app.client.state().plugins.is_some(), "the system opened");
    assert!(
        app.plugin_events.is_some(),
        "listening for the first plugin"
    );
    assert!(app.plugin_ui.is_some(), "the overrides were built");
    assert!(shows(&app, "Wave hello"), "the header button draws");
    let slots = app
        .client
        .app
        .state
        .plugin_slots
        .as_mut()
        .expect("the plugin's slots");
    let toast =
        Tree::parse(r#"{ "rows": [{ "cells": [{ "text": "Toasted" }] }] }"#).expect("a tree");
    assert!(slots.set("local.window-test", Slot::Toast, toast));
    let _ = app.sync();
    assert!(shows(&app, "Toasted"), "the toast draws");
    // A card floating in a corner (`toasts_are_cards_of_their_own`), and no
    // caption naming its plugin.
    assert!(
        !shows(&app, "Window Test plugin"),
        "no caption over the toast"
    );
    // A toast goes on its own once it has shown its time.
    app.plugin_kept
        .toasts
        .age(std::time::Duration::from_secs(60));
    crate::plugin_toasts::act(&mut app, crate::plugin_toasts::Act::Tick);
    app.plugin_kept.toasts.finish();
    let _ = app.sync();
    assert!(!shows(&app, "Toasted"), "the toast went after its time");

    // Turned off from Settings, its button goes with the click.
    {
        let handle = app.client.runtime().handle();
        let _entered = handle.enter();
        app.client.plugin_request(Request::SetEnabled {
            plugin: "local.window-test".into(),
            enabled: false,
        });
    }
    let _ = app.sync();
    assert!(
        !shows(&app, "Wave hello"),
        "a plugin turned off draws nothing"
    );
}

/// A plugin asking for a site nobody allowed is asked about over the window,
/// and Always allow writes the grant and takes the question away.
#[test]
fn the_site_question_asks_and_answers() {
    let (mut app, data) = preview();
    {
        let handle = app.client.runtime().handle();
        let _entered = handle.enter();
        app.client.open_plugins();
    }
    let _ = data;
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.weather").expect("an id");
    app.client.app.state.plugin_consent = Some(ConsentAsk {
        plugin: plugin.clone(),
        name: "Weather".into(),
        host: "api.example.com".into(),
    });
    assert!(shows(&app, "Allow a plugin to reach a site?"));
    assert!(shows(&app, "api.example.com"));

    interact(&mut app, |ui| {
        ui.click("Always allow").expect("Always allow");
    });

    assert!(app.client.state().plugin_consent.is_none(), "answered");
    assert!(!shows(&app, "Allow a plugin to reach a site?"));
    let grants = app
        .client
        .state()
        .plugins
        .as_ref()
        .expect("the plugin system")
        .grants()
        .clone();
    let host =
        yapfast_plugin_api::capability::HostPattern::parse("api.example.com").expect("a host");
    assert!(
        grants.allowed(&plugin).contains(&host),
        "Always allow is kept for the plugin"
    );
}

/// Escape denies the site this time, and nothing is kept.
#[test]
fn escape_denies_the_site_question() {
    let (mut app, _data) = preview();
    {
        let handle = app.client.runtime().handle();
        let _entered = handle.enter();
        app.client.open_plugins();
    }
    app.client.app.state.plugin_consent = Some(ConsentAsk {
        plugin: yapfast_plugin_api::PluginId::parse("com.example.weather").expect("an id"),
        name: "Weather".into(),
        host: "api.example.com".into(),
    });
    let _ = app.key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        iced::keyboard::Modifiers::empty(),
        None,
    );
    assert!(app.client.state().plugin_consent.is_none());
}

/// A plugin's `open.url` doesn't open anything: it waits in the leaving
/// dialog, which names the plugin, until the person chooses.
#[test]
fn a_plugin_link_waits_in_the_leaving_dialog() {
    let (mut app, _data) = preview();
    app.client.execute(vec![Effect::ConfirmOpen {
        url: "https://example.com/page".into(),
        plugin: "Weather (com.example.weather)".into(),
    }]);
    let _ = app.sync();
    assert_eq!(app.leaving.as_deref(), Some("https://example.com/page"));
    assert!(shows(
        &app,
        "The plugin Weather (com.example.weather) wants to open a link that goes to"
    ));
    interact(&mut app, |ui| {
        ui.click("Go back").expect("Go back");
    });
    assert!(app.leaving.is_none());
    assert!(app.leaving_from.is_none());
}

/// A plugin's own page lists the hosts the person allowed in the popup, each
/// with its Revoke, and Uninstall asks whether to keep the plugin's data.
#[test]
fn the_plugin_page_shows_allowed_hosts_and_asks_before_uninstalling() {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let plugin = yapfast_plugin_api::PluginId::parse("local.window-test").expect("an id");
    let host =
        yapfast_plugin_api::capability::HostPattern::parse("api.example.com").expect("a host");
    app.client
        .state()
        .plugins
        .as_ref()
        .expect("the plugin system")
        .answer_consent(
            &plugin,
            &host,
            true,
            yapfast_core::plugins::grants::Lasts::Stored,
        )
        .expect("the grant is kept");
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Open(
        "local.window-test".into(),
    ))));
    assert!(
        shows(&app, "Connects to api.example.com, as you allowed"),
        "an allowed host is listed on the plugin's page"
    );

    let _ = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::AskUninstall(Some("local.window-test".into())),
    )));
    assert!(shows(&app, "Uninstall and delete its data"));
    let _ = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::AskUninstall(None),
    )));
    assert!(!shows(&app, "Uninstall and delete its data"));
}

/// A plugin's banner keeps its name and Dismiss in view, however wide the
/// widgets it draws: the tree is the sample plugin's own.
#[test]
fn a_wide_banner_keeps_its_dismiss() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let trees: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/widgets/slots.json"),
        )
        .expect("the sample's slots"),
    )
    .expect("JSON");
    let banner = Tree::parse(&trees["banner"].to_string()).expect("a tree");
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.set("local.window-test", Slot::Banner, banner));
    for width in [1120.0, 933.0, 820.0] {
        app.shell.frame.width = width;
        crate::window_bar::fit_window(&mut app);
        assert!(shows(&app, "Daily digest"), "the banner draws at {width}");
        assert!(shows(&app, "Dismiss"), "its Dismiss shows at {width}");
    }
}

/// A plugin's menu rows stand as Yapfast's own: each has an icon (the
/// Plugins glyph when it names none), and a toggle is a row with a checkbox
/// whose choice flips it.
#[test]
fn a_plugins_menu_rows_have_icons_and_a_toggle_is_a_checkbox() {
    use crate::controls::Check;
    use crate::menus::MenuAct;
    use crate::plugin_tree::Act;

    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    draw(
        &mut app,
        Slot::MenuMessage,
        r#"{ "rows": [{ "cells": [
            { "kind": "button", "id": "copy", "text": "Copy raw", "icon": "copy" },
            { "kind": "button", "id": "speak", "text": "Speak" },
            { "kind": "toggle", "id": "pin", "text": "Keep pinned", "checked": true }
        ] }] }"#,
    );
    let rows = crate::plugin_slots::menu_rows(app.client.state(), Slot::MenuMessage, "m1");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].icon, Some(crate::pictures::Icon::Copy));
    assert_eq!(
        rows[1].icon,
        Some(crate::pictures::Icon::Plugins),
        "the Plugins glyph"
    );
    assert_eq!(rows[2].check, Check::Box(true));
    match &rows[2].act {
        MenuAct::PluginAct(_, Act::Set { id, value }) => {
            assert_eq!((id.as_str(), value.as_str()), ("pin", "false"), "flips it");
        }
        other => panic!("a plugin's act, not {other:?}"),
    }
}

/// Plugins' rows are one section after a menu's own, under one line, and
/// past the few a menu shows (six unless Settings says) they fold under More
/// from plugins, which opens them under itself; a pinned row always shows.
#[test]
fn plugin_rows_are_one_section_and_fold_past_the_few() {
    use crate::menus::{Menu, MenuAct, MenuRow};
    use crate::plugin_tree::Act;

    let (mut app, _data) = preview();
    let plugin_row = |plugin: &str, label: &str| MenuRow {
        icon: Some(crate::pictures::Icon::Plugins),
        separated: true,
        ..MenuRow::plain(
            MenuAct::PluginAct(
                crate::plugin_slots::Scope {
                    plugin: plugin.to_owned(),
                    slot: Slot::MenuMessage,
                    subject: "m1".to_owned(),
                },
                Act::Set {
                    id: label.to_owned(),
                    value: String::new(),
                },
            ),
            label.to_owned(),
        )
    };
    let rows = || {
        let mut rows = vec![MenuRow::new(
            MenuAct::CopyId,
            "Copy Message ID",
            crate::pictures::Icon::Id,
        )];
        for at in 0..10 {
            rows.push(plugin_row(&format!("p.{at}"), &format!("Row {at}")));
        }
        rows
    };
    crate::menus::keep_plugin_rows(&app.layout);
    let menu = Menu::new(iced::Point::ORIGIN, rows());
    let plugins: Vec<&MenuRow> = menu.rows.iter().skip(1).collect();
    assert_eq!(plugins.len(), 7, "six rows and More from plugins");
    assert!(plugins[0].separated, "one line over the section");
    assert!(
        plugins[1..].iter().all(|row| !row.separated),
        "none between plugins"
    );
    assert_eq!(plugins[6].label.as_ref(), "4 more from plugins");
    assert_eq!(menu.more_plugins.len(), 4);

    // More from plugins opens its rows under itself, in the same menu.
    app.win.menu = Some(menu);
    let _ = crate::menus::choose(&mut app, 7);
    let menu = app.win.menu.as_ref().expect("the menu stays");
    assert_eq!(menu.rows.len(), 12);
    assert_eq!(menu.rows[8].label.as_ref(), "Row 6");
    let _ = crate::menus::choose(&mut app, 7);
    assert_eq!(
        app.win.menu.as_ref().expect("the menu").rows.len(),
        8,
        "and shuts them"
    );

    // A pinned row shows whatever the count.
    let _ = app.update(crate::app::Message::Menu(crate::menus::Event::Close));
    app.layout.plugin_menu_pins = vec!["p.9\u{1f}Row 9".to_owned()];
    crate::menus::keep_plugin_rows(&app.layout);
    let menu = Menu::new(iced::Point::ORIGIN, rows());
    assert!(
        menu.rows.iter().any(|row| row.label.as_ref() == "Row 9"),
        "pinned"
    );
    assert!(
        !menu.rows.iter().any(|row| row.label.as_ref() == "Row 5"),
        "folded for it"
    );
    // All of them, when Settings says so.
    app.layout.plugin_menu_rows = Some(0);
    crate::menus::keep_plugin_rows(&app.layout);
    assert_eq!(Menu::new(iced::Point::ORIGIN, rows()).rows.len(), 11);
    app.layout.plugin_menu_rows = None;
    app.layout.plugin_menu_pins.clear();
    crate::menus::keep_plugin_rows(&app.layout);
}

/// A plugin's dialog is drawn as Yapfast's own: its title on the first
/// line with the close button beside it, no caption over it and no
/// Dismiss; a dialog without a title takes its plugin's name.
#[test]
fn a_plugins_dialog_has_a_title_and_a_close_button_as_yapfasts_own() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    draw(
        &mut app,
        Slot::Dialog,
        r#"{ "rows": [{ "cells": [{ "kind": "title", "text": "Translate message" }] },
                      { "cells": [{ "text": "Bonjour tout le monde" }] }] }"#,
    );
    assert!(shows(&app, "Translate message"), "its title");
    assert!(shows(&app, "Bonjour tout le monde"), "its body");
    assert!(!shows(&app, "Window Test plugin"), "no caption");
    assert!(!shows(&app, "Dismiss"), "closed by its X, as Yapfast's");
    draw(
        &mut app,
        Slot::Dialog,
        r#"{ "rows": [{ "cells": [{ "text": "Nothing to say" }] }] }"#,
    );
    assert!(shows(&app, "Window Test"), "titled by its plugin");
    assert!(shows(&app, "Nothing to say"));
}

/// Each place a plugin draws shows what it drew under its name: rows in a
/// message's and a person's menu, a section on a profile, a tab in the
/// picker, and buttons in the voice panel and the call.
#[test]
fn every_slot_draws_under_its_plugins_name() {
    use crate::picker::{Event as PickerEvent, Tab, Target};

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let button = |id: &str, label: &str| {
        format!(
            r#"{{ "rows": [{{ "cells": [{{ "kind": "button", "id": "{id}", "text": "{label}" }}] }}] }}"#
        )
    };
    // The menus' rows, each under its plugin's name, at most four a plugin.
    draw(
        &mut app,
        Slot::MenuMessage,
        &button("translate", "Translate"),
    );
    draw(
        &mut app,
        Slot::MenuUser,
        &button("note", "Add a quick note"),
    );
    for (slot, label) in [
        (Slot::MenuMessage, "Translate"),
        (Slot::MenuUser, "Add a quick note"),
    ] {
        let rows = crate::plugin_slots::menu_rows(app.client.state(), slot, "subject");
        assert_eq!(rows.len(), 1, "{slot:?}");
        assert_eq!(rows[0].label.as_ref(), label);
        assert_eq!(rows[0].subtitle.as_deref(), Some("Window Test"));
        assert!(rows[0].separated, "under a line, after Yapfast's own");
    }
    // A section on a person's card.
    draw(
        &mut app,
        Slot::ProfileSection,
        r#"{ "rows": [{ "cells": [{ "text": "Pronouns checked" }] }] }"#,
    );
    let user = app
        .client
        .state()
        .members
        .iter()
        .flatten()
        .flat_map(|members| members.iter())
        .find(|member| member.name == "Riley")
        .map(|member| member.id.clone())
        .expect("Riley in the preview");
    app.client
        .dispatch(yapfast_core::application::Action::ShowProfile { user, large: true });
    let _ = app.sync();
    assert!(shows(&app, "Pronouns checked"), "the profile's section");
    assert!(
        shows(&app, "Window Test"),
        "titled by its plugin, as written, as Member Since is"
    );
    // A tab in the picker, named by its plugin, showing its drawing.
    let _ = app.key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        iced::keyboard::Modifiers::empty(),
        None,
    );
    draw(
        &mut app,
        Slot::PickerTab,
        r#"{ "rows": [{ "cells": [{ "text": "Kaomoji go here" }] }] }"#,
    );
    super::change(&mut app, |state| {
        state.selected = Some("discord:10:11".into());
        state.room_ready = true;
    });
    let _ = app.update(crate::app::Message::OpenPicker(
        Target::Composer,
        Tab::Emoji,
    ));
    // The preview picks no GIFs, so its picker has no tabs: as a Discord
    // room's composer has them.
    app.win.picker.get_mut().expect("the picker").tabs = true;
    assert!(shows(&app, "Window Test"), "the plugin's tab");
    assert!(!shows(&app, "Kaomoji go here"));
    let _ = app.update(crate::app::Message::Picker(PickerEvent::PluginTab(
        PLUGIN.into(),
    )));
    assert!(shows(&app, "Kaomoji go here"), "its tab chosen");
}

/// A plugin's control among Yapfast's own is named by a tooltip only with
/// "Name the plugin over what it draws" on: its own tooltip says what it says,
/// without "Name · plugin id", until then.
#[test]
fn a_plugins_tooltip_has_no_credit_until_the_credits_are_on() {
    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    draw(
        &mut app,
        Slot::PickerTab,
        r#"{ "rows": [{ "cells": [{ "text": "Kaomoji go here" }] }] }"#,
    );
    let credit = |app: &App| {
        let ctx = app.ctx();
        let tabs = crate::plugin_slots::picker_tabs(ctx);
        assert_eq!(tabs.len(), 1, "the plugin's tab");
        crate::plugin_slots::credit_tip(ctx, tabs[0])
    };
    assert!(!app.layout.plugin_credits, "off by default");
    assert_eq!(credit(&app), None, "no credit, so no id, by default");
    app.layout.plugin_credits = true;
    let tip = credit(&app).expect("a credit with the credits on");
    assert!(tip.contains(PLUGIN) && tip.contains("Window Test"), "{tip}");
}

/// In a call, a plugin's buttons show in the voice panel and in the call's
/// own controls, apart from Yapfast's.
#[test]
fn a_plugins_buttons_show_in_the_voice_panel_and_the_call() {
    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let room = "lounge".to_owned();
    app.client
        .dispatch(yapfast_core::application::Action::SelectRoom(room.clone()));
    let _ = app.sync();
    app.client
        .dispatch(yapfast_core::application::Action::SelectRoom(room));
    let _ = app.sync();
    assert!(app.client.state().voice.active(), "in the call");
    draw(
        &mut app,
        Slot::VoicePanel,
        r#"{ "rows": [{ "cells": [{ "kind": "button", "id": "clip", "text": "Clip it" }] }] }"#,
    );
    draw(
        &mut app,
        Slot::CallActions,
        r#"{ "rows": [{ "cells": [{ "kind": "button", "id": "rec", "text": "Notes" }] }] }"#,
    );
    assert!(shows(&app, "Clip it"), "the voice panel's");
    assert!(shows(&app, "Notes"), "the call's");
}

/// A field in a slot shows what was typed at once, not when the plugin next
/// draws, and the plugin's own text from then on once it draws again.
#[test]
fn a_slots_field_shows_what_was_typed_at_once() {
    use crate::plugin_slots::Scope;
    use crate::plugin_tree::Act;

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    draw(
        &mut app,
        Slot::Banner,
        r#"{ "rows": [{ "cells": [{ "kind": "input", "id": "keyword", "text": "Keyword" }] }] }"#,
    );
    let scope = Scope {
        plugin: PLUGIN.into(),
        slot: Slot::Banner,
        subject: String::new(),
    };
    let _ = app.update(crate::app::Message::PluginAct(
        scope,
        Act::Edit {
            id: "keyword".into(),
            value: "lunch".into(),
        },
    ));
    assert!(shows(&app, "lunch"), "the typed text shows at once");
    // The plugin answers with its own text: that shows.
    draw(
        &mut app,
        Slot::Banner,
        r#"{ "rows": [{ "cells": [{ "kind": "input", "id": "keyword", "text": "Keyword", "value": "dinner" }] }] }"#,
    );
    assert!(shows(&app, "dinner"));
    assert!(!shows(&app, "lunch"));
}

/// The richer widgets draw from one tree: tabs, a section, a grid, a list, a
/// table, a number, a colour, a drop-down, a text area, a spinner, an image
/// and a tooltip; a tab chosen shows its own rows only.
#[test]
fn the_richer_widgets_draw() {
    use crate::plugin_slots::Scope;
    use crate::plugin_tree::Act;

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let trees: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/widgets/slots.json"),
        )
        .expect("the sample's slots"),
    )
    .expect("JSON");
    draw(&mut app, Slot::Banner, &trees["dialog"].to_string());
    // The dialog's tree is drawn in the banner here: one place to look.
    for words in [
        "Overview",
        "Advanced",
        "Channels",
        "Messages",
        "Quiet hours",
        "Muted words",
        "Accent",
        "Syncing",
        "#general",
        "Mentions",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "Retries"), "the second tab's rows wait");
    let _ = app.update(crate::app::Message::PluginAct(
        Scope {
            plugin: PLUGIN.into(),
            slot: Slot::Banner,
            subject: String::new(),
        },
        Act::Local {
            key: "tab:pages".into(),
            value: 1,
        },
    ));
    assert!(shows(&app, "Retries"), "the second tab shows");
    assert!(!shows(&app, "Channels"), "and the first's rows go");
}

/// A plugin's colours paint the window, except a text colour that would be
/// hard to read and except on the screens no plugin may restyle; the person
/// turns them off on its page and gets Yapfast's own look back.
#[test]
fn a_plugins_colours_apply_except_on_protected_screens() {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = super::preview();
    let stock = app.theme.clone();
    let text = crate::plugins_ui::argb_text(stock.chat);
    let source = folder_plugin_with(&format!(
        r##""permissions": {{ "capabilities": ["ui.modify"] }},
        "ui": {{ "colors": {{ "accent": "#7a1fa2", "text": "{text}" }},
                 "sizes": {{ "sidebar-width": 333 }},
                 "parts": {{ "hide": ["timeline.typing"] }} }},"##
    ));
    load(&mut app, source.path());
    let pink = iced::Color::from_rgb8(0x7a, 0x1f, 0xa2);
    assert_eq!(app.theme.accent, pink, "the plugin's accent");
    assert_eq!(app.theme.text, stock.text, "unreadable text is left out");
    assert_eq!(
        crate::sidebar::width(&app.layout, &app.theme),
        333.0,
        "its size"
    );
    assert!(crate::plugins_ui::hides(
        app.plugin_ui.as_deref(),
        yapfast_core::plugins::ui::Part::TimelineTyping
    ));
    // Settings → Plugins shows Yapfast's own look.
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    assert_eq!(app.theme.accent, stock.accent, "protected");
    let _ = app.update(crate::app::settings(Event::Open(Section::Account)));
    assert_eq!(app.theme.accent, pink, "and the plugin's again elsewhere");
    // So does a plugin's question about a site.
    app.client.app.state.plugin_consent = Some(ConsentAsk {
        plugin: yapfast_plugin_api::PluginId::parse(PLUGIN).expect("an id"),
        name: "Window Test".into(),
        host: "api.example.com".into(),
    });
    let _ = app.update(crate::app::Message::Nothing);
    assert_eq!(app.theme.accent, stock.accent, "protected");
    app.client.app.state.plugin_consent = None;
    let _ = app.update(crate::app::Message::Nothing);
    assert_eq!(app.theme.accent, pink);
    // Turned off on its page: Yapfast's own look, and its width goes.
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::SetLooks {
        id: PLUGIN.into(),
        on: false,
    })));
    let _ = app.update(crate::app::settings(Event::Open(Section::Account)));
    assert_eq!(app.theme.accent, stock.accent, "turned off");
    assert_ne!(crate::sidebar::width(&app.layout, &app.theme), 333.0);
}

/// The devtools are off until Advanced turns them on, and then a plugin's
/// page shows its console, slots and calls, and Reload.
#[test]
fn the_devtools_are_off_until_turned_on() {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = super::preview();
    assert!(!app.layout.plugin_devtools, "off by default");
    let source = folder_plugin();
    load(&mut app, source.path());
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Open(
        PLUGIN.into(),
    ))));
    assert!(!shows(&app, "Devtools"));
    let _ = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::SetDevtools(true),
    )));
    assert!(app.layout.plugin_devtools);
    assert!(shows(&app, "Devtools"));
    assert!(shows(&app, "Console") && shows(&app, "Slots") && shows(&app, "Calls"));
    assert!(shows(&app, "Reload"));
    draw(
        &mut app,
        Slot::Toast,
        r#"{ "rows": [{ "cells": [{ "text": "Hi" }] }] }"#,
    );
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::DevTab(
        crate::settings::DevTab::Slots,
    ))));
    assert!(present(&app, "toast  1 cells  text"), "the slot inspector");
    let _ = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::SetDevtools(false),
    )));
    assert!(!shows(&app, "Devtools"));
}

/// The site question denies itself after a minute without an answer, for
/// this time only, and says so while it waits.
#[test]
fn the_site_question_denies_itself_after_a_minute() {
    let (mut app, _data) = super::preview();
    {
        let handle = app.client.runtime().handle();
        let _entered = handle.enter();
        app.client.open_plugins();
    }
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.weather").expect("an id");
    app.client.app.state.plugin_consent = Some(ConsentAsk {
        plugin: plugin.clone(),
        name: "Weather".into(),
        host: "api.example.com".into(),
    });
    let _ = app.sync();
    assert!(app.consent_since.is_some(), "its clock started");
    let _ = app.update(crate::app::Message::Dialog(
        crate::dialogs::Event::ConsentTick,
    ));
    assert!(app.client.state().plugin_consent.is_some(), "not yet");
    let started = std::time::Instant::now()
        .checked_sub(crate::dialogs::CONSENT_WAIT + std::time::Duration::from_secs(1))
        .expect("an earlier time");
    if let Some((_, since)) = app.consent_since.as_mut() {
        *since = started;
    }
    let _ = app.update(crate::app::Message::Dialog(
        crate::dialogs::Event::ConsentTick,
    ));
    assert!(app.client.state().plugin_consent.is_none(), "denied");
    let grants = app
        .client
        .state()
        .plugins
        .as_ref()
        .expect("the plugin system")
        .grants()
        .clone();
    assert!(grants.allowed(&plugin).is_empty(), "nothing kept");
    assert!(app.consent_since.is_none());
}

/// A plugin's own settings page: its settings' form until it draws one, then
/// its drawing, whose cells named by a setting's key show and save that
/// setting.
#[test]
fn a_plugins_settings_page_draws_and_saves() {
    use crate::plugin_tree::Act;
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = super::preview();
    let source = folder_plugin_with(
        r#""settings": [
            { "key": "loud", "type": "bool", "label": "Loud mode" },
            { "key": "greeting", "type": "string", "label": "Greeting", "default": "hey" }
        ],"#,
    );
    load(&mut app, source.path());
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Open(
        PLUGIN.into(),
    ))));
    assert!(shows(&app, "Loud mode"), "its form, until it draws");
    draw(
        &mut app,
        Slot::SettingsPage,
        r#"{ "rows": [{ "cells": [{ "kind": "section", "id": "basics", "text": "Basics", "rows": [
            { "cells": [{ "kind": "toggle", "id": "loud", "text": "Shout everything" }] },
            { "cells": [{ "kind": "input", "id": "greeting", "text": "Greeting" }] }
        ] }] }] }"#,
    );
    assert!(shows(&app, "Basics"), "its own page");
    assert!(shows(&app, "hey"), "a setting's value in its cell");
    assert!(shows(&app, "Reset to defaults"));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Act {
        key: None,
        act: Act::Set {
            id: "loud".into(),
            value: "true".into(),
        },
    })));
    // The store writes on a thread of its own, once 500 ms pass quietly.
    let saved = || {
        app.client
            .app
            .plugins_page()
            .plugin(PLUGIN)
            .expect("installed")
            .settings
            .values
            .get("loud")
            .cloned()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while saved() != Some(yapfast_core::plugins::settings::Value::Bool(true))
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(
        saved(),
        Some(yapfast_core::plugins::settings::Value::Bool(true)),
        "saved"
    );
}

/// A `settings_form` row on a plugin's own page is its manifest's form, drawn
/// where the row is, with only the settings it names, between what the plugin
/// drew around it.
#[test]
fn a_plugins_own_page_embeds_its_settings_form() {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = super::preview();
    let source = folder_plugin_with(
        r#""settings": [
            { "key": "loud", "type": "bool", "label": "Loud mode" },
            { "key": "greeting", "type": "string", "label": "Greeting", "default": "hey" }
        ],"#,
    );
    load(&mut app, source.path());
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Open(
        PLUGIN.into(),
    ))));
    draw(
        &mut app,
        Slot::SettingsPage,
        r#"{ "rows": [
            { "cells": [{ "kind": "heading", "text": "Before the form" }] },
            { "cells": [{ "kind": "settings_form", "options": ["greeting"] }] },
            { "cells": [{ "text": "After the form" }] }
        ] }"#,
    );
    assert!(shows(&app, "Before the form"));
    assert!(shows(&app, "Greeting"), "the setting it names");
    assert!(shows(&app, "hey"), "with its value");
    assert!(!shows(&app, "Loud mode"), "and not the one it leaves out");
    assert!(shows(&app, "After the form"));
    // Naming no keys, it shows them all.
    draw(
        &mut app,
        Slot::SettingsPage,
        r#"{ "rows": [{ "cells": [{ "kind": "settings_form" }] }] }"#,
    );
    assert!(
        shows(&app, "Loud mode") && shows(&app, "Greeting"),
        "every setting"
    );
}

/// A rule like Text Replace's uses all eight fields, including four switches.
fn plugin_rules() -> (App, tempfile::TempDir) {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, data) = preview();
    let source = folder_plugin_with(
        r#""settings": [
            { "key": "rules", "type": "list", "label": "Rules", "fields": [
                { "key": "name", "type": "string", "label": "Name",
                  "pattern": "[a-z]+", "pattern_message": "Use lowercase letters." },
                { "key": "find", "type": "string", "label": "Find" },
                { "key": "replace", "type": "string", "label": "Replace with" },
                { "key": "regex", "type": "bool", "label": "Regular expression" },
                { "key": "case", "type": "bool", "label": "Match case" },
                { "key": "word", "type": "bool", "label": "Whole words only" },
                { "key": "only_if", "type": "string", "label": "Only if the message includes" },
                { "key": "on", "type": "bool", "label": "On", "default": true }
            ], "default": [{}] },
            { "key": "suffix", "type": "string", "label": "Suffix" }
        ],"#,
    );
    load(&mut app, source.path());
    app.shell.frame.height = 1800.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Open(
        PLUGIN.into(),
    ))));
    draw(
        &mut app,
        Slot::SettingsPage,
        r#"{ "rows": [{ "cells": [{ "kind": "settings_form" }] }] }"#,
    );
    (app, data)
}

#[test]
fn plugin_rules_keep_the_switches_and_actions_in_reach() {
    let (mut app, _data) = plugin_rules();
    for width in [1120.0, 800.0] {
        app.shell.frame.width = width;
        crate::window_bar::fit_window(&mut app);
        for label in [
            "Regular expression",
            "Match case",
            "Whole words only",
            "On",
            "Remove",
        ] {
            assert!(shows(&app, label), "{label} is visible at {width}");
        }
    }
    interact(&mut app, |ui| {
        ui.click("Regular expression").expect("toggle the rule");
    });
    let view = app.client.app.plugins_page();
    let values = view.plugin(PLUGIN).unwrap().settings.values.to_json();
    assert_eq!(values["rules"][0]["regex"], true);
}

#[test]
fn plugin_rules_save_when_leaving_without_enter() {
    use crate::settings::{Event, PluginEvent};
    use iced::widget::Id;

    let (mut app, _data) = plugin_rules();
    for (field, value) in [
        ("plugin-list-rules/0/find", "x.com"),
        ("plugin-list-rules/0/replace", "vxtwitter.com"),
        ("plugin-setting-suffix", "done"),
    ] {
        interact(&mut app, |ui| {
            ui.click(Id::new(field)).expect("a text field");
            ui.typewrite(value);
        });
    }
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Back)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Open(
        PLUGIN.into(),
    ))));
    assert!(shows(&app, "x.com"));
    assert!(shows(&app, "vxtwitter.com"));
    assert!(shows(&app, "done"));
}

#[test]
fn plugin_rules_save_the_last_field_when_settings_closes() {
    use crate::settings::Event;
    use iced::widget::Id;

    let (mut app, _data) = plugin_rules();
    interact(&mut app, |ui| {
        ui.click(Id::new("plugin-list-rules/0/find")).expect("Find");
        ui.typewrite("x.com");
    });
    let _ = app.update(crate::app::settings(Event::Close));
    let view = app.client.app.plugins_page();
    let values = view.plugin(PLUGIN).unwrap().settings.values.to_json();
    assert_eq!(values["rules"][0]["find"], "x.com");
}

#[test]
fn plugin_rules_move_with_their_edits_and_reject_invalid_values() {
    use iced::widget::Id;

    let (mut app, _data) = plugin_rules();
    interact(&mut app, |ui| {
        ui.click("Add").expect("another row");
    });
    interact(&mut app, |ui| {
        ui.click(Id::new("plugin-list-rules/1/name"))
            .expect("second row");
        ui.typewrite("second");
        ui.click("Move up").expect("move the edited row");
    });
    interact(&mut app, |ui| {
        ui.click(Id::new("plugin-list-rules/1/name"))
            .expect("other row");
        ui.typewrite("123");
        ui.click("Regular expression").expect("change a switch");
    });
    let view = app.client.app.plugins_page();
    let values = view.plugin(PLUGIN).unwrap().settings.values.to_json();
    assert_eq!(values["rules"][0]["name"], "second");
    assert_eq!(values["rules"][1]["name"], "");
    assert!(shows(&app, "123"), "the refused value stays editable");
    assert!(shows(&app, "Use lowercase letters."));
}

/// A Discord message's subject is its timeline id, `d:<id>`, on both of the
/// real paths a plugin's button about a message is pressed from: the hover
/// bar (`message.actions`) and the message's menu (`menu.message`).
#[test]
fn message_actions_and_menu_rows_name_the_message_by_its_timeline_id() {
    use crate::menus::MenuAct;

    const ITEM: &str = "d:1300000000000000001";
    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let button = |id: &str, label: &str| {
        format!(
            r#"{{ "rows": [{{ "cells": [{{ "kind": "button", "id": "{id}", "text": "{label}" }}] }}] }}"#
        )
    };
    draw(&mut app, Slot::HoverBar, &button("pin-it", "Pin it"));
    draw(
        &mut app,
        Slot::MenuMessage,
        &button("translate", "Translate"),
    );
    // A Discord message, as the timeline holds one.
    super::change(&mut app, |state| {
        let template = state.messages.last().cloned().expect("a message");
        let mut messages = (*state.messages).clone();
        messages.push(std::sync::Arc::new(yapfast_core::chat::ChatMessage {
            id: ITEM.trim_start_matches("d:").into(),
            item: ITEM.into(),
            body: "Which one is this".into(),
            timestamp: template.timestamp + 600,
            ..(*template).clone()
        }));
        state.messages = std::sync::Arc::new(messages);
    });
    let index = app
        .timeline
        .messages
        .iter()
        .position(|message| message.item == ITEM)
        .expect("the row");

    // The hover bar: each of its buttons pressed, as the bar draws them.
    let mut pressed = Vec::new();
    for at in 0..8 {
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(400.0, 40.0),
            crate::message::hover_bar::hover_bar(app.ctx(), index).expect("its bar"),
        );
        ui.point_at(iced::Point::new(3.0 + 16.0 + 32.0 * at as f32, 19.0));
        ui.simulate(iced_test::simulator::click());
        pressed.extend(ui.into_messages().filter_map(|message| match message {
            crate::app::Message::PluginAct(scope, act) => Some((scope, act)),
            _ => None,
        }));
    }
    let (scope, act) = pressed.first().expect("the plugin's hover button");
    assert_eq!(scope.slot, Slot::HoverBar);
    assert_eq!(
        scope.subject, ITEM,
        "the hover bar names the message by d:<id>"
    );
    assert!(matches!(act, crate::plugin_tree::Act::Set { id, .. } if id == "pin-it"));

    // The menu, opened on the row as a right click opens it.
    let _ = crate::menus::open_menu(&mut app, index, iced::Point::new(100.0, 100.0));
    let menu = app.win.menu.as_ref().expect("the message's menu");
    let subjects: Vec<&str> = menu
        .rows
        .iter()
        .filter_map(|row| match &row.act {
            MenuAct::PluginAct(scope, _) if scope.slot == Slot::MenuMessage => {
                Some(scope.subject.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(subjects, vec![ITEM], "the menu's row names it by d:<id>");
}

/// A row a plugin's manifest adds to the message menu shows there, under
/// the menu's own, and choosing it names the plugin and its plain action.
#[test]
fn a_manifest_menu_row_shows_in_the_message_menu() {
    use crate::menus::MenuAct;
    use yapfast_core::plugins::Input;

    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""menus": [{ "target": "message", "label": "Answer with AI", "action": "answer", "icon": "search" },
                     { "target": "message", "label": "Copy Text", "action": "copy" }],"#,
    );
    load(&mut app, source.path());
    let index = app.timeline.messages.len() - 1;
    let _ = crate::menus::open_menu(&mut app, index, iced::Point::new(100.0, 100.0));
    let menu = app.win.menu.as_ref().expect("the message's menu");
    let row = menu
        .rows
        .iter()
        .find(|row| row.label == "Answer with AI")
        .expect("the plugin's row");
    let MenuAct::Plugin(Input::Menu { plugin, action, .. }) = &row.act else {
        panic!("the plugin's act, not {:?}", row.act);
    };
    assert_eq!((plugin.as_str(), action.as_str()), (PLUGIN, "answer"));
    // One line over the plugin's rows, its icon drawn, and one line high
    // unless its words are another row's too.
    assert!(row.separated);
    assert_eq!(row.icon, Some(crate::icons::Icon::Search));
    assert_eq!(row.subtitle, None);
    let copies: Vec<_> = menu
        .rows
        .iter()
        .filter(|row| row.label.eq_ignore_ascii_case("copy text"))
        .collect();
    assert_eq!(copies.len(), 2, "Yapfast's and the plugin's");
    let theirs = copies.last().expect("the plugin's copy row");
    assert!(
        !theirs.separated,
        "under the same line as the plugin's first"
    );
    assert_eq!(
        theirs.subtitle.as_deref(),
        Some("Window Test"),
        "named, as its words are Yapfast's too"
    );
}

/// On a person's own dark profile colours, a light theme's plugin section
/// paints with the card's light inks, as the card's own words do, not the
/// theme's dark ones; on a plain card it keeps the theme's.
#[test]
fn a_profile_section_takes_the_cards_inks() {
    use crate::profile::look::Inks;

    let (app, _data) = preview();
    let latte = app.themes.find("catppuccin-latte").expect("a light theme");
    let kept = crate::plugin_slots::Kept::default();
    let navy = Inks::new(&latte, Some([0x1a2340, 0x0b1020]), iced::Color::BLACK);
    let pink = Inks::new(&latte, Some([0xfde2e4, 0xffc8dd]), iced::Color::BLACK);
    let plain = Inks::new(&latte, None, latte.raised);
    let on = |inks: &Inks| kept.card(&latte, inks).text;
    assert_eq!(on(&navy), navy.ink, "white words on a navy card");
    assert_eq!(on(&pink), pink.ink, "dark words on a pale one");
    assert_eq!(on(&plain), latte.text, "the theme's own on a plain card");
    assert_eq!(kept.card(&latte, &navy).muted, navy.ink3);
}

/// An image cell on Discord's CDN (an avatar `people.get` gave) is asked of
/// the core's picture store with the avatars on screen, needing no
/// `images.web`, and shows once the store holds it.
#[test]
fn a_discord_cdn_picture_in_a_cell_comes_through_the_picture_store() {
    const AVATAR: &str = "https://cdn.discordapp.com/avatars/2/a.png";
    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    draw(
        &mut app,
        Slot::Banner,
        &format!(r#"{{ "rows": [{{ "cells": [{{ "kind": "image", "src": "{AVATAR}" }}] }}] }}"#),
    );
    assert!(
        app.pictures_shown(false).iter().any(|url| url == AVATAR),
        "the window wants it as it wants an avatar"
    );
    let key = crate::plugin_tree::image_key(PLUGIN, AVATAR);
    assert!(!matches!(app.plugin_kept.images.get(&key), Some(Some(_))));
    super::change(&mut app, |state| {
        state.pictures.insert(
            AVATAR.to_owned(),
            std::sync::Arc::new(yapfast_core::chat::Picture {
                width: 4,
                height: 4,
                rgba: yapfast_core::chat::Pixels::new(4, 4, vec![200; 64]),
                ..Default::default()
            }),
        );
    });
    assert!(
        matches!(app.plugin_kept.images.get(&key), Some(Some(_))),
        "the cell shows the store's picture"
    );
    super::change(&mut app, |state| {
        state.pictures.remove(AVATAR);
    });
    assert!(
        !app.plugin_kept.images.contains_key(&key),
        "and lets go of it with the store"
    );
    // The other order: a drawing disappears before its source is evicted.
    super::change(&mut app, |state| {
        state.pictures.insert(
            AVATAR.to_owned(),
            std::sync::Arc::new(yapfast_core::chat::Picture {
                width: 4,
                height: 4,
                rgba: yapfast_core::chat::Pixels::new(4, 4, vec![200; 64]),
                ..Default::default()
            }),
        );
    });
    assert!(app.plugin_kept.images.contains_key(&key));
    draw(
        &mut app,
        Slot::Banner,
        r#"{ "rows": [{ "cells": [{ "kind":"text","text":"done" }] }] }"#,
    );
    assert!(!app.plugin_kept.images.contains_key(&key));
}

/// A folder preview has no plugin store. Its toast keeps its asset until
/// the last frame of the closing animation.
#[test]
fn a_preview_toast_keeps_its_picture_until_the_fade_ends() {
    let (mut app, _data) = preview();
    assert!(app.client.state().plugins.is_none());
    app.client
        .app
        .enable_plugins(vec![yapfast_core::plugins::ui::PluginName {
            id: PLUGIN.into(),
            name: "Preview".into(),
        }]);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/widgets");
    app.plugin_kept.folders.insert(PLUGIN.into(), folder);
    draw(
        &mut app,
        Slot::Toast,
        r#"{ "rows": [{ "cells": [{ "kind": "image", "src": "asset:art/chart.png" }] }] }"#,
    );
    let key = crate::plugin_tree::image_key(PLUGIN, "asset:art/chart.png");
    assert!(matches!(app.plugin_kept.images.get(&key), Some(Some(_))));
    super::change(&mut app, |state| {
        let slots = state.plugin_slots.as_mut().expect("preview slots");
        assert!(slots.clear(PLUGIN, Slot::Toast));
    });
    assert!(matches!(app.plugin_kept.images.get(&key), Some(Some(_))));
    app.plugin_kept.toasts.finish();
    let _ = app.sync();
    assert!(!app.plugin_kept.images.contains_key(&key));
}

/// A decoration's `hide` takes its row out of the timeline, and `hide_media`
/// takes a row's pictures and files out of it, the text staying; turning the
/// plugin off brings both back.
#[test]
fn a_decoration_hides_its_row_or_its_pictures_and_files() {
    use yapfast_core::chat::{Attachment, ChatMessage, Placement};
    use yapfast_core::plugins::slots::Hidden;

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let attachment = |name: &str, image: bool| Attachment {
        from_embed: false,
        name: name.into(),
        size: Some(12),
        image,
        dimensions: image.then_some((40, 30)),
        preview: None,
        preview_failed: false,
        placement: Placement::Message,
        gif: None,
        spoiler: image,
        video: false,
        audio: false,
        url: None,
        description: None,
    };
    super::change(&mut app, |state| {
        let template = state.messages.last().cloned().expect("a message");
        let said = |item: &str, body: &str, at: u64, attachments: Vec<Attachment>| {
            std::sync::Arc::new(ChatMessage {
                id: item.into(),
                item: item.into(),
                body: body.into(),
                timestamp: template.timestamp + at,
                attachments,
                ..(*template).clone()
            })
        };
        state.messages = std::sync::Arc::new(vec![
            said("h1", "Nobody should read this", 600, Vec::new()),
            said(
                "h2",
                "Look at these",
                660,
                vec![
                    attachment("kitten.png", true),
                    attachment("notes.txt", false),
                ],
            ),
        ]);
    });
    assert!(shows(&app, "Nobody should read this"));
    assert!(shows(&app, "SPOILER"), "the picture, covered as a spoiler");
    assert!(shows(&app, "notes.txt"), "the file's card");

    let decorate = |app: &mut App, item: &str, hide: Hidden| {
        let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
        assert!(slots.decorate(PLUGIN, item, None, hide));
        // The core hands the timeline a new list when a decoration moves.
        super::change(app, |state| {
            state.messages = std::sync::Arc::new((*state.messages).clone());
        });
    };
    decorate(
        &mut app,
        "h1",
        Hidden {
            row: true,
            ..Hidden::default()
        },
    );
    decorate(
        &mut app,
        "h2",
        Hidden {
            media: true,
            ..Hidden::default()
        },
    );
    assert!(!present(&app, "Nobody should read this"), "the hidden row");
    assert!(shows(&app, "Look at these"), "the other row's text stays");
    assert!(!present(&app, "SPOILER"), "its picture goes");
    assert!(!present(&app, "notes.txt"), "and its file");
    let index = |app: &App, item: &str| {
        app.timeline
            .messages
            .iter()
            .position(|message| message.item == item)
            .expect("the row")
    };
    let hidden = index(&app, "h1");
    assert!(app.timeline.looks[hidden].body.plugin_hidden);
    assert!(
        app.timeline.looks[index(&app, "h2")].first,
        "the row after a hidden one shows its author"
    );

    // The plugin turned off: what it hid comes back.
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.forget(PLUGIN));
    super::change(&mut app, |state| {
        state.messages = std::sync::Arc::new((*state.messages).clone());
    });
    assert!(shows(&app, "Nobody should read this"));
    assert!(shows(&app, "SPOILER"));
    assert!(shows(&app, "notes.txt"));
}

/// A plugin's keybind action is offered on the Keybinds page as
/// "<plugin>: <label>", a binding to it is watched by its own id, and keys
/// Yapfast already uses are refused for it with a note.
#[test]
fn a_plugins_keybind_action_is_offered_and_refuses_taken_keys() {
    use crate::settings::{Event, Section, keybinds};
    use yapfast_core::keybinds::{Action, Key, Shortcut};
    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""permissions": { "capabilities": ["keybinds"] },
        "keybinds": [{ "action": "next", "label": "Next song" }],"#,
    );
    load(&mut app, source.path());
    let _ = app.update(crate::app::settings(Event::Open(Section::Keybinds)));
    let _ = app.update(crate::app::settings(Event::Keybind(keybinds::Event::Add)));
    let row = app.layout.keybinds.len() - 1;
    let _ = app.update(crate::app::settings(Event::Keybind(
        keybinds::Event::Action(row, Action::OFFERED.len()),
    )));
    let binding = app.layout.keybinds[row].clone();
    assert_eq!(binding.action, Action::Plugin);
    let plugin = binding.plugin.clone().expect("the plugin's action");
    assert_eq!(plugin.plugin, PLUGIN);
    assert_eq!(plugin.action, "next");
    let _ = app.sync();
    assert!(
        shows(&app, "Window Test: Next song"),
        "named by plugin and label"
    );

    // Push to talk's key is Yapfast's: a plugin's action can't have it.
    let v = Key {
        scancode: 47,
        name: "V".into(),
        trigger: Some("v".into()),
    };
    app.layout.voice.push_to_talk_key = Shortcut::new(vec![v.clone()]);
    let record = |app: &mut App, key: &Key| {
        let _ = app.update(crate::app::settings(Event::Record(
            keybinds::Target::Row(row),
            true,
        )));
        for pressed in [true, false] {
            let _ = app.update(crate::app::settings(Event::Heard(keybinds::Heard::Key {
                key: key.clone(),
                pressed,
                escape: false,
            })));
        }
        let _ = app.sync();
    };
    record(&mut app, &v);
    assert!(app.layout.keybinds[row].keys.is_none(), "refused");
    assert!(
        shows(
            &app,
            "Yapfast already uses those keys, so a plugin can't have them. Record others."
        ),
        "and said so"
    );
    let n = Key {
        scancode: 49,
        name: "N".into(),
        trigger: Some("n".into()),
    };
    record(&mut app, &n);
    assert_eq!(
        app.layout.keybinds[row]
            .keys
            .as_ref()
            .map(Shortcut::name)
            .as_deref(),
        Some("N")
    );
    let watched = crate::keybinds::watched(&app.layout);
    assert!(
        watched
            .iter()
            .any(|watched| watched.action == Action::PluginBinding(binding.id)),
        "watched by its binding's id, so a press finds its action"
    );
}

/// The interface changes that were checked and listed but drew nothing do now:
/// a built-in row relabelled, moved and hidden, the gap between messages, a
/// channel row's height, and a part drawn by the plugin that replaces it.
#[test]
fn the_replaced_parts_rows_and_the_last_two_sizes_apply() {
    use crate::menus::MenuAct;
    use yapfast_core::application::MenuChoice as C;
    use yapfast_core::plugins::ui::{NetworkName, Subject, Target};

    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""permissions": { "capabilities": ["ui.modify"] },
        "ui": { "menu": [
                  { "target": "channel", "row": "copy-link", "label": "Copy channel link" },
                  { "target": "channel", "row": "mark-read", "after": "copy-id" },
                  { "target": "channel", "row": "invite", "hide": true } ],
                "parts": { "replace": ["timeline.intro"] },
                "sizes": { "message-gap": 6, "channel-row-height": 40 } },"#,
    );
    load(&mut app, source.path());
    assert_eq!(crate::plugins_ui::message_gap(), Some(6.0));
    assert_eq!(crate::plugins_ui::channel_row(), Some(40.0));
    assert_eq!(crate::timeline::row_gap(), 3.0, "half above, half under");
    assert_eq!(crate::sidebar::channel_row(), 40.0);

    let row = |choice: C, label: &'static str| crate::menus::MenuRow {
        act: MenuAct::Place(choice),
        label: label.into(),
        icon: None,
        danger: false,
        separated: false,
        disabled: false,
        subtitle: None,
        check: Default::default(),
        key: String::new(),
        submenu: Vec::new(),
        side: Vec::new(),
        shortcut: None,
        click: None,
    };
    let mut rows = vec![
        row(C::MarkRead, "Mark As Read"),
        row(C::Invite, "Invite People"),
        row(C::CopyLink, "Copy Link"),
        row(C::CopyId, "Copy Channel ID"),
        row(C::DeleteChannel, "Delete Channel"),
    ];
    let subject = Subject {
        network: NetworkName::Discord,
        own: false,
        dm: false,
        has_attachment: false,
        has_embeds: false,
        voice: false,
        is_bot: false,
        roles: &[],
        granted: &[],
    };
    let overrides = app.plugin_ui.clone().expect("the plugin's changes");
    crate::plugins_ui::edit_rows(&overrides, Target::Channel, &subject, &mut rows);
    let labels: Vec<&str> = rows.iter().map(|row| row.label.as_ref()).collect();
    assert_eq!(
        labels,
        [
            "Copy channel link",
            "Copy Channel ID",
            "Mark As Read",
            "Delete Channel"
        ],
        "relabelled, moved after Copy ID, Invite hidden, the danger row untouched"
    );
    assert_eq!(
        rows[0].subtitle.as_deref(),
        Some("Renamed by the Window Test plugin"),
        "a renamed row says whose words they are"
    );

    // The welcome is Yapfast's until the plugin draws, then the plugin's,
    // credited.
    draw(
        &mut app,
        Slot::TimelineIntro,
        r#"{ "rows": [{ "cells": [{ "kind": "text", "text": "A welcome of its own" }] }] }"#,
    );
    let welcome = crate::plugin_slots::replaced(app.ctx(), Slot::TimelineIntro, "", true);
    assert!(
        welcome.is_some(),
        "the replacing plugin's tree draws in its place"
    );
}

/// A link a plugin offers to open in an app shows the leaving dialog with the
/// offer beside Visit site, credited, and the offer's address is what opens.
#[test]
fn a_link_offer_shows_in_the_leaving_dialog_under_its_plugins_name() {
    use yapfast_core::application::plugins::{LinkAsk, LinkOfferShown};

    let (mut app, _data) = preview();
    app.leaving = Some("https://open.spotify.com/track/1".into());
    app.client.app.state.plugin_link = Some(LinkAsk {
        url: "https://open.spotify.com/track/1".into(),
        ids: vec![1],
        offers: vec![LinkOfferShown {
            plugin: yapfast_plugin_api::PluginId::parse("com.example.extras").expect("an id"),
            name: "Extras".into(),
            label: "Open in Spotify".into(),
            uri: "spotify:track:1".into(),
        }],
    });
    let _ = app.sync();
    assert!(shows(&app, "Leaving Yapfast"), "the dialog still asks");
    assert!(shows(&app, "Open in Spotify"));
    assert!(shows(&app, "Offered by the Extras plugin"));
    assert!(
        shows(&app, "Visit site"),
        "and the browser is still a choice"
    );
    interact(&mut app, |ui| {
        ui.click("Open in Spotify").expect("the offer");
    });
    assert!(
        app.leaving.is_none(),
        "the dialog closes once a choice is made"
    );
    assert!(app.client.app.state.plugin_link.is_none());
}

/// The window's title takes a plugin's words after Yapfast's own, and a
/// plugin's sound says whose it is while it plays.
#[test]
fn the_title_and_a_playing_sound_name_their_plugin() {
    use yapfast_core::application::plugins::{PlayingShown, TitleShown};

    let (mut app, _data) = preview();
    let plugin = yapfast_plugin_api::PluginId::parse("com.example.extras").expect("an id");
    app.client.app.state.plugin_title = Some(TitleShown {
        plugin: plugin.clone(),
        name: "Extras".into(),
        suffix: "ready in 1.2 s".into(),
    });
    let title = app.title(iced::window::Id::unique());
    assert!(title.ends_with("Yapfast · ready in 1.2 s"), "{title}");
    app.client.app.state.plugin_playing = Some(PlayingShown {
        plugin,
        name: "Extras".into(),
        at: yapfast_core::clock::now_ms(),
    });
    let _ = app.sync();
    assert!(shows(&app, "The Extras plugin is playing a sound"));
}

/// A plugin's order for the quick switcher's search reorders and filters the
/// list, and the list says whose order it is.
#[test]
fn the_switcher_shows_a_plugins_order_and_says_so() {
    use yapfast_core::application::plugins::SwitcherRanking;

    let (mut app, _data) = preview();
    app.client.app.state.switcher = Some("e".into());
    let _ = app.sync();
    let found: Vec<String> = app
        .quick
        .places
        .iter()
        .map(|place| place.id.clone())
        .collect();
    assert!(found.len() >= 2, "the preview has places: {found:?}");
    let order = vec![found[1].clone(), found[0].clone()];
    app.client.app.state.plugin_switcher = Some(SwitcherRanking {
        plugin: yapfast_plugin_api::PluginId::parse("com.example.extras").expect("an id"),
        name: "Extras".into(),
        query: "e".into(),
        order: order.clone(),
    });
    let _ = app.sync();
    let shown: Vec<String> = app
        .quick
        .places
        .iter()
        .map(|place| place.id.clone())
        .collect();
    assert_eq!(shown, order, "its order, and only the places it kept");
    assert!(shows(&app, "Sorted by the Extras plugin"));
}

// Round 14b's window tests, in a file of their own.
#[path = "plugins_more.rs"]
mod more;

// A voice row with a plugin's badge, in a narrow sidebar.
#[path = "plugins_voice_row.rs"]
mod voice_row;

// Round 19's window tests, in a file of their own.
#[path = "plugins_r19.rs"]
mod r19;

// Safe mode and plugin settings in Settings' search.
#[path = "plugins_safe.rs"]
mod safe;

// Round 20's window tests, in a file of their own.
#[path = "plugins_r20.rs"]
mod r20;

#[path = "plugins_r21.rs"]
mod r21;

// Every key for the plugins that listen (`key_down`, `key_up`).
#[path = "plugins_keys.rs"]
mod keys;

// A plugin's number field: its steppers and its range.
#[path = "plugins_number.rs"]
mod number;

// The panes plugins move (`ui.open_beside`'s split, `ui.fold_panes`).
#[path = "plugins_panes.rs"]
mod panes;

#[test]
fn a_plugin_taking_alt_clicks_does_not_take_channel_navigation() {
    use crate::shortcuts::{self, Shortcut};
    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""row_clicks": ["alt"], "permissions": { "capabilities": ["channels.decorate"] },"#,
    );
    load(&mut app, source.path());
    let plugins = app.client.state().plugins.as_ref().expect("loaded plugin");
    assert!(plugins.row_click_taker("alt").is_some());
    app.modifiers = iced::keyboard::Modifiers::ALT;
    let _ = shortcuts::update(&mut app, Shortcut::NextChannel);
    assert_eq!(app.client.state().selected.as_deref(), Some("games"));
}

/// What a plugin marks a channel row with draws on it (`ui.mark_row`): a
/// badge after the name, and a row it hides leaves the list unless it's open.
/// A voice channel's person takes a badge of their own.
#[test]
fn a_plugin_marks_and_hides_channel_rows() {
    use yapfast_core::plugins::slots::{Badge, RowMark};
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let rooms: Vec<(String, String, Vec<String>)> = app
        .sidebar
        .rows
        .iter()
        .filter_map(|row| match row {
            crate::sidebar::SideRow::Room(room) if !room.selected && !room.direct => Some((
                room.id.clone(),
                room.name.clone(),
                room.people.iter().map(|person| person.id.clone()).collect(),
            )),
            _ => None,
        })
        .collect();
    let (marked, _, _) = rooms.first().expect("a channel row").clone();
    let badge = |text: &str| Badge::parse(&serde_json::json!({ "text": text })).expect("a badge");
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.mark_row(
        PLUGIN,
        &marked,
        None,
        Some(RowMark {
            badges: vec![badge("HOT")],
            ..RowMark::default()
        }),
    ));
    let _ = app.sync();
    assert!(shows(&app, "HOT"), "the badge after the channel's name");

    let (hidden, name, _) = rooms
        .iter()
        .find(|(id, name, _)| {
            *id != marked && rooms.iter().filter(|(_, n, _)| n == name).count() == 1
        })
        .expect("a second channel")
        .clone();
    assert!(shows(&app, &name));
    let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.mark_row(
        PLUGIN,
        &hidden,
        None,
        Some(RowMark {
            hidden: true,
            ..RowMark::default()
        }),
    ));
    let _ = app.sync();
    assert!(
        !app.sidebar
            .rows
            .iter()
            .any(|row| matches!(row, crate::sidebar::SideRow::Room(room) if room.id == hidden)),
        "the hidden row left the list"
    );

    if let Some((room, _, people)) = rooms.iter().find(|(_, _, people)| !people.is_empty()) {
        let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
        assert!(slots.mark_row(
            PLUGIN,
            room,
            Some(&people[0]),
            Some(RowMark {
                badges: vec![badge("VIP")],
                ..RowMark::default()
            }),
        ));
        let _ = app.sync();
        assert!(shows(&app, "VIP"), "the badge after the person's name");
    }
}

/// A plugin's side panel (`aside`) shows beside the conversation with its
/// title and Close, and closing it hands the plugin `dismissed`.
#[test]
fn a_plugins_side_panel_shows_beside_the_conversation() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    super::change(&mut app, |state| {
        state.selected = Some("discord:10:11".into());
        state.room_ready = true;
    });
    assert!(!crate::plugin_slots::aside_shown(&app));
    draw(
        &mut app,
        Slot::Aside,
        r#"{ "rows": [{ "cells": [{ "kind": "title", "text": "Mod notes" }] },
                      { "cells": [{ "text": "Nothing flagged today" }] }] }"#,
    );
    assert!(crate::plugin_slots::aside_shown(&app));
    assert!(shows(&app, "Mod notes"), "its title in the head");
    assert!(shows(&app, "Nothing flagged today"), "its drawing");
    // Close takes it away at once, and the plugin hears `dismissed`.
    {
        let handle = app.client.runtime().handle();
        let _entered = handle.enter();
        let _ = app.update(crate::plugin_slots::dismissed(PLUGIN, Slot::Aside));
    }
    let _ = app.sync();
    assert!(!crate::plugin_slots::aside_shown(&app), "closed");
}

/// A toast `ui.toast` made, as the bridge hands it over: its own card with
/// the title, where it's from and its words, one per toast.
fn toast_tree(name: &str, title: &str, words: &str, room: Option<&str>) -> Tree {
    let mut tree = Tree::parse(
        &serde_json::json!({ "rows": [{ "cells": [{ "kind": "text", "text": words }] }] })
            .to_string(),
    )
    .expect("a tree");
    tree.subject = Some(format!("n:{name}"));
    tree.click =
        yapfast_core::plugins::ui::Click::asked(room.map(str::to_owned), Some(name.into()))
            .map(Box::new);
    tree.toast = Some(Box::new(yapfast_core::plugins::ui::ToastCard {
        title: title.to_owned(),
        from: if room.is_some() {
            String::new()
        } else {
            "Somewhere".to_owned()
        },
        ..Default::default()
    }));
    tree
}

/// Toasts stack as cards of their own, the newest few shown and the rest
/// counted; each closes alone, its clock held while the pointer is on one.
#[test]
fn toasts_are_cards_of_their_own() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    // A server's channel, which a toast naming it says it came from.
    let (room, place) = {
        let state = app.client.state();
        let server = state
            .servers
            .iter()
            .find(|server| !server.channels.is_empty())
            .expect("a server");
        let channel = &server.channels[0];
        let listed = state
            .rooms
            .iter()
            .find(|room| &room.id == channel)
            .expect("its channel");
        (
            channel.clone(),
            format!("{} \u{203a} #{}", server.name, listed.name),
        )
    };
    for (name, title) in [
        ("1", "Marcus"),
        ("2", "Priya"),
        ("3", "Bartholomew"),
        ("4", "Dana"),
    ] {
        let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
        let room = (name == "4").then_some(room.as_str());
        assert!(slots.set(
            PLUGIN,
            Slot::Toast,
            toast_tree(name, title, "hello there", room)
        ));
    }
    let _ = app.sync();
    // Three show (the newest), the oldest is counted.
    assert!(!shows(&app, "Marcus"), "the oldest waits");
    for title in ["Priya", "Bartholomew", "Dana"] {
        assert!(shows(&app, title), "{title}'s toast shows");
    }
    assert!(shows(&app, "+1 more"), "the rest are counted");
    assert!(shows(&app, "Somewhere"), "where it came from");
    // A toast naming a room says where that is, as the sidebar names it.
    assert!(shows(&app, &place), "the room's place shows: {place}");
    // Held while the pointer is on one: its time doesn't run out.
    let key = crate::plugin_toasts::key(PLUGIN, Some("n:2"));
    crate::plugin_toasts::act(
        &mut app,
        crate::plugin_toasts::Act::Hover(Some(key.clone())),
    );
    app.plugin_kept
        .toasts
        .age(std::time::Duration::from_secs(60));
    crate::plugin_toasts::act(&mut app, crate::plugin_toasts::Act::Tick);
    let _ = app.sync();
    assert!(shows(&app, "Priya"), "held while pointed at");
    // Its X closes it alone.
    crate::plugin_toasts::act(&mut app, crate::plugin_toasts::Act::Close(key));
    app.plugin_kept.toasts.finish();
    let _ = app.sync();
    assert!(!shows(&app, "Priya"), "closed");
    assert!(shows(&app, "Dana"), "the others stay");
    assert!(shows(&app, "Marcus"), "the waiting one moves up");
    // Clear all.
    crate::plugin_toasts::act(&mut app, crate::plugin_toasts::Act::CloseAll);
    app.plugin_kept.toasts.finish();
    let _ = app.sync();
    assert!(!shows(&app, "Dana") && !shows(&app, "Marcus"), "all closed");
    assert!(
        app.client
            .state()
            .plugin_slots
            .as_deref()
            .is_some_and(|slots| !slots.any(Slot::Toast)),
        "the core let them go"
    );
    // Where they show, which is on top, how many and how long: Settings ›
    // Plugins › Options.
    let _ = app.update(crate::app::settings(crate::settings::Event::Open(
        crate::settings::Section::Plugins,
    )));
    let _ = app.update(crate::app::settings(crate::settings::Event::Plugin(
        crate::settings::PluginEvent::Tab(crate::settings::PluginTab::Options),
    )));
    for words in [
        "Where they show",
        "Newest toast",
        "Shown at once",
        "Each stays",
    ] {
        assert!(present(&app, words), "{words}");
    }
}

/// A voice message's menu takes the `voice_message` target's rows after the
/// message's, about its recording (`<message>:0`); another message's doesn't.
#[test]
fn a_voice_messages_menu_takes_the_voice_message_rows() {
    use crate::menus::MenuAct;
    use yapfast_core::plugins::Input;

    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""menus": [{ "target": "voice_message", "label": "Download audio", "action": "download" }],"#,
    );
    load(&mut app, source.path());
    let index = app.timeline.messages.len() - 1;
    let labels = |app: &App| -> Vec<String> {
        app.win
            .menu
            .as_ref()
            .map(|menu| menu.rows.iter().map(|row| row.label.to_string()).collect())
            .unwrap_or_default()
    };
    let _ = crate::menus::open_menu(&mut app, index, iced::Point::new(100.0, 100.0));
    assert!(!labels(&app).contains(&"Download audio".to_owned()));
    app.win.menu = None;

    super::change(&mut app, |state| {
        let mut messages: Vec<_> = state.messages.iter().cloned().collect();
        let last = messages.last_mut().expect("a message");
        *last = std::sync::Arc::new(yapfast_core::chat::ChatMessage {
            voice: Some(yapfast_core::chat::VoiceMessage {
                duration_ms: 5_000,
                waveform: std::sync::Arc::from(vec![128; 32]),
            }),
            ..(**last).clone()
        });
        state.messages = std::sync::Arc::new(messages);
    });
    let item = app
        .client
        .state()
        .messages
        .last()
        .expect("a message")
        .item
        .clone();
    let index = app.timeline.messages.len() - 1;
    let _ = crate::menus::open_menu(&mut app, index, iced::Point::new(100.0, 100.0));
    let menu = app.win.menu.as_ref().expect("the voice message's menu");
    let row = menu
        .rows
        .iter()
        .find(|row| row.label == "Download audio")
        .expect("the plugin's row");
    let MenuAct::Plugin(Input::Menu { target, action, .. }) = &row.act else {
        panic!("the plugin's act, not {:?}", row.act);
    };
    assert_eq!(action, "download");
    assert_eq!(*target, format!("{item}:0"));
}

/// What a plugin draws in `friends.add` shows on the Add Friend page,
/// under the username's box, titled by its first row; nowhere else.
#[test]
fn a_plugins_section_shows_on_the_add_friend_page() {
    use yapfast_core::application::{Action, AddFriend, DmScreen, Navigation};
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    draw(
        &mut app,
        Slot::FriendsAdd,
        r#"{ "rows": [{ "cells": [{ "kind": "title", "text": "Your Friend Codes" }] },
                      { "cells": [{ "text": "abc123, 3 uses left" }] }] }"#,
    );
    assert!(!shows(&app, "abc123, 3 uses left"), "only on its page");
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    app.client.dispatch(Action::OpenDmScreen(DmScreen::Friends));
    super::change(&mut app, |state| {
        state.add_friend = Some(AddFriend::default());
    });
    assert!(shows(&app, "Add Friend"));
    assert!(shows(&app, "Your Friend Codes"));
    assert!(shows(&app, "abc123, 3 uses left"));
}

/// The keys a plugin's manifest suggests for a keybind action are bound
/// once it is on, as a keybind of the page's own; one the person removes
/// isn't bound again, and keys another keybind has are left alone.
#[test]
fn a_plugins_suggested_keys_are_bound_once() {
    use yapfast_core::keybinds::Action;
    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""permissions": { "capabilities": ["keybinds"] },
           "keybinds": [{ "action": "up", "label": "Reply up", "default": "Ctrl+Shift+Up" },
                        { "action": "down", "label": "Reply down", "default": "ctrl+shift+up" },
                        { "action": "plain", "label": "Nothing suggested" }],"#,
    );
    load(&mut app, source.path());
    let _ = app.sync();
    let bound = |app: &App| -> Vec<(String, String)> {
        app.layout
            .keybinds
            .iter()
            .filter(|binding| binding.action == Action::Plugin)
            .filter_map(|binding| {
                Some((
                    binding.plugin.as_ref()?.action.clone(),
                    binding.keys.as_ref()?.name(),
                ))
            })
            .collect()
    };
    assert_eq!(
        bound(&app),
        [("up".to_owned(), "Ctrl + Shift + Up".to_owned())],
        "the second asks for keys the first has"
    );
    assert_eq!(app.layout.plugin_keybind_defaults.len(), 2);
    // Removed by the person: not bound again, even when looked at anew.
    app.layout
        .keybinds
        .retain(|binding| binding.action != Action::Plugin);
    app.keybinds.plugins_seen = None;
    let _ = app.sync();
    assert!(bound(&app).is_empty());
}

/// A plugin's page and another tab each start at the top of the page, not
/// where the last one was scrolled to.
#[test]
fn a_plugin_page_opens_at_its_top() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    for event in [
        PluginEvent::Open(PLUGIN.into()),
        PluginEvent::Back,
        PluginEvent::Tab(PluginTab::Browse),
    ] {
        let label = format!("{event:?}");
        let task = app.update(crate::app::settings(Event::Plugin(event)));
        assert!(task.units() > 0, "{label} scrolls the page");
    }
    let task = app.update(crate::app::settings(Event::Plugin(PluginEvent::Dropdown(
        None,
    ))));
    assert_eq!(task.units(), 0, "a click on the page keeps its place");
}

/// The middle of each text in view that reads `text`, top to bottom.
fn each(app: &App, text: &str) -> Vec<iced::Point> {
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let mut found = Vec::new();
    let _ = ui.find(|candidate: Candidate<'_>| {
        if let Candidate::Text {
            content,
            visible_bounds: Some(bounds),
            ..
        } = candidate
            && content == text
        {
            found.push(bounds.center());
        }
        None::<()>
    });
    found
}

/// A description of several lines, which a card cuts to two.
const LONG: &str = "Shows people's pronouns beside their names, in the message list, the \
                    member list and on their profile card. It asks PronounDB for each \
                    person it hasn't seen yet and keeps the answer for a day, so a \
                    busy server costs a few requests, and people who set none show \
                    nothing. A long description such as this one has room in its \
                    review, and two lines of it on its card.";

/// A marketplace of `count` plugins, as if its registry was just read: the
/// helper that reads one isn't here. The third has a long description.
fn marketplace_of(app: &mut App, count: usize) {
    use yapfast_core::plugins::{marketplace, page};

    let ids: Vec<String> = (0..count)
        .map(|at| format!("org.example.sample-{at}"))
        .collect();
    let entries: Vec<(String, String)> = ids
        .iter()
        .enumerate()
        .map(|(at, id)| {
            let written = serde_json::json!({
                "api": 2,
                "id": id,
                "name": format!("Sample {at}"),
                "version": "1.0.0",
                "description": if at == 2 { LONG } else { "A sample plugin." },
                "authors": ["Ada"],
                "tags": [if at % 2 == 0 { "even" } else { "odd" }, "sample"],
                "category": if at % 2 == 0 { "Chat" } else { "Tools" },
                "repo": "https://localhost:9/ada/sample",
                "path": "",
                "rev": "a".repeat(40),
                "sha256": "0".repeat(64),
                "source": "https://localhost:9/ada/sample",
                "license": "MIT"
            });
            (format!("plugins/{id}.json"), written.to_string())
        })
        .collect();
    let index = serde_json::json!({ "api": 2, "plugins": ids, "delisted": [] });
    let catalog = marketplace::Catalog::read(
        marketplace::REGISTRY,
        &"a".repeat(40),
        &index.to_string(),
        &entries,
        &[],
    )
    .expect("a registry");
    let page = &mut app.client.app.plugin_page;
    page.catalog = page::Catalog::Ready(std::sync::Arc::clone(&catalog.listings));
    page.registry = Some(std::sync::Arc::new(catalog));
    page.open = true;
    if let Some(settings) = app.win.settings.get() {
        settings.plugins.forget();
    }
}

/// Browse lays the plugins out as cards, two or more across, each with at
/// most two lines of its description, and its order is kept for the next start.
#[test]
fn browse_lays_plugins_out_as_cards() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, data) = super::preview();
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let go = |app: &mut App, event| {
        let _ = app.update(crate::app::settings(Event::Plugin(event)));
    };
    go(&mut app, PluginEvent::Tab(PluginTab::Browse));
    marketplace_of(&mut app, 0);
    assert!(present(&app, "No plugins are listed yet."));
    marketplace_of(&mut app, 30);
    assert!(present(&app, "Browse 30"), "the tab counts them");
    let cards = each(&app, "Install");
    let columns: std::collections::BTreeSet<i32> = cards.iter().map(|at| at.x as i32).collect();
    assert!(columns.len() >= 2, "cards go across: {cards:?}");
    assert!(!present(&app, LONG));

    go(
        &mut app,
        PluginEvent::SortMarket(crate::settings::MarketSort::Reach),
    );
    crate::layout::flush(data.path());
    assert_eq!(
        super::start(&data, true).layout.plugin_market_sort,
        "reach",
        "kept for the next start"
    );
}

/// One category shows at a time, a search narrows it further, and a search
/// that finds nothing offers to let go of both.
#[test]
fn browse_is_narrowed_by_a_category_and_a_search() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, _data) = super::preview();
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let go = |app: &mut App, event| {
        let _ = app.update(crate::app::settings(Event::Plugin(event)));
    };
    go(&mut app, PluginEvent::Tab(PluginTab::Browse));
    marketplace_of(&mut app, 12);
    assert!(present(&app, "Sample 0") && present(&app, "Sample 1"));
    interact(&mut app, |ui| {
        let _ = ui.click("Chat").expect("the category's chip");
    });
    assert!(present(&app, "Sample 0") && !present(&app, "Sample 1"));
    // Another in its place, not beside it.
    go(&mut app, PluginEvent::Category(Some("tools".into())));
    assert!(!present(&app, "Sample 0") && present(&app, "Sample 1"));
    go(&mut app, PluginEvent::Search("sample 11".into()));
    assert!(present(&app, "Sample 11") && !present(&app, "Sample 1"));
    go(&mut app, PluginEvent::Search("nothing like it".into()));
    assert_eq!(each(&app, "Install").len(), 0);
    go(&mut app, PluginEvent::ClearBrowse);
    assert!(present(&app, "Sample 0") && present(&app, "Sample 1"));
}

/// A marketplace that couldn't be read says why, with Try again.
#[test]
fn a_marketplace_that_failed_to_load_offers_to_try_again() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, _data) = super::preview();
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Browse,
    ))));
    app.client.app.plugin_page.catalog =
        yapfast_core::plugins::page::Catalog::Failed("There is no route to it.".into());
    forget(&app);
    assert!(present(&app, "There is no route to it."));
    assert!(present(&app, "Try again"));
}

/// Lets go of the page's kept copy, after a test changed what it shows.
fn forget(app: &App) {
    if let Some(settings) = app.win.settings.get() {
        settings.plugins.forget();
    }
}

/// A plugin's page before it's installed says what it will be able to do,
/// where it's from and who read it, and Settings' header leads back.
#[test]
fn a_listed_plugin_has_a_page_of_its_own() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, _data) = super::preview();
    app.shell.frame.height = 1600.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let go = |app: &mut App, event| {
        let _ = app.update(crate::app::settings(Event::Plugin(event)));
    };
    go(&mut app, PluginEvent::Tab(PluginTab::Browse));
    marketplace_of(&mut app, 30);
    go(&mut app, PluginEvent::Open("org.example.sample-2".into()));
    for words in [
        "Sample 2",
        LONG,
        "Install",
        "What it will be able to do",
        "Nothing outside its own drawings.",
        "Made by",
        "Ada",
        "License",
        "MIT",
    ] {
        assert!(present(&app, words), "{words}");
    }
    assert!(!present(&app, "Uninstall"));
    // The header's, beside the section's own row in the column.
    let back = *each(&app, "Plugins").last().expect("the header's way back");
    interact(&mut app, |ui| {
        ui.point_at(back);
        ui.simulate(iced_test::simulator::click());
    });
    let page = &app.win.settings.get().expect("settings").plugins;
    assert!(page.open.is_none(), "back on the list");
    assert_eq!(page.tab, PluginTab::Browse);
}

/// Going back from a plugin's page returns to where its list was scrolled.
#[test]
fn going_back_returns_to_the_same_place_in_the_list() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, _data) = super::preview();
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let go = |app: &mut App, event| app.update(crate::app::settings(Event::Plugin(event)));
    let _ = go(&mut app, PluginEvent::Tab(PluginTab::Browse));
    marketplace_of(&mut app, 60);
    // Pressing a card asks how far the page is scrolled first.
    let task = go(&mut app, PluginEvent::Show("org.example.sample-40".into()));
    assert_eq!(task.units(), 1);
    assert!(
        app.win
            .settings
            .get()
            .expect("settings")
            .plugins
            .open
            .is_none()
    );
    let _ = go(
        &mut app,
        PluginEvent::OpenFrom {
            id: "org.example.sample-40".into(),
            left_at: 700.0,
        },
    );
    let left_at = |app: &App| app.win.settings.get().expect("settings").plugins.left_at;
    assert_eq!(left_at(&app), 700.0);
    assert_eq!(go(&mut app, PluginEvent::Back).units(), 1, "scrolls there");
    // Opened from elsewhere, such as the search, there is no place to keep.
    let _ = go(&mut app, PluginEvent::Open("org.example.sample-1".into()));
    assert_eq!(left_at(&app), 0.0);
}

/// Escape closes what is on top first: a dialog, a menu, picking several, a
/// plugin's page, then Settings.
#[test]
fn escape_goes_back_one_step_at_a_time() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let go = |app: &mut App, event| {
        let _ = app.update(crate::app::settings(Event::Plugin(event)));
    };
    let escape = |app: &mut App| {
        let _ = app.update(crate::app::Message::Key(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            Default::default(),
        ));
    };
    go(&mut app, PluginEvent::Open(PLUGIN.into()));
    go(&mut app, PluginEvent::Dropdown(Some("plugin-more".into())));
    assert!(present(&app, "Copy details for a bug report"));
    escape(&mut app);
    assert!(!present(&app, "Copy details for a bug report"));
    go(&mut app, PluginEvent::AskUninstall(Some(PLUGIN.into())));
    assert!(present(&app, "Uninstall Window Test?"));
    escape(&mut app);
    assert!(!present(&app, "Uninstall Window Test?"));
    let open = |app: &App| app.win.settings.get().expect("open").plugins.open.is_some();
    assert!(open(&app), "still on its page");
    escape(&mut app);
    assert!(!open(&app), "back on the list");
    go(&mut app, PluginEvent::Tab(PluginTab::FromClient));
    escape(&mut app);
    assert_eq!(
        app.win.settings.get().expect("open").plugins.tab,
        PluginTab::Installed
    );
    escape(&mut app);
    assert!(!app.win.settings.is_open());
}

/// Installing from a link is a dialog, which Add plugin opens with the keys
/// in its field; what went wrong with a link is said under it.
#[test]
fn a_link_is_installed_from_a_dialog() {
    use crate::settings::{Event, PluginEvent, Section};
    use yapfast_core::plugins::page::Find;

    let (mut app, _data) = super::preview();
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    interact(&mut app, |ui| {
        let _ = ui.click("Add plugin").expect("Add plugin");
    });
    for words in [
        "From a link",
        "From a file",
        "From another client",
        "Load development folder",
    ] {
        assert!(present(&app, words), "{words}");
    }
    let task = app.update(crate::app::settings(Event::Plugin(PluginEvent::AddLink(
        true,
    ))));
    assert_eq!(task.units(), 1, "the keys go to its field");
    assert!(present(&app, "Add a plugin from a link"));
    assert!(!present(&app, "From a file"), "the menu closed");
    app.client.app.plugin_page.find = Find::Failed {
        url: "https://localhost:9/none".into(),
        error: yapfast_core::plugins::page::FetchError::NotHttps,
    };
    forget(&app);
    let why = yapfast_core::plugins::page::FetchError::NotHttps.text();
    assert!(present(&app, &why), "{why}");
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::AddLink(
        false,
    ))));
    assert!(!present(&app, "Add a plugin from a link"));
}

/// The sample marketplace with a review of `review` open over it, as a fetch
/// that finished would leave it.
fn reviewing(app: &mut App, review: yapfast_core::plugins::page::Review) {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Browse,
    ))));
    marketplace_of(app, 30);
    app.client.app.plugin_page.find = yapfast_core::plugins::page::Find::Review(Box::new(review));
    if let Some(settings) = app.win.settings.get() {
        settings.plugins.forget();
    }
}

/// The camera and the screen are a kind of their own in the review, in the
/// danger tone, and `network` says Discord's link previews reach its hosts.
#[test]
fn the_review_names_the_camera_the_screen_and_link_previews() {
    use yapfast_core::plugins::page::Review;

    let (mut app, _data) = super::preview();
    reviewing(
        &mut app,
        Review {
            id: "org.example.sample-1".into(),
            name: "Random Voice".into(),
            version: "1.1.1".into(),
            capabilities: vec![
                "messages.read".into(),
                "voice.control".into(),
                "voice.camera".into(),
                "voice.screen".into(),
                "network".into(),
            ],
            network: vec!["example.com".into()],
            reviewed: true,
            source: "https://codeberg.org/ada/random-voice".into(),
            ..Review::default()
        },
    );
    assert!(present(&app, "Camera and screen"), "a kind of its own");
    for line in [
        "Can turn on your camera in calls. Yapfast asks only the first time.",
        "Can share your screen or a window in calls. Yapfast asks only the first time.",
        "Can request link previews using your Discord account",
        "Connects to example.com",
        "This plugin could send your messages to the site listed below.",
    ] {
        assert!(present(&app, line), "{line}");
    }
    assert!(!present(&app, "Uses network"));
}

/// The first time a plugin turns the camera on, the person is asked in the
/// red dialog, with what it could do from then on.
#[test]
fn the_camera_is_asked_about_the_first_time() {
    use yapfast_plugin_api::capability::{Capability, Permissions};

    let (mut app, _data) = super::preview();
    let permissions = Permissions {
        capabilities: vec![Capability::VoiceCamera],
        ..Permissions::default()
    };
    super::change(&mut app, |state| {
        state.plugin_powerful = Some(yapfast_core::application::plugins::PowerfulAsk {
            plugin: yapfast_plugin_api::PluginId::parse("org.example.camera").expect("an id"),
            name: "Camera".into(),
            capability: Capability::VoiceCamera,
            sentence: permissions.powerful_sentence(Capability::VoiceCamera),
        });
    });
    assert!(
        present(&app, "Allow this permission?"),
        "not the powerful tier's title"
    );
    assert!(present(
        &app,
        "Camera (org.example.camera) wants to use voice.camera for the first time."
    ));
    assert!(present(
        &app,
        "This plugin can turn on your camera in calls, or stream it, whenever it wants, without asking you again"
    ));
    assert!(present(&app, "Don't allow") && present(&app, "Allow"));
}

/// The window as drawn now, and what of it lies in `area` (RGBA, rows
/// of the picture drawn at twice the size).
fn drawn_area(app: &App, area: iced::Rectangle) -> Vec<u8> {
    // A card grows open for a moment after its layer appears: drawn once,
    // then again when it is open.
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let _ = super::drawn(&mut ui);
    std::thread::sleep(std::time::Duration::from_millis(250));
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let (width, _, rgba) = super::drawn(&mut ui);
    let scale = 2.0;
    let rows = (area.y * scale) as usize..((area.y + area.height) * scale) as usize;
    let columns = (area.x * scale) as usize..((area.x + area.width) * scale) as usize;
    rows.flat_map(|y| columns.clone().map(move |x| (y * width as usize + x) * 4))
        .flat_map(|at| rgba[at..at + 4].to_vec())
        .collect()
}

/// Every plugin dialog has its own ground, the raised one, whatever the
/// theme: under a theme that sets its own raised colour as under the stock
/// look, the install review and the permission question are cards, not
/// words over the settings and chat behind them.
#[test]
fn plugin_dialogs_have_a_ground_under_every_theme() {
    use crate::settings::Event;
    use yapfast_core::plugins::page::Review;
    let review = || Review {
        id: "org.example.sample-1".into(),
        name: "Word Filter".into(),
        version: "1.1.0".into(),
        authors: vec!["Ada".into()],
        description: "Hides words you'd rather not read.".into(),
        capabilities: vec!["messages.read".into()],
        reviewed: true,
        source: "https://codeberg.org/ada/word-filter".into(),
        ..Review::default()
    };
    let ask = || yapfast_core::application::plugins::PowerfulAsk {
        plugin: yapfast_plugin_api::PluginId::parse("com.example.voice").expect("an id"),
        name: "Voice Messages".into(),
        capability: yapfast_plugin_api::capability::Capability::Microphone,
        sentence: "Records your microphone when it asks.".into(),
    };
    let themes = [
        ("stock", super::preview()),
        (
            "installed",
            super::themed(
                serde_json::json!({ "colours": { "raised": "#7a2a3a", "accent": "#5cff85" } }),
                &[],
            ),
        ),
    ];
    for (name, (mut app, _folder)) in themes {
        for dialog in ["review", "ask", "delete"] {
            if dialog == "review" {
                reviewing(&mut app, review());
            } else if dialog == "delete" {
                // A dialog of the window's own, drawn by the kit alone.
                app.client.app.state.plugin_powerful = None;
                app.client.app.state.confirm_delete = Some("a-message".into());
                let _ = app.sync();
            } else {
                if let Some(settings) = app.win.settings.get() {
                    settings.plugins.forget();
                }
                app.client.app.plugin_page.find = yapfast_core::plugins::page::Find::Idle;
                let _ = app.update(crate::app::settings(Event::Close));
                app.client
                    .dispatch(yapfast_core::application::Action::SelectRoom(
                        "general".into(),
                    ));
                let _ = app.sync();
                app.client.app.state.plugin_powerful = Some(ask());
            }
            // A strip down the card's left padding, clear of words once the
            // card is open: all of it is the raised ground, none of what
            // lies behind the dialog.
            let frame = app.shell.frame;
            // Where the card ends and how tall it is differ with the
            // dialog.
            let (inside, half) = match dialog {
                "review" => (255.0, 90.0),
                "ask" => (215.0, 90.0),
                // The 520 px delete dialog has 20 px of horizontal padding.
                _ => (250.0, 30.0),
            };
            let area = iced::Rectangle {
                x: frame.width / 2.0 - inside,
                y: frame.height / 2.0 - half,
                width: 6.0,
                height: half * 2.0,
            };
            let strip = drawn_area(&app, area);
            let raised = app.ctx().look.theme.raised;
            let want = [raised.r, raised.g, raised.b].map(|c| (c * 255.0).round() as u8);
            assert!(
                strip
                    .chunks(4)
                    .all(|pixel| pixel[..3].iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2)),
                "{name} {dialog}: the dialog's ground isn't the raised {want:?} (first {:?})",
                &strip[..4]
            );
        }
    }
}

/// A review is a dialog over Settings: the plugin, who made it, what it can do
/// and where it's from, with Cancel and Install; an update's says Update and
/// what changed; Escape cancels it.
#[test]
fn an_install_review_is_a_dialog_over_settings() {
    use yapfast_core::plugins::page::{Find, Review};

    let (mut app, _data) = super::preview();
    reviewing(
        &mut app,
        Review {
            id: "org.example.sample-1".into(),
            name: "Word Filter".into(),
            version: "1.1.0".into(),
            authors: vec!["Ada".into()],
            description: "Hides words you'd rather not read.".into(),
            capabilities: vec!["messages.read".into()],
            reviewed: true,
            source: "https://codeberg.org/ada/word-filter".into(),
            path: "packages/filter".into(),
            commit: "1234567890abcdef".into(),
            ..Review::default()
        },
    );
    let with_review = each(&app, "Install").len();
    assert!(present(&app, "Word Filter") && present(&app, "by Ada"));
    assert!(present(&app, "Hides words you'd rather not read."));
    assert!(present(&app, "Reads your messages"), "its permissions");
    assert!(present(&app, "Reviewed by marketplace maintainers"));
    assert!(present(
        &app,
        "https://codeberg.org/ada/word-filter · packages/filter · 1234567890ab"
    ));
    assert!(present(&app, "Cancel"));
    assert!(!present(&app, "Update"), "a new install says Install");

    // Escape cancels it, and the page under it is where it was.
    let _ = app.update(crate::app::Message::Key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        Default::default(),
    ));
    assert!(matches!(app.client.app.plugin_page.find, Find::Idle));
    assert!(!present(&app, "Cancel"));
    assert!(app.win.settings.is_open(), "Settings stays open");
    assert!(present(&app, "Browse 30"), "on the marketplace as it was");
    let rows = each(&app, "Install").len();
    assert_eq!(
        with_review,
        rows + 1,
        "its dialog had a button that says Install"
    );

    // An update says so, with what changed.
    reviewing(
        &mut app,
        Review {
            id: "org.example.sample-1".into(),
            name: "Word Filter".into(),
            version: "1.1.0".into(),
            changes: "Hides whole phrases.".into(),
            replaces: Some("1.0.0".into()),
            reviewed: true,
            source: "https://codeberg.org/ada/word-filter".into(),
            ..Review::default()
        },
    );
    assert!(present(&app, "Update from 1.0.0 to 1.1.0"));
    assert!(present(&app, "What changed: Hides whole phrases."));
    assert!(present(&app, "Update"), "the button says Update");
    assert_eq!(
        each(&app, "Install").len(),
        rows,
        "and none that says Install"
    );
}

/// A long description must not push an unreviewed origin or either action
/// below the first screen of a short window.
#[test]
fn a_url_review_shows_the_source_before_the_plugins_description() {
    use yapfast_core::plugins::page::Review;

    let (mut app, _data) = super::preview();
    app.shell.frame = iced::Size::new(740.0, 480.0);
    reviewing(
        &mut app,
        Review {
            name: "Word Filter".into(),
            version: "1.1.0".into(),
            source: "https://codeberg.org/ada/word-filter".into(),
            description: "Hides words you choose. ".repeat(100),
            ..Review::default()
        },
    );
    for label in [
        "Unreviewed source",
        "https://codeberg.org/ada/word-filter",
        "Cancel",
        "Install",
    ] {
        assert!(shows(&app, label), "{label}");
    }
    assert!(!present(&app, "Reviewed by marketplace maintainers"));
    assert!(present(&app, "Permissions"), "the review continues below");
    assert!(!shows(&app, "Permissions"));
}

/// Installing from the marketplace leaves the person where they are: the tab
/// stays, the page isn't sent to its top, the row says Installing at once, and
/// the plugin is on its row as Installed afterwards.
#[test]
fn installing_keeps_the_tab_and_the_place() {
    use crate::settings::{Event, PluginEvent, PluginTab};
    use yapfast_core::plugins::page::{Find, Progress};

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    let fetched = yapfast_core::plugins::installing::from_folder(source.path()).expect("a plugin");
    let mut review = fetched.review();
    review.id = "org.example.sample-3".into();
    reviewing(&mut app, review);
    app.client.app.plugin_page.fetched = Some(fetched);
    app.client
        .app
        .plugin_page
        .progress
        .insert("org.example.sample-3".into(), Progress::Waiting);
    assert!(
        present(&app, "Reviewing\u{2026}"),
        "its row waits on the review"
    );

    let go = |app: &mut App, event| app.update(crate::app::settings(Event::Plugin(event)));
    let task = go(&mut app, PluginEvent::Confirm);
    assert_eq!(
        task.units(),
        1,
        "only the write follows, and nothing scrolls the page"
    );
    assert!(matches!(
        app.client.app.plugin_page.find,
        Find::Installing { .. }
    ));
    assert!(
        present(&app, "Installing\u{2026}"),
        "its row says so at once"
    );
    assert!(
        !present(&app, "Cancel"),
        "and the dialog is gone before the write"
    );
    let task = go(&mut app, PluginEvent::Write);
    assert_eq!(task.units(), 0, "the write moves nothing either");
    assert_eq!(
        app.win.settings.get().expect("settings").plugins.tab,
        PluginTab::Browse,
        "never sent to the Installed tab"
    );
    assert!(app.client.app.plugins_page().plugin(PLUGIN).is_some());
    assert!(present(&app, "Browse 30"));
}

/// Settings' page as a window keeps it between frames: the scrollable's
/// place lives in the widget tree, so a test that wants to know where the
/// page is carries the tree's cache from one view to the next, as iced does.
struct Frames {
    cache: iced_runtime::user_interface::Cache,
    renderer: iced::Renderer,
}

impl Frames {
    fn new() -> Self {
        use iced::advanced::renderer::Headless;
        let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            None,
        ))
        .expect("a headless renderer");
        Frames {
            cache: iced_runtime::user_interface::Cache::default(),
            renderer,
        }
    }

    /// Draws the app's view on the kept tree, runs `act` on it, and keeps the
    /// tree for the next one.
    fn show<T>(
        &mut self,
        app: &App,
        act: impl FnOnce(
            &mut iced_runtime::UserInterface<'_, crate::app::Message, iced::Theme, iced::Renderer>,
            &iced::Renderer,
        ) -> T,
    ) -> T {
        let cache = std::mem::take(&mut self.cache);
        let mut ui = iced_runtime::UserInterface::build(
            app.view(),
            app.shell.frame,
            cache,
            &mut self.renderer,
        );
        let mut messages = Vec::new();
        let _ = ui.update(
            &[iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            ))],
            iced::mouse::Cursor::Unavailable,
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let out = act(&mut ui, &self.renderer);
        self.cache = ui.into_cache();
        out
    }

    /// Scrolls Settings' page to `y` pixels from its top.
    fn scroll_page(&mut self, app: &App, y: f32) {
        self.show(app, |ui, renderer| {
            let mut op = iced::advanced::widget::operation::scrollable::scroll_to::<()>(
                iced::widget::Id::new(crate::settings::PAGE),
                iced::widget::scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            );
            ui.operate(renderer, &mut op);
        });
    }

    /// How far Settings' page is scrolled from its top.
    fn page_offset(&mut self, app: &App) -> f32 {
        struct Offset(f32);
        impl iced::advanced::widget::Operation for Offset {
            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
            ) {
                operate(self);
            }
            fn scrollable(
                &mut self,
                id: Option<&iced::widget::Id>,
                _bounds: iced::Rectangle,
                _content_bounds: iced::Rectangle,
                translation: iced::Vector,
                _state: &mut dyn iced::advanced::widget::operation::Scrollable,
            ) {
                if id == Some(&iced::widget::Id::new(crate::settings::PAGE)) {
                    self.0 = translation.y;
                }
            }
        }
        self.show(app, |ui, renderer| {
            let mut op = Offset(-1.0);
            ui.operate(renderer, &mut op);
            op.0
        })
    }
}

/// The marketplace stays where it was scrolled to as a plugin is installed.
#[test]
fn installing_keeps_the_marketplace_scrolled() {
    use crate::settings::{Event, PluginEvent};
    use yapfast_core::plugins::page::Progress;

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    let fetched = yapfast_core::plugins::installing::from_folder(source.path()).expect("a plugin");
    let mut review = fetched.review();
    review.id = "org.example.sample-20".into();
    let _ = app.update(crate::app::settings(Event::Open(
        crate::settings::Section::Plugins,
    )));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        crate::settings::PluginTab::Browse,
    ))));
    marketplace_of(&mut app, 30);
    let mut frames = Frames::new();
    frames.scroll_page(&app, 700.0);
    let before = frames.page_offset(&app);
    assert!(before > 600.0, "the page scrolled: {before}");
    // The review opens over the page.
    app.client.app.plugin_page.find = yapfast_core::plugins::page::Find::Review(Box::new(review));
    if let Some(settings) = app.win.settings.get() {
        settings.plugins.forget();
    }
    assert_eq!(frames.page_offset(&app), before, "reviewing");
    app.client.app.plugin_page.fetched = Some(fetched);
    app.client
        .app
        .plugin_page
        .progress
        .insert("org.example.sample-20".into(), Progress::Waiting);
    assert_eq!(frames.page_offset(&app), before, "waiting");
    let go = |app: &mut App, event| app.update(crate::app::settings(Event::Plugin(event)));
    let _ = go(&mut app, PluginEvent::Confirm);
    assert_eq!(frames.page_offset(&app), before, "installing");
    let _ = go(&mut app, PluginEvent::Write);
    assert_eq!(frames.page_offset(&app), before, "installed");
    // The bar at the foot of a selection comes and goes the same way.
    let _ = go(&mut app, PluginEvent::Select(true));
    let _ = go(&mut app, PluginEvent::Pick("org.example.sample-21".into()));
    assert_eq!(frames.page_offset(&app), before, "a selection's bar");
    let _ = go(&mut app, PluginEvent::Select(false));
    assert_eq!(frames.page_offset(&app), before, "the selection done");
}

/// Options' "Turn a plugin on once it's installed", on until turned off: the
/// review is said yes to as always, and the plugin is on afterwards with the
/// switch on, off without it.
#[test]
fn a_plugin_installed_turns_on_only_when_the_switch_says_so() {
    use crate::settings::{Event, PluginEvent};
    use yapfast_core::plugins::page::Progress;

    for on in [false, true] {
        let (mut app, data) = super::preview();
        assert!(app.layout.plugin_turn_on_installed.is_none(), "not chosen");
        let source = folder_plugin();
        let fetched =
            yapfast_core::plugins::installing::from_folder(source.path()).expect("a plugin");
        let mut review = fetched.review();
        review.id = "org.example.sample-3".into();
        reviewing(&mut app, review);
        assert!(
            app.client.app.plugin_page.turn_on_installed,
            "on until turned off"
        );
        let go = |app: &mut App, event| app.update(crate::app::settings(Event::Plugin(event)));
        let _ = go(&mut app, PluginEvent::SetTurnOnInstalled(on));
        assert_eq!(app.client.app.plugin_page.turn_on_installed, on);
        crate::layout::flush(data.path());
        assert_eq!(
            super::start(&data, true).layout.plugin_turn_on_installed,
            Some(on),
            "kept for the next start"
        );
        app.client.app.plugin_page.fetched = Some(fetched);
        app.client
            .app
            .plugin_page
            .progress
            .insert("org.example.sample-3".into(), Progress::Waiting);
        assert!(
            app.client.app.plugins_page().plugin(PLUGIN).is_none(),
            "nothing is installed before the review is said yes to"
        );
        let _ = go(&mut app, PluginEvent::Confirm);
        let _ = go(&mut app, PluginEvent::Write);
        let page = app.client.app.plugins_page();
        let installed = page.plugin(PLUGIN).expect("installed");
        assert_eq!(installed.enabled, on, "switch {on}: turned on afterwards");
    }
}

/// Pick mode: Select shows a box on each plugin that can be ticked, a click
/// with Shift held ticks the range, Select all shown ticks what the search and
/// the category leave, and the bar at the foot counts them and opens the review of
/// them all, which lists each and installs them in one go with a summary.
#[test]
fn a_selection_is_ticked_reviewed_and_installed_together() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};
    use yapfast_core::plugins::page::{BulkRow, BulkState};

    let (mut app, _data) = super::preview();
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Browse,
    ))));
    marketplace_of(&mut app, 12);
    let go = |app: &mut App, event| {
        let _ = app.update(crate::app::settings(Event::Plugin(event)));
    };
    let picked = |app: &App| {
        app.win
            .settings
            .get()
            .expect("settings")
            .plugins
            .picked
            .iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert!(present(&app, "Select"));
    go(&mut app, PluginEvent::Select(true));
    assert!(present(&app, "Done"), "Select became Done");
    assert!(present(&app, "Select all shown (12)"));
    assert!(!present(&app, "1 selected"), "no bar with nothing ticked");

    go(&mut app, PluginEvent::Pick("org.example.sample-2".into()));
    assert_eq!(picked(&app), ["org.example.sample-2"]);
    assert!(present(&app, "1 selected") && present(&app, "Install 1"));
    app.modifiers = iced::keyboard::Modifiers::SHIFT;
    go(&mut app, PluginEvent::Pick("org.example.sample-5".into()));
    app.modifiers = iced::keyboard::Modifiers::default();
    assert_eq!(
        picked(&app).len(),
        4,
        "Shift ticks sample 2 to 5 in the order shown: {:?}",
        picked(&app)
    );
    // A tick undone.
    go(&mut app, PluginEvent::Pick("org.example.sample-3".into()));
    assert_eq!(picked(&app).len(), 3);

    // All that the category and search leave.
    go(&mut app, PluginEvent::ClearPicks);
    go(&mut app, PluginEvent::Category(Some("chat".into())));
    go(&mut app, PluginEvent::PickShown);
    assert_eq!(picked(&app).len(), 6, "only the six that show");
    assert!(present(&app, "6 selected") && present(&app, "Install 6"));

    // The review of them all.
    go(&mut app, PluginEvent::BulkReview(true));
    assert!(present(&app, "Install 6 plugins"));
    assert!(present(&app, "Turn them on after installing"));
    assert!(present(&app, "Install all (6)"));
    go(&mut app, PluginEvent::BulkReview(false));
    assert!(!present(&app, "Install all (6)"));

    // Install all: they go one after another, each row saying where it is,
    // and the summary counts them. Each fetch is answered here as failing,
    // which the summary says why.
    go(&mut app, PluginEvent::BulkReview(true));
    go(&mut app, PluginEvent::BulkInstall);
    let bulk = app.client.app.plugins_page().bulk.expect("the run's rows");
    assert_eq!(
        bulk.rows
            .iter()
            .filter(|row| row.state == BulkState::Fetching)
            .count(),
        1,
        "one at a time: {:?}",
        bulk.rows
    );
    assert!(present(&app, "Installing 1 of 6") && present(&app, "Stop"));
    assert!(
        !app.win.settings.get().expect("settings").plugins.selecting,
        "pick mode is over once the run starts"
    );
    // What it says as each row is answered, from the core's own states.
    let row = |name: &str, state| BulkRow {
        id: name.to_lowercase(),
        name: name.into(),
        state,
    };
    app.client.app.plugin_page.show_bulk_rows(
        vec![
            row("Alpha", BulkState::Installed),
            row("Beta", BulkState::Skipped("already installed".into())),
            row("Gamma", BulkState::Failed("there is no route to it".into())),
            row("Delta", BulkState::Installing),
        ],
        true,
    );
    if let Some(settings) = app.win.settings.get() {
        settings.plugins.forget();
    }
    assert!(present(&app, "Installing 4 of 4") && present(&app, "Stop"));
    assert!(present(&app, "Installed and on"));
    assert!(present(&app, "Installing\u{2026}"));
    app.client.app.plugin_page.show_bulk_rows(
        vec![
            row("Alpha", BulkState::Installed),
            row("Beta", BulkState::Skipped("already installed".into())),
            row("Gamma", BulkState::Failed("there is no route to it".into())),
        ],
        true,
    );
    if let Some(settings) = app.win.settings.get() {
        settings.plugins.forget();
    }
    assert!(present(
        &app,
        "1 installed \u{b7} 1 skipped \u{b7} 1 failed"
    ));
    assert!(present(&app, "Skipped: already installed"));
    assert!(present(&app, "Failed: there is no route to it"));
    assert!(present(&app, "Done"));
    go(&mut app, PluginEvent::EndBulk);
    assert!(app.client.app.plugins_page().bulk.is_none());
    assert!(!present(&app, "1 failed"));
}

/// Pick mode on the Installed tab turns the ticked on or off, and uninstalls
/// them only after asking.
#[test]
fn the_installed_tab_acts_on_what_is_ticked() {
    use crate::settings::{Event, PluginEvent, Section};

    let (mut app, _data) = super::preview();
    let source = folder_plugin();
    app.client
        .plugin_request(Request::LoadFolder(source.path().to_owned()));
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let go = |app: &mut App, event| {
        let _ = app.update(crate::app::settings(Event::Plugin(event)));
    };
    go(&mut app, PluginEvent::Select(true));
    go(&mut app, PluginEvent::Pick(PLUGIN.into()));
    assert!(present(&app, "1 selected"));
    for words in ["Turn on", "Turn off", "Uninstall"] {
        assert!(present(&app, words), "{words}");
    }
    go(&mut app, PluginEvent::AskBulkUninstall(true));
    assert!(present(&app, "Uninstall 1 plugin?"), "it asks first");
    assert!(app.client.app.plugins_page().plugin(PLUGIN).is_some());
    go(&mut app, PluginEvent::AskBulkUninstall(false));
    assert!(app.client.app.plugins_page().plugin(PLUGIN).is_some());
    go(&mut app, PluginEvent::AskBulkUninstall(true));
    go(&mut app, PluginEvent::BulkUninstall { delete_data: true });
    assert!(app.client.app.plugins_page().plugin(PLUGIN).is_none());
}

/// Options' switch for skipping the review is kept, and tells the runtime.
#[test]
fn the_skip_review_switch_is_kept() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, data) = super::preview();
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Options,
    ))));
    assert!(present(&app, "Skip the review when nothing is risky"));
    assert!(!app.layout.plugin_skip_review, "off until turned on");
    let _ = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::SetSkipReview(true),
    )));
    assert!(app.layout.plugin_skip_review);
    assert!(app.client.app.plugin_page.skip_review);
    crate::layout::flush(data.path());
    assert!(super::start(&data, true).layout.plugin_skip_review);
}

/// Closing Settings closes the plugin page, so the registry is read again
/// when it opens, as it is on coming back to the tab.
#[test]
fn closing_settings_lets_go_of_the_marketplace() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};

    let (mut app, _data) = super::preview();
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Browse,
    ))));
    marketplace_of(&mut app, 3);
    assert!(app.client.app.plugin_page.registry.is_some());
    let _ = app.update(crate::app::settings(Event::Close));
    assert!(
        app.client.app.plugin_page.registry.is_none(),
        "the registry went with the page"
    );
}

/// A right click on a custom emoji in a message's text adds the `emoji`
/// target's rows to the message's menu, the emoji named by its markup as a
/// reaction's is; a click on a link that isn't an emoji, or on an emoji the
/// message doesn't have, adds none.
#[test]
fn a_custom_emoji_in_a_messages_text_takes_the_emoji_rows() {
    use crate::menus::MenuAct;
    use crate::timeline::Event;
    use yapfast_core::plugins::Input;

    let (mut app, _data) = preview();
    let source = folder_plugin_with(
        r#""menus": [{ "target": "emoji", "label": "Clone emoji", "action": "emoji" }],"#,
    );
    load(&mut app, source.path());
    super::change(&mut app, |state| {
        let mut messages: Vec<_> = state.messages.iter().cloned().collect();
        let last = messages.last_mut().expect("a message");
        *last = std::sync::Arc::new(yapfast_core::chat::ChatMessage {
            body: "so :pog:".into(),
            emoji: vec![yapfast_core::chat::CustomEmoji {
                text: ":pog:".into(),
                id: "42".into(),
                animated: true,
                usable: true,
                picture: "https://cdn.discordapp.com/emojis/42.gif".into(),
            }],
            ..(**last).clone()
        });
        state.messages = std::sync::Arc::new(messages);
    });
    let item: std::sync::Arc<str> = app
        .client
        .state()
        .messages
        .last()
        .expect("a message")
        .item
        .as_str()
        .into();
    let at = iced::Point::new(100.0, 100.0);
    let clone_rows = |app: &App| -> Vec<(String, String)> {
        app.win
            .menu
            .as_ref()
            .map(|menu| {
                menu.rows
                    .iter()
                    .filter_map(|row| match &row.act {
                        MenuAct::Plugin(Input::Menu {
                            target,
                            action,
                            emoji: Some(emoji),
                            ..
                        }) if row.label == "Clone emoji" => Some((
                            format!(
                                "{target} {}",
                                if emoji.animated { "moving" } else { "still" }
                            ),
                            action.clone(),
                        )),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let press = |app: &mut App, link: &str| {
        app.win.menu = None;
        let _ = crate::timeline::update(app, Event::RowLink(link.to_owned()));
        let _ = crate::timeline::update(app, Event::RowMenu(item.clone(), at));
    };

    press(&mut app, &yapfast_core::emoji::card::custom_link("42"));
    assert_eq!(
        clone_rows(&app),
        [("pog:42 moving".to_owned(), "emoji".to_owned())],
        "named as a reaction's emoji is, as it moves"
    );

    press(&mut app, &yapfast_core::emoji::card::custom_link("7"));
    assert!(app.win.menu.is_some(), "the message's own menu");
    assert!(clone_rows(&app).is_empty(), "an emoji the message lacks");

    press(&mut app, &yapfast_core::emoji::card::unicode_link("😭"));
    assert!(clone_rows(&app).is_empty(), "a unicode emoji");

    // No link under the press: the message's menu alone.
    app.win.menu = None;
    let _ = crate::timeline::update(&mut app, Event::RowMenu(item.clone(), at));
    assert!(clone_rows(&app).is_empty());
}

#[test]
fn hook_order_in_options_moves_one_chain_and_resets_it() {
    use crate::settings::{Event, PluginEvent, PluginTab, Section};
    let (mut app, _data) = preview();
    let mut folders = Vec::new();
    for name in ["alpha", "beta"] {
        let folder =
            folder_plugin_with(r#""permissions":{"capabilities":["messages.intercept"]},"#);
        let path = folder.path().join("yapfast-plugin.json");
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("window-test", name)
            .replace("Window Test", name);
        std::fs::write(path, text).unwrap();
        load(&mut app, folder.path());
        folders.push(folder);
    }
    app.shell.frame.width = 920.0;
    app.shell.frame.height = 1800.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Options,
    ))));
    assert!(
        !present(&app, "Before sending a message"),
        "folded until asked for"
    );
    interact(&mut app, |ui| {
        let _ = ui.click("Which plugin runs first").expect("its title");
    });
    let send = "Before sending a message";
    let edit = "Before editing a message";
    assert!(shows(&app, send));
    assert!(!present(&app, edit));
    assert!(!present(&app, "Move Down"));
    let caret = |app: &mut App, id: &str, down: bool| {
        interact(app, |ui| {
            use iced::mouse;
            // Each 28 px caret follows the label with a 6 px gap.
            let label = ui.find(id).unwrap().bounds();
            let x = label.x + label.width + 6.0 + 14.0 + if down { 34.0 } else { 0.0 };
            ui.point_at(iced::Point::new(x, label.center_y()));
            ui.simulate([
                iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ]);
        });
    };
    caret(&mut app, "local.alpha", false);
    assert!(!app.client.app.plugins_page().hook_orders[0].custom);
    caret(&mut app, "local.alpha", true);
    let view = app.client.app.plugins_page();
    assert_eq!(view.hook_orders[0].rows[0].id.as_str(), "local.beta");
    assert_eq!(view.hook_orders[1].rows[0].id.as_str(), "local.alpha");
    let select = |app: &mut App, from: &str, to: &str| {
        interact(app, |ui| {
            ui.click(from).unwrap();
        });
        assert!(!present(app, "Before uploading a file"));
        interact(app, |ui| {
            ui.click(to).unwrap();
        });
        assert!(shows(app, to));
        assert!(!present(app, from));
    };
    select(&mut app, send, edit);
    let alpha_first = |app: &mut App, expected: bool| {
        interact(app, |ui| {
            let alpha = ui.find("local.alpha").unwrap().bounds();
            let beta = ui.find("local.beta").unwrap().bounds();
            assert_eq!(alpha.y < beta.y, expected);
        });
    };
    alpha_first(&mut app, true);
    caret(&mut app, "local.beta", false);
    alpha_first(&mut app, false);
    assert_eq!(
        app.client.app.plugins_page().hook_orders[1].rows[0]
            .id
            .as_str(),
        "local.beta"
    );
    interact(&mut app, |ui| {
        ui.click("Reset").unwrap();
    });
    alpha_first(&mut app, true);
    select(&mut app, edit, send);
    alpha_first(&mut app, false);
    interact(&mut app, |ui| {
        ui.click("Reset").unwrap();
    });
    let view = app.client.app.plugins_page();
    assert_eq!(view.hook_orders[0].rows[0].id.as_str(), "local.alpha");
    assert!(!view.hook_orders[0].custom);

    interact(&mut app, |ui| {
        use iced::mouse;
        let from = ui.find("⠿").expect("the top drag handle").bounds().center();
        let to = iced::Point::new(from.x, ui.find("local.beta").unwrap().bounds().center_y());
        ui.point_at(from);
        ui.simulate([iced::Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        ui.point_at(to);
        ui.simulate([
            iced::Event::Mouse(mouse::Event::CursorMoved { position: to }),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    let view = app.client.app.plugins_page();
    assert_eq!(view.hook_orders[0].rows[0].id.as_str(), "local.beta");
    assert_eq!(view.hook_orders[1].rows[0].id.as_str(), "local.alpha");
}
