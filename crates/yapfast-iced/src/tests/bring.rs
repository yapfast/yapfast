//! Settings → Plugins → From another client, driven as a person would: the
//! hint, the screen that says what would be read, a client's checklist, and
//! the summary. The client is a fake Vencord in a folder of the test's own;
//! no test reads a real client's folder.

use std::sync::Arc;

use yapfast_core::plugins::bring::{self, Env, Os};
use yapfast_core::plugins::page::{self, Catalog};
use yapfast_core::plugins::{marketplace, store};

use super::{interact, local, present, preview, shows};
use crate::app::App;
use crate::settings::{BringEvent, Event, PluginEvent, PluginTab, Section};

const PLUGIN: &str = "local.window-test";

/// The package and catalog entry share the same source, pin and module.
fn listed_plugin() -> (store::Package, marketplace::Catalog) {
    let source = "https://codeberg.org/ada/sample";
    let module = include_bytes!("../../../../testing/plugins/echo.js").to_vec();
    let rev = "a".repeat(40);
    let entry = serde_json::json!({
        "api": 2, "id": PLUGIN, "name": "Window Test", "version": "0.1.0",
        "repo": source, "source": source, "path": "", "rev": rev, "license": "MIT",
        "sha256": store::sha256(&module),
        "ported_from": [{"mod": "Vencord", "name": "WindowTest"}],
        "import": {"settings": {"Vencord": {"greet": "greeting"}}}
    });
    let catalog = marketplace::Catalog::read(
        marketplace::REGISTRY,
        &rev,
        &serde_json::json!({"api": 2, "plugins": [PLUGIN], "delisted": []}).to_string(),
        &[(format!("plugins/{PLUGIN}.json"), entry.to_string())],
        &[],
    )
    .expect("a catalog");
    let package = store::Package {
        id: yapfast_plugin_api::PluginId::parse(PLUGIN).unwrap(),
        source: source.into(),
        path: String::new(),
        reference: String::new(),
        rev,
        manifest: serde_json::json!({
            "api": 2, "id": PLUGIN, "name": "Window Test",
            "version": "0.1.0", "script": "plugin.js",
            "settings": [
                { "key": "greeting", "type": "string", "label": "Greeting", "default": "hi" }
            ]
        })
        .to_string(),
        module,
        icon: None,
        assets: Vec::new(),
    };
    (package, catalog)
}

/// A home with Vencord in it, written as Vencord writes its settings.
fn fake_home() -> tempfile::TempDir {
    let home = tempfile::tempdir_in(local()).expect("a home");
    let settings = home.path().join(".config/Vencord/settings");
    std::fs::create_dir_all(&settings).expect("its folder");
    std::fs::write(
        settings.join("settings.json"),
        r#"{
    "autoUpdate": true,
    "plugins": {
        "BadgeAPI": { "enabled": true },
        "WindowTest": { "enabled": true, "greet": "hello there", "unused": 3 },
        "SilentTyping": { "enabled": true, "showIcon": false },
        "NormalizeMessageLinks": { "enabled": true },
        "NobodyPortedThis": { "enabled": true },
        "ViewIcons": { "enabled": false, "format": "png" }
    }
}"#,
    )
    .expect("its settings");
    home
}

fn plugin(app: &mut App, event: PluginEvent) {
    let handle = app.client.runtime().handle();
    let _entered = handle.enter();
    let _ = app.update(crate::app::settings(Event::Plugin(event)));
}

fn bring_event(app: &mut App, event: BringEvent) {
    plugin(app, PluginEvent::Bring(event));
}

/// Open the marketplace with its listed plugin installed and switched off.
fn on_plugins() -> (App, tempfile::TempDir) {
    let (mut app, data) = preview();
    let (package, catalog) = listed_plugin();
    {
        let handle = app.client.runtime().handle();
        let _entered = handle.enter();
        app.client.open_plugins();
        super::change(&mut app, |state| {
            state.plugins.as_mut().unwrap().install(&package).unwrap();
        });
    }
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(crate::app::settings(Event::Open(Section::Plugins)));
    app.client.app.plugin_page.catalog = Catalog::Ready(Arc::clone(&catalog.listings));
    app.client.app.plugin_page.registry = Some(Arc::new(catalog));
    (app, data)
}

#[test]
fn the_hint_offers_it_and_nothing_is_read_until_asked() {
    let (mut app, _data) = on_plugins();
    assert!(shows(
        &app,
        "Coming from Vencord, Equicord or BetterDiscord?"
    ));
    assert!(app.client.app.plugins_page().bring.found.is_none());
    interact(&mut app, |ui| {
        let _ = ui.click("Bring them over");
    });
    assert!(shows(&app, "Look for clients"));
    assert!(shows(&app, "Choose a folder myself"));
    assert!(
        app.client.app.plugins_page().bring.found.is_none(),
        "the tab opened, and still nothing was looked at"
    );

    // Found once, the hint has done its job.
    plugin(&mut app, PluginEvent::Tab(PluginTab::Installed));
    assert!(!present(
        &app,
        "Coming from Vencord, Equicord or BetterDiscord?"
    ));
    assert!(app.layout.plugin_bring_hint_closed);
}

#[test]
fn the_hints_x_closes_it_for_good() {
    let (mut app, _data) = on_plugins();
    assert!(shows(
        &app,
        "Coming from Vencord, Equicord or BetterDiscord?"
    ));
    bring_event(&mut app, BringEvent::CloseHint);
    assert!(!present(
        &app,
        "Coming from Vencord, Equicord or BetterDiscord?"
    ));
    assert!(app.layout.plugin_bring_hint_closed);
}

#[test]
fn a_client_is_brought_over_from_its_checklist() {
    let (mut app, _data) = on_plugins();
    let home = fake_home();
    plugin(&mut app, PluginEvent::Tab(PluginTab::FromClient));
    // What Look for clients reads, from the fake home.
    let found = bring::look(&Env {
        home: Some(home.path().to_owned()),
        os: Os::Linux,
        ..Env::default()
    });
    assert_eq!(found.len(), 1);
    app.client.app.plugin_page.bring.view.found = Some(Arc::from(found));
    bring_event(&mut app, BringEvent::Fold("redraw".into()));
    assert!(shows(&app, "CLIENTS FOUND \u{b7} 1"));
    assert!(shows(&app, "4 on, 1 off"));
    interact(&mut app, |ui| {
        let _ = ui.click("Choose");
    });

    assert!(shows(&app, "From Vencord"));
    assert!(
        shows(&app, "OTHER · 1 of 1"),
        "a listing without a category"
    );
    assert!(shows(&app, "Window Test"), "the port of theirs");
    assert!(shows(&app, "1 setting"), "with the one that lines up");
    assert!(shows(
        &app,
        "Yapfast has this built in: Let others see when you're typing, turned off (Settings > Messages)"
    ));
    assert!(shows(
        &app,
        "Yapfast has this built in: Copy Message Link uses discord.com (message menu)"
    ));
    assert!(shows(&app, "NOT AVAILABLE YET \u{b7} 1"));
    // Folded shut until opened, in place.
    assert!(!present(&app, "NobodyPortedThis"));
    bring_event(&mut app, BringEvent::Fold("missing".into()));
    assert!(shows(&app, "NobodyPortedThis"));
    assert!(shows(&app, "Bring 2 over"));

    bring_event(&mut app, BringEvent::Start);
    assert_eq!(
        app.layout.prefs.share_typing,
        Some(false),
        "the built-in switched"
    );
    let run = app.client.app.plugins_page().bring.run;
    let page::BringRun::Done(done) = run else {
        panic!("still {run:?}");
    };
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].result, Ok(()));
    assert!(done[0].already);
    assert_eq!(done[0].applied, ["greeting"]);
    assert_eq!(done[0].unknown, ["unused"]);
    assert!(
        app.client
            .app
            .plugins_page()
            .plugin(PLUGIN)
            .is_some_and(|plugin| plugin.enabled),
        "turned on"
    );
    bring_event(&mut app, BringEvent::Fold("redraw2".into()));
    assert!(shows(&app, "Brought over from Vencord"));
    assert!(shows(
        &app,
        "Was installed, and is on now, 1 setting came over"
    ));
    assert!(shows(&app, "NobodyPortedThis"), "what didn't come over");

    interact(&mut app, |ui| {
        let _ = ui.click("Done");
    });
    let view = app.client.app.plugins_page();
    assert!(view.bring.found.is_none(), "nothing read is kept");
    assert!(matches!(view.bring.run, page::BringRun::Idle));
}

#[test]
fn ticks_start_as_they_were_there_and_flip() {
    let (mut app, _data) = on_plugins();
    let home = fake_home();
    plugin(&mut app, PluginEvent::Tab(PluginTab::FromClient));
    let found = bring::look(&Env {
        home: Some(home.path().to_owned()),
        os: Os::Linux,
        ..Env::default()
    });
    app.client.app.plugin_page.bring.view.found = Some(Arc::from(found));
    bring_event(&mut app, BringEvent::Choose(0));
    assert!(shows(&app, "Bring 2 over"));
    bring_event(&mut app, BringEvent::Tick(format!("port:{PLUGIN}")));
    assert!(shows(&app, "Bring 1 over"));
    bring_event(&mut app, BringEvent::Settings(false));
    assert!(!present(&app, "1 setting"), "no settings come over");
}

#[test]
fn advanced_hides_all_of_it() {
    let (mut app, _data) = on_plugins();
    assert!(present(&app, "From another client"));
    bring_event(&mut app, BringEvent::SetHidden(true));
    assert!(!present(&app, "From another client"));
    assert!(!present(
        &app,
        "Coming from Vencord, Equicord or BetterDiscord?"
    ));
    // A tab chosen before is drawn as Installed.
    plugin(&mut app, PluginEvent::Tab(PluginTab::FromClient));
    assert!(!present(&app, "Look for clients"));
    plugin(&mut app, PluginEvent::Tab(PluginTab::Advanced));
    assert!(present(&app, "Offer to bring plugins from another client"));
}

#[test]
fn a_chosen_folder_that_holds_no_client_says_so() {
    let (mut app, _data) = on_plugins();
    plugin(&mut app, PluginEvent::Tab(PluginTab::FromClient));
    let empty = tempfile::tempdir_in(local()).expect("a folder");
    bring_event(&mut app, BringEvent::Folder(empty.path().to_owned()));
    assert!(shows(&app, "Look for clients"));
    let problem = app.client.app.plugins_page().bring.problem.expect("why");
    assert!(
        problem.contains("no Vencord, Equicord or BetterDiscord plugins"),
        "{problem}"
    );
}
