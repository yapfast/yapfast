//! The member lists Yapfast shows beside a channel: the one on screen, those
//! kept for channels shown lately, and the subscriptions that bring them.

use std::{
    collections::{HashMap, HashSet},
    pin::Pin,
    sync::{Arc, RwLock},
};

use anyhow::Result;
use serde_json::Value;
use tokio::{
    sync::{broadcast, watch},
    time::{Duration, Instant, Sleep},
};

use super::{Live, Snapshot, tracker::Tracker};
use crate::{
    cache,
    event::Event,
    gateway::{Dispatch, Gateway},
    member_list::{self, ListedMember, MemberList, Presence},
    message::Names,
    ready::PRIVATE,
    rpc_client::Followed,
};

/// Member lists kept for channels shown again.
const LISTS: usize = 40;
/// How long a member list Discord sent stands without asking again. A list
/// Discord still sends stays current however old.
const LIST_FRESH: Duration = Duration::from_secs(10 * 60);
/// The ranges a list asks for until its rows in view say otherwise, as
/// Discord's client asks for a channel's list as it's opened.
const FIRST_RANGE: [[usize; 2]; 1] = [[0, member_list::ROWS - 1]];

pub(super) struct MemberLists {
    live: broadcast::Sender<Live>,
    names: Arc<RwLock<Names>>,
    /// Servers with a channel on screen, subscribed again after reconnecting.
    viewing: HashSet<String>,
    /// The other servers subscribed this session, whose messages RPC clients
    /// follow.
    following: HashSet<String>,
    /// The servers asked this session when their busy voice channels'
    /// calls started, with op 43, and the server on screen, a forum's
    /// included, which a new session asks again; none for a DM.
    asked: HashSet<String>,
    on_screen: Option<String>,
    /// The server and channel whose member list is on screen.
    listing: Option<(String, String)>,
    /// The group DM on screen, whose members Yapfast lists itself.
    group: Option<String>,
    /// Member lists of channels shown lately, newest last, to show again at
    /// once while Discord sends them afresh.
    kept: Vec<MemberList>,
    /// The member list of the channel on screen, while connected.
    shown: Option<MemberList>,
    /// The ranges of rows the list on screen wants, for those in view;
    /// see [`member_list::ranges`].
    ranges: Vec<[usize; 2]>,
    /// The readers each server's subscription lists, while connected, and
    /// the ranges of rows it asked for.
    subscribed: HashMap<String, (String, Vec<[usize; 2]>)>,
    /// When the list on screen goes stale, unless Discord still sends it.
    stale: Pin<Box<Sleep>>,
    /// This account's presence as it last told Discord, which its row
    /// shows: Discord lists it online even while it's invisible.
    own: Presence,
}

impl MemberLists {
    pub(super) fn new(
        kept: Vec<MemberList>,
        live: broadcast::Sender<Live>,
        names: Arc<RwLock<Names>>,
        own: Presence,
    ) -> Self {
        Self {
            live,
            names,
            viewing: HashSet::new(),
            following: HashSet::new(),
            asked: HashSet::new(),
            on_screen: None,
            listing: None,
            group: None,
            kept,
            shown: None,
            ranges: FIRST_RANGE.to_vec(),
            subscribed: HashMap::new(),
            stale: Box::pin(tokio::time::sleep(LIST_FRESH)),
            own,
        }
    }

    /// Shows this account's row with the presence it just told Discord.
    pub(super) fn own_presence(&mut self, tracker: &Tracker, presence: Presence) {
        if self.own != presence {
            self.own = presence;
            self.publish(tracker);
            self.publish_group(tracker);
        }
    }

    /// The channel whose member list is on screen, and how many members it
    /// lists, as [`Snapshot::listed`].
    pub(super) fn listed(&self) -> Option<(String, u64)> {
        self.shown
            .as_ref()
            .and_then(|list| Some((list.channel().to_owned(), list.count()?)))
    }

    /// Picks up the list on screen in a new session, which has no
    /// subscriptions: those of servers on screen go again, and of those RPC
    /// clients follow. The server whose channel is on screen is asked again
    /// when its voice channels' calls started; the others are as they're
    /// opened.
    pub(super) async fn connect(
        &mut self,
        tracker: &Tracker,
        gateway: &mut Gateway,
        followed: &mut watch::Receiver<Followed>,
    ) -> Result<()> {
        self.shown = self.listing.clone().map(|(guild, channel)| {
            let readers = tracker.readers(&guild, &channel);
            self.take(&guild, &channel, &readers)
        });
        self.subscribed.clear();
        for guild in &self.viewing {
            let mut channel = None;
            if let Some(list) = self.shown.as_ref().filter(|list| list.guild() == guild) {
                self.subscribed.insert(
                    guild.clone(),
                    (list.readers().to_owned(), self.ranges.clone()),
                );
                if list.is_thread() {
                    gateway
                        .subscribe_thread_members(guild, list.channel())
                        .await?;
                    continue;
                }
                channel = Some((list.channel(), self.ranges.as_slice()));
            }
            gateway.subscribe(guild, channel).await?;
        }
        self.following.clear();
        self.follow(gateway, followed).await?;
        if let Some(guild) = self.on_screen.clone() {
            self.ask(gateway, &guild).await?;
        }
        self.stale.as_mut().reset(Instant::now() + LIST_FRESH);
        Ok(())
    }

    /// Subscribes to the servers RPC clients follow that aren't yet, as large
    /// servers send messages only to subscribers. One on screen keeps its
    /// subscription, which may bring a member list.
    pub(super) async fn follow(
        &mut self,
        gateway: &mut Gateway,
        followed: &mut watch::Receiver<Followed>,
    ) -> Result<()> {
        let new: Vec<String> = followed
            .borrow_and_update()
            .keys()
            .filter(|guild| !self.viewing.contains(*guild) && !self.following.contains(*guild))
            .cloned()
            .collect();
        for guild in new {
            gateway.subscribe(&guild, None).await?;
            self.following.insert(guild);
        }
        Ok(())
    }

    /// Drops what only a session had. The list on screen is kept with the
    /// others, so the next session, or the saved account while offline,
    /// shows it again at once.
    pub(super) fn disconnected(&mut self) {
        if let Some(list) = self.shown.take() {
            self.keep(list);
        }
        self.subscribed.clear();
        self.asked.clear();
    }

    /// Asks when `guild`'s busy voice channels' calls started, once a
    /// session: Discord says when one starts or ends after that.
    async fn ask(&mut self, gateway: &mut Gateway, guild: &str) -> Result<()> {
        if self.asked.insert(guild.to_owned()) {
            gateway.request_channel_info(guild).await?;
        }
        Ok(())
    }

    /// Asks again when the calls of a server asked this session, or on
    /// screen, started, as it comes back from an outage or is joined again,
    /// having lost its times when it went.
    pub(super) async fn server_back(&mut self, gateway: &mut Gateway, guild: &str) -> Result<()> {
        if self.asked.contains(guild) || self.on_screen.as_deref() == Some(guild) {
            self.asked.remove(guild);
            self.ask(gateway, guild).await?;
        }
        Ok(())
    }

    /// Notes a channel on screen while Discord can't be told, and shows the
    /// member list kept for it. With [`PRIVATE`] as the server, notes the
    /// group DM on screen.
    pub(super) fn view_offline(
        &mut self,
        snapshots: &watch::Sender<Arc<Snapshot>>,
        guild: String,
        channel: Option<String>,
    ) {
        if guild == PRIVATE {
            self.group = channel;
            self.on_screen = None;
            return;
        }
        self.on_screen = Some(guild.clone());
        if let Some(channel) = channel {
            self.show_kept(snapshots, &guild, &channel);
            self.listing = Some((guild.clone(), channel));
        }
        self.group = None;
        self.viewing.insert(guild);
    }

    /// Tells Discord a server's channel is on screen, and shows its member
    /// list, at once when one is kept for it. With [`PRIVATE`] as the
    /// server, shows the group DM's members. Returns whether the list on
    /// screen changed, and with it the count [`Self::listed`] gives.
    pub(super) async fn view(
        &mut self,
        tracker: &Tracker,
        gateway: &mut Gateway,
        guild: String,
        channel: Option<String>,
    ) -> Result<bool> {
        if guild == PRIVATE {
            self.group = channel;
            self.on_screen = None;
            self.publish_group(tracker);
            return Ok(false);
        }
        self.on_screen = Some(guild.clone());
        self.group = None;
        let new = self.viewing.insert(guild.clone());
        // When its busy voice channels' calls started, which their rows show.
        self.ask(gateway, &guild).await?;
        let Some(channel) = channel else {
            if new {
                gateway.subscribe(&guild, None).await?;
            }
            return Ok(false);
        };
        self.listing = Some((guild.clone(), channel.clone()));
        let readers = tracker.readers(&guild, &channel);
        match self.shown.as_mut() {
            // Channels with the same readers share a list.
            Some(list) if list.guild() == guild && list.readers() == readers => {
                list.show_for(&channel);
            }
            _ => {
                let list = self.take(&guild, &channel, &readers);
                if let Some(previous) = self.shown.replace(list) {
                    self.keep(previous);
                }
                // Its first range, until its rows in view say otherwise.
                self.ranges = FIRST_RANGE.to_vec();
            }
        }
        // Shown at once from the cache, until Discord's sync.
        if self.shown.as_ref().is_some_and(MemberList::synced) {
            self.publish(tracker);
        }
        let sent = self.refresh(gateway).await;
        if new && !self.subscribed.contains_key(&guild) {
            gateway.subscribe(&guild, None).await?;
        }
        sent.map(|()| true)
    }

    /// Whether the list on screen is one Discord doesn't send, so it goes
    /// stale.
    pub(super) fn unsent(&self) -> bool {
        self.shown.as_ref().is_some_and(|list| {
            self.subscribed
                .get(list.guild())
                .is_none_or(|(readers, _)| readers != list.readers())
        })
    }

    /// Waits until the list on screen went stale without Discord sending it.
    pub(super) async fn went_stale(&mut self) {
        self.stale.as_mut().await;
    }

    /// Asks Discord for the member list on screen, its ranges in view,
    /// unless Discord already sends them, or sent the list within
    /// [`LIST_FRESH`] and only its first range is in view; then it's asked
    /// for when it's due.
    pub(super) async fn refresh(&mut self, gateway: &mut Gateway) -> Result<()> {
        let Some(list) = self.shown.as_mut() else {
            return Ok(());
        };
        let subscribed = self.subscribed.get(list.guild());
        let sent = subscribed.filter(|(readers, _)| readers == list.readers());
        if sent.is_some_and(|(_, ranges)| *ranges == self.ranges)
            && (!list.is_thread() || list.synced())
        {
            return Ok(());
        }
        if sent.is_none()
            && subscribed.is_none_or(|(readers, _)| !readers.starts_with("thread:"))
            && self.ranges == FIRST_RANGE
            && list.heard_within(LIST_FRESH)
            && let Some(at) = list.stale_at(LIST_FRESH)
        {
            self.stale.as_mut().reset(at.into());
            return Ok(());
        }
        self.subscribed.insert(
            list.guild().to_owned(),
            (list.readers().to_owned(), self.ranges.clone()),
        );
        if list.is_thread() {
            return gateway
                .subscribe_thread_members(list.guild(), list.channel())
                .await;
        }
        gateway
            .subscribe(list.guild(), Some((list.channel(), &self.ranges)))
            .await
    }

    /// Notes the rows of the list on screen in view, `first` to `last`, and
    /// asks Discord for the ranges they need, as Discord's client does as
    /// its list scrolls.
    pub(super) async fn rows_in_view(
        &mut self,
        gateway: &mut Gateway,
        target: (&str, &str),
        first: usize,
        last: usize,
    ) -> Result<()> {
        if self.wants(target, first, last) {
            self.refresh(gateway).await?;
        }
        Ok(())
    }

    /// Notes the rows of the list on screen in view, for the ranges asked
    /// for next; returns whether they changed. Rows of another list, one
    /// no longer on screen, are left out.
    pub(super) fn wants(&mut self, target: (&str, &str), first: usize, last: usize) -> bool {
        let (guild, channel) = target;
        if self.shown.as_ref().is_some_and(MemberList::is_thread) {
            return false;
        }
        if self
            .listing
            .as_ref()
            .is_none_or(|(on, shown)| on != guild || shown != channel)
        {
            return false;
        }
        let ranges = member_list::ranges(first, last);
        if ranges == self.ranges {
            return false;
        }
        self.ranges = ranges;
        true
    }

    /// Takes in a member list update, for the list on screen or one kept;
    /// returns whether the count on screen changed.
    pub(super) fn update(&mut self, tracker: &Tracker, data: &Value) -> bool {
        let mut names = self
            .names
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mut changed, mut counted) = (false, false);
        if let Some(list) = self.shown.as_mut() {
            let count = list.count();
            changed = list.apply(data, &mut names, true);
            counted = list.count() != count;
        }
        // Or a list kept from before, which Discord still sends.
        if !changed {
            for kept in &mut self.kept {
                if kept.apply(data, &mut names, false) {
                    break;
                }
            }
        }
        drop(names);
        // A list Discord just sent is saved for the next start.
        let sent = data["ops"]
            .as_array()
            .is_some_and(|ops| ops.iter().any(|op| op["op"] == "SYNC"));
        if changed && sent {
            cache::keep_lists(
                self.kept
                    .iter()
                    .cloned()
                    .chain(self.shown.as_ref().map(MemberList::first_range))
                    .collect(),
            );
        }
        if changed {
            self.publish(tracker);
        }
        counted
    }

    /// A thread's participant list comes as a whole, separately from the
    /// guild member list. Ignore updates for posts that are no longer open.
    pub(super) fn thread_update(
        &mut self,
        tracker: &Tracker,
        data: &Value,
        snapshot: bool,
    ) -> bool {
        let Some(list) = self.shown.as_mut().filter(|list| list.is_thread()) else {
            return false;
        };
        let count = list.count();
        let changed = {
            let mut names = self
                .names
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            list.apply_thread(data, &mut names, snapshot)
        };
        let counted = count != list.count();
        if changed {
            self.publish(tracker);
        }
        counted
    }

    /// Takes in a presence for the list on screen.
    pub(super) fn presence(&mut self, tracker: &Tracker, data: &Value) {
        if self.shown.as_mut().is_some_and(|list| list.presence(data)) {
            self.publish(tracker);
        }
    }

    /// Shows the list on screen again after a change to someone it lists
    /// that came without a list operation, as GUILD_MEMBER_UPDATE's roles,
    /// nickname or timeout may.
    pub(super) fn member_changed(&self, tracker: &Tracker, data: &Value) {
        if let Some(guild) = data["guild_id"].as_str() {
            let user = data["user"]["id"]
                .as_str()
                .or_else(|| data["user_id"].as_str());
            self.members_changed(tracker, guild, user.into_iter());
        }
    }

    pub(super) fn members_changed<'a>(
        &self,
        tracker: &Tracker,
        guild: &str,
        mut users: impl Iterator<Item = &'a str>,
    ) {
        if self
            .shown
            .as_ref()
            .is_some_and(|list| guild == list.guild() && users.any(|user| list.lists(user)))
        {
            self.publish(tracker);
        }
    }

    /// Shows the list on screen again after USER_UPDATE changed this
    /// account's display name or avatar, if it lists it.
    pub(super) fn user_changed(&self, tracker: &Tracker, data: &Value) {
        let user = data["id"].as_str();
        if self
            .shown
            .as_ref()
            .is_some_and(|list| user.is_some_and(|user| list.lists(user)))
        {
            self.publish(tracker);
        }
    }

    /// Shows the group DM's members again after an event that may change
    /// them. Server events, such as presences in a server, don't.
    pub(super) fn group_event(&self, tracker: &Tracker, event: &Dispatch) {
        if self.group.is_some()
            && event.data["guild_id"].is_null()
            && matches!(
                event.event,
                Event::ReadySupplemental
                    | Event::PresenceUpdate
                    | Event::UserUpdate
                    | Event::ChannelUpdate
                    | Event::ChannelRecipientAdd
                    | Event::ChannelRecipientRemove
            )
        {
            self.publish_group(tracker);
        }
    }

    /// The members of the group DM on screen.
    pub(super) fn publish_group(&self, tracker: &Tracker) {
        let Some(channel) = &self.group else {
            return;
        };
        if let Some(mut members) = tracker.group_members(channel) {
            self.show_own(&mut members, &tracker.me);
            let _ = self.live.send(Live::Members {
                channel: channel.clone(),
                members,
                rows: None,
            });
        }
    }

    fn publish(&self, tracker: &Tracker) {
        let Some(list) = &self.shown else {
            return;
        };
        let server = tracker
            .servers
            .iter()
            .find(|server| server.id == list.guild())
            .map(Arc::as_ref);
        let names = self
            .names
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mut members, rows) = list.listing(server, &names);
        self.show_own(&mut members, &tracker.me);
        let _ = self.live.send(Live::Members {
            channel: list.channel().to_owned(),
            members,
            rows,
        });
    }

    /// Gives this account's row its own presence, as Discord's apps do.
    fn show_own(&self, members: &mut [ListedMember], me: &str) {
        if let Some(member) = members.iter_mut().find(|member| member.user_id == me) {
            member.presence = self.own;
        }
    }

    /// Shows the member list kept for a channel while Discord can't send it,
    /// as when starting from the saved account.
    fn show_kept(&self, snapshots: &watch::Sender<Arc<Snapshot>>, guild: &str, channel: &str) {
        let snapshot = snapshots.borrow().clone();
        let Some(server) = snapshot.servers.iter().find(|server| server.id == guild) else {
            return;
        };
        let readers = server.readers(channel);
        let Some(list) = self
            .kept
            .iter()
            .find(|list| list.guild() == guild && list.readers() == readers && list.synced())
        else {
            return;
        };
        let (mut members, rows) = {
            let names = self
                .names
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            list.listing(Some(server), &names)
        };
        if let Some(me) = &snapshot.user_id {
            self.show_own(&mut members, me);
        }
        let _ = self.live.send(Live::Members {
            channel: channel.to_owned(),
            members,
            rows,
        });
        if let Some(count) = list.count() {
            snapshots.send_modify(|snapshot| {
                Arc::make_mut(snapshot).listed = Some((channel.to_owned(), count));
            });
        }
    }

    /// Keeps a member list Discord sent, for when a channel with the same
    /// readers is shown again: its first range, which shows at the top.
    fn keep(&mut self, list: MemberList) {
        if !list.synced() || list.is_thread() {
            return;
        }
        let list = list.first_range();
        self.kept
            .retain(|kept| kept.guild() != list.guild() || kept.readers() != list.readers());
        self.kept.push(list);
        if self.kept.len() > LISTS {
            self.kept.remove(0);
        }
        cache::keep_lists(self.kept.clone());
    }

    /// The member list kept for channels with these readers, shown for
    /// `channel`, or an empty one.
    fn take(&mut self, guild: &str, channel: &str, readers: &str) -> MemberList {
        match self
            .kept
            .iter()
            .position(|list| list.guild() == guild && list.readers() == readers)
        {
            Some(index) => {
                let mut list = self.kept.remove(index);
                list.show_for(channel);
                list
            }
            None => MemberList::new(guild.to_owned(), channel.to_owned(), readers.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio::{
        net::{TcpListener, TcpStream},
        time::timeout,
    };
    use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

    use super::*;
    use crate::{api::Api, rpc_client::Host};

    const WAIT: Duration = Duration::from_secs(10);

    /// A gateway session that's READY, and Discord's end of it.
    async fn session() -> (Gateway, WebSocketStream<TcpStream>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (connected, discord) = tokio::join!(Gateway::connect_at(&url, json!({})), async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut discord = accept_async(stream).await.unwrap();
            let hello = json!({"op": 10, "d": {"heartbeat_interval": 45_000}});
            discord
                .send(Message::text(hello.to_string()))
                .await
                .unwrap();
            // The identify.
            discord.next().await.unwrap().unwrap();
            let ready = json!({"op": 0, "s": 1, "t": "READY",
                "d": {"session_id": "session", "resume_gateway_url": &url}});
            discord
                .send(Message::text(ready.to_string()))
                .await
                .unwrap();
            discord
        });
        (connected.unwrap().0, discord)
    }

    /// The servers subscribed to, with what each subscription asks, until a
    /// last one to "end" that this sends.
    async fn subscriptions(
        gateway: &mut Gateway,
        discord: &mut WebSocketStream<TcpStream>,
    ) -> Vec<(String, Value)> {
        gateway.subscribe("end", None).await.unwrap();
        let mut subscribed = Vec::new();
        loop {
            let message = timeout(WAIT, discord.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let Message::Text(text) = message else {
                continue;
            };
            let command: Value = serde_json::from_str(text.as_str()).unwrap();
            if command["op"] != 37 {
                continue;
            }
            for (guild, subscription) in command["d"]["subscriptions"].as_object().unwrap() {
                if guild == "end" {
                    return subscribed;
                }
                subscribed.push((guild.clone(), subscription.clone()));
            }
        }
    }

    fn host() -> Host {
        let (_snapshots, snapshots) = watch::channel(Arc::default());
        Host::fixture(Api::anonymous().unwrap(), snapshots)
    }

    #[tokio::test]
    async fn servers_rpc_clients_follow_are_subscribed_in_each_session() {
        let (live, _) = broadcast::channel(8);
        let names = Arc::<RwLock<Names>>::default();
        let tracker = Tracker::from_ready("1".into(), &json!({}), names.clone());
        let mut lists = MemberLists::new(Vec::new(), live, names, Presence::Online);
        let host = host();
        let mut followed = host.followed.subscribe();
        // Followed before a session, the server is subscribed as it starts.
        let first = host.follow_messages("20");
        let (mut gateway, mut discord) = session().await;
        lists
            .connect(&tracker, &mut gateway, &mut followed)
            .await
            .unwrap();
        let plain = json!({"typing": true, "activities": true, "threads": true});
        assert_eq!(
            subscriptions(&mut gateway, &mut discord).await,
            [("20".to_owned(), plain.clone())]
        );
        // Another follower of it asks nothing more; another server is
        // subscribed alone.
        let second = host.follow_messages("20");
        let other = host.follow_messages("21");
        assert!(followed.has_changed().unwrap());
        lists.follow(&mut gateway, &mut followed).await.unwrap();
        assert_eq!(
            subscriptions(&mut gateway, &mut discord).await,
            [("21".to_owned(), plain.clone())]
        );
        // Still followed by one, the server is subscribed in the next session;
        // followed by none, it isn't.
        drop(first);
        drop(other);
        let (mut gateway, mut discord) = session().await;
        lists
            .connect(&tracker, &mut gateway, &mut followed)
            .await
            .unwrap();
        assert_eq!(
            subscriptions(&mut gateway, &mut discord).await,
            [("20".to_owned(), plain)]
        );
        drop(second);
        let (mut gateway, mut discord) = session().await;
        lists
            .connect(&tracker, &mut gateway, &mut followed)
            .await
            .unwrap();
        assert!(subscriptions(&mut gateway, &mut discord).await.is_empty());
    }

    #[tokio::test]
    async fn a_followed_server_on_screen_keeps_its_member_list() {
        let (live, _) = broadcast::channel(8);
        let names = Arc::<RwLock<Names>>::default();
        let tracker = Tracker::from_ready("1".into(), &json!({}), names.clone());
        let mut lists = MemberLists::new(Vec::new(), live, names, Presence::Online);
        let host = host();
        let mut followed = host.followed.subscribe();
        let (mut gateway, mut discord) = session().await;
        lists
            .connect(&tracker, &mut gateway, &mut followed)
            .await
            .unwrap();
        lists
            .view(&tracker, &mut gateway, "10".into(), Some("11".into()))
            .await
            .unwrap();
        let listed = subscriptions(&mut gateway, &mut discord).await;
        assert_eq!(listed.len(), 1);
        assert!(listed[0].1["channels"]["11"].is_array(), "{listed:?}");
        let _following = host.follow_messages("10");
        lists.follow(&mut gateway, &mut followed).await.unwrap();
        assert!(subscriptions(&mut gateway, &mut discord).await.is_empty());
        let (mut gateway, mut discord) = session().await;
        lists
            .connect(&tracker, &mut gateway, &mut followed)
            .await
            .unwrap();
        assert_eq!(subscriptions(&mut gateway, &mut discord).await, listed);
    }

    /// Discord's sync of list `id` in server 10, listing Bob.
    fn sync(id: &str) -> Value {
        json!({
            "guild_id": "10", "id": id, "member_count": 1,
            "groups": [{"id": "online", "count": 1}],
            "ops": [{"op": "SYNC", "range": [0, 99], "items": [
                {"group": {"id": "online", "count": 1}},
                {"member": {"user": {"id": "2", "username": "bob"}, "roles": [], "nick": null}},
            ]}],
        })
    }

    #[tokio::test]
    async fn the_list_on_screen_is_kept_through_a_disconnect() {
        let (live, _) = broadcast::channel(8);
        let mut lists = MemberLists::new(Vec::new(), live, Arc::default(), Presence::Online);
        let mut list = MemberList::new("10".into(), "11".into(), "everyone".into());
        list.apply(&sync("everyone"), &mut Names::default(), true);
        assert!(list.synced());
        lists.listing = Some(("10".into(), "11".into()));
        lists.shown = Some(list);
        lists.disconnected();
        assert!(lists.shown.is_none());
        // The next session takes it up again rather than starting empty.
        let taken = lists.take("10", "11", "everyone");
        assert!(taken.synced());
        assert_eq!(taken.count(), Some(1));
    }

    #[tokio::test]
    async fn a_channel_shown_before_keeps_its_list() {
        let (live, _) = broadcast::channel(8);
        let names = Arc::<RwLock<Names>>::default();
        let tracker = Tracker::from_ready("1".into(), &json!({}), names.clone());
        let mut lists = MemberLists::new(Vec::new(), live, names, Presence::Online);
        lists.shown = Some(MemberList::new("10".into(), "11".into(), "everyone".into()));
        lists.update(&tracker, &sync("everyone"));
        // Another channel, with other readers, is shown: Discord stops sending
        // the first list, and its sync comes once more, late.
        let second = MemberList::new("10".into(), "12".into(), "3007946959".into());
        let first = lists.shown.replace(second).unwrap();
        lists.keep(first);
        lists.update(
            &tracker,
            &json!({"guild_id": "10", "id": "everyone", "ops": [{"op": "INVALIDATE", "range": [0, 99]}]}),
        );
        lists.update(&tracker, &sync("everyone"));
        assert!(
            !lists.shown.as_ref().unwrap().synced(),
            "the first channel's list isn't the second's"
        );
        // Shown again, the first channel lists Bob still.
        let names = lists.names.clone();
        let taken = lists.take("10", "11", "everyone");
        let members = taken.members(None, &names.read().unwrap());
        assert_eq!(members.len(), 1);
    }

    #[tokio::test]
    async fn this_account_shows_the_presence_it_set() {
        let (live, mut shown) = broadcast::channel(8);
        let names = Arc::<RwLock<Names>>::default();
        let tracker = Tracker::from_ready("2".into(), &json!({}), names.clone());
        let mut lists = MemberLists::new(Vec::new(), live, names, Presence::Offline);
        lists.shown = Some(MemberList::new("10".into(), "11".into(), "everyone".into()));
        // Invisible, the account is listed online, as Discord sends it.
        let mut sync = sync("everyone");
        sync["ops"][0]["items"][1]["member"]["presence"] = json!({"status": "online"});
        lists.update(&tracker, &sync);
        let mut presence = || match shown.try_recv() {
            Ok(Live::Members { members, .. }) => members[0].presence,
            _ => panic!("no member list"),
        };
        assert_eq!(presence(), Presence::Offline);
        lists.own_presence(&tracker, Presence::Idle);
        assert_eq!(presence(), Presence::Idle);
    }
}
