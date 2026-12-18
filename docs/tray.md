# The tray

Closing the window leaves Yapfast running in the system tray: the session, a call, notifications, ringing and sounds go on. The
tray icon on Linux and Windows is Yapfast's logo in Yap's marigold, with a red dot cut into its
corner while a mention or a DM waits unread, as Discord counts them. Clicking
it opens the window. Its menu has Open Yapfast, Disconnect during a call,
Check for updates, Restart Yapfast and Quit; Discord's has Open Discord,
Check for Updates and Quit Discord. Check for updates runs the same
one-time check as Check now in Settings → About, and tells of a newer
release in a notification, as the six-hourly check does: once for each
release, and not one that was skipped. Restart Yapfast does what Settings →
Advanced's button does: it leaves any call and opens a new Yapfast window
with the saved settings.

On macOS, the menu bar status item shows the number of unread mentions and
DMs beside its icon. The count disappears when those messages are read and
shows `99+` from 100 onward. Open Yapfast in the status item's menu brings
the window back; clicking the Dock icon reopens a window closed to the menu
bar, and Window → Close Window (⌘W) closes the window as its red button does.
The Window icon choices update the Dock icon and the menu bar status item
while Yapfast runs. With the default icon the Dock shows the app's own icon,
which follows macOS's Default, Dark, Clear and Tinted icon styles; a theme's or
custom icon replaces it as a fixed picture.

The packaged macOS app sends alerts to Notification Center. macOS asks for
permission on the first eligible alert. Clicking an alert opens its
conversation when Yapfast is using the data folder that posted it.

Settings → Window uses the application icon's choice in the tray by
default, including when the application icon follows the theme. Turn off
“Use the application icon in the tray” to choose a
separate icon while Yapfast runs. On Linux and Windows, a custom image keeps the unread dot in
its lower-right corner. On Windows and Linux, a connected call replaces the
tray artwork with a green ring while silent, a filled green circle while
speaking, a crossed-out microphone while muted or blocked, or crossed-out
headphones while deafened. The filled circle stays for 300 ms after speech
stops. When the call ends, the tray restores the chosen artwork and its unread
dot, if any. This also works with the window closed. A separate choice is
kept as `tray_icon` in
`layout.json`, with an imported image saved as `tray-icon.png` beside it.

Settings → Window has "Close to tray", on unless turned off
(`close_to_tray` in `layout.json`). Off, or with no tray to show the icon,
closing the window quits Yapfast; the setting's description
says when there's no tray. A tray that starts after Yapfast, or comes back,
still gets the icon.

## Starting again

Starting Yapfast while it runs on the same data folder brings the running
one's window forward, making it again if it was closed to the tray, and the
new start ends (`src/instance.rs`). A start can carry one link (see
[Links from other apps](#links-from-other-apps)), which the running Yapfast
opens. A start with `--background`, as at sign-in, just ends. Settings → Window → "Allow multiple windows"
(`multiple_windows` in `layout.json`, off unless turned on) starts another
Yapfast instead, with its own window and tray icon. Each folder is its own:
another `--data-dir` always starts. The preview never asks.

The first start holds a lock on `instance.lock` in the folder, which the
system lets go of when the process ends, so a crash leaves nothing to clean
up. It listens on `instance.socket` beside it on Linux and macOS. On Windows it uses a
named event, `Local\yapfast-` and a hash of the folder's path. A later start
that finds the lock taken asks for the window there, trying for 5 seconds
while the first may still be starting or restarting with another renderer,
and starts anyway if nothing answers. On Linux it passes on the activation
token and link the desktop launched it with (`XDG_ACTIVATION_TOKEN` on Wayland,
`DESKTOP_STARTUP_ID` on X11), so the window can take the focus: a window made
again takes it through winit, and a shown one through Yapfast's own
`xdg_activation_v1` on winit's Wayland connection. On Windows the later start
lets any process take the foreground, which the first then does. Its link
waits as a small file in `instance-links` for the first to take and remove;
a new first start clears any left there by one that has gone.

## Links from other apps

Windows and Linux hand Yapfast a link after `--open-link`. Windows runs
`"…\yapfast.exe" --open-link "%1"`, and the desktop entry
`yapfast --open-link %u`. Windows puts the link into that command line as it
comes, quotes included, so one link can split into several arguments. Nothing
after `--open-link` is read as an option, and when more than one argument
follows it, Yapfast starts, or shows the running one's window, without the
link (`src/main.rs`). A link given on its own, as in
`yapfast https://discord.com/channels/…`, opens too. Every argument under
`discord:` or `yapfast:` counts as a link; one naming no place Yapfast has,
such as Discord's library or settings, only starts Yapfast or shows its
window, as every link does in a Matrix-only build. The link passes on as the
URL standard writes it, a space percent-encoded, so it stays one word on the
socket. Yapfast opens the place once Discord is online, and a first start
waits for its snapshot in the same way. A link that comes while a dialog is
open waits until it closes, so a link from another app or a web page never
swaps what an Authorize, Redeem or Join click is for. The restart a changed renderer setting
makes doesn't open it again; the one after a failed GPU start does, as nothing
opened it yet.

Settings → Advanced → "Open Discord links in Yapfast" changes the handler
for `discord:`. Each platform handles the association and restoration
through its own desktop integration (`src/protocol.rs`).

- **Windows**: the switch is the current user's
  `Software\Classes\discord` command. The one there before is kept, in its
  own registry type, under `Software\Yapfast\DiscordProtocol`. The installer
  registers only `yapfast://`; uninstalling runs `yapfast.exe
  --release-discord-links`, which gives `discord://` back, and removes the key.
- **Linux**: the switch is the person's own `mimeapps.list`, in
  `$XDG_CONFIG_HOME` or `~/.config`, and it's on while its
  `[Default Applications]` name Yapfast's entry first for
  `x-scheme-handler/discord`. Claiming keeps each scheme's line as it was, or
  that there was none, in `discord-protocol-previous` in the data folder;
  turning the switch off puts that line back or takes Yapfast's out, and
  leaves a default someone chose since. The list is written where a link to
  it points, as home-manager or a dotfiles folder links it, keeping its
  permissions; one that can't be written, as in a read-only store, fails the
  switch and stays as it was. Yapfast's desktop entry declares only
  `x-scheme-handler/yapfast`. gio and xdg-open follow a default to an entry
  that doesn't declare the scheme, so the claim works, and without a Discord
  app installed the desktop doesn't fall back to Yapfast for Discord's links.
- **macOS**: the packaged `Yapfast.app` registers `yapfast:` and declares
  `discord:` as an alternative handler with Launch Services. The switch
  only changes the default `discord:` handler, which
  macOS may ask you to confirm. Turning it off restores the previous app if
  it is still installed, or selects another installed handler if available.
  URLs handed to Yapfast by macOS open through the same route as command-line
  links, including when Yapfast starts from the link.

## Starting at sign-in

Settings → Window has Discord's two switches: "Automatically open Yapfast
when your computer starts up" starts Yapfast when the person signs in to their
computer (`src/autostart.rs`), and "Start Yapfast minimized", greyed out while
the first is off, adds `--background`. The entry is the setting, not
`layout.json`: on Windows a value named
`Yapfast` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, on Linux
`io.github.yapfast.Yapfast.desktop` in `$XDG_CONFIG_HOME/autostart`. Each
window reads it, so turning Yapfast off in Task Manager's Startup apps (an odd
first byte in `Explorer\StartupApproved\Run`), or a desktop setting
`Hidden=true` or deleting the file, shows as off. Turning it on here clears
Task Manager's record too. Each start, outside the preview, rewrites an entry
that's on with this Yapfast's path, so moving its folder or an update keeps it
working. The entry keeps `--data-dir` if Yapfast had one; an AppImage's entry
names the AppImage, not its temporary mount. The preview, and platforms
without either, don't show the switches. Whether the entry has `--background`
is the minimized switch; `layout.json`'s `start_minimized` keeps it for while
the entry is off (as Discord keeps `START_MINIMIZED`), taken from the entry
each time Settings reads one that's on, so one Task Manager turned off comes
back as it was. The Windows installer's "Start Yapfast
automatically when Windows starts" writes the same value, and uninstalling removes it.

On macOS the switch writes Yapfast's plist in `~/Library/LaunchAgents` for
the next sign-in. The entry opens the app bundle and passes the saved
`--data-dir` and minimized option. Turning the switch off removes the plist.

`--background` restores the saved session and goes to the tray without
showing the window, or shows it when there's no session to restore, since
signing in needs it, and when the start brings a link to open. Windows and
macOS know at once whether the icon went into the notification area or menu
bar; without it the window shows. On Linux the bus says a moment later, and a
tray that's missing, or goes while the window is closed, opens the window. The renderer starts with the first window, so one made
late, from the tray, with a GPU that fails ends Yapfast as a first window's
does, and Yapfast starts again on the CPU with its window showing
([renderers](client/window.md#building-and-running)).

## The window

`crates/yapfast-iced/src/shell.rs` holds the window. Yapfast runs as an iced
daemon, which lives without one. Closing the window drops it, its renderer,
its widgets and every picture and icon made to draw, rather than hiding it.
What only the window used stops with it (`App::forget_window`): Settings
close as their own button closes them, with the microphone meters and the
camera test that Voice settings run; an open menu, the picker and a card go;
the call's popup goes with the microphone its level reads, and the call's
cameras make no frames until the window is back. Half a second later
Yapfast gives freed memory back (`release_memory` in `src/desktop.rs`):
`malloc_trim` on Linux; on Windows `HeapCompact` on the process heap, which
Rust allocates from, and `SetProcessWorkingSetSize(-1, -1)`, which empties
the working set. Task Manager's Memory column is the private working set,
which the window's pages would otherwise stay in; they come back from the
standby list if touched.

Closing to the tray also drops the shared cache of decoded Discord
previews and dismisses an open profile card. After three seconds minimized,
the window releases its converted pictures, icons and shared preview cache.
Restoring it before the timer expires keeps them. Minimizing leaves the
window and the call running.

The core's state stays, and so does each area's own (the rail, the sidebar,
the timeline, the composer), so a new window shows them without asking the
core again.

Opening makes the window again at the size of the last one, maximized if
that was, on the same conversation, and everything else from the
application's state. Yapfast's event loop runs until quit, so Quit, the
renderer restart and closing without a tray end it.

Without a window, backend events still apply. After each burst Yapfast rings for
an incoming DM call, or stops, and updates the tray icon. A notification
clicked while the window is closed opens it on that conversation.

## Linux

The icon is a StatusNotifierItem through [`ksni`](https://crates.io/crates/ksni),
pure Rust over the zbus Yapfast already has for notifications, with ksni's
async-io and blocking features, so it adds only `ksni`, `task-local`,
`arc-swap` and `crossbeam-queue` to `Cargo.lock`. It connects to the session bus Yapfast is given. A thread
(`yapfast-tray`) registers it and sends it the unread dot, microphone state and the call as they
change, since each update waits on the bus; ksni's own thread answers the
tray. ksni follows the StatusNotifierWatcher: Yapfast counts the tray as there
while the watcher is.

KDE Plasma, and most bars such as Waybar, run a watcher. GNOME needs the
AppIndicator extension; without it closing quits.

On Wayland a window comes to the front only with an xdg-activation token
from input the compositor saw. KDE Plasma sends one just before a click on the
icon or Open Yapfast, and Yapfast raises the window with it, as it does with
a later start's token. Without one, as with Waybar, Yapfast asks the compositor
through winit's `request_user_attention`, and the compositor decides:
Hyprland marks the window urgent, or focuses it with
`misc:focus_on_activate`.

## Windows

The icon is `Shell_NotifyIconW` through `windows-sys`, already in the tree for
winit, on a hidden window of the UI thread, whose messages winit's loop
dispatches. A left click opens Yapfast; a right click shows the menu at the
pointer with `TrackPopupMenu`, without reserving a column for check marks.
Yapfast stops listening and releases the folder lock before starting its
replacement. When Explorer starts again it sends `TaskbarCreated`, and
Yapfast adds the icon again. If the notification area won't take the icon,
closing quits.

The bar is a cross-build and Wine (`scripts/build-windows`, see
[the Windows beta](windows-beta.md)). On real Windows, check:

- the icon is crisp at 100%, 125%, 150% and 200% scaling, and its dot shows
  for an unread DM or a mention;
- a left click opens the window, at its size and place, on the same
  conversation, and a right click shows the tray menu without a column for
  check marks. Clicking elsewhere dismisses it;
- Check for updates starts a check while the window stays closed, and a
  newer release shows a notification; Restart Yapfast in the menu and in
  Settings → Advanced each open a new window;
- a call keeps going with the window closed, and Disconnect ends it;
- Task Manager's Memory column drops when the window closes, and stays down
  for a minute;
- after restarting Explorer, the icon comes back;
- the icon goes when Yapfast quits, and doesn't linger until hovered;
- with "Start when you sign in" on, signing out and in starts Yapfast in the
  tray with no window, and Task Manager's Startup apps lists it; turning it
  off there shows as off in Settings;
- the installer's "Start Yapfast automatically when Windows starts" does the same, an update
  installs over a running Yapfast, and uninstalling leaves nothing in Startup
  apps.

The registry side is checked under Wine: `autostart::windows::tests`, ignored
since it writes the current user's Run key, passes with a throwaway
`WINEPREFIX`, and the installer installs, updates over Task Manager's "off",
and uninstalls under `xvfb-run` in one, leaving the data folder.

## macOS

The icon is an `NSStatusItem` from AppKit, in `src/tray/macos.rs` and
`src/tray/status-item-macos.m`, made on the main thread when the tray starts
and removed when it drops. The status item's menu is the same as the other
platforms' (`Open Yapfast`, `Disconnect` during a call, `Check for updates`,
`Restart Yapfast`, `Quit`), and its title shows the unread count beside the
icon.

The icon is built at 36 pixels for an 18-point item, so it is crisp on a
Retina display.

`src/main.rs` calls `tray::install_window_menu` before the event loop runs.
winit sets the main menu once as AppKit finishes launching, and has no Window
menu, so a Window menu with Close Window (⌘W) is added on the first turn after
`NSApplicationDidFinishLaunchingNotification`.
Close Window sends the key window the same close as its red button: it closes
to the menu bar, or quits when "Close to tray" is off.

The tray starts before the event loop, and macOS sets its own reopen handling
as it finishes launching. The Dock's reopen event (`reopen:withReplyEvent:`,
installed on the first run-loop turn after launch and removed when the tray
drops) opens the window, so clicking the Dock icon brings a window closed to
the menu bar back.

To check on a Mac:

- the logo shows in the menu bar, crisp on a Retina display, and the unread
  count shows beside it and disappears when the messages are read, with `99+`
  from 100 onward;
- Open Yapfast in the status item's menu brings the window back;
- closing the window with the red button or Window → Close Window (⌘W) closes
  it to the menu bar, or quits with "Close to tray" off, and clicking the Dock
  icon reopens it;
- Check for updates starts a check while the window stays closed, and a newer
  release shows a notification; Restart Yapfast in the menu and in Settings →
  Advanced each open a new window;
- a call keeps going with the window closed, Disconnect shows in the menu and
  ends it;
- the icon goes when Yapfast quits;
- with "Start when you sign in" on, signing in starts Yapfast in the menu bar
  with no window, and a start with `--background` makes the icon before the
  window would show.

## Testing

`scripts/ui-session start --tray` runs `testing/tray_host.rs`, a minimal
StatusNotifierWatcher, on the session's private bus. It refuses to run
outside the isolated display, where it would stand in for the desktop's tray.
`do 'tray menu'`, `'tray click Disconnect'`, `'tray activate'` and
`'tray icon NAME'` act as a tray would, `'tray off'` and `'tray on'` take the
tray away and bring it back, and `'window close'` closes the window as its
close button does. `testing/measure_tray.py` measures memory through these.
