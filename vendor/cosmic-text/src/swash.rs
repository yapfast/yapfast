// SPDX-License-Identifier: MIT OR Apache-2.0

#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
use core::fmt;
use swash::scale::{Render, Source, StrikeWith};
use swash::scale::{ScaleContext, image::Content};
use swash::zeno::{Format, Vector};

use crate::{CacheKey, CacheKeyFlags, Color, FontSystem, HashMap};

pub use swash::scale::image::{Content as SwashContent, Image as SwashImage};
pub use swash::zeno::{Angle, Command, Placement, Transform};

/// Outline antialiasing for the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontSmoothing {
    None,
    #[default]
    Grayscale,
    Subpixel,
}

#[cfg(feature = "std")]
static WINDOW_FONT_SMOOTHING: std::sync::OnceLock<FontSmoothing> = std::sync::OnceLock::new();

/// Select the mode before creating the renderer.
#[cfg(feature = "std")]
pub fn set_window_font_smoothing(mode: FontSmoothing) {
    let _ = WINDOW_FONT_SMOOTHING.set(mode);
}

/// The mode selected at startup.
#[cfg(feature = "std")]
pub fn window_font_smoothing() -> FontSmoothing {
    WINDOW_FONT_SMOOTHING.get().copied().unwrap_or_default()
}

/// A scaler for `cache_key`'s glyphs of `font`, at the key's size and weight,
/// every other axis at its default.
fn scaler<'a>(
    context: &'a mut ScaleContext,
    font: &'a crate::Font,
    cache_key: CacheKey,
) -> swash::scale::Scaler<'a> {
    // Yapfast port: the context keeps one buffer of variation coordinates for
    // every font it scales, and `variations` only resizes it, so an axis this
    // font has but the key doesn't set kept the last font's value. DM Sans's
    // first axis is `opsz`, and a weight a Noto variable font put there drew
    // DM Sans at a larger optical size: narrower, hinted to another pixel row.
    let mut builder = context
        .builder(font.as_swash())
        .size(f32::from_bits(cache_key.font_size_bits))
        .hint(!cache_key.flags.contains(CacheKeyFlags::DISABLE_HINTING))
        .normalized_coords(core::iter::empty::<swash::NormalizedCoord>());
    if let Some(variation) = font
        .as_swash()
        .variations()
        .find_by_tag(swash::Tag::from_be_bytes(*b"wght"))
    {
        builder = builder.variations(core::iter::once(swash::Setting {
            tag: swash::Tag::from_be_bytes(*b"wght"),
            value: f32::from(cache_key.font_weight.0)
                .clamp(variation.min_value(), variation.max_value()),
        }));
    }
    builder.build()
}

/// Yapfast port: how much a glyph with `FAKE_BOLD` is emboldened, in pixels:
/// about a 24th of the size, as FreeType's synthetic bold does; zero for
/// glyphs with their real weight.
fn synthetic_bold(cache_key: CacheKey) -> f32 {
    if cache_key.flags.contains(CacheKeyFlags::FAKE_BOLD) {
        f32::from_bits(cache_key.font_size_bits) / 24.0
    } else {
        0.0
    }
}

fn swash_image(
    font_system: &mut FontSystem,
    context: &mut ScaleContext,
    cache_key: CacheKey,
    mask_mode: FontSmoothing,
) -> Option<SwashImage> {
    let Some(font) = font_system.get_font(cache_key.font_id, cache_key.font_weight) else {
        log::warn!("did not find font {:?}", cache_key.font_id);
        return None;
    };

    let mut scaler = scaler(context, &font, cache_key);

    // Compute the fractional offset-- you'll likely want to quantize this
    // in a real renderer
    let offset = if cache_key.flags.contains(CacheKeyFlags::PIXEL_FONT) {
        Vector::new(
            cache_key.x_bin.as_float().round() + 1.0,
            cache_key.y_bin.as_float().round(),
        )
    } else {
        Vector::new(cache_key.x_bin.as_float(), cache_key.y_bin.as_float())
    };

    // Select our source order
    let mut image = Render::new(&[
        // Color outline with the first palette
        Source::ColorOutline(0),
        // Color bitmap with best fit selection mode
        Source::ColorBitmap(StrikeWith::BestFit),
        // Standard scalable outline
        Source::Outline,
    ])
    // Select a subpixel format
    .format(
        if mask_mode == FontSmoothing::Subpixel
            && !cache_key.flags.contains(CacheKeyFlags::PIXEL_FONT)
        {
            // A third of a pixel per channel, as ClearType samples. zeno
            // moves the outline by these offsets, so red's positive one
            // samples left of the pixel's centre, where an RGB panel's red
            // stripe is; its stock `Format::Subpixel` (-0.3, 0, 0.3) is BGR.
            Format::CustomSubpixel([1.0 / 3.0, 0.0, -1.0 / 3.0])
        } else {
            Format::Alpha
        },
    )
    // Apply the fractional offset
    .offset(offset)
    .embolden(synthetic_bold(cache_key))
    .transform(if cache_key.flags.contains(CacheKeyFlags::FAKE_ITALIC) {
        Some(Transform::skew(
            Angle::from_degrees(14.0),
            Angle::from_degrees(0.0),
        ))
    } else {
        None
    })
    // Render the image
    .render(&mut scaler, cache_key.glyph_id)?;
    if image.content == Content::Mask {
        match mask_mode {
            FontSmoothing::None => {
                for coverage in &mut image.data {
                    *coverage = u8::from(*coverage >= 128) * 255;
                }
            }
            FontSmoothing::Grayscale => {}
            FontSmoothing::Subpixel => {
                // Pixel fonts use equal RGB coverage in the four-byte mask atlas.
                image.data = image.data.iter().flat_map(|&a| [a, a, a, 0]).collect();
                image.content = Content::SubpixelMask;
            }
        }
    }
    Some(image)
}

fn swash_outline_commands(
    font_system: &mut FontSystem,
    context: &mut ScaleContext,
    cache_key: CacheKey,
) -> Option<Box<[swash::zeno::Command]>> {
    use swash::zeno::PathData as _;

    let Some(font) = font_system.get_font(cache_key.font_id, cache_key.font_weight) else {
        log::warn!("did not find font {:?}", cache_key.font_id);
        return None;
    };

    let mut scaler = scaler(context, &font, cache_key);

    // Scale the outline
    let mut outline = scaler
        .scale_outline(cache_key.glyph_id)
        .or_else(|| scaler.scale_color_outline(cache_key.glyph_id))?;

    let bold = synthetic_bold(cache_key);
    if bold > 0.0 {
        outline.embolden(bold, bold);
    }

    if cache_key.flags.contains(CacheKeyFlags::FAKE_ITALIC) {
        outline.transform(&Transform::skew(
            Angle::from_degrees(14.0),
            Angle::from_degrees(0.0),
        ));
    }

    // Get the path information of the outline
    let path = outline.path();

    // Return the commands
    Some(path.commands().collect())
}

/// Cache for rasterizing with the swash scaler
pub struct SwashCache {
    context: ScaleContext,
    mask_mode: FontSmoothing,
    pub image_cache: HashMap<CacheKey, Option<SwashImage>>,
    pub outline_command_cache: HashMap<CacheKey, Option<Box<[swash::zeno::Command]>>>,
}

impl fmt::Debug for SwashCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad("SwashCache { .. }")
    }
}

impl SwashCache {
    /// Create a new swash cache
    pub fn new() -> Self {
        Self {
            context: ScaleContext::new(),
            mask_mode: FontSmoothing::Grayscale,
            image_cache: HashMap::default(),
            outline_command_cache: HashMap::default(),
        }
    }

    /// Create a cache for the window's selected antialiasing mode.
    #[cfg(feature = "std")]
    pub fn for_window(supports_subpixel: bool) -> Self {
        Self {
            mask_mode: match window_font_smoothing() {
                FontSmoothing::Subpixel if !supports_subpixel => FontSmoothing::Grayscale,
                mode => mode,
            },
            ..Self::new()
        }
    }

    /// Create a swash Image from a cache key, without caching results
    pub fn get_image_uncached(
        &mut self,
        font_system: &mut FontSystem,
        cache_key: CacheKey,
    ) -> Option<SwashImage> {
        swash_image(font_system, &mut self.context, cache_key, self.mask_mode)
    }

    /// Create a swash Image from a cache key, caching results
    pub fn get_image(
        &mut self,
        font_system: &mut FontSystem,
        cache_key: CacheKey,
    ) -> &Option<SwashImage> {
        self.image_cache.entry(cache_key).or_insert_with(|| {
            swash_image(font_system, &mut self.context, cache_key, self.mask_mode)
        })
    }

    /// Creates outline commands
    pub fn get_outline_commands(
        &mut self,
        font_system: &mut FontSystem,
        cache_key: CacheKey,
    ) -> Option<&[swash::zeno::Command]> {
        self.outline_command_cache
            .entry(cache_key)
            .or_insert_with(|| swash_outline_commands(font_system, &mut self.context, cache_key))
            .as_deref()
    }

    /// Creates outline commands, without caching results
    pub fn get_outline_commands_uncached(
        &mut self,
        font_system: &mut FontSystem,
        cache_key: CacheKey,
    ) -> Option<Box<[swash::zeno::Command]>> {
        swash_outline_commands(font_system, &mut self.context, cache_key)
    }

    /// Enumerate pixels in an Image, use `with_image` for better performance
    pub fn with_pixels<F: FnMut(i32, i32, Color)>(
        &mut self,
        font_system: &mut FontSystem,
        cache_key: CacheKey,
        base: Color,
        mut f: F,
    ) {
        if let Some(image) = self.get_image(font_system, cache_key) {
            let x = image.placement.left;
            let y = -image.placement.top;

            match image.content {
                Content::Mask => {
                    let mut i = 0;
                    for off_y in 0..image.placement.height as i32 {
                        for off_x in 0..image.placement.width as i32 {
                            //TODO: blend base alpha?
                            f(
                                x + off_x,
                                y + off_y,
                                Color((u32::from(image.data[i]) << 24) | base.0 & 0xFF_FF_FF),
                            );
                            i += 1;
                        }
                    }
                }
                Content::Color => {
                    let mut i = 0;
                    for off_y in 0..image.placement.height as i32 {
                        for off_x in 0..image.placement.width as i32 {
                            //TODO: blend base alpha?
                            f(
                                x + off_x,
                                y + off_y,
                                Color::rgba(
                                    image.data[i],
                                    image.data[i + 1],
                                    image.data[i + 2],
                                    image.data[i + 3],
                                ),
                            );
                            i += 4;
                        }
                    }
                }
                Content::SubpixelMask => {
                    log::warn!("TODO: SubpixelMask");
                }
            }
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    /// Yapfast port: a glyph rasterized after another variable font's comes
    /// out as it does in a fresh context.
    #[test]
    fn a_glyph_keeps_none_of_the_last_fonts_axes() {
        let mut db = fontdb::Database::new();
        db.load_font_data(
            include_bytes!("../../../assets/fonts/dm-sans/DMSans[opsz,wght].ttf").to_vec(),
        );
        let id = db.faces().next().expect("DM Sans loads").id;
        let mut fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        let font = fonts.get_font(id, fontdb::Weight::NORMAL).expect("DM Sans");
        let glyph = font.as_swash().charmap().map('n');
        let (key, _, _) = CacheKey::new(
            id,
            glyph,
            14.0,
            (0.0, 0.0),
            fontdb::Weight::NORMAL,
            CacheKeyFlags::empty(),
        );
        let fresh = swash_image(
            &mut fonts,
            &mut ScaleContext::new(),
            key,
            FontSmoothing::Grayscale,
        )
        .expect("an image");

        // A context whose last font left DM Sans's first axis, `opsz`, at
        // its maximum, as a weight-first variable font's weight does.
        let mut context = ScaleContext::new();
        context
            .builder(font.as_swash())
            .normalized_coords([1i16 << 14])
            .build();
        let after = swash_image(&mut fonts, &mut context, key, FontSmoothing::Grayscale)
            .expect("an image");

        assert_eq!(
            (after.placement.left, after.placement.top),
            (fresh.placement.left, fresh.placement.top)
        );
        assert_eq!(
            (after.placement.width, after.placement.height),
            (fresh.placement.width, fresh.placement.height)
        );
        assert!(after.data == fresh.data, "the glyph's pixels changed");
    }
}
