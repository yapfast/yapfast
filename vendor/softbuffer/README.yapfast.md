This is softbuffer 0.4.8 from crates.io, under its MIT or Apache-2.0
license. iced's CPU renderer shows its frames with it.

Changes are marked `Yapfast port` in the source:

1. Wayland's buffers are `Argb8888`, not `Xrgb8888`, so a transparent
   window keeps the alpha the CPU renderer drew, premultiplied as Wayland
   wants it. The Game Overlay is such a window. winit marks other windows
   opaque, so the compositor still doesn't blend them.
