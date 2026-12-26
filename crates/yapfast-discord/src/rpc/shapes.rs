//! Discord's things as RPC sends them; see
//! https://docs.discord.food/topics/rpc and
//! https://discord.com/developers/docs/topics/rpc.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::{
    activity::Activity,
    marked::{MarkedChannel, MarkedServer},
    member_list::Presence,
    message::Names,
    ready::{self, Access},
    rpc_client::{Application, Connection, DEFAULT_DEVICE, Devices, Person, Settings, Voice},
    service::{Conversation, Snapshot, VoiceMember},
};

const TEXT: u8 = 0;
const DM: u8 = 1;
const VOICE: u8 = 2;
const GROUP_DM: u8 = 3;
const STAGE: u8 = 13;

/// The bitrate of a voice channel that doesn't say, Discord's default.
const BITRATE: u32 = 64_000;

/// A channel this account sees, in a server or a DM.
#[derive(Clone, Copy)]
pub(super) enum Place<'a> {
    Server(&'a MarkedServer, MarkedChannel<'a>),
    Private(&'a Conversation),
}

impl<'a> Place<'a> {
    pub fn find(snapshot: &'a Snapshot, id: &str) -> Option<Self> {
        let server = |server: &'a MarkedServer| {
            let channel = server.channel(id)?;
            visible(&channel).then_some(Self::Server(server, channel))
        };
        snapshot.servers.iter().find_map(server).or_else(|| {
            snapshot
                .conversations
                .iter()
                .find(|conversation| conversation.id == id && !conversation.request)
                .map(|conversation| Self::Private(conversation))
        })
    }

    pub fn guild(&self) -> Option<&'a str> {
        match self {
            Self::Server(server, _) => Some(&server.server.id),
            Self::Private(_) => None,
        }
    }

    pub fn id(&self) -> &'a str {
        match self {
            Self::Server(_, channel) => &channel.channel.id,
            Self::Private(conversation) => &conversation.id,
        }
    }

    fn name(&self) -> &'a str {
        match self {
            Self::Server(_, channel) => &channel.channel.name,
            Self::Private(conversation) => &conversation.name,
        }
    }

    fn kind(&self) -> u8 {
        match self {
            Self::Server(server, channel) => channel.channel_type.unwrap_or_else(|| {
                if channel.stage {
                    STAGE
                } else if server.voice_channels().any(|voice| voice.id == channel.id) {
                    VOICE
                } else {
                    TEXT
                }
            }),
            Self::Private(conversation) if conversation.group => GROUP_DM,
            Self::Private(_) => DM,
        }
    }

    /// Calls happen in it: a voice channel, or a DM.
    pub fn calls(&self) -> bool {
        matches!(self.kind(), VOICE | STAGE | DM | GROUP_DM)
    }

    /// Opening it shows its messages rather than its call.
    pub fn reads(&self) -> bool {
        !matches!(self.kind(), VOICE | STAGE)
    }

    /// It has messages of its own; a forum has only its posts'.
    pub fn has_messages(&self) -> bool {
        self.reads() && !matches!(self, Self::Server(_, channel) if channel.forum.is_some())
    }

    pub fn row(&self) -> Value {
        json!({"id": self.id(), "name": self.name(), "type": self.kind()})
    }

    /// The channel in full, without its messages.
    pub fn full(&self, snapshot: &Snapshot, application: Option<&dyn Application>) -> Value {
        let mut channel = self.row();
        channel["guild_id"] = json!(self.guild());
        channel["voice_states"] = voice_states(snapshot, self.id(), application)
            .into_values()
            .collect();
        channel["messages"] = json!([]);
        if let Self::Server(_, row) = self {
            channel["position"] = json!(row.position);
            channel["topic"] = json!(row.topic.as_deref().unwrap_or_default());
            if !self.reads() {
                channel["bitrate"] = json!(row.bitrate.unwrap_or(BITRATE));
                channel["user_limit"] = json!(row.voice_limit.map_or(0, |limit| limit.get()));
            }
        } else {
            channel["position"] = json!(0);
            channel["topic"] = json!("");
        }
        channel
    }
}

pub(super) fn visible(channel: &MarkedChannel<'_>) -> bool {
    !channel.obfuscated && channel.marks.access != Access::Hidden
}

pub(super) fn guild(server: &MarkedServer) -> Value {
    json!({
        "id": server.server.id,
        "name": server.server.name,
        "icon_url": server.server.icon,
    })
}

/// Someone Yapfast knows by id. Discord retired discriminators for people;
/// theirs is "0".
pub(super) fn user(names: &Names, id: &str) -> Value {
    json!({
        "id": id,
        "username": names.username(id).or_else(|| names.user_name(id)).unwrap_or("Discord user"),
        "discriminator": "0",
        "global_name": names.user_name(id),
        "avatar": names.avatar_hash(id),
        "avatar_decoration_data": null,
        "bot": names.is_bot(id),
        "flags": 0,
        "premium_type": 0,
    })
}

pub(super) fn own_user(snapshot: &Snapshot) -> Value {
    let id = snapshot.user_id.as_deref().unwrap_or_default();
    let mut user = user(&snapshot.names.read(), id);
    if let Some(account) = &snapshot.account {
        // The names may not have learned this account yet.
        user["username"] = json!(if account.username.is_empty() {
            &account.name
        } else {
            &account.username
        });
        user["global_name"] = json!(account.name);
        user["premium_type"] = json!(account.premium_type);
    }
    user
}

/// A user as Discord's API gave them.
pub(super) fn given_user(user: &Value) -> Value {
    json!({
        "id": user["id"],
        "username": user["username"],
        "discriminator": user["discriminator"].as_str().unwrap_or("0"),
        "global_name": user["global_name"],
        "avatar": user["avatar"],
        "avatar_decoration_data": user["avatar_decoration_data"],
        "bot": user["bot"].as_bool().unwrap_or(false),
        "flags": user["public_flags"].as_u64().unwrap_or(0),
        "premium_type": user["premium_type"].as_u64().unwrap_or(0),
    })
}

fn pan([left, right]: [f32; 2]) -> Value {
    json!({"left": left, "right": right})
}

fn voice_state(names: &Names, member: &VoiceMember, heard: &Person) -> Value {
    json!({
        "nick": member.name,
        "mute": heard.muted,
        "volume": heard.volume,
        "pan": pan(heard.pan),
        "voice_state": {
            "mute": member.server_muted,
            "deaf": member.server_deafened,
            "self_mute": member.self_muted,
            "self_deaf": member.self_deafened,
            "suppress": member.speaking_blocked,
        },
        "user": user(names, &member.user_id),
    })
}

/// Everyone in a voice channel, by user id.
pub(super) fn voice_states(
    snapshot: &Snapshot,
    channel: &str,
    application: Option<&dyn Application>,
) -> BTreeMap<String, Value> {
    let Some(members) = snapshot.voice.get(channel) else {
        return BTreeMap::new();
    };
    let names = snapshot.names.read();
    members
        .iter()
        .map(|member| {
            let heard = application.map_or(
                Person {
                    volume: 100.0,
                    muted: false,
                    pan: [1.0, 1.0],
                },
                |application| application.person(&member.user_id),
            );
            (member.user_id.clone(), voice_state(&names, member, &heard))
        })
        .collect()
}

pub(super) fn heard(user: &str, person: &Person) -> Value {
    json!({
        "user_id": user,
        "pan": pan(person.pan),
        "volume": person.volume.round() as u32,
        "mute": person.muted,
    })
}

/// A message as Discord's API or gateway gave it.
pub(super) fn message(message: &Value, guild: Option<&str>, snapshot: &Snapshot) -> Value {
    let author = message["author"]["id"].as_str().unwrap_or_default();
    let names = snapshot.names.read();
    let nick = guild
        .and_then(|guild| names.name(guild, author))
        .or_else(|| names.user_name(author));
    let color = guild
        .and_then(|guild| {
            snapshot
                .servers
                .iter()
                .find(|server| server.server.id == guild)
        })
        .and_then(|server| server.color(names.roles(&server.server.id, author)))
        .map(|color| format!("#{color:06x}"));
    let list = |key: &str| message.get(key).cloned().unwrap_or_else(|| json!([]));
    json!({
        "id": message["id"],
        "blocked": snapshot.blocked.iter().any(|blocked| blocked == author),
        "bot": message["author"]["bot"].as_bool().unwrap_or(false),
        "content": message["content"].as_str().unwrap_or_default(),
        "nick": nick.map_or_else(|| message["author"]["username"].clone(), Value::from),
        "author_color": color,
        "edited_timestamp": message["edited_timestamp"],
        "timestamp": message["timestamp"],
        "tts": message["tts"].as_bool().unwrap_or(false),
        "mentions": message["mentions"]
            .as_array()
            .map(|users| users.iter().map(given_user).collect::<Value>())
            .unwrap_or_else(|| json!([])),
        "mention_everyone": message["mention_everyone"].as_bool().unwrap_or(false),
        "mention_roles": list("mention_roles"),
        "embeds": list("embeds"),
        "attachments": list("attachments"),
        "author": given_user(&message["author"]),
        "pinned": message["pinned"].as_bool().unwrap_or(false),
        "type": message["type"].as_u64().unwrap_or(0),
    })
}

/// What a notification of a new message says.
pub(super) fn notification(data: &Value, snapshot: &Snapshot) -> Value {
    let guild = data["guild_id"].as_str();
    let channel = data["channel_id"].as_str().unwrap_or_default();
    let author = data["author"]["id"].as_str().unwrap_or_default();
    let message = message(data, guild, snapshot);
    let nick = message["nick"].as_str().unwrap_or_default();
    let place = Place::find(snapshot, channel);
    let title = match place {
        Some(Place::Server(..)) => format!("{nick} (#{})", place.map_or("", |place| place.name())),
        Some(Place::Private(conversation)) if conversation.group => {
            format!("{nick} ({})", conversation.name)
        }
        _ => nick.to_owned(),
    };
    let names = snapshot.names.read();
    let server = guild
        .and_then(|guild| {
            snapshot
                .servers
                .iter()
                .find(|server| server.server.id == guild)
        })
        .map(|server| &*server.server);
    let content = data["content"].as_str().unwrap_or_default();
    let body = if content.is_empty() {
        data.pointer("/attachments/0/filename")
            .and_then(Value::as_str)
            .map(|file| format!("Uploaded {file}"))
            .unwrap_or_default()
    } else {
        names.render(server, content)
    };
    let icon_url = names.avatar(guild, author);
    drop(names);
    json!({
        "channel_id": channel,
        "message": message,
        "icon_url": icon_url,
        "title": title,
        "body": body,
    })
}

/// Everyone this account has a relationship with, by user id.
pub(super) fn relationships(snapshot: &Snapshot, client: &str) -> BTreeMap<String, Value> {
    const FRIEND: u8 = 1;
    const BLOCKED: u8 = 2;
    const INCOMING: u8 = 3;
    const OUTGOING: u8 = 4;
    let names = snapshot.names.read();
    let row = |kind: u8, id: &str, status: &str, activity: Option<&Activity>| {
        let relationship = json!({
            "type": kind,
            "user": user(&names, id),
            "presence": {"status": status, "activity": activity.map(shared_activity)},
        });
        (id.to_owned(), relationship)
    };
    let friends = snapshot.friend_list.iter().map(|friend| {
        let status = match friend.presence {
            Some(Presence::Online | Presence::Mobile) => "online",
            Some(Presence::Idle) => "idle",
            Some(Presence::DoNotDisturb) => "dnd",
            Some(Presence::Offline) | None => "offline",
        };
        let activity = friend
            .activities
            .iter()
            .find(|activity| activity.application_id.as_deref() == Some(client));
        row(FRIEND, &friend.user_id, status, activity)
    });
    let blocked = snapshot
        .blocked_list
        .iter()
        .map(|person| row(BLOCKED, &person.user_id, "offline", None));
    let requests = snapshot.friend_requests.iter().map(|request| {
        let kind = if request.incoming { INCOMING } else { OUTGOING };
        row(kind, &request.user_id, "offline", None)
    });
    friends.chain(blocked).chain(requests).collect()
}

/// The relationship with someone it ended with, from what it was.
pub(super) fn no_relationship(mut was: Value) -> Value {
    was["type"] = json!(0);
    was["presence"] = json!({"status": "offline", "activity": null});
    was
}

fn shared_activity(activity: &Activity) -> Value {
    json!({
        "application_id": activity.application_id,
        "name": activity.name,
        "details": activity.details,
        "state": activity.state,
        "party": activity.party_id.as_ref().map(|id| {
            json!({"id": id, "size": activity.party.map(|(current, most)| [current, most])})
        }),
    })
}

/// A game invite's message, or a request for one, with who sent it.
pub(super) fn game_invite(data: &Value, client: &str) -> Value {
    json!({
        "type": data["activity"]["type"],
        "user": given_user(&data["author"]),
        "activity": {
            "application_id": client,
            "name": data["application"]["name"],
            "party": {"id": data["activity"]["party_id"]},
        },
        "channel_id": data["channel_id"],
        "message_id": data["id"],
    })
}

pub(super) fn shortcut(settings: &Settings) -> Value {
    settings
        .keys
        .iter()
        .map(|key| json!({"type": key.kind as u8, "code": key.code, "name": key.name}))
        .collect()
}

pub(super) fn voice_settings(settings: &Settings, devices: &Devices) -> Value {
    let list = |devices: &[crate::rpc_client::Device]| -> Value {
        std::iter::once(json!({"id": DEFAULT_DEVICE, "name": "Default"}))
            .chain(
                devices
                    .iter()
                    .map(|device| json!({"id": device.id, "name": device.name})),
            )
            .collect()
    };
    json!({
        "input": {
            "available_devices": list(&devices.microphones),
            "device_id": settings.microphone.as_deref().unwrap_or(DEFAULT_DEVICE),
            "volume": settings.microphone_volume,
        },
        "output": {
            "available_devices": list(&devices.speakers),
            "device_id": settings.speaker.as_deref().unwrap_or(DEFAULT_DEVICE),
            "volume": settings.speaker_volume,
        },
        "mode": {
            "type": if settings.push_to_talk { "PUSH_TO_TALK" } else { "VOICE_ACTIVITY" },
            "auto_threshold": false,
            "threshold": settings.threshold,
            "shortcut": shortcut(settings),
            "delay": settings.release_delay,
        },
        "automatic_gain_control": settings.gain_control,
        "echo_cancellation": settings.echo_cancellation,
        "noise_suppression": settings.noise_suppression,
        "qos": settings.qos,
        "silence_warning": false,
        "deaf": settings.deafened,
        "mute": settings.muted,
    })
}

pub(super) fn connection_status(voice: &Voice, pings: &[u16]) -> Value {
    let state = match voice.connection {
        Connection::Disconnected => "DISCONNECTED",
        Connection::Connecting => "CONNECTING",
        Connection::Connected => "VOICE_CONNECTED",
        Connection::Reconnecting => "VOICE_CONNECTING",
    };
    // Discord sends the last 20.
    let pings = &pings[pings.len().saturating_sub(20)..];
    let mut status = json!({
        "state": state,
        "hostname": voice.host.as_deref().unwrap_or_default(),
        "pings": pings,
    });
    if let Some(last) = pings.last() {
        let total: u32 = pings.iter().map(|ping| u32::from(*ping)).sum();
        status["average_ping"] = json!(total / pings.len() as u32);
        status["last_ping"] = json!(last);
    }
    status
}

pub(super) fn selected_channel(channel: Option<&(String, String)>) -> Value {
    let guild = channel
        .map(|(guild, _)| guild.as_str())
        .filter(|guild| *guild != ready::PRIVATE);
    json!({"channel_id": channel.map(|(_, channel)| channel), "guild_id": guild})
}
