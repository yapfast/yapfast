//! Frames: the JSON envelope every message is, and the one decompressor a
//! connection keeps for its whole life.
//!
//! Fluxer compresses a connection with `zstd-stream`, which is a single stream
//! across the connection including Hello. A decoder is therefore made once when
//! the socket opens and kept: making one per frame would lose the dictionary
//! the frames after the first depend on.

use crate::error::Error;

/// What a frame asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Opcode {
    /// An event the tracker applies.
    Dispatch,
    /// The client's heartbeat.
    Heartbeat,
    /// The client's identifcation.
    Identify,
    /// The client's presence.
    PresenceUpdate,
    /// The client's voice state.
    VoiceStateUpdate,
    /// Reserved, and never sent.
    VoiceServerPing,
    /// Resuming a session.
    Resume,
    /// Asking the client to reconnect and resume.
    Reconnect,
    /// Asking for many guild members at once.
    RequestGuildMembers,
    /// The session is gone and must be identified again.
    InvalidSession,
    /// The connection's first frame.
    Hello,
    /// The server's answer to a heartbeat.
    HeartbeatAck,
    /// A protocol error, which the client reports and stops on.
    GatewayError,
    /// A voice signal, which the voice layer reads.
    VoiceSignal,
    /// Asking for one channel's members.
    LazyRequest,
    /// Asking how many members a guild has.
    RequestGuildCounts,
    /// Asking how many members a channel has.
    RequestChannelMemberCounts,
    /// Asking for a forum's unread state.
    ForumUnread,
}

impl Opcode {
    /// The number on the wire.
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::Dispatch => 0,
            Self::Heartbeat => 1,
            Self::Identify => 2,
            Self::PresenceUpdate => 3,
            Self::VoiceStateUpdate => 4,
            Self::VoiceServerPing => 5,
            Self::Resume => 6,
            Self::Reconnect => 7,
            Self::RequestGuildMembers => 8,
            Self::InvalidSession => 9,
            Self::Hello => 10,
            Self::HeartbeatAck => 11,
            Self::GatewayError => 12,
            Self::VoiceSignal => 13,
            Self::LazyRequest => 14,
            Self::RequestGuildCounts => 15,
            Self::RequestChannelMemberCounts => 16,
            Self::ForumUnread => 17,
        }
    }

    /// The opcode a number names, if this build knows it.
    ///
    /// A number this build does not know is `None`, which the session records
    /// and ignores rather than failing on: an instance may add one before
    /// Yapfast knows it.
    #[must_use]
    pub const fn from_number(number: u8) -> Option<Self> {
        Some(match number {
            0 => Self::Dispatch,
            1 => Self::Heartbeat,
            2 => Self::Identify,
            3 => Self::PresenceUpdate,
            4 => Self::VoiceStateUpdate,
            5 => Self::VoiceServerPing,
            6 => Self::Resume,
            7 => Self::Reconnect,
            8 => Self::RequestGuildMembers,
            9 => Self::InvalidSession,
            10 => Self::Hello,
            11 => Self::HeartbeatAck,
            12 => Self::GatewayError,
            13 => Self::VoiceSignal,
            14 => Self::LazyRequest,
            15 => Self::RequestGuildCounts,
            16 => Self::RequestChannelMemberCounts,
            17 => Self::ForumUnread,
            _ => return None,
        })
    }
}

/// One frame, as its fields are named on the wire.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    /// What the frame asks for.
    pub op: u8,
    /// Its payload, which the opcode decides the shape of.
    pub d: Option<serde_json::Value>,
    /// The sequence number, on a dispatch.
    pub s: Option<u64>,
    /// The event's name, on a dispatch.
    pub t: Option<String>,
}

impl Envelope {
    /// Reads a frame, keeping a number this build does not know.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let envelope: RawEnvelope = serde_json::from_slice(bytes)
            .map_err(|err| Error::api(format!("a Gateway frame was not Fluxer's: {err}")))?;
        Ok(Self {
            op: envelope.op,
            d: envelope.d,
            s: envelope.s,
            t: envelope.t,
        })
    }

    /// The opcode, if this build knows it.
    #[must_use]
    pub const fn opcode(&self) -> Option<Opcode> {
        Opcode::from_number(self.op)
    }

    /// The frame as it is sent.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        serde_json::to_vec(&RawEnvelopeRef {
            op: self.op,
            d: self.d.as_ref(),
            s: self.s,
            t: self.t.as_deref(),
        })
        .map_err(|err| Error::validation(format!("a Gateway frame cannot be sent: {err}")))
    }

    /// The sequence number the tracker has applied, which is the only one a
    /// resume may name.
    #[must_use]
    pub const fn sequence(&self) -> Option<u64> {
        self.s
    }
}

#[derive(serde::Deserialize)]
struct RawEnvelope {
    op: u8,
    d: Option<serde_json::Value>,
    s: Option<u64>,
    t: Option<String>,
}

#[derive(serde::Serialize)]
struct RawEnvelopeRef<'a> {
    op: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    d: Option<&'a serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    t: Option<&'a str>,
}

/// One connection's decompressor.
///
/// `zstd-stream` keeps a dictionary across the whole connection, so this is
/// made once per socket and fed every frame in order. [`Plain`] is the same
/// contract without compression, which is what a test and an instance that
/// answered `encoding=json` use.
pub trait Decoder: Send {
    /// Feeds the bytes of one frame, returning the decompressed output.
    ///
    /// A frame may arrive in pieces and a piece may carry several frames, as a
    /// socket delivers bytes rather than messages, so this keeps the partial
    /// input and returns nothing until it can produce output.
    fn push(&mut self, bytes: &[u8]) -> Result<Option<Vec<u8>>, Error>;

    /// Whether the decoder is waiting for the rest of a frame.
    fn is_partial(&self) -> bool;
}

/// Uncompressed frames, one per message.
#[derive(Debug, Default)]
pub struct Plain {
    pending: Vec<u8>,
}

impl Plain {
    /// A decoder for a connection that is not compressed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl Decoder for Plain {
    fn push(&mut self, bytes: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        self.pending.extend_from_slice(bytes);
        // A frame ends at the end of a complete JSON value, which is what
        // makes fragmented delivery work without compression.
        if let Some(end) = complete_value(&self.pending) {
            let frame = self.pending[..end].to_vec();
            self.pending.drain(..end);
            return Ok(Some(frame));
        }
        Ok(None)
    }

    fn is_partial(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// How many bytes of `bytes` hold one complete JSON value, if one does.
fn complete_value(bytes: &[u8]) -> Option<usize> {
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let mut started = false;
    for (index, byte) in bytes.iter().enumerate() {
        if quoted {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                quoted = false;
            }
            continue;
        }
        match byte {
            b' ' | b'\n' | b'\r' | b'\t' => {}
            b'"' => {
                quoted = true;
                started = true;
            }
            b'{' | b'[' => {
                depth += 1;
                started = true;
            }
            b'}' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 && started {
                    return Some(index + 1);
                }
            }
            _ => started = true,
        }
    }
    None
}

/// A connection's compressor, kept for its whole life for the same reason.
/// The bytes of a frame, as the envelope writes them.
pub trait Encode {
    /// The frame as bytes.
    fn bytes(&self) -> Result<Vec<u8>, Error>;
}

impl Encode for Envelope {
    fn bytes(&self) -> Result<Vec<u8>, Error> {
        self.to_bytes()
    }
}

/// A connection's compressor: each frame is the next piece of its stream.
pub trait Encoder: Send {
    /// Compresses one frame as the next piece of the connection's stream.
    fn push(&mut self, frame: &[u8]) -> Result<Vec<u8>, Error>;
}

/// Frames sent as they are, for a connection that is not compressed.
#[derive(Debug, Default)]
pub struct Passthrough;

impl Encoder for Passthrough {
    fn push(&mut self, frame: &[u8]) -> Result<Vec<u8>, Error> {
        Ok(frame.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_documented_opcode_has_its_number() {
        for opcode in [
            Opcode::Dispatch,
            Opcode::Heartbeat,
            Opcode::Identify,
            Opcode::PresenceUpdate,
            Opcode::VoiceStateUpdate,
            Opcode::VoiceServerPing,
            Opcode::Resume,
            Opcode::Reconnect,
            Opcode::RequestGuildMembers,
            Opcode::InvalidSession,
            Opcode::Hello,
            Opcode::HeartbeatAck,
            Opcode::GatewayError,
            Opcode::VoiceSignal,
            Opcode::LazyRequest,
            Opcode::RequestGuildCounts,
            Opcode::RequestChannelMemberCounts,
            Opcode::ForumUnread,
        ] {
            assert_eq!(Opcode::from_number(opcode.number()), Some(opcode));
        }
        assert_eq!(Opcode::from_number(200), None);
        assert_eq!(Opcode::VoiceServerPing.number(), 5);
    }

    #[test]
    fn an_envelope_is_read_and_written() {
        let bytes = br#"{"op":0,"d":{"content":"hi"},"s":7,"t":"MESSAGE_CREATE"}"#;
        let envelope = Envelope::parse(bytes).expect("a frame");
        assert_eq!(envelope.op, 0);
        assert_eq!(envelope.opcode(), Some(Opcode::Dispatch));
        assert_eq!(envelope.sequence(), Some(7));
        assert_eq!(envelope.t.as_deref(), Some("MESSAGE_CREATE"));
        assert_eq!(envelope.d.as_ref().unwrap()["content"], "hi");

        let again = Envelope::parse(&envelope.to_bytes().unwrap()).expect("read back");
        assert_eq!(again, envelope);
    }

    #[test]
    fn a_frame_may_be_bare_and_may_carry_what_the_build_does_not_know() {
        let hello = Envelope::parse(br#"{"op":10,"d":{"heartbeat_interval":41250}}"#).unwrap();
        assert_eq!(hello.opcode(), Some(Opcode::Hello));
        assert_eq!(hello.s, None);
        assert_eq!(
            hello.to_bytes().unwrap(),
            br#"{"op":10,"d":{"heartbeat_interval":41250}}"#
        );

        let unknown = Envelope::parse(br#"{"op":99,"d":{"anything":true}}"#).expect("kept");
        assert_eq!(unknown.opcode(), None);
        assert_eq!(unknown.d.unwrap()["anything"], true);
    }

    #[test]
    fn a_frame_that_is_not_fluxers_is_refused() {
        assert!(Envelope::parse(b"not json").is_err());
        assert!(Envelope::parse(b"").is_err());
        assert!(Envelope::parse(br#"{"d":{}}"#).is_err());
        assert!(Envelope::parse(br#"{"op":"ten"}"#).is_err());
    }

    #[test]
    fn a_plain_connection_reassembles_fragments_and_splits_coalesced_frames() {
        let mut decoder = Plain::new();
        let frame = br#"{"op":11}"#;
        assert_eq!(decoder.push(&frame[..3]).unwrap(), None);
        assert!(decoder.is_partial());
        assert_eq!(
            decoder.push(&frame[3..]).unwrap().as_deref(),
            Some(frame.as_slice())
        );
        assert!(!decoder.is_partial());

        let two = br#"{"op":11}{"op":7}"#;
        assert_eq!(
            decoder.push(two).unwrap().as_deref(),
            Some(b"{\"op\":11}".as_slice())
        );
        assert_eq!(
            decoder.push(b"").unwrap().as_deref(),
            Some(b"{\"op\":7}".as_slice())
        );
        assert_eq!(decoder.push(b"").unwrap(), None);

        // A frame with a brace inside a string is split where it ends, not
        // where the brace is.
        let mut decoder = Plain::new();
        assert_eq!(
            decoder
                .push(br#"{"op":0,"d":{"content":"a } b"}}"#)
                .unwrap()
                .as_deref(),
            Some(br#"{"op":0,"d":{"content":"a } b"}}"#.as_slice())
        );
    }

    #[test]
    fn an_unclosed_frame_stays_partial() {
        let mut decoder = Plain::new();
        let frame = br#"{"op":0,"d":{"a":"b"}}"#;
        let split = 12;
        assert_eq!(decoder.push(&frame[..split]).unwrap(), None);
        assert!(decoder.is_partial());
        assert_eq!(
            decoder.push(&frame[split..]).unwrap().as_deref(),
            Some(frame.as_slice())
        );
        assert!(!decoder.is_partial());
    }

    #[test]
    fn an_uncompressed_connection_sends_frames_whole() {
        let mut encoder = Passthrough;
        assert_eq!(encoder.push(b"abc").unwrap(), b"abc");
    }
}

/// A connection's decoder for `zstd-stream`.
///
/// One zstd stream runs for the whole connection, so this holds one
/// decompressor and writes every frame into it in order: the dictionary the
/// stream builds is then shared by every frame after the first. A frame may
/// arrive in pieces, and pieces may carry several frames, so the decompressed
/// bytes are kept until a complete JSON value ends in them.
pub struct Zstd {
    /// Writes compressed bytes in, takes decompressed bytes out: the stream is
    /// the decoder, and it is the same one for the connection's life.
    decoder: zstd::stream::write::Decoder<'static, Vec<u8>>,
    pending: Vec<u8>,
    max_output: usize,
}

impl std::fmt::Debug for Zstd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Zstd")
            .field("pending", &self.pending.len())
            .field("max_output", &self.max_output)
            .finish()
    }
}

impl Zstd {
    /// A decoder for one connection, refusing more than `max_output` bytes of
    /// one frame.
    pub fn new(max_output: usize) -> Result<Self, Error> {
        let decoder = zstd::stream::write::Decoder::new(Vec::new())
            .map_err(|err| Error::transport(format!("a zstd decoder could not be made: {err}")))?;
        Ok(Self {
            decoder,
            pending: Vec::new(),
            max_output,
        })
    }

    /// Feeds the bytes of one frame, returning every complete JSON value in it.
    ///
    /// A `zstd-stream` frame may end in the middle of a JSON value, so this
    /// keeps the rest until more arrives. The output is bounded, so an instance
    /// that decompresses to a bomb fails the connection rather than the process.
    pub fn decode(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        use std::io::Write as _;
        self.decoder.write_all(bytes).map_err(|err| {
            Error::api(format!("a Gateway frame could not be decompressed: {err}"))
        })?;
        self.decoder
            .flush()
            .map_err(|err| Error::api(format!("a Gateway frame could not be flushed: {err}")))?;
        let fresh = std::mem::take(self.decoder.get_mut());
        self.pending.extend_from_slice(&fresh);
        if self.pending.len() > self.max_output {
            return Err(Error::ability_frame(self.max_output));
        }
        let mut out = Vec::new();
        while let Some(end) = complete_value(&self.pending) {
            out.push(self.pending[..end].to_vec());
            self.pending.drain(..end);
        }
        Ok(out)
    }

    /// Whether bytes of a frame are still waiting.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        !self.pending.is_empty()
    }
}

impl Decoder for Zstd {
    fn push(&mut self, bytes: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let mut frames = self.decode(bytes)?;
        if frames.is_empty() {
            Ok(None)
        } else {
            let first = frames.remove(0);
            if !frames.is_empty() {
                // The rest go back in front of what is waiting, in order, so the
                // next call hands them out before anything newer.
                let mut rest = frames.concat();
                rest.extend_from_slice(&self.pending);
                self.pending = rest;
            }
            Ok(Some(first))
        }
    }

    fn is_partial(&self) -> bool {
        Zstd::is_partial(self)
    }
}

/// A connection's compressor for `zstd-stream`.
///
/// One stream per connection, as the decoder is: each frame is the next piece
/// of it, so the dictionary the stream builds is shared by every frame after
/// the first.
pub struct ZstdEncoder {
    encoder: zstd::stream::Encoder<'static, Vec<u8>>,
}

impl std::fmt::Debug for ZstdEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ZstdEncoder")
    }
}

impl ZstdEncoder {
    /// A compressor for one connection.
    pub fn new() -> Result<Self, Error> {
        let encoder = zstd::stream::Encoder::new(Vec::new(), 0)
            .map_err(|err| Error::transport(format!("a zstd encoder could not be made: {err}")))?;
        Ok(Self { encoder })
    }
}

impl Encoder for ZstdEncoder {
    fn push(&mut self, frame: &[u8]) -> Result<Vec<u8>, Error> {
        use std::io::Write as _;
        self.encoder
            .write_all(frame)
            .map_err(|err| Error::api(format!("a Gateway frame could not be compressed: {err}")))?;
        // Flushing ends the frame in the stream without ending the stream, so
        // what has been produced so far is complete and can be sent.
        self.encoder
            .flush()
            .map_err(|err| Error::api(format!("a Gateway frame could not be flushed: {err}")))?;
        Ok(std::mem::take(self.encoder.get_mut()))
    }
}

#[cfg(test)]
mod zstd_tests {
    use super::*;

    #[test]
    fn a_zstd_stream_is_decoded_across_fragments_and_coalesced_frames() {
        let mut encoder = ZstdEncoder::new().expect("an encoder");
        let first = encoder
            .push(br#"{"op":10,"d":{"heartbeat_interval":1000}}"#)
            .expect("compressed");
        let second = encoder.push(br#"{"op":11}"#).expect("compressed");
        let mut stream = first;
        stream.extend_from_slice(&second);

        // Delivered whole: both frames come out, in order.
        let mut decoder = Zstd::new(1 << 20).expect("a decoder");
        let frames = decoder.decode(&stream).expect("decoded");
        assert_eq!(frames.len(), 2, "{frames:?}");
        assert_eq!(frames[0], br#"{"op":10,"d":{"heartbeat_interval":1000}}"#);
        assert_eq!(frames[1], br#"{"op":11}"#);
        assert!(!decoder.is_partial());

        // Delivered in pieces: the same frames, once enough has arrived.
        let mut decoder = Zstd::new(1 << 20).expect("a decoder");
        let mut seen = Vec::new();
        for chunk in stream.chunks(7) {
            for frame in decoder.decode(chunk).expect("decoded") {
                seen.push(frame);
            }
        }
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert_eq!(seen[0], br#"{"op":10,"d":{"heartbeat_interval":1000}}"#);
    }

    #[test]
    fn a_frame_larger_than_the_bound_is_refused() {
        let mut encoder = ZstdEncoder::new().expect("an encoder");
        let big = format!(r#"{{"op":0,"d":"{}"}}"#, "a".repeat(4096));
        let frame = encoder.push(big.as_bytes()).expect("compressed");
        let mut decoder = Zstd::new(64).expect("a decoder");
        assert!(decoder.decode(&frame).is_err());
    }

    #[test]
    fn bytes_that_are_not_zstd_are_refused_rather_than_read() {
        let mut decoder = Zstd::new(1 << 20).expect("a decoder");
        assert!(decoder.decode(b"not compressed at all").is_err());
    }
}
