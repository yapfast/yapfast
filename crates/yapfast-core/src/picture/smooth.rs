//! Scaling a picture smoothly without changing a flat colour.
//!
//! A share's own preview may be on the screen it shares, so each frame scales
//! the one before it again and any error adds up. libyuv's scaler for packed
//! pixels takes up to one level off every channel each time, unless it halves
//! the picture, and a trip through YUV shifts the hue. Here libyuv halves the
//! picture as often as it can, and what's left goes between two pixels each
//! way with weights that add up to one, which leaves a flat colour as it is
//! however often it's scaled.

use std::ffi::c_int;

/// A picture to scale, four bytes a pixel, `stride` bytes a row.
#[derive(Clone, Copy)]
pub struct Packed<'a> {
    pub pixels: &'a [u8],
    pub stride: usize,
    pub width: u32,
    pub height: u32,
}

/// libyuv's `kFilterBox`: every source pixel counts.
const BOX: c_int = 3;

unsafe extern "C" {
    fn ARGBScale(
        source: *const u8,
        source_stride: c_int,
        source_width: c_int,
        source_height: c_int,
        target: *mut u8,
        target_stride: c_int,
        target_width: c_int,
        target_height: c_int,
        filtering: c_int,
    ) -> c_int;
}

/// Where pixel `index` of the `to` pixels an axis is scaled to comes from:
/// one of its `from` pixels, and how far on towards the next, in 256ths.
fn point(from: u32, to: u32, index: u32) -> (u32, u16) {
    // The scaled pixel's middle, less the half pixel that a source pixel's
    // own middle is in.
    let middle = (2 * u64::from(index) + 1) * u64::from(from) * 128 / u64::from(to);
    let middle = middle.saturating_sub(128).min(u64::from(from - 1) * 256);
    ((middle / 256) as u32, (middle % 256) as u16)
}

/// Where a scaled pixel comes from in its row, as the eight bytes the vector
/// code reads: the source pixel's place in the low four, then the weights of
/// that pixel and the next, which add up to 128.
#[derive(Clone, Copy)]
struct Column(u64);

impl Column {
    fn new(at: u32, next: u16) -> Self {
        let next = u64::from(next / 2);
        Self(u64::from(at) | (128 - next) << 32 | next << 40)
    }

    #[inline]
    fn at(self) -> usize {
        self.0 as u32 as usize
    }

    #[inline]
    fn weights(self) -> [u64; 2] {
        [self.0 >> 32 & 0xff, self.0 >> 40]
    }
}

/// Scales pictures, keeping its working memory for the next.
#[derive(Default)]
pub struct Scaler {
    /// The last rows made of the halved source: the even one, then the odd.
    halved: [Vec<[u8; 4]>; 2],
    columns: Vec<Column>,
    /// Two rows blended into one, with its last pixel twice, so the last has
    /// a next.
    row: Vec<[u8; 4]>,
}

impl Scaler {
    /// Scales `source` to `to` pixels wide and high and writes the part in
    /// `clip` (x, y, width, height) to `target`, whose first byte is the
    /// clip's corner and whose rows are `stride` bytes apart. Red and blue
    /// change places and every pixel comes out opaque: the desktop and the
    /// window are BGRA, frames are RGBA, and a captured pixel's fourth byte
    /// may hold anything.
    pub fn swapped(
        &mut self,
        source: Packed<'_>,
        to: (u32, u32),
        clip: [u32; 4],
        target: &mut [u8],
        stride: usize,
    ) {
        let [x, y, width, height] = clip;
        if width == 0 || height == 0 || source.width == 0 || source.height == 0 {
            return;
        }
        // Halved until less than twice the size it's scaled to.
        let times = (source.width / to.0).min(source.height / to.1).max(1);
        let times = 1 << times.ilog2();
        let from = (source.width / times, source.height / times);
        let line = |row: u32| {
            let at = row as usize * source.stride;
            source.pixels[at..at + source.width as usize * 4]
                .as_chunks::<4>()
                .0
        };
        if from == to {
            if times > 1 {
                shrink(source, times, clip, target, stride);
            }
            for (row, into) in (y..y + height).zip(target.chunks_mut(stride)) {
                let into = into[..width as usize * 4].as_chunks_mut::<4>().0;
                if times == 1 {
                    into.copy_from_slice(&line(row)[x as usize..(x + width) as usize]);
                }
                swap(into);
            }
            return;
        }
        let mut made = [None; 2];
        if times > 1 {
            for row in &mut self.halved {
                row.resize(from.0 as usize, [0; 4]);
            }
        }
        // The part of the source's rows the clip needs.
        let first = point(from.0, to.0, x).0;
        let last = point(from.0, to.0, x + width - 1).0;
        let shown = first as usize..(last + 2).min(from.0) as usize;
        self.columns.clear();
        self.columns.extend((x..x + width).map(|index| {
            let (at, next) = point(from.0, to.0, index);
            Column::new(at - first, next)
        }));
        self.row.resize(shown.len() + 1, [0; 4]);
        for (index, into) in (y..y + height).zip(target.chunks_mut(stride)) {
            let into = into[..width as usize * 4].as_chunks_mut::<4>().0;
            let (at, next) = point(from.1, to.1, index);
            let after = if next == 0 { at } else { at + 1 };
            if times > 1 {
                for row in [at, after] {
                    let slot = row as usize % 2;
                    if made[slot] != Some(row) {
                        let into = self.halved[slot].as_flattened_mut();
                        let stride = into.len();
                        shrink(source, times, [0, row, from.0, 1], into, stride);
                        made[slot] = Some(row);
                    }
                }
            }
            let [a, b] = [at, after].map(|row| {
                let row = if times > 1 {
                    &self.halved[row as usize % 2]
                } else {
                    line(row)
                };
                &row[shown.clone()]
            });
            let (last, row) = self.row.split_last_mut().expect("never empty");
            blend(row, a, b, next);
            *last = row[row.len() - 1];
            squeeze(into, &self.row, &self.columns);
        }
    }
}

/// Writes the part in `clip` of `source` shrunk to one in `times` each way,
/// a power of two, to `target`, whose rows are `stride` bytes apart.
fn shrink(source: Packed<'_>, times: u32, clip: [u32; 4], target: &mut [u8], stride: usize) {
    let [x, y, width, height] = clip.map(|side| side as usize);
    let step = times as usize;
    let from = &source.pixels[y * step * source.stride + x * step * 4..];
    assert!(from.len() >= (height * step - 1) * source.stride + width * step * 4);
    assert!(target.len() >= (height - 1) * stride + width * 4);
    // SAFETY: libyuv reads the source's pixels under the clip and writes the
    // clip's, all of which are there (checked above).
    unsafe {
        ARGBScale(
            from.as_ptr(),
            source.stride as c_int,
            (width * step) as c_int,
            (height * step) as c_int,
            target.as_mut_ptr(),
            stride as c_int,
            width as c_int,
            height as c_int,
            BOX,
        );
    }
}

/// Red and blue change places in each pixel of a row, and it goes opaque.
fn swap(row: &mut [[u8; 4]]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2.
        return unsafe { avx2::swap(row) };
    }
    swap_plain(row);
}

#[inline(always)]
fn swap_plain(row: &mut [[u8; 4]]) {
    for pixel in row {
        // Shifts, as the compiler turns a shuffle of bytes into slower code.
        let from = u32::from_le_bytes(*pixel);
        let to = from >> 16 & 0xff | from & 0xff00 | from << 16 & 0xff_0000;
        *pixel = (to | 0xff00_0000).to_le_bytes();
    }
}

/// Blends two rows into one, `next` 256ths of it the second.
fn blend(into: &mut [[u8; 4]], first: &[[u8; 4]], second: &[[u8; 4]], next: u16) {
    if next == 0 {
        into.copy_from_slice(first);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2.
        return unsafe { avx2::blend(into, first, second, next) };
    }
    blend_plain(into, first, second, next);
}

#[inline(always)]
fn blend_plain(into: &mut [[u8; 4]], first: &[[u8; 4]], second: &[[u8; 4]], next: u16) {
    let from = first.as_flattened().iter().zip(second.as_flattened());
    for (into, (&first, &second)) in into.as_flattened_mut().iter_mut().zip(from) {
        let sum = u16::from(first) * (256 - next) + u16::from(second) * next;
        *into = ((sum + 128) >> 8) as u8;
    }
}

/// Scales one row across, red and blue changing places.
fn squeeze(into: &mut [[u8; 4]], from: &[[u8; 4]], columns: &[Column]) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2.
        return unsafe { avx2::squeeze(into, from, columns) };
    }
    squeeze_plain(into, from, columns);
}

#[inline]
fn squeeze_plain(into: &mut [[u8; 4]], from: &[[u8; 4]], columns: &[Column]) {
    // A pixel's channels 16 bits apart, in the order 0, 2, 1, 3, so one
    // multiplication does all four.
    let spread = |pixel: [u8; 4]| {
        let pixel = u64::from(u32::from_le_bytes(pixel));
        (pixel | pixel << 24) & 0x00ff_00ff_00ff_00ff
    };
    for (into, column) in into.iter_mut().zip(columns) {
        let [rest, next] = column.weights();
        let (a, b) = (from[column.at()], from[column.at() + 1]);
        let sum = (spread(a) * rest + spread(b) * next + 0x0040_0040_0040_0040) >> 7;
        *into = [(sum >> 16) as u8, (sum >> 32) as u8, sum as u8, 255];
    }
}

/// The same for processors with AVX2, several times as fast.
#[cfg(target_arch = "x86_64")]
mod avx2 {
    use std::arch::x86_64::*;

    use super::{Column, blend_plain, squeeze_plain, swap_plain};

    // The compiler makes these two 32 bytes at a time.

    #[target_feature(enable = "avx2")]
    pub fn swap(row: &mut [[u8; 4]]) {
        swap_plain(row);
    }

    #[target_feature(enable = "avx2")]
    pub fn blend(into: &mut [[u8; 4]], first: &[[u8; 4]], second: &[[u8; 4]], next: u16) {
        blend_plain(into, first, second, next);
    }

    /// Four scaled pixels at a time.
    #[target_feature(enable = "avx2")]
    pub fn squeeze(into: &mut [[u8; 4]], from: &[[u8; 4]], columns: &[Column]) {
        // Each channel of a pixel beside the next pixel's, red and blue
        // changing places, and the two weights beside each such pair.
        let pairs = _mm256_broadcastsi128_si256(_mm_setr_epi8(
            2, 6, 1, 5, 0, 4, 3, 7, 10, 14, 9, 13, 8, 12, 11, 15,
        ));
        let weights = _mm256_broadcastsi128_si256(_mm_setr_epi8(
            4, 5, 4, 5, 4, 5, 4, 5, 12, 13, 12, 13, 12, 13, 12, 13,
        ));
        // The product takes signed pixels, so they count from 128, which the
        // sum adds again, with a half to round by.
        let (middle, rest) = (_mm256_set1_epi8(-128), _mm256_set1_epi16(128 * 128 + 64));
        let opaque = _mm256_set1_epi64x(255 << 48);
        let bytes = from.as_flattened();
        let pair = |column: Column| {
            let at = column.at() * 4;
            i64::from_le_bytes(*bytes[at..at + 8].first_chunk().expect("two pixels"))
        };
        let (fours, left) = into.as_chunks_mut::<4>();
        let (four_columns, columns_left) = columns.as_chunks::<4>();
        for (into, &[a, b, c, d]) in fours.iter_mut().zip(four_columns) {
            let pixels = _mm256_setr_epi64x(pair(a), pair(b), pair(c), pair(d));
            let pixels = _mm256_xor_si256(_mm256_shuffle_epi8(pixels, pairs), middle);
            let columns = _mm256_setr_epi64x(a.0 as i64, b.0 as i64, c.0 as i64, d.0 as i64);
            let product = _mm256_maddubs_epi16(_mm256_shuffle_epi8(columns, weights), pixels);
            let words = _mm256_srli_epi16::<7>(_mm256_add_epi16(product, rest));
            let words = _mm256_or_si256(words, opaque);
            let packed = _mm256_permute4x64_epi64::<0b1000>(_mm256_packus_epi16(words, words));
            // SAFETY: four pixels are the 16 bytes this writes.
            unsafe {
                _mm_storeu_si128(into.as_mut_ptr().cast(), _mm256_castsi256_si128(packed));
            }
        }
        squeeze_plain(left, from, columns_left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scaled(pixels: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
        let source = Packed {
            pixels,
            stride: from.0 as usize * 4,
            width: from.0,
            height: from.1,
        };
        let mut into = vec![0; (to.0 * to.1 * 4) as usize];
        let clip = [0, 0, to.0, to.1];
        Scaler::default().swapped(source, to, clip, &mut into, to.0 as usize * 4);
        into
    }

    /// A picture with a different value in every byte's neighbourhood.
    fn noise((width, height): (u32, u32)) -> Vec<u8> {
        (0..width * height * 4)
            .map(|at| (at.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect()
    }

    /// The shared desktop shows the preview, which is made from the desktop
    /// again: at half its size, at two thirds, at a third, at a size of no
    /// even ratio and at its own.
    #[test]
    fn a_flat_colour_stays_exact_through_sixty_rounds_of_self_capture() {
        let desktop = (192, 108);
        for [r, g, b] in [
            [49, 51, 56],
            [24, 24, 24],
            [1, 1, 1],
            [127, 127, 127],
            [255, 255, 255],
            [220, 45, 93],
            [0, 255, 0],
        ] {
            for preview in [(96, 54), (128, 72), (64, 36), (106, 58), (22, 12), desktop] {
                // A captured pixel's fourth byte needn't be its alpha.
                let mut screen = [b, g, r, 0].repeat((desktop.0 * desktop.1) as usize);
                for round in 1..=60 {
                    let frame = scaled(&screen, desktop, preview);
                    assert!(
                        frame.as_chunks().0.iter().all(|p| *p == [r, g, b, 255]),
                        "{:?} at {preview:?} in round {round}",
                        [r, g, b]
                    );
                    screen = scaled(&frame, preview, desktop);
                    assert!(
                        screen.as_chunks().0.iter().all(|p| *p == [b, g, r, 255]),
                        "{:?} drawn from {preview:?} in round {round}",
                        [r, g, b]
                    );
                }
            }
        }
    }

    /// Point sampling keeps or drops a thin line whole.
    #[test]
    fn thin_lines_blend_into_their_surroundings() {
        for (from, to) in [(12, 6), (12, 4), (12, 8)] {
            let line: Vec<u8> = (0..from * from)
                .flat_map(|at| [if at % from == 4 { 240 } else { 0 }; 4])
                .collect();
            let scaled = scaled(&line, (from, from), (to, to));
            let scaled = &scaled[..to as usize * 4];
            let greys = scaled.as_chunks::<4>().0.iter().map(|p| p[0]);
            let (most, sum) = greys.fold((0, 0), |(most, sum), grey| {
                (most.max(grey), sum + u32::from(grey))
            });
            assert!((40..240).contains(&most), "{from} to {to}: {scaled:?}");
            // As much light as the line had, for its share of the pixels.
            let share = 240 * to / from;
            assert!(
                sum.abs_diff(share) <= share / 2,
                "{from} to {to}: {scaled:?}"
            );
        }
    }

    #[test]
    fn a_clip_is_the_same_part_of_the_whole_picture() {
        let from = (31, 17);
        let pixels = noise(from);
        let source = Packed {
            pixels: &pixels,
            stride: from.0 as usize * 4,
            width: from.0,
            height: from.1,
        };
        for to in [(31, 17), (62, 34), (47, 20), (20, 11), (7, 3), (1, 1)] {
            let whole = scaled(&pixels, from, to);
            for clip in [
                [0, 0, 1, 1],
                [to.0 / 3, to.1 / 3, to.0 / 2, to.1 / 2],
                [to.0 - 1, 0, 1, to.1],
                [0, to.1 - 1, to.0, 1],
            ] {
                let [x, y, width, height] = clip.map(|side| side as usize);
                // The rows go on past the clip, and the last one stops at it.
                let stride = to.0 as usize * 4 + 8;
                let length = (height.max(1) - 1) * stride + width * 4;
                let mut part = vec![7; length];
                Scaler::default().swapped(source, to, clip, &mut part, stride);
                for (row, part) in part.chunks(stride).enumerate() {
                    let at = ((y + row) * to.0 as usize + x) * 4;
                    assert_eq!(
                        part[..width * 4],
                        whole[at..at + width * 4],
                        "{to:?} {clip:?}"
                    );
                    assert!(part[width * 4..].iter().all(|&byte| byte == 7));
                }
            }
        }
    }

    #[test]
    fn every_size_goes_to_every_size() {
        for from in [(1, 1), (1, 5), (2, 1), (3, 2), (7, 9)] {
            let pixels = [9, 9, 9, 9].repeat((from.0 * from.1) as usize);
            for to in [(1, 1), (2, 3), (5, 1), (16, 16)] {
                let scaled = scaled(&pixels, from, to);
                assert!(scaled.as_chunks().0.iter().all(|p| *p == [9, 9, 9, 255]));
            }
        }
    }
}
