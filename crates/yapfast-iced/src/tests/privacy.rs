//! Streamer mode: when it comes on, what it covers, and how.

use super::*;
use crate::privacy::{Change, Detail, Event, Level};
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
            gpu_encoding_fallback: false,
            resolution: Default::default(),
            source_size: None,
            source_title: None,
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

/// What hides people in the lists, off out of the box: their names, faces
/// and statuses.
fn hide_people(app: &mut App) {
    for detail in [Detail::DisplayNames, Detail::Avatars, Detail::Statuses] {
        set(app, Change::Cover(detail, true));
    }
}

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

#[test]
fn capture_names_keep_the_separator_while_typing() {
    let (mut app, folder) = preview();
    super::settings::open(&mut app, Section::StreamerMode);
    set(&mut app, Change::WhileCapturing(true));
    for typed in ["obs", "obs,", "obs, ", "obs, rec"] {
        set(&mut app, Change::CaptureApps(typed.into()));
        assert!(shows(&app, typed), "field lost {typed:?}");
    }
    assert_eq!(app.layout.streamer_mode.capture_apps, ["obs", "rec"]);
    set(&mut app, Change::CaptureApps("obs,  rec, ".into()));
    assert_eq!(
        super::settings::stored(&folder)["streamer_mode"]["capture_apps"],
        serde_json::json!(["obs", "rec"])
    );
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
        "WHAT TO HIDE",
        "Usernames (@handle)",
        "Display names",
        "Avatars",
        "Messages",
        "Profile details",
        "Custom status",
        "Email, phone and account",
        "Invite links",
        "Server names and icons",
        "DM list previews",
        "Notifications and toasts",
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
        Change::SurfaceLevel(Detail::Messages, Some(Level::Soft)),
    );
    set(&mut app, Change::Cover(Detail::Servers, true));
    set(&mut app, Change::Cover(Detail::Messages, true));
    let kept = &super::settings::stored(&folder)["streamer_mode"];
    assert_eq!(kept["level"], 4);
    assert_eq!(kept["on"], true);
    assert_eq!(kept["levels"]["messages"], 1);
    assert_eq!(kept["covers"]["servers"], true);
    let shown = crate::privacy::shown(&app);
    assert_eq!(
        shown.look(Detail::Messages).map(|look| look.level),
        Some(Level::Soft)
    );
    assert_eq!(
        shown.look(Detail::Usernames).map(|look| look.level),
        Some(Level::Redacted)
    );
    assert!(shown.covers(Detail::Servers));
    let _ = app.update(crate::app::settings(SettingsEvent::Close));
}

/// Redacted draws solid bars in the bars' ink over the DM list and the
/// member list, and nothing in it while off; a peek at Redacted needs its
/// own switch.
#[test]
fn redacted_draws_bars_in_their_ink_and_peeks_only_when_allowed() {
    let (mut app, _folder) = preview();
    dms(&mut app);
    hide_people(&mut app);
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
    hide_people(&mut app);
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
    assert_eq!(state["surfaces"]["usernames"], 2);
    assert!(
        state["surfaces"].get("messages").is_none(),
        "the chat stays readable"
    );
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
    set(&mut app, Change::Cover(Detail::Notifications, false));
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

/// No strip over the conversation says it's on: a pill on the account card
/// does, and its menu turns it off or opens its settings.
#[test]
fn a_pill_on_the_account_card_says_its_on_and_no_strip_does() {
    use crate::menus::MenuAct;
    let (mut app, _folder) = preview();
    let strip = "Streamer mode is on: what it covers is hidden.";
    assert!(
        crate::privacy_notice::pill(app.ctx()).is_none(),
        "none while off"
    );
    privacy(&mut app, Event::Toggle);
    assert!(
        crate::privacy_notice::pill(app.ctx()).is_some(),
        "the pill while on"
    );
    assert!(!present(&app, strip), "no strip over the chat");
    assert!(app.privacy.toast.is_none(), "no toast for a hand's on");
    let _ = app.update(Message::Privacy(Event::Menu));
    let menu = app.win.menu.as_ref().expect("the pill's menu");
    let keys: Vec<(&str, MenuAct)> = menu
        .rows
        .iter()
        .map(|row| (row.key.as_str(), row.act.clone()))
        .collect();
    assert_eq!(
        keys,
        [("off", MenuAct::Streamer), ("settings", MenuAct::Streamer)]
    );
    // Its Turn off is the toggle; its Settings opens the page.
    assert!(matches!(
        crate::privacy_notice::choose("off"),
        Message::Privacy(Event::Toggle)
    ));
    let _ = app.update(crate::privacy_notice::choose("settings"));
    assert!(present(&app, "WHAT TO HIDE"), "Settings > Streamer Mode");
    let _ = app.update(crate::app::settings(SettingsEvent::Close));
    privacy(&mut app, Event::Toggle);
    assert!(
        crate::privacy_notice::pill(app.ctx()).is_none(),
        "gone with it"
    );
}

/// A toast card in the corner says it came on by itself, with Turn off,
/// and not when the person turned it on; it goes with streamer mode.
#[test]
fn a_toast_says_it_came_on_by_itself() {
    let (mut app, _folder) = preview();
    share(&mut app, true);
    assert!(on(&app));
    let toast = app.privacy.toast.as_ref().expect("the toast");
    assert_eq!(toast.reason, "You're sharing your screen.");
    assert!(present(&app, "Streamer mode on"));
    assert!(present(&app, "You're sharing your screen."));
    interact(&mut app, |ui| {
        ui.click("Turn off").expect("the toast's button");
    });
    assert!(!on(&app));
    assert!(
        app.privacy.toast.as_ref().is_none_or(|toast| toast.going()),
        "going with it"
    );
    share(&mut app, false);
    app.privacy.toast = None;
    // By hand, no toast.
    privacy(&mut app, Event::Toggle);
    assert!(app.privacy.toast.is_none());
    privacy(&mut app, Event::Toggle);
    // Closed by its X: going; and the clock takes it off.
    share(&mut app, true);
    privacy(&mut app, Event::Dismiss);
    assert!(
        app.privacy
            .toast
            .as_ref()
            .is_some_and(|toast| toast.going())
    );
    std::thread::sleep(std::time::Duration::from_millis(600));
    privacy(&mut app, Event::Tick);
    assert!(app.privacy.toast.is_none(), "dropped once gone");
}

/// Messages are readable at the defaults; their own switch covers them.
#[test]
fn messages_stay_readable_until_their_switch_covers_them() {
    let (mut app, _folder) = preview();
    dms(&mut app);
    set(&mut app, Change::Level(Level::Redacted));
    set(&mut app, Change::BarColour("#ff00ff".into()));
    privacy(&mut app, Event::Toggle);
    let before = count(&app, MAGENTA);
    set(&mut app, Change::Cover(Detail::Messages, true));
    let after = count(&app, MAGENTA);
    assert!(
        after > before,
        "Messages covers the text: {before} then {after}"
    );
    set(&mut app, Change::Cover(Detail::Messages, false));
    assert_eq!(count(&app, MAGENTA), before, "readable again");
}

/// A display name that is the username goes with the usernames; another
/// stays readable.
#[test]
fn a_name_that_is_the_username_is_hidden_with_the_usernames() {
    let (mut app, _folder) = preview();
    privacy(&mut app, Event::Toggle);
    let ctx = app.ctx();
    assert_eq!(
        ctx.name_detail("riley.dev", Some("riley.dev")),
        Detail::Usernames
    );
    assert_eq!(
        ctx.name_detail("@Riley.Dev", Some("riley.dev")),
        Detail::Usernames
    );
    assert_eq!(
        ctx.name_detail("Riley", Some("riley.dev")),
        Detail::DisplayNames
    );
    assert!(ctx.privacy.covers(Detail::Usernames));
    assert!(!ctx.privacy.covers(Detail::DisplayNames));
    set(&mut app, Change::Cover(Detail::DisplayNames, true));
    let ctx = app.ctx();
    assert_eq!(
        ctx.name_detail("riley.dev", Some("riley.dev")),
        Detail::DisplayNames
    );
}

/// A profile's card has its details covered at the defaults, and shows
/// them with the switch off.
#[test]
fn a_profile_card_covers_its_details_by_default() {
    let (mut app, _folder) = preview();
    let item = app.client.state().messages[0].item.clone();
    let _ = app.update(Message::Timeline(crate::timeline::Event::OpenAuthor(
        item.as_str().into(),
    )));
    assert!(app.profiles.card.is_some(), "their card");
    set(&mut app, Change::Level(Level::Redacted));
    set(&mut app, Change::BarColour("#ff00ff".into()));
    let plain = count(&app, MAGENTA);
    privacy(&mut app, Event::Toggle);
    let covered = count(&app, MAGENTA);
    assert!(
        covered > plain,
        "the card is covered: {plain} then {covered}"
    );
    set(&mut app, Change::Cover(Detail::Profiles, false));
    set(&mut app, Change::Cover(Detail::Usernames, false));
    let open = count(&app, MAGENTA);
    assert!(open < covered, "its switches off: {open} of {covered}");
}

// Same first and last glyphs and same adjacent pairs, so even kerning
// leaves the redaction bar the same width.
const ORIGINAL: &str = "1213141";
const CHANGED: &str = "1312141";

/// Swap equally wide strings and compare what actually reached the screen.
/// Counting redaction bars alone misses a second, readable copy.
fn pixels(view: iced::Element<'_, Message>) -> Vec<u8> {
    let mut ui = Simulator::with_size(Settings::default(), iced::Size::new(560.0, 180.0), view);
    drawn(&mut ui).2
}

fn reply_pixels(app: &mut App, body: &str, quote: &str, author: &str) -> Vec<u8> {
    use yapfast_core::chat::{ChatMessage, Reply};
    change(app, |state| {
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "privacy-probe".into(),
            author: "Sam".into(),
            body: body.into(),
            reply: Some(Reply {
                author: author.into(),
                body: quote.into(),
                ..Default::default()
            }),
            ..Default::default()
        })]);
    });
    let ctx = app.ctx();
    let row = crate::message::message_content(ctx, 0, ctx.row_look(0).expect("reply"));
    let bar = crate::composer::reply_bar_for(
        ctx,
        crate::composer::ReplyBar {
            author,
            body: quote,
            has_image: false,
            emoji: &[],
            ping: false,
        },
        Message::Nothing,
        Message::Nothing,
    );
    pixels(iced::widget::column![row, bar].into())
}

#[test]
fn both_reply_previews_and_compact_parts_obey_their_own_switches() {
    let (mut app, _folder) = preview();
    set(&mut app, Change::Level(Level::Redacted));
    privacy(&mut app, Event::Toggle);
    set(&mut app, Change::Cover(Detail::Avatars, true));
    for compact in [false, true] {
        app.layout.prefs.message_display_compact = compact;
        assert_eq!(crate::message::compact(app.ctx()), compact);
        let first = "1213141\n> 1516171";
        let other = "1312141\n> 1615171";
        let invite = "Join https://discord.gg/1213141";
        let changed = "Join https://discord.gg/1312141";
        let visible = reply_pixels(&mut app, first, invite, ORIGINAL);
        assert!(
            visible == reply_pixels(&mut app, first, changed, ORIGINAL),
            "the invite code"
        );
        assert!(
            visible != reply_pixels(&mut app, other, invite, ORIGINAL),
            "chat stays readable"
        );
        assert!(
            visible != reply_pixels(&mut app, first, invite, CHANGED),
            "author stays readable"
        );
        set(&mut app, Change::Cover(Detail::Invites, false));
        assert!(
            reply_pixels(&mut app, first, invite, ORIGINAL)
                != reply_pixels(&mut app, first, changed, ORIGINAL),
            "the quoted code is readable with invite protection off"
        );
        set(&mut app, Change::Cover(Detail::Invites, true));
        set(&mut app, Change::Cover(Detail::Messages, true));
        let hidden = reply_pixels(&mut app, first, ORIGINAL, ORIGINAL);
        assert!(
            hidden == reply_pixels(&mut app, other, CHANGED, ORIGINAL),
            "body and quotes, compact={compact}"
        );
        assert!(hidden != reply_pixels(&mut app, first, ORIGINAL, CHANGED));
        set(&mut app, Change::Cover(Detail::DisplayNames, true));
        assert!(
            reply_pixels(&mut app, first, ORIGINAL, ORIGINAL)
                == reply_pixels(&mut app, other, CHANGED, CHANGED)
        );
        set(&mut app, Change::Cover(Detail::Messages, false));
        set(&mut app, Change::Cover(Detail::DisplayNames, false));
    }
}

#[test]
fn search_pins_and_inbox_hide_the_author_and_body_independently() {
    let (mut app, _folder) = preview();
    set(&mut app, Change::Level(Level::Redacted));
    privacy(&mut app, Event::Toggle);
    set(&mut app, Change::Cover(Detail::Avatars, true));
    let render = |app: &App, author: &str, body: &str| {
        let found = crate::found::found(
            app,
            Arc::new(yapfast_core::chat::ChatMessage {
                item: "result".into(),
                author: author.into(),
                body: body.into(),
                ..Default::default()
            }),
        );
        pixels(crate::found::found_view(
            app.ctx(),
            &found,
            Message::Nothing,
        ))
    };
    assert!(render(&app, ORIGINAL, ORIGINAL) != render(&app, ORIGINAL, CHANGED));
    set(&mut app, Change::Cover(Detail::Messages, true));
    assert!(render(&app, ORIGINAL, ORIGINAL) == render(&app, ORIGINAL, CHANGED));
    assert!(render(&app, ORIGINAL, ORIGINAL) != render(&app, CHANGED, ORIGINAL));
    set(&mut app, Change::Cover(Detail::DisplayNames, true));
    assert!(render(&app, ORIGINAL, ORIGINAL) == render(&app, CHANGED, CHANGED));
}

#[test]
fn found_embeds_cover_invites_and_mentions_even_with_messages_visible() {
    use yapfast_core::chat::{ChatMessage, Embed};

    let (mut app, _folder) = preview();
    set(&mut app, Change::Level(Level::Redacted));
    privacy(&mut app, Event::Toggle);
    let render = |app: &App, title: &str, author: &str| {
        let found = crate::found::found(
            app,
            Arc::new(ChatMessage {
                item: "result".into(),
                embeds: vec![Embed {
                    title: format!("https://discord.gg/{title}"),
                    author: format!("@{author}"),
                    description: format!("Reply to @{author}"),
                    fields: vec![yapfast_core::chat::EmbedField {
                        name: "Winner".into(),
                        value: format!("@{author}"),
                        inline: false,
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }),
        );
        pixels(crate::found::found_words(app.ctx(), &found, None, f32::MAX).into())
    };
    let visible = render(&app, ORIGINAL, ORIGINAL);
    assert!(visible == render(&app, CHANGED, ORIGINAL));
    assert!(visible != render(&app, ORIGINAL, CHANGED));
    set(&mut app, Change::Cover(Detail::DisplayNames, true));
    assert!(render(&app, ORIGINAL, ORIGINAL) == render(&app, CHANGED, CHANGED));
    set(&mut app, Change::Cover(Detail::Invites, false));
    assert!(render(&app, ORIGINAL, ORIGINAL) != render(&app, CHANGED, ORIGINAL));
}

#[test]
fn edits_keep_multiline_invites_private_even_with_messages_visible() {
    let (mut app, _folder) = preview();
    set(&mut app, Change::Level(Level::Redacted));
    privacy(&mut app, Event::Toggle);
    let render = |app: &App, body: &str| {
        app.composer.edit.reset(body);
        let drawn = pixels(crate::edit::inline_edit(app.ctx()));
        assert_eq!(app.composer.edit.text(), body);
        drawn
    };
    let invite = "Meet here\nhttps://discord.gg/1213141";
    let other = "Meet here\nhttps://discord.gg/1312141";
    assert!(render(&app, invite) == render(&app, other));
    assert!(render(&app, ORIGINAL) != render(&app, CHANGED));
    set(&mut app, Change::Cover(Detail::Invites, false));
    assert!(render(&app, invite) != render(&app, other));
    set(&mut app, Change::Cover(Detail::Messages, true));
    assert!(render(&app, ORIGINAL) == render(&app, CHANGED));
}

#[test]
fn messages_redact_the_picture_in_a_message_without_text() {
    let (mut app, _folder) = preview();
    let _picture = a_picture_shown(&mut app);
    set(&mut app, Change::Level(Level::Redacted));
    set(&mut app, Change::BarColour("#ff00ff".into()));
    privacy(&mut app, Event::Toggle);
    let area = |app: &App| {
        let ctx = app.ctx();
        let row = crate::message::message_content(ctx, 0, ctx.row_look(0).expect("picture"));
        pixels(row)
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[..3] == MAGENTA)
            .count()
    };
    assert_eq!(area(&app), 0);
    set(&mut app, Change::Cover(Detail::Messages, true));
    assert!(area(&app) > 100 * 100, "the image area is redacted");
}

#[cfg(target_os = "linux")]
#[test]
fn already_running_capture_program_is_found_before_the_first_view() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    let name = std::fs::read_to_string("/proc/self/comm").expect("test process name");
    std::fs::write(
        folder.path().join("layout.json"),
        serde_json::json!({
            "streamer_mode": { "while_capturing": true, "capture_apps": [name.trim()] }
        })
        .to_string(),
    )
    .expect("save capture preferences");
    let app = start(&folder, true);
    assert!(app.ctx().privacy.on);
    assert!(app.ctx().privacy.reasons.capturing);
}
