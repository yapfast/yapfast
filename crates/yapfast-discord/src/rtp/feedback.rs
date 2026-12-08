//! Transport-wide congestion control feedback (RTCP 205/15,
//! draft-holmer-rmcat-transport-wide-cc-extensions-01): a receiver says when
//! each packet numbered in extension 5 arrived, or that it didn't, and the end
//! that sent them reads from that how fast the path carries them.
//!
//! libwebrtc's receivers send it every 100 ms about every packet that carries
//! the number (`TransportSequenceNumberFeedbackGenerator`), and Discord's
//! native clients run libwebrtc: without it, the server on the other end of a
//! viewer's path has nothing to measure that path by.

use std::collections::BTreeMap;

use super::*;

/// How often feedback goes out: libwebrtc's default interval.
pub const FEEDBACK_EVERY: Duration = Duration::from_millis(100);
/// How long an arrival is remembered, so a packet that came after the
/// feedback that called it lost is reported again: libwebrtc's back window.
const BACK_WINDOW: Duration = Duration::from_millis(500);
/// The most packets one feedback names, which keeps it within a datagram:
/// two bytes a packet at worst, plus its chunks.
const MAX_STATUSES: usize = 400;
/// The reference time's unit, and the deltas'.
const REFERENCE_US: i64 = 64_000;
const DELTA_US: i64 = 250;

/// The extension block of a decrypted RTP packet: its profile, and its
/// elements.
pub fn header_extensions(packet: &[u8]) -> Option<(u16, &[u8])> {
    let first = *packet.first()?;
    if first >> 6 != 2 || first & 0x10 == 0 {
        return None;
    }
    let start = HEADER + usize::from(first & 0x0f) * 4;
    let profile = u16::from_be_bytes([*packet.get(start)?, *packet.get(start + 1)?]);
    let words = u16::from_be_bytes([*packet.get(start + 2)?, *packet.get(start + 3)?]);
    Some((
        profile,
        packet.get(start + 4..start + 4 + usize::from(words) * 4)?,
    ))
}

/// The transport-wide sequence number a decrypted RTP packet carries in
/// extension 5, as Discord's clients number it.
pub fn transport_sequence(packet: &[u8]) -> Option<u16> {
    let (profile, elements) = header_extensions(packet)?;
    let mut found = None;
    each_element(profile, elements, |id, value| {
        if id == TRANSPORT_SEQUENCE && value.len() == 2 {
            found = Some(u16::from_be_bytes([value[0], value[1]]));
            return true;
        }
        false
    });
    found
}

/// The ids of the one- or two-byte extension elements a decrypted RTP packet
/// carries, as bits (1 << id, ids up to 15), for the log.
pub fn extension_ids(packet: &[u8]) -> u16 {
    let Some((profile, elements)) = header_extensions(packet) else {
        return 0;
    };
    let mut ids = 0u16;
    each_element(profile, elements, |id, _| {
        if id < 16 {
            ids |= 1 << id;
        }
        false
    });
    ids
}

/// Sets the transport-wide sequence number in a decrypted RTP packet that
/// carries one, as a server numbering its own leg of the path does.
pub fn set_transport_sequence(packet: &mut [u8], sequence: u16) -> bool {
    let Some((profile, elements)) = header_extensions(packet) else {
        return false;
    };
    let start = elements.as_ptr() as usize - packet.as_ptr() as usize;
    let mut at = None;
    each_element(profile, elements, |id, value| {
        if id == TRANSPORT_SEQUENCE && value.len() == 2 {
            at = Some(value.as_ptr() as usize - elements.as_ptr() as usize);
            return true;
        }
        false
    });
    let Some(at) = at else { return false };
    packet[start + at..start + at + 2].copy_from_slice(&sequence.to_be_bytes());
    true
}

/// A 16-bit sequence number made 64-bit, from the one unwrapped before it.
fn unwrap(sequence: u16, last: Option<i64>) -> i64 {
    match last {
        // Well clear of zero, so a packet older than the first stays positive.
        None => i64::from(sequence) + (1 << 32),
        Some(last) => last + i64::from(sequence.wrapping_sub(last as u16) as i16),
    }
}

/// What a viewer received with transport-wide numbers, and the feedback
/// that says so, as libwebrtc's periodic feedback generator keeps them: each
/// packet's first arrival for [`BACK_WINDOW`], and the first number not yet
/// reported. A packet that arrives after a feedback called it lost moves
/// that point back, so the next feedback reports it received.
pub struct Arrivals {
    origin: Instant,
    arrived: BTreeMap<i64, Instant>,
    last: Option<i64>,
    /// The first number the next feedback starts from.
    start: Option<i64>,
    count: u8,
    /// Packets numbered so far, and feedback packets sent, for the log.
    pub numbered: u64,
    pub sent: u64,
}

impl Default for Arrivals {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            arrived: BTreeMap::new(),
            last: None,
            start: None,
            count: 0,
            numbered: 0,
            sent: 0,
        }
    }
}

impl Arrivals {
    /// Takes a packet numbered `sequence` that arrived `at`.
    pub fn arrived(&mut self, sequence: u16, at: Instant) {
        let sequence = unwrap(sequence, self.last);
        self.last = Some(self.last.map_or(sequence, |last| last.max(sequence)));
        self.numbered += 1;
        // Forgetting what is older than the back window, but never what the
        // next feedback still has to report.
        while let Some((&oldest, &when)) = self.arrived.first_key_value() {
            if at.saturating_duration_since(when) <= BACK_WINDOW
                || self.start.is_none_or(|start| oldest >= start)
            {
                break;
            }
            self.arrived.pop_first();
        }
        if self.start.is_some_and(|start| {
            sequence < start
                && (start - sequence > MAX_STATUSES as i64
                    || self
                        .arrived
                        .first_key_value()
                        .is_none_or(|(&oldest, _)| sequence < oldest))
        }) {
            // Older than anything remembered: reported long ago.
            return;
        }
        self.arrived.entry(sequence).or_insert(at);
        match self.start {
            None => self.start = Some(sequence),
            // Late, after a feedback called it lost: report from it again.
            Some(start) if sequence < start => self.start = Some(sequence),
            Some(_) => {}
        }
    }

    /// The feedback packets due, from `sender` about `media`'s path: every
    /// packet from the first not yet reported to the newest, each received
    /// or not. Empty when nothing new arrived.
    pub fn feedback(&mut self, sender: u32, media: u32) -> Vec<Vec<u8>> {
        let mut packets = vec![];
        let (Some(mut start), Some(last)) = (self.start, self.last) else {
            return packets;
        };
        while start <= last {
            let end = (start + MAX_STATUSES as i64 - 1).min(last);
            let window: Vec<(i64, Option<Instant>)> = (start..=end)
                .map(|sequence| (sequence, self.arrived.get(&sequence).copied()))
                .collect();
            let Some(first) = window.iter().find_map(|&(_, at)| at) else {
                // Nothing in this stretch arrived, and a feedback starts from
                // an arrival: the sender hears nothing of these.
                start = end + 1;
                continue;
            };
            packets.push(self.build(sender, media, start as u16, first, &window));
            start = end + 1;
        }
        self.start = Some(start);
        self.sent += packets.len() as u64;
        packets
    }

    fn build(
        &mut self,
        sender: u32,
        media: u32,
        base: u16,
        first: Instant,
        window: &[(i64, Option<Instant>)],
    ) -> Vec<u8> {
        let micros = |at: Instant| at.saturating_duration_since(self.origin).as_micros() as i64;
        let reference = micros(first) / REFERENCE_US;
        let mut previous = reference * REFERENCE_US;
        let mut symbols = Vec::with_capacity(window.len());
        let mut deltas = Vec::with_capacity(window.len() * 2);
        for &(_, at) in window {
            let Some(at) = at else {
                symbols.push(0u8);
                continue;
            };
            // In 250 us ticks, from the packet before; libwebrtc rounds.
            let now = micros(at);
            let ticks = ((now - previous) + DELTA_US / 2).div_euclid(DELTA_US);
            let ticks = ticks.clamp(i64::from(i16::MIN), i64::from(i16::MAX));
            previous += ticks * DELTA_US;
            if (0..=255).contains(&ticks) {
                symbols.push(1);
                deltas.push(ticks as u8);
            } else {
                symbols.push(2);
                deltas.extend_from_slice(&(ticks as i16).to_be_bytes());
            }
        }
        let mut packet = vec![0x8f, 205, 0, 0];
        packet.extend_from_slice(&sender.to_be_bytes());
        packet.extend_from_slice(&media.to_be_bytes());
        packet.extend_from_slice(&base.to_be_bytes());
        packet.extend_from_slice(&(symbols.len() as u16).to_be_bytes());
        let reference = (reference & 0x00ff_ffff) as u32;
        packet.extend_from_slice(&(reference << 8 | u32::from(self.count)).to_be_bytes());
        self.count = self.count.wrapping_add(1);
        for chunk in chunks(&symbols) {
            packet.extend_from_slice(&chunk.to_be_bytes());
        }
        packet.extend_from_slice(&deltas);
        // Padded to a word, the last byte counting the padding, as libwebrtc
        // pads it.
        let padding = (4 - packet.len() % 4) % 4;
        if padding > 0 {
            packet[0] |= 0x20;
            packet.extend(std::iter::repeat_n(0, padding - 1));
            packet.push(padding as u8);
        }
        let words = (packet.len() / 4 - 1) as u16;
        packet[2..4].copy_from_slice(&words.to_be_bytes());
        packet
    }
}

/// Packet status chunks for `symbols` (0 not received, 1 a small delta, 2 a
/// large one): a run of one symbol as a run length, else 14 one-bit or 7
/// two-bit symbols at once.
fn chunks(symbols: &[u8]) -> Vec<u16> {
    let mut chunks = vec![];
    let mut at = 0;
    while at < symbols.len() {
        let symbol = symbols[at];
        let run = symbols[at..]
            .iter()
            .take(0x1fff)
            .take_while(|&&next| next == symbol)
            .count();
        let ahead = &symbols[at..(at + 14).min(symbols.len())];
        if run >= 14 || run == symbols.len() - at {
            chunks.push(u16::from(symbol) << 13 | run as u16);
            at += run;
        } else if ahead.iter().all(|&symbol| symbol < 2) {
            let mut chunk = 0x8000u16;
            for (index, &symbol) in ahead.iter().enumerate() {
                chunk |= u16::from(symbol) << (13 - index);
            }
            chunks.push(chunk);
            at += ahead.len();
        } else {
            let ahead = &symbols[at..(at + 7).min(symbols.len())];
            let mut chunk = 0xc000u16;
            for (index, &symbol) in ahead.iter().enumerate() {
                chunk |= u16::from(symbol) << (12 - index * 2);
            }
            chunks.push(chunk);
            at += ahead.len();
        }
    }
    chunks
}

/// One transport-wide feedback packet, read: about `media`'s path, each
/// packet from `base` on, with when it arrived in microseconds on the
/// receiver's clock (from an origin of its own), or None if it didn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback {
    pub sender: u32,
    pub media: u32,
    pub count: u8,
    pub packets: Vec<(u16, Option<i64>)>,
}

/// The transport-wide feedback packets in a decrypted compound RTCP packet.
pub fn transport_feedback(mut rtcp: &[u8]) -> Vec<Feedback> {
    let mut found = vec![];
    while rtcp.len() >= 4 {
        let length = (usize::from(u16::from_be_bytes([rtcp[2], rtcp[3]])) + 1) * 4;
        let packet = &rtcp[..length.min(rtcp.len())];
        if packet[1] == 205
            && packet[0] & 0x1f == 15
            && let Some(feedback) = read_feedback(packet)
        {
            found.push(feedback);
        }
        rtcp = rtcp.get(length..).unwrap_or_default();
    }
    found
}

fn read_feedback(packet: &[u8]) -> Option<Feedback> {
    let word = |at: usize| Some(u32::from_be_bytes(packet.get(at..at + 4)?.try_into().ok()?));
    let half = |at: usize| Some(u16::from_be_bytes(packet.get(at..at + 2)?.try_into().ok()?));
    let end = if packet[0] & 0x20 != 0 {
        packet.len().checked_sub(usize::from(*packet.last()?))?
    } else {
        packet.len()
    };
    let (sender, media) = (word(4)?, word(8)?);
    let (base, count) = (half(12)?, usize::from(half(14)?));
    let timing = word(16)?;
    // Signed, 24 bits.
    let reference = i64::from(((timing >> 8) << 8) as i32 >> 8);
    let mut symbols = Vec::with_capacity(count);
    let mut at = 20;
    while symbols.len() < count {
        let chunk = half(at)?;
        at += 2;
        if chunk & 0x8000 == 0 {
            let symbol = ((chunk >> 13) & 0x3) as u8;
            let run = usize::from(chunk & 0x1fff);
            symbols.extend(std::iter::repeat_n(symbol, run.min(count - symbols.len())));
        } else if chunk & 0x4000 == 0 {
            for index in 0..14 {
                symbols.push(((chunk >> (13 - index)) & 1) as u8);
            }
        } else {
            for index in 0..7 {
                symbols.push(((chunk >> (12 - index * 2)) & 3) as u8);
            }
        }
    }
    symbols.truncate(count);
    let mut time = reference * REFERENCE_US;
    let mut packets = Vec::with_capacity(count);
    for (index, symbol) in symbols.into_iter().enumerate() {
        let sequence = base.wrapping_add(index as u16);
        let arrival = match symbol {
            0 => None,
            1 => {
                let delta = *packet.get(at)?;
                at += 1;
                time += i64::from(delta) * DELTA_US;
                Some(time)
            }
            2 => {
                let delta = half(at)? as i16;
                at += 2;
                time += i64::from(delta) * DELTA_US;
                Some(time)
            }
            _ => return None,
        };
        packets.push((sequence, arrival));
    }
    (at <= end).then_some(Feedback {
        sender,
        media,
        count: timing as u8,
        packets,
    })
}
