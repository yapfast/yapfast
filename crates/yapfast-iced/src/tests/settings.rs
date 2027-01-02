//! Settings: Appearance offers theme shortcuts, Themes manages installed and
//! custom themes, preferences are kept across a restart, a device is chosen
//! in Voice & video, and push to talk's key is recorded and kept.

use iced::{
    Point,
    keyboard::{Key, Location, key},
    mouse,
    widget::Id,
};
use yapfast_core::voice;

#[cfg(feature = "plugins")]
use super::present;
use super::{change, interact, local, preview, shows, start};
use crate::{
    app::{
        App, Message,
        layers::{Layer, Popup},
    },
    settings::{
        Event, Section, SoundsEvent, THEME_COLOUR_CODE, ThemeEvent, appearance_event,
        voice::Event as VoiceEvent,
    },
};

/// Settings on a section, in a window tall enough to show its whole page.
pub(super) fn open(app: &mut App, section: Section) {
    app.shell.frame.height = 2400.0;
    crate::window_bar::fit_window(app);
    let _ = app.update(crate::app::settings(Event::Open(section)));
}

pub(super) fn stored(folder: &tempfile::TempDir) -> serde_json::Value {
    serde_json::from_slice(&{
        crate::layout::flush(folder.path());
        std::fs::read(folder.path().join("layout.json")).expect("the layout")
    })
    .expect("JSON")
}

/// What holds for every plugin is a tab of its own, the runtime's numbers
/// folded in it.
#[cfg(feature = "plugins")]
#[test]
fn plugin_options_have_their_own_tab() {
    use crate::settings::{PluginEvent, PluginTab};

    let (mut app, _folder) = preview();
    open(&mut app, Section::Plugins);
    assert!(!present(&app, "Allow powerful plugins"));

    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Options,
    ))));
    assert!(present(&app, "Allow powerful plugins"));
    assert!(!present(&app, "Memory budget"), "folded");
    super::interact(&mut app, |ui| {
        let _ = ui.click("Performance").expect("its title");
    });
    assert!(present(&app, "Memory budget"));
    assert!(present(&app, "Put an idle plugin away after"));

    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Installed,
    ))));
    assert!(!present(&app, "Allow powerful plugins"));
}

/// Ctrl+F on Settings → Plugins puts the keys in the search of Installed or
/// Browse, and on Options does what it does over any page: nothing.
#[cfg(feature = "plugins")]
#[test]
fn ctrl_f_on_the_plugins_focuses_their_search() {
    use crate::settings::{PluginEvent, PluginTab};
    let (mut app, _folder) = preview();
    open(&mut app, Section::Plugins);
    let ctrl_f = |app: &mut App| {
        app.update(Message::Search(crate::search::Event::Focus {
            channel: true,
        }))
        .units()
    };
    assert!(
        ctrl_f(&mut app) > 0,
        "the installed plugins' search focused"
    );
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Browse,
    ))));
    assert!(ctrl_f(&mut app) > 0, "the marketplace's search focused");
    let _ = app.update(crate::app::settings(Event::Plugin(PluginEvent::Tab(
        PluginTab::Options,
    ))));
    assert_eq!(ctrl_f(&mut app), 0, "nothing to search");
}

/// A plugin chosen from a file goes through the same runtime request as the
/// core's local installer, and the page returns to its installed rows.
#[cfg(feature = "plugins")]
#[test]
fn local_plugins_are_installed_from_settings() {
    use crate::settings::PluginEvent;

    let (mut app, data) = preview();
    let (events, _received) = tokio::sync::mpsc::unbounded_channel();
    app.client.app.open_plugins(data.path(), "0.0.0", events);
    let source = tempfile::tempdir_in(local()).expect("plugin source");
    let module = source.path().join("echo.js");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testing/plugins/bad_answer.js"),
        &module,
    )
    .expect("a plugin's module");
    std::fs::write(
        source.path().join("yapfast-plugin.json"),
        r#"{
            "api": 2, "id": "local.settings-test", "name": "Settings test",
            "version": "0.1.0", "script": "echo.js"
        }"#,
    )
    .expect("a manifest");
    open(&mut app, Section::Plugins);

    let _ = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::InstallScript(module),
    )));

    let view = app.client.app.plugins_page();
    let plugin = view
        .installed
        .iter()
        .find(|plugin| plugin.id == "local.settings-test")
        .expect("the installed row");
    assert!(!plugin.enabled);
    assert!(shows(&app, "Settings test"));

    let _ = app.update(crate::app::settings(Event::Plugin(
        PluginEvent::LoadFolder(source.path().to_owned()),
    )));
    let view = app.client.app.plugins_page();
    let plugin = view
        .installed
        .iter()
        .find(|plugin| plugin.id == "local.settings-test")
        .expect("the development folder's row");
    assert!(plugin.enabled, "a development folder starts its plugin");
}

/// A page request with no plugin system open starts it rather than answering
/// that nothing can be done: that is what an install was refused with before.
#[cfg(feature = "plugins")]
#[test]
fn a_page_request_opens_the_plugin_system() {
    use crate::client::Client;
    use yapfast_core::{plugins::page::Request, runtime::BackgroundRuntime};

    let folder = tempfile::tempdir_in(local()).expect("data folder");
    let runtime = std::sync::Arc::new(BackgroundRuntime::new().expect("runtime"));
    let mut client = Client::new(runtime, folder.path().into());
    assert!(client.app.state.plugins.is_none(), "nothing opened it yet");
    // A request that asks the runtime for nothing beyond being there: opening
    // the page would ask the helper for the marketplace.
    client.plugin_request(Request::Close);
    assert!(
        client.app.state.plugins.is_some(),
        "the request opened the plugin system"
    );
}

#[test]
fn advanced_shows_existing_logs_as_soon_as_it_opens() {
    let (mut app, folder) = preview();
    let log = folder.path().join("yapfast.log");
    std::fs::write(&log, "first diagnostic entry").unwrap();
    open(&mut app, Section::Advanced);
    assert!(shows(&app, "first diagnostic entry"));

    std::fs::write(&log, "latest diagnostic entry").unwrap();
    open(&mut app, Section::About);
    open(&mut app, Section::Advanced);
    assert!(shows(&app, "latest diagnostic entry"));
}

#[test]
fn clearing_logs_keeps_the_viewer_and_append_writer_working() {
    use std::io::Write;

    let (mut app, folder) = preview();
    let log = folder.path().join("yapfast.log");
    std::fs::write(&log, "old diagnostic entry\n").unwrap();
    let mut writer = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    open(&mut app, Section::Advanced);
    let _ = app.update(crate::app::settings(Event::ClearLogs));
    assert!(shows(&app, "The log is empty."));
    assert_eq!(std::fs::metadata(&log).unwrap().len(), 0);

    writeln!(writer, "new diagnostic entry").unwrap();
    let _ = app.update(crate::app::settings(Event::LogTick));
    assert!(shows(&app, "new diagnostic entry"));
}

#[test]
fn discords_sounds_download_for_every_sound_and_go_again() {
    use std::path::Path;
    use yapfast_core::{client_sounds::SOUNDS, sounds::Sound, themes::media::SoundSlot};

    use crate::custom_sounds;

    let (mut app, folder) = preview();
    open(&mut app, Section::Sounds);
    const FAILED: &str = "Couldn't download Discord's sounds. Check your connection and try again.";
    let sounds = |event| crate::app::settings(Event::Sounds(event));
    let own = &mut app.layout.voice.custom_sounds;
    own.upload(SoundSlot::Leave, &[7, -7]).unwrap();
    assert!(shows(&app, "Download"));
    interact(&mut app, |ui| {
        ui.click("Download").expect("the button");
    });
    assert!(shows(&app, "Downloading..."));

    // It fails, and nothing changed.
    let _ = app.update(sounds(SoundsEvent::DiscordDownloaded(false)));
    assert!(shows(&app, FAILED));
    assert!(!app.layout.voice.plays_discords());

    // They come after Settings closed.
    let came = SOUNDS.map(|(slot, ..)| (slot, vec![100, -100]));
    custom_sounds::keep_discords(folder.path(), &came).unwrap();
    let _ = app.close_settings();
    let _ = app.update(sounds(SoundsEvent::DiscordDownloaded(true)));
    let mut app = start(&folder, true);
    open(&mut app, Section::Sounds);
    let voice = &app.layout.voice;
    assert!(!voice.uses_custom_sounds());
    let plays = |app: &App, sound| {
        let file = app.layout.voice.custom_file(sound)?;
        let folder = folder.path().join("custom-sounds");
        Some(file.strip_prefix(folder).unwrap().to_path_buf())
    };
    for sound in Sound::ALL {
        let file = Path::new("discord").join(format!("{}.pcm", SoundSlot::of_sound(sound).name()));
        assert_eq!(plays(&app, sound), Some(file));
    }
    assert!(!shows(&app, FAILED));

    // They're the sound set, which another takes over from and back.
    interact(&mut app, |ui| {
        ui.click("Discord").expect("the sound set list");
    });
    interact(&mut app, |ui| {
        ui.click("Glow").expect("an instrument");
    });
    assert_eq!(plays(&app, Sound::Leave), None);
    interact(&mut app, |ui| {
        ui.click("Glow").expect("the sound set list");
    });
    interact(&mut app, |ui| {
        ui.click("Discord").expect("Discord's sounds");
    });
    assert_eq!(
        plays(&app, Sound::Leave).as_deref(),
        Some(Path::new("discord/leave.pcm"))
    );

    // The person's own files play over them.
    app.layout.voice.custom_sound_set = Some(true);
    assert_eq!(
        plays(&app, Sound::Leave).as_deref(),
        Some(Path::new("leave.pcm"))
    );
    assert_eq!(
        plays(&app, Sound::Join).as_deref(),
        Some(Path::new("discord/join.pcm"))
    );

    // Removed, the instrument chosen before is back.
    let _ = app.update(sounds(SoundsEvent::RemoveDiscords));
    assert!(shows(&app, "Download"));
    assert!(shows(&app, "Glow"));
    assert!(!shows(&app, "Discord"));
    assert_eq!(
        plays(&app, Sound::Leave).as_deref(),
        Some(Path::new("leave.pcm"))
    );
    assert_eq!(plays(&app, Sound::Join), None);
}

#[test]
fn custom_sounds_show_call_tones_and_keep_files_when_turned_off() {
    use yapfast_core::{sounds::Sound, themes::media::SoundSlot};

    use crate::custom_sounds::Choice;

    let (mut app, folder) = preview();
    open(&mut app, Section::Sounds);
    assert!(!app.layout.voice.adjust_each_sound);
    assert!(!shows(&app, "Incoming call"));
    interact(&mut app, |ui| {
        ui.click("New Kalimba").expect("the sound set list");
    });
    interact(&mut app, |ui| {
        ui.click("Glow").expect("a sound set");
    });
    assert!(shows(&app, "Glow"));
    interact(&mut app, |ui| {
        ui.click("Custom sound set").expect("the switch");
    });
    assert!(shows(&app, "Incoming call"));
    assert!(shows(&app, "Outgoing call"));
    assert!(!shows(&app, "Uploaded file"));

    interact(&mut app, |ui| {
        let row = super::last(ui, "Outgoing call");
        let source = ui
            .find(
                |candidate: iced_test::selector::Candidate<'_>| match candidate {
                    iced_test::selector::Candidate::Text {
                        content: "Default",
                        visible_bounds: Some(bounds),
                        ..
                    } if (bounds.center_y() - row.y).abs() < 8.0 => Some(bounds.center()),
                    _ => None,
                },
            )
            .expect("the outgoing call's source");
        ui.point_at(source);
        let _ = ui.simulate(iced_test::simulator::click());
    });
    // A file or the default, no other set's sounds: the only Glow is the
    // sound set's, above the rows.
    assert!(shows(&app, "Custom"));
    interact(&mut app, |ui| {
        assert!(super::last(ui, "Glow").y < super::last(ui, "Incoming call").y);
    });
    interact(&mut app, |ui| {
        ui.click("Custom").expect("the file picker option");
    });
    assert!(!shows(&app, "Custom"));
    assert_eq!(
        app.layout.voice.sound_choice(SoundSlot::Ringback),
        Choice::Default,
    );
    app.layout
        .voice
        .custom_sounds
        .upload(SoundSlot::Ring, &[100, -100])
        .unwrap();
    interact(&mut app, |ui| {
        ui.click("Custom sound set")
            .expect("turn the custom set off");
    });
    assert!(app.layout.voice.custom_file(Sound::Join).is_none());
    let mut reopened = start(&folder, true);
    open(&mut reopened, Section::Sounds);
    assert!(!reopened.layout.voice.uses_custom_sounds());
    assert!(!shows(&reopened, "Uploaded file"));
    interact(&mut reopened, |ui| {
        ui.click("Custom sound set")
            .expect("turn the custom set back on");
    });
    assert!(shows(&reopened, "Uploaded file"));
    assert_eq!(
        reopened.layout.voice.sound_choice(SoundSlot::Ring),
        Choice::File
    );
    assert_eq!(
        reopened.layout.voice.sound_choice(SoundSlot::Ringback),
        Choice::Default,
    );
    reopened.shell.frame.width = 800.0;
    crate::window_bar::fit_window(&mut reopened);
    assert!(shows(&reopened, "Outgoing call"));
    assert!(shows(&reopened, "Uploaded file"));
}

/// Voice & video's switch for the dock's list of who's in the call is
/// off until turned on, and kept.
#[test]
fn the_dock_people_switch_is_off_until_turned_on_and_kept() {
    let (mut app, folder) = preview();
    assert!(!app.layout.dock_people, "off by default");
    open(&mut app, Section::Appearance);
    interact(&mut app, |ui| {
        ui.click("Show who's in the call under Voice Connected")
            .expect("the switch");
    });
    assert!(app.layout.dock_people, "on at once");
    assert_eq!(stored(&folder)["dock_people"], true, "and kept");
}

/// The text glow switch stops a theme's soft edge, and is kept.
#[test]
fn the_text_glow_switch_stops_the_soft_edge_and_is_kept() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Appearance);
    assert!(shows(&app, "Draw text glow"), "the switch");
    interact(&mut app, |ui| {
        ui.click("Draw text glow").expect("the switch");
    });
    assert_eq!(app.layout.prefs.text_glow, Some(false), "off at once");
    assert_eq!(stored(&folder)["text_glow"], false, "and kept");
}

/// Settings open moving, once: their motion starts as they open, stays
/// through what's done in them, and turns to closing as they close, the
/// Settings closed kept, taking nothing, until they've been drawn going.
#[test]
fn settings_open_and_close_as_a_popup() {
    let (mut app, _folder) = preview();
    assert!(app.popups_moving().is_empty());
    open(&mut app, Section::Account);
    let opening = app.popups_moving();
    assert_eq!(opening.len(), 1, "Settings' motion");
    assert!(!opening[0].1, "opening");
    open(&mut app, Section::Appearance);
    assert_eq!(
        app.popups_moving(),
        opening,
        "the same motion, not a new one"
    );
    let _ = app.update(crate::app::settings(Event::Close));
    assert!(app.win.settings.get().is_none(), "closed");
    assert!(app.win.settings.leaving().is_some(), "drawn going");
    assert_eq!(app.popups_moving(), [(opening[0].0, true)], "closing");
    // Escape is the window's again while they go.
    assert!(app.layers().all(|layer| layer != Layer::Settings));
    let _ = app.update(Message::PopupGone(Popup::Layer(Layer::Settings)));
    assert!(app.win.settings.leaving().is_none(), "gone");
    assert!(app.popups_moving().is_empty());
}

/// With motion reduced, by the switch or by the desktop, popups come and go
/// at once and nothing moves under the pointer, whichever theme shows.
#[test]
fn reduced_motion_opens_and_closes_popups_at_once() {
    let (mut app, _folder) = preview();
    assert!(!app.theme.motion().duration(false).is_zero());
    app.layout.sync_reduced_motion = true;
    let _ = app.update(Message::Shell(crate::shell::Event::SystemMotion(Some(
        true,
    ))));
    open(&mut app, Section::Account);
    let still = |app: &App| {
        let motion = app.theme.motion();
        motion == motion.still() && motion.duration(false).is_zero()
    };
    assert!(still(&app));
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::Choose("sakura".into()),
    ));
    assert!(still(&app), "another theme too");
    // Going, they show nothing more and say so on the next frame.
    let _ = app.update(crate::app::settings(Event::Close));
    assert!(app.theme.motion().duration(true).is_zero());
}

/// Settings opened again as they close are the new ones, opening: the
/// ones going go at once.
#[test]
fn settings_opened_again_as_they_close_open_anew() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Account);
    let _ = app.update(crate::app::settings(Event::Close));
    open(&mut app, Section::Appearance);
    assert!(app.win.settings.leaving().is_none());
    let moving = app.popups_moving();
    assert_eq!(moving.len(), 1);
    assert!(!moving[0].1, "opening");
}

#[test]
fn a_theme_chosen_with_reduced_motion_shows_at_once_and_is_kept() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Account);
    assert!(shows(&app, "My Account"));
    interact(&mut app, |ui| {
        ui.click("Appearance").expect("the section");
    });
    assert!(shows(&app, "Yapfast"), "the first theme family");
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::ReduceMotion(true),
    ));
    interact(&mut app, |ui| {
        ui.click("Sakura").expect("its tile");
    });
    assert_eq!(app.theme.id, "sakura", "at once");
    assert_eq!(stored(&folder)["theme"], "sakura");
    assert!(shows(&app, "Current: Sakura"));
    // Escape closes Settings and lets go of what it held.
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert!(!app.win.settings.is_open());
    assert_eq!(
        start(&folder, true).theme.id,
        "sakura",
        "the next start too"
    );
}

#[test]
fn appearance_filters_the_tiles_and_opens_the_import_menu() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Appearance);
    interact(&mut app, |ui| {
        ui.click("Yap").expect("a dark theme");
    });
    interact(&mut app, |ui| {
        ui.click("Light").expect("the light filter");
    });
    assert!(shows(&app, "Catppuccin"));
    assert!(shows(&app, "Latte"));
    assert!(!shows(&app, "Macchiato"));
    assert!(shows(&app, "Current: Yap"), "selection survives the filter");

    interact(&mut app, |ui| {
        ui.click("Dark").expect("the dark filter");
    });
    assert!(shows(&app, "Macchiato"));
    assert!(!shows(&app, "Latte"));
    assert!(!shows(&app, "Custom themes"));

    interact(&mut app, |ui| {
        ui.click("Import").expect("the import menu");
    });
    assert!(shows(&app, "From file"));
    assert!(shows(&app, "From clipboard"));
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert!(app.win.settings.is_open());
    assert!(!shows(&app, "From clipboard"));
}

fn ctrl_shift_t(app: &mut App) {
    let _ = app.update(Message::Key(
        Key::Character("t".into()),
        iced::keyboard::Modifiers::COMMAND | iced::keyboard::Modifiers::SHIFT,
    ));
}

/// A small package installed in `folder`, as `installed:dev.example.small`.
fn install_small_package(folder: &tempfile::TempDir) {
    let fetched = yapfast_core::themes::install::Fetched::new(
        "https://github.com/ada/small".into(),
        String::new(),
        "main".into(),
        "0123456789abcdef0123456789abcdef01234567".into(),
        yapfast_core::themes::check::Files {
            manifest: r##"{ "theme_api": 1, "id": "dev.example.small", "name": "Small",
                "version": "1.0.0", "variants": { "dark": { "base": "yap" } } }"##
                .into(),
            ..Default::default()
        },
    )
    .expect("a package");
    yapfast_core::themes::install::Themes::open(folder.path())
        .install(&fetched)
        .expect("installed");
}

#[test]
fn ctrl_shift_t_turns_a_package_off_even_over_settings() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    install_small_package(&folder);
    let mut app = start(&folder, true);
    assert!(app.choose_theme("installed:dev.example.small"));
    assert!(app.theme.packaged());
    open(&mut app, Section::Themes);
    ctrl_shift_t(&mut app);
    assert_eq!(app.theme.id, "bonfire");
    assert!(!app.theme.packaged());
    let kept = stored(&folder);
    assert!(kept["theme"].is_null());
    assert_eq!(kept["previous_theme"], "installed:dev.example.small");
}

/// Only a package is turned off: a palette theme stays, and isn't kept
/// as anything else.
#[test]
fn ctrl_shift_t_leaves_a_palette_theme_as_it_is() {
    let (mut app, folder) = preview();
    assert!(app.choose_theme("sakura"));
    ctrl_shift_t(&mut app);
    assert_eq!(app.theme.id, "sakura");
    let kept = stored(&folder);
    assert_eq!(kept["theme"], "sakura");
}

/// A package on trial ends as Revert ends it, back to the palette theme
/// chosen, which stays kept.
#[test]
fn ctrl_shift_t_ends_a_trial_and_keeps_the_palette_theme() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    install_small_package(&folder);
    let mut app = start(&folder, true);
    assert!(app.choose_theme("sakura"));
    app.themes
        .try_installed("installed:dev.example.small")
        .expect("on trial");
    app.layout
        .theme_sounds
        .insert("trial".into(), crate::themes::SoundPrefs::default());
    app.show_wanted_theme();
    assert!(app.theme.packaged());
    ctrl_shift_t(&mut app);
    assert_eq!(app.theme.id, "sakura");
    assert!(app.themes.trial().is_none());
    assert!(!app.layout.theme_sounds.contains_key("trial"));
    assert_eq!(stored(&folder)["theme"], "sakura");
}

/// `--theme-dev`'s theme stops, and the palette theme chosen shows again.
#[test]
fn ctrl_shift_t_stops_the_dev_theme_and_keeps_the_palette_theme() {
    let (mut app, folder) = preview();
    assert!(app.choose_theme("sakura"));
    let dev = tempfile::tempdir_in(local()).expect("dev folder");
    std::fs::write(
        dev.path().join(yapfast_core::themes::MANIFEST),
        r##"{ "theme_api": 1, "id": "dev.example.dev", "name": "Dev",
            "version": "1.0.0", "variants": { "dark": { "base": "yap" } } }"##,
    )
    .unwrap();
    app.themes
        .develop(dev.path(), &app.layout)
        .expect("developed");
    app.show_wanted_theme();
    assert!(app.theme.packaged());
    ctrl_shift_t(&mut app);
    assert_eq!(app.theme.id, "sakura");
    assert!(!app.theme.packaged());
    assert!(app.themes.dev_folder().is_none(), "no longer watched");
    assert_eq!(stored(&folder)["theme"], "sakura");
}

/// The creator's preview is a package too: the key lets go of it, and
/// the palette theme chosen shows again.
#[test]
fn ctrl_shift_t_lets_go_of_the_creators_preview() {
    use crate::settings::theme_creator::Event as CreatorEvent;
    use crate::settings::{ThemeEvent, appearance_event as theme};

    let (mut app, folder) = preview();
    assert!(app.choose_theme("sakura"));
    open(&mut app, Section::Themes);
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Open)));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::AccentPreset(
        0xff6b6b,
    ))));
    assert_eq!(app.theme.id, crate::themes::CREATOR_PREVIEW_ID);
    assert!(app.theme.packaged());
    ctrl_shift_t(&mut app);
    assert_eq!(app.theme.id, "sakura");
    assert!(!app.theme.packaged());
    assert!(app.themes.find(crate::themes::CREATOR_PREVIEW_ID).is_none());
    assert!(shows(&app, "Save theme"), "the creator stays open");
    assert_eq!(stored(&folder)["theme"], "sakura");
}

#[test]
fn themes_is_its_own_settings_section_while_appearance_keeps_shortcuts() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Appearance);
    assert!(shows(&app, "Sakura"), "Appearance's shortcuts");
    assert!(!shows(&app, "Marketplace"));
    assert!(!shows(&app, "Performance and motion"));
    interact(&mut app, |ui| {
        ui.click("Themes").expect("the Themes section");
    });
    assert!(shows(&app, "Marketplace"), "the page's tabs");
    assert!(shows(&app, "Performance and motion"));
    assert!(shows(&app, "No themes yet"), "what to do with none");
}

/// Showing connections on profile cards is off until it's turned on in
/// Appearance's PROFILES, and stays on after a restart.
#[test]
fn showing_connections_on_cards_is_kept() {
    let (mut app, folder) = preview();
    assert!(!app.layout.prefs.card_connections, "off by default");
    open(&mut app, Section::Appearance);
    click_appearance_profile_switch(&mut app, "Show connections on profile cards");
    assert!(app.layout.prefs.card_connections);
    assert_eq!(stored(&folder)["card_connections"], true);
    let again = start(&folder, true);
    assert!(again.layout.prefs.card_connections);
}

fn click_appearance_profile_switch(app: &mut App, label: &str) {
    use iced::mouse::{Event, ScrollDelta};

    interact(app, |ui| {
        ui.point_at(iced::Point::new(500.0, 400.0));
        ui.simulate([iced::Event::Mouse(Event::WheelScrolled {
            delta: ScrollDelta::Pixels { x: 0.0, y: -1200.0 },
        })]);
        ui.click(label).expect("the switch below the theme grid");
    });
}

#[test]
fn an_installed_theme_applies_and_turns_off_from_themes() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    let source = folder.path().join("plum-source");
    std::fs::create_dir_all(source.join("sounds")).unwrap();
    std::fs::write(
        source.join("sounds/tick.wav"),
        include_bytes!("../../../../assets/themes/template/sounds/tick.wav"),
    )
    .unwrap();
    std::fs::write(
        source.join(yapfast_core::themes::MANIFEST),
        r##"{
            "theme_api": 1,
            "id": "dev.example.plum",
            "name": "Plum package",
            "version": "1.0.0",
            "authors": ["Ada", "Lin"],
            "description": "A quiet plum theme.",
            "options": [{
                "id": "roomy", "label": "Roomy messages", "kind": "toggle",
                "default": false, "on": { "spacing.message_gap": 12 }
            }],
            "future_sparkle": true,
            "art": {
                "particles": [{ "preset": "sparkles", "on": "theme.applied" }]
            },
            "sounds": {
                "message": "sounds/tick.wav",
                "hover": "sounds/tick.wav"
            },
            "variants": {
                "dark": {
                    "base": "yap",
                    "colours": { "chat": "#2a1a3a" },
                    "layout": {
                        "composer": "top",
                        "messages": "bubbles",
                        "chat_max_width": 720,
                        "chat_avatars": false,
                        "bubbles": { "radius": 18, "padding": [14, 7] },
                        "rail_tiles": {
                            "shape": "ticket", "width": 56, "height": 40,
                            "radius": 6, "gap": 7, "pad": 3,
                            "label": "inside", "label_size": 9,
                            "label_colour": "#f4eaff", "label_ground": "#341e4f",
                            "label_case": "upper", "pill": "unread",
                            "hover": "lift", "hover_amount": 2,
                            "selected": { "offset": [2, 1] },
                            "badge": { "ground": "#ff7eb6", "ink": "#341e4f", "radius": 5 }
                        },
                        "channel_rows": {
                            "height": 41, "gap": 5, "size": 14, "case": "upper", "inset": 10,
                            "reserve": 12,
                            "separator": { "colour": "#5a476e", "width": 1, "inset": [4, 6] },
                            "ink": { "selected": "#ffffff" },
                            "icon": { "size": 18, "gap": 6 },
                            "selected": { "underline": { "colour": "#ff7eb6", "width": 2, "offset": 3 } },
                            "meta": { "voice": "voice · {n}", "size": 10,
                                "badge": { "ground": "#ff7eb6", "ink": "#341e4f", "radius": 5 } }
                        },
                        "member_rows": {
                            "height": 52, "gap": 4, "size": 15, "case": "lower", "reserve": 15,
                            "separator": { "colour": "#5a476e", "width": 1, "inset": [5, 7] },
                            "avatar": { "size": 36, "gap": 9 },
                            "margin": [6, 7], "inset": [10, 11], "activity": "hidden",
                            "status": "text", "sub": "none",
                            "meta": { "online": "here", "playing": "playing {activity}", "size": 10 },
                            "badge": { "text": "P{online}", "ground": "#ff7eb6", "ink": "#341e4f" }
                        }
                    }
                },
                "light": { "base": "sakura" }
            }
        }"##,
    )
    .unwrap();
    let fetched = yapfast_core::themes::install::Fetched::local(&source).unwrap();
    yapfast_core::themes::install::Themes::open(folder.path())
        .install(&fetched)
        .unwrap();

    let mut app = start(&folder, true);
    open(&mut app, Section::Themes);
    assert!(shows(&app, "Plum package"));
    assert!(shows(&app, "by Ada, Lin · v1.0.0"));
    assert!(shows(&app, "Dark and light"), "its tag");
    // The package's ignored-field note is retained and shown verbatim.
    let ignored = "\"future_sparkle\" isn't something this Yapfast reads; ignored";
    assert!(
        app.themes.installed[0]
            .notes
            .iter()
            .any(|note| note == ignored)
    );
    // What this Yapfast leaves out shows with the rest of the cost.
    interact(&mut app, |ui| {
        ui.click("Details").expect("Details");
    });
    assert!(shows(&app, "Left out by this Yapfast"));
    assert!(shows(&app, ignored));
    interact(&mut app, |ui| {
        ui.click("Apply").expect("Apply");
    });
    assert_eq!(app.theme.id, "installed:dev.example.plum");
    assert_eq!(app.theme.chat, crate::style::hex(0x2a1a3a));
    let particle_events = std::sync::Arc::clone(
        app.themes
            .particles("installed:dev.example.plum")
            .expect("theme applied particles")
            .1,
    );
    particle_events.lock().unwrap().clear();
    app.timeline.heights = vec![1234.0];
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::ThemeOption(
            "installed:dev.example.plum".into(),
            "roomy".into(),
            serde_json::Value::Bool(true),
        ),
    ));
    assert_eq!(app.theme.spacing().message_gap, Some(12.0));
    assert_ne!(
        app.timeline.heights,
        vec![1234.0],
        "a metric-only option remeasures cached timeline rows"
    );
    assert!(
        particle_events.lock().unwrap().is_empty(),
        "an option resolution is not a deliberate theme apply"
    );
    let package_layout = app
        .themes
        .package_layout(&app.theme.id)
        .expect("resolved package layout");
    assert_eq!(
        package_layout.composer,
        Some(yapfast_core::themes::layout::ComposerSide::Top)
    );
    assert_eq!(
        package_layout.messages,
        Some(yapfast_core::themes::layout::MessageStyle::Bubbles)
    );
    assert_eq!(package_layout.chat_max_width, Some(720.0));
    assert_eq!(package_layout.chat_avatars, Some(false));
    assert_eq!(package_layout.bubbles.radius, Some(18.0));
    assert_eq!(package_layout.bubbles.padding, Some((14.0, 7.0)));
    let rail = package_layout.rail_tiles.as_ref().expect("rail tiles");
    assert_eq!(rail.width, 56.0);
    assert_eq!(rail.height, 40.0);
    assert_eq!(rail.label_size, 9.0);
    assert_eq!(rail.selected.offset, (2.0, 1.0));
    assert_eq!(rail.badge.radius, Some(5.0));
    assert_eq!(crate::rail::themed_width(Some(package_layout)), 74.0);
    let channels = package_layout.channel_rows.as_ref().expect("channel rows");
    assert_eq!(channels.height, Some(41.0));
    assert_eq!(channels.gap, Some(5.0));
    assert_eq!(channels.reserve, 12.0);
    assert_eq!(channels.icon.size, Some(18.0));
    assert_eq!(channels.icon.gap, Some(6.0));
    assert_eq!(channels.selected.underline.expect("underline").offset, 3.0);
    assert_eq!(channels.meta.voice, "voice · {n}");
    let members = package_layout.member_rows.as_ref().expect("member rows");
    assert_eq!(members.height, Some(52.0));
    assert_eq!(members.gap, Some(4.0));
    assert_eq!(members.reserve, 15.0);
    assert_eq!(members.avatar.size, Some(36.0));
    assert_eq!(members.meta.online.as_deref(), Some("here"));
    assert_eq!(
        members.badge.as_ref().expect("member badge").text,
        "P{online}"
    );
    assert!(!members.activity);
    assert_eq!(stored(&folder)["theme"], "installed:dev.example.plum");
    assert!(shows(&app, "Plum package"), "the applied theme's group");
    assert!(shows(&app, "Notification sounds"));
    let interface = "Interface sounds";
    assert!(shows(&app, interface));
    // The volume shows once the sounds it sets are on.
    assert!(!shows(&app, "Interface sound volume"));
    interact(&mut app, |ui| {
        ui.click("Notification sounds")
            .expect("notification sounds");
        ui.click(interface).expect("interface sounds");
        ui.click("Transitions between channels")
            .expect("theme transitions");
    });
    assert!(shows(&app, "Interface sound volume"));
    let id = "installed:dev.example.plum";
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::ThemeInterfaceVolume(id.into(), 73),
    ));
    assert!(
        app.theme.has_hover_cue(),
        "the theme shown takes the cue armed"
    );
    assert!(!app.layout.theme_sounds[id].on);
    assert!(app.layout.theme_sounds[id].interface);
    assert_eq!(app.layout.theme_sounds[id].volume, 73);
    assert!(app.layout.theme_transitions);
    let kept = stored(&folder);
    assert_eq!(kept["theme_sounds"][id]["on"], false);
    assert_eq!(kept["theme_sounds"][id]["interface"], true);
    assert_eq!(kept["theme_sounds"][id]["volume"], 73);
    assert_eq!(kept["theme_transitions"], true);

    // Returning every sound choice to its theme default removes this
    // package's map entry instead of keeping redundant settings.
    for event in [
        crate::settings::ThemeEvent::ThemeNotificationSounds(id.into(), true),
        crate::settings::ThemeEvent::ThemeInterfaceSounds(id.into(), false),
        crate::settings::ThemeEvent::ThemeInterfaceVolume(id.into(), 50),
    ] {
        let _ = app.update(crate::settings::appearance_event(event));
    }
    assert!(!app.layout.theme_sounds.contains_key(id));
    assert!(!app.theme.has_hover_cue());
    assert!(
        stored(&folder)["theme_sounds"]
            .as_object()
            .unwrap()
            .is_empty()
    );

    interact(&mut app, |ui| {
        ui.click("Turn off theme").expect("Turn off theme");
    });
    assert_eq!(app.theme.id, "bonfire");
    assert!(stored(&folder)["theme"].is_null());
    assert_eq!(start(&folder, true).theme.id, "bonfire");

    assert!(
        shows(&app, "Back to Plum package"),
        "Turn off names the theme Back will restore"
    );
    interact(&mut app, |ui| {
        ui.click("Back to Plum package").expect("Back to theme");
    });
    assert_eq!(app.theme.id, "installed:dev.example.plum");
    let layout = stored(&folder);
    assert_eq!(layout["theme"], "installed:dev.example.plum");
    assert!(layout["previous_theme"].is_null());
}

#[test]
fn a_refused_installed_theme_stays_visible_with_the_precise_reason() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    let source = folder.path().join("changed-source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join(yapfast_core::themes::MANIFEST),
        r##"{
            "theme_api": 1,
            "id": "dev.example.changed",
            "name": "Changed",
            "version": "1.0.0",
            "variants": { "dark": { "base": "yap" } }
        }"##,
    )
    .unwrap();
    let fetched = yapfast_core::themes::install::Fetched::local(&source).unwrap();
    let themes = yapfast_core::themes::install::Themes::open(folder.path());
    themes.install(&fetched).unwrap();
    let installed = themes.installed();
    let stored_manifest = installed[0].folder.join(yapfast_core::themes::MANIFEST);
    std::fs::write(stored_manifest, "{}").unwrap();

    let mut app = start(&folder, true);
    open(&mut app, Section::Themes);
    assert!(app.themes.installed.is_empty());
    assert_eq!(app.themes.refused.len(), 1);
    assert!(shows(&app, "THEMES THAT COULDN'T BE OPENED"));
    assert!(shows(&app, "dev.example.changed"));
    assert!(shows(&app, "its theme.json changed since it was installed"));
}

#[test]
fn a_custom_theme_is_made_edited_and_deleted_in_themes() {
    use crate::settings::appearance_event as theme;
    let (mut app, folder) = preview();
    open(&mut app, Section::Appearance);
    interact(&mut app, |ui| {
        ui.click("New theme").expect("New theme");
    });
    assert_eq!(
        app.win.settings.get().map(|settings| settings.section()),
        Some(Section::Themes),
        "Appearance's shortcut opens the Themes creator"
    );
    assert!(shows(&app, "START FROM") && shows(&app, "EVERY COLOUR"));
    // A colour typed shows at once; one that isn't a colour says so.
    let chat = yapfast_core::theme::Theme::NAMES
        .iter()
        .position(|name| *name == "chat")
        .expect("chat");
    let _ = app.update(theme(crate::settings::ThemeEvent::Colour(
        chat,
        "#102030".into(),
    )));
    assert_eq!(app.theme.chat, crate::style::hex(0x102030));
    let _ = app.update(theme(crate::settings::ThemeEvent::Colour(
        chat,
        "#1020".into(),
    )));
    assert!(shows(&app, "Not a colour"));
    assert_eq!(
        app.theme.chat,
        crate::style::hex(0x102030),
        "the last good one"
    );
    let _ = app.update(theme(crate::settings::ThemeEvent::Colour(
        chat,
        "#203040".into(),
    )));
    let _ = app.update(theme(crate::settings::ThemeEvent::Name("Harbour".into())));
    interact(&mut app, |ui| {
        ui.click("Save theme").expect("Save theme");
    });
    assert_eq!(app.theme.id, "custom:1", "chosen once saved");
    let layout = stored(&folder);
    assert_eq!(layout["theme"], "custom:1");
    assert_eq!(layout["custom_themes"][0]["name"], "Harbour");
    assert_eq!(layout["custom_themes"][0]["colours"]["chat"], "#203040");
    assert!(shows(&app, "Harbour"), "among the tiles");
    // Edited, then cancelled: the theme from before comes back.
    let _ = app.update(theme(crate::settings::ThemeEvent::Edit("custom:1".into())));
    assert!(shows(&app, "EVERY COLOUR") && shows(&app, "Save"));
    let _ = app.update(theme(crate::settings::ThemeEvent::Colour(
        chat,
        "#ffffff".into(),
    )));
    assert_eq!(app.theme.chat, crate::style::hex(0xffffff));
    interact(&mut app, |ui| {
        ui.click("Cancel").expect("Cancel");
    });
    assert_eq!(app.theme.chat, crate::style::hex(0x203040));
    // Deleted, asked once more: the chosen theme goes, and Yap shows.
    let _ = app.update(theme(crate::settings::ThemeEvent::Edit("custom:1".into())));
    interact(&mut app, |ui| {
        ui.click("Delete theme").expect("Delete theme");
    });
    assert!(shows(&app, "Delete it for good"));
    interact(&mut app, |ui| {
        ui.click("Delete it for good").expect("Delete it for good");
    });
    assert_eq!(app.theme.id, "yap");
    assert_eq!(stored(&folder)["custom_themes"], serde_json::json!([]));
}

#[test]
fn a_new_themes_pill_and_header_follow_its_text_and_chat_until_set() {
    use crate::settings::{ThemeEvent, appearance_event as theme};
    use yapfast_core::theme::{Parts, Theme};
    let (mut app, folder) = preview();
    open(&mut app, Section::Appearance);
    interact(&mut app, |ui| {
        ui.click("New theme").expect("New theme");
    });
    let at = |name: &str| Theme::NAMES.iter().position(|known| *known == name);
    let (chat, text) = (at("chat").expect("chat"), at("text").expect("text"));
    let part = |token: &str| Parts::TOKENS.iter().position(|known| *known == token);
    let header = Theme::NAMES.len() + part("header").expect("header");
    assert!(
        shows(&app, "pill") && shows(&app, "header"),
        "rows of their own"
    );
    // Not set, they follow: the pill is the new text, and the header has
    // no ground of its own over the new chat.
    let _ = app.update(theme(ThemeEvent::Colour(chat, "#102030".into())));
    let _ = app.update(theme(ThemeEvent::Colour(text, "#f0e0d0".into())));
    assert_eq!(app.theme.pill(), crate::style::hex(0xf0e0d0));
    assert_eq!(app.theme.header_ground(), None);
    // Set, the header keeps its own through another chat; the pill still
    // follows the text.
    let _ = app.update(theme(ThemeEvent::Colour(header, "#0a141d".into())));
    let _ = app.update(theme(ThemeEvent::Colour(chat, "#000000".into())));
    let _ = app.update(theme(ThemeEvent::Colour(text, "#d7e7f2".into())));
    assert_eq!(
        app.theme.header_ground(),
        Some(crate::style::hex(0x0a141d).into())
    );
    assert_eq!(app.theme.pill(), crate::style::hex(0xd7e7f2));
    interact(&mut app, |ui| {
        ui.click("Save theme").expect("Save theme");
    });
    let colours = &stored(&folder)["custom_themes"][0]["colours"];
    assert_eq!(colours["header"], "#0a141d");
    assert!(colours.get("pill").is_none(), "the pill still follows");
    assert_eq!(
        app.theme.header_ground(),
        Some(crate::style::hex(0x0a141d).into()),
        "as saved"
    );
}

#[test]
fn the_guided_creator_previews_undoes_exports_and_keeps_its_recipe() {
    use crate::settings::theme_creator::{Event as CreatorEvent, PictureArrival, Step};
    use crate::settings::{ThemeEvent, appearance_event as theme};
    use yapfast_core::themes::creator::{Density, Messages};

    let (mut app, folder) = preview();
    open(&mut app, Section::Themes);
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Open)));
    assert!(shows(&app, "Save theme"));
    assert!(shows(&app, "START FROM A THEME"));
    let generation = app
        .win
        .settings
        .get()
        .and_then(|settings| settings.creator.as_ref())
        .map(|creator| creator.generation())
        .expect("creator generation");

    let opened_accent = app.theme.accent;
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::AccentPreset(
        0xff6b6b,
    ))));
    assert_ne!(
        app.theme.accent, opened_accent,
        "the window previews colours"
    );
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Undo)));
    assert_eq!(app.theme.accent, opened_accent, "Undo restores the preview");
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::AccentPreset(
        0xff6b6b,
    ))));

    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Step(Step::Shape))));
    assert!(shows(&app, "MESSAGES") && shows(&app, "CORNERS"));
    for event in [
        CreatorEvent::Messages(Messages::Cards),
        CreatorEvent::Corners(80),
        CreatorEvent::Density(Density::Roomy),
        CreatorEvent::Outline(2),
        CreatorEvent::Glass(true),
    ] {
        let _ = app.update(theme(ThemeEvent::Creator(event)));
    }

    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Step(Step::Fonts))));
    assert!(shows(&app, "FONT") && shows(&app, "Headings"));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Body(
        "tech".into(),
    ))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Headings(Some(
        "slab".into(),
    )))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::FontReady(
        generation,
        true,
        Ok(
            include_bytes!("../../../../assets/fonts/display-names/DisplayName-Medieval.otf")
                .to_vec(),
        ),
    ))));
    let imported_font = app
        .win
        .settings
        .get()
        .and_then(|settings| settings.creator.as_ref())
        .and_then(|creator| creator.spec.fonts.first())
        .map(|font| font.file.clone())
        .expect("the imported font");

    let picture = PictureArrival::prepare(include_bytes!(
        "../../../../assets/themes/template/preview.png"
    ))
    .expect("the example picture");
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::PictureReady(
        generation,
        Ok(picture),
    ))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Blur(62))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Dim(47))));
    assert_eq!(app.theme.id, crate::themes::CREATOR_PREVIEW_ID);
    let stock = crate::themes::theme("stock", &yapfast_core::theme::YAP);
    assert_ne!(
        app.theme.surface_radius("button", 6.0),
        stock.surface_radius("button", 6.0),
        "shape tokens preview before Save"
    );
    assert_ne!(
        app.theme.header_font(crate::fonts::BOLD).family,
        crate::fonts::BOLD.family,
        "the imported heading font previews before Save"
    );
    assert!(
        app.themes
            .glass(
                crate::themes::CREATOR_PREVIEW_ID,
                yapfast_core::themes::package::art::ArtSurface::Sidebar,
            )
            .is_some(),
        "picture glass previews before Save"
    );

    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Step(
        Step::Advanced,
    ))));
    assert!(shows(&app, "EVERY COLOUR"));
    let chat = yapfast_core::theme::Theme::NAMES
        .iter()
        .position(|name| *name == "chat")
        .expect("chat");
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::AdvancedColour(
        chat,
        "#102030".into(),
    ))));
    assert_eq!(app.theme.chat, crate::style::hex(0x102030));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Name(
        "Guided Plum".into(),
    ))));

    let exported = tempfile::tempdir_in(local()).expect("export folder");
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::ExportTo(
        generation,
        Some(exported.path().to_owned()),
    ))));
    let exported = exported.path().join("guided-plum");
    assert!(exported.join("theme.json").is_file());
    assert!(exported.join("LICENSE").is_file());
    assert!(exported.join("fonts/DisplayName-Mainframe.ttf").is_file());
    assert!(exported.join(&imported_font).is_file());
    assert!(exported.join("art/picture.jpg").is_file());

    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Save)));
    assert_eq!(app.theme.id, "custom:1", "the saved theme is chosen");
    assert_ne!(
        app.theme.surface_radius("button", 6.0),
        stock.surface_radius("button", 6.0),
        "the saved creator shape applies without a restart"
    );
    assert!(
        app.themes
            .glass(
                "custom:1",
                yapfast_core::themes::package::art::ArtSurface::Sidebar,
            )
            .is_some(),
        "the saved creator glass applies without a restart"
    );
    let layout = stored(&folder);
    let custom = &layout["custom_themes"][0];
    assert_eq!(custom["name"], "Guided Plum");
    assert_eq!(custom["folder"], "themes/creator/1");
    assert_eq!(custom["creator"]["messages"], "cards");
    assert_eq!(custom["creator"]["corners"], 80);
    assert_eq!(custom["creator"]["density"], "roomy");
    assert_eq!(custom["creator"]["outline"], 2);
    assert_eq!(custom["creator"]["glass"], true);
    assert_eq!(custom["creator"]["body"], "tech");
    assert_eq!(custom["creator"]["headings"], imported_font);
    assert_eq!(custom["creator"]["background"], "picture");
    assert_eq!(custom["creator"]["blur"], 62);
    assert_eq!(custom["creator"]["dim"], 47);
    assert_eq!(custom["colours"]["chat"], "#102030");
    assert!(folder.path().join("themes/creator/1/theme.json").is_file());
    assert!(folder.path().join("themes/creator/1/LICENSE").is_file());

    let mut restarted = start(&folder, true);
    assert_eq!(restarted.theme.id, "custom:1");
    assert_ne!(
        restarted.theme.surface_radius("button", 6.0),
        stock.surface_radius("button", 6.0),
        "the creator shape resolves after restart"
    );
    assert!(
        restarted
            .themes
            .glass(
                "custom:1",
                yapfast_core::themes::package::art::ArtSurface::Sidebar,
            )
            .is_some(),
        "the creator picture/glass assets resolve after restart"
    );
    assert_eq!(
        restarted.themes.custom[0].creator.as_ref().unwrap().corners,
        80
    );
    assert_eq!(
        restarted.themes.custom[0].folder.as_deref(),
        Some("themes/creator/1")
    );

    open(&mut restarted, Section::Themes);
    let _ = restarted.update(theme(ThemeEvent::Edit("custom:1".into())));
    assert!(
        restarted
            .win
            .settings
            .get()
            .is_some_and(|settings| settings.creator.is_some() && settings.editor.is_none()),
        "a creator theme reopens in the guided creator"
    );
    let _ = restarted.update(theme(ThemeEvent::Creator(CreatorEvent::Corners(20))));
    let _ = restarted.update(theme(ThemeEvent::Creator(CreatorEvent::Name(
        "Guided Plum edited".into(),
    ))));
    let _ = restarted.update(theme(ThemeEvent::Creator(CreatorEvent::Save)));
    assert_eq!(
        restarted.themes.custom.len(),
        1,
        "Edit updates, not duplicates"
    );
    assert_eq!(restarted.themes.custom[0].id, "custom:1");
    assert_eq!(restarted.themes.custom[0].name, "Guided Plum edited");
    assert_eq!(
        restarted.themes.custom[0].creator.as_ref().unwrap().corners,
        20
    );
    assert!(
        folder
            .path()
            .join("themes/creator/1/art/picture.jpg")
            .is_file()
    );

    let _ = restarted.update(theme(ThemeEvent::Edit("custom:1".into())));
    let _ = restarted.update(theme(ThemeEvent::Creator(CreatorEvent::Delete)));
    let _ = restarted.update(theme(ThemeEvent::Creator(CreatorEvent::Delete)));
    assert!(restarted.themes.custom.is_empty());
    assert_eq!(restarted.theme.id, "yap");
    assert!(stored(&folder)["previous_theme"].is_null());
    assert!(
        !folder.path().join("themes/creator/1").exists(),
        "Delete removes only the creator-owned package folder"
    );
}

#[test]
fn creator_assets_follow_undo_start_over_and_async_generations() {
    use crate::settings::theme_creator::{Event as CreatorEvent, PictureArrival, Step, Suggested};
    use crate::settings::{ThemeEvent, appearance_event as theme};

    let (mut app, folder) = preview();
    open(&mut app, Section::Themes);
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Open)));
    let generation = app
        .win
        .settings
        .get()
        .and_then(|settings| settings.creator.as_ref())
        .map(|creator| creator.generation())
        .unwrap();
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Cancel)));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Open)));
    let current = app
        .win
        .settings
        .get()
        .and_then(|settings| settings.creator.as_ref())
        .map(|creator| creator.generation())
        .unwrap();
    assert_ne!(generation, current);
    let suggested = Suggested::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/themes/template/preview.png"),
    )
    .expect("suggested picture thumbnail");
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Suggestions(
        current,
        vec![suggested],
    ))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Step(Step::Start))));
    assert!(shows(&app, "OR FROM A PICTURE"));

    let old_picture = PictureArrival::prepare(include_bytes!(
        "../../../../assets/themes/template/preview.png"
    ))
    .unwrap();
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::PictureReady(
        generation,
        Ok(old_picture),
    ))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::FontReady(
        generation,
        false,
        Ok(
            include_bytes!("../../../../assets/fonts/display-names/DisplayName-Medieval.otf")
                .to_vec(),
        ),
    ))));
    let creator = app.win.settings.get().unwrap().creator.as_ref().unwrap();
    assert!(creator.spec.picture.is_none() && creator.spec.fonts.is_empty());
    assert!(
        !folder
            .path()
            .join("themes/creator/draft/art/picture.jpg")
            .exists()
    );

    let picture = PictureArrival::prepare(include_bytes!(
        "../../../../assets/themes/template/preview.png"
    ))
    .unwrap();
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::PictureReady(
        current,
        Ok(picture),
    ))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::FontReady(
        current,
        false,
        Ok(
            include_bytes!("../../../../assets/fonts/display-names/DisplayName-Medieval.otf")
                .to_vec(),
        ),
    ))));
    let font = app
        .win
        .settings
        .get()
        .unwrap()
        .creator
        .as_ref()
        .unwrap()
        .spec
        .fonts[0]
        .file
        .clone();
    assert!(
        folder
            .path()
            .join("themes/creator/draft/art/picture.jpg")
            .is_file()
    );
    assert!(
        folder
            .path()
            .join("themes/creator/draft")
            .join(&font)
            .is_file()
    );

    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Start(0))));
    assert!(
        !folder
            .path()
            .join("themes/creator/draft/art/picture.jpg")
            .exists()
    );
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Undo)));
    let restored = app.win.settings.get().unwrap().creator.as_ref().unwrap();
    assert!(restored.spec.picture.is_some());
    assert_eq!(restored.spec.body, font);
    assert!(
        folder
            .path()
            .join("themes/creator/draft/art/picture.jpg")
            .is_file()
    );
    assert!(
        folder
            .path()
            .join("themes/creator/draft")
            .join(&font)
            .is_file()
    );

    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::StartOver)));
    let reset = app.win.settings.get().unwrap().creator.as_ref().unwrap();
    assert!(reset.spec.picture.is_none() && reset.spec.fonts.is_empty());
    assert!(
        !folder
            .path()
            .join("themes/creator/draft/art/picture.jpg")
            .exists()
    );
    assert!(
        !folder
            .path()
            .join("themes/creator/draft")
            .join(font)
            .exists()
    );
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Corners(90))));
    let preview = app.theme.clone();
    assert_eq!(preview.id, crate::themes::CREATOR_PREVIEW_ID);
    let stock = crate::themes::theme("stock", &yapfast_core::theme::YAP);
    assert_ne!(preview.surface_radius("button", 6.0), stock.radius(6.0));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Cancel)));
    assert!(
        app.themes.find(crate::themes::CREATOR_PREVIEW_ID).is_none(),
        "cancel removes the draft package"
    );
    assert_eq!(
        app.theme.surface_radius("button", 6.0),
        stock.radius(6.0),
        "the window lets go of the preview's metrics"
    );
    assert!(!app.theme.packaged());
}

#[test]
fn creator_delete_refuses_a_folder_outside_its_owned_tree() {
    use crate::settings::theme_creator::Event as CreatorEvent;
    use crate::settings::{ThemeEvent, appearance_event as theme};
    use yapfast_core::theme::Custom;

    let folder = tempfile::tempdir_in(local()).unwrap();
    std::fs::create_dir_all(folder.path().join("themes/creator")).unwrap();
    let external = tempfile::tempdir_in(local()).unwrap();
    std::fs::write(external.path().join("keep"), b"mine").unwrap();
    let custom = Custom {
        id: "custom:1".into(),
        name: "Outside".into(),
        base: "yap",
        theme: yapfast_core::theme::YAP,
        parts: Default::default(),
        creator: Some(yapfast_core::themes::creator::Spec::default()),
        folder: Some(external.path().display().to_string()),
    };
    crate::layout::store(folder.path(), "custom_themes", [&custom]);
    crate::layout::store(folder.path(), "theme", "custom:1");
    crate::layout::flush(folder.path());

    let mut app = start(&folder, true);
    open(&mut app, Section::Themes);
    let _ = app.update(theme(ThemeEvent::Edit("custom:1".into())));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Delete)));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Delete)));
    assert_eq!(
        app.themes.custom.len(),
        1,
        "refused deletion keeps the theme"
    );
    assert!(
        external.path().join("keep").is_file(),
        "external data is untouched"
    );
    assert!(
        app.win
            .settings
            .get()
            .and_then(|settings| settings.creator.as_ref())
            .and_then(|creator| creator.note.as_ref())
            .is_some_and(|(note, bad)| *bad && note.contains("not owned by the theme creator"))
    );
}

#[test]
fn creator_save_migrates_an_external_folder_without_touching_it() {
    use crate::settings::theme_creator::Event as CreatorEvent;
    use crate::settings::{ThemeEvent, appearance_event as theme};
    use yapfast_core::theme::Custom;

    let folder = tempfile::tempdir_in(local()).unwrap();
    let external = tempfile::tempdir_in(local()).unwrap();
    std::fs::write(external.path().join("keep"), b"mine").unwrap();
    let custom = Custom {
        id: "custom:1".into(),
        name: "Outside".into(),
        base: "yap",
        theme: yapfast_core::theme::YAP,
        parts: Default::default(),
        creator: Some(yapfast_core::themes::creator::Spec::default()),
        folder: Some(external.path().display().to_string()),
    };
    crate::layout::store(folder.path(), "custom_themes", [&custom]);
    crate::layout::store(folder.path(), "theme", "custom:1");
    crate::layout::flush(folder.path());

    let mut app = start(&folder, true);
    open(&mut app, Section::Themes);
    let _ = app.update(theme(ThemeEvent::Edit("custom:1".into())));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Name(
        "Migrated".into(),
    ))));
    let _ = app.update(theme(ThemeEvent::Creator(CreatorEvent::Save)));
    assert!(
        external.path().join("keep").is_file(),
        "external data is untouched"
    );
    assert_eq!(app.themes.custom.len(), 1);
    assert_eq!(
        app.themes.custom[0].folder.as_deref(),
        Some("themes/creator/1")
    );
    assert!(folder.path().join("themes/creator/1/theme.json").is_file());
}

#[test]
fn a_custom_theme_is_exported_from_the_editor_and_imported_by_another_install() {
    use crate::settings::{ThemeEvent, appearance_event as theme};
    use yapfast_core::theme::Theme;
    let files = tempfile::tempdir_in(super::local()).expect("test folder");
    let (mut app, _folder) = preview();
    open(&mut app, Section::Appearance);
    let file = |app: &App| app.win.settings.get().expect("Settings").theme_file();
    let note = |app: &App| app.win.settings.get().expect("Settings").theme_note.clone();

    // Nothing to export outside the editor, or while a field holds no colour.
    assert!(file(&app).is_none());
    let _ = app.update(theme(ThemeEvent::Choose("tokyo-night".into())));
    app.finish_headless_theme_capture();
    interact(&mut app, |ui| {
        ui.click("New theme").expect("New theme");
    });
    let _ = app.update(theme(ThemeEvent::Name("Night / Shift".into())));
    let chat = Theme::NAMES
        .iter()
        .position(|name| *name == "chat")
        .expect("chat");
    let _ = app.update(theme(ThemeEvent::Colour(chat, "#102030".into())));
    let _ = app.update(theme(ThemeEvent::Dark(false)));
    let made = app
        .win
        .settings
        .get()
        .and_then(|settings| settings.editor.as_ref())
        .map(|editor| editor.theme)
        .expect("the editor");
    let _ = app.update(theme(ThemeEvent::Colour(chat, "#10".into())));
    assert!(file(&app).is_none());
    let _ = app.update(theme(ThemeEvent::Colour(chat, "#102030".into())));

    // The unsaved edit exports as it stands, and Copy says it copied it.
    let _ = app.update(theme(ThemeEvent::Copy));
    assert!(shows(&app, "Copied the theme to the clipboard."));
    let (file_name, text) = file(&app).expect("a theme to export");
    assert_eq!(file_name, "Night - Shift.yapfast-theme.json");
    let path = files.path().join(&file_name);
    std::fs::write(&path, &text).expect("the file");
    let _ = app.update(theme(ThemeEvent::Exported(file_name.clone(), Ok(()))));
    assert!(shows(&app, "Exported to Night - Shift.yapfast-theme.json."));
    assert_eq!(note(&app).map(|(_, wrong)| wrong), Some(false));
    let _ = app.update(theme(ThemeEvent::Exported(
        file_name,
        Err("disk full".into()),
    )));
    assert!(shows(&app, "Couldn't save the theme file: disk full"));
    assert_eq!(note(&app).map(|(_, wrong)| wrong), Some(true));
    interact(&mut app, |ui| {
        ui.click("Cancel").expect("Cancel");
    });
    assert_eq!(note(&app), None, "gone with the editor");

    // Another install loads it as a theme of its own, chosen, and keeps it.
    let (mut other, other_folder) = preview();
    open(&mut other, Section::Appearance);
    let _ = other.update(theme(ThemeEvent::Imported(path.clone())));
    other.finish_headless_theme_capture();
    assert_eq!(other.theme.id, "custom:1");
    assert_eq!(other.theme.chat, crate::style::hex(0x102030));
    assert!(!other.theme.dark);
    assert_eq!(other.themes.custom.len(), 1);
    assert_eq!(other.themes.custom[0].name, "Night / Shift");
    assert_eq!(other.themes.custom[0].base, "tokyo-night");
    assert_eq!(other.themes.custom[0].theme, made);
    assert!(shows(&other, "Night / Shift"), "among the tiles");
    assert!(shows(&other, "Imported Night / Shift."));
    assert_eq!(note(&other).map(|(_, wrong)| wrong), Some(false));
    let layout = stored(&other_folder);
    assert_eq!(layout["theme"], "custom:1");
    assert_eq!(layout["custom_themes"][0]["base"], "tokyo-night");
    assert_eq!(layout["custom_themes"][0]["colours"]["chat"], "#102030");

    // Importing it again adds another with its own id.
    let _ = other.update(theme(ThemeEvent::Imported(path.clone())));
    other.finish_headless_theme_capture();
    assert_eq!(other.theme.id, "custom:2");
    assert_eq!(other.themes.custom.len(), 2);

    // Pasting the same text, as Copy put it on the clipboard, adds one too;
    // a clipboard without text or with other text changes nothing but the
    // note.
    let pasted = std::fs::read_to_string(&path).expect("the file");
    let _ = other.update(theme(ThemeEvent::Pasted(Some(pasted))));
    other.finish_headless_theme_capture();
    assert_eq!(other.theme.id, "custom:3");
    assert_eq!(other.themes.custom[2].theme, made);
    let _ = other.update(theme(ThemeEvent::Pasted(None)));
    assert!(shows(&other, "The clipboard holds no text."));
    let _ = other.update(theme(ThemeEvent::Pasted(Some("hello".into()))));
    assert!(shows(&other, "That is not a Yapfast theme."));
    assert_eq!(other.themes.custom.len(), 3);

    // A file that isn't a theme, or can't be read, changes nothing but the
    // note.
    let junk = files.path().join("junk.json");
    std::fs::write(&junk, "{}").expect("the file");
    let _ = other.update(theme(ThemeEvent::Imported(junk)));
    assert!(shows(&other, "That is not a Yapfast theme."));
    assert_eq!(note(&other).map(|(_, wrong)| wrong), Some(true));
    let missing = files.path().join("missing.json");
    let _ = other.update(theme(ThemeEvent::Imported(missing)));
    assert!(note(&other).is_some_and(|(note, wrong)| wrong && note.starts_with("Couldn't read")));
    assert_eq!(other.theme.id, "custom:3");
    assert_eq!(other.themes.custom.len(), 3);

    // The editor owns the window's colours while it is open.
    interact(&mut other, |ui| {
        ui.click("New theme").expect("New theme");
    });
    let _ = other.update(theme(ThemeEvent::Imported(path)));
    assert!(shows(
        &other,
        "Save or cancel the theme being edited first."
    ));
    let _ = other.update(theme(ThemeEvent::Pasted(Some(text))));
    assert_eq!(other.themes.custom.len(), 3);
    interact(&mut other, |ui| {
        ui.click("Cancel").expect("Cancel");
    });
    assert_eq!(note(&other), None);
}

#[test]
fn the_theme_editors_colour_picker_opens_picks_and_dismisses() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Appearance);
    interact(&mut app, |ui| {
        ui.click("New theme").expect("New theme");
    });
    let chat = yapfast_core::theme::Theme::NAMES
        .iter()
        .position(|name| *name == "chat")
        .expect("chat");
    let picker = |app: &App| {
        app.win
            .settings
            .get()
            .and_then(|settings| settings.editor.as_ref())
            .and_then(|editor| editor.picker)
    };
    let swatch_at = |ui: &mut iced_test::Simulator<'_, Message>, name: &str| {
        let label = ui
            .find(name)
            .expect(name)
            .visible_bounds()
            .expect("in view");
        Point::new(label.x - 10.0 - 14.0, label.center_y())
    };
    let click_at = |ui: &mut iced_test::Simulator<'_, Message>, point: Point| {
        ui.point_at(point);
        ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    };

    // Clicking a colour's swatch opens its ColourPad card under it.
    assert_eq!(picker(&app), None);
    interact(&mut app, |ui| {
        let swatch = swatch_at(ui, "chat");
        click_at(ui, swatch);
    });
    assert_eq!(picker(&app), Some(chat));

    // Clicking on the ColourPad's hue strip and square updates the hex
    // field and live preview immediately.
    let before = app.theme.chat;
    interact(&mut app, |ui| {
        let code = ui
            .find(Id::new(THEME_COLOUR_CODE))
            .expect("the picker's code field")
            .bounds();
        // One third across the hue strip (10 px tall, 14 px above the code field).
        click_at(ui, Point::new(code.x + code.width / 3.0, code.y - 19.0));
        // Upper-right of the saturation/brightness square (150 px tall, 34 px above code).
        click_at(ui, Point::new(code.x + code.width - 2.0, code.y - 180.0));
    });
    assert_ne!(app.theme.chat, before, "live preview updated from pad");
    let pad_hex = app
        .win
        .settings
        .get()
        .and_then(|settings| settings.editor.as_ref())
        .expect("editor")
        .fields[chat]
        .1
        .clone();
    assert!(shows(&app, &pad_hex), "hex field updated from pad");

    // Exact HSV picks update hex + preview, and hue stays while on black/grey.
    let _ = app.update(appearance_event(ThemeEvent::Hsv([240.0, 1.0, 0.5])));
    assert_eq!(app.theme.chat, crate::style::hex(0x000080));
    assert!(shows(&app, "#000080"));
    let _ = app.update(appearance_event(ThemeEvent::Hsv([120.0, 0.0, 0.0])));
    assert_eq!(app.theme.chat, crate::style::hex(0x000000));
    let hsv_hue = app
        .win
        .settings
        .get()
        .and_then(|settings| settings.editor.as_ref())
        .expect("editor")
        .hsv[0];
    assert_eq!(hsv_hue, 120.0, "hue kept while on black");
    let _ = app.update(appearance_event(ThemeEvent::Hsv([120.0, 1.0, 1.0])));
    assert_eq!(app.theme.chat, crate::style::hex(0x00ff00));

    // Typing a hex code into the picker's field updates the preview and pad.
    interact(&mut app, |ui| {
        ui.click(Id::new(THEME_COLOUR_CODE))
            .expect("the picker's code field");
        ui.tap_key(Key::Named(key::Named::End));
        for _ in 0..7 {
            ui.tap_key(Key::Named(key::Named::Backspace));
        }
        ui.typewrite("#123456");
    });
    assert_eq!(app.theme.chat, crate::style::hex(0x123456));
    assert!(shows(&app, "#123456"));

    // Clicking outside the popover dismisses the picker without closing Settings.
    interact(&mut app, |ui| {
        click_at(ui, Point::new(10.0, 10.0));
    });
    assert_eq!(picker(&app), None);
    assert!(app.win.settings.is_open());
    assert_eq!(app.theme.chat, crate::style::hex(0x123456));

    // Reopening and pressing Escape closes the picker first, then Settings.
    interact(&mut app, |ui| {
        let swatch = swatch_at(ui, "chat");
        click_at(ui, swatch);
    });
    assert_eq!(picker(&app), Some(chat));
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert_eq!(picker(&app), None);
    assert!(app.win.settings.is_open(), "Settings stays open");
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert!(!app.win.settings.is_open());
}

#[test]
fn the_theme_colour_picker_preserves_alpha_on_translucent_tokens() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Appearance);
    interact(&mut app, |ui| {
        ui.click("New theme").expect("New theme");
    });
    let accent_soft = yapfast_core::theme::Theme::NAMES
        .iter()
        .position(|name| *name == "accent_soft")
        .expect("accent_soft");
    let _ = app.update(appearance_event(ThemeEvent::Picker(Some(accent_soft))));
    let _ = app.update(appearance_event(ThemeEvent::Hsv([120.0, 1.0, 1.0])));
    let hex = &app
        .win
        .settings
        .get()
        .and_then(|settings| settings.editor.as_ref())
        .expect("editor")
        .fields[accent_soft]
        .1;
    assert_eq!(hex, "#00ff0026", "alpha kept on translucent token");
    assert_eq!(
        app.theme.accent_soft,
        iced::Color::from_rgba8(0, 255, 0, f32::from(0x26u8) / 255.0)
    );
    // Shorthand #rgb and #rrggbbaa work too, and picking preserves the typed alpha.
    let _ = app.update(appearance_event(ThemeEvent::Colour(
        accent_soft,
        "#345".into(),
    )));
    assert_eq!(app.theme.accent_soft, crate::style::hex(0x334455));
    let _ = app.update(appearance_event(ThemeEvent::Colour(
        accent_soft,
        "#11223380".into(),
    )));
    let _ = app.update(appearance_event(ThemeEvent::Hsv([0.0, 1.0, 1.0])));
    let hex = &app
        .win
        .settings
        .get()
        .and_then(|settings| settings.editor.as_ref())
        .expect("editor")
        .fields[accent_soft]
        .1;
    assert_eq!(hex, "#ff000080");
    // Switching the Start From template closes any open picker.
    let _ = app.update(appearance_event(ThemeEvent::Start(0)));
    assert_eq!(
        app.win
            .settings
            .get()
            .and_then(|settings| settings.editor.as_ref())
            .and_then(|editor| editor.picker),
        None
    );
}

#[test]
fn splitting_long_discord_messages_is_opt_in_and_kept_across_restarts() {
    let (mut app, folder) = preview();
    assert!(!app.client.app.state.split_long_messages);
    let toggle = |app: &mut App| {
        open(app, Section::Messages);
        interact(app, |ui| {
            ui.click("Split long Discord messages").expect("the switch");
        });
    };
    toggle(&mut app);
    assert!(app.client.app.state.split_long_messages);
    let mut again = start(&folder, true);
    assert!(again.client.app.state.split_long_messages);
    toggle(&mut again);
    assert!(!again.client.app.state.split_long_messages);
    assert_eq!(stored(&folder)["split_long_messages"], false);
}

#[test]
fn preferences_are_kept_across_a_restart() {
    let (mut app, folder) = preview();
    // The newest message sent at a time of its own, as Discord's are.
    change(&mut app, |state| {
        let mut messages = (*state.messages).clone();
        let last = messages.last_mut().expect("a message");
        let mut message = (**last).clone();
        message.timestamp = 1_790_000_000;
        *last = std::sync::Arc::new(message);
        state.messages = std::sync::Arc::new(messages);
    });
    open(&mut app, Section::LanguageTime);
    assert_eq!(app.layout.prefs.twelve_hour_clock, None);
    assert_eq!(
        app.layout.prefs.twelve_hour(),
        crate::system_clock::twelve_hour()
    );
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::TimeFormat(Some(true)),
    ));
    interact(&mut app, |ui| {
        ui.click("Show seconds").expect("the switch");
    });
    interact(&mut app, |ui| {
        ui.click("Month/Day/Year").expect("the date format list");
    });
    interact(&mut app, |ui| {
        ui.click("Year-Month-Day").expect("a date format");
    });
    open(&mut app, Section::Messages);
    interact(&mut app, |ui| {
        ui.click("Collapse long messages").expect("the switch");
    });
    open(&mut app, Section::Accessibility);
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::TextPx(18),
    ));
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::KeepTextPx,
    ));
    assert!(app.layout.prefs.twelve_hour_clock == Some(true) && app.layout.prefs.clock_seconds);
    // The timeline's times follow at once: 9:41:05 PM, say.
    let time = &app.timeline.looks.last().expect("a message").time;
    assert!(
        time.matches(':').count() == 2 && (time.ends_with("AM") || time.ends_with("PM")),
        "{time}"
    );
    open(&mut app, Section::Notifications);
    // Only Windows offers it, as Discord's client does.
    if cfg!(windows) {
        interact(&mut app, |ui| {
            ui.click("Flash the taskbar").expect("the switch");
        });
    } else {
        assert!(!shows(&app, "Flash the taskbar"));
        let _ = app.update(crate::settings::pref_message(
            crate::settings::Pref::FlashTaskbar(false),
        ));
    }
    open(&mut app, Section::Advanced);
    interact(&mut app, |ui| {
        ui.click("Developer Mode").expect("the switch");
    });
    let mut again = start(&folder, true);
    let prefs = &again.layout.prefs;
    assert!(prefs.twelve_hour_clock == Some(true) && prefs.clock_seconds);
    assert!(again.layout.collapse_long && again.layout.developer_mode);
    assert_eq!(prefs.text_px(), 18);
    assert_eq!(prefs.flash_taskbar, Some(false));
    // `layout.json` keeps them under the keys older versions wrote.
    let layout = stored(&folder);
    assert_eq!(layout["twelve_hour_clock"], true);
    assert_eq!(layout["date_format"], 2);
    assert_eq!(layout["flash_taskbar"], false);
    open(&mut again, Section::LanguageTime);
    let _ = again.update(crate::settings::pref_message(
        crate::settings::Pref::TimeFormat(None),
    ));
    assert_eq!(again.layout.prefs.twelve_hour_clock, None);
    assert_eq!(start(&folder, true).layout.prefs.twelve_hour_clock, None);
}

/// The language chosen in Language & Time reads at once in the page itself and
/// is kept under the key older versions wrote.
#[test]
fn the_language_chosen_in_language_and_time_changes_every_text_and_is_kept() {
    let (mut app, folder) = preview();
    open(&mut app, Section::LanguageTime);
    assert!(shows(&app, "App language"));
    interact(&mut app, |ui| {
        ui.click("System language").expect("the language");
    });
    interact(&mut app, |ui| {
        ui.click("Deutsch").expect("German");
    });
    assert_eq!(app.layout.prefs.interface_language.as_deref(), Some("de"));
    assert!(shows(&app, "App-Sprache"), "the card's title in German");
    assert!(!shows(&app, "App language"), "none left in English");
    assert_eq!(stored(&folder)["interface_language"], "de");
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::TimeFormat(Some(true)),
    ));
    assert!(shows(&app, "Tag/Monat/Jahr"));
    interact(&mut app, |ui| {
        ui.click("Tag/Monat/Jahr").expect("the date format list");
    });
    interact(&mut app, |ui| {
        ui.click("Monat/Tag/Jahr").expect("an explicit date order");
    });
    assert!(shows(&app, "Monat/Tag/Jahr"));
    assert_eq!(stored(&folder)["date_format"], 1);
    let mut app = start(&folder, true);
    open(&mut app, Section::LanguageTime);
    interact(&mut app, |ui| {
        ui.click("Deutsch").expect("the saved language");
    });
    interact(&mut app, |ui| {
        ui.click("Systemsprache").expect("follow the system again");
    });
    assert!(shows(&app, "System language"));
    assert!(shows(&app, "Month/Day/Year"));
    assert!(stored(&folder)["interface_language"].is_null());
}

/// Appearance's Show activity cards says what the member list's eye left:
/// one click after the eye hid them shows them again.
#[test]
fn show_activity_cards_follows_the_member_lists_eye() {
    let (mut app, folder) = preview();
    let _ = app.update(Message::Members(crate::members::Event::HideActivity));
    assert!(app.client.state().activity_cards_hidden, "the eye hid them");
    open(&mut app, Section::Appearance);
    click_appearance_profile_switch(&mut app, "Show activity cards");
    assert!(!app.client.state().activity_cards_hidden, "shown again");
    assert_eq!(stored(&folder)["activity_cards_hidden"], false);
}

#[test]
fn a_device_chosen_in_voice_settings_is_the_one_used() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let device = |id: &str, name: &str| voice::Device {
            id: id.into(),
            name: name.into(),
        };
        state.voice.microphones = vec![device("mic-a", "Desk"), device("mic-b", "Headset")];
        state.voice.microphone = Some("mic-a".into());
    });
    open(&mut app, Section::Voice);
    assert!(shows(&app, "Desk"), "the one chosen");
    assert!(!shows(&app, "Headset"), "the rest only in the list");
    interact(&mut app, |ui| {
        ui.click("Desk").expect("the dropdown");
    });
    interact(&mut app, |ui| {
        ui.click("Headset").expect("its option");
    });
    assert_eq!(
        app.client.state().voice.microphone.as_deref(),
        Some("mic-b")
    );
    assert!(
        app.win.settings.get().is_some_and(|s| s.open.is_none()),
        "closed"
    );
}

#[test]
fn the_soundboard_volume_moves_with_its_drag() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| state.discord_linked = true);
    open(&mut app, Section::Sounds);
    assert!(shows(&app, "Soundboard volume"));
    assert!(!shows(&app, "37%"));
    let sounds = |event| crate::app::settings(Event::Sounds(event));
    let _ = app.update(sounds(SoundsEvent::SoundboardVolume(37, false)));
    assert!(shows(&app, "37%"), "the slider follows the drag");
    // Let go, what the drag left is sent, not what the slider was built
    // with, and the slider shows the core's volume again.
    let _ = app.update(sounds(SoundsEvent::SoundboardVolume(80, true)));
    assert!(!shows(&app, "37%"));
}

#[test]
fn a_recorded_push_to_talk_key_is_named_and_kept() {
    use crate::settings::keybinds::recorded;
    use iced::keyboard::key::{Code, Physical};
    let v = recorded(
        &Key::Character("v".into()),
        Physical::Code(Code::KeyV),
        Location::Standard,
    )
    .expect("a key");
    assert_eq!(v.name, "V");
    if cfg!(target_os = "linux") {
        assert_eq!(v.scancode, 47, "evdev's, as winit gives it");
        assert_eq!(v.trigger.as_deref(), Some("v"));
    }
    let ctrl = recorded(
        &Key::Named(key::Named::Control),
        Physical::Code(Code::ControlRight),
        Location::Right,
    )
    .expect("a key");
    assert_eq!(ctrl.name, "Right Ctrl");
    if cfg!(target_os = "linux") {
        assert_eq!(ctrl.trigger.as_deref(), Some("Control_R"));
    }

    let (mut app, folder) = preview();
    open(&mut app, Section::Voice);
    interact(&mut app, |ui| {
        ui.click("Push to talk").expect("the input mode");
    });
    interact(&mut app, |ui| {
        ui.click("Record keybind").expect("the button");
    });
    assert!(app.recording_keybind());
    assert!(shows(&app, "Press a key..."));
    // The keys pressed together are the keybind once they're all up, and
    // show as they're pressed.
    let heard = |key: &yapfast_core::keybinds::Key, pressed| {
        crate::app::settings(Event::Heard(crate::settings::keybinds::Heard::Key {
            key: key.clone(),
            pressed,
            escape: false,
        }))
    };
    let _ = app.update(heard(&ctrl, true));
    let _ = app.update(heard(&v, true));
    assert!(shows(&app, "Right Ctrl + V") || shows(&app, "Ctrl + V"));
    let _ = app.update(heard(&v, false));
    assert!(app.recording_keybind(), "a key is still down");
    let _ = app.update(heard(&ctrl, false));
    assert!(!app.recording_keybind());
    assert!(shows(&app, "Edit keybind"));
    let layout = stored(&folder);
    assert_eq!(layout["input_mode"], "push_to_talk");
    assert_eq!(layout["push_to_talk_key"]["name"], "V");
    assert_eq!(layout["push_to_talk_key"]["with"][0]["name"], "Right Ctrl");
    // Escape, pressed first, stops without changing it.
    interact(&mut app, |ui| {
        ui.click("Edit keybind").expect("the button");
    });
    let escape = yapfast_core::keybinds::Key {
        scancode: 1,
        name: "Escape".into(),
        trigger: None,
    };
    let _ = app.update(crate::app::settings(Event::Heard(
        crate::settings::keybinds::Heard::Key {
            key: escape,
            pressed: true,
            escape: true,
        },
    )));
    assert!(!app.recording_keybind());
    assert_eq!(stored(&folder)["push_to_talk_key"]["name"], "V");
    // Where the key works, as its watcher tells from its own thread,
    // shows without anything else happening; a word from a watcher gone
    // since doesn't.
    let told = app.keybinds.count;
    let status = |reach| {
        crate::keybinds::Told::Status(yapfast_core::keybinds::Status {
            reach,
            given: Default::default(),
        })
    };
    let everywhere = "Hold the key in any app to talk.";
    let _ = app.update(Message::Keybinds(
        told,
        status(yapfast_core::keybinds::Reach::Everywhere),
    ));
    assert!(shows(&app, everywhere));
    let focused = yapfast_core::keybinds::Reach::Focused("Your desktop has no global keys");
    let _ = app.update(Message::Keybinds(told - 1, status(focused.clone())));
    assert!(shows(&app, everywhere));
    // Kept while Settings are closed, for when they open.
    let _ = app.close_settings();
    let _ = app.update(Message::Keybinds(told, status(focused)));
    open(&mut app, Section::Voice);
    assert!(shows(
        &app,
        "Your desktop has no global keys, so push to talk works only while Yapfast's window is in front."
    ));
    let again = start(&folder, true);
    assert_eq!(
        again
            .layout
            .voice
            .push_to_talk_key
            .as_ref()
            .map(yapfast_core::keybinds::Shortcut::name),
        Some("Ctrl + V".to_owned())
    );
}

#[test]
fn keybinds_are_added_chosen_recorded_and_removed() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Keybinds);
    assert!(shows(&app, "Add a Keybind"));
    interact(&mut app, |ui| {
        ui.click("Add a Keybind").expect("the button");
    });
    assert!(shows(&app, "No Keybind Set"));
    assert!(shows(
        &app,
        "This action doesn't do anything! Please choose one from the drop down."
    ));
    let keybind = |event| crate::app::settings(Event::Keybind(event));
    use crate::settings::keybinds::{Event as KeybindEvent, Heard, Target};
    let _ = app.update(keybind(KeybindEvent::Action(0, 4)));
    assert!(shows(&app, "Toggle Deafen"));
    let _ = app.update(crate::app::settings(Event::Record(Target::Row(0), true)));
    assert!(app.recording_keybind());
    let d = yapfast_core::keybinds::Key {
        scancode: 32,
        name: "D".into(),
        trigger: Some("d".into()),
    };
    for pressed in [true, false] {
        let _ = app.update(crate::app::settings(Event::Heard(Heard::Key {
            key: d.clone(),
            pressed,
            escape: false,
        })));
    }
    assert!(!app.recording_keybind());
    let layout = stored(&folder);
    assert_eq!(layout["keybinds"][0]["action"], "toggle_deafen");
    assert_eq!(layout["keybinds"][0]["keys"]["name"], "D");
    assert_eq!(layout["keybinds"][0]["id"], 1);
    // The watcher watches it: a toggle from it deafens.
    assert!(
        app.keybinds
            .watched
            .iter()
            .any(|watched| watched.id == "keybind-1")
    );
    let _ = app.update(keybind(KeybindEvent::Enabled(0, false)));
    assert!(app.keybinds.watched.is_empty());
    assert_eq!(stored(&folder)["keybinds"][0]["enabled"], false);
    assert!(
        app.layout.keybinds[0].keys.is_some(),
        "disabling preserves the keys"
    );
    let _ = app.update(keybind(KeybindEvent::Enabled(0, true)));
    assert_eq!(app.keybinds.watched.len(), 1);
    // As the account card's button: out of a call, the next one starts
    // deafened.
    let deafened =
        |app: &crate::app::App| (app.client.state().voice.deafened, app.layout.deafen_on_join);
    let before = deafened(&app);
    let _ = app.update(Message::Keybinds(
        app.keybinds.count,
        crate::keybinds::Told::Toggled(yapfast_core::keybinds::Action::ToggleDeafen),
    ));
    assert_ne!(deafened(&app), before);
    let _ = app.update(keybind(KeybindEvent::Remove(0)));
    assert!(!shows(&app, "Toggle Deafen"));
    assert_eq!(stored(&folder)["keybinds"], serde_json::json!([]));
    assert!(app.keybinds.watched.is_empty());
}

#[test]
fn closing_settings_lets_go_of_an_edited_theme() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Themes);
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::New,
    ));
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::Dark(false),
    ));
    assert!(!app.theme.dark, "shown while edited");
    let _ = app.update(crate::app::settings(Event::Close));
    assert!(!app.win.settings.is_open());
    assert_eq!(app.theme.id, "bonfire", "the theme from before");
}

#[test]
fn a_new_setting_is_tagged_until_its_page_is_left() {
    use crate::settings::{Event as Settings, Section};
    // A layout from before the tags: everything tagged since is new.
    let folder = tempfile::tempdir_in(super::local()).expect("test folder");
    std::fs::write(folder.path().join("layout.json"), b"{}").expect("layout");
    let mut app = start(&folder, true);
    // Use the same full-page fixture as the other Settings view checks. With
    // Themes restored to the Slint build, the deliberately short
    // preview viewport otherwise clips About's row before this checks its tag.
    open(&mut app, Section::Account);
    assert!(shows(&app, "NEW"), "About's row says so");
    let _ = app.update(crate::app::settings(Settings::Open(Section::About)));
    assert!(shows(&app, "Check for updates") && shows(&app, "NEW"));
    // Leaving About sees them, and the layout keeps it.
    let _ = app.update(crate::app::settings(Settings::Open(Section::Account)));
    assert!(!shows(&app, "NEW"));
    let layout: serde_json::Value = serde_json::from_slice(&{
        crate::layout::flush(folder.path());
        std::fs::read(folder.path().join("layout.json")).expect("the layout")
    })
    .expect("JSON");
    let seen: Vec<&str> = layout["seen_new"]
        .as_array()
        .expect("seen")
        .iter()
        .filter_map(|key| key.as_str())
        .collect();
    assert_eq!(seen, ["check-updates", "update-nightlies"]);
    // A fresh install has met them all.
    let (mut fresh, _folder) = preview();
    let _ = fresh.update(crate::app::settings(Settings::Open(Section::About)));
    assert!(!shows(&fresh, "NEW"));
}

#[test]
fn a_theme_switch_lays_the_timelines_text_out_in_the_new_inks() {
    use yapfast_core::chat::{ChatMessage, Notice, NoticeKind};
    let (mut app, _folder) = preview();
    super::change(&mut app, |state| {
        state.messages = std::sync::Arc::new(vec![std::sync::Arc::new(ChatMessage {
            item: "n0".into(),
            author: "Ann".into(),
            time: "12:01".into(),
            notice: Some(Notice {
                kind: NoticeKind::Pinned(Some("m1".into())),
                text: String::new(),
            }),
            ..Default::default()
        })]);
    });
    let ink = |app: &crate::app::App| {
        app.timeline.looks[0].body.parts[0]
            .runs
            .iter()
            .find(|run| run.text.contains("Ann"))
            .and_then(|run| run.color)
    };
    assert_eq!(ink(&app), Some(crate::theme::rgb(app.theme.text)));
    assert!(app.choose_theme("catppuccin-latte"), "a light theme");
    let _ = app.sync();
    assert_eq!(
        ink(&app),
        Some(crate::theme::rgb(app.theme.text)),
        "the author's name in the light theme's ink"
    );
}

#[test]
fn the_theme_command_switches_the_colours_and_keeps_the_choice() {
    let (mut app, folder) = preview();
    assert_eq!(app.theme.id, "bonfire", "the default with the Discord look");
    let _ = app.update(Message::Control("theme sakura".into()));
    assert_eq!(app.theme.id, "sakura");
    assert!(!app.theme.dark);
    assert_eq!(app.theme().palette().background, app.theme.chat);
    let layout: serde_json::Value = serde_json::from_slice(&{
        crate::layout::flush(folder.path());
        std::fs::read(folder.path().join("layout.json")).expect("the layout")
    })
    .expect("JSON");
    assert_eq!(layout["theme"], "sakura");
    // A theme Yapfast doesn't have changes nothing.
    let _ = app.update(Message::Control("theme gone".into()));
    assert_eq!(app.theme.id, "sakura");
    // The next start shows the one chosen.
    assert_eq!(start(&folder, true).theme.id, "sakura");
}

/// Accessibility shows Discord's sections, the text size at the one older
/// versions chose, and the animations Messages had; the text size follows
/// the slider's marks, and the rows take it.
#[test]
fn accessibility_keeps_the_text_size_and_the_animations() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    std::fs::write(
        folder.path().join("layout.json"),
        br#"{"text_size":2,"animate":"never"}"#,
    )
    .expect("an older layout");
    let mut app = start(&folder, true);
    let _ = app.sync();
    open(&mut app, Section::Accessibility);
    for words in [
        "Reading",
        "Text size in chat",
        "18px",
        "Motion",
        "Enable Reduced Motion",
        "Sync with computer setting",
        "Play animations",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    open(&mut app, Section::Messages);
    assert!(!shows(&app, "Play animations"), "moved");
    open(&mut app, Section::Accessibility);
    interact(&mut app, |ui| {
        ui.click("Never").expect("the animation dropdown");
    });
    interact(&mut app, |ui| {
        ui.click("Always").expect("the animations");
    });
    assert_eq!(app.layout.prefs.animate, crate::layout::Animate::Always);
    interact(&mut app, |ui| {
        ui.click("Always").expect("the animation dropdown");
    });
    interact(&mut app, |ui| {
        ui.click("On hover").expect("hover playback");
    });
    assert_eq!(app.layout.animate(), crate::layout::Animate::Hover);
    assert_eq!(stored(&folder)["animate"], "hover");
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::AnimateKind(crate::layout::AnimationKind::Sticker, false),
    ));
    let prefs = &app.layout.prefs;
    assert!(!crate::layout::AnimationKind::Sticker.enabled(prefs));
    assert!(crate::layout::AnimationKind::Gif.enabled(prefs));
    assert!(crate::layout::AnimationKind::Emoji.enabled(prefs));
    assert!(crate::layout::AnimationKind::Other.enabled(prefs));
    assert_eq!(stored(&folder)["animate_stickers"], false);
    // A size between two marks goes to the nearest, and is kept as the
    // slider's let go.
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::TextPx(21),
    ));
    assert_eq!(app.layout.prefs.text_px(), 20);
    assert!(
        stored(&folder).get("chat_text_size").is_none(),
        "not while dragged"
    );
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::KeepTextPx,
    ));
    assert_eq!(stored(&folder)["chat_text_size"], 20);
    assert_eq!(crate::message::text_size(app.ctx()), 20.0);
}

#[test]
fn accessibility_keeps_scroll_speed() {
    let (mut app, folder) = preview();
    assert_eq!(app.layout.prefs.scroll_speed(), 100);
    open(&mut app, Section::Accessibility);
    for (label, speed) in [("25%", 25), ("250%", 250), ("300%", 300)] {
        interact(&mut app, |ui| {
            let mark = super::last(ui, label);
            ui.point_at(iced::Point::new(mark.x, mark.y - 24.0));
            let _ = ui.simulate(iced_test::simulator::click());
        });
        assert_eq!(app.layout.prefs.scroll_speed(), speed);
        assert_eq!(stored(&folder)["scroll_speed"], speed);
        assert_eq!(start(&folder, true).layout.prefs.scroll_speed(), speed);
    }
}

/// Enable Reduced Motion stills GIFs, emoji and stickers as Discord's
/// client does, until they're chosen again; off, they play as chosen.
/// Synced to the desktop, the desktop's wish decides, and unsyncing keeps
/// what it said.
#[test]
fn reduced_motion_stills_animations_and_can_follow_the_desktop() {
    use crate::layout::Animate;
    let (mut app, folder) = preview();
    app.layout.prefs.animate = Animate::Always;
    open(&mut app, Section::Accessibility);
    assert!(!app.layout.reduced_motion(), "off, as today");
    assert!(!app.layout.sync_reduced_motion, "not synced, as today");
    interact(&mut app, |ui| {
        ui.click("Enable Reduced Motion").expect("the switch");
    });
    assert!(app.layout.reduced_motion());
    assert_eq!(app.layout.animate(), Animate::Never, "stilled");
    assert!(shows(
        &app,
        "This setting has been automatically disabled because of your Reduced Motion setting."
    ));
    assert_eq!(stored(&folder)["reduce_motion"], true);
    // Chosen again, they play with reduced motion on.
    interact(&mut app, |ui| {
        ui.click("Never").expect("the animation dropdown");
    });
    interact(&mut app, |ui| {
        ui.click("Always").expect("the animations");
    });
    assert_eq!(app.layout.animate(), Animate::Always);
    interact(&mut app, |ui| {
        ui.click("Enable Reduced Motion").expect("the switch");
    });
    interact(&mut app, |ui| {
        ui.click("Enable Reduced Motion").expect("the switch");
    });
    assert_eq!(app.layout.animate(), Animate::Never, "stilled again");
    interact(&mut app, |ui| {
        ui.click("Enable Reduced Motion").expect("the switch");
    });
    assert_eq!(app.layout.animate(), Animate::Always, "as chosen");

    // Synced, the desktop's wish counts.
    interact(&mut app, |ui| {
        ui.click("Sync with computer setting").expect("the switch");
    });
    assert!(app.layout.sync_reduced_motion);
    let _ = app.update(Message::Shell(crate::shell::Event::Heard(
        crate::desktop::Heard::SystemMotion(true),
    )));
    assert!(app.layout.reduced_motion());
    assert_eq!(app.layout.animate(), Animate::Never);
    // Unsynced, the choice is what the desktop last said.
    interact(&mut app, |ui| {
        ui.click("Sync with computer setting").expect("the switch");
    });
    assert!(!app.layout.sync_reduced_motion);
    assert!(app.layout.reduced_motion() && app.layout.reduce_motion);
    // Choosing it stops following the desktop.
    interact(&mut app, |ui| {
        ui.click("Sync with computer setting").expect("the switch");
    });
    interact(&mut app, |ui| {
        ui.click("Enable Reduced Motion").expect("the switch");
    });
    assert!(!app.layout.sync_reduced_motion && !app.layout.reduced_motion());
    let layout = stored(&folder);
    assert_eq!(layout["sync_reduced_motion"], false);
    assert_eq!(layout["reduce_motion"], false);
    assert_eq!(layout["animate_stilled"], false);
}

/// Smooth scrolling goes with reduced motion until it's chosen apart from
/// it, which is kept.
#[test]
fn smooth_scrolling_follows_reduced_motion_until_chosen() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Accessibility);
    let flip = |app: &mut App, name: &str| {
        interact(app, |ui| {
            ui.click(name).expect("the switch");
        });
    };
    assert!(app.layout.smooth_scroll());
    flip(&mut app, "Enable Reduced Motion");
    assert!(!app.layout.smooth_scroll(), "off with it");
    flip(&mut app, "Smooth scrolling");
    assert!(app.layout.smooth_scroll() && app.layout.reduced_motion());
    assert_eq!(stored(&folder)["smooth_scroll"], true);
    assert!(start(&folder, true).layout.smooth_scroll(), "kept");
    // Off again is as reduced motion has it, so it follows that once more.
    flip(&mut app, "Smooth scrolling");
    assert!(!app.layout.smooth_scroll());
    flip(&mut app, "Enable Reduced Motion");
    assert!(app.layout.smooth_scroll());
    // Off without reduced motion too.
    flip(&mut app, "Smooth scrolling");
    assert!(!app.layout.smooth_scroll() && !app.layout.reduced_motion());
}

#[test]
fn kinetic_scrolling_is_off_until_chosen_and_kept() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Accessibility);
    assert!(!app.layout.kinetic_scroll);
    interact(&mut app, |ui| {
        ui.click("Kinetic scrolling").expect("the switch");
    });
    assert!(app.layout.kinetic_scroll);
    assert_eq!(stored(&folder)["kinetic_scroll"], true);
    assert!(start(&folder, true).layout.kinetic_scroll, "kept");
}

#[test]
fn theme_performance_reduced_motion_and_readable_text_are_kept_in_the_layout() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Themes);
    // Nothing saved yet: Balanced, the cheaper default.
    assert_eq!(
        app.layout.theme_performance,
        yapfast_core::themes::Performance::Balanced
    );
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::Performance(2),
    ));
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::ReduceMotion(true),
    ));
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::ReadableText(true),
    ));
    assert_eq!(
        app.layout.theme_performance,
        yapfast_core::themes::Performance::Light
    );
    assert!(app.layout.reduce_motion);
    assert!(app.layout.readable_text);
    crate::layout::flush(folder.path());
    let layout: serde_json::Value =
        serde_json::from_slice(&std::fs::read(folder.path().join("layout.json")).unwrap()).unwrap();
    assert_eq!(layout["theme_performance"], "light");
    assert_eq!(
        start(&folder, true).layout.theme_performance,
        yapfast_core::themes::Performance::Light
    );
    assert_eq!(layout["reduce_motion"], true);
    assert_eq!(layout["readable_text"], true);
}

#[test]
fn a_custom_theme_in_the_layout_shows_from_the_start() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    std::fs::write(
        folder.path().join("layout.json"),
        r##"{"theme": "custom:1", "custom_themes": [{"id": "custom:1", "name": "Plum",
            "base": "yap", "colours": {"chat": "#2a1a3a", "accent": "#c04080"}}]}"##,
    )
    .expect("the layout");
    let app = start(&folder, true);
    assert_eq!(app.theme.id, "custom:1");
    assert_eq!(app.theme.chat, crate::style::hex(0x2a1a3a));
    assert_eq!(app.theme.accent, crate::style::hex(0xc04080));
    assert_eq!(app.theme.selection.a, 0.35, "worked out from its accent");
}

#[test]
fn a_layout_key_of_the_wrong_kind_loses_only_itself() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    std::fs::write(
        folder.path().join("layout.json"),
        r#"{"theme": "sakura", "collapse_long": "yes", "members_hidden": true}"#,
    )
    .expect("the layout");
    let app = start(&folder, true);
    assert_eq!(app.theme.id, "sakura");
    assert!(app.layout.members_hidden);
    assert!(!app.layout.collapse_long);
}

#[test]
fn edit_profile_from_settings_closes_them_under_the_editor() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| state.discord_user = Some("42".into()));
    open(&mut app, Section::Account);
    let _ = app.update(crate::app::settings(Event::EditProfile));
    assert!(
        app.client.state().profile_editor.is_some(),
        "the editor opens"
    );
    assert!(app.win.settings.get().is_none(), "Settings close under it");
}

/// Appearance's Font lists no file until one is chosen. A file that is no
/// font is left out, with the reason under the buttons, and isn't kept for
/// the next start. (A real font isn't loaded here: the font database is the
/// process's, and the other tests measure their text in DM Sans.)
#[test]
fn a_file_that_is_no_font_is_left_out_of_appearances_font() {
    use crate::settings::{FontEvent, font_message};
    let (mut app, folder) = preview();
    open(&mut app, Section::Appearance);
    assert!(shows(&app, "Your own font") && shows(&app, "Choose font files"));
    assert!(!shows(&app, "Reset to default"), "nothing to reset yet");
    let words = folder.path().join("notes.ttf");
    std::fs::write(&words, b"only words, no font tables in here").expect("a file");
    let _ = app.update(font_message(FontEvent::Chosen(vec![
        words.to_str().expect("a path").to_owned(),
    ])));
    assert!(
        shows(
            &app,
            "notes.ttf: Not a font file. Yapfast reads TTF, OTF, TTC and WOFF."
        ),
        "the note names the file and says why"
    );
    assert!(!shows(&app, "Reset to default"), "nothing is loaded");
    assert_eq!(stored(&folder)["ui_font_files"], serde_json::json!([]));
    assert!(app.layout.prefs.ui_font_files.is_empty());
    // Going back to DM Sans with nothing loaded is no change either.
    let _ = app.update(font_message(FontEvent::Reset));
    assert!(!shows(
        &app,
        "notes.ttf: Not a font file. Yapfast reads TTF, OTF, TTC and WOFF."
    ));
}

/// A call going on in Lounge, joined as the preview joins, unmuted
/// unless `muted`: after the join, which turns the microphone on.
fn in_a_call(app: &mut App, muted: bool) {
    for command in [
        voice::Command::Join("lounge".into()),
        voice::Command::Mute(muted),
    ] {
        app.client
            .dispatch(yapfast_core::application::Action::Voice(command));
        let _ = app.sync();
    }
    let voice = &app.client.state().voice;
    assert_eq!(
        (voice.active(), voice.muted, voice.deafened),
        (true, muted, false)
    );
}

fn testing(app: &App) -> bool {
    app.win
        .settings
        .get()
        .is_some_and(|settings| settings.voice.testing && settings.voice.gate.is_some())
}

/// The mic test's notches light to the microphone while Voice shows,
/// before the test plays anything back and after it stops, in push to talk
/// and with no Discord account too; another page lets the microphone go.
#[test]
fn the_microphones_level_shows_on_voice_without_the_mic_test() {
    let metering = |app: &App| {
        app.win
            .settings
            .get()
            .is_some_and(|settings| settings.voice.gate.is_some())
    };
    let (mut app, _folder) = preview();
    assert!(!app.client.state().discord_linked, "no gate's slider");
    open(&mut app, Section::Voice);
    assert!(metering(&app) && !testing(&app));
    let mic_test = crate::app::settings(Event::Voice(VoiceEvent::MicTest));
    let _ = app.update(mic_test.clone());
    assert!(testing(&app));
    let _ = app.update(mic_test);
    assert!(metering(&app) && !testing(&app), "still lit after the test");
    open(&mut app, Section::Messages);
    assert!(!metering(&app), "gone with the page");
}

#[test]
fn a_call_still_joining_isnt_deafened_by_the_mic_test_as_discords_isnt() {
    use yapfast_core::voice::Phase;
    let (mut app, _folder) = preview();
    open(&mut app, Section::Voice);
    // Discord's MicTest deafens only a connected call
    // (RTCConnectionStore.isConnected), and ends once it connects
    // undeafened.
    for deafened in [false, true] {
        change(&mut app, |state| {
            state.voice.phase = Phase::Joining;
            state.voice.deafened = deafened;
        });
        assert!(!shows(
            &app,
            "You'll be muted and deafened in your call while you test."
        ));
        let _ = app.update(crate::app::settings(Event::Voice(VoiceEvent::MicTest)));
        assert!(testing(&app), "it plays back while the call joins");
        assert_eq!(app.client.state().voice.deafened, deafened, "untouched");
        change(&mut app, |state| state.voice.phase = Phase::Connected);
        assert_eq!(
            testing(&app),
            deafened,
            "joined undeafened, it ends; deafened, it plays on"
        );
        if deafened {
            let _ = app.update(crate::app::settings(Event::Voice(VoiceEvent::MicTest)));
            assert!(!testing(&app));
        }
        change(&mut app, |state| {
            state.voice.phase = Phase::Disconnected;
            state.voice.deafened = false;
        });
    }
}

#[test]
fn the_mic_test_deafens_a_call_while_it_plays_back_as_discords_does() {
    let (mut app, _folder) = preview();
    in_a_call(&mut app, false);
    open(&mut app, Section::Voice);
    assert!(shows(
        &app,
        "You'll be muted and deafened in your call while you test."
    ));
    interact(&mut app, |ui| {
        ui.click("Let's check").expect("the mic test's button");
    });
    assert!(testing(&app), "the meter plays the microphone back");
    let call = |app: &App| {
        let voice = &app.client.state().voice;
        (voice.muted, voice.deafened)
    };
    assert_eq!(call(&app), (true, true), "deafened, and so muted");
    assert!(shows(&app, "Stop testing"));
    interact(&mut app, |ui| {
        ui.click("Stop testing").expect("the button");
    });
    assert!(!testing(&app));
    assert_eq!(call(&app), (false, false), "as it was");
    // Undeafened while it plays, the test ends, as Discord's does.
    let _ = app.update(crate::app::settings(Event::Voice(VoiceEvent::MicTest)));
    assert!(testing(&app));
    app.client
        .dispatch(yapfast_core::application::Action::Voice(
            voice::Command::Deafen(false),
        ));
    let _ = app.sync();
    assert!(!testing(&app));
    assert!(!app.client.state().voice.deafened);
}

#[test]
fn leaving_voice_or_settings_ends_the_mic_test_and_the_call_hears_again() {
    let (mut app, _folder) = preview();
    in_a_call(&mut app, true);
    open(&mut app, Section::Voice);
    let mic_test = crate::app::settings(Event::Voice(VoiceEvent::MicTest));
    let _ = app.update(mic_test.clone());
    assert!(app.client.state().voice.deafened);
    let _ = app.update(crate::app::settings(Event::Open(Section::Advanced)));
    let voice = &app.client.state().voice;
    assert_eq!(
        (voice.muted, voice.deafened),
        (true, false),
        "muted as before"
    );
    open(&mut app, Section::Voice);
    assert!(!testing(&app), "it doesn't start again");
    let _ = app.update(mic_test);
    assert!(app.client.state().voice.deafened);
    let _ = app.update(crate::app::settings(Event::Close));
    assert!(!app.client.state().voice.deafened, "closing ends it too");
}

#[test]
fn the_mic_test_without_a_call_deafens_nothing() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Voice);
    assert!(!shows(
        &app,
        "You'll be muted and deafened in your call while you test."
    ));
    let call = |app: &App| {
        let voice = &app.client.state().voice;
        (voice.muted, voice.deafened)
    };
    let before = call(&app);
    let _ = app.update(crate::app::settings(Event::Voice(VoiceEvent::MicTest)));
    assert!(testing(&app));
    assert_eq!(call(&app), before);
}

#[test]
fn the_detected_games_menu_lists_each_game_and_choosing_one_never_shows_it() {
    use crate::menus::MenuAct;
    use yapfast_core::yapfast_discord::game_detection::custom_games::set_detected;
    let (mut app, _folder) = preview();
    // Nothing found: one row, which can't be chosen.
    set_detected(Vec::new());
    let _ = crate::settings::open_detected_games_menu(&mut app, iced::Point::ORIGIN);
    let menu = app.win.menu.take().expect("a menu opened");
    assert_eq!(menu.rows.len(), 1);
    assert!(menu.rows[0].disabled, "there is nothing to choose");
    // Two found: a row for each, by the name that shows after Playing.
    set_detected(vec!["Roblox".into(), "Zelda".into()]);
    let _ = crate::settings::open_detected_games_menu(&mut app, iced::Point::ORIGIN);
    let menu = app.win.menu.take().expect("a menu opened");
    let rows: Vec<_> = menu
        .rows
        .iter()
        .map(|row| (row.label.to_string(), row.key.clone()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Roblox".to_owned(), "Roblox".to_owned()),
            ("Zelda".to_owned(), "Zelda".to_owned())
        ]
    );
    assert!(
        menu.rows
            .iter()
            .all(|row| row.act == MenuAct::BlockGame && !row.disabled)
    );
    set_detected(Vec::new());
    // Choosing one lists it as never shown, once.
    crate::settings::block_game(&mut app, "Roblox");
    crate::settings::block_game(&mut app, "roblox");
    assert_eq!(app.layout.prefs.blocked_games.len(), 1);
    assert_eq!(app.layout.prefs.blocked_games[0].name, "Roblox");
    assert!(app.layout.prefs.blocked_games[0].on, "chosen, it is hidden");
    yapfast_core::discord::set_blocked_games(&[]);
}

#[test]
fn themes_page_shows_empty_state_actions_and_gallery_toggle_with_cost() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Themes);
    assert!(shows(&app, "Browse the Marketplace"));
    assert!(shows(&app, "Add from URL"));
    assert!(shows(&app, "Create"));

    let _ = app.update(crate::app::settings(Event::Marketplace(
        crate::settings::theme_marketplace::Event::ToggleGallery(true),
    )));
    assert!(
        app.win
            .settings
            .get()
            .is_some_and(|s| s.marketplace.gallery),
        "gallery view state toggles cleanly"
    );
    let _ = app.update(crate::app::settings(Event::Marketplace(
        crate::settings::theme_marketplace::Event::ToggleCostDetails("review".into()),
    )));
    assert!(
        app.win
            .settings
            .get()
            .is_some_and(|s| s.marketplace.cost_details.contains("review")),
        "cost details disclosure state toggles cleanly"
    );
}

/// A theme's review shows the whole window in the stock look, not only its
/// card: the applied theme's art and overlays can't draw over it. Closing
/// the review shows the theme again.
#[test]
fn a_theme_review_shows_the_whole_window_in_the_stock_look() {
    use crate::settings::theme_marketplace::{Event as Market, Review};
    let (mut app, _folder) = preview();
    assert!(app.choose_theme("nord"));
    open(&mut app, Section::Themes);
    let fetched = yapfast_core::themes::install::Fetched::new(
        "https://github.com/ada/plum".into(),
        String::new(),
        "main".into(),
        "0123456789abcdef0123456789abcdef01234567".into(),
        yapfast_core::themes::check::Files {
            manifest: r##"{ "theme_api": 1, "id": "com.example.plum", "name": "Plum",
                "version": "1.0.0", "variants": { "dark": { "base": "yap" } } }"##
                .into(),
            ..Default::default()
        },
    )
    .expect("a package");
    app.win
        .settings
        .get_mut()
        .expect("Settings")
        .marketplace
        .review = Some(Review::new(fetched, Vec::new()));
    let _ = app.update(Message::Nothing);
    assert_eq!(app.theme.id, crate::themes::stock_theme().id);
    let _ = app.update(crate::app::settings(Event::Marketplace(
        Market::CancelReview,
    )));
    assert_eq!(app.theme.id, "nord");
}

/// Under the desktop's title bar, Appearance turns Discord's bar off and
/// on again, and the content takes its room.
#[test]
fn discords_bar_under_the_desktops_can_be_turned_off() {
    let (mut app, folder) = preview();
    app.shell.own_title_bar = false;
    app.shell.bar_under_frame = true;
    open(&mut app, Section::Window);
    let frame = app.shell.frame;
    assert_eq!(app.window.height, frame.height - crate::window_bar::HEIGHT);
    interact(&mut app, |ui| {
        ui.click("Show Discord's bar under it").expect("the switch");
    });
    assert!(!app.shell.bar_under_frame);
    assert_eq!(
        app.window.height, frame.height,
        "the content takes its room"
    );
    assert_eq!(stored(&folder)["discord_bar"], false);
    interact(&mut app, |ui| {
        ui.click("Show Discord's bar under it").expect("the switch");
    });
    assert!(app.shell.bar_under_frame);
    assert_eq!(app.window.height, frame.height - crate::window_bar::HEIGHT);
}

/// In Yapfast's own title bar, Appearance turns Discord's parts off: a
/// slim bar keeps the window's buttons, and the channel's header takes the
/// Inbox and Help, whose inbox opens under it.
#[test]
fn discords_bar_in_yapfasts_own_can_be_turned_off() {
    let (mut app, folder) = preview();
    app.shell.own_title_bar = true;
    open(&mut app, Section::Window);
    crate::window_bar::fit_window(&mut app);
    let frame = app.shell.frame;
    assert_eq!(app.window.height, frame.height - crate::window_bar::HEIGHT);
    assert!(!shows(&app, "Show Discord's bar under it"));
    interact(&mut app, |ui| {
        ui.click("Show Discord's bar in it").expect("the switch");
    });
    assert_eq!(stored(&folder)["discord_bar"], false);
    assert_eq!(
        app.window.height,
        frame.height - crate::window_bar::SLIM,
        "the slim bar keeps the window's buttons"
    );
    assert!(!crate::window_bar::discord_parts(&app));
    let _ = app.update(crate::app::settings(crate::settings::Event::Close));
    assert_eq!(crate::window_bar::header_tools(&app), Some(false));
    let _ = app.update(Message::Bar(crate::window_bar::Event::Inbox));
    assert!(
        crate::window_bar::inbox_shown(&app),
        "opened from the header"
    );
    assert_eq!(crate::window_bar::header_tools(&app), Some(true));
}

/// Chat Message Display, Space Between Message Groups and Show user
/// avatars are kept as Discord's client keeps them: Default and no compact
/// avatars until chosen, and a display chosen sets the spacing back to its
/// own.
#[test]
fn message_display_is_kept() {
    let (mut app, folder) = preview();
    let prefs = &app.layout.prefs;
    assert!(!prefs.message_display_compact && !prefs.display_compact_avatars);
    assert_eq!(prefs.group_spacing(), None);
    open(&mut app, Section::Accessibility);
    let _ = app.update(crate::app::settings(Event::Drop(
        crate::settings::Drop::ChatDisplay,
    )));
    interact(&mut app, |ui| {
        ui.click("Compact").expect("Chat Message Display");
    });
    assert!(app.layout.prefs.message_display_compact);
    assert_eq!(stored(&folder)["message_display_compact"], true);
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::GroupSpacing(Some(8)),
    ));
    assert_eq!(stored(&folder)["message_group_spacing"], 8);
    // Not one of its marks: nothing changes.
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::GroupSpacing(Some(9)),
    ));
    assert_eq!(app.layout.prefs.group_spacing(), Some(8));
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::CompactAvatars(true),
    ));
    assert_eq!(stored(&folder)["display_compact_avatars"], true);
    let again = start(&folder, true);
    assert!(again.layout.prefs.message_display_compact);
    assert!(again.layout.prefs.display_compact_avatars);
    assert_eq!(again.layout.prefs.group_spacing(), Some(8));
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::CompactDisplay(false),
    ));
    assert!(!app.layout.prefs.message_display_compact);
    assert_eq!(app.layout.prefs.group_spacing(), None);
    assert!(stored(&folder)["message_group_spacing"].is_null());
}

/// Show user avatars is Compact's: in Default it shows on and can't change.
#[test]
fn show_user_avatars_waits_for_compact() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Messages);
    assert!(shows(
        &app,
        "To hide avatars, go to Accessibility and select Compact under Chat Message Display."
    ));
    interact(&mut app, |ui| {
        let _ = ui.click("Show user avatars");
    });
    assert!(
        !app.layout.prefs.display_compact_avatars,
        "locked in Default"
    );
}

#[test]
fn my_account_opens_the_username_dialog_and_closes_it_after_save() {
    let (mut app, _folder) = preview();
    super::change(&mut app, |state| {
        state.preview = false;
        state.account = Some("1".into());
        state.discord_user = Some("1".into());
        state.discord_linked = true;
        state.account_username = Some("alice".into());
    });
    open(&mut app, Section::Account);
    assert!(shows(&app, "Username"));
    assert!(shows(&app, "alice"));

    let _ = app.update(crate::app::settings(Event::Account(
        crate::settings::AccountEvent::EditUsername,
    )));
    assert!(shows(&app, "Change your username"));
    let _ = app.update(crate::app::settings(Event::Account(
        crate::settings::AccountEvent::UsernameInput("alice_2".into()),
    )));
    let _ = app.update(crate::app::settings(Event::Account(
        crate::settings::AccountEvent::PasswordInput("secret".into()),
    )));
    let _ = app.update(crate::app::settings(Event::Account(
        crate::settings::AccountEvent::SaveUsername,
    )));
    // Simulate backend finishing cleanly.
    super::change(&mut app, |state| {
        state.username_saving = false;
        state.username_error = None;
        state.account_username = Some("alice_2".into());
    });
    let _ = app.sync();
    assert!(!shows(&app, "Change your username"));
    assert!(shows(&app, "alice_2"));

    // Escape closes the dialog first, then Settings.
    let _ = app.update(crate::app::settings(Event::Account(
        crate::settings::AccountEvent::EditUsername,
    )));
    assert!(shows(&app, "Change your username"));
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert!(!shows(&app, "Change your username"));
    assert!(app.win.settings.is_open(), "Settings stays open");
}

/// Connected Apps lists the linked accounts with their switches, the
/// services to link and the authorized apps, which open to show what they
/// may do; a switch moves as it's clicked.
#[test]
fn connected_apps_lists_accounts_and_apps() {
    use yapfast_core::chat::{AuthorizedApp, LinkedAccount};

    let (mut app, _folder) = preview();
    open(&mut app, Section::ConnectedApps);
    assert!(
        app.client.state().connected_apps.opened,
        "opening loads them"
    );
    change(&mut app, |state| {
        let page = &mut state.connected_apps;
        page.loading = false;
        page.accounts = vec![LinkedAccount {
            id: "sp1".into(),
            kind: "spotify".into(),
            name: "Matttt".into(),
            verified: true,
            has_activity: true,
            ..Default::default()
        }];
        page.apps = vec![AuthorizedApp {
            id: "tok1".into(),
            name: "Bloxlink".into(),
            description: "Roblox verification.".into(),
            permissions: vec!["Access your username, avatar, and banner".into()],
            ..Default::default()
        }];
    });
    for words in [
        "Connections",
        "Add a new connection",
        "Matttt",
        "Display on profile",
        "Display Spotify as your status",
        "Authorized apps",
        "Bloxlink",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "Deauthorize"), "closed until opened");

    interact(&mut app, |ui| {
        ui.click("Display on profile").expect("the profile switch");
    });
    let page = &app.client.state().connected_apps;
    assert!(page.accounts[0].on_profile);
    assert!(page.busy.contains("spotify/sp1"));

    let _ = app.update(crate::app::settings(Event::Apps(
        crate::settings::AppsEvent::Expand("tok1".into()),
    )));
    assert!(shows(&app, "Deauthorize"));
    assert!(shows(&app, "Access your username, avatar, and banner"));
    // Deauthorize asks to be sure first, as Discord's client does.
    let _ = app.update(crate::app::settings(Event::Apps(
        crate::settings::AppsEvent::Confirm(Some("tok1".into())),
    )));
    assert!(shows(&app, "Deauthorize Application"));
    assert!(!app.client.state().connected_apps.busy.contains("tok1"));
    let _ = app.update(crate::app::settings(Event::Apps(
        crate::settings::AppsEvent::Confirm(None),
    )));
    assert!(!shows(&app, "Deauthorize Application"));
    let _ = app.update(crate::app::settings(Event::Apps(
        crate::settings::AppsEvent::Search("nothing".into()),
    )));
    assert!(shows(&app, "No apps match your search."));
}

/// The search finds settings, not only pages: a result opens its page at
/// its row, which shows found, and opens the folded card it's in.
#[test]
fn a_search_finds_a_setting_and_opens_its_page_at_it() {
    use crate::settings::{Card, Key};
    let (mut app, _folder) = preview();
    change(&mut app, |state| state.discord_linked = true);
    open(&mut app, Section::Account);
    let _ = app.update(crate::app::settings(Event::Search(
        "microphone boost".into(),
    )));
    assert!(shows(&app, "Search results"));
    assert!(shows(&app, "Microphone boost"));
    assert!(
        !shows(&app, "Noise suppression"),
        "only what matches is listed"
    );
    interact(&mut app, |ui| {
        ui.click("Microphone boost").expect("the result");
    });
    let settings = app.win.settings.get().expect("still open");
    assert_eq!(settings.section(), Section::Voice);
    assert_eq!(
        settings.found,
        Some(crate::settings::Found::Setting(Key::MicrophoneBoost))
    );
    assert!(settings.query.is_empty(), "the search is over");
    assert!(
        settings.folds.contains(&Card::VoiceAdvanced),
        "its folded card opened"
    );
    assert!(shows(&app, "Voice & Video") && shows(&app, "Raw microphone"));
    // Another page lets go of what was found.
    open(&mut app, Section::Messages);
    assert_eq!(app.win.settings.get().and_then(|s| s.found), None);
}

/// A search that matches nothing says so, and doesn't list settings this
/// account has no row for.
#[test]
fn a_search_leaves_out_what_this_account_has_no_row_for() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Account);
    let _ = app.update(crate::app::settings(Event::Search("soundboard".into())));
    assert!(
        !shows(&app, "Soundboard volume"),
        "Discord isn't linked, so Sounds has no soundboard"
    );
    assert!(shows(&app, "No settings match \"soundboard\"."));
}

/// A card offers Reset once one of its settings isn't at its default, and
/// Reset puts them back and keeps that.
#[test]
fn a_cards_reset_puts_its_settings_back() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Messages);
    assert!(!shows(&app, "Reset"), "nothing changed yet");
    interact(&mut app, |ui| {
        ui.click("Collapse long messages").expect("the switch");
    });
    interact(&mut app, |ui| {
        ui.click("Show link previews").expect("the switch");
    });
    assert!(app.layout.collapse_long);
    assert_eq!(app.layout.prefs.link_previews, Some(false));
    interact(&mut app, |ui| {
        ui.click("Reset").expect("the Display card's Reset");
    });
    assert!(!app.layout.collapse_long);
    assert_eq!(app.layout.prefs.link_previews, Some(true));
    assert_eq!(stored(&folder)["collapse_long"], false);
    assert!(!shows(&app, "Reset"), "all at their defaults again");
}

#[test]
fn hiding_the_cursor_when_sharing_is_saved_and_resets_to_visible() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Voice);
    assert!(!app.layout.voice.hide_share_cursor);
    interact(&mut app, |ui| {
        ui.click("Hide cursor when sharing").expect("the switch");
    });
    let saved: crate::layout::Voice = serde_json::from_value(stored(&folder)).unwrap();
    assert!(saved.hide_share_cursor);
    interact(&mut app, |ui| {
        ui.click("Reset")
            .expect("the Video and streams card's Reset");
    });
    assert!(!app.layout.voice.hide_share_cursor);
    assert_eq!(stored(&folder)["hide_share_cursor"], false);
}

/// Watched streams decode on the GPU until turned off, on Linux and Windows x86-64.
#[test]
fn decoding_streams_with_the_gpu_is_on_until_turned_off() {
    let (mut app, folder) = preview();
    open(&mut app, Section::Voice);
    let label = "Decode streams with the GPU";
    if !cfg!(any(
        target_os = "linux",
        all(windows, target_arch = "x86_64")
    )) {
        assert!(!shows(&app, label));
        return;
    }
    assert_eq!(app.layout.voice.gpu_decoding, None);
    interact(&mut app, |ui| {
        ui.click(label).expect("the switch");
    });
    assert_eq!(app.layout.voice.gpu_decoding, Some(false));
    assert_eq!(stored(&folder)["gpu_decoding"], false);
    interact(&mut app, |ui| {
        ui.click("Reset")
            .expect("the Video and streams card's Reset");
    });
    assert_eq!(app.layout.voice.gpu_decoding, Some(true));
}

#[test]
fn noise_choices_follow_the_build_without_rewriting_the_saved_preference() {
    use yapfast_core::noise::Suppressor;

    let (mut app, folder) = preview();
    change(&mut app, |state| state.discord_linked = true);
    app.layout.voice.noise_suppression = Suppressor::DeepFilterNet;
    open(&mut app, Section::Voice);
    let full = Suppressor::choices().contains(&Suppressor::DeepFilterNet);
    assert!(shows(&app, if full { "DeepFilterNet" } else { "RNNoise" }));
    assert_eq!(
        app.layout.voice.noise_suppression,
        Suppressor::DeepFilterNet
    );
    let _ = app.update(crate::app::settings(Event::Drop(
        crate::settings::Drop::NoiseSuppression,
    )));
    assert_eq!(shows(&app, "DeepFilterNet"), full);
    assert!(shows(&app, "RNNoise"));
    interact(&mut app, |ui| {
        ui.click("Off").expect("the last suppressor setting");
    });
    assert_eq!(app.layout.voice.noise_suppression, Suppressor::Off);
    assert_eq!(stored(&folder)["noise_suppression"], "off");
}

/// Voice's Advanced card is folded until its title is clicked, and what
/// rests while the microphone goes out raw stays in place, saying why.
#[test]
fn voices_advanced_folds_and_a_raw_microphone_rests_the_processing() {
    use crate::settings::Card;
    let (mut app, _folder) = preview();
    change(&mut app, |state| state.discord_linked = true);
    open(&mut app, Section::Voice);
    assert!(!shows(&app, "Raw microphone"), "folded until opened");
    assert!(shows(&app, "Noise suppression") && shows(&app, "Input sensitivity"));
    let _ = app.update(crate::app::settings(Event::Fold(Card::VoiceAdvanced)));
    interact(&mut app, |ui| {
        ui.click("Raw microphone").expect("the switch");
    });
    assert!(app.layout.voice.voice_modules.raw);
    // The rows stay, greyed, with the reason in place of their hints.
    assert!(shows(&app, "Noise suppression") && shows(&app, "Input sensitivity"));
    assert!(shows(
        &app,
        "Off while your microphone goes out raw or in stereo. See Advanced, below."
    ));
    let before = app.layout.voice.reduce_room_echo;
    interact(&mut app, |ui| {
        let _ = ui.click("Take out your room's echo");
    });
    assert_eq!(
        app.layout.voice.reduce_room_echo, before,
        "a resting switch doesn't flip"
    );
    let _ = app.update(crate::app::settings(Event::Fold(Card::VoiceAdvanced)));
    assert!(!shows(&app, "Raw microphone"), "folded again");
}

/// A setting's info button shows its longer explanation, one at a time.
#[test]
fn a_settings_info_button_shows_its_longer_explanation() {
    use crate::settings::Key;
    let (mut app, _folder) = preview();
    open(&mut app, Section::Messages);
    let long =
        "Takes out tags like utm_source and fbclid, and share ids from YouTube, Spotify and X.";
    assert!(!shows(&app, long));
    let _ = app.update(crate::app::settings(Event::More(Key::StripTracking)));
    assert!(shows(&app, long));
    let _ = app.update(crate::app::settings(Event::More(Key::PeekChannels)));
    assert!(!shows(&app, long), "another's takes its place");
    assert!(shows(&app, "Peeking doesn't mark it read."));
}

/// Window has the see-through window, and starting and closing, which
/// Appearance and Advanced had.
#[test]
fn the_window_page_has_what_left_appearance_and_advanced() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Window);
    for words in ["Transparency", "Starting and closing", "Close to tray"] {
        assert!(shows(&app, words), "{words}");
    }
    open(&mut app, Section::Appearance);
    assert!(!shows(&app, "Close to tray") && !shows(&app, "Transparency"));
    open(&mut app, Section::Advanced);
    assert!(!shows(&app, "Close to tray"));
    assert!(shows(&app, "Render with the GPU") && shows(&app, "Developer Mode"));
}

/// The search finds Keybinds' default shortcuts by name or by keys, shows
/// the keys in the result, and opens Keybinds at the shortcut.
#[test]
fn a_search_finds_a_default_shortcut_and_opens_keybinds_at_it() {
    use crate::settings::Found;
    let (mut app, _folder) = preview();
    open(&mut app, Section::Account);
    let _ = app.update(crate::app::settings(Event::Search("ctrl k".into())));
    assert!(shows(&app, "Toggle Quick Switcher"), "found by its keys");
    let _ = app.update(crate::app::settings(Event::Search("quick switcher".into())));
    assert!(shows(&app, "Toggle Quick Switcher") && shows(&app, "Navigation"));
    assert!(!shows(&app, "Edit your message"), "only what matches");
    interact(&mut app, |ui| {
        ui.click("Toggle Quick Switcher").expect("the result");
    });
    let settings = app.win.settings.get().expect("still open");
    assert_eq!(settings.section(), Section::Keybinds);
    // Navigation is the second group, and the shortcut its fifth.
    assert_eq!(settings.found, Some(Found::Shortcut(Some(1), 4)));
    assert!(shows(&app, "Custom keybinds") && shows(&app, "Edit your message"));
}

#[test]
fn settings_search_lists_channel_navigation_and_both_search_chords() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Account);
    let search = |app: &mut App, query: &str| {
        let _ = app.update(crate::app::settings(Event::Search(query.into())));
    };
    let switch_channel = "Switch to the previous or next text channel or DM in the sidebar";
    for query in ["alt up", "alt down"] {
        search(&mut app, query);
        assert!(shows(&app, switch_channel), "{query}");
    }
    search(&mut app, "ctrl shift f");
    assert!(shows(
        &app,
        "Focus search without changing its channel filter"
    ));
    assert!(!shows(&app, "Focus conversation search"));
}

/// The search finds what a page has that isn't a setting, and opens the
/// page: on its tab for Themes, and only what this account has.
#[test]
fn a_search_finds_places_on_pages_and_opens_them() {
    let (mut app, _folder) = preview();
    open(&mut app, Section::Voice);
    let _ = app.update(crate::app::settings(Event::Search("log out".into())));
    assert!(shows(&app, "Leave this account on this device."));
    interact(&mut app, |ui| {
        ui.click("Sign out").expect("the result");
    });
    let settings = app.win.settings.get().expect("still open");
    assert_eq!(settings.section(), Section::Account);
    assert!(settings.query.is_empty(), "the search is over");
    assert!(shows(&app, "Back to sign in"));

    let _ = app.update(crate::app::settings(Event::Search("marketplace".into())));
    interact(&mut app, |ui| {
        ui.click("Theme marketplace").expect("the result");
    });
    let settings = app.win.settings.get().expect("still open");
    assert_eq!(settings.section(), Section::Themes);
    assert_eq!(
        settings.marketplace.tab,
        crate::settings::theme_marketplace::Tab::Marketplace
    );

    // The username is Discord's: not in the preview.
    let _ = app.update(crate::app::settings(Event::Search("username".into())));
    assert!(!shows(&app, "Change your Discord username."));
}

/// Themes' own settings are in the table: found, opened on Installed
/// whatever tab was showing, and put back by their card's Reset.
#[test]
fn themes_settings_are_found_and_reset_like_the_others() {
    use crate::settings::{Found, Key, theme_marketplace::Tab};
    let (mut app, folder) = preview();
    open(&mut app, Section::Themes);
    let _ = app.update(crate::settings::appearance_event(
        crate::settings::ThemeEvent::Tab(Tab::Create),
    ));
    assert!(!shows(&app, "Transitions between channels"));
    let _ = app.update(crate::app::settings(Event::Search("dissolve".into())));
    interact(&mut app, |ui| {
        ui.click("Transitions between channels")
            .expect("the result");
    });
    let settings = app.win.settings.get().expect("still open");
    assert_eq!(settings.marketplace.tab, Tab::Installed);
    assert_eq!(settings.found, Some(Found::Setting(Key::ThemeTransitions)));
    assert!(!shows(&app, "Reset"));
    interact(&mut app, |ui| {
        ui.click("Transitions between channels")
            .expect("the switch");
    });
    assert!(app.layout.theme_transitions);
    interact(&mut app, |ui| {
        ui.click("Reset").expect("the card's Reset");
    });
    assert!(!app.layout.theme_transitions);
    assert_eq!(stored(&folder)["theme_transitions"], false);
}
