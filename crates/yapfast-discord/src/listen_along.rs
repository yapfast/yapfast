//! Listening along to someone's Spotify, as Discord's client does it
//! (its web bundle: SpotifyStore 655116, the click 533207, the checks
//! 981616, the requests 107750): their song plays here, through Spotify's
//! Web API on this account's active device, from where they are in it, and
//! keeps following them as their presence changes. While following, this
//! account's own Spotify activity carries the host's `party.id`, by which
//! the host's card counts its listeners.
//!
//! A click goes as Discord's does: with no active device nothing happens
//! (its "Spotify is not detected"); then Discord's own Premium check, the
//! profile's `product` (`GET /me`), which a free account fails with the
//! "Sorry pal" dialog; then the play, `PUT /me/player/play?device_id=…`
//! with `{ uris, position_ms }`, and repeat turned off unless the player
//! already plays with it off. Whatever Spotify answers the play is only
//! logged, as Discord's client leaves it.
//!
//! The rules after that are the store's: the host's song or start
//! changing plays again; their party changing is kept; their Spotify gone
//! for 5 minutes ends it; this player paused part way, without a device,
//! or playing another song for 5 seconds ends it; ending pauses this
//! player when it still plays the host's song.

use std::{sync::Arc, time::Duration};

use serde_json::Value;
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

use crate::spotify::{Command, Control, Overrides, Own};

/// How long the host's song may be gone before following ends.
pub const HOST_GONE: Duration = Duration::from_secs(5 * 60);
/// How long this player may be stopped, or on another song, before
/// following ends.
pub const OWN_STOPPED: Duration = Duration::from_secs(5);

/// What starting to listen along needs: the host, their party, the song
/// (`sync_id`) and when it started, from their Spotify activity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub host: String,
    pub party: String,
    pub track: String,
    pub start_ms: Option<u64>,
}

/// Whom this account follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Following {
    pub host: String,
    pub party: String,
    pub track: String,
}

/// Where listening along stands, for the window and the plugins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    /// Discord's checks are on their way, with nobody followed yet.
    Starting {
        host: String,
    },
    Following(Following),
    /// It ended, or a start didn't pass Discord's checks, and why.
    Stopped {
        host: String,
        why: Stopped,
    },
}

impl Status {
    /// The host while starting or following.
    pub fn host(&self) -> Option<&str> {
        match self {
            Status::Starting { host } => Some(host),
            Status::Following(following) => Some(&following.host),
            Status::Off | Status::Stopped { .. } => None,
        }
    }
}

/// Why listening along ended, or didn't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The person stopped it.
    Asked,
    /// The host's Spotify was gone for [`HOST_GONE`].
    HostStopped,
    /// This player paused, lost its device, or played something else, for
    /// [`OWN_STOPPED`].
    Paused,
    /// No active Spotify device: Discord's button does nothing then.
    NoDevice,
    /// Discord's Premium check failed: its "Sorry pal" dialog.
    NotPremium,
}

/// What the follower is told.
pub(crate) enum Input {
    Start(Start),
    Stop,
    /// A presence update's `activities`, for the user it's about.
    Presence {
        user: String,
        activities: Value,
    },
    /// A start's checks came back: the device to play on, or why not.
    Checked {
        generation: u64,
        start: Start,
        result: Result<String, Stopped>,
    },
}

/// What the follower answers with.
pub(crate) struct Follows {
    pub(crate) inputs: mpsc::UnboundedSender<Input>,
    pub(crate) status: watch::Receiver<Status>,
    /// The party this account's own Spotify activity should carry, none
    /// while not following.
    pub(crate) party: watch::Receiver<Option<Arc<str>>>,
    /// Counts the starts Discord's Premium check refused, for the dialog.
    pub(crate) not_premium: watch::Receiver<u64>,
}

/// Starts the follower over the account's own Spotify (`own`) and the
/// plugins' overrides.
pub(crate) fn start(
    control: Arc<Control>,
    own: watch::Receiver<Own>,
    overrides: watch::Receiver<Overrides>,
) -> Follows {
    start_with(control, own, overrides, Waits::default())
}

/// How long the follower waits before it gives up, which tests shorten.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Waits {
    pub(crate) host_gone: Duration,
    pub(crate) own_stopped: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            host_gone: HOST_GONE,
            own_stopped: OWN_STOPPED,
        }
    }
}

pub(crate) fn start_with(
    control: Arc<Control>,
    own: watch::Receiver<Own>,
    overrides: watch::Receiver<Overrides>,
    waits: Waits,
) -> Follows {
    let (inputs, receiver) = mpsc::unbounded_channel();
    let (status, status_seen) = watch::channel(Status::Off);
    let (party, party_seen) = watch::channel(None);
    let (not_premium, not_premium_seen) = watch::channel(0);
    let follower = Follower {
        control,
        own,
        overrides,
        inputs: inputs.clone(),
        status,
        party,
        not_premium,
        live: None,
        generation: 0,
        host_gone: None,
        own_stopped: None,
        waits,
    };
    tokio::spawn(follower.run(receiver));
    Follows {
        inputs,
        status: status_seen,
        party: party_seen,
        not_premium: not_premium_seen,
    }
}

/// The host followed now: the store's `{userId, partyId, trackId,
/// startTime}`.
struct Live {
    host: String,
    party: String,
    track: String,
    start_ms: Option<u64>,
}

struct Follower {
    control: Arc<Control>,
    own: watch::Receiver<Own>,
    overrides: watch::Receiver<Overrides>,
    inputs: mpsc::UnboundedSender<Input>,
    status: watch::Sender<Status>,
    party: watch::Sender<Option<Arc<str>>>,
    not_premium: watch::Sender<u64>,
    live: Option<Live>,
    /// Counts starts asked for, so an old one's checks are known as old.
    generation: u64,
    /// When the host's gone song ends the following.
    host_gone: Option<Instant>,
    /// When this player's stop ends the following.
    own_stopped: Option<Instant>,
    waits: Waits,
}

impl Follower {
    async fn run(mut self, mut inputs: mpsc::UnboundedReceiver<Input>) {
        let far = Duration::from_secs(60 * 60 * 24 * 365);
        // The player states already told are not new.
        let mut seen = self.own.borrow_and_update().state.as_ref().map(|(n, _)| *n);
        loop {
            let host_gone = self.host_gone.unwrap_or_else(|| Instant::now() + far);
            let own_stopped = self.own_stopped.unwrap_or_else(|| Instant::now() + far);
            tokio::select! {
                input = inputs.recv() => match input {
                    Some(input) => self.input(input),
                    None => return,
                },
                Ok(()) = self.own.changed() => {
                    let own = self.own.borrow_and_update().clone();
                    if let Some((count, state)) = &own.state
                        && seen != Some(*count)
                    {
                        seen = Some(*count);
                        self.player_state(state);
                    }
                }
                () = tokio::time::sleep_until(host_gone), if self.host_gone.is_some() => {
                    self.stop(Stopped::HostStopped);
                }
                () = tokio::time::sleep_until(own_stopped), if self.own_stopped.is_some() => {
                    self.stop(Stopped::Paused);
                }
            }
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Start(start) => self.start(start),
            Input::Stop => self.stop(Stopped::Asked),
            Input::Presence { user, activities } => self.presence(&user, &activities),
            Input::Checked {
                generation,
                start,
                result,
            } => self.checked(generation, start, result),
        }
    }

    /// A click: Discord's checks on a task of their own, the device first
    /// (`dM`), then Premium (`G8`), unless a plugin counts every account
    /// Premium.
    fn start(&mut self, start: Start) {
        if self.live.is_none() {
            self.status.send_replace(Status::Starting {
                host: start.host.clone(),
            });
        }
        self.generation += 1;
        let generation = self.generation;
        let device = self.own.borrow().device.clone();
        let premium = self.overrides.borrow().premium;
        let control = self.control.clone();
        let inputs = self.inputs.clone();
        tokio::spawn(async move {
            let result = match &device {
                None => Err(Stopped::NoDevice),
                Some(_) if premium => Ok(()),
                Some(_) => match control.premium().await {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(Stopped::NotPremium),
                    // Discord's client shows the same dialog whatever made
                    // the check fail.
                    Err(refusal) => {
                        tracing::warn!(%refusal, "Spotify's profile couldn't be read");
                        Err(Stopped::NotPremium)
                    }
                },
            };
            let _ = inputs.send(Input::Checked {
                generation,
                result: result.map(|()| device.unwrap_or_default()),
                start,
            });
        });
    }

    fn checked(&mut self, generation: u64, start: Start, result: Result<String, Stopped>) {
        if generation != self.generation {
            return;
        }
        match result {
            Ok(device) => {
                // `ACTIVITY_SYNC`: whoever was followed is replaced.
                self.host_gone = None;
                self.own_stopped = None;
                self.live = Some(Live {
                    host: start.host,
                    party: start.party,
                    track: start.track,
                    start_ms: start.start_ms,
                });
                self.tell_following();
                self.play(&device);
            }
            Err(why) => {
                if why == Stopped::NotPremium {
                    self.not_premium.send_modify(|count| *count += 1);
                }
                match &self.live {
                    // A refused click leaves whom it followed as it was.
                    Some(_) => self.tell_following(),
                    None => {
                        self.status.send_replace(Status::Stopped {
                            host: start.host,
                            why,
                        });
                    }
                }
            }
        }
    }

    fn tell_following(&self) {
        let Some(live) = &self.live else {
            return;
        };
        self.party.send_replace(Some(live.party.as_str().into()));
        self.status.send_replace(Status::Following(Following {
            host: live.host.clone(),
            party: live.party.clone(),
            track: live.track.clone(),
        }));
    }

    /// Plays the host's song from where they are, on `device`, on a task of
    /// its own: `max(0, now - start)` in, repeat off unless the player
    /// plays with it off already.
    fn play(&self, device: &str) {
        let Some(live) = &self.live else {
            return;
        };
        let now = now_ms();
        let position_ms = now.saturating_sub(live.start_ms.unwrap_or(now));
        let repeat_off = !matches!(self.own.borrow().playing, Some((_, false)));
        let command = Command::PlayTrack {
            uri: format!("spotify:track:{}", live.track),
            position_ms,
            device: Some(device.to_owned()),
            context: None,
            repeat_off,
        };
        let control = self.control.clone();
        tokio::spawn(async move {
            if let Err(refusal) = control.run(&command).await {
                tracing::warn!(%refusal, "Spotify didn't play the song listened along to");
            }
        });
    }

    /// The host's presence changed: their song, where they are in it, or
    /// their party, or they stopped.
    fn presence(&mut self, user: &str, activities: &Value) {
        let Some(live) = &mut self.live else {
            return;
        };
        if live.host != user {
            return;
        }
        let Some(song) = spotify_activity(activities) else {
            // Restarted by each presence without it, as the store's timer.
            self.host_gone = Some(Instant::now() + self.waits.host_gone);
            return;
        };
        self.host_gone = None;
        let track = song["sync_id"].as_str();
        let start_ms = song["timestamps"]["start"].as_u64();
        let party = song["party"]["id"].as_str();
        let moved = track.is_some_and(|track| track != live.track)
            || start_ms.is_some_and(|start| Some(start) != live.start_ms);
        if moved {
            // Played again only with a device and all it needs, as `ea`.
            let device = self.own.borrow().device.clone();
            let (Some(track), Some(party), Some(device)) = (track, party, device) else {
                return;
            };
            track.clone_into(&mut live.track);
            party.clone_into(&mut live.party);
            live.start_ms = start_ms;
            self.tell_following();
            self.play(&device);
        } else if let Some(party) = party
            && party != live.party
        {
            party.clone_into(&mut live.party);
            self.tell_following();
        }
    }

    /// A player state of this account's: paused part way, no device, or
    /// another song playing ends following after [`OWN_STOPPED`]; the song
    /// playing again calls that off.
    fn player_state(&mut self, state: &crate::spotify::PlayerState) {
        let Some(live) = &self.live else {
            return;
        };
        let other_song = state.playing && state.track.as_deref() != Some(live.track.as_str());
        let stopped = (!state.playing && state.position_ms > 0) || !state.device || other_song;
        if stopped {
            self.own_stopped = Some(Instant::now() + self.waits.own_stopped);
        } else {
            self.own_stopped = None;
        }
    }

    /// Ends following (`es`), pausing this player when it plays the host's
    /// song on an active device.
    fn stop(&mut self, why: Stopped) {
        let Some(live) = self.live.take() else {
            return;
        };
        self.generation += 1;
        self.host_gone = None;
        self.own_stopped = None;
        let own = self.own.borrow().clone();
        let on_song = own
            .playing
            .as_ref()
            .is_some_and(|(track, _)| *track == live.track);
        if on_song && own.device.is_some() {
            let control = self.control.clone();
            tokio::spawn(async move {
                if let Err(refusal) = control.run(&Command::Pause).await {
                    tracing::warn!(%refusal, "Spotify didn't pause after listening along");
                }
            });
        }
        self.party.send_replace(None);
        self.status.send_replace(Status::Stopped {
            host: live.host,
            why,
        });
    }
}

/// A presence's Spotify activity, as the store finds it (`findActivity`
/// with a `spotify:` party).
pub(crate) fn spotify_activity(activities: &Value) -> Option<&Value> {
    activities.as_array()?.iter().find(|activity| {
        activity["party"]["id"]
            .as_str()
            .is_some_and(|party| party.starts_with("spotify:"))
    })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };

    use super::*;
    use crate::{
        api::Api,
        spotify::{Accounts, PlayerState},
    };

    const WAIT: Duration = Duration::from_secs(5);
    const SONG: &str = "5hONokeHHItAVGf3rgnncY";
    const NEXT: &str = "0000000000000000000000";

    /// A request a stand-in Spotify took: method, path with its query, and
    /// the JSON body.
    pub(crate) type Taken = (String, String, Value);

    /// A stand-in for api.spotify.com: `GET /me` answers `product`, every
    /// other request `status` and `body`; each is told.
    pub(crate) async fn spotify(
        product: &'static str,
        status: u16,
        body: &'static str,
    ) -> (String, mpsc::UnboundedReceiver<Taken>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (told, taken) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let told = told.clone();
                tokio::spawn(async move {
                    let mut bytes = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let (head, rest) = loop {
                        let Ok(read) = socket.read(&mut chunk).await else {
                            return;
                        };
                        if read == 0 {
                            return;
                        }
                        bytes.extend_from_slice(&chunk[..read]);
                        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&bytes[..at]).to_string();
                            break (head, bytes[at + 4..].to_vec());
                        }
                    };
                    let length: usize = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    let mut body_bytes = rest;
                    while body_bytes.len() < length {
                        let Ok(read) = socket.read(&mut chunk).await else {
                            return;
                        };
                        body_bytes.extend_from_slice(&chunk[..read]);
                    }
                    let mut first = head.lines().next().unwrap_or_default().split(' ');
                    let method = first.next().unwrap_or_default().to_owned();
                    let path = first.next().unwrap_or_default().to_owned();
                    let body_json = serde_json::from_slice(&body_bytes).unwrap_or(Value::Null);
                    let profile = method == "GET" && path == "/me";
                    let _ = told.send((method, path, body_json));
                    let (status, body) = if profile {
                        (200, format!(r#"{{"id":"acc","product":"{product}"}}"#))
                    } else {
                        (status, body.to_owned())
                    };
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (base, taken)
    }

    pub(crate) const PREMIUM_REQUIRED: &str = r#"{"error":{"status":403,"message":"Player command failed: Premium required","reason":"PREMIUM_REQUIRED"}}"#;

    /// A control over a linked account, asking `base`.
    pub(crate) fn control(base: String) -> Arc<Control> {
        let mut accounts = Accounts::default();
        accounts.keep(
            "me",
            &json!([{"type": "spotify", "id": "acc", "show_activity": true, "access_token": "tok"}]),
        );
        let (_, accounts) = watch::channel(accounts);
        Arc::new(Control::at(
            Arc::new(Api::anonymous().unwrap()),
            accounts,
            base,
        ))
    }

    /// A song's start, `ago_ms` before now, the same each time it's named.
    fn started(ago_ms: u64) -> u64 {
        use std::sync::OnceLock;
        static NOW: OnceLock<u64> = OnceLock::new();
        NOW.get_or_init(now_ms) - ago_ms
    }

    fn start(host: &str, track: &str, started_ago_ms: u64) -> Input {
        Input::Start(Start {
            host: host.into(),
            party: format!("spotify:{host}"),
            track: track.into(),
            start_ms: Some(started(started_ago_ms)),
        })
    }

    fn presence(user: &str, track: Option<&str>, started_ago_ms: u64) -> Input {
        let activities = match track {
            Some(track) => {
                json!([{"type": 2, "name": "Spotify", "details": "Song", "sync_id": track,
                "flags": 48, "party": {"id": format!("spotify:{user}")},
                "timestamps": {"start": started(started_ago_ms), "end": started(0) + 100_000}}])
            }
            None => json!([{"type": 4, "name": "Custom Status", "state": "hi"}]),
        };
        Input::Presence {
            user: user.into(),
            activities,
        }
    }

    /// An account with an active device, playing `playing` (and its repeat).
    fn own(device: bool, playing: Option<(&str, bool)>) -> Own {
        Own {
            linked: true,
            device: device.then(|| "dev1".to_owned()),
            state: None,
            playing: playing.map(|(track, repeat)| (track.to_owned(), repeat)),
        }
    }

    fn told(own: &watch::Sender<Own>, count: u64, state: PlayerState) {
        own.send_modify(|own| {
            own.playing = state
                .track
                .clone()
                .filter(|_| state.playing)
                .map(|track| (track, state.repeat));
            own.state = Some((count, state));
        });
    }

    async fn next_status(status: &mut watch::Receiver<Status>) -> Status {
        timeout(WAIT, status.changed()).await.unwrap().unwrap();
        status.borrow_and_update().clone()
    }

    async fn next_taken(taken: &mut mpsc::UnboundedReceiver<Taken>) -> Taken {
        timeout(WAIT, taken.recv()).await.unwrap().unwrap()
    }

    /// Nothing more is asked of Spotify for a moment.
    async fn nothing_taken(taken: &mut mpsc::UnboundedReceiver<Taken>) {
        if let Ok(Some(extra)) = timeout(Duration::from_millis(300), taken.recv()).await {
            panic!("asked {extra:?}");
        }
    }

    fn uri(track: &str) -> String {
        format!("spotify:track:{track}")
    }

    fn following(status: &Status) -> &Following {
        match status {
            Status::Following(following) => following,
            other => panic!("not following: {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_premium_account_plays_the_hosts_song_on_its_device_and_follows_them() {
        let (base, mut taken) = spotify("premium", 204, "").await;
        let (own_tx, own_rx) = watch::channel(own(true, None));
        let (_overrides, overrides) = watch::channel(Overrides::default());
        let mut follows = start_with(control(base), own_rx, overrides, Waits::default());
        follows.inputs.send(start("host", SONG, 30_000)).unwrap();
        assert_eq!(
            next_status(&mut follows.status).await,
            Status::Starting {
                host: "host".into()
            }
        );
        // Discord's Premium check, then the play on the active device.
        let (method, path, _) = next_taken(&mut taken).await;
        assert_eq!((method.as_str(), path.as_str()), ("GET", "/me"));
        let now = next_status(&mut follows.status).await;
        assert_eq!(following(&now).track, SONG);
        let (method, path, body) = next_taken(&mut taken).await;
        assert_eq!(
            (method.as_str(), path.as_str()),
            ("PUT", "/me/player/play?device_id=dev1")
        );
        assert_eq!(body["uris"], json!([uri(SONG)]));
        let position = body["position_ms"].as_u64().unwrap();
        assert!((29_000..33_000).contains(&position), "{position}");
        // Nothing played, so repeat goes off, as Discord's client does.
        let (method, path, _) = next_taken(&mut taken).await;
        assert_eq!(
            (method.as_str(), path.as_str()),
            ("PUT", "/me/player/repeat?state=off&device_id=dev1")
        );
        assert_eq!(follows.party.borrow().as_deref(), Some("spotify:host"));

        // Another person's presence is nobody's business; the host's new
        // song plays from its start; a known Premium isn't asked again.
        told(
            &own_tx,
            1,
            PlayerState {
                playing: true,
                position_ms: 30_000,
                device: true,
                track: Some(SONG.into()),
                repeat: false,
            },
        );
        follows
            .inputs
            .send(presence("other", Some(NEXT), 0))
            .unwrap();
        follows
            .inputs
            .send(presence("host", Some(NEXT), 1_000))
            .unwrap();
        let (_, path, body) = next_taken(&mut taken).await;
        assert_eq!(path, "/me/player/play?device_id=dev1");
        assert_eq!(body["uris"], json!([uri(NEXT)]));
        assert!(body["position_ms"].as_u64().unwrap() < 4_000);
        assert_eq!(
            following(&next_status(&mut follows.status).await).track,
            NEXT
        );
        // Repeat was off already: no request for it.
        nothing_taken(&mut taken).await;
        // Their party moving is kept, without a play.
        let mut moved = presence("host", Some(NEXT), 1_000);
        if let Input::Presence { activities, .. } = &mut moved {
            activities[0]["party"]["id"] = json!("spotify:elsewhere");
        }
        follows.inputs.send(moved).unwrap();
        assert_eq!(
            following(&next_status(&mut follows.status).await).party,
            "spotify:elsewhere"
        );
        nothing_taken(&mut taken).await;
        // This player plays the host's song, so stopping pauses it.
        told(
            &own_tx,
            2,
            PlayerState {
                playing: true,
                position_ms: 2_000,
                device: true,
                track: Some(NEXT.into()),
                repeat: false,
            },
        );
        follows.inputs.send(Input::Stop).unwrap();
        let (method, path, _) = next_taken(&mut taken).await;
        assert_eq!(
            (method.as_str(), path.as_str()),
            ("PUT", "/me/player/pause")
        );
        assert_eq!(
            next_status(&mut follows.status).await,
            Status::Stopped {
                host: "host".into(),
                why: Stopped::Asked
            }
        );
        assert_eq!(*follows.party.borrow(), None);
    }

    #[tokio::test]
    async fn a_free_account_gets_discords_dialog_and_nothing_plays() {
        let (base, mut taken) = spotify("free", 204, "").await;
        let (_own, own_rx) = watch::channel(own(true, None));
        let (_overrides, overrides) = watch::channel(Overrides::default());
        let mut follows = start_with(control(base), own_rx, overrides, Waits::default());
        follows.inputs.send(start("host", SONG, 10_000)).unwrap();
        next_status(&mut follows.status).await;
        let (method, path, _) = next_taken(&mut taken).await;
        assert_eq!((method.as_str(), path.as_str()), ("GET", "/me"));
        assert_eq!(
            next_status(&mut follows.status).await,
            Status::Stopped {
                host: "host".into(),
                why: Stopped::NotPremium
            }
        );
        assert_eq!(*follows.not_premium.borrow(), 1);
        nothing_taken(&mut taken).await;
    }

    #[tokio::test]
    async fn the_premium_override_skips_the_check_and_spotify_decides() {
        // Spotify itself refuses a free account's play: logged, as
        // Discord's client leaves it, and the following stands.
        let (base, mut taken) = spotify("free", 403, PREMIUM_REQUIRED).await;
        let (_own, own_rx) = watch::channel(own(true, Some(("other", true))));
        let (_overrides, overrides) = watch::channel(Overrides {
            premium: true,
            ..Overrides::default()
        });
        let mut follows = start_with(control(base), own_rx, overrides, Waits::default());
        follows.inputs.send(start("host", SONG, 10_000)).unwrap();
        let (method, path, body) = next_taken(&mut taken).await;
        assert_eq!(
            (method.as_str(), path.as_str()),
            ("PUT", "/me/player/play?device_id=dev1"),
            "no profile asked"
        );
        assert_eq!(body["uris"], json!([uri(SONG)]));
        let now = timeout(
            WAIT,
            follows
                .status
                .wait_for(|status| matches!(status, Status::Following(_))),
        )
        .await
        .unwrap()
        .unwrap()
        .clone();
        assert_eq!(following(&now).host, "host");
        nothing_taken(&mut taken).await;
        assert_eq!(*follows.not_premium.borrow(), 0);
    }

    #[tokio::test]
    async fn no_active_device_does_nothing() {
        let (base, mut taken) = spotify("premium", 204, "").await;
        let (_own, own_rx) = watch::channel(own(false, None));
        let (_overrides, overrides) = watch::channel(Overrides::default());
        let mut follows = start_with(control(base), own_rx, overrides, Waits::default());
        follows.inputs.send(start("host", SONG, 10_000)).unwrap();
        let now = timeout(
            WAIT,
            follows
                .status
                .wait_for(|status| matches!(status, Status::Stopped { .. })),
        )
        .await
        .unwrap()
        .unwrap()
        .clone();
        assert_eq!(
            now,
            Status::Stopped {
                host: "host".into(),
                why: Stopped::NoDevice
            }
        );
        nothing_taken(&mut taken).await;
        assert_eq!(*follows.not_premium.borrow(), 0);
    }

    #[tokio::test]
    async fn the_host_going_quiet_or_this_player_stopping_ends_it_after_the_wait() {
        let waits = Waits {
            host_gone: Duration::from_millis(200),
            own_stopped: Duration::from_millis(200),
        };
        let (base, mut taken) = spotify("premium", 204, "").await;
        let (own_tx, own_rx) = watch::channel(own(true, None));
        let (_overrides, overrides) = watch::channel(Overrides::default());
        let mut follows = start_with(control(base), own_rx, overrides, waits);

        // The host's song goes, then comes back within the wait: still on.
        follows.inputs.send(start("host", SONG, 1_000)).unwrap();
        next_status(&mut follows.status).await;
        next_status(&mut follows.status).await;
        follows.inputs.send(presence("host", None, 0)).unwrap();
        follows
            .inputs
            .send(presence("host", Some(SONG), 1_000))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(matches!(*follows.status.borrow(), Status::Following(_)));
        // Gone for the whole wait: it ends.
        follows.inputs.send(presence("host", None, 0)).unwrap();
        assert_eq!(
            next_status(&mut follows.status).await,
            Status::Stopped {
                host: "host".into(),
                why: Stopped::HostStopped
            }
        );

        // This player paused part way, then playing again in time: on.
        follows.inputs.send(start("host", SONG, 1_000)).unwrap();
        next_status(&mut follows.status).await;
        let paused = PlayerState {
            playing: false,
            position_ms: 5_000,
            device: true,
            track: Some(SONG.into()),
            repeat: false,
        };
        told(&own_tx, 1, paused.clone());
        told(
            &own_tx,
            2,
            PlayerState {
                playing: true,
                ..paused.clone()
            },
        );
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(matches!(*follows.status.borrow(), Status::Following(_)));
        // On another song for the whole wait: it ends, without a pause.
        while taken.try_recv().is_ok() {}
        told(
            &own_tx,
            3,
            PlayerState {
                playing: true,
                track: Some(NEXT.into()),
                ..paused
            },
        );
        assert_eq!(
            next_status(&mut follows.status).await,
            Status::Stopped {
                host: "host".into(),
                why: Stopped::Paused
            }
        );
        nothing_taken(&mut taken).await;
    }

    #[test]
    fn spotifys_activity_is_found_by_its_party() {
        let activities = json!([
            {"type": 0, "name": "Game"},
            {"type": 2, "name": "Spotify", "party": {"id": "spotify:1"}, "sync_id": "x"},
        ]);
        assert_eq!(spotify_activity(&activities).unwrap()["sync_id"], "x");
        assert!(spotify_activity(&json!([{"type": 2, "name": "Spotify"}])).is_none());
    }
}
