# The ABI

There are two boundaries. Yapfast and the helper speak a frame protocol over the
helper's stdin and stdout; the helper and a guest speak JSON through five exports
and two imports of the ABI's own, on top of the ones Extism supplies to a guest.
Both boundaries are described by
[`crates/yapfast-plugin-api`](../../crates/yapfast-plugin-api), which carries
`serde` and nothing else, because both processes build it.

## Frames on the pipe

One frame is a fixed header and a payload:

```text
u32 payload length (little-endian)
u8  kind
u64 id (little-endian)
payload bytes
```

The header is 13 bytes and the payload is JSON. An event batch is forwarded
verbatim: the parent writes each event once for every plugin that wants it, and
the helper reads only the frame's tag and plugin and hands the guest the events
and topics as the bytes they came in, so an event costs a copy and not a parse
and a re-serialize. Every other message is decoded into its type by the side
that acts on it. `id` pairs a request with its answer, in either
direction, and is 0 when nothing pairs with it; events and log lines carry 0.
The length counts the payload alone. A frame is at most 1 MiB, and a length above
that is a broken stream rather than a big message, so reading it fails instead of
allocating. Writing one larger is refused rather than truncated, since the peer
would read a short frame and lose the stream. A pipe closed between frames is a
clean end, which is how the helper is told to exit; a pipe closed inside a frame
is an error, and so is a kind this build doesn't know.

| Kind | Value | Carries |
| --- | --- | --- |
| `Hello` | 1 | The first frame either way: the API this side speaks |
| `Request` | 2 | Something the other side answers with `Reply` |
| `Reply` | 3 | The answer to a `Request`, or to a guest's host call |
| `Event` | 4 | A batch of events for a guest, carrying no answer |
| `Report` | 5 | What the helper says as it happens: status, fault, exit |
| `Log` | 6 | One line of a plugin's log, ring-buffered by the parent |
| `Bye` | 7 | The helper is going away, and why |

### Yapfast to the helper

Every payload is a JSON object with a `t` naming the variant. The first is
`Hello`, and the helper answers `Ready` with its own version.

| `t` | Fields | Meaning |
| --- | --- | --- |
| `hello` | `api` | Which API the parent speaks |
| `limits` | `memory_mib`, `idle_minutes` | What the person allows the helper: the whole memory budget in MiB and the idle timeout in minutes, 256 and five by default. Sent right after `Ready` and again whenever the person changes one, with id `0` and no answer; a number that isn't an offered step is snapped to the nearest one |
| `load` | `plugin`, `wasm`, `memory_pages`, `wasi` | Load a module and its limits, without activating it |
| `unload` | `plugin` | Drop an instance, keeping nothing |
| `activate` | `plugin`, `load` | Load the module when `load` is there, then instantiate and call `yf_activate`: one request for the whole phase, so the helper is never between a module and its instance. A `load` that replaces a running version carries the hand-off its `yf_deactivate` left, which is how a plugin's state crosses an update |
| `deactivate` | `plugin` | Call `yf_deactivate`, which may hand state to the next activation |
| `kick` | `plugin` | Run an instance again with nothing new: an eviction clock's trigger |
| `event` | `plugin`, `events` | A batch of events, already filtered and serialized |
| `hook` | `chain`, `request` | One hook, for the whole chain at once |
| `decorate` | `plugin`, `request` | Ask a plugin what it draws under a message on screen, with `yf_decorate` |
| `code_block` | `plugin`, `request` | Ask a plugin to colour one code block on screen, with `yf_code_block` |
| `identity` | `plugin`, `request` | Ask a plugin how one (person, server) looks, with `yf_identity` |
| `member_decorate` | `plugin`, `request` | Ask a plugin what it marks one member list row with, with `yf_member_decorate` |
| `command` | `plugin`, `command` | A command the person typed, with its options |
| `invoke` | `plugin`, `function`, `args_base64` | One export of one plugin, called for another: `plugin.call`. Answered with `invoked` |
| `return` | `plugin`, `call`, `answer` | The answer to a guest's host call |
| `evict` | `plugin` | Evict now: the idle clock ran out or the memory budget is full |
| `shutdown` | | The parent is going away; exit |

A hook's `chain` is the plugin ids in activation order, dependencies first and
then by id, so the whole chain is one exchange with the parent rather than one
round trip per plugin. Each plugin in it sees the previous one's subject.

The helper runs that chain one plugin at a time, and gives each its own
deadline: 25 ms for `message_pre_send`, and the chain as a whole 100 ms. A
plugin that runs past its own is cancelled, thrown away and left out of the
answer with a `deadline` fault against it, and the chain goes on with the
subject as it was. `by` names the plugin whose answer the chain ended with, so
the parent can ask what its manifest allows before it acts on a `block`.

A hook's deadlines are the parent's as well as the helper's: it starts the
clock when the person pressed send, so the helper's start, the hello and the
first compile of a module all come out of the same 100 ms. A chain that has
spent its budget before the helper has it is answered unchanged rather than
given a fresh one.

### The helper to Yapfast

| `t` | Fields | Meaning |
| --- | --- | --- |
| `ready` | `api`, `version` | The answer to `hello` |
| `call` | `plugin`, `call`, `request` | A guest wants something from Yapfast: its own number for the call, and the method with its payload. The answer is a `return` frame with that number |
| `activated` | `plugin`, `state`, `memory_pages` | The instance is up, with what the last `yf_deactivate` handed on |
| `deactivated` | `plugin`, `state` | The instance is gone, with its hand-off |
| `hook_done` | `outcome`, `failures`, `by` | A chain's final answer, the plugins that failed on the way, and the plugin whose answer it is |
| `command_done` | `plugin`, `outcome` | A command's answer |
| `invoked` | `answer_base64`, `fault` | The export's answer, or the fault that stopped it |
| `identity` | `plugin`, `person`, `server`, `identity` | How a plugin says one person looks, or nothing |
| `member_decorated` | `plugin`, `member`, `badge` | What a plugin marks one member list row with, or nothing; unchecked, so the parent checks it |
| `code_block` | `plugin`, `block`, `spans` | The spans a plugin gave one code block, or nothing |
| `event_done` | `plugin` | An event batch finished |
| `status` | `plugin`, `status` | A plugin's state changed, for the page and the registry |
| `fault` | `plugin`, `fault` | An instance was discarded, and why |
| `log` | `plugin`, `record` | One line of a plugin's log |
| `usage` | `plugin`, `cpu_micros`, `calls`, `memory_bytes`? | The processor time a plugin's code has taken since the helper started, how many calls into it ran, and the linear memory its instances hold now (Linux only; left out elsewhere), for its page and the devtools; at most once a second a plugin, and once more within a second of its last call or of its instance going |
| `bye` | `reason` | The helper is exiting, and why |

`status` is one of `installed`, `enabled`, `active`,
`faulted { reason, memory_pages }` and `suspended { reason }`. A fault names its
kind, one of `trap`, `out_of_memory`, `deadline`, `bad_module`,
`activate_failed` and `bad_answer`, and carries a sentence a person can read:
`ran out of its 16 MiB`. A log record is its level, its target, its message and
the milliseconds since the Unix epoch.

## The guest's side

The guest ABI is deliberately small, so growing the API never changes the link
surface. The method is a name inside the payload, an unknown method answers
`unsupported`, and `api` in the manifest changes only for a breaking change.

| Direction | Name | Purpose |
| --- | --- | --- |
| Guest export | `yf_activate` | Start, given [`ActivatePayload`](#the-payloads) |
| | `yf_deactivate` | Stop, and hand state to the next activation |
| | `yf_event` | A batch of events and of finished host calls |
| | `yf_hook` | A hook, for a plugin that intercepts |
| | `yf_command` | A command the person typed |
| Host import | `yf_call(request) -> answer` | Ask Yapfast something, and get its answer |
| | `yf_post(message)` | Say something and don't wait |

A guest that doesn't export one of those five is a `bad_module` fault at
activation, so a PDK that forgets `yf_event` fails early and clearly rather than
on the first message. Five more exports are the interface's half of the API, and
optional: `yf_decorate` draws under a message, `yf_member_decorate` marks people
in the member list, `yf_identity` says how one person looks, `yf_code_block`
colours one block, and `yf_input` is told what the person did with something the
plugin drew. A module that declares one is asked for it and one that doesn't is
left alone — the helper reads the export section and calls only what is there,
so a missing one is a plugin that chose not to listen rather than a fault — so a
plugin that draws nothing, marks nobody, says nothing about how people look,
colours no code and ignores clicks exports none of the five.

### The payloads

Every one is JSON, because every PDK language has it and a payload can be read in
a log.

| Call | Argument | Answer |
| --- | --- | --- |
| `yf_activate` | `ActivatePayload { api, plugin, state }`: the API the helper speaks, the id, and what the last `yf_deactivate` handed on | Nothing |
| `yf_deactivate` | Nothing | `DeactivatePayload { state }`, or `null` for none. Cut to 256 KiB |
| `yf_event` | `EventBatch { events, results }` | Nothing |
| `yf_hook` | `HookRequest { hook, subject }` | `HookOutcome` |
| `yf_command` | `CommandInvocation { name, options, room }`, `room` the conversation it was typed in | `CommandOutcome` |
| `yf_decorate` | `DecorateRequest { room, message, author, author_name, body, body_raw, own, pinned, stickers }`: `author` the person's id ([Ids](#ids)), `author_name` the name the row shows, `body` the row's text, `body_raw` Discord's | A widget tree, an object with `tree`, `annotation`, `marks`, `author`, `pictures`, `tooltips`, `emoji`, `replace` (words shown as other words), `hide_links`, `sticker_links`, `hide`, `hide_media` and `blur_media`, or `null` for none |
| `yf_member_decorate` | `DecorateMemberRequest { server, room, member, name, own, bot, roles, role_names, owner, permissions }`: `role_names` in `roles`' order, `owner` whether they own the server, `permissions` their server-wide bits from @everyone and their roles as Discord writes them | `MemberBadge { text, tone }`, or `null` for none |
| `yf_identity` | `IdentityRequest { person, server, name, username, own }` | An `Identity`, or `null` for none |
| `yf_code_block` | `CodeBlockRequest { block, language, text }` | A list of spans, or `null` for none |
| `yf_input` | `InputEvent`, one of `menu` (`{ action, target, room?, emoji? }`: `room` the conversation open when the row was chosen, `emoji` an emoji menu's `{ key, id?, name, animated, url? }`), `widget`, `dismissed`, `keybind`, `clicked`, `overlay_frame`, `overlay_click` `row_click` (`{ room, click }`, a click on a sidebar row the manifest's `row_clicks` takes) or `row_drop` (`{ room, zone }`, a sidebar row dragged onto a drop zone the manifest's `row_drags` names and let go there, the person's gesture) | Nothing |
| `yf_call` | `HostCall { method, payload }` | `HostReturn` |
| `yf_post` | `HostCall` | Nothing |

A `HostCall` is at most 1 MiB less 16 KiB, so it fits one frame to the parent,
and a plugin makes at most 1,024 calls and posts in a second. Past either, the
host function traps: the instance is discarded and the plugin takes a strike.

An event batch arrives as:

```json
{
  "events": [
    {
      "kind": "message_create",
      "network": "discord",
      "at": 1767225600000,
      "room": "room-1",
      "author": "person-1",
      "own": false,
      "payload": { "body": "hi", "id": "message-1" }
    }
  ],
  "results": [{ "call": 7, "answer": { "ok": { "status": 200 } } }],
  "topics": [
    {
      "topic": "word-filter.words",
      "from": "com.example.base",
      "at": 1767225600123,
      "payload": { "words": ["spam"] }
    }
  ]
}
```

### Ids

Every kind of thing has one id, and every event, menu target, slot subject,
request, hook and answer sends that one, whichever surface it came from: a
person read from the timeline is the same id as the one a live message event,
a member row or a menu names. A plugin compares ids as they come. A call takes
the one shape and, for a plugin that kept an older one, the others listed
([`shapes.rs`](../../crates/yapfast-plugin-api/src/shapes.rs)):

| Kind | Sent as | A call also takes |
| --- | --- | --- |
| Person | The bare Discord snowflake, `1206166457415639041`; a Matrix id, `@ann:example.org` | `discord:<id>`, `<@id>`, `<@!id>` |
| The account | Its person id, the same snowflake its messages' `author.id` is: `account.me`, `account_ready`'s `account`, `people.get` | `Discord`, which builds before this gave as the account's id |
| Server | The bare guild snowflake: `servers.list`, `rooms.*`' `server`, `server_join`, `server_remove`, the `server` and `server_header` menus, `servers.folders` | `discord:<guild>` |
| Room | `discord:<guild>:<channel>`, `discord:@me:<channel>` for a DM or a group DM, a thread as its own channel; a Matrix room's id | |
| Message | `d:<snowflake>` (Matrix `e:<event>`), Discord's own message, also for one this client sent this session | A bare snowflake, and in the room on screen an own message's `n:<nonce>` row id an older build gave |
| Attachment | `<message>:<index>`, `d:<snowflake>:0`, in a message's `attachments` and the `image` menu | |
| Emoji | `name:id` for a custom emoji, the character for a unicode one: `reaction_add`'s `emoji`, `discord.reactors`, `expression_pick`, the `emoji` menu (whose input also carries `emoji`, with its picture's `url` and `animated`) | `<:name:id>`, `<a:name:id>`, `a:name:id`; `:name:` for one the message has or the account may use |
| Role | The bare role snowflake; the `role` menu's target is `<server>:<role>` while a server is open | |
| Sticker | The bare sticker snowflake | |
| Tab | The plugin's own `id` from `ui.set_tabs`: the `tab` menu's target and the `tab_*` inputs | |
| Soundboard sound | The bare sound snowflake, with its server's bare guild id beside it as `server` (none for Discord's own): `voice.soundboard_play` | |

Text has two shapes, and every message carries both: `body` is what the
timeline shows (names for mentions, `:name:` for a custom emoji, a time as its
date), and `body_raw` is Discord's (`<@id>`, `<@&role>`, `<#channel>`,
`<:name:id>`, `<a:name:id>`); a `<t:…>` time of a message read from the room on
screen is its date in both, since the timeline keeps no other. A plugin that
writes Discord's text from ids uses the PDK's `discord` helpers
(`user_mention`, `channel_mention`, `role_mention`, `message_link`,
`Emoji::markup`, `timestamp`) rather than its own. A plugin that starts while
a conversation is open is told which with a `room_selected` whose payload says
`start: true`, before whatever started it, and a menu row's input names the
open room too.

A message has one id everywhere: `d:<id>` for Discord, in a message event,
`message_delete`, a reaction event's `message`, `reply_to`, `messages.get` and
`messages.history`, a decoration's and a menu row's subject, and what
`messages.edit`, `delete`, `react`, `jump_to` and the rest take (a bare
Discord id is still read as its `d:` form). A message's payload is the message as `messages.get` answers it, each file in
`attachments` with its name, size, type and `media`, the address `media.get`
reads. `message_delete`'s is `{ "id": … }`, with `"message"` too, the message as
it was, when a conversation Yapfast holds had it loaded, which is what a logger
keeps.

An event with a `room` whose payload is an object also carries `room_name`, the
conversation's name as the sidebar shows it, unless the payload has its own. A
message's payload says `flags` (Discord's message flags: `4` its embeds are suppressed, `4096` it was sent silently), `embeds` (`[{ url, title, description, provider, author, footer, colour, video }]`, its link previews and bots' embeds as the timeline shows them), `pinned`, `webhook` (a Discord webhook sent it, so its
author is the name and picture the webhook gave and no account),
`stickers`, `[{ id, name }]`, when it has any. A reaction event's payload is `{ message, key, emoji, person }`, `person` who reacted or took theirs back, also the event's `author`, `emoji` its id (`name:id`) and `key` the chip's `:name:`. A message has `body_raw` beside `body`: the
text as Discord holds it, each mention `<@id>`, `<@&role>` or `<#channel>` and
each custom emoji `<:name:id>` where `body` reads the name the timeline shows,
for a live event, the room on screen and a message read from another channel
alike ([Ids](#ids)).

`topics` is there only when something was published to a topic the plugin
subscribed to; a batch with none has no field at all. Each entry is one
`plugin.publish`, and a subscriber handles them after the batch's events.

The top-level fields are what a subscription filter reads, so the parent filters
before the helper is woken and a plugin that didn't subscribe is never sent a
payload. A field over 64 KiB is cut and flagged rather than the event being
dropped: the payload becomes `{ "truncated": true, "bytes": 65540, "text": "…" }`,
so a plugin still sees that its message was long. Typing, presence, speaking
and the member list's comings and goings are opt-in and coalesced, so a burst is
one call with several events rather than one call each.

| Event | Payload | Tapped where |
| --- | --- | --- |
| `typing` | `{ "name": … }` | Discord's gateway, for any channel the account may read |
| `presence` | `{ "person": …, "name": …, "presence": "online"\|"idle"\|"dnd"\|"offline", "friend"? }` | The open room's member list, once per person whose presence moved; the first list of a conversation says nothing, and someone who left is not reported. A friend's presence comes too, wherever they are, with no room and `"friend": true`, from the friends list Yapfast keeps |
| `speaking` | `{ "person": …, "speaking": true\|false }` | The call's own voice state, once per person whose voice started or stopped, which is what `discord_audio` hears in its frames |
| `profile_open` | `{ "person": …, "server"?: …, "large": …, "beside_dm": … }` | A person's profile opened: the card, the full profile (`large`) or the one beside a DM (`beside_dm`), with the server it shows them in; once each time it opens, with `people.read`. Draw `profile.badges` and `profile.section` for them with `ui.set_slot`'s `person` |
| `member_join` | `{ "person": …, "name": … }` | The open room's member list, once per person who appeared in it since its last list; the first list of a conversation says nothing |
| `member_leave` | `{ "person": … }` | The same list, once per person who left it |
| `spotify_state` | `spotify.now`'s answer, or `{ "playing": false }` | The song the session shares for the linked Spotify, once per change |
| `voice_join` | `{ "person": …, "name": …, "room": … }` | `voice.read`, opt-in and coalesced. Someone came into a voice channel's or a DM's call the sidebar lists, any of them, not only the one this account is in; compared each time the lists change, and the first lists after the plugin starts say nothing |
| `voice_leave` | `{ "person": …, "room": … }` | `voice.read`, opt-in and coalesced. Someone left one |
| `folders_change` | `{ "entries": … }`, as `servers.folders` answers | `servers.read`. The rail's server list changed, here or on another client; the first lists after the plugin starts say nothing |
| `beside_change` | `{ "room": …\|null, "split": …, "open": …\|null }` | `servers.read`. The panel beside the conversation showed a room (`split` when a plugin's `ui.open_beside` put it there, else a thread), or closed (`room` null); `open` is the conversation it is beside. Once a change |
| `composer_change` | `{ "room": …, "text": … }` | `drafts.read`. A composer's text after each edit the person makes, as the draft Yapfast keeps for that conversation; a burst of keys is one call |
| `expression_pick` | `{ "kind": "emoji"\|"sticker"\|"gif", "id": …, "name": …, "url"?: …, "inserted": … }` | `drafts.read`. The person picked an emoji, a sticker or a GIF in the picker or the `:` suggestions, in the room the event names: `id` an emoji's picker key (the emoji, or `name:id`), a sticker's or GIF's id, `url` a sticker's or GIF's address, and `inserted` whether it went into the composer rather than being sent or reacted with. A gesture for the plugins told |
| `media_open` | `{ "kind": "image"\|"video"\|"audio"\|"voice", "message": …, "index": …, "name"?: …, "url"?: …, "width"?: …, "height"?: … }` | `media.read`. A message's picture opened in the viewer, or its video, sound file or voice message started playing (a voice message from its start), `index` the attachment's place in the message and `url` its address |
| `message_click` | `{ "message": …, "clicks": 1\|2, "own": …, "ctrl": …, "shift": …, "alt": …, "meta": … }` | `messages.read`. The person clicked a message's row (`clicks` 1, as the button comes up) or double-clicked it (2, sent as the second button comes up, then that release as a 1 again: 1, 2, 1), on its text too, with the keys they held, `own` when it is theirs. A gesture for the plugins told, so a double-click may start an edit or a reply. The timeline listens only while a plugin does, and a click on a link, a button or a picture is that one's own |
| `message_click` | `{ "message": …, "clicks": 1\|2, "own": …, "ctrl": …, "shift": …, "alt": …, "meta": … }` | `messages.read`. The person clicked a message's row (`clicks` 1, as the button comes up) or double-clicked it (2), with the keys they held, `own` when it is theirs. A gesture for the plugins told, so a double-click may start an edit or a reply. The timeline listens only while a plugin does, and a click on a link, a button or a picture is that one's own |
| `idle_change` | `{ "idle": true\|false, "since_ms": … }` | `presence.write`. Nobody has used Yapfast since `since_ms` (Unix milliseconds), or someone is using it again (`idle` false, `since_ms` null), as Discord is told of it: once as the absence starts and once as it ends; an absence `presence.idle_options` keeps past the return ends at `presence.wake` |  |
| `call_incoming` | `{ "room": …, "caller": "<user id>", "caller_name": …, "group": true\|false }` | A DM's or group DM's call started ringing this account; told once per call, whether or not Do Not Disturb or `voice.ignore_call` keeps it quiet, so a plugin may `voice.decline` it. `voice.read` |  |
| `message_click` | `{ "message": …, "clicks": 1\|2, "own": …, "ctrl": …, "shift": …, "alt": …, "meta": … }` | `messages.read`. The person clicked a message's row (`clicks` 1, as the button comes up) or double-clicked it (2), with the keys they held, `own` when it is theirs. A gesture for the plugins told, so a double-click may start an edit or a reply. The timeline listens only while a plugin does, and a click on a link, a button or a picture is that one's own |
| `pane_fold` | `{ "pane": "sidebar"\|"members", "open": …, "pinned": … }` | `servers.read`. A pane a plugin folds (`ui.fold_panes`) unrolled, folded, was pinned or unpinned, by the pointer, the pin at its top or `ui.pin_pane`: told as it happens, so a plugin keeps the person's pin across restarts and gives it back with the fold's `pinned` |
| `beside_focus` | `{ "beside": …, "room": …\|null }` | `servers.read`. Typing moved into the composer of the room in split view (`beside: true`, `room` that room) or out of it, by a click in a composer, Tab, or `ui.focus_beside`; told once a change. A plugin marks the split with `ui.mark_beside` while typing is on the other side, as the owner's split view does |
| `folder_toggle` | `{ folder, open, servers: [id] }` | `servers.read`. A folder of the rail opened or closed: the person's click on the rail or a plugin's column, or a theme's tree; `servers` are its servers' bare ids in the rail's order. `servers.folders` also says which are `open` |  |
| `privacy_change` | `{ on, why, level, surfaces, sounds_silenced, notifications_silenced }`, as `privacy.state` answers | No capability. Streamer mode came on or went off, or its level or what it covers changed (from the person, a shared screen, a capture app or a plugin's `privacy.request`); not told at startup while it is off |  |
| `reply_start` | `{ room, message, author, author_name, own, ping }`: the message replied to (`d:<id>`), its author by id and name, whether it is the account's own, and the reply bar's @ as the reply starts | `messages.read`. The person started a reply, with Reply or a plugin's `discord.start_reply`; `composer.reply_ping` sets the @ for that reply as a click on it does |  |

`voice_state` isn't coalesced: it is sent when the call changes as a whole —
joined, left, a phase, this account's mute or deafen, its screen or camera, the
stream it watches, or anyone's arrival, departure, mute, deafen, screen or
camera — and carries the call as `voice.state` answers it, below. A call that
ended is `{ "room": null, "people": [] }`. Who is speaking is `speaking`'s, so a
busy call doesn't resend the whole call four times a second.

These are sent as they happen:

| Event | Payload | Needs, and tapped where |
| --- | --- | --- |
| `startup_timing` | `{ "window_ms": …, "ready_ms": … }` | `app.timing`. Once a session, when Discord's gateway first says the account is online: milliseconds from the process starting to its window being built and to that moment, each `null` when it wasn't measured. Time spent signing in counts, so a start that waited on a person reads long |
| `relationship_add` | `{ "person": …, "name": … }` | `relationships.read`. The friends list Yapfast keeps from Discord's `RELATIONSHIP_ADD`, `UPDATE` and `REMOVE` (`yapfast-discord/src/service/tracker.rs`), once per person who became a friend, an accepted request included |
| `relationship_remove` | `{ "person": …, "name": …, "was": "friend"\|"request" }` | The same lists, once per friend or request that went |
| `relationship_request` | `{ "person": …, "name": …, "incoming": true\|false }` | The same lists, once per friend request that arrived or was sent |
| `room_selected` | The room, as `rooms.get` answers it, and `start: true` when it is the room that was open as the plugin started | `servers.read`. The person opened a conversation, or the same one again to retry it; a plugin that starts (turned on, restarted, woken by a menu row or a keybind) with one open hears of it first |
| `account_ready` | `{ "account": …, "trusted": … }` | The account signed in and its lists are here; `account` its person id, once Discord has said it |
| `server_join` | `{ "server": …, "name": … }` | `servers.read`. The server list Yapfast keeps from Discord (`GUILD_CREATE` for a server joined, docs.discord.food, gateway events), once per Discord server that appeared in it while Discord was online |
| `server_remove` | `{ "server": …, "name": … }` | The same list, once per server that left it: left, kicked, banned or deleted (`GUILD_DELETE` without `unavailable`). An outage keeps the server listed as unavailable, so it says nothing, and neither does signing in or a reconnect |
| `group_dm_remove` | `{ "room": …, "name": … }` | `servers.read`. The DM list, once per group DM that left it: left, removed or deleted |
| `game_start` | `{ "name": …, "started_ms": … }` | `activity.read`. The game Yapfast sees this account playing (its own game detection and Discord's), once per game that started, `started_ms` when the game says; whether the game is shared on the profile doesn't matter |
| `game_stop` | `{ "name": … }` | The same, once per game that stopped; one game changing to another is a stop and a start |
| `key_down` | `{ "code": …, "key"?: …, "repeat": … }` | `keys.read`. A key went down while a Yapfast window had the keyboard, wherever the focus was in it, a text field that took the key included, as a web page's `keydown` listener on `document` hears it. `code` is the physical key as the web's `KeyboardEvent.code` names it (`KeyA`, `Digit1`, `Backspace`, `CapsLock`, `Enter`, `ArrowUp`, `ShiftLeft`, `MetaLeft`, `Space`, ...; `Unidentified` for one the system can't name); `key` is the web's `KeyboardEvent.key`, only for a key that types nothing (`Shift`, `CapsLock`, `Enter`, `ArrowUp`, `AudioVolumeUp`, ...), and left out for a key that types a character, Space included: the character typed is never told. `repeat` is the key held down repeating. Never told while Yapfast is in the background, and nothing pressed in another app reaches it. Not a gesture |
| `key_up` | `{ "code": …, "key"?: …, "repeat": false }` | `keys.read`. That key came up, named as `key_down` names it. A key let go while another app had the keyboard is not told, as the web's `keyup` isn't, so a plugin that keeps the keys held down should expect a down without its up |

The relationship events compare the friends list and the requests when the
people lists change, and nothing while no plugin listens; the first read after a
plugin starts listening says nothing, as the member list's does. The server, group
and game events work the same way on the server list, the DM list and the game.

`member_join` and `member_leave` read the member list Yapfast holds for the
conversation on screen: in a DM, a group or a small server that is everyone in
it, and in a large server it is the part of the list Discord has sent, so a
plugin should read them as "appeared in" and "left" the list rather than as a
server's joins. Both need `people.read`, are opt-in and coalesced like presence,
and cost nothing while nobody subscribed.

`presence` costs one comparison per member of a list that arrived, and `speaking`
one per participant of a voice state that changed; neither builds an event while
no plugin declared the capability its subscription needs.

A hook's subject is a draft about to be sent, a file on its way up, a typing
indicator about to go, the activities about to be published on the account,
or a notification about to show. `activity_pre_publish`, with
`presence.write`, is asked each time the Discord session publishes the
account's presence: the subject is `{ "activity": [ … ] }`, the activities as
the gateway takes them (Discord's `type`, `name`, `application_id`, `details`,
`state`, `timestamps`, `assets`, `url`, `party`, the custom status as type 4
among them), and `changed` answers the list to publish instead: a game left
out, a song's own name in `details`, a stream's `url`. The custom status is
the person's own and stays whatever the answer, a list of ten at most is
published, and `block` publishes none but the custom status. A chain that
runs late (150 ms) publishes them as they were. The answer is
`unchanged`, `changed` with the new subject, which the next plugin in the chain
sees, or `block` with a reason. A `block` stops the message only from a plugin
whose manifest says `"on_failure": "block"`, which needs `messages.intercept`;
from any other it is the fail-open answer and the message goes as it was.

A draft may say more, all of it Yapfast's (an answer can't change it), while a
plugin asked the picker to offer what this account can't use
(`ui.picker_options` `locked_emoji`, `locked_stickers`, with
`messages.intercept`): `locked_emoji`, the custom emoji in `body` it can't use
where it goes, each written in `body` as Discord's `<:name:id>` (`<a:name:id>`)
and listed as `{ id, name, animated, server }`; and for a sticker picked in the
picker, which goes as a message of its own, `stickers` (its id) and
`locked_stickers` (`{ id, name, format, server }`, `format` Discord's
`format_type`), with `body` empty. With either, `embed_links` and
`attach_files` say whether link previews and files are allowed there (always in
a DM). An answer's `stickers: []` sends its `body` alone in the sticker's
place; leaving `stickers` out keeps it, and none can be added. The composer's
own text is not touched by a sticker's chain.

```json
{ "hook": "message_pre_send",
  "subject": { "draft": { "room": "room-1", "body": "hi", "attachments": [],
                          "reply_to": "d:5", "reply_ping": true } } }
{ "hook": "message_pre_send",
  "subject": { "draft": { "room": "discord:1:2", "body": "nice <:pog:9>", "attachments": [],
                          "locked_emoji": [{ "id": "9", "name": "pog", "animated": false, "server": "3" }],
                          "embed_links": true, "attach_files": true } } }
{ "hook": "message_pre_send",
  "subject": { "draft": { "room": "discord:1:2", "body": "", "attachments": [], "stickers": ["7"],
                          "locked_stickers": [{ "id": "7", "name": "wave", "format": 1, "server": "3" }],
                          "embed_links": true, "attach_files": true } } }
{ "hook": "typing_pre_send",
  "subject": { "typing": { "room": "room-1" } } }
{ "hook": "attachment_pre_upload",
  "subject": { "attachment": { "room": "room-1", "name": "cat.JPG", "bytes": 2048,
                               "content_type": "image/jpeg", "upload": 7 } } }
```

Two hooks are asked by the interface, and neither can stop anything:

```json
{ "hook": "link_open",
  "subject": { "link": { "url": "https://open.spotify.com/track/1" } } }
{ "hook": "switcher_rank",
  "subject": { "switcher": { "query": "ge", "places": [
      { "id": "d:1/2", "name": "general", "kind": "channel" },
      { "id": "d:dm/3", "name": "Ann", "kind": "dm" } ] } } }
```

`link_open` is asked when the person clicks a web link on a host the plugin's
`link-hosts` lists, each such plugin on its own, with 50 ms each and 150 ms in
all: the answer is `changed` with the same `url` and an `offer`, `{ "label":
"Open in Spotify", "uri": "spotify:track:1" }`, whose words are 1 to 32
characters on one line and whose scheme the manifest's `schemes` lists. The
leaving dialog shows at once and the offer joins it beside Visit site, under the
plugin's name; an offer about another link, or later than that, isn't shown.
`switcher_rank` is asked of the first plugin with `switcher.rank` for each
search, with the first 50 places in Yapfast's order: the answer is `changed`
with the same `query` and the places in its own order, any left out being
hidden. One that adds a place or names one twice is ignored, and the list keeps
Yapfast's order until the answer comes, within 60 ms.

`notification_pre_show` is asked, with `notifications.intercept`, before a
notification about a message shows, the chain's plugins in turn within 150 ms,
and in Do Not Disturb too:

```json
{ "hook": "notification_pre_show",
  "subject": { "notification": { "room": "d:1/2", "message": "d:3", "author": "4",
      "author_name": "Ann", "title": "Ann in #general (Friends)", "body": "hi",
      "mention": false, "direct": false, "dnd": false, "status": "online",
      "silent": false, "reply_author": "5", "reply_author_name": "Bob",
      "avatar": true, "show": true, "quiet": false } } }
```

`status` is the account's status on Discord (`online`, `idle`, `dnd`,
`invisible`, or empty when Yapfast doesn't know it), `silent` says the message
was sent @silent, and `reply_author` and `reply_author_name` name who the
message it replies to is by, by their name where it was sent (empty for no
reply, or one whose original Discord didn't send). The answer is `unchanged`
(it shows as Yapfast would, and not in Do Not Disturb), `changed` with the
notification as it should be (its `title` and `body` as they should read, an
empty one blank; `avatar`: `false` leaves the author's picture out; `show`:
`false` keeps it from showing, `true` shows it through Do Not Disturb, `quiet`: `true`
shows it without its sound, and `volume`, 0 to 100, plays its sound at that
percent of how loud the settings would, as NotificationVolume does; and
`buttons`, up to 3 `{ id, label }` after Yapfast's own Open, checked as
`notify.send`'s are, their words up to 32 characters), or
`block` to keep it from showing. A chain that
runs late shows it as Yapfast would. A button's press hands the plugin whose
answer added it `clicked { from: "notification", id }`, its gesture, and opens
no room; a click on the notification itself still opens its room, as Yapfast's
own does. Buttons that fail the check are left off and the rest of the answer
stands. Linux's notifications draw them as actions; Windows' toasts keep Open
alone.

A held message keeps the destination, reply target and files selected when
the person pressed Send. A split pane resolves mentions against its own
authors. If the destination closes, the message stays unsent. An edit's
answer is discarded if the person cancels the edit or types a new version.
An upload's reviewed name is the one sent with the file, even when its
local path has a different name.

A reply's draft says `reply_ping`, whether it pings the person it replies to
as the reply bar's switch has it, and a `changed` draft sets it either way,
which the send carries; a message that notifies nobody starts its `body` with
`@silent`, as the person's own does.

An indicator has nothing to change, so `changed` is refused for it: a plugin
either lets it go or, with `typing.intercept`, withholds it with `block`. A file
is answered by `changed` with the `attachment` it should be uploaded as — a new
`name`, and a `content_type` or a byte count it may narrow but not raise — or by
`block` with the reason the person sees where the file would have gone. Both
chains answer under a deadline of their own, so the composer never waits longer
than a table's worth of them ([the helper](host.md#deadlines)).

`toast_pre_show` is asked, with `notifications.intercept`, before another
plugin's toast (`ui.toast`) or system notification (`notify.send`) shows, the
chain's plugins in turn within 150 ms; the plugin that posted it isn't asked
about its own:

```json
{ "hook": "toast_pre_show",
  "subject": { "toast": { "plugin": "com.example.timer", "kind": "toast",
      "title": "Ann", "text": "is back", "from": "Friends", "avatar": "https://…",
      "icon": "", "room": "d:1/2", "message": "", "timeout_ms": 8000,
      "sticky": false, "key": "", "show": true } } }
```

`kind` is `toast` for a card, `notification` for a `notify.send` notification
(whose `title` is the plugin's name, whose `room` is the one it is about: the
click's room when the poster named one, else the open conversation; and which
has no `from`, `avatar`, `icon`, time or key). The answer is `unchanged` (it
shows as posted), `changed` with the toast as it should be (`title`, `text`,
`from`, `avatar` (`""` for no picture), `icon`, `timeout_ms`, `sticky`, and
`show`: `false` keeps it from
showing; a notification takes only `title`, `text` and `show`), or `block` to
keep it from showing. `plugin`, `kind`, `room`, `message` and `key` are the
poster's and don't change. The poster is answered as if its toast was drawn
either way; a chain that runs late shows it as posted.

`voice_pre_leave` is asked, with `voice.soundboard`, when the person leaves the call
this account is in (its button, or a plugin's `voice.leave`), before the call
closes: the place Discord's ExitSounds patches `disconnect()` to play a
soundboard sound first. Its subject is `{ "voice_leave": { "room": … } }`, the
call's room. Nothing in it changes and the call can't be kept: every answer,
`block` too, lets it close, which it does when the chain ends or after 500 ms.
A `voice.soundboard_play` made inside the hook is sent before the call closes,
and the call waits up to 3 seconds for Discord to take it. Switching to
another call or being moved isn't a leave and asks nothing.

### A file's bytes

`upload` names the file while the chain holds it. A plugin in the chain may read
it, inside its hook, and a plugin that wants more time answers `changed` with
the same `attachment` and `"hold": true`: the plugins after it in the chain
still see the file (and may rename it, but not let go of the hold), the composer
says "*Name* is working on cat.JPG." and goes on without the file, and the file
is the holding plugin's until it says what goes, whoever answered after it. Nothing about the file is ever whole
in memory: a read is one piece off the disk, a write goes straight to a file of
its own, and an upload to another host is streamed from the disk by the network
gate.

| Call | Payload | Answer |
| --- | --- | --- |
| `uploads.read` | `{ upload, offset?, length?, replacement? }`, at most 512 KiB a piece | `{ data_base64, offset, bytes, eof }`, `bytes` the whole file's size |
| `uploads.write` | `{ upload, offset, data_base64 }`, each piece where the last ended | `{ written }`, the bytes written so far |
| `uploads.finish` | `{ upload, send: "original" \| "replacement" \| "nothing", name?, insert? }` | `true` |

`uploads.write` is for a plugin that held the file, and writes the file that
goes in its place, which is held to the room's own limit (Discord's for the
account and the conversation); `replacement: true` reads that file back.
`uploads.finish` ends the hold: the person's file, the plugin's or nothing goes
with the message, under `name` if it gives one, and `insert` is text put into
that conversation's composer, after what is there: the link to the file on the
plugin's own host, say. A plugin that is turned off, suspended or uninstalled
with a file held lets it go as the person picked it.

`http.fetch` takes the held file as its body with `body_upload` in place of
`body_base64`:

```json
{ "method": "POST", "url": "https://catbox.moe/user/api.php",
  "body_upload": { "upload": 7,
                   "form": { "field": "fileToUpload",
                             "fields": [["reqtype", "fileupload"]] } } }
```

Without `form` the file is the whole body; with it, it is one part of a
`multipart/form-data` form with a boundary and a `Content-Type` made here, the
text `fields` first, `filename` the upload's name unless given and its part's
type `application/octet-stream` unless `content_type` says. `replacement: true`
sends the plugin's written file. The length is sent as `Content-Length`, the
request goes through the same gate as any other, and the host still has to be
in the manifest's `network` (or allowed in a dialog). The answer is the host's,
as `http.fetch` answers any request.

A command's answer is `none`, `notice` with a line for the person to see in the
room they typed it in, `value` with the plugin's own JSON, or `failed` with a
message.

`yf_decorate` is asked by the parent for a message on screen, and never by a
guest's own call: it answers the widget tree `interface.md` describes, or
`null` for "nothing under this one". The parent checks the tree, so a plugin
that answers a shape the widget set doesn't have simply draws nothing.

The answer may also keep the row or its pictures out of sight, which is what
`messages.filter` is for:

```json
{ "hide_media": true }
{ "blur_media": true }
{ "hide": true, "tree": { "rows": [ { "cells": [ { "kind": "muted", "text": "hidden" } ] } ] } }
```

A bare tree is still an answer, so a plugin that only draws says what it always
said. The object form may also carry a line under the text and styles over its
words, both of which need `messages.read`:

```json
{ "annotation": { "text": "hello (from French)", "tone": "muted" },
  "marks": [{ "text": "bonjour", "style": "highlight" }],
  "tree": { "rows": [ { "cells": [ { "kind": "badge", "text": "fr → en" } ] } ] } }
```

An annotation is one line of at most 280 characters in `normal`, `muted`,
`accent`, `success` or `warning`; a mark names 1 to 200 characters of the text
and one of `bold`, `italic`, `strike` or `highlight`, and a message takes 16. The
parent checks both where they arrive and drops what doesn't check out, keeping
the rest. What they can't reach — the author, the time, Yapfast's badges — and
how the answers are kept per message and per plugin version is in
[the interface](interface.md#decorating-messages). `hide` takes the whole row out of view and `hide_media` takes its pictures
and files and leaves its text: both are display only, nothing is deleted and
nothing is sent, and both need `messages.filter`. A plugin without that
capability has the flags dropped and keeps whatever it drew, so a plugin that
declares `decorate` alone can draw under a row and cannot make it go away.

`messages.retain` is the other half of showing what went: a plugin that declares
it keeps a deleted row on screen, flagged `deleted` with its text, while the
backend's new timeline no longer holds it. The plugin is told about the deletion
by the `message_delete` event, which is where the row it stores comes from. The
merge is the parent's (`plugins/retention.rs`), so a plugin keeps the row by
declaring the capability and needs no call.

Kept rows outlive a restart: the parent writes each conversation's down in
`<data>/plugins-retained/<conversation>.json`, the newest 500 of them, with who
wrote each, when, its text and when it went (not its reactions, pictures or
embeds), and puts them back, flagged, between their neighbours when the
conversation loads again while a plugin holds `messages.retain`. Only rows
inside the window that loaded come back, and none the backend still has. Hide
this deleted message forgets one for good.

`yf_identity` is asked once per (person, server) and not once per message, so
the answer is a description of a person and not of a row:

```json
{ "person": "person-1", "server": "server-1", "name": "Ada",
  "username": "ada", "own": false }
```

```json
{ "display_name": "Ada Lovelace", "name_colour": 11580159,
  "avatar": "https://example.test/ada.png",
  "banner": "https://example.test/banner.png",
  "decoration": "https://example.test/decoration.png",
  "pronouns": "she/her", "badges": ["early", "bug-hunter"],
  "theme_colours": [1122867, 4474111] }
```

Every field of the answer is optional: a plugin that changes only the name
answers only the name, and the rest stays as Yapfast had it. `null`, or an
answer with nothing in it, says nobody changed this person, which the parent
keeps as an answer so it isn't asked again. A name, a pronoun line or a badge
is one line of at most 64 characters, there are at most 8 badges, a colour is
`0xRRGGBB` (`theme_colours` two of them, the top and bottom of their profile
card's theme, in place of theirs, as FakeProfileThemes decodes from a bio), and
a picture address is `https` and at most 2048 characters: a field that isn't
is dropped, and the rest of the answer still applies.

An answer applies wherever Yapfast draws the person unless it says where:
`places` lists them (`message`, the author line and its badges; `mention`;
`member_list`; `voice`; `typing`; `profile`), and `name_places`,
`colour_places` and `avatar_places` each say it for one field in place of
`places`. So a plugin that colours names in chat but not in the member list
answers `{ "name_colour": 11580159, "colour_places": ["message", "mention"] }`.
The answer is still one per (person, server).

`yf_input` is the click, not the question: the interface has already changed — a
toggle took its value, a notice left the screen — so there is nothing to answer.
`menu` carries the row's `action` and what the menu was about, `keybind` the
keybind action the person's keys ran, `widget` the slot,
the widget's id, its new value and what it was drawn on, and `dismissed` the slot
the notice was in. A plugin that wants the person to see something says it with
`ui.notice` or by drawing again.

`yf_code_block` is asked once per code block, named by the hash of its content
and language, and only for the blocks of the messages on screen:

```json
{ "block": "9f2c…", "language": "rust", "text": "let x = 1;" }
```

```json
[{ "text": "let", "tone": "keyword" }, { "text": " x = 1;", "tone": "plain" }]
```

A tone is one of `plain`, `comment`, `keyword`, `string`, `number`, `function`,
`type`, `variable`, `operator`, `punctuation` and `error`, and never a colour:
how a tone looks is the interface's to decide, the way a widget cell's is. The
answer must **spell the block exactly**, character for character, in at most 512
spans, none of them empty; a set of spans that doesn't is refused where it
arrives and the block is drawn plain. A plugin colours a block and never changes
what it says. `null`, or nothing, is an answer too, and is kept: the block is
plain and isn't asked about again.

A settings change arrives as the answer to the `settings.on_change` call that
asked for it: the keys that changed, with the values they hold now, and the
input of a widget one of its settings draws when that was what the person used.

```json
{ "changed": { "mode": "hide" } }
{ "widget": { "setting": "preview", "id": "reset", "value": "clicked" } }
```

### Host calls

`yf_call` takes a method name and a payload, and its answer is one of:

| Answer | Meaning |
| --- | --- |
| `{ "ok": … }` | The method ran, and the payload is the method's own answer |
| `"unsupported"` | This build doesn't have this method, so a plugin can feature-detect |
| `{ "denied": { "reason": … } }` | Yapfast refused: a missing capability, a host not granted, or a cap reached |
| `{ "pending": { "tag": … } }` | The answer is coming as a later event tagged with that value |
| `{ "error": { "message": … } }` | The call was understood and failed |

The calls the application carries out answer `true` when they did, and a
`denied` or `error` when they didn't. They reach the application's own actions,
so nothing waits on a person:

| Call | Payload | What it does |
| --- | --- | --- |
| `messages.send` | `{ room, body }` | Sends, within the 5-per-10-s cap, with a gesture behind it or `messages.send.background` |
| `messages.edit` | `{ room, message, body }` | Edits one message; `@Name` and `:name:` go as Discord's `<@id>` and `<:name:id>`, as a send's do |
| `messages.delete` | `{ room, message }` | Deletes one message |
| `messages.react` | `{ room, message, emoji, add? }` | Reacts with the emoji, by any shape [Ids](#ids) lists; `add: true` only adds (a reaction given already stays), `false` only takes away, and without it the call toggles as a click does |
| `messages.jump_to` | `{ room, message }` | Shows that message in its room |
| `composer.get_draft` | `{ room, detail? }` | The person's draft there, as a string; with `detail`, `{ body, caret, selection }`, the caret and the selection `[start, end]` (or null) as byte offsets in the body, as the composer shows them in the open conversation (the end of the draft elsewhere) |
| `composer.set_draft` | `{ room, body }` | Replaces it, which the composer shows at once |
| `composer.insert` | `{ room, text }` | Writes after it, never over it |
| `composer.reply_ping` | `{ room, ping }`, with `messages.intercept` | `true`: the reply bar's @ in `room` on or off for the reply being written there, as a click on it sets it (the person may still flip it); `false` when no reply is being written there |
| `notify.send` | `{ text, room?, id?, buttons? }`; `buttons`, up to 3 `{ id, label }` (32 characters), are drawn by the system's notifications after Open (Linux; Windows shows none yet), and a press arrives at `yf_input` as `{ "kind": "clicked", "from": "notification", "id": <the button's id> }`, a gesture that opens no room. At most 10 in any 10 seconds per plugin: the rest answer `denied` with the rate, since a burst would flood the desktop's notification daemon | One OS notification, titled with the plugin and tagged with it; with `room` (a conversation this account can see, refused otherwise) or `id`, a click on it opens `room`, is the person's gesture for the plugin, and arrives at `yf_input` as `{ "kind": "clicked", "from": "notification", "id": … }` (`id` empty when only a room was given) |
| `clipboard.write` | `{ text }` | Puts text on the clipboard, such as an ID when the person clicks it; needs `clipboard.write` and a recent gesture, and text over 1 MB (what one frame carries, the call's JSON included) is refused whole, never cut |
| `open.url` | `{ url }` | Opens a page the way a message's link does |
| `media.get` | `{ url }` | The bytes of an attachment, an avatar or an emoji the picture store already keeps; `{ "bytes": 1234, "bytes_base64": "…" }`, and never a fetch |

The curated actions named `discord.*` are the same kind of call: each wraps
something Yapfast already does for the person, so the token, the rate limiter and
the account's own permissions stay here. A plugin names what it wants and never
reaches REST.

| Call | Payload | Answer | Does |
| --- | --- | --- | --- |
| `discord.set_status` | `{ status }` | `true` | Sets `online`, `idle`, `dnd` or `invisible`, as the status menu does |
| `discord.set_custom_status` | `{ text, emoji?, clear_after? }` | `true` | Sets the line under the name; `clear_after` is seconds. Empty text and no emoji clears it |
| `discord.set_activity` | `{ enabled }` | `true` | Shows or hides the game Discord sees you play; a plugin's own activity is `activity.set`, below |
| `discord.clear_activity` | none | `true` | The same as `{ enabled: false }` |
| `discord.mark_read` | `{ room }` | `true` | Marks a conversation, server (by its id, bare or `discord:<guild>`), category or folder read, as its menu does |
| `discord.set_mute` | `{ room, muting }` | `true` | Mutes a conversation, channel or server; `muting` is `"off"`, `"always"` or `{ "minutes": n }` |
| `discord.open_room` | `{ room }` | `true` | Opens it where a click in the sidebar does |
| `ui.open_profile` | `{ person, server? }` | `true` | Opens the person's full profile as a click on their name does, as the open conversation shows them; `server`, when given, must be one the account is in |
| `ui.open_role_settings` | `{ server, role }` | `true` | Opens the server's settings on Roles with that role in the editor, as Server Settings → Roles does; an error when the account can't open that server's settings |
| `ui.open_beside` | `{ room }` | `true` | Shows a Discord channel, thread or DM in the panel beside the open conversation, where a thread opens, in place of what showed there, and keeps it while other rooms show (split view); it goes when it opens in the conversation. An error for the open room, a voice channel, a forum, a locked channel, a message request, or with nothing open |
| `ui.close_beside` | none | `true`, or `false` when nothing showed | Closes the panel beside the conversation, a thread or a room |
| `ui.swap_beside` | none | `true` | The room beside opens in the conversation and the open one beside it; an error when nothing shows beside or the open room can't |
| `discord.start_reply` | `{ room, message }` | `true` | Puts the composer in reply to a message of the room on screen |
| `discord.start_edit` | `{ room, message }` | `true` | The same for an edit, when it's this account's to edit |
| `discord.reactors` | `{ room, message }` | `[{ emoji, key, count, me }]`, `emoji` the id (`name:id`), `key` the chip's `:name:` | The reactions the open timeline holds for a message, and how many gave each |
| `discord.reaction_users` | `{ room, message, emoji, burst?, after?, limit? }`, with `messages.read` | `[{ id, name, username, avatar }]`, later | Who reacted to a message with one emoji, as its reaction list shows them: a page of up to 100 after a user's id, super reactions with `burst`; any message of a Discord conversation the account can read |
| `channels.create` | `{ server, name, kind?, parent?, topic?, overwrites? }`, with `servers.manage` and a click | `{ room }`, later | Makes a channel as Create Channel does: `kind` `text` (the default), `voice`, `category`, `announcement`, `stage` or `forum`, in the category `parent`, with `overwrites` as `rooms.overwrites` gives them (a category's copied, say) |
| `channels.delete` | `{ room }`, with `servers.manage` and a click | `true`, later | Deletes a channel or a category |
| `invites.create` | `{ room, max_age?, max_uses?, temporary? }`, with `servers.manage` and a click | `{ code, url }`, later | An invite as Invite People makes one: `max_age` seconds, a week by default and 0 for ever; `max_uses`, 0 for any; `temporary` membership |
| `invites.get` | `{ code }`, a code or a `discord.gg` link, with `servers.read` | `{ code, server, server_name, features, channel, channel_name, inviter, inviter_name, expires_at, members, online }`, later | What an invite leads to, as its embed shows it |
| `servers.set_invites_disabled` | `{ server, disabled }`, with `servers.manage` and a click | `true`, later | Pauses the server's invites with no end (the `INVITES_DISABLED` feature, its other features kept), or lets them in again |
| `discord.pause_invites` | `{ server, invites, dms, hours }` | `true` | Pauses or resumes a server's invites and DMs, for one of the lengths Discord offers |
| `discord.add_emoji` | `{ server, name, image_base64 }` | `true` | Adds an emoji from a PNG, JPEG or GIF |
| `discord.add_sticker` | `{ server, name, tags?, description?, image_base64 }` | `true` | Adds a sticker from a PNG, JPEG or GIF |
| `messages.suppress_embeds` | `{ room, message, suppress? }`, with `messages.send` and a click | `true`, later | Hides a message's embeds for everyone (`suppress`, the default) or shows them again, as the X on an embed does: the message's flags with `SUPPRESS_EMBEDS` (4) set or cleared, the rest kept. Discord allows it on the person's own message, or where they may manage messages |
| `messages.pin` | `{ room, message, pinned? }`, with `messages.send` and a click | `true`, later | Pins a message to its channel (`pinned`, the default) or unpins it, as its menu does; Discord's permissions decide where |
| `messages.reveal_spoilers` | `{ room, message? }` | `true` | Shows the spoilers of one message, or of every message of the room on screen, as clicking each would; needs no capability |
| `discord.unfurl` | `{ urls }`, one to ten web links, with `network` and each link on a host the manifest's `network` lists, or with `net.any` (its switch and the person's first yes) for any host: Discord's servers open the links as the account, so they reach what `http.fetch` reaches | `{ links: [{ url, embeds }], other }`, later | The embeds Discord makes for those links, as its client asks before sending them, each embed as a message's `embeds` gives them with `type`, `image` and `thumbnail`; `other` holds embeds Discord gave for a link it rewrote |
| `discord.invite` | `{ code }`, an invite's code or a link or words holding one | `{ code, server, name, icon?, room, channel, voice, members?, online?, member }`, answered later | Looks up what an invite shows before joining by it, as an invite card does; `member` when this account is in the server. `servers.read` |
| `discord.moderate` | `{ server, person, action, minutes?, delete_seconds?, role?, channel?, reason? }`; `action` one of `timeout` (`minutes`, 1 to 40,320), `end_timeout`, `kick`, `ban` (`delete_seconds`, up to 604,800), `unban`, `add_role` and `remove_role` (`role`), `mute`, `unmute`, `deafen`, `undeafen`, `move` (`channel`, a voice channel) and `disconnect` | `true`, answered later | Moderates a member as the account does from their menu; Discord's own permissions decide, and a refusal is Discord's sentence. `servers.manage` |
| `servers.folders` | none | `[{ folder?: { id, name?, colour? }, servers: [server] }]` | The rail's server list as Discord's settings keep it, in order: a folder and its servers, or one server on its own (no `folder`). `servers.read` |
| `servers.arrange` | `{ entries }`, that list's shape; a folder without an `id` is made | `true`, answered later | Writes the whole list back, moved, renamed (a name of a line, up to 100 characters, none for its servers' names) or recoloured, everywhere the account is signed in; each server one the account is in, named once, and one left out keeps a place of its own at the end. `servers.arrange` |
| `ui.open_invite` | `{ code }` | `true` | Opens the invite as a click on its link does: the server for a member, else Join a Server showing it; the person joins, never the plugin. A recent click |

A room, server or message the person can't see is an `error`, not a silent
nothing: Yapfast answers about what it holds. A server action the person has no
permission for is an `error` too — `servers.manage` is what lets a plugin ask,
and the person's own roles are what lets it happen.

A plugin with `startup.open` may call `discord.open_room` or `ui.open_beside` once without a click, in the first minute after Yapfast starts, so a plugin that keeps the last channel, or opens a start page, can open it; after that, or a second time, it needs a click as any plugin does.

`discord.open_room`, `ui.open_profile`, `ui.open_role_settings`, `ui.open_beside`, `ui.swap_beside`, `start_reply` and `start_edit` need no capability and do
need a recent user gesture: a plugin can't move the window or write the composer
while nobody is there. Without one they answer `denied`.

### A plugin's own sound, its voice and its assets

| Call | Payload | Answer | Does |
| --- | --- | --- | --- |
| `audio.play` | `{ sound_base64, volume? }`, `{ asset, volume? }`, `{ body, volume? }` or `{ sound, volume? }` | `true` | Plays a sound file on the speakers, at `volume` percent: one the call carries, one of the package's sound assets by name, a kept body (`http.fetch`'s `body_id` for an answer too large to come back inside one, `files.open`'s `body`), which stays in Yapfast, or a sound `audio.load` answered, by its `sound` |
| `audio.load` | `{ sound_base64 }`, `{ asset }` or `{ body }` | `{ sound, duration_ms }` | Decodes a sound file once and keeps it, as a browser's `Audio` with `preload` loads its file before it plays: `sound` names it to `audio.play`, which then carries no bytes and decodes nothing. A file that isn't a sound read here is an `error` now rather than at the first play. `duration_ms` is how long it plays, at most 10 s. The plugin's loaded sounds go when it stops; past 64 MiB of decoded sound in all, the least lately played go first, and a `sound` that went is an `error` naming it, to load again. Needs `audio.play` |
| `audio.speak` | `{ text, voice?, rate?, volume? }` | `true` | Says up to 1000 characters in the OS's speech: `voice` one of its voices by name (spd-say `-y`, `say -v`, SAPI `SelectVoice`), `rate` percent of its own pace from 50 to 200, `volume` 0 to 100 |
| `audio.play_builtin` | `{ sound, volume? }` | `true` | Plays one of the app's own sounds as the app plays it (the person's sound set, the theme's sounds, a plugin's `sounds.replace`, Settings > Sounds' volume, quiet while deafened or while streamer mode silences sounds), at `volume` percent of that, 0 to 100. `sound` is an event (`join`, `leave`, `mute`, `unmute`, `deafen`, `undeafen`, `message`, `mention`, `viewer_join`, `viewer_leave`, `stream_start`, `stream_stop`, `ptt_activate`, `ptt_deactivate`, `activity_start`, `user_moved`, `voice_disconnected`, `current_channel`) or Discord's own name for one, as `SoundUtils.playSound` takes it: `user_join`, `user_leave`, `disconnect`, `mute`, `unmute`, `deafen`, `undeafen`, `message1` to `message3`, `mention1` to `mention3`, `stream_user_joined`, `stream_user_left`, `stream_started`, `stream_ended`, with their `halloween_` and `winter_` forms. Discord's other sounds have none here and are an `error` naming those |
| `sounds.replace` | `{ event, volume?, sound_base64? \| asset? \| body? \| builtin? }` | `true` | What one of the app's sounds (`event`, as above) plays from now on, while the plugin runs: a file in the call, an asset, a kept body, another of the app's sounds by the names `audio.play_builtin` takes, or none of those for the event's own sound, at `volume` percent of the event's loudness (0 to 100). It takes the place of the plugin's earlier answer for the event and of its manifest's `sounds` there; a file the person picked for the event on the plugin's page still comes first, and the first plugin in the registry's order wins an event two replace. A file that isn't a WAV, Ogg or MP3 is an `error`. Needs `sounds.replace` |
| `sounds.clear` | `{ event? }` | `true` | Undoes the plugin's `sounds.replace` for `event`, or for every event; a plugin that stops takes its replacements with it. Needs `sounds.replace` |
| `assets.list` | none | `[{ name, kind, bytes }]` | The pictures and sounds the package carries; `kind` is `png`, `jpeg`, `gif`, `webp`, `wav`, `ogg` or `mp3` |
| `assets.get` | `{ name }` | `{ name, kind, bytes, bytes_base64 }` | One of them, read from the store and checked again as it is read |

An asset is the plugin's own and needs no capability to read: the review named
what the package carries, and a plugin reaches its own and no other's, by the
name its manifest gave it and never by a path. Playing one is still
`audio.play`'s. `discord.add_emoji` and `discord.add_sticker` take `asset` in
place of `image_base64` too, which is how a plugin's picture becomes an emoji a
person can react with: the reaction itself is Discord's, so it is an emoji on a
server the person manages, added with `servers.manage`, or nothing. A call that
names an asset of the wrong kind — a picture to `audio.play` — or names one and
carries bytes as well is an `error`.

The sound is decoded before the call answers, so what isn't a sound is an
`error`; a file decoded once is kept by its contents' SHA-256, so the same
bytes again aren't decoded again. Plugins' sounds play mixed into one stream
of the speakers, as a browser's `Audio` elements share its output: the first
sound opens it, and it stays open five seconds after the last ends. A sound
that comes while none plays starts at once; one that comes while others play
is mixed in at the next 5 ms piece, behind at most 10 ms queued. The system's
own output latency comes on top of either.
Sounds overlap with no refusal: past 32 of one plugin playing at once, its
oldest stops for the newest, and past 64 from every plugin, the oldest of all.
A WAV file is read here in every build: 8-bit unsigned, 16, 24 and 32-bit PCM,
32 and 64-bit float, A-law and µ-law, plain or extensible, mono, stereo (kept
stereo) or up to 8 channels, at 8 to 192 kHz. In a build with Discord's media
stack the MP3 and Ogg the soundboard plays are read too, an MP3's encoder delay
and padding trimmed by its LAME or Xing header, as a browser plays it, and so
is a WAV coded another way. A sound inside
the call is at most what one call carries with its other fields (761,856
bytes); an asset or a kept
body, which never crosses the pipe, at most 16 MiB, what a sound the person
picks may be, since it is read whole: that holds any sound of the 10 seconds
played in the forms read (a 10 s 16-bit WAV is 1.9 MB at 48 kHz stereo). A
sound plays for at most 10 seconds, and is cut where that ends.

Speech is the operating system's: `spd-say` on Linux, `say` on macOS, and SAPI
through PowerShell on Windows. The words are one argument of the program, or a
file the script reads, so nothing a plugin writes can become a command. The
answer says the voice was asked to speak, not that it finished.

### The call, and the save dialog

| Call | Payload | Answer | Needs |
| --- | --- | --- | --- |
| `voice.state` | none | `VoiceView`, or `null` outside a call | `voice.read` |
| `voice.settings` | none | `{ input_volume, output_volume, microphone?, speaker?, microphones: [{ id, name }], speakers: [{ id, name }], noise_suppression }`: volumes 0 to 200 as the Voice & video page's sliders, `noise_suppression` one of `deepfilternet`, `rnnoise`, `off` | `voice.read` |
| `voice.join` | `{ room, video? }` | `true`: the call is joining, as a click on a voice channel or a DM's call button does, with the camera on once connected for `video`; in another call already, the person is asked to switch. An error for a room with no call to join now | `voice.control`, and a recent click; `video` needs `voice.camera` too, asked about the first time |
| `voice.leave` | none | `true`, or `false` outside a call | `voice.control` |
| `voice.set` | any of `{ input_volume?, output_volume?, microphone?, speaker?, noise_suppression?, muted?, deafened? }`, a device by an id from `voice.settings`; `muted` and `deafened` are this account's own Mute and Deafen buttons (unmuting undeafens, deafening mutes, each with its sound in a call), in or out of a call | `true`: changed as the person changing it on the page would, kept for next time, shown on the page | `voice.control` |
| `voice.set_person_volume` | `{ person, stream?, percent }`, with `voice.control` | `true`: how loud a person sounds in calls, or their stream's sound with `stream`, on Yapfast's own slider's scale, 0 to 400 percent and 100 as they come; their slider in the call shows it, and it lasts until Yapfast closes, a plugin keeping its own choices to set again |
| `voice.person_volume` | `{ person, stream? }`, with `voice.read` | `{ percent, muted }` gives the slider value and local mute state for their voice, or for their stream audio when `stream` is true |
| `voice.set_camera` | `{ on }`: `on: true` with `voice.camera`, asked about the first time; `on: false` with `voice.camera` or `voice.control` | `true`: this account's camera on or off in the call it is in; an error out of one |
| `voice.go_live` | `{ resolution?, fps?, source?: { kind, id?, name? }, audio? }`, with `voice.screen`, or `voice.camera` for a `camera` source; either is asked about the first time, whatever picks the screen | `true`: shares in the call, `resolution` `480`, `720`, `1080`, `1440` or `source` and `fps` 1 to 120, as the encoder takes them, each left out the person's last. `source` is what: `kind` `screen`, `window` or `camera`, and which by the `id` Go Live's menu lists it with or a `name` its title (a window's, or its program's) or a camera's name holds, any case; a screen with neither is the whole screen, a camera the first. Left out, the screen or window picked last; in a Wayland session the system's dialog picks a screen or window whatever is named. `audio` is the share's sound, `all`, `off` or `window` (the shared window's program's, only with a window source), remembered as Go Live's menu remembers it; left out, the one chosen last. An error, and nothing starts, for a source that isn't there |
| `voice.stop_live` | `{}`, with `voice.screen` or `voice.control` | `true`: stops sharing |
| `privacy.request` | `{ on?, reason? }`: `on: true` with `ui.modify`, `on: false` with `privacy.override` | `true`: the plugin's say in streamer mode while it runs. `true` holds it on as a capture app running does; `false` keeps it off even while the screen is shared, a capture app runs or other plugins hold it on (the person's own switch still turns it on); `{}` takes the say back, as the plugin stopping does. `reason` (at most 120 characters, trimmed) shows in Settings > Streamer Mode as why. Each call takes the place of the plugin's last; `privacy_change` tells what came of it |
| `privacy.state` | `{}`, no capability | `{ on, why, level, surfaces, sounds_silenced, notifications_silenced }`: `on`, `why` (any of `hand`, `sharing`, `capture_app`, `plugin`), `level` the default 1 Soft, 2 Strong, 3 Hidden or 4 Redacted, `surfaces` each covered detail's level by name (`usernames`, `display_names`, `avatars`, `messages`, `profiles`, `statuses`, `account`, `invites`, `servers`, `dm_previews`, `notifications`, `plugins`; one it leaves alone is absent, all are while it is off), and whether it silences sounds and notifications |
| `presence.idle_options` | `{ after_minutes?, stay? }`, with `presence.write` | `true`: how the account goes idle while the plugin runs, as CustomIdle has it. `after_minutes` is how long after the person's last input Discord shows them idle (Discord's client: 10; `0` never shows idle; up to 1440; left out keeps Yapfast's), and `stay` keeps them shown idle once they're back until the plugin calls `presence.wake` (or its options go: the plugin off, or `{}`). Each call takes the place of the plugin's last, and Discord hears the absence again under the new options at once; `{}` takes them back. The first plugin that asked wins while two do |
| `presence.wake` | `{}`, with `presence.write` | `true`: the account stops showing idle as `stay` kept it, and shows as the window sees the person (also `true` when nothing was kept) |
| `voice.hide_video` | `{ all?, people? }`, with `voice.control` | `true`: other people's cameras in the call stop showing and stop coming while the plugin runs, everyone's with `all`, else those of the `people` listed by id (bare or `discord:`, at most 256); they show as with their camera off. Each call takes the place of the plugin's last; `{}` shows them again, as turning the plugin off does. This account's own camera and screen shares stay |
| `voice.decline` | `{ "room": … }`, a room `call_incoming` named, with `voice.control` | `true`: declined as the Decline button does; an error when nothing rings there |
| `voice.ignore_call` | `{ "room": …, "ignore": true\|false }` (`true` when left out), with `voice.control` | `true`: the room's calls neither ring nor notify on this device while Yapfast runs (the room still shows the call, `call_incoming` is still told); `false` takes it back. The list is the plugin's to keep across runs |
| `voice.soundboard_play` | `{ sound, server? }`: the sound's bare id, and its own server's (absent for Discord's own, or for whichever the call offers) | `true` once it is sent: it plays into the call as the soundboard's button plays it, for everyone there and here. An error out of a call, while deafened or muted by the server, in a call with no soundboard for this account, and for a sound the soundboard doesn't offer in it (Discord's own; the call's server's; with Nitro and Use External Sounds the account's other servers'); Discord's own refusal later shows as the soundboard's does | `voice.soundboard` |
| `files.save` | `{ name, text }` or `{ name, bytes_base64 }` | `pending`, then `{ saved, name? }` | `files.save`, and a recent user gesture |
| `files.open` | `{ title?, extensions? }` | `pending`, then `{ opened, body?, name?, bytes?, type? }` | `files.open`, and a recent user gesture |
| `window.set_title` | `{ suffix }`, or `{}` to take it away | `true` | `window.title` |

`voice.state` is the call as the call panel shows it, and nothing the panel
doesn't: the room and its name, the server, the phase (`joining`, `connected` or
`reconnecting`), this account's `muted`, `deafened`, `streaming` and `video`,
whose stream it `watching`, and `people`, at most 99, each with `id`, `name`, `own`,
`muted`, `deafened`, `server_muted`, `speaking`, `streaming` and `video`. It is
read-only: nothing in it mutes, moves or hears anyone, and no audio, picture or
device leaves through it. The `voice_state` event carries the same object.

`window.set_title` puts up to 32 characters on one line after the window's
title, after a dot: *(3) Yapfast · ready in 1.2 s*. One plugin's words show at
a time, the first to set them keeping the title until it takes them away or
stops.

`files.open` asks the person for a file. The system's open dialog opens titled
with the plugin's name, what `title` says it is for, and the largest file it
takes, *(up to 64 MB)*; `extensions` (up to 16, letters and digits, no dot)
filter what it lists. The parent copies the file the person picks into
`<data>/plugins-open/<plugin>/`, off the window's thread, never more than
64 MiB of it: a larger one is refused before anything is copied, and the person
is told its size and the limit. The answer is `{ "opened": false }` for a
cancel, or `{ "opened": true, "body": 7, "name": "pack.zip", "bytes": 81234,
"type": "application/zip" }`: its name and never its folder, its size, and its
type, from its first bytes for pictures, sounds, PDFs, archives and MP4, else
from its extension, else `application/octet-stream`. `body` is a kept body as a
large `http.fetch` answer's is: `http.read { body, offset, length }` reads it
in pieces of up to 512 KiB, `messages.attach` sends it by `body`, and
`http.release { body }` deletes the copy; otherwise it is kept for the session.
One file dialog per plugin at a time, `files.save`'s included, and only behind
a person's click.

`files.save` hands the person a file. The parent writes it, never the plugin: the
system's save dialog opens titled *Save a file for* and the plugin's name, with
the suggested name filled in, and the bytes go where the person chose. The name
is a file name of at most 128 characters — no `/`, `\`, `:`, leading dot or
control character — and the bytes are at most 768 KiB, since they arrive in one
frame. A plugin has one dialog open at a time, and opens one only behind a
person's click, as `clipboard.write` does. The answer comes when the dialog
closes: `{ "saved": true, "name": "notes.txt" }`, `{ "saved": false }` for a
cancel, or an `error` if the write failed. It names the file and never the
folder, which would tell a plugin the person's account name and how their disk
is laid out. Nothing else in the API writes outside the plugin's own storage.

### The powerful tier's calls

Each needs its capability, the switch in Advanced and the person's first-use
answer ([permissions](permissions.md#the-powerful-tier)); the first use waits
for that answer and then goes on, or is `denied` with the person's no.

| Call | Payload | Answer |
| --- | --- | --- |
| `fs.list` | `{ path }`, `""` for the folder itself | `[{ path, dir, bytes, modified? }]`, sorted, at most 1,000 |
| `fs.stat` | `{ path }` | `{ path, dir, bytes, modified? }` |
| `fs.read` | `{ path, offset?, length? }` | `{ size, offset, bytes_base64 }`, at most 512 KiB a call |
| `fs.write` | `{ path, text \| bytes_base64, append? }` | `{ written }`, at most 768 KiB a call, for a folder given to write |
| `fs.thumbnail` | `{ path, size? }` | `{ width, height, png_base64 }`, the longer side at most 256 px, from a picture of at most 32 MiB, decoded off every thread a person waits on |
| `net.listen` | none | `{ listening, port, url }`, then one more answer per request: `{ request, method, path, headers, body_base64 }` |
| `net.respond` | `{ request, status?, headers?, text \| body_base64 }` | `true`, or an `error` for a request no longer waiting |
| `net.connect` | `{ host, port, tls?, websocket? }` | `pending`, then one answer per piece of news: `{ news: "connected", socket, address }`, `{ news: "data", socket, data_base64 }`, `{ news: "text", socket, text }` and last `{ news: "closed", socket, reason }` |
| `net.send` | `{ socket, text \| data_base64 }` | `true`, or an `error` for a connection that closed |
| `net.close` | `{ socket }` | `true`; the `closed` news follows |

### The microphone

A plugin with `microphone` records it, after the person said yes the first
time, in the dialog the powerful tier's first use opens (without its switch),
and for as long as a recording runs Yapfast shows a red bar at the top of the
window naming the plugin, with how long it has run and Stop. The bar is
Yapfast's own, over everything a plugin draws; no `ui.modify` reaches it.

| Call | Payload | Answer |
| --- | --- | --- |
| `microphone.start` | `{ format?: "opus" \| "pcm", max_seconds? }` | `pending`, then, when it ends, `{ recording, format, duration_ms, bytes, waveform, stopped_by }`; `stopped_by` is `plugin`, `person` or `length` |
| `microphone.stop` | none | `true` |
| `microphone.read` | `{ body, offset?, length? }`, `body` the `recording` | `{ data_base64, offset, bytes, eof }`, 512 KiB at most, as `http.read` |
| `messages.voice` | `{ room, recording }` | `pending`, then `true` once Discord took the voice message |
| `microphone.play` | `{ recording, volume? }` (0 to 100), or `{ stop: true }` | `true` once it starts: the recording plays here, whole and a piece at a time, so the person hears it before `messages.voice` sends it; a new one stops the last |

One recording runs at a time, from the microphone chosen for calls, on a
thread of its own that writes the file as it goes, 20 ms at a time: `opus` is
Ogg Opus at 48 kHz mono and 32 kbit/s, what Discord's clients send as a voice
message (docs.discord.food, resources/message, Voice Messages), and `pcm` a WAV
of 16-bit 48 kHz mono samples. `waveform` is the loudest sample of each 100 ms,
one byte a point and at most 256 points, averaged down for a longer recording,
base64: Discord's voice message waveform. A plugin that stops, or is turned
off, ends its recording.

`messages.voice` sends an Opus recording of the plugin's own as Discord's
clients send a voice message: the file uploaded as `voice-message.ogg`
(`POST /channels/{id}/attachments`, then the upload), and a message with the
`IS_VOICE_MESSAGE` flag (`1 << 13`), no content, and the one attachment with its
`duration_secs` and `waveform`. It is a send, under `messages.send` and the
send's rails: a click behind it, or `messages.send.background`, and five sends
in ten seconds. Discord itself refuses one where the account lacks
`SEND_VOICE_MESSAGES`, and says so.

### Signing in to a service

A plugin with `oauth.login` signs the person in to a service its manifest's
`oauth` names, with an app of its author's own: Spotify's Web API, for one, in
place of the token Discord lends (`spotify.control`).

| Call | Payload | Answer |
| --- | --- | --- |
| `oauth.login` | `{ provider }` | `pending`, then `{ provider, access_token, token_type, expires_at_ms, scopes }` once the person signed in, or an `error` saying why not |
| `oauth.token` | `{ provider }` | `pending`, then the same shape: the kept token, renewed first when it has less than a minute left |
| `oauth.logout` | `{ provider }` | Whether a sign-in was kept |

`oauth.login` stands behind a click of the person's. Yapfast runs
Authorization Code with PKCE (RFC 7636), the flow for an app with no secret:
it listens for one request on `http://127.0.0.1:PORT/callback`, the leaving
dialog shows the service's page with the plugin named, the browser opens it on
the person's say, and the code that comes back (with its `state` checked) is
traded for tokens in the parent. The person has five minutes. The refresh
token is kept in the plugin's data folder, readable by this account only, and
never reaches the plugin, which is given access tokens and calls the service's
API itself through `http.fetch` with `Authorization: Bearer …`, the API's host
in its `network`. A renewal that brings no new refresh token keeps the old one,
as Spotify's docs say may happen. Uninstalling with the data removes the kept
sign-in; signing out of the app itself is done on the service's site.

A service whose own server takes the redirect (its manifest entry has
`redirect`) is signed in to the same way up to the browser: the leaving
dialog shows `authorize` with `client_id`, `response_type=code`, that
`redirect_uri`, `scope` and a `state`, and no PKCE, since the server holds its
app's secret and trades the code. Its token comes back one of two ways:

- the server sends the browser on to
  `yapfast://plugin-oauth/<plugin id>?provider=<provider>&state=<state>&token=<token>`
  (`access_token` and `expires_in` are read too, and `error` ends the
  sign-in), which Yapfast takes only with the sign-in's own `state`; or
- the person pastes what the page shows into the small dialog the sign-in
  waits in, named for the plugin and the service: the page's JSON with a
  `token` or `access_token` in it (ReviewDB's and Decor's answers), the
  address the browser ended on, or the token by itself.

Cancel or Escape ends the sign-in with an error. The token is kept as the
others are, outside the plugin's storage; `oauth.token` answers it
until `oauth.logout`, or until `expires_in` ran out (`expires_at_ms` is 0 for
one given with no end), and can't renew it.

With `client_id_setting`, the person's own client id from that setting is used
for the sign-in and every renewal, and the manifest's `client_id` only while
the setting is empty.

Spotify's own rules apply to the author's app
([developer.spotify.com](https://developer.spotify.com/documentation/web-api/concepts/redirect_uri)):
the redirect URI is registered as `http://127.0.0.1/callback` (`localhost`
isn't allowed); an app in development mode needs its owner on Premium and
lists the people allowed to sign in to it; and the player's controls need
Premium on the account signed in.

### The account's own calls

Each has its capability, and each is answered later: `pending`, then the
answer in a later batch, because Discord or Spotify answers it
([permissions](permissions.md#the-accounts-own-calls) has the limits, which are
the services' own, and the sources).

| Call | Payload | Answer |
| --- | --- | --- |
| `messages.attach` | `{ room, body, attachments }`, the same as `messages.send` | `true` |
| `activity.set` | `{ name, kind?, details?, state?, start_ms?, end_ms?, application_id?, large_image?, large_text?, small_image?, small_text?, buttons?, url?, party?: { id?, size?: [now, most] } }`; `kind` is `playing`, `streaming` (with `url`, a Twitch or YouTube address, as Discord shows streams), `listening`, `watching` or `competing` | `true` once Discord took its pictures |
| `activity.clear` | none | `true` |
| `profile.set` | `{ bio?, pronouns?, custom_status?: { text, emoji? } }` | `true`; the first time it waits for the person's answer, `pending`, then goes on or is `denied` with their no |
| `messages.search` | `{ place, query, offset? }`, `place` a room or a server (bare, or `discord:<guild>`) | `{ total, hits: [{ room, message, author, body, at }], indexing }` |
| `drafts.list` | none | `[{ room, body }]` |
| `account.sessions` | none | `[{ id_hash, last_used?, os?, platform?, location? }]` |
| `messages.retain_style` | `{ red_text?, red_ground?, strike?, faded?, tag? }`, with `messages.retain` | `true`: how a kept deleted message is drawn, any of these together, each left out staying as it was; red text, a soft red ground and a `deleted` tag beside the time (its deletion time on hover) until a plugin says. A kept row's menu has Copy text, Copy Message ID and Hide this deleted message |
| `settings.set` | `{ key, value }` | `true`: writes one of the plugin's own settings, checked as the page checks the person's typing, a select by its option's value; a list or widget setting isn't written whole. The page shows it and `settings.on_change` hears of it |
| `people.profile` | `{ person, server? }`, with `people.read` | `{ id, name, username, pronouns?, bio?, banner?, accent?, theme_colours?, created_ms, joined_ms?, friend_since_ms?, role_names, mutual_servers: [{ id, nick? }], mutual_friends, connections: [{ kind, name, verified, url? }], activities: [{ kind, name, details?, state?, start_ms?, end_ms?, url?, large_image?, application_id? }] }`, answered later. Activities are the open member list's; Discord sends other people's activity buttons as labels only, so no button address is there to give |
| `servers.list` | `{}`, with `servers.read` | `[{ id, name, icon?, muted, muted_channels, permissions, unread?, mentions? }]`: the account's servers, each icon's address, whether the account muted it, its channels and categories muted now, what the account may do there (Discord's bit field as a decimal string, its roles' together, every bit for the owner or an administrator, none while timed out), and what its rail icon would count unmuted: `unread` channels (1 each, threads too) and the `mentions` in them, each left out at none and counted whether or not the server is muted, so a plugin can badge a muted server's icon (`ui.mark_place`) as MutedServersActivityBadge does |
| `people.members` | `{}`, with `people.read` | `[{ person, server?, roles, presence?, colour?, activity?, timed_out_until? }]`, the open conversation's member list as Yapfast made it, `server` the id of the server it is (none in a DM or a group), answered at once |
| `people.friends`, `people.blocked` | `{}`, with `people.read` | `[{ id, name, username?, avatar, since? }]`: the account's friends, or those it blocked; a friend's `since` is when the friendship began, in Unix milliseconds, from Discord's relationship `since` when it sent one |
| `relationships.add` | `{ person }` or `{ username }`, with `relationships.write` and a click | `true`: a friend request to them, or accepting theirs, as the Add Friend page and a profile do |
| `relationships.remove` | `{ person }`, with `relationships.write` and a click | `true`: ends the friendship, or ignores a request to the account or cancels one it sent |
| `friends.invites`, `friends.invite_create`, `friends.invites_revoke` | `{}`, with `relationships.write`, the last two with a click | The account's friend invites as Discord lists them; a new one (its `code` makes `discord.gg/<code>`); `true` once every one is revoked |
| `servers.details` | `{ server }`, with `servers.read` | `{ roles: [{ id, name, colour?, icon?, position, permissions, mentionable, managed }], emojis: [{ id, name, animated, url, available }], stickers: [{ id, name, format, url }], permissions, owner?, created_ms, joined_ms?, member_count?, banner?, boosts, boost_tier, verified, community, invites_disabled, invites_paused_until?, age_restricted, mfa, text_channels, voice_channels, categories, role_count, rules_channel?, afk_channel? }`, highest role first, `permissions` the account's there as `servers.list` gives them, from what Discord sent the account (a role's members aren't listed: Discord sends a server's members a list at a time); `owner` is the owner's id, `created_ms` comes from the server's id, `member_count` is what Discord last said, and how many are online isn't sent |
| `rooms.overwrites` | `{ room }`, with `servers.read` | `{ overwrites: [{ id, kind, allow, deny }], permissions, hidden }`, later: a server channel's or category's permission overwrites (`kind` `role` or `member`, the server's id the @everyone role, bits as decimal strings), what the account may do there, and whether it can't see it, from what Discord sent the account |
| `rooms.hidden` | `{ server }`, with `servers.read` | `[{ room, name, kind, parent?, position, voice }]`, later: the server's channels the account can't see, which its channel list leaves out; Discord sends some with no name, which reads empty |
| `gifs.favourites` | `{}`, with `media.read` | `[{ url, src, video, width, height }]`, the account's favourite GIFs in their order |
| `people.badges` | `{ person, server? }`, with `people.read` | `[{ id, description, icon, link? }]`: the person's Discord badges, from their profile in that server or outside any, as Discord's profile gives them |
| `people.platforms` | `{ people: [id] }` (at most 200), with `people.read` | `[{ id, platforms: { desktop?, mobile?, web?, embedded?, vr? } }]`, later: where each person is signed in, each client with their status there (`online`, `idle` or `dnd`), as the last presence Discord sent about them said; `{}` for someone offline or whom no presence named (a friend, a DM's person, or a member list's row Yapfast has shown). Nothing is asked of Discord, and a change of client alone sends no `presence` event |
| `relationships.affinities` | `{ of?: "users" \| "servers", detailed? }`, or none for the people | `{ users: [{ person, affinity, is_friend?, user_segment?, other_user_segment?, dm_probability?, dm_rank?, vc_probability?, vc_rank?, server_message_probability?, server_message_rank?, communication_probability?, communication_rank? }] }` or `{ servers: [{ server, affinity }] }`, highest first |
| `spotify.now` | none | `{ playing, track?, artists, album?, album_art?, uri?, duration_ms?, position_ms?, shuffle?, repeat?, volume?, device? }`, or `null` |
| `spotify.play`, `pause`, `next`, `previous` | none | `true` |
| `spotify.seek` | `{ position_ms }` | `true` |
| `spotify.volume` | `{ percent }`, 0 to 100 | `true` |
| `spotify.shuffle` | `{ on }` | `true` |
| `spotify.repeat` | `{ mode }`: `off`, `track` or `context` | `true` |

An attachment is `{ name, bytes_base64 }`, `{ name, asset }` or `{ name, body }`,
exactly one of them, and `spoiler: true` covers it until clicked. `body` is the
`body_id` `http.fetch` answered for a file too large for one answer: it goes from
where Yapfast keeps it, never through the plugin, the plugin's own body only and
at most 10 MiB, and stays kept for `http.read` after. A fetched file small
enough to come back as `body_base64` goes as `bytes_base64`. `messages.send` takes `attachments` as
well, with `messages.attach` declared. `place` is a room's id or a server's, and
`query` takes the search box's filters. A Spotify call that fails says why: no
Spotify linked, Premium needed, nothing playing on any device, or Spotify's own
wait.

`spotify_state` is an event, with `spotify.control`: what the session shares
for the linked Spotify changed, and the payload is `spotify.now`'s shape, or
`{ "playing": false }` when nothing plays. A keybind arrives at `yf_input` as
`{ "kind": "keybind", "action": "next" }`, the action as the manifest's
`keybinds` names it; it is a person's gesture, as a menu row is.

A path is inside the folder the plugin was given, with `/` between its parts.
`messages.send` takes `files`, paths in that folder, with `messages.attach`: at
most ten, each at most 10 MiB, sent as a person's attached files are and never
in place of what the person has attached.

A send a plugin asks for isn't run through `message.pre_send`: that chain is for
what the person wrote, and a plugin that both intercepts and sends would meet
itself.

The methods are names, so adding one never changes the link surface. Every name
the ABI lists has a typed payload in the contract crate: `storage`, `settings`,
`http`, `timers`, `app`, `account`, the `rooms`, `messages` and `people` reads,
the `ui` calls, `media.get`, the application's own actions (`messages.send`,
`edit`, `delete`, `react` and `jump_to`, the `composer` calls, `notify.send`,
`clipboard.write` and `open.url`), the `discord` ones, the `audio` ones,
`voice.state`, `files.save`, `assets.list` and `assets.get`, the account's own
calls (`crate::account`), and the `plugin` group. A name this build doesn't have answers `unsupported` rather than
failing to link, which is how a plugin feature-detects what the Yapfast in front
of it can do.

### Calls between plugins

```json
{ "method": "plugin.call",
  "payload": { "plugin": "com.example.base", "function": "lookup",
               "args_base64": "aGk=" } }
```

A call runs one export of the named plugin and answers with what it returned:
`{ "ok": { "answer_base64": "…" } }`, `{ "ok": null }` when the export returned
nothing, or `{ "error": { "message": … } }` for a fault or a deadline of two
seconds. The bytes are the two plugins' own — the ABI only carries them — so a
pair that agreed on JSON, MessagePack or a single string all work. The callee is
started first if it was idle, and an export the ABI reserves (`yf_activate` and
the other four) can't be reached this way: the parent owns those phases.

The caller must declare the callee as a `dependencies` or
`optional_dependencies` entry, and no other call is routed. That is what makes a
loop of calls impossible; a call that would come back around anyway, such as a
callee calling its own caller, is refused with the chain that would have made the
loop (`a → b → a`).

`plugin.publish` and `plugin.subscribe` are the other direction: asynchronous,
and never waited on.

```json
{ "method": "plugin.publish",
  "payload": { "topic": "word-filter.words", "payload": { "words": ["spam"] } } }
{ "method": "plugin.subscribe", "payload": { "topic": "word-filter.words" } }
{ "method": "plugin.subscribe",
  "payload": { "topic": "word-filter.words", "cancel": true } }
```

A publish answers at once with the number of plugins it was handed to. It is
delivered in the subscriber's next `yf_event` batch, under `topics`, in the same
quarter-second window typing waits in, and the receiver pays one event batch's
budget for it. A publisher never receives its own topic. A topic's name is 1 to
128 bytes and a plugin may hold 32 of them; the payload is cut and flagged at
64 KiB as an event's is.

`settings.get` answers one of the plugin's settings as the person set it, and
`settings.on_change` is how a plugin hears about a change while it runs: the
call is answered `pending`, and every change after it arrives as the answer to
that call, in the guest's next event batch, so the plugin sees it without being
restarted. A plugin that isn't running isn't woken for one: it reads its values
with `settings.get` when it next starts.

`settings.set` writes one of the plugin's own settings, checked by the same
rules as the person's typing: a list as its rows (`[{"from": "a", "to": "b"}]`,
each field as its type takes it, refused whole when one can't be used), a
picker of several as its ids. `settings.saved` reads a key of the plugin's
settings file as it was saved, whether or not the manifest still declares it,
`null` when it never was: the settings file keeps a key the manifest dropped,
so a plugin that renamed a setting reads the old value once and writes the new
one.

A read answers from what the application already knows, never by asking a
network: `app.version`, `app.locale` and `app.theme_mode` give one object
(`version`, `locale`, `theme_mode`, the system's `time_zone` by its IANA name
when it says, and `utc_offset_minutes`, east of UTC now, for local times);
`account.me` the account signed in, its `id` the person id its messages carry; `rooms.selected`, `rooms.get` and
`rooms.list` the sidebar's own list, each room with `voice`, who is in a voice
channel or a DM's call now as the sidebar shows them without joining (the
`VoicePerson` of `voice.state`, with `speaking` always false, since only the
call this account is in says who talks), `dm`, `group` for a DM with
several people (a group chat), `nsfw`, `unread` (messages this account hasn't
read there, as its row counts them: a Discord room says 1 for any, since
Discord says whether, not how many), `mentions` (those that mention it, its
row's badge) and `muted`, each left out at none, so a server's count is its
rooms' added up, `kind` (`text`, `voice`, `stage`, `announcement`, `forum`,
`media`, `rules`, `thread`, `dm`, `group` or `category`, as its sidebar icon
says), a thread's `parent` channel, a voice channel's `user_limit` when it
has one, `locked` (this account may not read it or join its call, the lock on
its icon), `read_only` (readable, but it may not send there), and for a group
DM `members`, everyone else in it by bare id (`people.get` says who they are;
how MutualGroupDMs finds the groups two people share), and for a Discord
channel listed under a category its `category_id` and `category_name`, and
`category_collapsed` when that category is folded shut in the channel list on
this device; `rooms.get` of a category's id
answers the category itself, `category: true` with its name and server (the id
the `category` menu target names it with) and `collapsed` when it is folded
shut here (the fold is the window's, not Discord's; the rooms are published
again, and `rooms.list` changes, whenever one is toggled); `messages.get` and `messages.history` the
conversation on screen from the timeline Yapfast keeps, and any other Discord
conversation the account can read by asking Discord as its client asks (a page
of at most 100, `before` a message's id), answered later; `messages.history`
with `after` a message's id (not with `before`) pages forward from it, oldest
first, always asked of Discord, and `after: "0"` reads a conversation's first
messages, as Jump to Top does; and
`people.get` and `people.member` the account, the open room's members and, for `people.get`, the friends. A person (`PersonView`, in these answers, `people.members` and a message's `author`) carries `avatar`, their avatar's Discord CDN `https` address when Yapfast has one, which an image cell shows as it is. `rooms.selected` names the conversation that is open. Each read needs the capability
[`permissions.md`](permissions.md) gives it, and one answer is one frame: a page
stops at 1 MiB rather than being cut.

The `ui` calls take a widget tree, the rows of cells
[`interface.md`](interface.md#widget-trees) describes, as JSON:

| Method | Payload | Answer |
| --- | --- | --- |
| `ui.set_slot` | `{ "slot": "banner", "tree": { … } }`, and `"part": "now-playing"` for one of the names the manifest's `parts` gives that slot | `{ "drawn": true }`, or `{ "drawn": false, "reason": … }` for a slot this build has no place for, a tree over its cap, one that isn't a tree, or a part the manifest doesn't give that slot |
| `ui.clear_slot` | `{ "slot": "banner" }` | `{ "drawn": true }` |
| `ui.mark_row` | `{ room, person?, badges?, tooltip?, hidden?, buttons?, order?, name?, line? }`: a channel list row or a DM's row on the DM home, or with `person` someone's row under a voice channel; `order` sorts a DM's row before the DMs no plugin orders, lowest first, and `name` (up to 100 characters, one line) shows in place of a room's or, by the category's id, a category's name in the list (both need `ui.modify`); `line` (up to 128 characters) is said under a DM's name in place of what the person is up to; `colour` (`#rrggbb`) draws the name in that colour and `section` (up to 32 characters) groups a DM under a heading of that name (both `ui.modify`), `section_colour` (`#rrggbb`) draws that heading in a colour, and Yapfast moves its own "Direct Messages" heading under the sections while any DM has one; `muted` draws the row as a muted channel's; up to 3 `badges` in a member badge's shape, a `tooltip` of up to 200 characters on 4 lines, `hidden` to keep the row out of the list (an open room, and the call this account is in, still show), up to 3 `buttons` `{ id, icon?, label? }` shown under the pointer; nothing at all takes the plugin's mark away. `channels.decorate` | `{ "drawn": true }`, or an `error` saying what can't be used, refused whole |
| `ui.clear_rows` | `{ room? }`: what the plugin marked on that room's rows and the people under it, or on every row | `{ "drawn": true }` |
| `ui.notice` | `{ "text": "…", "icon"? }`, markdown; `icon` one of Yapfast's icons (`ui::ICONS`), which leads the line in the notice mark's place | `{ "drawn": true }`; an empty line is an error |
| `ui.toast` | `{ "text": "…", "title"?, "from"?, "avatar"?, "person"?, "icon"?, "room"?, "message"?, "id"?, "timeout_ms"?, "sticky"?, "key"? }`, plain text | `{ "drawn": true }`; each call adds a card of its own in the window's corner (one with the `key` of a toast still showing changes that one). `title` is bold over the words, `from` small and muted under it (left out with a `room`, the room's place: "Server › #channel", a group's name or "Direct message"), `avatar` (an `https://` address or an asset) or `person` (an id: their avatar, and their name for a missing title) the round picture, `icon` one of Yapfast's icons in its place. It goes after the person's chosen time (6 s unless changed), held while the pointer is on the toasts; `timeout_ms` (at most 60000) or `sticky` replaces that. With `room` or `id`, a click on the toast (not on its X) opens `room` (at `message`) while this account can see it, takes the toast away, is the person's gesture for the plugin and arrives as `{ "kind": "clicked", "from": "toast", "id": … }`. The plugin hears `{ "kind": "dismissed", "slot": "toast" }` once its last toast has gone. A `ui.notice` with any of a toast's fields is an error |
| `ui.open_dialog` | `{ "tree": { … }, "subject"?, "lock"? }`, `subject` what the dialog is about (a message or person a menu row asked about), which its widgets' inputs name; the open conversation when left out. `lock: true`, with `ui.lock`, is a dialog the person can't close: no close button, Escape and a click outside do nothing, until `ui.clear_slot { "slot": "dialog" }` or the plugin is turned off | `{ "drawn": true }`; a second dialog from one plugin replaces the first; `lock` without `ui.lock` is denied. A dialog is modal, so one the person closed can't come straight back: for 3 seconds after they close it, and for the rest of the session once they have closed three of the plugin's inside a minute, opening another answers `denied` unless a click of theirs on the plugin's own widget, menu row or command stands behind it |
| `overlay.set` | `{ sprites: [{ id, image, x, y, width?, height?, crop?, opacity?, clickable? }], fps?, pointer? }`, with `overlay` | `true`; frames arrive at `yf_input` as `overlay_frame` ([the overlay](interface.md#the-overlay)), and with `pointer` also each time the pointer moves, at any pace, 0 included |
| `overlay.picture` | `{ bytes_base64 }`, with `overlay` | `{ image: "held:<n>" }`, the name a sprite's `image` uses: a PNG, JPEG, GIF or WebP the plugin holds (a sheet the person chose, one it fetched), at most 8 MiB, 16 held and the oldest let go past that |
| `overlay.clear` | `{}` | `true` |
| `ui.set_slot` on `profile.badges` or `profile.section` | `{ slot, tree, part?, person? }` | With `person`, the tree is that person's alone: each plugin keeps one drawing per person (the last 32) and one without `person` for every other profile; `ui.clear_slot { slot, person? }` takes one person's away, or all of them |
| `ui.redecorate` | `{}` | `true`: what this plugin drew under messages is forgotten and the rows on screen ask this plugin again, for an answer that changed (a review that loaded, a setting of its own); the other plugins keep their once-a-second window, so one asking in a loop costs them nothing |
| `ui.redecorate_members` | `{}` | `true`: the member-list badges this plugin gave (`member.decorate`) are asked for again for the people on screen; they stay drawn until it answers |
| `identity.refresh` | `{ person? }` | `true`: what plugins said about that person, or everyone, is asked for again for the people on screen and any card showing them; it stays drawn until the new answer replaces it |
| `ui.mark_place` | `{ place, id?, badges?, tooltip?, hidden?, name?, icon?, unread?, colour?, order? }`, `place` one of `server`, `folder`, `home` (no `id`), `rail_item` (one of its own `rail_items`, by action) or `friend` | `true`: the mark is the plugin's on that place, in place of its last; a mark of nothing takes it away. `hidden`, `name`, `icon`, `unread`, `colour` and `order` need `ui.modify`; an `icon` is one of the kit's icons or an `https://` picture on Discord's CDN, or on a host the manifest's `network` lists with `images.web`, as an image cell's; another is an error ([marking the rail and the friends page](interface.md#marking-the-rail-and-the-friends-page)) |
| `ui.clear_places` | `{ place?, id? }` | `true`: its marks on one place, one list, or everywhere, gone |
| `ui.picker_options` | `{ gif_pick?, sticker_pick?, hide_unavailable?, hide_servers?, suggest?, favourites_first?, gif_tab?, locked_emoji?, locked_stickers? }`, with `ui.modify` (`locked_emoji` and `locked_stickers` with `messages.intercept`) | `true`: how the expression picker and the `:` suggestions behave while it runs, in place of its last; `{}` takes them back ([the picker](interface.md#the-expression-picker-and-the-suggestions)) |
| `ui.set_suggestions` | `{ items: [{ name, insert, detail? }] }` | `true`: its own suggestions after `:`, among the emoji, in place of its last list; at most 512 |
| `ui.time_options` | `{ same_day?, last_day?, last_week?, other? }`, with `ui.modify` | `true`: a message's time on its author line in the plugin's own pattern, by its day (the same day, the one before, the six before that, any other), in moment.js's tokens: `YYYY`, `YY`, `MMMM`, `MMM`, `MM`, `M`, `DD`, `D`, `Do`, `dddd`, `ddd`, `HH`, `H`, `hh`, `h`, `mm`, `m`, `ss`, `s`, `A`, `a`, and words in `[brackets]` as written; a day left out keeps Yapfast's words, `{}` takes them back, and the first plugin to give patterns wins. The reply line's time and Discord's `<t:…>` stamps aren't these yet |
| `ui.media_options` | `{ viewer_zoom?, zoom_speed?, max_zoom?, invert_scroll?, video_loop?, voice_loop?, voice_speed? }`, with `ui.modify` | `true`: how the picture viewer and the players behave while it runs, in place of its last; `{}` takes them back ([the viewer and the players](interface.md#the-picture-viewer-and-the-players)) |
| `ui.link_options` | `{ ask_masked? }`, with `ui.modify` | `true`: with `ask_masked: false` a masked link opens at once instead of asking first, while the plugin runs ([how links open](interface.md#how-links-open)); `{}` takes it back |
| `ui.open_page` | `{ "page": "friends" \| "requests" \| "dms" \| "favorites" \| "settings" \| "settings/<section>" }`, a section one of `account`, `voice`, `messages`, `accessibility`, `notifications`, `discord`, `sounds`, `advanced`, `appearance`, `themes`, `games`, `keybinds`, `plugins`, `about`; behind a click as `discord.open_room` is, or once in the first minute with `startup.open` | `true`: opened as its own button opens it; an error for a page Yapfast has none of (there is no Discover, Shop or Quests page) |
| `ui.hide_parts` | `{ parts: [id] }`, with `ui.modify`; the ids a manifest's `ui.parts.hide` takes (`composer.gif`, `composer.sticker`, `composer.emoji`, `composer.plus`, `timeline.typing`, `sidebar.banner`, `message.actions.reply`, `message.actions.react`, `message.actions.more`, and the panes `rail`, `sidebar`, `header`, `account.panel`), at most 64 | `true`: those parts hidden while the plugin runs, in place of its last list ([parts](interface.md#hiding-parts-and-colouring-the-window-while-running)); `{}` shows them again; an id that isn't a part, or one no plugin may hide (`composer.send`, `call.*`), is an error naming it and changes nothing |
| `ui.set_colors` | `{ colors: { token: "#rrggbb" } }`, with `ui.modify`; the tokens a manifest's `ui.colors` takes, as `#rgb`, `#rrggbb` or `#rrggbbaa` | `true`: those colours over the person's theme while the plugin runs, in place of its last; `{}` takes them back; a token Yapfast has none of, a locked one (`danger`, `danger-hover`, `on-danger`) or a value that isn't a colour is an error naming it and changes nothing. One that would leave text hard to read is left out as a manifest's is, a manifest's colour keeps over a call's, and the protected screens keep the person's own |
| `ui.colors` | `{}` | The person's theme's colours by token, each `#rrggbb` (`#rrggbbaa` with an alpha), as the theme has them without any plugin's over it; no capability |
| `ui.set_tabs` | `{ tabs: [tab], bookmarks?: [tab], position?: "top" \| "bottom", add_button?, close_buttons?, numbers?: "none" \| "left" \| "right", opens_rooms?, width_percent? }`, with `ui.modify`; a tab is `{ id, label?, room?, icon?, unread?, mentions?, compact?, active?, closable?, tooltip?, colour? }` (at most 64 of each, ids unique, labels 64 characters) | `true`: the plugin's tab strip over the conversation (or under it), drawn by the window ([the tab strip](interface.md#the-tab-strip)); the person's clicks come back as `tab_select`, `tab_close`, `tab_reorder` and `tab_add` inputs, a right click opens the plugin's `tab` menu rows |
| `ui.clear_tabs` | `{}`, with `ui.modify` | `true`: the strip goes |
| `ui.set_column` | `{ items: [entry], folder_faces?, keep_open? }`, with `ui.modify`; an entry is `{ kind: "folder" \| "server" \| "divider" \| "item", id?, label?, icon?, badge?, unread?, selected?, tooltip?, colour? }` (at most 256) | `true`: the plugin's column between the rail and the channel list, drawn as the rail is ([the column](interface.md#the-column-by-the-rail)); a folder listed stays closed in the rail; clicks come back as `column_click` |
| `ui.clear_column` | `{}`, with `ui.modify` | `true`: the column goes |
| `ui.open_folder` | `{ folder, open }`, with `ui.modify`; the folder one of the rail's (`discord-folder:<n>`) | `true`: the window opens or closes the folder as a click on it would, and every plugin hears `folder_toggle` ([the column by the rail](interface.md#the-column-by-the-rail)) |
| `ui.focus_beside` | `{ to: "beside" \| "main" \| "other" }`, no capability, behind a recent gesture (a keybind counts) | `true`: typing goes to the composer of the room in split view, the conversation's, or the other one, as Ctrl+Tab does in the owner's split view; an error while no room shows in split view |
| `ui.mark_beside` | `{ dot: bool }`, with `channels.decorate` | `true`: a dot by the name of the room in split view, kept while the plugin runs and drawn while a split shows; `false` takes it away |
| `ui.fold_panes` | `{ sidebar?: fold, members?: fold }`, with `ui.modify`; a fold is `{ width?: 24-96 (34, members 56), open_ms?: 0-1000 (120), close_ms?: 0-1500 (300), over?: bool (true), shadow?: bool (true), animate_ms?: 0-1000 (250, 0 snaps), sliver?: { unread?, voice?, server_icon? } (all true), pin_button?: bool (true), pinned?: bool (false) }` | `true`, or `{ refused: { pane: why } }` naming each pane the theme keeps (a server tree in place of the channel list, a member list it hides or puts on the left): the window folds those panes while the plugin runs, in place of its last ask, and `{}` unfolds them. The first plugin in the plugin list wins each pane. A width or time out of range is an error, and nothing changes |
| `ui.pin_pane` | `{ pane: "sidebar" \| "members", pinned }`, with `ui.modify`, behind a recent gesture | `true`: the pane is pinned open, taking its room, or unpinned and folds again; an error for a pane no plugin folds. `pane_fold` tells it after |

A drawing doesn't wait for the interface: the call is answered as soon as the
tree is checked, and what reaches the screen is coalesced to a frame and capped
at ten a second per plugin. The slots a plugin may name are `banner`, `toast`,
`dialog` and `profile.badges`; `composer` and `message.actions` take buttons only,
and `message` answers that what a plugin draws under a message is a
`message.decorate` answer, not a slot. None of them needs a capability: a slot is
a plugin's own surface.

### What a plugin keeps, and when it wakes

`storage` is the plugin's own key-value store: the only thing that survives an
instance being evicted, and the only thing counted against its `storage_bytes`
quota. It needs the `storage` capability.

| Method | Payload | Answer |
| --- | --- | --- |
| `storage.get` | `{ key }` | The value held there, which is the plugin's own JSON, or `null` for a key it doesn't have |
| `storage.set` | `{ key, value }` | `true`, or `denied` with the quota's sentence when the store would go past it |
| `storage.delete` | `{ key }` | `true`, whether or not the key was there |
| `storage.list` | `{ prefix }` | The keys it holds under that prefix, which is every key when it's empty |
| `storage.clear` | `{}` | `true`: every key it held is gone, and its quota is free again |

One value is one answer, so a value too big for a frame is refused with a
sentence saying its size and what one answer carries, rather than read back as
`null` and taken for an absent key.

`timers` wake a plugin with nothing to trigger it:

| Method | Payload | Answer |
| --- | --- | --- |
| `timers.after` | `{ interval_ms, tag }` | `true`: wakes it once, after that long |
| `timers.every` | `{ interval_ms, tag }` | `true`: wakes it every interval, which is at least 50 ms |
| `timers.cancel` | `{ tag }` | Whether a timer with that tag was there |

A timer belongs to the helper and not to the instance, so it survives an eviction
and an instance with one pending isn't evicted under it. A plugin may hold 16.
What arrives when one fires is an `yf_event` call whose `timers` names it by
its `tag`, `{ "events": [], "results": [], "timers": ["refresh"] }`; timers that
fire while the plugin is busy ride in one call, each named once, and a tick is
never dropped to make room in a full lane. The PDK calls `timer` with each tag.
`app.now` answers the time in Unix milliseconds, since a plugin has no clock of
its own.

**Settings and storage are read in the helper.** The parent hands the helper a
plugin's settings, and its storage when it declares `storage` and keeps less
than half a frame, before its module and again on every change of a setting.
`settings.get`, `storage.get` and `storage.list` are answered from that copy in
the same call, with no round trip, so they never come back `pending`, however
busy Yapfast is. A plugin's own `storage.set`, `storage.delete` and
`storage.clear` still go to the parent, which owns the file and the quota, and
the copy follows each one the parent took or will take (`pending`); a refusal
leaves it as it was.

Every other host call is a request the parent answers, because the parent holds
the token, the network gate and the consent dialogs. Most of those answers take
the parent well under a millisecond — the open room, a slot drawn — so the
guest's `yf_call` waits for the answer and returns it in the same call, inside a
hook as anywhere else. The wait is at most 250 ms and never past the deadline of
the export it is in, less 3 ms for the guest to use the answer (a
`message_pre_send` hook has 25 ms), and an answer that hasn't come by then makes
the call `pending` after all, finished the way below. A plugin should still handle
`pending` from such a call, which means Yapfast was busy. The time a guest spends
waiting is Yapfast's, not its own: the deadline of the export it is in moves
later by it, so a late answer never faults a plugin (a wait can't end to the
millisecond: on Windows a waiting thread wakes on the 15.6 ms timer tick). What
the guest does with the answer is its own time again.

The calls that wait on the network, a person or another plugin, or that answer
more than once, are `pending` at once and never hold the guest's thread:
`http.fetch`, `plugin.call`, `settings.on_change`, `files.save`,
`fs.thumbnail`, `net.listen`, `net.connect` and the account's own calls
([below](#the-accounts-own-calls)). The guest's function never waits for a
person.

### How a pending call finishes

1. The guest calls `yf_call` with, say, `http.fetch` and a body it wants posted.
2. The answer is `{ "pending": { "tag": "lookup" } }`. The host function also
   gives the call its numeric id, which the plugin keeps if it cares to.
3. The helper sends `call` to the parent and the guest returns from its function.
   Its worker is free, and nothing is held open while a dialog is up or a request
   is in flight.
4. The parent performs the request through the network gate, or asks the person,
   and sends `return` with that call id and the answer.
5. The helper passes the answer to the instance, and the guest's next `yf_event`
   call carries it in `results` as `{ "call": 7, "answer": … }`. Answers that
   arrived while the plugin was busy come in the same call, in the order the
   parent sent them, so a guest reads every entry of `results`, not the first.

A call number belongs to the instance that made the call. A subscription
can receive multiple answers under that number while the instance lives.
Deactivation, eviction or a helper restart retires its outstanding calls.
A late reply cannot start an instance or reach a replacement.

An `http.fetch` answer whose body is larger than one frame carries, in place of
`body_base64`, a `body_id` with `bytes`, its size: the body is kept on disk,
and `http.read` `{ body, offset?, length? }` answers it 512 KiB at a time as
`{ data_base64, offset, bytes, eof }` (the PDK's `http::body` reads it whole).
`http.release` `{ body }` lets it go; one left unread goes after ten minutes. A call
answered later still counts as work: an instance with one in flight is not idle,
and is not evicted under it.

## How the ABI changes

A change in
[`yapfast-plugin-api`](../../crates/yapfast-plugin-api) is a change to the plugin
ABI, so it follows two rules.

Additive changes keep `API_VERSION`, which is 1. A new host method is a name in
a payload, a new event kind is a value in `kind`, and a new optional field is one
the other side may not send; none of them changes what a written plugin links
against, and a plugin that doesn't know one either ignores it or gets
`unsupported`. Anything that breaks a written plugin, such as changing what an
existing payload means or removing a field, raises the version. A manifest that
asks for a higher version than this build speaks is refused with both numbers,
rather than loaded and left to fail at instantiation.

The frame protocol has no version of its own: the parent and the helper ship in
one build and are started together, so the two sides of that pipe always agree.
`api` versions the guest ABI, which is the boundary a plugin written by somebody
else crosses.

Bodies that aren't text cross the pipe as base64, standard alphabet with padding.
It costs a third more than the bytes themselves, which is nothing beside a 1 MiB
frame, and every language has it. An HTTP response is streamed to a file and read
in chunks rather than carried in one answer when it is large.
