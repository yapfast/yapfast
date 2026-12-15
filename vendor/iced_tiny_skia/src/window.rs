pub mod compositor;

// Yapfast port (patch 47): X11 may discard the window's displayed pixels.
#[cfg(all(target_os = "linux", feature = "x11"))]
mod exposure;

pub use compositor::{Compositor, Surface};
