//! Optional Discord Recent Activity reports. Only the connected session
//! polls these requests. Dropping its state cancels pending work, including
//! a request waiting on Discord's rate limits.

use std::{future::pending, sync::Arc};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio::time::{Duration, Instant, sleep_until};

use crate::{api::Api, game_detection::custom_games, spotify::Song};

const HEARTBEAT: Duration = Duration::from_secs(30 * 60);
const DEBOUNCE: Duration = Duration::from_secs(3);

pub(super) fn allowed(consent: Option<&str>, user: &str, status: &str, filtered: bool) -> bool {
    filtered && consent == Some(user) && matches!(status, "online" | "idle" | "dnd")
}

type Report = BoxFuture<'static, Option<String>>;

#[derive(Default)]
pub(super) struct History {
    game: Option<Game>,
    closing: Option<Report>,
    music: Music,
}

struct Game {
    id: String,
    token: Option<String>,
    last: Instant,
    sending: Option<Report>,
    blocked: tokio::sync::watch::Receiver<Vec<String>>,
}

impl Game {
    fn report(&mut self, api: &Arc<Api>, closed: bool, now: Instant) -> Report {
        let duration = (now - self.last).as_secs().min(HEARTBEAT.as_secs());
        self.last = now;
        let body = json!({
            "application_id": self.id,
            "token": self.token,
            "duration": duration,
            "share_activity": true,
            "closed": closed,
        });
        let api = api.clone();
        Box::pin(async move {
            match api.update_activity_session(&body).await {
                Ok(token) => token,
                Err(_) => {
                    tracing::debug!("could not update Discord activity history");
                    None
                }
            }
        })
    }

    fn blocked_changed(&self) -> bool {
        self.blocked.has_changed().unwrap_or(true)
    }
}

#[derive(Default)]
struct Music {
    pending: Option<(Arc<Song>, Instant)>,
    sending: Option<BoxFuture<'static, bool>>,
    reported: Option<(String, String)>,
}

impl Music {
    fn sync(&mut self, api: &Arc<Api>, song: Option<&Arc<Song>>, now: Instant) {
        let Some((song, id)) = song.and_then(|song| song.id().map(|id| (song, id))) else {
            // A pause cancels a pending upload, but resuming the last
            // reported track does not send it twice.
            self.pending = None;
            self.sending = None;
            return;
        };
        if self
            .pending
            .as_ref()
            .is_some_and(|(old, _)| old.connection != song.connection || old.id() != Some(id))
        {
            self.pending = None;
            self.sending = None;
        }
        // Check this after clearing a skipped track, including A → B → A.
        if self
            .reported
            .as_ref()
            .is_some_and(|(connection, track)| *connection == song.connection && track == id)
        {
            return;
        }
        let Some((_, due)) = self.pending.as_ref() else {
            self.pending = Some((song.clone(), now + DEBOUNCE));
            return;
        };
        if now >= *due && self.sending.is_none() {
            let Some(track) = song.inventory_track() else {
                self.pending = None;
                return;
            };
            let api = api.clone();
            let connection = song.connection.clone();
            self.sending = Some(Box::pin(async move {
                api.report_spotify_activity(&connection, &track)
                    .await
                    .is_ok()
            }));
        }
    }

    async fn next(&mut self) -> bool {
        if let Some(sending) = &mut self.sending {
            let sent = sending.await;
            self.sending = None;
            let pending = self.pending.take();
            if !sent {
                tracing::debug!("could not update Discord music history");
            } else if let Some((song, _)) = pending {
                self.reported = song.id().map(|id| (song.connection.clone(), id.to_owned()));
            }
            return false;
        }
        if let Some((_, due)) = self.pending.as_ref() {
            sleep_until(*due).await;
            return true;
        }
        pending().await
    }
}

impl History {
    pub(super) fn clear_music(&mut self) {
        self.music = Music::default();
    }

    /// An activity must survive the live filter verbatim. A rewrite can
    /// redact the title even if it leaves the application or track id.
    pub(super) fn sync(
        &mut self,
        api: &Arc<Api>,
        presence: &Value,
        games: bool,
        game: Option<&Value>,
        song: Option<&Arc<Song>>,
    ) {
        let shown = |activity: &Value| {
            presence["activities"]
                .as_array()
                .is_some_and(|list| list.contains(activity))
        };
        let now = Instant::now();
        if song.is_some_and(|song| !shown(&song.activity)) {
            self.clear_music();
        } else {
            self.music.sync(api, song, now);
        }
        if !games || game.is_some_and(|game| !shown(game)) {
            self.game = None;
            self.closing = None;
            return;
        }
        let id = game
            .filter(|game| game["type"] == 0)
            .and_then(|game| game["application_id"].as_str())
            .filter(|id| id.parse::<u64>().is_ok_and(|id| id != 0));
        if self.game.as_ref().is_some_and(Game::blocked_changed) {
            // A blocked executable can disappear just like a game exiting.
            // Never send a close for it.
            self.game = None;
            self.closing = None;
            return;
        }
        if self.game.as_ref().map(|game| game.id.as_str()) != id {
            if let Some(mut old) = self.game.take()
                && old.token.is_some()
            {
                self.closing = Some(old.report(api, true, now));
            }
            if let Some(id) = id {
                let mut game = Game {
                    id: id.into(),
                    last: now,
                    token: None,
                    sending: None,
                    blocked: custom_games::subscribe_blocked(),
                };
                game.sending = Some(game.report(api, false, now));
                self.game = Some(game);
            }
        } else if let Some(game) = &mut self.game
            && game.sending.is_none()
            && now >= game.last + HEARTBEAT
        {
            game.sending = Some(game.report(api, false, now));
        }
    }

    /// Timers ask the session to recheck the current activities and
    /// plugin decisions before sending. Replies only advance local state.
    pub(super) async fn next(&mut self) -> bool {
        tokio::select! {
            refresh = self.music.next() => refresh,
            refresh = async {
                let Some(game) = &mut self.game else {
                    return pending().await;
                };
                if game.blocked_changed() {
                    return true;
                }
                if let Some(sending) = &mut game.sending {
                    if let Some(token) = sending.await {
                        game.token = Some(token);
                    }
                    game.sending = None;
                    false
                } else {
                    sleep_until(game.last + HEARTBEAT).await;
                    true
                }
            } => refresh,
            () = async {
                if let Some(close) = &mut self.closing {
                    close.await;
                    self.closing = None;
                } else {
                    pending::<()>().await;
                }
            } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
        time::timeout,
    };

    #[test]
    fn consent_is_separate_and_only_for_the_visible_account() {
        assert!(!allowed(None, "7", "online", true));
        assert!(!allowed(Some("8"), "7", "online", true));
        assert!(!allowed(Some("7"), "7", "invisible", true));
        assert!(!allowed(Some("7"), "7", "online", false));
        assert!(allowed(Some("7"), "7", "idle", true));
    }

    fn song(connection: &str, id: &str) -> Arc<Song> {
        Arc::new(Song {
            activity: Arc::new(json!({
                "type": 2, "name": "Spotify", "sync_id": id, "details": "Song",
                "metadata": {"type": "track", "artist_ids": []},
                "timestamps": {"start": 10, "end": 1000}
            })),
            connection: connection.into(),
        })
    }

    async fn local() -> (Arc<Api>, TcpListener) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Api::new("discord-token".into()).unwrap();
        api.base = format!("http://{}", listener.local_addr().unwrap());
        (Arc::new(api), listener)
    }

    async fn request(
        history: &mut History,
        listener: &TcpListener,
        path: &str,
        reply: &str,
    ) -> Value {
        let server = async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = BufReader::new(socket);
            let mut line = String::new();
            socket.read_line(&mut line).await.unwrap();
            assert!(line.starts_with(&format!("POST {path} ")));
            let mut len = 0;
            loop {
                line.clear();
                assert_ne!(socket.read_line(&mut line).await.unwrap(), 0);
                if line.trim().is_empty() {
                    break;
                }
                if let Some((key, value)) = line.split_once(':')
                    && key.eq_ignore_ascii_case("content-length")
                {
                    len = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            socket.read_exact(&mut body).await.unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            serde_json::from_slice::<Value>(&body).unwrap()
        };
        let (refresh, body) = timeout(Duration::from_secs(5), async {
            tokio::join!(history.next(), server)
        })
        .await
        .unwrap();
        assert!(!refresh);
        body
    }

    #[tokio::test]
    async fn game_reports_chain_tokens_and_close_only_on_normal_exit() {
        let (api, listener) = local().await;
        let mut history = History::default();
        let game = json!({"type":0,"application_id":"42","name":"Game","exePath":"private"});
        let live = json!({"activities":[game]});
        history.sync(&api, &live, true, Some(&game), None);
        let start = request(&mut history, &listener, "/activities", r#"{"token":"one"}"#).await;
        assert_eq!(
            start,
            json!({
                "application_id":"42", "token": null, "duration": 0,
                "share_activity": true, "closed": false
            })
        );
        history.game.as_mut().unwrap().last -= HEARTBEAT + Duration::from_secs(1);
        assert!(history.next().await);
        history.sync(&api, &live, true, Some(&game), None);
        let beat = request(&mut history, &listener, "/activities", r#"{"token":"two"}"#).await;
        assert_eq!(beat["token"], "one");
        assert_eq!(beat["duration"], 1800);
        history.sync(&api, &json!({"activities":[]}), true, None, None);
        let close = request(&mut history, &listener, "/activities", "{}").await;
        assert_eq!(close["token"], "two");
        assert_eq!(close["closed"], true);
        assert!(history.game.is_none());
    }

    #[tokio::test]
    async fn a_filter_or_privacy_change_silently_drops_pending_reports() {
        let (api, _listener) = local().await;
        let mut history = History::default();
        let song = song("link", "id");
        let game = json!({"type":0,"application_id":"42","name":"Game"});
        let live = json!({"activities":[game, song.activity]});
        let mut renamed = live.clone();
        renamed["activities"][0]["name"] = json!("Other");
        renamed["activities"][1]["details"] = json!("Other");
        for (games, after) in [
            (true, &renamed),
            (true, &json!({"activities":[]})),
            (false, &live),
        ] {
            history.sync(&api, &live, true, Some(&game), Some(&song));
            assert!(history.music.pending.is_some());
            history.game.as_mut().unwrap().token = Some("token".into());
            history.sync(&api, after, games, Some(&game), Some(&song));
            assert!(history.game.is_none());
            assert!(history.closing.is_none());
            assert_eq!(history.music.pending.is_some(), !games);
        }
    }

    #[tokio::test]
    async fn a_skip_back_cancels_the_other_song_and_only_the_selected_link_reports() {
        let (api, listener) = local().await;
        let mut history = History::default();
        let a = song("first", "a");
        let b = song("first", "b");
        let other = song("second", "a");
        let now = Instant::now();
        history.music.sync(&api, Some(&a), now);
        assert!(history.music.sending.is_none());
        history.music.sync(&api, Some(&a), now + DEBOUNCE);
        let body = request(
            &mut history,
            &listener,
            "/content-inventory/users/@me/spotify",
            "{}",
        )
        .await;
        assert_eq!(body["connection_id"], "first");
        assert_eq!(body["tracks"][0]["id"], "a");
        history.music.sync(&api, Some(&b), now);
        assert!(history.music.pending.is_some());
        history.music.sync(&api, Some(&a), now + DEBOUNCE);
        assert!(history.music.pending.is_none());
        assert!(history.music.sending.is_none());
        history.music.sync(&api, Some(&other), now);
        assert!(history.music.pending.is_some());
        history.music.sync(&api, None, now);
        assert!(history.music.pending.is_none());
        history.music.sync(&api, Some(&b), now);
        history.music.sync(&api, Some(&b), now + DEBOUNCE);
        assert!(history.music.sending.is_some());
        history.clear_music();
        assert!(history.music.sending.is_none());
        assert!(history.music.pending.is_none());
        assert!(history.music.reported.is_none());
    }
}
