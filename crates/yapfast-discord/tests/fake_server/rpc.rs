//! What apps do over RPC once Alice authorized them.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use futures_util::{FutureExt, StreamExt, future::BoxFuture, stream::BoxStream};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::watch,
};
use yapfast_discord::{
    oauth,
    rpc_client::{
        Application, Ask, Connection, DEFAULT_DEVICE, Device, Devices, Person, Settings, Voice,
    },
};

use super::*;

/// Alien App, which the fake lets Alice authorize.
const APP: &str = "157730590492196864";

/// The window an app controls: it does what it's asked at once, and notes it.
struct Window {
    discord: std::sync::OnceLock<Discord>,
    voice: watch::Sender<Voice>,
    person: Mutex<Person>,
    asked: Mutex<Vec<Ask>>,
    /// How often its devices were listed.
    listed: AtomicU32,
    /// The same as it was last asked to change the voice settings.
    listed_before: AtomicU32,
    /// Listing the devices waits while this holds.
    devices_held: watch::Sender<bool>,
    /// No microphone opens, so an unmute doesn't take.
    no_microphone: AtomicBool,
    /// The call takes mutes only once [`Self::release_mute`] says, the last
    /// one asked for.
    mute_held: AtomicBool,
    held_mute: Mutex<Option<bool>>,
}

impl Window {
    fn open(discord: &Discord) -> Arc<Self> {
        let window = Arc::new(Self {
            discord: std::sync::OnceLock::new(),
            voice: watch::Sender::new(Voice {
                settings: Settings {
                    microphone_volume: 100.0,
                    // Past what Discord's own sliders give.
                    speaker_volume: 300.0,
                    threshold: -60.0,
                    echo_cancellation: true,
                    ..Default::default()
                },
                ..Default::default()
            }),
            person: Mutex::new(Person {
                volume: 100.0,
                muted: false,
                pan: [1.0; 2],
            }),
            asked: Mutex::default(),
            listed: AtomicU32::default(),
            listed_before: AtomicU32::default(),
            devices_held: watch::Sender::new(false),
            no_microphone: AtomicBool::default(),
            mute_held: AtomicBool::default(),
            held_mute: Mutex::default(),
        });
        let _ = window.discord.set(discord.clone());
        discord.serve_rpc(window.clone());
        window
    }

    fn last(&self) -> Option<Ask> {
        self.asked.lock().unwrap().last().cloned()
    }

    fn release_mute(&self) {
        self.mute_held.store(false, Ordering::Relaxed);
        if let Some(muted) = self.held_mute.lock().unwrap().take() {
            self.voice.send_modify(|voice| voice.settings.muted = muted);
        }
    }

    fn join(&self, guild: &str, channel: &str) {
        self.voice.send_modify(|voice| {
            voice.in_call = true;
            voice.channel = Some((guild.into(), channel.into()));
            voice.connection = Connection::Connected;
            voice.host = Some("voice.example".into());
        });
    }
}

impl Application for Window {
    fn voice(&self) -> Voice {
        self.voice.borrow().clone()
    }

    fn person(&self, _: &str) -> Person {
        *self.person.lock().unwrap()
    }

    fn pings(&self) -> Vec<u16> {
        vec![20, 40]
    }

    fn devices(&self) -> BoxFuture<'static, Devices> {
        self.listed.fetch_add(1, Ordering::Relaxed);
        let mut held = self.devices_held.subscribe();
        async move {
            while *held.borrow_and_update() {
                held.changed().await.unwrap();
            }
            Devices {
                microphones: vec![Device {
                    id: "mic".into(),
                    name: "Microphone".into(),
                }],
                speakers: vec![],
            }
        }
        .boxed()
    }

    fn changes(&self) -> BoxStream<'static, ()> {
        futures_util::stream::unfold(self.voice.subscribe(), |mut voice| async move {
            voice.changed().await.ok()?;
            Some(((), voice))
        })
        .boxed()
    }

    fn authorize(&self, query: String) -> BoxFuture<'static, Result<String, String>> {
        let discord = self.discord.get().unwrap().clone();
        async move {
            let request = oauth::Request::parse(&query).unwrap();
            let location = discord.authorize_oauth(&request, None).await.unwrap();
            oauth::code(&location).ok_or_else(|| "no code".to_owned())
        }
        .boxed()
    }

    fn ask(&self, ask: Ask) -> BoxFuture<'static, Result<(), String>> {
        let listed = self.listed.load(Ordering::Relaxed);
        match &ask {
            Ask::Join { guild, channel, .. } => self.join(guild, channel),
            Ask::Leave => {
                self.voice.send_modify(|voice| {
                    voice.in_call = false;
                    voice.channel = None;
                    voice.connection = Connection::Disconnected;
                });
            }
            Ask::Voice { change, .. } => self.voice.send_modify(|voice| {
                self.listed_before.store(listed, Ordering::Relaxed);
                if let Some(muted) = change.muted
                    && (muted || !self.no_microphone.load(Ordering::Relaxed))
                {
                    if self.mute_held.load(Ordering::Relaxed) {
                        *self.held_mute.lock().unwrap() = Some(muted);
                    } else {
                        voice.settings.muted = muted;
                    }
                }
                if let Some(id) = &change.microphone {
                    voice.settings.microphone = (id != DEFAULT_DEVICE).then(|| id.clone());
                }
                if let Some(volume) = change.microphone_volume {
                    voice.settings.microphone_volume = volume.into();
                }
            }),
            Ask::Person { volume, muted, .. } => {
                let mut person = self.person.lock().unwrap();
                person.volume = volume.map_or(person.volume, f32::from);
                person.muted = muted.unwrap_or(person.muted);
            }
            _ => {}
        }
        self.asked.lock().unwrap().push(ask);
        async { Ok(()) }.boxed()
    }
}

struct App {
    stream: UnixStream,
    /// Events that came while an answer was awaited.
    events: Vec<Value>,
}

impl App {
    async fn connect() -> Self {
        let directory = std::env::var_os("YAPFAST_DISCORD_RPC_DIR").unwrap();
        let path = std::path::Path::new(&directory).join("discord-ipc-0");
        until("the RPC socket is there", || path.exists()).await;
        let mut app = Self {
            stream: UnixStream::connect(path).await.unwrap(),
            events: vec![],
        };
        app.send(0, json!({"v": 1, "client_id": APP})).await;
        let ready = app.receive().await;
        assert_eq!(ready["evt"], "READY");
        assert_eq!(ready["data"]["user"]["username"], "alice");
        app
    }

    async fn send(&mut self, opcode: u32, value: Value) {
        let payload = value.to_string();
        self.stream.write_u32_le(opcode).await.unwrap();
        self.stream
            .write_u32_le(payload.len() as u32)
            .await
            .unwrap();
        self.stream.write_all(payload.as_bytes()).await.unwrap();
    }

    async fn frame(&mut self) -> (u32, Value) {
        timeout(WAIT, async {
            let opcode = self.stream.read_u32_le().await.unwrap();
            let size = self.stream.read_u32_le().await.unwrap();
            let mut payload = vec![0; size as usize];
            self.stream.read_exact(&mut payload).await.unwrap();
            (opcode, serde_json::from_slice(&payload).unwrap())
        })
        .await
        .expect("the app hears from Yapfast")
    }

    /// Yapfast ends the connection as the app's token no longer holds.
    async fn ended(&mut self) {
        self.closed(4003).await;
    }

    /// Yapfast ends the connection with `code`.
    async fn closed(&mut self, code: u64) {
        loop {
            let (opcode, value) = self.frame().await;
            if opcode == 2 {
                assert_eq!(value["code"], code, "{value}");
                return;
            }
        }
    }

    async fn receive(&mut self) -> Value {
        let (opcode, value) = self.frame().await;
        assert_eq!(opcode, 1, "{value}");
        value
    }

    async fn ask(&mut self, packet: Value) -> Value {
        self.send(1, packet.clone()).await;
        loop {
            let answer = self.receive().await;
            if answer["cmd"] == "DISPATCH" {
                self.events.push(answer);
                continue;
            }
            assert_eq!(answer["cmd"], packet["cmd"]);
            assert_eq!(answer["nonce"], packet["nonce"]);
            return answer;
        }
    }

    /// The data of a command's answer.
    async fn command(&mut self, cmd: &str, args: Value) -> Value {
        let answer = self
            .ask(json!({"cmd": cmd, "nonce": cmd, "args": args}))
            .await;
        assert!(answer["evt"].is_null(), "{answer}");
        answer["data"].clone()
    }

    async fn refused(&mut self, cmd: &str, args: Value) -> u64 {
        let answer = self
            .ask(json!({"cmd": cmd, "nonce": cmd, "args": args}))
            .await;
        assert_eq!(answer["evt"], "ERROR", "{answer}");
        answer["data"]["code"].as_u64().unwrap()
    }

    async fn subscribe(&mut self, evt: &str, args: Value) -> Value {
        self.ask(json!({"cmd": "SUBSCRIBE", "nonce": evt, "evt": evt, "args": args}))
            .await
    }

    async fn event(&mut self, evt: &str) -> Value {
        loop {
            if let Some(at) = self.events.iter().position(|event| event["evt"] == evt) {
                return self.events.remove(at)["data"].clone();
            }
            let event = self.receive().await;
            assert_eq!(event["cmd"], "DISPATCH", "{event}");
            self.events.push(event);
        }
    }

    async fn authenticate(&mut self, token: &str) -> Value {
        self.command("AUTHENTICATE", json!({"access_token": token}))
            .await
    }
}

/// How often the fake was asked whose a token is, and how many of those
/// requests wait.
fn token_requests(server: &str) -> Value {
    serde_json::from_str(&control(server, "GET", "/_control/oauth-me", "")).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_does_only_what_its_token_allows() {
    let Fixture {
        _fake,
        discord,
        server,
        guild,
        lounge,
        bob,
        ..
    } = Fixture::start_with_games("an_app_over_rpc_does_only_what_its_token_allows").await;
    let window = Window::open(&discord);
    let mut app = App::connect().await;
    for cmd in ["GET_GUILDS", "GET_VOICE_SETTINGS", "SET_VOICE_SETTINGS"] {
        assert_eq!(app.refused(cmd, json!({"mute": true})).await, 4006, "{cmd}");
    }
    assert!(window.last().is_none());
    assert_eq!(app.refused("OVERLAY", json!({})).await, 4002);
    let voice = app
        .subscribe("SPEAKING_START", json!({"channel_id": lounge}))
        .await;
    assert_eq!(voice["data"]["code"], 4006);
    // What games subscribe to without a token.
    let join = app.subscribe("ACTIVITY_JOIN", json!({})).await;
    assert_eq!(join["data"], json!({"evt": "ACTIVITY_JOIN"}));

    let scopes = json!(["rpc", "identify"]);
    let other = json!({"client_id": "42", "scopes": scopes});
    assert_eq!(app.refused("AUTHORIZE", other).await, 4007);
    let unknown = json!({"client_id": APP, "scopes": ["rpc", "everything"]});
    assert_eq!(app.refused("AUTHORIZE", unknown).await, 4000);
    let code = app
        .command("AUTHORIZE", json!({"client_id": APP, "scopes": scopes}))
        .await;
    assert_eq!(code["code"], "fake-auth-code");
    let authorized: Value = serde_json::from_str(&control(
        server,
        "GET",
        "/_control/oauth-authorizations",
        "",
    ))
    .unwrap();
    assert_eq!(authorized[0]["scope"], "rpc identify");

    for wrong in ["not-a-token", "not\na token", "fake-bob-token"] {
        let args = json!({"access_token": wrong});
        assert_eq!(app.refused("AUTHENTICATE", args).await, 4009, "{wrong}");
    }
    // Discord refusing an app's token leaves Alice's login alone.
    assert_eq!(discord.snapshots().borrow().status, Status::Online);
    discord.connected_apps().await.unwrap();

    let authenticated = app.authenticate("fake-voice-token").await;
    assert_eq!(authenticated["application"]["name"], "Alien App");
    assert_eq!(authenticated["access_token"], "fake-voice-token");
    let settings = app.command("GET_VOICE_SETTINGS", json!({})).await;
    assert_eq!(settings["input"]["device_id"], "default");
    assert_eq!(settings["input"]["available_devices"][1]["id"], "mic");
    assert_eq!(
        app.refused("SET_VOICE_SETTINGS", json!({"mute": true}))
            .await,
        4006
    );
    assert_eq!(
        app.refused("GET_GUILD", json!({"guild_id": guild})).await,
        4006
    );
    assert!(window.last().is_none());

    // A token that doesn't say whose it is does only what Alice allowed the
    // app herself: here `rpc`, until she allows `guilds` too.
    let unnamed = app.authenticate("fake-guilds-token").await;
    assert_eq!(unnamed["scopes"], json!(["rpc"]));
    assert_eq!(unnamed["user"]["username"], "alice");
    // Deauthorizing the app ends its connection.
    app.authenticate("fake-voice-token").await;
    for authorized in discord.connected_apps().await.unwrap().1 {
        discord.deauthorize(&authorized.id).await.unwrap();
    }
    app.ended().await;
    let mut app = App::connect().await;
    let args = json!({"access_token": "fake-guilds-token"});
    assert_eq!(app.refused("AUTHENTICATE", args).await, 4009);
    let guilds =
        json!({"client_id": APP, "scopes": ["guilds"], "redirect_uri": "https://alien.example/"});
    app.command("AUTHORIZE", guilds).await;
    // Knowing the servers isn't reading the DMs.
    app.authenticate("fake-guilds-token").await;
    app.command("GET_CHANNEL", json!({"channel_id": lounge}))
        .await;
    let dm = json!({"channel_id": discord.open_dm(&bob).await.unwrap()});
    assert_eq!(app.refused("GET_CHANNEL", dm.clone()).await, 4006);
    app.authenticate("fake-dms-token").await;
    app.command("GET_CHANNEL", dm.clone()).await;

    app.authenticate("fake-rpc-token").await;
    app.command("GET_CHANNEL", dm).await;
    // Taking its token back ends its connection.
    post_control(server, "/_control/rpc-revoke", "");
    app.ended().await;

    // So does its token running out,
    let mut app = App::connect().await;
    app.authenticate("fake-brief-token").await;
    app.command("GET_GUILDS", json!({})).await;
    app.ended().await;

    // and one taken back while Yapfast was offline.
    let mut app = App::connect().await;
    app.authenticate("fake-voice-token").await;
    post_control(server, "/_control/rpc-revoke?token=fake-voice-token", "");
    app.command("GET_VOICE_SETTINGS", json!({})).await;
    post_control(server, "/_control/gateway-reconnect?fresh", "");
    app.ended().await;

    // However many wrong tokens an app sends, Alice's own requests go on.
    snapshot_where(&discord, |snapshot| snapshot.status == Status::Online).await;
    let mut app = App::connect().await;
    let wrong = json!({"access_token": "not-a-token"});
    let mut asked = 0;
    while app.refused("AUTHENTICATE", wrong.clone()).await == 4009 {
        asked += 1;
        assert!(asked < 100, "Discord is asked about each");
    }
    assert_eq!(app.refused("AUTHENTICATE", wrong).await, 5011);
    discord.connected_apps().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_waits_while_its_token_is_checked_again() {
    let Fixture {
        _fake,
        discord,
        server,
        ..
    } = Fixture::start_with_games("an_app_over_rpc_waits_while_its_token_is_checked_again").await;
    let window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-voice-token").await;
    let subscribed = app.subscribe("VOICE_SETTINGS_UPDATE", json!({})).await;
    assert_eq!(subscribed["data"], json!({"evt": "VOICE_SETTINGS_UPDATE"}));
    // Another program fills what may be checked with wrong tokens.
    let mut other = App::connect().await;
    let wrong = json!({"access_token": "not-a-token"});
    let mut asked = 0;
    while other.refused("AUTHENTICATE", wrong.clone()).await == 4009 {
        asked += 1;
        assert!(asked < 100, "Discord is asked about each");
    }

    // While Discord is asked again, what needs a scope waits.
    post_control(server, "/_control/oauth-me?hold", "");
    post_control(server, "/_control/gateway-reconnect?fresh", "");
    until("Discord is asked about the token again", || {
        token_requests(server)["waiting"] == 1
    })
    .await;
    assert_eq!(app.refused("GET_VOICE_SETTINGS", json!({})).await, 1001);
    window
        .voice
        .send_modify(|voice| voice.settings.deafened = true);
    let join = app.subscribe("ACTIVITY_JOIN", json!({})).await;
    assert_eq!(join["data"], json!({"evt": "ACTIVITY_JOIN"}));
    assert!(app.events.is_empty(), "{:?}", app.events);
    post_control(server, "/_control/oauth-me", "");
    assert_eq!(app.event("VOICE_SETTINGS_UPDATE").await["deaf"], true);
    app.command("GET_VOICE_SETTINGS", json!({})).await;

    // When Discord doesn't answer, it's asked again soon.
    post_control(server, "/_control/oauth-me?fail", "");
    let before = token_requests(server)["asked"].as_u64().unwrap();
    post_control(server, "/_control/gateway-reconnect?fresh", "");
    until("Discord fails to answer", || {
        token_requests(server)["asked"].as_u64().unwrap() > before
    })
    .await;
    window
        .voice
        .send_modify(|voice| voice.settings.deafened = false);
    post_control(server, "/_control/oauth-me", "");
    assert_eq!(app.event("VOICE_SETTINGS_UPDATE").await["deaf"], false);

    // And a token taken back still ends the app.
    post_control(server, "/_control/rpc-revoke?token=fake-voice-token", "");
    post_control(server, "/_control/gateway-reconnect?fresh", "");
    app.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_with_a_token_that_names_no_one_ends_with_alices_authorization() {
    let Fixture {
        _fake,
        discord,
        server,
        ..
    } = Fixture::start_with_games(
        "an_app_over_rpc_with_a_token_that_names_no_one_ends_with_alices_authorization",
    )
    .await;
    let _window = Window::open(&discord);
    let mut app = App::connect().await;
    app.command("AUTHORIZE", json!({"client_id": APP, "scopes": ["rpc"]}))
        .await;
    // Bob's, but Discord doesn't say so: a program Alice didn't authorize
    // just now can't use it.
    let stranger = json!({"access_token": "fake-stranger-token"});
    let mut other = App::connect().await;
    assert_eq!(other.refused("AUTHENTICATE", stranger).await, 4009);
    let stranger = app.authenticate("fake-stranger-token").await;
    assert_eq!(stranger["scopes"], json!(["rpc"]));
    app.command("GET_GUILDS", json!({})).await;
    // Discord names Alice's own token, and not the application.
    post_control(server, "/_control/rpc-revoke?app&revoke", "");
    app.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_does_nothing_more_once_its_token_turns_out_taken_back() {
    let Fixture {
        _fake,
        discord,
        server,
        lounge,
        ..
    } = Fixture::start_with_games(
        "an_app_over_rpc_does_nothing_more_once_its_token_turns_out_taken_back",
    )
    .await;
    let window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;
    let lounge_hidden = |hidden: bool| {
        let lounge = lounge.clone();
        move |snapshot: &Snapshot| {
            snapshot.servers[0]
                .channel(&lounge)
                .is_none_or(|channel| channel.marks.access == Access::Hidden)
                == hidden
        }
    };
    post_control(server, "/_control/hide-from-alice", &lounge);
    snapshot_where(&discord, lounge_hidden(true)).await;
    // A join that waits for its channel,
    let join = json!({"channel_id": lounge, "timeout": 10});
    app.send(
        1,
        json!({"cmd": "SELECT_VOICE_CHANNEL", "nonce": "join", "args": join}),
    )
    .await;
    app.command("GET_GUILDS", json!({})).await;
    // which comes while Discord is asked about the token again,
    post_control(server, "/_control/oauth-me?hold", "");
    post_control(server, "/_control/rpc-revoke?token=fake-rpc-token", "");
    post_control(server, "/_control/gateway-reconnect?fresh", "");
    until("Discord is asked about the token again", || {
        token_requests(server)["waiting"] == 1
    })
    .await;
    post_control(server, "/_control/hide-from-alice", "");
    snapshot_where(&discord, lounge_hidden(false)).await;
    // doesn't happen once Discord says the token was taken back.
    post_control(server, "/_control/oauth-me", "");
    app.ended().await;
    assert!(
        !window
            .asked
            .lock()
            .unwrap()
            .iter()
            .any(|ask| matches!(ask, Ask::Join { .. })),
        "{:?}",
        window.asked
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_hears_what_a_new_session_brought_once_its_token_holds() {
    let Fixture {
        _fake,
        discord,
        server,
        snapshot,
        lounge,
        bob,
        ..
    } = Fixture::start_with_games(
        "an_app_over_rpc_hears_what_a_new_session_brought_once_its_token_holds",
    )
    .await;
    let _window = Window::open(&discord);
    let carol = snapshot.voice[&lounge]
        .iter()
        .find(|member| member.name == "Carol")
        .unwrap()
        .user_id
        .clone();
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;
    let subscribed = app.subscribe("RELATIONSHIP_UPDATE", json!({})).await;
    assert_eq!(subscribed["data"], json!({"evt": "RELATIONSHIP_UPDATE"}));

    // Bob ends the friendship while Yapfast is offline: the app hears of it
    // once Discord says the token holds.
    post_control(server, "/_control/oauth-me?hold", "");
    post_control(
        server,
        &format!("/_control/gateway-reconnect?fresh&unfriend={bob}"),
        "",
    );
    until("Discord is asked about the token again", || {
        token_requests(server)["waiting"] == 1
    })
    .await;
    let join = app.subscribe("ACTIVITY_JOIN", json!({})).await;
    assert_eq!(join["data"], json!({"evt": "ACTIVITY_JOIN"}));
    assert!(app.events.is_empty(), "{:?}", app.events);
    post_control(server, "/_control/oauth-me", "");
    loop {
        let changed = app.event("RELATIONSHIP_UPDATE").await;
        if changed["user"]["id"] == bob.as_str() && changed["type"] == 0 {
            break;
        }
    }

    // Carol does too, and the token turns out taken back: the app never
    // hears of it.
    post_control(server, "/_control/oauth-me?hold", "");
    post_control(server, "/_control/rpc-revoke?token=fake-rpc-token", "");
    post_control(
        server,
        &format!("/_control/gateway-reconnect?fresh&unfriend={carol}"),
        "",
    );
    until("Discord is asked about the token again", || {
        token_requests(server)["waiting"] == 1
    })
    .await;
    post_control(server, "/_control/oauth-me", "");
    loop {
        let (opcode, frame) = app.frame().await;
        if opcode == 2 {
            assert_eq!(frame["code"], 4003, "{frame}");
            break;
        }
        // Her status, as a friend still, may be on its way from before.
        assert!(
            frame["evt"] != "RELATIONSHIP_UPDATE" || frame["data"]["type"] == 1,
            "{frame}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_with_a_token_that_names_no_one_gets_only_what_was_approved_on_it() {
    let Fixture {
        _fake,
        discord,
        server,
        ..
    } = Fixture::start_with_games(
        "an_app_over_rpc_with_a_token_that_names_no_one_gets_only_what_was_approved_on_it",
    )
    .await;
    let _window = Window::open(&discord);
    let rpc = json!({"client_id": APP, "scopes": ["rpc"]});
    let guilds =
        json!({"client_id": APP, "scopes": ["guilds"], "redirect_uri": "https://alien.example/"});
    let mut app = App::connect().await;
    app.command("AUTHORIZE", rpc).await;
    // Alice's authorization has both scopes by now, but she approved only
    // one of them here.
    let mut other = App::connect().await;
    other.command("AUTHORIZE", guilds.clone()).await;
    let unnamed = other.authenticate("fake-guilds-token").await;
    assert_eq!(unnamed["scopes"], json!(["guilds"]));
    app.command("AUTHORIZE", guilds).await;
    let unnamed = app.authenticate("fake-guilds-token").await;
    assert_eq!(unnamed["scopes"], json!(["guilds", "rpc"]));
    // A scope Discord took back meanwhile ends the connection.
    post_control(server, "/_control/rpc-scopes", "rpc");
    post_control(server, "/_control/gateway-reconnect?fresh", "");
    app.ended().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_that_authenticates_once_the_account_stopped_ends() {
    let Fixture {
        _fake,
        discord,
        server,
        ..
    } = Fixture::start_with_games(
        "an_app_over_rpc_that_authenticates_once_the_account_stopped_ends",
    )
    .await;
    let _window = Window::open(&discord);
    let mut app = App::connect().await;
    let subscribed = app.subscribe("CURRENT_USER_UPDATE", json!({})).await;
    assert_eq!(subscribed["data"], json!({"evt": "CURRENT_USER_UPDATE"}));
    post_control(server, "/_control/reject-login", "");
    until("the account stops", || {
        matches!(discord.snapshots().borrow().status, Status::Stopped { .. })
    })
    .await;
    app.send(
        1,
        json!({"cmd": "AUTHENTICATE", "nonce": "late", "args": {"access_token": "fake-rpc-token"}}),
    )
    .await;
    app.closed(1000).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_ends_when_the_account_stops() {
    let Fixture {
        _fake,
        discord,
        server,
        ..
    } = Fixture::start_with_games("an_app_over_rpc_ends_when_the_account_stops").await;
    let window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;
    app.command("SET_CERTIFIED_DEVICES", json!({"devices": []}))
        .await;
    post_control(server, "/_control/reject-login", "");
    app.closed(1000).await;
    until("the window hears that Yapfast ended the app", || {
        matches!(window.last(), Some(Ask::Gone { ended: true, .. }))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_hears_nothing_more_of_a_channel_alice_no_longer_sees() {
    let Fixture {
        _fake,
        discord,
        server,
        snapshot,
        guild,
        general,
        lounge,
        bob,
    } = Fixture::start_with_games(
        "an_app_over_rpc_hears_nothing_more_of_a_channel_alice_no_longer_sees",
    )
    .await;
    let _window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;
    let create_room = snapshot.servers[0]
        .voice_channels
        .iter()
        .find(|channel| channel.name == "Create Room")
        .unwrap()
        .id
        .clone();
    let carol = snapshot.voice[&lounge]
        .iter()
        .find(|member| member.name == "Carol")
        .unwrap()
        .user_id
        .clone();
    let dm = discord.open_dm(&bob).await.unwrap();
    // A channel hidden while its messages load isn't told of.
    post_control(server, "/_control/slow", "3000");
    let in_general = json!({"channel_id": general});
    app.send(
        1,
        json!({"cmd": "GET_CHANNEL", "nonce": "hidden", "args": in_general}),
    )
    .await;
    until("the channel's messages load", || {
        control(server, "GET", "/_control/slow", "") != "0"
    })
    .await;
    post_control(server, "/_control/hide-from-alice", &general);
    snapshot_where(&discord, |snapshot| {
        snapshot.servers[0]
            .channel(&general)
            .is_none_or(|channel| channel.marks.access == Access::Hidden)
    })
    .await;
    let answer = app.receive().await;
    assert_eq!(answer["nonce"], "hidden", "{answer}");
    assert!(answer["data"].is_null(), "{answer}");
    post_control(server, "/_control/slow", "0");
    post_control(server, "/_control/hide-from-alice", "");
    snapshot_where(&discord, |snapshot| {
        snapshot.servers[0]
            .channel(&general)
            .is_some_and(|channel| channel.marks.access != Access::Hidden)
    })
    .await;
    for (evt, channel) in [
        ("VOICE_STATE_CREATE", &lounge),
        ("VOICE_STATE_UPDATE", &lounge),
        ("VOICE_STATE_DELETE", &lounge),
        ("VOICE_STATE_CREATE", &create_room),
        ("MESSAGE_CREATE", &general),
        ("MESSAGE_CREATE", &dm),
    ] {
        let answer = app.subscribe(evt, json!({"channel_id": channel})).await;
        assert_eq!(answer["data"], json!({"evt": evt}), "{answer}");
    }
    post_control(
        server,
        "/_control/hide-from-alice",
        &format!("{lounge},{general}"),
    );
    snapshot_where(&discord, |snapshot| {
        [&lounge, &general].into_iter().all(|id| {
            snapshot.servers[0]
                .channel(id)
                .is_none_or(|channel| channel.marks.access == Access::Hidden)
        })
    })
    .await;

    discord.server_mute(&guild, &bob, true).await.unwrap();
    discord
        .move_member(&guild, &carol, Some(&create_room))
        .await
        .unwrap();
    let joined = app.event("VOICE_STATE_CREATE").await;
    assert_eq!(joined["user"]["id"], carol.as_str());
    post_control(server, "/_control/mention", "");
    post_control(server, "/_control/join-request", "");
    let asked = app.event("MESSAGE_CREATE").await;
    assert_eq!(asked["channel_id"], dm.as_str());
    assert!(
        app.events.iter().all(|event| {
            let evt = event["evt"].as_str().unwrap();
            !evt.starts_with("VOICE_STATE") && evt != "MESSAGE_CREATE"
        }),
        "{:?}",
        app.events
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_hears_the_messages_of_a_large_server() {
    let Fixture {
        _fake,
        discord,
        server,
        ..
    } = Fixture::open_with(
        "an_app_over_rpc_hears_the_messages_of_a_large_server",
        true,
        0,
        &["--servers", "2"],
    )
    .await;
    let _window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;
    let channel = {
        let snapshot = discord.snapshots().borrow().clone();
        let large = snapshot
            .servers
            .iter()
            .find(|shown| shown.name == "Filler 2")
            .unwrap();
        large
            .text_channels()
            .find(|channel| channel.name == "channel-1")
            .unwrap()
            .id
            .clone()
    };
    let answer = app
        .subscribe("MESSAGE_CREATE", json!({"channel_id": channel}))
        .await;
    assert_eq!(answer["data"], json!({"evt": "MESSAGE_CREATE"}), "{answer}");
    until("the gateway subscribed to the server", || {
        control(server, "GET", "/_control/large-message", "") != "0"
    })
    .await;
    post_control(server, "/_control/large-message", "");
    let created = app.event("MESSAGE_CREATE").await;
    assert_eq!(created["channel_id"], channel.as_str());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_controls_the_call_of_an_account_that_hides_its_game() {
    let Fixture {
        _fake,
        discord,
        server,
        ..
    } = Fixture::start_with_games(
        "an_app_over_rpc_controls_the_call_of_an_account_that_hides_its_game",
    )
    .await;
    let window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;
    discord.set_show_game(false).await.unwrap();
    snapshot_where(&discord, |snapshot| !snapshot.show_game).await;

    let muted = app
        .command("SET_VOICE_SETTINGS", json!({"mute": true}))
        .await;
    assert_eq!(muted["mute"], true);
    assert!(window.voice.borrow().settings.muted);
    let activity = json!({"state": "Hidden lobby"});
    app.command("SET_ACTIVITY", json!({"pid": 1, "activity": activity}))
        .await;
    // The status goes to Discord after it would have.
    discord.set_status("dnd").await.unwrap();
    presence_where(server, |presence| {
        presence["status"] == "dnd" && !presence.to_string().contains("Hidden lobby")
    })
    .await;
    discord.set_show_game(true).await.unwrap();
    presence_where(server, |presence| {
        presence.to_string().contains("Hidden lobby")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_reads_servers_and_drives_the_call() {
    let Fixture {
        _fake,
        discord,
        guild,
        general,
        lounge,
        bob,
        ..
    } = Fixture::start_with_games("an_app_over_rpc_reads_servers_and_drives_the_call").await;
    let window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;

    let guilds = app.command("GET_GUILDS", json!({})).await;
    assert_eq!(guilds["guilds"][0]["id"], guild.as_str());
    let server = app
        .command("GET_GUILD", json!({"guild_id": guild, "timeout": 5}))
        .await;
    assert_eq!(server["name"], "Server");
    assert_eq!(server["members"], json!([]));
    assert_eq!(
        app.refused("GET_GUILD", json!({"guild_id": "42"})).await,
        4003
    );
    let late = json!({"guild_id": "42", "timeout": 1});
    assert_eq!(app.refused("GET_GUILD", late).await, 5002);
    let channels = app
        .command("GET_CHANNELS", json!({"guild_id": guild}))
        .await;
    let row = json!({"id": lounge, "name": "Lounge", "type": 2});
    assert!(channels["channels"].as_array().unwrap().contains(&row));

    let text = app
        .command("GET_CHANNEL", json!({"channel_id": general}))
        .await;
    assert_eq!(
        (&text["name"], &text["type"]),
        (&json!("general"), &json!(0))
    );
    let messages = text["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 50);
    assert!(messages[0]["timestamp"].as_str() < messages[49]["timestamp"].as_str());
    let voice = app
        .command("GET_CHANNEL", json!({"channel_id": lounge}))
        .await;
    assert_eq!(voice["user_limit"], 4);
    let states = voice["voice_states"].as_array().unwrap();
    assert_eq!(states.len(), 3);
    let dave = states
        .iter()
        .find(|state| state["user"]["username"] == "dave")
        .unwrap();
    assert_eq!(dave["voice_state"]["self_deaf"], true);
    assert_eq!(dave["voice_state"]["deaf"], false);

    // The call.
    let selected = app.command("GET_SELECTED_VOICE_CHANNEL", json!({})).await;
    assert!(selected.is_null());
    let text = json!({"channel_id": general});
    assert_eq!(
        app.refused("SELECT_VOICE_CHANNEL", text.clone()).await,
        4005
    );
    let joined = app
        .command("SELECT_VOICE_CHANNEL", json!({"channel_id": lounge}))
        .await;
    assert_eq!(joined["id"], lounge.as_str());
    assert_eq!(
        window.last(),
        Some(Ask::Join {
            guild: guild.clone(),
            channel: lounge.clone(),
            force: false,
            show: false
        })
    );
    let selected = app.command("GET_SELECTED_VOICE_CHANNEL", json!({})).await;
    assert_eq!(selected["id"], lounge.as_str());
    let dm = discord.open_dm(&bob).await.unwrap();
    let move_to = json!({"channel_id": dm});
    assert_eq!(app.refused("SELECT_VOICE_CHANNEL", move_to).await, 5003);
    let forced = json!({"channel_id": dm, "force": true, "navigate": true});
    let call = app.command("SELECT_VOICE_CHANNEL", forced).await;
    assert_eq!(
        (&call["type"], &call["guild_id"]),
        (&json!(1), &Value::Null)
    );
    assert_eq!(
        window.last(),
        Some(Ask::Join {
            guild: PRIVATE.into(),
            channel: dm,
            force: true,
            show: true
        })
    );
    let left = app
        .command("SELECT_VOICE_CHANNEL", json!({"channel_id": null}))
        .await;
    assert!(left.is_null());
    assert_eq!(window.last(), Some(Ask::Leave));

    // A call that isn't Discord's isn't left unasked either.
    window.voice.send_modify(|voice| voice.in_call = true);
    let join = json!({"channel_id": lounge});
    assert_eq!(app.refused("SELECT_VOICE_CHANNEL", join).await, 5003);
    window.voice.send_modify(|voice| voice.in_call = false);

    // The window.
    let shown = app.command("SELECT_TEXT_CHANNEL", text).await;
    assert_eq!(shown["messages"].as_array().unwrap().len(), 50);
    assert_eq!(
        window.last(),
        Some(Ask::Show(Some((guild.clone(), general.clone()))))
    );
    app.command("SELECT_TEXT_CHANNEL", json!({"channel_id": null}))
        .await;
    assert_eq!(window.last(), Some(Ask::Show(None)));

    // The voice settings.
    let settings = app
        .command(
            "SET_VOICE_SETTINGS",
            json!({"mute": true, "input": {"volume": 90.5}}),
        )
        .await;
    assert_eq!(settings["mute"], true);
    assert_eq!(settings["input"]["volume"], 91.0);
    // All it read, sent back with one change.
    let mut changed = settings.clone();
    changed["mute"] = json!(false);
    let settings = app.command("SET_VOICE_SETTINGS", changed).await;
    assert_eq!(settings["mute"], false);
    assert_eq!(settings["output"]["volume"], 300.0);
    for (device, chosen) in [("mic", Some("mic")), ("default", None)] {
        let input = json!({"input": {"device_id": device}});
        let settings = app.command("SET_VOICE_SETTINGS", input).await;
        assert_eq!(settings["input"]["device_id"], device);
        assert_eq!(window.voice.borrow().settings.microphone.as_deref(), chosen);
    }
    // Sent at once, while the devices are listed, they change in turn.
    window.devices_held.send_replace(true);
    for device in ["mic", "default"] {
        let input = json!({"input": {"device_id": device}});
        app.send(
            1,
            json!({"cmd": "SET_VOICE_SETTINGS", "nonce": device, "args": input}),
        )
        .await;
    }
    app.command("GET_SELECTED_VOICE_CHANNEL", json!({})).await;
    window.devices_held.send_replace(false);
    for device in ["mic", "default"] {
        let answer = app.receive().await;
        assert_eq!(answer["nonce"], device, "{answer}");
        assert_eq!(answer["data"]["input"]["device_id"], device, "{answer}");
    }
    assert_eq!(window.voice.borrow().settings.microphone, None);
    // An unmute waits for the microphone sent with it, a mute sent then
    // doesn't, and stands.
    window.devices_held.send_replace(true);
    for args in [
        json!({"input": {"device_id": "mic"}, "mute": false}),
        json!({"mute": true}),
    ] {
        let command = json!({"cmd": "SET_VOICE_SETTINGS", "nonce": "0", "args": args});
        app.send(1, command).await;
    }
    until(
        "the window hears of the mute",
        || matches!(window.last(), Some(Ask::Voice { change, .. }) if change.muted == Some(true)),
    )
    .await;
    window.devices_held.send_replace(false);
    app.receive().await;
    app.receive().await;
    let settings = window.voice.borrow().settings.clone();
    assert_eq!(settings.microphone.as_deref(), Some("mic"));
    assert!(settings.muted);
    let unmuted =
        |ask: &Ask| matches!(ask, Ask::Voice { change, .. } if change.muted == Some(false));
    let unmutes = window
        .asked
        .lock()
        .unwrap()
        .iter()
        .filter(|ask| unmuted(ask))
        .count();
    let gone = json!({"input": {"device_id": "gone"}, "mute": false});
    assert_eq!(app.refused("SET_VOICE_SETTINGS", gone).await, 4000);
    assert_eq!(
        window
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|ask| unmuted(ask))
            .count(),
        unmutes,
        "the microphone chosen before doesn't open"
    );
    // Sent back as read, an unplugged microphone that's still chosen is no
    // change, and the rest goes on.
    window
        .voice
        .send_modify(|voice| voice.settings.microphone = Some("unplugged".into()));
    let mut read = app.command("GET_VOICE_SETTINGS", json!({})).await;
    assert_eq!(read["input"]["device_id"], "unplugged");
    read["mute"] = json!(true);
    let settings = app.command("SET_VOICE_SETTINGS", read).await;
    assert_eq!(settings["mute"], true);
    window
        .voice
        .send_modify(|voice| voice.settings.microphone = None);
    let listed = window.listed.load(Ordering::Relaxed);
    app.command("SET_VOICE_SETTINGS", json!({"mute": true}))
        .await;
    assert_eq!(
        window.listed_before.load(Ordering::Relaxed),
        listed,
        "a mute doesn't wait for the devices"
    );
    // An unmute the call doesn't take, as when no microphone opens.
    window.no_microphone.store(true, Ordering::Relaxed);
    assert_eq!(
        app.refused("SET_VOICE_SETTINGS", json!({"mute": false}))
            .await,
        1000
    );
    window.no_microphone.store(false, Ordering::Relaxed);
    // A mute sent at once after an unmute the call didn't take yet, with
    // the deafening as it is, isn't lost.
    window.mute_held.store(true, Ordering::Relaxed);
    for (nonce, args) in [
        ("unmute", json!({"mute": false})),
        ("mute", json!({"mute": true, "deaf": false})),
    ] {
        app.send(
            1,
            json!({"cmd": "SET_VOICE_SETTINGS", "nonce": nonce, "args": args}),
        )
        .await;
    }
    app.send(
        1,
        json!({"cmd": "GET_SELECTED_VOICE_CHANNEL", "nonce": "taken", "args": {}}),
    )
    .await;
    let mut answers = Vec::new();
    loop {
        let answer = app.receive().await;
        if answer["nonce"] == "taken" {
            break;
        }
        answers.push(answer);
    }
    window.release_mute();
    while answers.len() < 2 {
        answers.push(app.receive().await);
    }
    for answer in answers {
        assert!(answer["evt"].is_null(), "{answer}");
    }
    assert!(window.voice.borrow().settings.muted);
    // Deafened, a microphone reads as muted; sent back, that isn't a mute.
    window
        .voice
        .send_modify(|voice| voice.settings.deafened = true);
    let mut read = app.command("GET_VOICE_SETTINGS", json!({})).await;
    read["input"]["volume"] = json!(50);
    app.command("SET_VOICE_SETTINGS", read).await;
    let Some(Ask::Voice { change, .. }) = window.last() else {
        panic!("the volume changes");
    };
    assert_eq!((change.muted, change.deafened), (None, None));
    // The volume it has is set all the same, as another may be on its way.
    let volume = json!({"input": {"volume": 50}});
    app.command("SET_VOICE_SETTINGS", volume).await;
    let Some(Ask::Voice { change, .. }) = window.last() else {
        panic!("the window hears of it");
    };
    assert_eq!(change.microphone_volume, Some(50));
    let asked = window.asked.lock().unwrap().len();
    for refused in [
        json!({"echo_cancellation": false}),
        json!({"mode": {"shortcut": [{"type": 0, "code": 12, "name": "i"}]}}),
        json!({"mode": {"type": "TELEPATHY"}}),
        json!({"mute": "yes"}),
        json!({"output": {"volume": 201}}),
        json!({"input": {"device_id": "gone"}}),
    ] {
        let name = refused.to_string();
        assert_eq!(
            app.refused("SET_VOICE_SETTINGS", refused).await,
            4000,
            "{name}"
        );
    }
    assert_eq!(
        window.asked.lock().unwrap().len(),
        asked,
        "nothing half done"
    );

    let heard = app
        .command(
            "SET_USER_VOICE_SETTINGS",
            json!({"user_id": bob, "volume": 120, "mute": true, "pan": {"left": 1.0, "right": 0.5}}),
        )
        .await;
    assert_eq!(
        (&heard["volume"], &heard["mute"]),
        (&json!(120), &json!(true))
    );
    let Some(Ask::Person {
        client,
        user,
        volume,
        muted,
        pan,
    }) = window.last()
    else {
        panic!("the window hears of it");
    };
    assert_eq!((user, volume, muted), (bob, Some(120), Some(true)));
    assert_eq!(pan, Some([1.0, 0.5]));
    let stranger = json!({"user_id": "42", "mute": true});
    assert_eq!(app.refused("SET_USER_VOICE_SETTINGS", stranger).await, 4010);

    // A certified microphone counts while its app is connected.
    let device = json!({"type": "audioinput", "id": "mic", "vendor": {"name": "Vendor", "url": ""},
        "model": {"name": "Model", "url": ""}, "related": [], "noise_suppression": true});
    app.command("SET_CERTIFIED_DEVICES", json!({"devices": [device]}))
        .await;
    let Some(Ask::Certified { devices, .. }) = window.last() else {
        panic!("the window hears of the microphone");
    };
    assert!(devices[0].noise_suppression && !devices[0].echo_cancellation);
    drop(app);
    until("the window hears that the app is gone", || {
        window.last()
            == Some(Ask::Gone {
                client,
                ended: false,
            })
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn an_app_over_rpc_hears_what_it_subscribed_to() {
    let Fixture {
        _fake,
        discord,
        server,
        guild,
        general,
        lounge,
        bob,
        ..
    } = Fixture::start_with_games("an_app_over_rpc_hears_what_it_subscribed_to").await;
    let window = Window::open(&discord);
    let mut app = App::connect().await;
    app.authenticate("fake-rpc-token").await;
    let in_lounge = json!({"channel_id": lounge});
    let in_general = json!({"channel_id": general});
    for (evt, args) in [
        ("MESSAGE_CREATE", &in_general),
        ("NOTIFICATION_CREATE", &json!({})),
        ("CHANNEL_CREATE", &json!({})),
        ("VOICE_STATE_CREATE", &in_lounge),
        ("VOICE_STATE_UPDATE", &in_lounge),
        ("VOICE_STATE_DELETE", &in_lounge),
        ("VOICE_CHANNEL_SELECT", &json!({})),
        ("VOICE_CONNECTION_STATUS", &json!({})),
        ("VOICE_SETTINGS_UPDATE", &json!({})),
        ("SPEAKING_START", &in_lounge),
        ("SPEAKING_STOP", &json!({})),
        ("RELATIONSHIP_UPDATE", &json!({})),
        ("ACTIVITY_JOIN_REQUEST", &json!({})),
    ] {
        let answer = app.subscribe(evt, args.clone()).await;
        assert_eq!(answer["data"], json!({"evt": evt}), "{answer}");
    }
    assert_eq!(
        app.subscribe("LOBBY_UPDATE", json!({})).await["data"]["code"],
        4004
    );

    post_control(server, "/_control/mention", "");
    let created = app.event("MESSAGE_CREATE").await;
    assert_eq!(created["channel_id"], general.as_str());
    assert_eq!(created["message"]["author"]["id"], bob.as_str());
    let told = app.event("NOTIFICATION_CREATE").await;
    assert_eq!(told["title"], "Bob (#general)");
    assert_eq!(told["body"], "@Alice are you in for co-op tonight?");

    post_control(server, "/_control/dm", "");
    assert_eq!(app.event("CHANNEL_CREATE").await["type"], 1);

    discord.server_mute(&guild, &bob, true).await.unwrap();
    let muted = app.event("VOICE_STATE_UPDATE").await;
    assert_eq!(muted["user"]["id"], bob.as_str());
    assert_eq!(muted["voice_state"]["mute"], true);
    assert_eq!(muted["voice_state"]["self_mute"], false);
    let carol = discord.snapshots().borrow().voice[&lounge]
        .iter()
        .find(|member| member.name == "Carol")
        .unwrap()
        .user_id
        .clone();
    discord.move_member(&guild, &carol, None).await.unwrap();
    let left = app.event("VOICE_STATE_DELETE").await;
    assert_eq!(left["user"]["id"], carol.as_str());
    post_control(server, "/_control/voice-reset", "");
    let joined = app.event("VOICE_STATE_CREATE").await;
    assert_eq!(joined["user"]["id"], carol.as_str());

    window.join(&guild, &lounge);
    assert_eq!(
        app.event("VOICE_CHANNEL_SELECT").await,
        json!({"channel_id": lounge, "guild_id": guild})
    );
    assert_eq!(
        app.event("VOICE_CONNECTION_STATUS").await,
        json!({"state": "VOICE_CONNECTED", "hostname": "voice.example",
            "pings": [20, 40], "average_ping": 30, "last_ping": 40})
    );
    let speaking = |users: Vec<String>| {
        window.voice.send_modify(|voice| voice.speaking = users);
    };
    let spoke = json!({"channel_id": lounge, "user_id": bob});
    speaking(vec![bob.clone()]);
    assert_eq!(app.event("SPEAKING_START").await, spoke);
    speaking(vec![]);
    assert_eq!(app.event("SPEAKING_STOP").await, spoke);
    window
        .voice
        .send_modify(|voice| voice.settings.deafened = true);
    assert_eq!(app.event("VOICE_SETTINGS_UPDATE").await["deaf"], true);

    discord.unfriend(&bob, "Friends").await.unwrap();
    loop {
        let changed = app.event("RELATIONSHIP_UPDATE").await;
        if changed["user"]["id"] == bob.as_str() && changed["type"] == 0 {
            break;
        }
    }

    // Asking to join the game, which only someone who asked is let into.
    let invite = json!({"user_id": bob, "pid": 1});
    assert_eq!(
        app.refused("SEND_ACTIVITY_JOIN_INVITE", invite.clone())
            .await,
        5006
    );
    let activity = json!({"state": "Lobby", "party": {"id": "party", "size": [1, 4]}});
    app.command("SET_ACTIVITY", json!({"pid": 1, "activity": activity}))
        .await;
    assert_eq!(
        app.refused("SEND_ACTIVITY_JOIN_INVITE", invite.clone())
            .await,
        4012
    );
    post_control(server, "/_control/join-request", "");
    let asked = app.event("ACTIVITY_JOIN_REQUEST").await;
    assert_eq!(asked["user"]["username"], "bob");
    app.command("SEND_ACTIVITY_JOIN_INVITE", invite.clone())
        .await;
    let sent: Value =
        serde_json::from_str(&control(server, "GET", "/_control/game-invites", "")).unwrap();
    assert_eq!(sent.as_array().unwrap().len(), 1);
    assert_eq!(
        (
            &sent[0]["type"],
            &sent[0]["party_id"],
            &sent[0]["application_id"]
        ),
        (&json!(1), &json!("party"), &json!(APP))
    );
    post_control(server, "/_control/join-request", "");
    app.event("ACTIVITY_JOIN_REQUEST").await;
    app.command("CLOSE_ACTIVITY_REQUEST", json!({"user_id": bob}))
        .await;
    assert_eq!(app.refused("SEND_ACTIVITY_JOIN_INVITE", invite).await, 4012);

    // Unsubscribed, it hears no more.
    let unsubscribed = app
        .ask(json!({"cmd": "UNSUBSCRIBE", "nonce": "u", "evt": "MESSAGE_CREATE", "args": in_general}))
        .await;
    assert_eq!(unsubscribed["data"], json!({"evt": "MESSAGE_CREATE"}));
    app.events.clear();
    post_control(server, "/_control/mention", "");
    app.event("NOTIFICATION_CREATE").await;
    assert!(
        app.events
            .iter()
            .all(|event| event["evt"] != "MESSAGE_CREATE")
    );
}
