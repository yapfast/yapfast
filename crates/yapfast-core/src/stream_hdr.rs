//! Converts decoded BT.2100 video to the limited-range BT.601 I420 used
//! by the stream's preview, viewer and clip recorder.

use std::sync::OnceLock;

use super::Picture;
use crate::picture::I420;

const LUT_SIZE: usize = 4096;
pub(super) const PQ: i32 = 1;
const HLG: i32 = 2;

fn rgb2020(y: f32, cb: f32, cr: f32) -> [f32; 3] {
    [
        y + 1.4746 * cr,
        y - 0.164553 * cb - 0.571353 * cr,
        y + 1.8814 * cb,
    ]
}

fn lookup(table: &[f32; LUT_SIZE], x: f32) -> f32 {
    table[(x.clamp(0.0, 1.0) * (LUT_SIZE - 1) as f32 + 0.5) as usize]
}

fn table(f: impl Fn(f32) -> f32) -> [f32; LUT_SIZE] {
    std::array::from_fn(|i| f(i as f32 / (LUT_SIZE - 1) as f32))
}

fn pq(x: f32) -> f32 {
    let p = x.powf(1.0 / 78.84375);
    // PQ EOTF, in units of 100 nits.
    100.0 * ((p - 0.8359375).max(0.0) / (18.851563 - 18.6875 * p)).powf(1.0 / 0.15930176)
}

fn hlg(x: f32) -> f32 {
    if x <= 0.5 {
        x * x / 3.0
    } else {
        (((x - 0.5599107) / 0.17883277).exp() + 0.28466892) / 12.0
    }
}

fn srgb(x: f32) -> f32 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

static SRGB: OnceLock<[f32; LUT_SIZE]> = OnceLock::new();

fn to_display_sdr(rgb: [f32; 3], srgb: &[f32; LUT_SIZE]) -> [f32; 3] {
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    let gain = 1.0 / (1.0 + (2.0 * peak - 1.0).max(0.0));
    // The shoulder approaches display white while remaining continuous at 50 nits.
    let gain = gain * (2.0 - gain);
    rgb.map(|x| lookup(srgb, x * gain))
}

struct ToneMap {
    linear: &'static [f32; LUT_SIZE],
    hlg_gamma: Option<&'static [f32; LUT_SIZE]>,
    srgb: &'static [f32; LUT_SIZE],
}

impl ToneMap {
    fn new(transfer: i32) -> Option<Self> {
        static PQ_LINEAR: OnceLock<[f32; LUT_SIZE]> = OnceLock::new();
        static HLG_LINEAR: OnceLock<[f32; LUT_SIZE]> = OnceLock::new();
        static HLG_GAMMA: OnceLock<[f32; LUT_SIZE]> = OnceLock::new();
        let (linear, hlg_gamma) = match transfer {
            PQ => (PQ_LINEAR.get_or_init(|| table(pq)), None),
            HLG => (
                HLG_LINEAR.get_or_init(|| table(hlg)),
                Some(HLG_GAMMA.get_or_init(|| table(|x| x.powf(0.2)))),
            ),
            _ => return None,
        };
        Some(Self {
            linear,
            hlg_gamma,
            srgb: SRGB.get_or_init(|| table(srgb)),
        })
    }

    fn map(&self, y: f32, cb: f32, cr: f32) -> [f32; 3] {
        let [mut r, mut g, mut b] = rgb2020(y, cb, cr).map(|x| lookup(self.linear, x));
        // Apply the reference 1,000-nit HLG display's OOTF before tone mapping.
        if let Some(gamma) = self.hlg_gamma {
            let luma = 0.2627 * r + 0.6780 * g + 0.0593 * b;
            let gain = lookup(gamma, luma) * 10.0;
            r *= gain;
            g *= gain;
            b *= gain;
        }
        // Convert linear BT.2020 primaries to sRGB. Scale all three channels
        // together with a shoulder above 50 nits, retaining highlight detail.
        let rgb = [
            1.660491 * r - 0.587641 * g - 0.072850 * b,
            -0.124550 * r + 1.132_9 * g - 0.008349 * b,
            -0.018151 * r - 0.100579 * g + 1.118_73 * b,
        ];
        to_display_sdr(rgb, self.srgb)
    }
}

#[cfg(windows)]
fn half_value(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let fraction = u32::from(bits & 1023);
    match (bits >> 10) & 31 {
        0 => {
            let x = fraction as f32 * (1.0 / 16_777_216.0);
            if sign != 0 { -x } else { x }
        }
        31 => 0.0,
        exponent => f32::from_bits(sign | ((u32::from(exponent) + 112) << 23) | (fraction << 13)),
    }
}

/// Converts Windows' linear FP16 scRGB to P010 BT.2020 PQ and an SDR
/// preview/fallback. Both use the same sampled pixels and one size.
#[cfg(windows)]
pub(crate) fn from_scrgb(
    source: &[u16],
    stride: usize,
    (source_w, source_h): (usize, usize),
    sdr: &mut livekit::webrtc::video_frame::I420Buffer,
    p010: &mut Vec<u8>,
) {
    use livekit::webrtc::video_frame::VideoBuffer;

    static INVERSE_PQ: OnceLock<[f32; LUT_SIZE]> = OnceLock::new();
    let pq_curve = INVERSE_PQ.get_or_init(|| {
        // Index by the square root of luminance for more precision in shadows.
        table(|x| {
            let y = (x * x).powf(0.15930176);
            ((0.8359375 + 18.851563 * y) / (1.0 + 18.6875 * y)).powf(78.84375)
        })
    });
    let srgb_curve = SRGB.get_or_init(|| table(srgb));
    let (w, h) = (sdr.width() as usize, sdr.height() as usize);
    let (ys, us, vs) = sdr.strides();
    let (y8, u8, v8) = sdr.data_mut();
    p010.resize(w * h * 3, 0);
    let (y10, uv10) = p010.split_at_mut(w * h * 2);
    let store = |plane: &mut [u8], index: usize, code: f32| {
        plane[index * 2..index * 2 + 2]
            .copy_from_slice(&((code.round() as u16) << 6).to_le_bytes());
    };
    let encode = |[r, g, b]: [f32; 3], kr: f32, kb: f32| {
        let y = kr * r + (1.0 - kr - kb) * g + kb * b;
        (
            y,
            (b - y) / (2.0 * (1.0 - kb)),
            (r - y) / (2.0 * (1.0 - kr)),
        )
    };
    for cy in 0..h / 2 {
        for cx in 0..w / 2 {
            let mut chroma = [0.0; 4];
            for row in 2 * cy..2 * cy + 2 {
                let start = row * source_h / h * stride;
                for x in 2 * cx..2 * cx + 2 {
                    let i = start + x * source_w / w * 4;
                    let [r, g, b] = [source[i], source[i + 1], source[i + 2]].map(half_value);
                    // Linear Rec.709 to linear Rec.2020, then nits / 10,000.
                    let pq = [
                        0.627404 * r + 0.329283 * g + 0.043313 * b,
                        0.069097 * r + 0.91954 * g + 0.011362 * b,
                        0.016391 * r + 0.088013 * g + 0.895595 * b,
                    ]
                    .map(|c| lookup(pq_curve, (0.008 * c).max(0.0).sqrt()));
                    let (luma, cb, cr) = encode(pq, 0.2627, 0.0593);
                    store(y10, row * w + x, 64.0 + 876.0 * luma);
                    chroma[0] += cb;
                    chroma[1] += cr;

                    let rgb = to_display_sdr([r * 0.8, g * 0.8, b * 0.8], srgb_curve);
                    let (luma, cb, cr) = encode(rgb, 0.299, 0.114);
                    y8[row * ys as usize + x] = (16.0 + 219.0 * luma).round() as u8;
                    chroma[2] += cb;
                    chroma[3] += cr;
                }
            }
            let i = cy * w + cx * 2;
            store(uv10, i, 512.0 + 224.0 * chroma[0]);
            store(uv10, i + 1, 512.0 + 224.0 * chroma[1]);
            u8[cy * us as usize + cx] = (128.0 + 56.0 * chroma[2]).round() as u8;
            v8[cy * vs as usize + cx] = (128.0 + 56.0 * chroma[3]).round() as u8;
        }
    }
}

#[cfg(windows)]
pub(super) fn to_hdr10_rgb(
    picture: &Picture<'_>,
    pixels: &mut Vec<u32>,
    (width, height): (u32, u32),
    turn: crate::picture::Turn,
) {
    let (source_w, source_h) = (picture.width, picture.height);
    let (upright_w, upright_h) = turn.upright(source_w, source_h);
    let [ys, us, vs] = picture.strides;
    let read = |plane: &[u8], stride: u32, x: u32, y: u32| {
        let i = y as usize * stride as usize + x as usize * 2;
        f32::from(u16::from_le_bytes([plane[i], plane[i + 1]]))
    };
    let (black, y_range, uv_range) = if picture.full_range {
        (0.0, 1023.0, 1023.0)
    } else {
        (64.0, 876.0, 896.0)
    };
    let quantize = |x: f32| (x.clamp(0.0, 1.0) * 1023.0).round() as u32;
    pixels.resize(width as usize * height as usize, 0);
    for (dy, row) in pixels.chunks_exact_mut(width as usize).enumerate() {
        let y = dy as u32 * upright_h / height;
        for (dx, out) in row.iter_mut().enumerate() {
            let x = dx as u32 * upright_w / width;
            let x = if turn.flip { upright_w - 1 - x } else { x };
            let (sx, sy) = match turn.turns % 4 {
                0 => (x, y),
                1 => (y, source_h - 1 - x),
                2 => (source_w - 1 - x, source_h - 1 - y),
                _ => (source_w - 1 - y, x),
            };
            let luma = (read(picture.y, ys, sx, sy) - black) / y_range;
            let cb = (read(picture.u, us, sx / 2, sy / 2) - 512.0) / uv_range;
            let cr = (read(picture.v, vs, sx / 2, sy / 2) - 512.0) / uv_range;
            let [r, g, b] = rgb2020(luma, cb, cr).map(quantize);
            *out = r | (g << 10) | (b << 20) | (3 << 30);
        }
    }
}

pub(super) fn to_sdr<'a>(picture: &Picture<'_>, storage: &'a mut Vec<u8>) -> I420<'a> {
    let (depth, transfer, full) = (picture.depth, picture.transfer, picture.full_range);
    let tone_map = ToneMap::new(transfer);
    let (width, height) = (picture.width as usize, picture.height as usize);
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    storage.resize(width * height + 2 * cw * ch, 0);
    let (y, chroma) = storage.split_at_mut(width * height);
    let (u, v) = chroma.split_at_mut(cw * ch);
    let read = |plane: &[u8], stride: u32, x: usize, row: usize| {
        let offset = row * stride as usize;
        if depth == 10 {
            let i = offset + 2 * x;
            u16::from_le_bytes([plane[i], plane[i + 1]]) as f32
        } else {
            plane[offset + x] as f32
        }
    };
    let scale = (1 << (depth - 8)) as f32;
    let (black, y_range, uv_range) = if full {
        (0.0, 256.0 * scale - 1.0, 256.0 * scale - 1.0)
    } else {
        (16.0 * scale, 219.0 * scale, 224.0 * scale)
    };
    let center = 128.0 * scale;
    let [ys, us, vs] = picture.strides;
    let encode_y = |luma: f32| (16.0 + 219.0 * luma.clamp(0.0, 1.0)).round() as u8;
    let encode_uv = |c: f32| (128.0 + 224.0 * c.clamp(-0.5, 0.5)).round() as u8;
    for cy in 0..ch {
        for cx in 0..cw {
            let cb = (read(picture.u, us, cx, cy) - center) / uv_range;
            let cr = (read(picture.v, vs, cx, cy) - center) / uv_range;
            let (mut sum_cb, mut sum_cr, mut count) = (0.0, 0.0, 0.0);
            for row in 2 * cy..(2 * cy + 2).min(height) {
                for x in 2 * cx..(2 * cx + 2).min(width) {
                    let luma = (read(picture.y, ys, x, row) - black) / y_range;
                    let (luma, cb, cr) = if let Some(tone_map) = &tone_map {
                        let [r, g, b] = tone_map.map(luma, cb, cr);
                        let y = 0.299 * r + 0.587 * g + 0.114 * b;
                        (y, (b - y) / 1.772, (r - y) / 1.402)
                    } else {
                        (luma, cb, cr)
                    };
                    y[row * width + x] = encode_y(luma);
                    sum_cb += cb;
                    sum_cr += cr;
                    count += 1.0;
                }
            }
            u[cy * cw + cx] = encode_uv(sum_cb / count);
            v[cy * cw + cx] = encode_uv(sum_cr / count);
        }
    }
    I420 {
        width: picture.width,
        height: picture.height,
        y,
        u,
        v,
        strides: [picture.width, cw as u32, cw as u32],
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use livekit::webrtc::video_frame::I420Buffer;

    #[test]
    fn encodes_linear_scrgb_instead_of_upconverting_sdr() {
        let mut sdr = I420Buffer::new(2, 2);
        let mut p010 = Vec::new();
        // Linear scRGB values 0, 1, 4 and 16 correspond to 0, 80, 320
        // and 1,280 nits. Give their alpha a different value.
        let mut pixels = Vec::new();
        for sample in [0u16, 0x3c00, 0x4400, 0x4c00] {
            pixels.extend([sample, sample, sample, 0x3c00]);
        }
        from_scrgb(&pixels, 8, (2, 2), &mut sdr, &mut p010);
        let code = |index: usize| {
            let offset = index * 2;
            u16::from_le_bytes([p010[offset], p010[offset + 1]]) >> 6
        };
        assert_eq!(code(0), 64);
        assert!(code(1).abs_diff(490) <= 2);
        assert!(code(2).abs_diff(614) <= 2);
        assert!(code(3).abs_diff(746) <= 2);
        assert_eq!([code(4), code(5)], [512, 512]);
        let (y, u, v) = sdr.data();
        assert_eq!((y[0], u[0], v[0]), (16, 128, 128));
    }

    #[test]
    fn packs_hdr_pixels_without_tone_mapping_and_orients_them() {
        let write = |values: [u16; 4]| values.map(u16::to_le_bytes);
        let words = write([64, 356, 648, 940]);
        let chroma = 512u16.to_le_bytes();
        let picture = Picture {
            width: 2,
            height: 2,
            y: words.as_flattened(),
            u: &chroma,
            v: &chroma,
            strides: [4, 2, 2],
            depth: 10,
            transfer: PQ,
            full_range: false,
        };
        let mut pixels = Vec::new();
        to_hdr10_rgb(
            &picture,
            &mut pixels,
            (2, 2),
            crate::picture::Turn {
                turns: 1,
                flip: true,
            },
        );
        let pack = |v: u32| v | (v << 10) | (v << 20) | (3 << 30);
        assert_eq!(pixels, [pack(0), pack(682), pack(341), pack(1023)]);
    }
}
