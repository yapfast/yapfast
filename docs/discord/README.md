# Discord in Yapfast

| Area | Works on Linux | Open |
| --- | --- | --- |
| [Linking](#account-linking) | QR code from Settings, or the sign-in of a build without Matrix; [several accounts](#several-accounts), switched from the account card as in Discord; unlinking; Discord's captcha, in the browser | Verify the reported two-captcha ticket rejection against real Discord |
| [Voice](voice.md) | Server voice channels, [a card of who is in one](voice.md#who-is-in-a-voice-channel), [how long each one's call has gone on](voice.md#how-long-a-channels-call-has-gone-on), mute, deafen, per-person volume, [moving people to another channel](servers.md#someones-menu-in-a-voice-channel) from their menu or [by dragging them](servers.md#dragging-someone-to-another-voice-channel), voice gate with its sensitivity, [push-to-talk](voice.md#push-to-talk) and [keybinds](../keybinds.md) for mute, deafen and the input mode, [DeepFilterNet noise suppression](voice.md#microphone) and its strength, taking a room's echo out, [camera video](voice.md#camera-video), [the soundboard](voice.md#soundboard) | A check of Windows audio, cameras and keybinds on real Windows, and of keybinds on real Wayland desktops |
| [DM calls](voice.md#dm-calls) | Starting, ringing, answering and declining DM and group DM calls, with cameras | A check by hand through real Discord |
| [Go Live](go-live.md) | Sharing a screen with its sound, watching streams, several at once | A check on real Windows |
| [Channels and messages](messages.md) | History, live updates, sending, replies, edits, reactions, files, embeds, custom emoji, stickers, spoilers, unread state and [marking a message unread](messages.md#mark-unread-and-message-links), notifications and their settings, member lists, pinning messages, pins and search, a channel's topic and header, server, folder, category and [channel menus](servers.md#a-channels-menu), folder settings with a folder's name and colour or taking it apart, [forwarding](messages.md#forwarding), pinning channels to the top, [following channels](servers.md#following-channels), invites, [joining by invite and creating a server](servers.md#joining-by-invite-and-creating-a-server), [server onboarding and membership verification](servers.md#server-onboarding-and-membership-verification), [scheduled events from their links](servers.md#event-links), Discord's own channel, message and profile links, making and changing channels, [server settings](server-settings.md)' Server Profile, Engagement, Boost Perks, [Emoji](server-settings.md#emoji), [Stickers](server-settings.md#stickers), [Soundboard](server-settings.md#soundboard), [Members](server-settings.md#members), [Roles](server-settings.md#roles), [Invites](server-settings.md#invites), [Safety Setup](server-settings.md#safety-setup), [Audit Log](server-settings.md#audit-log), [Bans](server-settings.md#bans) and [Delete Server](server-settings.md#delete-server-and-transfer-ownership), [channel settings](server-settings.md#channel-settings) and their permissions, [two-factor authentication](server-settings.md#two-factor-authentication), threads, a channel's list of them and starting them, [forums](servers.md#forums), [server privacy settings](servers.md#privacy-settings), leaving servers, [bots' buttons, dropdown menus and forms](messages.md#bots-buttons-menus-and-forms), their radio groups, checkboxes and file uploads included, [apps' slash commands](messages.md#apps-commands), [context-menu commands](messages.md#apps) and [who used one](messages.md#who-used-an-apps-command) | The rest of a server's settings |
| [DMs](people.md#dms) | DMs, group DMs, message requests and spam, starting a DM, [a DM's menu](people.md#a-dms-menu): pinning, muting, closing and leaving a group | |
| [Friends](people.md#friends-and-requests) and [profiles](people.md#profiles) | Friends list (with Blocked tab), friend requests, adding by username, profile cards with their badges and others' [Rich Presence buttons](people.md#profiles), others' server tags and their servers' cards, the DM panel, custom status, [editing one's profile](people.md#editing-ones-main-profile), with its theme, name style and server tag, [changing one's username](people.md#changing-ones-username), and [server profiles](people.md#editing-ones-server-profile), notes, friend nicknames, removing friends, ignoring, blocking and unblocking, also [from a profile](people.md#profiles), [blocked and ignored lists](people.md#friends-and-requests), [Connected Apps](people.md#connected-apps): linked accounts and authorized apps | |
| [Apps over RPC](rpc.md) | The commands and events Discord documents for apps on this computer, such as a Stream Deck's: muting, joining calls, voice settings, reading channels, each once the person authorized the app | A check with real apps against real Discord; the macOS socket |
| [Favorites](favorites.md) | Account-synced channel, DM and group DM favorites, saved categories and order, add/remove | Category editing and drag-to-reorder |
| [Mirroring](#mirroring-into-matrix) | | Planned and not started |

Each area has a doc of its own: [voice](voice.md) and calls, [Go
Live](go-live.md), [channels and messages](messages.md), [servers](servers.md)
with their menus, invites, channels, threads and forums, [server
settings](server-settings.md) with channel settings and two-factor
authentication, [DMs, friends and profiles](people.md) with presence, game
detection and Spotify, and [apps over RPC](rpc.md). The [later list](#later) has what's left to do, and
[adding a feature](adding-a-feature.md) walks a new one through each layer.

Yapfast connects to Discord directly, so a person who links their Discord account
doesn't need the Discord desktop app. Yapfast joins Discord voice as that person,
shows their servers, channels and DMs, and sends and receives messages. Yapfast must still be complete without Discord: nothing
Discord-related appears until someone links an account, and Discord work doesn't
replace beta features of Yapfast itself.

Protocol references: Discord doesn't document what its own client sends. The
community's
[discord-userdoccers](https://github.com/discord-userdoccers/discord-userdoccers)
does, for example in `pages/gateway/gateway-events.mdx`,
`pages/topics/read-state.mdx`, `pages/resources/relationships.mdx`,
`pages/remote-authentication/desktop.mdx` and `pages/topics/cloud-uploads.mdx`.
The settings protobuf is in
[discord-protos](https://github.com/discord-userdoccers/discord-protos).

## Risk to accounts

Discord's terms don't allow third-party clients to use personal accounts.
Bans are uncommon, but they happen, and Discord can change its protocol and
break Yapfast at any time. Linking is opt-in per person. Yapfast shows this warning
before linking, and each person decides for their own account.

Behave like the official client to keep the risk low. Respect rate limits,
never act without a user action behind it, and don't poll. Keep all Discord code
in one crate, so a protocol change breaks only that part and Yapfast can disable it
without affecting Matrix.

### Staying within Discord's limits

Yapfast follows the rules Discord documents for every client:

- **HTTP rate limits.** Each request's route maps to the bucket Discord names in
  `X-RateLimit-Bucket`. Discord counts a bucket apart for each major ID, the
  channel, server or webhook, so Yapfast keys its count by both: sending in one
  channel doesn't hold back another. Yapfast waits for an empty bucket to reset
  before it asks again. It also waits after a global 429, marked so in the
  headers or the body. If Discord still answers 429, Yapfast waits the body's
  `retry_after`, or `Retry-After`, or a second when Discord names neither, and
  tries once more. A wait longer than a minute fails at once, with a message to
  try again later.
- **Invalid requests.** Discord bans an IP that sends 10,000 requests in a
  10-minute window answered 401, 403 or 429. Yapfast doesn't ask for what it knows
  will be refused: a channel the account's roles hide shows a notice instead
  of fetching messages.
- **Gateway resume.** When the connection drops, Yapfast resumes the session at
  READY's `resume_gateway_url` with op 6 and the last sequence number, and
  Discord replays what was missed. Yapfast also resumes after op 7, after op 9
  with `d: true`, and when a heartbeat goes unacknowledged. It identifies again
  only when Discord won't resume: op 9 with `d: false`, close codes 4007 and
  4009, or three failed attempts. After op 9 it waits a random one to five
  seconds first, or longer when sessions keep ending. Opening a connection,
  Discord's HELLO and each send give up after 10 seconds, so a dead connection
  fails rather than hangs. Yapfast drops a connection without a close frame,
  because a close with 1000 or 1001 ends the session.
- **Cached READY state.** Beside the saved account snapshot in
  `discord-account.json`, Yapfast keeps each server's version from the last
  READY along with `highest_last_message_id`, `read_state_version`,
  `user_guild_settings_version`, `api_code_version` and the cached unread and
  notification state. When identifying with a local cache, it sends those
  versions in `client_state` (with `user_settings_version: -1` and
  `private_channels_version: "0"`) and merges `data_mode: "partial"` guilds
  (with their `channel_updates`, the newest message of each channel that had
  one since) and partial `read_state` / `user_guild_settings` payloads onto
  the cached snapshot, keeping READY smaller on restarts and reconnects. A
  partial guild with `unable_to_sync_deletes` loses its version, so the next
  READY brings it in full; Discord's client asks for its deleted ids instead.
- **Gateway send limit.** A connection may send 120 commands a minute and is
  closed with 4008 past that. Yapfast holds commands back at 110, so heartbeats
  always fit. The connection runs in a task of its own, so heartbeats go on
  time while commands wait.
- **Backoff.** Reconnects back off from 2 to 60 seconds, and start over only
  once a session has stayed up for a minute. Each wait is a random 50% to 100%
  of the step, so clients cut off together don't return together. Yapfast sends
  at most 10 IDENTIFYs an hour: an account that keeps identifying gets flagged,
  so past that Yapfast stops reconnecting and says so until it restarts. The first
  heartbeat comes after a random part of the interval, as Discord asks.
- **Typing.** Mention search waits 300 ms after the last key before it asks
  Discord for members, so typing a name sends one search, not one per letter.
- **Cookies.** Yapfast keeps the cookies Discord's servers set and sends them
  back where they apply, as any HTTP client with a cookie jar does. These are
  Discord's device cookies and Cloudflare's rate limiting and bot management
  cookies. One jar serves the whole process. Persistent cookies are saved,
  readable only by the user, in `discord-cookies.json` in the data directory,
  so Yapfast stays the same device across restarts. Yapfast can't pass a Cloudflare
  challenge or captcha, so it never has a `cf_clearance` cookie.
- **Headers.** Every API request carries what the web client's carry:
  `X-Super-Properties`, the same description of the client as the gateway's
  identify, `X-Discord-Locale` and `Accept-Language` for English, and
  `X-Discord-Timezone` with this machine's time zone. `X-Debug-Options`
  stays off, as it does in the web client until a debug option is on.
- **Downloads.** Pictures and files from Discord's CDN download eight at a
  time, over one HTTP/2 connection, as a browser's requests to one host go.
  Avatars, server icons, banners, emoji and stickers have eight turns of
  their own, apart from previews and files, so neither waits behind the
  other. Their newest batch goes first, in its order: rows on screen now
  come before rows scrolled past, and opening the emoji picker queues its
  pictures in the picker's order instead of asking for hundreds at once.
  A start fetches the sticker picker's pictures ahead into the disk cache,
  which decodes none of them and holds none.
  One kept on disk shows without waiting for a turn. A file someone asked
  for, such as the image the viewer shows or one they save or copy, skips
  the queue. A
  download that gets nothing from Discord for 20 seconds gives up, so a
  connection lost to a network change or sleep doesn't hold the queue; while
  requests wait, an HTTP/2 ping that goes unanswered closes that connection.

## Why not an existing bridge

[mautrix-discord](https://github.com/mautrix/discord) bridges messages through
a service hosted next to Synapse. It has no voice, and voice matters most here.
It also adds a Matrix user for every Discord contact, so the homeserver learns
who each person talks to. Beeper uses the same bridge and also has no Discord
calls.

A Discord bot relaying voice into a Matrix room, like
[matrix-discord-voice-bridge](https://github.com/lukacsi/matrix-discord-voice-bridge),
follows Discord's rules. But Discord users would hear every Yapfast user as one bot,
it only works in servers that install the bot, and bots can't join DM calls.

## Account linking

Link by QR code, the method mautrix-discord uses. Yapfast shows a code from
Discord's remote login service, and the person scans it with the Discord phone
app. "Use a token" identifies with a pasted token on the Gateway first,
then checks the same user with `GET /users/@me` using any token refreshed in
READY. QR sign-in
is safer because reusing a session can sign the original app out.
Yapfast offers no email/password login. A build with Matrix
links from Settings, under Discord. One without Matrix links on its sign-in
screen, and signing out there unlinks. Both explain that Discord doesn't
allow third-party clients and linking puts the account at risk. The code
appears only when asked.

HTTPS requests and WebSockets alike trust the certificates the system trusts,
through `rustls-platform-verifier`, so a reverse proxy whose CA is in the
system's store works. The WebSockets share one TLS setup,
`yapfast_discord::websocket`.

The remote login gateway (`wss://remote-auth-gateway.discord.gg/?v=2`, with
Discord's web origin) works as Discord's own login page does,
`yapfast_discord::remote_auth`:

1. Yapfast makes a 2048-bit RSA key and sends its public half, as base64 DER.
2. Discord sends a nonce encrypted to it (RSA-OAEP with SHA-256), and Yapfast
   answers with the SHA-256 of the nonce, base64url, which proves it holds the
   key.
3. Discord sends a fingerprint, and the code carries
   `https://discord.com/ra/{fingerprint}`.
4. Scanning it sends who scanned (`id:discriminator:avatar:username`, encrypted
   to the key), and Yapfast shows "Confirm on your phone".
5. Confirming sends a ticket, which `POST /users/@me/remote-auth/login` trades
   for the login, encrypted to the key again.
6. For either login method, before storing or activating the login, Yapfast
   waits up to a minute for the main Gateway to send READY with the
   account's user ID. If this fails, the previous account stays active.
   The chat actor takes over the same connection, including any token
   refresh in READY, without a second IDENTIFY.

The gateway closes the connection when the QR session times out, and Yapfast
connects again for a new code while the code is on screen. Saying no on
the phone stops linking, with "Try again". The key lives only in memory for the
one attempt. Linking connects Discord at
once, without restarting: voice reaches it through a slot the chat backend
fills. When Discord can't start then, or as Yapfast starts, such as when the
credential store can't be read, Yapfast says why. What waits on Discord, such as
a friend request, the custom status or a profile, fails with that reason
rather than waiting, as it does when the chat backend stops.

Discord may ask for a captcha when trading the ticket, as it does of logins
from devices it doesn't know ([captcha
handling](https://docs.discord.food/topics/captcha-handling)): a 400 with
`captcha_key`, an hCaptcha site key that changes, and often `captcha_rqdata`,
`captcha_rqtoken` and `captcha_session_id`. Yapfast has no web view, so
`captcha.rs` serves a page with the challenge on `127.0.0.1`, at a random path,
and opens it in the browser; the dialog says so and can open it again. The page
loads hCaptcha's `api.js` with `host=discord.com`, as hCaptcha's mobile SDKs
name the host they stand for, sets the rqdata, and posts the solution back.
Yapfast trades the ticket again with `X-Captcha-Key`, `X-Captcha-Rqtoken` and
`X-Captcha-Session-Id`. While a challenge is open, Yapfast sends heartbeats if
the gateway is still connected. It shows up to three challenges per attempt. The
listener lives only while the page waits, so nothing stays loaded afterwards.
It serves browser requests independently so an idle connection can't delay the
challenge. While Settings → Advanced → Network names a proxy, the page's server
also relays hCaptcha's requests through it: the page loads `api.js` from the
relay and points `endpoint`, `assethost`, `imghost` and `reportapi` there, with
Sentry and private state tokens off, so the browser reaches only `127.0.0.1`.
The relay knows hCaptcha's five hosts (`js`, `newassets`, `api`, `imgs` and
`accounts`), sends along only the headers that say what the browser wants, and
gives the origin as hCaptcha's frames'. If Discord rejects the ticket with code 20042, Yapfast asks you to
start again with a new QR code. [Joining by invite](servers.md#joining-by-invite-and-creating-a-server)
shows Discord's captchas the same way. Other Discord API requests (such as
friend requests, opening DMs, or sending messages) also open the challenge page
in the browser through `Api::with_captcha`, show a notice until the challenge
ends, and retry the request with the solution headers.

Store the Discord token in the OS credential store, next to the Matrix session.
The token gives full control of the account, so it never goes into Matrix, not
even encrypted. A device that links by QR code appears in Discord as its own
session. Each account keeps how it was linked (`qr` or `pasted`) with its
token (see Several accounts below); a refreshed login keeps it. An account
without it, linked before Yapfast kept it, counts as pasted.

Logging out, from Settings or by signing out of a build without Matrix, leaves
any Discord call and deletes the account's token; with other accounts linked,
the next one connects in its place (see below). For a QR login it also ends
the session with `POST /auth/logout`. A pasted token's session is the app or
browser it came from, which that would sign out, so Yapfast only forgets it,
and when no account is left, says it didn't ask Discord to sign out the other app.

### Several accounts

A device links several accounts, as Discord's apps do. The account's popover
(`crates/yapfast-iced/src/status.rs`) has Switch Accounts: pointing at it
opens a list beside the card, each account with its picture and username, a
check on the active one, and Manage Accounts; pressing it opens Manage
Accounts. That dialog (`crates/yapfast-iced/src/accounts.rs`) has a row for
each account, with "Active account" under the one in use, Switch on the
others and a menu with Log out on each, and "Add an account", which links
another by QR code or token. Adding an account switches to it.

Each account has an entry of its own in the credential store
(`discord-account-<id>`), with an index of the ids and the active one
(`discord-accounts`), so no entry outgrows what Windows allows one to hold. The
id is the user id its token spells, or a hash of it. A device that linked
before this keeps its account: the old entry is moved into the new layout the
first time it's read, with how it was linked from `discord-token-origin` (`qr`
or `pasted` and the SHA-256 of the token it's for), which goes too; without
one, or with one for another token, it counts as pasted. The name and picture each row shows are kept with the
account once it has connected, so the list is complete without connecting
every account. `crates/yapfast-discord/src/token.rs` holds all of it; a login
Discord refreshes (`auth_token` in READY) goes to the account it belongs to,
whichever is active by then. A late refresh or refusal can only replace the
exact credential that was used, even after relinking the same user.

A Gateway close of 4004 or an authenticated API response of HTTP 401 with
Discord code 0 stops both the Gateway and authenticated HTTP requests. Yapfast
clears the rejected credential locally and keeps the account row for "Link
again". It cannot switch to or restore that login. This sends no logout
request. Other 401 codes, including MFA challenges, apply to one operation.
Gateway closes 4010–4014 stop the connection with an update notice and leave
the credential intact. A 4003 close ends the Gateway session; Yapfast waits
before identifying again and does not attempt to resume that session.

Only the active account stays connected. Switching drops its session and starts
the other's, and the chat actor (`DiscordCommand::SwitchAccount` in
`crates/yapfast-core/src/chat.rs`) drops the old session before the new one
starts, so the old one saves what it kept under its own login. What Yapfast
keeps to show while it connects holds one account at a time, labelled by its
login: after a switch the other account's files are deleted, and the first
connect fills them again. Logging out of the account in use ends its session
on Discord if it was a QR login, and activates the next one with a login.
Logging out of another ends its session with that account's own token,
again only for a QR login, and leaves the connection alone. Logging out of the last one is
unlinking.

A switch goes Home, to the friends list, and drops the way back to the other
account's places. Discord's client goes to the new account's last channel when
it knows one, else Home; Yapfast keeps no last channel per account, so it goes
Home. Drafts, replies, files waiting to send and an edit under way in
Discord's rooms go with it, so none of them is sent as the new account.

Where it differs from Discord's client: logging out of the account in use
connects the next one, where Discord's client shows its sign-in page with the
accounts left to choose from; any number of accounts can be linked, where
Discord's client takes five; a login Discord no longer accepts isn't found
until the switch to it, where Discord's client marks it "Please log in
again."; and there is no "Switched to {username}" toast or "{username} logged
out" notice.

## Later

In rough order. The browser covers these until then.

- Discord's voice settings beyond those above.
- Activities, and the rest of a server's settings.
- [Mirroring into Matrix](#mirroring-into-matrix).
- A custom status's end while Yapfast is closed, or set from a device whose
  clock is off: Yapfast trusts the time Discord gives.
- Opening embed pictures from a card in the viewer with their neighbours.

## Mirroring into Matrix

Planned, not started: copying Discord DMs and chosen server channels into
Matrix rooms on the person's homeserver, so devices without a Discord login
can read and reply, and history builds up there. DMs would mirror by
default and server channels only when chosen, because large servers would
fill the homeserver with other people's history. One linked device at a
time would run the mirror, and the rooms' names and Discord details would
be encrypted, so the homeserver sees only counts, sizes and timing.

## Memory

The Discord connection and its server state count towards the same targets as
the rest of Yapfast: under 250 MiB settled idle and under 400 MiB in a ten-person
call. Large servers carry big member lists, so request members only for the
channel on screen. Measure settled idle and a Discord call with the method in
[measurements](../measurements/README.md).

## Testing

`testing/fake_discord.ts` is a local Discord: the gateway, the parts of the
HTTP API Yapfast uses, a voice server that answers the handshake without DAVE,
Go Live signalling, and the remote login gateway. Set
`YAPFAST_DISCORD_TEST_SERVER` to it, and Yapfast uses a test token instead of
the linked account, kept in memory. `YAPFAST_DISCORD_TEST_SECOND_ACCOUNT=1`
links a second one, Bea, whose login the fake takes beside Alice's and answers
as hers, to show the account switcher. With `YAPFAST_DISCORD_TEST_UNLINKED=1` too,
Yapfast starts unlinked and links against the fake, whose controls scan and
confirm the code. `YAPFAST_DISCORD_TEST_NO_KEYRING=1` beside it refuses the
link as a Linux desktop without a keyring does, until Keep it in a file is
pressed. The fake resumes a dropped gateway session, replaying what it
missed, and can send op 7. The tests in `crates/yapfast-discord/tests/fake_server/`
run against it, each test on a fake of its own; `scripts/test-fake-discord
FILTER` runs one area, such as `forum`. With `--env PATH`, the fake serves an environment's content in
place of its fixture, for demos and screenshots; see
[building](../building.md#networks) and `testing/fake_discord_env.ts`.
`crates/yapfast-discord/tests/fake_env.rs` runs against
`testing/envs/example.json`. It counts the audio a call sends, which the
ignored `discord_audio` test `a_call_sends_what_the_microphone_hears` checks:
Yapfast joins the Lounge, unmutes and beeps into a microphone that hears its
speakers, as a private PulseAudio of null sinks does, named by `PULSE_SERVER`
with `YAPFAST_TEST_AUDIO=1` set. What the fake can't show,
such as media and DAVE with Discord's servers, needs real Discord. Use a
separate test account, which the owner provides, in a private test server. Run
these tests by hand, never in CI: repeated automated logins are what gets
accounts flagged. Keep the QR-linked test token in the developer's OS
credential store, like any other Discord login.

## Licences

davey is permissive, so closed-source Yapfast can use it. GPL clients
such as [Abaddon](https://github.com/uowuo/abaddon) are reference
material only.
