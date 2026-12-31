//! A call's stage: this account's shared screen first, then the streams of
//! those who film as well in tiles of their own, then everyone. A click on
//! a tile shows it large, with the others in rows beneath, until a click
//! beside it; the large one goes full screen. Under the stage, the call's
//! controls; over it, a line on how the call is. A voice channel this
//! account isn't in shows its Join instead.

use crate::widgets::scroll_view;
use iced::{
    Alignment, Color, Element, Length, Padding, Rectangle, Size,
    widget::{Space, button, column, container, mouse_area, pin, row, stack, text},
};
use yapfast_core::voice::{self, SharePhase};

use super::{Event, Popup, previews, voice_ready};
use crate::{
    app::{App, Message},
    controls::{self, ROUND, ROUND_GLYPH, bar},
    header,
    media_zoom::StreamZoom,
    pictures::Icon,
    style::{faded, fill, hex, rounded},
    theme::rgb,
    tile::{self, GLASS, NOTE, Tile},
    video::{self, Video},
    widgets::{At, Hooks, Inner, Spot, Stateless, Wrap},
};
use yapfast_core::i18n::{self, later, tr};

mod layout;
pub use layout::{
    CORNER, Focus, Pip, Slot, Stage, share_status, shown_at, speaking, status, tiles,
};

/// The room a voice channel's stage leaves for the line over it and the
/// controls under it.
pub const CONTROLS: f32 = 111.0;
/// What a tile's name chip takes at its foot, with its margin.
const CHIP_ROOM: f32 = 40.0;
/// How wide the Watch stream pill draws, its 13 px bold words and padding.
const WATCH_PILL: f32 = 112.0;
/// What Start watching multiple streams takes beside it: its 32 px button
/// and the gap.
const ALONGSIDE: f32 = 40.0;

/// About how wide a tile's name chip draws: 14 px bold, a mark's 20 px each,
/// LIVE's 44, and its padding. Enough to tell whether Watch stream fits
/// beside it.
fn chip_width(name: &str, marks: usize, live: bool) -> f32 {
    16.0 + name.chars().count() as f32 * 8.5 + marks as f32 * 20.0 + if live { 44.0 } else { 0.0 }
}

/// The controls' row under the stage: 8 px over the buttons, 16 under.
const CONTROLS_HEIGHT: f32 = 8.0 + ROUND + 16.0;
/// The Hide/Show Members capsule (`60 × 32`), 8 px into the strip's top
/// when shown, and 6 px above the bottom of the stage (14 px over the
/// controls' buttons) when hidden.
pub const MEMBERS_TOGGLE: &str = "stage-members-toggle";
const MEMBERS_WIDTH: f32 = 60.0;
const MEMBERS_HEIGHT: f32 = 32.0;
const MEMBERS_GLYPH: u32 = 24;
const MEMBERS_STRIP_OFFSET: f32 = 8.0;
const MEMBERS_BOTTOM_GAP: f32 = 6.0;

/// The open room is a voice channel: the window shows its call.
pub fn voice_selected(app: &App) -> bool {
    let state = app.client.state();
    state.selected.as_ref().is_some_and(|selected| {
        state
            .rooms
            .iter()
            .any(|room| &room.id == selected && room.voice && !room.direct)
    })
}

/// A voice channel is open on its call, not on its chat.
pub fn voice_panel(app: &App) -> bool {
    voice_selected(app) && !app.client.state().voice_chat
}

/// A watched stream in the main window shares the open voice channel with its chat.
pub fn stream_chat(state: &yapfast_core::application::AppState, call: &super::Call) -> bool {
    state.voice_chat
        && state.voice.active()
        && state.voice.room.is_some()
        && state.voice.room == state.selected
        && state.voice.watching.iter().any(|watching| {
            !call
                .popouts
                .iter()
                .any(|popout| matches!(&popout.tile, Focus::Stream(user) if user == &watching.user))
        })
}

/// The open room's call is the one this account is in.
pub fn voice_here(app: &App) -> bool {
    let state = app.client.state();
    state.voice.active() && state.voice.room.is_some() && state.voice.room == state.selected
}

/// The stage shows: its call is open, here or above a DM's messages,
/// or full screen, in a window (closed to the tray, nothing shows).
pub fn stage_shown(app: &App) -> bool {
    app.shell.window.is_some()
        && (voice_here(app)
            && (voice_panel(app)
                || stream_chat(app.client.state(), &app.call)
                || crate::call::dm::dm_call(app).is_some())
            || full_shown(app))
}

/// The large tile is over the whole window.
pub fn full_shown(app: &App) -> bool {
    app.call.full && app.client.state().voice.active() && app.call.focus.is_some()
}

/// The stage's size where it shows: full screen, in a voice channel
/// under its header, or above a DM's messages.
pub fn stage_size(app: &App) -> Size {
    if full_shown(app) {
        return app.window;
    }
    // Banners over the call (the preview's line, a notice) take from its
    // height, so the size it was last laid out at wins over the sum below.
    if let Some(seen) = app.call.stage_seen.get() {
        return seen;
    }
    // A theme's floating panes stand `gap` in from the window's top and
    // foot.
    let below_header =
        app.window.height - header::HEIGHT - 1.0 - 2.0 * app.themes.glass_gap(&app.theme.id);
    if stream_chat(app.client.state(), &app.call) {
        let (width, height) = match crate::conversation::stream_stage_width(app) {
            Some(width) => (width, below_header),
            None => (
                crate::conversation::chat_right(app) - crate::conversation::chat_left(app),
                crate::call::dm::dm_panel_height(app, below_header),
            ),
        };
        return Size::new(width.max(0.0), (height - CONTROLS).max(0.0));
    }
    let (right, height) = if voice_panel(app) {
        (app.window.width, below_header)
    } else {
        // Above a DM's messages, beside its profile panel.
        (
            crate::conversation::chat_right(app),
            crate::call::dm::dm_panel_height(app, below_header) - crate::call::dm::DIVIDER,
        )
    };
    let width = right - crate::conversation::chat_left(app);
    Size::new(width, (height - CONTROLS).max(0.0))
}

/// The stage's tiles, the one shown large, where each goes, and how tall
/// they are together.
pub fn stage(app: &App) -> (Vec<Slot>, Option<usize>, Vec<Rectangle>, f32) {
    stage_in(app, stage_size(app))
}

fn call_stage(app: &App) -> Stage<'_> {
    let state = app.client.state();
    let mut stage = Stage::of(&state.voice);
    if app.call.hide_own_camera || app.call.hide_non_video {
        stage.hide_own_camera = app.call.hide_own_camera;
        stage.hide_non_video = app.call.hide_non_video;
    }
    stage.disabled = Some(&app.layout.voice.video_disabled_people);
    stage
}

pub(crate) fn camera_shown(app: &App, person: &voice::Participant) -> bool {
    layout::camera_shown(person, Some(&app.layout.voice.video_disabled_people))
}

/// The same on a stage of `size`.
fn stage_in(app: &App, size: Size) -> (Vec<Slot>, Option<usize>, Vec<Rectangle>, f32) {
    let out = popped(app);
    let stage = call_stage(app).without(&out);
    let slots = stage.slots();
    let focused = app.call.focus.as_ref().and_then(|focus| stage.slot(focus));
    let full = full_shown(app);
    let (mut tiles, content) = tiles(
        slots.len(),
        focused,
        size,
        full,
        !full && crate::call::members_hidden(app),
    );
    if let Some(focused) = focused {
        for (place, slot) in slots.iter().enumerate() {
            if let Slot::Person(index) = *slot
                && stage.participants[index].local
                && stage.participants[index].video.is_some()
                && let Some(preview) = layout::self_preview(tiles[focused], tiles[place])
            {
                tiles[place] = preview;
            }
        }
    }
    (slots, focused, tiles, content)
}

/// What the corner picture shows while the call is off screen.
pub fn corner(app: &App) -> Pip {
    let voice = &app.client.state().voice;
    if app.shell.window.is_none()
        || !crate::signin::workspace(app)
        || !voice.active()
        || stage_shown(app)
    {
        return Pip::None;
    }
    let watching: Vec<&str> = voice
        .watching
        .iter()
        .map(|watching| watching.user.as_str())
        .collect();
    call_stage(app)
        .without(&popped(app))
        .pip(app.call.focus.as_ref(), &watching)
}

/// The corner's tile, by its place on the stage.
pub fn corner_place(app: &App) -> Option<usize> {
    call_stage(app).without(&popped(app)).pip_slot(corner(app))
}

/// The tiles popped out into windows of their own.
pub fn popped(app: &App) -> Vec<Focus> {
    app.call
        .popouts
        .iter()
        .map(|popout| popout.tile.clone())
        .collect()
}

/// A tile shown large that's gone (its stream ended, they left) shows
/// none.
pub fn keep_focus(app: &mut App) {
    let out = popped(app);
    let stage = call_stage(app).without(&out);
    if app
        .call
        .focus
        .as_ref()
        .is_some_and(|focus| stage.slot(focus).is_none())
    {
        app.call.focus = None;
        app.call.full = false;
        app.call.stream_zoom = StreamZoom::default();
    }
}

/// Tells each camera where its tile shows, or that it doesn't, so frames
/// are made only for tiles in sight, at their size, and whether it's
/// large; and has [`video::frames`] look for frames from those that
/// show: cameras, each stream watched whose tile is in sight, the screen
/// shared, a message's video. With the call off screen, the corner's
/// shows there; a tile popped out shows in its window, at its size. A
/// stream watched that shows nowhere has its frames left untaken, so its
/// worker makes it no pictures.
pub fn place_videos(app: &mut App) {
    let shown = stage_shown(app);
    let (slots, focused, tiles, content) = stage(app);
    let height = stage_size(app).height;
    let scrolled = if content <= height + 0.5 {
        0.0
    } else {
        app.call.scrolled
    };
    let corner = corner(app);
    let voice = &app.client.state().voice;
    let mut sources = video::Sources::default();
    if app.call.hide_own_camera {
        for person in &voice.participants {
            if person.local
                && let Some(feed) = &person.video
                && !app
                    .call
                    .popouts
                    .iter()
                    .any(|popout| matches!(&popout.tile, Focus::Person(id) if id == &person.id))
            {
                feed.show_at(None);
                feed.show_large(false);
            }
        }
    }
    // The camera Voice's settings try.
    if let Some(feed) = app.camera_test() {
        sources
            .feeds
            .push((crate::settings::voice::CAMERA_TEST.to_owned(), feed.clone()));
    }
    // In the window's pixels.
    let scale = app.device_scale();
    let corner_pixels = {
        let size = crate::call::corner::corner_size(app);
        (
            (size.width * scale).round() as u32,
            (size.height * scale).round() as u32,
        )
    };
    for (place, slot) in slots.iter().enumerate() {
        let Slot::Person(index) = *slot else {
            continue;
        };
        let person = &voice.participants[index];
        let Some(feed) = &person.video else {
            continue;
        };
        if !camera_shown(app, person) {
            continue;
        }
        let in_corner = corner == Pip::Camera(index);
        let at = if in_corner {
            Some(corner_pixels)
        } else {
            shown
                .then(|| shown_at(tiles[place], scrolled, height, scale))
                .flatten()
        };
        feed.show_at(at);
        feed.show_large(shown && !in_corner && focused == Some(place));
        if at.is_some() {
            sources.feeds.push((person.id.clone(), feed.clone()));
        }
    }
    // A tile popped out shows large in its own window, at that window's
    // size.
    let out = popped(app);
    for popout in &app.call.popouts {
        let pixels = popout.pixels(scale);
        match &popout.tile {
            Focus::Person(id) => {
                if let Some(person) = voice.participants.iter().find(|person| &person.id == id)
                    && camera_shown(app, person)
                    && let Some(feed) = &person.video
                {
                    feed.show_at(Some(pixels));
                    feed.show_large(true);
                    sources.feeds.push((person.id.clone(), feed.clone()));
                }
            }
            Focus::Stream(id) => {
                if let Some(frames) = voice
                    .watching
                    .iter()
                    .find(|watching| &watching.user == id)
                    .and_then(|watching| watching.frames.as_ref())
                {
                    sources.mapped.push((stream_key(id), frames.clone()));
                }
            }
            Focus::OwnScreen => {}
        }
    }
    let stage = call_stage(app).without(&out);
    for watching in &voice.watching {
        let Some(frames) = &watching.frames else {
            continue;
        };
        let streamer = voice
            .participants
            .iter()
            .position(|person| person.id == watching.user);
        let in_corner = streamer.is_some_and(|person| corner == Pip::Watched(person));
        let in_sight = shown
            && stage
                .slot(&Focus::Stream(watching.user.clone()))
                .and_then(|place| tiles.get(place))
                .and_then(|&bounds| shown_at(bounds, scrolled, height, scale))
                .is_some();
        if in_corner || in_sight {
            sources
                .mapped
                .push((stream_key(&watching.user), frames.clone()));
        }
    }
    if let Some(sharing) = &voice.sharing {
        let in_sight = shown
            && stage
                .slot(&Focus::OwnScreen)
                .and_then(|place| tiles.get(place))
                .and_then(|&bounds| shown_at(bounds, scrolled, height, scale))
                .is_some();
        // In a window of its own it shows whichever window has the focus.
        let window = out.contains(&Focus::OwnScreen);
        let visible = !app.call.hide_own_screen && (in_sight || corner == Pip::Shared || window);
        sharing
            .frames
            .set_preview_paused(!visible || !(app.shell.focused || window));
        // Keep the last frame in the visible tile while the window is unfocused.
        if visible {
            sources
                .mapped
                .push((OWN_SCREEN.to_owned(), sharing.frames.clone()));
        }
    }
    // The overlay's, unless the call shows them already.
    for (shows, pixels) in crate::overlay::pictures(app) {
        match shows {
            Focus::Person(id) => {
                if let Some(person) = voice.participants.iter().find(|person| &person.id == id)
                    && camera_shown(app, person)
                    && let Some(feed) = &person.video
                    && sources.feeds.iter().all(|(key, _)| *key != *id)
                {
                    feed.show_at(Some(pixels));
                    feed.show_large(true);
                    sources.feeds.push((id.clone(), feed.clone()));
                }
            }
            Focus::Stream(id) => {
                let key = stream_key(id);
                if let Some(frames) = voice
                    .watching
                    .iter()
                    .find(|watching| &watching.user == id)
                    .and_then(|watching| watching.frames.as_ref())
                    && sources.mapped.iter().all(|(shown, _)| *shown != key)
                {
                    sources.mapped.push((key, frames.clone()));
                }
            }
            Focus::OwnScreen => {}
        }
    }
    // A message's video, wherever it plays.
    let mut clip = false;
    if let Some(playing) = &app.client.state().video
        && let Some(frames) = &playing.frames
    {
        clip = true;
        sources.mapped.push((
            format!("clip:{}/{}", playing.item, playing.index),
            frames.clone(),
        ));
    }
    if !clip {
        app.playback.clip_time = None;
    }
    app.video.set(sources);
}

/// New frames that change the view: a source's first, or a message's
/// video's, how far it's got.
pub fn frames_found(app: &mut App, clip_time: Option<u64>) {
    if clip_time.is_some() {
        app.playback.clip_time = clip_time;
    }
}

/// A tile was clicked, by its place, and is shown large; or beside the
/// tiles, and none is.
pub fn focus_tile(app: &mut App, place: Option<usize>) {
    let out = popped(app);
    let focus = place.and_then(|place| call_stage(app).without(&out).focus_at(place));
    if focus != app.call.focus {
        app.call.stream_zoom = StreamZoom::default();
    }
    app.call.focus = focus;
    if app.call.focus.is_none() {
        app.call.full = false;
    }
    // A click on this account's hidden stream shows it again, as Discord's
    // client does.
    if app.call.focus == Some(Focus::OwnScreen) {
        app.call.hide_own_screen = false;
    }
    place_videos(app);
}

/// A frame by its key, fitted into its tile with `corners` cut round
/// on `behind` (none full screen).
pub fn frame<'a>(
    app: &'a App,
    key: &str,
    corners: Option<(u32, u32)>,
) -> Option<Element<'a, Message>> {
    zoomed_frame(app, key, corners, StreamZoom::default())
}

pub(crate) fn zoomed_frame<'a>(
    app: &'a App,
    key: &str,
    corners: Option<(u32, u32)>,
    zoom: StreamZoom,
) -> Option<Element<'a, Message>> {
    if key == OWN_SCREEN && app.call.hide_own_screen {
        return None;
    }
    app.video.has(key).then(|| {
        let video = Video::new(&app.video, key, Color::BLACK)
            .scale(app.device_scale())
            .zoom(zoom);
        let video = match corners {
            Some((radius, behind)) => video.corners(radius, behind),
            None => video,
        };
        Element::from(video)
    })
}

/// A stream's frame; shown large, it comes closer with the wheel and moves
/// with a drag while it is, as Discord's client zooms a focused stream.
fn stream_frame<'a>(
    app: &'a App,
    key: &str,
    corners: Option<(u32, u32)>,
    large: bool,
    collapse: bool,
) -> Option<Element<'a, Message>> {
    if !large {
        return frame(app, key, corners);
    }
    let zoom = app.call.stream_zoom;
    let frame = zoomed_frame(app, key, corners, zoom)?;
    Some(zoom.view(
        frame,
        |notches, at| Message::Call(Event::ZoomStream(notches, at)),
        |by| Message::Call(Event::PanStream(by)),
        collapse.then_some(Message::Call(Event::Focus(None))),
    ))
}

/// Holds the last frame under a note while the outgoing preview is paused,
/// in the words of Discord's client.
pub(super) fn paused_share_preview(content: Element<'_, Message>) -> Element<'_, Message> {
    let note = column![
        text(tr("Your stream is still running!"))
            .size(14)
            .color(Color::WHITE)
            .align_x(Alignment::Center),
        text(tr("We’ve paused this preview to save your resources."))
            .size(13)
            .color(NOTE)
            .align_x(Alignment::Center),
    ]
    .spacing(4)
    .align_x(Alignment::Center);
    stack![
        content,
        container(note)
            .padding([0, 12])
            .center(Length::Fill)
            .style(|_| container::Style {
                background: Some(Color::from_rgba(0.07, 0.08, 0.11, 0.85).into()),
                ..Default::default()
            }),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// A voice channel's view: its header, then its call's stage with the
/// controls, or its Join while this account is elsewhere.
pub fn call_view(app: &App) -> Element<'_, Message> {
    let line = bar(app.theme.outline_chat, Length::Fill, 1);
    let body = if voice_here(app) {
        call_panel(app)
    } else {
        join_view(app)
    };
    // As Slint: the header and the banners stay the conversation's; the
    // stage under them takes the theme's `call` ground, art and glass
    // (the stock stage paints its own only where it differs from the
    // chat's, as a ground under the video is drawn again every frame).
    let body = call_surface(app, body);
    // A theme's box frame round the conversation frames the call too, as
    // Slint's chat column holds the stage.
    let header = app.ctx().header;
    let box_name = if header.direct {
        header.name.clone()
    } else {
        format!("#{}", header.name)
    };
    let below = crate::theme_chrome::boxed(
        column![]
            .extend(crate::banners::view(app.ctx()))
            .push(body)
            .width(Length::Fill)
            .height(Length::Fill),
        app.ctx(),
        yapfast_core::themes::chrome::Pane::Chat,
        &box_name,
        None,
    );
    let mut stage = column![];
    if !app.plugin_hides_pane(crate::app::HiddenPane::Header) {
        stage = stage.push(crate::header::view(app.ctx())).push(line);
    }
    stage
        .push(below)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The call's own ground, also used when the stage shares the conversation.
pub fn call_surface<'a>(app: &'a App, body: Element<'a, Message>) -> Element<'a, Message> {
    if app.theme.packaged() {
        crate::theme_art::surface(
            body,
            app.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Call,
        )
    } else {
        let stage = (app.theme.stage != app.theme.chat).then_some(app.theme.stage);
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| stage.map(fill).unwrap_or_default())
            .into()
    }
}

/// The call this account is in: the line over the stage, the stage
/// (unless it's full screen), and the controls.
pub fn call_panel(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let description = voice_description(app);
    let hint = [tr(CALL_HINT), tr(VOICE_HINT)].contains(&description.as_str());
    let words: Element<'_, Message> = if hint && app.layout.hide_voice_hint {
        Space::new().width(Length::Fill).into()
    } else {
        let words = text(description).size(14).color(theme.muted);
        if hint {
            row![words, hint_close(app)]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
        } else {
            words.align_x(Alignment::Center).width(Length::Fill).into()
        }
    };
    let line = container(words)
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .padding(Padding {
            top: 16.0,
            left: 16.0,
            right: 16.0,
            bottom: 0.0,
        })
        .height(CONTROLS - CONTROLS_HEIGHT);
    // The stage takes the height left between the line and the controls,
    // so the controls always sit under the tiles, whatever shows above.
    let stage: Element<'_, Message> = if full_shown(app) {
        Space::new().width(Length::Fill).height(Length::Fill).into()
    } else {
        stage_view(app)
    };
    // The stage takes what's left, so the controls always show (the
    // banners over the call take room the stage's size doesn't know).
    let stage = container(stage).height(Length::Fill).clip(true);
    // With the strip hidden, Show Members sits 6 px over the stage's foot,
    // whatever room the banners leave the stage.
    let stage: Element<'_, Message> = if has_strip(app) && crate::call::members_hidden(app) {
        stack![
            stage,
            container(members_toggle(app))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .padding(Padding {
                    bottom: MEMBERS_BOTTOM_GAP,
                    ..Padding::ZERO
                })
        ]
        .into()
    } else {
        stage.into()
    };
    column![line, stage, call_controls(app)]
        .height(Length::Fill)
        .into()
}

/// The line over a DM's call, and a voice channel's, once others are in
/// it; its close button hides it for good.
const CALL_HINT: &str = later("The call stays connected while you browse other conversations.");
const VOICE_HINT: &str = later("Voice stays connected while you browse other conversations.");

/// The hint's close button, which hides it for good.
fn hint_close(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let hover = theme.hover;
    let face = crate::widgets::Hover::new(
        app.look().glyph(Icon::X, 14, theme.muted).boxed(20),
        app.look().glyph(Icon::X, 14, theme.text).boxed(20),
    );
    let close = button(face)
        .padding(0)
        .on_press(Message::Call(Event::HideHint))
        .style(move |_, status| iced::widget::button::Style {
            background: controls::lights(status).then(|| hover.into()),
            border: crate::style::round(4),
            ..Default::default()
        });
    iced::widget::tooltip(
        close,
        controls::tip(theme, tr("Don't show again")),
        iced::widget::tooltip::Position::Top,
    )
    .gap(6)
    .into()
}

/// What the line over the stage, or a channel's Join, says of the call.
pub fn voice_description(app: &App) -> String {
    let state = app.client.state();
    let voice = &state.voice;
    let room = state.selected_room();
    let present = room.map_or(&[][..], |room| room.people.as_slice());
    if room.is_some_and(|room| room.locked) {
        return tr("Your roles on this Discord server don't let you join this channel.").into();
    }
    if let Some(room) = crate::call::dm::dm_call(app).filter(|_| voice_here(app)) {
        if !room.ringing.is_empty()
            && app
                .ctx()
                .privacy
                .covers(crate::privacy::Detail::DisplayNames)
        {
            return tr("Calling...").into();
        }
        let ringing: Vec<&str> = room
            .ringing
            .iter()
            .map(|person| person.name.as_str())
            .collect();
        return if !ringing.is_empty() {
            i18n::fill(tr("Calling {}..."), &[&ringing.join(", ")])
        } else if voice.participants.len() == 1 {
            tr("Nobody else is in the call yet.").into()
        } else {
            tr(CALL_HINT).into()
        };
    }
    if voice_here(app) {
        return if voice.participants.len() == 1 {
            tr("You're here alone. Stay as long as you like; others can join later.").into()
        } else {
            tr(VOICE_HINT).into()
        };
    }
    let join = if joins_muted(app) {
        tr("Join muted and hang out.")
    } else {
        tr("Join and hang out.")
    };
    if present.is_empty()
        || app
            .ctx()
            .privacy
            .covers(crate::privacy::Detail::DisplayNames)
    {
        i18n::fill(tr("{} The channel stays here when empty."), &[&join])
    } else {
        let here = super::call_summary(present, tr("{} is here."), tr("{} are here."));
        format!("{here} {join}")
    }
}

/// The next call starts muted.
pub fn joins_muted(app: &App) -> bool {
    !app.layout.unmute_on_join.unwrap_or(true) || app.layout.deafen_on_join
}

/// A voice channel this account isn't in: what it is, and a way to join.
fn join_view(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let state = app.client.state();
    let id = state.selected.clone().unwrap_or_default();
    let raised = theme.raised;
    let badge = container(app.look().glyph(Icon::Volume, 38, theme.secondary))
        .center(80)
        .style(move |_| rounded(raised, 40));
    let mut panel = column![
        badge,
        app.ctx().cover_dm(
            app.header.direct,
            text(app.header.name.as_str())
                .size(26)
                .font(crate::fonts::BOLD)
                .color(theme.text)
                .wrapping(text::Wrapping::None)
        ),
        text(voice_description(app))
            .color(theme.secondary)
            .align_x(Alignment::Center),
    ]
    .spacing(14)
    .padding(32)
    .align_x(Alignment::Center);
    let encrypted = state.preview
        || state
            .selected_room()
            .is_some_and(|room| room.call_encrypted());
    if !encrypted {
        panel = panel.push(
            text(tr(
                "This channel is unencrypted. Yapfast only joins encrypted voice channels.",
            ))
            .size(15)
            .color(theme.accent)
            .align_x(Alignment::Center),
        );
    }
    let label = if state.voice.active() {
        tr("Switch voice channel")
    } else {
        tr("Join voice")
    };
    let can_join = app.client.state().can_join_voice(&id);
    let join: Element<'_, Message> = controls::action(
        theme,
        label,
        controls::Kind::Primary,
        can_join.then(|| Message::Call(Event::Join(id))),
    )
    .into();
    panel = panel.push(container(join).padding(Padding {
        top: 6.0,
        ..Padding::ZERO
    }));
    container(panel).center(Length::Fill).into()
}

/// The stage: the tiles where they go, scrolled when they're taller
/// than it, with the Hide/Show Members toggle when a tile is focused
/// beside others.
pub fn stage_view(app: &App) -> Element<'_, Message> {
    if full_shown(app) {
        return stage_at(app, app.window);
    }
    iced::widget::responsive(move |size| {
        app.call.stage_seen.set(Some(size));
        stage_at(app, size)
    })
    .into()
}

/// The stage laid out at `size`, the room the window gives it.
fn stage_at(app: &App, size: Size) -> Element<'_, Message> {
    let full = full_shown(app);
    let (slots, focused, tiles, content) = stage_in(app, size);
    // Every tile in a window of its own leaves the stage saying so, as
    // Discord's client does.
    if slots.is_empty() && !app.call.popouts.is_empty() && !call_stage(app).slots().is_empty() {
        return container(
            text(tr("All Participants Are Popped Out"))
                .size(20)
                .color(app.theme.text),
        )
        .center(Length::Fill)
        .into();
    }
    let has_strip = has_strip(app);
    // A click beside the large tile shows the grid again.
    let beside = if focused.is_some() && !full {
        Message::Call(Event::Focus(None))
    } else {
        Message::Nothing
    };
    let mut layers =
        stack![mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(beside)];
    // Draw the focused tile first so the local preview can sit over it.
    for place in focused
        .into_iter()
        .chain((0..slots.len()).filter(|&place| Some(place) != focused))
    {
        let (slot, bounds) = (slots[place], tiles[place]);
        if bounds.width <= 0.0 {
            continue;
        }
        let large = focused == Some(place);
        let tile = stage_tile(app, place, slot, bounds, large, full && large);
        // The pointer on the preview is off the large tile under it, which
        // then shows its controls again when the pointer comes back.
        let over_large = focused.is_some_and(|focused| tiles[focused].intersects(&bounds));
        let tile: Element<'_, Message> = if !large && over_large {
            mouse_area(tile)
                .interaction(iced::mouse::Interaction::Idle)
                .into()
        } else {
            tile
        };
        layers = layers.push(pin(tile).x(bounds.x).y(bounds.y));
    }
    let toggle_x = ((size.width - MEMBERS_WIDTH) / 2.0).max(0.0);
    if has_strip
        && !crate::call::members_hidden(app)
        && let Some(strip_top) = tiles
            .iter()
            .enumerate()
            .find(|&(place, _)| focused != Some(place))
            .map(|(_, bounds)| bounds.y)
    {
        let y = (strip_top + MEMBERS_STRIP_OFFSET).clamp(0.0, (content - MEMBERS_HEIGHT).max(0.0));
        layers = layers.push(pin(members_toggle(app)).x(toggle_x).y(y));
    }
    let grid = layers.width(size.width).height(content);
    let panel: Element<'_, Message> = if content <= size.height + 0.5 {
        container(grid)
            .width(size.width)
            .height(size.height)
            .clip(true)
            .into()
    } else {
        scroll_view(grid)
            .width(size.width)
            .height(size.height)
            .on_scroll(|viewport| Message::Call(Event::Scrolled(viewport.absolute_offset().y)))
            .into()
    };
    panel
}

/// Whether the Hide/Show Members pill shows: a tile is large beside
/// others, not full screen.
fn has_strip(app: &App) -> bool {
    let (slots, focused, _, _) = stage(app);
    focused.is_some_and(|place| place < slots.len()) && !full_shown(app) && slots.len() > 1
}

/// The pill toggling the bottom participant strip under a large tile: a
/// chevron and the users icon on a 60×32 capsule, with its tooltip above.
fn members_toggle(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let (icon, label) = if crate::call::members_hidden(app) {
        (Icon::ChevronUp, tr("Show Members"))
    } else {
        (Icon::ChevronDown, tr("Hide Members"))
    };
    let (rest, lit) = if theme.bonfire {
        (hex(0x2c2d32), hex(0x38393b))
    } else {
        (theme.button_default, theme.button_default_hover)
    };
    let face = container(
        row![
            app.look().glyph(icon, MEMBERS_GLYPH, theme.text),
            app.look().glyph(Icon::Users, MEMBERS_GLYPH, theme.text),
        ]
        .spacing(0)
        .align_y(Alignment::Center),
    )
    .id(iced::widget::Id::new(MEMBERS_TOGGLE))
    .width(MEMBERS_WIDTH)
    .height(MEMBERS_HEIGHT)
    .padding(Padding {
        left: 4.0,
        right: 8.0,
        ..Padding::ZERO
    })
    .align_y(Alignment::Center);
    let toggle = button(face)
        .padding(0)
        .width(MEMBERS_WIDTH)
        .height(MEMBERS_HEIGHT)
        .on_press(Message::Call(Event::ToggleMembers))
        .style(controls::lit_style(Some(rest), lit, MEMBERS_HEIGHT / 2.0));
    iced::widget::tooltip(
        toggle,
        controls::tip(theme, label),
        iced::widget::tooltip::Position::Top,
    )
    .gap(6)
    .into()
}

/// One tile on the stage.
fn stage_tile(
    app: &App,
    place: usize,
    slot: Slot,
    bounds: Rectangle,
    large: bool,
    full: bool,
) -> Element<'_, Message> {
    let theme = &app.theme;
    let voice = &app.client.state().voice;
    let out = popped(app);
    let stage = Stage::of(voice).without(&out);
    let size = bounds.size();
    let pointed = app.call.pointed == Some(place);
    let corners = (!full).then(|| (tile::RADIUS as u32, rgb(theme.stage)));
    let round = if full { 0.0 } else { tile::RADIUS };
    let watched = |id: &str| voice.watching.iter().find(|watching| watching.user == id);
    let watch_viewers = |watching: &'_ voice::Watching| {
        stream_viewers(app, &watching.viewers, Some(&watching.user))
    };
    let mut stop = None;
    let mut viewers = None;
    let mut on_press = Message::Call(Event::Focus(Some(place)));
    let right;
    // A stream's picture shows, which the zoom controls bring closer.
    let mut zooms = false;
    let mut tile = match slot {
        Slot::OwnScreen => {
            let sharing = voice.sharing.as_ref();
            let live = sharing.is_some_and(|sharing| sharing.phase == SharePhase::Live);
            let status = own_screen_status(app);
            right = voice
                .participants
                .iter()
                .find(|person| person.local)
                .map(|person| person.id.clone());
            let framed = stream_frame(app, OWN_SCREEN, corners, large, false);
            zooms = framed.is_some();
            let note = (!live && framed.is_some()).then_some(status);
            viewers = sharing.and_then(|sharing| stream_viewers(app, &sharing.viewers, None));
            let content = framed.unwrap_or_else(|| own_screen_note(app, size.height));
            let content = if live && !app.shell.focused && !app.call.hide_own_screen {
                paused_share_preview(content)
            } else {
                content
            };
            Tile::new(size, content, Some(Color::BLACK)).chip(tile::chip(
                app.look(),
                Vec::new(),
                tr("Your screen"),
                live,
                note,
            ))
        }
        Slot::Stream(index) => {
            let person = &voice.participants[index];
            right = Some(person.id.clone());
            let content = if let Some(watching) = watched(&person.id) {
                viewers = watch_viewers(watching);
                stop = Some(person);
                let framed = stream_frame(app, &stream_key(&person.id), corners, large, !full);
                zooms = framed.is_some();
                framed.unwrap_or_else(|| tile::note(app.look(), None, watch_status(app, watching)))
            } else {
                on_press = Message::Call(Event::Watch(person.id.clone()));
                let column = column![
                    app.look().glyph(Icon::ScreenShare, 30, NOTE),
                    watch_offer(app, &person.id, watch_pill(app)),
                ]
                .spacing(10)
                .align_x(Alignment::Center);
                let offer = container(column).center(Length::Fill);
                match previews::picture(app, &person.id, size) {
                    Some(picture) => stack![previews::ground(picture, size, round), offer].into(),
                    None => offer.into(),
                }
            };
            Tile::new(size, content, Some(Color::BLACK)).chip(
                app.ctx().cover(
                    crate::privacy::Detail::DisplayNames,
                    tile::chip_in(
                        app.look(),
                        vec![(Icon::ScreenShare, Color::WHITE)],
                        app.layout
                            .display_name(app.client.state(), &person.person, &person.user),
                        crate::fonts::BOLD,
                        true,
                        None,
                        (full && speaking(person)).then_some(theme.live),
                    ),
                ),
            )
        }
        Slot::Person(index) => {
            let person = &voice.participants[index];
            let name = app
                .layout
                .display_name(app.client.state(), &person.person, &person.user);
            right = Some(person.id.clone());
            // Someone who shares without a camera shows the stream in
            // their tile, once it's watched; until then a click watches
            // it.
            let streams_here = stage.stream_in_tile(person);
            let watching = watched(&person.id).filter(|_| streams_here);
            let watched = watching.is_some();
            let filmed = camera_shown(app, person)
                .then(|| frame(app, &person.id, corners))
                .flatten();
            let (content, ground) = if let Some(filmed) = filmed {
                (filmed, Color::BLACK)
            } else if let Some(watching) = watching {
                viewers = watch_viewers(watching);
                stop = Some(person);
                let framed = stream_frame(app, &stream_key(&person.id), corners, large, !full);
                zooms = framed.is_some();
                let content = framed
                    .unwrap_or_else(|| tile::note(app.look(), None, watch_status(app, watching)));
                (content, Color::BLACK)
            } else if let Some(picture) = streams_here
                .then(|| previews::picture(app, &person.id, size))
                .flatten()
            {
                (previews::ground(picture, size, round), Color::BLACK)
            } else {
                // Their picture until their camera's first frame, as
                // without one; a camera whose frames stop keeps its
                // last.
                // On a small tile the picture sits above the name's chip
                // rather than behind it: the chip's 40 px are left free.
                let small = size.height < 200.0;
                let below = if small { CHIP_ROOM } else { 16.0 };
                let mut side = (size.height * 0.45).min(80.0);
                if small {
                    side = side.min(size.height - below - 8.0).max(16.0);
                }
                let side = side.round();
                let opacity = if person.connected { 1.0 } else { 0.5 };
                let avatar = app.ctx().avatar_animated(
                    person.avatar.as_deref(),
                    name,
                    side,
                    side / 2.0,
                    opacity,
                    speaking(person),
                );
                let content = container(avatar).center(Length::Fill).padding(Padding {
                    bottom: below,
                    ..Padding::ZERO
                });
                (content.into(), theme.raised)
            };
            if streams_here && !watched {
                on_press = Message::Call(Event::Watch(person.id.clone()));
            }
            let mut marks = Vec::new();
            if person.speaking_blocked || (person.muted && !person.deafened) {
                marks.push((Icon::MicOff, theme.danger));
            }
            if person.deafened {
                marks.push((Icon::HeadphoneOff, theme.danger));
            }
            let marks_count = marks.len();
            let said = status(person);
            // Only a problem or a lost connection is worth a note; the rest
            // the marks and the ring already say.
            let note = (person.problem.is_some() || !person.connected).then_some(said);
            // A stream with a tile of its own is LIVE there.
            let live = person.streaming && (person.local || person.video.is_none());
            let ring = speaking(person).then_some(theme.live);
            let full_stream = full && streams_here;
            let mut tile = Tile::new(size, content, Some(ground))
                .ring(ring.filter(|_| !full_stream))
                .chip(app.ctx().cover(
                    crate::privacy::Detail::DisplayNames,
                    tile::chip_in(
                        app.look(),
                        marks,
                        name,
                        call_name_font(app, &person.person),
                        live,
                        note,
                        ring.filter(|_| full_stream),
                    ),
                ));
            if person.local && voice.camera_phase == voice::CameraPhase::Starting {
                tile = tile.top_left(tile::pill(tr("Starting camera..."), GLASS, Color::WHITE));
            }
            if streams_here && !watched && size.height < 200.0 {
                // A small tile keeps its picture where its neighbours' are:
                // Watch stream goes on the chip's line, opposite it, or as
                // its icon alone where both don't fit.
                let chip = chip_width(name, marks_count, live);
                let room = size.width - 2.0 * 10.0 - 8.0;
                let corner: Element<'_, Message> = if room >= chip + WATCH_PILL + ALONGSIDE {
                    watch_offer(app, &person.id, watch_pill(app))
                } else if room >= chip + WATCH_PILL {
                    // As tall as the chip, so the two share its line.
                    watch_pill(app)
                } else {
                    tile::glass_button(
                        app.look(),
                        Icon::Eye,
                        tr("Watch stream"),
                        Message::Call(Event::Watch(person.id.clone())),
                    )
                };
                tile = tile.bottom_right(corner);
            } else if streams_here && !watched {
                tile = tile.top_right(watch_offer(app, &person.id, watch_pill(app)));
            }
            tile
        }
    };
    tile = tile.surface(theme, "call");
    if full {
        tile = tile.square();
    }
    let open = stop.is_some_and(|person| volume_open(app, &person.person));
    // A large stream's zoom controls, under the pointer, as Discord's
    // client has them over a focused stream. They stay while a drag of the
    // volume beside them leaves the tile, so its slider keeps its place.
    let zooms_here = large && zooms && (pointed || open);
    let zoom = zooms_here.then_some(app.call.stream_zoom);
    let volume = stop.map(|person| volume_room(app, person, size.width, 1, zoom));
    if let Some(viewers) = viewers {
        tile = tile.top_right(match volume {
            Some((_, true)) => Space::new().into(),
            _ => viewers,
        });
    }
    if zooms_here {
        tile = tile.top_right(zoom_controls(app, app.call.stream_zoom, None));
    }
    // The stream's stop shows on the large tile, and on another while
    // the pointer is on it.
    let remote_stream = stop.is_some();
    if let (Some(person), Some((room, _))) = (stop, volume)
        && (pointed || large || open)
    {
        tile = tile.top_right(volume_control(app, &person.person, room, pointed));
        tile = tile.top_right(tile::glass_button(
            app.look(),
            Icon::X,
            tr("Stop watching"),
            Message::Call(Event::StopWatching(person.id.clone())),
        ));
    }
    if large && pointed {
        let (icon, label) = if full {
            (Icon::Minimize, tr("Exit full screen"))
        } else {
            (Icon::Maximize, tr("Full screen"))
        };
        tile = tile.bottom_right(tile::glass_button(
            app.look(),
            icon,
            label,
            Message::Call(Event::Full(!full)),
        ));
    }
    if large {
        if remote_stream && !full {
            on_press = if zooms {
                Message::Nothing
            } else {
                Message::Call(Event::Focus(None))
            };
        } else {
            on_press = Message::Nothing;
            tile = tile.on_double(Message::Call(Event::Full(!full)));
        }
    }
    // The tile determines which menu opens and what Pop Out shows.
    if let (Some(user), Some(room)) = (right, voice.room.clone()) {
        let popped = stage.tile_of(slot);
        tile = tile.on_right(move |at| {
            Message::Call(Event::TileMenu(
                room.clone(),
                user.clone(),
                popped.clone(),
                at,
            ))
        });
    }
    tile.on_press(on_press)
        .on_point(
            Message::Call(Event::Point(place, true)),
            Message::Call(Event::Point(place, false)),
        )
        .into()
}

/// What a notch of the wheel over a stream's volume changes, in percent.
const VOLUME_STEP: f32 = 5.0;
/// Names a stream's volume on its tile, for tests to find.
pub const STREAM_VOLUME: &str = "stream-volume";

/// How loud someone's stream plays, on its slider's scale.
pub fn stream_volume(person: &str) -> u32 {
    use yapfast_core::volume::{Kind, get, to_slider};
    to_slider(get(Kind::Stream, person)).round() as u32
}

/// The volume `notches` of the wheel take `now` to, to a part of a percent.
pub fn wheel_volume(now: f32, notches: f32) -> f32 {
    let most = f32::from(yapfast_core::volume::MAX_PERCENT);
    (now + notches * VOLUME_STEP).clamp(0.0, most)
}

/// The wheel over someone's stream's volume. What it turned short of a
/// percent, or of leaving the default a volume near it snaps to, counts
/// toward its next turn: a touchpad scrolls a few pixels at a time.
pub(super) fn turn_volume(app: &mut App, person: String, notches: f32) {
    let now = stream_volume(&person);
    let open = (app.call.stream_volume.as_ref()).filter(|open| open.person == person);
    let turned = open.map_or(0.0, |open| open.turned);
    let to = wheel_volume(now as f32 + turned, notches);
    if to.round() as u32 != now {
        change_volume(app, person.clone(), to.round() as u32, true);
    }
    let left = to - stream_volume(&person) as f32;
    if let Some(open) = &mut app.call.stream_volume
        && open.person == person
    {
        open.turned = left;
    }
}

/// Plays someone's stream at `value`, heard again if it was muted, unless
/// that's silent, as Discord's client has it.
pub(super) fn change_volume(app: &mut App, person: String, value: u32, done: bool) {
    use super::popups::person::{set_stream_muted, set_volume};
    use yapfast_core::volume::{Kind, muted};
    if value > 0 && muted(Kind::Stream, &person) {
        set_stream_muted(app, person.clone(), false);
    }
    set_volume(app, Kind::Stream, person, value, done);
}

/// The pointer is over someone's stream's volume, or holds its slider.
pub(super) fn volume_open(app: &App, person: &str) -> bool {
    (app.call.stream_volume.as_ref()).is_some_and(|open| open.person == person)
}

/// The pointer left the volume, which stays open while its slider is held.
pub(super) fn leave_volume(app: &mut App) {
    if let Some(open) = &mut app.call.stream_volume {
        open.over = false;
        if !open.held {
            app.call.stream_volume = None;
        }
    }
}

/// What Mute Stream takes with a slider at its widest beside it.
const VOLUME_ROOMY: f32 = 260.0;

/// The room Mute Stream and its volume have on `person`'s stream, `width`
/// wide, beside its other `buttons` and its `zoom` controls, and whether
/// its viewers make way for them, as they do while the volume is open where
/// not all fit; a space keeps their place in the row, so what's under the
/// pointer stays there.
pub(super) fn volume_room(
    app: &App,
    person: &voice::Participant,
    width: f32,
    buttons: u32,
    zoom: Option<StreamZoom>,
) -> (f32, bool) {
    // Its padding, then each button and its gap.
    let mut room = width - 20.0 - buttons as f32 * 40.0;
    room -= match zoom {
        Some(zoom) if zoom.zoomed() => 188.0,
        Some(_) => 40.0,
        None => 0.0,
    };
    let voice = &app.client.state().voice;
    let watching = voice.watching.iter().find(|w| w.user == person.id);
    let viewers = watching.map_or(0, |watching| {
        let watches =
            |p: &&voice::Participant| p.id != person.id && watching.viewers.contains(&p.id);
        voice.participants.iter().filter(watches).count()
    });
    if viewers == 0 {
        return (room, false);
    }
    room -= 8.0;
    let beside = room - viewers_width(viewers);
    if beside < VOLUME_ROOMY && volume_open(app, &person.person) {
        (room, true)
    } else {
        (beside, false)
    }
}

/// Only the pointer moves the slider it wraps. iced's own would also take
/// the arrow keys from what's typed in while the pointer rests on it, and
/// neither they nor its Ctrl and the wheel ever let go of it.
struct ByPointer;

impl Hooks<Message> for ByPointer {
    type State = Stateless;

    fn update(
        &mut self,
        _: &mut Stateless,
        event: &iced::Event,
        _: At,
        shell: &mut iced::advanced::Shell<'_, Message>,
        child: &mut Inner<'_, '_, Message>,
    ) {
        use iced::{Event, keyboard, mouse};
        if !matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed { .. })
                | Event::Mouse(mouse::Event::WheelScrolled { .. })
        ) {
            child.update(shell);
        }
    }
}

/// Mute Stream with the stream's volume to its left, in the `room` they
/// have: its slider shows while the tile is `pointed`, or on a small tile
/// while the pointer is over the button. The wheel over them changes it too.
pub(super) fn volume_control<'a>(
    app: &'a App,
    person: &str,
    room: f32,
    pointed: bool,
) -> Element<'a, Message> {
    let roomy = room >= VOLUME_ROOMY;
    let open = volume_open(app, person) || pointed && roomy;
    // Without its padding, the button and the gap between them.
    let track = (room - 20.0 - 32.0 - 8.0).min(if roomy { 150.0 } else { 100.0 });
    let slider: Element<'_, Message> = if open && track >= 40.0 {
        let value = stream_volume(person);
        let (dragged, released) = (person.to_owned(), person.to_owned());
        let slider = iced::widget::slider(
            0..=2 * super::VOLUME_MIDDLE,
            super::volume_position(value),
            move |at| {
                let value = super::volume_percent(at);
                Message::Call(Event::StreamVolume(dragged.clone(), value, false))
            },
        )
        .on_release(Message::Call(Event::StreamVolume(released, value, true)))
        .style(video_slider(&app.theme))
        .width(track);
        let percent = (room >= 200.0).then(|| {
            text(format!("{value}%"))
                .size(12)
                .font(crate::fonts::BOLD)
                .color(Color::WHITE)
                .width(36)
        });
        container(
            row![]
                .extend(percent.map(Element::from))
                .push(Wrap::new(slider, ByPointer))
                .spacing(4)
                .align_y(Alignment::Center),
        )
        .padding([0, 10])
        .height(32)
        .align_y(Alignment::Center)
        .style(|_| rounded(GLASS, 16))
        .into()
    } else {
        Space::new().into()
    };
    let group = container(
        row![slider, stream_mute_button(app, person)]
            .spacing(if open { 8 } else { 0 })
            .align_y(Alignment::Center),
    )
    .id(iced::widget::Id::new(STREAM_VOLUME));
    let (over, off, wheel) = (person.to_owned(), person.to_owned(), person.to_owned());
    // A press beside the slider is no press on the tile.
    mouse_area(group)
        .on_press(Message::Nothing)
        .on_enter(Message::Call(Event::StreamVolumeOver(over, true)))
        .on_exit(Message::Call(Event::StreamVolumeOver(off, false)))
        .on_scroll(move |delta| {
            let notches = crate::media_zoom::notches(delta);
            Message::Call(Event::StreamVolumeWheel(wheel.clone(), notches))
        })
        .into()
}

/// A slider over a picture: a thin rail and a white knob.
fn video_slider(
    theme: &crate::theme::Theme,
) -> impl Fn(&iced::Theme, iced::widget::slider::Status) -> iced::widget::slider::Style + use<> {
    let (rail, filled, knob) = (theme.field, theme.accent, Color::WHITE);
    move |_, _| iced::widget::slider::Style {
        rail: iced::widget::slider::Rail {
            backgrounds: (filled.into(), rail.into()),
            width: 4.0,
            border: iced::Border::default().rounded(2),
        },
        handle: iced::widget::slider::Handle {
            shape: iced::widget::slider::HandleShape::Circle { radius: 6.0 },
            background: knob.into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

fn stream_mute_button<'a>(app: &'a App, person: &str) -> Element<'a, Message> {
    let muted = yapfast_core::volume::muted(yapfast_core::volume::Kind::Stream, person);
    let (icon, label) = if muted {
        (Icon::VolumeOff, tr("Unmute"))
    } else {
        (Icon::Volume, tr("Mute Stream"))
    };
    tile::glass_button(
        app.look(),
        icon,
        label,
        Message::Call(Event::ToggleStreamMute(person.to_owned())),
    )
}

/// A large stream's zoom controls, as Discord's client has them over a
/// focused stream: Zoom in, and while it's closer Zoom out and the zoom
/// level's slider between them, from fitted to 5 times. `window` is the
/// pop-out's whose stream they zoom, or none for the stage's.
pub(crate) fn zoom_controls(
    app: &App,
    zoom: StreamZoom,
    window: Option<iced::window::Id>,
) -> Element<'_, Message> {
    use crate::media_zoom::{STREAM_MOST, STREAM_STEP};
    let scale = zoom.scale();
    let step = |by: f32| Message::Call(Event::ZoomTo(window, scale + by));
    let zoom_in = tile::glass_button(app.look(), Icon::ZoomIn, tr("Zoom in"), step(STREAM_STEP));
    if zoom.zoomed() {
        let slider = iced::widget::slider(1.0..=STREAM_MOST, scale, move |scale| {
            Message::Call(Event::ZoomTo(window, scale))
        })
        .step(0.01_f32)
        .width(100)
        .style(video_slider(&app.theme));
        row![
            tile::glass_button(
                app.look(),
                Icon::ZoomOut,
                tr("Zoom out"),
                step(-STREAM_STEP)
            ),
            slider,
            zoom_in,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    } else {
        zoom_in
    }
}

/// The pill on a stream not watched, which a click on its tile watches.
fn watch_pill(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    tile::pill(tr("Watch stream"), theme.danger, theme.on_danger)
}

/// Watch stream, and while another stream is watched, Start watching
/// multiple streams beside it, which watches this one beside the others
/// and leaves what shows large, as Discord's client does.
fn watch_offer<'a>(app: &'a App, user: &str, pill: Element<'a, Message>) -> Element<'a, Message> {
    if app.client.state().voice.watching.is_empty() {
        return pill;
    }
    let alongside = tile::glass_button(
        app.look(),
        Icon::EyePlus,
        tr("Start watching multiple streams"),
        Message::Call(Event::WatchAlongside(user.to_owned())),
    );
    row![pill, alongside]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

/// The key a watched stream's frames go by, by its streamer's id.
pub fn stream_key(user: &str) -> String {
    format!("stream:{user}")
}

/// What a watched stream's tile says until its first picture.
pub fn watch_status(app: &App, watching: &voice::Watching) -> String {
    if app
        .ctx()
        .privacy
        .covers(crate::privacy::Detail::DisplayNames)
    {
        return tr("Waiting for stream...").to_owned();
    }
    if watching.frames.is_none() {
        i18n::fill(tr("Connecting to {}'s stream..."), &[&watching.name])
    } else {
        i18n::fill(tr("Waiting for {}'s picture..."), &[&watching.name])
    }
}

/// Who watches a stream, in the call's order, but its streamer: their
/// faces over its tile.
pub fn stream_viewers<'a>(
    app: &'a App,
    ids: &[String],
    streamer: Option<&str>,
) -> Option<Element<'a, Message>> {
    let voice = &app.client.state().voice;
    let people: Vec<(&str, Option<&str>)> = voice
        .participants
        .iter()
        .filter(|person| Some(person.id.as_str()) != streamer && ids.contains(&person.id))
        .map(|person| (person.user.as_str(), person.avatar.as_deref()))
        .collect();
    let names: Vec<&str> = people.iter().map(|(name, _)| *name).collect();
    let names = i18n::fill(tr("Watching: {}"), &[&names.join(", ")]);
    viewers(app.ctx(), &people, names)
}

/// The call's controls under the stage: mute, deafen, the soundboard, the
/// camera, share the screen, and leave.
fn call_controls(app: &App) -> Element<'_, Message> {
    let theme = &app.theme;
    let voice = &app.client.state().voice;
    let ready = voice_ready(voice);
    let speaking_blocked = voice.speaking_blocked();
    let mic_off = voice.muted || speaking_blocked;
    let mic_label = if speaking_blocked {
        tr("Speaking is restricted in this channel")
    } else if voice.muted {
        tr("Unmute")
    } else {
        tr("Mute")
    };
    let mic_action = (ready && !speaking_blocked).then_some(Message::Call(Event::Mute));
    let when = |message: Message| ready.then_some(message);
    let more = Message::Call(Event::Open(Popup::MoreOptions));
    // A gel theme's call buttons are glossy gel buttons (as asked):
    // plain at rest, lit while on, the danger gel while muted and to leave.
    if crate::theme_art::has_gel(app.ctx()) {
        use crate::theme_art::{GelTone, gel_call_button};
        let ctx = app.ctx();
        let round = (ROUND, ROUND);
        let gel = |icon, label: &'static str, tone, message| {
            gel_call_button(ctx, icon, ROUND_GLYPH, label, tone, round, message)
        };
        let mut row_of = row![].spacing(12).align_y(Alignment::Center);
        row_of = row_of.extend(gel(
            if mic_off { Icon::MicOff } else { Icon::Mic },
            mic_label,
            if mic_off {
                GelTone::Danger
            } else {
                GelTone::Plain
            },
            mic_action,
        ));
        if let Some(button) = gel(
            if voice.deafened {
                Icon::HeadphoneOff
            } else {
                Icon::Headphones
            },
            if voice.deafened {
                tr("Undeafen")
            } else {
                tr("Deafen")
            },
            if voice.deafened {
                GelTone::Danger
            } else {
                GelTone::Plain
            },
            when(Message::Call(Event::Deafen)),
        ) {
            row_of = row_of.push(ctx.popup_on_right_click(button, Popup::Output));
        }
        if voice.soundboard.is_some()
            && let Some(button) = gel(
                Icon::Soundboard,
                tr("Open Soundboard"),
                GelTone::Plain,
                when(Message::Call(Event::Open(Popup::Soundboard))),
            )
        {
            row_of = row_of.push(ctx.popup_on_right_click(button, Popup::SoundboardVolume));
        }
        if voice.can_film {
            let on = voice.camera_phase != voice::CameraPhase::Off;
            let starting = voice.camera_phase == voice::CameraPhase::Starting;
            if let Some(button) = gel(
                if on { Icon::Video } else { Icon::VideoOff },
                if starting {
                    tr("Starting camera...")
                } else if on {
                    tr("Turn off camera")
                } else {
                    tr("Turn on camera")
                },
                if on { GelTone::Lit } else { GelTone::Plain },
                when(Message::Call(Event::Camera)),
            ) {
                row_of = row_of.push(ctx.popup_on_right_click(button, Popup::Camera));
            }
        }
        let sharing = voice.sharing.is_some();
        if (can_share(ctx) || sharing)
            && let Some(button) = gel(
                Icon::ScreenShare,
                if sharing {
                    tr("Stream Settings")
                } else {
                    tr("Share your screen")
                },
                if sharing {
                    GelTone::Lit
                } else {
                    GelTone::Plain
                },
                when(Message::Call(if sharing {
                    Event::StreamSettings
                } else {
                    Event::Open(Popup::Share)
                })),
            )
        {
            row_of = row_of.push(ctx.spot(button));
        }
        if let Some(button) = gel(
            Icon::Ellipsis,
            tr("More Options"),
            GelTone::Plain,
            when(more),
        ) {
            row_of = row_of.push(ctx.spot(button));
        }
        let leaving = voice.phase == voice::Phase::Leaving;
        row_of = row_of.extend(gel_call_button(
            ctx,
            Icon::PhoneOff,
            ROUND_GLYPH,
            tr("Leave voice"),
            GelTone::Danger,
            (76.0, ROUND),
            (!leaving).then_some(Message::Call(Event::Leave)),
        ));
        return container(row_of)
            .padding(Padding {
                top: 8.0,
                bottom: 16.0,
                left: 16.0,
                right: 16.0,
            })
            .center_x(Length::Fill)
            .height(CONTROLS_HEIGHT)
            .into();
    }
    let alert = faded(theme.danger, 0.18);
    let face = |icon| app.look().glyph(icon, ROUND_GLYPH, theme.text);
    let mut controls = row![
        controls::round_button(
            app.look().device_glyph(
                if mic_off { Icon::MicOff } else { Icon::Mic },
                ROUND_GLYPH,
                theme.text,
                false
            ),
            mic_label,
            if mic_off { alert } else { theme.raised },
            theme,
            mic_action,
        ),
        app.ctx().popup_on_right_click(
            controls::round_button(
                app.look().device_glyph(
                    if voice.deafened {
                        Icon::HeadphoneOff
                    } else {
                        Icon::Headphones
                    },
                    ROUND_GLYPH,
                    theme.text,
                    false,
                ),
                if voice.deafened {
                    tr("Undeafen")
                } else {
                    tr("Deafen")
                },
                if voice.deafened { alert } else { theme.raised },
                theme,
                when(Message::Call(Event::Deafen)),
            ),
            Popup::Output,
        ),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if voice.soundboard.is_some() {
        controls = controls.push(app.ctx().popup_on_right_click(
            controls::round_button(
                face(Icon::Soundboard),
                tr("Open Soundboard"),
                theme.raised,
                theme,
                when(Message::Call(Event::Open(Popup::Soundboard))),
            ),
            Popup::SoundboardVolume,
        ));
    }
    if voice.can_film {
        let on = voice.camera_phase != voice::CameraPhase::Off;
        let starting = voice.camera_phase == voice::CameraPhase::Starting;
        controls = controls.push(app.ctx().popup_on_right_click(
            controls::round_button(
                face(if on { Icon::Video } else { Icon::VideoOff }),
                if starting {
                    tr("Starting camera...")
                } else if on {
                    tr("Turn off camera")
                } else {
                    tr("Turn on camera")
                },
                if on {
                    faded(theme.live, 0.22)
                } else {
                    theme.raised
                },
                theme,
                when(Message::Call(Event::Camera)),
            ),
            Popup::Camera,
        ));
    }
    let sharing = voice.sharing.is_some();
    if can_share(app.ctx()) || sharing {
        let share = controls::round_button(
            face(Icon::ScreenShare),
            if sharing {
                tr("Stream Settings")
            } else {
                tr("Share your screen")
            },
            if sharing {
                faded(theme.live, 0.22)
            } else {
                theme.raised
            },
            theme,
            when(Message::Call(if sharing {
                Event::StreamSettings
            } else {
                Event::Open(Popup::Share)
            })),
        );
        controls = controls.push(app.ctx().spot(share));
    }
    controls = controls.push(app.ctx().spot(controls::round_button(
        face(Icon::Ellipsis),
        tr("More Options"),
        theme.raised,
        theme,
        when(more),
    )));
    let leaving = voice.phase == voice::Phase::Leaving;
    let (danger, danger_hover) = (theme.danger, theme.danger_hover);
    let opacity = if leaving { 0.5 } else { 1.0 };
    let leave = button(
        app.look()
            .glyph(Icon::PhoneOff, ROUND_GLYPH, theme.on_danger)
            .boxed(Length::Fill),
    )
    .width(76)
    .height(ROUND)
    .padding(0)
    .on_press_maybe((!leaving).then_some(Message::Call(Event::Leave)))
    // In the theme's corners, as Slint's `Look.radius(26px)`: a pill
    // stock, a square box in Zine's.
    .style(controls::lit_style(
        Some(faded(danger, opacity)),
        faded(danger_hover, opacity),
        theme.radius(ROUND / 2.0),
    ));
    let leave = iced::widget::tooltip(
        leave,
        controls::tip(theme, tr("Leave voice")),
        iced::widget::tooltip::Position::Top,
    )
    .gap(6);
    // The buttons plugins add to a call, apart from Yapfast's own controls
    // and before Leave, each naming its plugin (`call.actions`).
    #[cfg(feature = "plugins")]
    if let Some(plugins) = crate::plugin_slots::buttons(
        app.ctx(),
        yapfast_core::plugins::slots::Slot::CallActions,
        voice.room.as_deref().unwrap_or_default(),
    ) {
        let line = theme.line;
        controls = controls.push(
            iced::widget::container(iced::widget::Space::new())
                .width(1)
                .height(24)
                .style(move |_| crate::style::fill(line)),
        );
        controls = controls.push(plugins);
    }
    container(controls.push(leave))
        .padding(Padding {
            top: 8.0,
            bottom: 16.0,
            left: 16.0,
            right: 16.0,
        })
        .center_x(Length::Fill)
        .height(CONTROLS_HEIGHT)
        .into()
}

/// The frames of the screen this account shares, by their key.
pub const OWN_SCREEN: &str = "share:own";

/// What this account's own stream says in place of its picture.
pub fn own_screen_status(app: &App) -> &'static str {
    if app.call.hide_own_screen {
        tr("This stream has been hidden.")
    } else {
        share_status(&app.client.state().voice)
    }
}

/// This account's own stream without a picture: what it's doing, or that
/// it's hidden, with Watch stream under that where a tile `height` tall has
/// the room.
pub(super) fn own_screen_note(app: &App, height: f32) -> Element<'_, Message> {
    let status = own_screen_status(app);
    if !app.call.hide_own_screen || height < 200.0 {
        return tile::note(app.look(), Some(Icon::ScreenShare), status);
    }
    let column = column![
        app.look().glyph(Icon::ScreenShare, 30, NOTE),
        text(status).size(14).color(NOTE).align_x(Alignment::Center),
        watch_pill(app),
    ]
    .spacing(10)
    .align_x(Alignment::Center);
    container(column)
        .padding([0, 16])
        .center(Length::Fill)
        .into()
}

/// About how wide [`viewers`] draws for `people`: its eye, padding and gaps,
/// the faces, and its 13 px bold digits.
fn viewers_width(people: usize) -> f32 {
    let digits = |number: usize| number.to_string().len() as f32 * 8.5;
    let faces = 26.0 + (people.clamp(1, 3) - 1) as f32 * 15.0;
    let more = if people > 3 {
        4.0 + 8.5 + digits(people - 3)
    } else {
        0.0
    };
    42.0 + digits(people) + faces + more
}

/// Who watches a stream, over its top right: an eye and how many, the first
/// three's avatars overlapping and how many more; their names in a tooltip.
pub fn viewers<'a>(
    ctx: crate::ctx::Ctx<'a>,
    people: &[(&'a str, Option<&'a str>)],
    names: String,
) -> Option<Element<'a, Message>> {
    if people.is_empty() {
        return None;
    }
    let mut faces = stack![];
    let shown = people.len().min(3);
    for (index, (name, avatar)) in people.iter().take(shown).enumerate() {
        let ring = container(ctx.avatar(*avatar, name, 22.0, 11.0, 1.0))
            .padding(2)
            .style(|_| rounded(Color::BLACK, 13));
        faces = faces.push(pin(ring).x(index as f32 * 15.0));
    }
    let faces = faces.width(26.0 + (shown as f32 - 1.0) * 15.0).height(26);
    let mut face = row![
        ctx.look.glyph(Icon::Eye, 16, Color::WHITE),
        text(people.len().to_string())
            .size(13)
            .font(crate::fonts::BOLD)
            .color(Color::WHITE),
        Space::new().width(2),
        faces,
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if people.len() > 3 {
        face = face.push(
            text(format!("+{}", people.len() - 3))
                .size(13)
                .font(crate::fonts::BOLD)
                .color(Color::WHITE),
        );
    }
    let stack = container(face)
        .padding(iced::Padding {
            left: 8.0,
            right: 4.0,
            ..iced::Padding::ZERO
        })
        .height(30)
        .align_y(Alignment::Center)
        .style(|_| rounded(GLASS, 15));
    if ctx.privacy.covers(crate::privacy::Detail::DisplayNames) {
        return Some(stack.into());
    }
    Some(
        iced::widget::tooltip(
            stack,
            controls::tip(ctx.look.theme, names),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(6)
        .into(),
    )
}

impl<'a> crate::ctx::Ctx<'a> {
    /// A control that opens a popup above itself: where it is is kept as
    /// it's pressed.
    pub fn spot(self, child: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        Spot::new(child, &self.call.spot).into()
    }

    pub fn popup_on_right_click(
        self,
        child: Element<'a, Message>,
        popup: Popup,
    ) -> Element<'a, Message> {
        self.spot(mouse_area(child).on_right_press(Message::Call(Event::Open(popup))))
    }
}

/// Sharing a screen can start: Discord's call, connected.
pub fn can_share(ctx: crate::ctx::Ctx<'_>) -> bool {
    let state = ctx.state;
    let voice = &state.voice;
    !state.preview
        && voice.phase == voice::Phase::Connected
        && voice.room.as_deref().is_some_and(|room| {
            yapfast_core::network::Network::of(room) == yapfast_core::network::Network::Discord
        })
}

/// The font of someone's name on their call tile: their display name
/// style's, as the call's voice channel lists them by their user id, else
/// the usual bold.
pub(crate) fn call_name_font(app: &App, person: &str) -> iced::Font {
    let state = app.client.state();
    let own = state
        .voice
        .room
        .as_deref()
        .and_then(|room| state.rooms.iter().find(|listed| listed.id == room))
        .and_then(|room| room.people.iter().find(|listed| listed.id == person))
        .and_then(|listed| {
            let style = state.cosmetics.style(listed.style.as_deref())?;
            crate::looks::name_look(Some(style), &listed.name, true, true)
        })
        .and_then(|look| look.font());
    crate::fonts::style_font(own, 700)
}
