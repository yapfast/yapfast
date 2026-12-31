# Yapfast's iced_wgpu

This is iced_wgpu 0.14.0 from crates.io under its original MIT licence (as
the crate's manifest declares; the published crate ships no licence file).
The iced client draws with it when its GPU setting is on
(docs/iced-client.md); the root `Cargo.toml` patches it in through
`[patch.crates-io]`.

Changes, marked `Yapfast port` in the source:

- `src/image/atlas.rs`: create the texture and its bind group on the
  first image upload, with enough layers for that upload.
- `src/staging.rs`, `src/buffer.rs`: reclaim excess staging and quad,
  triangle, and image geometry capacity after a two-second grace period.
  Dynamic buffers shrink before their next full write; cached meshes
  upload their smaller geometry again. Unused large layer pools shrink
  after rendering. The image upload belts also release capacity when idle.

- `src/shader/image.wgsl`: an image's rounded edge at `0.5 - d`, as the quad
  shader and tiny-skia have it. Stock, `1.0 - d` put the edge half a pixel
  outside the box, and round avatars came out with flat sides.
- `src/shader/image.wgsl`: the offset passed to `rounded_box_sdf` negated,
  as the quad shader does. Stock, each corner took the opposite corner's
  radius, so a banner round at the top was round at the bottom.
- `src/image/cache.rs`: pictures up to 4K (`MAX_SYNC_SIZE`) are uploaded in
  the frame that draws them.
- `src/image/cache/worker.rs`: waiting image jobs and completed uploads each
  have a 64 MiB payload budget and an item limit. The result budget counts
  the retained handle and the texture size. An otherwise empty queue can
  admit one oversized image; the single active worker's decode and upload
  buffers are separate. Deferred visible requests retry when capacity is
  freed. Unseen draw requests are cancelled; layout-only requests and
  accepted explicit allocation callbacks can complete.
- On Windows, `Renderer::bind_video` and `use_shared_video` let the window
  sample a shared DX12 texture directly. Linux GL copies an imported
  DMA-BUF image into the array texture on the GPU. The video cache holds a lease
  through command completion so the worker cannot overwrite it mid-draw.
- `src/image/video.rs`, `Renderer::draw_video`: video sources upload into
  reusable textures outside the image atlas. The image pipeline still
  handles filtering, clipping and compositing.
- `src/image/atlas.rs`: release trailing empty texture layers after large
  image caches shrink, preserving live entries. A spare layer and a resize
  cooldown limit churn during scrolling or video playback.
- `src/enabled.rs` (new), `src/window/compositor.rs` `with_backend`,
  `src/lib.rs` `Headless::new`: the renderer starts only once
  `set_enabled(true)` says it may, as the app does when its GPU setting is
  on. The client's build has both renderers, and iced's choice between
  them reads only `ICED_BACKEND`; off by default, a CPU start and the
  tests never start a GPU.
- `src/window/compositor.rs` `with_backend`: on Windows, try DX12 alone
  for the GPU window. If it cannot start on a hardware adapter, use the
  usual backend search. An explicit `WGPU_BACKEND` still selects the backends.
- `src/window/compositor.rs` `request`: an error while the pipelines are
  made, such as a shader the driver won't compile, fails the adapter
  instead of panicking, so the search or the CPU renderer takes over.
- `src/lib.rs` `start_layer`: a layer started inside another is cut to its
  parent's bounds, as a clip inside a clip is, as in the CPU renderer
  (its patch 28). Stock, a picture cut to its box or a themed button's own
  layer inside a scrolled page drew over the page's header.
- `Cargo.toml`: no `bitflags`, `futures` or `glam`, which the code doesn't
  use.
- `src/image/video.rs`, `src/image/atlas` and `src/shader/image.wgsl` upload
  and sample packed 4:2:0 video for the web-colors renderer.
