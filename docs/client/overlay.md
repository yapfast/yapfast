# Game Overlay

Widgets over a game, as Discord's overlay has on Windows: who's in the call,
streams and cameras, new messages, a conversation, friends and the soundboard. It's
off until Settings → Game Overlay turns it on, and Linux only.

Shift+\` opens and closes it (a [keybind](../keybinds.md) like the others).
Open, it dims the game and takes the pointer and the keyboard. Closed, only
pinned widgets stay, only while a game is in front, and every click and key
goes to the game under them.

It opens only while a game is in front, and closes when another window comes
there, unless "Only open over a game" is off. `yapfast --overlay open` goes by
that too.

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
- Open, the surface covers its monitor. Closed, it reaches from the monitor's
  top left corner just over what's pinned, with an empty input region and no
  keyboard. It never moves: a surface that does shows its last picture at the
  new place for a frame. Hyprland animates a surface's size, so Yapfast gives
  it a `no_anim` rule for this one over its socket
  (`hyprland::still_overlay`). The compositor lays a
  surface out a moment after it's asked, so until it has grown the view draws
  what it did closed (`spread`).
- The CPU renderer keeps the surface's alpha through `vendor/softbuffer`.
- A widget is dragged by its header, or by anywhere in it that nothing takes a
  press on, and resized by any of its corners. The corner towards the middle of
  the monitor, which has the most room, is marked (`Corner::inner`). Streams
  and cameras keep their shape.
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

Where the shortcut wouldn't open it, its keys go to the window in front, so
Shift+\` types a tilde: `Desktop::take_overlay_keys` takes back Hyprland's bind
or X11's grab until a game is in front. The portal can't do that without a new
session, so on KDE Plasma the desktop keeps the keys all the time.

A desktop without the portal can run `yapfast --overlay toggle` (or `open`,
`close`) from a shortcut of its own, such as Sway's
`bindsym Shift+grave exec yapfast --overlay toggle`.

## Widgets

- Voice: each person's picture, ringed while they speak, with their name, server
  tag and marks on a chip beside it, or only those speaking. In a call it's as
  tall as they are, whatever height it's resized to. The marks only tell:
  muted, deafened, filming, live, or an eye for who watches this account's
  stream. Open, a right click has the call's menu for them, which also puts
  their camera on the overlay. Out of a call it lists the voice channels with
  people in them, to join.
- Streams: each one in the call has a card up from the bottom right corner
  while the overlay is open, with its preview, blurred, and Watch stream, which
  plays it in the card's place. Closed, the overlay shows a stream only when
  it's watched and pinned. A right click has its volume and Stop watching.
- Cameras and streams show the call's own frames, so one shown here and in the
  window is decoded once (`stage::place_videos`).
- Messages: the conversation open in Yapfast, its rows drawn as the window's
  timeline draws them (`timeline_row`), so Compact and the other display
  settings hold. What a row would open in the window, such as a profile, it
  doesn't open here (`widgets::answered`). It has a field to answer
  in and a list to choose another from. Down its side is a strip of the
  conversations opened last and the DMs and channels that pinged, the latest
  first and one for each server (`overlay/recent.rs`). Ctrl+Tab goes to the
  next and Ctrl+Shift+Tab to the one before; their order holds while the
  overlay is open. `layout.json` keeps it.
- Friends: this account on its banner, which moves only while the overlay is
  open, and whose status a click changes, over the friends in a
  game and online, the DMs, or the voice channels with people in them. A click
  on a friend opens their DM in Messages.
- Notifications: where new messages show in place of the desktop's
  notifications, so mutes, Do Not Disturb and streamer mode hold
  (`overlay::told`). It starts at the top left. Over a game its box doesn't
  show, only the messages do; closing it turns them off, as the setting does.
- The bar: mute, deafen and the camera, each with its devices in a menu beside
  it, sharing, disconnect, the widgets, Yapfast's window. The menus are the
  call's own, which the window leaves to the overlay while it's open.
- Messages: the conversation as the window draws it, with its hover buttons,
  right-click menu, editing and Yapfast's own message box, sharing its draft.
  The emoji picker, delete prompt, forward and reactions windows show on the
  overlay too. Choosing a file closes it, as the dialog would open under it.
  Escape takes what's open one at a time before it closes the overlay.

## Previews of streams

A streamer's client sends Discord a small picture every few minutes. The card
shows the last one, blurred, as the call's tiles do
([Calls](calls.md), `call/previews.rs`). Until there's one, the card has the
streamer's picture, blurred as well.

## Going live

The bar's Go Live shares the entire screen at the quality chosen last, and is
lit while it's shared; its menu is the call's share menu. In a Wayland session
the desktop's dialog picks the screen the first time, and Yapfast keeps the
token its portal gives (`Source::EntireScreen`) to share it again without
asking. The desktop decides: Hyprland's dialog has "Allow a restore token" to
tick for that. Without a token it asks each time.

That dialog is a window, and would open under the overlay. So while the desktop
is asked what to share, `step_aside` takes the surface away, and it's back once
that's answered.

`src/tests/overlay.rs` has its tests.
