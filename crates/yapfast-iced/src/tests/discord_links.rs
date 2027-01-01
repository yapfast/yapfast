//! Discord channel and message links rendered as pills in the timeline:
//! visual styling, right-click link menu actions, in-app navigation, and
//! re-layout when an unlisted thread room finishes loading.

use std::sync::Arc;

use iced::{Point, Rectangle, Settings, Size, mouse};
use iced_test::{Simulator, selector::Candidate};
use yapfast_core::{application::Action, chat::ChatMessage};
use yapfast_iced_kit::icons::Icon;

use super::{change, clipboard_writes, drawn, interact, server::discord_server};
use crate::{
    app::Message,
    menus::{Event as MenuEvent, MenuAct},
};

const GENERAL_ID: &str = "discord:10:11";
const SERVER_ID: &str = "discord:10";

/// Adds a thread room cloned from `#general` to `state.rooms` and the test
/// server's channel list so `AppState::in_scope` lets the window open it.
fn add_thread(state: &mut yapfast_core::application::AppState, id: &str, name: &str) {
    let mut thread = (**state
        .rooms
        .iter()
        .find(|room| room.id == GENERAL_ID)
        .expect("#general"))
    .clone();
    thread.id = id.into();
    thread.name = name.into();
    thread.parent = Some(GENERAL_ID.into());
    thread.unread = 0;
    thread.mentions = 0;
    state.rooms.push(Arc::new(thread));
    if let Some(server) = state
        .servers
        .iter_mut()
        .map(Arc::make_mut)
        .find(|server| server.id == SERVER_ID)
    {
        server.channels.push(id.into());
    }
}

fn message(item: &str, body: &str) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id: item.into(),
        item: item.into(),
        author: "Alice".into(),
        sender: "discord:1".into(),
        formatted: true,
        body: body.into(),
        timestamp: 1,
        ..Default::default()
    })
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn near_rgb(pixel: &[u8], expected: [u8; 3]) -> bool {
    pixel[..3]
        .iter()
        .zip(expected)
        .all(|(actual, target)| actual.abs_diff(target) <= 4)
}

#[test]
fn thread_message_link_renders_as_pill_jumps_and_copies_original_url() {
    const THREAD_ID: &str = "discord:10:1576196187076304991";
    const THREAD_NAME: &str = "Мл. Офицерская система повышения старшего состава";
    const TRUNCATED: &str = "Мл. Офицерская система повышени...";
    const URL: &str = "https://discord.com/channels/10/1576196187076304991/1588548593122414665";

    let (mut app, _folder) = discord_server(0, |_, _| {});
    app.client.dispatch(Action::Open(GENERAL_ID.into()));
    let _ = app.sync();
    change(&mut app, |state| {
        add_thread(state, THREAD_ID, THREAD_NAME);
        state.room_ready = true;
        state.messages = Arc::new(vec![message("d:1", "4. hello")]);
    });
    assert_eq!(app.timeline.looks.len(), 1);

    let (width, height, before) = {
        let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
        assert!(ui.find("4. hello").is_ok(), "baseline message in view");
        drawn(&mut ui)
    };

    change(&mut app, |state| {
        state.messages = Arc::new(vec![message("d:1", &format!("4. {URL}"))]);
    });
    assert_eq!(app.timeline.looks.len(), 1);

    let laid = &app.timeline.looks[0].body;
    assert_ne!(laid.link_rooms, 0, "resolved Discord link hash recorded");
    let plain = laid.body.plain();
    assert!(plain.contains(TRUNCATED), "truncated label in {plain:?}");
    assert!(plain.contains('\u{203A}'), "message separator in {plain:?}");
    assert!(!plain.contains("https://"), "raw URL replaced in {plain:?}");

    let pills: Vec<_> = laid.body.parts[0]
        .runs
        .iter()
        .filter(|run| run.pill)
        .collect();
    assert_eq!(pills.len(), 3, "icon + label + message icon");
    assert_eq!(pills[0].icon, Some(Icon::Thread));
    assert_eq!(pills[1].icon, None);
    assert_eq!(pills[2].icon, Some(Icon::MessageCircle));
    for run in &pills {
        assert_eq!(run.tip.as_deref(), Some(THREAD_NAME));
        assert_eq!(run.link.as_deref(), Some(URL));
    }

    let (after_width, after_height, after, pill_bounds) = {
        let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
        let mut found = None;
        let _ = ui.find(|candidate: Candidate<'_>| {
            if let Candidate::Text {
                content,
                visible_bounds: Some(bounds),
                ..
            } = candidate
                && content.contains(TRUNCATED)
            {
                found = Some(bounds);
            }
            None::<()>
        });
        let bounds = found.expect("thread message pill in view");
        let (w, h, rgba) = drawn(&mut ui);
        (w, h, rgba, bounds)
    };
    assert_eq!((after_width, after_height), (width, height));

    let area = Rectangle::new(
        Point::new(pill_bounds.x, (pill_bounds.y - 2.0).max(0.0)),
        Size::new(
            (pill_bounds.width + 24.0).min(app.shell.frame.width - pill_bounds.x),
            (pill_bounds.height + 4.0).min(app.shell.frame.height - (pill_bounds.y - 2.0).max(0.0)),
        ),
    );
    let scale = width as f32 / app.shell.frame.width;
    let x0 = ((area.x * scale).floor().max(0.0) as usize).min(width as usize);
    let y0 = ((area.y * scale).floor().max(0.0) as usize).min(height as usize);
    let x1 = (((area.x + area.width) * scale).ceil().max(0.0) as usize).min(width as usize);
    let y1 = (((area.y + area.height) * scale).ceil().max(0.0) as usize).min(height as usize);

    // Sample the rendered backdrop from the empty right end of the baseline
    // row (drawn() snapshots against iced::Theme::Dark rather than app.theme.chat).
    let bg_x = x1.saturating_sub(2).min(width as usize - 1);
    let bg_y = ((y0 + y1) / 2).min(height as usize - 1);
    let bg_offset = (bg_y * width as usize + bg_x) * 4;
    let bg = iced::Color::from_rgb8(
        before[bg_offset],
        before[bg_offset + 1],
        before[bg_offset + 2],
    );
    let fg = app.theme.mention;
    let alpha = 0.16_f32;
    let mix_srgb = |base: f32, tint: f32| {
        ((base * (1.0 - alpha) + tint * alpha).clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let mix_linear = |base: f32, tint: f32| {
        (linear_to_srgb(
            (srgb_to_linear(base) * (1.0 - alpha) + srgb_to_linear(tint) * alpha).clamp(0.0, 1.0),
        )
        .clamp(0.0, 1.0)
            * 255.0)
            .round() as u8
    };
    let expected_srgb = [
        mix_srgb(bg.r, fg.r),
        mix_srgb(bg.g, fg.g),
        mix_srgb(bg.b, fg.b),
    ];
    let expected_linear = [
        mix_linear(bg.r, fg.r),
        mix_linear(bg.g, fg.g),
        mix_linear(bg.b, fg.b),
    ];

    let mut changed = 0usize;
    let mut tinted = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let offset = (y * width as usize + x) * 4;
            let (old_px, new_px) = (&before[offset..offset + 4], &after[offset..offset + 4]);
            if old_px[..3]
                .iter()
                .zip(&new_px[..3])
                .any(|(a, b)| a.abs_diff(*b) > 4)
            {
                changed += 1;
            }
            if near_rgb(new_px, expected_srgb) || near_rgb(new_px, expected_linear) {
                tinted += 1;
            }
        }
    }
    assert!(
        changed > 100,
        "pill rendering differs clearly from baseline: {changed} pixels changed"
    );
    assert!(
        tinted > 500,
        "mention-chip tinted background drawn in row: {tinted} pixels matched (bg={bg:?}, expected_srgb={expected_srgb:?}, expected_linear={expected_linear:?}, bounds={pill_bounds:?})"
    );

    assert!(
        pill_bounds.width > 80.0,
        "pill bounds wide enough to hit its label: {pill_bounds:?}"
    );
    let at = Point::new(pill_bounds.x + 60.0, pill_bounds.center_y());
    interact(&mut app, |ui| {
        ui.point_at(at);
        ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right)),
        ]);
    });
    let (link_rows, copy_index) = {
        let menu = app.win.menu.as_ref().expect("the message's menu");
        let rows: Vec<_> = menu
            .rows
            .iter()
            .filter(|row| matches!(row.act, MenuAct::CopyTextLink | MenuAct::OpenTextLink))
            .map(|row| (row.label.to_string(), row.key.clone()))
            .collect();
        let copy = menu
            .rows
            .iter()
            .position(|row| row.act == MenuAct::CopyTextLink)
            .expect("Copy Link row");
        (rows, copy)
    };
    assert_eq!(
        link_rows,
        [
            ("Copy Link".to_owned(), URL.to_owned()),
            ("Open Link".to_owned(), URL.to_owned()),
        ]
    );
    assert_eq!(
        clipboard_writes(app.update(Message::Menu(MenuEvent::Choose(copy_index)))),
        [URL]
    );
    if app.win.menu.is_some() {
        let _ = app.update(Message::Menu(MenuEvent::Close));
    }

    interact(&mut app, |ui| {
        ui.point_at(at);
        ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
    });
    assert_eq!(app.client.state().selected.as_deref(), Some(THREAD_ID));
}

#[test]
fn unlisted_thread_link_refreshes_when_room_loads() {
    const THREAD_ID: &str = "discord:10:1576196187076304999";
    const THREAD_NAME: &str = "Loaded thread";
    const URL: &str = "https://discord.com/channels/10/1576196187076304999/1588548593122414665";

    let (mut app, _folder) = discord_server(0, |_, _| {});
    app.client.dispatch(Action::Open(GENERAL_ID.into()));
    let _ = app.sync();
    change(&mut app, |state| {
        state.room_ready = true;
        state.messages = Arc::new(vec![message("d:2", &format!("Check {URL}"))]);
    });
    assert_eq!(app.timeline.looks.len(), 1);

    let first_hash = app.timeline.looks[0].body.link_rooms;
    assert_ne!(first_hash, 0, "unlisted link still tracked for refresh");
    assert!(
        app.timeline.looks[0].body.body.plain().contains("unknown"),
        "unlisted link initially renders as unknown"
    );

    change(&mut app, |state| {
        add_thread(state, THREAD_ID, THREAD_NAME);
    });
    assert_eq!(app.timeline.looks.len(), 1);

    let laid = &app.timeline.looks[0].body;
    let plain = laid.body.plain();
    assert!(plain.contains(THREAD_NAME), "updated label in {plain:?}");
    assert!(!plain.contains("unknown"), "unknown replaced in {plain:?}");
    assert_ne!(laid.link_rooms, first_hash, "link hash updated on refresh");
    let first_pill = laid.body.parts[0]
        .runs
        .iter()
        .find(|run| run.pill)
        .expect("pill run after refresh");
    assert_eq!(first_pill.icon, Some(Icon::Thread));
}
