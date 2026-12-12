//! The Gateway: one WebSocket per signed-in account, its frames compressed for
//! the length of the connection, and the session that survives a dropped line.
//!
//! The connection is not opened here. [`Socket`] is supplied by the caller,
//! which keeps this crate free of a WebSocket library and lets every test drive
//! a session without a server.

pub mod codec;
pub mod commands;
pub mod connection;
pub mod events;
pub mod session;
pub mod socket;

use std::time::Duration;

use crate::error::Error;
use crate::instance::Endpoints;

pub use codec::{Envelope, Opcode};
pub use commands::Command;
pub use events::{Event, Ready, Resumed};
pub use session::{Session, State};

/// The query a Gateway connection adds to the discovered URL.
///
/// The discovered URL keeps its own query, which is where the instance puts its
/// version; these are appended to it.
pub const CONNECTION_QUERY: &str = "v=1&encoding=json&compress=zstd-stream&stream=1";

/// The discovered Gateway URL, with the connection's query added.
pub fn connect_url(endpoints: &Endpoints) -> Result<String, Error> {
    let url = &endpoints.gateway;
    let separator = if url.query().is_some() { '&' } else { '?' };
    Ok(format!("{url}{separator}{CONNECTION_QUERY}"))
}

/// What a Gateway may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// Bytes of one decompressed frame.
    pub max_frame_bytes: usize,
    /// Frames kept for a resume.
    pub max_resume_frames: usize,
    /// Commands queued for sending.
    pub max_queued_commands: usize,
    /// How long Hello may take, in milliseconds.
    pub timeout_ms: u64,
    /// The most a reconnect waits, in milliseconds.
    pub max_backoff_ms: u64,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            max_frame_bytes: 4 * 1024 * 1024,
            max_resume_frames: 512,
            max_queued_commands: 128,
            timeout_ms: 20_000,
            max_backoff_ms: 60_000,
        }
    }
}

/// One connection's line to the Gateway, as the caller provides it.
pub trait Socket {
    /// Sends one framed message.
    fn send(&mut self, frame: &[u8]) -> Result<(), Error>;
    /// Reads the next framed message, or `None` when the socket closed.
    fn recv(&mut self) -> Result<Option<Vec<u8>>, Error>;
}

/// How a reconnect waits before it tries again.
///
/// The delay doubles with each attempt, is jittered by `jitter` in `0..1`, and
/// never exceeds the bounds' cap, so an instance that is down is not hammered
/// and a hundred clients do not come back at the same instant.
#[must_use]
pub fn backoff(attempt: u32, jitter: f64, bounds: &Bounds) -> Duration {
    let base = 1_000u64.saturating_mul(1 << attempt.min(16));
    let capped = base.min(bounds.max_backoff_ms);
    let jittered = (capped as f64 * (0.5 + jitter.clamp(0.0, 1.0) * 0.5)) as u64;
    Duration::from_millis(jittered.min(bounds.max_backoff_ms).max(1))
}
