//! What Discord's RPC server (`rpc.rs`) needs from the application around
//! it: the call and its settings, which this crate doesn't hold, and the
//! window, where the person agrees to what an app asks for.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use futures_util::{future::BoxFuture, stream::BoxStream};
use serde_json::Value;
use tokio::sync::{broadcast, watch};

use crate::{
    api::{Api, PAGE},
    event::Event,
    limits::Window,
    service::{SessionId, Snapshot},
};

/// The id of the system's own microphone or speakers, whichever they are.
pub const DEFAULT_DEVICE: &str = "default";

/// The application RPC clients control. Reading takes no part of the window's
/// thread; asking waits for it.
pub trait Application: Send + Sync {
    /// The call and the voice settings as they are now.
    fn voice(&self) -> Voice;

    /// How this account hears someone in calls, by Discord user id.
    fn person(&self, user: &str) -> Person;

    /// The call's pings over the last few minutes, oldest first, in ms.
    fn pings(&self) -> Vec<u16>;

    fn devices(&self) -> BoxFuture<'static, Devices>;

    /// Ticks whenever [`Self::voice`] or [`Self::person`] may have changed.
    fn changes(&self) -> BoxStream<'static, ()>;

    /// Shows the person what an application's authorization, by its query,
    /// asks for, and makes it once they agree: the code Discord gives.
    fn authorize(&self, query: String) -> BoxFuture<'static, Result<String, String>>;

    /// Does what an app asks, whether or not the answer is awaited; why not,
    /// in words for its developer.
    fn ask(&self, ask: Ask) -> BoxFuture<'static, Result<(), String>>;
}

/// The call this account is in on this device, and the voice settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    /// In a call on this device, also one that isn't Discord's.
    pub in_call: bool,
    /// The call's server, [`crate::ready::PRIVATE`] for a DM's, and channel,
    /// from joining it until it's left.
    pub channel: Option<(String, String)>,
    pub connection: Connection,
    /// The voice server's host, while connected.
    pub host: Option<Arc<str>>,
    /// Who speaks in the call now, by user id.
    pub speaking: Vec<String>,
    pub settings: Settings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
}

/// The voice settings, volumes as the percentages of Discord's sliders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// The devices chosen; none for the system's default.
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    pub microphone_volume: f32,
    pub speaker_volume: f32,
    pub push_to_talk: bool,
    /// The quietest speech voice activity sends, in dBFS.
    pub threshold: f32,
    /// Push to talk's keys, and its release delay in ms.
    pub keys: Vec<Key>,
    pub release_delay: u32,
    pub gain_control: bool,
    pub echo_cancellation: bool,
    pub noise_suppression: bool,
    pub qos: bool,
    pub muted: bool,
    pub deafened: bool,
}

/// A key of a keybind, by its scan code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub kind: KeyKind,
    pub code: u32,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Keyboard = 0,
    Mouse = 1,
    Modifier = 2,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub microphones: Vec<Device>,
    pub speakers: Vec<Device>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// How this account hears someone in calls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Person {
    /// As their volume slider's percentage.
    pub volume: f32,
    pub muted: bool,
    pub pan: [f32; 2],
}

/// What an app asks of the application.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Join a voice channel or a DM's call, leaving any other with `force`,
    /// and show it with `show`.
    Join {
        guild: String,
        channel: String,
        force: bool,
        show: bool,
    },
    Leave,
    /// Show a channel or a DM, or with none, the friends page.
    Show(Option<(String, String)>),
    /// Change the voice settings, for the RPC client with this number.
    Voice {
        client: u64,
        change: Change,
    },
    Person {
        client: u64,
        user: String,
        volume: Option<u16>,
        muted: Option<bool>,
        pan: Option<[f32; 2]>,
    },
    /// The certified devices this client connects, in place of those it said
    /// before.
    Certified {
        client: u64,
        devices: Vec<Certified>,
    },
    /// This client is gone, and what it changed for as long as it's there
    /// goes too. `ended`: Yapfast ended its connection, rather than the app.
    Gone {
        client: u64,
        ended: bool,
    },
}

/// Changes to the voice settings; what's none stays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    /// A device's id, or [`DEFAULT_DEVICE`].
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    pub microphone_volume: Option<u16>,
    pub speaker_volume: Option<u16>,
    pub push_to_talk: Option<bool>,
    pub threshold: Option<i32>,
    pub release_delay: Option<u32>,
    pub gain_control: Option<bool>,
    pub noise_suppression: Option<bool>,
    pub qos: Option<bool>,
    pub muted: Option<bool>,
    pub deafened: Option<bool>,
}

impl Change {
    /// Whether its mute or deafening may open the microphone.
    pub fn opens(&self) -> bool {
        self.muted != Some(true)
            && self.deafened != Some(true)
            && (self.muted.is_some() || self.deafened.is_some())
    }
}

/// A microphone whose maker says which processing it does itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certified {
    pub id: String,
    pub echo_cancellation: bool,
    pub noise_suppression: bool,
    pub gain_control: bool,
}

/// What the RPC server reaches: the account, and the application once it said
/// it's there ([`crate::service::Discord::serve_rpc`]).
pub(crate) struct Host {
    pub api: Arc<Api>,
    pub snapshots: watch::Receiver<Arc<Snapshot>>,
    pub tap: Tap,
    pub session: SessionId,
    pub application: OnceLock<Arc<dyn Application>>,
    /// The access tokens Discord was asked about lately, by every client:
    /// any program can send wrong ones, and Discord blocks who asks with too
    /// many.
    pub token_checks: Mutex<Window>,
    /// Channels' newest messages, as Discord gave them to RPC clients lately.
    pub newest_messages: Mutex<NewestMessages>,
    /// The servers RPC clients follow messages of, and how many follow each;
    /// the session subscribes to them.
    pub followed: watch::Sender<Followed>,
    /// Whether the account stopped, which ends the RPC server.
    pub stopped: watch::Sender<bool>,
}

/// How long Discord's answer for a channel's newest messages answers RPC
/// clients again: an app may ask for them over and over.
const NEWEST_KEPT: Duration = Duration::from_secs(5);

/// A channel's newest messages and when Discord gave them, locked while
/// Discord is asked.
pub(crate) type Newest = Arc<tokio::sync::Mutex<Option<(Instant, Arc<[Value]>)>>>;

#[derive(Default)]
pub(crate) struct NewestMessages {
    channels: HashMap<String, Newest>,
    /// Taken while Discord is asked for any channel's: an app that walks
    /// every channel mustn't run the account into Discord's limits.
    asking: Arc<tokio::sync::Mutex<()>>,
}

pub(crate) type Followed = HashMap<String, usize>;

impl Host {
    /// A channel's newest [`PAGE`] messages, newest first: for
    /// [`NEWEST_KEPT`] as Discord last gave them, and asked for one channel
    /// at a time.
    pub async fn newest(&self, channel: &str) -> anyhow::Result<Arc<[Value]>> {
        let (newest, asking) = {
            let mut kept = self
                .newest_messages
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let asking = kept.asking.clone();
            let kept = &mut kept.channels;
            // Those nobody waits for go once they're old.
            kept.retain(|_, newest| {
                Arc::get_mut(newest).is_none_or(|newest| {
                    newest
                        .get_mut()
                        .as_ref()
                        .is_some_and(|(at, _)| at.elapsed() < NEWEST_KEPT)
                })
            });
            let newest = if let Some(newest) = kept.get(channel) {
                newest.clone()
            } else {
                let newest = Newest::default();
                kept.insert(channel.to_owned(), newest.clone());
                newest
            };
            (newest, asking)
        };
        let api = self.api.clone();
        let channel = channel.to_owned();
        // On its own, as a client whose work waits for its token to be
        // checked would keep the locks from every other.
        tokio::spawn(async move {
            let mut kept = newest.lock().await;
            if let Some((at, messages)) = kept.as_ref()
                && at.elapsed() < NEWEST_KEPT
            {
                return Ok(messages.clone());
            }
            let _turn = asking.lock().await;
            let messages: Arc<[Value]> = api.newest(&channel, PAGE).await?.into();
            *kept = Some((Instant::now(), messages.clone()));
            Ok(messages)
        })
        .await?
    }

    /// Has the session subscribe to a server, as large servers send messages
    /// only to subscribers, until every one given for it is dropped.
    pub fn follow_messages(&self, guild: &str) -> FollowedServer {
        self.followed.send_if_modified(|followed| {
            if let Some(count) = followed.get_mut(guild) {
                *count += 1;
                false
            } else {
                followed.insert(guild.to_owned(), 1);
                true
            }
        });
        FollowedServer {
            followed: self.followed.clone(),
            guild: guild.to_owned(),
        }
    }
}

/// An RPC client following a server's messages; see [`Host::follow_messages`].
pub(crate) struct FollowedServer {
    followed: watch::Sender<Followed>,
    guild: String,
}

impl Drop for FollowedServer {
    fn drop(&mut self) {
        // A subscription can't be taken back: the session just doesn't
        // subscribe again.
        self.followed.send_if_modified(|followed| {
            if let Some(count) = followed.get_mut(&self.guild) {
                *count -= 1;
                if *count == 0 {
                    followed.remove(&self.guild);
                }
            }
            false
        });
    }
}

/// The most tokens to check within ten minutes. An app sends one as it
/// connects.
const TOKEN_CHECKS: usize = 60;

pub(crate) fn token_checks() -> Mutex<Window> {
    Mutex::new(Window::new(TOKEN_CHECKS, Duration::from_secs(10 * 60)))
}

#[cfg(test)]
impl Host {
    pub fn fixture(api: Api, snapshots: watch::Receiver<Arc<Snapshot>>) -> Self {
        Self {
            api: Arc::new(api),
            snapshots,
            tap: Tap::default(),
            session: SessionId::fixture(),
            application: OnceLock::new(),
            token_checks: token_checks(),
            newest_messages: Mutex::default(),
            followed: watch::Sender::new(Default::default()),
            stopped: watch::Sender::new(false),
        }
    }
}

/// Gateway events as they came, for the RPC clients that follow them: with
/// none, nothing is copied.
#[derive(Clone)]
pub(crate) struct Tap {
    /// Messages, apart from the rest, as they're most of the gateway's events.
    pub messages: broadcast::Sender<Arc<Told>>,
    pub account: broadcast::Sender<Arc<Told>>,
}

/// A gateway event in the [`Tap`].
pub(crate) struct Told {
    pub event: Event,
    pub data: Value,
    /// A new message that notifies this account, by its settings.
    pub notifies: bool,
}

/// Events held for a client that's behind; it misses the oldest past these.
const MESSAGES: usize = 128;
const ACCOUNT: usize = 16;

impl Default for Tap {
    fn default() -> Self {
        Self {
            messages: broadcast::channel(MESSAGES).0,
            account: broadcast::channel(ACCOUNT).0,
        }
    }
}

impl Tap {
    pub fn tell(&self, event: Event, data: Value, notifies: bool) {
        let followers = match event {
            Event::MessageCreate
            | Event::MessageUpdate
            | Event::MessageDelete
            | Event::MessageDeleteBulk => &self.messages,
            Event::ChannelCreate
            | Event::EntitlementCreate
            | Event::EntitlementDelete
            | Event::OAuth2TokenRevoke
            | Event::OAuth2TokenDelete => &self.account,
            _ => return,
        };
        if followers.receiver_count() > 0 {
            let _ = followers.send(Arc::new(Told {
                event,
                data,
                notifies,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::mpsc,
    };

    use super::*;

    #[tokio::test]
    async fn a_server_is_followed_until_its_last_follower_goes() {
        let (_snapshots, snapshots) = watch::channel(Arc::default());
        let host = Host::fixture(Api::anonymous().unwrap(), snapshots);
        let mut followed = host.followed.subscribe();
        let first = host.follow_messages("10");
        assert!(followed.has_changed().unwrap());
        assert_eq!(followed.borrow_and_update().get("10"), Some(&1));
        // Another follower of the same server asks nothing new of the session.
        let second = host.follow_messages("10");
        assert!(!followed.has_changed().unwrap());
        drop(first);
        assert_eq!(followed.borrow().get("10"), Some(&1));
        drop(second);
        assert!(followed.borrow().is_empty());
    }

    /// Discord's answers to history requests, each a channel's one message,
    /// and the channels asked; a request waits for `answer`.
    fn history(
        answer: watch::Receiver<bool>,
    ) -> (
        Api,
        mpsc::UnboundedReceiver<String>,
        tokio::task::JoinHandle<()>,
    ) {
        let http = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        http.set_nonblocking(true).unwrap();
        let mut api = Api::anonymous().unwrap();
        api.base = format!("http://{}", http.local_addr().unwrap());
        let (asked, asks) = mpsc::unbounded_channel();
        let worker = tokio::spawn(async move {
            let http = TcpListener::from_std(http).unwrap();
            loop {
                let (mut stream, _) = http.accept().await.unwrap();
                let (asked, mut answer) = (asked.clone(), answer.clone());
                // Each request on its own, so that several can wait at once.
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    while !request.ends_with(b"\r\n\r\n") {
                        request.push(stream.read_u8().await.unwrap());
                    }
                    let request = String::from_utf8(request).unwrap();
                    let channel = request
                        .strip_prefix("GET /channels/")
                        .and_then(|rest| rest.split_once("/messages?limit=50 "))
                        .unwrap()
                        .0
                        .to_owned();
                    asked.send(channel.clone()).unwrap();
                    answer.wait_for(|go| *go).await.unwrap();
                    let body = format!(r#"[{{"id":"{channel}"}}]"#);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    stream.write_all(head.as_bytes()).await.unwrap();
                    stream.write_all(body.as_bytes()).await.unwrap();
                });
            }
        });
        (api, asks, worker)
    }

    #[tokio::test]
    async fn newest_messages_are_asked_once_for_callers_and_kept_a_while() {
        let (answer, answering) = watch::channel(false);
        let (api, mut asks, worker) = history(answering);
        let (_snapshots, snapshots) = watch::channel(Arc::default());
        let host = Host::fixture(api, snapshots);
        let (first, second, ()) = tokio::join!(host.newest("1"), host.newest("1"), async {
            assert_eq!(asks.recv().await.unwrap(), "1");
            answer.send_replace(true);
        });
        let first = first.unwrap();
        assert!(Arc::ptr_eq(&first, &second.unwrap()));
        assert_eq!(first[0]["id"], "1");
        assert!(Arc::ptr_eq(&first, &host.newest("1").await.unwrap()));
        assert!(asks.try_recv().is_err());

        // Gone stale, the answer is asked for again, and an old one of
        // another channel goes.
        host.newest("2").await.unwrap();
        assert_eq!(asks.recv().await.unwrap(), "2");
        let long_ago = Instant::now().checked_sub(NEWEST_KEPT).unwrap();
        for newest in host.newest_messages.lock().unwrap().channels.values() {
            newest.try_lock().unwrap().as_mut().unwrap().0 = long_ago;
        }
        let again = host.newest("1").await.unwrap();
        assert_eq!(asks.recv().await.unwrap(), "1");
        assert!(!Arc::ptr_eq(&first, &again));
        assert_eq!(
            host.newest_messages
                .lock()
                .unwrap()
                .channels
                .keys()
                .collect::<Vec<_>>(),
            ["1"]
        );
        worker.abort();
    }

    #[tokio::test]
    async fn newest_messages_are_asked_for_one_channel_at_a_time() {
        let (answer, answering) = watch::channel(false);
        let (api, mut asks, worker) = history(answering);
        let (_snapshots, snapshots) = watch::channel(Arc::default());
        let host = Host::fixture(api, snapshots);
        let (first, second, ()) = tokio::join!(host.newest("1"), host.newest("2"), async {
            assert_eq!(asks.recv().await.unwrap(), "1");
            assert!(asks.try_recv().is_err(), "the other channel waits");
            answer.send_replace(true);
            assert_eq!(asks.recv().await.unwrap(), "2");
        });
        assert_eq!(first.unwrap()[0]["id"], "1");
        assert_eq!(second.unwrap()[0]["id"], "2");
        worker.abort();
    }
}
