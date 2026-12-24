//! Which channels have unread messages and mentions, kept the way Discord's
//! clients keep it: Discord stores only the last read message per channel,
//! and clients compare it with each channel's last message themselves.
//! See <https://docs.discord.food/topics/read-state>.

use std::{collections::HashMap, sync::Arc};

use serde_json::Value;

use crate::{
    event::Event,
    mention_kind::{MentionKind, MentionKinds},
    message::{iso_ms, snowflake_at},
    notifications::{Level, Notifications},
    ready::{Access, Channel, PRIVATE, Thread},
};

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Read {
    /// The last read message's snowflake.
    last: u64,
    /// Every mention counted, as Discord counts them.
    mentions: u64,
    /// How many of them are of each kind, as the messages that came since
    /// said; they don't add up to `mentions` when Discord's count came
    /// without messages, which [`Self::kinds`] reads as direct ones.
    #[serde(default, skip_serializing_if = "MentionKinds::is_empty")]
    kinds: MentionKinds,
}

impl Read {
    /// A read state with `kinds` of mentions.
    fn counted(last: u64, kinds: MentionKinds) -> Self {
        Self {
            last,
            mentions: kinds.total(),
            kinds,
        }
    }

    fn kinds(&self) -> MentionKinds {
        self.kinds.matching(self.mentions)
    }
}

/// What [`Unreads`] keeps on disk beside `ClientState`, so a partial READY
/// can omit unchanged read states, notification settings and channel heads.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SavedUnreads {
    #[serde(default)]
    last_messages: HashMap<String, u64>,
    #[serde(default)]
    reads: HashMap<String, Read>,
    #[serde(default)]
    joined: HashMap<String, u64>,
    #[serde(default)]
    settings: HashMap<String, Notifications>,
    #[serde(default)]
    default_levels: HashMap<String, Level>,
}

#[derive(Default)]
pub struct Unreads {
    /// Each channel's newest message.
    last_messages: HashMap<String, u64>,
    reads: HashMap<String, Read>,
    /// When this account joined each server, as a snowflake. Channels it never
    /// read count as read up to then, as in Discord's clients.
    joined: HashMap<String, u64>,
    /// Notification settings by server, [`PRIVATE`] for DMs; each shared
    /// with the snapshots that publish it until Discord changes it.
    settings: HashMap<String, Arc<Notifications>>,
    /// Each server's default notification level, for accounts that kept it.
    default_levels: HashMap<String, Level>,
}

/// Discord sends some lists as `{"entries": [...]}` with versioning capabilities.
fn entries(value: &Value) -> impl Iterator<Item = &Value> {
    value
        .as_array()
        .or_else(|| value["entries"].as_array())
        .into_iter()
        .flatten()
}

fn snowflake(value: &Value) -> Option<u64> {
    value.as_str()?.parse().ok()
}

/// Now, in Unix milliseconds, for whether a mute is still in force.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Unreads {
    pub fn from_ready(ready: &Value) -> Self {
        Self::from_ready_with_cache(ready, None)
    }

    /// Builds unread state from `ready`, filling in what a partial READY
    /// leaves out from `cached`.
    pub fn from_ready_with_cache(ready: &Value, cached: Option<&SavedUnreads>) -> Self {
        let mut unreads = match cached {
            Some(saved) => Self {
                last_messages: saved.last_messages.clone(),
                reads: saved.reads.clone(),
                joined: saved.joined.clone(),
                settings: saved
                    .settings
                    .iter()
                    .map(|(k, v)| (k.clone(), Arc::new(v.clone())))
                    .collect(),
                default_levels: saved.default_levels.clone(),
            },
            None => Self::default(),
        };
        // Before the guilds, whose joined threads count as read up to when
        // this account joined them.
        if ready["read_state"]["partial"].as_bool() != Some(true) {
            unreads.reads.clear();
        }
        for guild in ready["guilds"].as_array().into_iter().flatten() {
            if guild["data_mode"].as_str() == Some("partial") {
                unreads.learn_partial_server(guild);
            } else {
                unreads.learn_server(guild);
            }
        }
        for channel in ready["private_channels"].as_array().into_iter().flatten() {
            unreads.learn_channel(channel);
        }
        for read in entries(&ready["read_state"]) {
            // Other read state types track features, not messages.
            if read["read_state_type"].as_u64().unwrap_or(0) != 0 {
                continue;
            }
            if let Some(channel) = read["id"].as_str() {
                unreads.reads.insert(
                    channel.to_owned(),
                    Read::counted(
                        snowflake(&read["last_message_id"]).unwrap_or_default(),
                        MentionKinds::of_total(read["mention_count"].as_u64().unwrap_or_default()),
                    ),
                );
            }
        }
        if ready["user_guild_settings"]["partial"].as_bool() != Some(true) {
            unreads.settings.clear();
        }
        for settings in entries(&ready["user_guild_settings"]) {
            unreads.learn_settings(settings);
        }
        unreads
    }

    /// Snapshot of unread state to keep beside `ClientState` on disk.
    pub fn save(&self) -> SavedUnreads {
        SavedUnreads {
            last_messages: self.last_messages.clone(),
            reads: self.reads.clone(),
            joined: self.joined.clone(),
            settings: self
                .settings
                .iter()
                .map(|(k, v)| (k.clone(), (**v).clone()))
                .collect(),
            default_levels: self.default_levels.clone(),
        }
    }

    /// Highest known channel `last_message_id`, for `client_state.highest_last_message_id`.
    pub fn highest_last_message_id(&self) -> u64 {
        self.last_messages.values().copied().max().unwrap_or(0)
    }

    fn learn_partial_server(&mut self, guild: &Value) {
        if let Some(updates) = guild.get("partial_updates").filter(|v| v.is_object()) {
            for id in updates["deleted_channel_ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                self.last_messages.remove(id);
                self.reads.remove(id);
            }
            for channel in updates["channels"].as_array().into_iter().flatten() {
                self.learn_channel(channel);
            }
        }
        // The unchanged channels that had messages since
        // `highest_last_message_id`, each with its id and newest message:
        // Discord's client takes them as the guild's `channelTimestampUpdates`.
        for channel in guild["channel_updates"].as_array().into_iter().flatten() {
            self.learn_channel(channel);
        }
        for thread in guild["threads"].as_array().into_iter().flatten() {
            self.learn_thread(thread);
        }
        let level = Level::from(&guild["properties"]["default_message_notifications"])
            .or_else(|| Level::from(&guild["default_message_notifications"]));
        if let (Some(id), Some(level)) = (guild["id"].as_str(), level) {
            self.default_levels.insert(id.to_owned(), level);
        }
    }

    /// A channel object's newest message.
    pub fn learn_channel(&mut self, channel: &Value) {
        if let (Some(id), Some(last)) = (
            channel["id"].as_str(),
            snowflake(&channel["last_message_id"]),
        ) {
            self.newer(id, last);
        }
    }

    /// A thread's newest message, and with this account's thread member,
    /// that it read the thread up to when it joined, as a thread it never
    /// opened has no read state.
    pub fn learn_thread(&mut self, thread: &Value) {
        self.learn_channel(thread);
        if let Some(id) = thread["id"].as_str() {
            self.joined_thread(id, &thread["member"]);
        }
    }

    /// This account's thread member in `thread`: it read the thread up to
    /// when it joined, unless it read further.
    pub fn joined_thread(&mut self, thread: &str, member: &Value) {
        if let Some(joined) = member["join_timestamp"].as_str().and_then(iso_ms) {
            self.reads
                .entry(thread.to_owned())
                .or_insert(Read::counted(snowflake_at(joined), MentionKinds::default()));
        }
    }

    /// A guild object's channels and threads, and its default
    /// notification level.
    fn learn_server(&mut self, guild: &Value) {
        for channel in guild["channels"].as_array().into_iter().flatten() {
            self.learn_channel(channel);
        }
        for thread in guild["threads"].as_array().into_iter().flatten() {
            self.learn_thread(thread);
        }
        let level = Level::from(&guild["properties"]["default_message_notifications"])
            .or_else(|| Level::from(&guild["default_message_notifications"]));
        if let (Some(id), Some(level)) = (guild["id"].as_str(), level) {
            self.default_levels.insert(id.to_owned(), level);
        }
    }

    /// This account's member object in a server, for when it joined.
    pub fn learn_own_member(&mut self, guild: &str, member: &Value) {
        if let Some(joined) = member["joined_at"].as_str().and_then(iso_ms) {
            self.joined.insert(guild.to_owned(), snowflake_at(joined));
        }
    }

    /// A server's settings, or with no server, those of DMs.
    fn learn_settings(&mut self, value: &Value) {
        let guild = value["guild_id"].as_str().unwrap_or(PRIVATE);
        let settings = Notifications::read(value);
        // Discord sends the settings again with the read state; what didn't
        // change stays shared.
        if self
            .settings
            .get(guild)
            .is_none_or(|known| **known != settings)
        {
            self.settings.insert(guild.to_owned(), Arc::new(settings));
        }
    }

    /// This account's notification settings for a server, or with
    /// [`PRIVATE`] its DMs; none until Discord sends them.
    pub fn settings(&self, guild: &str) -> Option<&Arc<Notifications>> {
        self.settings.get(guild)
    }

    /// The soonest end of a mute in force, in Unix milliseconds, when what
    /// shows muted changes by itself.
    pub fn next_mute_end(&self) -> Option<u64> {
        let now = now();
        self.settings
            .values()
            .filter_map(|settings| settings.next_end(now))
            .min()
    }

    fn newer(&mut self, channel: &str, message: u64) {
        let last = self.last_messages.entry(channel.to_owned()).or_default();
        *last = (*last).max(message);
    }

    /// Applies a gateway event; returns whether unread state may have changed.
    /// `roles` gives this account's roles by server, for role mentions, and
    /// `muted` whether a message came to a place this account muted, where
    /// @everyone and role mentions count for little.
    pub fn apply(
        &mut self,
        event: &Event,
        data: &Value,
        me: &str,
        roles: &HashMap<String, Vec<String>>,
        muted: bool,
    ) -> bool {
        match event {
            // An answer only this account sees isn't in the channel's
            // history, so it's neither unread nor read up to.
            Event::MessageCreate
                if data["flags"].as_u64().unwrap_or_default() & crate::message::EPHEMERAL != 0 =>
            {
                false
            }
            Event::MessageCreate => {
                let (Some(channel), Some(id)) =
                    (data["channel_id"].as_str(), snowflake(&data["id"]))
                else {
                    return false;
                };
                let guild = data["guild_id"].as_str().unwrap_or(PRIVATE);
                let before = self.state(guild, channel);
                self.newer(channel, id);
                if data["author"]["id"] == me {
                    // Sending reads the channel.
                    self.reads.insert(
                        channel.to_owned(),
                        Read::counted(id, MentionKinds::default()),
                    );
                } else if let Some(kind) = if guild == PRIVATE {
                    // Every message in a DM counts as a mention, as in Discord.
                    Some(MentionKind::Direct)
                } else {
                    self.ping(guild, data, me, roles.get(guild), muted)
                } {
                    let read = self.read(guild, channel);
                    let mut kinds = read.kinds();
                    kinds.add(kind);
                    *read = Read::counted(read.last, kinds);
                }
                before != self.state(guild, channel)
            }
            Event::MessageAck => {
                let (Some(channel), Some(id)) =
                    (data["channel_id"].as_str(), snowflake(&data["message_id"]))
                else {
                    return false;
                };
                // Mark Unread and inbox undo both echo back from Discord.
                // Keep the kinds when the ack confirms the same read state.
                let mentions = data["mention_count"].as_u64().unwrap_or_default();
                if self
                    .reads
                    .get(channel)
                    .is_some_and(|read| read.last == id && read.mentions == mentions)
                {
                    return false;
                }
                self.reads.insert(
                    channel.to_owned(),
                    Read::counted(id, MentionKinds::of_total(mentions)),
                );
                true
            }
            Event::ChannelCreate | Event::ChannelUpdate => {
                self.learn_channel(data);
                true
            }
            Event::ThreadCreate | Event::ThreadUpdate => {
                self.learn_thread(data);
                // A new post is a forum's newest message, as Discord counts
                // it; elsewhere the notice in the channel comes after.
                if data["newly_created"] == true
                    && let (Some(parent), Some(id)) =
                        (data["parent_id"].as_str(), snowflake(&data["id"]))
                {
                    self.newer(parent, id);
                }
                true
            }
            Event::ThreadListSync => {
                for thread in data["threads"].as_array().into_iter().flatten() {
                    self.learn_channel(thread);
                }
                for member in data["members"].as_array().into_iter().flatten() {
                    if let Some(thread) = member["id"].as_str() {
                        self.joined_thread(thread, member);
                    }
                }
                true
            }
            Event::ThreadMemberUpdate => {
                if let Some(thread) = data["id"].as_str() {
                    self.joined_thread(thread, data);
                }
                true
            }
            Event::GuildCreate => {
                self.learn_server(data);
                true
            }
            Event::UserGuildSettingsUpdate => {
                self.learn_settings(data);
                true
            }
            // Large servers send these instead of messages until subscribed.
            Event::PassiveUpdateV1 | Event::PassiveUpdateV2 => {
                let channels = data["channels"]
                    .as_array()
                    .or_else(|| data["updated_channels"].as_array());
                for channel in channels.into_iter().flatten() {
                    self.learn_channel(channel);
                }
                true
            }
            _ => false,
        }
    }

    /// Whether a new message should notify this account, following its notification
    /// settings as Discord's clients do. A DM notifies unless it's muted. In a server,
    /// the channel's level applies, else its category's, the account's for the server,
    /// then the server's default: every message, mentions only, or nothing. Muting a
    /// server, category or channel leaves only mentions. Only written messages notify:
    /// people's messages and replies, and apps' answers to their commands, but not joins,
    /// pins and the like. A thread's message follows `thread`'s own settings, else
    /// those of `place`, its channel, and only mentions notify from one this account
    /// isn't in; any other message's `place` is its channel. `category` is the
    /// channel's.
    pub fn notifies(
        &self,
        message: &Value,
        me: &str,
        roles: &HashMap<String, Vec<String>>,
        place: &str,
        category: Option<&str>,
        thread: Option<&Thread>,
    ) -> bool {
        let kind = message["type"].as_u64().unwrap_or_default();
        if message["author"]["id"] == me || !crate::message::written(kind) {
            return false;
        }
        let Some(channel) = message["channel_id"].as_str() else {
            return false;
        };
        let Some(guild) = message["guild_id"].as_str() else {
            return !self
                .settings
                .get(PRIVATE)
                .is_some_and(|settings| settings.channel_muted(channel, now()));
        };
        if thread.is_some_and(|thread| !thread.joined) {
            return self.mentions_me(guild, message, me, roles.get(guild));
        }
        let settings = self.settings.get(guild);
        let default = self.default_levels.get(guild).copied().unwrap_or_default();
        let level = thread.and_then(|thread| thread.level).unwrap_or_else(|| {
            settings.map_or(default, |settings| settings.level(place, category, default))
        });
        let muted = self.muted_in(guild, place, category, thread);
        match level {
            Level::Nothing => false,
            Level::All if !muted => true,
            _ => self.mentions_me(guild, message, me, roles.get(guild)),
        }
    }

    /// Whether a server's channel, `place` (a thread's parent), in
    /// `category`, or a `thread` of it, is muted, the server itself or any of
    /// them, as it is now.
    pub fn muted_in(
        &self,
        guild: &str,
        place: &str,
        category: Option<&str>,
        thread: Option<&Thread>,
    ) -> bool {
        let now = now();
        thread.is_some_and(|thread| thread.mute.active(now))
            || self.settings.get(guild).is_some_and(|settings| {
                settings.mute.active(now)
                    || [Some(place), category]
                        .into_iter()
                        .flatten()
                        .any(|place| settings.channel_muted(place, now))
            })
    }

    /// Whether a guild message pings this account, respecting its settings.
    fn mentions_me(
        &self,
        guild: &str,
        message: &Value,
        me: &str,
        roles: Option<&Vec<String>>,
    ) -> bool {
        self.ping(guild, message, me, roles, false).is_some()
    }

    /// How a guild message pings this account, respecting its settings, or
    /// not at all: by name, then through a role, then with @everyone or
    /// @here, whichever is the most important of those it does. In a place
    /// this account `muted`, a role's mention and @everyone count for
    /// little; a mention by name is still a mention by name.
    fn ping(
        &self,
        guild: &str,
        message: &Value,
        me: &str,
        roles: Option<&Vec<String>>,
        muted: bool,
    ) -> Option<MentionKind> {
        let settings = self.settings.get(guild);
        let mentions = message["mentions"].as_array().into_iter().flatten();
        let user = mentions.clone().any(|user| user["id"] == me);
        let everyone = message["mention_everyone"].as_bool().unwrap_or(false)
            && !settings.is_some_and(|settings| settings.suppress_everyone);
        let role = !settings.is_some_and(|settings| settings.suppress_roles)
            && message["mention_roles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|role| roles.is_some_and(|roles| roles.iter().any(|mine| mine == role)));
        if user {
            Some(MentionKind::Direct)
        } else if !role && !everyone {
            None
        } else if muted {
            Some(MentionKind::Low)
        } else if role {
            Some(MentionKind::Role)
        } else {
            Some(MentionKind::Everyone)
        }
    }

    fn read(&mut self, guild: &str, channel: &str) -> &mut Read {
        let joined = self.joined.get(guild).copied().unwrap_or_default();
        self.reads
            .entry(channel.to_owned())
            .or_insert(Read::counted(joined, MentionKinds::default()))
    }

    /// Whether a channel has unread messages, and how many mention this account.
    fn state(&self, guild: &str, channel: &str) -> (bool, MentionKinds) {
        let last = self.last_messages.get(channel).copied().unwrap_or_default();
        let read = self.read_state(guild, channel);
        (last > read.last, read.kinds())
    }

    fn read_state(&self, guild: &str, channel: &str) -> Read {
        self.reads.get(channel).copied().unwrap_or_else(|| {
            Read::counted(
                // Discord keeps a read state for each DM with messages to
                // read, so a DM without one is read.
                if guild == PRIVATE {
                    self.last_message(channel)
                } else {
                    self.joined.get(guild).copied().unwrap_or_default()
                },
                MentionKinds::default(),
            )
        })
    }

    /// The snowflake of the last message this account read in a channel, or 0.
    pub fn last_read(&self, guild: &str, channel: &str) -> u64 {
        self.read_state(guild, channel).last
    }

    /// Whether this account has a read state of its own in a channel: it
    /// opened it, or for a thread, joined it.
    pub fn opened(&self, channel: &str) -> bool {
        self.reads.contains_key(channel)
    }

    /// A channel's newest message, or 0 when none is known.
    pub fn last_message(&self, channel: &str) -> u64 {
        self.last_messages.get(channel).copied().unwrap_or_default()
    }

    /// Marks a channel read up to its newest message. Returns that message's
    /// id when this changed anything, for acknowledging it on Discord.
    pub fn mark_read(&mut self, guild: &str, channel: &str) -> Option<String> {
        let (unread, mentions) = self.state(guild, channel);
        if !unread && mentions.is_empty() {
            return None;
        }
        let last = self.last_messages.get(channel).copied()?;
        self.reads.insert(
            channel.to_owned(),
            Read::counted(last, MentionKinds::default()),
        );
        Some(last.to_string())
    }

    /// Marks a channel unread after `last`, with `mentions` of the messages
    /// after it calling on this account, as Mark Unread does.
    pub fn mark_unread(&mut self, channel: &str, last: u64, mentions: MentionKinds) {
        self.reads
            .insert(channel.to_owned(), Read::counted(last, mentions));
    }

    /// Whether the notification settings keep @everyone and @here, and role
    /// mentions, from calling on this account in a server.
    pub fn suppressed(&self, guild: &str) -> (bool, bool) {
        self.settings.get(guild).map_or((false, false), |settings| {
            (settings.suppress_everyone, settings.suppress_roles)
        })
    }

    /// Whether a server is muted in the notification settings.
    pub fn server_muted(&self, guild: &str) -> bool {
        self.settings
            .get(guild)
            .is_some_and(|settings| settings.mute.active(now()))
    }

    /// A server's text channel's muted, unread and mention state, with the
    /// kinds of its mentions, for an account with `access` to it, as a
    /// snapshot marks it.
    pub fn channel(
        &self,
        guild: &str,
        channel: &Channel,
        access: Access,
    ) -> (bool, bool, MentionKinds) {
        let settings = self.settings.get(guild);
        let now = now();
        let channel_muted =
            |id: &str| settings.is_some_and(|settings| settings.channel_muted(id, now));
        // A thread's parent is its channel, and it has a mute of its own.
        let muted = channel_muted(&channel.id)
            || channel.parent.as_deref().is_some_and(channel_muted)
            || channel
                .thread
                .as_ref()
                .is_some_and(|thread| thread.mute.active(now));
        let (unread, mentions) = self.state(guild, &channel.id);
        let readable = access != Access::Hidden;
        (
            muted,
            readable && unread && !muted,
            if readable {
                mentions
            } else {
                MentionKinds::default()
            },
        )
    }

    /// Whether a DM is muted and unread, its mentions and the last message
    /// read. A muted DM shows neither unread nor mentions, as in Discord.
    pub fn private_marks(&self, id: &str) -> (bool, bool, u64, u64) {
        let muted = self
            .settings
            .get(PRIVATE)
            .is_some_and(|settings| settings.channel_muted(id, now()));
        let (unread, mentions) = self.state(PRIVATE, id);
        (
            muted,
            unread && !muted,
            if muted { 0 } else { mentions.total() },
            self.last_read(PRIVATE, id),
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ready;

    #[test]
    fn notifies_by_level_mute_and_mention() {
        let ready = json!({
            "guilds": [
                {"id": "10", "properties": {"name": "All", "default_message_notifications": 0}},
                {"id": "20", "properties": {"name": "Big", "default_message_notifications": 1}},
            ],
            "user_guild_settings": {"entries": [
                {"guild_id": "10", "muted": false, "message_notifications": 3, "channel_overrides": [
                    {"channel_id": "12", "muted": false, "message_notifications": 2},
                    {"channel_id": "4", "muted": true, "message_notifications": 3},
                ]},
                {"guild_id": null, "channel_overrides": [{"channel_id": "50", "muted": true}]},
            ]},
        });
        let unreads = Unreads::from_ready(&ready);
        let roles = HashMap::new();
        let message = |guild: Option<&str>, channel: &str, extra: Value| {
            let mut message = json!({"id": "600", "channel_id": channel, "author": {"id": "2"}});
            if let Some(guild) = guild {
                message["guild_id"] = guild.into();
            }
            message
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            message
        };
        let notifies = |message: &Value, category: Option<&str>| {
            let place = message["channel_id"].as_str().unwrap();
            unreads.notifies(message, "1", &roles, place, category, None)
        };
        let ping = json!({"mentions": [{"id": "1"}]});
        // The server's default: every message.
        assert!(notifies(&message(Some("10"), "11", json!({})), None));
        // A channel set to nothing stays quiet, even for a mention.
        assert!(!notifies(&message(Some("10"), "12", ping.clone()), None));
        // A muted category leaves mentions only.
        assert!(!notifies(&message(Some("10"), "13", json!({})), Some("4")));
        assert!(notifies(
            &message(Some("10"), "13", ping.clone()),
            Some("4")
        ));
        // A large server defaults to mentions.
        assert!(!notifies(&message(Some("20"), "21", json!({})), None));
        assert!(notifies(&message(Some("20"), "21", ping), None));
        // DMs notify unless muted; own messages and joins never do.
        assert!(notifies(&message(None, "40", json!({})), None));
        assert!(!notifies(&message(None, "50", json!({})), None));
        assert!(!notifies(
            &message(None, "40", json!({"author": {"id": "1"}})),
            None
        ));
        assert!(!notifies(
            &message(Some("10"), "11", json!({"type": 7})),
            None
        ));
        // An app's answer to a slash command or a context menu command
        // notifies as a message does: here, when it mentions this account.
        for kind in [20, 23] {
            let answer = json!({"type": kind, "author": {"id": "3", "bot": true},
                "mentions": [{"id": "1"}]});
            assert!(notifies(&message(Some("20"), "21", answer), None));
            let quiet = json!({"type": kind, "author": {"id": "3", "bot": true}});
            assert!(!notifies(&message(Some("20"), "21", quiet), None));
        }
    }

    #[test]
    fn tracks_unreads_mentions_and_mutes() {
        let ready = json!({
            "guilds": [{"id": "10", "properties": {"name": "Test"}, "channels": [
                {"id": "4", "type": 4, "position": 0},
                {"id": "11", "type": 0, "last_message_id": "500"},
                {"id": "12", "type": 0, "last_message_id": "500"},
                {"id": "13", "type": 0, "last_message_id": "50"},
                {"id": "14", "type": 0, "last_message_id": "900", "parent_id": "4"},
            ]}],
            "read_state": {"entries": [
                {"id": "11", "last_message_id": "500", "mention_count": 0},
                {"id": "12", "last_message_id": "400", "mention_count": 0},
            ], "partial": false, "version": 1},
            "user_guild_settings": {"entries": [
                {"guild_id": "10", "muted": false, "suppress_everyone": true,
                 "channel_overrides": [{"channel_id": "4", "muted": true, "mute_config": null}]},
            ]},
        });
        let mut unreads = Unreads::from_ready(&ready);
        unreads.learn_own_member("10", &json!({"joined_at": "2015-01-01T00:00:00+00:00"}));
        let mut server = ready::servers(&ready).remove(0);
        let state = |unreads: &Unreads, server: &mut ready::Server| {
            server
                .text_channels
                .iter()
                .map(|channel| {
                    let (_, unread, mentions) =
                        unreads.channel(&server.id, channel, ready::Access::Join);
                    (unread, mentions.total())
                })
                .collect::<Vec<_>>()
        };
        // 13 was never read but has messages since joining; 14 is in a muted category.
        assert_eq!(
            state(&unreads, &mut server),
            [(false, 0), (true, 0), (true, 0), (false, 0)]
        );

        let roles = HashMap::from([("10".to_owned(), vec!["30".to_owned()])]);
        let message = |id: &str, extra: Value| {
            let mut message =
                json!({"id": id, "channel_id": "11", "guild_id": "10", "author": {"id": "2"}});
            message
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            message
        };
        assert!(unreads.apply(
            &Event::MessageCreate,
            &message("600", json!({})),
            "1",
            &roles,
            false,
        ));
        assert!(unreads.apply(
            &Event::MessageCreate,
            &message("601", json!({"mentions": [{"id": "1"}]})),
            "1",
            &roles,
            false,
        ));
        unreads.apply(
            &Event::MessageCreate,
            &message("602", json!({"mention_roles": ["30"]})),
            "1",
            &roles,
            false,
        );
        unreads.apply(
            &Event::MessageCreate,
            &message("603", json!({"mention_everyone": true})),
            "1",
            &roles,
            false,
        );
        assert_eq!(
            state(&unreads, &mut server)[0],
            (true, 2),
            "@everyone is suppressed"
        );
        assert!(
            !unreads.apply(
                &Event::MessageCreate,
                &message("604", json!({})),
                "1",
                &roles,
                false,
            ),
            "already unread"
        );

        // Where each channel was read up to, for the "New" divider: never
        // read counts from joining.
        let read = |unreads: &Unreads, server: &ready::Server| {
            server
                .text_channels
                .iter()
                .map(|channel| unreads.last_read(&server.id, &channel.id))
                .collect::<Vec<_>>()
        };
        let joined = snowflake_at(iso_ms("2015-01-01T00:00:00+00:00").unwrap());
        assert_eq!(read(&unreads, &server), [500, 400, joined, joined]);

        assert_eq!(unreads.mark_read("10", "11").as_deref(), Some("604"));
        assert_eq!(unreads.mark_read("10", "11"), None);
        assert_eq!(state(&unreads, &mut server)[0], (false, 0));
        assert_eq!(read(&unreads, &server)[0], 604);
        // Mark Unread sets the read message before the one it's on.
        unreads.mark_unread("11", 601, MentionKinds::of_total(1));
        assert_eq!(state(&unreads, &mut server)[0], (true, 1));
        assert_eq!(read(&unreads, &server)[0], 601);
        unreads.mark_read("10", "11");

        unreads.apply(
            &Event::MessageAck,
            &json!({"channel_id": "12", "message_id": "500"}),
            "1",
            &roles,
            false,
        );
        unreads.apply(
            &Event::MessageCreate,
            &json!({"id": "700", "channel_id": "13", "guild_id": "10", "author": {"id": "1"}}),
            "1",
            &roles,
            false,
        );
        assert_eq!(state(&unreads, &mut server)[1..3], [(false, 0), (false, 0)]);
    }

    #[test]
    fn counts_the_kind_of_each_ping() {
        let channels: Vec<Value> = (11..=17)
            .map(|id| json!({"id": id.to_string(), "type": 0, "last_message_id": "500"}))
            .collect();
        let ready = json!({
            "guilds": [{"id": "10", "properties": {"name": "Test"}, "channels": channels}],
            "read_state": {"entries": [
                {"id": "11", "last_message_id": "500", "mention_count": 0},
                {"id": "12", "last_message_id": "500", "mention_count": 0},
                {"id": "13", "last_message_id": "500", "mention_count": 0},
                {"id": "14", "last_message_id": "500", "mention_count": 0},
                {"id": "15", "last_message_id": "500", "mention_count": 0},
                {"id": "16", "last_message_id": "500", "mention_count": 3},
                {"id": "17", "last_message_id": "500", "mention_count": 0},
            ], "partial": false, "version": 1},
            "user_guild_settings": {"entries": [
                {"guild_id": "10", "muted": false,
                 "channel_overrides": [{"channel_id": "14", "muted": true, "mute_config": null}]},
            ]},
        });
        let mut unreads = Unreads::from_ready(&ready);
        let roles = HashMap::from([("10".to_owned(), vec!["30".to_owned()])]);
        let mut id = 600;
        let mut ping = |unreads: &mut Unreads, channel: &str, extra: Value| {
            id += 1;
            let muted = unreads.muted_in("10", channel, None, None);
            let mut message = json!({"id": id.to_string(), "channel_id": channel,
                "guild_id": "10", "author": {"id": "2"}});
            message
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            unreads.apply(&Event::MessageCreate, &message, "1", &roles, muted);
        };
        let kinds = |unreads: &Unreads, channel: &str| unreads.state("10", channel).1;
        let user = || json!({"mentions": [{"id": "1"}]});
        let role = || json!({"mention_roles": ["30"]});
        let everyone = || json!({"mention_everyone": true});

        // Each kind of ping, and a message that calls on nobody.
        ping(&mut unreads, "11", user());
        ping(&mut unreads, "12", role());
        ping(&mut unreads, "13", everyone());
        ping(&mut unreads, "11", json!({}));
        assert_eq!(kinds(&unreads, "11").top(), Some(MentionKind::Direct));
        assert_eq!(kinds(&unreads, "12").top(), Some(MentionKind::Role));
        assert_eq!(kinds(&unreads, "13").top(), Some(MentionKind::Everyone));
        assert_eq!(kinds(&unreads, "11").total(), 1);
        // A role this account doesn't have is no ping.
        ping(&mut unreads, "17", json!({"mention_roles": ["31"]}));
        assert!(kinds(&unreads, "17").is_empty());

        // In a muted channel a role's mention and @everyone count for
        // little, and a mention by name is still direct.
        ping(&mut unreads, "14", role());
        ping(&mut unreads, "14", everyone());
        assert_eq!(kinds(&unreads, "14").top(), Some(MentionKind::Low));
        assert_eq!(kinds(&unreads, "14").total(), 2);
        ping(&mut unreads, "14", user());
        assert_eq!(kinds(&unreads, "14").top(), Some(MentionKind::Direct));
        assert_eq!(kinds(&unreads, "14").low, 2);

        // Mixed kinds: the count is the total, the top kind the most
        // important one there, and the next once that is read away.
        ping(&mut unreads, "15", everyone());
        ping(&mut unreads, "15", role());
        ping(
            &mut unreads,
            "15",
            json!({"mention_roles": ["30"], "mention_everyone": true}),
        );
        let mixed = kinds(&unreads, "15");
        assert_eq!((mixed.total(), mixed.role, mixed.everyone), (3, 2, 1));
        assert_eq!(mixed.top(), Some(MentionKind::Role), "role over @everyone");
        ping(&mut unreads, "15", user());
        assert_eq!(kinds(&unreads, "15").top(), Some(MentionKind::Direct));
        assert_eq!(kinds(&unreads, "15").total(), 4);

        // A count that came from Discord's read states has no kinds: direct.
        assert_eq!(kinds(&unreads, "16"), MentionKinds::of_total(3));
        ping(&mut unreads, "16", role());
        assert_eq!(
            kinds(&unreads, "16"),
            MentionKinds {
                direct: 3,
                role: 1,
                ..Default::default()
            },
            "what came is counted beside the count that was"
        );

        // An ack, from this device or another, sets the count and loses the
        // kinds; a read clears both.
        unreads.apply(
            &Event::MessageAck,
            &json!({"channel_id": "15", "message_id": "700", "mention_count": 2}),
            "1",
            &roles,
            false,
        );
        assert_eq!(kinds(&unreads, "15"), MentionKinds::of_total(2));
        unreads.apply(
            &Event::MessageAck,
            &json!({"channel_id": "12", "message_id": "700", "mention_count": 0}),
            "1",
            &roles,
            false,
        );
        assert!(kinds(&unreads, "12").is_empty());
        assert_eq!(unreads.mark_read("10", "13").as_deref(), Some("603"));
        assert!(kinds(&unreads, "13").is_empty());

        // Mark Unread keeps the kinds it's given.
        let marked = MentionKinds {
            role: 1,
            everyone: 1,
            ..Default::default()
        };
        unreads.mark_unread("13", 400, marked);
        assert_eq!(kinds(&unreads, "13"), marked);
        let ack = |unreads: &mut Unreads, last: &str, count: u64| {
            unreads.apply(
                &Event::MessageAck,
                &json!({"channel_id": "13", "message_id": last, "manual": true, "mention_count": count}),
                "1",
                &roles,
                false,
            );
        };
        ack(&mut unreads, "400", 2);
        assert_eq!(kinds(&unreads, "13"), marked, "our manual ack echoes back");

        // They survive being saved; a state saved before them reads as direct.
        let saved = serde_json::to_value(unreads.save()).unwrap();
        let again: SavedUnreads = serde_json::from_value(saved).unwrap();
        assert_eq!(again.reads["13"].kinds(), marked);
        ack(&mut unreads, "399", 2);
        assert_eq!(kinds(&unreads, "13"), MentionKinds::of_total(2));
        ack(&mut unreads, "399", 1);
        assert_eq!(kinds(&unreads, "13"), MentionKinds::of_total(1));
        let old: Read = serde_json::from_value(json!({"last": 5, "mentions": 2})).unwrap();
        assert_eq!(old.kinds(), MentionKinds::of_total(2));
    }

    #[test]
    fn a_muted_server_or_category_or_thread_mutes_its_places() {
        let ready = json!({
            "guilds": [{"id": "10", "properties": {"name": "Test"}}, {"id": "20", "properties": {"name": "Muted"}}],
            "user_guild_settings": {"entries": [
                {"guild_id": "10", "muted": false,
                 "channel_overrides": [{"channel_id": "4", "muted": true, "mute_config": null}]},
                {"guild_id": "20", "muted": true},
            ]},
        });
        let unreads = Unreads::from_ready(&ready);
        assert!(!unreads.muted_in("10", "11", None, None));
        assert!(
            unreads.muted_in("10", "11", Some("4"), None),
            "its category"
        );
        assert!(unreads.muted_in("10", "4", None, None));
        assert!(unreads.muted_in("20", "21", None, None), "the whole server");
        let mut thread = Thread {
            mute: crate::notifications::Mute {
                muted: true,
                until: None,
            },
            ..Default::default()
        };
        assert!(unreads.muted_in("10", "11", None, Some(&thread)));
        thread.mute.until = Some(1);
        assert!(!unreads.muted_in("10", "11", None, Some(&thread)));
    }

    #[test]
    fn partial_ready_preserves_cached_reads_settings_and_channel_heads() {
        let full = json!({
            "guilds": [{
                "id": "10",
                "channels": [
                    {"id": "11", "type": 0, "last_message_id": "500"},
                    {"id": "12", "type": 0, "last_message_id": "600"},
                ],
                "properties": {"default_message_notifications": 1},
            }],
            "read_state": {
                "version": 5,
                "partial": false,
                "entries": [
                    {"id": "11", "last_message_id": "500", "mention_count": 0},
                    {"id": "12", "last_message_id": "400", "mention_count": 2},
                ],
            },
            "user_guild_settings": {
                "version": 2,
                "partial": false,
                "entries": [
                    {"guild_id": "10", "muted": true, "message_notifications": 2},
                ],
            },
        });
        let first = Unreads::from_ready(&full);
        assert_eq!(first.highest_last_message_id(), 600);
        let saved = first.save();

        // Partial READY omits channel 11's read state and guild 10's settings,
        // updates channel 12's read state, and adds channel 13.
        let partial = json!({
            "guilds": [{
                "id": "10",
                "data_mode": "partial",
                "partial_updates": {
                    "channels": [{"id": "13", "type": 0, "last_message_id": "700"}],
                },
                "channel_updates": [{"id": "11", "last_message_id": "800"}],
            }],
            "read_state": {
                "version": 6,
                "partial": true,
                "entries": [
                    {"id": "12", "last_message_id": "600", "mention_count": 0},
                ],
            },
            "user_guild_settings": {
                "version": 2,
                "partial": true,
                "entries": [],
            },
        });
        let merged = Unreads::from_ready_with_cache(&partial, Some(&saved));
        assert_eq!(merged.highest_last_message_id(), 800);
        assert_eq!(merged.last_messages["11"], 800, "a new message while away");
        assert_eq!(merged.last_read("10", "11"), 500, "kept from cache");
        assert_eq!(merged.last_read("10", "12"), 600, "updated by partial");
        assert!(merged.settings["10"].mute.muted, "kept from cache");
    }
}
