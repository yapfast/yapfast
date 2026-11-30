//! How loud each person sounds in calls, and their stream's sound, on
//! Yapfast's own volume slider's scale: 0 to 400 percent, 100 as they come.
//! Setting needs `voice.control`, reading `voice.read`. The camera and the
//! screen share are here too, with `voice.control`.

use serde::Deserialize;
use serde_json::json;

use crate::Result;
use crate::call::{self, method};

/// Sets how loud `person` sounds, or their stream with `stream`.
pub fn set(person: &str, stream: bool, percent: u16) -> Result<()> {
    call::ok(
        method::VOICE_SET_PERSON_VOLUME,
        json!({ "person": person, "stream": stream, "percent": percent }),
    )
    .map(|_| ())
}

/// How loud someone sounds now, and whether this account muted them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Volume {
    pub percent: u16,
    #[serde(default)]
    pub muted: bool,
}

pub fn get(person: &str, stream: bool) -> Result<Volume> {
    call::call(
        method::VOICE_PERSON_VOLUME,
        json!({ "person": person, "stream": stream }),
    )
}

/// This account's camera on or off in its call (`voice.set_camera`).
pub fn set_camera(on: bool) -> Result<()> {
    call::ok(method::VOICE_SET_CAMERA, json!({ "on": on })).map(|_| ())
}

/// Shares the screen or window picked last (`voice.go_live`), with its sound
/// chosen last: `resolution`
/// `480`, `720`, `1080`, `1440` or `source`, `fps` 1 to 120, each `None` the
/// person's last.
pub fn go_live(resolution: Option<&str>, fps: Option<u32>) -> Result<()> {
    go_live_with(resolution, fps, None, None)
}

/// What [`go_live_with`] shares: a `kind` (`screen`, `window`, `camera`)
/// and which, by the id Go Live's menu lists it with or a name its title or
/// program holds.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ShareSource<'a> {
    pub kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<&'a str>,
}

/// [`go_live`] with what to share and its sound (`all`, `off`, or `window`
/// with a window source); `None` keeps the person's last.
pub fn go_live_with(
    resolution: Option<&str>,
    fps: Option<u32>,
    source: Option<&ShareSource<'_>>,
    audio: Option<&str>,
) -> Result<()> {
    call::ok(
        method::VOICE_GO_LIVE,
        json!({ "resolution": resolution, "fps": fps, "source": source, "audio": audio }),
    )
    .map(|_| ())
}

/// Stops sharing (`voice.stop_live`).
pub fn stop_live() -> Result<()> {
    call::ok(method::VOICE_STOP_LIVE, json!({})).map(|_| ())
}

/// `voice.hide_video`, with `voice.control`: other people's cameras stop
/// showing in the call, everyone's with `all`, else those of `people` by id;
/// `hide_video(false, &[])` shows them again.
pub fn hide_video(all: bool, people: &[&str]) -> Result<()> {
    call::ok(
        method::VOICE_HIDE_VIDEO,
        json!({ "all": all, "people": people }),
    )
    .map(|_| ())
}
