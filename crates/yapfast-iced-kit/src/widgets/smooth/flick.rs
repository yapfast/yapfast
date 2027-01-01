//! Mouse wheel motion based on Slint's `Flickable` and direct touchpad scrolling.
//!
//! A wheel notch moves the list on Flutter's power curve. A notch while
//! one moves adds what was left of it. A wheel spun fast moves farther
//! for each notch. A touchpad event applies its pixel delta immediately, and
//! with kinetic scrolling on, a swipe lifted while moving coasts on.
//!
//! Distances here are how far the list moves its view, down or right
//! positive, from where it starts.

use std::time::{Duration, Instant};

use iced::{Point, Vector};

/// How far a wheel's notch scrolls (Slint's winit backend's).
pub const WHEEL_NOTCH: f32 = 60.0;
/// How long a notch's move takes.
pub const WHEEL_DURATION: Duration = Duration::from_millis(180);
/// Notches a second past which each notch scrolls farther, in proportion.
const ACCELERATION_START: f32 = 12.0;
/// The most a notch scales.
const MOST_ACCELERATION: f32 = 6.0;
/// How long a notch counts towards the wheel's speed: its weight falls by
/// e in this time.
const SPEED_MEMORY: Duration = Duration::from_millis(200);
/// How long after it scrolled a list keeps the wheel from what it holds,
/// while the pointer stays put.
const SCROLL_FILTER: Duration = Duration::from_millis(800);
/// How far, squared, the pointer may move and still count as put.
const FILTER_DISTANCE_SQUARED: f32 = 4.0;
/// How much of the end of a swipe sets its speed at the lift.
const SWIPE_WINDOW: Duration = Duration::from_millis(100);
/// If the fingers were still for longer than this before the lift, the list
/// does not move.
const SWIPE_STALE: Duration = Duration::from_millis(50);
/// The shortest time span used to compute a speed. Events handled in the same
/// batch have nearly equal times.
const SWIPE_SPAN: Duration = Duration::from_millis(10);
/// A fling's speed falls by e in this time, in seconds.
const FLING_DECAY: f32 = 0.325;
/// The slowest swipe that flings, and the speed a fling ends at, in pixels
/// a second.
const FLING_LEAST: f32 = 100.0;
const FLING_END: f32 = 20.0;
/// The fastest a fling starts.
const FLING_MOST: f32 = 8000.0;

thread_local! {
    /// How far the wheel and the touchpad scroll, as a multiple of their
    /// own distance: Settings → Accessibility's Scroll Speed.
    static SCROLL_SPEED: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// Whether a wheel's notch glides, or moves the list at once: Settings
    /// → Accessibility's Smooth scrolling.
    static SMOOTH: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Whether a touchpad swipe coasts on after the lift: Settings →
    /// Accessibility's Kinetic scrolling.
    static KINETIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether motion is reduced: a list's bar thickens at once.
    static REDUCED_MOTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The window's scroll distance multiplier, set on its UI thread.
pub fn set_scroll_speed(multiplier: f32) {
    SCROLL_SPEED.set(multiplier);
}

/// Whether the wheel's notches glide, set on the window's UI thread.
pub fn set_smooth(smooth: bool) {
    SMOOTH.set(smooth);
}

/// Whether touchpad swipes coast, set on the window's UI thread.
pub fn set_kinetic(kinetic: bool) {
    KINETIC.set(kinetic);
}

/// Whether motion is reduced, set on the window's UI thread.
pub fn set_reduced_motion(reduced: bool) {
    REDUCED_MOTION.set(reduced);
}

pub(super) fn reduced_motion() -> bool {
    REDUCED_MOTION.get()
}

/// How far a list is scrolled on one axis, and the farthest it goes
/// (none, or less, when what it holds fits).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub offset: f32,
    pub max: f32,
}

impl Room {
    fn end(self) -> f32 {
        self.max.max(0.0)
    }

    /// Moved by `by`, held to its ends.
    fn moved(self, by: f32) -> f32 {
        (self.offset + by).clamp(0.0, self.end()) - self.offset
    }
}

/// A list's room on both axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rooms {
    pub x: Room,
    pub y: Room,
}

/// One axis's motion: a wheel notch on Flutter's power curve, or a fling.
#[derive(Clone, Copy, Debug)]
struct Glide {
    start: Instant,
    distance: f32,
    traveled: f32,
    duration: Duration,
    fling: bool,
    done: bool,
}

impl Glide {
    /// Covers `distance` in [`WHEEL_DURATION`], fast at first.
    fn wheel(start: Instant, distance: f32) -> Self {
        Self {
            start,
            distance,
            traveled: 0.0,
            duration: WHEEL_DURATION,
            fling: false,
            done: false,
        }
    }

    /// Coasts from `speed` pixels a second, slowing to [`FLING_END`].
    fn fling(start: Instant, speed: f32) -> Self {
        let seconds = FLING_DECAY * (speed.abs() / FLING_END).ln();
        Self {
            distance: (speed - FLING_END.copysign(speed)) * FLING_DECAY,
            duration: Duration::from_secs_f32(seconds),
            fling: true,
            ..Self::wheel(start, 0.0)
        }
    }

    fn sample(&self, elapsed: Duration) -> f32 {
        if elapsed >= self.duration {
            return self.distance;
        }
        if self.fling {
            let gone = |time: Duration| 1.0 - (-time.as_secs_f32() / FLING_DECAY).exp();
            return self.distance * gone(elapsed) / gone(self.duration);
        }
        let t = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        // Android's deceleration rate, ln(0.78) / ln(0.9).
        let rate = 0.78f32.log10() / 0.9f32.log10();
        self.distance * (1.0 - (1.0 - t).powf(rate))
    }

    /// What's left of it at `now`.
    fn remaining(&self, now: Instant) -> f32 {
        self.distance - self.sample(now.saturating_duration_since(self.start))
    }

    /// The move from where it was to `now`, held to the end it goes
    /// towards, which ends it. Applied as a step, not a place, so what
    /// moves the list meanwhile (rows measured above) adds to it.
    fn step(&mut self, now: Instant, room: Room) -> f32 {
        if self.done {
            return 0.0;
        }
        let elapsed = now.saturating_duration_since(self.start);
        let position = self.sample(elapsed);
        let mut by = position - self.traveled;
        self.traveled = position;
        let to = room.offset + by;
        let (limit, past) = if self.distance >= 0.0 {
            (room.end(), to >= room.end())
        } else {
            (0.0, to <= 0.0)
        };
        if past {
            by = limit - room.offset;
        }
        self.done = past || elapsed >= self.duration;
        by
    }
}

/// What a wheel event did: whether the list took it, so it goes no
/// further, and how far it moves the list at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    pub taken: bool,
    pub moved: Vector,
}

impl Outcome {
    const IGNORED: Self = Self {
        taken: false,
        moved: Vector::ZERO,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollKind {
    Wheel,
    Touchpad,
}

/// A list's motion under the wheel and the touchpad (Slint's
/// `FlickableDataInner`), fed the wheel's events and the window's frames.
#[derive(Clone, Debug, Default)]
pub struct Flick {
    /// The moves running, across and down.
    glides: [Option<Glide>; 2],
    /// The touchpad's recent moves, kept while kinetic scrolling is on.
    swipe: Vec<(Instant, Vector)>,
    /// When it last scrolled, where the pointer was, and what moved it.
    last_scroll: Option<(Instant, Point, ScrollKind)>,
    /// When the wheel's last notch came, the recent notches, each weighing
    /// less with time, and the way they turned.
    notches: Option<(Instant, f32, Vector)>,
}

/// Whether `delta` goes along an axis the list can scroll.
fn allowed(delta: Vector, rooms: Rooms) -> bool {
    (delta.y != 0.0 && rooms.y.max > 0.0) || (delta.x != 0.0 && rooms.x.max > 0.0)
}

impl Flick {
    /// Whether it moves on its own, asking for frames.
    pub fn moving(&self) -> bool {
        self.glides.iter().any(Option::is_some)
    }

    /// Stops where it is: a press on it, or the list put somewhere.
    pub fn stop(&mut self) {
        self.glides = [None, None];
    }

    /// Keeps scrolling this list while the pointer stays where it scrolled
    /// recently, even if a smaller scrollable moves under the pointer.
    pub fn intercepts(
        &mut self,
        now: Instant,
        delta: Vector,
        at: Point,
        rooms: Rooms,
        kind: ScrollKind,
    ) -> bool {
        if !allowed(delta, rooms) {
            self.last_scroll = None;
            return false;
        }
        self.last_scroll.is_some_and(|(time, from, previous)| {
            let moved = at - from;
            kind == previous
                && now.saturating_duration_since(time) < SCROLL_FILTER
                && moved.x * moved.x + moved.y * moved.y < FILTER_DISTANCE_SQUARED
        })
    }

    /// Animates a mouse wheel notch, carrying over the distance still
    /// queued; without smooth scrolling, all of it moves the list at once.
    pub fn wheel(&mut self, now: Instant, delta: Vector, at: Point, rooms: Rooms) -> Outcome {
        if !allowed(delta, rooms) {
            return Outcome::IGNORED;
        }
        let mut delta = self.accelerate(now, delta) * SCROLL_SPEED.get();
        let moved = self.frame(now, rooms);
        // A notch stops a fling: only a notch's own glide carries over.
        let queued = |glide: &Option<Glide>| {
            glide
                .filter(|glide| !glide.fling)
                .map_or(0.0, |glide| glide.remaining(now))
        };
        delta.x += queued(&self.glides[0]);
        delta.y += queued(&self.glides[1]);
        if !SMOOTH.get() {
            self.stop();
            self.last_scroll = Some((now, at, ScrollKind::Wheel));
            // `moved` isn't applied yet, so the rooms are as they were.
            let moved = Vector::new(
                rooms.x.moved(moved.x + delta.x),
                rooms.y.moved(moved.y + delta.y),
            );
            return Outcome { taken: true, moved };
        }
        let glide = |distance: f32| (distance != 0.0).then(|| Glide::wheel(now, distance));
        self.glides = [glide(delta.x), glide(delta.y)];
        self.last_scroll = Some((now, at, ScrollKind::Wheel));
        Outcome { taken: true, moved }
    }

    /// Applies this pixel delta and cancels any queued wheel motion.
    pub fn touchpad(&mut self, now: Instant, delta: Vector, at: Point, rooms: Rooms) -> Outcome {
        if !allowed(delta, rooms) {
            return Outcome::IGNORED;
        }
        self.stop();
        self.notches = None;
        self.last_scroll = Some((now, at, ScrollKind::Touchpad));
        let delta = delta * SCROLL_SPEED.get();
        if KINETIC.get() && !REDUCED_MOTION.get() {
            self.swipe
                .retain(|(time, _)| now.saturating_duration_since(*time) <= SWIPE_WINDOW);
            self.swipe.push((now, delta));
        }
        let moved = Vector::new(rooms.x.moved(delta.x), rooms.y.moved(delta.y));
        Outcome { taken: true, moved }
    }

    /// The fingers lifted: flings on if they were still moving, and lets
    /// the next touchpad gesture go to the list's contents first.
    pub fn end_touchpad(&mut self, now: Instant) {
        let swipe = std::mem::take(&mut self.swipe);
        if let (Some((first, _)), Some((last, _))) = (swipe.first(), swipe.last()) {
            let span = last.saturating_duration_since(*first);
            if span >= SWIPE_SPAN && now.saturating_duration_since(*last) <= SWIPE_STALE {
                // The first move was made before the span began.
                let moved = swipe[1..]
                    .iter()
                    .fold(Vector::ZERO, |sum, (_, delta)| sum + *delta);
                let glide = |distance: f32| {
                    let speed = (distance / span.as_secs_f32()).clamp(-FLING_MOST, FLING_MOST);
                    (speed.abs() >= FLING_LEAST).then(|| Glide::fling(now, speed))
                };
                self.glides = [glide(moved.x), glide(moved.y)];
            }
        }
        if let Some((_, _, ScrollKind::Touchpad)) = self.last_scroll {
            self.last_scroll = None;
        }
    }

    /// The move from the last frame to `now`'s; the moves that reach their
    /// time or an end stop.
    pub fn frame(&mut self, now: Instant, rooms: Rooms) -> Vector {
        let mut by = Vector::ZERO;
        for (index, room) in [rooms.x, rooms.y].into_iter().enumerate() {
            let Some(glide) = &mut self.glides[index] else {
                continue;
            };
            let step = glide.step(now, room);
            if glide.done {
                self.glides[index] = None;
            }
            if index == 0 {
                by.x = step;
            } else {
                by.y = step;
            }
        }
        by
    }

    /// Scales a line delta by how fast the wheel spins.
    fn accelerate(&mut self, now: Instant, delta: Vector) -> Vector {
        let notches = (delta.x * delta.x + delta.y * delta.y).sqrt() / WHEEL_NOTCH;
        if notches < 1.0 {
            self.notches = None;
            return delta;
        }
        let earlier = match self.notches {
            // A turn the other way starts afresh.
            Some((time, count, way)) if way.x * delta.x + way.y * delta.y > 0.0 => {
                let age = now.saturating_duration_since(time).as_secs_f32();
                count * (-age / SPEED_MEMORY.as_secs_f32()).exp()
            }
            _ => 0.0,
        };
        let count = earlier + notches;
        self.notches = Some((now, count, delta));
        let speed = count / SPEED_MEMORY.as_secs_f32();
        delta * (speed / ACCELERATION_START).clamp(1.0, MOST_ACCELERATION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Point = Point::new(100.0, 100.0);

    fn rooms(offset: f32) -> Rooms {
        Rooms {
            x: Room::default(),
            y: Room {
                offset,
                max: 10_000.0,
            },
        }
    }

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    /// Runs frames every 16 ms from `from` to `to` after `start`, moving a
    /// list from `offset`; where it ends.
    fn run(flick: &mut Flick, start: Instant, from: u64, to: u64, mut offset: f32) -> f32 {
        let mut at = from;
        while at <= to {
            offset += flick.frame(start + ms(at), rooms(offset)).y;
            at += 16;
        }
        offset
    }

    fn notch(flick: &mut Flick, now: Instant, offset: f32) -> Outcome {
        flick.wheel(now, Vector::new(0.0, WHEEL_NOTCH), AT, rooms(offset))
    }

    #[test]
    fn without_smooth_scrolling_a_notch_moves_at_once_and_stops_at_the_end() {
        set_smooth(false);
        let now = Instant::now();
        let mut flick = Flick::default();
        let first = notch(&mut flick, now, 0.0);
        let still = !flick.moving();
        let last = notch(&mut flick, now + ms(500), 9_990.0);
        set_smooth(true);

        assert_eq!(first.moved.y, WHEEL_NOTCH);
        assert!(still, "no frames to ask for");
        assert_eq!(last.moved.y, 10.0);
    }

    #[test]
    fn scroll_speed_multiplies_wheel_and_touchpad_distance() {
        set_scroll_speed(3.0);
        let now = Instant::now();
        let mut flick = Flick::default();
        notch(&mut flick, now, 0.0);
        let wheel = flick.frame(now + WHEEL_DURATION, rooms(0.0));
        let touchpad = flick.touchpad(now, Vector::new(0.0, 20.0), AT, rooms(0.0));
        set_scroll_speed(1.0);

        assert!((wheel.y - 3.0 * WHEEL_NOTCH).abs() < 0.001);
        assert_eq!(touchpad.moved.y, 60.0);
    }

    #[test]
    fn a_notch_reaches_its_distance_after_its_time_eased() {
        let start = Instant::now();
        let mut flick = Flick::default();
        let outcome = notch(&mut flick, start, 0.0);
        assert!(outcome.taken);
        assert_eq!(outcome.moved, Vector::ZERO, "nothing moves at once");
        assert!(flick.moving());
        let early = flick.frame(start + ms(30), rooms(0.0)).y;
        assert!(early > 0.0 && early < WHEEL_NOTCH, "{early}");
        // Fast at first: past half the way in a third of the time.
        let third = early + flick.frame(start + ms(60), rooms(early)).y;
        assert!(third > WHEEL_NOTCH / 2.0, "{third}");
        let end = third + flick.frame(start + WHEEL_DURATION, rooms(third)).y;
        assert!((end - WHEEL_NOTCH).abs() < 0.001, "{end}");
        assert!(!flick.moving(), "it stops at its time");
        assert_eq!(flick.frame(start + ms(400), rooms(end)), Vector::ZERO);
    }

    #[test]
    fn a_second_notch_mid_move_adds_what_was_left() {
        let start = Instant::now();
        let mut flick = Flick::default();
        notch(&mut flick, start, 0.0);
        let offset = run(&mut flick, start, 16, 80, 0.0);
        assert!(offset > 0.0 && offset < WHEEL_NOTCH);
        // 90 ms on, too slow to speed up, while the first still moves.
        let outcome = notch(&mut flick, start + ms(90), offset);
        let offset = offset + outcome.moved.y;
        let end = run(&mut flick, start + ms(90), 16, 400, offset);
        assert!((end - 2.0 * WHEEL_NOTCH).abs() < 0.01, "{end}");
    }

    #[test]
    fn a_wheel_spun_fast_scrolls_farther_each_notch() {
        // Ten notches 250 ms apart, and ten 10 ms apart (100 a second),
        // with frames between.
        let spin = |gap: u64| {
            let start = Instant::now();
            let mut flick = Flick::default();
            let mut offset = 0.0;
            for index in 0..10u64 {
                let now = start + ms(index * gap);
                offset += notch(&mut flick, now, offset).moved.y;
                offset += flick.frame(now + ms(gap / 2), rooms(offset)).y;
            }
            run(&mut flick, start + ms(10 * gap), 0, 400, offset)
        };
        let slow = spin(250);
        let fast = spin(10);
        assert!((slow - 10.0 * WHEEL_NOTCH).abs() < 0.01, "slow: {slow}");
        assert!(fast > 1.8 * slow, "fast {fast} against slow {slow}");
        assert!(
            fast <= 10.0 * 6.0 * WHEEL_NOTCH,
            "at most six times a notch: {fast}"
        );
    }

    #[test]
    fn a_notch_stops_at_the_end() {
        let start = Instant::now();
        let mut flick = Flick::default();
        let room = |offset| Rooms {
            x: Room::default(),
            y: Room {
                offset,
                max: 1030.0,
            },
        };
        flick.wheel(start, Vector::new(0.0, 60.0), AT, room(1000.0));
        let mut offset = 1000.0;
        for frame in 1..20 {
            offset += flick.frame(start + ms(frame * 16), room(offset)).y;
        }
        assert_eq!(offset, 1030.0);
        assert!(!flick.moving());
    }

    #[test]
    fn a_stop_drops_the_move_and_the_next_notch_starts_afresh() {
        let start = Instant::now();
        let mut flick = Flick::default();
        notch(&mut flick, start, 0.0);
        let offset = run(&mut flick, start, 16, 32, 0.0);
        // The list was put somewhere (scroll_to): what the notch had left goes.
        flick.stop();
        assert!(!flick.moving());
        notch(&mut flick, start + ms(400), 500.0);
        let end = run(&mut flick, start + ms(400), 16, 400, 500.0);
        assert!(
            (end - 500.0 - WHEEL_NOTCH).abs() < 0.001,
            "{end} after {offset}"
        );
    }

    #[test]
    fn a_wheel_across_a_list_that_only_goes_down_is_not_its() {
        let start = Instant::now();
        let mut flick = Flick::default();
        let outcome = flick.wheel(start, Vector::new(60.0, 0.0), AT, rooms(0.0));
        assert!(!outcome.taken);
        assert!(!flick.moving());
        // While the pointer stays where it scrolled, the list keeps the wheel.
        notch(&mut flick, start, 0.0);
        let delta = Vector::new(0.0, 60.0);
        let kind = ScrollKind::Wheel;
        assert!(flick.intercepts(start + ms(500), delta, AT, rooms(0.0), kind));
        let moved = Point::new(AT.x + 3.0, AT.y);
        assert!(!flick.intercepts(start + ms(500), delta, moved, rooms(0.0), kind));
        assert!(!flick.intercepts(start + ms(900), delta, AT, rooms(0.0), kind));
    }

    #[test]
    fn a_touchpad_release_lets_the_next_gesture_reach_nested_content() {
        let now = Instant::now();
        let mut flick = Flick::default();
        let delta = Vector::new(0.0, 2.0);
        let kind = ScrollKind::Touchpad;

        flick.touchpad(now, delta, AT, rooms(0.0));
        assert!(flick.intercepts(now, delta, AT, rooms(2.0), kind));
        flick.end_touchpad(now);
        assert!(!flick.intercepts(now, delta, AT, rooms(2.0), kind));
    }

    /// Swipes 20 px down every 10 ms, lifts `held` ms after the last move,
    /// and says how far the list coasts.
    fn coast(held: u64) -> f32 {
        let start = Instant::now();
        let mut flick = Flick::default();
        for index in 0..5 {
            let delta = Vector::new(0.0, 20.0);
            flick.touchpad(start + ms(index * 10), delta, AT, rooms(0.0));
        }
        let lift = start + ms(40 + held);
        flick.end_touchpad(lift);
        let end = run(&mut flick, lift, 16, 3000, 0.0);
        assert!(!flick.moving(), "it comes to rest");
        end
    }

    #[test]
    fn a_swipe_lifted_while_moving_coasts_only_with_kinetic_scrolling() {
        assert_eq!(coast(8), 0.0, "off by default");
        set_kinetic(true);
        let flung = coast(8);
        let held = coast(200);
        set_kinetic(false);
        // 2000 px a second, decaying over 0.325 s.
        assert!((flung - (2000.0 - 20.0) * 0.325).abs() < 1.0, "{flung}");
        assert_eq!(held, 0.0, "fingers stopped before the lift");
    }

    #[test]
    fn a_notch_during_a_fling_stops_it_and_moves_only_its_own_way() {
        set_kinetic(true);
        let start = Instant::now();
        let mut flick = Flick::default();
        for index in 0..5 {
            let delta = Vector::new(0.0, 20.0);
            flick.touchpad(start + ms(index * 10), delta, AT, rooms(0.0));
        }
        let lift = start + ms(48);
        flick.end_touchpad(lift);
        set_kinetic(false);
        let offset = run(&mut flick, lift, 16, 96, 0.0);
        assert!(offset > 0.0, "it coasts");
        let notch_at = lift + ms(100);
        let offset = offset + notch(&mut flick, notch_at, offset).moved.y;
        let end = run(&mut flick, notch_at, 16, 400, offset);
        assert!(
            (end - offset - WHEEL_NOTCH).abs() < 0.001,
            "{end} from {offset}"
        );
    }
}
