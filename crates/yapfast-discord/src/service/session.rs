//! The gateway session: connecting, then answering Yapfast's requests and
//! taking in Discord's events until the connection ends, and reconnecting.

use std::{
    pin::Pin,
    sync::{Arc, RwLock},
};

use anyhow::{Result, anyhow};
use serde_json::Value;
use tokio::{
    sync::{broadcast, mpsc, watch},
    time::{Duration, Instant, Sleep},
};

use super::{
    Live, Request, Snapshot, Status, live::live_events, member_lists::MemberLists,
    member_search::MemberSearches, now_ms, publisher::Publisher, read_acks::ReadAcks, server,
    stream_openings::StreamOpenings, tracker::Tracker, voice_join::VoiceJoin,
};
use crate::{
    api::Api,
    cache,
    event::Event,
    gateway::{Closed, Dispatch, Gateway, Invalidated, Reconnects, TooManyIdentifies},
    member_list::Presence,
    message::{self, Names},
    ready,
    settings::Away,
    token,
};

/// What outlasts a session: the handle's channels and what Yapfast has on screen.
pub(super) struct Shared {
    pub(super) snapshots: watch::Sender<Arc<Snapshot>>,
    pub(super) live: broadcast::Sender<Live>,
    pub(super) names: Arc<RwLock<Names>>,
    /// The notes this account has read: USER_NOTE_UPDATE changes them, and a
    /// new session, which may have missed some, forgets them.
    pub(super) notes: super::Notes,
    pub(super) api: Arc<Api>,
    pub(super) lists: MemberLists,
    /// The presence this session last sent, which it identifies with again.
    pub(super) presence: Value,
    /// The game this account plays, as Rich Presence or detection says.
    pub(super) activity: watch::Receiver<Option<Arc<Value>>>,
    /// Where RPC clients follow gateway events.
    pub(super) tap: crate::rpc_client::Tap,
    /// The servers whose messages RPC clients follow.
    pub(super) followed: watch::Receiver<crate::rpc_client::Followed>,
    /// Whether the account shares it, which runs or stops what finds it.
    pub(super) show_game: watch::Sender<bool>,
    /// The song this account plays, from what follows its linked Spotify,
    /// and those links, which READY and USER_CONNECTIONS_UPDATE give.
    pub(super) music: crate::spotify::Music,
    /// The Discord user who opted in to history on this device.
    pub(super) history_user: Option<String>,
    pub(super) spotify: watch::Sender<crate::spotify::Accounts>,
    /// The activity a plugin shows, as the gateway takes it.
    pub(super) plugin_activity: Option<Arc<Value>>,
    /// What is asked before activities are published.
    pub(super) presence_filter: Option<crate::presence_filter::Filter>,
    /// Nobody has used Yapfast since then, in Unix milliseconds, and whether
    /// it may show idle; see [`settings::Away`].
    pub(super) inactive: Option<(u64, bool, Option<u64>)>,
    /// The server and channel or thread on screen, and a thread beside it,
    /// kept through reconnecting.
    pub(super) viewing: Option<(String, String)>,
    pub(super) beside: Option<(String, String)>,
    /// Who the voice server says is in this account's call, which outlasts
    /// a new gateway session's voice states.
    pub(super) heard: Option<super::tracker::Heard>,
    /// Version state from the last READY, sent in IDENTIFY's `client_state`.
    pub(super) client_state: ready::ClientState,
    /// Unread and notification state saved beside `client_state` for partial READY.
    pub(super) saved_unreads: crate::unread::SavedUnreads,
}

pub(super) async fn run(
    mut first: Option<(Gateway, Value)>,
    mut reconnects: Reconnects,
    mut requests: mpsc::UnboundedReceiver<Request>,
    mut shared: Shared,
) {
    let snapshots = shared.snapshots.clone();
    let mut login = shared.api.login();
    // With the build number kept from the last start, the web client's page
    // loads beside connecting, rather than before it.
    if let Ok(Some(kept)) = tokio::task::spawn_blocking(crate::cache::build_number).await {
        crate::client::recall_build_number(kept);
    }
    if crate::client::has_build_number() {
        let api = shared.api.clone();
        tokio::spawn(async move { api.learn_build_number().await });
    }
    let (reason, relink) = loop {
        let current = login.borrow_and_update().clone();
        if current.rejected {
            let removed = tokio::task::spawn_blocking(move || token::reject(&current.token)).await;
            if !matches!(removed, Ok(Ok(()))) {
                tracing::warn!("could not clear the rejected Discord login");
                break (
                    "Discord refused this login. Unlock the credential store and log out before linking again.",
                    true,
                );
            }
            break (
                "Discord refused the saved login. Link your Discord account again.",
                true,
            );
        }
        let mut token = current.token;
        snapshots.send_modify(|snapshot| Arc::make_mut(snapshot).status = Status::Connecting);
        let connect = async {
            if let Some(connected) = first.take() {
                return Ok(connected);
            }
            // Without one kept, the page goes first, so the first identify
            // says the current build.
            if !crate::client::has_build_number() {
                shared.api.learn_build_number().await;
            }
            let playing = *shared.show_game.borrow();
            let music = shared.music.borrow().clone();
            let music = music.filter(|_| shared.presence["status"] != "invisible");
            crate::own_activity::merge(
                &mut shared.presence,
                shared.activity.borrow().as_deref().filter(|_| playing),
                music.as_ref().map(|song| song.activity.as_ref()),
            );
            let invisible = shared.presence["status"] == "invisible";
            add_plugin_activity(
                &mut shared.presence,
                shared.plugin_activity.as_deref().filter(|_| !invisible),
            );
            crate::presence_filter::apply(shared.presence_filter.as_ref(), &mut shared.presence)
                .await;
            Gateway::connect(
                &token,
                shared.presence.clone(),
                shared.client_state.identify_json(),
                &mut reconnects,
            )
            .await
        };
        let connected = tokio::select! {
            _ = login.changed() => continue,
            connected = connect => connected,
            () = snapshots.closed() => return,
        };
        let (error, up) = match connected {
            Ok((gateway, ready)) => {
                if let Some(refreshed) = ready::auth_token(&ready)
                    && refreshed != token.as_ref()
                {
                    relogin(&shared.api, &token, refreshed).await;
                    let current = login.borrow_and_update().clone();
                    if current.rejected || current.token.as_ref() != refreshed {
                        continue;
                    }
                    token = current.token;
                }
                if let Some(own) = ready::own_account(&ready) {
                    tokio::spawn(remember_account(token.clone(), own));
                }
                let started = tokio::time::Instant::now();
                let ended =
                    connected_session(gateway, ready, &mut requests, &mut shared, &mut login).await;
                shared.lists.disconnected();
                match ended {
                    Ended::Dropped => return,
                    Ended::LoginChanged => continue,
                    Ended::Failed(error) => (error, Some(started.elapsed())),
                }
            }
            Err(error) => (error, None),
        };
        tracing::warn!(
            close_code = error.downcast_ref::<Closed>().map(|closed| closed.code),
            failure = crate::websocket::failure(&error),
            "Discord gateway session ended"
        );
        if let Some(closed) = error
            .downcast_ref::<Closed>()
            .filter(|closed| closed.is_final())
        {
            if closed.code == 4004 {
                // A late close on a replaced login cannot revoke its successor.
                shared.api.reject(&token);
                continue;
            }
            break (
                "Discord refused the Gateway configuration. Check for a Yapfast update.",
                false,
            );
        }
        if error.is::<TooManyIdentifies>() {
            break (
                "Discord keeps ending the connection, so Yapfast stopped reconnecting. Restart Yapfast to try again.",
                false,
            );
        }
        snapshots.send_modify(|snapshot| {
            let snapshot = Arc::make_mut(snapshot);
            snapshot.status = Status::Offline("Can't reach Discord. Reconnecting...".into());
            snapshot.voice.clear();
        });
        let wait = tokio::time::sleep(reconnects.wait(&error, up));
        tokio::pin!(wait);
        let earliest_retry = Instant::now() + Duration::from_secs(2);
        loop {
            tokio::select! {
                _ = login.changed() => break,
                () = &mut wait => break,
                request = requests.recv() => match request {
                    Some(Request::Reconnect) if !error.is::<Invalidated>() => {
                        let deadline = wait.deadline().min(earliest_retry);
                        wait.as_mut().reset(deadline);
                    }
                    Some(request) => refuse(request, &mut shared),
                    None => return,
                },
            }
        }
    };
    snapshots.send_modify(|snapshot| {
        let snapshot = Arc::make_mut(snapshot);
        snapshot.status = Status::Stopped {
            reason: reason.into(),
            relink,
        };
        snapshot.voice.clear();
    });
    // Keep answering until Yapfast drops the handles.
    while let Some(request) = requests.recv().await {
        refuse(request, &mut shared);
    }
}

/// Discord refreshed the login, in READY or in its answer to a changed
/// username, and the one Yapfast identified with is to go: requests,
/// identifying again, the credential store and the files kept all take the
/// new one. The gateway takes it from READY itself.
pub(super) async fn relogin(api: &Arc<Api>, earlier: &str, token: &str) {
    let (api, earlier, token) = (api.clone(), earlier.to_owned(), token.to_owned());
    let stored = tokio::task::spawn_blocking(move || {
        let mut changed = false;
        let result = token::refresh_if(&earlier, &token, || {
            changed = api.relogin(&earlier, &token);
            changed
        });
        if changed {
            tracing::info!("Discord refreshed the login");
            cache::relogin(&earlier, &token);
        }
        result
    })
    .await;
    if let Ok(Err(error)) = stored {
        tracing::warn!(%error, "could not save Discord's refreshed login");
    }
}

/// Keeps the account's username, name and avatar with its login, for the
/// account switcher to show before it connects.
async fn remember_account(token: Arc<str>, own: ready::OwnAccount) {
    let kept = tokio::task::spawn_blocking(move || {
        token::describe(&token, &own.username, &own.name, &own.avatar)
    })
    .await;
    if let Ok(Err(error)) = kept {
        tracing::warn!(%error, "could not keep the account's name for the switcher");
    }
}

/// Answers a request while disconnected. Viewing a channel, being idle,
/// and sharing the game played are remembered.
fn refuse(request: Request, shared: &mut Shared) {
    match request {
        Request::Join { reply, .. } => {
            let _ = reply.send(Err(anyhow!(
                "Discord isn't connected right now. Try again in a moment."
            )));
        }
        Request::View { guild, channel } => {
            shared.viewing = channel.clone().map(|channel| (guild.clone(), channel));
            shared.lists.view_offline(&shared.snapshots, guild, channel);
        }
        Request::MemberRows {
            guild,
            channel,
            first,
            last,
        } => {
            shared.lists.wants((&guild, &channel), first, last);
        }
        Request::Beside { guild, thread } => {
            shared.beside = thread.map(|thread| (guild, thread));
        }
        Request::Heard(heard) => shared.heard = heard,
        // The next session shows it once it connects.
        Request::PluginActivity(activity) => shared.plugin_activity = activity,
        Request::PresenceFilter(filter) => shared.presence_filter = filter,
        Request::ActivityHistory(user) => shared.history_user = user,
        Request::Inactive(since, show_idle, idle_after_ms) => {
            shared.inactive = since.map(|since| (since, show_idle, idle_after_ms));
        }
        // The settings changed already; what finds the game stops or
        // runs now, and the next READY says the same.
        Request::ShowGame(shown) => {
            shared.show_game.send_replace(shown);
            shared.snapshots.send_modify(|snapshot| {
                let snapshot = Arc::make_mut(snapshot);
                snapshot.show_game = shown;
                snapshot.playing = None;
            });
        }
        _ => {}
    }
}

/// Puts a plugin's activity after the custom status, the game and the song.
fn add_plugin_activity(presence: &mut Value, activity: Option<&Value>) {
    if let (Some(activities), Some(activity)) = (presence["activities"].as_array_mut(), activity) {
        activities.push(activity.clone());
    }
}

enum Ended {
    /// Every handle was dropped.
    Dropped,
    LoginChanged,
    Failed(anyhow::Error),
}

async fn connected_session(
    gateway: Gateway,
    ready: Value,
    requests: &mut mpsc::UnboundedReceiver<Request>,
    shared: &mut Shared,
    login: &mut watch::Receiver<crate::api::Login>,
) -> Ended {
    let Some(me) = ready::user_id(&ready).map(str::to_owned) else {
        return Ended::Failed(anyhow!("Discord's READY had no user"));
    };
    let earlier = shared.snapshots.borrow().servers.clone();
    // The tracker's unreads take over; the saved ones come back when the
    // session ends, rather than lasting through it beside them.
    let saved_unreads = std::mem::take(&mut shared.saved_unreads);
    let mut tracker = Tracker::from_ready_with_cache(
        me,
        &ready,
        shared.names.clone(),
        &earlier,
        Some(&saved_unreads),
    );
    tracker.gateway_epoch = shared.snapshots.borrow().gateway_epoch.wrapping_add(1);
    drop(saved_unreads);
    shared
        .spotify
        .send_if_modified(|accounts| accounts.keep(&tracker.me, &ready["connected_accounts"]));
    shared
        .notes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();
    shared.client_state = ready::ClientState::from_ready(
        &ready,
        &shared.client_state,
        tracker.unreads.highest_last_message_id(),
        &tracker.servers,
    );
    // READY can contain tens of megabytes of JSON. Only the parsed account
    // state is needed while connected; release the payload before waiting.
    drop(ready);
    trim_startup_heap();
    tracker.keep_unavailable(&earlier);
    // Only what's kept of the earlier servers stays: held to the end of
    // this function, they would last as long as the session.
    for (guild, channel) in shared.viewing.iter().chain(&shared.beside) {
        tracker.keep_thread(&earlier, guild, channel);
    }
    drop(earlier);
    shared
        .client_state
        .retain_servers(&tracker.servers, tracker.unreads.highest_last_message_id());
    cache::keep_ready_state(shared.client_state.clone(), tracker.unreads.save());
    if let Some((guild, channel)) = &shared.viewing {
        tracker.view(guild, Some(channel));
    }
    tracker.beside(shared.beside.as_ref().map(|(_, thread)| thread.as_str()));
    tracker.hear(shared.heard.clone());
    shared.snapshots.send_replace(Arc::new(tracker.snapshot()));
    // Discord's client counts every command index out of date in a new
    // session.
    let _ = shared
        .live
        .send(Live::CommandIndexStale(crate::commands::Stale::All));
    let quiet = tracker.next_quiet(now_ms());
    let mut session = Session {
        gateway,
        history: super::history::History::default(),
        connections: None,
        links_known: true,
        publisher: Publisher::new(shared.snapshots.clone()),
        acks: ReadAcks::new(shared.api.clone()),
        status_ends: Box::pin(tokio::time::sleep(status_left(&tracker))),
        mute_end: tracker.unreads.next_mute_end(),
        mutes_end: Box::pin(tokio::time::sleep(until(tracker.unreads.next_mute_end()))),
        quiet,
        quiets: Box::pin(tokio::time::sleep(until(quiet))),
        away_change: None,
        away_changes: Box::pin(tokio::time::sleep(until(None))),
        tracker,
        shared,
        join: VoiceJoin::new(),
        streams: StreamOpenings::new(),
        searches: MemberSearches::default(),
        previews: mpsc::unbounded_channel(),
    };
    if let Err(error) = session.connect().await {
        session.save_ready_state();
        return Ended::Failed(error);
    }
    session.run(requests, login).await
}

/// glibc otherwise holds freed READY allocations for the entire session.
/// Trim once after parsing, before the session starts handling requests.
fn trim_startup_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: malloc_trim only returns unused allocator pages to the OS.
        unsafe { malloc_trim(0) };
    }
}

/// Changes that can affect which activities may be reported.
enum Change {
    Login,
    Request(Option<Request>),
    Activity,
    Gateway(Result<Dispatch>),
    History(bool),
}

/// A connected session, and what it waits on.
struct Session<'a> {
    gateway: Gateway,
    history: super::history::History,
    /// A connection change invalidates history permission immediately.
    /// Only the latest refresh may restore it.
    connections: Option<futures_util::future::BoxFuture<'static, Result<Value>>>,
    links_known: bool,
    tracker: Tracker,
    shared: &'a mut Shared,
    publisher: Publisher,
    join: VoiceJoin,
    streams: StreamOpenings,
    searches: MemberSearches,
    acks: ReadAcks,
    /// When the custom status ends by itself.
    status_ends: Pin<Box<Sleep>>,
    /// When the soonest mute in force ends, in Unix milliseconds, and the
    /// wait for it, after which what shows muted changes by itself.
    mute_end: Option<u64>,
    mutes_end: Pin<Box<Sleep>>,
    /// When the next thread this account is in goes quiet, or its next
    /// timeout ends, in Unix milliseconds, and the wait for it, after which
    /// the thread stops listing or the timeout's limits lift.
    quiet: Option<u64>,
    quiets: Pin<Box<Sleep>>,
    /// When being away next changes the presence, in Unix milliseconds,
    /// and the wait for it.
    away_change: Option<u64>,
    away_changes: Pin<Box<Sleep>>,
    /// Discord's answers when asked for message requests' latest messages.
    previews: (mpsc::UnboundedSender<Value>, mpsc::UnboundedReceiver<Value>),
}

impl Session<'_> {
    async fn connect(&mut self) -> Result<()> {
        // This session shows the status the settings hold, as Discord's own apps do.
        self.show_presence().await?;
        self.shared.lists.publish_group(&self.tracker);
        self.ask_previews();
        self.shared
            .lists
            .connect(&self.tracker, &mut self.gateway, &mut self.shared.followed)
            .await
    }

    fn save_ready_state(&mut self) {
        self.shared.saved_unreads = self.tracker.unreads.save();
        self.shared.client_state.retain_servers(
            &self.tracker.servers,
            self.tracker.unreads.highest_last_message_id(),
        );
        cache::keep_ready_state(
            self.shared.client_state.clone(),
            self.shared.saved_unreads.clone(),
        );
    }

    async fn run(
        mut self,
        requests: &mut mpsc::UnboundedReceiver<Request>,
        login: &mut watch::Receiver<crate::api::Login>,
    ) -> Ended {
        loop {
            let done = tokio::select! {
                // Poll privacy changes before reporting, even when both
                // become ready between polls. The gateway and requests
                // still take fair turns with each other and the timers.
                change = async {
                    tokio::select! {
                        biased;
                        change = async {
                            tokio::select! {
                                _ = login.changed() => Change::Login,
                                request = requests.recv() => Change::Request(request),
                                () = activity_changed(&mut self.shared.activity) => Change::Activity,
                                () = activity_changed(&mut self.shared.music) => Change::Activity,
                                event = self.gateway.next() => Change::Gateway(event),
                            }
                        } => change,
                        refresh = self.history.next(), if self.shared.history_user.is_some() => Change::History(refresh),
                    }
                } => match change {
                    Change::Login => {
                        self.save_ready_state();
                        return Ended::LoginChanged;
                    }
                    Change::Request(Some(request)) => self.request(request).await,
                    Change::Request(None) => {
                        self.save_ready_state();
                        self.gateway.close().await;
                        return Ended::Dropped;
                    }
                    Change::Activity | Change::History(true) => self.show_presence().await,
                    Change::History(false) => Ok(()),
                    Change::Gateway(Ok(event)) => self.event(event).await,
                    Change::Gateway(Err(error)) => {
                        self.join.gateway_lost();
                        self.streams.fail("Discord disconnected while opening the stream.");
                        Err(error)
                    }
                },
                () = self.publisher.due(), if self.publisher.stale() => {
                    self.publisher.publish(&mut self.tracker, &self.shared.lists);
                    self.quiets_changed();
                    Ok(())
                }
                () = self.status_ends.as_mut(), if self.tracker.custom_status.as_ref().is_some_and(|custom| custom.expires_at_ms.is_some()) => {
                    self.tracker.custom_status = None;
                    self.publisher.changed();
                    self.show_presence().await
                }
                result = async {
                    match &mut self.connections {
                        Some(refresh) => refresh.await,
                        None => std::future::pending().await,
                    }
                } => {
                    self.connections = None;
                    if let Ok(links) = result {
                        self.shared.spotify.send_if_modified(|accounts| accounts.keep(&self.tracker.me, &links));
                        self.links_known = true;
                        self.show_presence().await
                    } else {
                        tracing::warn!("could not refresh Discord connections");
                        Ok(())
                    }
                }
                () = self.away_changes.as_mut(), if self.away_change.is_some() => {
                    self.show_presence().await
                }
                () = self.quiets.as_mut(), if self.quiet.is_some() => {
                    // Published again, it waits for the next.
                    self.quiet = None;
                    self.publisher.changed();
                    Ok(())
                }
                () = self.mutes_end.as_mut(), if self.mute_end.is_some() => {
                    self.publisher.changed();
                    self.mutes_changed();
                    Ok(())
                }
                () = activity_changed(&mut self.shared.followed) => {
                    self.shared.lists.follow(&mut self.gateway, &mut self.shared.followed).await
                }
                () = self.shared.lists.went_stale(), if self.shared.lists.unsent() => {
                    // The list on screen went stale without Discord sending it.
                    self.shared.lists.refresh(&mut self.gateway).await
                }
                Some(found) = self.previews.1.recv() => {
                    if self.tracker.put_previews(&found) {
                        self.publisher.changed();
                    }
                    Ok(())
                }
                () = self.acks.send_when_due(), if self.acks.waiting() => Ok(()),
                () = self.streams.timed_out(), if self.streams.waiting() => Ok(()),
                () = self.join.timed_out(), if self.join.waiting() => Ok(()),
            };
            if let Err(error) = done {
                self.save_ready_state();
                return Ended::Failed(error);
            }
        }
    }

    /// Acts on a request from the handle; an error ends the session.
    async fn request(&mut self, request: Request) -> Result<()> {
        let gateway = &mut self.gateway;
        match request {
            Request::Reconnect => Ok(()),
            Request::Join {
                guild,
                channel,
                reply,
            } => {
                // Updating mute in the same channel does not request a new
                // voice server. Release a leftover assignment of ours first.
                if self.tracker.in_voice_here(&guild)
                    && self.tracker.voice_channel(&guild) == Some(channel.as_str())
                {
                    gateway
                        .update_voice_state(server(&guild), None, false, false, false)
                        .await?;
                }
                let sent = gateway.join_voice(server(&guild), &channel).await;
                self.join.start(guild, channel, reply);
                sent
            }
            Request::Leave { guild } => {
                // A call there on another client stays: no channel would
                // take it out of that one too.
                if !self.join.leave(&guild) && !self.tracker.in_voice_here(&guild) {
                    return Ok(());
                }
                gateway
                    .update_voice_state(server(&guild), None, false, false, false)
                    .await
            }
            Request::SelfState {
                guild,
                channel,
                mute,
                deaf,
                video,
            } => {
                gateway
                    .update_voice_state(server(&guild), Some(&channel), mute, deaf, video)
                    .await
            }
            // It opens once it lists, so it lists as on screen already.
            Request::OpenThread {
                guild,
                id,
                thread,
                beside,
            } => {
                if let Some(thread) = &thread {
                    self.tracker.put_thread(&guild, thread);
                }
                if beside {
                    self.tracker.beside(Some(&id));
                    self.shared.beside = Some((guild, id));
                } else {
                    self.tracker.view(&guild, Some(&id));
                    self.shared.viewing = Some((guild, id));
                }
                self.publisher.changed();
                Ok(())
            }
            Request::Heard(heard) => {
                self.shared.heard.clone_from(&heard);
                if self.tracker.hear(heard) {
                    self.publisher.changed();
                }
                Ok(())
            }
            Request::Beside { guild, thread } => {
                if self.tracker.beside(thread.as_deref()) {
                    self.publisher.changed();
                }
                self.shared.beside = thread.map(|thread| (guild, thread));
                Ok(())
            }
            Request::MemberRows {
                guild,
                channel,
                first,
                last,
            } => {
                let channel = self.tracker.listed_channel(&guild, channel);
                self.shared
                    .lists
                    .rows_in_view(gateway, (&guild, &channel), first, last)
                    .await
            }
            Request::View { guild, channel } => {
                self.shared.viewing = channel.clone().map(|channel| (guild.clone(), channel));
                let threads = self.tracker.view(&guild, channel.as_deref());
                let channel = channel.map(|channel| self.tracker.listed_channel(&guild, channel));
                let listed = self
                    .shared
                    .lists
                    .view(&self.tracker, gateway, guild, channel)
                    .await?;
                if listed || threads {
                    self.publisher.changed();
                }
                Ok(())
            }
            Request::MarkRead {
                guild,
                channel,
                sync,
            } => {
                if let Some(message) = self.tracker.unreads.mark_read(&guild, &channel) {
                    self.publisher.changed();
                    if sync {
                        self.acks.read(channel, message);
                    }
                }
                Ok(())
            }
            Request::MarkUnread {
                channel,
                last,
                mentions,
                sync,
            } => {
                self.tracker.unreads.mark_unread(&channel, last, mentions);
                let mentions = mentions.total();
                self.publisher.changed();
                // A read on its way would read it again.
                self.acks.forget(&channel);
                if sync {
                    let api = self.shared.api.clone();
                    tokio::spawn(async move {
                        let last = last.to_string();
                        if let Err(error) = api.ack_manual(&channel, &last, mentions).await {
                            tracing::debug!(failure = ?crate::api::request_failure(&error), "could not mark a Discord channel unread");
                        }
                    });
                }
                Ok(())
            }
            Request::GoLive {
                guild,
                channel,
                reply,
            } => {
                self.streams
                    .go_live(gateway, &self.tracker, guild, channel, reply)
                    .await
            }
            Request::Watch { stream_key, reply } => {
                self.streams
                    .watch(gateway, &self.tracker, stream_key, reply)
                    .await
            }
            Request::EndStream { stream_key } => self.streams.end(gateway, &stream_key).await,
            Request::PauseStream { stream_key, paused } => {
                gateway.pause_stream(&stream_key, paused).await
            }
            Request::CustomStatus(custom) => {
                // The settings update that follows says the same; this
                // shows it without waiting.
                self.tracker.custom_status = custom;
                self.publisher.changed();
                self.custom_status_changed();
                self.show_presence().await
            }
            Request::Place {
                guild,
                placements,
                reply,
            } => {
                let was = self.tracker.place(&guild, &placements);
                if let Some(reply) = reply {
                    let _ = reply.send(was);
                }
                self.publisher.changed();
                Ok(())
            }
            Request::FileServer {
                server,
                source_folder,
                target,
                folder,
                before,
                reply,
            } => {
                let change =
                    self.tracker
                        .file_server(&server, source_folder, &target, folder, before);
                if change.is_some() {
                    self.publisher
                        .publish(&mut self.tracker, &self.shared.lists);
                }
                let _ = reply.send(change);
                Ok(())
            }
            Request::EditFolder {
                folder,
                name,
                color,
                delete,
                reply,
            } => {
                let change = self
                    .tracker
                    .edit_folder(&folder, name.as_deref(), color, delete);
                if change.is_some() {
                    self.publisher
                        .publish(&mut self.tracker, &self.shared.lists);
                }
                let _ = reply.send(change);
                Ok(())
            }
            Request::Favorites(encoded) => {
                self.tracker.favorite_settings(&encoded);
                self.publisher
                    .publish(&mut self.tracker, &self.shared.lists);
                Ok(())
            }
            Request::RestoreServerList(change) => {
                if self.tracker.restore_server_list(change) {
                    self.publisher
                        .publish(&mut self.tracker, &self.shared.lists);
                }
                Ok(())
            }
            Request::Status(status) => {
                self.tracker.status = status;
                self.publisher.changed();
                self.show_presence().await
            }
            Request::Inactive(since, show_idle, idle_after_ms) => {
                self.shared.inactive = since.map(|since| (since, show_idle, idle_after_ms));
                self.show_presence().await
            }
            Request::PluginActivity(activity) => {
                self.shared.plugin_activity = activity;
                self.show_presence().await
            }
            Request::PresenceFilter(filter) => {
                self.shared.presence_filter = filter;
                self.show_presence().await
            }
            Request::ActivityHistory(user) => {
                self.shared.history_user = user;
                self.show_presence().await
            }
            Request::ShowGame(shown) => {
                // As with the status, the settings update that follows agrees.
                self.tracker.show_game = shown;
                self.publisher.changed();
                self.show_presence().await
            }
            Request::Session(reply) => {
                let _ = reply.send(self.tracker.session.clone());
                Ok(())
            }
            Request::Soundboard { guilds } => gateway.request_soundboard_sounds(&guilds).await,
            Request::Search {
                guild,
                query,
                reply,
            } => self.searches.start(gateway, &guild, &query, reply).await,
            Request::Members {
                guild,
                users,
                reply,
            } => {
                // Discord answers at most 100 users per request; a reply
                // waits for the first hundred.
                let mut chunks = users.chunks(100);
                if let (Some(reply), Some(users)) = (reply, chunks.next()) {
                    self.searches.members(gateway, &guild, users, reply).await?;
                }
                for users in chunks {
                    gateway.request_members(&guild, users, None, false).await?;
                }
                Ok(())
            }
            Request::Presence { guild, user, reply } => {
                self.searches.presence(gateway, &guild, &user, reply).await
            }
            Request::MemberRole {
                guild,
                mut users,
                role,
                add,
            } => {
                {
                    let mut names = self
                        .shared
                        .names
                        .write()
                        .unwrap_or_else(|error| error.into_inner());
                    users.retain(|user| names.change_member_role(&guild, user, &role, add));
                }
                if !users.is_empty() {
                    self.shared.lists.members_changed(
                        &self.tracker,
                        &guild,
                        users.iter().map(String::as_str),
                    );
                    let _ = self.shared.live.send(Live::Names);
                }
                Ok(())
            }
        }
    }

    /// Gives an answer only this account sees the server of its channel,
    /// which Discord may leave off it, so it isn't taken for a DM's.
    fn place_ephemeral(&self, dispatch: &mut Dispatch) {
        let data = &mut dispatch.data;
        if !matches!(dispatch.event, Event::MessageCreate | Event::MessageUpdate)
            || !data["guild_id"].is_null()
            || data["flags"].as_u64().unwrap_or_default() & message::EPHEMERAL == 0
        {
            return;
        }
        let channel = data["channel_id"].as_str().unwrap_or_default();
        let guild = self
            .tracker
            .servers
            .iter()
            .find(|server| server.channel(channel).is_some())
            .map(|server| Value::from(server.id.as_str()));
        if let (Some(guild), Some(data)) = (guild, data.as_object_mut()) {
            data.insert("guild_id".into(), guild);
        }
    }

    /// Takes in a dispatched event; an error ends the session.
    async fn event(&mut self, mut dispatch: Dispatch) -> Result<()> {
        self.place_ephemeral(&mut dispatch);
        let (event, data) = (&dispatch.event, &dispatch.data);
        // A server update that no join or stream waits for moves one
        // under way.
        let awaited = match event {
            Event::VoiceServerUpdate => self.join.awaits(data),
            Event::StreamServerUpdate => self.streams.awaits(data),
            _ => true,
        };
        self.join.apply(&self.tracker, &dispatch);
        // Whether the tracker already took this event in, and changed.
        let mut applied = None;
        match event {
            Event::EmbeddedActivityUpdateV2 => {
                if let Some(channel) = self.tracker.embedded_activity(data) {
                    let _ = self.shared.live.send(Live::ActivityStarted { channel });
                }
            }
            Event::UserNoteUpdate => {
                if let Some(user) = data["id"].as_str() {
                    super::keep_note(
                        &self.shared.notes,
                        user,
                        data["note"].as_str().unwrap_or_default(),
                    );
                }
            }
            Event::ContentInventoryInboxStale => {
                let _ = self.shared.live.send(Live::ActivityFeedStale {
                    refresh_after_ms: data["refresh_after_ms"].as_u64(),
                });
            }
            Event::PresenceUpdate => self.shared.lists.presence(&self.tracker, data),
            Event::GuildMemberListUpdate => {
                if self.shared.lists.update(&self.tracker, data) {
                    self.publisher.changed();
                }
            }
            Event::ThreadMemberListUpdate | Event::ThreadMembersUpdate => {
                if self.shared.lists.thread_update(
                    &self.tracker,
                    data,
                    *event == Event::ThreadMemberListUpdate,
                ) {
                    self.publisher.changed();
                }
            }
            Event::GuildMembersChunk | Event::RateLimited => {
                applied = self.searches.answer(&mut self.tracker, &dispatch);
            }
            _ => {}
        }
        // Parsed once, for the timeline and for a notification.
        let message = matches!(event, Event::MessageCreate | Event::MessageUpdate)
            .then(|| message::parse(data))
            .flatten();
        let (me, session) = (&self.tracker.me, self.tracker.session.as_deref());
        for live in live_events(
            me,
            session,
            &self.shared.names,
            event,
            data,
            message.as_ref(),
        ) {
            let _ = self.shared.live.send(live);
        }
        // A message request shows its latest message.
        let previewed = match (event, &message) {
            (Event::MessageCreate | Event::MessageUpdate, Some(message)) => {
                self.tracker.preview(message)
            }
            (Event::MessageDelete, _) => self.tracker.unpreview(
                data["channel_id"].as_str().unwrap_or_default(),
                data["id"].as_str().unwrap_or_default(),
            ),
            _ => false,
        };
        if previewed {
            self.publisher.changed();
        }
        let notifies = *event == Event::MessageCreate && self.tracker.notifies(data);
        if notifies && let Some(message) = message {
            let guild = data["guild_id"].as_str().map(str::to_owned);
            let _ = self.shared.live.send(Live::Notify { guild, message });
        }
        if applied.unwrap_or_else(|| self.tracker.apply(event, data)) {
            self.publisher.changed();
            self.ask_previews();
        }
        // A server on screen, back from an outage or joined again, says
        // afresh when its busy voice channels' calls started.
        if *event == Event::GuildCreate
            && data["unavailable"].as_bool() != Some(true)
            && let Some(guild) = data["id"].as_str()
        {
            self.shared
                .lists
                .server_back(&mut self.gateway, guild)
                .await?;
        }
        // Names took the change in, so what shows the member follows; and
        // this account's messages its new display name and avatar.
        if matches!(event, Event::GuildMemberUpdate | Event::GuildMemberRemove) {
            self.shared.lists.member_changed(&self.tracker, data);
            let _ = self.shared.live.send(Live::Names);
        }
        if *event == Event::UserUpdate {
            self.shared.lists.user_changed(&self.tracker, data);
            let _ = self.shared.live.send(Live::Names);
        }
        if !awaited && let Some(moved) = self.tracker.moved(event, data) {
            let _ = self.shared.live.send(moved);
        }
        if *event == Event::UserGuildSettingsUpdate {
            self.mutes_changed();
        }
        if *event == Event::UserSettingsProtoUpdate {
            self.custom_status_changed();
            self.show_presence().await?;
        }
        if *event == Event::UserConnectionsUpdate {
            self.history.clear_music();
            self.links_known = false;
            let api = self.shared.api.clone();
            self.connections = Some(Box::pin(async move { api.connections().await }));
        }
        self.shared.lists.group_event(&self.tracker, &dispatch);
        if self.streams.waiting() {
            if event.is_stream() {
                self.streams.apply(&self.tracker, &dispatch);
            } else if *event == Event::VoiceStateUpdate {
                // This account's voice session may be what a stream waited for.
                self.streams.voice_changed(&self.tracker);
            }
        }
        self.shared
            .tap
            .tell(dispatch.event, dispatch.data, notifies);
        Ok(())
    }

    /// Sends the gateway this session's presence when it changed, and
    /// waits for the next time being away changes it.
    /// Asks Discord for the latest message of each message request that
    /// shows none, 25 at a time, as its requests list does.
    fn ask_previews(&mut self) {
        let wanted = self.tracker.previews_wanted();
        if wanted.is_empty() {
            return;
        }
        let (api, found) = (self.shared.api.clone(), self.previews.0.clone());
        tokio::spawn(async move {
            for channels in wanted.chunks(25) {
                match api.request_previews(channels).await {
                    Ok(answer) => {
                        let _ = found.send(answer);
                    }
                    Err(error) => {
                        tracing::debug!(failure = ?crate::api::request_failure(&error), "could not load message requests' messages");
                    }
                }
            }
        });
    }

    async fn show_presence(&mut self) -> Result<()> {
        let (away, next) = Away::after(
            self.shared.inactive.map(|(since, ..)| since),
            self.tracker.afk_timeout,
            self.shared
                .inactive
                .is_some_and(|(_, show_idle, _)| show_idle),
            self.shared
                .inactive
                .and_then(|(.., idle_after_ms)| idle_after_ms),
            now_ms(),
        );
        self.away_change = next;
        self.away_changes
            .as_mut()
            .reset(Instant::now() + until(next));
        let mut presence = self.tracker.own_presence(away);
        let activity = self.shared.activity.borrow_and_update().clone();
        let activity = activity.filter(|_| self.tracker.show_game);
        self.show_playing(activity.as_deref());
        // An invisible account shares no music, as in Discord's client.
        let music = self.shared.music.borrow_and_update().clone();
        let music = music.filter(|_| self.tracker.status != "invisible");
        crate::own_activity::merge(
            &mut presence,
            activity.as_deref(),
            music.as_ref().map(|song| song.activity.as_ref()),
        );
        // A plugin's activity goes last, and not while invisible.
        add_plugin_activity(
            &mut presence,
            self.shared
                .plugin_activity
                .as_deref()
                .filter(|_| self.tracker.status != "invisible"),
        );
        let filtered =
            crate::presence_filter::apply(self.shared.presence_filter.as_ref(), &mut presence)
                .await;
        if self.tracker.shows_here(&presence["activities"]) {
            self.publisher.changed();
        }
        if presence != self.shared.presence {
            self.gateway.update_presence(presence.clone()).await?;
            self.shared
                .lists
                .own_presence(&self.tracker, Presence::parse(&presence));
            self.shared.presence = presence;
        }
        if super::history::allowed(
            self.shared.history_user.as_deref(),
            &self.tracker.me,
            &self.tracker.status,
            filtered,
        ) {
            let music = music.as_ref().filter(|song| {
                self.links_known
                    && self
                        .shared
                        .spotify
                        .borrow()
                        .shares(&self.tracker.me, &song.connection)
            });
            self.history.sync(
                &self.shared.api,
                &self.shared.presence,
                self.tracker.show_game,
                activity.as_deref(),
                music,
            );
        } else {
            // Withdrawing permission sends nothing, even a game close.
            self.history = super::history::History::default();
        }
        Ok(())
    }

    /// Runs or stops what finds the game as the settings say, and shows the
    /// game played.
    fn show_playing(&mut self, activity: Option<&Value>) {
        let shown = self.tracker.show_game;
        self.shared.show_game.send_if_modified(|old| {
            let changed = *old != shown;
            *old = shown;
            changed
        });
        let playing = activity.and_then(crate::own_activity::Playing::of);
        if self.tracker.playing.as_deref() != playing.as_ref() {
            self.tracker.playing = playing.map(Arc::new);
            self.publisher.changed();
        }
    }

    /// Waits for the custom status as it is now to end by itself.
    fn custom_status_changed(&mut self) {
        self.status_ends
            .as_mut()
            .reset(Instant::now() + status_left(&self.tracker));
    }
}

/// A stopped activity bridge must not spin the session loop.
async fn activity_changed<T>(activity: &mut watch::Receiver<T>) {
    if activity.changed().await.is_ok() {
        return;
    }
    std::future::pending::<()>().await;
}

impl Session<'_> {
    /// Waits for the soonest mute in force now to end. The wait is set
    /// again even for the same end, since one that elapsed would otherwise
    /// end at once each time it's polled.
    fn mutes_changed(&mut self) {
        self.mute_end = self.tracker.unreads.next_mute_end();
        self.mutes_end
            .as_mut()
            .reset(Instant::now() + until(self.mute_end));
    }
}

impl Session<'_> {
    /// Waits for the next thread to go quiet or timeout to end, once a
    /// snapshot is out. The wait is set only when its end moves.
    fn quiets_changed(&mut self) {
        let quiet = self.tracker.next_quiet(now_ms());
        if quiet != self.quiet {
            self.quiet = quiet;
            self.quiets.as_mut().reset(Instant::now() + until(quiet));
        }
    }
}

/// How long until `at`, in Unix milliseconds; long when there's no `at`.
fn until(at: Option<u64>) -> Duration {
    at.map_or(Duration::from_secs(86_400 * 365), |at| {
        Duration::from_millis(at.saturating_sub(now_ms()))
    })
}

/// How long until the custom status ends by itself; long when it doesn't.
fn status_left(tracker: &Tracker) -> Duration {
    tracker
        .custom_status
        .as_ref()
        .and_then(|custom| custom.expires_at_ms)
        .map_or(Duration::from_secs(86_400 * 365), |at| {
            Duration::from_millis(at.saturating_sub(now_ms()))
        })
}

#[cfg(test)]
mod tests {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        time::timeout,
    };
    use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

    use super::*;
    use crate::spotify::Accounts;

    const WAIT: Duration = Duration::from_secs(10);

    /// The activities of the next presence this session sends Discord.
    async fn sent_activities(peer: &mut WebSocketStream<TcpStream>) -> Value {
        loop {
            let message = timeout(WAIT, peer.next()).await.unwrap().unwrap().unwrap();
            if let Message::Text(text) = message {
                let mut command: Value = serde_json::from_str(text.as_str()).unwrap();
                if command["op"] == 3 {
                    return command["d"]["activities"].take();
                }
            }
        }
    }

    async fn dispatch(
        peer: &mut WebSocketStream<TcpStream>,
        sequence: u64,
        name: &str,
        data: Value,
    ) {
        let dispatch = json!({"op": 0, "s": sequence, "t": name, "d": data});
        peer.send(Message::text(dispatch.to_string()))
            .await
            .unwrap();
    }

    /// Over sockets, from READY's links and the song to what Discord hears.
    #[tokio::test]
    async fn the_song_joins_the_presence_and_the_links_follow_discord() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let presence = json!({"status": "online", "since": 0, "activities": [], "afk": false});
        let ready = json!({
            "session_id": "mine",
            "user": {"id": "7", "username": "me"},
            "connected_accounts": [{"type": "spotify", "id": "x", "show_activity": true}],
        });
        let (connected, mut peer) =
            tokio::join!(Gateway::connect_at(&url, presence.clone()), async {
                let (stream, _) = listener.accept().await.unwrap();
                let mut peer = accept_async(stream).await.unwrap();
                let hello = json!({"op": 10, "d": {"heartbeat_interval": 45_000}});
                peer.send(Message::text(hello.to_string())).await.unwrap();
                // The identify.
                peer.next().await.unwrap().unwrap();
                dispatch(&mut peer, 1, "READY", ready).await;
                peer
            });
        let (gateway, ready) = connected.unwrap();
        // Where the session asks for the links again.
        let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Api::anonymous().unwrap();
        api.base = format!("http://{}", http.local_addr().unwrap());

        let (snapshots, _watcher) = watch::channel(Arc::new(Snapshot::default()));
        let (live, _) = broadcast::channel(16);
        let names = Arc::new(RwLock::new(Names::default()));
        let (_game, activity) = watch::channel(None);
        let (show_game, _shown) = watch::channel(true);
        let (music, music_seen) = watch::channel(None);
        let (spotify, mut accounts) = watch::channel(Accounts::default());
        let mut shared = Shared {
            snapshots,
            live: live.clone(),
            names: names.clone(),
            notes: super::super::Notes::default(),
            api: Arc::new(api),
            lists: MemberLists::new(vec![], live, names, Presence::Online),
            presence,
            activity,
            tap: crate::rpc_client::Tap::default(),
            followed: watch::channel(Default::default()).1,
            show_game,
            music: music_seen,
            history_user: None,
            spotify,
            plugin_activity: None,
            presence_filter: None,
            inactive: None,
            viewing: None,
            beside: None,
            heard: None,
            client_state: ready::ClientState::default(),
            saved_unreads: crate::unread::SavedUnreads::default(),
        };
        let (requests, mut received) = mpsc::unbounded_channel();
        let session = tokio::spawn(async move {
            let mut login = shared.api.login();
            connected_session(gateway, ready, &mut received, &mut shared, &mut login).await;
        });
        timeout(WAIT, accounts.changed()).await.unwrap().unwrap();

        let song = json!({"type": 2, "name": "Spotify", "details": "A Song"});
        music.send_replace(Some(Arc::new(crate::spotify::Song {
            activity: Arc::new(song.clone()),
            connection: "x".into(),
        })));
        let mut sent = sent_activities(&mut peer).await;
        while sent != json!([song]) {
            sent = sent_activities(&mut peer).await;
        }
        // Invisible shares none of it, as Discord's client doesn't.
        requests.send(Request::Status("invisible".into())).unwrap();
        assert_eq!(sent_activities(&mut peer).await, json!([]));
        requests.send(Request::Status("online".into())).unwrap();
        assert_eq!(sent_activities(&mut peer).await, json!([song]));
        // A pause takes the song out at once.
        music.send_replace(None);
        assert_eq!(sent_activities(&mut peer).await, json!([]));

        // The links changed, so Discord is asked which they are: none now.
        dispatch(&mut peer, 2, "USER_CONNECTIONS_UPDATE", json!({})).await;
        let (mut asked, _) = timeout(WAIT, http.accept()).await.unwrap().unwrap();
        let mut line = [0; 4096];
        let got = asked.read(&mut line).await.unwrap();
        assert!(String::from_utf8_lossy(&line[..got]).starts_with("GET /users/@me/connections "));
        asked
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n[]")
            .await
            .unwrap();
        timeout(WAIT, accounts.changed()).await.unwrap().unwrap();

        session.abort();
    }
}
