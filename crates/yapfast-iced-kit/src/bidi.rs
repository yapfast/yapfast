//! Bidirectional text helpers over cosmic-text's shaped buffers: base
//! paragraph direction detection (UAX #9 P2/P3), accurate visual caret
//! coordinates, per-line visual selection rectangles, and visual span
//! bounds / hit-testing for mixed LTR/RTL text.

use iced::{Point, Rectangle, Size, advanced::graphics::text::cosmic_text};
use unicode_segmentation::UnicodeSegmentation;

/// Returns `true` when the first paragraph in `text` resolves to a
/// right-to-left base direction per Unicode UAX #9 (rules P2/P3): leading
/// whitespace, punctuation, symbols, and digits are ignored until the first
/// strong directional character.
pub fn is_rtl_paragraph(text: &str) -> bool {
    cosmic_text::is_rtl_paragraph(text)
}

/// Returns `true` if `text` contains any strong Arabic or RTL character
/// (useful to check whether an embedded name needs isolate markers inside a
/// fixed LTR sentence).
pub fn contains_rtl(text: &str) -> bool {
    !text.is_ascii()
        && text.lines().any(|line| {
            // Check each word/slice as well as the whole line so names like
            // "user أحمد" that start with LTR still report containing RTL.
            is_rtl_paragraph(line)
                || line
                    .char_indices()
                    .any(|(i, c)| !c.is_ascii() && is_rtl_paragraph(&line[i..]))
        })
}

/// Returns the visual caret `(x, y)` inside `buffer` (top-left of the caret's
/// line) for `(line_i, index, affinity)`, handling RTL, LTR, mixed BiDi,
/// ligatures/clusters, wrapped lines, and empty lines.
pub fn caret_point(
    buffer: &cosmic_text::Buffer,
    line_i: usize,
    index: usize,
    affinity: cosmic_text::Affinity,
) -> Option<Point> {
    let buffer_width = buffer.size().0.unwrap_or(0.0);
    let mut fallback: Option<Point> = None;
    let mut last_run_x_y: Option<(f32, f32)> = None;

    for run in buffer.layout_runs() {
        if run.line_i != line_i {
            continue;
        }
        if run.glyphs.is_empty() {
            return Some(Point::new(
                if run.rtl { buffer_width } else { 0.0 },
                run.line_top,
            ));
        }

        // Track trailing visual edge of the line as a fallback when `index`
        // points past a stripped CR or line-end boundary.
        let trailing_x = if run.rtl {
            run.glyphs.iter().map(|g| g.x).fold(f32::INFINITY, f32::min)
        } else {
            run.glyphs
                .iter()
                .map(|g| g.x + g.w)
                .fold(f32::NEG_INFINITY, f32::max)
        };
        if trailing_x.is_finite() {
            last_run_x_y = Some((trailing_x, run.line_top));
        }

        if let Some(x) = exact_glyph_caret_x(&run, index, affinity) {
            return Some(Point::new(x, run.line_top));
        }

        if fallback.is_none()
            && let Some(x) = alternate_glyph_caret_x(&run, index)
        {
            fallback = Some(Point::new(x, run.line_top));
        }
    }

    fallback.or_else(|| last_run_x_y.map(|(x, y)| Point::new(x, y)))
}

/// Matches the preferred affinity side (or interior cluster) within `run`.
fn exact_glyph_caret_x(
    run: &cosmic_text::LayoutRun<'_>,
    index: usize,
    affinity: cosmic_text::Affinity,
) -> Option<f32> {
    if affinity.before() {
        for glyph in run.glyphs {
            if index == glyph.end {
                return Some(glyph_end_x(glyph));
            }
        }
        for glyph in run.glyphs {
            if index > glyph.start && index < glyph.end {
                return Some(glyph_cluster_x(run.text, glyph, index));
            }
            if index == glyph.start {
                return Some(glyph_start_x(glyph));
            }
        }
    } else {
        for glyph in run.glyphs {
            if index == glyph.start {
                return Some(glyph_start_x(glyph));
            }
            if index > glyph.start && index < glyph.end {
                return Some(glyph_cluster_x(run.text, glyph, index));
            }
        }
    }
    None
}

/// Fallback when the cursor index matches only the opposite affinity edge on `run`.
fn alternate_glyph_caret_x(run: &cosmic_text::LayoutRun<'_>, index: usize) -> Option<f32> {
    for glyph in run.glyphs {
        if index == glyph.start {
            return Some(glyph_start_x(glyph));
        }
        if index > glyph.start && index < glyph.end {
            return Some(glyph_cluster_x(run.text, glyph, index));
        }
        if index == glyph.end {
            return Some(glyph_end_x(glyph));
        }
    }
    None
}

fn glyph_start_x(glyph: &cosmic_text::LayoutGlyph) -> f32 {
    if glyph.level.is_rtl() {
        glyph.x + glyph.w
    } else {
        glyph.x
    }
}

fn glyph_end_x(glyph: &cosmic_text::LayoutGlyph) -> f32 {
    if glyph.level.is_rtl() {
        glyph.x
    } else {
        glyph.x + glyph.w
    }
}

fn glyph_cluster_x(text: &str, glyph: &cosmic_text::LayoutGlyph, index: usize) -> f32 {
    let frac = cluster_fraction(text, glyph.start, glyph.end, index);
    if glyph.level.is_rtl() {
        glyph.x + glyph.w * (1.0 - frac)
    } else {
        glyph.x + glyph.w * frac
    }
}

fn cluster_fraction(text: &str, start: usize, end: usize, index: usize) -> f32 {
    let Some(cluster) = text.get(start..end) else {
        return 0.0;
    };
    let mut before = 0usize;
    let mut total = 0usize;
    for (i, _) in cluster.grapheme_indices(true) {
        if start + i < index {
            before += 1;
        }
        total += 1;
    }
    if total == 0 {
        0.0
    } else {
        before as f32 / total as f32
    }
}

/// Computes merged visual selection rectangles on `run` between ordered cursors
/// `from` and `to` (`from <= to`). Handles RTL, LTR, partial clusters, mixed BiDi
/// runs (splitting into disjoint visual islands cleanly), and empty-line slivers
/// when `multiline` is `true` and selection crosses the line ending.
pub fn line_selection_rects(
    run: &cosmic_text::LayoutRun<'_>,
    from: cosmic_text::Cursor,
    to: cosmic_text::Cursor,
    multiline: bool,
) -> Vec<Rectangle> {
    if run.line_i < from.line || run.line_i > to.line {
        return Vec::new();
    }
    let sel_start = if run.line_i == from.line {
        from.index
    } else {
        0
    };
    let sel_end = if run.line_i == to.line {
        to.index
    } else {
        usize::MAX
    };
    if run.line_i == from.line && run.line_i == to.line && sel_start >= sel_end {
        return Vec::new();
    }

    if run.glyphs.is_empty() {
        if multiline && from.line <= run.line_i && to.line > run.line_i {
            return vec![Rectangle::new(
                Point::new(0.0, run.line_top),
                Size::new(4.0, run.line_height),
            )];
        }
        return Vec::new();
    }

    let mut segments: Vec<(f32, f32)> = Vec::new();
    for glyph in run.glyphs {
        let o_start = glyph.start.max(sel_start);
        let o_end = glyph.end.min(sel_end);
        if o_start >= o_end {
            continue;
        }
        let (x0, x1) = if o_start == glyph.start && o_end == glyph.end {
            (glyph.x, glyph.x + glyph.w)
        } else {
            let f0 = cluster_fraction(run.text, glyph.start, glyph.end, o_start);
            let f1 = cluster_fraction(run.text, glyph.start, glyph.end, o_end);
            if glyph.level.is_rtl() {
                (
                    glyph.x + glyph.w * (1.0 - f1),
                    glyph.x + glyph.w * (1.0 - f0),
                )
            } else {
                (glyph.x + glyph.w * f0, glyph.x + glyph.w * f1)
            }
        };
        if x1 > x0 {
            segments.push((x0, x1));
        }
    }

    merge_segments(segments, run.line_top, run.line_height)
}

/// Computes accurate visual bounding rectangles in `buffer` for every glyph
/// tagged with `glyph.metadata == span_index` (one rectangle per contiguous
/// visual island per line). Unlike `iced_graphics::Paragraph::span_bounds`,
/// this properly handles RTL and mixed BiDi glyph ordering.
pub fn span_bounds(buffer: &cosmic_text::Buffer, span_index: usize) -> Vec<Rectangle> {
    let mut rects = Vec::new();
    for run in buffer.layout_runs() {
        let segments: Vec<(f32, f32)> = run
            .glyphs
            .iter()
            .filter(|glyph| glyph.metadata == span_index)
            .map(|glyph| (glyph.x, glyph.x + glyph.w))
            .collect();
        if !segments.is_empty() {
            rects.extend(merge_segments(segments, run.line_top, run.line_height));
        }
    }
    rects
}

/// Hit-tests `point` against visual glyphs in `buffer`, returning the
/// `glyph.metadata` span index under `(point.x, point.y)`. Works identically on
/// LTR, RTL, and mixed BiDi runs (including the trailing glyph at the end of an
/// RTL line).
pub fn hit_span(buffer: &cosmic_text::Buffer, point: Point) -> Option<usize> {
    for run in buffer.layout_runs() {
        if point.y < run.line_top || point.y >= run.line_top + run.line_height {
            continue;
        }
        for glyph in run.glyphs {
            if point.x >= glyph.x && point.x <= glyph.x + glyph.w {
                return Some(glyph.metadata);
            }
        }
        return None;
    }
    None
}

fn merge_segments(mut segments: Vec<(f32, f32)>, y: f32, height: f32) -> Vec<Rectangle> {
    if segments.is_empty() {
        return Vec::new();
    }
    segments.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rects: Vec<Rectangle> = Vec::with_capacity(segments.len());
    for (x0, x1) in segments {
        if let Some(last) = rects.last_mut()
            && x0 <= last.x + last.width + 0.5
        {
            let right = (last.x + last.width).max(x1);
            last.width = right - last.x;
        } else {
            rects.push(Rectangle::new(
                Point::new(x0, y),
                Size::new(x1 - x0, height),
            ));
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::install_fonts;
    use cosmic_text::{Attrs, AttrsList, Buffer, Metrics, Shaping, Wrap};

    fn rtl_buffer(text: &str, width: f32) -> Buffer {
        install_fonts();
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .expect("font system");
        let mut buffer = Buffer::new(system.raw(), Metrics::new(16.0, 22.0));
        buffer.set_size(system.raw(), Some(width), None);
        buffer.set_wrap(system.raw(), Wrap::WordOrGlyph);
        buffer.set_text(system.raw(), text, &Attrs::new(), Shaping::Advanced, None);
        buffer.shape_until_scroll(system.raw(), false);
        buffer
    }

    #[test]
    fn base_direction_ignores_leading_whitespace_and_symbols() {
        assert!(!is_rtl_paragraph("Hello world"));
        assert!(!is_rtl_paragraph("   - Hello مرحبا"));
        assert!(!is_rtl_paragraph("123. test"));
        assert!(!is_rtl_paragraph(""));
        assert!(!is_rtl_paragraph("   ---   "));

        assert!(is_rtl_paragraph("السلام عليكم"));
        assert!(is_rtl_paragraph("   - السلام عليكم"));
        assert!(is_rtl_paragraph("• مرحبا بالعالم"));
        assert!(is_rtl_paragraph("1. السلام عليكم"));
        assert!(is_rtl_paragraph("😊 أهلا"));
        assert!(is_rtl_paragraph("«اختبار» (نص)"));
        assert!(is_rtl_paragraph("مرحبا hello"));
    }

    #[test]
    fn contains_rtl_detects_embedded_arabic_names() {
        assert!(!contains_rtl("Alice"));
        assert!(contains_rtl("أحمد"));
        assert!(contains_rtl("user أحمد"));
    }

    #[test]
    fn rtl_caret_stays_at_left_end_not_far_left_or_right() {
        let text = "السلام عليكم";
        let buffer = rtl_buffer(text, 400.0);
        let run = buffer.layout_runs().next().expect("layout run");
        assert!(run.rtl);
        let min_x = run.glyphs.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
        let max_x = run
            .glyphs
            .iter()
            .map(|g| g.x + g.w)
            .fold(f32::NEG_INFINITY, f32::max);

        // Start of Arabic text (byte 0) sits at right edge (~400).
        let start = caret_point(&buffer, 0, 0, cosmic_text::Affinity::After).expect("start caret");
        assert!(
            (start.x - max_x).abs() < 0.5,
            "start caret {} expected near right edge {max_x}",
            start.x
        );

        // End of Arabic text sits strictly attached to the left end of the glyphs (`min_x`),
        // NOT at x = 0.0.
        let end =
            caret_point(&buffer, 0, text.len(), cosmic_text::Affinity::Before).expect("end caret");
        assert!(
            (end.x - min_x).abs() < 0.5,
            "end caret {} expected attached to left edge {min_x}",
            end.x
        );
        assert!(end.x > 50.0, "end caret must not jump to far left x=0");
    }

    #[test]
    fn hit_and_selection_work_on_rtl_and_mixed_bidi() {
        let mixed = "hello مرحبا";
        let mut buffer = rtl_buffer(mixed, 400.0);
        let run = buffer.layout_runs().next().expect("run");
        let max_x = run
            .glyphs
            .iter()
            .map(|g| g.x + g.w)
            .fold(f32::NEG_INFINITY, f32::max);

        // Clicking past right edge of an LTR+RTL line lands at full logical end.
        let hit_end = buffer.hit(max_x + 40.0, 5.0).expect("hit end");
        assert_eq!(hit_end.index, mixed.len());

        // Clicking below last line of pure RTL also lands at full logical end.
        let rtl = "السلام عليكم";
        let rbuf = rtl_buffer(rtl, 400.0);
        let hit_below = rbuf.hit(200.0, 80.0).expect("hit below");
        assert_eq!(hit_below.index, rtl.len());

        // Home/End on mixed LTR/RTL reach true 0..len boundaries.
        {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .expect("font system");
            let mid = cosmic_text::Cursor::new(0, 6);
            let (end_c, _) = buffer
                .cursor_motion(system.raw(), mid, None, cosmic_text::Motion::End)
                .expect("end motion");
            assert_eq!(end_c.index, mixed.len());
            let (home_c, _) = buffer
                .cursor_motion(system.raw(), end_c, None, cosmic_text::Motion::Home)
                .expect("home motion");
            assert_eq!(home_c.index, 0);
        }

        // Visual selection on pure RTL covers the glyph band cleanly.
        let rtl_buf = rtl_buffer(rtl, 400.0);
        let rtl_run = rtl_buf.layout_runs().next().expect("rtl run");
        let rmin = rtl_run
            .glyphs
            .iter()
            .map(|g| g.x)
            .fold(f32::INFINITY, f32::min);
        let rmax = rtl_run
            .glyphs
            .iter()
            .map(|g| g.x + g.w)
            .fold(f32::NEG_INFINITY, f32::max);
        let rects = line_selection_rects(
            &rtl_run,
            cosmic_text::Cursor::new(0, 0),
            cosmic_text::Cursor::new(0, rtl.len()),
            false,
        );
        assert_eq!(rects.len(), 1);
        assert!((rects[0].x - rmin).abs() < 1.0);
        assert!((rects[0].x + rects[0].width - rmax).abs() < 1.0);
    }

    #[test]
    fn span_bounds_and_hit_span_cover_rtl_span_accurately() {
        install_fonts();
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .expect("font system");
        let mut buffer = Buffer::new(system.raw(), Metrics::new(16.0, 22.0));
        buffer.set_size(system.raw(), Some(400.0), None);
        let mut attrs = AttrsList::new(&Attrs::new());
        let plain = "نص عادي ";
        let link = "رابط عربي";
        let full = format!("{plain}{link}");
        attrs.add_span(0..plain.len(), &Attrs::new().metadata(0));
        attrs.add_span(plain.len()..full.len(), &Attrs::new().metadata(1));
        buffer.set_rich_text(
            system.raw(),
            [
                (plain, Attrs::new().metadata(0)),
                (link, Attrs::new().metadata(1)),
            ],
            &Attrs::new(),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(system.raw(), false);
        drop(system);

        let link_bounds = span_bounds(&buffer, 1);
        let plain_bounds = span_bounds(&buffer, 0);
        assert_eq!(link_bounds.len(), 1);
        assert_eq!(plain_bounds.len(), 1);
        // RTL: link sits to the LEFT of plain text without overlapping it!
        assert!(
            link_bounds[0].x + link_bounds[0].width <= plain_bounds[0].x + 0.5,
            "link {link_bounds:?} must not bleed right into plain {plain_bounds:?}"
        );
        // Hit-test inside the leftmost edge of the RTL link finds span 1.
        let left_hit = Point::new(link_bounds[0].x + 1.0, link_bounds[0].y + 5.0);
        assert_eq!(hit_span(&buffer, left_hit), Some(1));
    }
}
