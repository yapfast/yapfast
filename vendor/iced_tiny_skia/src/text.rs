use crate::core::alignment;
use crate::core::text::{Alignment, Shaping};
use crate::core::{Color, Font, Pixels, Point, Rectangle, Transformation};
use crate::graphics::text::cache::{self, Cache};
use crate::graphics::text::editor;
use crate::graphics::text::font_system;
use crate::graphics::text::paragraph;

use rustc_hash::FxHashMap;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::hash_map;

#[derive(Debug)]
pub struct Pipeline {
    glyph_cache: GlyphCache,
    cache: RefCell<Cache>,
    // Yapfast port (patch 16): one scaler context for every glyph drawn,
    // so its fonts and hinting instances stay between draws; see `draw`.
    swash: cosmic_text::SwashCache,
}

impl Pipeline {
    pub fn new() -> Self {
        Pipeline {
            glyph_cache: GlyphCache::default(),
            cache: RefCell::new(Cache::new()),
            swash: cosmic_text::SwashCache::for_window(true),
        }
    }

    // TODO: Shared engine
    #[allow(dead_code)]
    pub fn load_font(&mut self, bytes: Cow<'static, [u8]>) {
        font_system()
            .write()
            .expect("Write font system")
            .load_font(bytes);

        self.cache = RefCell::new(Cache::new());
    }

    pub fn draw_paragraph(
        &mut self,
        paragraph: &paragraph::Weak,
        position: Point,
        color: Color,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_bounds: Rectangle,
        transformation: Transformation,
    ) {
        let Some(paragraph) = paragraph.upgrade() else {
            return;
        };

        let mut font_system = font_system().write().expect("Write font system");

        draw(
            font_system.raw(),
            &mut self.glyph_cache,
            &mut self.swash,
            paragraph.buffer(),
            position,
            color,
            pixels,
            clip_bounds,
            transformation,
        );
    }

    pub fn draw_editor(
        &mut self,
        editor: &editor::Weak,
        position: Point,
        color: Color,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_bounds: Rectangle,
        transformation: Transformation,
    ) {
        let Some(editor) = editor.upgrade() else {
            return;
        };

        let mut font_system = font_system().write().expect("Write font system");

        draw(
            font_system.raw(),
            &mut self.glyph_cache,
            &mut self.swash,
            editor.buffer(),
            position,
            color,
            pixels,
            clip_bounds,
            transformation,
        );
    }

    pub fn draw_cached(
        &mut self,
        content: &str,
        bounds: Rectangle,
        color: Color,
        size: Pixels,
        line_height: Pixels,
        font: Font,
        align_x: Alignment,
        align_y: alignment::Vertical,
        shaping: Shaping,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_bounds: Rectangle,
        transformation: Transformation,
    ) {
        let line_height = f32::from(line_height);

        let mut font_system = font_system().write().expect("Write font system");
        let font_system = font_system.raw();

        let key = cache::Key {
            bounds: bounds.size(),
            content,
            font,
            size: size.into(),
            line_height,
            shaping,
            align_x,
        };

        let (_, entry) = self.cache.get_mut().allocate(font_system, key);

        let width = entry.min_bounds.width;
        let height = entry.min_bounds.height;

        let x = match align_x {
            Alignment::Default | Alignment::Left | Alignment::Justified => {
                bounds.x
            }
            Alignment::Center => bounds.x - width / 2.0,
            Alignment::Right => bounds.x - width,
        };

        let y = match align_y {
            alignment::Vertical::Top => bounds.y,
            alignment::Vertical::Center => bounds.y - height / 2.0,
            alignment::Vertical::Bottom => bounds.y - height,
        };

        draw(
            font_system,
            &mut self.glyph_cache,
            &mut self.swash,
            &entry.buffer,
            Point::new(x, y),
            color,
            pixels,
            clip_bounds,
            transformation,
        );
    }

    pub fn draw_raw(
        &mut self,
        buffer: &cosmic_text::Buffer,
        position: Point,
        color: Color,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_bounds: Rectangle,
        transformation: Transformation,
    ) {
        let mut font_system = font_system().write().expect("Write font system");

        draw(
            font_system.raw(),
            &mut self.glyph_cache,
            &mut self.swash,
            buffer,
            position,
            color,
            pixels,
            clip_bounds,
            transformation,
        );
    }

    pub fn trim_cache(&mut self) {
        self.cache.get_mut().trim();
        self.glyph_cache.trim();
    }
}

fn draw(
    font_system: &mut cosmic_text::FontSystem,
    glyph_cache: &mut GlyphCache,
    swash: &mut cosmic_text::SwashCache,
    buffer: &cosmic_text::Buffer,
    position: Point,
    color: Color,
    pixels: &mut tiny_skia::PixmapMut<'_>,
    clip_bounds: Rectangle,
    transformation: Transformation,
) {
    let position = position * transformation;

    // Yapfast port (patch 16): the pipeline's scaler context. Stock made a
    // new one for each text drawn, so each glyph not yet in the glyph cache
    // set up its font's hinting anew (running the font's programs), which
    // cost several times the glyph's own rasterizing.

    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let physical_glyph = glyph.physical(
                (position.x, position.y),
                transformation.scale_factor(),
            );

            let glyph_color = glyph.color_opt.map(from_color).unwrap_or(color);
            if let Some((buffer, placement)) = glyph_cache.allocate(
                physical_glyph.cache_key,
                font_system,
                swash,
            ) {
                let opacity = color.a
                    * glyph
                        .color_opt
                        .map(|c| c.a() as f32 / 255.0)
                        .unwrap_or(1.0);

                let x = physical_glyph.x + placement.left;
                let y = physical_glyph.y - placement.top
                    + (run.line_y * transformation.scale_factor()).round() as i32;
                let opacity = (opacity.clamp(0.0, 1.0) * 256.0) as u32;

                match buffer {
                    GlyphPixels::Premultiplied(data) => crate::blit::blit(
                        bytemuck::cast_slice(data),
                        placement.width,
                        placement.height,
                        x,
                        y,
                        clip_bounds,
                        None,
                        [0.0; 4],
                        opacity,
                        false,
                        pixels,
                    ),
                    GlyphPixels::Mask(mask) | GlyphPixels::Subpixel(mask) => {
                        let [r, g, b, _] = glyph_color.into_rgba8();
                        crate::blit::glyph(
                            mask,
                            matches!(buffer, GlyphPixels::Subpixel(_)),
                            placement.width,
                            placement.height,
                            x,
                            y,
                            clip_bounds,
                            [b, g, r],
                            opacity,
                            pixels,
                        );
                    }
                }
            }
        }
    }
}

fn from_color(color: cosmic_text::Color) -> Color {
    let [r, g, b, a] = color.as_rgba();

    Color::from_rgba8(r, g, b, a as f32 / 255.0)
}

#[derive(Debug, Clone)]
enum GlyphPixels {
    Premultiplied(Vec<u32>),
    Mask(Vec<u8>),
    Subpixel(Vec<u8>),
}

// Yapfast port (patch 50): keep one coverage mask across all text
// colours. The use bit replaces a second hash table of the same keys.
#[derive(Debug, Clone)]
struct Glyph {
    pixels: GlyphPixels,
    placement: cosmic_text::Placement,
    used: bool,
}

#[derive(Debug, Clone, Default)]
struct GlyphCache {
    entries: FxHashMap<cosmic_text::CacheKey, Glyph>,
    recently_used: usize,
    trim_count: usize,
}

impl GlyphCache {
    const TRIM_INTERVAL: usize = 300;
    const CAPACITY_LIMIT: usize = 16 * 1024;

    fn allocate(
        &mut self,
        cache_key: cosmic_text::CacheKey,
        font_system: &mut cosmic_text::FontSystem,
        swash: &mut cosmic_text::SwashCache,
    ) -> Option<(&GlyphPixels, cosmic_text::Placement)> {
        let glyph = match self.entries.entry(cache_key) {
            hash_map::Entry::Occupied(entry) => entry.into_mut(),
            hash_map::Entry::Vacant(entry) => {
                let image = swash.get_image_uncached(font_system, cache_key)?;
                if image.placement.width == 0 || image.placement.height == 0 {
                    return None;
                }
                let pixels = match image.content {
                    cosmic_text::SwashContent::Mask => GlyphPixels::Mask(image.data),
                    cosmic_text::SwashContent::SubpixelMask => GlyphPixels::Subpixel(image.data),
                    cosmic_text::SwashContent::Color => {
                        let buffer = image.data.chunks_exact(4).map(|p| {
                            bytemuck::cast(tiny_skia::ColorU8::from_rgba(p[2], p[1], p[0], p[3])
                                .premultiply())
                        }).collect();
                        GlyphPixels::Premultiplied(buffer)
                    }
                };
                entry.insert(Glyph { pixels, placement: image.placement, used: false })
            }
        };
        if !glyph.used {
            glyph.used = true;
            self.recently_used += 1;
        }
        Some((&glyph.pixels, glyph.placement))
    }

    pub fn trim(&mut self) {
        if self.trim_count > Self::TRIM_INTERVAL
            || self.recently_used >= Self::CAPACITY_LIMIT
        {
            self.entries.retain(|_, glyph| std::mem::take(&mut glyph.used));
            self.entries.shrink_to(Self::CAPACITY_LIMIT);
            self.recently_used = 0;
            self.trim_count = 0;
        } else {
            self.trim_count += 1;
        }
    }
}
