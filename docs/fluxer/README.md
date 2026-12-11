# Fluxer

Fluxer is a chat network with its own discovery, sign-in, Gateway and voice
grants. Yapfast speaks to it as a first-class network beside Matrix and Discord,
in `crates/yapfast-fluxer`, behind the Cargo feature `fluxer`.

The documented inventory this all answers to is [`api.md`](api.md): every
operation Fluxer's documentation describes, which `tests/coverage.rs` compares
with the catalog in both directions.

## What works today

- **Discovery.** An instance describes itself at `/.well-known/fluxer`. Yapfast
  reads that document, validates every endpoint in it, and uses only what it
  published: nothing about Fluxer's own instance is hard-coded. `https://fluxer.com`
  is offered as a shortcut that fills in the address field, not as a second
  transport.
- **Identity.** An account is a random identifier Yapfast assigns, plus the
  instance it lives on and the user it signed in as. Two accounts with the same
  numeric user id, on one instance or on two, are two accounts. A room id names
  its account: `f:<account>:g:<guild>:c:<channel>` or `f:<account>:dm:<channel>`.
- **Sign-in.** Password, MFA/TOTP, single sign-on with a validated state,
  recovery, and the sudo mode some actions ask for. Tokens live in a wrapper
  whose `Debug` prints `<redacted>`, and the session record named for the OS
  credential store carries no token. The window signs in with a password,
  then a code from an authenticator app or a backup code when the account
  asks for one; the code goes with the instance's ticket. Security keys
  aren't supported. Where no credential store runs on Linux, the token is a
  file only its owner may read ([Signing in](authentication.md#where-the-token-lives)).
- **ALTCHA.** Where an instance asks for a CAPTCHA, it is ALTCHA v2, which
  Yapfast solves itself on the caller's thread. An instance whose challenge is
  not one this build can answer stops the sign-in and says so.
- **HTTP.** Requests are built from the discovered API endpoint, with every path
  segment encoded and query parameters made by the URL library. Rate limits are
  per account, per bucket and per major resource, with the instance's global
  limit on top; a wait is cancellable.
- **Gateway.** One connection per account, a JSON envelope, a decoder kept for
  the connection's life, and a session that distinguishes a lost line, a
  reconnect asked for, an invalid session that may be resumed from one that may
  not, and a refused token that stops. The sequence is acknowledged only once the
  tracker has applied the event, so a resume replays exactly what was missed.
- **State.** Guilds, channels, members, presences and the messages of open rooms,
  bounded so a long session does not grow: only open rooms keep messages and only
  active guilds keep members. Dispatches are applied once, in order.
- **Media and uploads.** Attachment URLs come from the discovered media route;
  signed URLs are refreshed before they expire, downloads are metered as they
  arrive, and an upload picks direct, relay or multipart from the instance's own
  limits and leaves no temporary file when cancelled.
- **Voice signalling.** LiveKit grants, peer-to-peer grants with an explicit
  consent flag, regions, and typed failures instead of socket errors.
- **Voice calls.** A Fluxer call joins through the same LiveKit session a Matrix
  call does, signalled by the grant the room's *own* account asks its instance
  for, so two accounts on one instance can never join each other's calls.
  Microphone, camera and screen share are that session's tracks: turning either
  picture off closes the device and releases its encoder.
- **The window.** A Fluxer account works the way a Matrix account does. It
  signs in on the sign-in screen ("Use a Fluxer account instead") or under
  Manage Accounts, with an instance, an email or username, and a password:
  one press reads the instance's discovery document, then spends the
  password. Manage Accounts lists each account beside Discord's, with Switch
  and Log out. Its guilds are the rail's servers, each channel a room, and
  its direct messages are rooms beside them. The timeline, composer and
  member list are the shared ones: opening a room reads its newest page and
  scrolling back reads the page before, down to the room's start; sending,
  editing, deleting, reacting, typing (said once every eight seconds) and
  read markers work there, and a message's pictures come through the
  instance's own media route. The header's search box searches the guild
  (`POST /v1/search/messages`, 25 a page, newest, oldest or most relevant
  first), and its pin button lists the room's pins. With no Discord account
  online, Discover lists the instance's public guilds
  (`GET /v1/discovery/guilds`, 48 a page) and joins one. Fluxer has no
  Settings page of its own.
- **Not in the window yet.** Threads (the rooms say they have none, so the
  thread list stays shut), the instance's own emoji and stickers in the
  pickers, its GIF provider, and a discovered guild's icon. The core can
  read threads, emoji, stickers and GIFs; the shared pickers and thread list
  still speak only Discord.
- **Answering an instance that is ahead of us.** An event this build does not
  know is kept whole, without its token fields, so a newer instance does not end
  a session. A known event with a payload that is not what was documented is a
  bounded error, not a panic.

## What the documented API has no route for

Polls, votes and scheduled events are named in this plan's prose but the
documented API in the appendix has no operation for any of them: searching the
inventory for `poll`, `vote`, `scheduled` and `event` finds one unrelated
auth polling endpoint. They are therefore not implemented, and could not be
without an operation to call. `crates/yapfast-fluxer/tests/coverage.rs` is what
proves this, since it compares the catalog with the appendix in both directions.

## What it does not claim

- **No end-to-end encryption.** Fluxer hands a call a key for its transport, and
  the server holds it too. `voice::Answered::e2e` is `false` for every call
  Yapfast can join, and a call the instance says requires end-to-end encryption
  is refused by name rather than described as encrypted.
- **No federation.** Two instances are two accounts; nothing is copied between
  them.
- **No Discord compatibility mode.** Fluxer's models are its own. A Fluxer
  packet is never read into a Discord struct, and Discord's intents, its
  `Invalid Session` payload with `d: true`, and its captcha are not assumed.

## Where the code is

| File | What it holds |
| --- | --- |
| `src/id.rs` | Account, instance, user and room ids, validated and printed |
| `src/error.rs` | The typed failure, and a secret that never prints itself |
| `src/instance.rs` | Origin normalisation, discovery, endpoints, features, limits, address policy |
| `src/auth.rs` | Sign-in flows, MFA, single sign-on, sudo, ALTCHA |
| `src/http.rs` | Requests, responses, redaction, status mapping |
| `src/http/rate_limit.rs` | Per-account buckets and globals, cancellable waits |
| `src/gateway.rs` | Connection URL, bounds, backoff |
| `src/gateway/codec.rs` | Envelope, opcodes, a connection's decoder |
| `src/gateway/commands.rs` | Identify, resume, heartbeat, presence, voice, subscriptions |
| `src/gateway/events.rs` | Known events, and unknown ones kept safely |
| `src/gateway/session.rs` | Hello, heartbeats, sequence, resume, the ways a line ends |
| `src/model.rs` | Snowflakes, null-versus-absent, `read` |
| `src/model/*.rs` | Users, guilds, channels, messages, the snapshot, the tracker |
| `src/api.rs` | The `Route` every operation declares |
| `src/api/*.rs` | The operations, by area |
| `src/media.rs` | Media URLs, transformations, signed URLs, metered downloads |
| `src/upload.rs` | Upload plans and their state machines |
| `src/voice.rs` | Grants, regions, consent, typed voice failures |
| `src/service.rs` | One actor per account |
| `src/service/account.rs` | One account's session, limits and requests |
| `src/service/signin.rs` | Discovery and sign-in, from a typed address to a stored session |
| `src/service/worker.rs` | The account's own task: commands in, events out |
| `tests/coverage.rs` | Every documented area, accounted for |
| `tests/fake_server.rs` | Conformance tests against `testing/fake_fluxer.ts` |

`scripts/test-fake-fluxer` runs the conformance tests against the fake, which
needs Bun. `cargo test -p yapfast-fluxer` runs everything else.

Yapfast's own side of each area — core's actor, the window's section, voice —
lives in `crates/yapfast-core/src/fluxer_chat.rs`,
`crates/yapfast-core/src/fluxer_voice.rs`, `crates/yapfast-core/src/fluxer_store.rs`
and `crates/yapfast-iced/src/fluxer/`.
