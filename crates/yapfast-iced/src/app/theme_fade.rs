//! Crossfade from one captured frame while the new theme draws normally.

use std::time::{Duration, Instant};

use iced::{
    Element, Length, Size, Task,
    advanced::image::{self, Renderer as _},
    window,
};

use super::{App, Message};
use crate::ctx::Pref;

const DURATION: Duration = Duration::from_millis(220);
const CAPTURE_TIMEOUT: Duration = Duration::from_millis(120);
// A retained frame is at most 16 MB of RGBA pixels before renderer upload.
const MAX_PIXELS: usize = 4_000_000;

#[derive(Default)]
pub(super) struct Transition {
    pending: Option<Capture>,
    fade: Option<Fade>,
}

#[derive(Clone, Copy)]
struct Capture {
    token: Instant,
    window: window::Id,
    frame: Size,
    scale: f32,
}

struct Fade {
    image: image::Handle,
    started: Instant,
    frame: Size,
    scale: f32,
}

impl Transition {
    pub(super) fn finish_fade(&mut self, started: Instant) {
        if self
            .fade
            .as_ref()
            .is_some_and(|fade| fade.started == started)
        {
            self.fade = None;
        }
    }

    pub(super) fn view(&self) -> Option<Element<'_, Message>> {
        let fade = self.fade.as_ref()?;
        Some(
            crate::widgets::gauge(Duration::from_millis(16), move |renderer, bounds| {
                let remaining = 1.0 - fade.started.elapsed().as_secs_f32() / DURATION.as_secs_f32();
                if remaining > 0.0 {
                    renderer.draw_image(
                        image::Image::from(&fade.image).opacity(remaining * remaining),
                        bounds,
                        bounds,
                    );
                }
            })
            .height(Length::Fill)
            .into(),
        )
    }
}

impl App {
    #[cfg(test)]
    pub(crate) fn finish_headless_theme_capture(&mut self) {
        if let Some(capture) = &self.theme_fade.pending {
            let _ = self.update(Message::ThemeCaptured(capture.token, None));
        }
    }

    fn transition_window(&self) -> Option<window::Id> {
        let frame = self.shell.frame;
        let scale = self.device_scale();
        self.shell.window.filter(|_| {
            frame.width > 0.0
                && frame.height > 0.0
                && frame.width * frame.height * scale * scale <= MAX_PIXELS as f32
                && !self.shell.minimized
                && !self.layout.reduced_motion()
                && !self.protected()
        })
    }

    pub(super) fn capture_theme_transition(&mut self) -> Option<Task<Message>> {
        let window = self.transition_window()?;
        if self.wanted_theme().id == self.theme.id {
            return None;
        }
        if self.theme_fade.pending.is_some() {
            return Some(Task::none());
        }

        // Keep the old palette until iced captures its rendered frame. The
        // timeout still applies the choice if the window cannot be captured.
        let token = Instant::now();
        self.theme_fade.pending = Some(Capture {
            token,
            window,
            frame: self.shell.frame,
            scale: self.device_scale(),
        });
        Some(Task::batch([
            window::screenshot(window).map(move |shot| Message::ThemeCaptured(token, Some(shot))),
            crate::after(CAPTURE_TIMEOUT, Message::ThemeCaptured(token, None)),
        ]))
    }

    pub(super) fn finish_theme_transition(
        &mut self,
        token: Instant,
        screenshot: Option<window::Screenshot>,
    ) -> Task<Message> {
        let Some(capture) = self
            .theme_fade
            .pending
            .filter(|capture| capture.token == token)
        else {
            return Task::none();
        };

        let task = self.changed(Pref::Theme);
        self.theme_applied();
        if let Some(shot) = screenshot
            && self.transition_window() == Some(capture.window)
            && self.shell.frame == capture.frame
            && self.device_scale() == capture.scale
            && shot.size.width > 0
            && shot.size.height > 0
            && u64::from(shot.size.width) * u64::from(shot.size.height) <= MAX_PIXELS as u64
            && shot.rgba.len() == shot.size.width as usize * shot.size.height as usize * 4
        {
            let started = Instant::now();
            self.theme_fade.fade = Some(Fade {
                image: image::Handle::from_rgba(
                    shot.size.width,
                    shot.size.height,
                    native(shot.rgba),
                ),
                started,
                frame: self.shell.frame,
                scale: self.device_scale(),
            });
            return Task::batch([
                task,
                crate::after(DURATION, Message::ThemeFadeFinished(started)),
            ]);
        }
        task
    }

    pub(super) fn check_theme_transition(&mut self) {
        if let Some(fade) = &self.theme_fade.fade
            && (fade.frame != self.shell.frame
                || fade.scale != self.device_scale()
                || self.transition_window().is_none())
        {
            self.theme_fade.fade = None;
        }
    }
}

/// A screenshot's pixels as the renderer takes an `Rgba` handle's: wgpu
/// takes RGBA, but tiny-skia takes its own premultiplied BGRA, which its
/// screenshot gave with red and blue swapped.
fn native(rgba: bytes::Bytes) -> bytes::Bytes {
    if crate::renderer::gpu() {
        return rgba;
    }
    let mut pixels = Vec::from(rgba);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    pixels.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Section, ThemeEvent, appearance_event};

    #[test]
    fn settings_theme_switch_keeps_the_old_frame_until_capture_and_releases_it() {
        let (mut app, _folder) = crate::tests::preview();
        let _ = app.open_settings(Section::Appearance);
        let old_id = app.theme.id.clone();
        let _ = app.update(appearance_event(ThemeEvent::Choose("nord".into())));
        assert_eq!(app.theme.id, old_id);

        let token = app
            .theme_fade
            .pending
            .as_ref()
            .expect("capture requested")
            .token;
        // Red, as tiny-skia's screenshot gives it.
        let screenshot = window::Screenshot::new(vec![255, 0, 0, 255], Size::new(1, 1), 1.0);
        let _ = app.update(Message::ThemeCaptured(token, Some(screenshot)));
        assert_eq!(app.theme.id, "nord");
        let started = app
            .theme_fade
            .fade
            .as_ref()
            .expect("frame retained")
            .started;
        let image::Handle::Rgba { pixels, .. } = &app.theme_fade.fade.as_ref().unwrap().image
        else {
            panic!("the frame's own pixels");
        };
        assert_eq!(&pixels[..], [0, 0, 255, 255], "tiny-skia's BGRA, still red");
        let _ = app.update(Message::ThemeCaptured(token, None));
        assert!(app.theme_fade.fade.is_some(), "late timeout ignored");

        let _ = app.update(Message::ThemeFadeFinished(started));
        assert!(app.theme_fade.fade.is_none());
    }
}
