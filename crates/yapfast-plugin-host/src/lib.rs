//! The plugin helper's parts, as a library the binary and the tests share.
//!
//! The binary is a thin argument parser in front of [`host::run`] and
//! [`fetch::run`]; the scheduler and the runtime are tested through these
//! modules, with a fake backend in place of QuickJS where the test is about
//! ordering rather than JavaScript.

pub mod backend;
pub mod fetch;
pub mod host;
pub mod logging;
pub mod pipe;
pub mod runtime;
pub mod sandbox;
pub mod scheduler;

/// Lowercase hexadecimal used by the registry and worker protocol.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0xf), 16).unwrap_or('0'));
    }
    out
}
