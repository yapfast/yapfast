//! Streamer mode: when it comes on, what it covers, and how.

use super::*;
use crate::privacy::{Change, Event, Level, Surface};
use crate::settings::{Event as SettingsEvent, Section};
use yapfast_core::application::Navigation;

fn privacy(app: &mut App, event: Event) {
    let _ = app.update(Message::Privacy(event));
}

fn set(app: &mut App, change: Change) {
    privacy(app, Event::Set(change));
}

fn on(app: &App) -> bool {
    crate::privacy::shown(app).on
}

fn share(app: &mut App, sharing: bool) {
    change(app, |state| {
        state.voice.sharing = sharing.then(|| yapfast_core::voice::Sharing {
            phase: yapfast_core::voice::SharePhase::Live,
            frames: Arc::new(yapfast_core::frames::Frames::create(16, 16).expect("frames")),
            viewers: vec![],
        });
    });
}

/// The DM list in view, the window as big as the tests draw it.
fn dms(app: &mut App) {
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    let _ = app.sync();
}

/// How many pixels of the window, drawn now, are `colour` exactly.
fn count(app: &App, colour: [u8; 3]) -> usize {
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let (_, _, pixels) = drawn(&mut ui);
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[..3] == colour)
        .count()
}

const MAGENTA: [u8; 3] = [255, 0, 255];

#[test]
fn sharing_turns_it_on_and_a_hand_turns_it_off_until_the_share_ends() {
    let (mut app, _folder) = preview();
    assert!(!on(&app), "off out of the box");
    share(&mut app, true);
    assert!(on(&app), "on while sharing, by default");
    privacy(&mut app, Event::Toggle);
    assert!(!on(&app), "the hand's off holds while the share goes on");
    assert!(!app.layout.streamer_mode.on);
    share(&mut app, false);
    share(&mut app, true);
    assert!(on(&app), "a new share turns it on again");
    share(&mut app, false);
    assert!(!on(&app));
    // By hand it stays, share or not.
    privacy(&mut app, Event::Toggle);
    assert!(on(&app) && app.layout.streamer_mode.on);
    share(&mut app, true);
    share(&mut app, false);
    assert!(on(&app));
    // Not while sharing, when that's off.
    privacy(&mut app, Event::Toggle);
    set(&mut app, Change::WhileSharing(false));
    share(&mut app, true);
    assert!(!on(&app));
}

/// Settings > Streamer Mode: the four levels as cards, choosing one by a
/// click, the surfaces' switches, and what's chosen kept in layout.json.
#[test]
fn its_settings_page_chooses_the_level_and_keeps_it() {
    let (mut app, folder) = preview();
    super::settings::open(&mut app, Section::StreamerMode);
    for words in [
        "Streamer mode is off",
        "While you share your screen",
        "1 Soft",
        "2 Strong",
        "3 Hidden",
        "4 Redacted",
        "DM list",
        "Messages in DMs",
        "Member list",
        "Servers on the rail",
        "Invite links",
        "Connected accounts",
        "What plugins mark private",
    ] {
        assert!(present(&app, words), "{words} on the page");
    }
    interact(&mut app, |ui| {
        ui.click("4 Redacted").expect("the card");
    });
    assert_eq!(app.layout.streamer_mode.level(), Level::Redacted);
    interact(&mut app, |ui| {
        ui.click("Turn on").expect("the button");
    });
    assert!(on(&app));
    assert!(present(&app, "Streamer mode is on"));
    set(&mut app, Change::Each(true));
    set(
        &mut app,
        Change::SurfaceLevel(Surface::Members, Some(Level::Soft)),
    );
    set(&mut app, Change::Cover(Surface::Servers, true));
    let kept = &super::settings::stored(&folder)["streamer_mode"];
    assert_eq!(kept["level"], 4);
    assert_eq!(kept["on"], true);
    assert_eq!(kept["levels"]["members"], 1);
    assert_eq!(kept["covers"]["servers"], true);
    let shown = crate::privacy::shown(&app);
    assert_eq!(
        shown.look(Surface::Members).map(|look| look.level),
        Some(Level::Soft)
    );
    assert_eq!(
        shown.look(Surface::Dms).map(|look| look.level),
        Some(Level::Redacted)
    );
    assert!(shown.covers(Surface::Servers));
    let _ = app.update(crate::app::settings(SettingsEvent::Close));
}

/// Redacted draws solid bars in the bars' ink over the DM list and the
/// member list, and nothing in it while off; a peek at Redacted needs its
/// own switch.
#[test]
fn redacted_draws_bars_in_their_ink_and_peeks_only_when_allowed() {
    let (mut app, _folder) = preview();
    dms(&mut app);
    set(&mut app, Change::Level(Level::Redacted));
    set(&mut app, Change::BarColour("#ff00ff".into()));
    assert_eq!(count(&app, MAGENTA), 0, "nothing covered while off");
    privacy(&mut app, Event::Toggle);
    let covered = count(&app, MAGENTA);
    assert!(covered > 2_000, "bars drawn: {covered} pixels");
    // The names are still there to find and click: only the drawing
    // changed.
    let name = app
        .sidebar
        .rows
        .iter()
        .find_map(|row| match row {
            crate::sidebar::SideRow::Room(room) if room.direct => Some(room.name.clone()),
            _ => None,
        })
        .expect("a DM");
    assert!(present(&app, &name));
    let peek = |app: &App| {
        let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
        // The DM row's name, in the sidebar, not the friends list's.
        let mut at = None;
        let _ = ui.find(|candidate: Candidate<'_>| {
            if let Candidate::Text {
                content,
                visible_bounds: Some(bounds),
                ..
            } = candidate
                && content == name
                && at.is_none()
            {
                at = Some(bounds.center());
            }
            None::<()>
        });
        let at = at.expect("the DM's row");
        ui.point_at(at);
        ui.simulate([iced::Event::Mouse(mouse::Event::CursorMoved {
            position: at,
        })]);
        let (_, _, pixels) = drawn(&mut ui);
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[..3] == MAGENTA)
            .count()
    };
    assert_eq!(peek(&app), covered, "no peek at Redacted by default");
    set(&mut app, Change::PeekRedacted(true));
    let peeked = peek(&app);
    assert!(
        peeked < covered,
        "the row pointed at shows: {peeked} of {covered}"
    );
    // Off again, nothing of it stays.
    privacy(&mut app, Event::Toggle);
    assert_eq!(count(&app, MAGENTA), 0);
}

/// Soft and Strong blur what the CPU draws: the DM list's pixels change,
/// Strong more than Soft, and no bars are drawn.
#[test]
fn soft_and_strong_blur_the_dm_list() {
    crate::video::install();
    let (mut app, _folder) = preview();
    dms(&mut app);
    let sidebar = |app: &App| {
        let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
        let (width, height, pixels) = drawn(&mut ui);
        // The DM list's column, under the search, at twice the size.
        let mut list = Vec::new();
        for y in 200..(height as usize - 200) {
            let row = y * width as usize * 4;
            list.extend_from_slice(&pixels[row + 150 * 4..row + 600 * 4]);
        }
        list
    };
    let plain = sidebar(&app);
    let differ = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>()
    };
    set(&mut app, Change::Level(Level::Soft));
    privacy(&mut app, Event::Toggle);
    let soft = sidebar(&app);
    set(&mut app, Change::Level(Level::Strong));
    let strong = sidebar(&app);
    let (soft, strong) = (differ(&plain, &soft), differ(&plain, &strong));
    assert!(soft > 0, "Soft blurs");
    assert!(strong > soft, "Strong blurs more: {strong} against {soft}");
}

/// A plugin holding streamer mode on turns it on as a share does, and one
/// keeping it off keeps it off while sharing, but not against the hand;
/// the core hears it as `privacy.state` says it.
#[cfg(feature = "plugins")]
#[test]
fn plugins_hold_it_on_or_keep_it_off() {
    use yapfast_core::plugins::prefs::{Pref, PrivacyAsk};
    use yapfast_core::plugins::slots::{Output, Slots};
    use yapfast_core::plugins::ui::PluginName;
    let (mut app, _folder) = preview();
    app.client.app.state.plugin_slots = Some(Box::new(Slots::new(vec![
        PluginName {
            id: "com.example.obs".into(),
            name: "OBS Watch".into(),
        },
        PluginName {
            id: "com.example.off".into(),
            name: "Keep Off".into(),
        },
    ])));
    let ask = |app: &mut App, plugin: &str, ask: Option<PrivacyAsk>| {
        let slots = app.client.app.state.plugin_slots.as_mut().expect("slots");
        slots.apply(Output::Pref {
            plugin: plugin.into(),
            pref: Pref::Privacy(ask),
        });
        let _ = app.sync();
    };
    ask(
        &mut app,
        "com.example.obs",
        Some(PrivacyAsk {
            on: true,
            reason: Some("OBS is recording".into()),
        }),
    );
    assert!(on(&app));
    let state = crate::privacy::state(&app);
    assert_eq!(state["why"], serde_json::json!(["plugin"]));
    assert_eq!(state["surfaces"]["dms"], 2);
    assert!(
        state["surfaces"].get("servers").is_none(),
        "the rail isn't covered"
    );
    super::settings::open(&mut app, Section::StreamerMode);
    assert!(present(&app, "On: OBS Watch asked: OBS is recording."));
    let _ = app.update(crate::app::settings(SettingsEvent::Close));
    share(&mut app, true);
    ask(
        &mut app,
        "com.example.off",
        Some(PrivacyAsk {
            on: false,
            reason: None,
        }),
    );
    assert!(!on(&app), "kept off, share and all");
    privacy(&mut app, Event::Toggle);
    assert!(on(&app), "the hand wins");
    // Off by hand again: held off, the plugin's keeping off taken back or
    // not, until nothing turns it on by itself.
    privacy(&mut app, Event::Toggle);
    assert!(!on(&app));
    ask(&mut app, "com.example.off", None);
    assert!(!on(&app), "a hand's off holds");
    ask(&mut app, "com.example.obs", None);
    share(&mut app, false);
    assert!(!on(&app));
    share(&mut app, true);
    assert!(on(&app), "a new share turns it on again");
    share(&mut app, false);
    assert!(!on(&app));
    assert_eq!(crate::privacy::state(&app)["on"], false);
}

/// Streamer mode covers what a notification says, and keeps it back or
/// its sounds while those are on.
#[test]
fn notifications_say_only_that_something_came() {
    let (mut app, _folder) = preview();
    assert_eq!(crate::privacy::notifications(&app), (false, false));
    privacy(&mut app, Event::Toggle);
    assert_eq!(crate::privacy::notifications(&app), (false, true));
    assert!(!crate::privacy::sounds_silenced(&app));
    set(&mut app, Change::SilenceSounds(true));
    set(&mut app, Change::SilenceNotifications(true));
    assert_eq!(crate::privacy::notifications(&app), (true, true));
    assert!(crate::privacy::sounds_silenced(&app));
    set(&mut app, Change::Cover(Surface::Notifications, false));
    assert_eq!(crate::privacy::notifications(&app), (true, false));
}

/// The Toggle Streamer Mode keybind is offered, after Discord's others,
/// and its press turns streamer mode on and off.
#[test]
fn a_keybind_toggles_it() {
    use crate::keybinds::{Told, keybinds_told};
    use yapfast_core::keybinds::Action as Bind;
    assert!(Bind::OFFERED.contains(&Bind::ToggleStreamerMode));
    assert_eq!(Bind::ToggleStreamerMode.label(), "Toggle Streamer Mode");
    let parsed: Bind = serde_json::from_str("\"toggle_streamer_mode\"").expect("its name");
    assert_eq!(parsed, Bind::ToggleStreamerMode);
    let (mut app, _folder) = preview();
    let count = app.keybinds.count;
    let _ = keybinds_told(&mut app, count, Told::Toggled(Bind::ToggleStreamerMode));
    let _ = app.sync();
    assert!(on(&app));
    let _ = keybinds_told(&mut app, count, Told::Toggled(Bind::ToggleStreamerMode));
    let _ = app.sync();
    assert!(!on(&app));
}

/// The voice panel's button and the strip over the conversation turn it
/// off; the strip goes with its switch.
#[test]
fn the_strip_says_its_on_and_turns_it_off() {
    let (mut app, _folder) = preview();
    privacy(&mut app, Event::Toggle);
    assert!(shows(
        &app,
        "Streamer mode is on: what it covers is hidden."
    ));
    interact(&mut app, |ui| {
        ui.click("Turn off").expect("the strip's button");
    });
    assert!(!on(&app));
    assert!(!present(
        &app,
        "Streamer mode is on: what it covers is hidden."
    ));
    privacy(&mut app, Event::Toggle);
    set(&mut app, Change::Banner(false));
    assert!(on(&app));
    assert!(!present(
        &app,
        "Streamer mode is on: what it covers is hidden."
    ));
}
