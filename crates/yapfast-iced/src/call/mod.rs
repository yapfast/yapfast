//! The call this account is in, wherever the window shows it:
//!
//! - `stage/`, a call's stage: its tiles, the controls under it, a voice
//!   channel's Join;
//! - `dock.rs`, the dock above the account's card: how the call is, its
//!   channel, sharing, and the soundboard, camera and share buttons;
//! - `popups/`, what opens from the controls: the device menus with the
//!   microphone's level, the share menu, the soundboard, someone's volumes;
//! - `details.rs`, the connection in detail from the signal: the ping, its
//!   graph, the loss, the privacy code and the stream's encoding;
//! - `dm.rs`, a DM's call: its invitation above the messages, a call
//!   ringing elsewhere, and the question before switching calls;
//! - `corner.rs`, the stream or camera kept in a corner while the call is
//!   off screen, and the large tile full screen;
//! - `popout.rs`, a tile popped out into a window of its own.
//!
//! The tiles are the kit's [`crate::tile`]; a frame is drawn by
//! [`crate::video`].

pub mod corner;
pub mod details;
pub mod dm;
pub mod dock;
pub mod popout;
pub(crate) mod popups;
pub mod stage;

use std::{
    cell::Cell,
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{Point, Rectangle, Task, Vector};
use yapfast_core::{
    application::Action,
    chat::VoicePerson,
    i18n::{self, tr},
    meter::InputMeter,
    sounds::Sound,
    voice::{self, Command, Phase},
};

#[cfg(test)]
pub use details::LinkEvent;
pub use details::Tab as LinkTab;
pub use popups::device_rows;
#[cfg(test)]
pub use popups::{Listing, ShareEvent};
pub use stage::{Focus, speaking};

use crate::app::{App, Message};

// Give 0–100% as much room as 100–400%. Each point of boost takes one
// track unit, so each point below 100% takes three.
const VOLUME_MIDDLE: u32 = yapfast_core::volume::MAX_PERCENT as u32 - 100;

fn volume_position(percent: u32) -> u32 {
    if percent <= 100 {
        percent * VOLUME_MIDDLE / 100
    } else {
        VOLUME_MIDDLE + (percent - 100)
    }
}

fn volume_percent(position: u32) -> u32 {
    if position <= VOLUME_MIDDLE {
        (position * 100 + VOLUME_MIDDLE / 2) / VOLUME_MIDDLE
    } else {
        100 + (position - VOLUME_MIDDLE)
    }
}

/// Call and device volumes share a track. Only the handle and the mark
/// use track positions. The label and events use the saved percentage.
pub(crate) fn volume_slider<'a>(
    label: impl Into<std::borrow::Cow<'a, str>>,
    percent: u32,
    change: impl Fn(u32) -> Message + 'a,
) -> crate::controls::Slider<'a, Message> {
    let percent = percent.min(u32::from(yapfast_core::volume::MAX_PERCENT));
    crate::controls::slider(
        label,
        volume_position(percent),
        2 * VOLUME_MIDDLE,
        move |at| change(volume_percent(at)),
    )
    .mark_at(VOLUME_MIDDLE)
    .shown(format!("{percent}%"))
}

#[test]
fn volume_slider_centers_normal_volume_and_preserves_saved_percentages() {
    let end = volume_position(400);
    assert_eq!(
        [0, 1, 2, 3, 4].map(|i| volume_percent(i * end / 4)),
        [0, 50, 100, 250, 400]
    );
    for percent in 0..=400 {
        assert_eq!(volume_percent(volume_position(percent)), percent);
    }
}

/// Sidebar rows can move or disappear while the profile waits for a
/// second click. Keep the original target independently of the row.
pub(crate) struct StreamClick {
    room: String,
    user: String,
    at: Point,
    pub(crate) due: Instant,
}

/// The call's own state in the window: what the stage shows large, its
/// scroll, what's open, the corner picture, the ring.
#[derive(Default)]
pub struct Call {
    pub(crate) stream_click: Option<StreamClick>,
    pub focus: Option<Focus>,
    /// The large stream's zoom, from the wheel and drags over it.
    pub stream_zoom: crate::media_zoom::StreamZoom,
    /// Whose streams were watched as the window last looked, so one
    /// watched in place of another starts large.
    pub watched: Vec<String>,
    /// The large tile over the whole window.
    pub full: bool,
    /// The voice channels whose strip of members under a large tile is
    /// hidden: kept for each channel while Yapfast runs, through leaving
    /// and joining again, as Discord's client keeps it.
    pub members_hidden: HashSet<String>,
    pub hide_own_camera: bool,
    /// This account's own stream shows a notice in place of its preview.
    pub hide_own_screen: bool,
    pub hide_non_video: bool,
    last_stream_audio: Option<voice::StreamAudio>,
    /// How far the stage is scrolled, and the tile the pointer is on, by its
    /// place.
    pub scrolled: f32,
    pub pointed: Option<usize>,
    /// The popup open from a control, and where that control is.
    pub popup: Option<Popup>,
    pub spot: Cell<Rectangle>,
    /// The device list open in a device menu.
    pub listing: bool,
    /// The soundboard slider's position while it is being adjusted.
    pub soundboard_volume: Option<u32>,
    /// The DM call whose region picker is open.
    pub region_picker: Option<String>,
    /// The share menu's choices, once its sources are listed; while
    /// they're being listed, which listing the menu waits for, by its
    /// count (`listings`), so one answering after a cancel opens nothing.
    pub share: Option<popups::Share>,
    pub share_listing: Option<u64>,
    pub listings: u64,
    /// The corner picture's corner, and how far it's dragged from it.
    pub left: bool,
    pub bottom: bool,
    pub drag: Option<Vector>,
    /// The corner picture is held, and where the pointer first moved.
    pub grab: Option<Option<Point>>,
    /// Its grip is held, and where the pointer took it: the corner picture
    /// is resized while it is.
    pub resize: Option<Resize>,
    /// The call was connected as the window last looked: it unmutes or
    /// deafens on joining once.
    pub ready: bool,
    /// Push-to-talk activated its sound and has not yet played deactivation.
    pub ptt_sounded: bool,
    /// The same for push-to-mute, which sounds the other way around.
    pub mute_sounded: bool,
    /// The microphone's level while the input menu shows it, read as
    /// its meter is drawn.
    pub meter: Option<InputMeter>,
    /// The stage's size as the window last laid it out, under whatever
    /// banners sit over the call: what the cameras' frames are placed by.
    pub stage_seen: Cell<Option<iced::Size>>,
    /// The DM call panel height when its resize drag began.
    pub dm_panel_drag: Option<f32>,
    /// A call ringing this account, while it rings.
    pub ringer: Option<yapfast_core::ring::Ringer>,
    /// Since when the call has been connected, by its room, and the
    /// dock's channel line under the pointer.
    pub since: Option<(String, std::time::Instant)>,
    pub detail_lit: bool,
    /// The noise suppression the dock's toggle turns back on.
    pub noise_last: yapfast_core::noise::Suppressor,
    /// The connection's details, while they or the signal's tooltip show.
    pub details: details::Details,
    /// The window the large tile's full screen put full screen, and
    /// whether the desktop had it so already, in which case leaving keeps
    /// it so.
    pub screen: Option<(iced::window::Id, bool)>,
    /// The tiles popped out, each in a window of its own.
    pub popouts: Vec<popout::Popout>,
    /// The stream whose volume the pointer is over, or holds.
    pub stream_volume: Option<StreamVolume>,
}

/// A stream's volume on its tile, while the pointer is over it or its Mute
/// Stream, or holds its slider.
#[derive(Clone, Debug)]
pub struct StreamVolume {
    /// Whose stream, by the id volumes are kept by.
    pub person: String,
    pub over: bool,
    pub held: bool,
    /// How far the wheel turned past the volume it's at, in percent.
    pub turned: f32,
}

/// The corner picture's grip held: where the pointer took it, and how wide
/// the picture was then, which the drag adds to.
#[derive(Clone, Copy, Debug)]
pub struct Resize {
    pub from: Point,
    pub width: f32,
}

/// What opens from a control, above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popup {
    Input,
    Output,
    /// The cameras to film with, from the camera button.
    Camera,
    Share,
    Soundboard,
    SoundboardVolume,
    MoreOptions,
    /// The connection's details, from the signal.
    Link,
}

/// What's done to the call, or in it.
#[derive(Clone, Debug)]
pub enum Event {
    /// A voice channel's Join, or a DM's call joined.
    Join(String),
    Leave,
    ToggleRegionPicker(String),
    SetRegion(String, String),
    Mute,
    Deafen,
    Camera,
    /// The dock's noise suppression, off or back on.
    Noise,
    StopSharing,
    ToggleOwnScreen,
    StreamQuality,
    StreamSettings,
    InviteToVoice,
    Watch(String),
    /// Start watching multiple streams on someone's tile: theirs beside
    /// those watched, leaving what's large.
    WatchAlongside(String),
    /// Stop watching someone's stream, by their id.
    StopWatching(String),
    ToggleStreamMute(String),
    /// A tile shown large, by its place, or none.
    Focus(Option<usize>),
    Full(bool),
    /// The wheel over the large stream: its notches, and where the
    /// pointer is from the tile's middle as a part of its size.
    ZoomStream(f32, iced::Vector),
    /// A drag over the large stream while it's closer, as a part of the
    /// tile's size.
    PanStream(iced::Vector),
    /// The bottom participant strip hidden or shown while a tile is large.
    ToggleMembers,
    ToggleOwnCamera,
    ToggleNonVideo,
    Scrolled(f32),
    Point(usize, bool),
    /// A control's popup, opened above it, or the open one closed.
    Open(Popup),
    Close,
    Share(popups::ShareEvent),
    /// The device list in a device menu, opened or closed; a device chosen,
    /// the microphone's or the speakers', by its row.
    List,
    Device(bool, usize),
    /// A camera chosen in the camera menu, by its row: the call films
    /// with it from now on, in place of the one it was filming with.
    CameraDevice(usize),
    /// A device menu's volume, the microphone's or the speakers', and
    /// whether it's the drag's last.
    DeviceVolume(bool, u32, bool),
    SoundboardVolume(u32, bool),
    Suppressor(yapfast_core::noise::Suppressor),
    /// A soundboard sound played for everyone, heard here first, or starred.
    Play(String),
    Preview(String),
    Favorite(String, bool),
    /// Someone's voice or stream volume in their menu, and whether it's the
    /// drag's last.
    Volume(yapfast_core::volume::Kind, u32, bool),
    /// The pointer onto Mute Stream on someone's stream, or its slider, or
    /// off them; by the id volumes are kept by, as the next two.
    StreamVolumeOver(String, bool),
    /// The slider beside it, and whether it's the drag's last.
    StreamVolume(String, u32, bool),
    /// The wheel over them, in notches.
    StreamVolumeWheel(String, f32),
    /// Someone in a call right clicked, by the call's room and their id,
    /// where in the window.
    Person(String, String, Point),
    /// A right click on a stage tile opens its participant or stream menu.
    TileMenu(String, String, Focus, Point),
    /// A tile popped out into a window of its own, from its menu.
    PopOut(Focus),
    /// The pop-out's tile right clicked, in that window.
    PopoutMenu(iced::window::Id, String, String, Point),
    /// The pop-out's Return button: the window closes, its tile back in
    /// the call.
    PopoutReturn(iced::window::Id),
    /// The pop-out's Stay On Top, on or off.
    PopoutOnTop(iced::window::Id),
    /// The pointer onto the pop-out's tile, or off it.
    PopoutPoint(iced::window::Id, bool),
    /// The pop-out laid out at this size.
    PopoutResized(iced::window::Id, iced::Size),
    /// The wheel and a drag over the pop-out's stream, as over the large
    /// stream's (`ZoomStream`, `PanStream`).
    PopoutZoom(iced::window::Id, f32, iced::Vector),
    PopoutPan(iced::window::Id, iced::Vector),
    /// The zoom controls' magnifiers and slider: the stream in the
    /// pop-out's window, or the stage's large one, at this scale.
    ZoomTo(Option<iced::window::Id>, f32),
    /// One release on a streamer in the sidebar, then the end of the
    /// double-click interval if the second release doesn't beat it.
    ClickStreamer(String, String),
    StreamerProfile(Instant),
    /// Someone's stream from their LIVE or a double click in the sidebar.
    ShowPerson(String, String),
    /// Someone's row in a voice channel clicked: their card, at the
    /// pointer.
    Profile(String),
    /// The call's channel or DM shown, from the dock or the corner; the
    /// dock's line to it under the pointer.
    OpenCall,
    DetailLit(bool),
    /// The line over the call saying it stays connected, closed for good.
    HideHint,
    ResizeDmPanel(f32),
    DmPanelResized,
    ResetDmPanel,
    /// A second of the call's clock.
    Second,
    /// In the connection's details, or on the signal.
    Link(details::LinkEvent),
    DismissError,
    /// A DM's call answered, or declined.
    Answer(String, bool),
    /// The open DM's call started, with the camera or without.
    Start(bool),
    /// Switching calls confirmed, or not.
    Switch(bool),
    /// The corner picture pressed, its grip's or elsewhere; the pointer
    /// moved to here in the window while it's held, and let go.
    Grab,
    DragTo(Point),
    Drop,
}

/// Whether the call's strip of members under a large tile is hidden.
pub fn members_hidden(app: &App) -> bool {
    app.client
        .state()
        .voice
        .room
        .as_ref()
        .is_some_and(|room| app.call.members_hidden.contains(room))
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let voice = &app.client.state().voice;
    let action = match event {
        Event::Join(room) => Action::RequestJoinVoice(room),
        Event::Leave => {
            app.call.region_picker = None;
            Action::Voice(Command::Leave)
        }
        Event::ToggleRegionPicker(room) => {
            if app.call.region_picker.as_ref() == Some(&room) {
                app.call.region_picker = None;
                return Task::none();
            }
            app.call.region_picker = Some(room);
            Action::LoadCallRegions
        }
        Event::SetRegion(room, region) => {
            app.call.region_picker = None;
            Action::SetCallRegion { room, region }
        }
        Event::ToggleOwnCamera | Event::ToggleNonVideo => {
            if matches!(event, Event::ToggleOwnCamera) {
                app.call.hide_own_camera = !app.call.hide_own_camera;
            } else {
                app.call.hide_non_video = !app.call.hide_non_video;
            }
            app.call.pointed = None;
            return call_sync(app);
        }
        Event::Mute => Action::Voice(Command::Mute(!voice.muted)),
        Event::Deafen => Action::Voice(Command::Deafen(!voice.deafened)),
        // A click while the camera starts cancels it.
        Event::Camera => Action::Voice(Command::Video(
            voice.camera_phase == voice::CameraPhase::Off,
        )),
        Event::Noise => {
            toggle_noise(app);
            return Task::none();
        }
        Event::StopSharing => Action::Voice(Command::StopLive),
        Event::ToggleOwnScreen => {
            app.call.hide_own_screen = !app.call.hide_own_screen;
            // Hidden, it isn't large any more, as in Discord's client.
            if app.call.hide_own_screen && app.call.focus == Some(Focus::OwnScreen) {
                stage::focus_tile(app, None);
            } else {
                stage::place_videos(app);
            }
            return Task::none();
        }
        Event::StreamQuality => return popups::share::open_quality(app),
        Event::StreamSettings => return popups::share::open_stream_settings(app),
        Event::InviteToVoice => {
            let Some(room) = voice.room.clone() else {
                return Task::none();
            };
            popups::close_popup(app);
            Action::OpenInvite(room)
        }
        // A click on a stream's tile shows it large; with Shift it's
        // watched beside those watched, as in Discord's client.
        Event::Watch(user) => {
            app.call.focus = Some(Focus::Stream(user.clone()));
            if app.modifiers.shift() {
                Action::WatchAlongside(user)
            } else {
                Action::Voice(Command::Watch(user))
            }
        }
        Event::WatchAlongside(user) => Action::WatchAlongside(user),
        Event::StopWatching(user) => Action::Voice(Command::StopWatching(user)),
        Event::ToggleStreamMute(person) => {
            let muted = !yapfast_core::volume::muted(yapfast_core::volume::Kind::Stream, &person);
            popups::person::set_stream_muted(app, person, muted);
            return Task::none();
        }
        Event::Focus(place) => {
            crate::call::stage::focus_tile(app, place);
            return Task::none();
        }
        Event::Full(full) => {
            app.call.full = full && app.call.focus.is_some();
            app.call.pointed = None;
            crate::call::stage::place_videos(app);
            return Task::none();
        }
        Event::ZoomStream(notches, at) => {
            app.call.stream_zoom.wheel(notches, at);
            return Task::none();
        }
        Event::PanStream(by) => {
            app.call.stream_zoom.pan(by);
            return Task::none();
        }
        Event::ToggleMembers => {
            if let Some(room) = app.client.state().voice.room.clone()
                && !app.call.members_hidden.remove(&room)
            {
                app.call.members_hidden.insert(room);
            }
            app.call.scrolled = 0.0;
            app.call.pointed = None;
            crate::call::stage::place_videos(app);
            return Task::none();
        }
        Event::Scrolled(scrolled) => {
            app.call.scrolled = scrolled;
            crate::call::stage::place_videos(app);
            return Task::none();
        }
        Event::Point(place, entered) => {
            if entered {
                app.call.pointed = Some(place);
            } else if app.call.pointed == Some(place) {
                app.call.pointed = None;
                stage::leave_volume(app);
            }
            return Task::none();
        }
        Event::Open(popup) => return crate::call::popups::open_popup(app, popup),
        Event::Close => {
            crate::call::popups::close_popup(app);
            return Task::none();
        }
        Event::Share(event) => return crate::call::popups::share::share_event(app, event),
        Event::List => {
            app.call.listing = !app.call.listing;
            return Task::none();
        }
        Event::Device(input, index) => {
            app.call.listing = false;
            let devices = if input {
                &voice.microphones
            } else {
                &voice.speakers
            };
            let Some(device) = devices.get(index) else {
                return Task::none();
            };
            let id = device.id.clone();
            if input {
                // The level follows the microphone chosen.
                app.call.meter = Some(InputMeter::start(Some(&id)));
            }
            Action::Voice(if input {
                Command::Microphone(Some(id))
            } else {
                Command::Speaker(Some(id))
            })
        }
        Event::CameraDevice(index) => {
            let Some(device) = voice.cameras.get(index) else {
                return Task::none();
            };
            let id = device.id.clone();
            popups::close_popup(app);
            Action::Voice(Command::Camera(id))
        }
        Event::DeviceVolume(input, value, done) => {
            crate::call::popups::device::device_volume(app, input, value, done);
            return Task::none();
        }
        Event::SoundboardVolume(value, done) => {
            let draft = &mut app.call.soundboard_volume;
            if !done {
                *draft = Some(value);
                return Task::none();
            }
            Action::SoundboardVolume(draft.take().unwrap_or(value) as f32)
        }
        Event::Suppressor(suppressor) => {
            let chosen = noise_chosen(suppressor);
            app.client.dispatch(Action::VoiceChosen(Box::new(chosen)));
            choose_suppressor(app, suppressor);
            return Task::none();
        }
        Event::Play(sound) => Action::Voice(Command::Soundboard(sound)),
        Event::Preview(sound) => Action::Voice(Command::PreviewSound(sound)),
        Event::Favorite(sound, on) => Action::Voice(Command::FavoriteSound(sound, on)),
        Event::Volume(kind, value, done) => {
            crate::call::popups::person::person_volume(app, kind, value, done);
            return Task::none();
        }
        Event::Person(room, user, at) => {
            app.call.stream_click = None;
            return crate::call::popups::person::open_voice_menu(app, None, None, room, user, at);
        }
        Event::TileMenu(room, user, tile, at) => {
            return crate::call::popups::person::open_voice_menu(
                app,
                None,
                Some(tile),
                room,
                user,
                at,
            );
        }
        Event::PopOut(tile) => return popout::open(app, tile),
        Event::PopoutMenu(id, room, user, at) => {
            let place = popout::find(app, id).map(|popout| (id, popout.size));
            return crate::call::popups::person::open_voice_menu(app, place, None, room, user, at);
        }
        Event::PopoutReturn(id) => return popout::close(app, id),
        Event::PopoutOnTop(id) => return popout::on_top(app, id),
        Event::StreamVolumeOver(person, true) => {
            let held = (app.call.stream_volume.as_ref())
                .is_some_and(|open| open.held && open.person == person);
            app.call.stream_volume = Some(StreamVolume {
                person,
                over: true,
                held,
                turned: 0.0,
            });
            return Task::none();
        }
        Event::StreamVolumeOver(person, false) => {
            if stage::volume_open(app, &person) {
                stage::leave_volume(app);
            }
            return Task::none();
        }
        Event::StreamVolume(person, value, done) => {
            if let Some(open) = &mut app.call.stream_volume {
                open.held = !done;
                open.turned = 0.0;
                if done && !open.over {
                    app.call.stream_volume = None;
                }
            }
            // A release says the volume as last drawn, which a quick click
            // on the slider has changed since.
            let value = if done {
                stage::stream_volume(&person)
            } else {
                value
            };
            stage::change_volume(app, person, value, done);
            return Task::none();
        }
        Event::StreamVolumeWheel(person, notches) => {
            stage::turn_volume(app, person, notches);
            return Task::none();
        }
        Event::PopoutPoint(id, pointed) => {
            if let Some(popout) = popout::find_mut(app, id) {
                popout.pointed = pointed;
            }
            if !pointed {
                stage::leave_volume(app);
            }
            return Task::none();
        }
        Event::PopoutResized(id, size) => {
            let Some(popout) = popout::find_mut(app, id) else {
                return Task::none();
            };
            if popout.size != size {
                popout.size = size;
                crate::call::stage::place_videos(app);
            }
            return Task::none();
        }
        Event::PopoutZoom(id, notches, at) => {
            if let Some(popout) = popout::find_mut(app, id) {
                popout.zoom.wheel(notches, at);
            }
            return Task::none();
        }
        Event::PopoutPan(id, by) => {
            if let Some(popout) = popout::find_mut(app, id) {
                popout.zoom.pan(by);
            }
            return Task::none();
        }
        Event::ZoomTo(window, scale) => {
            match window {
                Some(id) => {
                    if let Some(popout) = popout::find_mut(app, id) {
                        popout.zoom.set(scale);
                    }
                }
                None => app.call.stream_zoom.set(scale),
            }
            return Task::none();
        }
        Event::ClickStreamer(room, user) => {
            const WAIT: Duration = Duration::from_millis(300);
            let now = Instant::now();
            let at = app.pressed.get();
            if app.call.stream_click.take().is_some_and(|first| {
                first.room == room
                    && first.user == user
                    && now <= first.due
                    && at.distance(first.at) < 6.0
            }) {
                return update(app, Event::ShowPerson(room, user));
            }
            let due = now + WAIT;
            app.call.stream_click = Some(StreamClick {
                room,
                user,
                at,
                due,
            });
            return Task::perform(async { tokio::time::sleep(WAIT).await }, move |()| {
                Message::Call(Event::StreamerProfile(due))
            });
        }
        Event::StreamerProfile(due) => {
            if let Some(click) = app.call.stream_click.take_if(|click| click.due == due)
                && click.at == app.pressed.get()
            {
                return app.open_card(click.user, click.at);
            }
            return Task::none();
        }
        Event::ShowPerson(room, user) => {
            app.call.stream_click = None;
            if voice.room.as_ref() == Some(&room)
                && voice
                    .participants
                    .iter()
                    .any(|person| person.id == user && person.streaming && !person.local)
            {
                let focus = Focus::Stream(user.clone());
                if app.call.focus.as_ref() != Some(&focus) {
                    app.call.stream_zoom = crate::media_zoom::StreamZoom::default();
                    app.call.focus = Some(focus);
                }
            }
            Action::ShowVoicePerson { room, user }
        }
        Event::Profile(user) => {
            app.call.stream_click = None;
            let at = app.pressed.get();
            return app.open_card(user, at);
        }
        Event::OpenCall => {
            // The corner's tile shows large in the call it returns to.
            if let Some(place) = crate::call::stage::corner_place(app) {
                crate::call::stage::focus_tile(app, Some(place));
            }
            Action::GoToCall
        }
        Event::ResizeDmPanel(by) => {
            let below_header = dm::below_header(app);
            let height = dm::dm_panel_height(app, below_header);
            let from = *app.call.dm_panel_drag.get_or_insert(height);
            app.layout.dm_call_height =
                Some(dm::bounded_panel_height(app, below_header, from + by));
            app.call.stage_seen.set(None);
            return Task::none();
        }
        Event::DmPanelResized | Event::ResetDmPanel => {
            app.call.dm_panel_drag = None;
            if matches!(event, Event::ResetDmPanel) {
                app.layout.dm_call_height = None;
                app.call.stage_seen.set(None);
            }
            crate::layout::store(
                app.client.root(),
                "dm_call_height",
                app.layout.dm_call_height,
            );
            return Task::none();
        }
        Event::HideHint => {
            app.layout.hide_voice_hint = true;
            crate::layout::store(app.client.root(), "hide_voice_hint", true);
            return Task::none();
        }
        Event::DetailLit(lit) => {
            app.call.detail_lit = lit;
            return Task::none();
        }
        Event::Second => {
            crate::call::details::read_link(app);
            return Task::none();
        }
        Event::Link(event) => return crate::call::details::link_event(app, event),
        Event::DismissError => Action::DismissVoiceError,
        Event::Answer(room, true) => Action::AcceptCall(room),
        Event::Answer(room, false) => Action::DeclineCall(room),
        Event::Start(video) => {
            let Some(room) = app.client.state().selected.clone() else {
                return Task::none();
            };
            if video {
                Action::StartVideoCall(room)
            } else {
                Action::RequestJoinVoice(room)
            }
        }
        Event::Switch(true) => Action::ConfirmVoiceSwitch,
        Event::Switch(false) => Action::CancelVoiceSwitch,
        Event::Grab => {
            // Its grip makes it larger or smaller; anywhere else, it moves.
            let at = app.pressed.get();
            if crate::call::corner::on_grip(app, at) {
                let width = crate::call::corner::corner_size(app).width;
                app.call.resize = Some(Resize { from: at, width });
            } else {
                app.call.grab = Some(None);
            }
            return Task::none();
        }
        Event::DragTo(at) => {
            if app.call.resize.is_some() {
                crate::call::corner::resize_to(app, at);
                return Task::none();
            }
            match app.call.grab {
                Some(None) => app.call.grab = Some(Some(at)),
                Some(Some(from)) => {
                    let by = at - from;
                    // A drag starts past 4 px, else it's a click.
                    if app.call.drag.is_some() || by.x.abs() > 4.0 || by.y.abs() > 4.0 {
                        app.call.drag = Some(by);
                    }
                }
                None => {}
            }
            return Task::none();
        }
        Event::Drop => {
            if app.call.resize.is_some() {
                crate::call::corner::let_go(app);
                return Task::none();
            }
            let dragged = app.call.drag.is_some();
            app.call.grab = None;
            if !dragged {
                return update(app, Event::OpenCall);
            }
            crate::call::corner::drop_corner(app);
            return Task::none();
        }
    };
    app.client.dispatch(action);
    app.sync()
}

/// After the core's state changed: a new stream starts large, the call
/// unmutes or deafens as it connects, as the next one should, a call
/// rings while one does, a pop-out whose tile went closes, and the frames
/// follow what shows.
pub fn call_sync(app: &mut App) -> Task<Message> {
    for (sound, share) in app.client.take_sounds() {
        play_at(app, sound, share);
    }
    let voice = &app.client.state().voice;
    let watching: Vec<String> = voice
        .watching
        .iter()
        .map(|watching| watching.user.clone())
        .collect();
    if watching != app.call.watched {
        // As Discord's client: a stream watched in place of another shows
        // large; one beside others doesn't, unless a click on its tile
        // showed it. One stopped while large leaves the grid.
        if let [only] = watching.as_slice()
            && !app.call.watched.contains(only)
        {
            app.call.focus = Some(Focus::Stream(only.clone()));
            app.call.stream_zoom = crate::media_zoom::StreamZoom::default();
        } else if matches!(&app.call.focus, Some(Focus::Stream(user)) if app.call.watched.contains(user) && !watching.contains(user))
        {
            app.call.focus = None;
            app.call.stream_zoom = crate::media_zoom::StreamZoom::default();
        }
        app.call.watched = watching;
    }
    // Yapfast joins calls muted and hearing; these preferences deafen,
    // or turn the microphone on, once connected. Deafened, the microphone
    // waits for the undeafening.
    let ready = voice_ready(voice);
    if ready && !app.call.ready {
        let unmuted = app.layout.unmute_on_join.unwrap_or(true);
        if app.layout.deafen_on_join {
            if !voice.deafened {
                app.client.dispatch(Action::DeafenOnJoin { unmuted });
            }
        } else if unmuted && voice.muted {
            app.client.dispatch(Action::UnmuteOnJoin);
        }
    }
    app.call.ready = ready;
    // The signal goes as the call stops measuring, its touch telling
    // nothing of the pointer leaving it.
    if !crate::call::details::link_measured(app.ctx()) {
        app.call.details.pointed = false;
    }
    let voice = &app.client.state().voice;
    if app.call.region_picker.is_some()
        && (!voice.active()
            || app.call.region_picker != voice.room
            || app.call.popup != Some(Popup::MoreOptions))
    {
        app.call.region_picker = None;
    }
    if app.call.popup == Some(Popup::MoreOptions) && !stage::stage_shown(app) {
        popups::close_popup(app);
    }
    let voice = &app.client.state().voice;
    if !voice.active()
        || voice.muted
        || voice.deafened
        || app.layout.voice.input_mode != crate::layout::InputMode::PushToTalk
    {
        app.call.ptt_sounded = false;
    }
    if !voice.active()
        || voice.muted
        || voice.deafened
        || app.layout.voice.input_mode != crate::layout::InputMode::VoiceActivity
    {
        app.call.mute_sounded = false;
    }
    // Change Stream and the audio switch can both mute a stream. Either
    // way, turning sound back on must keep the same application's audio.
    if voice.sharing.is_none() {
        app.call.last_stream_audio = None;
    } else if voice.stream_audio != voice::StreamAudio::Off
        && app.call.last_stream_audio.as_ref() != Some(&voice.stream_audio)
    {
        app.call.last_stream_audio = Some(voice.stream_audio.clone());
    }
    if !voice.active() {
        app.call.full = false;
        if matches!(
            app.call.popup,
            Some(
                Popup::Camera
                    | Popup::Share
                    | Popup::Soundboard
                    | Popup::SoundboardVolume
                    | Popup::MoreOptions,
            )
        ) || app.call.share_listing.is_some()
        {
            crate::call::popups::close_popup(app);
        }
    }
    crate::call::stage::keep_focus(app);
    let closed = popout::close_gone(app);
    crate::call::dock::time_call(app);
    ring(app);
    crate::call::stage::place_videos(app);
    closed
}

/// Sounds a push-to-talk or push-to-mute key going down or coming up in a
/// call: activate as the microphone starts sending and deactivate as it
/// stops. Push-to-mute sounds only in voice activity, as in Discord's client.
pub fn talk_key(app: &mut App, key: yapfast_core::push_to_talk::Key) {
    use crate::layout::InputMode;
    use yapfast_core::push_to_talk::Key;
    let voice = &app.client.state().voice;
    let talking = voice.active() && !voice.muted && !voice.deafened;
    let mode = app.layout.voice.input_mode;
    let held = match key {
        Key::Talk(held) => held,
        Key::Mute(held) => {
            if held {
                if talking && mode == InputMode::VoiceActivity && !app.call.mute_sounded {
                    app.call.mute_sounded = true;
                    play(app, Sound::PttDeactivate);
                }
            } else if std::mem::take(&mut app.call.mute_sounded) && voice.active() {
                play(app, Sound::PttActivate);
            }
            return;
        }
    };
    let active = talking && mode == InputMode::PushToTalk && !yapfast_core::push_to_talk::muting();
    if held {
        if active && !app.call.ptt_sounded {
            app.call.ptt_sounded = true;
            play(app, Sound::PttActivate);
        }
    } else if std::mem::take(&mut app.call.ptt_sounded) && voice.active() {
        play(app, Sound::PttDeactivate);
    }
}

/// One of Yapfast's sounds, as loud as Voice's settings say, unless a
/// call is deafened.
pub(crate) fn play(app: &App, sound: Sound) {
    play_at(app, sound, 1.0);
}

/// [`play`] at `share` of its loudness, as a plugin gating a notification
/// may ask (`notification_pre_show` `volume`).
pub(crate) fn play_at(app: &App, sound: Sound, share: f32) {
    let voice = &app.client.state().voice;
    // Leaving a call sounds however it was left.
    let always = matches!(sound, Sound::Deafen | Sound::Undeafen | Sound::Disconnect);
    if voice.active() && voice.deafened && !always {
        return;
    }
    // Streamer mode's Disable Sounds, as Discord's: none of Yapfast's cues.
    if crate::privacy::sounds_silenced(app) {
        return;
    }
    // A plugin with `sounds.replace` plays its own for the events it names,
    // or another of Yapfast's, as loud and on the speakers Yapfast's own
    // would be, at the share of that its replacement asks; else the sound
    // plays as Settings → Sounds has it ([`heard`]).
    #[cfg(feature = "plugins")]
    {
        let replaced = app.client.state().plugins.as_ref().and_then(|plugins| {
            let replaced = |sound| plugins.sound_for(yapfast_core::sounds::event_name(sound));
            replaced(sound).or_else(|| replaced(sound.follows()?))
        });
        let gain = app.layout.voice.sound_gain(sound)
            * share.clamp(0.0, 1.0)
            * replaced.as_ref().map_or(1.0, |replaced| {
                yapfast_core::sounds::gain(replaced.volume.unwrap_or(100))
            });
        let speaker = voice.speaker.as_deref();
        match heard(&app.layout.voice, replaced.as_ref(), sound) {
            Heard::PluginFile(file) => {
                yapfast_core::sounds::play_replaced(file.to_vec(), gain, speaker);
            }
            Heard::OwnFile(file) => yapfast_core::sounds::play_file(file, gain, speaker),
            Heard::Set(sound) => {
                yapfast_core::sounds::play(app.layout.voice.sound_set, sound, gain, speaker);
            }
        }
    }
    #[cfg(not(feature = "plugins"))]
    app.layout
        .voice
        .play_sound_at(sound, voice.speaker.as_deref(), share);
}

/// What plays for one of Yapfast's sounds. A plugin's replacement
/// (`sounds.replace`, its manifest's `sounds`) comes before the person's
/// Custom sound set (Settings → Sounds): its file plays even where the
/// person chose a file of their own for that sound. A replacement that names
/// another of Yapfast's sounds plays that sound as the person set it, their
/// own file for it included. With no plugin's, the person's own file plays
/// while the Custom set has it, else the theme's or the sound set's.
#[cfg(feature = "plugins")]
#[derive(Debug, PartialEq)]
pub(crate) enum Heard {
    /// The plugin's sound file: its own, its manifest's, or one the person
    /// picked for it on the plugin's page.
    PluginFile(Arc<[u8]>),
    /// The file the Custom set has for the sound: the person's own, or
    /// Discord's.
    OwnFile(std::path::PathBuf),
    /// The sound as the theme or the sound set plays it.
    Set(Sound),
}

#[cfg(feature = "plugins")]
pub(crate) fn heard(
    voice: &crate::layout::Voice,
    replaced: Option<&yapfast_core::plugins::bridge::supervisor_account::ReplacedSound>,
    sound: Sound,
) -> Heard {
    use yapfast_core::plugins::bridge::supervisor_account::Replacement;
    let sound = match replaced.map(|replaced| &replaced.with) {
        Some(Replacement::File(file)) => return Heard::PluginFile(file.clone()),
        Some(Replacement::Builtin(name)) => Sound::ALL
            .into_iter()
            .find(|other| yapfast_core::sounds::event_name(*other) == *name)
            .unwrap_or(sound),
        None => sound,
    };
    match voice.custom_file(sound) {
        Some(file) => Heard::OwnFile(file),
        None => Heard::Set(sound),
    }
}

/// Out of a call, the account's toggles mute or deafen the next one, or
/// stop doing so, with the sound each makes in a call. Unmuting
/// undeafens, as in a call.
pub fn toggle_on_join(app: &mut App, deafen: bool) {
    let layout = &mut app.layout;
    let sound = if deafen {
        layout.deafen_on_join = !layout.deafen_on_join;
        if layout.deafen_on_join {
            Sound::Deafen
        } else {
            Sound::Undeafen
        }
    } else if layout.deafen_on_join {
        (layout.deafen_on_join, layout.unmute_on_join) = (false, Some(true));
        Sound::Undeafen
    } else {
        let unmute = !layout.unmute_on_join.unwrap_or(true);
        layout.unmute_on_join = Some(unmute);
        if unmute { Sound::Unmute } else { Sound::Mute }
    };
    let root = app.client.root();
    crate::layout::store(root, "deafen_on_join", app.layout.deafen_on_join);
    crate::layout::store(root, "unmute_on_join", app.layout.unmute_on_join);
    let chosen = yapfast_core::voice_settings::Change {
        mute_next: Some(!app.layout.unmute_on_join.unwrap_or(true)),
        deafen_next: Some(app.layout.deafen_on_join),
        ..Default::default()
    };
    app.client.dispatch(Action::VoiceChosen(Box::new(chosen)));
    play(app, sound);
}

/// The large tile full screen takes the whole screen: the window goes
/// full screen as it shows and back as it goes, by whichever path (the
/// button, a double click, Escape, the tile or the call gone). A window
/// the desktop made full screen before stays so. Run after every update;
/// it asks nothing while neither changed.
pub fn fit_screen(app: &mut App) -> Task<Message> {
    use iced::window;
    let window = app.shell.window;
    let wanted = crate::call::stage::full_shown(app)
        .then_some(window)
        .flatten();
    match (app.call.screen, wanted) {
        (Some((made, _)), Some(id)) if made == id => Task::none(),
        (None, None) => Task::none(),
        (_, Some(id)) => {
            let already = app.shell.full_screen;
            app.call.screen = Some((id, already));
            if already {
                Task::none()
            } else {
                window::set_mode(id, window::Mode::Fullscreen)
            }
        }
        (Some((made, already)), None) => {
            app.call.screen = None;
            if already || window != Some(made) {
                Task::none()
            } else {
                window::set_mode(made, window::Mode::Windowed)
            }
        }
    }
}

/// Noise suppression off, or back on to the kind last used before Off
/// (DeepFilterNet unless another was), saved, as the dock's toggle.
fn toggle_noise(app: &mut App) {
    use yapfast_core::noise::Suppressor;
    let voice = &app.layout.voice;
    let next = if voice.noise_suppression == Suppressor::Off {
        app.call.noise_last
    } else {
        Suppressor::Off
    };
    let chosen = noise_chosen(next);
    app.client.dispatch(Action::VoiceChosen(Box::new(chosen)));
    choose_suppressor(app, next);
}

/// The person chose noise suppression `suppressor`, for the core to know.
pub(crate) fn noise_chosen(
    suppressor: yapfast_core::noise::Suppressor,
) -> yapfast_core::voice_settings::Change {
    yapfast_core::voice_settings::Change {
        suppressor: Some(suppressor),
        suppress_noise: Some(suppressor != yapfast_core::noise::Suppressor::Off),
        ..Default::default()
    }
}

pub(crate) fn choose_suppressor(app: &mut App, suppressor: yapfast_core::noise::Suppressor) {
    if suppressor != yapfast_core::noise::Suppressor::Off {
        app.call.noise_last = suppressor;
    }
    app.layout.voice.noise_suppression = suppressor;
    yapfast_core::noise::set(suppressor);
    crate::layout::store(app.client.root(), "noise_suppression", suppressor);
}

pub(crate) fn choose_input_mode(app: &mut App, mode: crate::layout::InputMode) {
    use crate::layout::InputMode;
    app.layout.voice.input_mode = mode;
    yapfast_core::push_to_talk::set_on(mode == InputMode::PushToTalk);
    crate::layout::store(app.client.root(), "input_mode", mode);
    app.requests
        .push(crate::ctx::Request::Changed(crate::ctx::Pref::Keybinds));
}

/// Takes voice settings changed from outside the window, by a plugin or an
/// app over Discord's RPC, as the window's own controls do.
pub(crate) fn change_settings(app: &mut App, change: yapfast_core::voice_settings::Change) {
    use crate::ctx::{Pref, Request};
    use crate::layout::{InputMode, store};
    use yapfast_core::noise::Suppressor;
    let root = app.client.root().to_owned();
    let voice = &mut app.layout.voice;
    let most = yapfast_core::volume::MAX_PERCENT;
    if let Some(volume) = change.microphone_volume {
        voice.microphone_volume = Some(volume.min(most));
        store(&root, "microphone_volume", volume.min(most));
    }
    if let Some(volume) = change.speaker_volume {
        voice.speaker_volume = Some(volume.min(most));
        store(&root, "speaker_volume", volume.min(most));
    }
    voice.play_volumes();
    if let Some(on) = change.gain_control {
        voice.gain_control = Some(on);
        yapfast_core::leveling::set_gain_control(on);
        store(&root, "gain_control", on);
    }
    if let Some(on) = change.priority {
        voice.discord_voice_qos = on;
        yapfast_core::discord_network::set_voice_priority(on);
        store(&root, "discord_voice_qos", on);
    }
    if let Some(decibels) = change.sensitivity {
        let decibels = decibels.clamp(-80, 0);
        voice.input_sensitivity = Some(decibels);
        yapfast_core::noise::set_sensitivity(decibels as f32);
        store(&root, "input_sensitivity", decibels);
    }
    if let Some(delay) = change.release_delay {
        let delay = delay.min(yapfast_core::push_to_talk::MOST_RELEASE_DELAY);
        voice.push_to_talk_release_delay = Some(delay);
        yapfast_core::push_to_talk::set_release_delay(delay);
        store(&root, "push_to_talk_release_delay", delay);
    }
    let noise = change.suppressor.or(match change.suppress_noise {
        Some(true) if voice.noise_suppression == Suppressor::Off => Some(app.call.noise_last),
        Some(false) => Some(Suppressor::Off),
        _ => None,
    });
    if let Some(suppressor) = noise {
        choose_suppressor(app, suppressor);
        app.requests.push(Request::Changed(Pref::Noise));
    }
    if let Some(push) = change.push_to_talk {
        let mode = if push {
            InputMode::PushToTalk
        } else {
            InputMode::VoiceActivity
        };
        choose_input_mode(app, mode);
    }
    if let Some(muted) = change.mute_next {
        app.layout.unmute_on_join = Some(!muted);
        store(&root, "unmute_on_join", !muted);
    }
    let undeafens = (change.mute_next == Some(false)).then_some(false);
    if let Some(deafened) = change.deafen_next.or(undeafens) {
        app.layout.deafen_on_join = deafened;
        store(&root, "deafen_on_join", deafened);
    }
    if let Some(change) = change.person {
        popups::person::change(app, change);
    }
    app.dirty = true;
}

/// Tells the core what it keeps of the voice settings only for those outside
/// the window to read.
pub(crate) fn tell_settings(layout: &crate::layout::Layout) {
    use yapfast_core::voice_settings::{NextCall, set_next_call, set_talk_keys};
    // The tests' many windows tell theirs too: one checking them holds them
    // meanwhile, as the volumes.
    #[cfg(test)]
    let _held = (!crate::layout::tests::HOLDING.get()).then(crate::layout::tests::lock);
    set_next_call(NextCall {
        muted: !layout.unmute_on_join.unwrap_or(true),
        deafened: layout.deafen_on_join,
    });
    set_talk_keys(layout.voice.push_to_talk_key.as_ref());
}

/// A call ringing this account rings until it's answered or stops.
fn ring(app: &mut App) {
    let state = app.client.state();
    // A room whose calls a plugin keeps quiet (`voice.ignore_call`) rings
    // nothing; the call still shows.
    #[cfg(feature = "plugins")]
    let rings = ringing(state).any(|room| !state.plugin_quiet_calls.contains(&room.id));
    #[cfg(not(feature = "plugins"))]
    let rings = ringing(state).next().is_some();
    if !rings || state.do_not_disturb() {
        app.call.ringer = None;
    } else if app.call.ringer.is_none() {
        app.call.ringer = yapfast_core::ring::Ringer::start(
            yapfast_core::ring::Tone::Incoming,
            state.voice.speaker.as_deref(),
        )
        .inspect_err(|error| tracing::warn!(%error, "could not ring"))
        .ok();
    }
}

/// The microphone's level is being read.
#[cfg(test)]
pub fn metering(app: &App) -> bool {
    app.call.meter.is_some()
}

/// The call can be spoken in: connected, or getting back to it.
pub fn voice_ready(voice: &voice::State) -> bool {
    matches!(voice.phase, Phase::Connected | Phase::Reconnecting)
}

/// The DMs whose calls ring this account, outside the call it's in.
pub fn ringing(
    state: &yapfast_core::application::AppState,
) -> impl Iterator<Item = &yapfast_core::chat::ChatRoom> {
    let voice = &state.voice;
    state
        .rooms
        .iter()
        .map(Arc::as_ref)
        .filter(|room| room.incoming && !(voice.active() && voice.room.as_ref() == Some(&room.id)))
}

/// Keep the verb in the translated sentence, where it can agree with the names.
fn call_summary(people: &[VoicePerson], one: &str, many: &str) -> String {
    let names = match people {
        [] => return String::new(),
        [person] => return i18n::fill(one, &[&person.name]),
        [a, b] => i18n::fill(tr("{0} and {1}"), &[&a.name, &b.name]),
        [a, b, c] => i18n::fill(tr("{0}, {1}, and {2}"), &[&a.name, &b.name, &c.name]),
        [a, b, rest @ ..] => {
            let others = i18n::trn("{n} other", "{n} others", rest.len());
            i18n::fill(tr("{0}, {1}, and {2}"), &[&a.name, &b.name, &others])
        }
    };
    i18n::fill(many, &[&names])
}

/// The signal's bars by how good the connection is, as Discord grades it.
pub fn signal_icon(quality: voice::Quality) -> crate::pictures::Icon {
    use crate::pictures::Icon;
    match quality {
        voice::Quality::Bad => Icon::SignalLow,
        voice::Quality::Average => Icon::SignalMedium,
        voice::Quality::Fine | voice::Quality::Unknown => Icon::SignalHigh,
    }
}

/// The signal's colour: grey while unknown.
pub fn signal_ink(theme: &crate::theme::Theme, quality: voice::Quality) -> iced::Color {
    match quality {
        voice::Quality::Bad => theme.danger,
        voice::Quality::Average => theme.accent,
        voice::Quality::Fine => theme.live,
        voice::Quality::Unknown => theme.muted,
    }
}

/// The person's Custom sounds (Settings → Sounds) and a plugin's
/// `sounds.replace` for the same sound: the plugin's file plays over the
/// person's; a plugin naming another of Yapfast's sounds plays that one as
/// the person set it; with no plugin's, the person's file plays.
#[cfg(all(test, feature = "plugins"))]
mod custom_and_plugin_sounds {
    use std::{path::PathBuf, sync::Arc};

    use yapfast_core::{
        plugins::bridge::supervisor_account::{ReplacedSound, Replacement},
        sounds::Sound,
        themes::media::SoundSlot,
    };

    use super::{Heard, heard};
    use crate::custom_sounds::{Choice, CustomSounds};

    /// Voice's settings with the Custom set on and the person's own file
    /// for `sound`.
    fn own_file_for(sound: Sound) -> (crate::layout::Voice, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let slot = SoundSlot::of_sound(sound);
        let mut voice = crate::layout::Voice {
            custom_sound_set: Some(true),
            custom_sounds: CustomSounds::open(folder.path()),
            ..Default::default()
        };
        voice.custom_sounds.upload(slot, &[7, -7]).unwrap();
        let own = voice.custom_sounds.own(slot).unwrap();
        (voice, own)
    }

    /// A file for leaving plays for this account's own leaving too, until
    /// that has a choice of its own, as each one's volume does.
    #[test]
    fn a_sound_split_from_another_follows_it() {
        let (mut voice, own) = own_file_for(Sound::Leave);
        assert_eq!(heard(&voice, None, Sound::Disconnect), Heard::OwnFile(own),);
        let slot = SoundSlot::of_sound(Sound::Disconnect);
        voice.custom_sound_choices.insert(slot, Choice::Default);
        assert_eq!(
            heard(&voice, None, Sound::Disconnect),
            Heard::Set(Sound::Disconnect)
        );
        voice.each_sound.insert(Sound::Leave, 40);
        assert_eq!(voice.each_volume(Sound::Disconnect), 40);
        voice.each_sound.insert(Sound::Disconnect, 100);
        assert_eq!(voice.each_volume(Sound::Disconnect), 100);
    }

    fn replaced(with: Replacement) -> ReplacedSound {
        ReplacedSound {
            plugin: yapfast_plugin_api::PluginId::parse("org.example.sounds").expect("an id"),
            with,
            volume: None,
        }
    }

    #[test]
    fn a_plugin_s_file_plays_over_the_person_s_own() {
        let (voice, own) = own_file_for(Sound::Message);
        assert_eq!(
            heard(&voice, None, Sound::Message),
            Heard::OwnFile(own),
            "no plugin: the person's file"
        );
        let file: Arc<[u8]> = b"RIFF plugin".to_vec().into();
        assert_eq!(
            heard(
                &voice,
                Some(&replaced(Replacement::File(file.clone()))),
                Sound::Message
            ),
            Heard::PluginFile(file),
            "the plugin's file, though the person chose one of their own"
        );
    }

    #[test]
    fn a_plugin_naming_another_sound_plays_it_as_the_person_set_it() {
        let (mut voice, own) = own_file_for(Sound::Mention);
        // Message, replaced by Mention, plays the person's file for Mention.
        assert_eq!(
            heard(
                &voice,
                Some(&replaced(Replacement::Builtin("mention"))),
                Sound::Message
            ),
            Heard::OwnFile(own)
        );
        // Mention set back to its default plays the set's Mention.
        voice
            .custom_sound_choices
            .insert(SoundSlot::of_sound(Sound::Mention), Choice::Default);
        assert_eq!(
            heard(
                &voice,
                Some(&replaced(Replacement::Builtin("mention"))),
                Sound::Message
            ),
            Heard::Set(Sound::Mention)
        );
    }

    #[test]
    fn with_the_custom_set_off_the_person_s_file_rests() {
        let (mut voice, _) = own_file_for(Sound::Message);
        voice.custom_sound_set = Some(false);
        assert_eq!(
            heard(&voice, None, Sound::Message),
            Heard::Set(Sound::Message)
        );
        let file: Arc<[u8]> = b"RIFF plugin".to_vec().into();
        assert_eq!(
            heard(
                &voice,
                Some(&replaced(Replacement::File(file.clone()))),
                Sound::Message
            ),
            Heard::PluginFile(file)
        );
    }
}
