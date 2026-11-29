//! The picture viewer and the players: how they behave while the plugin runs
//! (`ui.media_options`, with `ui.modify`). What the person opens arrives as
//! the `media_open` event, with `media.read`.

use serde::Serialize;

use crate::Result;
use crate::call::{self, method};

/// Each field left `None` stays as Yapfast has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Options {
    /// The viewer zooms with the wheel and pans with a drag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewer_zoom: Option<bool>,
    /// 0.1 to 5.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_speed: Option<f32>,
    /// 1 to 50.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_zoom: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invert_scroll: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_loop: Option<bool>,
    /// 0.5 to 2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_speed: Option<f32>,
}

/// Sets the plugin's options in place of its last; `Options::default()`
/// takes them back.
pub fn options(options: &Options) -> Result<()> {
    call::ok(method::UI_MEDIA_OPTIONS, options).map(|_| ())
}
