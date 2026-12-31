# Keybinds

Keys held together that do something in any app, as Discord's keybinds:
push to talk, push to mute, toggling mute, deafen and the input mode. They
work in Discord and Matrix calls alike. Another opens the
[Game Overlay](client/overlay.md#the-shortcut), which turning it on binds.

## Built-in window shortcuts

Ctrl+/ opens Settings → Keybinds, which also lists the built-in shortcuts
(Discord's Ctrl+/ shows the same list in a dialog of its own).
The window embeds [the default keymap](../assets/keybinds/default.json)
for its shortcut matches and for the list on that page. Widget-specific
shortcuts are handled by their widgets and appear in the same list.
The list groups shortcuts by where they work and names the action Yapfast
performs. Alternative chords appear on their own lines. Ctrl+/ and Ctrl+'
also match with Shift, as Discord binds them, for layouts that need Shift
to type the character.
They work while the window is focused, require the exact modifiers, ignore
key repeat, and rest while recording a keybind. Custom watched keybinds take
priority when they use the same keys, so a toggle runs only once. Chat
shortcuts wait while a dialog or settings takes the keys. Mute and deafen
still work there, just like the account buttons. F11 works throughout the
main window, including Settings and sign-in.

| Action | Shortcut |
| --- | --- |
| Toggle fullscreen | F11 |
| Toggle mute / deafen | Ctrl+Shift+M / Ctrl+Shift+D |
| Toggle pins / inbox | Ctrl+P / Ctrl+I |
| Mark the inbox's top unread channel read | Ctrl+Shift+E |
| Toggle members or a voice channel's chat | Ctrl+U |
| Toggle emoji / stickers | Ctrl+E / Ctrl+S |
| Upload a file | Ctrl+Shift+U |
| Copy channel link | Ctrl+Shift+L |
| Previous / next server (including DM home) | Ctrl+Alt+Up / Down |
| Previous / next conversation in the sidebar | Alt+Up / Down |
| Create or join a server | Ctrl+Shift+N |
| Go to current call | Ctrl+Alt+Shift+V |
| Answer incoming call | Ctrl+Enter |
| Start a DM or group call | Ctrl+' |

Each action uses its existing UI handler and is offered only where its
button is available. Out of a call, mute and deafen change how the next
call starts. Letter shortcuts follow the active Latin layout, or the
physical letter key with a non-Latin layout.

The list also includes the existing quick switcher (Ctrl+K), search
(Ctrl+F and Ctrl+Shift+F), history (Alt+Left/Right), GIF picker
(Ctrl+G in the composer), typing to focus the composer, and message
navigation. Ctrl+Up in the composer enters the messages. P pins or unpins
the focused message when permitted. Alt+Up and Alt+Down follow the visible
sidebar order, skip voice channels, and stop at the ends of the list.

On macOS, ⌘ takes Ctrl's place for the quick switcher, search, GIF picker,
zoom and emergency theme turn-off (⌘K, ⌘F, ⌘Shift+F, ⌘G, ⌘+ / ⌘− / ⌘0 and
⌘⇧T); the wheel with Control still zooms.

## In settings

Settings → Keybinds lists them in its Custom keybinds card, as Discord's page
does. Each row has an action dropdown, its keys with an inline Record
button (Stop while recording), delete and an enable switch, and Discord's
words for what the action does under them. Add a Keybind, at the card's
title, adds an enabled row doing nothing (Unassigned) with no keys, as
Discord's does. Disabling a row preserves its action and keys,
but stops watching it; `enabled` is kept with the binding in `layout.json`,
and older bindings without the field remain enabled.
The actions offered are Discord's Push to Talk
(Normal), Push to Mute, Toggle Mute, Toggle Deafen and Toggle VAD (push to
talk or voice activity). Push to Talk does something only in push to talk,
as in Discord, and is watched only then.

Settings → Voice & video records the push-to-talk keybind, as Discord's page
does: it's watched beside the page's (see
[Discord's microphone](discord/voice.md#push-to-talk) for what push to talk
sends).

Recording takes the keys pressed together, up to four, and ends once they're
all up again; Escape, pressed first, stops without changing anything. On
Windows and macOS, Mouse 4 (Back) and Mouse 5 (Forward) record too. While anything
records, keybinds don't fire, so pressing a toggle's keys to record them
doesn't toggle it; ones held already go on until their keys come up.
`crates/yapfast-iced/src/settings/keybinds.rs` has the page and records the
keys with the core's `Recorder` (`yapfast_core::keybinds`); the client's
`keybinds.rs` starts the watcher, which is the root crate's
(`src/keybinds.rs`).

A plugin with the `keybinds` capability adds its own actions to the list,
each as *Plugin name: label* after Discord's ([its manifest](plugins/manifest.md#keybinds-and-sounds)).
Choosing one and recording keys binds them; keys another keybind or push to
talk already uses are refused, with a note saying so, so a plugin never takes a
key Yapfast uses. A press tells the plugin that its action ran and nothing
about the keys; a binding whose plugin is off or gone does nothing and says so.
Keys a manifest suggests (`keybinds[].default`) are bound once, when the plugin
is first on, as a keybind of the page's own; `plugin_keybind_defaults` in
`layout.json` lists the actions offered so, so one removed isn't bound again,
and suggested keys another keybind has are skipped.

## Kept in layout.json

A key is kept by its scan code, as winit gives it, so it's the same key on any
keyboard layout, with its name and, for the portal below, its keysym. Mouse 4
and 5 have reserved values in the same field. The keys of a keybind are kept as
its last key, with the others before it in `with`:

```json
"push_to_talk_key": { "scancode": 50, "name": "M", "trigger": "m",
                      "with": [{ "scancode": 29, "name": "Left Ctrl", "trigger": "Control_L" }] },
"keybinds": [{ "id": 1, "action": "toggle_deafen", "keys": { "scancode": 32, "name": "D" } },
             { "id": 2, "action": "plugin", "plugin": { "plugin": "com.example.controls", "action": "next" },
               "keys": { "scancode": 49, "name": "N" } }]
```

A single key is kept as before keybinds had more, and a build from then
reads a combination as its last key: `layout.json` that fails to read loses
every setting, so nothing here may fail on an older or newer file. An action
from a later build reads as Unassigned. Each keybind's `id` names its shortcut
for the portal (`keybind-<id>`), so the desktop keeps what it allowed when
others are removed; the Voice page's is `push-to-talk`, as before.

## Matching keys

What a keybind is (its keys, its action, what `layout.json` keeps, the
recorder and the notes on where keybinds work) is the core's
(`yapfast_core::keybinds`), which both clients read. `src/keybinds.rs`
turns key events into keybinds on whichever thread hears
them, looking through the few keys bound; it allocates only when the
keybinds change.

- A keybind fires when its last key goes down with the others held. Other
  keys held as well don't stop it, so push to talk works while moving in a
  game. A key going down again before coming up is a repeat and changes
  nothing, so a toggle happens once a press.
- In a combination, Ctrl, Shift, Alt and Super hold on either side, and
  settings name them without one ("Ctrl + Shift + M"); a modifier alone is
  the side recorded ("Right Ctrl").
- Among the keybinds one key completes, a toggling one gives way to one that
  holds all its keys and more, so Ctrl+Shift+D doesn't also fire Ctrl+D, as
  Discord's do. Holding ones always hold.
- Two push-to-talk keybinds hold until both are up.
- Losing the keys, as when the window loses the focus or the X server goes,
  lets everything go.

Push to talk and push to mute set `yapfast_core::push_to_talk`'s atomics
from that thread, so the microphone never waits on the window. Toggles go to
the window's event loop and run as its mute and deafen buttons do, sounds
included; Toggle VAD changes the Voice page's input mode.

## Hearing keys in other apps

| Desktop | How | Checked |
| --- | --- | --- |
| Wayland | The xdg-desktop-portal GlobalShortcuts portal: one session binds a shortcut for each keybind, described by its action and offering its keys as the preferred trigger in the shortcuts specification's words (`CTRL+SHIFT+m`), and runs it from Activated to Deactivated. The desktop matches the keys, may ask to allow each shortcut or give it others, and the page says what it gave each. KDE Plasma, Hyprland and GNOME from 48 have the portal | Against a stand-in portal on a private bus (`the_portal_binds_the_keybinds_and_runs_them`); not on a real desktop |
| X11 | XInput 2's raw key events on the root window, which come whatever window has the focus and leave the keys to it. The Game Overlay's keys are grabbed as well, on a connection of their own, so a game doesn't get them | Under Xvfb, with xdotool typing (`x11_hears_the_keys_whatever_has_the_focus`, `x11_keeps_the_overlays_keys_from_games`) |
| Windows | A low-level keyboard hook (`WH_KEYBOARD_LL`), and a mouse hook (`WH_MOUSE_LL`) when Mouse 4 or 5 is bound, on a thread of their own, which see releases, unlike `RegisterHotKey`, and pass every event on | Keyboard under Wine 10.0 with `SendInput` (`the_hook_hears_the_keys_go_down_and_up`); scan codes and the mouse in unit tests; not on real Windows |
| macOS | A listen-only Core Graphics event tap uses the same physical key codes as the recorder and watches Mouse 4 and 5 when bound. Allow Yapfast in System Settings → Privacy & Security → Input Monitoring and reopen it. Until permission is available, bindings work while Yapfast is focused. | Requires a macOS session with Input Monitoring permission |

On Windows the hook names a key as winit does, so it matches what the window
recorded: a key with a scan code of 0, as keyboard software and remappers
send, takes it from its virtual key in the focused window's keyboard layout,
and every code goes through winit's own mapping. Before this the hook missed
such keys altogether, in other apps and in Yapfast. Windows' made-up Left
Ctrl that AltGr sends holds nothing.
Right Shift uses the same scan code as the recorder even when a hook event
marks it as extended. Held-state checks read the right-hand key specifically.

Windows may never send a key-up: the secure desktop (UAC, the lock screen)
takes the keys, and Windows keeps input into a program run as administrator,
such as some games, from the hook, as Discord warns of its own. So the hook
checks with `GetAsyncKeyState`, by the virtual key the key last went down
with: a held key that goes down again but reads up lost its key-up, the other
keys of a combination are checked as its last key goes down, and while push to
talk or push to mute holds, a timer checks every 250 ms and lets go of a key
that's up. `YAPFAST_LOG=debug` logs a few key events that might be a bound key
heard as another (a scan code of 0, or a bound key's virtual key with another
scan code); other keys are never logged.

The hooks heard nothing while Yapfast's own window had the focus, in every
release up to 0.4.1 (issue #249): keybinds worked with another app in front
and stopped as Yapfast came to the front. winit registers the process for raw
keyboard and mouse input as its event loop starts, for device events Yapfast
never reads, and Windows calls no low-level hook of a process registered so
while one of its windows has the focus. So the hook's start removes that
registration (`RIDEV_REMOVE`), and logs it. As a second line, the window's own
key and side-button events go to the hook's thread, which runs keybinds by
them until a hook has heard a bound key with Yapfast focused. Windows hands a
key to the hook before the window, so each key counts once. If that ever
happens the log says "the window's keys stand in". Wine calls the hooks
whatever is registered, so neither half shows there: the raw-input cause
comes from other programs' reports of the same symptom, not from a run on
real Windows.

Where none of these works, as on a wlroots desktop such as Sway, which has no
GlobalShortcuts, the window's own key events stand in, so keybinds work while
Yapfast is in front, and settings say so, as Discord's browser client does.
The watcher runs while any keybind is set, in calls or not, and with the
window closed to the tray: a thread blocked on the X server or in the hooks'
message loop, or the portal's task on the network runtime. Changing a keybind
starts it again, which on Wayland is a new portal session.
