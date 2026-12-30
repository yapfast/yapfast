# Game Overlay

Widgets over a game, as Discord's overlay has on Windows: who's in the call,
streams and cameras, new messages, a conversation and the soundboard. It's
off until Settings → Game Overlay turns it on, and Linux only.

Shift+\` opens and closes it (a [keybind](../keybinds.md) like the others).
Open, it dims the game and takes the pointer and the keyboard. Closed, only
pinned widgets stay, only while a game is in front, and every click and key
goes to the game under them.

## What it never does

The overlay is a surface of the desktop's, over the game's window. It never
loads anything into a game, hooks its drawing, reads its memory or changes its
files, all of which an anti-cheat may take for cheating. So a game that has
the screen to itself (exclusive full screen) covers it; the settings page says
to use a borderless window.

## The surface

- The overlay is one iced window of the app ID `yapfast-overlay`.
  [`vendor/winit`](../building.md) makes windows of that ID surfaces of
  wlr-layer-shell's overlay layer, which a compositor keeps over full-screen
  windows, XWayland's too. `overlay::supported` says whether the desktop has
  the protocol. KDE Plasma, Hyprland and niri do and were tried; Sway and
  others on wlroots have it. GNOME hasn't: the settings page says so in place
  of its switches.
- On X11 it's an override-redirect window that is raised as it opens and when
  a game covers it, and takes the keyboard's focus and gives it back itself. It
  needs a compositor, without which a transparent window is black. Tried
  under Xvfb with a compositor of the test's own, not on a real X11 desktop. A
  game that keeps its grab of the pointer after losing the keyboard leaves the
  overlay none; those on SDL and Wine let go.
- `settle` runs after every message. It makes the surface, places it or closes
  it as what shows on it asks, so there's none while nothing shows.
- Open, the surface covers its monitor. Closed, it's only as large as what's
  pinned, with an empty input region and no keyboard. The compositor lays a
  surface out a moment after it's asked, so `origin` tells by the size the
  view gets which of the last two places it's drawn for.
- The CPU renderer keeps the surface's alpha through `vendor/softbuffer`.
- While a widget is dragged its place is in `Overlay::drag`; `layout.json` gets
  it when it's let go. Places are kept for each size of monitor and brought
  back inside it (`overlay/place.rs`).

## The window in front

`src/front.rs` watches it on a thread while the overlay is on, by Hyprland's
or niri's socket, or by the root window's `_NET_ACTIVE_WINDOW`, which KWin
keeps for XWayland's windows, where Proton's games are. Where nothing tells,
such as a Wayland game on Plasma, the overlay goes by the games detected while
Yapfast isn't focused.

A window is a game's when its class is one launchers give (`steam_app_…`),
when detection knows its process, or when a launcher started it: Steam's
`reaper`, Lutris, Heroic, Prism. That's read from the names and parents of
processes. The games seen are listed in settings, each with a switch.

## The shortcut

Turning the overlay on adds a keybind for Toggle Game Overlay, Shift+\`, unless
there is one. It goes through the desktop's global shortcuts portal as the
others do. Hyprland's portal gives shortcuts no keys, so `src/hyprland.rs`
binds this one over Hyprland's socket while Yapfast runs, never keys that do
something already, and writes no configuration. It's bound again when
Hyprland reads its configuration, and taken back when Yapfast ends.

A desktop without the portal can run `yapfast --overlay toggle` (or `open`,
`close`) from a shortcut of its own, such as Sway's
`bindsym Shift+grave exec yapfast --overlay toggle`.

## Widgets

- Voice: a chip for each person over a game, ringed while they speak, or only
  those speaking. Open, a right click has the call's menu for them, and the
  buttons at a row's end put their stream or camera on the overlay. Out of a
  call it lists the voice channels with people in them, to join.
- Streams and cameras: the call's own frames, so one shown here and in the
  window is decoded once (`stage::place_videos`).
- Messages: the conversation open in Yapfast, plainly, with a field to answer
  in and a list to choose another from.
- New messages show at the bottom right in place of the desktop's
  notifications, so mutes, Do Not Disturb and streamer mode hold
  (`overlay::told`).
- The bar: mute, deafen, disconnect, share, the widgets, Yapfast's window.
  Sharing goes on in the window, as the desktop's dialog would open under the
  overlay.

`src/tests/overlay.rs` has its tests.
