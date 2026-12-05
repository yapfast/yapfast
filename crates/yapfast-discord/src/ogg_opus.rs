//! Minimal RFC 7845 Ogg Opus muxer and waveform downsampler for Discord voice
//! messages. Encoded 20 ms mono Opus packets are packed into Ogg pages as they
//! arrive, so memory grows only at the compressed bitrate (~4 KB/s at 32 kbps)
//! instead of buffering raw PCM.

/// 48 kHz mono 20 ms frame length, in samples (Opus's native clock).
pub const FRAME_SAMPLES: u64 = 960;
/// Opus standard pre-skip at 48 kHz (6.5 ms = 312 samples).
const PRE_SKIP: u16 = 312;
/// Flush an Ogg audio page every 25 packets (~500 ms).
const PACKETS_PER_PAGE: usize = 25;

/// Incrementally builds a valid RFC 7845 Ogg Opus byte stream.
pub struct OggOpusWriter {
    out: Vec<u8>,
    serial: u32,
    sequence: u32,
    granule: u64,
    pending: Vec<Vec<u8>>,
}

impl OggOpusWriter {
    /// Creates a new mono 48 kHz Ogg Opus writer and writes the mandatory
    /// `OpusHead` and `OpusTags` header pages.
    pub fn new(serial: u32) -> Self {
        let mut writer = Self {
            out: Vec::with_capacity(4096),
            serial,
            sequence: 0,
            granule: u64::from(PRE_SKIP),
            pending: Vec::with_capacity(PACKETS_PER_PAGE),
        };
        // Page 0 (BOS): OpusHead (19 bytes, RFC 7845 §5.1).
        let mut head = Vec::with_capacity(19);
        head.extend_from_slice(b"OpusHead");
        head.push(1); // version
        head.push(1); // channel count (mono)
        head.extend_from_slice(&PRE_SKIP.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes()); // input sample rate
        head.extend_from_slice(&0i16.to_le_bytes()); // output gain
        head.push(0); // channel mapping family 0 (mono/stereo)
        writer.write_page(&[head.as_slice()], 0, 0x02);

        // Page 1: OpusTags (RFC 7845 §5.2).
        let vendor = b"Yapfast";
        let mut tags = Vec::with_capacity(16 + vendor.len());
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor);
        tags.extend_from_slice(&0u32.to_le_bytes()); // 0 user comments
        writer.write_page(&[tags.as_slice()], 0, 0x00);

        writer
    }

    /// Appends one encoded 20 ms Opus packet.
    pub fn push_packet(&mut self, packet: &[u8]) {
        if packet.is_empty() {
            return;
        }
        self.pending.push(packet.to_vec());
        if self.pending.len() >= PACKETS_PER_PAGE {
            self.flush(false);
        }
    }

    /// Finalizes the Ogg stream with an EOS page and returns the complete bytes.
    pub fn finish(mut self) -> Vec<u8> {
        self.flush(true);
        self.out
    }

    fn flush(&mut self, eos: bool) {
        if self.pending.is_empty() {
            if eos {
                self.write_page(&[], self.granule, 0x04);
            }
            return;
        }
        self.granule += self.pending.len() as u64 * FRAME_SAMPLES;
        let packets: Vec<Vec<u8>> = std::mem::take(&mut self.pending);
        let slices: Vec<&[u8]> = packets.iter().map(Vec::as_slice).collect();
        self.write_page(&slices, self.granule, if eos { 0x04 } else { 0x00 });
    }

    fn write_page(&mut self, packets: &[&[u8]], granule: u64, header_type: u8) {
        let mut lacing = Vec::new();
        for packet in packets {
            let mut remaining = packet.len();
            while remaining >= 255 {
                lacing.push(255u8);
                remaining -= 255;
            }
            lacing.push(remaining as u8);
        }
        let body_len: usize = packets.iter().map(|p| p.len()).sum();
        let page_start = self.out.len();
        self.out.reserve(27 + lacing.len() + body_len);

        self.out.extend_from_slice(b"OggS");
        self.out.push(0); // stream structure version
        self.out.push(header_type);
        self.out.extend_from_slice(&granule.to_le_bytes());
        self.out.extend_from_slice(&self.serial.to_le_bytes());
        self.out.extend_from_slice(&self.sequence.to_le_bytes());
        let crc_at = self.out.len();
        self.out.extend_from_slice(&0u32.to_le_bytes());
        self.out.push(lacing.len() as u8);
        self.out.extend_from_slice(&lacing);
        for packet in packets {
            self.out.extend_from_slice(packet);
        }

        let crc = ogg_crc(&self.out[page_start..]);
        self.out[crc_at..crc_at + 4].copy_from_slice(&crc.to_le_bytes());
        self.sequence = self.sequence.wrapping_add(1);
    }
}

/// Standard Ogg CRC-32 (polynomial 0x04C11DB7, MSB-first, no final XOR).
fn ogg_crc(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            if crc & 0x8000_0000 != 0 {
                crc = (crc << 1) ^ 0x04c1_1db7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Downsamples per-frame amplitude peaks (`0..=255`) into at most `max_points`
/// bars for Discord's voice message waveform field.
pub fn downsample_waveform(peaks: &[u8], max_points: usize) -> Vec<u8> {
    if peaks.is_empty() || max_points == 0 {
        return Vec::new();
    }
    if peaks.len() <= max_points {
        return peaks.to_vec();
    }
    let mut out = Vec::with_capacity(max_points);
    for bucket in 0..max_points {
        let start = bucket * peaks.len() / max_points;
        let end = ((bucket + 1) * peaks.len() / max_points).max(start + 1);
        let sum: u32 = peaks[start..end.min(peaks.len())]
            .iter()
            .map(|&v| u32::from(v))
            .sum();
        let count = (end.min(peaks.len()) - start).max(1) as u32;
        out.push((sum / count) as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ogg_opus_writer_produces_valid_headers_crc_and_eos() {
        let mut writer = OggOpusWriter::new(0x1234_5678);
        writer.push_packet(&[0xf8, 0xff, 0xfe]);
        writer.push_packet(&[0xf8, 0xff, 0xfe]);
        let bytes = writer.finish();

        // Starts with OggS BOS page containing OpusHead.
        assert_eq!(&bytes[0..4], b"OggS");
        assert_eq!(bytes[5], 0x02);
        assert!(bytes.windows(8).any(|w| w == b"OpusHead"));
        assert!(bytes.windows(8).any(|w| w == b"OpusTags"));

        // Walk all pages, verify sequence numbers and CRC-32, and check EOS on last.
        let mut pos = 0;
        let mut pages = 0u32;
        let mut saw_eos = false;
        while pos < bytes.len() {
            assert_eq!(&bytes[pos..pos + 4], b"OggS");
            let flags = bytes[pos + 5];
            let seq = u32::from_le_bytes(bytes[pos + 18..pos + 22].try_into().unwrap());
            assert_eq!(seq, pages);
            let stored_crc = u32::from_le_bytes(bytes[pos + 22..pos + 26].try_into().unwrap());
            let segments = usize::from(bytes[pos + 26]);
            let body_len: usize = bytes[pos + 27..pos + 27 + segments]
                .iter()
                .map(|&s| usize::from(s))
                .sum();
            let page_end = pos + 27 + segments + body_len;
            let mut copy = bytes[pos..page_end].to_vec();
            copy[22..26].fill(0);
            assert_eq!(ogg_crc(&copy), stored_crc, "page {pages} CRC mismatch");
            if flags & 0x04 != 0 {
                saw_eos = true;
            }
            pos = page_end;
            pages += 1;
        }
        assert_eq!(pages, 3);
        assert!(saw_eos);
    }

    #[test]
    fn downsamples_waveform_to_cap() {
        let peaks: Vec<u8> = (0..512).map(|i| (i % 256) as u8).collect();
        let down = downsample_waveform(&peaks, 256);
        assert_eq!(down.len(), 256);
        assert_eq!(downsample_waveform(&[10, 20, 30], 256), vec![10, 20, 30]);
    }
}
