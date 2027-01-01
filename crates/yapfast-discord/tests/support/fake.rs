use super::WAIT;
use tokio::time::timeout;
use yapfast_discord::{client, token};

/// The fake Discord, started afresh for each test, so no test sees what
/// another left. The first in a process lets the fake pick a free port and
/// points Yapfast at it; the rest take turns on that port, as `cargo test`
/// runs them. `cargo nextest` runs each test in a process of its own, so
/// there each test has a port of its own and they run side by side.
pub struct Fake<T = ()> {
    process: std::process::Child,
    _setup: T,
    _turn: tokio::sync::MutexGuard<'static, ()>,
}

impl<T> Drop for Fake<T> {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl<T> Fake<T> {
    /// Keep any test-specific resources alive until the fake stops, under the same lock.
    pub async fn start(
        name: &str,
        args: &[&str],
        setup: impl FnOnce() -> T,
    ) -> (Self, &'static str) {
        static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        static PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
        let turn = TURN.lock().await;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let log =
            std::fs::File::create(root.join(format!("target/fake-discord-{name}.log"))).unwrap();
        let port = PORT.get().copied().unwrap_or(0).to_string();
        let setup = setup();
        let mut process = std::process::Command::new("bun")
            .args(["testing/fake_discord.ts", "--port", &port])
            .args(args)
            .current_dir(&root)
            .stdout(log.try_clone().unwrap())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("could not start bun testing/fake_discord.ts");
        // The fake says where it listens once it does; the rest of what it
        // says goes to the log.
        let said = process.stderr.take().unwrap();
        let (listening, address) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            use std::io::{BufRead, Write};
            let mut log = log;
            let mut listening = Some(listening);
            for line in std::io::BufReader::new(said).lines().map_while(Result::ok) {
                let found = line
                    .strip_prefix("fake Discord on ")
                    .and_then(|rest| rest.split_whitespace().next());
                if let Some(found) = found
                    && let Some(listening) = listening.take()
                {
                    let _ = listening.send(found.to_owned());
                }
                let _ = writeln!(log, "{line}");
            }
        });
        let fake = Fake {
            process,
            _setup: setup,
            _turn: turn,
        };
        let address = timeout(WAIT, address)
            .await
            .expect("the fake Discord didn't start")
            .unwrap_or_else(|_| {
                panic!("the fake Discord exited; see target/fake-discord-{name}.log")
            });
        if PORT.get().is_none() {
            PORT.set(address.rsplit(':').next().unwrap().parse().unwrap())
                .unwrap();
            // SAFETY: the first test of the process sets this, holding the
            // turn, before anything reads it.
            unsafe { std::env::set_var("YAPFAST_DISCORD_TEST_SERVER", &address) };
        }
        let server = client::test_server().unwrap();
        assert_eq!(
            server, address,
            "the test server was read before the fake started"
        );
        // A test that refreshed the login, or failed, may have left another.
        token::store(client::TEST_TOKEN).unwrap();
        (fake, server)
    }
}
