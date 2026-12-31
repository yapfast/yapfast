// Matrix sync's encrypted-event futures exceed rustc's default trait depth.
#![recursion_limit = "256"]
// Opened from Explorer, Yapfast opens no console window beside its own; see
// `has_console`.
#![cfg_attr(all(windows, feature = "desktop"), windows_subsystem = "windows")]

#[cfg(feature = "desktop")]
mod autostart;
#[cfg(feature = "desktop")]
mod blur;
mod build_info;
#[cfg(all(feature = "desktop", target_os = "linux"))]
mod color_scheme;
#[cfg(feature = "desktop")]
mod copy;
#[cfg(feature = "desktop")]
mod crash;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(all(feature = "desktop", target_os = "linux"))]
mod desktop_entry;
#[cfg(all(feature = "desktop", any(target_os = "linux", windows)))]
mod drop;
#[cfg(all(target_os = "linux", feature = "desktop"))]
mod front;
#[cfg(all(target_os = "linux", feature = "desktop"))]
mod hyprland;
#[cfg(feature = "desktop")]
mod icon;
#[cfg(feature = "desktop")]
mod idle;
#[cfg(feature = "desktop")]
mod instance;
#[cfg(feature = "desktop")]
mod keybinds;
#[cfg(feature = "desktop")]
mod motion;
#[cfg(feature = "desktop")]
mod notify;
#[cfg(feature = "desktop")]
mod paste;
#[cfg(feature = "desktop")]
mod protocol;
#[cfg(all(feature = "desktop", target_os = "linux"))]
mod taskbar;

/// The window's app ID on Linux, and the name of its desktop entry and
/// icon; keybinds' portal session goes by it too.
#[cfg(feature = "desktop")]
pub const APP_ID: &str = "io.github.yapfast.Yapfast";
#[cfg(feature = "desktop")]
mod tray;
#[cfg(feature = "desktop")]
mod update;
#[cfg(all(windows, feature = "desktop"))]
mod window_place;

use anyhow::{Context, Result, bail};
use yapfast_core::{cli, logging, runtime::BackgroundRuntime};
#[cfg(feature = "matrix")]
use yapfast_core::{experiment, voice_demo};

/// glibc maps a block of 128 KiB or more on its own and unmaps it when freed,
/// but each such free raises that threshold to the block's size, up to 32 MiB:
/// after the first decoded picture, every later one stayed in the heap. With a
/// fixed threshold and glibc's own count of arenas, Yapfast held 9.3 MiB less in
/// a call than with two arenas, and 5.1 MiB less after it; see
/// docs/measurements/README.md. The environment's own setting wins.
fn fix_mmap_threshold() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if std::env::var_os("MALLOC_MMAP_THRESHOLD_").is_none()
        && !std::env::var("GLIBC_TUNABLES")
            .is_ok_and(|tunables| tunables.contains("glibc.malloc.mmap_threshold"))
    {
        const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
        unsafe extern "C" {
            fn mallopt(parameter: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        // SAFETY: this runs first in main, before Yapfast starts any other thread.
        unsafe { mallopt(M_MMAP_THRESHOLD, 128 * 1024) };
    }
}

fn main() -> Result<()> {
    yapfast_core::startup::began();
    fix_mmap_threshold();
    // A stream worker starts nothing else: no UI, runtime or TLS.
    #[cfg(feature = "discord")]
    if std::env::args().nth(1).as_deref() == Some(yapfast_core::stream_worker::ARGUMENT) {
        logging::init_to_stderr();
        return yapfast_core::stream_worker::run();
    }
    #[cfg(feature = "desktop")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(crash::ARGUMENT)) {
        yapfast_iced::show_crash_dialog(
            std::env::args_os()
                .nth(2)
                .as_deref()
                .map(std::path::Path::new),
        );
        return Ok(());
    }
    let mut arguments: Vec<_> = std::env::args().skip(1).collect();
    // `yapfast theme check | install | new | export`: a theme's tools, with
    // no window.
    #[cfg(feature = "desktop")]
    if arguments
        .first()
        .is_some_and(|argument| argument == "theme")
    {
        // A Windows build has no console of its own, so a theme maker in
        // PowerShell or cmd would see nothing: join the one it was run from
        // first, as a window start does for its log.
        #[cfg(all(windows, feature = "desktop"))]
        let _ = has_console();
        logging::init_to_stderr();
        std::process::exit(yapfast_iced::theme_cli::run(&arguments[1..]));
    }
    // First, so nothing a desktop handed over with the link is read as an option.
    let handed = handed_link(&mut arguments);
    let renderer = renderer_argument(&mut arguments)?;
    let background = flag_argument(&mut arguments, "--background");
    // Safe mode must be read before anything opens the plugin store or helper.
    #[cfg(feature = "plugins")]
    yapfast_core::cli::parse_no_plugins(&mut arguments);
    #[cfg(not(feature = "plugins"))]
    let _ = flag_argument(&mut arguments, NO_PLUGINS);
    let default_theme = flag_argument(&mut arguments, "--default-theme");
    let theme_dev = theme_dev_argument(&mut arguments)?;
    let mut links: Vec<String> = handed.clone().ok().flatten().into_iter().collect();
    if !arguments
        .first()
        .is_some_and(|argument| argument == "session")
    {
        links.extend(link_arguments(&mut arguments));
    }
    if links.len() > 1 {
        bail!("specify one Discord link");
    }

    #[cfg(all(windows, feature = "desktop"))]
    let console = has_console();
    #[cfg(all(not(windows), feature = "desktop"))]
    let console = true;
    #[cfg(feature = "plugins")]
    if cli::plugins_allowed() {
        build_info::build_plugin_helper_for_cargo_run()?;
    }
    let window = match arguments.as_slice() {
        [] => Some((None, false)),
        [argument] if argument == "--preview" => Some((None, true)),
        [argument, path] if argument == "--data-dir" => Some((Some(path), false)),
        [preview, argument, path] if preview == "--preview" && argument == "--data-dir" => {
            Some((Some(path), true))
        }
        _ => None,
    };
    let open_link = links.last().and_then(|link| written_link(link));
    let link_notice = (handed.err(), !links.is_empty() && open_link.is_none());
    if let Some((path, preview)) = window {
        let root = match path {
            Some(path) => path.into(),
            None => yapfast_core::default_directory()?,
        };
        let start = Start {
            #[cfg(feature = "desktop")]
            console,
            renderer,
            background,
            default_theme,
            theme_dev,
            arguments: &arguments,
            open_link,
        };
        return launch(root, preview, start, link_notice);
    }

    logging::init();
    log_link_notice(link_notice);
    let runtime = start_runtime()?;
    match arguments.as_slice() {
        #[cfg(feature = "matrix")]
        [command, rest @ ..] if command == "session" => runtime.block_on(cli::session(rest)),
        #[cfg(feature = "desktop")]
        [argument] if argument == RELEASE_DISCORD_LINKS => {
            if cfg!(target_os = "macos") {
                bail!("use Settings → Advanced to give Discord links back on macOS");
            }
            protocol::set_discord_enabled(&yapfast_core::default_directory()?, false)
                .context("could not give Discord links back")
        }
        #[cfg(all(target_os = "linux", feature = "desktop"))]
        [argument, word, rest @ ..] if argument == "--overlay" => {
            let ask =
                instance::overlay_ask(word).context("--overlay takes toggle, open or close")?;
            let root = match rest {
                [] => yapfast_core::default_directory()?,
                [argument, path] if argument == "--data-dir" => path.into(),
                _ => bail!("unknown argument; run yapfast --help"),
            };
            instance::ask_overlay(&root, ask).context("Yapfast isn't running")
        }
        [argument] if argument == "--smoke-test" => {
            runtime.block_on(runtime.spawn(yapfast_core::check_build()))?;
            println!(
                "Yapfast {}: Tokio, LiveKit{}{} build check passed.",
                env!("CARGO_PKG_VERSION"),
                if cfg!(feature = "matrix") {
                    ", Matrix SDK, MatrixRTC"
                } else {
                    ""
                },
                if cfg!(feature = "discord") {
                    ", Discord voice"
                } else {
                    ""
                },
            );
            Ok(())
        }
        #[cfg(feature = "matrix")]
        [argument] if argument == "--voice-demo" => {
            runtime.block_on(voice_demo::provision()).map(|_| ())
        }
        [argument] if argument == "--audio-devices" => cli::audio_devices(),
        #[cfg(feature = "matrix")]
        [argument] if argument == "--call-experiment" => runtime.block_on(experiment::run()),
        #[cfg(feature = "matrix")]
        [argument, resume, path] if argument == "--call-experiment" && resume == "--resume" => {
            runtime.block_on(experiment::resume(path.into()))
        }
        [argument] if argument == "--version" || argument == "-V" => {
            println!("{}", build_info::current().summary());
            Ok(())
        }
        [argument] if argument == "--help" || argument == "-h" => {
            println!("{}", help());

            Ok(())
        }
        _ => bail!("unknown argument; run yapfast --help"),
    }
}

fn start_runtime() -> Result<BackgroundRuntime> {
    yapfast_core::init_tls()?;
    BackgroundRuntime::new().context("could not start background workers")
}

fn log_link_notice((refused, unsupported): (Option<usize>, bool)) {
    if let Some(refused) = refused {
        tracing::warn!(
            refused,
            "a handed link came as several arguments; starting without it"
        );
    }
    if unsupported {
        tracing::info!("Yapfast has no place for the link it was handed; starting without it");
    }
}

/// Whether Yapfast's output reaches someone: a file or pipe it was given, or
/// the console it was started from, which it joins. A Windows program
/// without a console of its own gets neither when opened from Explorer.
#[cfg(all(windows, feature = "desktop"))]
fn has_console() -> bool {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE},
    };
    // SAFETY: neither call takes a pointer; Yapfast's other threads haven't started.
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        (!output.is_null() && output != INVALID_HANDLE_VALUE)
            || AttachConsole(ATTACH_PARENT_PROCESS) != 0
    }
}

/// What `--help` prints: the commands, and what a start without them opens
/// in this build's window.
fn help() -> String {
    let window = if cfg!(feature = "desktop") {
        "Without arguments, opens Yapfast's window and restores a saved session.\n\
         --renderer selects tiny-skia (software) or wgpu (gpu) for this start, over the setting.\n\
         If wgpu fails to start, Yapfast restarts with tiny-skia.\n\
         --background starts in the system tray with a saved session, as starting at sign-in does.\n\
         --overlay toggle, open or close works the Game Overlay of the Yapfast that's running, for a shortcut of your desktop's own.\n\
         --no-plugins starts without the plugin system for this run, keeping which plugins are enabled for the next.\n\
         LINK opens a Discord server, channel, message, profile or invite link in Yapfast.\n"
    } else {
        "This build has no window; only the commands below that need none run.\n"
    };
    let (links, link_help) = if cfg!(all(feature = "desktop", not(target_os = "macos"))) {
        (
            " | --release-discord-links",
            "--release-discord-links gives discord:// links back to the app that had them, as uninstalling does.\n",
        )
    } else {
        ("", "")
    };
    format!(
        "Usage: yapfast [--preview] [--data-dir PATH] [--renderer gpu|software] [--background] [--no-plugins] [--default-theme] [--theme-dev FOLDER] [LINK]\n\
         \x20      yapfast [--smoke-test | --version | --help{links}]\n\
         \x20      yapfast --overlay toggle|open|close [--data-dir PATH]\n\
         \x20      yapfast --call-experiment [--resume PATH]\n\
         \x20      yapfast [--voice-demo | --audio-devices]\n\
         \x20      yapfast theme check FOLDER [--marketplace]\n\
         \x20      yapfast theme install FOLDER [--data-dir PATH]\n\
         \x20      yapfast theme new NAME [--light] [--from THEME] [--author NAME]\n\
         \x20      yapfast theme export CUSTOM-THEME FOLDER\n\
         \x20      yapfast session login --homeserver URL --user USER --password-stdin [--data-dir PATH]\n\
         \x20      yapfast session status [--data-dir PATH]\n\
         \x20      yapfast session recover --key-stdin [--data-dir PATH]\n\
         \x20      yapfast session logout [--data-dir PATH]\n\
         \n\
         {window}\
         {link_help}\
         --theme-dev FOLDER shows the theme in FOLDER and shows it again each time a file in it is saved.\n\
         --default-theme starts in the default look, keeping the theme chosen; Ctrl+Shift+T turns a theme off while Yapfast runs.\n\
         --preview opens local sample conversations without connecting to Matrix.\n\
         --smoke-test checks the linked stack without signing in or opening audio devices.\n\
         --version prints which build this is: its version, whether it is a stable release, a nightly or a development build, and its commit.\n\
         --call-experiment creates disposable local accounts and checks encrypted synthetic audio. Start scripts/test-stack up first.\n\
         --voice-demo creates two local accounts and a server with encrypted text and voice channels.\n\
         --audio-devices lists native audio devices and cameras without recording.\n\
         theme check FOLDER [--marketplace] runs an install's checks on a theme's folder, and with --marketplace a listing's.\n\
         theme install FOLDER [--data-dir FOLDER] installs a checked local theme.\n\
         theme new NAME [--light] [--from THEME] [--author NAME] [--id ID] [--dir FOLDER] [--data-dir FOLDER] makes a theme's folder from the template or another theme.\n\
         theme export THEME FOLDER [--author NAME] [--data-dir FOLDER] writes one of your own themes as a package. See docs/themes.md.\n\
         Session commands support password sign-in. Secrets are read from stdin."
    )
}

/// Set only for a process that replaces a failed GPU start.
#[cfg(feature = "desktop")]
const GPU_FALLBACK_REASON: &str = "YAPFAST_GPU_FALLBACK_REASON";

/// How Yapfast starts its window, besides its folder and the preview.
#[cfg_attr(
    not(feature = "desktop"),
    allow(dead_code, reason = "only the window uses it")
)]
struct Start<'a> {
    #[cfg(feature = "desktop")]
    console: bool,
    renderer: Option<&'static str>,
    background: bool,
    /// `--default-theme`: this start shows the default look, keeping the
    /// theme chosen.
    default_theme: bool,
    /// `--theme-dev FOLDER`: a theme maker's folder, shown and shown again
    /// as it's saved.
    theme_dev: Option<std::path::PathBuf>,
    /// The arguments left once `--renderer`, `--background`, the theme
    /// flags and a link are taken out; a restart starts with
    /// [`Start::restart_arguments`].
    arguments: &'a [String],
    /// A link handed to this start, as one word.
    open_link: Option<String>,
}

impl Start<'_> {
    /// What a restart starts with: the arguments, and `--default-theme` and
    /// `--theme-dev FOLDER` again, so a renderer fallback or a restart from
    /// Settings neither brings back the theme this start escaped nor stops
    /// watching the theme maker's folder. `--renderer`, `--background` and
    /// a link stay out: a restart follows the setting and shows the window.
    #[cfg_attr(
        not(feature = "desktop"),
        allow(dead_code, reason = "only the desktop window restarts the application")
    )]
    fn restart_arguments(&self) -> Vec<String> {
        let mut arguments = Vec::new();
        if self.default_theme {
            arguments.push("--default-theme".to_owned());
        }
        if let Some(folder) = &self.theme_dev {
            arguments.push("--theme-dev".to_owned());
            arguments.push(folder.to_string_lossy().into_owned());
        }
        arguments.extend(self.arguments.iter().cloned());
        arguments
    }
}

/// Starts the program an update put in place. An AppImage is replaced already,
/// so its new file starts; an installer runs once this process is gone, and
/// starts the program again itself. If it can't run, the old program starts
/// again, which is what the update promised on failure.
#[cfg(feature = "desktop")]
fn finish_update(prepared: update::install::Prepared, arguments: &[String]) -> Result<()> {
    use update::install::Prepared;
    match prepared {
        Prepared::Replaced(program) => relaunch_program(&program, arguments, None, None),
        Prepared::Installer {
            mut installer,
            program,
        } => {
            match update::install::run_installer(&installer, &program, arguments) {
                Ok(()) => {
                    // The installer command deletes the file once it has run.
                    installer.disable_cleanup(true);
                    Ok(())
                }
                Err(error) => {
                    tracing::error!(%error, "could not run the installer; starting the old version");
                    relaunch(arguments, None, None)
                }
            }
        }
    }
}

/// The window system allows one renderer per process, so a failed GPU start,
/// or a changed renderer setting, continues in a new process after this one
/// released its session and runtime. `arguments` are
/// [`Start::restart_arguments`].
#[cfg(feature = "desktop")]
fn relaunch(arguments: &[String], gpu_failure: Option<&str>, link: Option<&str>) -> Result<()> {
    let program = std::env::current_exe().context("could not find Yapfast to restart it")?;
    relaunch_program(&program, arguments, gpu_failure, link)
}

/// [`relaunch`] with another file, such as the AppImage an update replaced the
/// running one with, whose old path inside its mount is gone.
#[cfg(feature = "desktop")]
fn relaunch_program(
    program: &std::path::Path,
    arguments: &[String],
    gpu_failure: Option<&str>,
    link: Option<&str>,
) -> Result<()> {
    let mut command = std::process::Command::new(program);
    command.args(arguments);
    #[cfg(feature = "plugins")]
    if yapfast_core::plugins::safe_mode() {
        command.arg(NO_PLUGINS);
    }
    match gpu_failure {
        Some(reason) => command
            .args(["--renderer", "software"])
            .env(GPU_FALLBACK_REASON, reason),
        None => command.env_remove(GPU_FALLBACK_REASON),
    };
    // Last, as nothing after it is read.
    if let Some(link) = link {
        command.args([OPEN_LINK, link]);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec()).context("could not restart Yapfast")
    }
    #[cfg(not(unix))]
    {
        // Waiting for the replacement would keep this process and its stopped
        // window alive until the new client closes.
        command.spawn().context("could not restart Yapfast")?;
        std::process::exit(0);
    }
}

/// Opens the window (docs/client/window.md) with the desktop around it
/// (`desktop`): one Yapfast for each data folder, the desktop entry,
/// starting at sign-in and Discord's links kept up to date.
#[cfg(feature = "desktop")]
fn launch(
    root: std::path::PathBuf,
    preview: bool,
    start: Start<'_>,
    link_notice: (Option<usize>, bool),
) -> Result<()> {
    let config = std::fs::read(root.join("layout.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    let multiple_windows = config
        .as_ref()
        .and_then(|layout| layout.get("multiple_windows")?.as_bool())
        .unwrap_or(false);
    let log_level = config
        .and_then(|mut layout| layout.as_object_mut()?.remove("log_level"))
        .and_then(|level| serde_json::from_value(level).ok());
    // Before the single-instance check, so what it says is kept.
    logging::init_desktop(&root, start.console, log_level);
    log_link_notice(link_notice);
    let instance = if preview {
        instance::Instance::default()
    } else {
        match instance::claim(
            &root,
            !multiple_windows,
            start.background,
            start.open_link.clone(),
        ) {
            instance::Start::Run(instance) => instance,
            instance::Start::Handed => return Ok(()),
        }
    };
    let result = crash::run(&root, || {
        run_desktop(root.clone(), preview, start, instance)
    });
    if result.is_err() {
        std::process::exit(1);
    }
    Ok(())
}

#[cfg(feature = "desktop")]
fn run_desktop(
    root: std::path::PathBuf,
    preview: bool,
    start: Start<'_>,
    instance: instance::Instance,
) -> Result<()> {
    let runtime = start_runtime()?;
    // Before the window maps, as the desktop looks up its icon then.
    #[cfg(target_os = "linux")]
    if !preview {
        desktop_entry::install();
    }
    if !preview {
        if protocol::SUPPORTED {
            protocol::refresh(&root);
        }
        autostart::refresh();
    }
    yapfast_core::keep_discord_files(&root);
    let runtime = std::sync::Arc::new(runtime);
    let shell = desktop::Shell::new(runtime.clone(), preview, instance);
    #[cfg(target_os = "macos")]
    tray::install_window_menu();
    let ran = yapfast_iced::run(
        runtime,
        root,
        yapfast_iced::Options {
            preview,
            renderer: start.renderer.map(|renderer| renderer == "gpu"),
            gpu_failure: std::env::var(GPU_FALLBACK_REASON).ok(),
            background: start.background,
            default_theme: start.default_theme,
            theme_dev: start.theme_dev.clone(),
            open_link: start.open_link.clone(),
            desktop: shell.clone(),
            build: {
                let build = build_info::current();
                yapfast_iced::Build {
                    headline: build.headline(),
                    channel: build.channel().label(),
                    details: build.details(),
                    tone: build.channel().tone(),
                    summary: build.summary(),
                    version: build.version().to_owned(),
                }
            },
        },
    );
    shell.closed();
    let restart = start.restart_arguments();
    match ran? {
        yapfast_iced::Exit::Closed => Ok(()),
        yapfast_iced::Exit::Update => match shell.take_prepared() {
            Some(prepared) => finish_update(prepared, &restart),
            None => Ok(()),
        },
        // The GPU failed before anything opened the link: the next start does.
        yapfast_iced::Exit::UseSoftware(reason) => {
            relaunch(&restart, Some(&reason), start.open_link.as_deref())
        }
        yapfast_iced::Exit::Restart => relaunch(&restart, None, None),
    }
}

#[cfg(not(feature = "desktop"))]
fn launch(_: std::path::PathBuf, _: bool, _: Start<'_>, _: (Option<usize>, bool)) -> Result<()> {
    bail!(
        "this build has no desktop UI; run --help for headless commands or rebuild with default features"
    )
}

/// Whether `flag` was given, taking it out of `arguments`.
fn flag_argument(arguments: &mut Vec<String>, flag: &str) -> bool {
    let before = arguments.len();
    arguments.retain(|argument| argument != flag);
    arguments.len() != before
}

/// Starts in safe mode, without plugins.
const NO_PLUGINS: &str = "--no-plugins";

/// Comes before the link a desktop hands Yapfast, as its registrations
/// write it: `yapfast --open-link LINK`.
const OPEN_LINK: &str = "--open-link";

/// Gives `discord:` back to the app that had it; the uninstaller runs it.
#[cfg(feature = "desktop")]
const RELEASE_DISCORD_LINKS: &str = "--release-discord-links";

/// The link after `--open-link`, taking both, and anything after them, out
/// of `arguments`. Windows writes a link into the registered command line
/// as it comes, so one holding a quote splits into more arguments there:
/// none of them is ever read as an option, and with more than one the link
/// goes too, `Err` holding how many were refused. Without a link, as a
/// desktop entry's `%u` is when the menu starts it, there's none.
fn handed_link(arguments: &mut Vec<String>) -> Result<Option<String>, usize> {
    let Some(index) = arguments.iter().position(|argument| argument == OPEN_LINK) else {
        return Ok(None);
    };
    let mut handed = arguments.split_off(index);
    match handed.len() {
        1 => Ok(None),
        2 => Ok(handed.pop()),
        count => Err(count - 1),
    }
}

/// Links given as arguments, taking them out of `arguments`: anything
/// under `discord:` or `yapfast:`, whether or not Yapfast has a place for
/// it, and Discord's web links that it has.
fn link_arguments(arguments: &mut Vec<String>) -> Vec<String> {
    arguments
        .extract_if(.., |argument| {
            argument.split_once(':').is_some_and(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("discord") || scheme.eq_ignore_ascii_case("yapfast")
            }) || written_link(argument).is_some()
        })
        .collect()
}

/// A link as one word, when it names a place this Yapfast can open.
fn written_link(link: &str) -> Option<String> {
    #[cfg(feature = "desktop")]
    return yapfast_core::discord::discord_link(link);
    #[cfg(not(feature = "desktop"))]
    {
        let _ = link;
        None
    }
}

/// `--theme-dev FOLDER`, taken out of `arguments`.
fn theme_dev_argument(arguments: &mut Vec<String>) -> Result<Option<std::path::PathBuf>> {
    let Some(index) = arguments
        .iter()
        .position(|argument| argument == "--theme-dev")
    else {
        return Ok(None);
    };
    // An option after it is a forgotten folder, not a folder named `--…`.
    let Some(folder) = arguments
        .get(index + 1)
        .filter(|folder| !folder.starts_with("--"))
        .cloned()
    else {
        bail!("--theme-dev needs the folder of a theme");
    };
    arguments.drain(index..index + 2);
    Ok(Some(folder.into()))
}

/// The renderer `--renderer` asks for; without it, the setting decides.
fn renderer_argument(arguments: &mut Vec<String>) -> Result<Option<&'static str>> {
    let Some(index) = arguments
        .iter()
        .position(|argument| argument == "--renderer")
    else {
        return Ok(None);
    };
    let renderer = match arguments.get(index + 1).map(String::as_str) {
        Some("gpu") => "gpu",
        Some("software") => "software",
        _ => bail!("--renderer requires gpu or software"),
    };
    arguments.drain(index..index + 2);
    if arguments.iter().any(|argument| argument == "--renderer") {
        bail!("specify --renderer once");
    }
    Ok(Some(renderer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_keeps_the_theme_flags_and_drops_the_one_start_ones() {
        let arguments = strings(&["--preview", "--data-dir", "folder"]);
        let start = Start {
            #[cfg(feature = "desktop")]
            console: true,
            renderer: Some("software"),
            background: true,
            default_theme: true,
            theme_dev: Some("my theme".into()),
            arguments: &arguments,
            open_link: Some("https://discord.com/channels/1/2".into()),
        };
        let restart = start.restart_arguments();
        assert_eq!(
            restart,
            [
                "--default-theme",
                "--theme-dev",
                "my theme",
                "--preview",
                "--data-dir",
                "folder"
            ]
        );
        // What the restart reads back is what this start had.
        let mut read = restart;
        assert!(flag_argument(&mut read, "--default-theme"));
        assert_eq!(
            theme_dev_argument(&mut read).unwrap(),
            Some("my theme".into())
        );
        assert_eq!(read, arguments);
    }

    #[test]
    fn theme_dev_wants_a_folder_not_the_next_option() {
        let mut arguments = strings(&["--theme-dev", "--preview"]);
        assert!(theme_dev_argument(&mut arguments).is_err());
        let mut arguments = strings(&["--theme-dev"]);
        assert!(theme_dev_argument(&mut arguments).is_err());
    }

    fn strings(arguments: &[&str]) -> Vec<String> {
        arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect()
    }

    #[test]
    fn a_handed_link_is_never_read_as_an_option() {
        let mut arguments = strings(&["--data-dir", "folder", OPEN_LINK, "--preview"]);
        assert_eq!(handed_link(&mut arguments), Ok(Some("--preview".into())));
        assert_eq!(arguments, ["--data-dir", "folder"]);
        // `discord://-/channels/1/2" --data-dir "\\host\share`, put
        // into `"yapfast.exe" --open-link "%1"` as Windows does.
        let mut arguments = strings(&[
            OPEN_LINK,
            "discord://-/channels/1/2",
            "--data-dir",
            r"\\host\share",
        ]);
        assert_eq!(handed_link(&mut arguments), Err(3));
        assert!(arguments.is_empty());
        let mut arguments = strings(&["--background", OPEN_LINK]);
        assert_eq!(handed_link(&mut arguments), Ok(None));
        assert_eq!(arguments, ["--background"]);
    }

    #[test]
    fn every_link_argument_is_taken_out() {
        let mut arguments = strings(&[
            "--data-dir",
            "folder",
            "discord://-/library",
            "YAPFAST://channels/@me",
            "https://example.com/channels/10/11",
        ]);
        assert_eq!(
            link_arguments(&mut arguments),
            ["discord://-/library", "YAPFAST://channels/@me"]
        );
        assert_eq!(
            arguments,
            ["--data-dir", "folder", "https://example.com/channels/10/11"]
        );
        let mut arguments = strings(&["session", "status"]);
        assert!(link_arguments(&mut arguments).is_empty());
        assert_eq!(arguments, ["session", "status"]);
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn a_discord_web_link_is_taken_out_and_written_as_one_word() {
        let mut arguments = strings(&["https://discord.com/channels/10/11?a b"]);
        let links = link_arguments(&mut arguments);
        assert!(arguments.is_empty());
        assert_eq!(
            written_link(&links[0]).as_deref(),
            Some("https://discord.com/channels/10/11?a%20b")
        );
        assert_eq!(written_link("discord://-/settings/account"), None);
    }
}
