# Plugins

A plugin is a WebAssembly module and a manifest, `yapfast-plugin.json`, read
from a git repository and pinned there to one commit. Yapfast runs the module in
a helper process of its own, [`yapfast-plugins`](../../crates/yapfast-plugin-host),
and talks to it over a pipe of JSON frames. The helper holds no Discord token,
no Matrix session, no network stack and no filesystem; a guest asks Yapfast for
everything through one host function, and the parent answers it. What a plugin
may do is written in its manifest and agreed to at install, line by line:
[permissions](permissions.md).

Plugins are behind a Cargo feature, `plugins`, which is on in a plain build, and
the helper is a separate binary, so a build with the feature off links neither
wasmtime nor `gix`, and carries no plugin state.

## The documents here

| Reads like | Is |
| --- | --- |
| This one | What the plugin system is, what exists, and what doesn't yet |
| [`interface.md`](interface.md) | What a plugin changes in the interface: slots, widgets, named parts |
| [`settings.md`](settings.md) | A plugin's own settings: declaring them, the page that draws them |
| [`manifest.md`](manifest.md) | Every field of `yapfast-plugin.json` |
| [`abi.md`](abi.md) | The frames on the pipe, and the five exports a guest has |
| [`host.md`](host.md) | The helper: its threads, lanes, deadlines, faults and cache |
| [`permissions.md`](permissions.md) | Capabilities, consent, and the network gate |
| [`examples/mcp-bridge`](../../examples/mcp-bridge/README.md), [`examples/media-picker`](../../examples/media-picker/README.md) | Two plugins the powerful tier was made for, as manifests and designs |
| [`audio-processing.md`](audio-processing.md) | The microphone stage a voice changer or a soundboard would use: a design, not yet built |
| [`marketplace.md`](marketplace.md) | The registry repository: entries, icons, review and CI, browsing and updates |
| [`pdk.md`](pdk.md) | Writing a plugin: cargo-generate for a standalone starter, AssemblyScript first, then TinyGo, Rust, C and Zig, with what each costs |
| [`testing.md`](testing.md) | Fixtures, fake Discord, and the measurements |

## The lifecycle

| State | What exists |
| --- | --- |
| Installed | Files under `store/`, and a line in the lock file. Nothing in memory. |
| Enabled | One registry entry in the parent: the manifest's contributions, its permissions and its subscription bits. The helper needn't be running. |
| Active | An instance in the helper, with the pages of memory its manifest asked for. |
| Faulted | It trapped, ran out of memory or missed a deadline. Its instance is gone and it is re-instantiated on its next trigger. |
| Suspended | Three faults in a minute. It stays off until the person presses Restart on its row or page, or turns it off and on. |

```mermaid
stateDiagram-v2
    [*] --> Installed
    Installed --> Enabled: enabled
    Enabled --> Installed: disabled
    Enabled --> Active: first trigger
    Active --> Enabled: idle eviction
    Active --> Faulted: trap, out of memory or a deadline
    Faulted --> Active: next trigger
    Faulted --> Suspended: third fault in a minute
    Suspended --> Enabled: Restart, or enabled by hand
```

Enabling a plugin adds its registry entry and checks its dependencies; it starts
no process. A plugin names what wakes it, `startup`, `command`, `menu` or
`event:message_create` and the like, and is instantiated when one of those
happens. A person waiting on the result is what forces the two exceptions: a
plugin that intercepts outgoing messages is activated at startup, since the first
message must not go out before it is ready, and so is any plugin whose manifest
says `startup`.

**The helper exists only while an instance does.** The parent starts it on the
first activation, and it exits when the last instance is evicted, so wasmtime's
compile threads and a guest's linear memory never outlive the plugins that
needed them. With nothing enabled there is no helper, no thread and no timer:
`AppState` carries no plugin state at all, and the tap points in the send path,
the event path and the menus cost one check each. A plugin that has been
installed but never triggered costs its registry entry.

An instance is evicted after five minutes with no calls, at once when the window
closes to the tray, and when the helper's memory budget is full. A plugin holding
a timer or an open request isn't idle. The contract that follows, and that a
plugin's author has to write to: an instance may vanish between any two calls,
so anything that must survive goes in storage.

A run started with `--no-plugins` reads no plugin and starts no helper, which is
how someone gets their window back when a plugin has made it unusable; the next
run without the flag has its plugins again, since nothing was uninstalled. A
run that didn't close properly with plugins on is asked about at the next
start, naming the plugin the evidence points at, and the Plugins page can
turn every plugin off and back on ([safe mode](settings.md#safe-mode)).

## Keeping it small

A plugin system is a second runtime in the app, so most of the shape above is
there to keep its footprint at nothing while nobody uses it:

- **Copy once.** An event is serialized once, for the plugins that subscribed to
  it, and the helper hands the same bytes to each; an event nobody subscribed to
  is never serialized.
- **Filter before waking.** A subscription's filters — the room, the server,
  this account's own messages — are applied in the parent, so a plugin that
  didn't ask for something is never called with it.
- **Coalesce noise.** Typing, presence and speaking are opt-in and batched at a
  quarter of a second, so a burst arrives as one call carrying several events.
- **Share rather than clone.** A read answers from the `Arc<Snapshot>` and the
  `Arc<ChatMessage>` the app already holds, serialized while borrowed.
- **Evict.** An idle instance goes, and its linear memory with it, which
  WebAssembly can't give back on its own ([the lifecycle](#the-lifecycle)).
- **Stream to files.** A fetch is written to disk as it arrives, and the largest
  payload a plugin handles is capped rather than grown to fit ([the network
  gate](permissions.md#the-network-gate)).
- **Models only while visible.** The marketplace's catalog and the installed
  list exist while the page that draws them is open and not after, and a plugin
  that draws beside a row is asked about the rows on screen, never the channel.

The ceilings these add up to, and how each is measured, are in
[the measurements](../measurements/README.md#plugins).

## Decisions

A few questions have one answer each, and most of the rest of these pages
follow from them.

| Question | Answer |
| --- | --- |
| Where a plugin runs | In a helper process of its own, not in Yapfast ([the helper](host.md)) |
| What a manifest is | Strict JSON, read with the `serde_json` Yapfast already depends on ([the manifest](manifest.md)) |
| What a plugin may change | The plugin system's own surfaces. A plugin reaches Yapfast through the ABI; nothing patches Yapfast's code ([the ABI](abi.md)) |
| Sending with no one there | A capability of its own, whose warning says automated sending can get the account banned ([permissions](permissions.md#the-capabilities)) |
| Where the marketplace lives | A repository in the Yapfast organization, merged by a maintainer who read the source ([the marketplace](marketplace.md)) |
| What a listing promises | An OSI-approved license and a public `source` link; a URL install promises neither |
| Which network first | Discord's events. Every payload carries its network, so Matrix can follow without changing the ABI |
| Which language | AssemblyScript first, then TinyGo, Rust, C or Zig: four PDKs ship in [`pdk/`](../../pdk) and TinyGo costs two pages, and a runtime carried inside a module costs its own memory ([writing a plugin](pdk.md), [the numbers](../measurements/README.md#the-other-collected-languages-measured-the-same-way)) |
| Which platforms | Linux and Windows. The macOS code paths are written and no macOS build ships: nobody has an Apple machine to test one on ([the README](../../README.md#macos)) |
| A hook that fails or runs late | The message goes as it was, unless the manifest asked to block it ([fail-open hooks](host.md#fail-open-hooks)) |
| Updates | Asked for, never taken: a URL install always, a marketplace one until someone builds the setting ([the marketplace](marketplace.md#what-is-not-there-yet)) |
| Installing from a URL | Open to anyone, with *Unreviewed source* said before anything runs ([permissions](permissions.md)) |
| Changing built-in UI | Named rows and parts, never a selector or a patch; consent, attribution and call state are not touchable ([the interface](interface.md)) |
| Recovering from an unusable interface | `--no-plugins` for one run ([the lifecycle](#the-lifecycle)), the question after a crash and Turn all plugins off ([safe mode](settings.md#safe-mode)) |

## What a plugin will never do

Vencord and BetterDiscord plugins run inside Discord's own web page, with
everything the page has. Most of what people use them for is reachable here
through the sandbox: reading and styling messages, adding lines and cards under
them, commands, menus, buttons and settings, the call's state, its own sounds
and pictures, saving a file, HTTPS to the hosts it names. Three things are not,
and won't be, whatever a plugin asks for:

- **The login token.** No call returns it, no event carries it, and the helper
  that runs plugins never holds it. Whoever has the token is the account: it can
  read every message, change the password's email, and keep the account after
  the plugin is gone. Every action a plugin takes goes through a curated call
  that Yapfast carries out with the token on its side of the pipe, under the
  person's own permissions and Yapfast's rate limiter.
- **Discord's traffic.** A plugin can't see, change or fake the requests and
  gateway frames Yapfast exchanges with Discord: no request interception, no
  rewritten responses, no spoofed client properties, no "free Nitro" emoji or
  streaming quality. Those break Discord's terms on the person's account rather
  than the plugin author's, they are how a malicious plugin would hide what it
  does, and a client that fakes what it is gets every Yapfast user's account
  treated as suspect. `discord.com` and its hosts are refused by the network gate
  for the same reason ([the gate](permissions.md#the-network-gate)).
- **Native code.** A plugin is WebAssembly in a helper process with no
  filesystem, no socket and no syscalls of its own, under an OS sandbox where the
  platform has one ([the helper](host.md#the-os-sandbox)). A native library, a
  shell command or a second process would be outside every one of those walls at
  once, and a review of a plugin's source would no longer say what it can do.

The line is drawn at what a person could lose without seeing it go: their
account, their standing with Discord, or their computer. Everything inside it is
declared in the manifest, shown at install, checked again on every call, capped,
and drawn with the plugin's name on it.

The **powerful tier** moves some walls on purpose, because the maintainers
decided plugins like an MCP bridge for a local Claude, or a media picker over
your own folders, are worth having: a folder the person picks, the home folder,
any public website, an endpoint on this computer's loopback behind a token, and
sending without a keystroke. Each of those is declared, shown in a red install
dialog the person confirms, off until *Allow powerful plugins* is turned on in
Advanced, asked about again the first time it is used, marked in red on the
plugin's row, and revocable with one click ([permissions](permissions.md#the-powerful-tier)).
The three things above stay out of that tier too: no dialog makes a copied
token, a lying client or native code safe, so none is offered.

## What a plugin can add

Everything the interface shows before a plugin runs is in its manifest, so a
plugin that has never been activated still appears:

- commands in the composer's `/` list, with typed and required options;
- rows in a message, person, channel, server, role, emoji, sticker, image,
  stream, game, composer or attachment menu, with a closed set of `when`
  conditions and no expression language;
- buttons at the foot of the server rail and in a conversation's header;
- names for what it draws in its slots, so Yapfast knows which of its parts is
  on screen and a theme can style one by name;
- settings the plugin's page draws for it, as strings, numbers, sliders,
  switches, choices, lists of records and a widget tree it draws itself;
- named switches, `tweaks`, for parts of Yapfast that offer them: none does yet,
  so a point a manifest sets is refused as one this Yapfast doesn't have.

Once it is running it can subscribe to events — messages, reactions, typing,
presence, the member list's comings and goings, friends added and removed and
friend requests, the conversation changing, the call and who speaks in it, and
how long this start took — and answer with data to draw: a line under a
message, styles over its words, a card below it, or a tree inside a slot the
interface offers ([the interface](interface.md#decorating-messages)). It can
play its own sounds, show its own pictures and turn one into an emoji, all from
its package's assets ([the manifest](manifest.md#assets)), read the call it is
in, and hand the person a file to save where they choose. It can offer to open
a link the person clicks in an app, beside the leaving dialog's Visit site;
reorder or filter the quick switcher; add a few words to the window's title;
and show pictures from the sites it lists. The interface is
compiled, so a plugin adds no widget; it sends a tree and Yapfast's own
components draw it.

A plugin can also talk to another: `plugin.call` runs one of the other's exports
and answers with what it returned, and `plugin.publish` hands bytes to whoever
subscribed to a topic with `plugin.subscribe`. A call follows the dependency
edges its manifest declares and no others, so two plugins can't call each other
in a loop and neither waits on something that waits on it; a call that would
come back around is refused with the chain that made the loop. A call wakes a
callee that was evicted, and an update of a plugin never leaves a plugin that
needs it running against nothing: the dependents are stopped in reverse
dependency order, the version is swapped with the plugin's handed-on state, and
they are started again. A call made during that moment waits rather than being
told the plugin isn't installed.

What it can't do is become Yapfast. A guest gets no Discord or Matrix token, no
raw authenticated request, no direct socket and no filesystem; network access is
one gated HTTPS fetch to the hosts its manifest names, and nothing else, unless
the person allows a powerful permission, which the parent then carries out on
the plugin's behalf: files in one folder, HTTPS past the listed hosts, and a
loopback endpoint, and raw TCP and WebSocket connections out
([the powerful tier](permissions.md#the-powerful-tier)). It can't
answer with a shape the ABI doesn't define, and a host method this build doesn't
have answers `unsupported`, so a plugin feature-detects instead of failing to
load.

## Where the files live

Everything is in the data directory (the one `--data-dir` names), under
`plugins/`, with one directory beside it for what a fetch writes to disk:

```text
<data>/plugins/
  lock.json               what is installed, with its pinned commit and hashes
  grants.json             what the person allowed, per plugin and per host
  store/<sha256>/         content-addressed: plugin.wasm and manifest.json
  data/<id>/              the plugin's own storage.json and settings.json
  cache/                  wasmtime's compile cache, safe to delete
<data>/plugins-http/      a response body too big for one answer, one file each
```

A plugin loaded from a folder is installed the same way: its manifest and module
are read into `store/`, and it is filed under the folder that holds them, so it
can't be confused with a plugin from a repository. Its saves reload it; see
[the helper](host.md#development-reload).

`store/` is content-addressed because a git object name is a SHA-1 of the commit,
not of the bytes that run: the lock file records the commit it was installed
from, the SHA-256 of the `.wasm` and the SHA-256 of the manifest it was reviewed
with, and the module is hashed before its path is handed to anything. The current
and previous version of each plugin stay in `store/`, so a rollback needs no
fetch. With no plugin enabled, none of it exists: Yapfast creates the directory
when it first installs a plugin and not before.

## The other pages

| Page | What it covers |
| --- | --- |
| [Manifest](manifest.md) | Every field of `yapfast-plugin.json`, its limits and what validation refuses |
| [ABI](abi.md) | The pipe frames, the guest's exports and imports, and the JSON each one carries |
| [Permissions](permissions.md) | Every capability and its sentence, the network gate, grants and revoking them |
| [The helper](host.md) | The helper's threads, lanes, deadlines, faults, eviction, cache and crashes |
| [Writing a plugin](pdk.md) | Which language, the AssemblyScript template, a plugin end to end, and the eviction contract |
| [Testing](testing.md) | The `.wat` fixtures, the helper and gate tests, and measuring memory |

## What isn't wired yet

The core is in place: the helper and its scheduler, the Extism runtime, the bridge
with its registry and store, the content-addressed store and the `fetch`
subcommand, permissions, the network gate and the dialog that asks about a host,
grants and the page that revokes them, the application's actions and taps, the
Rust PDK, and the fixtures and tests for all of it.

Two things are deliberately not there yet:

- **Reading a body larger than one answer.** A response body past 752 KiB is
  streamed to a file in `<data>/plugins-http/` rather than carried in the answer,
  and there the answer stops: it has the length in `bytes`, no `body_base64`, no
  field naming the file and no reason saying why, and nothing deletes the file
  afterwards. A chunked-body frame is what would let a plugin read what it
  spilled.
- **Matrix messages.** Selection, voice, focus and account-ready events are
  tapped where both networks pass; a Matrix message isn't tapped yet, so only
  Discord's gateway feeds `message_create`, `message_update` and
  `message_delete`.

Beyond those, every method the ABI names is answered: `storage`, `settings`,
`http`, `timers`, `ui`, `notify`, `clipboard`, `open`, `media.get`, the `app`,
`account`, `rooms`, `messages` and `people` groups, the `plugin` group's `call`,
`publish` and `subscribe`, the `discord` calls (`set_status`,
`set_custom_status`, `set_activity`, `clear_activity`, `mark_read`, `set_mute`,
`open_room`, `start_reply`, `start_edit`, `reactors`, `pause_invites`,
`add_emoji`, `add_sticker`, `invite`, `moderate`), `audio.play` and `audio.speak`,
`voice.state`, `voice.join` and `voice.leave`, `servers.folders` and
`servers.arrange`, the channel list's `ui.mark_row` and the panel beside the
conversation's `ui.open_beside`,
`files.save`, `assets.list` and `assets.get`, `window.set_title`, the powerful
tier's `fs`, `net.listen`, `net.respond`, `net.connect`, `net.send` and
`net.close`, and the hooks' answers,
`messages.retain` and `identity.decorate`. A method this build doesn't have
answers `unsupported`, which is what a plugin feature-detects on.

What the API doesn't have is the rest of the abilities Yapfast could offer a
plugin: providers, keybinds, more menu targets and widgets, and attachments out
(`messages.send` with bytes, which waits on the chunked frames above). Every
change to built-in UI a manifest can name is applied: hidden and replaced
parts, hidden, relabelled and moved menu rows, the colours and every size. An
`image` cell draws a picture asset, or a picture from one of the hosts the
manifest lists, fetched through the gate.
`microphone` waits on a stage in the voice pipeline with a real-time lane of its
own, a budget in microseconds and a kill switch the audio thread never waits on;
[`audio-processing.md`](audio-processing.md) is the design, and nothing in this
build hears the microphone for a plugin.

The hooks are `message.pre_send`, `message.pre_edit`, `typing.pre_send`,
`attachment.pre_upload`, and the two the interface asks, `link_open` and
`switcher_rank`; `message.decorate` draws through `yf_decorate`,
`identity.decorate` answers through `yf_identity` once per (person, server), and
`code_block.render` through `yf_code_block` once per block — and a plugin's
colours for a block are kept, though nothing draws them yet.
`activity.pre_publish` runs before the Discord session publishes the account's
activities: the session asks a filter the application installs
(`yapfast-discord/src/presence_filter.rs`), which runs the chain and answers
within 150 ms. `media.get`
reads the picture store — what a conversation has already shown — and never
fetches anything. `messages.retain` keeps a row the backend dropped, flagged
deleted, and the `decorate` reply's `hide` and `hide_media` keep a row or its
media out of view, both through their capability.
`docs/plugins/manifest.md` lists the fields: `menus` and `settings` are drawn,
the message menu excepted, since Slint draws it and it takes no changes yet.
`tweaks` are not drawn and nothing offers one: the registry is empty, so a point
a manifest names comes back refused.

## What can go wrong

| Risk | What stands against it |
| --- | --- |
| Discord's terms on client modification and automation | The same position other clients take. Automated sending is a capability of its own, reviewed against, and its consent line says what it can cost |
| A hostile plugin in the marketplace | The pin, the module's hash, a maintainer who read the source, the capability list at install, delisting with a reason, and a guest that never holds a token |
| A URL install that talked someone into it | *Unreviewed source* before anything runs, and every row and widget a plugin draws saying whose it is |
| A flaw in Extism or wasmtime | Extism pinned exactly, the helper separate from the client, and no network, filesystem or token in a guest's reach |
| The compile cache is native code loaded from disk | Only the helper writes it, a guest has no filesystem, and whoever could alter it already has the account |
| A plugin wanting a widget the set doesn't have | The widget set grows by request, so a plugin that needs a new kind gets one for everyone rather than an escape hatch |
| Hiding or disguising something important | The parts a plugin can hide are a short list, its rows are locked out of the danger tone, every change is listed at review and on the plugin's page, and `--no-plugins` turns it all off |
| A row that reflows when a late decoration arrives | The row draws plain until the answer comes, which is bounded at 16 ms, so what moves is one row and not the timeline |
| An unreviewed pin behind a dependency | Dependencies are named at review, and each one must be installed explicitly |
| An ecosystem that wants to rebuild the client | There is no runtime-compiled interface: a plugin sends data, and Yapfast's own components draw it |
