# Yapfast's cryoglyph

This is cryoglyph 0.1.0 from crates.io under its original Apache-2.0,
MIT or Zlib license. The root `Cargo.toml` selects this copy through
`[patch.crates-io]`. iced's wgpu renderer uses it to cache and draw glyphs.

- `src/cache.rs` enables the subpixel shader and dual-source blending
  when Subpixel is selected and the wgpu device supports it.
- `src/text_atlas.rs` stores RGB coverage in an RGBA8 mask atlas in
  Subpixel mode. None and Grayscale use the existing single-channel atlas.
- `src/text_render.rs` uploads subpixel masks to the mask atlas.
- `src/subpixel.wgsl` blends the foreground and destination separately
  for each RGB channel. Color glyphs keep ordinary source-over blending.

`vendor/cosmic-text/src/swash.rs` rasterizes the masks.
`vendor/iced_wgpu/src/window/compositor.rs` requests the wgpu feature
when the selected adapter supports it, and `vendor/iced_wgpu/src/text.rs`
uses grayscale masks when the feature is unavailable.

`Cargo.toml` asks for lru 0.18 in place of 0.16.
