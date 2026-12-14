//! Streamer mode: whether it is on and what it covers (`privacy.state`, no
//! capability; the `privacy_change` event tells each change), and the
//! plugin's say in it (`privacy.request`): holding it on needs `ui.modify`,
//! keeping it off needs `privacy.override`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::call::{self, method};

/// Streamer mode as it is, as `privacy.state` answers and `privacy_change`
/// carries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct State {
    pub on: bool,
    /// Why it is on: any of `hand`, `sharing`, `capture_app`, `plugin`.
    #[serde(default)]
    pub why: Vec<String>,
    /// The level a surface takes unless it has its own: 1 Soft, 2 Strong,
    /// 3 Hidden, 4 Redacted.
    #[serde(default)]
    pub level: u8,
    /// Each covered detail's level, by name (`usernames`, `display_names`,
    /// `avatars`, `messages`, `profiles`, `statuses`, `account`, `invites`,
    /// `servers`, `dm_previews`, `notifications`, `plugins`).
    #[serde(default)]
    pub surfaces: BTreeMap<String, u8>,
    #[serde(default)]
    pub sounds_silenced: bool,
    #[serde(default)]
    pub notifications_silenced: bool,
}

#[derive(Serialize)]
struct Request<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

/// Holds streamer mode on (`Some(true)`, with `ui.modify`), keeps it off
/// (`Some(false)`, with `privacy.override`), or takes the plugin's say back
/// (`None`). `reason` shows in Settings as why.
pub fn request(on: Option<bool>, reason: Option<&str>) -> Result<()> {
    call::ok(method::PRIVACY_REQUEST, Request { on, reason }).map(|_| ())
}

/// Streamer mode as it is now.
pub fn state() -> Result<State> {
    let value = call::ok(method::PRIVACY_STATE, serde_json::json!({}))?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}
