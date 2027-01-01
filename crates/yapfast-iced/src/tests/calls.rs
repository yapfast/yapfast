//! The call: the dock's noise toggle, the device menus' volumes and a
//! device gone away, the share menu in a short window, its settings' rows
//! with their choices beside them, the application remembered for the
//! stream's audio, the microphone's level only while its menu shows, the
//! dock's channel line and who it lists once turned on, the call's hint
//! closed for good, a voice channel's Join, someone's volumes and menu from
//! their tile, a camera's tile before its first frame, the corner picture's
//! grip resizing it, the call's own order under its channel, and a tile
//! popped out into a window of its own.

use iced::{Point, Rectangle, Size};
use yapfast_core::{
    application::{Action, Effect, Navigation},
    noise::Suppressor,
    stream_worker::{Shareable, Source},
    voice,
    yapfast_discord::rpc_client::{Ask, Change},
};

use super::{interact, last, preview, shows};
use crate::{
    app::App,
    call::{Event, Popup},
};

/// In the preview's call in Lounge, its channel open: a click on it joins,
/// as Discord's does, and a second shows it.
fn in_call() -> (App, tempfile::TempDir, String) {
    let (mut app, folder) = preview();
    let room = "lounge".to_owned();
    app.client.dispatch(Action::SelectRoom(room.clone()));
    let _ = app.sync();
    assert!(app.client.state().voice.active(), "the preview joins");
    assert_ne!(app.client.state().selected.as_deref(), Some("lounge"));
    app.client.dispatch(Action::SelectRoom(room.clone()));
    let _ = app.sync();
    (app, folder, room)
}

#[test]
fn a_watched_stream_shares_its_voice_channels_chat() {
    use crate::call::stage;
    use iced::widget::Id;

    let (mut app, _folder, room) = in_call();
    with_bob(&mut app);
    super::change(&mut app, |state| {
        // The preview's voice channel is Matrix by default, so give it a
        // Discord voice channel's text capability for this test.
        let channel = state
            .rooms
            .iter_mut()
            .find(|channel| channel.id == room)
            .unwrap();
        std::sync::Arc::make_mut(channel).network = yapfast_core::network::Network::Discord;
        state.discord_online = true;
        state.voice.participants[1].streaming = true;
        state.voice.watching.push(voice::Watching {
            user: "preview-bob".into(),
            name: "Bob".into(),
            opening: false,
            frames: Some(std::sync::Arc::new(
                yapfast_core::frames::Frames::create(16, 16).unwrap(),
            )),
            viewers: vec![],
        });
    });
    app.shell.frame = Size::new(1600.0, 900.0);
    crate::window_bar::fit_window(&mut app);
    let key = stage::stream_key("preview-bob");
    let stream_chat = |app: &App| stage::stream_chat(app.client.state(), &app.call);
    assert!(stage::stage_shown(&app));
    assert!(app.video.looks_at(&key));

    let snapshot = |app: &App, name| {
        if let Some(folder) = std::env::var_os("YAPFAST_TEST_STREAM_CHAT_SNAPSHOT") {
            let mut ui = iced_test::Simulator::with_size(
                iced::Settings::default(),
                app.shell.frame,
                app.view(),
            );
            ui.snapshot(&iced::Theme::Dark)
                .unwrap()
                .matches_image(std::path::Path::new(&folder).join(name))
                .unwrap();
        }
    };
    snapshot(&app, "chat-hidden.png");
    let toggle = |app: &mut App| {
        interact(app, |ui| {
            ui.click(Id::new(crate::header::VOICE_CHAT_TOGGLE))
                .expect("voice chat toggle");
        });
    };
    toggle(&mut app);
    assert!(stream_chat(&app));
    assert!(stage::stage_shown(&app));
    assert!(app.video.looks_at(&key));
    assert!(matches!(stage::corner(&app), stage::Pip::None));
    let width = crate::conversation::stream_stage_width(&app).expect("stage beside chat");
    assert!(width >= 400.0);
    interact(&mut app, |ui| {
        let composer = ui
            .find(Id::new(crate::composer::COMPOSER))
            .expect("chat composer")
            .bounds();
        assert!(composer.x > width);
        ui.click(Id::new(crate::composer::COMPOSER))
            .expect("write in chat");
        ui.typewrite("Watching with chat open");
        ui.tap_key(iced::keyboard::Key::Named(
            iced::keyboard::key::Named::Enter,
        ));
    });
    assert_eq!(app.client.state().selected.as_deref(), Some(room.as_str()));
    assert_eq!(
        app.client.state().messages.last().unwrap().body,
        "Watching with chat open"
    );
    snapshot(&app, "chat-open.png");

    toggle(&mut app);
    assert!(!stream_chat(&app));
    assert!(stage::stage_shown(&app) && app.video.looks_at(&key));
    assert_eq!(app.client.state().voice.watching.len(), 1);
    toggle(&mut app);
    assert_eq!(
        app.client.state().messages.last().unwrap().body,
        "Watching with chat open"
    );

    let _ = crate::call::update(
        &mut app,
        Event::PopOut(stage::Focus::Stream("preview-bob".into())),
    );
    assert!(!stream_chat(&app), "the stream is in its own window");
    assert!(app.video.looks_at(&key));
    let popout = app.call.popouts[0].id;
    let _ = crate::call::update(&mut app, Event::PopoutReturn(popout));
    assert!(stream_chat(&app), "the returned stream is beside the chat");
    assert!(app.video.looks_at(&key));

    // Beside each other, both have room for their controls.
    for width in (1000..2000).step_by(10) {
        app.shell.frame = Size::new(width as f32, 900.0);
        crate::window_bar::fit_window(&mut app);
        if let Some(stage) = crate::conversation::stream_stage_width(&app) {
            let chat = crate::conversation::chat_right(&app) - crate::conversation::chat_left(&app);
            assert!(
                stage >= crate::conversation::STAGE_LEAST,
                "{width}: {stage}"
            );
            assert!(
                chat >= crate::conversation::SIDE_CHAT_LEAST,
                "{width}: {chat}"
            );
        }
    }

    app.shell.frame = Size::new(800.0, 560.0);
    crate::window_bar::fit_window(&mut app);
    assert!(crate::conversation::stream_stage_width(&app).is_none());
    assert!(stage::stage_shown(&app));
    interact(&mut app, |ui| {
        assert!(ui.find(Id::new(crate::composer::COMPOSER)).is_ok());
    });
    super::change(&mut app, |state| state.voice.watching.clear());
    assert!(!stream_chat(&app));
    assert!(!stage::stage_shown(&app));
    assert!(app.client.state().voice_chat);
}

#[test]
fn dm_call_panel_resizes_within_limits_and_remembers_height() {
    let (mut app, folder, _) = in_call();
    super::change(&mut app, |state| {
        let riley = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "riley")
            .unwrap();
        std::sync::Arc::make_mut(riley).capabilities.dm_calls = true;
        state.voice.room = Some("riley".into());
    });
    app.client.dispatch(Action::Open("riley".into()));
    let _ = app.sync();
    app.window.height = 1920.0;
    app.shell.frame = app.window;
    let height = |app: &App| {
        crate::call::dm::dm_panel_height(app, app.window.height - crate::header::HEIGHT - 1.0)
    };
    let automatic = height(&app);
    // Exercise the actual bottom edge of the panel with a mouse drag.
    let messages: Vec<_> = {
        use iced::{Event as Input, mouse};
        let panel = crate::call::dm::dm_call_view(&app).expect("the active call panel");
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), app.window, panel);
        let from = Point::new(app.window.width / 2.0, automatic - 1.0);
        let to = Point::new(from.x, from.y - 50.0);
        ui.point_at(from);
        ui.simulate([Input::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        ui.point_at(to);
        ui.simulate([
            Input::Mouse(mouse::Event::CursorMoved { position: to }),
            Input::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
        ui.into_messages().collect()
    };
    for message in messages {
        let _ = app.update(message);
    }
    assert_eq!(height(&app), automatic - 50.0);
    let _ = crate::call::update(&mut app, Event::ResetDmPanel);
    let _ = crate::call::update(&mut app, Event::ResizeDmPanel(-50.0));
    let _ = crate::call::update(&mut app, Event::ResizeDmPanel(-100.0));
    assert_eq!(height(&app), automatic - 100.0);
    let _ = crate::call::update(&mut app, Event::ResizeDmPanel(-10000.0));
    assert_eq!(height(&app), 180.0);
    let _ = crate::call::update(&mut app, Event::ResizeDmPanel(10000.0));
    assert!(height(&app) <= crate::composer::composer_top(&app) - crate::header::HEIGHT - 120.0);
    let _ = crate::call::update(&mut app, Event::ResizeDmPanel(-100.0));
    let _ = crate::call::update(&mut app, Event::DmPanelResized);
    assert_eq!(
        crate::layout::Layout::read(folder.path()).dm_call_height,
        Some(automatic - 100.0)
    );
    app.window.height = 480.0;
    app.shell.frame = app.window;
    assert!(height(&app) < automatic - 100.0);
    app.window.height = 1920.0;
    app.shell.frame = app.window;
    assert_eq!(height(&app), automatic - 100.0);
    let _ = crate::call::update(&mut app, Event::ResetDmPanel);
    assert_eq!(height(&app), automatic);
    assert_eq!(
        crate::layout::Layout::read(folder.path()).dm_call_height,
        None
    );
}

#[test]
fn switching_to_video_says_the_camera_will_come_on() {
    let (mut app, _folder, _) = in_call();
    app.client
        .dispatch(Action::StartVideoCall("party-voice".into()));
    let _ = app.sync();
    assert!(shows(&app, "Switch with your camera on?"));
    app.client.dispatch(Action::CancelVoiceSwitch);
    app.client
        .dispatch(Action::RequestJoinVoice("party-voice".into()));
    let _ = app.sync();
    assert!(shows(&app, "Switch voice channel?"));
}

/// Discord's client keeps the user's own mute apart from deafening: a
/// call joined deafened undeafens to the microphone its other preference
/// asks for, and deafening in a call leaves the mute as it was.
#[test]
fn undeafening_leaves_the_mute_as_it_was() {
    let call = |app: &App| {
        let voice = &app.client.state().voice;
        (voice.muted, voice.deafened)
    };
    let deafen = |app: &mut App| {
        let _ = app.update(crate::app::Message::Account(crate::account::Event::Deafen));
        let _ = app.sync();
    };
    for unmute in [true, false] {
        let (mut app, _folder) = preview();
        app.layout.deafen_on_join = true;
        app.layout.unmute_on_join = Some(unmute);
        app.client
            .dispatch(Action::Voice(voice::Command::Join("lounge".into())));
        // Once for the join, which deafens, and once for the deafening.
        let _ = app.sync();
        let _ = app.sync();
        assert_eq!(call(&app), (true, true), "joined deafened, and so muted");
        deafen(&mut app);
        assert_eq!(call(&app), (!unmute, false));
        deafen(&mut app);
        assert_eq!(call(&app), (true, true));
        deafen(&mut app);
        assert_eq!(call(&app), (!unmute, false), "and so each time");
    }
}

/// The preference to join unmuted is for joining: a call that lost Discord
/// and came back must not open a microphone its user had muted.
#[test]
fn a_call_that_reconnects_stays_muted() {
    let (mut app, _folder, _room) = in_call();
    app.layout.unmute_on_join = Some(true);
    app.client
        .dispatch(Action::Voice(voice::Command::Mute(true)));
    let _ = app.sync();
    for phase in [voice::Phase::Reconnecting, voice::Phase::Connected] {
        super::change(&mut app, |state| state.voice.phase = phase);
        let _ = app.sync();
        assert!(app.client.state().voice.muted, "{phase:?}");
    }
}

#[test]
fn push_to_talk_sounds_activate_and_deactivate_only_while_unmuted_in_ptt_call() {
    let (mut app, _folder, _room) = in_call();
    // Silence output so tests don't play audio on the host.
    app.layout.voice.sound_volume = Some(0);
    // Unmute the call.
    app.client
        .dispatch(Action::Voice(voice::Command::Mute(false)));
    let _ = app.sync();
    assert!(!app.client.state().voice.muted);

    use yapfast_core::push_to_talk::Key;
    let talk = |held| crate::app::Message::TalkKey(Key::Talk(held));
    let mute = |held| crate::app::Message::TalkKey(Key::Mute(held));

    // Voice activity mode: pressing PTT does not trigger PTT sound state.
    app.layout.voice.input_mode = crate::layout::InputMode::VoiceActivity;
    let _ = app.update(talk(true));
    assert!(!app.call.ptt_sounded);

    // Push-to-mute sounds there, and not in push-to-talk.
    let _ = app.update(mute(true));
    assert!(app.call.mute_sounded);
    let _ = app.update(mute(false));
    assert!(!app.call.mute_sounded);

    // Push-to-talk mode: pressing activates, releasing deactivates.
    app.layout.voice.input_mode = crate::layout::InputMode::PushToTalk;
    let _ = app.update(mute(true));
    assert!(!app.call.mute_sounded);
    let _ = app.update(talk(true));
    assert!(app.call.ptt_sounded);
    let _ = app.update(talk(false));
    assert!(!app.call.ptt_sounded);

    // While muted, pressing PTT does not activate.
    app.client
        .dispatch(Action::Voice(voice::Command::Mute(true)));
    let _ = app.sync();
    let _ = app.update(talk(true));
    assert!(!app.call.ptt_sounded);
}

#[test]
fn the_docks_noise_toggle_turns_back_on_the_kind_last_used() {
    let (mut app, folder) = preview();
    let stored = || {
        crate::layout::Layout::read(folder.path())
            .voice
            .noise_suppression
    };
    // DeepFilterNet, as it comes, goes off and comes back.
    let _ = crate::call::update(&mut app, Event::Noise);
    assert_eq!(app.layout.voice.noise_suppression, Suppressor::Off);
    assert_eq!(stored(), Suppressor::Off, "saved");
    let _ = crate::call::update(&mut app, Event::Noise);
    assert_eq!(
        app.layout.voice.noise_suppression,
        Suppressor::DeepFilterNet
    );
    // RNNoise, picked in the input menu, is the one it brings back.
    let _ = crate::call::update(&mut app, Event::Suppressor(Suppressor::RNNoise));
    let _ = crate::call::update(&mut app, Event::Noise);
    assert_eq!(app.layout.voice.noise_suppression, Suppressor::Off);
    let _ = crate::call::update(&mut app, Event::Noise);
    assert_eq!(app.layout.voice.noise_suppression, Suppressor::RNNoise);
    assert_eq!(stored(), Suppressor::RNNoise);
    // Off picked there after RNNoise brings RNNoise back too.
    let _ = crate::call::update(&mut app, Event::Suppressor(Suppressor::Off));
    let _ = crate::call::update(&mut app, Event::Noise);
    assert_eq!(app.layout.voice.noise_suppression, Suppressor::RNNoise);
    let _ = crate::call::update(&mut app, Event::Suppressor(Suppressor::DeepFilterNet));
}

#[test]
fn a_chosen_device_that_went_away_shows_as_not_connected() {
    use crate::call::device_rows;
    let device = |id: &str, name: &str| voice::Device {
        id: id.into(),
        name: name.into(),
    };
    let both = [
        device("{speakers}", "Speakers"),
        device("{headphones}", "Headphones"),
    ];
    let (rows, index) = device_rows(&both, Some("{headphones}"));
    assert_eq!(rows, ["Speakers", "Headphones"]);
    assert_eq!(index, Some(1));
    // A device known by its name, as on PulseAudio, has it in its id.
    let (rows, index) = device_rows(&both[..1], Some("name:USB headset"));
    assert_eq!(rows, ["Speakers", "USB headset (not connected)"]);
    assert_eq!(index, Some(1));
    // The default entry's id names the default it had; it stays the default.
    let pulse = [
        device("name:default: Headset", "default: Headset"),
        device("name:Headset", "Headset"),
    ];
    let (rows, index) = device_rows(&pulse, Some("name:default: Built-in"));
    assert_eq!(rows, ["Default (Headset)", "Headset"]);
    assert_eq!(index, Some(0));
    assert_eq!(device_rows(&[], None), (vec![], None), "nothing to choose");
    assert_eq!(device_rows(&both, None).1, Some(0), "the default, first");
}

#[test]
fn call_volumes_play_while_dragged_and_are_remembered() {
    let (mut app, folder) = preview();
    // Other tests' windows play their volumes as they open.
    let _volumes = crate::layout::tests::hold_volumes();
    let stored = || crate::layout::Layout::read(folder.path()).voice;
    let _ = crate::call::update(&mut app, Event::DeviceVolume(true, 400, false));
    let _ = crate::call::update(&mut app, Event::DeviceVolume(false, 50, false));
    assert!((yapfast_core::volume::microphone() - 7.943).abs() < 1e-3);
    assert!((yapfast_core::volume::speakers() - 0.143).abs() < 1e-3);
    assert_eq!(
        stored().microphone_volume,
        None,
        "a drag's steps aren't saved"
    );
    let _ = crate::call::update(&mut app, Event::DeviceVolume(true, 400, true));
    let _ = crate::call::update(&mut app, Event::DeviceVolume(false, 50, true));
    assert_eq!(stored().microphone_volume, Some(400));
    assert_eq!(stored().speaker_volume, Some(50));
    // A new window plays at the volumes kept, and the defaults at none.
    crate::layout::Voice::default().play_volumes();
    assert_eq!(yapfast_core::volume::microphone(), 1.0);
    stored().play_volumes();
    assert!((yapfast_core::volume::microphone() - 7.943).abs() < 1e-3);
    assert!((yapfast_core::volume::speakers() - 0.143).abs() < 1e-3);
    crate::layout::Voice::default().play_volumes();
}

/// What a listing of the screens and windows says, as it comes.
fn listed(count: u64) -> Event {
    use crate::call::{Listing, ShareEvent};
    let listed = vec![Shareable {
        source: Source::Display(1),
        title: "Entire screen".into(),
        program: None,
    }];
    Event::Share(ShareEvent::Listed(
        count,
        std::sync::Arc::new(Listing {
            sources: listed,
            ..Default::default()
        }),
    ))
}

#[test]
fn the_share_menu_waits_for_its_own_listing_and_a_cancel_drops_it() {
    use iced::keyboard::{Key, key};
    let (mut app, _folder, _) = in_call();
    // Escape while it's listed cancels it: what's listed after opens nothing.
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let first = app.call.share_listing.expect("listing");
    let _ = app.update(crate::app::Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert_eq!(app.call.share_listing, None, "Escape cancels it");
    let _ = crate::call::update(&mut app, listed(first));
    assert_eq!(app.call.popup, None, "nothing opens after the cancel");
    // A second click on Go Live cancels it too, and a third lists anew,
    // which the first listing's late answer doesn't open.
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    assert_eq!(app.call.share_listing, None);
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let third = app.call.share_listing.expect("listing again");
    let _ = crate::call::update(&mut app, listed(first));
    assert_eq!(app.call.popup, None, "an older listing's answer");
    // The input menu opened meanwhile stays.
    let _ = crate::call::update(&mut app, Event::Open(Popup::Input));
    let _ = crate::call::update(&mut app, listed(third));
    assert_eq!(app.call.popup, Some(Popup::Input));
    // Out of the call, its listing opens nothing.
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let fourth = app.call.share_listing.expect("listing");
    app.client
        .dispatch(Action::Voice(yapfast_core::voice::Command::Leave));
    let _ = app.sync();
    let _ = crate::call::update(&mut app, listed(fourth));
    assert_eq!(app.call.popup, None, "left the call meanwhile");
    // Its own answer, in the call, opens it.
    let (mut app, _folder, _) = in_call();
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let count = app.call.share_listing.expect("listing");
    let _ = crate::call::update(&mut app, listed(count));
    assert_eq!(app.call.popup, Some(Popup::Share));
}

#[test]
fn the_share_menu_fits_a_short_window_and_keeps_its_button() {
    use crate::call::{Listing, ShareEvent};
    let (mut app, _folder, _) = in_call();
    app.shell.frame = Size::new(800.0, 560.0);
    crate::window_bar::fit_window(&mut app);
    // More than the window is tall: a screen, twelve windows, four cameras.
    let mut listed = vec![Shareable {
        source: Source::Display(1),
        title: "Entire screen".into(),
        program: None,
    }];
    listed.extend((0..12).map(|index| Shareable {
        source: Source::Window(index),
        title: format!("Window {index}"),
        program: None,
    }));
    listed.extend((0..4).map(|index| Shareable {
        source: Source::Camera(format!("camera{index}")),
        title: format!("Camera {index}"),
        program: None,
    }));
    // Opened from the share button near the window's foot.
    app.call.spot.set(Rectangle::new(
        Point::new(500.0, 500.0),
        Size::new(52.0, 52.0),
    ));
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let count = app.call.share_listing.expect("listing");
    let _ = crate::call::update(
        &mut app,
        Event::Share(ShareEvent::Listed(
            count,
            std::sync::Arc::new(Listing {
                sources: listed,
                ..Default::default()
            }),
        )),
    );
    assert_eq!(app.call.popup, Some(Popup::Share));
    let mut go = None;
    interact(&mut app, |ui| {
        let at = last(ui, "Go Live");
        go = Some(at);
        assert!(at.y < 560.0 - 8.0, "Go Live is in view, at {at:?}");
        // The settings' rows stay in view with it, over the sources,
        // which scroll.
        assert!(last(ui, "Audio").y < at.y && last(ui, "Higher quality").y < at.y);
        let screen = ui.find("Entire screen").expect("the screen");
        ui.point_at(screen.visible_bounds().expect("in view").center());
        ui.simulate(crate::widgets::swipe(-120.0));
        ui.click("Window 1").expect("a window to pick");
    });
    assert_eq!(
        app.call.share.as_ref().and_then(|share| share.pick),
        Some(2)
    );

    // Window 1 and the screen have the same numeric ID. A picture is applied
    // only to its source kind and only to the listing that requested it.
    for preview_count in [count + 1, count] {
        let _ = crate::call::update(
            &mut app,
            Event::Share(ShareEvent::Picture(
                preview_count,
                Source::Window(1),
                crate::call::popups::share::SourcePreview {
                    handle: iced::advanced::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 255]),
                    width: 1,
                    height: 1,
                },
            )),
        );
        let share = app.call.share.as_ref().expect("share menu");
        assert!(share.screens[0].1.is_none());
        assert_eq!(share.windows[1].1.is_some(), preview_count == count);
    }
}

/// The share menu open over a window `size` large from the share button
/// at `spot`, with `listed` to share; `applications` as on Windows, where
/// the stream's audio can be one application's.
fn share_menu(
    size: Size,
    spot: Point,
    listed: Vec<Shareable>,
    applications: bool,
) -> (App, tempfile::TempDir) {
    let (mut app, folder, _) = in_call();
    open_share_menu(&mut app, size, spot, listed, applications);
    (app, folder)
}

fn open_share_menu(
    app: &mut App,
    size: Size,
    spot: Point,
    listed: Vec<Shareable>,
    applications: bool,
) {
    app.shell.frame = size;
    crate::window_bar::fit_window(app);
    app.call
        .spot
        .set(Rectangle::new(spot, Size::new(52.0, 52.0)));
    let _ = crate::call::update(app, Event::Close);
    let _ = crate::call::update(app, Event::Open(Popup::Share));
    let count = app.call.share_listing.expect("listing");
    let listing = crate::call::Listing {
        sources: listed,
        ..Default::default()
    };
    let _ = crate::call::popups::share::list(app, count, &listing, applications);
    assert_eq!(app.call.popup, Some(Popup::Share));
}

/// A screen, `windows` windows, each of a program of its own
/// (`app<index>.exe`), and a camera.
fn sources(windows: u64) -> Vec<Shareable> {
    let mut listed = vec![Shareable {
        source: Source::Display(1),
        title: "Entire screen".into(),
        program: None,
    }];
    listed.extend((0..windows).map(|index| Shareable {
        source: Source::Window(index),
        title: format!("Window {index}"),
        program: Some(format!("app{index}.exe")),
    }));
    listed.push(Shareable {
        source: Source::Camera("camera".into()),
        title: "Camera".into(),
        program: None,
    });
    listed
}

/// The pointer moved onto the text reading `text`.
fn point_at(app: &mut App, text: &str) {
    interact(app, |ui| {
        let at = last(ui, text);
        ui.point_at(at);
        ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: at,
        })]);
    });
}

/// Where the texts reading each of `texts` are, in view.
fn places(app: &App, texts: &[&str]) -> Vec<Point> {
    use iced_test::Simulator;
    let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    texts.iter().map(|text| last(&mut ui, text)).collect()
}

/// A click on the last text reading `text`: a choice beside the menu,
/// which is drawn after it.
fn click_last(app: &mut App, text: &str) {
    interact(app, |ui| {
        let at = last(ui, text);
        ui.point_at(at);
        ui.simulate(iced_test::simulator::click());
    });
}

fn side(app: &App) -> Option<crate::call::popups::share::Setting> {
    app.call.share.as_ref().and_then(|share| share.side)
}

#[test]
fn the_share_menus_settings_are_rows_that_open_their_choices_beside_them() {
    use crate::call::{ShareEvent, popups::share::Setting};
    use iced::keyboard::{Key, key};
    let spot = Point::new(300.0, 640.0);
    let (mut app, _folder) = share_menu(Size::new(1200.0, 720.0), spot, sources(3), false);
    assert!(shows(&app, "Quality preset for the GPU encoder"));
    interact(&mut app, |ui| {
        ui.click("Higher quality").expect("GPU quality");
    });
    app.layout.voice.gpu_encoding = Some(false);
    assert!(shows(&app, "Sharper, at twice the CPU"));
    interact(&mut app, |ui| {
        ui.click("Higher quality").expect("CPU quality");
    });
    let quality = app.call.share.as_ref().unwrap().quality;
    assert!(quality.gpu_high_quality && quality.high_quality);
    assert!(app.call.share.as_ref().unwrap().side.is_none());
    // Each setting is one row that names what's chosen, and none of the
    // choices show.
    for shown in [
        "Audio",
        "All applications",
        "Resolution",
        "1080p",
        "Frame rate",
        "30 fps",
        "Higher quality",
        "Go Live",
    ] {
        assert!(shows(&app, shown), "{shown}");
    }
    for hidden in [
        "No audio", "480p", "720p", "1440p", "Source", "5 fps", "15 fps", "60 fps",
    ] {
        assert!(!super::present(&app, hidden), "{hidden}");
    }
    // The resolution list opens to the right and shifts up to fit the
    // window. Nothing in the menu moves.
    let parts = [
        "Entire screen",
        "Window 1",
        "Audio",
        "Resolution",
        "Frame rate",
        "Higher quality",
        "Go Live",
    ];
    let closed = places(&app, &parts);
    let right = spot.x - 6.0 + 496.0;
    point_at(&mut app, "Resolution");
    assert_eq!(side(&app), Some(Setting::Resolution));
    assert_eq!(places(&app, &parts), closed, "the menu stays as it was");
    let choices = places(&app, &["480p", "Source", "Resolution"]);
    assert!(choices[0].x > right, "beside the menu: {choices:?}");
    assert!(choices[0].y <= choices[2].y + 3.0, "{choices:?}");
    assert!(choices[1].y > choices[0].y && choices[1].y < 720.0);
    // Another row's take their place: one list at a time.
    point_at(&mut app, "Frame rate");
    assert_eq!(side(&app), Some(Setting::FrameRate));
    assert!(!super::present(&app, "720p"));
    assert_eq!(places(&app, &parts), closed);
    let choices = places(&app, &["5 fps", "Frame rate"]);
    assert!(choices[0].x > right && (choices[0].y - choices[1].y).abs() < 3.0);
    // A choice is taken and its list closes; the row names it.
    interact(&mut app, |ui| {
        ui.click("60 fps").expect("a frame rate");
    });
    let share = app.call.share.as_ref().expect("the menu stays");
    assert_eq!((share.quality.fps, share.side), (60, None));
    assert!(shows(&app, "60 fps") && !super::present(&app, "15 fps"));
    assert_eq!(places(&app, &parts), closed);
    // A click on a row opens its choices too.
    interact(&mut app, |ui| {
        ui.click("Resolution").expect("the row");
    });
    assert_eq!(side(&app), Some(Setting::Resolution));
    interact(&mut app, |ui| {
        ui.click("Source").expect("a resolution");
    });
    let share = app.call.share.as_ref().expect("the menu stays");
    assert_eq!(share.quality.resolution, voice::Resolution::Source);
    assert_eq!(share.side, None);
    // A low frame rate keeps the chosen source resolution for sharing text.
    point_at(&mut app, "Frame rate");
    interact(&mut app, |ui| {
        ui.click("5 fps").expect("the slowest frame rate");
    });
    let quality = app.call.share.as_ref().unwrap().quality;
    assert_eq!(
        (quality.resolution, quality.fps),
        (voice::Resolution::Source, 5)
    );
    // The audio's choices: here, without an application's.
    point_at(&mut app, "Audio");
    assert_eq!(side(&app), None);
    interact(&mut app, |ui| {
        ui.click("Audio").expect("the audio row");
    });
    assert_eq!(side(&app), Some(Setting::Audio));
    assert!(shows(&app, "No audio") && shows(&app, "Excludes Yapfast's own audio"));
    assert!(!super::present(&app, "Changes apply immediately"));
    // The pointer on a row without choices closes them, as picking what
    // to share does.
    point_at(&mut app, "Higher quality");
    assert_eq!(side(&app), None);
    let _ = crate::call::update(
        &mut app,
        Event::Share(ShareEvent::Side(Some(Setting::Audio))),
    );
    interact(&mut app, |ui| {
        ui.click("Window 1").expect("a window to share");
    });
    let share = app.call.share.as_ref().expect("the menu stays");
    assert_eq!((share.pick, share.side), (Some(2), None));
    // Escape closes the choices, then the menu.
    let _ = crate::call::update(
        &mut app,
        Event::Share(ShareEvent::Side(Some(Setting::Audio))),
    );
    let escape = crate::app::Message::Key(Key::Named(key::Named::Escape), Default::default());
    let _ = app.update(escape.clone());
    assert_eq!(side(&app), None);
    assert_eq!(app.call.popup, Some(Popup::Share));
    let _ = app.update(escape);
    assert_eq!(app.call.popup, None);

    // Without room on the right the choices open on the left, the menu
    // where it was.
    let spot = Point::new(900.0, 640.0);
    open_share_menu(&mut app, Size::new(1200.0, 720.0), spot, sources(3), false);
    let closed = places(&app, &parts);
    point_at(&mut app, "Frame rate");
    assert_eq!(places(&app, &parts), closed);
    let left = 1200.0 - 8.0 - 496.0;
    let choices = places(&app, &["5 fps", "Frame rate"]);
    assert!(
        choices[0].x < left,
        "left of the menu: {choices:?} {closed:?}"
    );
    assert!((choices[0].y - choices[1].y).abs() < 3.0);
}

/// A theme that dashes the menus' outlines lays the outline over the
/// panel: a setting's choices still open level with its row.
#[test]
fn the_share_menus_choices_open_beside_their_row_under_a_themes_outline() {
    use crate::call::{ShareEvent, popups::share::Setting};
    let (mut app, _folder) = super::themed(
        serde_json::json!({ "shape": { "borders": { "menu": "dashed" } } }),
        &[],
    );
    assert!(app.ctx().look.theme.outline("menu").is_some());
    app.client.dispatch(Action::SelectRoom("lounge".into()));
    let _ = app.sync();
    assert!(app.client.state().voice.active(), "the preview joins");
    let spot = Point::new(300.0, 640.0);
    open_share_menu(&mut app, Size::new(1200.0, 720.0), spot, sources(3), false);
    let _ = crate::call::update(
        &mut app,
        Event::Share(ShareEvent::Side(Some(Setting::FrameRate))),
    );
    let choices = places(&app, &["5 fps", "Frame rate"]);
    assert!(choices[0].x > spot.x - 6.0 + 496.0, "{choices:?}");
    assert!((choices[0].y - choices[1].y).abs() < 3.0, "{choices:?}");
}

#[test]
fn the_share_menus_audio_is_an_application_picked_beside_its_row() {
    use crate::call::{ShareEvent, popups::share::Setting};
    let size = Size::new(1200.0, 720.0);
    let spot = Point::new(300.0, 640.0);
    // Where the audio can be one application's, its windows follow the
    // two choices there always are.
    let (mut app, _folder) = share_menu(size, spot, sources(3), true);
    interact(&mut app, |ui| {
        ui.click("Audio").expect("the audio row");
    });
    click_last(&mut app, "Window 1");
    assert_eq!(
        app.call.share.as_ref().and_then(|share| share.pick),
        Some(0),
        "its row beside the menu, not its card"
    );
    assert_eq!(
        app.client.state().voice.stream_audio,
        voice::StreamAudio::Window(1)
    );
    assert_eq!(side(&app), None);
    let named = places(&app, &["Audio", "Window 1"]);
    assert!((named[0].y - named[1].y).abs() < 3.0, "its row names it");
    // More windows than fit: the list scrolls inside the window, and the
    // menu stays where it was.
    let parts = ["Entire screen", "Audio", "Go Live"];
    open_share_menu(&mut app, size, spot, sources(40), true);
    let closed = places(&app, &parts);
    let _ = crate::call::update(
        &mut app,
        Event::Share(ShareEvent::Side(Some(Setting::Audio))),
    );
    assert_eq!(places(&app, &parts), closed);
    assert!(shows(&app, "No audio"));
    assert!(!shows(&app, "Window 39"), "the last is scrolled to");
}

#[test]
fn the_share_menu_can_pick_playback_without_a_window() {
    use crate::call::{Listing, ShareEvent};
    use std::sync::Arc;
    let size = Size::new(1200.0, 720.0);
    let spot = Point::new(300.0, 640.0);
    let (mut app, _folder) = share_menu(size, spot, sources(0), false);
    let _ = crate::call::update(&mut app, Event::Close);
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let count = app.call.share_listing.unwrap();
    let music = Arc::new(voice::PlaybackApp {
        name: "Music".into(),
        program: Some("player".into()),
    });
    let listing = Listing {
        sources: sources(0),
        playback: vec![music.clone()],
    };
    let _ = crate::call::update(
        &mut app,
        Event::Share(ShareEvent::Listed(count, Arc::new(listing))),
    );
    interact(&mut app, |ui| {
        ui.click("Audio").unwrap();
    });
    interact(&mut app, |ui| {
        ui.click("Music").unwrap();
    });
    let audio = voice::StreamAudio::Playback(music);
    assert_eq!(app.client.state().voice.stream_audio, audio);
    open_share_menu(&mut app, size, spot, sources(0), false);
    assert!(shows(&app, "Unavailable application"));
    assert_eq!(app.client.state().voice.stream_audio, audio);
}

#[test]
fn an_application_chosen_for_the_audio_is_found_again_or_everything_is_shared() {
    let size = Size::new(1200.0, 720.0);
    let spot = Point::new(300.0, 640.0);
    let remembered = |app: &mut App, audio| {
        super::change(app, |state| {
            state.voice.stream_audio = audio;
            state.voice.stream_app = Some("app2.exe".into());
        });
    };
    let audio = |app: &App| app.client.state().voice.stream_audio.clone();
    let named = |app: &App, title: &str| {
        let named = places(app, &["Audio", title]);
        (named[0].y - named[1].y).abs() < 3.0
    };
    // As a new start has it: the application by its program, everything
    // shared until a window of it is listed.
    let (mut app, _folder, _) = in_call();
    remembered(&mut app, voice::StreamAudio::All);
    open_share_menu(&mut app, size, spot, sources(4), true);
    assert_eq!(audio(&app), voice::StreamAudio::Window(2));
    assert!(named(&app, "Window 2"));
    // Not running: everything is shared, and it's still the one looked
    // for the next time.
    remembered(&mut app, voice::StreamAudio::All);
    open_share_menu(&mut app, size, spot, sources(2), true);
    assert_eq!(audio(&app), voice::StreamAudio::All);
    assert!(named(&app, "All applications"));
    assert_eq!(
        app.client.state().voice.stream_app.as_deref(),
        Some("app2.exe")
    );
    // Its window closed since it was chosen: another of its windows is
    // taken, and without one the menu says it's gone.
    remembered(&mut app, voice::StreamAudio::Window(77));
    let mut listed = sources(2);
    listed.push(Shareable {
        source: Source::Window(9),
        title: "Second window".into(),
        program: Some("app2.exe".into()),
    });
    open_share_menu(&mut app, size, spot, listed, true);
    assert_eq!(audio(&app), voice::StreamAudio::Window(9));
    remembered(&mut app, voice::StreamAudio::Window(77));
    open_share_menu(&mut app, size, spot, sources(2), true);
    assert_eq!(audio(&app), voice::StreamAudio::Window(77));
    assert!(named(&app, "Unavailable application"));
    // A window of it chosen and still open stays the choice.
    remembered(&mut app, voice::StreamAudio::Window(9));
    let mut listed = sources(3);
    listed.push(Shareable {
        source: Source::Window(9),
        title: "Second window".into(),
        program: Some("app2.exe".into()),
    });
    open_share_menu(&mut app, size, spot, listed, true);
    assert_eq!(audio(&app), voice::StreamAudio::Window(9));
    // A live stream's audio isn't changed by opening the menu.
    remembered(&mut app, voice::StreamAudio::All);
    super::change(&mut app, |state| {
        state.voice.sharing = Some(voice::Sharing {
            phase: voice::SharePhase::Live,
            gpu_encoding_fallback: false,
            resolution: Default::default(),
            source_size: None,
            source_title: None,
            frames: std::sync::Arc::new(yapfast_core::frames::Frames::create(16, 16).unwrap()),
            viewers: vec![],
        });
    });
    open_share_menu(&mut app, size, spot, sources(4), true);
    assert_eq!(audio(&app), voice::StreamAudio::All);
}

#[test]
fn the_input_menu_measures_the_microphone_only_while_it_shows() {
    let (mut app, _folder) = preview();
    assert!(!crate::call::metering(&app));
    let _ = crate::call::update(&mut app, Event::Open(Popup::Input));
    assert!(crate::call::metering(&app), "the level shows");
    assert!(shows(&app, "INPUT LEVEL"));
    assert!(shows(&app, "Input Device"));
    let _ = crate::call::update(&mut app, Event::Close);
    assert!(!crate::call::metering(&app));
    let _ = crate::call::update(&mut app, Event::Open(Popup::Output));
    assert!(
        !crate::call::metering(&app),
        "the speakers' menu has no level"
    );
    assert!(shows(&app, "Output Volume"));
}

#[test]
fn the_soundboard_plays_for_the_call_unless_the_speaker_is_clicked() {
    use crate::app::Message;

    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        state.voice.soundboard = Some(
            [voice::SoundGroup {
                name: "Default".into(),
                sounds: vec![voice::SoundChoice {
                    id: "1".into(),
                    name: "Quack".into(),
                    emoji: "🦆".into(),
                    picture: None,
                    favorite: false,
                    guild: None,
                }],
            }]
            .into(),
        );
    });
    let _ = app.update(Message::Call(Event::Open(Popup::Soundboard)));
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let label = ui.click("Quack").expect("the sound's name").bounds();
    // The emoji sits 8 px before the label. The two 26 px buttons start
    // 4 px after it, with a 2 px gap between them.
    let end = label.x + label.width;
    for x in [label.x - 17.0, end + 17.0, end + 45.0] {
        ui.point_at(Point::new(x, label.center_y()));
        ui.simulate(iced_test::simulator::click());
    }
    let actions: Vec<_> = ui
        .into_messages()
        .filter_map(|message| match message {
            Message::Call(action) => Some(action),
            _ => None,
        })
        .collect();
    assert!(
        matches!(
            actions.as_slice(),
            [
                Event::Play(_),
                Event::Play(_),
                Event::Preview(_),
                Event::Favorite(_, true)
            ]
        ),
        "{actions:?}"
    );
}

#[test]
fn the_camera_menu_lists_the_cameras_and_choosing_one_films_with_it() {
    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        state.voice.cameras = vec![
            voice::Device {
                id: "camera-a".into(),
                name: "Integrated camera".into(),
            },
            voice::Device {
                id: "camera-b".into(),
                name: "USB camera".into(),
            },
        ];
    });
    let _ = crate::call::update(&mut app, Event::Open(Popup::Camera));
    assert_eq!(app.call.popup, Some(Popup::Camera));
    assert!(shows(&app, "CAMERA"));
    assert!(shows(&app, "Integrated camera"));
    assert!(shows(&app, "USB camera"));
    let _ = crate::call::update(&mut app, Event::CameraDevice(1));
    let _ = app.sync();
    assert_eq!(app.call.popup, None, "choosing closes the menu");
    assert_eq!(
        app.client.state().voice.camera.as_deref(),
        Some("camera-b"),
        "the call films with the camera chosen"
    );
    // A row past the cameras chooses nothing.
    let _ = crate::call::update(&mut app, Event::CameraDevice(9));
    let _ = app.sync();
    assert_eq!(app.client.state().voice.camera.as_deref(), Some("camera-b"));
}

#[test]
fn right_clicking_the_soundboard_opens_its_volume_alone() {
    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        state.discord_linked = true;
        state.soundboard_volume = 100.0;
    });
    // Discord's output menu has no soundboard slider.
    let _ = app.update(crate::app::Message::Call(Event::Open(Popup::Output)));
    assert!(!shows(&app, "Soundboard volume"));

    let _ = app.update(crate::app::Message::Call(Event::Open(
        Popup::SoundboardVolume,
    )));
    assert!(shows(&app, "Soundboard volume"));
    assert!(!shows(&app, "Output Volume"));
    let _ = app.update(crate::app::Message::Call(Event::SoundboardVolume(
        37, false,
    )));
    assert!(shows(&app, "37%"));
    let _ = app.update(crate::app::Message::Call(Event::SoundboardVolume(
        100, true,
    )));
    assert_eq!(app.call.soundboard_volume, None);
    assert!(!shows(&app, "37%"));
    let _ = app.update(crate::app::Message::Call(Event::SoundboardVolume(
        45, false,
    )));
    assert!(shows(&app, "45%"));
    let _ = app.update(crate::app::Message::Call(Event::Close));
    assert_eq!(app.call.soundboard_volume, None);
}

/// In a narrow sidebar the dock's status gives way to its clock: the clock
/// stays whole in the dock, with the status ending before it.
#[test]
fn the_docks_clock_stays_whole_in_a_narrow_sidebar() {
    use iced::Settings;
    use iced_test::{Simulator, selector::Candidate};

    let (mut app, _folder, _room) = in_call();
    app.layout.sidebar_width = Some(180.0);
    // A longer status than "Preview voice", which already fits beside it.
    super::change(&mut app, |state| {
        state.voice.phase = voice::Phase::Reconnecting;
    });
    // The clock reads "0:00" as the call starts.
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let mut clock = None;
    let mut status = None;
    let _ = ui.find(|candidate: Candidate<'_>| {
        if let Candidate::Text {
            content,
            bounds,
            visible_bounds,
            ..
        } = candidate
        {
            if content.len() <= 5
                && content.contains(':')
                && content.chars().all(|c| c.is_ascii_digit() || c == ':')
            {
                clock = Some((bounds, visible_bounds));
            }
            // Elide may cut the first word short, depending on the font.
            if content.starts_with("Reco") {
                status = Some(bounds);
            }
        }
        None::<()>
    });
    let (bounds, visible) = clock.expect("the dock's clock");
    let visible = visible.expect("in view");
    assert!(
        (visible.width - bounds.width).abs() < 0.5,
        "the clock is cut: {visible:?} of {bounds:?}"
    );
    // The words' room ends where the leave button and the dock's padding
    // begin (the preview's call has no noise button).
    let room = crate::rail::WIDTH + 180.0 - 8.0 - 32.0;
    assert!(
        bounds.x + bounds.width <= room,
        "the clock reaches {} in a room to {room}",
        bounds.x + bounds.width
    );
    let status = status.expect("the dock's status");
    assert!(
        status.x + status.width <= bounds.x,
        "the status {status:?} runs under the clock {bounds:?}"
    );
}

#[test]
fn clicking_the_docks_channel_line_opens_the_call() {
    let (mut app, _folder, room) = in_call();
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    let _ = app.sync();
    assert_ne!(app.client.state().selected.as_deref(), Some(room.as_str()));
    assert!(shows(&app, "Preview voice"));
    interact(&mut app, |ui| {
        let line = super::starting(ui, "Lounge").expect("the dock's line");
        ui.point_at(line);
        ui.simulate(iced_test::simulator::click());
    });
    assert_eq!(app.client.state().selected.as_deref(), Some(room.as_str()));
    assert!(
        shows(&app, &crate::call::stage::voice_description(&app)),
        "the call shows"
    );
}

#[test]
fn the_calls_stays_connected_hint_closes_for_good() {
    let (mut app, folder, _) = in_call();
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.user = "Bob".into();
        bob.local = false;
        state.voice.participants.push(bob);
    });
    let hint = "Voice stays connected while you browse other conversations.";
    assert_eq!(crate::call::stage::voice_description(&app), hint);
    assert!(shows(&app, hint));
    // Its close button sits just after it.
    interact(&mut app, |ui| {
        let words = ui.find(hint).expect("the hint");
        let bounds = words.visible_bounds().expect("in view");
        ui.point_at(Point::new(
            bounds.x + bounds.width + 14.0,
            bounds.center_y(),
        ));
        ui.simulate(iced_test::simulator::click());
    });
    assert!(app.layout.hide_voice_hint);
    assert!(!super::present(&app, hint));
    assert!(
        crate::layout::Layout::read(folder.path()).hide_voice_hint,
        "kept for the next start"
    );
    // The call's other lines still show.
    super::change(&mut app, |state| {
        state.voice.participants.truncate(1);
    });
    let alone = crate::call::stage::voice_description(&app);
    assert!(alone.starts_with("You're here alone."), "{alone}");
    assert!(shows(&app, &alone));
}

#[test]
fn the_dock_lists_whos_in_the_call_once_turned_on_and_opens_their_menu() {
    let (mut app, _folder, room) = in_call();
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.user = "Bobbington".into();
        bob.local = false;
        bob.muted = false;
        bob.speaking = true;
        state.voice.participants.push(bob);
    });
    // Away from the channel, nothing lists them unless the dock's list
    // is turned on.
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    let _ = app.sync();
    assert_ne!(app.client.state().selected.as_deref(), Some(room.as_str()));
    assert!(!app.layout.dock_people, "off by default");
    assert!(!super::present(&app, "Bobbington"));
    app.layout.dock_people = true;
    assert!(shows(&app, "Bobbington"));
    interact(&mut app, |ui| super::right_click(ui, "Bobbington"));
    let menu = app.win.menu.as_ref().expect("Bob's menu");
    assert_eq!(menu.voice.as_ref(), Some(&(room, "bob".to_owned())));
    assert!(shows(&app, "User volume"));
    // Nine others: the first eight, and how many more (this account
    // isn't counted).
    super::change(&mut app, |state| {
        let bob = state.voice.participants[1].clone();
        for n in 0..8 {
            let mut more = bob.clone();
            more.id = format!("preview-more-{n}");
            more.person = format!("more-{n}");
            more.user = format!("Guest {n}");
            state.voice.participants.push(more);
        }
    });
    app.win.menu = None;
    assert!(shows(&app, "Guest 6"));
    assert!(!super::present(&app, "Guest 7"));
    assert!(shows(&app, "and 1 more"));
    let _ = crate::call::update(&mut app, Event::Leave);
    let _ = app.sync();
    assert!(!super::present(&app, "Bobbington"), "gone with the call");
}

#[test]
fn a_voice_channel_this_account_isnt_in_offers_to_join() {
    let (mut app, _folder, _) = in_call();
    let _ = crate::call::update(&mut app, Event::Leave);
    let _ = app.sync();
    assert!(!app.client.state().voice.active());
    assert!(shows(&app, "Join voice"));
    let description = crate::call::stage::voice_description(&app);
    assert!(description.contains("Join and hang out."), "{description}");
    assert!(shows(&app, &description));
}

#[test]
fn someones_tile_right_clicked_sets_their_volume_and_keeps_it() {
    use yapfast_core::volume::Kind;
    let (mut app, folder, room) = in_call();
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.user = "Bob".into();
        bob.local = false;
        state.voice.participants.push(bob);
    });
    // One's own tile has nothing to set in the preview.
    let you = app.client.state().voice.participants[0].person.clone();
    let _ = crate::call::update(
        &mut app,
        Event::Person(room.clone(), you, Point::new(400.0, 300.0)),
    );
    assert!(app.win.menu.is_none());
    let _ = crate::call::update(
        &mut app,
        Event::Person(room, "bob".into(), Point::new(400.0, 300.0)),
    );
    assert!(shows(&app, "User volume"));
    assert!(!shows(&app, "Stream volume"), "Bob isn't streaming");
    let gain = || yapfast_core::volume::get(yapfast_core::volume::Kind::Voice, "bob");
    let _ = crate::call::update(&mut app, Event::Volume(Kind::Voice, 50, false));
    let halved = gain();
    assert!(halved < 1.0, "plays quieter while dragged: {halved}");
    let stored = || crate::layout::Layout::read(folder.path()).voice.volumes;
    assert!(stored().is_empty(), "a drag's steps aren't saved");
    let _ = crate::call::update(&mut app, Event::Volume(Kind::Voice, 400, true));
    assert!((gain() - 7.943).abs() < 1e-3);
    assert_eq!(stored().get("bob"), Some(&gain()));
    // Back at its default it's forgotten.
    let default = yapfast_core::volume::to_slider(yapfast_core::volume::Kind::Voice.default_gain());
    let _ = crate::call::update(
        &mut app,
        Event::Volume(Kind::Voice, default.round() as u32, true),
    );
    assert!(stored().is_empty());
}

#[test]
fn voice_settings_changed_from_outside_the_window_are_kept_and_answered() {
    use crate::layout::InputMode;
    use yapfast_core::{
        noise::Suppressor,
        voice_settings::{Change, PersonChange, next_call},
        volume::{self, Kind},
    };
    let _held = crate::layout::tests::hold_volumes();
    let (mut app, folder) = preview();
    app.call.noise_last = Suppressor::RNNoise;
    crate::call::choose_suppressor(&mut app, Suppressor::Off);
    let (done, mut told) = tokio::sync::oneshot::channel();
    app.client.execute(vec![Effect::VoiceSettings {
        change: Change {
            suppress_noise: Some(true),
            push_to_talk: Some(true),
            sensitivity: Some(-95),
            mute_next: Some(true),
            gain_control: Some(false),
            person: Some(PersonChange {
                person: "rpc-bob".into(),
                volume: Some(150),
                muted: Some(true),
            }),
            ..Default::default()
        },
        done: Some(done),
    }]);
    // Asked right after, before the window kept the first.
    let deafen = Change {
        deafen_next: Some(true),
        ..Default::default()
    };
    app.client.execute(vec![Effect::VoiceSettings {
        change: deafen,
        done: None,
    }]);
    assert!(told.try_recv().is_err(), "nothing kept it yet");
    let _ = app.sync();
    let _ = app.settle();
    assert_eq!(told.try_recv().unwrap(), Ok(()));
    let kept = crate::layout::Layout::read(folder.path());
    assert_eq!(kept.voice.noise_suppression, Suppressor::RNNoise);
    assert_eq!(kept.voice.input_mode, InputMode::PushToTalk);
    assert_eq!(
        kept.voice.input_sensitivity,
        Some(-80),
        "the slider's least"
    );
    assert_eq!(kept.unmute_on_join, Some(false));
    assert!(kept.deafen_on_join);
    assert_eq!(kept.voice.gain_control, Some(false));
    // Evening out turned on in Settings brings it back.
    let _ = app.open_settings(crate::settings::Section::Voice);
    let on = crate::settings::voice::Event::LevelVoice(true);
    let _ = app.update(crate::app::settings(crate::settings::Event::Voice(on)));
    assert_eq!(app.layout.voice.gain_control, None);
    assert!(kept.voice.muted_people.contains("rpc-bob"));
    assert!(volume::muted(Kind::Voice, "rpc-bob"));
    let gain = volume::get(Kind::Voice, "rpc-bob");
    assert_eq!(volume::to_slider(gain).round(), 150.0);
    assert_eq!(kept.voice.volumes.get("rpc-bob"), Some(&gain));
    assert!(next_call().muted, "an app reads it back");
    crate::call::choose_input_mode(&mut app, InputMode::VoiceActivity);
}

/// Yapfast ended while an app over RPC had it muted and quieter.
#[test]
fn what_an_app_left_changed_goes_back_as_the_window_starts() {
    let _held = crate::layout::tests::hold_volumes();
    let folder = tempfile::tempdir_in(super::local()).expect("test folder");
    let left = serde_json::json!({
        "unmute_on_join": false,
        "speaker_volume": 30,
        "borrowed_voice": {
            "mute_next": {"was": false, "set": true},
            "speaker_volume": {"was": 100, "set": 30},
        },
    });
    std::fs::write(folder.path().join("layout.json"), left.to_string()).expect("the layout");
    let mut app = super::start(&folder, true);
    let voice = app.client.state().voice.clone();
    app.client.apply(yapfast_core::chat::Event::Voice(voice));
    let _ = app.sync();
    assert_eq!(app.layout.unmute_on_join, Some(true));
    assert_eq!(app.layout.voice.speaker_volume, Some(100));
    let kept = crate::layout::Layout::read(folder.path());
    assert_eq!(kept.unmute_on_join, Some(true));
    assert_eq!(kept.voice.borrowed_voice, None);
}

/// An app over RPC asks `ask` of the core, which the window then takes in.
fn app_asks(app: &mut App, ask: Ask) {
    app_asks_only(app, ask);
    let _ = app.sync();
    let _ = app.settle();
}

/// The same, but the window doesn't take it in yet.
fn app_asks_only(app: &mut App, ask: Ask) {
    let (reply, _) = tokio::sync::oneshot::channel();
    app.client.apply(yapfast_core::chat::Event::Rpc {
        ask,
        reply,
        stopped: Default::default(),
    });
}

const APP_GONE: Ask = Ask::Gone {
    client: 1,
    ended: false,
};

/// An app mutes the next call; what the person then chooses for it with the
/// account's toggles stays once the app disconnects, even where it's the
/// app's again.
#[test]
fn the_persons_choice_for_the_next_call_outlasts_the_app() {
    let toggle = |app: &mut App, event: crate::account::Event| {
        let _ = app.update(crate::app::Message::Account(event));
        let _ = app.settle();
    };
    let mutes = Change {
        muted: Some(true),
        ..Default::default()
    };
    let _held = crate::layout::tests::hold_volumes();
    for deafen in [false, true] {
        let (mut app, _folder) = preview();
        let _ = app.settle();
        app_asks(
            &mut app,
            Ask::Voice {
                client: 1,
                change: mutes.clone(),
            },
        );
        assert_eq!(app.layout.unmute_on_join, Some(false), "the app's");
        if deafen {
            toggle(&mut app, crate::account::Event::Deafen);
        } else {
            toggle(&mut app, crate::account::Event::Mute);
            toggle(&mut app, crate::account::Event::Mute);
        }
        app_asks(&mut app, APP_GONE);
        assert_eq!(app.layout.unmute_on_join, Some(false), "deafen: {deafen}");
        assert_eq!(app.layout.deafen_on_join, deafen);
        app.layout.unmute_on_join = None;
        app.layout.deafen_on_join = false;
        crate::call::tell_settings(&app.layout);
    }
}

/// Push to talk an app turned on, which the person then turned off and on
/// again in Settings, stays on once the app disconnects.
#[test]
fn push_to_talk_the_person_chose_outlasts_the_app() {
    use crate::{layout::InputMode, settings::voice::Event as Voice};
    let (mut app, _folder) = preview();
    app_asks(
        &mut app,
        Ask::Voice {
            client: 1,
            change: Change {
                push_to_talk: Some(true),
                ..Default::default()
            },
        },
    );
    assert_eq!(app.layout.voice.input_mode, InputMode::PushToTalk);
    let _ = app.open_settings(crate::settings::Section::Voice);
    for push in [false, true] {
        let event = crate::settings::Event::Voice(Voice::InputMode(push));
        let _ = app.update(crate::app::settings(event));
    }
    app_asks(&mut app, APP_GONE);
    assert_eq!(app.layout.voice.input_mode, InputMode::PushToTalk);
    crate::call::choose_input_mode(&mut app, InputMode::VoiceActivity);
}

/// Someone's volume an app set, which the person then changed away and back
/// from their tile, stays once the app disconnects.
#[test]
fn a_volume_the_person_chose_outlasts_the_app() {
    use yapfast_core::volume::{self, Kind};
    let (mut app, _folder, room) = in_call();
    super::change(&mut app, |state| {
        let mut kept = state.voice.participants[0].clone();
        kept.id = "preview-rpc-kept".into();
        kept.person = "rpc-kept".into();
        kept.user = "Kept".into();
        kept.local = false;
        state.voice.participants.push(kept);
    });
    app_asks(
        &mut app,
        Ask::Person {
            client: 1,
            user: "rpc-kept".into(),
            volume: Some(150),
            muted: None,
            pan: None,
        },
    );
    let slider = || volume::to_slider(volume::get(Kind::Voice, "rpc-kept")).round();
    assert_eq!(slider(), 150.0, "the app's");
    let _ = crate::call::update(
        &mut app,
        Event::Person(room, "rpc-kept".into(), Point::new(400.0, 300.0)),
    );
    for value in [50, 150] {
        let _ = crate::call::update(&mut app, Event::Volume(Kind::Voice, value, true));
    }
    app_asks(&mut app, APP_GONE);
    assert_eq!(slider(), 150.0);
    volume::set(Kind::Voice, "rpc-kept", Kind::Voice.default_gain());
}

/// Someone's open menu shows the volume and mute an app gives them, and theirs
/// again once the app is gone.
#[test]
fn someones_open_menu_follows_an_app() {
    use crate::{controls::Check, menus::MenuAct};
    use yapfast_core::{application::MenuChoice, volume::Kind};
    let (mut app, _folder, room) = in_call();
    super::change(&mut app, |state| {
        let mut shown = state.voice.participants[0].clone();
        shown.id = "preview-rpc-shown".into();
        shown.person = "rpc-shown".into();
        shown.user = "Shown".into();
        shown.local = false;
        state.voice.participants.push(shown);
    });
    let _ = crate::call::update(
        &mut app,
        Event::Person(room, "rpc-shown".into(), Point::new(400.0, 300.0)),
    );
    let menu = |app: &App| {
        let rows = &app.win.menu.as_ref().expect("the menu stays open").rows;
        let volume = rows.iter().find_map(|row| match row.act {
            MenuAct::Volume(Kind::Voice, value) => Some(value),
            _ => None,
        });
        let muted = rows.iter().find_map(|row| match (&row.act, &row.check) {
            (MenuAct::Person(MenuChoice::LocalMute), Check::Box(on)) => Some(*on),
            _ => None,
        });
        (volume, muted)
    };
    assert_eq!(menu(&app), (Some(100), Some(false)));
    let quieter = |user: &str| Ask::Person {
        client: 1,
        user: user.into(),
        volume: Some(40),
        muted: Some(true),
        pan: None,
    };
    app_asks(&mut app, quieter("rpc-another"));
    assert_eq!(menu(&app), (Some(100), Some(false)), "someone else's");
    app_asks(&mut app, quieter("rpc-shown"));
    assert_eq!(menu(&app), (Some(40), Some(true)));
    app_asks(&mut app, APP_GONE);
    assert_eq!(menu(&app), (Some(100), Some(false)));
}

/// An app mutes the next call in the same batch as the call connects: the
/// call stays muted.
#[test]
fn an_apps_mute_of_the_next_call_holds_as_it_connects() {
    let (mut app, _folder) = preview();
    app_asks_only(
        &mut app,
        Ask::Voice {
            client: 1,
            change: Change {
                muted: Some(true),
                ..Default::default()
            },
        },
    );
    app.client
        .dispatch(Action::Voice(voice::Command::Join("lounge".into())));
    let _ = app.sync();
    let _ = app.sync();
    let voice = &app.client.state().voice;
    assert!(crate::call::voice_ready(voice), "connected");
    assert!(voice.muted);
}

#[test]
fn a_watched_streams_menu_mutes_its_audio_and_remembers_it() {
    use crate::{call::stage::Focus, controls::Check};
    use yapfast_core::volume::{self, Kind};

    let (mut app, folder, room) = in_call();
    super::change(&mut app, |state| {
        let mut guest = state.voice.participants[0].clone();
        guest.id = "preview-guest".into();
        guest.person = "stream-guest".into();
        guest.user = "Guest".into();
        guest.local = false;
        guest.streaming = true;
        state.voice.participants.push(guest);
    });
    let open = |app: &mut App| {
        let _ = crate::call::update(
            app,
            Event::TileMenu(
                room.clone(),
                "preview-guest".into(),
                Focus::Stream("preview-guest".into()),
                Point::new(400.0, 300.0),
            ),
        );
    };
    open(&mut app);
    assert!(shows(&app, "Stream volume"));
    assert!(shows(&app, "Watch stream"));
    assert!(!shows(&app, "Mute Stream"), "not watching yet");
    app.win.menu = None;
    super::change(&mut app, |state| {
        state.voice.watching.push(voice::Watching {
            user: "preview-guest".into(),
            name: "Guest".into(),
            opening: false,
            frames: None,
            viewers: vec![],
        });
    });
    let click = |app: &mut App| {
        interact(app, |ui| {
            ui.click("Mute Stream").expect("stream mute");
        });
    };
    let saved = || {
        crate::layout::Layout::read(folder.path())
            .voice
            .muted_streams
    };
    open(&mut app);
    let rows = &app.win.menu.as_ref().unwrap().rows;
    assert_eq!(
        rows.iter()
            .map(|row| row.label.as_ref())
            .collect::<Vec<_>>(),
        [
            "Stop watching",
            "Pop Out Stream",
            "Stream volume",
            "Mute Stream",
            "User volume",
            "Mute Voice"
        ]
    );
    assert!(rows[2].separated && rows[4].separated);
    // The stream slider takes the arrow keys without closing the menu.
    use iced::keyboard::{Key, key::Named};
    for key in [
        Named::Home,
        Named::ArrowDown,
        Named::ArrowDown,
        Named::ArrowRight,
    ] {
        let _ = app.update(crate::app::Message::Key(
            Key::Named(key),
            Default::default(),
        ));
    }
    assert_eq!(
        volume::get(Kind::Stream, "stream-guest"),
        volume::from_slider(59.0)
    );
    assert_eq!(volume::get(Kind::Voice, "stream-guest"), 1.0);
    click(&mut app);
    assert!(volume::muted(Kind::Stream, "stream-guest"));
    assert!(!volume::muted(Kind::Voice, "stream-guest"));
    assert!(saved().contains("stream-guest"));
    open(&mut app);
    let menu = app.win.menu.as_ref().unwrap();
    let row = menu
        .rows
        .iter()
        .find(|row| row.label == "Mute Stream")
        .unwrap();
    assert_eq!(row.check, Check::Box(true));
    click(&mut app);
    assert!(!volume::muted(Kind::Stream, "stream-guest"));
    assert!(saved().is_empty());
}

#[test]
fn the_signal_opens_the_connections_details_with_their_tabs() {
    use crate::call::{LinkEvent, LinkTab};
    let (mut app, _folder, _) = in_call();
    assert!(
        !crate::call::details::link_measured(app.ctx()),
        "the preview doesn't measure"
    );
    let stats = voice::LinkStats {
        pings: vec![40, 80],
        loss: Some(1.5),
        privacy_code: Some("123456789012345678901234567890".into()),
        stream: Some(voice::StreamStats {
            engine: "h264_nvenc".into(),
            codec: "H264".into(),
            captured: "2560×1440 screen".into(),
            width: 1920,
            height: 1080,
            fps: 60,
            target_kbps: 4000,
            sent_kbps: 3812,
            keyframe_requests: 2,
            packets: 1000,
            resent: 5,
        }),
        watching: Some(voice::WatchStats {
            decoder: "dav1d".into(),
            codec: "AV1".into(),
            width: 1280,
            height: 720,
            fps: 30,
            received_kbps: 2500,
            packets: 4000,
            lost: 8,
            repaired: 31,
            keyframe_requests: 1,
            dropped: 0,
        }),
    };
    app.client.app.state.voice.link = Some(voice::Link::new(move || stats.clone()));
    let _ = app.sync();
    assert!(crate::call::details::link_measured(app.ctx()));
    // The pointer on the signal reads the ping for its tooltip.
    let _ = crate::call::update(&mut app, Event::Link(LinkEvent::Pointed(true)));
    assert!(app.call.details.stats.is_some());
    let _ = crate::call::update(&mut app, Event::Open(Popup::Link));
    for words in [
        "Average ping:",
        "60 ms",
        "Last ping:",
        "80 ms",
        "1.5%",
        "100 ms",
        "50 ms",
        "Connection",
        "Secure connection",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "Privacy"), "alone, no code to compare");
    // Someone else joins to compare it with.
    let voice = &mut app.client.app.state.voice;
    let mut other = voice.participants[0].clone();
    other.id = "other".into();
    voice.participants.push(other);
    let _ = app.sync();
    interact(&mut app, |ui| {
        ui.click("Privacy").expect("the privacy tab");
    });
    assert_eq!(app.call.details.tab, LinkTab::Privacy);
    assert!(shows(&app, "Voice Privacy Code"));
    assert!(shows(&app, "67890"));
    let _ = crate::call::update(&mut app, Event::Link(LinkEvent::Copy));
    assert!(shows(&app, "Copied"));
    let _ = crate::call::update(&mut app, Event::Link(LinkEvent::CopiedDone));
    assert!(shows(&app, "Copy"));
    let _ = crate::call::update(&mut app, Event::Link(LinkEvent::Tab(LinkTab::Stream)));
    for words in [
        "Sharing",
        "NVENC on the GPU",
        "H264",
        "2560×1440 screen",
        "1920×1080 at 60 fps",
        "3.8 Mbit/s",
        "4.0 Mbit/s",
        "5 (0.5%)",
        "Watching",
        "dav1d on the CPU",
        "1280×720 at 30 fps",
        "2.5 Mbit/s",
        "8 (0.2%)",
        "Copy diagnostics",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    let _ = crate::call::update(&mut app, Event::Link(LinkEvent::Diagnostics));
    assert!(shows(&app, "Copied"));
    let _ = crate::call::update(&mut app, Event::Link(LinkEvent::CopiedDone));
    // Closed with the pointer gone, nothing is copied out of the call.
    let _ = crate::call::update(&mut app, Event::Link(LinkEvent::Pointed(false)));
    let _ = crate::call::update(&mut app, Event::Close);
    assert!(app.call.details.stats.is_none());
    assert_eq!(app.call.details.tab, LinkTab::Connection);
}

/// Connection details show the voice host. A Discord DM's region picker
/// opens from the call options.
#[test]
fn a_dm_calls_region_is_available_from_call_options() {
    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        let riley = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "riley")
            .expect("Riley's DM");
        let riley = std::sync::Arc::make_mut(riley);
        riley.capabilities.dm_calls = true;
        assert!(riley.direct);
        state.voice.room = Some("riley".into());
        state.voice.server_host = Some("c-otp01-cc88ee98".into());
        state.discord_online = true;
        state.call_regions = Some(Ok(vec![
            yapfast_core::chat::VoiceRegion {
                id: "bucharest".into(),
                name: "Bucharest".into(),
            },
            yapfast_core::chat::VoiceRegion {
                id: "tel-aviv".into(),
                name: "Tel Aviv".into(),
            },
        ]));
    });
    app.client.dispatch(Action::Open("riley".into()));
    let _ = app.sync();
    assert!(!shows(&app, "Region"), "nothing above the DM's call");
    let _ = crate::call::update(&mut app, Event::Open(Popup::Link));
    assert!(shows(&app, "c-otp01-cc88ee98"));
    assert!(!shows(&app, "Region:"));
    let _ = crate::call::update(&mut app, Event::Open(Popup::MoreOptions));
    assert!(shows(&app, "Region:"));
    assert!(shows(&app, "Automatic"));
    super::change(&mut app, |state| {
        let riley = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "riley")
            .expect("Riley's DM");
        std::sync::Arc::make_mut(riley).call_region = Some("bucharest".into());
    });
    assert!(shows(&app, "Bucharest"));
    let _ = crate::call::update(&mut app, Event::ToggleRegionPicker("riley".into()));
    assert_eq!(app.call.region_picker.as_deref(), Some("riley"));
    assert!(shows(&app, "Tel Aviv"), "the menu lists Discord's regions");
    let _ = crate::call::update(&mut app, Event::Close);
    assert_eq!(app.call.region_picker, None, "closes with call options");
    assert!(!shows(&app, "Region:"));
}

#[test]
fn the_banners_show_over_a_voice_channels_call_too() {
    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        state.notice = Some("Discord asked Yapfast to slow down.".into());
    });
    assert!(crate::call::stage::voice_panel(&app), "the call's view");
    assert!(shows(&app, "Discord asked Yapfast to slow down."));
}

#[test]
fn cameras_are_made_at_the_windows_pixels_on_a_scaled_display() {
    let (mut app, _folder, _) = in_call();
    let feed = yapfast_core::picture::Feed::new();
    let camera = feed.clone();
    super::change(&mut app, move |state| {
        state.voice.participants[0].video = Some(camera);
    });
    let (width, height) = feed.shown_at().expect("made for its tile");
    let id = app.shell.window.expect("the window");
    let _ = app.update(crate::app::Message::Shell(crate::shell::Event::Scaled(
        id, 2.0,
    )));
    let (wide, tall) = feed.shown_at().expect("made for its tile");
    assert!(
        wide.abs_diff(width * 2) <= 1 && tall.abs_diff(height * 2) <= 1,
        "{width}x{height} at 100%, {wide}x{tall} at 200%"
    );
}

#[test]
fn a_camera_without_a_frame_yet_shows_their_picture_and_name() {
    let (mut app, _folder, _) = in_call();
    // Bob's camera is on, but no frame has come.
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.user = "Bob".into();
        bob.local = false;
        bob.video = Some(yapfast_core::picture::Feed::new());
        state.voice.participants.push(bob);
    });
    assert!(crate::call::stage::voice_panel(&app), "the call's view");
    // His tile has his name at its foot, over his picture, until the
    // first frame.
    assert!(shows(&app, "Bob"), "his tile's name");
}

/// Discord's picture in picture: its grip resizes it horizontally only,
/// from 200 px up to the window's room, and settles on the nearest 40 px
/// when let go.
#[test]
fn the_corner_pictures_grip_resizes_it_and_the_width_is_kept() {
    use crate::app::Message;
    let (mut app, folder, _) = in_call();
    // Bob's camera stays in the corner once the call is off screen.
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.local = false;
        bob.video = Some(yapfast_core::picture::Feed::new());
        state.voice.participants.push(bob);
    });
    app.client.dispatch(Action::SelectRoom("general".into()));
    let _ = app.sync();
    assert!(
        crate::call::corner::corner_view(&app).is_some(),
        "in the corner"
    );
    let width = |app: &App| crate::call::corner::corner_size(app).width;
    let size = crate::call::corner::corner_size(&app);
    assert_eq!((size.width, size.height), (320.0, 180.0), "as it comes");
    // Its grip, 90 px towards the window's middle: 90 px wider while
    // dragged, whatever the pointer does up or down, then 400 px, the
    // nearest 40, once let go.
    let grip = crate::call::corner::grip(&app).center();
    app.pressed.set(grip);
    let _ = app.update(Message::Call(Event::Grab));
    assert!(app.call.resize.is_some(), "its grip resizes it");
    for down in [0.0, 120.0, -60.0] {
        let _ = app.update(Message::Call(Event::DragTo(Point::new(
            grip.x - 90.0,
            grip.y + down,
        ))));
        assert_eq!(width(&app), 410.0, "across only, {down} px down");
    }
    let _ = app.update(Message::Call(Event::Drop));
    assert!(app.call.resize.is_none() && app.call.grab.is_none());
    assert_eq!(width(&app), 400.0, "settled on 40 px");
    assert_eq!(
        crate::layout::Layout::read(folder.path()).corner_width,
        Some(400.0),
        "kept"
    );
    // Up and down alone change nothing.
    let grip = crate::call::corner::grip(&app).center();
    app.pressed.set(grip);
    let _ = app.update(Message::Call(Event::Grab));
    let _ = app.update(Message::Call(Event::DragTo(Point::new(
        grip.x,
        grip.y + 200.0,
    ))));
    let _ = app.update(Message::Call(Event::Drop));
    assert_eq!(width(&app), 400.0, "the same");
    // Towards the window's edge it shrinks, to 200 px at least.
    let grip = crate::call::corner::grip(&app).center();
    app.pressed.set(grip);
    let _ = app.update(Message::Call(Event::Grab));
    let _ = app.update(Message::Call(Event::DragTo(Point::new(
        grip.x + 500.0,
        grip.y,
    ))));
    assert_eq!(width(&app), 200.0, "no narrower");
    let _ = app.update(Message::Call(Event::Drop));
    assert_eq!(width(&app), 200.0);
    // And as wide as the window has room for, no cap under it, in a window
    // with plenty of room.
    app.shell.frame = Size::new(3000.0, 2000.0);
    crate::window_bar::fit_window(&mut app);
    let room = crate::call::corner::room(&app);
    let grip = crate::call::corner::grip(&app).center();
    app.pressed.set(grip);
    let _ = app.update(Message::Call(Event::Grab));
    let _ = app.update(Message::Call(Event::DragTo(Point::new(
        grip.x - 5000.0,
        grip.y,
    ))));
    assert!(width(&app) > 960.0, "no 960 px cap: {}", width(&app));
    assert!(
        (width(&app) - room).abs() < 1.0,
        "the window's room, {room}: {}",
        width(&app)
    );
    let _ = app.update(Message::Call(Event::Drop));
    assert!(width(&app) > 960.0 && width(&app) % 40.0 == 0.0);
    // A smaller window narrows it to the room it settles on.
    app.shell.frame = Size::new(1000.0, 700.0);
    crate::window_bar::fit_window(&mut app);
    assert!(width(&app) < 960.0 && width(&app) % 40.0 == 0.0);
    // A click on its grip opens nothing, where one on the picture returns
    // to the call.
    let selected = app.client.state().selected.clone();
    app.pressed.set(crate::call::corner::grip(&app).center());
    let _ = app.update(Message::Call(Event::Grab));
    let _ = app.update(Message::Call(Event::Drop));
    assert_eq!(app.client.state().selected, selected, "no call opened");
    // Pressed on the picture instead, it's moved, not resized.
    let grip = crate::call::corner::grip(&app).center();
    app.pressed.set(Point::new(grip.x + 100.0, grip.y - 100.0));
    let _ = app.update(Message::Call(Event::Grab));
    assert!(
        app.call.grab.is_some() && app.call.resize.is_none(),
        "moved"
    );
    let _ = app.update(Message::Call(Event::Drop));
    // Its edges fall on the window's own pixels, at any zoom, so its
    // picture and the shade over it end on the same row.
    app.shell.zoom = 1.15;
    let size = crate::call::corner::corner_size(&app);
    let pixels = app.device_scale();
    for length in [size.width, size.height] {
        assert!(
            ((length * pixels).round() - length * pixels).abs() < 0.01,
            "{length} is a whole window pixel: {}",
            length * pixels
        );
    }
}

/// Sat top left, the corner picture's grip is its bottom right, over the
/// stop button's corner: a press there resizes, as the pointer says, and
/// doesn't stop the share; the button's middle still stops it.
#[test]
fn the_corner_pictures_grip_over_its_stop_button_resizes() {
    use crate::app::Message;
    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        state.voice.sharing = Some(voice::Sharing {
            phase: voice::SharePhase::Live,
            gpu_encoding_fallback: false,
            resolution: Default::default(),
            source_size: None,
            source_title: None,
            frames: std::sync::Arc::new(yapfast_core::frames::Frames::create(16, 16).unwrap()),
            viewers: vec![],
        });
    });
    app.client.dispatch(Action::SelectRoom("general".into()));
    let _ = app.sync();
    assert!(
        crate::call::corner::corner_view(&app).is_some(),
        "your screen in the corner"
    );
    app.call.left = true;
    app.call.bottom = false;
    let grip = crate::call::corner::grip(&app);
    let size = crate::call::corner::corner_size(&app);
    // The button: 32 px, 8 px in from the picture's bottom right, where
    // the grip ends.
    let corner = Point::new(grip.x + grip.width, grip.y + grip.height);
    let overlap = Point::new(corner.x - 15.0, corner.y - 15.0);
    let button = Point::new(corner.x - 24.0, corner.y - 24.0);
    assert!(grip.contains(overlap) && !grip.contains(button));
    assert!(size.width > 64.0);
    let press = |app: &App, at: Point| -> Vec<Message> {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        ui.point_at(at);
        let _ = ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    let stops = |messages: &[Message]| {
        messages
            .iter()
            .any(|message| matches!(message, Message::Call(Event::StopSharing)))
    };
    let grabs = |messages: &[Message]| {
        messages
            .iter()
            .any(|message| matches!(message, Message::Call(Event::Grab)))
    };
    let messages = press(&app, button);
    assert!(stops(&messages), "the button's middle stops the share");
    let quality = Point::new(button.x - 38.0, button.y);
    let messages = press(&app, quality);
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::Call(Event::StreamQuality)))
    );
    assert!(!stops(&messages) && !grabs(&messages));
    for message in messages {
        let _ = app.update(message);
    }
    assert!(
        shows(&app, "60 FPS"),
        "the preview opens the live quality menu"
    );
    app.win.menu = None;
    let messages = press(&app, overlap);
    assert!(
        grabs(&messages) && !stops(&messages),
        "the grip takes it, {} messages",
        messages.len()
    );
    for message in messages {
        let _ = app.update(message);
    }
    assert!(app.call.resize.is_some(), "resized, not stopped");
    assert!(app.client.state().voice.sharing.is_some());
}

fn voice_person(id: &str, name: &str) -> yapfast_core::chat::VoicePerson {
    yapfast_core::chat::VoicePerson {
        id: id.into(),
        name: name.into(),
        avatar: None,
        muted: false,
        deafened: false,
        server_muted: false,
        speaking_blocked: false,
        server_deafened: false,
        streaming: false,
        video: false,
        elsewhere: false,
        joined: None,
        style: None,
        tag: None,
    }
}

#[test]
fn a_streamer_click_follows_the_person_even_if_the_sidebar_changes() {
    let (mut app, _folder, room) = in_call();
    super::change(&mut app, |state| {
        let lounge = state.rooms.iter_mut().find(|r| r.id == room).unwrap();
        std::sync::Arc::make_mut(lounge).people = ["Bob Listed", "Ann Listed"]
            .map(|name| {
                let mut person = voice_person(name, name);
                person.streaming = true;
                person
            })
            .into();
    });
    let click = |app: &mut App, name: &str| {
        interact(app, |ui| {
            let at = last(ui, name);
            ui.point_at(at);
            ui.simulate(iced_test::simulator::click());
        });
    };
    click(&mut app, "Bob Listed");
    let due = app.call.stream_click.as_ref().unwrap().due;
    assert!(app.profiles.card.is_none());
    super::change(&mut app, |state| {
        let lounge = state.rooms.iter_mut().find(|r| r.id == room).unwrap();
        std::sync::Arc::make_mut(lounge).people.swap(0, 1);
    });
    click(&mut app, "Ann Listed");
    let _ = crate::call::update(&mut app, Event::StreamerProfile(due));
    assert!(app.profiles.card.is_none());
    let due = app.call.stream_click.as_ref().unwrap().due;
    let _ = crate::call::update(&mut app, Event::StreamerProfile(due));
    assert_eq!(app.profiles.card.as_ref().unwrap().user, "Ann Listed");
}

#[test]
fn double_clicking_a_streamer_focuses_the_stream_without_opening_a_profile() {
    let (mut app, _folder, room) = in_call();
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "bob".into();
        bob.person = "bob".into();
        bob.local = false;
        bob.streaming = true;
        state.voice.participants.push(bob);
    });
    let click = Event::ClickStreamer(room, "bob".into());
    let _ = crate::call::update(&mut app, click.clone());
    let due = app.call.stream_click.as_ref().unwrap().due;
    let _ = crate::call::update(&mut app, click);
    let _ = crate::call::update(&mut app, Event::StreamerProfile(due));
    assert_eq!(
        app.call.focus,
        Some(crate::call::Focus::Stream("bob".into()))
    );
    assert!(app.profiles.card.is_none());
}

#[test]
fn the_call_this_account_is_in_lists_it_first_under_its_channel() {
    let (mut app, _folder, room) = in_call();
    // Discord lists a channel's people by name; this account is among them.
    let you = app.client.state().voice.participants[0].person.clone();
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.local = false;
        state.voice.participants.push(bob);
        let lounge = state
            .rooms
            .iter_mut()
            .find(|listed| listed.id == room)
            .expect("Lounge");
        std::sync::Arc::make_mut(lounge).people = vec![
            voice_person("ann", "Ann Listed"),
            voice_person("bob", "Bob Listed"),
            voice_person(&you, "Zed Listed"),
        ];
    });
    let mut at = Vec::new();
    interact(&mut app, |ui| {
        for name in ["Zed Listed", "Ann Listed", "Bob Listed"] {
            at.push(last(ui, name).y);
        }
    });
    // This account first, then the call's others in its order, then
    // anyone the call hasn't got yet.
    assert!(at[0] < at[2] && at[2] < at[1], "{at:?}");
}

#[test]
fn this_accounts_own_row_marks_its_mute_deafening_camera_and_stream() {
    use crate::sidebar::voice::Marks;
    let (app, _folder, _) = in_call();
    let mut me = app.client.state().voice.participants[0].clone();
    assert!(me.local);
    // Discord's listing, not yet caught up with any of it.
    let listed = yapfast_core::chat::VoicePerson {
        id: me.person.clone(),
        name: me.user.clone(),
        ..Default::default()
    };
    me.muted = true;
    me.deafened = true;
    me.streaming = true;
    me.video = Some(yapfast_core::picture::Feed::new());
    let own = Marks::of(&listed, Some(&me));
    assert!(own.muted && own.deafened && own.streaming && own.video);
    // Unmuting in the call clears the mark, whatever the listing says.
    me.muted = false;
    me.deafened = false;
    let stale = yapfast_core::chat::VoicePerson {
        muted: true,
        deafened: true,
        ..listed.clone()
    };
    let own = Marks::of(&stale, Some(&me));
    assert!(!own.muted && !own.deafened);
    // Joined on this client, so not dimmed as another client's.
    let elsewhere = yapfast_core::chat::VoicePerson {
        elsewhere: true,
        ..listed
    };
    assert!(!Marks::of(&elsewhere, Some(&me)).elsewhere);
    // Someone else's row keeps what Discord lists.
    me.local = false;
    assert_eq!(Marks::of(&stale, Some(&me)), Marks::of(&stale, None));
    assert!(Marks::of(&elsewhere, None).elsewhere);
}

#[test]
fn the_large_tile_full_screen_puts_the_window_full_screen() {
    use crate::app::Message;
    use iced::keyboard::{Key, key};
    let (mut app, _folder, _) = in_call();
    let id = app.shell.window.expect("a window");
    let _ = app.update(Message::Call(Event::Focus(Some(0))));
    assert_eq!(app.call.screen, None, "large isn't full screen");
    let _ = app.update(Message::Call(Event::Full(true)));
    assert_eq!(
        app.call.screen,
        Some((id, false)),
        "the window goes full screen"
    );
    // Escape leaves it, and the window goes back.
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert!(!app.call.full);
    assert_eq!(app.call.screen, None);
    // A window the desktop made full screen is left so.
    app.shell.full_screen = true;
    let _ = app.update(Message::Call(Event::Full(true)));
    assert_eq!(app.call.screen, Some((id, true)));
    // Leaving the call leaves full screen too.
    let _ = app.update(Message::Call(Event::Leave));
    assert!(!crate::call::stage::full_shown(&app));
    assert_eq!(app.call.screen, None);
}

#[test]
fn f11_with_the_large_tile_full_screen_leaves_full_screen() {
    use crate::{app::Message, shortcuts::Shortcut};
    use iced::keyboard::{
        Modifiers,
        key::{Code, Physical},
    };
    let (mut app, _folder, _) = in_call();
    let id = app.shell.window.expect("a window");
    let _ = app.update(Message::Call(Event::Focus(Some(0))));
    // From a window, and from one already full screen.
    for already in [false, true] {
        app.shell.full_screen = already;
        let _ = app.update(Message::Call(Event::Full(true)));
        assert_eq!(app.call.screen, Some((id, already)));
        let _ = app.update(Message::Shortcut(
            Shortcut::Fullscreen,
            Physical::Code(Code::F11),
            Modifiers::empty(),
            id,
        ));
        assert!(!app.call.full, "the tile is back in the call");
        assert_eq!(app.call.screen, None);
        assert!(app.call.focus.is_some(), "and still the large one");
    }
}

#[test]
fn a_window_closed_with_the_large_tile_full_screen_opens_again_as_a_window() {
    use crate::app::Message;
    let (mut app, _folder, _) = in_call();
    let id = app.shell.window.expect("a window");
    let _ = app.update(Message::Call(Event::Focus(Some(0))));
    let _ = app.update(Message::Call(Event::Full(true)));
    // As the window said, once it was.
    app.shell.full_screen = true;
    // Closed, as to the tray.
    let _ = app.update(Message::Shell(crate::shell::Event::Closed(id)));
    assert!(!app.call.full, "the tile is back in the call");
    assert_eq!(app.call.screen, None);
    assert!(!app.shell.full_screen, "the next window isn't full screen");
}

#[test]
fn both_live_stream_quality_menus_mark_the_current_format_and_filter_presets() {
    use crate::{call::stage::Focus, controls::Check, menus::MenuAct};
    let (mut app, _folder, room) = in_call();
    super::change(&mut app, |state| {
        state.voice.quality.fps = 60;
        state.voice.sharing = Some(voice::Sharing {
            phase: voice::SharePhase::Live,
            gpu_encoding_fallback: false,
            resolution: voice::Resolution::P720,
            source_size: Some((1280, 720)),
            source_title: Some("Screen 2".into()),
            frames: std::sync::Arc::new(yapfast_core::frames::Frames::create(16, 16).unwrap()),
            viewers: vec![],
        });
    });

    let _ = crate::call::update(&mut app, Event::StreamQuality);
    let format = |rows: &[crate::menus::MenuRow]| {
        rows.iter()
            .map(|row| (row.act.clone(), row.check))
            .collect::<Vec<_>>()
    };
    let quick = format(&app.win.menu.as_ref().expect("quality dropdown").rows);
    assert!(quick.contains(&(MenuAct::StreamFps(5), Check::Radio(false))));
    assert!(quick.contains(&(MenuAct::StreamFps(60), Check::Radio(true))));
    assert!(quick.contains(&(
        MenuAct::StreamResolution(voice::Resolution::P720),
        Check::Radio(true)
    )));
    assert!(quick.contains(&(
        MenuAct::StreamResolution(voice::Resolution::Source),
        Check::Radio(false)
    )));
    assert!(
        !quick
            .iter()
            .any(|(act, _)| *act == MenuAct::StreamResolution(voice::Resolution::P1080))
    );

    let _ = crate::call::update(
        &mut app,
        Event::TileMenu(
            room,
            "preview-alice".into(),
            Focus::OwnScreen,
            Point::new(400.0, 300.0),
        ),
    );
    let menu = app.win.menu.as_ref().expect("local stream tile menu");
    let quality = menu
        .rows
        .iter()
        .find(|row| row.label == "Stream Quality")
        .expect("quality submenu");
    assert_eq!(quick, format(&quality.submenu));

    let _ = crate::call::update(&mut app, Event::StreamSettings);
    let menu = app.win.menu.as_ref().expect("stream settings");
    assert_eq!(
        menu.rows
            .iter()
            .map(|row| row.label.as_ref())
            .collect::<Vec<_>>(),
        [
            "Stop Streaming",
            "Change Stream",
            "Stream Quality",
            "Share Stream Audio"
        ],
    );
    assert_eq!(quick, format(&menu.rows[2].submenu));
    let _ = app.update(crate::app::Message::Menu(crate::menus::Event::Choose(3)));
    assert_eq!(
        app.client.state().voice.stream_audio,
        voice::StreamAudio::Off
    );
    assert!(app.client.state().voice.sharing.is_some());

    super::change(&mut app, |state| {
        state.voice.sharing.as_mut().unwrap().source_size = Some((640, 360));
        state.voice.quality.fps = 24;
    });
    let _ = crate::call::update(&mut app, Event::StreamQuality);
    let menu = app.win.menu.as_ref().unwrap();
    for label in ["720p", "24 FPS"] {
        let current = menu.rows.iter().find(|row| row.label == label).unwrap();
        assert_eq!(current.check, Check::Radio(true));
        assert!(current.disabled);
    }

    app.win.menu = None;
    let _ = crate::call::update(&mut app, Event::Open(Popup::MoreOptions));
    assert!(shows(&app, "Grid View"));
    assert!(shows(&app, "Voice & Video Settings"));
}

#[test]
fn stream_audio_can_change_while_sharing_without_picking_a_new_source() {
    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        state.voice.stream_audio = voice::StreamAudio::Window(42);
        state.voice.sharing = Some(voice::Sharing {
            phase: voice::SharePhase::Live,
            gpu_encoding_fallback: false,
            resolution: Default::default(),
            source_size: None,
            source_title: None,
            frames: std::sync::Arc::new(yapfast_core::frames::Frames::create(16, 16).unwrap()),
            viewers: vec![],
        });
    });
    let _ = crate::call::update(&mut app, Event::Open(Popup::Share));
    let count = app.call.share_listing.expect("listing");
    // An empty listing on Wayland goes straight to the portal. Keep
    // the audio choices open with one available, unselected source.
    let _ = crate::call::update(&mut app, listed(count));
    assert_eq!(app.call.popup, Some(Popup::Share));
    assert_eq!(app.call.share.as_ref().and_then(|share| share.pick), None);
    // A live stream keeps its quality: only the audio has a row, whose
    // choices say they apply at once.
    assert!(shows(&app, "Audio") && shows(&app, "Switch"));
    for hidden in ["Resolution", "Frame rate", "Higher quality"] {
        assert!(!super::present(&app, hidden), "{hidden}");
    }
    point_at(&mut app, "Audio");
    assert_eq!(side(&app), None);
    interact(&mut app, |ui| {
        ui.click("Audio").expect("the audio row");
    });
    assert!(shows(&app, "Changes apply immediately"));
    interact(&mut app, |ui| {
        ui.click("Audio").expect("close the audio list");
    });
    assert_eq!(side(&app), None);
    assert_eq!(app.call.popup, Some(Popup::Share));
    interact(&mut app, |ui| {
        ui.click("Audio").expect("reopen the audio list");
    });
    interact(&mut app, |ui| {
        ui.click("No audio").expect("a choice");
    });
    assert_eq!(
        app.client.state().voice.stream_audio,
        voice::StreamAudio::Off
    );
    assert_eq!(app.call.popup, Some(Popup::Share));
    assert_eq!(side(&app), None);
    assert!(shows(&app, "No audio"), "the row names it");

    let _ = crate::call::update(&mut app, Event::StreamSettings);
    let _ = app.update(crate::app::Message::Menu(crate::menus::Event::Choose(3)));
    assert_eq!(
        app.client.state().voice.stream_audio,
        voice::StreamAudio::Window(42),
        "Share Stream Audio restores the application muted in Change Stream"
    );
}

#[test]
fn the_voice_menu_keeps_moderation_in_reach_and_places_the_slider_by_mute() {
    use yapfast_core::application::member_server;
    let (mut app, _folder) = preview();
    app.client.app = member_server(&["30"]);
    app.layout.developer_mode = true;
    let _ = app.sync();
    let lounge = "discord:10:12";
    let _ = crate::call::update(
        &mut app,
        Event::Person(lounge.into(), "4".into(), Point::new(400.0, 300.0)),
    );
    let menu = app.win.menu.as_ref().expect("Dave's voice menu");
    assert_eq!(
        menu.rows
            .iter()
            .map(|row| row.label.as_ref())
            .collect::<Vec<_>>(),
        [
            "Profile",
            "Message",
            "User volume",
            "Mute",
            "Mute Soundboard",
            "Disable Video",
            "Move to",
            "Server mute",
            "Server deafen",
            "Disconnect",
            "Copy ID"
        ]
    );
    assert!(menu.rows[7].separated);
    assert!(
        menu.rows[7..10]
            .iter()
            .all(|row| row.danger && row.submenu.is_empty())
    );
    assert!(
        menu.rows
            .iter()
            .all(|row| row.icon.is_some() || matches!(row.act, crate::menus::MenuAct::Volume(..)))
    );
}

#[test]
fn disabling_a_popped_out_camera_keeps_the_screen_share_and_remembers_the_choice() {
    use crate::{
        app::Message,
        call::stage::{Focus, stream_key},
        controls::Check,
    };
    let (mut app, folder, room) = in_call();
    let feed = with_bob(&mut app);
    let device = "preview-bob";
    super::change(&mut app, move |state| {
        state.voice.participants[1].streaming = true;
        state.voice.watching.push(voice::Watching {
            user: device.into(),
            name: "Bob".into(),
            opening: false,
            frames: Some(std::sync::Arc::new(
                yapfast_core::frames::Frames::create(16, 16).unwrap(),
            )),
            viewers: vec![],
        });
    });
    let tile = Focus::Person(device.into());
    let _ = crate::call::update(&mut app, Event::PopOut(tile.clone()));
    let id = app.call.popouts[0].id;
    let saved = || {
        crate::layout::Layout::read(folder.path())
            .voice
            .video_disabled_people
    };
    let toggle = |app: &mut App, checked| {
        let _ = crate::call::update(
            app,
            Event::PopoutMenu(id, room.clone(), device.into(), Point::new(40.0, 40.0)),
        );
        let menu = app.win.menu.as_ref().expect("Bob's menu");
        let row = menu
            .rows
            .iter()
            .position(|row| row.label == "Disable Video")
            .expect("camera toggle");
        assert_eq!(menu.rows[row].check, Check::Box(checked));
        let _ = app.update(Message::Menu(crate::menus::Event::Choose(row)));
    };
    assert!(feed.shown_at().is_some() && feed.shown_large());
    assert!(app.video.looks_at(&stream_key(device)));
    toggle(&mut app, false);
    assert!(
        saved().contains("bob"),
        "saved under the user id across devices"
    );
    assert_eq!(feed.shown_at(), None);
    assert!(!feed.shown_large() && !app.video.looks_at(device));
    assert_eq!(
        crate::call::popout::pop_out_label(&app, &tile),
        "Pop Out User"
    );
    assert!(
        app.video.looks_at(&stream_key(device)),
        "still watching Bob's stream"
    );
    toggle(&mut app, true);
    assert!(saved().is_empty());
    assert!(feed.shown_at().is_some() && feed.shown_large());
    assert!(app.video.looks_at(device) && app.video.looks_at(&stream_key(device)));
}

#[test]
fn hiding_members_collapses_the_strip_stops_hidden_cameras_and_toggles_back() {
    use crate::call::stage::MEMBERS_TOGGLE;
    use iced::widget::Id;
    use iced_test::selector::Candidate;

    let (mut app, _folder, _) = in_call();
    let bob_feed = yapfast_core::picture::Feed::new();
    let bob_camera = bob_feed.clone();
    super::change(&mut app, move |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.user = "Bob".into();
        bob.local = false;
        bob.video = Some(bob_camera);
        state.voice.participants.push(bob);
    });
    app.shell.frame = Size::new(1400.0, 760.0);
    crate::window_bar::fit_window(&mut app);
    crate::call::stage::place_videos(&mut app);

    let on_stage = |app: &App, name: &str| {
        let left = crate::conversation::chat_left(app);
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        let mut found = false;
        let _ = ui.find(|candidate: Candidate<'_>| {
            if let Candidate::Text {
                content,
                visible_bounds: Some(bounds),
                ..
            } = candidate
                && content == name
                && bounds.x >= left
            {
                found = true;
            }
            None::<()>
        });
        found
    };

    // Grid mode has no strip to hide.
    interact(&mut app, |ui| {
        assert!(ui.find(Id::new(MEMBERS_TOGGLE)).is_err());
    });

    // Focus the local tile: Bob sits in the bottom strip and his camera decodes.
    let _ = crate::call::update(&mut app, Event::Focus(Some(0)));
    let (_, _, before_tiles, _) = crate::call::stage::stage(&app);
    assert!(before_tiles[1].width > 0.0 && before_tiles[1].height > 0.0);
    assert!(bob_feed.shown_at().is_some(), "strip camera decodes");
    assert!(on_stage(&app, "Bob"), "Bob shows in the strip");

    let mut shown_toggle = None;
    interact(&mut app, |ui| {
        let target = ui
            .find(Id::new(MEMBERS_TOGGLE))
            .expect("Hide Members button");
        let bounds = target.visible_bounds().expect("in view");
        assert_eq!(bounds.size(), Size::new(60.0, 32.0));
        let tip_area = Rectangle::new(
            Point::new(bounds.x - 40.0, bounds.y - 44.0),
            Size::new(140.0, 38.0),
        );
        assert!(
            super::hover_draws(ui, bounds.center(), tip_area),
            "Hide Members tooltip"
        );
        shown_toggle = Some(bounds);
    });
    interact(&mut app, |ui| {
        ui.click(Id::new(MEMBERS_TOGGLE))
            .expect("click Hide Members");
    });

    assert!(crate::call::members_hidden(&app));
    let (_, _, after_tiles, _) = crate::call::stage::stage(&app);
    assert_eq!(after_tiles[1].size(), Size::ZERO);
    assert_eq!(
        bob_feed.shown_at(),
        None,
        "hidden participant camera stops decoding"
    );
    assert!(after_tiles[0].height > before_tiles[0].height);
    assert!(after_tiles[0].width > before_tiles[0].width);
    assert!(!on_stage(&app, "Bob"), "Bob is hidden from the stage");

    interact(&mut app, |ui| {
        let target = ui
            .find(Id::new(MEMBERS_TOGGLE))
            .expect("Show Members button");
        let bounds = target.visible_bounds().expect("in view");
        assert_eq!(bounds.size(), Size::new(60.0, 32.0));
        assert!(
            bounds.y > shown_toggle.unwrap().y,
            "Show Members sits just above the controls"
        );
        let tip_area = Rectangle::new(
            Point::new(bounds.x - 40.0, bounds.y - 44.0),
            Size::new(140.0, 38.0),
        );
        assert!(
            super::hover_draws(ui, bounds.center(), tip_area),
            "Show Members tooltip"
        );
    });
    interact(&mut app, |ui| {
        ui.click(Id::new(MEMBERS_TOGGLE))
            .expect("click Show Members");
    });

    assert!(!crate::call::members_hidden(&app));
    let (_, _, restored_tiles, _) = crate::call::stage::stage(&app);
    assert_eq!(restored_tiles, before_tiles);
    assert!(
        bob_feed.shown_at().is_some(),
        "participant camera resumes decoding"
    );
    assert!(on_stage(&app, "Bob"), "Bob returns to the strip");

    // The channel keeps its choice after the call is left, as Discord's
    // client keeps it while it runs.
    let _ = crate::call::update(&mut app, Event::ToggleMembers);
    assert!(crate::call::members_hidden(&app));
    let room = app.client.state().voice.room.clone().expect("in a call");
    let _ = crate::call::update(&mut app, Event::Leave);
    assert!(app.call.members_hidden.contains(&room));
}

/// A call tile's name takes its person's display name style's font, as
/// the call's voice channel lists them by user id; anyone else's is bold.
#[test]
fn a_call_tiles_name_takes_its_persons_style_font() {
    use std::sync::Arc;
    use yapfast_core::chat::{NameStyle, VoicePerson};
    let (mut app, _folder) = preview();
    super::change(&mut app, |state| {
        state.voice.room = Some("party-voice".into());
        let party = state
            .rooms
            .iter_mut()
            .find(|room| room.id == "party-voice")
            .expect("the preview's Party");
        Arc::make_mut(party).people = vec![VoicePerson {
            id: "riley".into(),
            name: "Riley".into(),
            style: Some(Arc::new(NameStyle::new(12, 2, &[0xff00ff]))),
            ..Default::default()
        }];
    });
    let riley = crate::call::stage::call_name_font(&app, "riley");
    assert_eq!(riley.family, iced::font::Family::Name("Tempo"));
    let other = crate::call::stage::call_name_font(&app, "sam");
    assert_eq!(other, crate::fonts::BOLD);
}

/// Up to nine people fit the stage under the preview's line and over the
/// controls: every one's name shows whole, none cut off at the stage's foot
/// or behind the controls, in a small window and a large one.
#[test]
fn everyone_in_a_call_of_nine_shows_by_name_over_the_controls() {
    let names = ["Ada", "Bea", "Cy", "Dot", "Eli", "Fay", "Gus", "Hal", "Ivy"];
    for (width, height) in [(900.0, 640.0), (1120.0, 760.0), (1440.0, 900.0)] {
        let (mut app, _folder, _) = in_call();
        app.shell.frame = Size::new(width, height);
        crate::window_bar::fit_window(&mut app);
        super::change(&mut app, |state| {
            let voice = &mut state.voice;
            let mut template = voice.participants[0].clone();
            template.local = false;
            template.video = None;
            template.streaming = false;
            voice.participants.truncate(1);
            for (index, name) in names.iter().enumerate().skip(1) {
                let mut person = template.clone();
                person.id = format!("person-{index}");
                person.person = person.id.clone();
                person.user = (*name).to_owned();
                voice.participants.push(person);
            }
        });
        let local = app.client.state().voice.participants[0].user.clone();
        for name in names.iter().skip(1).chain([&local.as_str()]) {
            assert!(shows(&app, name), "{name} in {width}x{height}");
        }
    }
}

#[test]
fn the_own_stream_preview_follows_its_tile_and_the_corner() {
    use crate::app::Message;
    use crate::call::stage::{self, OWN_SCREEN};
    use std::sync::Arc;
    use yapfast_core::frames::Frames;

    let (mut app, _folder, _) = in_call();
    super::change(&mut app, |state| {
        state.voice.sharing = Some(voice::Sharing {
            phase: voice::SharePhase::Live,
            gpu_encoding_fallback: false,
            resolution: Default::default(),
            source_size: None,
            source_title: None,
            frames: Arc::new(Frames::create(16, 16).unwrap()),
            viewers: vec![],
        });
        let template = state.voice.participants[0].clone();
        state.voice.participants.extend((0..12).map(|index| {
            let mut person = template.clone();
            person.id = format!("person-{index}");
            person.person = person.id.clone();
            person.local = false;
            person.video = None;
            person.streaming = false;
            person
        }));
    });

    app.call.stage_seen.set(Some(Size::new(640.0, 180.0)));
    let _ = crate::call::update(&mut app, Event::Focus(None));
    assert!(app.video.looks_at(OWN_SCREEN));
    let room = app.client.state().voice.room.clone().unwrap();
    let user = app.client.state().voice.participants[0].id.clone();
    for checked in [true, false] {
        let _ = crate::call::update(
            &mut app,
            Event::TileMenu(
                room.clone(),
                user.clone(),
                stage::Focus::OwnScreen,
                Point::new(200.0, 100.0),
            ),
        );
        let menu = app.win.menu.as_ref().unwrap();
        let (index, row) = menu
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.label == "Show My Screen Share")
            .unwrap();
        assert_eq!(row.check, crate::controls::Check::Box(checked));
        let _ = app.update(Message::Menu(crate::menus::Event::Choose(index)));
        assert_eq!(app.video.looks_at(OWN_SCREEN), !checked);
        assert!(app.client.state().voice.sharing.is_some());
        if checked {
            assert!(shows(&app, "This stream has been hidden."));
        }
    }
    // Hidden while large, it goes back to the grid; a click on its tile shows it
    // again, large.
    let _ = crate::call::update(&mut app, Event::Focus(Some(0)));
    assert_eq!(app.call.focus, Some(stage::Focus::OwnScreen));
    let _ = crate::call::update(&mut app, Event::ToggleOwnScreen);
    assert_eq!(app.call.focus, None);
    assert!(!app.video.looks_at(OWN_SCREEN));
    let _ = crate::call::update(&mut app, Event::Focus(Some(0)));
    assert!(!app.call.hide_own_screen);
    assert!(app.video.looks_at(OWN_SCREEN));
    let _ = crate::call::update(&mut app, Event::Focus(None));

    app.call.stage_seen.set(Some(Size::new(640.0, 180.0)));
    let (_, _, tiles, content) = stage::stage(&app);
    let scroll = content - stage::stage_size(&app).height;
    assert!(scroll >= tiles[0].y + tiles[0].height);
    let _ = crate::call::update(&mut app, Event::Scrolled(scroll));
    assert!(!app.video.looks_at(OWN_SCREEN));
    let _ = crate::call::update(&mut app, Event::Scrolled(0.0));
    assert!(app.video.looks_at(OWN_SCREEN));

    let _ = crate::call::update(&mut app, Event::Focus(Some(2)));
    let _ = crate::call::update(&mut app, Event::Full(true));
    assert!(!app.video.looks_at(OWN_SCREEN));

    let _ = crate::call::update(&mut app, Event::Full(false));
    app.client.dispatch(Action::SelectRoom("general".into()));
    let _ = app.sync();
    assert!(app.video.looks_at(OWN_SCREEN));
    let _ = crate::call::update(&mut app, Event::ToggleOwnScreen);
    assert!(!app.video.looks_at(OWN_SCREEN));
    assert!(shows(&app, "This stream has been hidden."));
    let _ = crate::call::update(&mut app, Event::ToggleOwnScreen);
    assert!(app.video.looks_at(OWN_SCREEN));

    let _ = crate::call::update(&mut app, Event::PopOut(stage::Focus::OwnScreen));
    let id = app.call.popouts[0].id;
    let _ = crate::call::update(
        &mut app,
        Event::PopoutMenu(id, room, user, Point::new(40.0, 40.0)),
    );
    let rows = &app.win.menu.as_ref().unwrap().rows;
    assert_eq!(rows[0].label, "Show My Screen Share");
    assert_eq!(rows[0].check, crate::controls::Check::Box(true));
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(0)));
    assert!(!app.video.looks_at(OWN_SCREEN));
    assert_eq!(app.call.popouts[0].id, id);
    assert!(app.client.state().voice.sharing.is_some());
    let _ = crate::call::update(&mut app, Event::ToggleOwnScreen);
    assert!(app.video.looks_at(OWN_SCREEN));
}

/// Several streams watched at once, as Discord's client allows: one
/// watched in place of another shows large, one beside it leaves what's
/// large, one stopped while large leaves the grid; each tile's frames are
/// looked for only while it's in sight, and the corner shows the stream
/// watched last.
#[test]
fn several_streams_watched_share_the_stage_and_only_those_in_sight_decode() {
    use crate::call::stage::{Focus, Pip, stream_key};
    use std::sync::Arc;
    use yapfast_core::frames::Frames;

    let (mut app, _folder, _) = in_call();
    let bob_frames = Arc::new(Frames::create(16, 16).unwrap());
    let cy_frames = Arc::new(Frames::create(16, 16).unwrap());
    let streamer = |state: &yapfast_core::application::AppState, id: &str, name: &str| {
        let mut person = state.voice.participants[0].clone();
        person.id = id.into();
        person.person = id.into();
        person.user = name.into();
        person.local = false;
        person.streaming = true;
        person.video = None;
        person
    };
    let watching = |id: &str, name: &str, frames: &Arc<Frames>| voice::Watching {
        user: id.into(),
        name: name.into(),
        opening: false,
        frames: Some(frames.clone()),
        viewers: vec![],
    };
    let (bob, cy) = ("preview-bob", "preview-cy");
    super::change(&mut app, |state| {
        let people = [streamer(state, bob, "Bob"), streamer(state, cy, "Cy")];
        state.voice.participants.extend(people);
    });
    app.shell.frame = Size::new(1400.0, 760.0);
    crate::window_bar::fit_window(&mut app);

    // Bob's alone: it shows large.
    let bob_watched = watching(bob, "Bob", &bob_frames);
    super::change(&mut app, move |state| {
        state.voice.watching = vec![bob_watched];
    });
    assert_eq!(app.call.focus, Some(Focus::Stream(bob.into())));
    // Cy's beside it leaves Bob's large, and both decode for their tiles.
    let cy_watched = watching(cy, "Cy", &cy_frames);
    super::change(&mut app, move |state| state.voice.watching.push(cy_watched));
    assert_eq!(app.call.focus, Some(Focus::Stream(bob.into())));
    assert!(app.video.looks_at(&stream_key(bob)));
    assert!(app.video.looks_at(&stream_key(cy)), "in the strip");
    // Full screen shows Bob's alone, and Cy's isn't looked at.
    let _ = crate::call::update(&mut app, Event::Full(true));
    assert!(app.video.looks_at(&stream_key(bob)));
    assert!(!app.video.looks_at(&stream_key(cy)), "nothing shows it");
    let _ = crate::call::update(&mut app, Event::Full(false));
    assert!(app.video.looks_at(&stream_key(cy)));

    // Off screen, the corner shows the one watched last.
    let _ = crate::call::update(&mut app, Event::Focus(None));
    app.client.dispatch(Action::SelectRoom("general".into()));
    let _ = app.sync();
    let corner = crate::call::stage::corner(&app);
    let cy_place = app
        .client
        .state()
        .voice
        .participants
        .iter()
        .position(|person| person.id == cy);
    assert_eq!(Some(corner), cy_place.map(Pip::Watched));
    assert!(app.video.looks_at(&stream_key(cy)));
    assert!(!app.video.looks_at(&stream_key(bob)), "not in the corner");

    // Back in the call, Bob's large; stopping it leaves the grid.
    let _ = crate::call::update(&mut app, Event::OpenCall);
    app.call.focus = Some(Focus::Stream(bob.into()));
    super::change(&mut app, |state| {
        state.voice.watching.retain(|watching| watching.user != bob);
    });
    assert_eq!(app.call.focus, None, "the grid, with Cy's in it");
}

/// The volume beside Mute Stream on a watched stream's tile: it shows with
/// the pointer on the tile, the wheel over it changes and keeps it, a change
/// unmutes the stream, and none of it is a click on the tile.
#[test]
fn a_streams_volume_changes_from_its_tile() {
    use crate::call::stage::{STREAM_VOLUME, stream_volume, wheel_volume};
    use iced::{Event as Input, mouse, widget::Id};
    use yapfast_core::volume::{Kind, muted};
    let (mut app, folder, _) = in_call();
    let _volumes = crate::layout::tests::hold_volumes();
    let bob = "volume-bob";
    super::change(&mut app, |state| {
        for (id, name) in [(bob, "Bob"), ("volume-cy", "Cy")] {
            let mut person = state.voice.participants[0].clone();
            (person.id, person.person, person.user) = (id.into(), id.into(), name.into());
            (person.local, person.streaming, person.video) = (false, true, None);
            state.voice.participants.push(person);
            state.voice.watching.push(voice::Watching {
                user: id.into(),
                name: name.into(),
                opening: false,
                frames: None,
                viewers: vec![],
            });
        }
    });
    app.shell.frame = Size::new(1400.0, 760.0);
    crate::window_bar::fit_window(&mut app);
    let stored = || crate::layout::Layout::read(folder.path()).voice;
    // At the group's right end, where the button is, open or not.
    let over = |app: &mut App, input: Vec<Input>| {
        interact(app, |ui| {
            let group = ui.find(Id::new(STREAM_VOLUME)).expect("the volume");
            let bounds = group.visible_bounds().expect("in view");
            let at = Point::new(bounds.x + bounds.width - 16.0, bounds.center_y());
            ui.point_at(at);
            let moved = Input::Mouse(mouse::Event::CursorMoved { position: at });
            let _ = ui.simulate(std::iter::once(moved).chain(input));
        });
    };
    let wheel = |y| {
        Input::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y },
        })
    };

    interact(&mut app, |ui| {
        assert!(ui.find(Id::new(STREAM_VOLUME)).is_err(), "nothing pointed");
    });
    let _ = crate::call::update(&mut app, Event::Point(1, true));
    assert_eq!(stream_volume(bob), 54, "Discord's default");
    assert!(shows(&app, "54%"), "its slider shows");
    over(&mut app, vec![wheel(-2.0)]);
    assert_eq!(stream_volume(bob), 44);
    assert!(shows(&app, "44%"));
    let kept = stored().stream_volumes.get(bob).copied().expect("kept");
    assert_eq!(stream_volume("volume-cy"), 54, "Cy's is Cy's");

    // The button mutes, leaving the volume and the tiles as they are, and a
    // change of volume is heard.
    let focus = app.call.focus.clone();
    over(&mut app, iced_test::simulator::click().collect());
    assert!(muted(Kind::Stream, bob));
    assert_eq!(stream_volume(bob), 44);
    assert_eq!(app.call.focus, focus);
    over(&mut app, vec![wheel(1.0)]);
    assert!(!muted(Kind::Stream, bob) && stored().muted_streams.is_empty());
    assert_eq!(stream_volume(bob), 49);

    // A drag that leaves the slider holds it open until it's let go.
    let kept_now = stored().stream_volumes.get(bob).copied();
    assert_ne!(kept_now, Some(kept));
    let person = || bob.to_owned();
    let _ = crate::call::update(&mut app, Event::StreamVolume(person(), 150, false));
    let _ = crate::call::update(&mut app, Event::Point(1, false));
    assert!(app.call.stream_volume.is_some() && shows(&app, "150%"));
    assert_eq!(stored().stream_volumes.get(bob).copied(), kept_now);
    let _ = crate::call::update(&mut app, Event::StreamVolume(person(), 150, true));
    assert!(app.call.stream_volume.is_none());
    assert_eq!(stream_volume(bob), 150);
    assert_ne!(stored().stream_volumes.get(bob).copied(), kept_now);

    assert_eq!(wheel_volume(398.0, 1.0), 400.0);
    assert_eq!(wheel_volume(3.0, -1.0), 0.0);
}

/// Bob, with this `id`, streaming to `viewers` people and this account,
/// which has his stream's first picture.
fn watch_bob(app: &mut App, id: &str, viewers: usize) {
    use yapfast_core::frames::Frames;
    let bob = id.to_owned();
    super::change(app, move |state| {
        let someone = |id: &str| {
            let mut person = state.voice.participants[0].clone();
            (person.id, person.person, person.user) = (id.into(), id.into(), "Bob".into());
            (person.local, person.streaming, person.video) = (false, false, None);
            person
        };
        let mut people = vec![voice::Participant {
            streaming: true,
            ..someone(&bob)
        }];
        people.extend((0..viewers).map(|viewer| someone(&format!("viewer-{viewer}"))));
        state.voice.watching = vec![voice::Watching {
            user: bob,
            name: "Bob".into(),
            opening: false,
            frames: Some(std::sync::Arc::new(Frames::create(16, 16).unwrap())),
            viewers: people[1..].iter().map(|person| person.id.clone()).collect(),
        }];
        state.voice.participants.truncate(1);
        state.voice.participants.extend(people);
    });
    app.shell.frame = Size::new(1400.0, 760.0);
    crate::window_bar::fit_window(app);
    app.video.show_blank(&crate::call::stage::stream_key(id));
}

/// A touchpad's few pixels at a time add up, also from the default volume,
/// which a volume a percent off snaps back to.
#[test]
fn a_slow_scroll_changes_a_streams_volume() {
    use crate::call::stage::stream_volume;
    let (mut app, _folder, _) = in_call();
    let _volumes = crate::layout::tests::hold_volumes();
    let bob = "slow-bob";
    let _ = crate::call::update(&mut app, Event::StreamVolumeOver(bob.into(), true));
    let mut turn = |notches: f32| {
        for _ in 0..100 {
            let wheel = Event::StreamVolumeWheel(bob.into(), notches);
            let _ = crate::call::update(&mut app, wheel);
        }
        stream_volume(bob)
    };
    assert_eq!(turn(0.02), 64);
    assert_eq!(turn(-0.02), 54);
    assert_eq!(turn(-0.02), 44);
    assert_eq!(turn(-1.0), 0, "and it stops at the ends");
    assert_eq!(turn(0.02), 10);
}

/// Turning a muted stream's volume to nothing leaves it muted, as in
/// Discord's client.
#[test]
fn a_muted_streams_volume_at_nothing_stays_muted() {
    use yapfast_core::volume::{Kind, muted};
    let (mut app, _folder, _) = in_call();
    let _volumes = crate::layout::tests::hold_volumes();
    let bob = || "muted-bob".to_owned();
    let _ = crate::call::update(&mut app, Event::ToggleStreamMute(bob()));
    assert!(muted(Kind::Stream, &bob()));
    let _ = crate::call::update(&mut app, Event::StreamVolume(bob(), 0, false));
    assert!(muted(Kind::Stream, &bob()));
    let _ = crate::call::update(&mut app, Event::StreamVolume(bob(), 1, false));
    assert!(!muted(Kind::Stream, &bob()));
}

/// A quick click on the slider, pressed and let go before it's drawn again,
/// keeps the volume it chose; the arrow keys leave it to what's typed in.
#[test]
fn a_streams_slider_keeps_a_quick_click_and_leaves_the_keys() {
    use crate::call::stage::{STREAM_VOLUME, stream_volume};
    use iced::{keyboard::key::Named, widget::Id};
    let (mut app, _folder, _) = in_call();
    let _volumes = crate::layout::tests::hold_volumes();
    let bob = "quick-bob";
    watch_bob(&mut app, bob, 0);
    let _ = crate::call::update(&mut app, Event::Point(1, true));
    // Near the slider's end: the button, the gap and its padding are 50 px.
    let at = |ui: &mut iced_test::Simulator<'_, crate::app::Message>| {
        let group = ui.find(Id::new(STREAM_VOLUME)).expect("the volume");
        let bounds = group.visible_bounds().expect("in view");
        let at = Point::new(bounds.x + bounds.width - 70.0, bounds.center_y());
        ui.point_at(at);
        let _ = ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: at,
        })]);
    };
    interact(&mut app, |ui| {
        at(ui);
        let _ = ui.simulate(iced_test::simulator::click());
    });
    let chosen = stream_volume(bob);
    assert!(chosen > 200, "where it was clicked: {chosen}");
    assert!(
        app.call
            .stream_volume
            .as_ref()
            .is_some_and(|open| !open.held)
    );
    interact(&mut app, |ui| {
        at(ui);
        let _ = ui.tap_key(Named::ArrowDown);
    });
    assert_eq!(stream_volume(bob), chosen);
    assert!(
        app.call
            .stream_volume
            .as_ref()
            .is_some_and(|open| !open.held)
    );
}

/// A stream's volume leaves the buttons after it whole in a popped out
/// window of any width, with its viewers and its zoom beside it.
#[test]
fn a_streams_volume_leaves_room_for_the_buttons_beside_it() {
    use crate::call::stage::{Focus, STREAM_VOLUME};
    use iced::{Settings, widget::Id};
    let (mut app, _folder, _) = in_call();
    let _volumes = crate::layout::tests::hold_volumes();
    let bob = "roomy-bob";
    watch_bob(&mut app, bob, 0);
    let _ = crate::call::update(&mut app, Event::PopOut(Focus::Stream(bob.into())));
    let id = app.call.popouts[0].id;
    let _ = crate::call::update(&mut app, Event::PopoutPoint(id, true));
    for (viewers, scale, over) in [0, 1, 3, 12].into_iter().flat_map(|viewers| {
        [(1.0, false), (1.0, true), (2.0, false), (2.0, true)]
            .map(|(scale, over)| (viewers, scale, over))
    }) {
        watch_bob(&mut app, bob, viewers);
        let _ = crate::call::update(&mut app, Event::ZoomTo(Some(id), scale));
        app.call.stream_volume = None;
        if over {
            let _ = crate::call::update(&mut app, Event::StreamVolumeOver(bob.into(), true));
        }
        // Zoomed, its other buttons alone fill the narrowest window.
        let least = if over || viewers == 0 { 340 } else { 500 };
        for width in (least..900).step_by(20) {
            let size = Size::new(width as f32, 480.0);
            let view = crate::call::popout::view(&app, id);
            let mut ui = iced_test::Simulator::with_size(Settings::default(), size, view);
            let group = ui.find(Id::new(STREAM_VOLUME)).expect("the volume");
            let right = {
                let bounds = group.visible_bounds().expect("in view");
                bounds.x + bounds.width
            };
            // Stay On Top, Return and the zoom after it, and the padding.
            let after = if scale > 1.0 { 188.0 } else { 40.0 } + 80.0 + 10.0;
            assert!(
                (right - (size.width - after)).abs() < 1.0,
                "{width} wide, {viewers} viewers, zoom {scale}, over {over}: {right}"
            );
        }
    }
}

/// A drag of the volume that leaves a large stream's tile keeps the zoom
/// controls before it in the row: without them its slider would be another
/// widget, and the drag over.
#[test]
fn a_drag_of_a_streams_volume_off_its_tile_goes_on() {
    use crate::call::stage::Focus;
    let (mut app, _folder, _) = in_call();
    let _volumes = crate::layout::tests::hold_volumes();
    let bob = "dragged-bob";
    watch_bob(&mut app, bob, 7);
    app.call.focus = Some(Focus::Stream(bob.into()));
    // Its viewers are before the zoom controls, which move them left.
    let viewers = |app: &mut App| {
        let mut at = None;
        interact(app, |ui| {
            let count = ui.find("7").expect("the viewers");
            at = Some(count.visible_bounds().expect("in view").x);
        });
        at
    };
    let _ = crate::call::update(&mut app, Event::Point(0, true));
    let _ = crate::call::update(&mut app, Event::StreamVolumeOver(bob.into(), true));
    let _ = crate::call::update(&mut app, Event::StreamVolume(bob.into(), 80, false));
    let before = viewers(&mut app);
    let _ = crate::call::update(&mut app, Event::Point(0, false));
    assert_eq!(viewers(&mut app), before);
    let _ = crate::call::update(&mut app, Event::StreamVolume(bob.into(), 80, true));
    assert_ne!(viewers(&mut app), before, "let go, they go");
}

/// Someone with their camera on, Bob, beside this account in the
/// preview's call, which shows on a 1400 by 760 window.
fn with_bob(app: &mut App) -> yapfast_core::picture::Feed {
    let feed = yapfast_core::picture::Feed::new();
    let camera = feed.clone();
    super::change(app, move |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.person = "bob".into();
        bob.user = "Bob".into();
        bob.local = false;
        bob.streaming = false;
        bob.video = Some(camera);
        state.voice.participants.push(bob);
    });
    app.shell.frame = Size::new(1400.0, 760.0);
    crate::window_bar::fit_window(app);
    crate::call::stage::place_videos(app);
    feed
}

#[test]
fn self_preview_keeps_both_cameras_visible_when_the_other_is_focused() {
    use crate::call::stage::{self, Slot};

    let (mut app, _folder, _) = in_call();
    let local = yapfast_core::picture::Feed::new();
    let camera = local.clone();
    super::change(&mut app, move |state| {
        state.voice.participants[0].video = Some(camera);
    });
    let bob = with_bob(&mut app);
    let _ = crate::call::update(&mut app, Event::Focus(Some(1)));
    let _ = crate::call::update(&mut app, Event::ToggleMembers);

    for full in [false, true] {
        let _ = crate::call::update(&mut app, Event::Full(full));
        let (slots, focused, tiles, _) = stage::stage(&app);
        assert_eq!(slots, [Slot::Person(0), Slot::Person(1)]);
        assert_eq!(focused, Some(1));
        assert!(tiles[0].width > 0.0 && tiles[0].width < tiles[1].width);
        assert!(local.shown_at().is_some() && !local.shown_large());
        assert!(bob.shown_at().is_some() && bob.shown_large());
    }

    let _ = crate::call::update(&mut app, Event::ToggleOwnCamera);
    assert_eq!(stage::stage(&app).0, [Slot::Person(1)]);
    assert_eq!(local.shown_at(), None);
    assert!(bob.shown_at().is_some());
    let _ = crate::call::update(&mut app, Event::ToggleOwnCamera);
    assert!(local.shown_at().is_some());
    let local_id = app.client.state().voice.participants[0].id.clone();
    super::change(&mut app, |state| {
        state.voice.participants[0].video = None;
    });
    assert!(!app.video.looks_at(&local_id));
}

/// The pointer that leaves the self preview for the large tile under it is
/// on the large tile again, which shows its controls.
#[test]
fn pointer_back_from_the_self_preview_is_on_the_large_tile() {
    use crate::call::stage;
    use iced::{Event as Input, mouse};

    let (mut app, _folder, _) = in_call();
    let camera = yapfast_core::picture::Feed::new();
    super::change(&mut app, move |state| {
        state.voice.participants[0].video = Some(camera);
    });
    let _bob = with_bob(&mut app);
    let _ = crate::call::update(&mut app, Event::Focus(Some(1)));
    let _ = crate::call::update(&mut app, Event::ToggleMembers);
    let (_, _, tiles, _) = stage::stage(&app);
    let (preview, large) = (
        tiles[0].center(),
        Point::new(tiles[1].x + 40.0, tiles[1].center_y()),
    );
    let messages: Vec<_> = {
        let size = stage::stage_size(&app);
        let view = stage::stage_view(&app);
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), size, view);
        for at in [large, preview, large] {
            ui.point_at(at);
            ui.simulate([Input::Mouse(mouse::Event::CursorMoved { position: at })]);
        }
        ui.into_messages().collect()
    };
    for message in messages {
        let _ = app.update(message);
    }
    assert_eq!(app.call.pointed, Some(1));
}

/// Discord's tile pop-out: Pop Out Video in a camera's tile menu opens a
/// window showing that one tile, named for them, and the call stays in
/// Yapfast's window without it; Return brings it back, and the window
/// closes as they leave or the call ends.
#[test]
fn a_tile_popped_out_shows_alone_in_its_window_and_returns_to_the_call() {
    use crate::app::Message;
    use crate::call::stage::{Focus, Slot};
    let (mut app, _folder, room) = in_call();
    let feed = with_bob(&mut app);
    let bob = Focus::Person("preview-bob".into());
    let slots = |app: &App| crate::call::stage::stage(app).0;
    assert!(slots(&app).contains(&Slot::Person(1)));
    app.call.focus = Some(bob.clone());

    // His camera's menu offers Pop Out Video.
    let _ = crate::call::update(
        &mut app,
        Event::TileMenu(
            room.clone(),
            "preview-bob".into(),
            bob.clone(),
            Point::new(400.0, 300.0),
        ),
    );
    assert!(shows(&app, "Pop Out Video"));
    let disable = app
        .win
        .menu
        .as_ref()
        .expect("his menu")
        .rows
        .iter()
        .position(|row| row.label == "Disable Video")
        .expect("camera toggle");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(disable)));
    assert!(shows(&app, "Pop Out User") && feed.shown_at().is_none());
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(disable)));
    assert!(shows(&app, "Pop Out Video") && feed.shown_at().is_some());
    let rows = &app.win.menu.as_ref().expect("his menu").rows;
    let row = rows
        .iter()
        .position(|row| row.act == crate::menus::MenuAct::PopOut)
        .expect("Pop Out");
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(row)));
    assert!(app.win.menu.is_none());
    let popout = app.call.popouts.first().expect("his window");
    let id = popout.id;
    assert_eq!(popout.tile, bob);
    assert!(!popout.on_top, "not over the others until asked");
    assert_eq!(crate::call::popout::title(&app, id), "Bob");

    // The call keeps everyone else; his tile left it, and isn't large.
    assert_eq!(slots(&app), [Slot::Person(0)]);
    assert_eq!(app.call.focus, None);
    assert_eq!(
        feed.shown_at(),
        Some(app.call.popouts[0].pixels(app.device_scale()),),
        "his camera's frames are made for the window"
    );
    // Its tile's own menu opens in it, without a Pop Out.
    let _ = crate::call::update(
        &mut app,
        Event::PopoutMenu(id, room, "preview-bob".into(), Point::new(40.0, 40.0)),
    );
    let menu = app.win.menu.as_ref().expect("his menu");
    assert_eq!(menu.window.map(|(window, _)| window), Some(id));
    assert!(
        menu.rows
            .iter()
            .all(|row| row.act != crate::menus::MenuAct::PopOut)
    );
    assert!(!shows(&app, "User volume"), "not in Yapfast's window");
    let _ = crate::call::update(&mut app, Event::PopoutOnTop(id));
    assert!(app.call.popouts[0].on_top);

    // Return closes it, the menu in it too, and his tile is back.
    let _ = crate::call::update(&mut app, Event::PopoutReturn(id));
    assert!(app.call.popouts.is_empty());
    assert!(app.win.menu.is_none());
    assert!(slots(&app).contains(&Slot::Person(1)));

    // Everyone out says so on the stage.
    let me = app.client.state().voice.participants[0].id.clone();
    let _ = crate::call::update(&mut app, Event::PopOut(bob));
    let _ = crate::call::update(&mut app, Event::PopOut(Focus::Person(me)));
    assert_eq!(app.call.popouts.len(), 2);
    assert!(slots(&app).is_empty());
    assert!(shows(&app, "All Participants Are Popped Out"));

    // His window closes as he leaves; the rest as the call ends.
    super::change(&mut app, |state| {
        state
            .voice
            .participants
            .retain(|person| person.id != "preview-bob");
    });
    assert_eq!(app.call.popouts.len(), 1);
    let _ = app.update(Message::Call(Event::Leave));
    assert!(app.call.popouts.is_empty());
}

/// A stream popped out goes with its frames and its own zoom; its
/// streamer's tile stays in the call with their picture, and the window
/// closes as the stream ends.
#[test]
fn a_stream_popped_out_takes_its_frames_and_zooms_on_its_own() {
    use crate::call::stage::{Focus, Slot, stream_key};
    let (mut app, _folder, room) = in_call();
    let watched = std::sync::Arc::new(yapfast_core::frames::Frames::create(16, 16).unwrap());
    super::change(&mut app, move |state| {
        let mut ana = state.voice.participants[0].clone();
        ana.id = "preview-ana".into();
        ana.person = "ana".into();
        ana.user = "Ana".into();
        ana.local = false;
        ana.streaming = true;
        ana.video = None;
        state.voice.participants.push(ana);
        state.voice.watching = vec![voice::Watching {
            user: "preview-ana".into(),
            name: "Ana".into(),
            opening: false,
            frames: Some(watched),
            viewers: vec![],
        }];
    });
    app.shell.frame = Size::new(1400.0, 760.0);
    crate::window_bar::fit_window(&mut app);
    let stream = Focus::Stream("preview-ana".into());
    let ana = |app: &App| {
        let voice = &app.client.state().voice;
        crate::call::stage::Stage::of(voice)
            .without(&crate::call::stage::popped(app))
            .slot(&stream)
    };
    assert!(ana(&app).is_some(), "her stream shows in her tile");

    let _ = crate::call::update(
        &mut app,
        Event::TileMenu(
            room.clone(),
            "preview-ana".into(),
            stream.clone(),
            Point::new(400.0, 300.0),
        ),
    );
    assert!(shows(&app, "Pop Out Stream"));
    let _ = crate::call::update(&mut app, Event::Close);
    let _ = crate::call::update(&mut app, Event::PopOut(stream.clone()));
    let id = app.call.popouts[0].id;
    assert_eq!(crate::call::popout::title(&app, id), "Ana's Stream");
    let _ = crate::call::update(
        &mut app,
        Event::PopoutMenu(id, room, "preview-ana".into(), Point::new(40.0, 40.0)),
    );
    let rows = &app.win.menu.as_ref().expect("stream menu").rows;
    assert_eq!(rows[0].label, "Stop watching");
    assert_eq!(rows[1].label, "Stream volume");
    assert_eq!(rows[2].label, "Mute Stream");
    app.win.menu = None;
    assert_eq!(ana(&app), None, "no tile in the call shows it");
    assert!(
        crate::call::stage::stage(&app).0.contains(&Slot::Person(1)),
        "her tile stays, with her picture"
    );
    assert!(
        app.video.looks_at(&stream_key("preview-ana")),
        "the window's"
    );

    // Its zoom is its own: the wheel and the magnifiers' steps.
    let _ = crate::call::update(&mut app, Event::PopoutZoom(id, 1.0, iced::Vector::ZERO));
    assert!((app.call.popouts[0].zoom.scale() - 1.1).abs() < 1e-5);
    let _ = crate::call::update(&mut app, Event::ZoomTo(Some(id), 2.0));
    assert_eq!(app.call.popouts[0].zoom.scale(), 2.0);
    assert!(!app.call.stream_zoom.zoomed(), "the stage's is left alone");
    let _ = crate::call::update(&mut app, Event::ZoomTo(None, 1.25));
    assert_eq!(app.call.stream_zoom.scale(), 1.25);

    // Her stream ends: the window closes.
    super::change(&mut app, |state| {
        state.voice.participants[1].streaming = false;
        state.voice.watching.clear();
    });
    assert!(app.call.popouts.is_empty());
}

#[test]
fn a_nitro_avatar_in_a_call_plays_only_while_speaking() {
    use std::sync::Arc;

    let (mut app, _folder, _room) = in_call();

    let me_still = "https://cdn.discordapp.com/avatars/1/a_me.png?size=128";
    let me_gif = "https://cdn.discordapp.com/avatars/1/a_me.gif?size=128";
    let bob_still = "https://cdn.discordapp.com/avatars/2/a_bob.png?size=128";
    let bob_gif = "https://cdn.discordapp.com/avatars/2/a_bob.gif?size=128";
    let me_party = super::animated_emoji();
    let bob_party = super::animated_emoji();

    super::change(&mut app, |state| {
        state.account_avatar = Some(me_still.into());
        state.voice.participants[0].avatar = Some(me_still.into());
        state.voice.participants[0].speaking = false;
        state.voice.participants[0].muted = false;
        state.voice.participants[0].connected = true;

        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.user = "Bob".into();
        bob.person = "preview-bob".into();
        bob.local = false;
        bob.avatar = Some(bob_still.into());
        bob.speaking = false;
        bob.muted = false;
        bob.connected = true;
        state.voice.participants.push(bob);
    });
    app.layout.prefs.animate = crate::layout::Animate::Always;

    // Drawn twice: what the stage laid out goes with the second view after.
    let plays = |app: &App, party: &Arc<yapfast_core::chat::Picture>| {
        super::redraw(app);
        super::redraw(app);
        let at = Arc::as_ptr(party) as usize;
        app.win
            .pictures
            .players
            .keys()
            .iter()
            .any(|key| key.0 == at)
    };
    let index = |app: &App, party: &Arc<yapfast_core::chat::Picture>| {
        let at = Arc::as_ptr(party) as usize;
        app.win
            .pictures
            .players
            .keys()
            .into_iter()
            .find(|key| key.0 == at)
            .and_then(|key| app.win.pictures.players.index(&key))
    };
    let wanted = |app: &App, gif: &str| app.pictures_shown(false).iter().any(|url| url == gif);

    // Silent in the call: no GIF is asked for.
    assert!(!wanted(&app, me_gif) && !wanted(&app, bob_gif));

    // Bob speaks on the call stage: his GIF is asked for and, once it has
    // come, plays; mine isn't.
    super::change(&mut app, |state| {
        state.voice.participants[1].speaking = true;
    });
    assert!(wanted(&app, bob_gif) && !wanted(&app, me_gif));
    super::change(&mut app, |state| {
        state.pictures.insert(bob_gif.into(), bob_party.clone());
    });
    assert!(plays(&app, &bob_party));

    // Quiet again, it's kept for the next time.
    super::change(&mut app, |state| {
        state.voice.participants[1].speaking = false;
    });
    assert!(wanted(&app, bob_gif));
    super::change(&mut app, |state| {
        state.voice.participants[1].speaking = true;
    });

    // Muted cancels speaking: Bob's player pauses (holds its frame index
    // warm for smooth resumption without advancing) just like the green outline.
    let paused_at = index(&app, &bob_party).expect("bob played");
    super::change(&mut app, |state| {
        state.voice.participants[1].muted = true;
    });
    super::redraw(&app);
    assert_eq!(index(&app, &bob_party), Some(paused_at));

    // Unmuted and speaking again, then Animate::Never holds it still and
    // drops both the wanted URL and the player.
    super::change(&mut app, |state| {
        state.voice.participants[1].muted = false;
    });
    assert!(wanted(&app, bob_gif) && plays(&app, &bob_party));
    app.layout.prefs.animate = crate::layout::Animate::Never;
    assert!(!wanted(&app, bob_gif) && !plays(&app, &bob_party));
    app.layout.prefs.animate = crate::layout::Animate::Always;

    // Switch away to a text channel: the rows under the voice channel and
    // this account's panel hold still, as in Discord's client. Bob plays
    // while speaking once the call dock lists people.
    let text_room = app
        .client
        .state()
        .rooms
        .iter()
        .find(|room| !room.voice)
        .expect("a text room")
        .id
        .clone();
    app.client.dispatch(Action::SelectRoom(text_room));
    let _ = app.sync();
    assert!(!crate::call::stage::stage_shown(&app));

    super::change(&mut app, |state| {
        state.pictures.insert(me_gif.into(), me_party.clone());
        state.voice.participants[0].speaking = true;
        state.voice.participants[1].speaking = true;
    });
    assert!(!wanted(&app, me_gif) && !plays(&app, &me_party));
    assert!(!wanted(&app, bob_gif) && !plays(&app, &bob_party));
    app.layout.dock_people = true;
    assert!(!wanted(&app, me_gif) && !plays(&app, &me_party));
    assert!(wanted(&app, bob_gif) && plays(&app, &bob_party));

    // Leaving the call releases both the wanted URLs and the players.
    let _ = crate::call::update(&mut app, Event::Leave);
    assert!(!wanted(&app, me_gif) && !plays(&app, &me_party));
    assert!(!wanted(&app, bob_gif) && !plays(&app, &bob_party));
}

/// The stage lays its tiles out after the view is built: a picture playing
/// on one goes on through the views that follow, rather than starting over
/// at each.
#[test]
fn a_speaking_avatar_on_the_stage_plays_on_through_new_views() {
    let (mut app, _folder, _room) = in_call();
    let still = "https://cdn.discordapp.com/avatars/2/a_bob.png?size=128";
    let gif = "https://cdn.discordapp.com/avatars/2/a_bob.gif?size=128";
    let party = super::animated_emoji();
    app.layout.prefs.animate = crate::layout::Animate::Always;
    super::change(&mut app, |state| {
        let mut bob = state.voice.participants[0].clone();
        bob.id = "preview-bob".into();
        bob.user = "Bob".into();
        bob.person = "preview-bob".into();
        bob.local = false;
        bob.avatar = Some(still.into());
        bob.speaking = true;
        bob.muted = false;
        bob.connected = true;
        state.voice.participants.push(bob);
        state.pictures.insert(gif.into(), party.clone());
    });
    assert!(crate::call::stage::stage_shown(&app));

    // The stage's own player: the largest its picture is drawn at.
    let on_stage = |app: &App| {
        let at = std::sync::Arc::as_ptr(&party) as usize;
        let players = &app.win.pictures.players;
        players
            .keys()
            .into_iter()
            .filter(|key| key.0 == at && key.1 >= 40)
            .find_map(|key| players.index(&key))
    };
    super::redraw(&app);
    let first = on_stage(&app).expect("it plays");
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(150));
        super::redraw(&app);
    }
    let later = on_stage(&app).expect("it still plays");
    assert!(later > first, "from frame {first} on, not {later} again");

    // Gone from the stage, it goes by the second view after.
    super::change(&mut app, |state| {
        state.voice.participants.pop();
    });
    super::redraw(&app);
    super::redraw(&app);
    assert_eq!(on_stage(&app), None);
}
