# Game Overlay

Widgets over a game, as Discord's overlay has on Windows: who's in the call,
streams and cameras, new messages, a conversation, friends and the soundboard.
It's off until Settings → Game Overlay turns it on, and Windows only.

Shift+\` opens and closes it (a [keybind](../keybinds.md) like the others).
Open, it dims the game and takes the pointer and the keyboard. Closed, only
pinned widgets stay, only while a game is in front, and every click and key
goes to the game under them.

It opens only while a game is in front, and closes when another window comes
there, unless "Only open over a game" is off. `yapfast --overlay open` goes by
that too.

## What it never does

The overlay is a separate topmost desktop window over the game's window. It
never loads anything into a game, hooks its drawing, reads its memory or
changes its files, all of which an anti-cheat may take for cheating. So a game
that has the screen to itself (exclusive full screen) covers it; the settings
page says to use a borderless window.

## The surface

- The overlay is a transparent, borderless Win32 tool window
  (`WS_EX_TOOLWINDOW | WS_EX_LAYERED`, excluded from the taskbar and Alt+Tab)
  kept topmost (`HWND_TOPMOST`) on the active game's monitor
  (`src/desktop.rs`).
- `settle` runs after every message. It makes the window, places it or closes
  it as what shows on it asks, so there's none while nothing shows.
- Open, the window covers the game's full monitor (including the taskbar),
  clears `WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`, and takes keyboard focus.
  Closed, it adds `WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`, shrinks from the
  monitor's top left corner just over what's pinned, and hands focus back to
  the game without stealing it.
- A widget is dragged by its header, or by anywhere in it that nothing takes a
  press on, and resized by any of its corners. The corner towards the middle of
  the monitor, which has the most room, is marked (`Corner::inner`). Streams
  and cameras keep their shape.
- While a widget is dragged its place is in `Overlay::drag`; `layout.json` gets
  it when it's let go. Places are kept for each size of monitor and brought
  back inside it (`overlay/place.rs`).

## The window in front

`src/front.rs` watches the foreground window on a thread while the overlay is
on, using read-only Win32 metadata (`GetForegroundWindow`,
`GetWindowThreadProcessId`, `QueryFullProcessImageNameW` with
`PROCESS_QUERY_LIMITED_INFORMATION`, `GetWindowTextW` and `GetClassNameW`).

A window is a game's when Game Activity detection recognizes its process, or
when its executable sits inside a known game library folder (Steam, Epic Games,
Riot Games, Xbox Games, GOG Galaxy, Ubisoft, EA/Origin) or is a Minecraft
window, excluding launchers and Windows shell hosts. The games seen are listed
in Settings → Game Overlay, each with a switch.

## The shortcut

Turning the overlay on adds a keybind for Toggle Game Overlay, Shift+\`, unless
there is one. It goes through the Windows low-level keyboard hook
(`src/keybinds.rs`) as the other keybinds do.

Where the shortcut wouldn't open it (outside games while "Only open over a
game" is on), `Desktop::take_overlay_keys(false)` lets the keys pass straight
through to the window in front so Shift+\` types a tilde as ever. Over a game
or while the overlay is open, `take_overlay_keys(true)` triggers the overlay
and swallows the trigger key-down so it doesn't open an in-game console.

External tools or macros can also run `yapfast --overlay toggle` (or `open`,
`close`).

## Widgets

- Voice: each person's picture, ringed while they speak, with their name,
  server tag and marks on a chip beside it, or only those speaking. Size scales
  with Settings → Game Overlay → Voice list size (`50%`–`125%`). Placed in the
  bottom half of the monitor, speakers anchor to the bottom edge and stack
  bottom-to-top; placed in the right half, rows flip to name and marks beside
  the avatar against the right edge. In a call it's as tall as they are,
  whatever height it's resized to. The marks only tell: muted, deafened,
  filming, live, or an eye for who watches this account's stream. Open, a right
  click has the call's menu for them, which also puts their camera on the
  overlay. Out of a call it lists the voice channels with people in them, to
  join.
- Streams: each one in the call has a card up from the bottom right corner
  while the overlay is open, with its preview, blurred, and Watch stream, which
  plays it in the card's place. Closed, the overlay shows a stream only when
  it's watched and pinned. A right click has its volume and Stop watching.
- Cameras and streams show the call's own frames, so one shown here and in the
  window is decoded once (`stage::place_videos`).
- Messages: the conversation open in Yapfast, its rows drawn as the window's
  timeline draws them (`timeline_row`), so Compact and the other display
  settings hold. What a row would open in the window, such as a profile, it
  doesn't open here (`widgets::answered`). It has a field to answer in and a
  searchable chooser listing DMs and every server with all its accessible
  channels. Down its side is a strip of the conversations opened last and the
  DMs and channels that pinged, followed by every server's icon to jump into
  its channels (`overlay/recent.rs`). Ctrl+Tab goes to the next recent
  conversation and Ctrl+Shift+Tab to the one before; their order holds while
  the overlay is open. `layout.json` keeps it.
- Friends: this account on its banner, which moves only while the overlay is
  open, and whose status a click changes, over the friends in a game and
  online, the DMs, or the voice channels with people in them. A click on a
  friend opens their DM in Messages.
- Notifications: where new messages show in place of the desktop's
  notifications, so mutes, Do Not Disturb and streamer mode hold
  (`overlay::told`). It starts at the top left. Over a game its box doesn't
  show, only the messages do; closing it turns them off, as the setting does.
- The bar: mute, deafen and the camera, each with its devices in a menu beside
  it, sharing, disconnect, the widgets, Yapfast's window. The menus are the
  call's own, which the window leaves to the overlay while it's open.

## Previews of streams

A streamer's client sends Discord a small picture every few minutes. The card
shows the last one, blurred, as the call's tiles do
([Calls](calls.md), `call/previews.rs`). Until there's one, the card has the
streamer's picture, blurred as well.

## Going live

The bar's Go Live shares the entire screen (`Source::EntireScreen`) at the
quality chosen last, and is lit while it's shared; its menu is the call's share
menu.

`src/tests/overlay.rs` has its tests.
