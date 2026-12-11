//! What the client may send on a Gateway connection.
//!
//! Every command is a frame with an opcode and a payload; none of them is built
//! by hand anywhere else, so an opcode this build may not send — the reserved
//! opcode 5 above all — cannot be reached.

use serde_json::{Value, json};

use super::codec::{Envelope, Opcode};
use crate::error::Error;

/// A command to send.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// The first frame: who the session is, and what it can do.
    Identify(Identify),
    /// The same, for a session that was dropped.
    Resume(Resume),
    /// The client's heartbeat, with the sequence it has applied.
    Heartbeat {
        /// The last sequence the tracker applied, if any.
        sequence: Option<u64>,
    },
    /// The client's presence, changed by the person.
    PresenceUpdate(Presence),
    /// The client's voice state, on entering, changing or leaving a call.
    VoiceStateUpdate(VoiceState),
    /// Asking for many guild members at once.
    RequestGuildMembers(RequestMembers),
    /// Asking for one channel's members.
    LazyRequest(LazyRequest),
    /// Asking how many members a guild has.
    RequestGuildCounts {
        /// The guilds to count.
        guild_ids: Vec<String>,
    },
    /// Asking how many members a channel has.
    RequestChannelMemberCounts {
        /// The channel.
        channel_id: String,
    },
    /// Asking for a forum's unread state.
    ForumUnread {
        /// The guild the forum belongs to.
        guild_id: String,
    },
}

impl Command {
    /// The frame to send.
    pub fn envelope(&self) -> Result<Envelope, Error> {
        Ok(match self {
            Self::Identify(identify) => identify.envelope()?,
            Self::Resume(resume) => resume.envelope(),
            Self::Heartbeat { sequence } => Envelope {
                op: Opcode::Heartbeat.number(),
                d: Some(sequence.map_or(Value::Null, Value::from)),
                s: None,
                t: None,
            },
            Self::PresenceUpdate(presence) => Envelope {
                op: Opcode::PresenceUpdate.number(),
                d: Some(json!(presence)),
                s: None,
                t: None,
            },
            Self::VoiceStateUpdate(voice) => Envelope {
                op: Opcode::VoiceStateUpdate.number(),
                d: Some(json!(voice)),
                s: None,
                t: None,
            },
            Self::RequestGuildMembers(request) => Envelope {
                op: Opcode::RequestGuildMembers.number(),
                d: Some(json!(request)),
                s: None,
                t: None,
            },
            Self::LazyRequest(request) => Envelope {
                op: Opcode::LazyRequest.number(),
                d: Some(request.payload()),
                s: None,
                t: None,
            },
            Self::RequestGuildCounts { guild_ids } => Envelope {
                op: Opcode::RequestGuildCounts.number(),
                d: Some(json!({ "guild_ids": guild_ids })),
                s: None,
                t: None,
            },
            Self::RequestChannelMemberCounts { channel_id } => Envelope {
                op: Opcode::RequestChannelMemberCounts.number(),
                d: Some(json!({ "channel_id": channel_id })),
                s: None,
                t: None,
            },
            Self::ForumUnread { guild_id } => Envelope {
                op: Opcode::ForumUnread.number(),
                d: Some(json!({ "guild_id": guild_id })),
                s: None,
                t: None,
            },
        })
    }

    /// The frame as bytes, ready for the socket.
    pub fn bytes(&self) -> Result<Vec<u8>, Error> {
        self.envelope()?.to_bytes()
    }
}

/// What Yapfast says it is when it identifies.
#[derive(Clone, PartialEq, Eq)]
pub struct Identify {
    /// The session token.
    pub token: String,
    /// What this build can do, which the instance reads.
    pub capabilities: u64,
    /// Properties describing this client, truthfully.
    pub properties: Properties,
    /// Whether the connection wants compressed frames.
    pub compress: bool,
}

// The token stays out of logs and panics.
impl std::fmt::Debug for Identify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identify")
            .field("capabilities", &self.capabilities)
            .field("properties", &self.properties)
            .field("compress", &self.compress)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Resume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resume")
            .field("session_id", &self.session_id)
            .field("sequence", &self.sequence)
            .finish_non_exhaustive()
    }
}

impl Identify {
    /// The frame to send.
    pub fn envelope(&self) -> Result<Envelope, Error> {
        Ok(Envelope {
            op: Opcode::Identify.number(),
            d: Some(json!({
                "token": self.token,
                "capabilities": self.capabilities,
                "properties": self.properties,
                "compress": self.compress,
            })),
            s: None,
            t: None,
        })
    }
}

/// What the client says about itself.
///
/// These are the fields an instance may show or log, so they say what Yapfast
/// is rather than copying another client's string: an instance that sees
/// "Discord" here would be told something untrue.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Properties {
    /// The operating system.
    pub os: String,
    /// The client's name and version.
    pub browser: String,
    /// The device, as this build names it.
    pub device: String,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            os: std::env::consts::OS.to_owned(),
            browser: format!("Yapfast/{}", env!("CARGO_PKG_VERSION")),
            device: "desktop".to_owned(),
        }
    }
}

/// What a dropped session resumes with.
#[derive(Clone, PartialEq, Eq)]
pub struct Resume {
    /// The session's token, as Hello's answer gave it.
    pub token: String,
    /// The session id, as `READY` gave it.
    pub session_id: String,
    /// The last sequence the tracker applied.
    pub sequence: Option<u64>,
}

impl Resume {
    /// The frame to send.
    #[must_use]
    pub fn envelope(&self) -> Envelope {
        Envelope {
            op: Opcode::Resume.number(),
            d: Some(json!({
                "token": self.token,
                "session_id": self.session_id,
                "seq": self.sequence,
            })),
            s: None,
            t: None,
        }
    }
}

/// The client's presence.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Presence {
    /// The status to show.
    pub status: Status,
    /// What the person is doing, if they said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activities: Option<Vec<Activity>>,
}

/// The status a person shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Shown as online.
    #[default]
    Online,
    /// Shown as away.
    Idle,
    /// Shown as busy.
    Dnd,
    /// Shown as offline, while still connected.
    Invisible,
}

/// Something the person is doing.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Activity {
    /// What kind of activity it is.
    pub kind: ActivityKind,
    /// Its name.
    pub name: String,
}

/// The kinds of activity an instance shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivityKind {
    /// Playing something.
    Playing,
    /// Listening to something.
    Listening,
    /// Watching something.
    Watching,
    /// Competing in something.
    Competing,
}

/// The client's voice state.
///
/// A private call has no guild, which is `None` here and `null` on the wire.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct VoiceState {
    /// The guild, when the call is in a channel of one.
    pub guild_id: Option<String>,
    /// The channel the call is in.
    pub channel_id: Option<String>,
    /// Whether the microphone is muted.
    pub self_mute: bool,
    /// Whether the sound is off.
    pub self_deaf: bool,
    /// Whether the camera or the screen is being sent.
    pub self_video: bool,
    /// The connection this state belongs to, so a reconnect's stale state is
    /// told apart from the current one.
    pub connection_id: Option<String>,
}

impl VoiceState {
    /// Entering a channel's call.
    #[must_use]
    pub fn join(guild: Option<String>, channel: String, connection: String) -> Self {
        Self {
            guild_id: guild,
            channel_id: Some(channel),
            connection_id: Some(connection),
            ..Self::default()
        }
    }

    /// Leaving whichever call this is.
    #[must_use]
    pub fn leave() -> Self {
        Self::default()
    }

    /// Whether this state enters or changes a call.
    #[must_use]
    pub fn is_joining(&self) -> bool {
        self.channel_id.is_some()
    }
}

/// Asking for many guild members at once.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RequestMembers {
    /// The guild.
    pub guild_id: String,
    /// Whose members to send, which is a filter the instance applies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// How many to send.
    pub limit: u32,
    /// Whether the list is the whole of it.
    pub presences: bool,
}

/// Asking for one channel's members, which is how a room is opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LazyRequest {
    /// The guild.
    pub guild_id: String,
    /// The channel.
    pub channel_id: String,
    /// Only the members whose id is in these ranges.
    pub ranges: Vec<(u64, u64)>,
    /// Whether to send the members' presences too.
    pub presences: bool,
    /// Whether to send thread member lists.
    pub threads: bool,
}

impl LazyRequest {
    /// The subscription that opens a room, asking only for the visible range.
    #[must_use]
    pub fn open(guild: String, channel: String, from: u64, to: u64) -> Self {
        Self {
            guild_id: guild,
            channel_id: channel,
            ranges: vec![(from, to)],
            presences: false,
            threads: false,
        }
    }

    /// The frame's `d`, as Fluxer reads op 14: a subscription per guild, each
    /// channel's ranges at most a hundred wide.
    #[must_use]
    pub fn payload(&self) -> Value {
        let ranges: Vec<[u64; 2]> = self
            .ranges
            .iter()
            .map(|&(from, to)| [from, to.min(from.saturating_add(99))])
            .collect();
        json!({
            "subscriptions": {
                self.guild_id.as_str(): {
                    "active": !ranges.is_empty(),
                    "typing": !ranges.is_empty(),
                    "member_list_channels": { self.channel_id.as_str(): ranges },
                }
            }
        })
    }

    /// Releasing the subscription that opened a room.
    #[must_use]
    pub fn close(guild: &str, channel: &str) -> Self {
        Self {
            guild_id: guild.to_owned(),
            channel_id: channel.to_owned(),
            ranges: Vec::new(),
            presences: false,
            threads: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(frame: &Envelope) -> Value {
        frame.d.clone().expect("a payload")
    }

    #[test]
    fn identify_says_what_yapfast_is() {
        let identify = Identify {
            token: "secret".to_owned(),
            capabilities: 0b1,
            properties: Properties::default(),
            compress: true,
        };
        let frame = identify.envelope().unwrap();
        assert_eq!(frame.op, Opcode::Identify.number());
        let payload = payload(&frame);
        assert_eq!(payload["token"], "secret");
        assert_eq!(payload["compress"], true);
        assert_eq!(payload["capabilities"], 1);
        // The truth about this client, not another program's name.
        assert!(
            payload["properties"]["browser"]
                .as_str()
                .unwrap()
                .starts_with("Yapfast/"),
            "{payload}"
        );
        assert!(!payload.to_string().contains("Discord"));
    }

    #[test]
    fn every_command_has_the_opcode_it_names() {
        let cases: Vec<(Command, u8)> = vec![
            (
                Command::Identify(Identify {
                    token: "t".to_owned(),
                    capabilities: 0,
                    properties: Properties::default(),
                    compress: false,
                }),
                Opcode::Identify.number(),
            ),
            (
                Command::Resume(Resume {
                    token: "t".to_owned(),
                    session_id: "s".to_owned(),
                    sequence: Some(4),
                }),
                Opcode::Resume.number(),
            ),
            (
                Command::Heartbeat { sequence: Some(4) },
                Opcode::Heartbeat.number(),
            ),
            (
                Command::Heartbeat { sequence: None },
                Opcode::Heartbeat.number(),
            ),
            (
                Command::PresenceUpdate(Presence::default()),
                Opcode::PresenceUpdate.number(),
            ),
            (
                Command::VoiceStateUpdate(VoiceState::leave()),
                Opcode::VoiceStateUpdate.number(),
            ),
            (
                Command::RequestGuildMembers(RequestMembers {
                    guild_id: "1".to_owned(),
                    query: None,
                    limit: 100,
                    presences: false,
                }),
                Opcode::RequestGuildMembers.number(),
            ),
            (
                Command::LazyRequest(LazyRequest::open("1".to_owned(), "2".to_owned(), 0, 99)),
                Opcode::LazyRequest.number(),
            ),
            (
                Command::RequestGuildCounts {
                    guild_ids: vec!["1".to_owned()],
                },
                Opcode::RequestGuildCounts.number(),
            ),
            (
                Command::RequestChannelMemberCounts {
                    channel_id: "2".to_owned(),
                },
                Opcode::RequestChannelMemberCounts.number(),
            ),
            (
                Command::ForumUnread {
                    guild_id: "1".to_owned(),
                },
                Opcode::ForumUnread.number(),
            ),
        ];
        for (command, expected) in cases {
            let frame = command.envelope().expect("a frame");
            assert_eq!(frame.op, expected, "{command:?}");
            assert!(frame.s.is_none());
            assert!(frame.t.is_none());
            // Every command but a payload-less heartbeat carries something.
            assert!(frame.d.is_some(), "{command:?}");
            // And every one of them survives the wire.
            let bytes = command.bytes().unwrap();
            let read = Envelope::parse(&bytes).expect("read back");
            assert_eq!(read.op, expected);
        }
    }

    #[test]
    fn the_reserved_opcode_is_never_sent() {
        // Opcode 5 is reserved for the server; nothing in this module builds it.
        let sources = [
            Command::Heartbeat { sequence: None },
            Command::PresenceUpdate(Presence::default()),
            Command::RequestGuildCounts {
                guild_ids: Vec::new(),
            },
        ];
        for command in sources {
            assert_ne!(
                command.envelope().unwrap().op,
                Opcode::VoiceServerPing.number()
            );
        }
    }

    #[test]
    fn a_heartbeat_without_a_sequence_sends_null() {
        let frame = Command::Heartbeat { sequence: None }.envelope().unwrap();
        assert_eq!(payload(&frame), Value::Null);
        let frame = Command::Heartbeat { sequence: Some(12) }
            .envelope()
            .unwrap();
        assert_eq!(payload(&frame), json!(12));
    }

    #[test]
    fn a_resume_names_the_sequence_the_tracker_applied() {
        let resume = Resume {
            token: "t".to_owned(),
            session_id: "s".to_owned(),
            sequence: Some(9),
        };
        let frame = resume.envelope();
        let named = payload(&frame);
        assert_eq!(named["seq"], 9);
        assert_eq!(named["session_id"], "s");
        let empty = Resume {
            sequence: None,
            ..resume
        };
        assert!(payload(&empty.envelope())["seq"].is_null());
    }

    #[test]
    fn a_private_call_has_no_guild_and_a_leaving_state_has_no_channel() {
        let private = VoiceState::join(None, "2".to_owned(), "c".to_owned());
        let frame = Command::VoiceStateUpdate(private.clone())
            .envelope()
            .unwrap();
        let joined = payload(&frame);
        assert!(joined["guild_id"].is_null());
        assert_eq!(joined["channel_id"], "2");
        assert_eq!(joined["connection_id"], "c");
        assert!(private.is_joining());

        let left = VoiceState::leave();
        assert!(!left.is_joining());
        let frame = Command::VoiceStateUpdate(left).envelope().unwrap();
        let leaving = payload(&frame);
        assert!(leaving["channel_id"].is_null());
    }

    #[test]
    fn opening_a_room_asks_for_its_visible_range_and_closing_releases_it() {
        let open = LazyRequest::open("1".to_owned(), "2".to_owned(), 0, 99);
        assert_eq!(open.ranges, vec![(0, 99)]);
        let frame = Command::LazyRequest(open).envelope().unwrap();
        assert_eq!(
            payload(&frame),
            json!({"subscriptions": {"1": {"active": true, "typing": true, "member_list_channels": {"2": [[0, 99]]}}}})
        );
        // A range wider than Fluxer takes is cut to a hundred.
        let wide = LazyRequest::open("1".to_owned(), "2".to_owned(), 0, u64::MAX);
        let frame = Command::LazyRequest(wide).envelope().unwrap();
        assert_eq!(
            payload(&frame)["subscriptions"]["1"]["member_list_channels"]["2"],
            json!([[0, 99]])
        );

        let close = LazyRequest::close("1", "2");
        assert!(close.ranges.is_empty());
        let frame = Command::LazyRequest(close).envelope().unwrap();
        assert_eq!(
            payload(&frame)["subscriptions"]["1"]["member_list_channels"]["2"],
            json!([])
        );
    }
}
