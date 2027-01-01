//! One RPC client's commands besides SET_ACTIVITY: what the person let its
//! application do, and the events it follows. See docs/discord/rpc.md.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures_util::{
    StreamExt,
    future::BoxFuture,
    stream::{BoxStream, FuturesUnordered},
};
use serde_json::{Value, json};
use tokio::{
    sync::{Mutex, broadcast, watch},
    time::Instant,
};
use url::form_urlencoded;

use super::{
    grant::Grant,
    shapes::{self, Place},
    snowflake,
    topics::{About, Evt, Topic},
};
use crate::{
    event::Event,
    message, oauth,
    ready::PRIVATE,
    rpc_client::{
        Application, Ask, Certified, Change, Connection, DEFAULT_DEVICE, Devices, FollowedServer,
        Host, Told, Voice,
    },
    service::{Snapshot, Status},
};

/// Discord's RPC error codes.
pub(super) mod code {
    pub const UNKNOWN: u32 = 1000;
    pub const UNAVAILABLE: u32 = 1001;
    pub const PAYLOAD: u32 = 4000;
    pub const COMMAND: u32 = 4002;
    pub const GUILD: u32 = 4003;
    pub const EVENT: u32 = 4004;
    pub const CHANNEL: u32 = 4005;
    pub const PERMISSIONS: u32 = 4006;
    pub const CLIENT: u32 = 4007;
    pub const TOKEN: u32 = 4009;
    pub const USER: u32 = 4010;
    pub const JOIN_REQUEST: u32 = 4012;
    pub const OAUTH: u32 = 5000;
    pub const CHANNEL_TIMED_OUT: u32 = 5001;
    pub const GUILD_TIMED_OUT: u32 = 5002;
    pub const IN_ANOTHER_CALL: u32 = 5003;
    pub const NO_ACTIVITY: u32 = 5006;
    pub const RATE_LIMITED: u32 = 5011;
}

/// The RPC close code of a client whose token the person took back, or whose
/// time ran out.
const TOKEN_REVOKED: u32 = 4003;
/// The RPC close code of a client that did nothing wrong.
const CLOSE_NORMAL: u32 = 1000;
/// How soon to ask Discord about a token again when it didn't answer, the
/// first time.
const CHECK_SOON: Duration = Duration::from_secs(1);
/// The longest between two asks.
const CHECK_AGAIN: Duration = Duration::from_secs(60);
/// Commands a client may have waiting for their answers.
const MOST_WAITING: usize = 32;
/// The longest a command waits for a server or channel, as Discord's client.
const LONGEST_WAIT: u64 = 60;
/// How long a change of the call's own settings may take to show: a
/// microphone has five seconds to open.
const SETTLING: Duration = Duration::from_secs(6);
/// How often the call's pings are looked at while a client follows them.
const PINGED: Duration = Duration::from_secs(5);
/// How long after the gateway names a new channel a snapshot lists it.
const LISTING: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(super) struct Refusal {
    code: u32,
    message: String,
}

pub(super) fn refused<T>(code: u32, message: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal {
        code,
        message: message.into(),
    })
}

/// What a client is sent.
#[derive(Debug, PartialEq)]
pub(super) enum Frame {
    Answer(Value),
    Close(Value),
}

enum Done {
    Data(Value),
    /// The person clicked Authorize, approving these scopes.
    Code {
        data: Value,
        scopes: Vec<String>,
    },
    Authorized {
        grant: Grant,
        data: Value,
        /// What the gateway told since before the token was checked.
        account: broadcast::Receiver<Arc<Told>>,
        /// Some of that may have taken the token back.
        missed: bool,
    },
}

enum Finished {
    Command {
        cmd: String,
        nonce: Value,
        result: Result<Done, Refusal>,
    },
    /// The devices, for the voice settings about to be told.
    Devices(Devices),
    /// The token was checked again: what it still allows, if anything.
    Checked { token: String, grant: Option<Grant> },
}

/// What the events a client follows last told it of.
#[derive(Default)]
struct Known {
    user: Value,
    guilds: Option<HashSet<String>>,
    guild_status: HashMap<String, Value>,
    relationships: Option<BTreeMap<String, Value>>,
    voice_states: HashMap<String, BTreeMap<String, Value>>,
    voice: Voice,
    pings: Vec<u16>,
}

pub(super) struct Control {
    /// This connection's number, and its application.
    id: u64,
    client: String,
    host: Arc<Host>,
    snapshots: watch::Receiver<Arc<Snapshot>>,
    grant: Option<Grant>,
    /// Discord is asked again whether the token holds, and whether another
    /// reason to ask came since.
    rechecking: bool,
    check_due: bool,
    /// The command being taken needs a scope.
    scoped: bool,
    /// The scopes the person approved for this connection's AUTHORIZEs.
    approved: Vec<String>,
    /// The number of the last change of mute or deafening, held by those
    /// being applied.
    muting: Arc<AtomicU64>,
    /// Yapfast ended the connection.
    ended: bool,
    waiting: FuturesUnordered<BoxFuture<'static, Finished>>,
    /// The work that needs a scope, which waits while Discord is asked again.
    scoped_waiting: FuturesUnordered<BoxFuture<'static, Finished>>,
    frames: VecDeque<Frame>,
    topics: HashSet<Topic>,
    /// The servers whose messages the gateway sends for the topics.
    followed: HashMap<String, FollowedServer>,
    known: Known,
    messages: Option<broadcast::Receiver<Arc<Told>>>,
    account: Option<broadcast::Receiver<Arc<Told>>>,
    changes: Option<BoxStream<'static, ()>>,
    pings_due: Instant,
    /// Voice settings changed, and the devices they go with are being listed.
    settings_due: bool,
    /// Taken by a change of the devices until it's applied, so that they
    /// change in the order they were sent.
    device_changes: Arc<Mutex<()>>,
    /// Channels the gateway named that no snapshot listed yet.
    new_channels: Vec<(Instant, String)>,
    /// Who asked to join the game, and the DM they asked in.
    join_requests: HashMap<String, String>,
    /// The party the client's activity shows.
    party: Option<String>,
    /// The application keeps something for as long as this client is there.
    kept: bool,
}

impl Drop for Control {
    fn drop(&mut self) {
        if self.kept
            && let Some(application) = self.host.application.get()
        {
            let stopped = matches!(self.snapshots.borrow().status, Status::Stopped { .. });
            let expired = self
                .grant
                .as_ref()
                .is_some_and(|grant| grant.left().is_zero());
            drop(application.ask(Ask::Gone {
                client: self.id,
                ended: self.ended || stopped || expired,
            }));
        }
    }
}

impl Control {
    pub fn new(id: u64, client: String, host: Arc<Host>) -> Self {
        let mut snapshots = host.snapshots.clone();
        snapshots.mark_unchanged();
        Self {
            id,
            client,
            host,
            snapshots,
            grant: None,
            rechecking: false,
            check_due: false,
            scoped: false,
            approved: Vec::new(),
            muting: Arc::default(),
            ended: false,
            waiting: FuturesUnordered::new(),
            scoped_waiting: FuturesUnordered::new(),
            frames: VecDeque::new(),
            topics: HashSet::new(),
            followed: HashMap::new(),
            known: Known::default(),
            messages: None,
            account: None,
            changes: None,
            pings_due: Instant::now(),
            settings_due: false,
            device_changes: Arc::default(),
            new_channels: Vec::new(),
            join_requests: HashMap::new(),
            party: None,
            kept: false,
        }
    }

    /// The client's activity changed, or went.
    pub fn activity(&mut self, activity: Option<&Value>) {
        self.party = activity
            .and_then(|activity| activity.pointer("/party/id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
    }

    /// Takes a command; its answer comes from [`Self::next`].
    pub fn command(&mut self, cmd: &str, packet: &Value) {
        let nonce = packet["nonce"].clone();
        let args = &packet["args"];
        self.scoped = false;
        let taken = if self.waiting.len() + self.scoped_waiting.len() < MOST_WAITING {
            self.take(cmd, args, &packet["evt"])
        } else {
            refused(code::RATE_LIMITED, "Too many commands are waiting")
        };
        let cmd = cmd.to_owned();
        match taken {
            Ok(Taken::Now(data)) => self.frames.push_back(answer(&cmd, &nonce, Ok(data))),
            Ok(Taken::Later(work)) => {
                let finished: BoxFuture<'static, Finished> = Box::pin(async move {
                    Finished::Command {
                        cmd,
                        nonce,
                        result: work.await,
                    }
                });
                if self.scoped {
                    self.scoped_waiting.push(finished);
                } else {
                    self.waiting.push(finished);
                }
            }
            Err(refusal) => self.frames.push_back(answer(&cmd, &nonce, Err(refusal))),
        }
    }

    fn take(&mut self, cmd: &str, args: &Value, evt: &Value) -> Result<Taken, Refusal> {
        match cmd {
            "AUTHORIZE" => self.authorize(args),
            "AUTHENTICATE" => self.authenticate(args),
            "SUBSCRIBE" => self.subscribe(evt, args, true),
            "UNSUBSCRIBE" => self.subscribe(evt, args, false),
            "GET_GUILDS" => {
                self.needs(&["rpc"])?;
                let snapshot = self.snapshots.borrow();
                let guilds: Value = snapshot.servers.iter().map(shapes::guild).collect();
                Ok(Taken::Now(json!({"guilds": guilds})))
            }
            "GET_GUILD" => {
                self.needs(&["rpc"])?;
                self.guild(args)
            }
            "GET_CHANNELS" => {
                self.needs(&["rpc"])?;
                let guild = id(args, "guild_id")?;
                let snapshot = self.snapshots.borrow();
                let Some(server) = find_guild(&snapshot, guild) else {
                    return refused(code::GUILD, "Invalid guild id");
                };
                let channels: Value = server
                    .channels()
                    .filter(shapes::visible)
                    .map(|channel| Place::Server(server, channel).row())
                    .collect();
                Ok(Taken::Now(json!({"channels": channels})))
            }
            "GET_CHANNEL" => {
                self.needs(&["rpc", "guilds", "guilds.channels.read"])?;
                let channel = id(args, "channel_id")?;
                let private = match Place::find(&self.snapshots.borrow(), channel) {
                    None => return refused(code::CHANNEL, "Invalid channel id"),
                    Some(place) => matches!(place, Place::Private(_)),
                };
                // The scopes for servers say nothing of DMs.
                if private {
                    self.needs(&["rpc", "dm_channels.read"])?;
                }
                Ok(self.channel(channel))
            }
            "GET_SELECTED_VOICE_CHANNEL" => {
                self.needs(&["rpc", "rpc.voice.read"])?;
                let channel = self.application()?.voice().channel;
                Ok(match channel {
                    Some((_, channel)) => self.channel(&channel),
                    None => Taken::Now(Value::Null),
                })
            }
            "SELECT_VOICE_CHANNEL" => {
                self.needs(&["rpc"])?;
                self.select_voice(args)
            }
            "SELECT_TEXT_CHANNEL" => {
                self.needs(&["rpc"])?;
                self.select_text(args)
            }
            "GET_VOICE_SETTINGS" => {
                self.needs(&["rpc", "rpc.voice.read"])?;
                let application = self.application()?;
                Ok(Taken::later(async move {
                    let devices = application.devices().await;
                    Ok(shapes::voice_settings(
                        &application.voice().settings,
                        &devices,
                    ))
                }))
            }
            "SET_VOICE_SETTINGS" => {
                self.needs(&["rpc", "rpc.voice.write"])?;
                self.set_voice(args)
            }
            "SET_USER_VOICE_SETTINGS" => {
                self.needs(&["rpc", "rpc.voice.write"])?;
                self.set_user_voice(args)
            }
            "SET_CERTIFIED_DEVICES" => self.set_certified(args),
            "SEND_ACTIVITY_JOIN_INVITE" => self.invite(args),
            // Discord documents the first name, and its client takes the
            // second.
            "CLOSE_ACTIVITY_REQUEST" | "CLOSE_ACTIVITY_JOIN_REQUEST" => {
                self.join_requests.remove(id(args, "user_id")?);
                Ok(Taken::Now(Value::Null))
            }
            _ => refused(code::COMMAND, format!("Invalid command: {cmd}")),
        }
    }

    fn application(&self) -> Result<Arc<dyn Application>, Refusal> {
        self.host.application.get().cloned().ok_or(Refusal {
            code: code::UNAVAILABLE,
            message: "Yapfast is still starting".into(),
        })
    }

    /// Whether the person granted every scope of any of `sets`.
    fn granted(&self, sets: &[&str]) -> bool {
        let grant = self.grant.as_ref().filter(|grant| !grant.left().is_zero());
        grant.is_some_and(|grant| {
            sets.iter().any(|set| {
                set.split(' ')
                    .all(|scope| grant.scopes.iter().any(|granted| granted == scope))
            })
        })
    }

    fn needs(&mut self, sets: &[&str]) -> Result<(), Refusal> {
        self.scoped = true;
        if !self.granted(sets) {
            return refused(code::PERMISSIONS, "Not authenticated or invalid scope");
        }
        if self.rechecking || self.stale() {
            return refused(
                code::UNAVAILABLE,
                "Discord is asked whether the token still holds",
            );
        }
        Ok(())
    }

    /// A new gateway session began since Discord was asked about the token.
    fn stale(&self) -> bool {
        self.grant
            .as_ref()
            .is_some_and(|grant| grant.epoch != self.snapshots.borrow().gateway_epoch)
    }

    fn authorize(&self, args: &Value) -> Result<Taken, Refusal> {
        if args["client_id"].as_str() != Some(&self.client) {
            return refused(code::CLIENT, "client_id isn't this connection's");
        }
        if args["response_type"]
            .as_str()
            .is_some_and(|kind| kind != "code")
        {
            return refused(code::PAYLOAD, "response_type must be code");
        }
        let scopes = [&args["scopes"], &args["scope"]]
            .into_iter()
            .find(|scopes| !scopes.is_null())
            .map(|scopes| match scopes {
                Value::Array(scopes) => scopes
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
                scopes => scopes.as_str().unwrap_or_default().to_owned(),
            })
            .unwrap_or_default();
        let mut query = form_urlencoded::Serializer::new(String::new());
        query
            .append_pair("client_id", &self.client)
            .append_pair("response_type", "code")
            .append_pair("scope", &scopes);
        for name in [
            "redirect_uri",
            "code_challenge",
            "code_challenge_method",
            "state",
            "nonce",
            "permissions",
            "guild_id",
        ] {
            if let Some(value) = args[name].as_str() {
                query.append_pair(name, value);
            }
        }
        if args["disable_guild_select"] == true {
            query.append_pair("disable_guild_select", "true");
        }
        if let Some(kind) = args["integration_type"].as_u64() {
            query.append_pair("integration_type", &kind.to_string());
        }
        let query = query.finish();
        if oauth::Request::parse(&query).is_none() {
            return refused(code::PAYLOAD, "Yapfast can't authorize these scopes");
        }
        let application = self.application()?;
        let scopes = scopes.split_whitespace().map(str::to_owned).collect();
        Ok(Taken::Later(Box::pin(async move {
            match application.authorize(query).await {
                Ok(code) => Ok(Done::Code {
                    data: json!({"code": code}),
                    scopes,
                }),
                Err(why) => refused(code::OAUTH, format!("OAuth2 Error: {why}")),
            }
        })))
    }

    fn authenticate(&self, args: &Value) -> Result<Taken, Refusal> {
        let Some(token) = args["access_token"].as_str().map(str::to_owned) else {
            return refused(code::PAYLOAD, "access_token is required");
        };
        let host = self.host.clone();
        let client = self.client.clone();
        let approved = self.approved.clone();
        // From before the check, so that none taken back meanwhile is missed.
        let mut account = host.tap.account.subscribe();
        Ok(Taken::Later(Box::pin(async move {
            let (grant, data) = Grant::check(&host, &client, token, &approved).await?;
            let mut missed = false;
            loop {
                match account.try_recv() {
                    Ok(told) if grant.revoked_by(&told) => {
                        return refused(code::TOKEN, "Invalid access token");
                    }
                    Ok(told) => {
                        missed |= Grant::deleted_by(&told, &client)
                            || grant.maybe_revoked_by(&told, &client);
                    }
                    Err(broadcast::error::TryRecvError::Lagged(_)) => missed = true,
                    Err(_) => break,
                }
            }
            Ok(Done::Authorized {
                grant,
                data,
                account,
                missed,
            })
        })))
    }

    /// Asks Discord whether the token still holds, as it may have said
    /// otherwise unheard; once more after a check already asking.
    fn check_again(&mut self) {
        let Some(grant) = &self.grant else { return };
        if self.rechecking {
            self.check_due = true;
            return;
        }
        self.rechecking = true;
        let token = grant.token.clone();
        let host = self.host.clone();
        let client = self.client.clone();
        let approved = self.approved.clone();
        self.waiting.push(Box::pin(async move {
            let mut pause = CHECK_SOON;
            loop {
                let checked = Grant::check_again(&host, &client, token.clone(), &approved).await;
                let grant = match checked {
                    Ok((grant, _)) => Some(grant),
                    Err(refusal) if refusal.code == code::TOKEN => None,
                    Err(_) => {
                        tokio::time::sleep(pause).await;
                        pause = (pause * 2).min(CHECK_AGAIN);
                        continue;
                    }
                };
                return Finished::Checked { token, grant };
            }
        }));
    }

    fn take_grant(&mut self, grant: Grant) {
        let stopped = matches!(self.snapshots.borrow().status, Status::Stopped { .. });
        if stopped {
            self.end(CLOSE_NORMAL, "Discord stopped");
            return;
        }
        self.grant = Some(grant);
        // What an earlier token allowed isn't this one's.
        let mut topics = std::mem::take(&mut self.topics);
        topics.retain(|topic| topic.evt.scopes().is_empty() || self.granted(topic.evt.scopes()));
        self.topics = topics;
        self.follow();
    }

    /// Ends the connection, with the close `code`.
    fn end(&mut self, code: u32, message: &str) {
        self.grant = None;
        self.ended = true;
        self.frames.clear();
        self.frames
            .push_back(Frame::Close(json!({"code": code, "message": message})));
    }

    fn guild(&self, args: &Value) -> Result<Taken, Refusal> {
        let guild = id(args, "guild_id")?.to_owned();
        let wait = wait(args)?;
        let mut snapshots = self.snapshots.clone();
        Ok(Taken::later(async move {
            let known = snapshots.wait_for(|snapshot| find_guild(snapshot, &guild).is_some());
            let Ok(Ok(snapshot)) = tokio::time::timeout(wait, known).await else {
                return if wait.is_zero() {
                    refused(code::GUILD, "Invalid guild id")
                } else {
                    refused(code::GUILD_TIMED_OUT, "Request to get guild timed out")
                };
            };
            let server = find_guild(&snapshot, &guild).expect("waited for it");
            let mut guild = shapes::guild(server);
            guild["vanity_url_code"] = json!(server.vanity_url);
            guild["members"] = json!([]);
            Ok(guild)
        }))
    }

    fn channel(&self, channel: &str) -> Taken {
        let host = self.host.clone();
        let channel = channel.to_owned();
        let reads = self.granted(&["messages.read"]);
        Taken::later(async move { Ok(full(&host, &channel, reads).await) })
    }

    fn select_voice(&self, args: &Value) -> Result<Taken, Refusal> {
        let application = self.application()?;
        if args["channel_id"].is_null() {
            if application.voice().channel.is_none() {
                return Ok(Taken::Now(Value::Null));
            }
            return Ok(Taken::later(async move {
                asked(&*application, Ask::Leave).await?;
                Ok(Value::Null)
            }));
        }
        let channel = id(args, "channel_id")?.to_owned();
        let show = flag(args, "navigate")?.unwrap_or(false);
        let force = flag(args, "force")?.unwrap_or(false);
        let wait = wait(args)?;
        let host = self.host.clone();
        let reads = self.granted(&["messages.read"]);
        let mut snapshots = self.snapshots.clone();
        Ok(Taken::later(async move {
            let guild = known_channel(&mut snapshots, &channel, wait, Opens::Call).await?;
            // The call may have changed while the channel was awaited.
            let voice = application.voice();
            let current = voice.channel.map(|(_, channel)| channel);
            if !force && voice.in_call && current.as_ref() != Some(&channel) {
                return refused(
                    code::IN_ANOTHER_CALL,
                    "User is already joined to a voice channel.",
                );
            }
            if show || current.as_ref() != Some(&channel) {
                let ask = Ask::Join {
                    guild,
                    channel: channel.clone(),
                    force,
                    show,
                };
                asked(&*application, ask).await?;
            }
            Ok(full(&host, &channel, reads).await)
        }))
    }

    fn select_text(&self, args: &Value) -> Result<Taken, Refusal> {
        let application = self.application()?;
        if args["channel_id"].is_null() {
            return Ok(Taken::later(async move {
                asked(&*application, Ask::Show(None)).await?;
                Ok(Value::Null)
            }));
        }
        let channel = id(args, "channel_id")?.to_owned();
        let wait = wait(args)?;
        let host = self.host.clone();
        let reads = self.granted(&["messages.read"]);
        let mut snapshots = self.snapshots.clone();
        Ok(Taken::later(async move {
            let guild = known_channel(&mut snapshots, &channel, wait, Opens::Messages).await?;
            asked(&*application, Ask::Show(Some((guild, channel.clone())))).await?;
            Ok(full(&host, &channel, reads).await)
        }))
    }

    fn set_voice(&mut self, args: &Value) -> Result<Taken, Refusal> {
        let application = self.application()?;
        let settling = Arc::strong_count(&self.muting) > 1;
        let settings = application.voice().settings;
        let mut change = voice_change(args, &settings, settling)?;
        let mut chosen = Change {
            microphone: change.microphone.take(),
            speaker: change.speaker.take(),
            ..Change::default()
        };
        let switched = change.muted.is_some() || change.deafened.is_some();
        // Another microphone than the one to open must not for a moment.
        let switches = chosen.microphone.as_deref().is_some_and(|microphone| {
            microphone != device_id(&settings.microphone)
                || Arc::strong_count(&self.device_changes) > 1
        });
        if switches && change.opens() {
            (chosen.muted, chosen.deafened) = (change.muted.take(), change.deafened.take());
        }
        let client = self.id;
        let device_changes = (chosen != Change::default()).then(|| self.device_changes.clone());
        let muting = switched.then(|| {
            let number = self.muting.fetch_add(1, Ordering::Relaxed) + 1;
            (self.muting.clone(), number)
        });
        self.kept = true;
        Ok(Taken::later(async move {
            let ask = async |change: &Change| {
                if *change == Change::default() {
                    return Ok(());
                }
                let change = change.clone();
                asked(&*application, Ask::Voice { client, change }).await
            };
            let superseded = || {
                muting
                    .as_ref()
                    .is_some_and(|(last, number)| last.load(Ordering::Relaxed) != *number)
            };
            // Only the devices wait for the changes of them sent before, and
            // to be listed, which takes a while.
            let ((), turn) = tokio::try_join!(ask(&change), async {
                Ok(match device_changes {
                    Some(device_changes) => Some(device_changes.lock_owned().await),
                    None => None,
                })
            })?;
            let mut devices = None;
            if turn.is_some() {
                let listed = &*devices.insert(application.devices().await);
                // The device chosen now may be unplugged, so it's no change.
                let now = application.voice().settings;
                for (chosen, now) in [
                    (&mut chosen.microphone, &now.microphone),
                    (&mut chosen.speaker, &now.speaker),
                ] {
                    if chosen.as_deref() == Some(device_id(now)) {
                        *chosen = None;
                    }
                }
                for (chosen, listed) in [
                    (&chosen.microphone, &listed.microphones),
                    (&chosen.speaker, &listed.speakers),
                ] {
                    if let Some(chosen) = chosen
                        && chosen != DEFAULT_DEVICE
                        && !listed.iter().any(|device| device.id == *chosen)
                    {
                        return refused(code::PAYLOAD, format!("No device has the id {chosen}"));
                    }
                }
                // A mute sent since didn't wait, and stands.
                if superseded() {
                    (chosen.muted, chosen.deafened) = (None, None);
                }
                ask(&chosen).await?;
            }
            (change.microphone, change.speaker) = (chosen.microphone, chosen.speaker);
            change.muted = change.muted.or(chosen.muted);
            change.deafened = change.deafened.or(chosen.deafened);
            if !settled(&*application, &change, superseded).await {
                return refused(
                    code::UNKNOWN,
                    "The call didn't take the change in time, as when no microphone opens",
                );
            }
            let devices = match devices {
                Some(devices) => devices,
                None => application.devices().await,
            };
            Ok(shapes::voice_settings(
                &application.voice().settings,
                &devices,
            ))
        }))
    }

    fn set_user_voice(&mut self, args: &Value) -> Result<Taken, Refusal> {
        let user = id(args, "user_id")?.to_owned();
        let application = self.application()?;
        {
            let snapshot = self.snapshots.borrow();
            if snapshot.user_id.as_ref() == Some(&user) {
                return refused(code::USER, "This account doesn't hear itself");
            }
            if snapshot.names.read().user_name(&user).is_none() {
                return refused(code::USER, "Invalid user id");
            }
        }
        let volume = volume(args, "volume", application.person(&user).volume)?;
        let muted = flag(args, "mute")?;
        let pan = match &args["pan"] {
            Value::Null => None,
            pan => Some([share(pan, "left")?, share(pan, "right")?]),
        };
        let client = self.id;
        self.kept = true;
        Ok(Taken::later(async move {
            if volume.is_some() || muted.is_some() || pan.is_some() {
                let ask = Ask::Person {
                    client,
                    user: user.clone(),
                    volume,
                    muted,
                    pan,
                };
                asked(&*application, ask).await?;
            }
            Ok(shapes::heard(&user, &application.person(&user)))
        }))
    }

    fn set_certified(&mut self, args: &Value) -> Result<Taken, Refusal> {
        let application = self.application()?;
        let Some(devices) = args["devices"].as_array() else {
            return refused(code::PAYLOAD, "devices must be a list");
        };
        let mut microphones = Vec::new();
        for device in devices {
            let kind = device["type"].as_str().unwrap_or_default();
            if !matches!(kind, "audioinput" | "audiooutput" | "videoinput") {
                return refused(code::PAYLOAD, "Invalid device type");
            }
            let Some(id) = device["id"].as_str() else {
                return refused(code::PAYLOAD, "A device needs an id");
            };
            // Only a microphone's processing changes what Yapfast does.
            if kind == "audioinput" {
                microphones.push(Certified {
                    id: id.to_owned(),
                    echo_cancellation: flag(device, "echo_cancellation")?.unwrap_or(false),
                    noise_suppression: flag(device, "noise_suppression")?.unwrap_or(false),
                    gain_control: flag(device, "automatic_gain_control")?.unwrap_or(false),
                });
            }
        }
        self.kept = true;
        let client = self.id;
        Ok(Taken::later(async move {
            let ask = Ask::Certified {
                client,
                devices: microphones,
            };
            asked(&*application, ask).await?;
            Ok(Value::Null)
        }))
    }

    /// Lets someone who asked to join the game do so. Only they can be
    /// invited: a program on this device mustn't write to anyone it likes.
    fn invite(&mut self, args: &Value) -> Result<Taken, Refusal> {
        let user = id(args, "user_id")?;
        let Some(party) = self.party.clone() else {
            return refused(code::NO_ACTIVITY, "The activity has no party to join");
        };
        let Some(channel) = self.join_requests.remove(user) else {
            return refused(code::JOIN_REQUEST, "This user didn't ask to join");
        };
        let host = self.host.clone();
        let client = self.client.clone();
        Ok(Taken::later(async move {
            let Some(session) = host.session.get().await else {
                return refused(code::UNAVAILABLE, "Discord isn't connected");
            };
            let sent = host
                .api
                .send_game_invite(&channel, &client, &session, &party, &message::nonce())
                .await;
            match sent {
                Ok(()) => Ok(Value::Null),
                Err(_) => refused(code::UNKNOWN, "Discord didn't take the invite"),
            }
        }))
    }

    fn subscribe(&mut self, evt: &Value, args: &Value, follow: bool) -> Result<Taken, Refusal> {
        let name = evt.as_str().unwrap_or_default();
        let Some(evt) = Evt::parse(name) else {
            return refused(code::EVENT, format!("Invalid event: {name}"));
        };
        if !evt.scopes().is_empty() {
            self.needs(evt.scopes())?;
        }
        let place = match evt.about() {
            About::Nothing => None,
            About::Guild => Some(id(args, "guild_id")?.to_owned()),
            About::Channel => Some(id(args, "channel_id")?.to_owned()),
            About::AnyCall if args["channel_id"].is_null() => None,
            About::AnyCall => Some(id(args, "channel_id")?.to_owned()),
        };
        if follow {
            let snapshot = self.snapshots.borrow();
            match (evt.about(), place.as_deref()) {
                (About::Guild, Some(guild)) if find_guild(&snapshot, guild).is_none() => {
                    return refused(code::GUILD, "Invalid guild id");
                }
                (About::Channel | About::AnyCall, Some(channel))
                    if Place::find(&snapshot, channel).is_none() =>
                {
                    return refused(code::CHANNEL, "Invalid channel id");
                }
                _ => {}
            }
        }
        let topic = Topic { evt, place };
        if follow {
            self.topics.insert(topic);
        } else {
            self.topics.remove(&topic);
        }
        self.follow();
        Ok(Taken::Now(json!({"evt": evt.name()})))
    }

    /// Ends, without a word, the subscriptions about a server or channel
    /// this account no longer sees.
    fn forget_unseen(&mut self, snapshot: &Snapshot) {
        let before = self.topics.len();
        self.topics
            .retain(|topic| match (topic.evt.about(), topic.place.as_deref()) {
                (About::Guild, Some(guild)) => find_guild(snapshot, guild).is_some(),
                (About::Channel | About::AnyCall, Some(channel)) => {
                    Place::find(snapshot, channel).is_some()
                }
                _ => true,
            });
        if self.topics.len() != before {
            self.follow();
        }
    }

    fn follows(&self, what: impl Fn(Evt) -> bool) -> bool {
        self.topics.iter().any(|topic| what(topic.evt))
    }

    fn follows_about(&self, evt: Evt, place: &str) -> bool {
        self.topics
            .iter()
            .any(|topic| topic.evt == evt && topic.place.as_deref() == Some(place))
    }

    /// Starts following what the subscriptions need, from how it is now, and
    /// stops following the rest.
    fn follow(&mut self) {
        let snapshot = self.snapshots.borrow().clone();
        let host = self.host.clone();
        let application = application(&host);
        if self.follows(Evt::of_messages) {
            self.messages
                .get_or_insert_with(|| host.tap.messages.subscribe());
        } else {
            self.messages = None;
        }
        // Discord sends a large server's messages only to those who ask.
        let mut guilds: HashSet<&str> = self
            .topics
            .iter()
            .filter(|topic| {
                matches!(
                    topic.evt,
                    Evt::MessageCreate | Evt::MessageUpdate | Evt::MessageDelete
                )
            })
            .filter_map(|topic| Place::find(&snapshot, topic.place.as_deref()?)?.guild())
            .collect();
        self.followed
            .retain(|guild, _| guilds.remove(guild.as_str()));
        for guild in guilds {
            self.followed
                .insert(guild.to_owned(), host.follow_messages(guild));
        }
        // A revoked token ends what it gave.
        if self.grant.is_some() || self.follows(Evt::of_account) {
            self.account
                .get_or_insert_with(|| host.tap.account.subscribe());
        } else {
            self.account = None;
        }
        if self.follows(Evt::of_voice) {
            if self.changes.is_none()
                && let Some(application) = application
            {
                self.changes = Some(application.changes());
                self.known.voice = application.voice();
                self.known.pings = application.pings();
                self.pings_due = Instant::now() + PINGED;
            }
        } else {
            self.changes = None;
        }
        self.known.user = if self.follows(|evt| evt == Evt::CurrentUserUpdate) {
            match std::mem::take(&mut self.known.user) {
                Value::Null => shapes::own_user(&snapshot),
                user => user,
            }
        } else {
            Value::Null
        };
        if !self.follows(|evt| evt == Evt::ChannelCreate) {
            self.new_channels.clear();
        }
        if self.follows(|evt| evt == Evt::GuildCreate) {
            self.known
                .guilds
                .get_or_insert_with(|| guild_ids(&snapshot));
        } else {
            self.known.guilds = None;
        }
        if self.follows(|evt| evt == Evt::RelationshipUpdate) {
            self.known
                .relationships
                .get_or_insert_with(|| shapes::relationships(&snapshot, &self.client));
        } else {
            self.known.relationships = None;
        }
        let topics = &self.topics;
        let about = |place: &String, what: &dyn Fn(Evt) -> bool| {
            topics
                .iter()
                .any(|topic| what(topic.evt) && topic.place.as_ref() == Some(place))
        };
        self.known
            .guild_status
            .retain(|guild, _| about(guild, &|evt| evt == Evt::GuildStatus));
        self.known
            .voice_states
            .retain(|channel, _| about(channel, &Evt::voice_state));
        for topic in topics {
            let Some(place) = &topic.place else { continue };
            if topic.evt == Evt::GuildStatus {
                self.known
                    .guild_status
                    .entry(place.clone())
                    .or_insert_with(|| {
                        find_guild(&snapshot, place).map_or(Value::Null, shapes::guild)
                    });
            } else if topic.evt.voice_state() {
                self.known
                    .voice_states
                    .entry(place.clone())
                    .or_insert_with(|| shapes::voice_states(&snapshot, place, application));
            }
        }
    }

    fn tell(&mut self, evt: Evt, data: Value) {
        self.frames.push_back(Frame::Answer(json!({
            "cmd": "DISPATCH",
            "evt": evt.name(),
            "nonce": null,
            "data": data,
        })));
    }

    /// Waits for the next frame to send. Cancel safe.
    pub async fn next(&mut self) -> Frame {
        loop {
            let left = self.grant.as_ref().map(Grant::left);
            if left.is_some_and(|left| left.is_zero()) {
                self.end(TOKEN_REVOKED, "Token expired");
            }
            if !self.rechecking && self.stale() {
                self.check_again();
            }
            if let Some(frame) = self.frames.pop_front() {
                return frame;
            }
            // While Discord is asked again, what needs a scope waits.
            let hears = !self.rechecking;
            let follows_snapshots = self.follows(Evt::of_snapshots) || self.grant.is_some();
            let follows_pings = hears
                && self.known.voice.connection == Connection::Connected
                && self.follows(|evt| evt == Evt::VoiceConnectionStatus);
            tokio::select! {
                biased;
                // First, as a new session's makes the rest wait.
                Ok(()) = self.snapshots.changed(), if follows_snapshots => self.snapshot_changed(),
                told = heard(&mut self.account) => match told {
                    Some(told) => self.account_event(&told),
                    None => self.check_again(),
                },
                Some(finished) = self.waiting.next() => self.finished(finished),
                Some(finished) = self.scoped_waiting.next(), if hears => self.finished(finished),
                told = heard(&mut self.messages), if hears => {
                    if let Some(told) = told {
                        self.message(&told);
                    }
                }
                () = tokio::time::sleep(left.unwrap_or_default()), if left.is_some() => {}
                Some(()) = async {
                    match &mut self.changes {
                        Some(changes) => changes.next().await,
                        None => std::future::pending().await,
                    }
                }, if hears => self.voice_changed(),
                () = tokio::time::sleep_until(self.pings_due), if follows_pings => {
                    self.pings_due = Instant::now() + PINGED;
                    self.connection_changed(false);
                }
                else => std::future::pending().await,
            }
        }
    }

    fn finished(&mut self, finished: Finished) {
        match finished {
            Finished::Command { cmd, nonce, result } => {
                let result = result.map(|done| match done {
                    Done::Data(data) => data,
                    Done::Code { data, scopes } => {
                        for scope in scopes {
                            if !self.approved.contains(&scope) {
                                self.approved.push(scope);
                            }
                        }
                        data
                    }
                    Done::Authorized {
                        grant,
                        data,
                        account,
                        missed,
                    } => {
                        self.account.get_or_insert(account);
                        self.take_grant(grant);
                        if missed {
                            self.check_again();
                        }
                        data
                    }
                });
                self.frames.push_back(answer(&cmd, &nonce, result));
            }
            Finished::Checked { token, grant } => {
                self.rechecking = false;
                // An app may have sent another token meanwhile.
                if let Some(now) = self.grant.as_ref().filter(|now| now.token == token) {
                    match grant {
                        // Commands may wait for what it no longer gives.
                        Some(grant)
                            if now.scopes.iter().all(|scope| grant.scopes.contains(scope)) =>
                        {
                            self.take_grant(grant);
                        }
                        _ => {
                            self.end(TOKEN_REVOKED, "Token revoked");
                            return;
                        }
                    }
                }
                if std::mem::take(&mut self.check_due) {
                    self.check_again();
                }
                // What the session told meanwhile, from where it was before.
                self.snapshots.mark_changed();
            }
            Finished::Devices(devices) => {
                self.settings_due = false;
                let Some(application) = self.host.application.get().cloned() else {
                    return;
                };
                let settings = application.voice().settings;
                if settings != self.known.voice.settings
                    && self.follows(|evt| evt == Evt::VoiceSettingsUpdate)
                {
                    let data = shapes::voice_settings(&settings, &devices);
                    self.known.voice.settings = settings;
                    self.tell(Evt::VoiceSettingsUpdate, data);
                }
            }
        }
    }

    fn message(&mut self, told: &Told) {
        let data = &told.data;
        let channel = data["channel_id"].as_str().unwrap_or_default();
        let snapshot = self.snapshots.borrow().clone();
        let evt = match told.event {
            Event::MessageCreate => Evt::MessageCreate,
            Event::MessageUpdate => Evt::MessageUpdate,
            _ => Evt::MessageDelete,
        };
        if self.follows_about(evt, channel) {
            if Place::find(&snapshot, channel).is_none() {
                self.forget_unseen(&snapshot);
            } else if evt == Evt::MessageDelete {
                let ids = data["ids"].as_array().map(Vec::as_slice);
                for id in ids.unwrap_or(std::slice::from_ref(&data["id"])) {
                    self.tell(evt, json!({"channel_id": channel, "message": {"id": id}}));
                }
            } else {
                let message = shapes::message(data, data["guild_id"].as_str(), &snapshot);
                self.tell(evt, json!({"channel_id": channel, "message": message}));
            }
        }
        if told.event != Event::MessageCreate {
            return;
        }
        if told.notifies && self.follows(|evt| evt == Evt::NotificationCreate) {
            self.tell(
                Evt::NotificationCreate,
                shapes::notification(data, &snapshot),
            );
        }
        let author = data["author"]["id"].as_str().unwrap_or_default();
        let application = data["application"]["id"]
            .as_str()
            .or_else(|| data["application_id"].as_str());
        if application != Some(&self.client) || snapshot.user_id.as_deref() == Some(author) {
            return;
        }
        const JOIN: u64 = 1;
        const JOIN_REQUEST: u64 = 5;
        let evt = match data["activity"]["type"].as_u64() {
            Some(JOIN) => Evt::ActivityInvite,
            Some(JOIN_REQUEST) => Evt::ActivityJoinRequest,
            _ => return,
        };
        if !self.follows(|followed| followed == evt) {
            return;
        }
        // Invites go only to who asked in a DM.
        if evt == Evt::ActivityJoinRequest && data["guild_id"].is_null() {
            self.join_requests
                .insert(author.to_owned(), channel.to_owned());
        }
        self.tell(evt, shapes::game_invite(data, &self.client));
    }

    fn account_event(&mut self, told: &Told) {
        let data = &told.data;
        match told.event {
            Event::OAuth2TokenRevoke | Event::OAuth2TokenDelete => {
                let Some(grant) = &self.grant else { return };
                if grant.revoked_by(told) || Grant::deleted_by(told, &self.client) {
                    self.end(TOKEN_REVOKED, "Token revoked");
                } else if grant.maybe_revoked_by(told, &self.client) {
                    self.check_again();
                }
            }
            Event::ChannelCreate if self.follows(|evt| evt == Evt::ChannelCreate) => {
                if let Some(channel) = data["id"].as_str() {
                    self.new_channels.push((Instant::now(), channel.to_owned()));
                    // Otherwise the next snapshot lists it.
                    if !self.rechecking {
                        self.list_new_channels();
                    }
                }
            }
            Event::EntitlementCreate | Event::EntitlementDelete
                if data["application_id"] == self.client.as_str() =>
            {
                let evt = if told.event == Event::EntitlementCreate {
                    Evt::EntitlementCreate
                } else {
                    Evt::EntitlementDelete
                };
                if self.follows(|followed| followed == evt) {
                    self.tell(evt, json!({"entitlement": data}));
                }
            }
            _ => {}
        }
    }

    /// Tells of the new channels a snapshot lists by now, by the names it
    /// gives them; one this account can't see never is.
    fn list_new_channels(&mut self) {
        let snapshot = self.snapshots.borrow().clone();
        for (at, channel) in std::mem::take(&mut self.new_channels) {
            match Place::find(&snapshot, &channel) {
                Some(place) => self.tell(Evt::ChannelCreate, place.row()),
                None if at.elapsed() < LISTING => self.new_channels.push((at, channel)),
                None => {}
            }
        }
    }

    fn snapshot_changed(&mut self) {
        let snapshot = self.snapshots.borrow_and_update().clone();
        if self.grant.is_some() && matches!(snapshot.status, Status::Stopped { .. }) {
            self.end(CLOSE_NORMAL, "Discord stopped");
            return;
        }
        // Told once Discord says the token still holds.
        if self.rechecking || self.stale() {
            return;
        }
        self.forget_unseen(&snapshot);
        if !self.known.user.is_null() {
            let user = shapes::own_user(&snapshot);
            if user != self.known.user {
                self.known.user = user.clone();
                self.tell(Evt::CurrentUserUpdate, user);
            }
        }
        if let Some(told) = &mut self.known.guilds {
            let now = guild_ids(&snapshot);
            let joined: Vec<Value> = snapshot
                .servers
                .iter()
                .filter(|server| !told.contains(&server.server.id))
                .map(shapes::guild)
                .collect();
            *told = now;
            for guild in joined {
                self.tell(Evt::GuildCreate, guild);
            }
        }
        let mut changed = Vec::new();
        for (guild, told) in &mut self.known.guild_status {
            if let Some(server) = find_guild(&snapshot, guild) {
                let now = shapes::guild(server);
                if now != *told {
                    changed.push(json!({"guild": now, "online": 0}));
                    *told = now;
                }
            }
        }
        for status in changed {
            self.tell(Evt::GuildStatus, status);
        }
        if let Some(told) = self.known.relationships.take() {
            let now = shapes::relationships(&snapshot, &self.client);
            for (user, relationship) in &now {
                if told.get(user) != Some(relationship) {
                    self.tell(Evt::RelationshipUpdate, relationship.clone());
                }
            }
            for (user, was) in told {
                if !now.contains_key(&user) {
                    self.tell(Evt::RelationshipUpdate, shapes::no_relationship(was));
                }
            }
            self.known.relationships = Some(now);
        }
        self.list_new_channels();
        self.voice_states_changed(&snapshot);
    }

    fn voice_states_changed(&mut self, snapshot: &Snapshot) {
        let host = self.host.clone();
        let mut events = Vec::new();
        for (channel, told) in &mut self.known.voice_states {
            let now = shapes::voice_states(snapshot, channel, application(&host));
            for (user, state) in &now {
                match told.remove(user) {
                    None => events.push((Evt::VoiceStateCreate, channel.clone(), state.clone())),
                    Some(was) if was != *state => {
                        events.push((Evt::VoiceStateUpdate, channel.clone(), state.clone()));
                    }
                    Some(_) => {}
                }
            }
            for state in std::mem::take(told).into_values() {
                events.push((Evt::VoiceStateDelete, channel.clone(), state));
            }
            *told = now;
        }
        for (evt, channel, state) in events {
            if self.follows_about(evt, &channel) {
                self.tell(evt, state);
            }
        }
    }

    fn voice_changed(&mut self) {
        let Some(application) = self.host.application.get().cloned() else {
            return;
        };
        let snapshot = self.snapshots.borrow().clone();
        self.forget_unseen(&snapshot);
        let now = application.voice();
        let was = std::mem::take(&mut self.known.voice);
        let settings_changed = now.settings != was.settings;
        let connection_changed = now.connection != was.connection || now.host != was.host;
        let moved = now.channel != was.channel;
        let follows_settings = self.follows(|evt| evt == Evt::VoiceSettingsUpdate);
        self.known.voice = now.clone();
        if follows_settings {
            // Told once the devices are listed.
            self.known.voice.settings = was.settings.clone();
        }
        self.speaking_changed(&was, &now);
        if moved && self.follows(|evt| evt == Evt::VoiceChannelSelect) {
            self.tell(
                Evt::VoiceChannelSelect,
                shapes::selected_channel(now.channel.as_ref()),
            );
        }
        if connection_changed {
            self.connection_changed(true);
        }
        if settings_changed && follows_settings && !self.settings_due {
            self.settings_due = true;
            self.scoped_waiting.push(Box::pin(async move {
                Finished::Devices(application.devices().await)
            }));
        }
        self.voice_states_changed(&snapshot);
    }

    fn connection_changed(&mut self, state: bool) {
        let Some(application) = self.host.application.get().cloned() else {
            return;
        };
        let pings = application.pings();
        if (state || pings != self.known.pings)
            && self.follows(|evt| evt == Evt::VoiceConnectionStatus)
        {
            let status = shapes::connection_status(&self.known.voice, &pings);
            self.tell(Evt::VoiceConnectionStatus, status);
        }
        self.known.pings = pings;
    }

    fn speaking_changed(&mut self, was: &Voice, now: &Voice) {
        let speaking = |voice: &Voice| -> Vec<(String, String)> {
            let Some((_, channel)) = &voice.channel else {
                return Vec::new();
            };
            voice
                .speaking
                .iter()
                .map(|user| (channel.clone(), user.clone()))
                .collect()
        };
        let (was, now) = (speaking(was), speaking(now));
        let changes = [
            (Evt::SpeakingStop, &was, &now),
            (Evt::SpeakingStart, &now, &was),
        ];
        for (evt, these, those) in changes {
            for (channel, user) in these.iter().filter(|one| !those.contains(one)) {
                let any = Topic { evt, place: None };
                if self.topics.contains(&any) || self.follows_about(evt, channel) {
                    self.tell(evt, json!({"channel_id": channel, "user_id": user}));
                }
            }
        }
    }
}

/// A command's answer now, or the work that makes it.
enum Taken {
    Now(Value),
    Later(BoxFuture<'static, Result<Done, Refusal>>),
}

impl Taken {
    fn later(work: impl Future<Output = Result<Value, Refusal>> + Send + 'static) -> Self {
        Self::Later(Box::pin(async move { work.await.map(Done::Data) }))
    }
}

fn answer(cmd: &str, nonce: &Value, result: Result<Value, Refusal>) -> Frame {
    Frame::Answer(match result {
        Ok(data) => json!({"cmd": cmd, "nonce": nonce, "evt": null, "data": data}),
        Err(Refusal { code, message }) => json!({
            "cmd": cmd, "nonce": nonce, "evt": "ERROR",
            "data": {"code": code, "message": message},
        }),
    })
}

fn application(host: &Host) -> Option<&dyn Application> {
    host.application.get().map(|application| &**application)
}

async fn asked(application: &dyn Application, ask: Ask) -> Result<(), Refusal> {
    application.ask(ask).await.map_err(|message| Refusal {
        code: code::UNKNOWN,
        message,
    })
}

/// A channel in full, with its messages if the client `reads` them and they
/// load.
async fn full(host: &Host, channel: &str, reads: bool) -> Value {
    let reads = reads && {
        let snapshot = host.snapshots.borrow();
        Place::find(&snapshot, channel).is_some_and(|place| place.has_messages())
    };
    // Read by the app, not the person: Discord hears of no reading.
    let newest = if reads {
        host.newest(channel).await.ok()
    } else {
        None
    };
    // Found again, as the account may no longer see it once they came.
    let snapshot = host.snapshots.borrow().clone();
    let Some(place) = Place::find(&snapshot, channel) else {
        return Value::Null;
    };
    let mut full = place.full(&snapshot, application(host));
    if let Some(newest) = newest {
        full["messages"] = newest
            .iter()
            .rev()
            .map(|message| shapes::message(message, place.guild(), &snapshot))
            .collect();
    }
    full
}

fn find_guild<'a>(snapshot: &'a Snapshot, guild: &str) -> Option<&'a crate::marked::MarkedServer> {
    snapshot
        .servers
        .iter()
        .find(|server| server.server.id == guild)
}

fn guild_ids(snapshot: &Snapshot) -> HashSet<String> {
    snapshot
        .servers
        .iter()
        .map(|server| server.server.id.clone())
        .collect()
}

/// The next event; none for one a client this far behind missed.
async fn heard(events: &mut Option<broadcast::Receiver<Arc<Told>>>) -> Option<Arc<Told>> {
    match events {
        Some(receiver) => match receiver.recv().await {
            Ok(told) => Some(told),
            Err(broadcast::error::RecvError::Lagged(_)) => None,
            Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
        },
        None => std::future::pending().await,
    }
}

/// What a channel is selected for.
#[derive(Clone, Copy)]
enum Opens {
    Call,
    Messages,
}

/// Waits for a channel this account sees, and which has what it `opens`; its
/// server.
async fn known_channel(
    snapshots: &mut watch::Receiver<Arc<Snapshot>>,
    channel: &str,
    wait: Duration,
    opens: Opens,
) -> Result<String, Refusal> {
    let known = snapshots.wait_for(|snapshot| Place::find(snapshot, channel).is_some());
    let Ok(Ok(snapshot)) = tokio::time::timeout(wait, known).await else {
        return if wait.is_zero() {
            refused(code::CHANNEL, "Invalid channel id")
        } else {
            refused(
                code::CHANNEL_TIMED_OUT,
                "Request to select channel timed out",
            )
        };
    };
    let place = Place::find(&snapshot, channel).filter(|place| match opens {
        Opens::Call => place.calls(),
        Opens::Messages => place.reads(),
    });
    match place {
        Some(place) => Ok(place.guild().unwrap_or(PRIVATE).to_owned()),
        None => refused(code::CHANNEL, "Invalid channel type"),
    }
}

/// Waits a moment for what the call itself changes, on its own thread;
/// whether it shows. A mute or deafening `superseded` by a later one needn't.
async fn settled(
    application: &dyn Application,
    change: &Change,
    superseded: impl Fn() -> bool,
) -> bool {
    let mut changes = application.changes();
    let shows = |now: &crate::rpc_client::Settings| {
        // Deafened, the microphone is off whatever was asked.
        let muted = change.muted.filter(|_| change.deafened != Some(true));
        let switched = muted.is_none_or(|muted| now.muted == muted)
            && change
                .deafened
                .is_none_or(|deafened| now.deafened == deafened);
        (switched || superseded())
            && change
                .microphone
                .as_deref()
                .is_none_or(|id| id == device_id(&now.microphone))
            && change
                .speaker
                .as_deref()
                .is_none_or(|id| id == device_id(&now.speaker))
    };
    let _ = tokio::time::timeout(SETTLING, async {
        while !shows(&application.voice().settings) && changes.next().await.is_some() {}
    })
    .await;
    shows(&application.voice().settings)
}

fn id<'a>(args: &'a Value, key: &str) -> Result<&'a str, Refusal> {
    match args[key].as_str().filter(|id| snowflake(id)) {
        Some(id) => Ok(id),
        None => refused(code::PAYLOAD, format!("{key} must be an id")),
    }
}

fn flag(args: &Value, key: &str) -> Result<Option<bool>, Refusal> {
    match &args[key] {
        Value::Null => Ok(None),
        Value::Bool(on) => Ok(Some(*on)),
        _ => refused(code::PAYLOAD, format!("{key} must be a boolean")),
    }
}

fn wait(args: &Value) -> Result<Duration, Refusal> {
    match &args["timeout"] {
        Value::Null => Ok(Duration::ZERO),
        timeout => match timeout.as_u64().filter(|seconds| *seconds <= LONGEST_WAIT) {
            Some(seconds) => Ok(Duration::from_secs(seconds)),
            None => refused(code::PAYLOAD, "timeout must be from 0 to 60"),
        },
    }
}

fn number(args: &Value, key: &str, least: f64, most: f64) -> Result<Option<f64>, Refusal> {
    match &args[key] {
        Value::Null => Ok(None),
        value => match value
            .as_f64()
            .filter(|value| (least..=most).contains(value))
        {
            Some(value) => Ok(Some(value)),
            None => refused(
                code::PAYLOAD,
                format!("{key} must be from {least} to {most}"),
            ),
        },
    }
}

/// A volume to set. Yapfast's sliders go past Discord's most, and the volume
/// they gave may be sent back.
fn volume(args: &Value, key: &str, now: f32) -> Result<Option<u16>, Refusal> {
    const MOST: f64 = 200.0;
    if args[key]
        .as_f64()
        .is_some_and(|value| value > MOST && (value - f64::from(now)).abs() < 0.5)
    {
        return Ok(None);
    }
    Ok(number(args, key, 0.0, MOST)?.map(|value| value.round() as u16))
}

fn device_id(chosen: &Option<String>) -> &str {
    chosen.as_deref().unwrap_or(DEFAULT_DEVICE)
}

fn share(pan: &Value, side: &str) -> Result<f32, Refusal> {
    match number(pan, side, 0.0, 1.0)? {
        Some(value) => Ok(value as f32),
        None => refused(code::PAYLOAD, format!("pan needs {side}")),
    }
}

/// What SET_VOICE_SETTINGS changes. Setting something Yapfast can't change
/// to another value is refused rather than ignored; an app may send back all
/// it read.
/// `settling`: an earlier mute or deafening may not show in `now` yet.
fn voice_change(
    args: &Value,
    now: &crate::rpc_client::Settings,
    settling: bool,
) -> Result<Change, Refusal> {
    if !args.is_object() {
        return refused(code::PAYLOAD, "args must be an object");
    }
    // Compared with the device chosen once it's applied.
    let device = |io: &Value| -> Result<Option<String>, Refusal> {
        match &io["device_id"] {
            Value::Null => Ok(None),
            Value::String(id) => Ok(Some(id.clone())),
            _ => refused(code::PAYLOAD, "device_id must be text"),
        }
    };
    let mode = &args["mode"];
    let fixed = [
        (
            "echo_cancellation",
            &args["echo_cancellation"],
            json!(now.echo_cancellation),
        ),
        ("silence_warning", &args["silence_warning"], json!(false)),
        ("mode.auto_threshold", &mode["auto_threshold"], json!(false)),
        ("mode.shortcut", &mode["shortcut"], shapes::shortcut(now)),
    ];
    for (name, wanted, is) in fixed {
        if !wanted.is_null() && *wanted != is {
            return refused(
                code::PAYLOAD,
                format!("Yapfast can't change {name} over RPC"),
            );
        }
    }
    let push_to_talk = match &mode["type"] {
        Value::Null => None,
        kind if kind == "PUSH_TO_TALK" => Some(true),
        kind if kind == "VOICE_ACTIVITY" => Some(false),
        _ => return refused(code::PAYLOAD, "Invalid mode type"),
    };
    let (mut muted, mut deafened) = (flag(args, "mute")?, flag(args, "deaf")?);
    // Deafened, the microphone reads as muted. Sent back together they
    // aren't a mute of its own, which would outlast the deafening.
    if !settling && (muted, deafened) == (Some(now.muted), Some(now.deafened)) {
        (muted, deafened) = (None, None);
    }
    Ok(Change {
        microphone: device(&args["input"])?,
        speaker: device(&args["output"])?,
        microphone_volume: volume(&args["input"], "volume", now.microphone_volume)?,
        speaker_volume: volume(&args["output"], "volume", now.speaker_volume)?,
        push_to_talk,
        threshold: number(mode, "threshold", -100.0, 0.0)?.map(|value| value.round() as i32),
        release_delay: number(mode, "delay", 0.0, 2000.0)?.map(|value| value.round() as u32),
        gain_control: flag(args, "automatic_gain_control")?,
        noise_suppression: flag(args, "noise_suppression")?,
        qos: flag(args, "qos")?,
        muted,
        deafened,
    })
}
