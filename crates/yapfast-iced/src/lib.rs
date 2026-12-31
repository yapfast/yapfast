//! Yapfast's front end, in iced 0.14 (docs/client/README.md). The root
//! crate's `desktop` feature builds it into the executable, and `main.rs`
//! hands it the backend's runtime and the data directory.
//!
//! It drives `yapfast-core` through `Action`s, `AppState` and the backend's
//! events ([`client`]), and draws with iced's tiny-skia renderer, patched in
//! `vendor/iced_tiny_skia` (or wgpu, with the `gpu` feature). iced builds
//! the whole view again after every message and lays it out, so what costs
//! is kept out of the view: the lists are virtualized by hand
//! (`widgets::Rows` holds only the rows near each viewport, keyed so their
//! widget state follows them), pictures are the core's own buffers in the
//! renderer's format ([`pictures`]), and moving pictures advance inside
//! their widget on the window's redraws, so a frame costs no message and no
//! rebuild of the view. Meters, clocks and video frames are read as they're
//! drawn and only redraw the window ([`widgets::Gauge`],
//! [`widgets::LiveText`], [`video`]).
//!
//! Where things are: [`app`] holds the window's state, its messages and the
//! view's layers; [`sync`] takes in what changed in the core's state; each
//! part of the window has its module ([`rail`], [`sidebar`], [`header`],
//! [`timeline`], [`composer`], [`members`], [`profile`], [`picker`],
//! [`menus`], [`call`]); [`widgets`], [`field`], [`piece`] and [`video`]
//! are the client's own widgets; [`fonts`], [`pictures`] and [`paint`]
//! what it draws with.

// A task dropped is work that never runs (a sync's pictures, a scroll):
// every task goes back to the runtime.
#![cfg_attr(not(test), warn(clippy::let_underscore_must_use))]

mod account;
mod accounts;
mod active_now;
mod animated;
mod ansi;
mod app;
mod arrange;
mod away;
mod banners;
mod bot_select;
mod browse_channels;
mod browser;
mod crash_dialog;
pub use crash_dialog::show_crash_dialog;
mod call;
use yapfast_iced_kit::canvas;
mod channel_settings;
mod client;
mod code;
mod commands;
mod components;
mod composer;
mod control_file;
use yapfast_iced_kit::controls;
mod conversation;
mod ctx;
mod custom_sounds;
use yapfast_iced_kit::custom_font;
mod desktop;
mod slot;
mod system_clock;
use yapfast_iced_kit::dialog;
mod dialogs;
mod discover;
mod edit;
// build.rs packs Twemoji with it; here its test runs.
#[cfg(test)]
mod emoji_font_tables;
use yapfast_iced_kit::elide;
use yapfast_iced_kit::field;
use yapfast_iced_kit::fonts;
use yapfast_iced_kit::form;
mod forum;
mod forward;
mod found;
mod frame;
use yapfast_iced_kit::frames;
mod friends;
mod graphics;
mod header;
use yapfast_iced_kit::icons;
mod image_viewer;
mod info_cards;
mod layout;
mod link_dialogs;
mod links;
use yapfast_iced_kit::look;
mod bot_modal;
mod looks;
mod markdown;
mod media;
mod media_zoom;
mod members;
mod mention_badge;
mod menus;
mod message;
mod mfa;
mod nudge;
mod onboarding;
mod overlay;
mod paint;
mod pane_fold;
mod peek;
mod people;
mod person_menu;
mod picker;
mod pictures;
#[cfg(feature = "plugins")]
mod plugin_column;
#[cfg(feature = "plugins")]
mod plugin_keys;
#[cfg(feature = "plugins")]
mod plugin_overlay;
#[cfg(feature = "plugins")]
mod plugin_safe;
#[cfg(feature = "plugins")]
mod plugin_slots;
#[cfg(feature = "plugins")]
mod plugin_tabs;
#[cfg(feature = "plugins")]
mod plugin_toasts;
#[cfg(feature = "plugins")]
mod plugin_tree;
#[cfg(feature = "plugins")]
mod plugins_ui;
mod row_drag;
use yapfast_iced_kit::piece;
mod paging;
mod place_menus;
mod playback;
mod polls;
mod privacy;
mod privacy_notice;
use yapfast_iced_kit::popover;
use yapfast_iced_kit::renderer;
mod header_popovers;
mod profile;
mod rail;
mod reactions;
use yapfast_iced_kit::reorder;
mod search;
mod search_filters;
mod search_popout;
mod see_through;
mod server_dialogs;
mod server_settings;
mod settings;
use yapfast_iced_kit::sheet;
mod shell;
mod sidebar;
mod signin;
mod status;
use yapfast_iced_kit::style;
mod keybinds;
mod shortcuts;
mod suggest;
mod switcher;
mod sync;
mod tag_card;
use yapfast_iced_kit::theme;
mod theme_art;
mod theme_chrome;
pub mod theme_cli;
mod theme_effects;
mod theme_remote;
mod theme_transition;
mod themes;
mod thread;
use yapfast_iced_kit::tile;
mod timeline;
mod typing;
mod unreads;
mod updates;
mod uploads;
mod video;
use yapfast_iced_kit::viewer;
use yapfast_iced_kit::widgets;
mod window_bar;

#[cfg(test)]
mod tests;

use std::{
    cell::Cell,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use iced::Task;
use yapfast_core::{application::Action, runtime::BackgroundRuntime};

use crate::{app::App, client::Client};
pub use desktop::{
    Autostart, ColorSchemes, Desktop, Drag, Front, Heard, IconChoice, IconTarget, Notifier,
    Offered, OverlayAsk, PasteReader, PointerAt, Tell, Toggled, Tray, TrayChoice, TrayVoice,
    UpdateChoices, UpdateStatus, Updates, UpdatesShown,
};
/// The window the desktop's parts act on, by its handles.
pub use iced::window::Window;
pub use see_through::Backdrop;
pub use settings::Build;

/// How the window starts.
pub struct Options {
    /// The core's sample conversations, without connecting.
    pub preview: bool,
    /// `--renderer`: the GPU (true) or the CPU for this start, whatever the
    /// GPU setting says; none follows the setting.
    pub renderer: Option<bool>,
    /// Why the GPU failed to start, when this start replaces one whose GPU
    /// failed (`Exit::UseSoftware`): it draws on the CPU, says so, and
    /// turns the GPU setting off.
    pub gpu_failure: Option<String>,
    /// Which build this is, as Settings shows it.
    pub build: settings::Build,
    /// `--background`: start in the tray with a saved session.
    pub background: bool,
    /// `--default-theme`: this start shows the default look, keeping the
    /// theme chosen, a way back from a theme that makes the window hard to
    /// use.
    pub default_theme: bool,
    /// `--theme-dev FOLDER`: a theme maker's folder, shown over the theme
    /// chosen and shown again each time a file in it is saved.
    pub theme_dev: Option<PathBuf>,
    /// A Discord link handed to this start, as one word.
    pub open_link: Option<String>,
    /// The tray, notifications, links, pastes, keybinds and the rest the
    /// root crate's desktop modules do.
    pub desktop: Arc<dyn Desktop>,
}

/// How the window ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    Closed,
    /// An update was downloaded and checked; `main` finishes it.
    Update,
    /// Restart Yapfast, in Settings for the GPU setting or in the tray:
    /// `main` starts Yapfast again, which follows the setting.
    Restart,
    /// The GPU failed to start, for this reason: `main` starts Yapfast
    /// again on the CPU, which tells of it.
    UseSoftware(String),
}

/// How the window ended, set as it ends.
static EXIT: std::sync::Mutex<Exit> = std::sync::Mutex::new(Exit::Closed);

pub(crate) fn exit_for(exit: Exit) {
    *EXIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = exit;
}

/// Which build this is, set once as the window opens.
static BUILD: OnceLock<settings::Build> = OnceLock::new();

pub(crate) fn build() -> settings::Build {
    BUILD.get().cloned().unwrap_or_default()
}

/// Twemoji's pictures as a font, which `build.rs` packs.
pub(crate) const TWEMOJI: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/twemoji.ttf"));

/// The window's size when the private test display doesn't set one.
const SIZE: (u32, u32) = (1120, 760);

/// Opens the window, or starts in the tray, and runs until Yapfast quits.
pub fn run(
    runtime: Arc<BackgroundRuntime>,
    root: PathBuf,
    options: Options,
) -> anyhow::Result<Exit> {
    // The renderer first: each picture is made in its format.
    let plan = graphics::plan(&root, options.renderer, options.gpu_failure);
    if options.default_theme {
        themes::default_this_run();
    }
    if let Some(folder) = options.theme_dev.clone() {
        themes::develop(folder);
    }
    renderer::choose(plan.gpu);
    // Safe mode watches the run from here: a panic or a hang on a plugin is
    // written down for the next start, which asks about it.
    #[cfg(feature = "plugins")]
    yapfast_core::plugins::watch_the_run();
    BUILD.set(options.build).ok();
    desktop::install(options.desktop);
    pictures::install();
    video::install();
    frames::install();
    fonts::install(TWEMOJI);
    let saved = layout::Layout::read(&root);
    // The network settings before the client connects anywhere.
    saved.network.apply_at_start();
    iced::advanced::graphics::text::cosmic_text::set_window_font_smoothing(
        saved.prefs.font_smoothing().renderer_mode(),
    );
    // The font the person chose to draw the window in, if any.
    if !saved.prefs.ui_font_files.is_empty() {
        custom_font::set(&saved.prefs.ui_font_files);
    }
    EXECUTOR
        .set(runtime.block_on(async { tokio::runtime::Handle::current() }))
        .ok();
    // It starts on the preview, a saved session, or the sign-in screen.
    let restore = !options.preview && yapfast_core::chat::can_restore(&root);
    let mut client = Client::new(runtime, root);
    if options.preview {
        client.dispatch(Action::Preview);
        // The preview's plugins are its data directory's, so a plugin can be
        // tried over the sample conversations; a saved session opens them
        // when it starts, below.
        #[cfg(feature = "plugins")]
        client.start_plugins();
    } else if restore {
        client.dispatch(Action::Restore);
    }
    // The kit's own few texts read in the window's language.
    yapfast_iced_kit::words::translate_with(yapfast_core::i18n::tr);
    let test_size = test_size();
    let size = test_size.unwrap_or(SIZE);
    // iced calls `boot` once; the client goes into the window then. It runs
    // as a daemon, which goes on without a window: closing to the tray drops
    // the window, its renderer and its widgets.
    let start = shell::Start {
        // A link handed to the start is for someone to see: the window opens.
        background: options.background
            && !options.preview
            && restore
            && options.open_link.is_none(),
        link: options.open_link.filter(|_| !options.preview),
        gpu_failed: plan.failed,
        fixed_size: test_size.is_some(),
    };
    // iced retains the boot closure for the window's lifetime. Keep only a
    // pointer there so it doesn't reserve a second Client after startup.
    let client = Cell::new(Some(Box::new((client, start))));
    // iced moves the daemon state through several layers at startup. Move
    // one pointer instead of copying the window and its plugin state.
    struct Window(Box<App>);
    fn view(window: &Window, id: iced::window::Id) -> iced::Element<'_, app::Message> {
        window.0.view_of(id)
    }
    let boot = move || {
        let (client, start) = *client.take().expect("iced boots the window once");
        let (mut app, task) = App::new(client, size);
        let shell = app.start_shell(start);
        (Window(Box::new(app)), Task::batch([task, shell]))
    };
    tracing::info!(
        background = options.background,
        gpu = plan.gpu,
        "starting the iced window"
    );
    overlay::prepare();
    let ran = iced::daemon(boot, |w: &mut Window, message| w.0.update(message), view)
        .executor::<Exec>()
        .subscription(|w| w.0.subscription())
        .title(|w: &Window, id| w.0.title(id))
        .default_font(fonts::REGULAR)
        .style(|w, theme| w.0.window_style(theme))
        .theme(|w: &Window, id| w.0.theme_of(id))
        .scale_factor(|w, id| w.0.scale_factor(id))
        .run();
    run_ended();
    match ran {
        Ok(()) => {}
        // Only the GPU may start when it's chosen (`renderer::choose`): the
        // next start draws on the CPU.
        Err(iced::Error::GraphicsCreationFailed(error)) if plan.gpu => {
            let reason = error.to_string();
            tracing::error!(%reason, "the GPU failed to start; starting again on the CPU");
            return Ok(Exit::UseSoftware(reason));
        }
        Err(error) => anyhow::bail!("the iced window failed: {error}"),
    }
    Ok(EXIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone())
}

/// What every way Yapfast ends does once: the window's waiting layout
/// changes are written and the plugin session's safe-mode record goes, so
/// the next start finds nothing to ask about. AppKit's termination
/// notification calls this for Cmd+Q and the application menu's Quit, which
/// end the process before iced's event loop returns; the code after [`run`]
/// calls it for every other exit. Calling it twice is safe: the flush finds
/// nothing left and the plugin sessions have already ended.
pub fn run_ended() {
    layout::flush_all();
    #[cfg(feature = "plugins")]
    yapfast_core::plugins::run_ended();
}

/// The size the private test display asks for.
fn test_size() -> Option<(u32, u32)> {
    if std::env::var("YAPFAST_FRAMEWORK_ISOLATED_DISPLAY").as_deref() != Ok("1") {
        return None;
    }
    let size = std::env::var("YAPFAST_UI_TEST_SIZE").ok()?;
    let (width, height) = size.split_once('x')?;
    let size = (width.parse().ok()?, height.parse().ok()?);
    (size.0 >= 800 && size.1 >= 560).then_some(size)
}

/// The backend's runtime, which iced's futures run on.
static EXECUTOR: OnceLock<tokio::runtime::Handle> = OnceLock::new();

/// Runs iced's futures (the event stream, timers, the video and control
/// tasks) on the backend's Tokio runtime rather than on threads of iced's
/// own. iced wants one of its executor features on even so (`tokio`); its
/// runtime is never made.
struct Exec(tokio::runtime::Handle);

impl iced::Executor for Exec {
    fn new() -> Result<Self, iced::futures::io::Error> {
        EXECUTOR
            .get()
            .cloned()
            .map(Self)
            .ok_or_else(|| iced::futures::io::Error::other("the backend's runtime isn't set"))
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        self.0.spawn(future);
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.0.block_on(future)
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.0.enter();
        f()
    }
}

pub(crate) use yapfast_iced_kit::timer::after;
