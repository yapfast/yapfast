//! Go Live's menu: the screens, windows and cameras to share, then a row
//! for each of the stream's settings (its audio, resolution and frame rate)
//! that names what's chosen and opens its choices beside it, as a context
//! menu's submenu, so the menu keeps its size and place.

use crate::widgets::scroll_view;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use iced::{
    Alignment, Border, Element, Length, Padding, Task,
    advanced::image::Handle,
    widget::{button, column, container, mouse_area, operation, row, text},
};
use yapfast_core::{
    application::Action,
    stream_worker::Source,
    voice::{Command, Resolution, StreamAudio, StreamQuality},
};

use crate::call::{Event, Popup};
use crate::{
    app::{App, Message, NOBODY},
    controls::{self, Check, Item, Light, heading},
    fonts::BOLD,
    menus::{PAD, SUB_WIDTH},
    pictures::Icon,
};
use yapfast_core::i18n::{self, tr};

pub(super) const SHARE_WIDE: f32 = 496.0;

pub(super) const SHARE_NARROW: f32 = 240.0;

/// A preview in the share menu, in pixels.
const GLANCE: (u32, u32) = (240, 135);

/// The tallest the sources get before they scroll: two rows of screens
/// or windows and the top of a third.
const SOURCES_TALLEST: f32 = 400.0;
/// The tallest a setting's choices get before they scroll, as with many
/// windows to take the audio from.
const SIDE_TALLEST: f32 = 400.0;
/// The line between the sources and the settings, as a menu's separator.
const SEPARATOR: f32 = 17.0;
/// Between two of the settings' rows.
const ROW_GAP: f32 = 2.0;
/// Higher quality's row, with its second line.
const TOGGLE: f32 = 44.0;
/// The settings' rows among the menu's parts: the sources, the line, the
/// rows, the button.
const SETTINGS: usize = 2;

/// A setting of the stream whose row opens its choices beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Audio,
    Resolution,
    FrameRate,
}

const RESOLUTIONS: [(Resolution, &str); 5] = [
    (Resolution::P480, "480p"),
    (Resolution::P720, "720p"),
    (Resolution::P1080, "1080p"),
    (Resolution::P1440, "1440p"),
    (Resolution::Source, i18n::later("Source")),
];

/// Used by the share control and the local stream tile.
pub(super) fn live_quality_rows(voice: &yapfast_core::voice::State) -> Vec<crate::menus::MenuRow> {
    use crate::menus::{MenuAct, MenuRow};
    use yapfast_core::voice::SharePhase;

    let Some(sharing) = voice
        .sharing
        .as_ref()
        .filter(|share| share.phase == SharePhase::Live)
    else {
        return Vec::new();
    };
    let heading = |label, separated| MenuRow {
        disabled: true,
        separated,
        ..MenuRow::plain(MenuAct::Event, label)
    };
    let choice = |act, label: std::borrow::Cow<'static, str>, selected| MenuRow {
        check: Check::Radio(selected),
        ..MenuRow::plain(act, label)
    };
    let mut rows = vec![heading("Frame rate", false)];
    let current = voice.quality.fps;
    rows.extend(StreamQuality::FRAME_RATES.map(|fps| {
        choice(
            MenuAct::StreamFps(fps),
            format!("{fps} FPS").into(),
            fps == current,
        )
    }));
    // A plugin can start a stream at a rate outside the menu's presets.
    if !StreamQuality::FRAME_RATES.contains(&current) {
        rows.push(MenuRow {
            disabled: true,
            ..choice(MenuAct::Event, format!("{current} FPS").into(), true)
        });
    }
    rows.push(heading("Resolution", true));
    for (resolution, label) in RESOLUTIONS {
        let supported = resolution == Resolution::Source
            || sharing
                .source_size
                .is_none_or(|(_, height)| resolution.bounds().1 <= height);
        let selected = resolution == sharing.resolution;
        // A window can shrink below the selected limit and grow back.
        if supported || selected {
            rows.push(MenuRow {
                disabled: !supported,
                ..choice(
                    MenuAct::StreamResolution(resolution),
                    label.into(),
                    selected,
                )
            });
        }
    }
    rows
}

pub(in crate::call) fn open_quality(app: &mut App) -> Task<Message> {
    if app.client.state().voice.sharing.is_none() {
        return super::open_popup(app, Popup::Share);
    }
    let rows = live_quality_rows(&app.client.state().voice);
    if rows.is_empty() {
        return Task::none();
    }
    let spot = app.call.spot.get();
    super::close_popup(app);
    app.win.menu = Some(
        crate::menus::Menu::new(spot.position(), rows)
            .width(crate::menus::MENU_NARROWEST)
            .anchor(crate::widgets::Anchor::Bottom),
    );
    operation::focus(NOBODY)
}

pub(in crate::call) fn open_stream_settings(app: &mut App) -> Task<Message> {
    use crate::menus::{MenuAct, MenuRow};
    let voice = &app.client.state().voice;
    if voice.sharing.is_none() {
        return super::open_popup(app, Popup::Share);
    }
    let quality = live_quality_rows(voice);
    let mut stop = MenuRow::new(MenuAct::StopSharing, "Stop Streaming", Icon::ScreenShareOff);
    stop.danger = true;
    let rows = vec![
        stop,
        MenuRow {
            disabled: quality.is_empty(),
            ..MenuRow::new(MenuAct::ChangeStream, "Change Stream", Icon::ScreenShare)
        },
        MenuRow {
            disabled: quality.is_empty(),
            submenu: quality,
            ..MenuRow::plain(MenuAct::Event, "Stream Quality")
        },
        MenuRow {
            check: Check::Box(voice.stream_audio != StreamAudio::Off),
            ..MenuRow::plain(MenuAct::StreamAudio, "Share Stream Audio")
        },
    ];
    let spot = app.call.spot.get();
    super::close_popup(app);
    app.win.menu =
        Some(crate::menus::Menu::new(spot.position(), rows).anchor(crate::widgets::Anchor::Bottom));
    operation::focus(NOBODY)
}

pub(crate) fn toggle_audio(app: &mut App, enabled: bool) -> Task<Message> {
    let voice = &app.client.state().voice;
    if voice.sharing.is_none() {
        return Task::none();
    }
    let audio = if enabled {
        app.call
            .last_stream_audio
            .clone()
            .unwrap_or(StreamAudio::All)
    } else {
        StreamAudio::Off
    };
    app.client
        .dispatch(Action::Voice(Command::StreamAudio(audio)));
    app.sync()
}

pub(crate) fn change_quality(app: &mut App, command: Command) -> Task<Message> {
    app.client.dispatch(Action::Voice(command));
    app.sync()
}

/// The share menu's sources and choices.
pub struct Share {
    /// The screens with their pictures once taken, the windows, the
    /// cameras; then every source in the menu's order (screens, windows,
    /// the entire screen and the system's dialog, cameras).
    pub screens: Vec<(String, Option<SourcePreview>)>,
    pub windows: Vec<(String, Option<SourcePreview>)>,
    pub cameras: Vec<String>,
    pub sources: Vec<yapfast_core::stream_worker::Source>,
    /// The system's dialog picks a screen or window.
    pub dialog: bool,
    pub pick: Option<usize>,
    pub quality: StreamQuality,
    /// It switches what's shared, at the stream's quality.
    pub switching: bool,
    count: u64,
    preview_stop: Arc<AtomicBool>,
    audio: StreamAudio,
    audio_options: Vec<(StreamAudio, String)>,
    /// The setting whose choices show beside its row.
    pub side: Option<Setting>,
}

#[derive(Clone, Debug)]
pub struct SourcePreview {
    pub handle: Handle,
    pub width: u32,
    pub height: u32,
}

impl Share {
    fn dimensions(&self) -> Option<(u32, u32)> {
        let preview = self.screens.get(self.pick?)?.1.as_ref()?;
        Some((preview.width, preview.height))
    }

    fn supports(&self, resolution: Resolution) -> bool {
        resolution == Resolution::Source
            || self
                .dimensions()
                .is_none_or(|(_, native)| resolution.bounds().1 <= native)
    }

    fn resolution(&self) -> Resolution {
        if self.supports(self.quality.resolution) {
            self.quality.resolution
        } else {
            Resolution::Source
        }
    }

    fn resolution_label(&self, resolution: Resolution) -> std::borrow::Cow<'static, str> {
        if resolution == Resolution::Source
            && let Some((width, height)) = self.dimensions()
        {
            let (max_width, max_height) = resolution.bounds();
            let cap = if width > max_width || height > max_height {
                tr(" (up to 4K)")
            } else {
                ""
            };
            return format!("{} · {width} × {height}{cap}", tr("Source")).into();
        }
        RESOLUTIONS
            .iter()
            .find(|(preset, _)| *preset == resolution)
            .map_or("", |(_, label)| tr(label))
            .into()
    }

    fn go_live(&self) -> Command {
        Command::GoLive {
            quality: self.quality,
            effective_resolution: self.resolution(),
        }
    }

    /// The settings with a row, in the rows' order: a stream that's live
    /// keeps its quality, so only its audio changes.
    fn settings(&self) -> &'static [Setting] {
        if self.switching {
            &[Setting::Audio]
        } else {
            &[Setting::Audio, Setting::Resolution, Setting::FrameRate]
        }
    }

    /// How tall the settings' rows are together, the line over them too.
    fn settings_height(&self) -> f32 {
        let rows = self.settings().len() as f32;
        let toggle = if self.switching {
            0.0
        } else {
            ROW_GAP + TOGGLE
        };
        SEPARATOR + rows * controls::ITEM + (rows - 1.0) * ROW_GAP + toggle
    }

    /// What `setting` is set to, as its row names it.
    fn value(&self, setting: Setting) -> std::borrow::Cow<'_, str> {
        match setting {
            Setting::Audio => self
                .audio_options
                .iter()
                .find(|(audio, _)| *audio == self.audio)
                .map_or("", |(_, title)| title.as_str())
                .into(),
            Setting::Resolution => self.resolution_label(self.resolution()),
            Setting::FrameRate => i18n::fill(tr("{} fps"), &[&self.quality.fps]).into(),
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.preview_stop.store(true, Ordering::Relaxed);
    }
}

/// What's listed to share, as it comes from the thread that lists it.
#[derive(Default)]
pub struct Listing {
    pub sources: Vec<yapfast_core::stream_worker::Shareable>,
    pub playback: Vec<Arc<yapfast_core::voice::PlaybackApp>>,
}

impl std::fmt::Debug for Listing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} shareable", self.sources.len())
    }
}

/// What's done in the share menu.
#[derive(Clone, Debug)]
pub enum ShareEvent {
    /// The sources listed, by the listing's count.
    Listed(u64, Arc<Listing>),
    /// A picture from this listing, keyed by source kind and id.
    Picture(u64, Source, SourcePreview),
    Pick(usize),
    /// A setting's choices open beside its row, or close.
    Side(Option<Setting>),
    Audio(StreamAudio),
    Resolution(Resolution),
    Fps(u32),
    HighQuality,
    Go,
}

/// Lists what can be shared beside the window, as listing starts a
/// capturer for screens and one for windows and looks at each camera; the
/// menu opens when it's done.
pub(super) fn list_sources(count: u64) -> Task<Message> {
    Task::done(()).then(move |()| {
        let (sender, receiver) = iced::futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let sources = yapfast_core::stream_worker::shareable();
            let playback = yapfast_core::stream_audio::playback_apps()
                .into_iter()
                .map(Arc::new)
                .collect();
            sender.send(Listing { sources, playback }).ok();
        });
        Task::perform(receiver, move |listed| {
            Message::Call(Event::Share(ShareEvent::Listed(
                count,
                Arc::new(listed.unwrap_or_default()),
            )))
        })
    })
}

/// Pictures of the screens and windows to share, from a worker, so capturing them
/// takes memory only until they're in.
fn glance(
    count: u64,
    screens: Vec<u64>,
    windows: Vec<u64>,
    stop: Arc<AtomicBool>,
) -> Task<Message> {
    if screens.is_empty() && windows.is_empty() {
        return Task::none();
    }
    // The worker starts as the task runs, not as it's made.
    Task::done((screens, windows, stop)).then(move |(screens, windows, stop)| {
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            use yapfast_core::stream_worker::{Report, Worker};
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let (_worker, mut reports) = match Worker::glance(screens, windows, GLANCE.0, GLANCE.1)
            {
                Ok(started) => started,
                Err(error) => {
                    tracing::warn!("no pictures of the sources to share: {error:#}");
                    return;
                }
            };
            while !stop.load(Ordering::Relaxed) {
                let report = match reports.try_recv() {
                    Ok(report) => report,
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                        std::thread::sleep(Duration::from_millis(25));
                        continue;
                    }
                };
                match report {
                    Report::Screen {
                        id,
                        window,
                        source_width,
                        source_height,
                        width,
                        height,
                        rgba,
                    } => {
                        let preview = SourcePreview {
                            handle: Handle::from_rgba(width, height, rgba),
                            width: source_width,
                            height: source_height,
                        };
                        let source = if window {
                            Source::Window(id)
                        } else {
                            Source::Display(id)
                        };
                        if sender.unbounded_send((source, preview)).is_err() {
                            break;
                        }
                    }
                    Report::Ended { error } => {
                        if let Some(error) = error {
                            tracing::warn!("no pictures of the sources to share: {error}");
                        }
                        break;
                    }
                    _ => {}
                }
            }
        });
        Task::run(receiver, move |(source, preview)| {
            Message::Call(Event::Share(ShareEvent::Picture(count, source, preview)))
        })
    })
}

/// Opens the menu with what was listed. `applications` is whether the
/// stream's audio can be one application's, picked by its window: on
/// Windows.
pub(crate) fn list(
    app: &mut App,
    count: u64,
    listing: &Listing,
    applications: bool,
) -> Task<Message> {
    // Only the listing the menu waits for, in a call.
    if app.call.share_listing != Some(count) || !app.client.state().voice.active() {
        return Task::none();
    }
    app.call.share_listing = None;
    let (mut screens, mut windows, mut cameras) = (vec![], vec![], vec![]);
    for listed in &listing.sources {
        match listed.source {
            Source::Display(_) => screens.push(listed),
            Source::Camera(_) => cameras.push(listed),
            Source::Window(_) => windows.push(listed),
            _ => {}
        }
    }
    let screen_ids = screens
        .iter()
        .filter_map(|listed| match listed.source {
            Source::Display(id) => Some(id),
            _ => None,
        })
        .collect();
    let window_ids = windows
        .iter()
        .filter_map(|listed| match listed.source {
            Source::Window(id) => Some(id),
            _ => None,
        })
        .collect();
    // Where the system's dialog picks a screen or window, the menu's first
    // choice is the entire screen, which it asks about once, and the next
    // asks it, before the cameras.
    let dialog = yapfast_core::stream_worker::portal_picks();
    let sources = screens
        .iter()
        .chain(&windows)
        .map(|listed| listed.source.clone())
        .chain(dialog.then_some(Source::EntireScreen(None)))
        .chain(dialog.then_some(Source::Screen))
        .chain(cameras.iter().map(|listed| listed.source.clone()))
        .collect();
    let voice = &app.client.state().voice;
    let switching = voice.sharing.is_some();
    // Keep audio choices reachable when the portal is the only video source.
    let dialog_alone = switching
        && dialog
        && screens.is_empty()
        && windows.is_empty()
        && cameras.is_empty()
        && listing.playback.is_empty()
        && !matches!(voice.stream_audio, StreamAudio::Playback(_));
    let mut audio = voice.stream_audio.clone();
    let mut audio_options = vec![
        (StreamAudio::Off, "No audio".into()),
        (StreamAudio::All, "All applications".into()),
    ];
    for (index, app) in listing.playback.iter().enumerate() {
        // The sound server can give two different programs the same name.
        let same = |other: &Arc<yapfast_core::voice::PlaybackApp>| other.name == app.name;
        let duplicate = index > 0 && same(&listing.playback[index - 1])
            || listing.playback.get(index + 1).is_some_and(same);
        let title = match &app.program {
            Some(program) if duplicate => format!("{} ({program})", app.name),
            _ => app.name.clone(),
        };
        audio_options.push((StreamAudio::Playback(app.clone()), title));
    }
    if applications {
        audio_options.extend(windows.iter().filter_map(|listed| match listed.source {
            Source::Window(id) => Some((StreamAudio::Window(id), listed.title.clone())),
            _ => None,
        }));
    }
    // The application chosen earlier, in this run or one before, is
    // found again by a window it has now, unless one of its windows is
    // the choice already. Not while live: a stream's audio changes only
    // when asked.
    let chosen = matches!(audio, StreamAudio::Window(_))
        && audio_options.iter().any(|(option, _)| *option == audio);
    let found = voice
        .stream_app
        .as_ref()
        .filter(|_| applications && !switching && !chosen)
        .and_then(|program| {
            windows.iter().find_map(|listed| match listed.source {
                Source::Window(id) if listed.program.as_ref() == Some(program) => {
                    Some(StreamAudio::Window(id))
                }
                _ => None,
            })
        });
    if let Some(found) = &found {
        audio = found.clone();
    }
    if !audio_options.iter().any(|(option, _)| *option == audio) {
        audio_options.push((audio.clone(), "Unavailable application".into()));
    }
    let preview_stop = Arc::new(AtomicBool::new(false));
    let share = Share {
        screens: screens
            .iter()
            .map(|listed| (listed.title.clone(), None))
            .collect(),
        windows: windows
            .iter()
            .map(|listed| (listed.title.clone(), None))
            .collect(),
        cameras: cameras.iter().map(|listed| listed.title.clone()).collect(),
        sources,
        dialog,
        // Alone, it's the dialog that switches what's shared.
        pick: (!switching || dialog_alone).then_some(usize::from(dialog_alone)),
        quality: voice.quality,
        switching,
        count,
        preview_stop: preview_stop.clone(),
        audio,
        audio_options,
        side: None,
    };
    app.call.share = Some(share);
    if dialog_alone {
        return share_event(app, ShareEvent::Go);
    }
    app.call.popup = Some(Popup::Share);
    let mut tasks = vec![
        glance(count, screen_ids, window_ids, preview_stop),
        operation::focus(NOBODY),
    ];
    if let Some(found) = found {
        app.client
            .dispatch(Action::Voice(Command::StreamAudio(found)));
        tasks.push(app.sync());
    }
    Task::batch(tasks)
}

pub(in crate::call) fn share_event(app: &mut App, event: ShareEvent) -> Task<Message> {
    match event {
        ShareEvent::Listed(count, listing) => {
            return list(
                app,
                count,
                &listing,
                cfg!(any(windows, target_os = "macos")),
            );
        }
        ShareEvent::Picture(count, source, preview) => {
            if let Some(share) = &mut app.call.share
                && share.count == count
                && let Some(at) = share.sources.iter().position(|listed| *listed == source)
            {
                let row = match source {
                    Source::Display(_) => share.screens.get_mut(at),
                    Source::Window(_) => share.windows.get_mut(at - share.screens.len()),
                    _ => None,
                };
                if let Some((_, picture)) = row {
                    *picture = Some(preview);
                }
            }
        }
        ShareEvent::Pick(pick) => {
            if let Some(share) = &mut app.call.share {
                share.pick = Some(pick);
                share.side = None;
            }
        }
        ShareEvent::Side(side) => {
            if let Some(share) = &mut app.call.share {
                share.side = side.filter(|setting| share.settings().contains(setting));
            }
        }
        // A choice made beside a row closes its list. The audio's is
        // the call's at once, live or not, and remembered.
        ShareEvent::Audio(audio) => {
            if let Some(share) = &mut app.call.share {
                share.audio.clone_from(&audio);
                share.side = None;
                app.client
                    .dispatch(Action::Voice(Command::StreamAudio(audio)));
                return app.sync();
            }
        }
        ShareEvent::Resolution(resolution) => {
            if let Some(share) = &mut app.call.share
                && share.supports(resolution)
            {
                share.quality.resolution = resolution;
                share.side = None;
            }
        }
        ShareEvent::Fps(fps) => {
            if let Some(share) = &mut app.call.share {
                share.quality.fps = fps;
                share.side = None;
            }
        }
        ShareEvent::HighQuality => {
            let gpu = app.layout.voice.gpu_encoding.unwrap_or(true);
            if let Some(share) = &mut app.call.share {
                let quality = if gpu {
                    &mut share.quality.gpu_high_quality
                } else {
                    &mut share.quality.high_quality
                };
                *quality = !*quality;
                share.side = None;
            }
        }
        ShareEvent::Go => {
            let Some(share) = app.call.share.take() else {
                return Task::none();
            };
            let picked = share.pick.and_then(|at| share.sources.get(at)).cloned();
            let picked = picked.map(|source| match source {
                Source::EntireScreen(_) => entire_screen(app),
                source => source,
            });
            let command = if share.switching {
                picked.map(|source| {
                    yapfast_core::stream_worker::pick(source);
                    Command::SwitchLive
                })
            } else {
                yapfast_core::stream_worker::pick(
                    picked.unwrap_or(yapfast_core::stream_worker::Source::Screen),
                );
                Some(share.go_live())
            };
            crate::call::popups::close_popup(app);
            if let Some(command) = command {
                app.client.dispatch(Action::Voice(command));
            }
            let gone = if share.switching {
                crate::overlay::give_way(app)
            } else {
                Task::none()
            };
            return Task::batch([app.sync(), gone, crate::composer::refocus(app)]);
        }
    }
    Task::none()
}

/// The entire screen, the one shared before where the desktop remembers it.
fn entire_screen(app: &App) -> Source {
    Source::EntireScreen(app.client.state().voice.screen.clone())
}

/// Goes live with the entire screen at the quality chosen last, without the
/// menu, as the Game Overlay's button does.
pub(crate) fn go_live(app: &mut App) -> Task<Message> {
    super::close_popup(app);
    yapfast_core::stream_worker::pick(entire_screen(app));
    let quality = app.client.state().voice.quality;
    app.client.dispatch(Action::Voice(Command::GoLive {
        quality,
        effective_resolution: quality.resolution,
    }));
    app.sync()
}

/// The share menu: the sources, which scroll, over the settings' rows and
/// the Go Live or Switch button, which stay in view.
pub(super) fn share_menu<'a>(
    ctx: crate::ctx::Ctx<'a>,
    share: &'a Share,
    width: f32,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let pick = |index: usize| Message::Call(Event::Share(ShareEvent::Pick(index)));
    let checked = |index: usize| {
        if share.pick == Some(index) {
            Check::Current
        } else {
            Check::None
        }
    };
    let mut choices = column![].spacing(2);
    let card_width = (width - 16.0) / 2.0;
    for (label, sources, first) in [
        (tr("SCREENS"), &share.screens, 0),
        (tr("WINDOWS"), &share.windows, share.screens.len()),
    ] {
        if sources.is_empty() {
            continue;
        }
        choices = choices.push(heading(theme, label, if first == 0 { 4.0 } else { 8.0 }));
        let mut rows = column![].spacing(4);
        for (row_index, pair) in sources.chunks(2).enumerate() {
            let mut cards = row![].spacing(4);
            for (index, (title, picture)) in pair.iter().enumerate() {
                let at = first + row_index * 2 + index;
                cards = cards.push(screen_card(
                    ctx,
                    title,
                    picture.as_ref().map(|preview| &preview.handle),
                    card_width,
                    share.pick == Some(at),
                    pick(at),
                ));
            }
            rows = rows.push(container(cards).center_x(Length::Fill));
        }
        choices = choices.push(rows);
    }
    let dialog_index = share.screens.len() + share.windows.len();
    if share.dialog {
        let known = ctx.state.voice.screen.is_some();
        choices = choices.push(heading(theme, tr("SCREEN"), 4.0));
        for (at, label, hint) in [
            (
                dialog_index,
                tr("Entire screen"),
                if known {
                    tr("The one shared before")
                } else {
                    tr("Picked in the system's dialog once")
                },
            ),
            (
                dialog_index + 1,
                tr("Screen or window"),
                tr("Picked in the system's dialog"),
            ),
        ] {
            choices = choices.push(crate::call::popups::popup_row(
                ctx,
                label,
                Some(hint.into()),
                None,
                checked(at),
                Some(pick(at)),
            ));
        }
    }
    if !share.cameras.is_empty() {
        let top = if dialog_index > 0 || share.dialog {
            8.0
        } else {
            4.0
        };
        choices = choices.push(heading(theme, tr("CAMERAS"), top));
        let first = dialog_index + 2 * usize::from(share.dialog);
        for (index, title) in share.cameras.iter().enumerate() {
            let at = first + index;
            choices = choices.push(crate::call::popups::popup_row(
                ctx,
                title.as_str(),
                None,
                None,
                checked(at),
                Some(pick(at)),
            ));
        }
    }
    // Each setting in a row that names what's chosen; its choices open
    // beside it ([`side_list`]), so nothing here moves.
    let event = |event| Message::Call(Event::Share(event));
    let mut settings = column![].spacing(ROW_GAP);
    for &setting in share.settings() {
        let item = Item {
            label: match setting {
                Setting::Audio => tr("Audio"),
                Setting::Resolution => tr("Resolution"),
                Setting::FrameRate => tr("Frame rate"),
            }
            .into(),
            icon: None,
            danger: false,
            slot: false,
            disabled: false,
            subtitle: None,
            check: Check::Submenu,
        };
        // Lit while its choices show, as a menu's row with its submenu.
        let light = if share.side == Some(setting) {
            Light::Lit(true)
        } else {
            Light::Pointer
        };
        let next = (setting != Setting::Audio || share.side != Some(setting)).then_some(setting);
        let open = event(ShareEvent::Side(next));
        let button = ctx
            .look
            .menu_item_valued(item, share.value(setting), light, open.clone());
        settings = if setting == Setting::Audio {
            settings.push(button)
        } else {
            settings.push(mouse_area(button).on_enter(open))
        };
    }
    if !share.switching {
        let (hint, quality) = if ctx.layout.voice.gpu_encoding.unwrap_or(true) {
            (
                tr("Quality preset for the GPU encoder"),
                share.quality.gpu_high_quality,
            )
        } else {
            (tr("Sharper, at twice the CPU"), share.quality.high_quality)
        };
        settings = settings.push(
            mouse_area(crate::call::popups::popup_row(
                ctx,
                tr("Higher quality"),
                Some(hint.into()),
                None,
                Check::Box(quality),
                Some(event(ShareEvent::HighQuality)),
            ))
            .on_enter(event(ShareEvent::Side(None))),
        );
    }
    let label = if share.switching {
        tr("Switch")
    } else {
        tr("Go Live")
    };
    let start: Element<'a, Message> = controls::action(
        theme,
        label,
        controls::Kind::Primary,
        (!share.switching || share.pick.is_some())
            .then_some(Message::Call(Event::Share(ShareEvent::Go))),
    )
    .icon(
        ctx.look
            .icon(Icon::ScreenShare, 18, crate::theme::rgb(theme.on_accent)),
    )
    .wide(38.0)
    .into();
    // The tallest the sources get: from the window's top margin to the
    // control, less the room of what's under them.
    let spot = ctx.call.spot.get();
    let under = share.settings_height() + 52.0;
    let tallest = (spot.y - 6.0 - 8.0 - 12.0 - under).clamp(80.0, SOURCES_TALLEST);
    // The settings' rows are the part at [`SETTINGS`].
    column![
        container(scroll_view(choices).height(Length::Shrink)).max_height(tallest),
        controls::menu_separator(theme),
        settings,
        container(start).padding(Padding {
            top: 10.0,
            left: 4.0,
            right: 4.0,
            bottom: 4.0,
        }),
    ]
    .padding(6)
    .into()
}

/// The open setting's choices, the one chosen ticked, and the place of its
/// row among the menu's parts, which they stand beside. Built only while
/// they show.
pub(super) fn side_list<'a>(
    ctx: crate::ctx::Ctx<'a>,
    share: &'a Share,
) -> Option<(Element<'a, Message>, f32, Vec<usize>)> {
    let setting = share.side?;
    let row = share.settings().iter().position(|&row| row == setting)?;
    let theme = ctx.look.theme;
    let choice = |label: std::borrow::Cow<'a, str>, subtitle, chosen: bool, disabled, event| {
        let item = Item {
            label,
            icon: None,
            danger: false,
            slot: true,
            disabled,
            subtitle,
            check: if chosen { Check::Current } else { Check::None },
        };
        ctx.look
            .context_item(item, Light::Pointer, Message::Call(Event::Share(event)))
    };
    let mut rows = column![].padding(PAD);
    match setting {
        Setting::Audio => {
            if share.switching {
                rows = rows.push(
                    container(
                        text(tr("Changes apply immediately"))
                            .size(12)
                            .color(theme.secondary),
                    )
                    .padding(Padding {
                        top: 2.0,
                        right: 8.0,
                        bottom: 6.0,
                        left: 8.0,
                    }),
                );
            }
            for (audio, title) in &share.audio_options {
                let subtitle =
                    (*audio == StreamAudio::All).then_some("Excludes Yapfast's own audio".into());
                rows = rows.push(choice(
                    title.as_str().into(),
                    subtitle,
                    *audio == share.audio,
                    false,
                    ShareEvent::Audio(audio.clone()),
                ));
            }
        }
        Setting::Resolution => {
            for (resolution, _) in RESOLUTIONS {
                rows = rows.push(choice(
                    share.resolution_label(resolution),
                    None,
                    resolution == share.resolution(),
                    !share.supports(resolution),
                    ShareEvent::Resolution(resolution),
                ));
            }
        }
        Setting::FrameRate => {
            for fps in StreamQuality::FRAME_RATES {
                rows = rows.push(choice(
                    i18n::fill(tr("{} fps"), &[&fps]).into(),
                    None,
                    fps == share.quality.fps,
                    false,
                    ShareEvent::Fps(fps),
                ));
            }
        }
    }
    let tallest = SIDE_TALLEST.min(ctx.look.window.height - 16.0);
    let list = container(scroll_view(rows).height(Length::Shrink))
        .max_height(tallest)
        .into();
    // As wide as a menu's submenu, whichever the setting: all three open
    // on the same side.
    Some((list, SUB_WIDTH, vec![SETTINGS, row]))
}

/// Closes the open setting's choices, as Escape does before it closes the
/// menu. Whether any were open.
pub fn close_side(app: &mut App) -> bool {
    app.call
        .share
        .as_mut()
        .is_some_and(|share| share.side.take().is_some())
}

/// A screen or window in the share menu: its picture, once taken, over its name.
pub(super) fn screen_card<'a>(
    ctx: crate::ctx::Ctx<'a>,
    title: &'a str,
    picture: Option<&Handle>,
    width: f32,
    checked: bool,
    press: Message,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let inner = width - 8.0;
    let height = inner * 9.0 / 16.0;
    let shown: Element<'a, Message> = match picture {
        Some(handle) => iced::widget::image(handle.clone())
            .width(inner)
            .height(height)
            .content_fit(iced::ContentFit::Contain)
            .into(),
        None => container(ctx.look.glyph(Icon::ScreenShare, 24, theme.faint))
            .center(Length::Fill)
            .into(),
    };
    let (sunken, edge) = (
        theme.sunken,
        if checked { theme.accent } else { theme.line },
    );
    let frame = container(shown)
        .width(inner)
        .height(height)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(sunken.into()),
            border: Border {
                color: edge,
                width: if checked { 2.0 } else { 1.0 },
                radius: 4.0.into(),
            },
            ..Default::default()
        });
    let (ink, lit_ink) = if checked {
        (theme.text, theme.text)
    } else {
        (theme.secondary, theme.text)
    };
    let active = theme.active;
    button(
        column![
            frame,
            text(title)
                .size(13)
                .font(if checked { BOLD } else { crate::fonts::REGULAR })
                .wrapping(text::Wrapping::None)
                .width(Length::Fill)
                .align_x(Alignment::Center),
        ]
        .spacing(4),
    )
    .padding(4)
    .width(width)
    .on_press(press)
    .style(move |_, status| {
        let lit = controls::lights(status);
        button::Style {
            background: lit.then(|| active.into()),
            text_color: if lit { lit_ink } else { ink },
            border: crate::style::round(6),
            ..Default::default()
        }
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_disables_presets_above_its_height() {
        let mut share = Share {
            screens: vec![("Screen".into(), None)],
            windows: vec![],
            cameras: vec![],
            sources: vec![],
            dialog: false,
            pick: Some(0),
            quality: StreamQuality {
                resolution: Resolution::P1440,
                ..StreamQuality::default()
            },
            switching: false,
            count: 0,
            preview_stop: Arc::new(AtomicBool::new(false)),
            audio: StreamAudio::Off,
            audio_options: vec![],
            side: None,
        };
        assert_eq!(share.resolution(), Resolution::P1440);
        share.screens[0].1 = Some(SourcePreview {
            handle: Handle::from_rgba(1, 1, vec![0; 4]),
            width: 1920,
            height: 1080,
        });
        assert_eq!(share.dimensions(), Some((1920, 1080)));
        assert!(share.supports(Resolution::P1080));
        assert!(!share.supports(Resolution::P1440));
        assert_eq!(share.resolution(), Resolution::Source);
        assert!(matches!(
            share.go_live(),
            Command::GoLive {
                quality: StreamQuality {
                    resolution: Resolution::P1440,
                    ..
                },
                effective_resolution: Resolution::Source,
            }
        ));
        share.pick = Some(1);
        assert_eq!(share.resolution(), Resolution::P1440);
    }
}
