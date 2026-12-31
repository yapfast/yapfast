//! The window in front, for the Game Overlay to show over games alone, and
//! whether it's a game.
//!
//! Wayland has no word for it, so each desktop is asked its own way:
//! Hyprland and niri by their sockets, and X11 by the root window's
//! `_NET_ACTIVE_WINDOW`, which KWin and wlroots' compositors keep for
//! XWayland's windows as well, where Proton's games are.
//!
//! A game is told by who started it, from the names and parents the system
//! gives of every process. Nothing is asked of the game itself.

use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use x11rb::{
    connection::Connection as _,
    protocol::xproto::{self, AtomEnum, ConnectionExt as _},
    rust_connection::RustConnection,
};
use yapfast_iced::{Front, Heard, Tell};

/// How often the window in front is looked at again without word of a
/// change: a game's launcher becomes the game without one.
const AGAIN: Duration = Duration::from_secs(5);
/// How often X11's root window is looked at.
const POLL: Duration = Duration::from_millis(250);

/// A window as a desktop describes it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Window {
    class: String,
    title: String,
    pid: Option<u32>,
}

/// Watches until it's dropped.
pub struct Watch(Arc<AtomicBool>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub fn watch(tell: Tell) -> Option<Watch> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let said = move |front| tell(Heard::Front(front));
    std::thread::Builder::new()
        .name("yapfast-front".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let mut teller = Teller {
                said: Box::new(said),
                last: None,
            };
            let result = if crate::hyprland::runs() {
                hyprland(&stopped, &mut teller)
            } else if let Some(path) = std::env::var_os("NIRI_SOCKET") {
                niri(&PathBuf::from(path), &stopped, &mut teller)
            } else {
                x11(&stopped, &mut teller)
            };
            if let Err(error) = result {
                teller.unknown();
                tracing::info!(
                    error = format!("{error:#}"),
                    "the desktop doesn't say which window is in front"
                );
            }
        })
        .inspect_err(|error| tracing::warn!(%error, "can't watch the window in front"))
        .ok()?;
    Some(Watch(stop))
}

/// Says each window in front once.
struct Teller {
    said: Box<dyn Fn(Option<Front>)>,
    last: Option<Front>,
}

impl Teller {
    fn tell(&mut self, window: Option<Window>) {
        let front = window.map(|window| Front {
            game: is_game(&window),
            name: game_name(&window),
            id: window.class,
        });
        // None in front is told as no game, not as unknown.
        self.say(Some(front.unwrap_or_default()));
    }

    /// The desktop doesn't say: Yapfast goes by the games it detects.
    fn unknown(&mut self) {
        self.say(None);
    }

    fn say(&mut self, front: Option<Front>) {
        if self.last != front {
            (self.said)(front.clone());
            self.last = front;
        }
    }
}

/// Hyprland tells of changes on one socket and answers on another.
fn hyprland(stop: &AtomicBool, teller: &mut Teller) -> Result<()> {
    let ask = || -> Result<Option<Window>> {
        let answer = crate::hyprland::ask("j/activewindow")?;
        let window: serde_json::Value = serde_json::from_str(&answer)?;
        // The overlay has the keyboard while it's open, and the game stays
        // the active window on a workspace that's no longer shown.
        if window["class"].is_string() {
            let monitors = serde_json::from_str(&crate::hyprland::ask("j/monitors")?)?;
            if !on_a_monitor(&window, &monitors) {
                return Ok(Some(Window {
                    class: "another workspace".to_owned(),
                    title: String::new(),
                    pid: None,
                }));
            }
        }
        Ok(window["class"].as_str().map(|class| Window {
            class: class.to_owned(),
            title: window["title"].as_str().unwrap_or_default().to_owned(),
            pid: window["pid"].as_u64().map(|pid| pid as u32),
        }))
    };
    crate::hyprland::still_overlay();
    teller.tell(ask()?);
    let events = UnixStream::connect(crate::hyprland::socket(".socket2.sock")?)?;
    follow(events, stop, |line| {
        if line == Some("configreloaded>>") {
            crate::hyprland::bind_again();
            crate::hyprland::still_overlay();
        }
        if line.is_none_or(|line| {
            ["activewindow>>", "closewindow>>", "workspace>>"]
                .iter()
                .any(|event| line.starts_with(event))
        }) {
            teller.tell(ask()?);
        }
        Ok(())
    })
}

/// Whether the workspace of Hyprland's `window` is on one of `monitors`.
fn on_a_monitor(window: &serde_json::Value, monitors: &serde_json::Value) -> bool {
    let on = &window["workspace"]["id"];
    window["pinned"] == true
        || monitors.as_array().is_none_or(|monitors| {
            monitors.iter().any(|monitor| {
                monitor["activeWorkspace"]["id"] == *on || monitor["specialWorkspace"]["id"] == *on
            })
        })
}

/// niri answers one request a connection, and one of them with events.
fn niri(path: &std::path::Path, stop: &AtomicBool, teller: &mut Teller) -> Result<()> {
    let request = |what: &str| -> Result<UnixStream> {
        let mut stream = UnixStream::connect(path)?;
        writeln!(stream, "\"{what}\"")?;
        Ok(stream)
    };
    let ask = || -> Result<Option<Window>> {
        let stream = request("FocusedWindow")?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer)?;
        let answer: serde_json::Value = serde_json::from_str(&answer)?;
        let window = &answer["Ok"]["FocusedWindow"];
        Ok(window.is_object().then(|| Window {
            class: window["app_id"].as_str().unwrap_or_default().to_owned(),
            title: window["title"].as_str().unwrap_or_default().to_owned(),
            pid: window["pid"].as_u64().map(|pid| pid as u32),
        }))
    };
    teller.tell(ask()?);
    follow(request("EventStream")?, stop, |line| {
        if line.is_none_or(|line| line.starts_with("{\"Window")) {
            teller.tell(ask()?);
        }
        Ok(())
    })
}

/// Hands each line `events` brings to `heard`, and nothing every [`AGAIN`]
/// without one.
fn follow(
    events: UnixStream,
    stop: &AtomicBool,
    mut heard: impl FnMut(Option<&str>) -> Result<()>,
) -> Result<()> {
    // Short, so the thread ends soon after its watch does.
    let wait = Duration::from_secs(1);
    events.set_read_timeout(Some(wait))?;
    let mut events = BufReader::new(events);
    let mut line = Vec::new();
    let mut quiet = Duration::ZERO;
    while !stop.load(Ordering::Relaxed) {
        match events.read_until(b'\n', &mut line) {
            Ok(0) => anyhow::bail!("the desktop closed its socket"),
            Ok(_) => {
                heard(Some(String::from_utf8_lossy(&line).trim_end()))?;
                line.clear();
                quiet = Duration::ZERO;
            }
            // What came of a line so far stays in `line`.
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                quiet += wait;
                if quiet >= AGAIN {
                    quiet = Duration::ZERO;
                    heard(None)?;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// X11's, and XWayland's under a desktop that says nothing itself.
fn x11(stop: &AtomicBool, teller: &mut Teller) -> Result<()> {
    let (connection, screen) = x11rb::connect(None)?;
    let root = connection.setup().roots[screen].root;
    let atom =
        |name: &[u8]| -> Result<u32> { Ok(connection.intern_atom(false, name)?.reply()?.atom) };
    let active = atom(b"_NET_ACTIVE_WINDOW")?;
    let pid = atom(b"_NET_WM_PID")?;
    let name = atom(b"_NET_WM_NAME")?;
    let any = u32::from(AtomEnum::ANY);
    let property = |window, property, words| -> Result<xproto::GetPropertyReply> {
        Ok(connection
            .get_property(false, window, property, any, 0, words)?
            .reply()?)
    };
    // Its own windows are all XWayland knows of.
    let partly = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let mut last = None;
    let mut since = Duration::ZERO;
    while !stop.load(Ordering::Relaxed) {
        let window = property(root, active, 1)?
            .value32()
            .and_then(|mut windows| windows.next())
            .filter(|window| *window != 0);
        if window != last || since >= AGAIN {
            last = window;
            since = Duration::ZERO;
            // It may have closed since: then none is in front.
            let window = window.and_then(|window| describe(&connection, window, pid, name).ok());
            if window.is_none() && partly {
                teller.unknown();
            } else {
                teller.tell(window);
            }
        }
        std::thread::sleep(POLL);
        since += POLL;
    }
    Ok(())
}

fn describe(connection: &RustConnection, window: u32, pid: u32, name: u32) -> Result<Window> {
    let property = |property: u32| -> Result<xproto::GetPropertyReply> {
        let any = u32::from(AtomEnum::ANY);
        Ok(connection
            .get_property(false, window, property, any, 0, 256)?
            .reply()?)
    };
    let class = property(AtomEnum::WM_CLASS.into())?.value;
    // The instance, then the class, each ended by a zero.
    let class = class
        .split(|byte| *byte == 0)
        .rfind(|part| !part.is_empty())
        .context("a window without a class")?;
    Ok(Window {
        class: String::from_utf8_lossy(class).into_owned(),
        title: String::from_utf8_lossy(&property(name)?.value).into_owned(),
        pid: property(pid)?.value32().and_then(|mut pids| pids.next()),
    })
}

/// Whether a window is a game's: by its class where launchers name it, or
/// by a launcher among what started its program.
fn is_game(window: &Window) -> bool {
    let class = window.class.to_ascii_lowercase();
    if class.starts_with("steam_app_")
        || class.starts_with("minecraft")
        || class == "gamescope"
        || class.ends_with(".exe")
    {
        return true;
    }
    // Steam's own windows have Steam's parents.
    if class == "steam" || class.starts_with("steamwebhelper") {
        return false;
    }
    window.pid.is_some_and(|pid| {
        yapfast_core::discord::is_game_process(pid)
            || ancestors(pid).any(|parent| launches_games(&parent))
    })
}

/// What settings call it: its window's title, which a game keeps short.
fn game_name(window: &Window) -> String {
    let title = window.title.trim();
    let name = if title.is_empty() {
        &window.class
    } else {
        title
    };
    name.chars().take(60).collect()
}

struct Process {
    name: String,
    command: String,
}

/// Steam starts each game under `reaper SteamLaunch AppId=N`; the others
/// wrap theirs in a process of their own.
fn launches_games(process: &Process) -> bool {
    match process.name.as_str() {
        "reaper" => process.command.contains("SteamLaunch"),
        "gamescope" | "lutris-wrapper" | "gamemoderun" => true,
        // A launcher's own window has it as the program, not the parent.
        "prismlauncher" | "minecraft-launc" | "heroic" => true,
        _ => false,
    }
}

/// What started `pid`, nearest first, up to a depth no launcher reaches.
fn ancestors(pid: u32) -> impl Iterator<Item = Process> {
    let parent = |pid: u32| -> Option<u32> {
        let stat = read_proc(pid, "stat")?;
        // The name, in brackets, may have any character in it.
        let after = &stat[stat.rfind(')')? + 1..];
        after.split_whitespace().nth(1)?.parse().ok()
    };
    std::iter::successors(parent(pid), move |pid| parent(*pid))
        .take_while(|pid| *pid > 1)
        .take(32)
        .filter_map(|pid| {
            Some(Process {
                name: read_proc(pid, "comm")?.trim_end().to_owned(),
                command: read_proc(pid, "cmdline")?.replace('\0', " "),
            })
        })
}

fn read_proc(pid: u32, file: &str) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(format!("/proc/{pid}/{file}"))
        .ok()?
        .take(8192)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(class: &str, title: &str) -> Window {
        Window {
            class: class.to_owned(),
            title: title.to_owned(),
            pid: None,
        }
    }

    #[test]
    fn a_launchers_window_names_tell_a_game() {
        for class in [
            "steam_app_945360",
            "Minecraft 1.21.1",
            "gamescope",
            "Game.exe",
        ] {
            assert!(is_game(&window(class, "")), "{class}");
        }
        for class in ["steam", "kitty", "firefox", "yapfast", ""] {
            assert!(!is_game(&window(class, "")), "{class}");
        }
    }

    #[test]
    fn only_steams_reaper_with_a_game_is_a_launcher() {
        let process = |name: &str, command: &str| Process {
            name: name.to_owned(),
            command: command.to_owned(),
        };
        assert!(launches_games(&process(
            "reaper",
            "/steam/reaper SteamLaunch AppId=1030300 -- game"
        )));
        assert!(!launches_games(&process("reaper", "/usr/bin/reaper")));
        assert!(!launches_games(&process("bash", "bash SteamLaunch")));
    }

    #[test]
    fn a_process_has_what_started_it() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let own = read_proc(std::process::id(), "comm").unwrap();
        let first = ancestors(child.id()).next().map(|parent| parent.name);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(first.as_deref(), Some(own.trim_end()));
    }

    #[test]
    fn hyprlands_active_window_may_be_on_another_workspace() {
        let monitors = serde_json::json!([
            { "activeWorkspace": { "id": 3 }, "specialWorkspace": { "id": 0 } },
            { "activeWorkspace": { "id": 7 }, "specialWorkspace": { "id": -98 } },
        ]);
        let on = |id: i32| {
            let window = serde_json::json!({ "workspace": { "id": id }, "pinned": false });
            on_a_monitor(&window, &monitors)
        };
        assert!(on(3) && on(7) && on(-98));
        assert!(!on(2));
    }

    #[test]
    fn each_window_in_front_is_told_once() {
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = told.clone();
        let mut teller = Teller {
            said: Box::new(move |front| sink.lock().unwrap().push(front)),
            last: None,
        };
        teller.tell(Some(window("steam_app_1", "One")));
        teller.tell(Some(window("steam_app_1", "One")));
        teller.tell(None);
        teller.tell(None);
        teller.unknown();
        teller.unknown();
        let told = told.lock().unwrap();
        assert_eq!(told.len(), 3);
        let game = told[0].as_ref().unwrap();
        assert!(game.game && game.name == "One" && game.id == "steam_app_1");
        assert!(!told[1].as_ref().unwrap().game);
        assert!(told[2].is_none());
    }
}
