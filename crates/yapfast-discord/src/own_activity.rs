//! The game this account shares: what a game says over Rich Presence, or
//! else the game detection finds. The account's `show_current_game` setting
//! turns both on and off; the custom status stays apart from them.

use crate::{api::Api, service::Snapshot};
use serde_json::{Value, json};
use std::{pin::Pin, sync::Arc};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Duration, Instant, Sleep},
};

type Activity = Option<Arc<Value>>;

/// How often a running game session heartbeats `POST /activities` (15 minutes,
/// within Discord's 1800-second maximum per update).
const SESSION_HEARTBEAT: Duration = Duration::from_secs(15 * 60);
/// The maximum duration Discord accepts in one `POST /activities` update.
const MAX_SESSION_DURATION_SECS: u64 = 1800;
/// Maximum wait for the final `closed: true` update on clean shutdown.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// The game the account shows it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playing {
    pub name: String,
    /// When it started, in Unix milliseconds, when the game says.
    pub started_ms: Option<u64>,
}

impl Playing {
    /// The game an activity names, if it names one.
    pub(crate) fn of(activity: &Value) -> Option<Self> {
        if activity["type"] != 0 {
            return None;
        }
        let name = activity["name"].as_str()?.trim();
        (!name.is_empty()).then(|| Self {
            name: name.to_owned(),
            started_ms: activity
                .pointer("/timestamps/start")
                .and_then(Value::as_u64),
        })
    }
}

/// Runs detection and Rich Presence while `shown` holds, and gives the
/// activity they make, until the receiver goes.
pub(crate) fn start(
    api: Arc<Api>,
    snapshots: watch::Receiver<Arc<Snapshot>>,
    mut shown: watch::Receiver<bool>,
) -> watch::Receiver<Activity> {
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = snapshots;
    let (activity, receiver) = watch::channel(None);
    tokio::spawn(async move {
        loop {
            if *shown.borrow_and_update() {
                let (rescan, requests) = mpsc::unbounded_channel();
                let detected = crate::game_detection::start(api.clone(), requests);
                #[cfg(any(target_os = "linux", windows))]
                let rpc = crate::rpc::start(api.clone(), snapshots.clone());
                #[cfg(not(any(target_os = "linux", windows)))]
                let rpc = watch::channel(None).1;
                tokio::select! {
                    () = combine(rpc, detected, activity.clone(), rescan) => return,
                    () = hidden(&mut shown) => {}
                }
                activity.send_replace(None);
            } else {
                tokio::select! {
                    () = activity.closed() => return,
                    result = shown.changed() => if result.is_err() { return; },
                }
            }
        }
    });
    receiver
}

/// Waits for sharing to stop. Once the session is gone, the activity's
/// receiver goes with it, which ends [`combine`] instead.
async fn hidden(shown: &mut watch::Receiver<bool>) {
    while shown.changed().await.is_ok() {
        if !*shown.borrow_and_update() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

async fn combine(
    mut rpc: watch::Receiver<Activity>,
    mut detected: watch::Receiver<Activity>,
    shown: watch::Sender<Activity>,
    rescan: mpsc::UnboundedSender<oneshot::Sender<()>>,
) {
    let mut rpc_open = true;
    let mut detection_open = true;
    let mut awaiting_scan = None;
    loop {
        let rich = rpc_open.then(|| rpc.borrow().clone()).flatten();
        // Until the scan a closed app asked for ends, the fallback may still
        // name that app. What shows stays meanwhile: clearing it first would
        // send Discord one more presence update when a game remains.
        if rich.is_some() || awaiting_scan.is_none() {
            let next = rich.or_else(|| detection_open.then(|| detected.borrow().clone()).flatten());
            shown.send_if_modified(|old| {
                if *old == next {
                    false
                } else {
                    *old = next;
                    true
                }
            });
        }
        tokio::select! {
            () = shown.closed() => return,
            result = rpc.changed(), if rpc_open => {
                rpc_open = result.is_ok();
                if !rpc_open || rpc.borrow().is_none() {
                    // The fallback may still name the app that just closed.
                    // Verify it now instead of waiting for periodic scans.
                    let (reply, scanned) = oneshot::channel();
                    if rescan.send(reply).is_ok() {
                        awaiting_scan = Some(scanned);
                    } else {
                        detection_open = false;
                    }
                }
            },
            result = detected.changed(), if detection_open => detection_open = result.is_ok(),
            result = async {
                if let Some(scanned) = &mut awaiting_scan {
                    scanned.await
                } else {
                    std::future::pending().await
                }
            } => {
                awaiting_scan = None;
                detection_open &= result.is_ok();
            },
        }
    }
}

/// Puts what this session shows in `presence`, in the order Discord's client
/// sends it: the custom status, the game, then the music.
pub(crate) fn merge(presence: &mut Value, game: Option<&Value>, music: Option<&Value>) {
    if let Some(activities) = presence["activities"].as_array_mut() {
        activities.retain(|value| value["type"] == 4);
        activities.extend(game.cloned());
        activities.extend(music.cloned());
    }
}

/// Reports the running game to Discord's `POST /activities` endpoint so it is
/// saved in the account's activity statistics and profile Recent Activity
/// outbox, matching Discord's desktop client. Local executable paths are
/// intentionally omitted (`exePath` is never sent).
pub(crate) struct SessionTracker {
    api: Arc<Api>,
    heartbeat: Duration,
    active: Option<RunningGame>,
    in_flight: Option<(String, oneshot::Receiver<Option<String>>)>,
}

struct RunningGame {
    application_id: String,
    token: Option<String>,
    last_sent: Instant,
    next_heartbeat: Pin<Box<Sleep>>,
}

impl SessionTracker {
    pub(crate) fn new(api: Arc<Api>) -> Self {
        Self::with_heartbeat(api, SESSION_HEARTBEAT)
    }

    fn with_heartbeat(api: Arc<Api>, heartbeat: Duration) -> Self {
        Self {
            api,
            heartbeat,
            active: None,
            in_flight: None,
        }
    }

    pub(crate) fn running(&self) -> bool {
        self.active.is_some() || self.in_flight.is_some()
    }

    /// Waits for either an in-flight `POST /activities` reply (storing the
    /// refreshed token) or the next 15-minute heartbeat deadline. Returns
    /// `true` when a heartbeat is due.
    pub(crate) async fn next(&mut self) -> bool {
        tokio::select! {
            reply = async {
                match &mut self.in_flight {
                    Some((_, rx)) => Some(rx.await),
                    None => std::future::pending().await,
                }
            } => {
                if let Some((app_id, _)) = self.in_flight.take()
                    && let Some(Ok(Some(token))) = reply
                    && let Some(game) = &mut self.active
                    && game.application_id == app_id
                {
                    game.token = Some(token);
                }
                false
            }
            () = async {
                match &mut self.active {
                    Some(game) => game.next_heartbeat.as_mut().await,
                    None => std::future::pending().await,
                }
            } => true,
        }
    }

    /// Synchronises the tracked session with the currently shared game
    /// activity (none when no game is running, sharing is off, or invisible).
    pub(crate) fn sync(
        &mut self,
        activity: Option<&Value>,
        session_id: Option<&str>,
        voice_channel_id: Option<&str>,
    ) {
        let next_app = activity
            .filter(|value| value["type"] == 0)
            .and_then(|value| value["application_id"].as_str())
            .map(str::trim)
            .filter(|id| !id.is_empty());

        if self.active.as_ref().map(|g| g.application_id.as_str()) == next_app {
            return;
        }

        if let Some(previous) = self.active.take() {
            let token = self
                .take_ready_token(&previous.application_id)
                .or(previous.token);
            let duration = previous
                .last_sent
                .elapsed()
                .as_secs()
                .min(MAX_SESSION_DURATION_SECS);
            let body = session_payload(
                &previous.application_id,
                token.as_deref(),
                duration,
                true,
                session_id,
                voice_channel_id,
            );
            let api = self.api.clone();
            tokio::spawn(async move {
                if let Err(error) = api.update_activity_session(&body).await {
                    tracing::debug!(%error, "could not close Discord activity session");
                }
            });
        }

        if let Some(app_id) = next_app {
            let now = Instant::now();
            let body = session_payload(app_id, None, 0, false, session_id, voice_channel_id);
            self.in_flight = Some((app_id.to_owned(), spawn_update(self.api.clone(), body)));
            self.active = Some(RunningGame {
                application_id: app_id.to_owned(),
                token: None,
                last_sent: now,
                next_heartbeat: Box::pin(tokio::time::sleep(self.heartbeat)),
            });
        }
    }

    /// Sends the periodic duration update for the currently running game.
    pub(crate) fn send_heartbeat(
        &mut self,
        session_id: Option<&str>,
        voice_channel_id: Option<&str>,
    ) {
        let Some(app_id) = self.active.as_ref().map(|g| g.application_id.clone()) else {
            return;
        };
        let ready = self.take_ready_token(&app_id);
        let Some(game) = &mut self.active else {
            return;
        };
        if let Some(token) = ready {
            game.token = Some(token);
        }
        let duration = game
            .last_sent
            .elapsed()
            .as_secs()
            .min(MAX_SESSION_DURATION_SECS);
        let now = Instant::now();
        game.last_sent = now;
        game.next_heartbeat.as_mut().reset(now + self.heartbeat);
        let body = session_payload(
            &game.application_id,
            game.token.as_deref(),
            duration,
            false,
            session_id,
            voice_channel_id,
        );
        self.in_flight = Some((app_id, spawn_update(self.api.clone(), body)));
    }

    /// Closes any active game session cleanly before the gateway disconnects.
    pub(crate) async fn close(&mut self, session_id: Option<&str>, voice_channel_id: Option<&str>) {
        let Some(previous) = self.active.take() else {
            return;
        };
        let token = self
            .take_ready_token(&previous.application_id)
            .or(previous.token);
        let duration = previous
            .last_sent
            .elapsed()
            .as_secs()
            .min(MAX_SESSION_DURATION_SECS);
        let body = session_payload(
            &previous.application_id,
            token.as_deref(),
            duration,
            true,
            session_id,
            voice_channel_id,
        );
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, self.api.update_activity_session(&body)).await;
    }

    fn take_ready_token(&mut self, app_id: &str) -> Option<String> {
        let matches = self.in_flight.as_ref().is_some_and(|(id, _)| id == app_id);
        if !matches {
            return None;
        }
        let (_, mut rx) = self.in_flight.take()?;
        rx.try_recv().ok().flatten()
    }
}

fn spawn_update(api: Arc<Api>, body: Value) -> oneshot::Receiver<Option<String>> {
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let token = match api.update_activity_session(&body).await {
            Ok(token) => token,
            Err(error) => {
                tracing::debug!(%error, "could not update Discord activity session");
                None
            }
        };
        let _ = tx.send(token);
    });
    rx
}

fn session_payload(
    application_id: &str,
    token: Option<&str>,
    duration: u64,
    closed: bool,
    session_id: Option<&str>,
    voice_channel_id: Option<&str>,
) -> Value {
    json!({
        "application_id": application_id,
        "token": token,
        "duration": duration,
        "share_activity": true,
        "closed": closed,
        "session_id": session_id,
        "voice_channel_id": voice_channel_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn rpc_overrides_detection_and_disconnect_restores_it() {
        let (rpc, rpc_rx) = watch::channel(None);
        let (detected, detected_rx) = watch::channel(None);
        let (shown, mut receiver) = watch::channel(None);
        let (rescan, mut requests) = mpsc::unbounded_channel();
        let worker = tokio::spawn(combine(rpc_rx, detected_rx, shown, rescan));
        let game = Arc::new(json!({"type":0,"name":"Game"}));
        detected.send_replace(Some(game.clone()));
        receiver.changed().await.unwrap();
        assert_eq!(receiver.borrow_and_update().as_ref(), Some(&game));
        let rich = Arc::new(json!({"type":0,"name":"Game","details":"In match"}));
        rpc.send_replace(Some(rich.clone()));
        receiver.changed().await.unwrap();
        assert_eq!(receiver.borrow_and_update().as_ref(), Some(&rich));
        // A source that dies without clearing must not leave a stale activity,
        // and what shows stays until the scan says what replaces it.
        drop(rpc);
        let reply = tokio::time::timeout(std::time::Duration::from_secs(1), requests.recv())
            .await
            .expect("RPC disconnect requests an immediate detection scan")
            .unwrap();
        tokio::task::yield_now().await;
        assert!(!receiver.has_changed().unwrap());
        reply.send(()).unwrap();
        receiver.changed().await.unwrap();
        assert_eq!(receiver.borrow_and_update().as_ref(), Some(&game));
        detected.send_replace(None);
        receiver.changed().await.unwrap();
        assert!(receiver.borrow_and_update().is_none());
        drop(receiver);
        worker.await.unwrap();
        assert!(detected.is_closed());
    }

    #[test]
    fn names_the_game_an_activity_plays() {
        assert_eq!(
            Playing::of(&json!({"type":0,"name":" Game ","timestamps":{"start":5}})),
            Some(Playing {
                name: "Game".into(),
                started_ms: Some(5)
            })
        );
        assert_eq!(Playing::of(&json!({"type":0,"name":" "})), None);
        assert_eq!(Playing::of(&json!({"type":2,"name":"Music"})), None);
    }

    #[tokio::test]
    async fn session_tracker_reports_start_heartbeat_and_close_without_exe_path() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
        let server = tokio::spawn(async move {
            let mut n = 0u32;
            while let Ok((mut sock, _)) = listener.accept().await {
                n += 1;
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let header_end = loop {
                        let got = sock.read(&mut chunk).await.unwrap();
                        if got == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..got]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..header_end]);
                    assert!(
                        head.starts_with("POST /activities "),
                        "unexpected request: {head}"
                    );
                    let len: usize = head
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    while buf.len() - header_end < len {
                        let got = sock.read(&mut chunk).await.unwrap();
                        if got == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..got]);
                    }
                    let body: Value =
                        serde_json::from_slice(&buf[header_end..header_end + len]).unwrap();
                    let _ = tx.send(body);
                    let resp_body = format!(r#"{{"token":"tok-{n}"}}"#);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let mut api = Api::new("discord-token".to_owned()).unwrap();
        api.base = format!("http://{addr}");
        let mut tracker = SessionTracker::with_heartbeat(Arc::new(api), Duration::from_millis(50));

        // Custom games without an application_id and non-game activities send nothing.
        tracker.sync(
            Some(&json!({"type": 0, "name": "Custom"})),
            Some("s1"),
            None,
        );
        tracker.sync(
            Some(&json!({"type": 2, "name": "Spotify", "application_id": "999"})),
            Some("s1"),
            None,
        );
        assert!(!tracker.running());

        // Starting a known game sends closed: false, duration: 0, token: null.
        let game = json!({"type": 0, "name": "Factorio", "application_id": "4242"});
        tracker.sync(Some(&game), Some("sess-1"), Some("vc-9"));
        assert!(tracker.running());
        let first = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first["application_id"], "4242");
        assert_eq!(first["token"], Value::Null);
        assert_eq!(first["duration"], 0);
        assert_eq!(first["share_activity"], true);
        assert_eq!(first["closed"], false);
        assert_eq!(first["session_id"], "sess-1");
        assert_eq!(first["voice_channel_id"], "vc-9");
        assert!(first.get("exePath").is_none());
        assert!(first.get("exe_path").is_none());

        // Store the returned token, then wait for the heartbeat deadline.
        while !tracker.next().await {}
        tracker.send_heartbeat(Some("sess-1"), Some("vc-9"));
        let beat = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(beat["application_id"], "4242");
        assert_eq!(beat["token"], "tok-1");
        assert_eq!(beat["closed"], false);
        assert!(!tracker.next().await);

        // Closing the game sends closed: true with the refreshed token.
        tracker.sync(None, Some("sess-1"), None);
        assert!(!tracker.running());
        let closed = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(closed["application_id"], "4242");
        assert_eq!(closed["token"], "tok-2");
        assert_eq!(closed["closed"], true);

        server.abort();
    }
}
