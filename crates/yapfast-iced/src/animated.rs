//! A moving picture drawn one to one ([`Animated`]): on each of the
//! window's redraws while it's in view, the frame of the core's picture
//! that has fallen due, decoded by its [`Player`].

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use iced::{
    Element, Length, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget,
        image::Handle,
        layout, mouse, renderer,
        widget::{Tree, tree},
    },
    window,
};
use yapfast_core::chat::Picture as CorePicture;

use crate::{
    paint,
    pictures::{MediaLook, Player},
    widgets::{Renderer, draw_picture},
};

/// The most memory one moving picture's cached frames may take, at the
/// window's pixels: 16 MiB.
const MAX_FRAME_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// The most memory the cached frames of every moving picture playing may
/// take together, in every window and picker: 32 MiB. One that doesn't fit
/// in what is left decodes each frame as it falls due.
const SHARED_FRAME_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Bytes of [`SHARED_FRAME_CACHE_BYTES`] held by players' caches.
#[cfg(not(test))]
fn frame_cache_held() -> &'static AtomicUsize {
    static HELD: AtomicUsize = AtomicUsize::new(0);
    &HELD
}

/// Tests run side by side in one process, so each thread counts its own.
#[cfg(test)]
fn frame_cache_held() -> &'static AtomicUsize {
    thread_local! {
        static HELD: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    }
    HELD.with(|held| *held)
}

/// A player's share of the frame cache, given back when it drops.
struct Reserved {
    held: &'static AtomicUsize,
    bytes: usize,
}

impl Reserved {
    /// `bytes` of the shared frame cache, when that many are left.
    fn take(bytes: usize) -> Option<Self> {
        Self::take_from(frame_cache_held(), bytes, SHARED_FRAME_CACHE_BYTES)
    }

    /// `bytes` added to `held` when the sum stays within `limit`.
    fn take_from(held: &'static AtomicUsize, bytes: usize, limit: usize) -> Option<Self> {
        held.try_update(Ordering::Relaxed, Ordering::Relaxed, |now| {
            now.checked_add(bytes).filter(|&sum| sum <= limit)
        })
        .ok()
        .map(|_| Self { held, bytes })
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        self.held.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// A moving picture on screen: its decoder and the frame showing, with
/// frames cached once decoded when they fit in its own memory limit and in
/// what is left of the shared one.
pub struct Playing {
    player: Player,
    frame: Option<Handle>,
    cached_frames: Vec<Handle>,
    cached_all: bool,
    /// Its share of the shared cache, while it may cache.
    reserved: Option<Reserved>,
    /// The look and window pixels its frames are made for, which cached
    /// frames keep.
    made_for: (MediaLook, u32, u32),
}

/// A moving picture by its core picture and the size it's drawn at.
pub type PlayKey = (usize, u32, u32);

/// Limit simultaneous preview decodes without skipping animation frames.
/// Carry the oldest outstanding deadline to the next redraw so a busy
/// first row cannot continually displace tiles lower down.
#[derive(Default)]
struct PreviewWork {
    redraw: Option<Instant>,
    spent: Duration,
    // After a full viewport jump, most new tiles will soon leave again.
    jumped: bool,
    moving: bool,
    priority: Option<Instant>,
    waiting: Option<Instant>,
}

impl PreviewWork {
    fn admit(&mut self, now: Instant, due: Instant) -> bool {
        if self.redraw != Some(now) {
            self.redraw = Some(now);
            self.spent = Duration::ZERO;
            self.moving = std::mem::take(&mut self.jumped);
            self.priority = self.waiting.take();
        }
        if self.moving
            || self.spent >= Duration::from_micros(1500)
            || self.priority.is_some_and(|first| due > first)
        {
            self.waiting = Some(self.waiting.map_or(due, |first| first.min(due)));
            return false;
        }
        true
    }
}

/// Moving pictures playing, one player for each picture and size however
/// many places show it, and those the view being built shows: the others'
/// players go as each view ends.
#[derive(Default)]
pub struct Players {
    playing: RefCell<HashMap<PlayKey, Playing>>,
    shown: RefCell<HashSet<PlayKey>>,
    // All picker tiles get the same redraw timestamp, even when the view
    // is rebuilt between input and paint.
    preview_work: RefCell<PreviewWork>,
    /// Shown by what was built after its view ended: `responsive` content,
    /// built as it's laid out, and other windows. The next view can't see
    /// them coming, so it keeps their players, and the one after lets go
    /// of those that weren't built again.
    late: RefCell<HashSet<PlayKey>>,
    /// Whether a view is being built.
    building: Cell<bool>,
}

impl Players {
    /// A view begins: what it shows is noted afresh.
    pub fn begin(&self) {
        *self.shown.borrow_mut() = self.late.take();
        self.building.set(true);
    }

    /// `picture` playing in the view being built, drawn at `at` within a
    /// layout of `size`. Its player starts on the first redraw that finds
    /// it in view.
    pub fn animated(
        &self,
        picture: &Arc<CorePicture>,
        size: Size,
        at: Rectangle,
        cover: bool,
        media: MediaLook,
    ) -> Animated<'_> {
        let animated = Animated::new(picture.clone(), size, at, cover, media, self);
        let shown = if self.building.get() {
            &self.shown
        } else {
            &self.late
        };
        shown.borrow_mut().insert(animated.key());
        animated
    }

    /// A view was built: the players of what it didn't show go.
    pub fn end(&self) {
        self.building.set(false);
        let shown = self.shown.borrow();
        self.playing
            .borrow_mut()
            .retain(|key, _| shown.contains(key));
    }

    /// Limit uncached animation work for this redraw and the next input
    /// pass. The picker can rebuild between input and paint.
    pub fn jumped(&self) {
        let mut work = self.preview_work.borrow_mut();
        work.jumped = true;
        work.moving = true;
    }

    /// Every player goes.
    pub fn clear(&self) {
        *self.preview_work.borrow_mut() = PreviewWork::default();
        self.playing.borrow_mut().clear();
        self.shown.borrow_mut().clear();
        self.late.borrow_mut().clear();
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.playing.borrow().is_empty()
    }

    /// The pictures and sizes playing.
    #[cfg(test)]
    pub fn keys(&self) -> Vec<PlayKey> {
        self.playing.borrow().keys().copied().collect()
    }

    /// The frame `key`'s player is at.
    #[cfg(test)]
    pub fn index(&self, key: &PlayKey) -> Option<usize> {
        self.playing.borrow().get(key).map(|p| p.player.index())
    }

    /// Whether all frames are cached for `key`.
    #[cfg(test)]
    pub fn is_cached(&self, key: &PlayKey) -> bool {
        self.playing.borrow().get(key).is_some_and(|p| p.cached_all)
    }
}

/// A moving picture: on each of the window's redraws while it's in view, it
/// shows the frame that has fallen due (fitted to the size it's drawn at)
/// and asks for a redraw when the next will. Every moving picture asks the
/// same window, so frames due together cost one repaint.
pub struct Animated<'a> {
    picture: Arc<CorePicture>,
    size: Size,
    at: Rectangle,
    cover: bool,
    radius: [f32; 4],
    opacity: f32,
    on_hover: bool,
    preview: bool,
    paused: bool,
    /// What shows until the first frame.
    still: Option<Handle>,
    media: MediaLook,
    players: &'a Players,
}

impl<'a> Animated<'a> {
    pub fn new(
        picture: Arc<CorePicture>,
        size: Size,
        at: Rectangle,
        cover: bool,
        media: MediaLook,
        players: &'a Players,
    ) -> Self {
        Self {
            picture,
            size,
            at,
            cover,
            radius: [0.0; 4],
            opacity: 1.0,
            on_hover: false,
            preview: false,
            paused: false,
            still: None,
            media,
            players,
        }
    }

    pub fn key(&self) -> PlayKey {
        (
            Arc::as_ptr(&self.picture) as usize,
            self.at.width as u32,
            self.at.height as u32,
        )
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = [radius; 4];
        self
    }

    pub fn radius_each(mut self, radius: [f32; 4]) -> Self {
        self.radius = radius;
        self
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// Plays only while the pointer is over it, showing its still
    /// otherwise.
    pub fn on_hover(mut self, on: bool) -> Self {
        self.on_hover = on;
        self
    }

    /// Holds the still frame and schedules no redraws while `paused` is
    /// true, keeping any already-decoded frames warm until playback resumes.
    pub fn paused(mut self, paused: bool) -> Self {
        self.paused = paused;
        self
    }

    /// Whether it plays now, laid out at `origin`: always, or for one
    /// that plays on hover, while `cursor` is over it in `viewport`.
    fn active(&self, origin: Point, viewport: &Rectangle, cursor: mouse::Cursor) -> bool {
        !self.paused
            && (!self.on_hover
                || (cursor.is_over(*viewport)
                    && cursor.is_over(self.at + Vector::new(origin.x, origin.y))))
    }

    pub fn preview(mut self, preview: bool) -> Self {
        self.preview = preview;
        self
    }

    pub fn still(mut self, still: Option<Handle>) -> Self {
        self.still = still;
        self
    }
}

#[derive(Default)]
struct Hovered(bool);

impl<M> Widget<M, Theme, Renderer> for Animated<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Hovered>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Hovered::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            Length::Fixed(self.size.width),
            Length::Fixed(self.size.height),
        )
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(self.size)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if self.on_hover
            && matches!(
                event,
                iced::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
            )
        {
            let hovered = tree.state.downcast_mut::<Hovered>();
            let active = self.active(layout.position(), viewport, cursor);
            if hovered.0 != active {
                hovered.0 = active;
                shell.request_redraw();
            }
        }
        if let iced::Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(due) =
                crate::piece::Moving::redraw(self, layout.position(), viewport, cursor, *now)
        {
            shell.request_redraw_at(due);
        }
        if self.on_hover
            && matches!(
                event,
                iced::Event::Window(window::Event::RedrawRequested(_))
            )
        {
            tree.state.downcast_mut::<Hovered>().0 =
                self.active(layout.position(), viewport, cursor);
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        crate::piece::Moving::draw(self, renderer, layout.position(), viewport, cursor);
    }
}

/// In a piece of text, over a custom emoji's span.
impl crate::piece::Moving for Animated<'_> {
    fn hovered(&self, at: Point, viewport: &Rectangle, cursor: mouse::Cursor) -> bool {
        self.on_hover && self.active(at, viewport, cursor)
    }

    fn redraw(
        &self,
        at: Point,
        viewport: &Rectangle,
        cursor: mouse::Cursor,
        now: Instant,
    ) -> Option<Instant> {
        if self.active(at, viewport, cursor) {
            self.step(at, viewport, now)
        } else {
            None
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        at: Point,
        viewport: &Rectangle,
        cursor: mouse::Cursor,
    ) {
        self.paint(renderer, at, self.active(at, viewport, cursor));
    }
}

impl Animated<'_> {
    /// A redraw at `now`, laid out at `origin`: the frame that fell due is
    /// made, and when the next falls due is said. One out of `viewport`
    /// makes nothing and asks for nothing.
    fn step(&self, origin: Point, viewport: &Rectangle, now: Instant) -> Option<Instant> {
        self.step_at_scale(origin, viewport, now, crate::widgets::pixel_scale())
    }

    fn step_at_scale(
        &self,
        origin: Point,
        viewport: &Rectangle,
        now: Instant,
        scale: f32,
    ) -> Option<Instant> {
        // Rows built in the margin around the viewport don't play.
        let bounds = self.at + Vector::new(origin.x, origin.y);
        if !bounds.intersects(viewport) {
            return None;
        }
        let key = self.key();
        // At the window's pixels, so the renderer copies it in unstretched.
        let (to_width, to_height) = (
            crate::pictures::window_pixels(self.at.width as u32, scale),
            crate::pictures::window_pixels(self.at.height as u32, scale),
        );
        let made_for = (self.media, to_width, to_height);
        let total_frames = self
            .picture
            .animation
            .as_ref()
            .map_or(0, |animation| animation.delays.len());
        let mut playing = self.players.playing.borrow_mut();
        // Cached frames have the look and scale they were made at: a theme
        // or scale changed since starts the picture again.
        if playing
            .get(&key)
            .is_some_and(|entry| entry.made_for != made_for)
        {
            playing.remove(&key);
        }
        let entry = match playing.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let (player, first) = if self.preview && total_frames > 1 {
                    let pixels = crate::pictures::themed_native(&self.picture, self.media);
                    let from = (self.picture.width, self.picture.height);
                    let to = (to_width, to_height);
                    let handle = if from != to {
                        Handle::from_rgba(
                            to_width,
                            to_height,
                            paint::fitted(&pixels, from, to, self.cover),
                        )
                    } else if let std::borrow::Cow::Owned(pixels) = pixels {
                        Handle::from_rgba(to_width, to_height, pixels)
                    } else {
                        crate::pictures::shared(&self.picture)
                    };
                    (Player::preview(&self.picture, now)?, Some(handle))
                } else {
                    (Player::new(&self.picture, now)?, None)
                };
                let frame_bytes = (to_width as usize) * (to_height as usize) * 4;
                let total_bytes = total_frames.saturating_mul(frame_bytes);
                let reserved = (total_frames > 1 && total_bytes <= MAX_FRAME_CACHE_BYTES)
                    .then(|| Reserved::take(total_bytes))
                    .flatten();
                entry.insert(Playing {
                    player,
                    cached_frames: if reserved.is_some() {
                        first.iter().cloned().collect()
                    } else {
                        Vec::new()
                    },
                    frame: first,
                    cached_all: false,
                    reserved,
                    made_for,
                })
            }
        };
        if let Some(due) = entry.player.due()
            && due <= now + Duration::from_millis(4)
        {
            // Show the current frame while waiting. First frames, cached
            // frames and animations outside the picker never wait.
            let work = if self.preview && !entry.cached_all && entry.frame.is_some() {
                let mut work = self.players.preview_work.borrow_mut();
                if !work.admit(now, due) {
                    // A jump leaves the thumbnail in place. Retry on the next
                    // frame even if the scroll stops without another event.
                    let delay = if work.moving { 16 } else { 1 };
                    return Some(now + Duration::from_millis(delay));
                }
                Some(Instant::now())
            } else {
                None
            };
            if entry.cached_all {
                if let Some(idx) = entry.player.advance(due.max(now))
                    && let Some(cached) = entry.cached_frames.get(idx)
                {
                    entry.frame = Some(cached.clone());
                }
            } else if let Some(mut rgba) = entry.player.next(due.max(now)) {
                crate::pictures::apply_frame_media(
                    self.media,
                    &mut rgba,
                    self.picture.width,
                    self.picture.height,
                );
                paint::to_native(&mut rgba);
                let (width, height) = (self.picture.width, self.picture.height);
                let handle = if (width, height) == (to_width, to_height) {
                    Handle::from_rgba(width, height, rgba)
                } else {
                    // Fitted to the size drawn, so it's copied in one to one.
                    let fitted =
                        paint::fitted(&rgba, (width, height), (to_width, to_height), self.cover);
                    Handle::from_rgba(to_width, to_height, fitted)
                };
                if entry.reserved.is_some() {
                    entry.cached_frames.push(handle.clone());
                    // A file with fewer frames than delays started over
                    // before the cache was full: its frames wouldn't line up.
                    if entry.player.index() != entry.cached_frames.len() {
                        entry.reserved = None;
                        entry.cached_frames = Vec::new();
                    } else if entry.cached_frames.len() >= total_frames {
                        entry.cached_all = true;
                        entry.player.drop_frames();
                    }
                }
                entry.frame = Some(handle);
            }
            if let Some(started) = work {
                self.players.preview_work.borrow_mut().spent += started.elapsed();
            }
        }
        entry.player.due()
    }

    /// The frame showing, or the still until there is one, laid out at
    /// `origin`.
    fn paint(&self, renderer: &mut Renderer, origin: Point, active: bool) {
        let bounds = self.at + Vector::new(origin.x, origin.y);
        let playing = self.players.playing.borrow();
        let frame = if active {
            playing
                .get(&self.key())
                .and_then(|entry| entry.frame.as_ref())
        } else {
            None
        }
        .or(self.still.as_ref());
        if let Some(frame) = frame {
            draw_picture(renderer, frame, bounds, self.radius, self.opacity);
        }
    }
}

impl<'a, M: 'a> From<Animated<'a>> for Element<'a, M> {
    fn from(animated: Animated<'a>) -> Self {
        Element::new(animated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumping_limits_preview_work_only_until_motion_stops() {
        let players = Players::default();
        let now = Instant::now();
        assert!(players.preview_work.borrow_mut().admit(now, now));
        players.jumped();
        let mut work = players.preview_work.borrow_mut();
        assert!(!work.admit(now, now));
        let next = now + Duration::from_millis(16);
        assert!(!work.admit(next, now));
        let idle = next + Duration::from_millis(16);
        assert!(work.admit(idle, now));
    }

    #[test]
    fn picker_decode_budget_prioritizes_waiting_tiles_and_recovers_when_they_leave() {
        let mut work = PreviewWork::default();
        let now = Instant::now();
        let next = now + Duration::from_millis(16);
        assert!(work.admit(now, now));
        work.spent = Duration::from_millis(2);
        assert!(!work.admit(now, now));
        assert!(!work.admit(next, next));
        assert!(work.admit(next, now));
        // If the tile due at next has left, a newer tile still gets a turn.
        let later = next + Duration::from_millis(16);
        assert!(!work.admit(later, later));
        assert!(work.admit(later + Duration::from_millis(16), later));
    }

    #[test]
    fn picker_replaces_the_displayed_frame_when_the_window_changes_scale() {
        let picture = Arc::new(
            yapfast_core::chat::decode_picture(
                include_bytes!("../../../testing/fixtures/gifs/hello.gif"),
                64,
                64,
            )
            .unwrap(),
        );
        let players = Players::default();
        let size = Size::new(96., 96.);
        let at = Rectangle::with_size(size);
        let tile = players
            .animated(&picture, size, at, false, MediaLook::default())
            .preview(true);
        let now = Instant::now();
        for (scale, side) in [(1., 96), (1.25, 120), (1.5, 144), (1., 96)] {
            tile.step_at_scale(Point::ORIGIN, &at, now, scale).unwrap();
            let mut playing = players.playing.borrow_mut();
            let entry = playing.get_mut(&tile.key()).unwrap();
            let Some(Handle::Rgba { width, height, .. }) = &entry.frame else {
                panic!("missing preview")
            };
            assert_eq!((*width, *height), (side, side));
            // Even a single displayed frame must follow the next scale change.
            entry.cached_frames.clear();
            entry.reserved = None;
        }
    }

    #[test]
    fn picker_preview_matches_animation_timing_and_releases_its_cache() {
        let picture = Arc::new(
            yapfast_core::chat::decode_picture(
                include_bytes!("../../../testing/fixtures/gifs/hello.gif"),
                64,
                64,
            )
            .unwrap(),
        );
        let mut normal = Player::new(&picture, Instant::now()).unwrap();
        let mut now = normal.due().unwrap();
        let mut preview = Player::preview(&picture, now).unwrap();
        let _ = normal.next(now).unwrap();
        assert_eq!(preview.due(), normal.due());
        for _ in 1..picture.animation.as_ref().unwrap().delays.len() {
            now = normal.due().unwrap();
            assert_eq!(normal.next(now), preview.next(now));
            assert_eq!(preview.due(), normal.due());
        }
        let players = Players::default();
        let size = Size::new(96., 96.);
        let at = Rectangle::with_size(size);
        // Built within its view, as the picker's tiles are.
        players.begin();
        let tile = players
            .animated(&picture, size, at, false, MediaLook::default())
            .preview(true);
        players.end();
        let held = frame_cache_held().load(Ordering::Relaxed);
        for _ in 0..picture.animation.as_ref().unwrap().delays.len() {
            now = tile.step(Point::ORIGIN, &at, now).unwrap();
        }
        assert!(players.is_cached(&tile.key()));
        players.begin();
        players.end();
        assert!(players.is_empty());
        assert_eq!(frame_cache_held().load(Ordering::Relaxed), held);
    }

    #[test]
    fn animation_on_hover_only_schedules_frames_under_the_pointer() {
        use crate::piece::Moving;

        let gif = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testing/fixtures/gifs/hello.gif"
        );
        let picture = Arc::new(
            yapfast_core::chat::decode_picture_at(std::path::Path::new(gif), 64, 64)
                .expect("decoded"),
        );
        let players = Players::default();
        let size = Size::new(64.0, 64.0);
        let animated = players
            .animated(
                &picture,
                size,
                Rectangle::with_size(size),
                false,
                MediaLook::default(),
            )
            .on_hover(true);
        let at = Point::new(10.0, 10.0);
        let viewport = Rectangle::with_size(Size::new(50.0, 50.0));
        let now = Instant::now();

        let clipped = mouse::Cursor::Available(Point::new(60.0, 60.0));
        assert!(animated.redraw(at, &viewport, clipped, now).is_none());
        assert!(players.is_empty());
        let inside = mouse::Cursor::Available(Point::new(20.0, 20.0));
        assert!(animated.redraw(at, &viewport, inside, now).is_some());
        assert!(!players.is_empty());
        assert!(
            animated
                .redraw(at, &viewport, mouse::Cursor::Unavailable, now)
                .is_none()
        );
    }

    #[test]
    fn animation_caches_frames_after_first_loop() {
        let gif = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testing/fixtures/gifs/hello.gif"
        );
        let picture = Arc::new(
            yapfast_core::chat::decode_picture_at(std::path::Path::new(gif), 64, 64)
                .expect("decoded"),
        );
        let total = picture.animation.as_ref().unwrap().delays.len();
        let players = Players::default();
        let size = Size::new(64.0, 64.0);
        let at = Rectangle::with_size(size);
        let animated = players.animated(&picture, size, at, false, MediaLook::default());
        let key = animated.key();
        let viewport = Rectangle::new(Point::ORIGIN, Size::new(500.0, 500.0));
        let mut now = Instant::now();

        // During the first loop, frames are being decoded and cached
        for _ in 0..total {
            assert!(!players.is_cached(&key));
            let due = animated.step(Point::ORIGIN, &viewport, now).expect("due");
            now = now.max(due);
        }

        // After completing the first loop, all frames are cached
        assert!(players.is_cached(&key));

        // Subsequent steps succeed using cached frames with dropped iterator
        let _due = animated.step(Point::ORIGIN, &viewport, now).expect("due");
        assert!(players.is_cached(&key));
    }

    #[test]
    fn a_picture_out_of_view_waits_where_it_was_and_goes_on_when_it_shows() {
        let gif = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testing/fixtures/gifs/hello.gif"
        );
        let picture = Arc::new(
            yapfast_core::chat::decode_picture_at(std::path::Path::new(gif), 64, 64)
                .expect("decoded"),
        );
        let players = Players::default();
        let size = Size::new(64.0, 64.0);
        let at = Rectangle::with_size(size);
        let animated = players.animated(&picture, size, at, false, MediaLook::default());
        let key = animated.key();
        let viewport = Rectangle::new(Point::ORIGIN, Size::new(500.0, 500.0));
        let mut now = Instant::now();
        for _ in 0..3 {
            let due = animated.step(Point::ORIGIN, &viewport, now).expect("due");
            now = now.max(due);
        }
        let waiting = players.index(&key).expect("it plays");
        assert!(waiting >= 2, "it has played a few frames");
        // Its row is built just beyond the view: nothing is due while it
        // isn't shown, however long that is, and its player stays.
        let beyond = Point::new(0.0, -200.0);
        for _ in 0..20 {
            now += Duration::from_millis(500);
            assert!(animated.step(beyond, &viewport, now).is_none());
        }
        assert_eq!(players.index(&key), Some(waiting), "paused, not reset");
        // Shown again, it goes on from the frame it was at.
        let due = animated.step(Point::ORIGIN, &viewport, now).expect("due");
        assert!(due >= now);
        assert!(
            players.index(&key).is_some_and(|index| index >= waiting),
            "from frame {waiting}, not from the start"
        );
    }

    #[test]
    fn the_shared_limit_holds_across_players() {
        static HELD: AtomicUsize = AtomicUsize::new(0);
        let first = Reserved::take_from(&HELD, 20, 32).expect("fits");
        assert!(
            Reserved::take_from(&HELD, 20, 32).is_none(),
            "over the limit"
        );
        let second = Reserved::take_from(&HELD, 12, 32).expect("what is left fits");
        assert_eq!(HELD.load(Ordering::Relaxed), 32);
        drop(first);
        assert_eq!(HELD.load(Ordering::Relaxed), 12, "given back as it goes");
        assert!(
            Reserved::take_from(&HELD, usize::MAX, usize::MAX).is_none(),
            "a sum past usize doesn't fit"
        );
        drop(second);
        assert_eq!(HELD.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_player_past_the_shared_limit_plays_without_caching() {
        let gif = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testing/fixtures/gifs/hello.gif"
        );
        let picture = Arc::new(
            yapfast_core::chat::decode_picture_at(std::path::Path::new(gif), 64, 64)
                .expect("decoded"),
        );
        let total = picture.animation.as_ref().unwrap().delays.len();
        let players = Players::default();
        let size = Size::new(64.0, 64.0);
        let at = Rectangle::with_size(size);
        let viewport = Rectangle::new(Point::ORIGIN, Size::new(500.0, 500.0));
        // Other pictures hold all but a little of the shared limit.
        let others = Reserved::take(SHARED_FRAME_CACHE_BYTES - 1024).expect("free");
        let animated = players.animated(&picture, size, at, false, MediaLook::default());
        let key = animated.key();
        let mut now = Instant::now();
        for _ in 0..=total {
            now = now.max(animated.step(Point::ORIGIN, &viewport, now).expect("due"));
        }
        assert!(!players.is_cached(&key), "it decodes each frame as on main");
        assert_eq!(
            frame_cache_held().load(Ordering::Relaxed),
            SHARED_FRAME_CACHE_BYTES - 1024
        );

        // Once they go, a picture starting now caches.
        drop(others);
        players.clear();
        let animated = players.animated(&picture, size, at, false, MediaLook::default());
        for _ in 0..total {
            now = now.max(animated.step(Point::ORIGIN, &viewport, now).expect("due"));
        }
        assert!(players.is_cached(&key));
        players.clear();
        assert_eq!(frame_cache_held().load(Ordering::Relaxed), 0, "given back");
    }

    #[test]
    fn a_new_look_starts_cached_frames_again() {
        let gif = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testing/fixtures/gifs/hello.gif"
        );
        let picture = Arc::new(
            yapfast_core::chat::decode_picture_at(std::path::Path::new(gif), 64, 64)
                .expect("decoded"),
        );
        let total = picture.animation.as_ref().unwrap().delays.len();
        let players = Players::default();
        let size = Size::new(64.0, 64.0);
        let at = Rectangle::with_size(size);
        let viewport = Rectangle::new(Point::ORIGIN, Size::new(500.0, 500.0));
        let animated = players.animated(&picture, size, at, false, MediaLook::default());
        let key = animated.key();
        let mut now = Instant::now();
        for _ in 0..total {
            now = now.max(animated.step(Point::ORIGIN, &viewport, now).expect("due"));
        }
        assert!(players.is_cached(&key));

        // The theme's look changed: the frames kept had the old one.
        let look = MediaLook {
            patterned: false,
            ..MediaLook::default()
        };
        let animated = players.animated(&picture, size, at, false, look);
        animated.step(Point::ORIGIN, &viewport, now).expect("due");
        assert!(!players.is_cached(&key));
    }
}
