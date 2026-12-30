//! Where the overlay's widgets go on a monitor: their places as they open,
//! dragged, resized and kept, with no window in it.

use iced::{Rectangle, Size, Vector};

/// How far widgets stay from the monitor's edges as they snap to them.
pub const MARGIN: f32 = 16.0;
/// The bar a widget is dragged by, over it while the overlay is open.
pub const HEADER: f32 = 30.0;
/// How near an edge catches a dragged one.
const CATCH: f32 = 10.0;

/// What of a widget the pointer holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Move,
    Resize(Corner),
}

/// The corner a widget is resized by; the one opposite stays put.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub left: bool,
    pub top: bool,
}

impl Corner {
    pub const ALL: [Self; 4] = [
        Self::new(true, true),
        Self::new(false, true),
        Self::new(true, false),
        Self::new(false, false),
    ];

    pub const fn new(left: bool, top: bool) -> Self {
        Self { left, top }
    }

    /// The corner of `place` with the most room beyond it: the one towards
    /// the middle of `monitor`.
    pub fn inner(place: Rectangle, monitor: Size) -> Self {
        Self::new(
            place.center_x() > monitor.width / 2.0,
            place.center_y() > monitor.height / 2.0,
        )
    }

    /// A square `side` across in this corner of `place`.
    pub fn square(self, place: Rectangle, side: f32) -> Rectangle {
        Rectangle {
            x: place.x + if self.left { 0.0 } else { place.width - side },
            y: place.y + if self.top { 0.0 } else { place.height - side },
            width: side,
            height: side,
        }
    }
}

/// `place` inside `monitor`, its header too, made smaller if it must be.
pub fn inside(place: Rectangle, monitor: Size) -> Rectangle {
    let width = place.width.min(monitor.width);
    let height = place.height.min((monitor.height - HEADER).max(1.0));
    Rectangle {
        x: place.x.clamp(0.0, monitor.width - width),
        y: place.y.clamp(HEADER, (monitor.height - height).max(HEADER)),
        width,
        height,
    }
}

/// A widget that was at `was`, dragged `by`: its edges catch on the
/// monitor's margins and middle, and on the `others`' edges.
pub fn moved(was: Rectangle, by: Vector, others: &[Rectangle], monitor: Size) -> Rectangle {
    let place = inside(was + by, monitor);
    let lines = |low: fn(&Rectangle) -> f32, length: fn(&Rectangle) -> f32, room: f32| {
        let mut lines = vec![MARGIN, room - MARGIN];
        for other in others {
            lines.extend([low(other), low(other) + length(other)]);
        }
        lines
    };
    let snapped = |low: f32, length: f32, room: f32, lines: &[f32]| {
        let middle = (room - length) / 2.0;
        lines
            .iter()
            .flat_map(|line| [*line, line - length])
            .chain([middle])
            .filter(|at| (at - low).abs() <= CATCH)
            .min_by(|a, b| (a - low).abs().total_cmp(&(b - low).abs()))
            .unwrap_or(low)
    };
    let x = lines(|r| r.x, |r| r.width, monitor.width);
    let y = lines(|r| r.y, |r| r.height, monitor.height);
    inside(
        Rectangle {
            x: snapped(place.x, place.width, monitor.width, &x),
            y: snapped(place.y, place.height, monitor.height, &y),
            ..place
        },
        monitor,
    )
}

/// A widget that was at `was`, its `corner` dragged `by`: never under `least`
/// or past the monitor, its header too, and keeping its shape with `shaped`.
pub fn resized(
    was: Rectangle,
    by: Vector,
    corner: Corner,
    least: Size,
    shaped: bool,
    monitor: Size,
) -> Rectangle {
    let (right, bottom) = (was.x + was.width, was.y + was.height);
    let (wider, room_across) = if corner.left {
        (-by.x, right)
    } else {
        (by.x, monitor.width - was.x)
    };
    let (taller, room_down) = if corner.top {
        (-by.y, bottom - HEADER)
    } else {
        (by.y, monitor.height - was.y)
    };
    let room = Size::new(room_across, room_down);
    let mut width = (was.width + wider).clamp(least.width.min(room.width), room.width);
    let mut height = (was.height + taller).clamp(least.height.min(room.height), room.height);
    if shaped && was.height > 0.0 {
        let shape = was.width / was.height;
        // The side dragged further leads, inside the room of both.
        width = width
            .max(height * shape)
            .min(room.width)
            .min(room.height * shape);
        height = width / shape;
    }
    Rectangle {
        x: if corner.left { right - width } else { was.x },
        y: if corner.top { bottom - height } else { was.y },
        width,
        height,
    }
}

/// The room from the monitor's top left that holds all of `places`, in whole
/// pixels. It always starts there: a surface that moves as it's resized shows
/// what it had at its new place for a frame, and compositors that animate
/// moves slide it. Its last pixels are clear where the `monitor` goes on: as
/// it grows, a compositor may stretch them over the rest for a frame.
pub fn around(places: impl IntoIterator<Item = Rectangle>, monitor: Size) -> Option<Size> {
    const CLEAR: f32 = 2.0;
    let all = places.into_iter().reduce(|all, place| all.union(&place))?;
    let reach = |end: f32, most: f32| (end.ceil() + CLEAR).min(most).max(1.0);
    Some(Size::new(
        reach(all.x + all.width, monitor.width),
        reach(all.y + all.height, monitor.height),
    ))
}

#[cfg(test)]
mod tests {
    use iced::Point;

    use super::*;

    const MONITOR: Size = Size::new(1920.0, 1080.0);

    fn at(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(width, height))
    }

    #[test]
    fn a_widget_never_leaves_its_monitor() {
        let was = at(500.0, 500.0, 300.0, 200.0);
        for by in [-9000.0, 9000.0] {
            let place = moved(was, Vector::new(by, by), &[], MONITOR);
            assert!(place.x >= 0.0 && place.x + place.width <= MONITOR.width);
            assert!(place.y >= HEADER && place.y + place.height <= MONITOR.height);
        }
        // One kept on a larger monitor fits a smaller one.
        let place = inside(at(3000.0, 1800.0, 4000.0, 3000.0), MONITOR);
        assert_eq!(place.x, 0.0);
        assert_eq!(place.y, HEADER);
        assert_eq!(place.width, MONITOR.width);
        assert_eq!(place.height, MONITOR.height - HEADER);
    }

    #[test]
    fn a_dragged_widget_catches_on_edges_and_the_middle() {
        let was = at(500.0, 500.0, 300.0, 200.0);
        let by = Vector::new(MARGIN + 6.0 - 500.0, 0.0);
        assert_eq!(moved(was, by, &[], MONITOR).x, MARGIN);
        let by = Vector::new(MARGIN + CATCH + 5.0 - 500.0, 0.0);
        assert_eq!(moved(was, by, &[], MONITOR).x, MARGIN + CATCH + 5.0);
        let by = Vector::new(810.0 + 4.0 - 500.0, 0.0);
        assert_eq!(moved(was, by, &[], MONITOR).x, 810.0);
        // Beside another, edge to edge.
        let other = at(1000.0, 300.0, 100.0, 100.0);
        let by = Vector::new(1100.0 - 7.0 - 500.0, 0.0);
        assert_eq!(moved(was, by, &[other], MONITOR).x, 1100.0);
    }

    #[test]
    fn a_resized_picture_keeps_its_shape_and_its_room() {
        let was = at(100.0, 100.0, 480.0, 270.0);
        let least = Size::new(160.0, 90.0);
        let resized = |was, by, least, shaped, monitor| {
            resized(was, by, Corner::new(false, false), least, shaped, monitor)
        };
        let bigger = resized(was, Vector::new(160.0, 0.0), least, true, MONITOR);
        assert_eq!((bigger.width, bigger.height), (640.0, 360.0));
        let least_of_all = resized(was, Vector::new(-900.0, -900.0), least, true, MONITOR);
        assert_eq!((least_of_all.width, least_of_all.height), (160.0, 90.0));
        let most = resized(was, Vector::new(9000.0, 9000.0), least, true, MONITOR);
        assert!(most.y + most.height <= MONITOR.height + 0.01);
        assert!((most.width / most.height - 16.0 / 9.0).abs() < 0.01);
        let free = resized(was, Vector::new(10.0, 40.0), least, false, MONITOR);
        assert_eq!((free.width, free.height), (490.0, 310.0));
    }

    #[test]
    fn the_corner_opposite_the_one_dragged_stays_put() {
        // A stream as it opens: at the bottom right, with no room beyond it.
        let was = at(1424.0, 794.0, 480.0, 270.0);
        let least = Size::new(192.0, 108.0);
        assert_eq!(Corner::inner(was, MONITOR), Corner::new(true, true));
        for corner in Corner::ALL {
            let out = Vector::new(
                if corner.left { -9000.0 } else { 9000.0 },
                if corner.top { -9000.0 } else { 9000.0 },
            );
            for by in [out, out * -1.0] {
                let place = resized(was, by, corner, least, true, MONITOR);
                assert!((place.width / place.height - 16.0 / 9.0).abs() < 0.01);
                assert!(place.x >= -0.01 && place.y >= HEADER - 0.01);
                assert!(place.x + place.width <= MONITOR.width + 0.01);
                assert!(place.y + place.height <= MONITOR.height + 0.01);
                let kept = |r: Rectangle| {
                    (
                        if corner.left { r.x + r.width } else { r.x },
                        if corner.top { r.y + r.height } else { r.y },
                    )
                };
                let (now, then) = (kept(place), kept(was));
                assert!((now.0 - then.0).abs() < 0.01 && (now.1 - then.1).abs() < 0.01);
            }
        }
        let by = Vector::new(-480.0, -270.0);
        let twice = resized(was, by, Corner::new(true, true), least, true, MONITOR);
        assert_eq!((twice.width, twice.height), (960.0, 540.0));
    }

    #[test]
    fn the_surface_reaches_its_widgets_from_the_corner() {
        assert_eq!(around([], MONITOR), None);
        let parts = [at(10.4, 40.0, 100.0, 50.0), at(60.0, 80.0, 100.2, 50.0)];
        assert_eq!(around(parts, MONITOR), Some(Size::new(163.0, 132.0)));
        let corner = at(MONITOR.width - 50.0, 0.0, 50.0, 50.0);
        assert_eq!(
            around([corner], MONITOR),
            Some(Size::new(MONITOR.width, 52.0))
        );
    }
}
