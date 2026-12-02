# The manifest

`yapfast-plugin.json` says what a plugin is, what it needs, and everything it
puts on screen before it runs. It is strict JSON, read with the `serde_json`
Yapfast already depends on, so the plugin system adds no format parser of its
own. Comments and trailing commas aren't allowed, and a field Yapfast doesn't
know is an error rather than something ignored: a misspelled `permission` that
silently granted nothing would be worse than a refused install.

The types are in
[`crates/yapfast-plugin-api/src/manifest.rs`](../../crates/yapfast-plugin-api/src/manifest.rs).

## A complete example

```json
{
  "api": 1,
  "id": "com.example.word-filter",
  "name": "Word Filter",
  "version": "1.4.0",
  "description": "Hides words you'd rather not read.",
  "authors": ["Ada <ada@example.com>"],
  "license": "MIT",
  "homepage": "https://example.com/word-filter",
  "source": "https://codeberg.org/ada/word-filter",
  "min_yapfast": "0.5.0",

  "wasm": "plugin.wasm",
  "icon": "icon.png",
  "wasi": false,

  "limits": { "memory_pages": 128, "storage_bytes": 262144 },
  "activation": { "on": ["event:message_create", "command", "menu"] },
  "permissions": {
    "capabilities": ["messages.read", "storage"],
    "network": ["api.example.com", "*.cdn.example.com"]
  },

  "commands": [
    {
      "name": "filter",
      "description": "Add a word to the filter",
      "options": [{ "name": "word", "type": "string", "required": true }]
    }
  ],
  "menus": [
    {
      "target": "message",
      "label": "Filter this word",
      "icon": "assets/filter.png",
      "action": "filter_selected",
      "when": { "network": "discord", "own": false }
    }
  ],
  "settings": [
    { "key": "replacement", "type": "string", "label": "Replacement text", "default": "***" },
    { "key": "strict", "type": "bool", "label": "Match inside words", "default": false }
  ],
  "tweaks": { "messages.attachments.mosaic": false }
}
```

The `tweaks` line is refused in this build, though the rest of that manifest is
read as written: nothing registers a setting point yet, so every point a manifest
sets comes back as one this Yapfast doesn't have
([interface](interface.md#setting-points)).

## The plugin

| Field | Meaning |
| --- | --- |
| `api` | The plugin API the module was built for. This build speaks 1, and a manifest that asks for anything else is refused with the two version numbers rather than loaded and left to fail at instantiation. |
| `id` | Reverse-DNS, lowercase, stable forever: `com.example.word-filter`. At least two dot-separated labels of `a-z`, `0-9` and hyphen, no label starting or ending with a hyphen, at most 128 bytes and 63 per label. It is the key of the lock file, the name of the plugin's storage directory and the name shown beside anything it puts on screen, so it is never derived from the display name. |
| `name` | What the page shows. |
| `version` | `major.minor[.patch]`, so `1.4` reads as `1.4.0`. A pre-release or build suffix, as in `1.0.0-beta.2`, is compared by its numbers, since installs pin commits rather than tags. |
| `description`, `authors`, `license`, `homepage`, `source` | Shown on the plugin's page and in the review dialog. `source` is where the code that was reviewed lives. |
| `min_yapfast` | The oldest Yapfast the plugin runs on. The review shows it so a person can see what they are installing; what decides whether a plugin loads is `api`. |
| `wasm` | The module, relative to the manifest. Absent for a plugin that only sets `tweaks` or only contributes commands, menus or settings. The file is at most 8 MiB, and must start with `\0asm`: WebAssembly text and Extism's own module formats are refused. |
| `icon` | A path relative to the manifest, like `wasm`. |
| `assets` | The pictures and sounds the plugin carries, by a name of its own and a path relative to the manifest: `{ "beep": "sounds/beep.wav", "logo": "logo.png" }`. See [assets](#assets). |
| `wasi` | Whether the guest needs WASI, as Go and JavaScript builds do. Off by default; WASI here offers clocks and randomness and no preopens. |

`wasm` and `icon` are resolved inside the plugin's own directory. An absolute
path, or one that climbs out with `..`, is refused before anything is read, and
so is an empty one; `./plugin.wasm` is the same file as `plugin.wasm` and is
allowed.

## Permissions' other fields

Beside `capabilities` and `network`, `permissions` has a field for each
capability that needs to say what it reaches, and each is refused without its
capability ([what validation refuses](#what-validation-refuses)):

| Field | With | Says |
| --- | --- | --- |
| `local-port` | `network.local` | The one loopback port it may fetch from |
| `schemes` | `open.app`, `links.offer` | The URI schemes it opens, such as `spotify` |
| `link-hosts` | `links.offer` | The hosts whose links it is asked about, as `network` writes hosts; a link anywhere else never reaches it |
| `files` | `fs.folder`, `fs.full` | `write`, and for `fs.full` a `scope` of `home` or `disk` |
| `listen-port` | `net.listen` | The loopback port it serves on, 1024 up |
| `agent-per-minute` | `messages.send.agent` | Its sends a minute without a keystroke, 1 to 20 |
| `socket-local` | `net.socket` | `true` lets its connections reach this computer and its network, which the red install box then says |

## Assets

A plugin may carry its own pictures and sounds, the way a theme package carries
its pictures. They are named in `assets`, each by a key the plugin uses at run
time and a path inside the plugin's folder:

```json
{ "assets": { "beep": "sounds/beep.wav", "logo": "logo.png" } }
```

| Rule | Why |
| --- | --- |
| At most 128 assets, and an atlas with `crop` counts as one | A plugin's own furniture, not a media library |
| A name is 1 to 32 bytes of `a-z`, `0-9`, `-`, `_` and `.`, starting with a letter or digit | It is a key, never a path: the store files each asset under its name, so none can land outside |
| A path is relative and stays in the folder | The same rule as `wasm` and `icon` |
| Each file is at most 512 KiB, and all of them 16 MiB together | Measured from git's object header before a byte is read, and again by the parent before anything is stored |
| A file is a PNG, JPEG, GIF or WebP picture, or a WAV, Ogg or MP3 sound | Read from the file's first bytes, not its name: an SVG is code, and a `.png` that isn't one is refused |

The install reads every asset, checks each and their total, and writes them into
the store beside the module, as `store/<address>/assets/<name>`; the address of a
version covers its assets, so new pictures under an old module are a new
version. The review lists what the package carries in one line, *Carries 1
picture and 1 sound, 3 KiB*, before anything is installed. At run time a plugin
reaches its assets by name only: `assets.list`, `assets.get`, `audio.play` with
`asset` and `discord.add_emoji` or `add_sticker` with `asset`
([the ABI](abi.md#a-plugins-own-sound-its-voice-and-its-assets)). It never
names a path, and never reaches another plugin's assets.

## Limits a manifest may ask for

| Limit | Default | Range a manifest may ask for |
| --- | --- | --- |
| `memory_pages` | 256 pages, 16 MiB | 32 to 1024 pages, 2 to 64 MiB |
| `http_response_bytes` | 4 MiB | up to 16 MiB |
| `storage_bytes` | 1 MiB | up to 16 MiB |

A page is 64 KiB of guest memory. The limit is a ceiling and not a
reservation, so only pages the guest touches cost anything, and the default is
about half of Yapfast's own idle memory: one ordinary plugin shouldn't be able
to dominate the app. Below 32 pages there is no room for a Rust PDK plugin's
stack and its input, and above 1024 the review dialog's memory line stops
meaning anything. Asking for more than the default is a request someone
approves, and the dialog states the amount.

The storage cap is the plugin's own key-value store, which is the only thing that
survives an eviction. HTTP responses are streamed, so the cap bounds what one
answer may carry rather than what the helper holds.

## Activation

```json
{ "activation": { "on": ["event:message_create", "command"] } }
```

`on` names what wakes the plugin, and nothing else does: a plugin nothing has
woken has no instance, no memory and no cost beyond its registry entry. Eight
kinds of trigger are read:

| Trigger | What wakes it |
| --- | --- |
| `startup` | The session starts |
| `command` | A person typed one of its commands |
| `menu` | A person chose one of its menu rows, rail items or header buttons |
| `event:<kind>` | One of the events below, for the rooms and people it subscribed to |
| `decorate` | A message it draws under came on screen ([interface](interface.md#decorating-messages)) |
| `identity` | A surface showed someone whose answer it doesn't have ([interface](interface.md#how-people-look)) |
| `code` | A code block on screen wasn't coloured yet ([interface](interface.md#colouring-code-blocks)) |
| `member.decorate` | A member list row came on screen ([interface](interface.md#badging-people-in-the-member-list)) |

The event kinds are `message_create`, `message_update`, `message_delete`,
`reaction_add`, `reaction_remove`, `room_selected`, `voice_state`, `app_focus`,
`account_ready`, `spotify_state`, `spotify_activity`, `pane_fold`, `beside_focus`, `folder_toggle`, `call_incoming`, `reply_start`, and the opt-in coalesced ones, `typing`,
`account_ready`, `spotify_state`, `spotify_activity`, `privacy_change`, `reply_start`, and the opt-in coalesced ones, `typing`,
`account_ready`, `spotify_state`, `spotify_activity`, `idle_change`, `call_incoming`, `reply_start`, and the opt-in coalesced ones, `typing`,
`presence`, `speaking`, `member_join`, `member_leave` and `profile_open`. A plugin that holds `messages.intercept` is activated at startup
whether or not it says so, because the first message must not go out before it
is ready.

A trigger this build doesn't know wakes nothing: the subscriptions are a bitmask
built from the names above, so an `event:` name that isn't one subscribes to
nothing, and a trigger word nobody reads keeps the plugin idle rather than
failing the install.

## Hooks and their failure

`on_failure` says what happens when the plugin fails or runs late in a hook. It
is `fail_open` unless the manifest writes it, and the only other value is
`block`:

```json
{ "on_failure": "block" }
```

`block` needs `messages.intercept`, and a manifest that asks for it without that
capability is refused with `on_failure: "block"` needs the
`messages.intercept` capability rather than installed. With it, the plugin's
`block` outcome stops the send and the reason is shown where the person typed;
from a plugin that didn't say it, a `block` is the fail-open answer. Both ways
the message is held no longer than the hook's budget: 25 ms for the plugin and
100 ms for the chain.

## Commands

Each command is a row in the composer's `/` list. A command needs a name and a
non-empty description: the description is what tells a person what it does, so
an empty one is refused. A command's options are parsed and checked in the
composer before the plugin is called.

```json
{
  "name": "filter",
  "description": "Add a word to the filter",
  "options": [
    { "name": "word", "type": "string", "required": true },
    { "name": "scope", "type": "choice", "description": "Where it applies" }
  ]
}
```

The types are `string`, `integer`, `number`, `bool`, `choice`, `person` and
`channel`. A `choice` is one of a closed list of values, and `person` and
`channel` take an id the composer resolves; an option of any other type is
checked by the composer before the plugin is called, so a command handles a
value of its declared type and not a string it has to parse.

## Menus

Menus are data, so a row appears without loading any WebAssembly: the row's
label and `when` are all the interface needs. `target` is one of `message`,
`user`, `user_profile`, `channel`, `thread`, `dm`, `group_dm`, `server`,
`server_header`, `folder`, `category`, `role`, `emoji`, `sticker`, `image`, `voice_message`, `tab`, `stream`, `game`,
`forum_tag`, `composer` and `attach`, and Yapfast draws the rows of the menus it
has. `action` names what the plugin receives when the row is chosen, with the
menu's subject as its `target`:

| Target | Where | Its subject |
| --- | --- | --- |
| `message` | A message's menu | The message, `d:<id>` |
| `user` | A person's menu, anywhere | Their id |
| `user_profile` | A profile's ⋯ menu, after the `user` rows | Their id |
| `channel`, `thread`, `dm`, `group_dm` | A conversation's menu in the sidebar: a channel's, a thread's, a one-to-one DM's row on the DM home, a group DM's. A `group_dm` row shows on a one-to-one DM's menu too (every DM's menu was `group_dm` before `dm` came); a row for groups alone adds `"when": { "dm": false }` | The room |
| `server`, `server_header` | A server's icon, its header's dropdown | The server |
| `folder` | A folder of servers on the rail | The folder, `discord-folder:<id>` |
| `category` | A Discord channel category's menu in the sidebar (its rows were the `channel` target's before) | The category, `discord:<server>:<id>`, which `rooms.get` answers with its name and channels name in `category_id` |
| `image` | A picture's menu in a message | Its attachment, `<message>:<index>` |
| `sticker` | A sticker's menu in a message | The sticker's id |
| `voice_message` | A voice message's menu, after the `message` rows | Its recording, `<message>:0`, whose address and name `messages.get` gives in the message's attachments |
| `tab` | A right click on a tab or bookmark of the plugin's own strip (`ui.set_tabs`); only the plugin whose strip it is sees its rows, and the menu is theirs alone | The tab's `id`, as the plugin named it |
| `emoji` | A reaction's right-click | The reaction's key, as `messages.react` takes it |
| `role` | A role's right-click on a profile | `<server>:<role>`, the server the profile shows (the open conversation's) and the role's id; the role's id alone outside a server |
| `composer` | The composer's menu | The room |
| `attach` | The composer's + menu | The room |

`stream`, `game` and `forum_tag` are checked, and no menu draws them yet. `icon` names
one of the kit's icons, the same names a button's `icon` takes, and the row draws it
beside its label; a row without one draws the Plugins glyph, so every row of the menu
has an icon and stands as tall as Yapfast's own. A picture in the plugin's directory
isn't drawn yet.

All plugins' rows sit after the menu's own as one section, under one line, with no
line between one plugin's rows and the next's, each one line high; a picture's and a
sticker's rows sit there too, after the message's own. Past six of them (Settings →
Plugins → Advanced → Look, **Plugin rows in a menu**: 3 to 12, or all) the rest fold
under one *N more from plugins* row at the section's end, which opens them under
itself in the same menu and shuts them again. A row pinned there, or with a right
click on it in a menu, shows whatever the count (`plugin_menu_pins`). A menu taller
than the window scrolls inside itself. A row shows its plugin's name under it only where another row of the menu has the
same words, so it never passes for Yapfast's own. A row added to both `user` and
`user_profile` shows once in a profile's menu.

`when` is a closed set of conditions, not an expression language:

| Field | Meaning |
| --- | --- |
| `network` | `discord` or `matrix` |
| `own` | Whether the message or person is the account's own |
| `dm` | Whether it is a DM |
| `has_attachment` | Whether the message carries a file |
| `has_embeds` | Whether the message shows link previews or bots' embeds, as a Suppress Embeds row wants |
| `voice` | Whether the conversation the menu is about is a voice channel (a `channel` row, or a message in a voice channel's chat) |
| `is_bot` | Whether the person is a bot |
| `role` | A role id the person the menu is about has |
| `permission` | A Discord permission the account holds where the menu is (its server, or the channel with its overwrites), by Discord's name: `create_instant_invite`, `kick_members`, `ban_members`, `moderate_members`, `manage_roles`, `manage_channels`, `manage_guild`, `change_nickname`, `manage_nicknames`, `view_channel`, `send_messages`, `read_message_history`, `manage_messages`, `manage_threads`, `connect`, `mute_members`, `deafen_members`, `move_members`, `view_audit_log`, `manage_guild_expressions`, `create_events` or `administrator`. A Kick row with `{ "permission": "kick_members" }` shows only to someone who may kick there; outside a Discord server no permission holds |
| `setting` | One of the plugin's own settings, tested as a setting's `when` tests another (`{ "setting": "place_avatars", "is": true }`, or `not`, `in`, `empty`): the row shows only while it holds, and a change to the settings builds the rows again |

## Rail items and header buttons

A plugin can put a button where Yapfast draws a row of its own: at the foot of
the server rail, and in a conversation's header. Both are data like a menu row,
so they show for a plugin that has never run, and both take the same fields:

```json
{ "rail_items": [{ "label": "Notes", "action": "notes" }],
  "header_buttons": [{ "label": "Summarise", "action": "summarise", "icon": "sparkles" }] }
```

| Field | Meaning |
| --- | --- |
| `label` | What the button says: plain text on one line, 1 to 64 characters |
| `action` | What choosing it tells the plugin, as a plain name of up to 64 characters: letters, digits, `-`, `_`, `.`, `:` and `@` |
| `icon` | Optional: one of Yapfast's icons, by the names a widget's `icon` takes. A header button with one is one of the header's own icon buttons (30 px, a 20 px glyph), its label and plugin in its tooltip; without one it is its words. An unknown name is left out |

A plugin may add up to 64 of each, and needs no capability for either: a button
is the plugin's own surface. The rail's buttons sit under a line at the rail's
foot, the header's beside the conversation's own controls, and each says whose it
is to a screen reader. Both fields are optional, and a manifest that carries them
installs like any other: they are part of what the installer reads, so nothing
about them waits for the plugin to run.

## Keybinds and sounds

```json
"keybinds": [{ "action": "next", "label": "Next song", "default": "Ctrl+Shift+N" }],
"sounds": { "message": "beep", "mention": "beep" }
```

`keybinds`, with the `keybinds` capability, names actions the person may bind
keys to in Settings → Keybinds, where each is listed as *Plugin name: label*.
An action is a plain name, one of a kind per manifest; the plugin is told the
action ran, through `yf_input`, and never which keys
([the ABI](abi.md#the-accounts-own-calls)). `default` suggests its keys, such
as `Ctrl+Shift+N`: the modifiers `Ctrl`, `Shift`, `Alt` and `Super`, then one
key (`A` to `Z`, `0` to `9`, `F1` to `F24`, `Up`, `Down`, `Left`, `Right`,
`Enter`, `Escape`, `Space`, `Tab`, `Backspace`, `Delete`, `Insert`, `Home`,
`End`, `PageUp`, `PageDown`, or a mark such as `/` or `Slash`), any case; a
key that types needs `Ctrl`, `Alt` or `Super` with it, since keybinds work in
every app. When the plugin is first on, Yapfast binds the action to them as a
keybind of the page's own, which the person changes, turns off or removes as
any other; it isn't bound again once removed, and keys another keybind or push
to talk has are left for the person to choose.

```json
"keybinds": [{ "action": "other_side", "label": "Move typing to the other side",
  "default": "Ctrl+Tab", "scope": "window", "when": { "beside": "split" } }]
```

`scope` says where its keys work: `global` (left out) wherever the desktop
lets Yapfast watch keys, as above, or `window`, only while Yapfast's own window
has the keys: the desktop's watcher never has them, and anywhere else they type
as they would, so keys every app uses (`Ctrl+Tab`, `Ctrl+W`) are safe to
suggest. A window keybind's `when` narrows it further: `{ "beside": "split" }`
works only while a room shows in split view (`ui.open_beside`); the window
listens for keys only while one of them may run, and the binding runs on its
last key going down with exactly its modifiers held. `sounds`, with `sounds.replace`,
names one of the manifest's sound `assets` for each of Yapfast's sound events
it replaces: `join`, `leave`, `mute`, `unmute`, `deafen`, `undeafen`,
`message`, `mention`, `viewer_join`, `viewer_leave`, `stream_start` and
`stream_stop`. A plugin with nothing but sounds needs no module. The plugin's page lists each event it replaces under **Sounds**, where the
person may choose a file of their own (WAV, Ogg or MP3, up to 16 MiB) in place
of the plugin's, kept in the plugin's data folder, and go back to the plugin's
sound.

## Clicks on the channel list

```json
"row_clicks": ["ctrl", "middle"]
```

`row_clicks`, with `channels.decorate`, names the clicks on the sidebar's
channel and DM rows the plugin takes in place of the room opening: `ctrl`
(Cmd on a Mac), `shift`, `alt`, `ctrl+shift` and `middle`. A plain click always
opens the room, so no plugin can stop the list working. A click it takes
arrives at `yf_input` as `{ "kind": "row_click", "room": …, "click": "ctrl" }`
and is the person's gesture, so the plugin may answer it with
`ui.open_beside`, `discord.open_room` or anything else a click allows. When two
enabled plugins name the same click, the first in the plugin list takes it; a
plugin turned off where the person is takes none there.

```json
"row_drags": ["beside"]
```

`row_drags`, with `channels.decorate`, names where the sidebar's channel,
thread and DM rows may be dragged for the plugin: `beside`, the
conversation's right half. While it's enabled, a row's press arms a drag the
window draws (a faint copy of the row under the pointer once it has moved
8 px, and a drop zone over the right half, lit while the pointer is on it);
let go there and the plugin hears `{ "kind": "row_drop", "room": …, "zone":
"beside" }` at `yf_input`, the person's gesture, so it may answer with
`ui.open_beside`. Let go anywhere else, or Escape, and nothing happens; a
plain click still opens the room. A channel dragged to rearrange the list
hands over to the zone once the pointer leaves the list. The first enabled
plugin in the plugin list that names a zone takes it.

## Signing in to a service

```json
"oauth": [{ "provider": "spotify", "client_id": "your-app-id",
            "scopes": ["user-read-playback-state", "user-modify-playback-state"] }]
```

`oauth`, with `oauth.login`, names each service the plugin signs the person in
to with an app of the author's own, for `oauth.login`
([the ABI](abi.md#signing-in-to-a-service)). `spotify` is one Yapfast knows the
addresses of; any other is a short lowercase name with `authorize` and `token`,
each an `https` address. `client_id` is the app's, from the service's developer
page, and `scopes` are the service's own words. `redirect_port` fixes the
loopback port for a service that wants the redirect URI exact; without it a
free port is used, which Spotify allows for an app whose redirect URI is
registered as `http://127.0.0.1/callback`. Each provider once.

`client_id_setting` names a `string` setting of the plugin's own: when the
person filled it in, its value is the client id, so they can bring their own
app (a Spotify app in development mode lists who may sign in to it);
`client_id` may then be left out, and `oauth.login` says to fill the setting in
first.

A service whose app sends the browser back to its own server, as ReviewDB's
and Decor's Discord apps do, gives that address as `redirect` (`https`, as the
app registered it) beside `authorize`, and no `token` or `redirect_port`:

```json
"oauth": [{ "provider": "reviewdb", "client_id": "915703782174752809",
            "scopes": ["identify"],
            "authorize": "https://discord.com/oauth2/authorize",
            "redirect": "https://manti.vendicated.dev/api/reviewdb/auth" }]
```

The server trades the code itself and gives a token back
([the ABI](abi.md#signing-in-to-a-service)).

## Named parts

A plugin can name what it draws in a slot, so Yapfast knows which of its parts
is on screen and a theme can style one by name. `parts` declares each name
with the slot it is drawn in:

```json
{ "parts": [{ "name": "now-playing", "slot": "banner" },
            { "name": "lyrics", "slot": "dialog" },
            { "name": "confirm", "slot": "dialog" }] }
```

| Field | Meaning |
| --- | --- |
| `name` | 1 to 32 lowercase letters, digits and `-`, starting with a letter, and unique in the manifest |
| `slot` | The slot's id, such as `banner`, `toast`, `dialog`, `profile.badges` or `message`; [the interface](interface.md#slots) lists them |

The interface knows a part as `<plugin-id>/<name>`, such as
`com.example.player/now-playing`, so no two plugins share one, and a name is
declared before the plugin ever runs, so no two of one plugin's trees can claim
it. A slot may have several names: `ui.set_slot` says which one a tree is with
`part`, and a tree that says none — including a `ui.notice`, a `ui.toast`, a
`ui.open_dialog` and a message's decoration — is the first named for its slot,
or no part at all when the slot has none. Naming needs no capability and draws
nothing differently: a part looks as any tree does until a theme says
otherwise. A name a theme couldn't address, or one used twice, refuses the
manifest; a slot this build doesn't have is refused on the plugin's page, as a
`ui` change is. Up to 64 names.

## The interface Yapfast already draws

`ui` names changes to Yapfast's own interface, and needs the `ui.modify`
capability; without it nothing in the section applies. Its four parts:

```json
{ "ui": {
    "menu": [{ "target": "user", "row": "profile", "label": "Wave at", "before": "mention" }],
    "parts": { "hide": ["timeline.typing"] },
    "colors": { "accent": "#7aa2ff" },
    "sizes": { "message-group-gap": 8 } } }
```

| Field | What it changes |
| --- | --- |
| `menu` | A built-in menu row: `target`, `row` (the built-in row's id), and `hide`, `label`, `before` or `after`. A row is hidden, relabelled, or moved before or after another; not before and after both |
| `parts` | `hide` and `replace`, each a list of part ids such as `sidebar.banner`, `message.actions.react` or `composer.gif` ([the list](interface.md#the-manifests-interface-changes)); `ui.hide_parts` hides them at run time |
| `colors` | Theme tokens by name, as `#rgb`, `#rrggbb` or `#rrggbbaa`; `ui.set_colors` sets them at run time, `ui.colors` reads the person's |
| `sizes` | Sizes by name, in logical pixels, each clamped to its range |

The rows, parts, colours and sizes a plugin may name are closed lists, and a
change costs one of the 64 a plugin may make; [the interface](interface.md#the-manifests-interface-changes)
has each list, and the reason a row or a colour is refused there rather than
here. A field of `ui` this build doesn't know — a misspelt `hide`, say — refuses
the manifest, while a name it doesn't have is refused by the interface, which is
the only side that knows what exists in this build, and its reason shows on the
plugin's page.

## Settings

The plugin's page draws a setting from its declaration, so the page exists
before the plugin has ever run:

```json
{ "key": "replacement", "type": "string", "label": "Replacement text", "default": "***" }
```

| Field | Meaning |
| --- | --- |
| `key` | What the plugin reads it by. Two settings with one key are refused. |
| `type` | `string`, `bool`, `select`, `slider`, `number`, `integer`, `list` or `widget` |
| `label`, `description` | What the page shows |
| `default` | The starting value, as its type expects |
| `options` | For `select`: the choices |
| `min`, `max` | For `slider`, `number` and `integer` |
| `pattern` | For `string`: a regular expression the value must match |
| `when` | The same conditions a menu row takes |

A `list` is a list of records a person adds to and edits. A `widget` is a tree
the plugin draws while it runs, and it holds no value of its own.

## Dependencies

```json
{
  "dependencies": { "com.example.base": "^1.2" },
  "optional_dependencies": { "com.example.theme": "~0.4.0" }
}
```

A requirement is `*`, `^1.2`, `~1.4.0` or `=1.4.0`. `^` admits the same major
version at least as high as the one named, and `^0.2` admits `0.2.x` alone,
since a zero major version is its own compatibility boundary. `~` keeps the major
and minor version, `=` is exact, and a bare `1.4.0` means `^1.4.0`.

A required dependency must be installed, enabled and a version that satisfies the
requirement, or the plugin is refused when it is enabled, naming both plugins
and the version that is installed. An optional dependency orders a plugin only
when it is enabled itself. Activation order is by layer: everything a plugin
needs activates before it, and plugins in one layer may activate together. Only
activation has an order; compilation doesn't, because a module needs nothing
from its dependency to compile.

A dependency is also what gives a plugin permission to reach another. The only
call that goes from one plugin to another is `plugin.call`, and it runs only
along an edge the caller's manifest declares, required or optional: the caller
names the callee, the callee doesn't name the caller, so no pair of plugins can
call each other in a loop. `plugin.publish` and `plugin.subscribe` need no edge:
a topic is a name either plugin may use.

Turning a plugin off turns off every plugin that needs it, since one left
enabled over a dependency that is off would be one whose calls were all refused.
Updating or rolling back a plugin stops its dependents in reverse dependency
order, swaps the version, and starts them again in dependency order.

`tweaks` are named switches that parts of Yapfast offer, such as
`messages.attachments.mosaic`. A plugin may set them without holding a
capability, because each one is a behaviour Yapfast already has. No part offers
one yet: the registry in
[`tweaks.rs`](../../crates/yapfast-plugins/src/tweaks.rs) is empty, so every point a
manifest names comes back refused as one this Yapfast doesn't have, and nothing
in the window changes.

## What validation refuses

| Refusal | The manifest's fault |
| --- | --- |
| Not JSON, or not this shape | A syntax error, an unknown field, an id or host pattern that isn't one |
| Another API | `api` isn't 1 |
| A path outside the plugin | `wasm`, `icon` or an asset's path is absolute, empty, or climbs out |
| An asset that isn't one | More than 32, a name that isn't a plain key, a file over 512 KiB or all of them over 4 MiB, or a file that isn't a picture or a sound Yapfast reads (checked at install) |
| Nothing to do | No `wasm`, and no command, menu, setting, rail item, header button, change to the interface or tweak |
| Memory outside the range | `memory_pages` is below 32 or above 1024 |
| A quota too high | `http_response_bytes` or `storage_bytes` is above the most consent may allow |
| A port without its capability | `local-port` is set and `network.local` isn't declared |
| Link hosts without their capability | `link-hosts` is set and `links.offer` isn't declared, or `links.offer` is declared without `link-hosts` and `schemes` |
| Loopback sockets without their capability | `socket-local` is set and `net.socket` isn't declared |
| Web pictures from nowhere | `images.web` is declared and `network` lists no host |
| A command with nothing to say | Its name is empty, or its description is an empty string |
| A label that won't show | A menu row's, rail item's, header button's or `ui` row's label is empty, over 64 characters, or carries a control character |
| An action that isn't a name | A menu row's or button's `action`, or a `ui` row's `row` and anchor, isn't letters, digits, `-`, `_`, `.`, `:` and `@` |
| More than 64 contributions | Menu rows, rail items, header buttons, named parts, or changes to the interface, past 64 |
| A part a theme can't name | A `parts[].name` that isn't 1 to 32 lowercase letters, digits and `-` starting with a letter, or a `parts[].slot` that isn't a plain name |
| Two parts with one name | Duplicate `parts[].name` |
| Two settings with one key | Duplicate `settings[].key` |
| Depending on itself | `dependencies` names the plugin's own id |
| A sign-in that can't work | `oauth` is set and `oauth.login` isn't declared, a provider is named twice, a `client_id` or scope has a space, `spotify` is given addresses, another provider's `authorize`, `token` or `redirect` isn't `https`, a `redirect` comes with `token` or `redirect_port`, or `client_id_setting` names no string setting |

Nothing is executed during validation: the manifest is read, the module's header
and magic are checked, its imports are checked against the two host functions the
ABI offers, and the module is compiled into the cache. A refusal reaches the
person as the sentence above, and no part of the plugin is installed.
