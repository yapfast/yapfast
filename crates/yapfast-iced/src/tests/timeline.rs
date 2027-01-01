//! The timeline: a channel's messages and header, the history's edges,
//! the unread bar, a message's menu, cards under a message, where the view
//! stays as messages come, and the clocks.

use std::sync::Arc;

use iced::{
    keyboard::{self, key},
    widget::Id,
};
use iced_test::simulator::click;
use yapfast_core::application::Compose;

use super::{
    at_top, change, drawn, interact, long_history, numbered, present, preview, right_click,
    scroll_up, shows, starting,
};
use crate::{app::Message, composer::COMPOSER};

/// A preview using an installed package whose resolved layout is exercised
/// by the real virtual timeline, rather than only inspecting its registry.
fn themed_messages(layout: serde_json::Value) -> (crate::app::App, tempfile::TempDir) {
    let folder = tempfile::tempdir_in(super::local()).expect("test folder");
    let source = folder.path().join("timeline-theme");
    std::fs::create_dir_all(&source).expect("theme source");
    let manifest = serde_json::json!({
        "theme_api": 1,
        "id": "dev.example.timeline",
        "name": "Timeline renderer",
        "version": "1.0.0",
        "variants": {
            "dark": {
                "base": "yap",
                "colours": {
                    "chat": "#000000",
                    "raised": "#000000",
                    "accent": "#8be9fd",
                    "faint": "#00ff00"
                },
                "layout": layout
            }
        }
    });
    std::fs::write(
        source.join(yapfast_core::themes::MANIFEST),
        serde_json::to_vec(&manifest).expect("manifest JSON"),
    )
    .expect("theme manifest");
    let fetched = yapfast_core::themes::install::Fetched::local(&source).expect("local package");
    yapfast_core::themes::install::Themes::open(folder.path())
        .install(&fetched)
        .expect("installed package");
    std::fs::write(
        folder.path().join("layout.json"),
        br#"{"theme":"installed:dev.example.timeline"}"#,
    )
    .expect("chosen theme");
    (super::start(&folder, true), folder)
}

/// Number of pixels near `colour` in a logical rectangle. The headless
/// renderer draws at twice the window's logical scale.
fn coloured_pixels(pixels: &[u8], width: u32, area: iced::Rectangle, colour: iced::Color) -> usize {
    let [r, g, b, _] = colour.into_rgba8();
    let scale = 2.0;
    let left = (area.x.max(0.0) * scale) as usize;
    let right = ((area.x + area.width).max(0.0) * scale) as usize;
    let top = (area.y.max(0.0) * scale) as usize;
    let bottom = ((area.y + area.height).max(0.0) * scale) as usize;
    (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (y * width as usize + x) * 4))
        .filter(|at| {
            pixels.get(*at..*at + 3).is_some_and(|pixel| {
                pixel
                    .iter()
                    .zip([r, g, b])
                    .all(|(actual, wanted)| actual.abs_diff(wanted) <= 24)
            })
        })
        .count()
}

#[test]
fn selection_is_visible_over_an_inline_code_background() {
    use crate::piece::{Part, Piece};
    use iced::{Color, Font, widget::span};

    let highlight = Color::from_rgb8(176, 0, 0);
    let code = span("inline code")
        .font(Font::MONOSPACE)
        .background(Color::BLACK);
    let piece = Piece::new(vec![code], 0, 0, Message::Link, Message::Select).selection(
        Part::Range((0, 2), (0, 8)),
        false,
        highlight,
    );
    let frame = iced::Size::new(200.0, 40.0);
    let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), frame, piece);
    let (width, _, pixels) = drawn(&mut ui);
    let area = iced::Rectangle::new(iced::Point::ORIGIN, frame);
    assert!(coloured_pixels(&pixels, width, area, highlight) > 80);
}

#[test]
fn a_markdown_quote_draws_a_bar_beside_its_text() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let mut message = (**state.messages.last().expect("preview message")).clone();
        message.body = "> foo\nbar".into();
        message.formatted = true;
        state.messages = Arc::new(vec![Arc::new(message)]);
    });
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let mut bounds = |text: &str| {
        ui.find(text)
            .expect("message text")
            .visible_bounds()
            .expect("text visible in the timeline")
    };
    let quote = bounds("foo");
    let plain = bounds("bar");
    let (width, _, pixels) = drawn(&mut ui);
    let gutter = iced::Rectangle {
        x: plain.x,
        y: quote.y,
        width: quote.x - plain.x,
        height: quote.height,
    };
    assert!(gutter.width > 0.0);
    let count = coloured_pixels(&pixels, width, gutter, app.theme.reply_spine);
    assert!(count > 80, "quote bar has {count} pixels at {gutter:?}");
}

#[test]
fn a_resolved_bubble_gel_is_drawn_around_virtual_timeline_content() {
    let (app, _folder) = themed_messages(serde_json::json!({
        "messages": "bubbles",
        "chat_avatars": false,
        "bubbles": {
            "padding": [14, 9],
            "other": {
                "ground": "#000000",
                    "gloss": {
                    "colour": "#b00000",
                    "from": 1,
                    "to": 1,
                    "height": 0.8,
                    "max": 96,
                    "inset": [0, 0]
                },
                "rim": { "light": "#ff0000", "dark": "#ff0000" }
            }
        }
    }));
    let body = "Yep. I should be free after dinner.";
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let text = ui
        .find(body)
        .expect("the themed message")
        .visible_bounds()
        .expect("visible message");
    let area = iced::Rectangle::new(
        iced::Point::new(text.x - 14.0, text.y - 9.0),
        iced::Size::new(text.width + 28.0, text.height + 18.0),
    );
    let (width, _, pixels) = drawn(&mut ui);
    assert!(
        coloured_pixels(&pixels, width, area, iced::Color::from_rgb8(176, 0, 0)) > 80,
        "the resolved gloss and rims are present around the rendered message"
    );
}

#[test]
fn a_bubbles_reactions_sit_whole_under_the_bubble() {
    use yapfast_core::chat::Reaction;
    let (mut app, _folder) = themed_messages(serde_json::json!({
        "messages": "bubbles",
        "chat_avatars": false,
        "bubbles": { "padding": [14, 9] }
    }));
    let body = "Yep. I should be free after dinner.";
    let reaction = |key: &str, count| Reaction {
        key: key.into(),
        count,
        mine: false,
    };
    react_to(
        &mut app,
        body,
        vec![
            reaction("wave", 3),
            reaction("tada", 12),
            reaction("eyes", 1),
        ],
    );
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let words = ui
        .find(body)
        .expect("the message")
        .visible_bounds()
        .expect("visible message");
    for key in ["wave", "tada", "eyes"] {
        let chip = ui.find(key).expect("the reaction");
        let bounds = chip.bounds();
        let shown = chip.visible_bounds().expect("a visible reaction");
        // As Slint's: under the bubble (its words and their padding), not
        // squeezed into its foot, and drawn whole.
        assert!(
            shown.y >= words.y + words.height + 9.0,
            "{key} at {shown:?} sits under the bubble round {words:?}"
        );
        assert_eq!(
            (shown.width.round(), shown.height.round()),
            (bounds.width.round(), bounds.height.round()),
            "{key} is drawn whole, not cut off"
        );
        assert!(
            bounds.height <= crate::message::CHIP_HEIGHT,
            "{key}'s emoji fits its chip"
        );
    }
}

#[test]
fn a_narrower_window_lays_the_rows_out_at_the_new_width() {
    let (mut app, _folder) = preview();
    let wide = iced::Size::new(1200.0, 600.0);
    let narrow = iced::Size::new(420.0, 600.0);
    let _ = app.update(Message::Timeline(crate::timeline::Event::Viewport(wide)));
    let before = crate::message::content_width_of(app.ctx(), 0);
    // Made narrower without a scroll: no viewport is reported, only the
    // list's new size.
    let _ = app.update(Message::Timeline(crate::timeline::Event::Viewport(narrow)));
    let after = crate::message::content_width_of(app.ctx(), 0);
    assert!(before > narrow.width, "laid out wide first ({before})");
    assert!(
        after <= narrow.width,
        "what's sized from the list's width (pictures, embeds) fits the narrower list ({after})"
    );
    // Every row is measured again at the new width.
    assert!(!app.timeline.heights.is_empty());
    let window = iced::Size::new(900.0, 700.0);
    let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), window, app.view());
    let words = ui
        .find("Yep. I should be free after dinner.")
        .expect("a message")
        .visible_bounds()
        .expect("shown");
    assert!(
        words.x + words.width <= window.width + 0.5,
        "the words wrap inside the narrower window: {words:?}"
    );
}

#[test]
fn a_bubbles_long_words_wrap_inside_a_narrow_window() {
    let (mut app, _folder) = themed_messages(serde_json::json!({
        "messages": "bubbles",
        "bubbles": { "padding": [14, 9], "max_width": 40 }
    }));
    let long = "a long message that runs on and on so that a narrow window has to wrap it onto more lines than one rather than letting it run off the edge";
    change(&mut app, |state| {
        let messages = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                if message.author == "Riley" {
                    message.body = long.into();
                    message.formatted = false;
                }
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
    let window = iced::Size::new(900.0, 700.0);
    let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), window, app.view());
    let words = ui
        .find(long)
        .expect("the long message")
        .visible_bounds()
        .expect("shown");
    assert!(
        words.x + words.width <= window.width + 0.5,
        "a bubble's words wrap at the window's edge: {words:?}"
    );
    assert!(words.height > 30.0, "on more lines than one: {words:?}");
    // And inside the bubble: the theme's share of the lane.
    let lane = app.ctx().lane_place(0).0.width;
    assert!(
        words.width <= (960.0f32.min(lane) * 0.4).max(120.0),
        "the words wrap at the bubble's width: {words:?} in a {lane} lane"
    );
}

#[test]
fn a_resolved_irc_rule_repeats_beside_every_message_line() {
    let (mut app, _folder) = themed_messages(serde_json::json!({
        "messages": "irc",
        "irc": { "time_width": 0, "nick_width": 64, "separator": "█", "rule": true }
    }));
    let body = "rule line one\nrule line two\nrule line three";
    change(&mut app, |state| {
        let messages = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                if message.author == "Riley" {
                    message.body = body.into();
                    message.formatted = false;
                }
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let text = ui
        .find(body)
        .expect("the multiline IRC message")
        .visible_bounds()
        .expect("visible message");
    let lower_rule = iced::Rectangle::new(
        iced::Point::new(text.x - 28.0, text.y + text.height / 3.0),
        iced::Size::new(24.0, text.height * 2.0 / 3.0),
    );
    let (width, _, pixels) = drawn(&mut ui);
    assert!(
        coloured_pixels(
            &pixels,
            width,
            lower_rule,
            iced::Color::from_rgb8(0, 255, 0)
        ) > 20,
        "the package separator continues through the wrapped lines"
    );
}

#[test]
fn a_logs_pictures_and_embeds_are_sized_from_its_text_column() {
    let (mut app, _folder) = themed_messages(serde_json::json!({ "messages": "irc" }));
    let lane = iced::Size::new(700.0, 600.0);
    let _ = app.update(Message::Timeline(crate::timeline::Event::Viewport(lane)));
    let ctx = app.ctx();
    let row = (0..app.timeline.messages.len())
        .find(|row| app.timeline.messages[*row].notice.is_none())
        .expect("a message");
    let left = crate::message::irc_column_left(ctx, &app.timeline.messages[row])
        .expect("a log's text column");
    let (place, _) = ctx.lane_place(row);
    let room = crate::message::content_width_of(ctx, row);
    assert!(left > 200.0, "the time, the nick and their gaps ({left})");
    assert!(
        left + room <= place.width,
        "what's sized from the room fits the column ({left} + {room} in {})",
        place.width
    );
}

#[test]
fn a_messages_menu_replies_to_it() {
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    interact(&mut app, |ui| right_click(ui, text));
    assert!(app.win.menu.is_some(), "the menu opened");
    assert!(
        !shows(&app, "Delete message"),
        "Riley's message isn't ours to delete"
    );
    interact(&mut app, |ui| {
        ui.click("Reply").expect("Reply");
    });
    assert!(app.win.menu.is_none());
    match app.client.state().compose() {
        Some(Compose::Reply { author, .. }) => assert_eq!(author, "Riley"),
        _ => panic!("not replying"),
    }
    assert!(shows(&app, &format!("Replying to Riley: {text}")));
}

#[test]
fn deleting_ones_own_message_asks_first() {
    let (mut app, _folder) = preview();
    let text = "npm install";
    change(&mut app, |state| {
        let message = Arc::make_mut(&mut state.messages)
            .iter_mut()
            .find(|message| message.body == "Nice, let's get a game going.")
            .expect("the preview message");
        let message = Arc::make_mut(message);
        message.body = format!("`{text}`");
        message.formatted = true;
    });
    interact(&mut app, |ui| right_click(ui, text));
    interact(&mut app, |ui| {
        ui.click("Delete message").expect("Delete message");
    });
    assert!(app.client.state().confirm_delete.is_some());
    assert!(shows(&app, "Are you sure you want to delete this message?"));
    assert!(shows(&app, text), "the dialog renders the Markdown preview");
    interact(&mut app, |ui| {
        ui.click("Delete").expect("the dialog's Delete");
    });
    assert!(app.client.state().confirm_delete.is_none());
    assert!(!shows(&app, text), "the message went");
}

#[test]
fn a_long_delete_preview_keeps_its_buttons_in_view() {
    let (mut app, _folder) = preview();
    let url = "https://github.com/yapfast/yapfast/pull/3";
    let item = app
        .client
        .state()
        .messages
        .iter()
        .find(|message| message.body == "Nice, let's get a game going.")
        .expect("the preview message")
        .item
        .clone();
    change(&mut app, |state| {
        let message = Arc::make_mut(&mut state.messages)
            .iter_mut()
            .find(|message| message.item == item)
            .expect("the preview message");
        let message = Arc::make_mut(message);
        message.body = format!(
            "builds:\n<{url}>\n--------\n{}# end of preview",
            "line\n".repeat(80)
        );
        message.formatted = true;
    });
    app.client
        .dispatch(yapfast_core::application::Action::RequestDelete(item));
    let _ = app.sync();

    assert!(shows(&app, "Are you sure you want to delete this message?"));
    assert!(!shows(&app, "end of preview"));
    interact(&mut app, |ui| {
        ui.click("Cancel").expect("Cancel stays in view");
    });
    assert!(app.client.state().confirm_delete.is_none());
}

#[test]
fn holding_delete_and_clicking_a_message_skips_confirmation() {
    let (mut app, _folder) = preview();
    let own = "Nice, let's get a game going.";
    let other = "Yep. I should be free after dinner.";

    let _ = app.update(Message::DeleteKey(true));
    interact(&mut app, |ui| {
        ui.click(other).expect("someone else's message");
    });
    assert!(shows(&app, other));

    let _ = app.update(Message::DeleteKey(false));
    interact(&mut app, |ui| {
        ui.click(own)
            .expect("a message clicked after releasing Delete");
    });
    assert!(shows(&app, own));

    let _ = app.update(Message::DeleteKey(true));
    interact(&mut app, |ui| {
        ui.click(own)
            .expect("a message clicked while holding Delete");
    });
    assert!(app.client.state().confirm_delete.is_none());
    assert!(!shows(&app, own));
}

#[test]
fn a_messages_menu_shows_its_rows_keys_and_takes_them() {
    let (mut app, _folder) = preview();
    let press = |app: &mut crate::app::App, key: keyboard::Key| {
        let _ = app.update(Message::Key(key, Default::default()));
    };
    let text = "Yep. I should be free after dinner.";
    interact(&mut app, |ui| right_click(ui, text));
    assert!(shows(&app, "R"), "Reply's key shows at its end");
    press(&mut app, keyboard::Key::Character("r".into()));
    assert!(app.win.menu.is_none());
    match app.client.state().compose() {
        Some(Compose::Reply { author, .. }) => assert_eq!(author, "Riley"),
        _ => panic!("R didn't reply"),
    }

    // Delete asks first, as the row does.
    let own = "Nice, let's get a game going.";
    interact(&mut app, |ui| right_click(ui, own));
    assert!(shows(&app, "Del"));
    press(&mut app, keyboard::Key::Named(key::Named::Delete));
    assert!(app.win.menu.is_none());
    assert!(app.client.state().confirm_delete.is_some());
}

#[test]
fn the_digits_pick_a_messages_menus_quick_reactions_when_turned_on() {
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let mine = |app: &crate::app::App| -> Vec<String> {
        let item = app
            .timeline
            .messages
            .iter()
            .find(|message| message.body == text)
            .expect("the message")
            .item
            .clone();
        app.client
            .state()
            .message(&item)
            .expect("the message")
            .reactions
            .iter()
            .filter(|reaction| reaction.mine)
            .map(|reaction| reaction.key.clone())
            .collect()
    };
    let quick = |app: &crate::app::App| app.win.menu.as_ref().expect("a menu").reactions.clone();
    let two = |app: &mut crate::app::App| {
        let _ = app.update(Message::Key(
            keyboard::Key::Character("2".into()),
            Default::default(),
        ));
    };
    // Off unless Settings → Messages turns them on.
    interact(&mut app, |ui| right_click(ui, text));
    assert!(!shows(&app, "2"), "no digits while off");
    two(&mut app);
    assert!(app.win.menu.is_some(), "2 does nothing while off");
    assert!(mine(&app).is_empty());
    let _ = app.update(Message::Menu(crate::menus::Event::Close));

    app.layout.reaction_digits = true;
    interact(&mut app, |ui| right_click(ui, text));
    assert!(shows(&app, "2"), "the second's key shows in its corner");
    let second = quick(&app)[1].clone();
    two(&mut app);
    assert!(app.win.menu.is_none());
    assert_eq!(mine(&app), std::slice::from_ref(&second));

    // On a Czech layout the 3 key types š; it picks the third all the same.
    interact(&mut app, |ui| right_click(ui, text));
    let third = quick(&app)[2].clone();
    let _ = app.update(Message::Pressed(
        keyboard::Key::Character("š".into()),
        Default::default(),
        key::Physical::Code(key::Code::Digit3),
        None,
    ));
    assert!(app.win.menu.is_none());
    assert_eq!(mine(&app), [second, third]);
}

#[test]
fn shift_and_a_click_on_the_menus_delete_deletes_without_asking() {
    let (mut app, _folder) = preview();
    let text = "Nice, let's get a game going.";
    interact(&mut app, |ui| right_click(ui, text));
    let _ = app.update(Message::Modifiers(keyboard::Modifiers::SHIFT));
    interact(&mut app, |ui| {
        ui.click("Delete message").expect("Delete message");
    });
    assert!(app.client.state().confirm_delete.is_none(), "it didn't ask");
    assert!(!shows(&app, text), "the message went");
}

#[test]
fn switching_channels_shows_each_ones_messages_header_and_topic() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.topic = Some(Arc::new(yapfast_core::chat::Topic {
            body: "Plans for **game night**".into(),
            mentions: Vec::new(),
            emoji: Vec::new(),
        }));
    });
    let general = app.header.name.clone();
    assert!(
        shows(&app, "Plans for game night"),
        "the topic, on one line"
    );
    interact(&mut app, |ui| {
        ui.click("games").expect("the games channel");
    });
    assert_eq!(app.header.name, "games");
    assert!(shows(&app, "What are we playing next?"));
    interact(&mut app, |ui| {
        ui.click(general.as_str()).expect("the first channel");
    });
    assert_eq!(app.header.name, general);
    assert!(!shows(&app, "What are we playing next?"));
    assert_eq!(
        app.timeline.from_end, 0.0,
        "a channel opens at its newest message"
    );
}

#[test]
fn the_history_edge_offers_earlier_messages_then_shows_them_loading() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.history_start = false;
    });
    assert!(shows(&app, "Earlier messages"));
    let _ = app.update(Message::Timeline(crate::timeline::Event::Earlier));
    assert!(
        !app.client.state().loading_history,
        "the preview has no earlier history"
    );
    change(&mut app, |state| state.loading_history = true);
    assert!(shows(&app, "Loading earlier messages..."));
    // The page comes: older messages above, the newest still in view.
    let newest = app.timeline.messages.last().expect("messages").body.clone();
    change(&mut app, |state| {
        // The preview's first message may sit at the epoch: the history
        // moves an hour on first, so the older message is older by its
        // time and not only by its place in the list.
        let lift = 3600 - state.messages[0].timestamp.min(3600);
        let moved: Vec<_> = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                message.timestamp += lift;
                Arc::new(message)
            })
            .collect();
        let mut older = (*moved[0]).clone();
        older.id = "older".into();
        older.item = "older".into();
        older.body = "From long ago".into();
        older.timestamp = older.timestamp.saturating_sub(3600);
        assert!(older.timestamp < moved[0].timestamp);
        let mut messages = vec![Arc::new(older)];
        messages.extend(moved);
        state.messages = Arc::new(messages);
        state.loading_history = false;
        state.history_start = true;
    });
    assert!(shows(&app, "From long ago"));
    assert!(shows(&app, &newest));
    assert!(shows(&app, "This is the start of #general."));
}

#[test]
fn the_preview_says_so_and_a_notice_shows_until_dismissed() {
    let (mut app, _folder) = preview();
    assert!(shows(
        &app,
        "Local preview: sample data. Nothing leaves this computer."
    ));
    change(&mut app, |state| {
        state.notice = Some("Discord asked Yapfast to slow down.".into());
    });
    assert!(shows(&app, "Discord asked Yapfast to slow down."));
    interact(&mut app, |ui| {
        ui.click("Dismiss").expect("Dismiss");
    });
    assert!(app.client.state().notice.is_none());
    assert!(!shows(&app, "Discord asked Yapfast to slow down."));
}

#[test]
fn a_window_of_older_messages_ends_with_newer_messages_loading_or_failed() {
    let (mut app, _folder) = preview();
    let height = *app.timeline.heights.last().expect("rows");
    assert!(!shows(&app, "Newer messages"));
    change(&mut app, |state| state.detached = true);
    assert!(shows(&app, "Newer messages"));
    assert_eq!(
        *app.timeline.heights.last().expect("rows"),
        height + crate::timeline::EDGE,
        "the last row makes room for it"
    );
    change(&mut app, |state| state.loading_later = true);
    assert!(shows(&app, "Loading newer messages..."));
    change(&mut app, |state| {
        state.loading_later = false;
        state.later_failed = true;
    });
    assert!(shows(&app, "Couldn't load newer messages. Retry"));
    // Back at the present: the edge goes, and its room with it.
    change(&mut app, |state| {
        state.later_failed = false;
        state.detached = false;
    });
    assert!(!shows(&app, "Newer messages"));
    assert_eq!(*app.timeline.heights.last().expect("rows"), height);
}

#[test]
fn the_unread_bar_jumps_to_the_new_divider_out_of_view() {
    let (mut app, _folder) = preview();
    let items = long_history(&mut app, 80);
    change(&mut app, |state| {
        state.first_unread = Some(items[10].clone());
        state.caught_up = false;
    });
    assert!(
        !shows(&app, "Message number 10"),
        "the divider is above the view"
    );
    assert!(
        shows(&app, "Mark as read"),
        "the banner offers to mark the room read"
    );
    interact(&mut app, |ui| {
        let bar = starting(ui, "70 new messages since ").expect("the bar counts what's new");
        ui.point_at(bar);
        ui.simulate(click());
    });
    let _ = app.sync();
    // The rows round it are built; the scroll there is a task, which
    // doesn't run here, so the list itself stays where it was.
    assert!(present(&app, "Message number 10"), "the view went to it");
    assert!(present(&app, "NEW"));
    assert!(app.timeline.from_end > 0.0);
}

#[test]
fn the_unread_bar_stays_while_the_new_divider_is_above_whats_loaded() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 30);
    change(&mut app, |state| {
        // Discord's items, the newest loaded after a reply from a window of
        // older ones: the first unread is older than all of them.
        for (index, message) in Arc::make_mut(&mut state.messages).iter_mut().enumerate() {
            let message = Arc::make_mut(message);
            message.item = format!("d:{}", 1000 + index);
        }
        state.first_unread = Some("d:5".into());
        state.caught_up = false;
    });
    assert!(!present(&app, "NEW"), "the divider isn't loaded");
    let mut found = false;
    interact(&mut app, |ui| {
        found = starting(ui, "30+ new messages").is_some();
    });
    assert!(found, "the banner back to it stays");
    change(&mut app, |state| state.first_unread = Some("d:2000".into()));
    assert!(
        !shows(&app, "Mark as read"),
        "a divider past what's loaded shows no banner"
    );
}

#[test]
fn a_link_preview_and_a_file_show_in_their_cards() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let mut message = (**state.messages.last().expect("a message")).clone();
        message.id = "card".into();
        message.item = "card".into();
        message.body = "Look at this".into();
        message.reply = None;
        message.reactions = Vec::new();
        message.embeds = vec![yapfast_core::chat::Embed {
            provider: "Example".into(),
            title: "Trip notes".into(),
            url: "https://example.com/notes".into(),
            description: "Everything for **Saturday**".into(),
            ..Default::default()
        }];
        message.attachments = vec![yapfast_core::chat::Attachment {
            name: "packing.txt".into(),
            size: Some(2048),
            image: false,
            dimensions: None,
            preview: None,
            preview_failed: false,
            placement: yapfast_core::chat::Placement::Message,
            from_embed: false,
            spoiler: false,
            video: false,
            audio: false,
            gif: None,
            url: None,
            description: None,
        }];
        let mut messages = (*state.messages).clone();
        messages.push(Arc::new(message));
        state.messages = Arc::new(messages);
    });
    assert!(shows(&app, "Look at this"), "the message shows");
    for text in [
        "Example",
        "Trip notes",
        "Everything for Saturday",
        "packing.txt",
        "2 KB",
    ] {
        assert!(shows(&app, text), "{text:?} shows");
    }
}

/// A message of one's own with a link and its card, whose embeds may be
/// removed: its item.
fn a_suppressible_card(app: &mut crate::app::App) -> String {
    app.client
        .dispatch(yapfast_core::application::Action::SetDraft(
            "https://youtu.be/PasFAWtRWCs?t=720".into(),
        ));
    app.client.dispatch(yapfast_core::application::Action::Send);
    let _ = app.sync();
    let item = app
        .client
        .state()
        .messages
        .last()
        .expect("sent message")
        .item
        .clone();
    change(app, |state| {
        let mut messages = (*state.messages).clone();
        let message = Arc::make_mut(messages.last_mut().expect("sent message"));
        message.can_suppress_embeds = true;
        message.embeds = vec![yapfast_core::chat::Embed {
            provider: "YouTube".into(),
            title: "Deadpool & Wolverine".into(),
            url: "https://youtu.be/PasFAWtRWCs?t=720".into(),
            ..Default::default()
        }];
        state.messages = Arc::new(messages);
    });
    item
}

fn embeds_removed(app: &crate::app::App, item: &str) -> bool {
    app.client
        .state()
        .messages
        .iter()
        .find(|message| message.item == item)
        .is_some_and(|message| message.embeds.is_empty() && message.flags & (1 << 2) != 0)
}

#[test]
fn suppressing_embeds_removes_the_card_and_leaves_the_raw_link() {
    let (mut app, _folder) = preview();
    let item = a_suppressible_card(&mut app);
    assert!(shows(&app, "Deadpool & Wolverine"));
    assert!(shows(&app, "https://youtu.be/PasFAWtRWCs?t=720"));
    // The `×` asks first, as Discord's client does; Cancel keeps the card.
    let ask = || {
        crate::app::Message::Timeline(crate::timeline::Event::SuppressEmbeds(Arc::from(
            item.as_str(),
        )))
    };
    let _ = app.update(ask());
    assert!(shows(
        &app,
        "This will remove all embeds on this message for everyone."
    ));
    let _ = app.update(crate::app::Message::Dialog(
        crate::dialogs::Event::Suppress(false),
    ));
    assert!(app.suppressing.is_none() && !embeds_removed(&app, &item));
    assert!(shows(&app, "Deadpool & Wolverine"));
    let _ = app.update(ask());
    let _ = app.update(crate::app::Message::Dialog(
        crate::dialogs::Event::Suppress(true),
    ));
    assert!(app.suppressing.is_none() && embeds_removed(&app, &item));
    let updated = app
        .client
        .state()
        .messages
        .iter()
        .find(|message| message.item == item)
        .expect("message remains");
    assert!(updated.embeds.is_empty());
    assert!(!updated.can_suppress_embeds);
    assert_eq!(updated.flags & (1 << 2), 1 << 2);
    assert!(!shows(&app, "Deadpool & Wolverine"));
    assert!(shows(&app, "https://youtu.be/PasFAWtRWCs?t=720"));
}

#[test]
fn holding_shift_removes_embeds_without_asking() {
    let (mut app, _folder) = preview();
    let item = a_suppressible_card(&mut app);
    app.modifiers = iced::keyboard::Modifiers::SHIFT;
    let _ = app.update(crate::app::Message::Timeline(
        crate::timeline::Event::SuppressEmbeds(Arc::from(item.as_str())),
    ));
    assert!(app.suppressing.is_none());
    assert!(embeds_removed(&app, &item));
}

#[test]
fn new_messages_leave_the_earlier_ones_being_read_where_they_are() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    scroll_up(&mut app, 900.0);
    assert!(
        !app.timeline.at_end && app.timeline.from_end > 0.0,
        "the wheel went up"
    );
    let read = at_top(&app);
    // Three come; then three more as the oldest three go, as the core
    // keeps only so many.
    let new = numbered(&app, 80, 83);
    change(&mut app, |state| {
        let mut messages = (*state.messages).clone();
        messages.extend(new);
        state.messages = Arc::new(messages);
    });
    assert_eq!(at_top(&app), read, "the view stayed on the same message");
    let new = numbered(&app, 83, 86);
    change(&mut app, |state| {
        let mut messages = state.messages[3..].to_vec();
        messages.extend(new);
        state.messages = Arc::new(messages);
    });
    assert_eq!(at_top(&app), read, "and stays as the oldest go");
    assert!(
        !shows(&app, "Message number 85"),
        "the newest is out of view"
    );
}

#[test]
fn a_report_made_before_a_move_ran_does_not_take_the_view_back() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    scroll_up(&mut app, 900.0);
    let read = at_top(&app);
    let (bounds, was) = (app.timeline.place.get(), app.timeline.from_end);
    // Three messages come: the view is asked to move up from the end by
    // their height, and the list hasn't run that move yet.
    let new = numbered(&app, 80, 83);
    change(&mut app, |state| {
        let mut messages = (*state.messages).clone();
        messages.extend(new);
        state.messages = Arc::new(messages);
    });
    let asked = app.timeline.from_end;
    assert!(asked > was, "the view is to move up by the new rows");
    // The list's report from before it ran the move says where it was.
    let _ = app.timeline_reported(was, bounds);
    assert_eq!(
        app.timeline.from_end, asked,
        "it is not where the view goes"
    );
    assert_eq!(at_top(&app), read, "the view is still on what is read");
    // Three more come: the move asked is the new rows' height, not that
    // and the distance the stale report had taken the view back by.
    let new = numbered(&app, 83, 86);
    change(&mut app, |state| {
        let mut messages = (*state.messages).clone();
        messages.extend(new);
        state.messages = Arc::new(messages);
    });
    assert!(
        (app.timeline.from_end - (asked + (asked - was))).abs() < 1.0,
        "three rows more are three rows' height more: {} from {asked} and {was}",
        app.timeline.from_end
    );
    assert_eq!(at_top(&app), read, "and the view stays on it");
    // The list ran both moves: its answers say where it is, and with no
    // move left its own reports are the truth again.
    let end = app.timeline.from_end;
    crate::timeline::scroll::moved(&mut app, asked);
    assert_eq!(app.timeline.from_end, end, "one move is still to come");
    crate::timeline::scroll::moved(&mut app, end);
    assert_eq!(app.timeline.from_end, end);
    let _ = app.timeline_reported(end + 200.0, bounds);
    assert_eq!(app.timeline.from_end, end + 200.0, "a wheel's move counts");
    assert!(!app.timeline.at_end);
}

/// The newest message gets an animated attachment; returns its picture.
fn animate_the_newest(app: &mut crate::app::App) -> Arc<yapfast_core::chat::Picture> {
    use yapfast_core::chat::{Attachment, Placement};
    let party = super::animated_emoji();
    let shown = party.clone();
    change(app, |state| {
        let mut messages = (*state.messages).clone();
        let newest = messages.len() - 1;
        Arc::make_mut(&mut messages[newest]).attachments = vec![Attachment {
            name: "moves.gif".into(),
            size: None,
            image: true,
            dimensions: Some((64, 64)),
            preview: Some(shown),
            preview_failed: false,
            placement: Placement::Message,
            from_embed: false,
            gif: None,
            spoiler: false,
            video: false,
            audio: false,
            url: None,
            description: None,
        }];
        state.messages = Arc::new(messages);
    });
    app.layout.prefs.animate = crate::layout::Animate::Always;
    party
}

/// The frame `picture`'s player is at after the window is drawn, if it has one.
fn frame_of(app: &crate::app::App, picture: &Arc<yapfast_core::chat::Picture>) -> Option<usize> {
    super::redraw(app);
    let at = Arc::as_ptr(picture) as usize;
    let key = app
        .win
        .pictures
        .players
        .keys()
        .into_iter()
        .find(|key| key.0 == at)?;
    app.win.pictures.players.index(&key)
}

#[test]
fn a_gif_being_read_keeps_playing_while_messages_come_and_a_stale_report_is_heard() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    // A little up from the end: reading, with the newest message still
    // in the rows built.
    scroll_up(&mut app, 60.0);
    assert!(!app.timeline.at_end, "reading");
    let party = animate_the_newest(&mut app);
    let mut before = None;
    for _ in 0..200 {
        before = frame_of(&app, &party).filter(|&frame| frame >= 2);
        if before.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let before = before.expect("the picture plays");
    let (bounds, was) = (app.timeline.place.get(), app.timeline.from_end);
    // Far more messages come than a view holds, so that where the view is
    // taken to be matters; the list's report from before the move that
    // keeps the view on what's read ran is heard in between.
    let new = numbered(&app, 80, 160);
    change(&mut app, |state| {
        let mut messages = (*state.messages).clone();
        messages.extend(new);
        state.messages = Arc::new(messages);
    });
    let _ = app.timeline_reported(was, bounds);
    // The row it plays in is among the rows built, as it was.
    let (first, last) = app.timeline.in_view(crate::sync::MARGIN);
    assert!(
        (first..last).contains(&79),
        "the view is taken to be on rows {first} to {last}, not where it is read"
    );
    let after = frame_of(&app, &party).expect("its row is still built, and it plays on");
    assert!(
        after >= before,
        "it went on from frame {before}, not from the start: frame {after}"
    );
}

#[test]
fn a_view_in_the_room_under_the_last_message_follows_new_ones() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    // Up a few pixels, into the room under the last message, which a
    // touchpad leaves easily.
    scroll_up(&mut app, 5.0);
    assert!(
        app.timeline.at_end && app.timeline.from_end > 0.0,
        "the last message is still all in view"
    );
    let new = numbered(&app, 80, 81);
    change(&mut app, |state| {
        let mut messages = (*state.messages).clone();
        messages.extend(new);
        state.messages = Arc::new(messages);
    });
    assert!(
        app.timeline.at_end && app.timeline.from_end == 0.0,
        "the view went to the end"
    );
}

#[test]
fn sending_while_reading_earlier_messages_goes_to_the_newest() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 80);
    scroll_up(&mut app, 1500.0);
    assert!(!app.timeline.at_end);
    assert!(!shows(&app, "Message number 79"));
    interact(&mut app, |ui| {
        ui.click(Id::new(COMPOSER)).expect("the composer");
        ui.typewrite("back to the present");
        ui.tap_key(keyboard::Key::Named(key::Named::Enter));
    });
    assert!(
        app.timeline.at_end && app.timeline.from_end == 0.0,
        "the view went to the end"
    );
    // The preview's room takes its own history back as it sends.
    assert!(shows(&app, "back to the present"));
    let (_, last) = app.timeline.in_view(0.0);
    assert_eq!(last, app.timeline.messages.len(), "the newest is in view");
}

#[test]
fn messages_the_core_makes_anew_keep_their_text_laid_out() {
    let (mut app, _folder) = preview();
    long_history(&mut app, 40);
    let laid: Vec<_> = app
        .timeline
        .looks
        .iter()
        .map(|look| look.body.clone())
        .collect();
    // As when a name or a role changes: every message anew, one with
    // another author and one with other words.
    change(&mut app, |state| {
        let mut messages: Vec<_> = state
            .messages
            .iter()
            .map(|message| Arc::new((**message).clone()))
            .collect();
        Arc::make_mut(&mut messages[36]).author = "Someone else".into();
        Arc::make_mut(&mut messages[38]).body = "Other words".into();
        state.messages = Arc::new(messages);
    });
    for (index, (look, before)) in app.timeline.looks.iter().zip(&laid).enumerate() {
        assert_eq!(Arc::ptr_eq(&look.body, before), index != 38, "row {index}");
    }
    assert!(shows(&app, "Other words"));
}

#[test]
fn at_midnight_the_message_times_are_worked_out_again() {
    let (mut app, _folder) = preview();
    assert!(
        app.timeline.clocks.day_armed,
        "a timer to midnight while a timeline shows"
    );
    let time = app.timeline.looks[0].time.clone();
    app.timeline.looks[0].time = "as at noon yesterday".into();
    let _ = app.update(Message::Day);
    assert_eq!(app.timeline.looks[0].time, time, "worked out for now");
    assert!(
        app.timeline.clocks.day_armed,
        "and the next midnight's armed"
    );
}

#[test]
fn the_minute_timer_runs_only_while_something_shows_minutes() {
    let (mut app, _folder) = preview();
    // Nothing in the preview shows minutes: no timer.
    app.roster.activity_cards.clear();
    app.timeline.clocks = Default::default();
    let _ = crate::timeline::clocks::arm_clocks(&mut app);
    assert!(!app.timeline.clocks.minute_armed);
    // A call's length in the sidebar does.
    app.timeline.clocks.calls = true;
    let _ = crate::timeline::clocks::arm_clocks(&mut app);
    assert!(app.timeline.clocks.minute_armed);
    // The minute turns; with nothing left to show it, none is armed again.
    app.timeline.clocks.calls = false;
    let _ = app.update(Message::Minute);
    assert!(!app.timeline.clocks.minute_armed);
}

/// Gives the message reading `body` these reactions.
fn react_to(app: &mut crate::app::App, body: &str, reactions: Vec<yapfast_core::chat::Reaction>) {
    change(app, |state| {
        let messages = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                if message.body == body {
                    message.reactions = reactions.clone();
                }
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
}

#[test]
fn a_click_on_a_reaction_adds_to_it_and_another_takes_it_back() {
    use yapfast_core::chat::Reaction;
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let reaction = |count, mine| Reaction {
        key: "wave".into(),
        count,
        mine,
    };
    react_to(&mut app, text, vec![reaction(1, false)]);
    let reactions = |app: &crate::app::App| {
        let state = app.client.state();
        let message = state.messages.iter().find(|message| message.body == text);
        message.expect("the message").reactions.clone()
    };
    // The preview keeps its own messages, which nobody reacted to.
    interact(&mut app, |ui| {
        ui.click("wave").expect("the reaction");
    });
    assert_eq!(reactions(&app), [reaction(1, true)]);
    interact(&mut app, |ui| {
        ui.click("wave").expect("the reaction");
    });
    assert_eq!(reactions(&app), []);
}

#[test]
fn reacting_follows_what_the_channel_allows() {
    use yapfast_core::chat::{Reaction, Reacts};
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    react_to(
        &mut app,
        text,
        vec![Reaction {
            key: "wave".into(),
            count: 5,
            mine: false,
        }],
    );
    // A Discord channel, which says what reacting its permissions leave.
    let allow = |app: &mut crate::app::App, reacts| {
        change(app, |state| {
            state.discord_online = true;
            let open = state.selected.clone();
            for room in &mut state.rooms {
                if Some(&room.id) == open.as_ref() {
                    let room = Arc::make_mut(room);
                    room.network = yapfast_core::network::Network::Discord;
                    room.reacts = reacts;
                }
            }
        });
    };
    let adds = |app: &mut crate::app::App| {
        interact(app, |ui| right_click(ui, text));
        let adds = shows(app, "Add reaction");
        let _ = app.update(Message::Menu(crate::menus::Event::Close));
        adds
    };
    let mine = |app: &crate::app::App| {
        let state = app.client.state();
        let message = state.messages.iter().find(|message| message.body == text);
        message.expect("the message").reactions[0].mine
    };
    allow(&mut app, Reacts::Any);
    assert!(adds(&mut app));
    // Timed out: none, and a click on a reaction does nothing.
    allow(&mut app, Reacts::None);
    assert!(!adds(&mut app));
    interact(&mut app, |ui| {
        let _ = ui.click("wave");
    });
    assert!(!mine(&app));
    // Without Add Reactions: those there already, and no new one.
    allow(&mut app, Reacts::Existing);
    assert!(!adds(&mut app), "no new reaction");
    interact(&mut app, |ui| {
        ui.click("wave").expect("the reaction");
    });
    assert!(mine(&app), "a reaction that's there takes this account's");
}

#[test]
fn many_reactions_go_onto_more_lines() {
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let reactions = |count: usize| {
        (0..count)
            .map(|index| yapfast_core::chat::Reaction {
                key: format!("reaction{index}"),
                count: 1,
                mine: false,
            })
            .collect::<Vec<_>>()
    };
    let places = |app: &mut crate::app::App, keys: [&str; 2]| {
        let mut found = [iced::Point::ORIGIN; 2];
        interact(app, |ui| {
            for (place, key) in found.iter_mut().zip(keys) {
                let chip = ui.find(key).expect("the reaction");
                *place = chip.visible_bounds().expect("in view").position();
            }
        });
        found
    };
    react_to(&mut app, text, reactions(2));
    let [first, second] = places(&mut app, ["reaction0", "reaction1"]);
    assert!(
        second.y == first.y && second.x > first.x,
        "two share a line"
    );
    react_to(&mut app, text, reactions(30));
    let [first, last] = places(&mut app, ["reaction0", "reaction29"]);
    assert!(last.y > first.y, "thirty don't fit one");
    assert!(
        last.x < app.window.width,
        "none runs past the window's edge"
    );
}

#[test]
fn the_typing_dots_hold_still_while_animations_dont_play() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let room = state.selected.clone().expect("an open room");
        state.typing.insert(room, vec!["Quill".into()]);
    });
    // The dots' pixels, now and a moment later.
    let moved = |app: &mut crate::app::App| {
        let mut moved = false;
        interact(app, |ui| {
            let words = ui.find("Quill").expect("the typing line");
            let words = words.visible_bounds().expect("in view");
            let dots = |ui: &mut iced_test::Simulator<'_, Message>| {
                let (width, _, pixels) = drawn(ui);
                let rows = (words.y * 2.0) as usize..((words.y + words.height) * 2.0) as usize;
                let columns = ((words.x - 60.0) * 2.0) as usize..(words.x * 2.0) as usize;
                rows.flat_map(|y| columns.clone().map(move |x| (y * width as usize + x) * 4))
                    .map(|at| pixels[at..at + 4].to_vec())
                    .collect::<Vec<_>>()
            };
            let before = dots(ui);
            // Longer than the dots rest between pulses.
            std::thread::sleep(std::time::Duration::from_millis(400));
            moved = dots(ui) != before;
        });
        moved
    };
    app.layout.prefs.animate = crate::layout::Animate::Always;
    assert!(moved(&mut app), "they pulse in turn");
    app.layout.prefs.animate = crate::layout::Animate::Never;
    assert!(!moved(&mut app));
}

#[test]
fn a_right_click_on_a_link_adds_its_address_to_the_messages_menu() {
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let says = |app: &mut crate::app::App, body: &str| {
        let body = body.to_owned();
        change(app, |state| {
            let messages = state
                .messages
                .iter()
                .map(|message| {
                    let mut message = (**message).clone();
                    if message.author == "Riley" {
                        message.body = body.clone();
                        message.formatted = true;
                    }
                    Arc::new(message)
                })
                .collect();
            state.messages = Arc::new(messages);
        });
    };
    let link_rows = |app: &crate::app::App| {
        let menu = app.win.menu.as_ref().expect("the message's menu");
        let rows = menu.rows.iter().filter(|row| {
            matches!(
                row.act,
                crate::menus::MenuAct::CopyTextLink | crate::menus::MenuAct::OpenTextLink
            )
        });
        rows.map(|row| (row.label.to_string(), row.key.clone()))
            .collect::<Vec<_>>()
    };
    // Plain text: the message's own rows.
    interact(&mut app, |ui| right_click(ui, text));
    assert_eq!(link_rows(&app), []);
    let _ = app.update(Message::Menu(crate::menus::Event::Close));
    // A link that shows other words: where it goes, not what it says.
    says(&mut app, "[example.com](https://elsewhere.example/page)");
    {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let bounds = ui
            .find("example.com")
            .expect("the link")
            .visible_bounds()
            .expect("in view");
        let under = iced::Rectangle::new(
            iced::Point::new(bounds.x, bounds.y + bounds.height * 0.7),
            iced::Size::new(90.0, bounds.height * 0.3 + 2.0),
        );
        assert!(super::hover_draws(
            &mut ui,
            iced::Point::new(bounds.x + 20.0, bounds.center_y()),
            under,
        ));
    }
    // The text fills the row: the link is at its start.
    interact(&mut app, |ui| {
        let piece = ui.find("example.com").expect("the message");
        let piece = piece.visible_bounds().expect("in view");
        ui.point_at(iced::Point::new(piece.x + 20.0, piece.center_y()));
        ui.simulate([
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Right,
            )),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Right,
            )),
        ]);
    });
    let address = "https://elsewhere.example/page".to_owned();
    assert_eq!(
        link_rows(&app),
        [
            ("Copy Link".to_owned(), address.clone()),
            ("Open Link".to_owned(), address),
        ]
    );
    // The next menu, asked for off the link, has none.
    let _ = app.update(Message::Menu(crate::menus::Event::Close));
    interact(&mut app, |ui| {
        right_click(ui, "Nice, let's get a game going.");
    });
    assert_eq!(link_rows(&app), []);
}

#[test]
fn only_a_web_page_has_an_address_to_copy() {
    use crate::menus::web_address;
    let page = "https://example.com/a";
    assert_eq!(web_address(page), Some(page));
    let masked = format!("{}{page}", yapfast_core::links::LEAVE);
    assert_eq!(web_address(&masked), Some(page));
    assert_eq!(web_address("yapfast:user/1"), None);
    assert_eq!(web_address("https://matrix.to/#/@sam:example.org"), None);
    assert_eq!(web_address("file:///etc/passwd"), None);
}

/// Changes the message reading `body` with `alter`.
fn alter(
    app: &mut crate::app::App,
    body: &str,
    alter: impl Fn(&mut yapfast_core::chat::ChatMessage),
) {
    change(app, |state| {
        let messages = state
            .messages
            .iter()
            .map(|message| {
                let mut message = (**message).clone();
                if message.body == body {
                    alter(&mut message);
                }
                Arc::new(message)
            })
            .collect();
        state.messages = Arc::new(messages);
    });
}

#[test]
fn an_apps_answer_still_to_come_says_it_is_thinking_then_that_it_did_not_respond() {
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let now = super::now_ms() / 1000;
    alter(&mut app, text, |message| {
        message.flags |= crate::message::LOADING;
        message.timestamp = now;
    });
    assert!(shows(&app, "Riley is thinking…"));
    assert!(!shows(&app, "The application did not respond"));
    alter(&mut app, text, |message| message.timestamp = now - 16 * 60);
    assert!(shows(&app, "The application did not respond"));
    assert!(!shows(&app, "Riley is thinking…"));
}

/// Where the author line of the message reading `body` names `author`:
/// the name above the body, starting where it starts.
fn author_name(
    ui: &mut iced_test::Simulator<'_, Message>,
    body: &str,
    author: &str,
) -> iced::Rectangle {
    use iced_test::selector::Candidate;
    let body = ui.find(body).expect("the message");
    let body = body.visible_bounds().expect("in view");
    let mut found = None;
    let _ = ui.find(|candidate: Candidate<'_>| {
        if let Candidate::Text {
            content,
            visible_bounds: Some(bounds),
            ..
        } = candidate
            && content == author
            && bounds.y < body.y
            && (bounds.x - body.x).abs() < 4.0
        {
            found = Some(bounds);
        }
        None::<()>
    });
    found.expect("the author's name")
}

/// A right click where the pointer is.
fn right_click_at(ui: &mut iced_test::Simulator<'_, Message>, at: iced::Point) {
    use iced::mouse;
    ui.point_at(at);
    ui.simulate([
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
    ]);
}

#[test]
fn a_right_click_on_an_authors_avatar_or_name_opens_their_menu() {
    use crate::menus::MenuAct;
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let persons = |app: &crate::app::App| {
        let menu = app.win.menu.as_ref().expect("a menu");
        let person = menu
            .rows
            .iter()
            .any(|row| matches!(row.act, MenuAct::Person(_)));
        (person, menu.item.is_some())
    };
    interact(&mut app, |ui| {
        let name = author_name(ui, text, "Riley");
        right_click_at(ui, name.center());
    });
    assert_eq!(
        persons(&app),
        (true, false),
        "Riley's menu, not the message's"
    );
    assert!(shows(&app, "Profile"));
    let _ = app.update(Message::Menu(crate::menus::Event::Close));
    interact(&mut app, |ui| {
        let name = author_name(ui, text, "Riley");
        // The avatar, left of the name and the body.
        let avatar = iced::Point::new(name.x - 16.0 - 20.0, name.y + 18.0);
        right_click_at(ui, avatar);
    });
    assert_eq!(
        persons(&app),
        (true, false),
        "Riley's menu, not the message's"
    );
    let _ = app.update(Message::Menu(crate::menus::Event::Close));
    // The body still opens the message's.
    interact(&mut app, |ui| right_click(ui, text));
    assert_eq!(persons(&app), (false, true));
}

#[test]
fn a_timed_out_author_has_a_clock_before_their_name_while_it_lasts() {
    use iced::Point;
    use iced_test::selector::Candidate;
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    // How far right of the body Riley's name starts on the line above it.
    let indent = |app: &mut crate::app::App| {
        let mut indent = None;
        interact(app, |ui| {
            let body = ui.find(text).expect("the message");
            let body = body.visible_bounds().expect("in view");
            let _ = ui.find(|candidate: Candidate<'_>| {
                if let Candidate::Text {
                    content: "Riley",
                    visible_bounds: Some(bounds),
                    ..
                } = candidate
                    && bounds.y < body.y
                    && body.y - bounds.y < 40.0
                    && bounds.x >= body.x - 4.0
                {
                    indent = Some(bounds.x - body.x);
                }
                None::<()>
            });
        });
        indent.expect("Riley's name above the message")
    };
    assert!(indent(&mut app).abs() < 4.0, "no clock: the name leads");
    // The core sets it only for an account that may time Riley out.
    let now = super::now_ms();
    alter(&mut app, text, |message| {
        message.author_timed_out_until = Some(now + 10 * 60 * 1000);
    });
    let clocked = indent(&mut app);
    assert!(clocked > 14.0, "the clock before the name, {clocked}");
    // Its tooltip says only moderators see it.
    interact(&mut app, |ui| {
        let body = ui.find(text).expect("the message");
        let body = body.visible_bounds().expect("in view");
        // The author line's middle is its gap and half its height above
        // the body; the 32 px tooltip ends 6 px above the clock.
        let clock = Point::new(body.x + 7.0, body.y - 12.0);
        let over = iced::Rectangle::new(
            Point::new(body.x + 20.0, body.y - 55.0),
            iced::Size::new(200.0, 18.0),
        );
        assert!(super::hover_draws(ui, clock, over), "the clock's tooltip");
    });
    // An ended timeout shows no clock, whatever the core last said.
    alter(&mut app, text, |message| {
        message.author_timed_out_until = Some(now - 1000);
    });
    assert!(indent(&mut app).abs() < 4.0, "ended: the name leads again");
}

#[test]
fn who_used_an_apps_command_opens_their_card_and_the_command_is_written_in_the_composer() {
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let sam = app
        .client
        .state()
        .messages
        .iter()
        .find(|message| message.author == "Sam")
        .expect("Sam's message")
        .sender
        .clone();
    alter(&mut app, text, |message| {
        message.used = Some(Box::new(yapfast_core::chat::UsedCommand {
            user: "Sam Carter".into(),
            sender: sam.clone(),
            avatar: None,
            color: None,
            name: "/ping".into(),
            slash: Some("ping".into()),
            target: None,
        }));
    });
    assert!(shows(&app, "used"));
    interact(&mut app, |ui| {
        ui.click("Sam Carter").expect("who used it");
    });
    assert_eq!(
        app.profiles.card.as_ref().map(|card| card.user.clone()),
        Some(sam)
    );
    escape(&mut app);
    assert!(app.profiles.card.is_none());
    interact(&mut app, |ui| {
        ui.click("/ping").expect("the command");
    });
    assert_eq!(app.client.state().draft(), "/ping");
    assert_eq!(app.composer.draft.text(), "/ping");
}

/// Escape, as the window's keys hand it to the app.
fn escape(app: &mut crate::app::App) {
    let _ = app.update(Message::Key(
        keyboard::Key::Named(key::Named::Escape),
        Default::default(),
    ));
}

/// What each button of the hover bar of the message `item` sends, left to
/// right, the bar drawn alone.
fn hover_bar_acts(app: &crate::app::App, item: &str) -> Vec<Message> {
    let index = app
        .timeline
        .messages
        .iter()
        .position(|message| message.item == item)
        .expect("the row");
    let mut acts = Vec::new();
    // Buttons 32 across in the bar's 3 px padding.
    for at in 0..8 {
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(400.0, 40.0),
            crate::message::hover_bar::hover_bar(app.ctx(), index).expect("its bar"),
        );
        ui.point_at(iced::Point::new(3.0 + 16.0 + 32.0 * at as f32, 19.0));
        ui.simulate(iced_test::simulator::click());
        acts.extend(ui.into_messages().filter(|message| {
            !matches!(
                message,
                Message::Timeline(crate::timeline::Event::PointRow(..))
            )
        }));
    }
    acts
}

#[test]
fn shift_on_the_hover_bar_offers_create_thread_where_one_may_start() {
    use crate::menus::{Event, MenuAct};
    use yapfast_core::{
        application::{Action, Navigation},
        yapfast_discord::ready::permission,
    };
    let (mut app, _folder) = super::server::discord_server(
        permission::READ_MESSAGE_HISTORY | permission::CREATE_PUBLIC_THREADS,
        |_, _| {},
    );
    app.client
        .dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.client
        .dispatch(Action::SelectRoom("discord:10:11".into()));
    assert!(app.client.app.can_start_threads());
    let message = |thread| {
        Arc::new(yapfast_core::chat::ChatMessage {
            item: "d:50".into(),
            id: "50".into(),
            author: "Sam".into(),
            body: "Let's talk about it".into(),
            timestamp: 1,
            can_reply: true,
            thread,
            ..Default::default()
        })
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![message(None)]);
    });
    let _ = app.update(Message::Modifiers(keyboard::Modifiers::SHIFT));
    let starts = |app: &crate::app::App| {
        hover_bar_acts(app, "d:50").iter().any(|message| {
            matches!(message, Message::Menu(Event::Act(act, item, _)) if matches!(**act, MenuAct::NewThread) && item == "d:50")
        })
    };
    assert!(starts(&app), "Create Thread under Shift");
    // Not without Shift.
    let _ = app.update(Message::Modifiers(keyboard::Modifiers::empty()));
    assert!(!starts(&app));
    // Nor on a message that has a thread already.
    let _ = app.update(Message::Modifiers(keyboard::Modifiers::SHIFT));
    change(&mut app, |state| {
        state.messages = Arc::new(vec![message(Some(Box::new(
            yapfast_core::chat::ThreadLink {
                room: "discord:10:60".into(),
                name: "About it".into(),
                messages: None,
                archived: false,
                recent: None,
                active_ms: 0,
            },
        )))]);
    });
    assert!(!starts(&app), "the message has its thread");
}

#[test]
fn apps_are_left_out_of_the_menu_of_an_answer_only_this_account_sees_or_still_to_come() {
    use yapfast_core::{
        application::{Action, Navigation},
        chat::{ChatMessage, CommandIndex, Event},
    };
    let general = "discord:10:11";
    let (mut app, _folder) = super::server::discord_server(0, |_, _| {});
    app.client
        .dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.client.dispatch(Action::SelectRoom(general.into()));
    assert_eq!(app.client.state().selected.as_deref(), Some(general));
    let said = |item: &str, flags| {
        Arc::new(ChatMessage {
            item: item.into(),
            author: "Sam".into(),
            body: format!("Message {item}"),
            timestamp: 1,
            can_reply: true,
            flags,
            ..Default::default()
        })
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![
            said("d:1", 0),
            said("d:2", crate::message::EPHEMERAL),
            said("d:3", crate::message::LOADING),
        ]);
    });
    // The room's commands, asked for as a menu opening asks.
    app.client.dispatch(Action::AskAppCommands);
    let notes = CommandIndex::parse(
        &serde_json::json!({
            "applications": [{"id": "8", "name": "Notes", "flags": "0"}],
            "application_commands": [
                {"id": "4", "type": 3, "application_id": "8", "name": "Save note",
                 "description": "", "integration_types": [1], "contexts": [0, 1, 2],
                 "version": "1"}],
        }),
        true,
    );
    app.client.apply(Event::CommandIndex {
        room: general.into(),
        index: Ok(Arc::new(notes)),
    });
    let _ = app.sync();
    let apps = |app: &mut crate::app::App, index| {
        let _ = crate::menus::open_menu(app, index, iced::Point::new(400.0, 300.0));
        let menu = app.win.menu.as_ref().expect("the menu");
        let apps = menu.rows.iter().any(|row| row.label == "Apps");
        let due = menu.apps_due;
        let _ = app.update(Message::Menu(crate::menus::Event::Close));
        (apps, due)
    };
    assert_eq!(apps(&mut app, 0), (true, false));
    assert_eq!(
        apps(&mut app, 1),
        (false, false),
        "only this account sees it"
    );
    assert_eq!(apps(&mut app, 2), (false, false), "still to come");
}

#[test]
fn the_hover_bar_and_tint_stay_while_the_menu_it_opened_is_open() {
    let (mut app, _folder) = preview();
    let row = |app: &crate::app::App, body: &str| {
        app.timeline
            .messages
            .iter()
            .position(|message| message.body == body)
            .expect("the row")
    };
    let text = "Yep. I should be free after dinner.";
    let ours = row(&app, text);
    let other = row(&app, "Nice, let's get a game going.");
    // The corner of our row its bar floats over, by its author line.
    let (list, name) = {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        (timeline_box(&mut ui), author_name(&mut ui, text, "Riley"))
    };
    let corner = iced::Rectangle::new(
        iced::Point::new(list.x + list.width - 16.0 - 120.0, name.y - 12.0),
        iced::Size::new(110.0, 24.0),
    );
    // The row's left edge, left of its avatar and of the menu: its tint.
    let edge = iced::Rectangle::new(
        iced::Point::new(list.x + 2.0, name.y),
        iced::Size::new(10.0, 12.0),
    );
    // A menu opened in the same place, of our message or the other's, with
    // the pointer off both.
    let drawn_at = |app: &mut crate::app::App, index, corner: iced::Rectangle| {
        let _ = crate::menus::open_menu(app, index, iced::Point::new(list.x + 20.0, 60.0));
        assert!(app.pointed.message.is_none());
        let (width, _, pixels) = drawn(&mut iced_test::Simulator::with_size(
            iced::Settings::default(),
            app.shell.frame,
            app.view(),
        ));
        let _ = app.update(Message::Menu(crate::menus::Event::Close));
        let scale = 2.0;
        let rows = (corner.y * scale) as usize..((corner.y + corner.height) * scale) as usize;
        let columns = (corner.x * scale) as usize..((corner.x + corner.width) * scale) as usize;
        rows.flat_map(|y| columns.clone().map(move |x| (y * width as usize + x) * 4))
            .flat_map(|at| pixels[at..at + 4].to_vec())
            .collect::<Vec<u8>>()
    };
    let kept = drawn_at(&mut app, ours, corner);
    let elsewhere = drawn_at(&mut app, other, corner);
    assert_ne!(
        kept, elsewhere,
        "our message's bar shows with its menu open"
    );
    let kept = drawn_at(&mut app, ours, edge);
    let elsewhere = drawn_at(&mut app, other, edge);
    assert_ne!(
        kept, elsewhere,
        "our message keeps its tint with its menu open"
    );
}

#[test]
fn the_message_the_keys_are_on_has_a_marigold_edge() {
    let (mut app, _folder) = preview();
    let _ = crate::timeline::keys::step_into_messages(&mut app);
    let item = app.keyed.clone().expect("stepping");
    let body = app
        .timeline
        .messages
        .last()
        .expect("a message")
        .body
        .clone();
    // Down the row's left side, beside its text.
    let (x, y) = {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let list = timeline_box(&mut ui);
        let text = ui.find(body.as_str()).expect("the newest message");
        (
            list.x + 1.0,
            text.visible_bounds().expect("in view").center_y(),
        )
    };
    let accent = app.theme.accent;
    let at = |app: &crate::app::App| {
        let (width, _, pixels) = drawn(&mut iced_test::Simulator::with_size(
            iced::Settings::default(),
            app.shell.frame,
            app.view(),
        ));
        let at = ((y * 2.0) as usize * width as usize + (x * 2.0) as usize) * 4;
        pixels[at..at + 3].to_vec()
    };
    let near = |pixel: &[u8], color: iced::Color| {
        let [r, g, b, _] = color.into_rgba8();
        pixel.iter().zip([r, g, b]).all(|(a, b)| a.abs_diff(b) <= 8)
    };
    assert!(
        near(&at(&app), accent),
        "the edge, while the keys are on it"
    );
    // Lit by the pointer alone, it has none.
    app.keyed = None;
    assert_eq!(app.pointed.message.as_deref(), Some(&*item));
    assert!(!near(&at(&app), accent));
}

#[test]
fn the_authors_name_is_underlined_under_the_pointer() {
    let (app, _folder) = preview();
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let name = author_name(&mut ui, "Yep. I should be free after dinner.", "Riley");
    let under = iced::Rectangle::new(
        iced::Point::new(name.x, name.y + name.height * 0.7),
        iced::Size::new(name.width, name.height * 0.3 + 2.0),
    );
    assert!(super::hover_draws(&mut ui, name.center(), under));
}

#[test]
fn underlined_text_shows_its_line() {
    let pixels = |body: &str| {
        let (mut app, _folder) = preview();
        change(&mut app, |state| {
            state.messages = Arc::new(vec![Arc::new(yapfast_core::chat::ChatMessage {
                item: "line".into(),
                author: "Alice".into(),
                formatted: true,
                body: body.into(),
                ..Default::default()
            })]);
        });
        // Tall enough for the message under the channel's start.
        let size = iced::Size::new(1120.0, 1100.0);
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), size, app.view());
        assert!(ui.find("words").is_ok());
        drawn(&mut ui).2
    };
    // The same words in the same place: only the line differs.
    assert!(pixels("words") == pixels("words"));
    assert!(pixels("words") != pixels("__words__"));
}

#[test]
fn a_conversation_still_loading_shows_rows_the_shape_of_messages() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.room_ready = false;
        state.messages = Arc::new(Vec::new());
    });
    assert!(!shows(&app, "Loading conversation..."));
    // Down the middle of the faces, the column of the timeline's left
    // edge, a face's bone: 40 px of the ground they're drawn in.
    let x = app.ctx().lane_place(0).0.left + 16.0 + 20.0;
    let (width, height, pixels) = drawn(&mut iced_test::Simulator::with_size(
        iced::Settings::default(),
        app.shell.frame,
        app.view(),
    ));
    let [r, g, b, _] = app.theme.raised.into_rgba8();
    let column = (x * 2.0) as usize;
    let (mut run, mut longest) = (0, 0);
    for y in 0..height as usize {
        let at = (y * width as usize + column) * 4;
        let bone = pixels[at..at + 3]
            .iter()
            .zip([r, g, b])
            .all(|(a, b)| a.abs_diff(b) <= 4);
        run = if bone { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    // Twice its size, as the simulator draws.
    assert!(longest >= 76, "a face's bone: {longest} px");
}

/// Where the timeline's list is in the window.
fn timeline_box(ui: &mut iced_test::Simulator<'_, Message>) -> iced::Rectangle {
    use iced_test::selector::Candidate;
    ui.find(|candidate: Candidate<'_>| match candidate {
        Candidate::Scrollable {
            id: Some(id),
            visible_bounds: Some(bounds),
            ..
        } if *id == Id::new(crate::timeline::TIMELINE) => Some(bounds),
        _ => None,
    })
    .expect("the timeline")
}

#[test]
fn a_messages_menu_opens_at_the_pointer_under_whatever_is_over_the_list() {
    // The preview's banner is over its timeline.
    let (mut app, _folder) = preview();
    let text = "Yep. I should be free after dinner.";
    let mut pressed = iced::Point::ORIGIN;
    interact(&mut app, |ui| {
        let body = ui.find(text).expect("the message");
        pressed = body.visible_bounds().expect("in view").center();
        right_click(ui, text);
    });
    let menu = app.win.menu.as_ref().expect("the message's menu");
    assert!(
        (menu.at.x - pressed.x).abs() < 1.0 && (menu.at.y - pressed.y).abs() < 1.0,
        "the menu at {:?}, the press at {pressed:?}",
        menu.at
    );
}

#[test]
fn a_press_off_the_messages_takes_the_keys_from_them() {
    let (mut app, _folder) = preview();
    let app_height = app.shell.frame.height;
    let _ = crate::timeline::keys::step_into_messages(&mut app);
    assert!(app.keyed.is_some());
    // A press on a message keeps them there.
    interact(&mut app, |ui| {
        right_click(ui, "Yep. I should be free after dinner.");
    });
    assert!(app.win.menu.is_some(), "the message's menu");
    assert!(app.keyed.is_some(), "a press on the list keeps the keys");
    let _ = app.update(Message::Menu(crate::menus::Event::Close));
    // One on the channel list doesn't.
    interact(&mut app, |ui| {
        ui.click("TEXT CHANNELS").expect("the heading");
    });
    assert!(app.keyed.is_none(), "a press elsewhere takes them");
    // Nor does one on what sends nothing of its own: the window's ground.
    let _ = crate::timeline::keys::step_into_messages(&mut app);
    interact(&mut app, |ui| {
        ui.point_at(iced::Point::new(150.0, app_height - 120.0));
        ui.simulate(iced_test::simulator::click());
    });
    assert!(
        app.keyed.is_none(),
        "a press that sends nothing takes them too"
    );
}

#[test]
fn an_animated_custom_emoji_plays_in_text_and_its_reaction_with_one_player_for_its_places() {
    use yapfast_core::chat::{ChatMessage, CustomEmoji, Picture, Pixels, Reaction};
    let (mut app, _folder) = preview();
    let party = super::animated_emoji();
    let calm = Arc::new(Picture {
        width: 64,
        height: 64,
        rgba: Pixels::new(64, 64, vec![200; 64 * 64 * 4]),
        ..Default::default()
    });
    let emoji = vec![
        CustomEmoji {
            text: ":party:".into(),
            id: "1".into(),
            animated: true,
            usable: true,
            picture: "https://cdn/emojis/1.gif?size=64".into(),
        },
        CustomEmoji {
            text: ":calm:".into(),
            id: "2".into(),
            animated: false,
            usable: true,
            picture: "https://cdn/emojis/2.png?size=64".into(),
        },
    ];
    let message = ChatMessage {
        item: "party".into(),
        author: "Sam".into(),
        body: "Party :party: :party: :party: and :calm:".into(),
        formatted: true,
        emoji: emoji.clone(),
        reactions: vec![
            Reaction {
                key: ":party:".into(),
                count: 2,
                mine: false,
            },
            Reaction {
                key: ":calm:".into(),
                count: 1,
                mine: false,
            },
        ],
        ..Default::default()
    };
    change(&mut app, |state| {
        state
            .pictures
            .insert(emoji[0].picture.clone(), party.clone());
        state
            .pictures
            .insert(emoji[1].picture.clone(), calm.clone());
        state.messages = Arc::new(vec![Arc::new(message)]);
    });
    app.layout.prefs.animate = crate::layout::Animate::Always;
    // The sizes the party plays at, and whether the calm one plays at all.
    let playing = |app: &crate::app::App| {
        super::redraw(app);
        let keys = app.win.pictures.players.keys();
        let at = |picture: &Arc<Picture>| Arc::as_ptr(picture) as usize;
        let mut sizes: Vec<(u32, u32)> = keys
            .iter()
            .filter(|key| key.0 == at(&party))
            .map(|key| (key.1, key.2))
            .collect();
        sizes.sort_unstable();
        (sizes, keys.iter().any(|key| key.0 == at(&calm)))
    };
    let (sizes, calm_plays) = playing(&app);
    // The text's three share one player; the chip, smaller, has its own.
    assert_eq!(sizes.len(), 2, "the text's and the chip's: {sizes:?}");
    assert!(sizes[0].0 < sizes[1].0, "the chip's is the smaller");
    assert!(!calm_plays, "a still emoji has no player");
    // Animate's Never holds them still, and their players go.
    app.layout.prefs.animate = crate::layout::Animate::Never;
    assert_eq!(playing(&app), (Vec::new(), false));
    app.layout.prefs.animate = crate::layout::Animate::Always;
    assert_eq!(playing(&app).0.len(), 2, "playing again");
    // Far above the newest once many more come, its row isn't built, and
    // its players go.
    change(&mut app, |state| {
        let mut messages = (*state.messages).clone();
        messages.extend((0..80).map(|index| {
            Arc::new(ChatMessage {
                item: format!("more-{index}"),
                author: "Sam".into(),
                body: format!("Message number {index}"),
                ..Default::default()
            })
        }));
        state.messages = Arc::new(messages);
    });
    assert_eq!(playing(&app), (Vec::new(), false));
}

fn reply_quote() -> (crate::app::App, tempfile::TempDir) {
    use yapfast_core::chat::{ChatMessage, Reply};

    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.messages = Arc::new(vec![
            Arc::new(ChatMessage {
                item: "original".into(),
                author: "Sam".into(),
                body: "Original message".into(),
                ..Default::default()
            }),
            Arc::new(ChatMessage {
                item: "answer".into(),
                author: "Alex".into(),
                body: "Answer".into(),
                reply: Some(Reply {
                    item: Some("original".into()),
                    author: "Sam".into(),
                    body: "Quoted original".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        ]);
    });
    (app, _folder)
}

#[test]
fn pressing_a_reply_quote_jumps_to_its_original_message() {
    let (mut app, _folder) = reply_quote();
    interact(&mut app, |ui| {
        let quote = starting(ui, "Quoted original").expect("the reply quote");
        ui.point_at(quote);
        ui.simulate([iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Left,
        ))]);
    });
    assert_eq!(
        app.client
            .state()
            .jump
            .as_ref()
            .map(|(item, _)| item.as_str()),
        Some("original")
    );
}

#[test]
fn a_reply_quote_owns_the_mouse_release_and_accepts_only_completed_taps() {
    use iced::{Event, event::Status, mouse, touch};

    let (mut app, _folder) = reply_quote();
    interact(&mut app, |ui| {
        let quote = starting(ui, "Quoted original").expect("the reply quote");
        ui.point_at(quote);
        let id = touch::Finger(0);
        let press = Event::Touch(touch::Event::FingerPressed {
            id,
            position: quote,
        });
        ui.simulate([
            press.clone(),
            Event::Touch(touch::Event::FingerLost {
                id,
                position: quote,
            }),
            press,
        ]);
        ui.point_at(iced::Point::ORIGIN);
        ui.simulate([Event::Touch(touch::Event::FingerLifted {
            id,
            position: iced::Point::ORIGIN,
        })]);
    });
    assert!(app.client.state().jump.is_none());
    interact(&mut app, |ui| {
        let position = starting(ui, "Quoted original").expect("the reply quote");
        ui.point_at(position);
        let id = touch::Finger(0);
        ui.simulate([
            Event::Touch(touch::Event::FingerPressed { id, position }),
            Event::Touch(touch::Event::FingerLifted { id, position }),
        ]);
    });
    assert!(app.client.state().jump.is_some());
    let (mut app, _folder) = reply_quote();
    interact(&mut app, |ui| {
        let quote = starting(ui, "Quoted original").expect("the reply quote");
        ui.point_at(quote);
        let left = mouse::Button::Left;
        assert_eq!(
            ui.simulate([
                Event::Mouse(mouse::Event::ButtonPressed(left)),
                Event::Mouse(mouse::Event::ButtonReleased(left)),
            ]),
            [Status::Captured, Status::Captured],
            "a plugin listening for row clicks must not hear a reply link"
        );
    });
}

#[test]
fn reply_quotes_render_static_and_animated_custom_emoji_and_fall_back_until_loaded() {
    use iced::Settings;
    use iced_test::{Simulator, selector::Candidate};
    use yapfast_core::chat::{ChatMessage, CustomEmoji, Picture, Pixels, Reply};

    let (mut app, _folder) = preview();
    let party = super::animated_emoji();
    // Bright magenta static emoji so rendered pixels differ unmistakably from background.
    let calm_rgba: Vec<u8> = [255u8, 0, 255, 255].repeat(64 * 64);
    let calm = Arc::new(Picture {
        width: 64,
        height: 64,
        rgba: Pixels::new(64, 64, calm_rgba),
        ..Default::default()
    });
    let emoji = vec![
        CustomEmoji {
            text: ":AMkiss:".into(),
            id: "1".into(),
            animated: false,
            usable: true,
            picture: "https://cdn/emojis/1.png?size=64".into(),
        },
        CustomEmoji {
            text: ":party:".into(),
            id: "2".into(),
            animated: true,
            usable: true,
            picture: "https://cdn/emojis/2.gif?size=64".into(),
        },
    ];
    let message = ChatMessage {
        item: "reply-target".into(),
        author: "Kitty".into(),
        body: "Looking at that reply".into(),
        reply: Some(Reply {
            author: "desu".into(),
            body: "hi :AMkiss: and :party:!".into(),
            emoji: emoji.clone(),
            item: Some("orig".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(message)]);
    });

    // Until the emoji pictures arrive, the quote falls back cleanly to `:name:` text.
    assert!(
        shows(&app, "hi :AMkiss: and :party:!"),
        "falls back to :name: text before pictures arrive"
    );

    // Once pictures arrive, the quote replaces `:name:` with inline emoji pictures
    // and requests the animated player at the compact reply size.
    change(&mut app, |state| {
        state
            .pictures
            .insert(emoji[0].picture.clone(), calm.clone());
        state
            .pictures
            .insert(emoji[1].picture.clone(), party.clone());
    });
    assert!(
        !shows(&app, "hi :AMkiss: and :party:!"),
        "literal :name: replaced once emoji pictures load"
    );
    assert!(
        shows(&app, "hi \u{2003} and \u{2003}!"),
        "inline emoji placeholders stay on one line with surrounding text"
    );
    app.layout.prefs.animate = crate::layout::Animate::Always;
    super::redraw(&app);
    let keys = app.win.pictures.players.keys();
    let party_at = Arc::as_ptr(&party) as usize;
    let calm_at = Arc::as_ptr(&calm) as usize;
    let party_sizes: Vec<(u32, u32)> = keys
        .iter()
        .filter(|key| key.0 == party_at)
        .map(|key| (key.1, key.2))
        .collect();
    assert_eq!(party_sizes, vec![(16, 16)]);
    assert!(
        !keys.iter().any(|key| key.0 == calm_at),
        "static reply emoji has no player"
    );

    // Single-line layout stays within HEADER_LINE (22px) even with emojis and long text,
    // and draws the emoji image in both dark and light themes.
    for theme_cmd in [None, Some("theme sakura")] {
        if let Some(cmd) = theme_cmd {
            let _ = app.update(Message::Control(cmd.into()));
        }
        let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
        let reply_bounds = ui
            .find(|candidate: Candidate<'_>| match candidate {
                Candidate::Text {
                    content: "hi \u{2003} and \u{2003}!",
                    visible_bounds: Some(bounds),
                    ..
                } => Some(bounds),
                _ => None,
            })
            .expect("reply text bounds");
        assert!(
            reply_bounds.height <= 22.0,
            "reply quote stays single-line within HEADER_LINE: {}",
            reply_bounds.height
        );
        let (width, height, rgba) = drawn(&mut ui);
        let scale = 2.0;
        let rx0 = (reply_bounds.x * scale) as usize;
        let ry0 = (reply_bounds.y * scale) as usize;
        let rx1 = ((reply_bounds.x + reply_bounds.width) * scale).ceil() as usize;
        let ry1 = ((reply_bounds.y + reply_bounds.height) * scale).ceil() as usize;
        let has_magenta = (ry0..ry1.min(height as usize)).any(|y| {
            (rx0..rx1.min(width as usize)).any(|x| {
                let at = (y * width as usize + x) * 4;
                rgba[at] > 200 && rgba[at + 1] < 40 && rgba[at + 2] > 160
            })
        });
        assert!(
            has_magenta,
            "static reply emoji renders its pixels in theme {}",
            app.theme.id
        );
    }

    // Replying to a message with custom emoji also renders in the composer reply bar.
    let _ = app.update(Message::Control("theme bonfire".into()));
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "original-with-emoji".into(),
            author: "desu".into(),
            body: "hey :AMkiss:".into(),
            formatted: true,
            emoji: vec![emoji[0].clone()],
            can_reply: true,
            ..Default::default()
        })]);
    });
    interact(&mut app, |ui| right_click(ui, "hey \u{2003}"));
    interact(&mut app, |ui| {
        ui.click("Reply").expect("Reply");
    });
    assert!(
        shows(&app, "Replying to desu: hey \u{2003}"),
        "composer reply bar renders inline custom emoji placeholder"
    );
}

/// Draws the window and applies what it reports, twice: the list's size
/// comes as it's laid out, then the view built with it.
fn settle(app: &mut crate::app::App) {
    for _ in 0..2 {
        interact(app, |ui| {
            ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            ))]);
        });
    }
}

/// How far the short history's last message ends above the list's foot,
/// where the composer starts, and the list's height as the app holds it
/// against the list's own.
fn short_history_gap(app: &mut crate::app::App) -> (f32, f32, f32) {
    settle(app);
    let text = "This is the local preview. Pick a conversation on the left, or send a message below to try it out.";
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let list = timeline_box(&mut ui);
    let last = ui
        .find(text)
        .expect("the last message")
        .visible_bounds()
        .expect("in view");
    (
        list.y + list.height - (last.y + last.height),
        app.timeline.height,
        list.height,
    )
}

#[test]
fn a_short_history_sits_on_the_composer_whatever_changes_the_lists_height() {
    let (mut app, _folder) = preview();
    let check = |app: &mut crate::app::App, after: &str| {
        let (gap, held, real) = short_history_gap(app);
        assert!(
            (held - real).abs() < 1.0,
            "after {after}: the list held as {held} px tall, but it's {real} px"
        );
        // The last row's own room under it (its tail and padding), no more.
        assert!(
            gap < 48.0,
            "after {after}: {gap} px between the history and the composer"
        );
    };
    check(&mut app, "starting");
    // The window grows, then shrinks.
    let frame = app.shell.frame;
    app.shell.frame = iced::Size::new(frame.width, frame.height + 240.0);
    check(&mut app, "the window growing");
    app.shell.frame = iced::Size::new(frame.width, frame.height - 120.0);
    check(&mut app, "the window shrinking");
    app.shell.frame = frame;
    check(&mut app, "the window back");
    // Zoom in and back.
    let _ = app.update(Message::Shell(crate::shell::Event::Zoom(
        keyboard::Key::Character("=".into()),
        key::Physical::Code(key::Code::Equal),
    )));
    check(&mut app, "zooming in");
    let _ = app.update(Message::Shell(crate::shell::Event::Zoom(
        keyboard::Key::Character("0".into()),
        key::Physical::Code(key::Code::Digit0),
    )));
    check(&mut app, "zooming back");
    // The member list hidden and shown.
    app.layout.members_hidden = true;
    check(&mut app, "hiding the member list");
    app.layout.members_hidden = false;
    check(&mut app, "showing the member list");
    // The composer growing by lines, and back.
    interact(&mut app, |ui| {
        let _ = ui.click(Id::new(COMPOSER));
        let _ = ui.typewrite("one");
        for line in ["two", "three", "four"] {
            ui.simulate([iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Enter),
                modified_key: keyboard::Key::Named(key::Named::Enter),
                physical_key: key::Physical::Code(key::Code::Enter),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::SHIFT,
                text: Some("\n".into()),
                repeat: false,
            })]);
            let _ = ui.typewrite(line);
        }
    });
    check(&mut app, "the composer growing");
}

/// The bounds of the last text reading `text`, even if clipped.
fn last_text_bounds(ui: &mut iced_test::Simulator<'_, Message>, text: &str) -> iced::Rectangle {
    let mut found = None;
    let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
        if let iced_test::selector::Candidate::Text {
            content, bounds, ..
        } = candidate
            && content == text
        {
            found = Some(bounds);
        }
        None::<()>
    });
    found.unwrap_or_else(|| panic!("{text:?} isn't in view"))
}

#[test]
fn a_threads_card_shows_its_count_and_newest_message_as_discords_does() {
    use yapfast_core::chat::{ChatMessage, RecentMessage, ThreadLink, ThreadPerson};
    let (mut app, _folder) = preview();
    let day_ago = app.minute * 1000 - 86_400_000 - 60_000;
    let message_named = |name: &str, messages, recent| {
        Arc::new(ChatMessage {
            item: "d:50".into(),
            id: "50".into(),
            author: "Sam".into(),
            body: "Let's talk about it".into(),
            timestamp: 1,
            thread: Some(Box::new(ThreadLink {
                room: "discord:10:1300000000000000000".into(),
                name: name.into(),
                messages,
                archived: false,
                recent,
                active_ms: day_ago,
            })),
            ..Default::default()
        })
    };
    let message = |messages, recent| message_named("About it", messages, recent);
    let recent = RecentMessage {
        author: ThreadPerson {
            name: "David".into(),
            ..Default::default()
        },
        tag: None,
        text: "yeah, I take it".into(),
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![message(Some(1), Some(recent.clone()))]);
    });
    for words in [
        "About it",
        "1 Message \u{203a}",
        "David",
        "yeah, I take it",
        "1d ago",
    ] {
        assert!(shows(&app, words), "{words:?} on the card");
    }
    // Before its first message, Discord's words for it.
    change(&mut app, |state| {
        state.messages = Arc::new(vec![message(Some(0), None)]);
    });
    assert!(shows(&app, "See Thread \u{203a}"));
    assert!(shows(&app, "There are no messages in this thread yet."));
    assert!(!shows(&app, "1d ago"));
    // A long name gives way to the count, on a card 480 wide at most.
    change(&mut app, |state| {
        let name = "Official Claude Code Extension on Cursor ".repeat(4);
        state.messages = Arc::new(vec![message_named(&name, Some(1), Some(recent))]);
    });
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let left = last_text_bounds(&mut ui, "Let's talk about it").x;
    let count = last_text_bounds(&mut ui, "1 Message \u{203a}");
    assert!(
        count.x + count.width <= left + 480.0 + 0.5,
        "{count:?} past the card's 480 from {left}"
    );
}

#[test]
fn a_threads_card_keeps_its_timestamp_inside_its_bounds_and_hitbox() {
    use yapfast_core::chat::{ChatMessage, RecentMessage, ServerTag, ThreadLink, ThreadPerson};
    let (mut app, _folder) = preview();
    let day_ago = app.minute * 1000 - 86_400_000 - 60_000;
    let recent = RecentMessage {
        author: ThreadPerson {
            name: "David".into(),
            ..Default::default()
        },
        tag: Some(ServerTag {
            text: "YAP".into(),
            badge: None,
            guild: None,
        }),
        text: "a long newest message preview in this thread ".repeat(6),
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "d:50".into(),
            id: "50".into(),
            author: "Sam".into(),
            body: "Let's talk about it".into(),
            timestamp: 1,
            thread: Some(Box::new(ThreadLink {
                room: "discord:10:1300000000000000000".into(),
                name: "About it".into(),
                messages: Some(1),
                archived: false,
                recent: Some(recent),
                active_ms: day_ago,
            })),
            ..Default::default()
        })]);
    });
    settle(&mut app);
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let left = last_text_bounds(&mut ui, "Let's talk about it").x;
    let ago = ui
        .find("1d ago")
        .expect("timestamp in view")
        .visible_bounds()
        .expect("timestamp visible");
    assert!(
        ago.x + ago.width <= left + 480.0 + 0.5,
        "{ago:?} past the card's 480 from {left}"
    );
    let away = iced::Point::new(1.0, 1.0);
    ui.point_at(away);
    ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
        position: away,
    })]);
    let at = ago.center();
    ui.point_at(at);
    ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
        position: at,
    })]);
    ui.simulate(click());
    let messages: Vec<Message> = ui.into_messages().collect();
    assert!(
        messages.iter().any(|message| matches!(
            message,
            Message::Timeline(crate::timeline::Event::PointThread(item, true))
                if item.as_ref() == "d:50"
        )),
        "hovering {ago:?} did not enter the thread card"
    );
    assert!(
        messages.iter().any(|message| matches!(
            message,
            Message::Thread(crate::thread::Event::Open(room))
                if room == "discord:10:1300000000000000000"
        )),
        "clicking {ago:?} did not open the thread"
    );
}

#[test]
fn ctrl_c_copies_the_command_selected_in_an_embed_field() {
    use iced::mouse::{Button, Event as Mouse};
    use yapfast_core::chat::{ChatMessage, Embed, EmbedField};

    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "bot-card".into(),
            author: "Bot".into(),
            embeds: vec![Embed {
                description: "How to use the bot".into(),
                fields: vec![EmbedField {
                    name: "Command".into(),
                    value: "`/ping`".into(),
                    inline: false,
                }],
                ..Embed::default()
            }],
            ..ChatMessage::default()
        })]);
    });

    interact(&mut app, |ui| {
        let bounds = ui
            .find("/ping")
            .expect("command in the embed")
            .visible_bounds()
            .expect("command in view");
        ui.point_at(iced::Point::new(bounds.x + 6.0, bounds.center_y()));
        ui.simulate((0..3).flat_map(|_| {
            [
                iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)),
                iced::Event::Mouse(Mouse::ButtonReleased(Button::Left)),
            ]
        }));
    });
    interact(&mut app, |ui| {
        ui.simulate([iced::Event::Mouse(Mouse::ButtonReleased(Button::Left))]);
    });
    assert_eq!(
        crate::timeline::selection::copied_selection(&app).as_deref(),
        Some("/ping")
    );
    let copy = app.update(Message::Pressed(
        keyboard::Key::Character("c".into()),
        keyboard::Modifiers::CTRL,
        keyboard::key::Physical::Code(keyboard::key::Code::KeyC),
        None,
    ));
    assert_eq!(super::clipboard_writes(copy), ["/ping"]);
}

#[test]
fn dragging_an_inline_embed_field_stays_in_its_column() {
    use iced::mouse::{Button, Event as Mouse};
    use yapfast_core::chat::{ChatMessage, Embed, EmbedField};

    let (mut app, _folder) = preview();
    let field = |name: &str, value: &str| EmbedField {
        name: name.into(),
        value: value.into(),
        inline: true,
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "inline-fields".into(),
            author: "Bot".into(),
            embeds: vec![Embed {
                description: "Server status".into(),
                fields: vec![
                    field("Uptime", "99.98%"),
                    field("Players", "42"),
                    field("Region", "Europe"),
                ],
                ..Embed::default()
            }],
            ..ChatMessage::default()
        })]);
    });

    interact(&mut app, |ui| {
        let bounds = ui.find("99.98%").unwrap().visible_bounds().unwrap();
        ui.point_at(iced::Point::new(bounds.x + 1.0, bounds.center_y()));
        ui.simulate([iced::Event::Mouse(Mouse::ButtonPressed(Button::Left))]);
    });
    interact(&mut app, |ui| {
        let bounds = ui.find("99.98%").unwrap().visible_bounds().unwrap();
        let position = iced::Point::new(
            bounds.x + 60.0_f32.min(bounds.width - 1.0),
            bounds.center_y(),
        );
        ui.point_at(position);
        ui.simulate([iced::Event::Mouse(Mouse::CursorMoved { position })]);
    });
    assert_eq!(
        crate::timeline::selection::copied_selection(&app).as_deref(),
        Some("99.98%")
    );
}
#[test]
fn nested_card_text_has_distinct_selection_parts() {
    use iced::mouse::{Button, Event as Mouse};
    use yapfast_core::chat::{Card, CardRow, ChatMessage};

    let (mut app, _folder) = preview();
    let card = |text: &str| Card {
        framed: true,
        rows: vec![CardRow::Text {
            text: text.into(),
            beside: None,
        }],
        ..Card::default()
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "nested-cards".into(),
            author: "Bot".into(),
            cards: vec![card("First card"), card("Second card")],
            ..ChatMessage::default()
        })]);
    });

    let mut parts = Vec::new();
    for words in ["First card", "Second card"] {
        interact(&mut app, |ui| {
            let bounds = ui.find(words).unwrap().visible_bounds().unwrap();
            ui.point_at(iced::Point::new(bounds.x + 6.0, bounds.center_y()));
            ui.simulate([iced::Event::Mouse(Mouse::ButtonPressed(Button::Left))]);
        });
        parts.push(crate::timeline::lanes(&app).marks().unwrap().0.part);
        interact(&mut app, |ui| {
            ui.simulate([iced::Event::Mouse(Mouse::ButtonReleased(Button::Left))]);
        });
    }
    assert!(parts[0] < parts[1]);
}
#[test]
fn a_removable_embeds_description_can_be_wider_than_its_title() {
    let (mut app, _folder) = preview();
    let description = "A modern Rust-based DAW and plugins for recording, MIDI editing, \
                       automation, and music production. Open source, transparent, and community-driven.";
    change(&mut app, |state| {
        state.messages = Arc::new(vec![Arc::new(yapfast_core::chat::ChatMessage {
            item: "card".into(),
            author: "Sam".into(),
            body: "https://maolan.rs/".into(),
            can_suppress_embeds: true,
            embeds: vec![yapfast_core::chat::Embed {
                provider: "Maolan".into(),
                title: "Maolan".into(),
                url: "https://maolan.rs/".into(),
                description: description.into(),
                ..Default::default()
            }],
            ..Default::default()
        })]);
    });
    interact(&mut app, |ui| {
        let bounds = ui.find(description).expect("description").bounds();
        assert!(bounds.width > 250.0 && bounds.height < 120.0, "{bounds:?}");
    });
}

/// A link's card in a packaged theme is at most as wide as Discord's, the
/// theme's ground under it included: the ground stops at the card's edge
/// rather than running on to the timeline's right.
#[test]
fn a_cards_ground_in_a_packaged_theme_stops_at_the_cards_edge() {
    let (mut app, _folder) = themed_messages(serde_json::json!({}));
    assert!(app.theme.packaged());
    // A wide window, whose timeline is far wider than a card.
    app.shell.frame.width = 1600.0;
    crate::window_bar::fit_window(&mut app);
    change(&mut app, |state| {
        let mut message = (**state.messages.last().expect("a message")).clone();
        message.id = "card".into();
        message.item = "card".into();
        message.body = "Look at this".into();
        message.reply = None;
        message.reactions = Vec::new();
        message.attachments = Vec::new();
        message.embeds = vec![yapfast_core::chat::Embed {
            provider: "Example".into(),
            title: "Trip notes".into(),
            url: "https://example.com/notes".into(),
            ..Default::default()
        }];
        let mut messages = (*state.messages).clone();
        messages.push(Arc::new(message));
        state.messages = Arc::new(messages);
    });
    let frame = app.shell.frame;
    let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), frame, app.view());
    let bounds = |ui: &mut iced_test::Simulator<'_, Message>, text: &str| {
        ui.find(text)
            .expect(text)
            .visible_bounds()
            .expect("in view")
    };
    let title = bounds(&mut ui, "Trip notes");
    let said = bounds(&mut ui, "Look at this");
    // Past the widest a card is, still in the timeline.
    let past = title.x + 432.0 + 40.0;
    assert!(past < crate::conversation::chat_right(&app) - 24.0);
    let (width, _, pixels) = drawn(&mut ui);
    let scale = width as f32 / frame.width;
    let at = |x: f32, y: f32| {
        let i = ((y * scale) as usize * width as usize + (x * scale) as usize) * 4;
        pixels[i..i + 3].to_vec()
    };
    assert_eq!(
        at(past, title.center_y()),
        at(past, said.center_y()),
        "beside the card, the chat's ground, as beside the message's text"
    );
}

#[test]
fn a_follow_up_messages_clock_with_seconds_stays_clear_of_its_text() {
    use yapfast_core::chat::ChatMessage;
    let (mut app, _folder) = preview();
    app.layout.prefs.clock_seconds = true;
    let said = |item: &str, timestamp: u64| {
        Arc::new(ChatMessage {
            item: item.into(),
            author: "Sam".into(),
            sender: "7".into(),
            body: format!("Then this one, {item}"),
            timestamp,
            ..Default::default()
        })
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![said("i0", 1_790_000_000), said("i1", 1_790_000_045)]);
    });
    app.pointed.message = Some("i1".into());
    let time = app.timeline.looks.last().expect("a message").time.clone();
    let clock = time
        .split_whitespace()
        .find(|word| word.matches(':').count() == 2)
        .unwrap_or_else(|| panic!("seconds in {time:?}"))
        .to_owned();
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let found = |ui: &mut iced_test::Simulator<'_, Message>, text: &str| {
        ui.find(text)
            .unwrap_or_else(|_| panic!("{text:?} isn't there"))
            .visible_bounds()
            .expect("in view")
    };
    let clock = found(&mut ui, &clock);
    let body = found(&mut ui, "Then this one, i1");
    let (width, _, rgba) = drawn(&mut ui);
    let scale = width as f32 / app.shell.frame.width;
    let pixel = |x: f32, y: f32| {
        let at = (((y * scale) as u32 * width + (x * scale) as u32) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    };
    // Ink: a pixel far from the one just over the clock, in its column.
    let inked = |from: f32, to: f32| {
        let mut count = 0;
        let mut x = from;
        while x < to {
            let ground = pixel(x, clock.y - 1.0);
            let mut y = clock.y;
            while y < clock.y + clock.height {
                let here = pixel(x, y);
                let off: i32 = (0..3)
                    .map(|c| (i32::from(here[c]) - i32::from(ground[c])).abs())
                    .sum();
                count += usize::from(off > 60);
                y += 0.5;
            }
            x += 0.5;
        }
        count
    };
    assert!(
        inked(clock.x - 24.0, clock.x + clock.width) > 0,
        "the clock shows"
    );
    // Between the avatar's edge and the text: nothing.
    assert_eq!(
        inked(clock.x + clock.width + 2.0, body.x - 2.0),
        0,
        "the clock {clock:?} runs into the text at {body:?}"
    );
}

#[test]
fn a_nitro_avatar_plays_while_any_message_of_its_group_is_pointed_at() {
    use yapfast_core::chat::ChatMessage;
    let (mut app, _folder) = preview();
    let still = "https://cdn.discordapp.com/avatars/7/a_sam.png?size=128";
    let gif = "https://cdn.discordapp.com/avatars/7/a_sam.gif?size=128";
    let party = super::animated_emoji();
    let said = |item: &str, timestamp: u64| {
        Arc::new(ChatMessage {
            item: item.into(),
            author: "Sam".into(),
            sender: "7".into(),
            avatar: Some(still.into()),
            body: format!("Message {item}"),
            timestamp,
            ..Default::default()
        })
    };
    change(&mut app, |state| {
        state.messages = Arc::new(vec![said("i0", 1_790_000_000), said("i1", 1_790_000_045)]);
        state.pictures.insert(gif.into(), party.clone());
    });
    assert!(
        app.timeline.looks[0].first && !app.timeline.looks[1].first,
        "one group"
    );
    app.layout.prefs.animate = crate::layout::Animate::Always;
    let plays = |app: &crate::app::App| {
        super::redraw(app);
        let at = Arc::as_ptr(&party) as usize;
        app.win
            .pictures
            .players
            .keys()
            .iter()
            .any(|key| key.0 == at)
    };
    let wanted = |app: &crate::app::App| app.pictures_shown(false).iter().any(|url| url == gif);
    assert!(
        !wanted(&app) && !plays(&app),
        "held still and not asked for"
    );
    // The group's second message, under its first's avatar.
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointRow(
        "i1".into(),
        true,
    )));
    assert!(wanted(&app) && plays(&app), "playing for the group");
    let _ = app.update(Message::Timeline(crate::timeline::Event::PointRow(
        "i1".into(),
        false,
    )));
    assert!(!wanted(&app) && !plays(&app), "still again once it's left");
}

/// A grouped message's hover bar floats over its own line: it steps aside
/// while a drag selects, so that line can be selected and seen, and comes
/// back when the button is let go. It stays while its menu is open.
#[test]
fn the_hover_bar_goes_while_a_drag_selects() {
    let (mut app, _folder) = preview();
    let index = app.timeline.messages.len() - 1;
    let item: std::sync::Arc<str> = app.timeline.messages[index].item.as_str().into();
    let aside = |app: &crate::app::App| crate::message::hover_bar::steps_aside(app.ctx(), &item);
    assert!(!aside(&app), "the bar shows");
    let mark = crate::piece::Mark {
        row: index,
        part: crate::piece::FIRST_PART,
        line: 0,
        index: 0,
    };
    let start = || Message::Select(crate::piece::Select::Start(mark, mark, item.clone()));
    let _ = app.update(start());
    assert!(app.timeline.selecting);
    assert!(aside(&app), "gone while the drag selects");
    let _ = app.update(Message::SelectEnd);
    assert!(!aside(&app), "back once it's let go");
    // Its menu open, the bar stays through a drag.
    let _ = crate::menus::open_menu(&mut app, index, iced::Point::new(20.0, 60.0));
    let _ = app.update(start());
    assert!(app.timeline.selecting);
    assert!(!aside(&app), "kept by its menu");
}

/// Discord's Compact display: the text column 5rem in, under no author
/// line, so rows are shorter; Default brings the cozy rows back. A theme
/// that lays messages out its own way keeps its layout.
#[test]
fn compact_display_lays_rows_out_from_its_text_column() {
    let (mut app, _folder) = preview();
    let lane = iced::Size::new(700.0, 600.0);
    let _ = app.update(Message::Timeline(crate::timeline::Event::Viewport(lane)));
    let row = (0..app.timeline.messages.len())
        .find(|row| app.timeline.messages[*row].notice.is_none())
        .expect("a message");
    let cozy_room = crate::message::content_width_of(app.ctx(), row);
    let cozy_height: f32 = app.timeline.heights.iter().sum();
    assert!(!crate::message::compact(app.ctx()));
    display(&mut app, true);
    let ctx = app.ctx();
    assert!(crate::message::compact(ctx));
    let (place, _) = ctx.lane_place(row);
    let left = crate::message::compact_left(ctx.look.theme, &app.timeline.messages[row])
        .expect("a message's text column");
    assert_eq!(
        left,
        16.0 + crate::message::COMPACT_INDENT,
        "Discord's 5rem"
    );
    assert_eq!(
        crate::message::content_width_of(ctx, row),
        place.width - left - crate::timeline::END_PAD
    );
    assert!(crate::message::content_width_of(ctx, row) < cozy_room);
    let compact_height: f32 = app.timeline.heights.iter().sum();
    assert!(
        compact_height < cozy_height,
        "no author lines or group gaps ({compact_height} against {cozy_height})"
    );
    display(&mut app, false);
    assert!(!crate::message::compact(app.ctx()));
    assert_eq!(crate::message::content_width_of(app.ctx(), row), cozy_room);

    let (mut app, _folder) = themed_messages(serde_json::json!({ "messages": "irc" }));
    display(&mut app, true);
    assert!(app.layout.prefs.message_display_compact);
    assert!(
        !crate::message::compact(app.ctx()),
        "the log keeps its layout"
    );
}

/// Chooses Accessibility's Chat Message Display, Compact or Default, and
/// closes Settings.
fn display(app: &mut crate::app::App, compact: bool) {
    use crate::settings::{Event, Section};
    let _ = app.update(crate::app::settings(Event::Open(Section::Accessibility)));
    let _ = app.update(crate::settings::pref_message(
        crate::settings::Pref::CompactDisplay(compact),
    ));
    let _ = app.update(crate::app::settings(Event::Close));
}
