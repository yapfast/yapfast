//! Yapfast's Discord service against testing/fake_discord.ts, which each
//! test starts afresh with bun. `scripts/test-fake-discord [FILTER]` runs
//! them, side by side under cargo nextest.
//!
//! Each area's tests are in its file beside this one, which holds what they
//! share: the fake a test starts ([`Fixture`]) and the waits on it.

use std::{sync::Arc, time::Duration};

use tokio::time::timeout;
use yapfast_discord::{
    api::{Api, Span},
    client,
    member_list::{ListedMember, Presence},
    message::{Reply, Shown},
    notifications::{Change, Level},
    ready::{Access, Deletes, PRIVATE},
    remote_auth::{self, Step},
    rtp::Codec,
    search::Sort,
    service::{Discord, Live, Searched, Snapshot, Status},
    settings::{self, CustomStatus},
    stream,
    stream_connection::{Frame, Link, SEND_CODEC, Sound, StreamReceiver, StreamSender},
    token,
    voice::{Call, Listener},
};

mod account;
mod calls;
mod direct_messages;
mod expressions;
mod links;
mod messages;
mod network;
mod profiles;
mod servers;
mod threads;
mod voice_channels;

#[path = "../support/mod.rs"]
mod support;

use support::{WAIT, control, live_where, snapshot_where};

/// A call's audio, unheard.
struct Quiet;

impl Listener for Quiet {
    fn tick(&self, _: &[(u64, &[i16])]) {}
    fn disconnected(&self, reason: &str) {
        panic!("voice disconnected: {reason}");
    }
}

/// Waits until `check` holds, polling the fake.
async fn until(what: &str, mut check: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !check() {
        assert!(started.elapsed() < WAIT, "timed out waiting until {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Posts `body` to one of the fake's controls.
fn post_control(server: &str, path: &str, body: &str) {
    control(server, "POST", path, body);
}

/// The presence Alice's session last sent the fake. Against it, Yapfast
/// holds presence updates back for 300 ms rather than Discord's 20 seconds,
/// and looks for games every half second rather than 15.
async fn presence_where(server: &str, check: impl Fn(&serde_json::Value) -> bool) {
    timeout(WAIT + Duration::from_secs(40), async {
        loop {
            let presence = serde_json::from_str(&control(server, "GET", "/_control/presence", ""))
                .unwrap_or_default();
            if check(&presence) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("timed out waiting for the presence");
}

#[test]
#[ignore = "child process of the fake Discord presence test"]
fn waits_as_detected_game() {
    std::env::var_os("YAPFAST_TEST_DETECTED_GAME").expect("test harness only");
    use std::io::Read;
    let _ = std::io::stdin().read_exact(&mut [0_u8]);
}

/// Directories of a test's own for Rich Presence's socket, the game list
/// and Steam, which turn both on against the fake while it runs.
struct Games {
    _directory: tempfile::TempDir,
}

impl Games {
    const VARIABLES: [&str; 3] = [
        "YAPFAST_DISCORD_RPC_DIR",
        "YAPFAST_DISCORD_GAMES_CACHE",
        "YAPFAST_STEAM_DIR",
    ];

    fn new() -> Games {
        // As short a path as a socket's may be, which must stay under 108
        // bytes: /tmp, and on Windows the system's temporary directory, the
        // shortest there is.
        #[cfg(not(windows))]
        let base = std::path::PathBuf::from("/tmp");
        #[cfg(windows)]
        let base = std::env::temp_dir();
        let directory = tempfile::Builder::new()
            .prefix("yapfast-rpc")
            .tempdir_in(base)
            .unwrap();
        let paths = [
            directory.path().to_owned(),
            directory.path().join("games.json"),
            directory.path().join("steam"),
        ];
        for (variable, path) in Self::VARIABLES.into_iter().zip(paths) {
            // SAFETY: the test holds the turn, and its session, which
            // reads these, hasn't started.
            unsafe { std::env::set_var(variable, path) };
        }
        Games {
            _directory: directory,
        }
    }
}

impl Drop for Games {
    fn drop(&mut self) {
        for variable in Self::VARIABLES {
            // SAFETY: the test still holds the turn.
            unsafe { std::env::remove_var(variable) };
        }
    }
}

/// A test's fake Discord and Alice's session on it, once READY and its
/// voice states have arrived.
struct Fixture {
    _fake: support::Fake<Option<Games>>,
    discord: Discord,
    server: &'static str,
    snapshot: Arc<Snapshot>,
    guild: String,
    general: String,
    lounge: String,
    bob: String,
}

impl Fixture {
    /// Starts the fake for the test `name`, logging to
    /// target/fake-discord-`name`.log, and Alice's session on it.
    async fn start(name: &str) -> Fixture {
        Self::open(name, false, 0).await
    }

    /// The same, with Rich Presence and game detection on.
    async fn start_with_games(name: &str) -> Fixture {
        Self::open(name, true, 0).await
    }

    /// Starts the fake for the test `name` with arguments of its own, such
    /// as `--folders` and `--servers 7`.
    async fn start_with(name: &str, args: &[&str]) -> Fixture {
        Self::open_with(name, false, 0, args).await
    }

    async fn open(name: &str, games: bool, members: usize) -> Fixture {
        Self::open_with(name, games, members, &[]).await
    }

    async fn open_with(name: &str, games: bool, members: usize, extra: &[&str]) -> Fixture {
        let members = members.to_string();
        let mut args = vec!["--members", &members];
        args.extend_from_slice(extra);
        let (fake, server) = support::Fake::start(name, &args, || games.then(Games::new)).await;
        let token = token::load().unwrap();
        let discord = Discord::start(token).unwrap();
        let snapshot = snapshot_where(&discord, |snapshot| {
            snapshot.status == Status::Online && !snapshot.voice.is_empty()
        })
        .await;
        let shown = &snapshot.servers[0];
        let guild = shown.id.clone();
        let general = shown.text_channels().next().unwrap().id.clone();
        let lounge = shown.voice_channels[0].id.clone();
        let bob = snapshot.voice[&lounge][0].user_id.clone();
        Fixture {
            _fake: fake,
            guild,
            general,
            lounge,
            bob,
            discord,
            server,
            snapshot,
        }
    }
}

/// A plain send, as the composer makes it, with `nonce` and `reply`.
fn sending<'a>(nonce: &'a str, reply: Option<&'a str>) -> yapfast_discord::api::Sending<'a> {
    yapfast_discord::api::Sending {
        nonce,
        reply,
        ping_reply: true,
        silent: false,
    }
}
