This is winit 0.30.13 from crates.io, under its Apache 2.0 license, without
its examples, tests and docs. iced's windows are winit's.

Yapfast adds windows on wlr-layer-shell's overlay layer, which Wayland
compositors that have the protocol (KWin, Hyprland, niri, those on wlroots)
keep over every other window, full-screen games among them. winit has none.
Its Game Overlay is such a window.

- `platform::wayland::set_layer_shell_app_id` names the application ID whose
  windows are layer surfaces: iced hands winit nothing else of a window that
  could say so. `layer_shell_available` says whether the compositor has the
  protocol. Without it, a window of that ID is an ordinary one.
- `wayland/window/shell.rs` is a window's role, an `xdg_toplevel` or a layer
  surface, and has the calls winit makes of either. Those that mean nothing
  to a layer surface do nothing.
- A layer surface opens over the whole of the monitor in use and lets the
  pointer and the keyboard through. `set_cursor_hittest(true)` takes both,
  `false` gives both back, each at once rather than with the next frame.
- `set_outer_position` followed by `request_inner_size` makes it smaller, at
  that place on its monitor; `set_maximized(true)` covers the monitor again.

On X11, `platform::x11::set_over_games_app_id` and `over_games_available` are
the same for a screen with a compositor (`x11/over.rs`): the window is an
override-redirect one that covers its monitor. The three calls above work it
too, and the keyboard's focus goes back to who had it.

Changes in winit's own files are marked "Yapfast port".
