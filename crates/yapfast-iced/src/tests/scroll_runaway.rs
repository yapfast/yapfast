//! One mouse-wheel notch in the timeline of a window wearing an installed
//! theme moved the view on and on, to the start of the channel, in builds
//! with plugins. The window was shown the theme again after every message
//! (`plugins_ui::dress`), and as the theme it held had been touched since (a
//! resize's glass, reduced motion), that laid every row
//! out again at its estimated height; the rows then reported the heights they
//! took, the list moved to keep the row read in place, and that move was the
//! next message. A theme whose rows are estimated exactly (Discord's own
//! layout) never showed it.
//!
//! These tests run the window as iced's runtime does, on the headless
//! renderer: the interface is built with the widgets' state kept between
//! frames, a frame is asked while something asks for one, and the tasks the
//! window returns (the list's moves) run on that interface.

use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{Event, Point, mouse, window};
use iced_runtime::user_interface::{Cache, State, UserInterface};

use super::{long_history, start};
use crate::app::{App, Message};

/// The window's frames, one after another, with no desktop.
pub(super) struct Runtime {
    pub(super) app: App,
    cache: Option<Cache>,
    renderer: iced::Renderer,
    pub(super) pointer: Point,
    clock: Instant,
    frames: usize,
    /// What a task that waits (a glass baked after a resize rests) polls in.
    _tasks: tokio::runtime::Runtime,
}

impl Runtime {
    pub(super) fn new(app: App) -> Self {
        use iced::advanced::renderer::Headless as _;
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::with_name("Fira Sans"),
            iced::Settings::default().default_text_size,
            std::env::var("ICED_TEST_BACKEND").ok().as_deref(),
        ))
        .expect("a headless renderer");
        // Over the list, as the pointer is when someone turns the wheel.
        let pointer = Point::new(
            crate::rail::WIDTH + crate::sidebar::WIDTH + 200.0,
            app.window.height / 2.0,
        );
        Self {
            app,
            cache: None,
            renderer,
            pointer,
            clock: Instant::now(),
            frames: 0,
            _tasks: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime for the tasks"),
        }
    }

    /// Runs what a task asks of the interface (the list's moves) and gathers
    /// the messages it answers with.
    fn run(&mut self, task: iced::Task<Message>, queue: &mut VecDeque<Message>) {
        use iced::futures::StreamExt;
        let Some(mut actions) = iced_runtime::task::into_stream(task) else {
            return;
        };
        let _in = self._tasks.enter();
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        while let std::task::Poll::Ready(Some(action)) = actions.poll_next_unpin(&mut cx) {
            match action {
                iced_runtime::Action::Output(message) => queue.push_back(message),
                iced_runtime::Action::Widget(operation) => {
                    let mut next = Some(operation);
                    while let Some(mut operation) = next.take() {
                        let mut ui = UserInterface::build(
                            self.app.view(),
                            self.app.shell.frame,
                            self.cache.take().unwrap_or_default(),
                            &mut self.renderer,
                        );
                        ui.operate(&self.renderer, operation.as_mut());
                        self.cache = Some(ui.into_cache());
                        if let iced::advanced::widget::operation::Outcome::Chain(more) =
                            operation.finish()
                        {
                            next = Some(more);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Applies one message and what it asks.
    pub(super) fn apply(&mut self, message: Message) {
        let mut queue = VecDeque::from([message]);
        let mut handled = 0;
        while let Some(message) = queue.pop_front() {
            handled += 1;
            assert!(handled < 10_000, "messages answer messages without end");
            let task = self.app.update(message);
            self.app.finish_headless_theme_capture();
            self.run(task, &mut queue);
        }
    }

    /// One frame, 16 ms after the last. Keep the messages so a test can
    /// deliver a viewport report after the window has changed lists.
    pub(super) fn redraw(&mut self, mut events: Vec<Event>) -> (bool, Vec<Message>) {
        self.clock += Duration::from_millis(16);
        events.push(Event::Window(window::Event::RedrawRequested(self.clock)));
        let mut messages = Vec::new();
        let mut ui = UserInterface::build(
            self.app.view(),
            self.app.shell.frame,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let (state, _) = ui.update(
            &events,
            mouse::Cursor::Available(self.pointer),
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        self.frames += 1;
        let again = !matches!(
            state,
            State::Updated {
                redraw_request: window::RedrawRequest::Wait,
                ..
            }
        );
        (again, messages)
    }

    /// Whether the frame leaves something to do: a redraw asked for, or messages.
    pub(super) fn frame(&mut self, events: Vec<Event>) -> bool {
        let (redraw, messages) = self.redraw(events);
        let again = redraw || !messages.is_empty();
        for message in messages {
            self.apply(message);
        }
        again
    }

    /// Frames until nothing asks for another, at most `most`; how many ran.
    fn settle(&mut self, most: usize) -> usize {
        let mut ran = 0;
        while ran < most {
            ran += 1;
            if !self.frame(Vec::new()) {
                break;
            }
        }
        ran
    }

    /// One notch of the wheel, up: earlier messages.
    fn notch(&mut self) {
        self.frame(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
        })]);
    }

    fn resize(&mut self, width: f32, height: f32) {
        self.app.window = iced::Size::new(width, height);
        self.apply(Message::Shell(crate::shell::Event::Resized(
            iced::Size::new(width, height),
        )));
    }

    /// Where the row at the list's top is laid out, which only a layout of
    /// the rows again changes.
    fn laid_out(&self) -> Vec<usize> {
        self.app
            .timeline
            .looks
            .iter()
            .map(|look| Arc::as_ptr(&look.body).cast::<u8>() as usize)
            .collect()
    }
}

/// A window on an installed theme with a log's rows (`irc`: the text column
/// is the theme's, so a row's height is estimated, not known, until the row is
/// drawn), and glass over the panes.
fn worn(layout: serde_json::Value) -> (App, tempfile::TempDir) {
    let folder = tempfile::tempdir_in(super::local()).expect("test folder");
    let source = folder.path().join("runaway-theme");
    std::fs::create_dir_all(&source).expect("theme source");
    let manifest = serde_json::json!({
        "theme_api": 1,
        "id": "dev.example.runaway",
        "name": "Runaway",
        "version": "1.0.0",
        "variants": { "dark": { "base": "yap" } },
        "colours": { "chat": "#0a120c", "accent": "#5cff85" },
        "spacing": { "message_gap": 0, "message_group_gap": 2, "avatar_size": 24, "chat_padding": 12 },
        "type": { "body": { "size": 18 }, "names": { "size": 18 } },
        "layout": layout,
        "art": { "glass": { "surfaces": ["rail", "sidebar", "chat", "members"], "blur": 0, "opacity": 1, "gap": 10, "radius": 0 } }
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
        br#"{"theme":"installed:dev.example.runaway"}"#,
    )
    .expect("chosen theme");
    let mut app = start(&folder, true);
    let _ = app.sync();
    (app, folder)
}

fn irc() -> serde_json::Value {
    serde_json::json!({
        "messages": "irc",
        "chat_avatars": false,
        "irc": { "time_width": 64, "nick_width": 100, "separator": "\u{2502}", "rule": true }
    })
}

/// A notch, then frames with no input: the view stops where the notch took
/// it, and no row is laid out again.
fn assert_stops(rt: &mut Runtime, what: &str) {
    rt.settle(300);
    let before = rt.app.timeline.from_end;
    rt.notch();
    let frames = rt.settle(300);
    assert!(
        frames < 300,
        "{what}: frames still asked for after 300, from_end {}",
        rt.app.timeline.from_end
    );
    let rested = rt.app.timeline.from_end;
    assert!(
        (rested - before).abs() < 400.0,
        "{what}: a notch took the view {} px, to {rested}, of {}",
        rested - before,
        rt.app.timeline.total_height()
    );
    let rows = rt.laid_out();
    for _ in 0..30 {
        let _ = rt.frame(Vec::new());
        let _ = rt.app.update(Message::Nothing);
    }
    assert_eq!(rt.laid_out(), rows, "{what}: rows were laid out again");
    assert!(
        (rt.app.timeline.from_end - rested).abs() < 1.0,
        "{what}: the view moved on its own, from {rested} to {}",
        rt.app.timeline.from_end
    );
}

#[test]
fn a_read_marker_update_does_not_undo_a_scroll_past_the_bottom_padding() {
    let (mut app, _folder) = super::preview();
    let items = long_history(&mut app, 80);
    let mut rt = Runtime::new(app);
    rt.settle(50);

    // Two frames of one gesture, first inside the padding, then well
    // outside it, before the next regular scroll report is due.
    for pixels in [4.0, 60.0] {
        rt.frame(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels {
                x: 0.0,
                y: pixels * crate::widgets::pixel_scale(),
            },
        })]);
    }
    rt.app.client.app.state.seen = items.last().cloned();
    rt.apply(Message::Events(Default::default()));
    rt.settle(50);
    assert_eq!(rt.app.timeline.from_end, 64.0);
    assert!(!rt.app.timeline.at_end);
}

#[test]
fn a_notch_in_a_themed_window_stops_where_it_goes() {
    let (mut app, _folder) = worn(irc());
    long_history(&mut app, 300);
    let mut rt = Runtime::new(app);
    assert_stops(&mut rt, "a theme at launch");
}

#[test]
fn a_notch_stops_after_the_window_is_resized() {
    // The resize turns glass's metrics over, which the window's own copy of
    // the theme takes at the next message.
    let (mut app, _folder) = worn(irc());
    long_history(&mut app, 300);
    let mut rt = Runtime::new(app);
    rt.resize(1300.0, 800.0);
    assert_stops(&mut rt, "after a resize");
    rt.resize(1000.0, 700.0);
    assert_stops(&mut rt, "after a second resize");
}

#[test]
fn a_notch_stops_while_motion_is_reduced() {
    // Reduced motion is put on the theme the window draws with each message.
    let (mut app, _folder) = worn(irc());
    app.layout.sync_reduced_motion = false;
    app.layout.reduce_motion = true;
    long_history(&mut app, 300);
    let mut rt = Runtime::new(app);
    assert_stops(&mut rt, "reduced motion");
}

#[test]
fn a_notch_stops_after_fonts_were_chosen_for_new_characters() {
    // Fallback fonts chosen while reading shape the text again; the window
    // then lays out as it does after any message.
    let (mut app, _folder) = worn(irc());
    long_history(&mut app, 300);
    let mut rt = Runtime::new(app);
    rt.settle(300);
    rt.notch();
    rt.settle(300);
    yapfast_iced_kit::fonts::shape_again();
    rt.apply(Message::FontsLoaded);
    assert_stops(&mut rt, "after fonts were chosen");
}

/// Someone a little way up a long embed at the end keeps their place
/// whatever changes: the estimate of a row's height knows nothing of an
/// embed's text, and a row estimated again took the view to the end.
#[test]
fn a_change_does_not_move_someone_reading_a_long_embed_at_the_end() {
    type Messages = Vec<Arc<yapfast_core::chat::ChatMessage>>;
    type Change = fn(&mut App);
    fn edit(messages: &mut Messages, index: usize) {
        let mut message = (*messages[index]).clone();
        message.body.push('!');
        messages[index] = Arc::new(message);
    }
    let changes: [(&str, Change); 5] = [
        ("the read marker", |app| {
            let state = &mut app.client.app.state;
            state.seen = state.messages.last().map(|message| message.item.clone());
        }),
        ("an edit above", |app| {
            edit(Arc::make_mut(&mut app.client.app.state.messages), 60);
        }),
        ("an edit of the embed's message", |app| {
            edit(Arc::make_mut(&mut app.client.app.state.messages), 79);
        }),
        ("a new message", |app| {
            let new = super::numbered(app, 80, 81);
            Arc::make_mut(&mut app.client.app.state.messages).extend(new);
        }),
        ("newer messages to load", |app| {
            app.client.app.state.detached = true;
        }),
    ];
    for (what, change) in changes {
        for up in [100.0, 600.0] {
            let (mut app, _folder) = super::preview();
            long_history(&mut app, 80);
            let messages = Arc::make_mut(&mut app.client.app.state.messages);
            let mut last = (*messages[79]).clone();
            last.embeds = vec![yapfast_core::chat::Embed {
                title: "Long".into(),
                description: ["A line of the embed"; 50].join("\n"),
                ..Default::default()
            }];
            messages[79] = Arc::new(last);
            let _ = app.sync();
            let mut rt = Runtime::new(app);
            rt.settle(50);
            rt.frame(vec![Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels {
                    x: 0.0,
                    y: up * crate::widgets::pixel_scale(),
                },
            })]);
            rt.settle(50);
            assert_eq!(rt.app.timeline.from_end, up, "{what}");
            let (item, into) = super::at_top(&rt.app);

            change(&mut rt.app);
            rt.apply(Message::Events(Default::default()));
            for when in ["at once", "once drawn"] {
                let (now, now_into) = super::at_top(&rt.app);
                assert_eq!(now, item, "{what}, {when}, {up} px up");
                assert!(
                    (now_into - into).abs() <= 1.0,
                    "{what}, {when}, {up} px up: from {into} to {now_into} into the row"
                );
                rt.settle(50);
            }
        }
    }
}
