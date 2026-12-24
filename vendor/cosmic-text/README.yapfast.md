# Yapfast's cosmic-text

This is cosmic-text 0.15.0 from crates.io under its original MIT or
Apache-2.0 licence (`LICENSE-MIT`, `LICENSE-APACHE`), without its tests,
benchmarks, sample fonts and screenshots. iced shapes the iced client's text
with it; the root `Cargo.toml` patches it in through `[patch.crates-io]`.

Changes, marked `Yapfast port` in the source:

1. `src/font/fallback/mod.rs`, `src/shape.rs`: `Fallback::missing`, a hook
   called with each cluster of a shaped run that the default, script and
   common fallback fonts have no glyph for. The application names the
   families it chose for the cluster's characters, which are tried next,
   before the rest of the database, and may look for a font for the others.
   Stock, cosmic-text finds fallback fonts only per script, among the fonts
   already loaded, so a character of the Common script (𝔟, ⓒ, ⠃) that none
   of them has drew as a box, and one that some loaded font happened to have
   took that font, whatever it was. The iced client asks the system for a
   font per character (`crates/yapfast-iced-kit/src/fonts.rs`).
2. `src/font/fallback/mod.rs`: the default family, and the script and
   common fallback families, match at the face nearest the text's weight.
   Stock, they matched only a face of exactly that weight, so semibold text
   skipped DM Sans (one variable face, weight 400) and Twemoji as named
   fallbacks and took whichever loaded face came first, such as a Chinese
   font's plain ❤ before Twemoji's.
3. `src/shape.rs`: `set_family_alias`, one family name standing for another
   while shaping. The iced client makes "DM Sans" stand for a theme's body
   face, as Slint's `default-font-family` follows the theme
   (`crates/yapfast-iced-kit/src/fonts.rs`, `set_default_family`).
4. `src/font/system.rs`: `FontSystem::forget_removed_fonts`, which drops
   the cached fonts of faces taken out of the database. Stock, the cache
   keeps every font it loaded, with its data, for as long as the font
   system lives, so a face removed from the database stays in memory. The
   iced client removes the person's own font files' faces when they change
   (`crates/yapfast-iced-kit/src/custom_font.rs`).
5. `src/font/fallback/mod.rs`, `src/shape.rs`: `Fallback::emoji_fallback`
   and `Fallback::is_emoji`. A cluster the application says asks to be an
   emoji (an emoji by default, or with variation selector 16, a keycap, a
   flag) takes the glyph of the emoji families when they have one, ahead of
   the default font's and the script's. Stock, the first font with the
   character won, so DM Sans drew ©️, ↔️ and 1️⃣ as text
   (`crates/yapfast-iced-kit/src/fonts.rs`).
6. `Cargo.toml`, `src/shape.rs`: HarfRust 0.12 and Skrifa 0.44 in place of
   0.3 and 0.37, so they share read-fonts with Swash; `shape_fallback` passes
   the cached plan and the features to `Shaper::shape` through
   `ShapeOptions`, which replaced `shape_with_plan`.
7. `src/swash.rs`: each glyph is scaled from the font's default axes, with
   only its weight set. Swash's `ScaleContext` keeps one buffer of variation
   coordinates for every font, and `ScalerBuilder::variations` only resizes
   it, so an axis the glyph's font has and the key doesn't set kept the
   previous font's value. DM Sans's first axis is `opsz`, which a weight-first
   variable font (Noto CJK, JetBrains Mono) left non-zero: DM Sans glyphs
   drawn after one came out at a larger optical size, a pixel off, and the
   atlas kept them under their key for the rest of the session. The outline
   path also sets the weight now, as the image path did. The test in
   `src/swash.rs` covers it.
8. `src/font/mod.rs`, `src/shape.rs`, `src/swash.rs`, `src/glyph_cache.rs`:
   synthetic obliques and synthetic bolds for text drawn with a fallback
   face that has no italic style or bold weight of its own. `Font::is_italic`
   reads the face's own style and `Font::fakes_bold` compares a requested
   weight of 600 or more with the face's own weight and whether it varies
   along `wght` (Skrifa's attributes and axes, so an upright file added to
   the database under an italic alias still says upright, and a variable
   font's real weights need nothing synthetic). `shape_fallback` sets
   `CacheKeyFlags::FAKE_ITALIC` and `CacheKeyFlags::FAKE_BOLD` on its
   glyphs when the text asks for italic or bold and the face can't draw
   it, leaving emoji clusters upright and light; swash skews `FAKE_ITALIC`
   glyphs 14° and emboldens `FAKE_BOLD` ones by a twenty-fourth of their
   size, as FreeType's synthetic bold does. The iced client adds its
   fallback script faces under aliases with both an upright and an italic
   entry (`load_face` in `crates/yapfast-iced-kit/src/fonts.rs`), which
   suit the shaper's preference for the text's own style, so italic and
   bold Cyrillic, Japanese and other scripts DM Sans lacks used to draw
   upright and at regular weight beside slanted, bold Latin.
