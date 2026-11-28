# Fluxer support: implementation plan

## Outcome

Add an optional Cargo feature named `fluxer` that lets Yapfast use the official Fluxer instance at `https://fluxer.com` and any number of additional user-supplied Fluxer instances at the same time. Each login is an independent account, even when two accounts have the same numeric user ID or are on the same instance.

Implement Fluxer as a first-class network alongside Matrix and Discord, not as a Discord compatibility mode. Fluxer has its own authentication, discovery, limits, Gateway compression and session rules, media API, and LiveKit voice grants.

The deliverable of this document is the implementation sequence, file map, protocol inventory, security constraints, test matrix, and acceptance criteria. This change adds no runtime code yet.

## Source of truth and scope

The normative source is [docs.fluxer.com](https://docs.fluxer.com/). The site began returning HTTP 429 during research, so its official source repository, [fluxerapp/fluxer](https://github.com/fluxerapp/fluxer), was used at commit `8226e30372bbbecc3661fb74662c51326b5bfa76`. The appendix inventories all 157 documentation documents and extracts every `RouteHeader` operation from that revision. Before implementation and before each protocol update, compare the current site and `/v1/openapi.json` against this inventory; never silently substitute Discord documentation.

“Full implementation” below means every documented operation is either implemented in the protocol crate with a typed request/response, deliberately rejected because it belongs to another credential class, or explicitly listed as out of UI scope with a tracked reason. It does not mean exposing instance administration, server webhooks, billing, or bot-only controls in an ordinary user's menus.

The first user-facing milestone must be useful: discover an instance, sign in, restore its session, show guilds/DMs and live messages, send text and attachments, and operate two instances concurrently. Voice, administration, commerce, and less common content follow in independently testable milestones.

## Non-negotiable design decisions

### A separate protocol crate

Create `crates/yapfast-fluxer`, analogous to `crates/yapfast-discord`. It owns Fluxer JSON models, discovery, authentication, HTTP, rate limiting, Gateway framing and sessions, snapshots, uploads, media URL handling, and voice signalling/grant types. `yapfast-core` owns application state, routing, generic presentation, device/audio/video policy, and the Iced-facing commands. `yapfast-iced` owns widgets.

Do not move Matrix or Discord models into this crate and do not deserialize Fluxer packets into Discord structs. Reuse neutral infrastructure only when its semantics actually match.

### Per-account identity, not a global connection

Define `FluxerAccountId`, a random UUID assigned when an account is added, plus `FluxerInstanceKey` (normalized instance origin) and `FluxerUserId` (decimal snowflake string). `FluxerAccountKey = { account_id, instance_origin, user_id }` is the runtime identity; `account_id` is the stable local component in room, message, cache, and credential keys.

Use opaque IDs such as `f:<account_uuid>:g:<guild_id>:c:<channel_id>` and `f:<account_uuid>:dm:<channel_id>`; reserve a separate prefix for guilds. Keep the parse/format functions in a new core `fluxer.rs`. Add `Network::Fluxer` and extend `Network::of`, `Capabilities`, `chat::Route`, every exhaustive match, tests, link handling, and command routing. Never infer the account from a bare snowflake.

The supervisor owns `HashMap<FluxerAccountId, AccountActor>`. Each actor has its own credential handle, HTTP client/cookie jar, discovered endpoints, limits, Gateway session, sequence/resume buffer position, reconnect backoff, snapshot, open-room subscription, pending requests, uploads, and voice connections. One actor's failure, global 429, logout, or unavailable instance must not stall another.

### Discovery and self-hosted origins

For `https://fluxer.com`, use the same discovery path as every other instance. Do not hard-code API, Gateway, media, voice, or CDN hosts. A server-provided official preset may fill the text field, but it is not a separate transport implementation.

Normalize user input conservatively: trim it, require an absolute `https` origin, reject userinfo, query, and fragment, normalize the host and default port, and preserve a non-root path only if discovery explicitly supports it. IDNA-normalize DNS names and support IPv4/IPv6 literals. Empty, malformed, credential-bearing, redirect-looping, non-HTTPS, and non-Fluxer responses show a specific error and create no account. Do not silently change an entered origin into another instance.

GET `<origin>/.well-known/fluxer` without authentication. Bound redirects, response bytes, decompressed bytes, JSON depth, and total time. Accept a valid discovery object only after schema and URL validation. Use `endpoints.api_public` for Yapfast's third-party user-session client, appending the documented `/v1` paths without double-prefixing an already-versioned base. `api_client` is for the official apps; `api_transport` is official-desktop-only and must be ignored. Keep `api`, `gateway`, `media`, optional `upload_relay`, `static_cdn`, `marketing`, `admin`, and `invite` as distinct absolute endpoints.

Validate schemes (`https`/`wss` in production), cross-origin redirects, and every later media/voice endpoint. Default-deny loopback, link-local, private, and metadata addresses for remote accounts; an explicit, clearly warned “allow local/private instance” choice is required for development or LAN hosting, with a fresh DNS resolution check on every connection and redirect to prevent DNS rebinding. Never accept a token-bearing cross-origin redirect, never disable TLS verification, and never log discovery credentials or signed media URLs.

Persist discovery version, origin, endpoints, feature flags, and limits per account. Refresh on sign-in, controlled reconnect, and relevant capability/version errors; do not poll. Pin the authenticated account to the discovered origin and do not let a later discovery response migrate credentials without user confirmation. Support self-hosted registration modes, `account_identity`, SSO, captcha, age policy, disabled services, upload limits, voice enablement, and instance notices from discovery instead of assuming official-instance settings.

### Authentication and secret storage

Support documented user registration/login, username or email identity as advertised, password flows, MFA/TOTP and WebAuthn where platform support exists, SSO through the system browser with a loopback/deep-link return that validates state and PKCE, recovery, session listing/revocation, logout, and token restoration. Do not invent QR login or Discord remote-auth behaviour.

A successful token response is stored only in the OS credential store under a namespaced key containing `account_id`, origin, and user ID. Memory holds a zeroizing secret wrapper, never a debug-printable token. Passwords, MFA codes, sudo proofs, OAuth secrets, admin keys, webhook tokens, upload capabilities, voice grants, and signed URLs receive the same redaction treatment. Removing an account revokes its session where possible, closes Gateway/voice, deletes its credential and disk cache, and leaves every other account untouched.

Implement the documented credential classes separately: raw user session token for user routes, `Bot` for bot accounts, OAuth2 `Bearer` for scoped applications, and `Admin` only under `/v1/admin`. The initial Yapfast UI uses user sessions; bot/OAuth2/admin support is a typed protocol capability, not an invitation to paste admin credentials into normal settings. Gate user-only operations and surface `ACCESS_DENIED` rather than retrying with a different credential.

Implement MFA and sudo mode as explicit state machines, including the documented proof fields, `X-Fluxer-Sudo-Mode-JWT`, expiry, SSO recency, and permitted methods. Never retain a password merely to make a later sudo request convenient.

Fluxer CAPTCHA is ALTCHA, not Discord hCaptcha. On 400 `CAPTCHA_REQUIRED`, solve the latest ALTCHA v2 `PBKDF2/SHA-256` challenge on a cancellable low-priority worker and retry the identical operation once with `X-Captcha-Token`. Respect single use and ten-minute expiry, handle `INVALID_CAPTCHA`, cap work/time, and keep the UI responsive. Honour `captcha.provider = none`; do not silently fall back to a browser challenge.

## Crate and module layout

Create the following files, splitting large model/event files by resource when necessary rather than reproducing `chat.rs`'s size.

| File | Responsibility |
| --- | --- |
| `crates/yapfast-fluxer/Cargo.toml` | Package metadata, workspace lints, minimal dependencies, dev fixtures |
| `src/lib.rs` | Public API, crate docs, no UI dependencies |
| `src/id.rs` | Validated snowflakes and typed IDs; strings through JSON and persistence |
| `src/instance.rs` | Origin normalization, discovery, endpoints, features, limits, compatibility |
| `src/auth.rs` | Login/registration/MFA/SSO/recovery/session flows and secret wrappers |
| `src/error.rs` | Typed transport/status/API/validation/capability errors with redaction |
| `src/http/mod.rs` | Bounded asynchronous request execution and endpoint construction |
| `src/http/rate_limit.rs` | Per-account bucket/global clocks, server deadlines, cancellation |
| `src/api/*.rs` | Typed methods grouped exactly like the HTTP appendix |
| `src/model/*.rs` | Serde models, optional-vs-null handling, forward-compatible enums |
| `src/gateway/mod.rs` | Connection actor and cancel-safe outbound queue |
| `src/gateway/codec.rs` | JSON envelope and connection-lifetime zstd streams |
| `src/gateway/commands.rs` | Identify/Resume/presence/voice/member/count/lazy commands |
| `src/gateway/events.rs` | Exhaustive known events plus preserved unknown event envelope |
| `src/gateway/session.rs` | Hello, heartbeat, sequence, resume, reconnect, invalid-session state |
| `src/service/mod.rs` | One account actor and bounded command/event channels |
| `src/service/snapshot.rs` | Compact canonical account/guild/channel/member/message state |
| `src/service/tracker.rs` | Ready/resume/dispatch application, active guild and room subscriptions |
| `src/media.rs` | Discovered media routes, transformations, signed URL refresh, downloads |
| `src/upload.rs` | Upload plan, direct/relay/multipart state machines, cancellation/progress |
| `src/voice.rs` | Voice signalling, grants, regions, P2P consent, LiveKit connection data |
| `tests/fake_server.rs` | Local HTTP/WebSocket/media conformance tests |
| `testing/fake_fluxer.ts` | Controllable fake discovery/API/Gateway/media server |

Use existing workspace versions of Tokio, reqwest, rustls, serde/JSON, futures, URL, chrono, keyring, tempfile, tracing, and base64. Add a maintained zstd streaming implementation, ALTCHA solver, and zeroize/secrecy support only after licence and dependency review. Keep `livekit` in core, with protocol grant conversion at the boundary. Pin the same LiveKit/WebRTC versions as the existing code and reuse its native media stack rather than linking a second copy.

## HTTP implementation requirements

Every typed API method declares its method, route template, credential class, required scope/permission, idempotency behaviour, pagination cursor, request/response model, and applicable discovery limit. URL-encode every snowflake, token, emoji, and user-supplied path segment; construct query parameters with a URL library.

Preserve required, optional, nullable, and optional-nullable fields. Unknown JSON fields and new enum values must not crash a session. Snowflakes serialize as decimal strings and compare as integers, never as floating-point numbers; implement `before`, `after`, and endpoint-specific `around` exactly, including timestamp-derived cursors and duplicate-page suppression.

Use a per-account cookie jar only if Fluxer requires it. Apply standard headers/locales and `Accept-Language`, bound headers/body/decompression, and distinguish malformed responses, validation errors, permissions, unavailable deployment features, rate limits, and authentication expiry. Redact `Authorization`, sudo headers, cookies, signed query strings, grants, and webhook/upload capabilities from traces.

Rate-limit state is `(account, route bucket, major resource)` plus per-account global state. Honour body `retry_after` over rounded `Retry-After`, all `X-RateLimit-*` headers, `global`, `user`, and `shared` scopes, handler-level 429s, slowmode, and operation-specific 400 cooldowns. Wait cancellably, cap retries, and never retry a non-idempotent POST blindly after an ambiguous transport failure. Test independent global 429s on two accounts and two instances.

Download media only through discovered media/upload-relay endpoints, supporting signed external media, byte ranges, representation headers, content disposition/type, transformation limits, cache policy, deadlines, and attachment URL refresh. Enforce decoded pixel/frame and byte limits before handing images or animation to the UI. Stream uploads/downloads to bounded files/sockets; do not buffer an entire large attachment in memory. Queue thumbnail work per account, prioritise visible media, deduplicate in-flight requests, and bound disk cache by account.

## Gateway implementation requirements

Connect to the discovered WebSocket URL while preserving its existing query and adding `v=1&encoding=json&compress=zstd-stream&stream=1`. Maintain one decompressor and one compressor for the entire connection, including Hello; no per-frame reset. Bound decompressed frames and queued outbound commands.

Implement the envelope `op`, optional `d`, `s`, and `t`, and all documented opcodes: Dispatch 0, Heartbeat 1, Identify 2, Presence Update 3, Voice State Update 4, reserved Voice Server Ping 5, Resume 6, Reconnect 7, Request Guild Members 8, Invalid Session 9, Hello 10, Heartbeat ACK 11, Gateway Error 12, Voice Signal 13, Lazy Request 14, Request Guild Counts 15, Request Channel Member Counts 16, and the documented forum-unread command. Never send opcode 5.

Wait for Hello and heartbeat at the server's interval with the documented initial jitter. Acknowledge a server heartbeat immediately. Advance the acknowledged sequence only after the tracker has applied the event. Heartbeat timeout, protocol close, opcode 7, network loss, and invalid session have distinct transitions. Resume with the exact session/token/sequence semantics, replay events in order, rebuild live-only subscriptions after Resumed, and Identify again only when resume is impossible. Honour session expiry, replay-buffer eviction, close codes/reasons, connection and command budgets, pending Identify, and bounded jittered reconnect backoff. Authentication failure and revoked sessions stop retries and request user action.

Identify with truthful Yapfast properties and needed capabilities, including thread support and reaction debouncing. Do not copy Discord intents or assume `d: true` Invalid Session exists; Fluxer documents `d: false`. Shard only when required and calculate `(guild_id >> 22) % shard_count` as documented. Initially Yapfast user sessions should be unsharded unless the API requires otherwise.

Model active/passive/visited guilds explicitly. Open a room by activating/subscribing with Lazy Request, requesting only visible member ranges and needed threads; close it by releasing those subscriptions. Replace guild roles/channels/expressions/voice/thread state on Guild Create/Guild Sync and process all other dispatches as ordered deltas. Reconcile counts, chunks, nonces, live-only events, ignored events, passive updates, and full resynchronisation after reconnect. Never fetch every guild member at startup.

Implement every event named in the appendix. Unknown events are retained for diagnostics without secrets and ignored safely; known malformed events produce a bounded protocol error rather than a panic. The tracker tests every event's effect and ordering, including Sessions Replace, Auth Session Change, Ready/Resumed, relationship/settings changes, guild/channel/thread state, members/moderation, message/reaction/typing/pins, calls/voice grants, and count replies.

## Voice and streams

Fluxer voice is not Discord voice. Send Gateway Voice State Update with the correct guild/channel/self-mute/self-deaf/video/connection ID; a private call has null `guild_id`. Wait for Voice Server Update and connect to its LiveKit `endpoint` using its `token`, without an extra HTTP grant request. Handle the documented room/participant naming, 600-second grant lifetime, SPEAK/STREAM permission, moderator deafen, regions, capacity, and discovery `features.voice_enabled`.

Keep MatrixRTC membership and encryption code separate. Reuse Yapfast's native LiveKit audio capture/playback, device selection, camera/screen tracks, cancellation, and memory-bounded frame pipeline behind a neutral `FluxerVoice` adapter. Refresh/replace grants and reconnect without stale tracks. Treat `e2ee_key` exactly as documented: server-provided transport encryption is not end-to-end encryption, and the UI must not claim E2EE. Refuse E2EE-required rooms until supported rather than joining without the promised protection.

Surface voice Gateway Errors instead of treating them as socket failure: permission denied, timeout, full channel, connection/camera limits, unclaimed/unverified account, E2EE required, and P2P consent required. Ask before setting `p2p: true`; P2P grants contain ICE servers rather than LiveKit endpoint/token. Implement call create/update/delete, ring/answer/decline, Voice Signal, entrance sounds, stream publication/watch, and voice-activity privacy in their respective milestones.

## Core integration map

The current upstream uses Iced, not Slint. Make these changes in small, compiling commits.

| Area | Current files and required work |
| --- | --- |
| Workspace/features | Add `crates/yapfast-fluxer` to root `Cargo.toml`; add optional dependency and `fluxer = ["dep:yapfast-fluxer", ...]` to `crates/yapfast-core/Cargo.toml`; add forwarding features to root and `crates/yapfast-iced/Cargo.toml`. Keep root default `desktop, discord` and core default `discord` unchanged. |
| Core exports | Update `crates/yapfast-core/src/lib.rs`, no-network cfgs, and version/feature reporting in `src/main.rs`. |
| Identity/routing | Add `crates/yapfast-core/src/fluxer.rs`; extend `network.rs`, `chat::{Start, Command, Event, Route, Wake}`, `Command::route`, and `chat::run`. Add `Command::Fluxer { account, command }` and account-tagged Fluxer events/snapshots. |
| Backend lifecycle | `backend.rs` remains the owner of the actor; `chat::run` starts the Fluxer supervisor for Restore and supports add/remove-account starts. Replace Matrix-only restore/login assumptions without regressing Discord-only startup. |
| Account UI state | Add `application/fluxer_accounts.rs` and per-account state to `application.rs`; model discovery, busy, MFA, SSO, captcha, offline, and removal states. Generalise single-Discord assumptions rather than indexing account zero. |
| Neutral room state | Adapt `application/{rooms,messages,compose,members,profiles,places,threads,forum,server}.rs` through account-qualified IDs and `Capabilities`, not `if Network::Discord` shortcuts. Discord-only activities/apps remain Discord-only. |
| Calls | Extend `voice::Calls`, controller routing, call details, camera/screen stream ownership, and `application/calls.rs` with an account-qualified Fluxer adapter; do not reuse Matrix membership state. |
| Iced | Add feature wiring and account/login/instance dialogs under `crates/yapfast-iced/src` (not legacy `ui/*.slint`): `account.rs`, `accounts.rs`, `app`, `client.rs`, `commands.rs`, `dialogs.rs`, friends/server/conversation views, and call views. Show origin and username in every account selector. |
| Desktop | Update `src/main.rs`, packaging/feature metadata, update/build version output, and test-launch configuration. A build without `fluxer` displays no Fluxer controls. |
| Documentation | Add `docs/fluxer/{README,authentication,gateway,voice,self-hosting}.md`, update architecture/building/README and the feature matrix in the same commits as behaviour. |
| Tests | Add crate unit/conformance tests, `testing/fake_fluxer.ts`, `scripts/test-fake-fluxer`, application multi-account tests, and Iced integration coverage following current `testing/` patterns. |

General shared commands (open/send/edit/delete/react/pins/search/read state/upload) should route by parsed room ID. Fluxer-specific commands must always carry `FluxerAccountId`. Add a typed `FluxerCommand`/`FluxerEvent` only for functionality that has no neutral abstraction; do not create a second monolithic untyped command string.

For snapshots, send an account-tagged initial snapshot followed by narrow deltas. Keep canonical state in one actor, use `Arc` for shared immutable strings/models, and make open-room work proportional to visible changes. Avoid copying a whole guild or full message history on each event.

## UI and behaviour

Settings gets a Fluxer section with Add account, official-instance shortcut, self-hosted origin field, account list, per-account status, and Remove/sign out. The login flow shows discovery errors before requesting credentials, then only fields allowed by the instance's identity/registration/SSO policy. MFA, SSO, age/date-of-birth, registration, recovery, and sudo are explicit steps, not modal dead ends.

The sidebar merges accounts using existing ordering rules while every guild/DM retains account identity. Identical guild names, snowflakes, or usernames on different instances stay separate. Include origin in tooltips, account pickers, logs, and error text. An offline account stays visible and reconnects independently; its composer indicates unavailable state instead of sending to another account.

Respect discovery-driven features and permissions before enabling message length, attachments, GIFs, voice, registration, community operations, premium, experiments, or admin controls. Unsupported options are hidden or explained. Never treat a self-hosted instance as less trusted by silently weakening TLS or privacy, and never enable cross-instance forwarding without an explicit export/send confirmation that explains the destination.

## Protocol feature milestones

Each milestone includes fake-server tests, application/UI tests where visible, documentation, and its acceptance check. Do not start the next until the current one passes its focused tests and a no-Fluxer build.

### 0. Workspace and identity skeleton

Add the empty crate, feature forwarding, `Network::Fluxer`, opaque IDs, route/event scaffolding, and feature-matrix CI. Compile all feature combinations before network code.

Acceptance: Matrix/Discord snapshots and command routing are unchanged; `--no-default-features`, Fluxer-only, Matrix+Fluxer, Discord+Fluxer, and all-network builds work.

### 1. Discovery, authentication, and multi-account lifecycle

Implement origin validation, discovery/capability models, auth/session flows, credential storage, ALTCHA, supervisor add/remove/restore, account UI, and independent errors. Use two fake origins plus an official-discovery fixture.

Acceptance: add official and two self-hosted accounts, including two accounts on one origin; restart and restore all; revoke one; deny malformed/redirecting/rebinding endpoints; no token appears in logs or snapshots.

### 2. HTTP, Gateway, and canonical state

Implement transport/rate limits, zstd Gateway, heartbeat/resume/reconnect, Ready, tracker, guild/channel/DM models, active subscriptions, and bounded snapshots.

Acceptance: fake replay/resume, invalid session, op 7, heartbeat loss, zstd fragmentation/coalescing, unknown fields/events, and independent 429/reconnect tests pass; two accounts never share state.

### 3. Core chat and people

Implement guild/channel/DM lists, history and cursors, send/edit/delete, replies/forwarding within one account, Markdown/embeds/spoilers, attachments/uploads, reactions, typing, read states/pins/search, relationships, profiles, notes, settings, notifications, and open-room member subscriptions.

Acceptance: live and restored timelines agree; message IDs from two instances cannot collide; slowmode, retries/cancellation, uploads, permissions, mention/reply rules, and rate limits have conformance tests.

### 4. Guilds and collaboration features

Implement guild/channel/category/role/permission management, members/invites/bans/timeouts/audit logs, emoji/stickers/GIFs/expressions, threads/forums/thread members, polls/votes, scheduled events, announcement following/crossposts, discovery/unfurl, reports/safety, and read/user/guild settings.

Acceptance: each operation is permission- and instance-capability-gated; destructive actions require confirmation and sudo where documented; pagination and event/HTTP reconciliation are tested.

### 5. Voice, calls, and streams

Implement LiveKit grants and adapter, microphone/devices, mute/deafen/volumes, camera/screen share, DM/group calls, regions, entrance sounds, voice activity privacy, grant refresh/reconnect, and P2P consent/signalling.

Acceptance: automated fake signalling plus real local LiveKit media tests; MatrixRTC and Discord voice regression tests still pass; no false E2EE indicator; cancellation leaves no participant/track/task behind.

### 6. Remaining protocol surfaces and explicit exclusions

Implement typed protocol coverage for applications/commands, OAuth2, connections, experiments/themes, data harvest, push registration, billing/premium/gifts, instance metadata/badges, deployment availability, webhooks, and Admin API as appropriate to credential class. User-facing commerce requires a separate security/product review before enabling purchases.

Do not expose instance setup, admin mutation, webhook execution, Stripe webhooks, or server-to-server operations through normal account UI. Keep them available only in explicitly separated typed APIs if required, and document why. Do not claim cross-instance federation, E2EE chat/voice, bot feature parity, or mobile push until the official protocol and product support exist.

Acceptance: an API coverage test compares every official RouteHeader/OpenAPI operation to implemented, intentionally server-only, or explicitly excluded status. No undocumented route is used.

## Testing and verification

Unit-test snowflake boundaries (`0`, `i64::MAX`, overflow, leading zero, JSON integer/string), nullable fields, URL normalization, discovery schemas, private-address policy, pagination, error decoding, redaction, ALTCHA expiry/retry, and every state-machine transition. Include empty arrays/strings, missing optional fields, explicit nulls, duplicate pages, out-of-order chunks, malformed JSON, oversized bodies, and unknown enum/event values.

The fake must support two independent origins, arbitrary discovered hosts/ports, user and bot credentials, MFA/SSO challenges, ALTCHA, per-bucket/global 429, zstd streaming, heartbeat and resume buffers, live events, media ranges/uploads, and voice grants. Record every request and assert account isolation and exact paths/headers. Use no real account in CI.

Application tests must prove same-user-ID/different-instance separation, same-instance/multiple-user separation, account removal, independent offline state, open-room subscription cleanup, and routing of every shared command. UI tests cover empty account list, discovery failure, login cancellation, MFA, account switcher labels, unsupported capabilities, and error recovery.

Run focused tests during implementation with the dev shell and `fast` profile, for example `nix develop path:./nix --command cargo test --profile fast -p yapfast-fluxer` and the affected core tests. Run the complete Fluxer fake suite before its last commit. Run `scripts/check --fast` once before the final commit of each piece, `scripts/check --fast --matrix` for shared Matrix code, and the existing Discord fake suite before final shared routing/voice changes. Add Fluxer-only and all-feature checks without multiplying default CI build time unnecessarily.

Measure settled memory with zero, one, and several Fluxer accounts, a large guild, open history, uploads, and a call using `docs/measurements/README.md`. Verify idle actors do not poll, member caches stay subscription-bounded, media streams to disk, and per-frame/per-event work touches only changed rows. Include measured numbers in memory-improvement commits.

## Final acceptance criteria

- `main` remains upstream without the two discarded local commits; feature work continues only on `fluxer`.
- The default build and all existing Matrix/Discord behaviour are unchanged when `fluxer` is absent.
- Official and multiple self-hosted accounts run concurrently with independent secrets, state, limits, sockets, caches, and errors.
- Every URL comes from validated discovery; TLS and redirect/SSRF protections hold for HTTP, WebSocket, media, and voice.
- Login/restore/logout, MFA/ALTCHA, chat/live updates, uploads, and independent reconnects work against the official instance and at least two differently configured self-hosted instances.
- All documented HTTP, Gateway, media, and voice operations have an explicit implementation or exclusion record; all user-exposed actions have tests and permission/capability gates.
- No false federation or E2EE claim, no unbounded buffer/cache/member fetch, no token-bearing logs, and no cross-account routing is possible.
- Full fake, core, UI, feature-matrix, Matrix/Discord regression, and memory checks pass, and current behaviour is documented.

## Appendix A: complete official HTTP operation inventory

The following is generated from the official source revision above. Route templates are exact as documented; the linked page remains authoritative for fields, permission checks, errors, and limits. Routes that use a different base are identified by their literal template. Repetition across resource pages is intentional and preserves the documentation's complete coverage.

## Appendix B: complete official documentation coverage

Every document under `fluxer_docs/src/content/docs` is listed with its top-level sections. This covers API, authentication/topics, Gateway, Media Proxy, Admin API, Voice, Self-hosting, Downloads, and legal/operator reference. It is a coverage index, not a substitute for reading a page's normative tables before implementing it.

### [admin-api/api-keys.mdx](https://docs.fluxer.com/admin-api/api-keys/)

- `GET /v1/admin/api-keys` — List Admin API keys.
- `POST /v1/admin/api-keys` — Create Admin API key.
- `GET /v1/admin/api-keys/{key_id}` — Get Admin API key.
- `PATCH /v1/admin/api-keys/{key_id}` — Update Admin API key.
- `DELETE /v1/admin/api-keys/{key_id}` — Revoke Admin API key.

### [admin-api/applications.mdx](https://docs.fluxer.com/admin-api/applications/)

- `GET /v1/admin/applications` — List applications.
- `GET /v1/admin/applications/{application_id}` — Get application.
- `PATCH /v1/admin/applications/{application_id}` — Transfer application ownership.

### [admin-api/archives.mdx](https://docs.fluxer.com/admin-api/archives/)

- `GET /v1/admin/archives` — List archives.
- `GET /v1/admin/archives/{subject_type}/{subject_id}/{archive_id}` — Get archive.
- `GET /v1/admin/archives/{subject_type}/{subject_id}/{archive_id}/download` — Get archive download link.
- `GET /v1/signed-downloads/{filename}` — Download signed file.

### [admin-api/badges.mdx](https://docs.fluxer.com/admin-api/badges/)

- `GET /v1/admin/badges` — List badges.
- `POST /v1/admin/badges` — Create badge.
- `PATCH /v1/admin/badges/{badge_id}` — Update badge.
- `DELETE /v1/admin/badges/{badge_id}` — Delete badge.
- `PATCH /v1/admin/badges/order` — Move badge.
- `PUT /v1/admin/badges/order` — Reorder badges.
- `PATCH /v1/admin/badges/settings` — Update badge settings.
- `PUT /v1/admin/badges/built-in/{kind}` — Replace built-in badge image.
- `DELETE /v1/admin/badges/built-in/{kind}` — Use built-in badge image.
- `PUT /v1/admin/badges/built-in/{kind}/hidden` — Hide built-in guild badge.
- `DELETE /v1/admin/badges/built-in/{kind}/hidden` — Show built-in guild badge.

### [admin-api/blocklists.mdx](https://docs.fluxer.com/admin-api/blocklists/)

- `GET /v1/admin/blocklists` — List blocklists.
- `GET /v1/admin/blocklists/{list_type}/entries` — List blocklist entries.
- `POST /v1/admin/blocklists/{list_type}/entries` — Add blocklist entry.
- `PUT /v1/admin/blocklists/{list_type}/entries` — Bulk add blocklist entries.
- `DELETE /v1/admin/blocklists/{list_type}/entries` — Bulk remove blocklist entries.
- `GET /v1/admin/blocklists/{list_type}/entries/{entry_value}` — Check blocklist entry.
- `PATCH /v1/admin/blocklists/{list_type}/entries/{entry_value}` — Update blocklist entry.
- `DELETE /v1/admin/blocklists/{list_type}/entries/{entry_value}` — Remove blocklist entry.
- `POST /v1/admin/users/{user_id}/avatar-block` — Block a user's current avatar.

### [admin-api/bulk-jobs.mdx](https://docs.fluxer.com/admin-api/bulk-jobs/)

- `POST /v1/admin/bulk-jobs` — Queue bulk job.

### [admin-api/discovery.mdx](https://docs.fluxer.com/admin-api/discovery/)

- `GET /v1/admin/discovery/applications` — List discovery applications.
- `PATCH /v1/admin/discovery/applications/{guild_id}` — Review discovery application.
- `GET /v1/admin/discovery/categories` — List discovery categories.
- `GET /v1/admin/discovery/categories/{category_id}/listings` — List guilds in a discovery category.
- `GET /v1/admin/discovery/listings` — List discovery listings.
- `PATCH /v1/admin/discovery/listings` — Move discovery listings to a category.
- `PATCH /v1/admin/discovery/listings/{guild_id}` — Update discovery listing.
- `DELETE /v1/admin/discovery/listings/{guild_id}` — Remove discovery listing.

### [admin-api/enforcement.mdx](https://docs.fluxer.com/admin-api/enforcement/)

- `GET /v1/admin/enforcement-decisions` — List enforcement decisions.
- `GET /v1/admin/enforcement-decisions/{decision_id}` — Get enforcement decision.
- `POST /v1/admin/enforcement-decisions/{decision_id}/notes` — Add a note to an enforcement decision.
- `POST /v1/admin/enforcement-decisions/{decision_id}/end` — End an enforcement decision.
- `POST /v1/admin/enforcement-decisions/{decision_id}/supersede` — Change the reason for an enforcement decision.

### [admin-api/gateway.mdx](https://docs.fluxer.com/admin-api/gateway/)

- `GET /v1/admin/gateway/stats` — Get Gateway node statistics.
- `GET /v1/admin/gateway/memory-stats` — Get guild memory statistics.
- `GET /v1/admin/gateway/voice-state-counts` — Get voice state counts.
- `POST /v1/admin/gateway/reloads` — Reload Gateway guilds.

### [admin-api/gift-codes.mdx](https://docs.fluxer.com/admin-api/gift-codes/)

- `POST /v1/admin/gift-codes` — Create gift codes.
- `DELETE /v1/admin/gift-codes/{code}` — Revoke a gift code.

### [admin-api/guilds.mdx](https://docs.fluxer.com/admin-api/guilds/)

- `GET /v1/admin/guilds` — List guilds.
- `GET /v1/admin/guilds/{guild_id}` — Get guild.
- `PATCH /v1/admin/guilds/{guild_id}` — Update guild.
- `DELETE /v1/admin/guilds/{guild_id}` — Delete guild.
- `GET /v1/admin/guilds/{guild_id}/members` — List guild members.
- `PUT /v1/admin/guilds/{guild_id}/members/{user_id}` — Add guild member.
- `DELETE /v1/admin/guilds/{guild_id}/members/{user_id}` — Remove guild member.
- `PUT /v1/admin/guilds/{guild_id}/bans/{user_id}` — Ban guild member.
- `DELETE /v1/admin/guilds/{guild_id}/bans/{user_id}` — Unban guild member.
- `DELETE /v1/admin/guilds/{guild_id}/roles/{role_id}/icon` — Clear guild role icon.
- `GET /v1/admin/guilds/{guild_id}/emojis` — List guild emojis.
- `GET /v1/admin/guilds/{guild_id}/stickers` — List guild stickers.
- `DELETE /v1/admin/guilds/{guild_id}/assets` — Purge guild assets.
- `GET /v1/admin/guilds/{guild_id}/audit-logs` — List guild audit logs.
- `POST /v1/admin/guilds/{guild_id}/reloads` — Reload guild.
- `POST /v1/admin/guilds/{guild_id}/shutdowns` — Shut down guild.
- `POST /v1/admin/guilds/{guild_id}/archives` — Create guild archive.

### [admin-api/index.mdx](https://docs.fluxer.com/admin-api/index/)

- `GET /v1/admin/acls` — List ACLs.
- `GET /v1/admin/audit-logs` — List audit log entries.
- `GET /v1/admin/audit-logs/{log_id}` — Get audit log entry.

### [admin-api/instance.mdx](https://docs.fluxer.com/admin-api/instance/)

- `GET /v1/admin/instance/config` — Get instance configuration.
- `PATCH /v1/admin/instance/config` — Update instance configuration.
- `POST /v1/admin/instance/config/branding-assets` — Create branding asset.
- `POST /v1/admin/instance/config/smtp-tests` — Create SMTP test.
- `POST /v1/admin/instance/registration-urls` — Create registration URL.
- `DELETE /v1/admin/instance/registration-urls/{registration_url_id}` — Revoke registration URL.
- `PATCH /v1/admin/instance/registration-urls/{registration_url_id}` — Rename registration URL.
- `GET /v1/admin/instance/pending-registrations` — List pending registrations.
- `PATCH /v1/admin/instance/pending-registrations/{user_id}` — Update pending registration.
- `GET /v1/admin/limit-config` — Get limit configuration.
- `PUT /v1/admin/limit-config` — Replace limit configuration.

### [admin-api/jobs.mdx](https://docs.fluxer.com/admin-api/jobs/)

- `GET /v1/admin/jobs` — List jobs.
- `GET /v1/admin/jobs/active` — List active jobs.
- `GET /v1/admin/jobs/{job_id}` — Get job.
- `PUT /v1/admin/jobs/{job_id}/cancellation` — Cancel job.

### [admin-api/messages.mdx](https://docs.fluxer.com/admin-api/messages/)

- `GET /v1/admin/channels/{channel_id}/messages` — List channel messages.
- `GET /v1/admin/channels/{channel_id}/messages/{message_id}` — Get message.
- `DELETE /v1/admin/channels/{channel_id}/messages/{message_id}` — Delete message.
- `GET /v1/admin/messages` — Search messages.
- `GET /v1/admin/messages/shreds/{job_id}` — Get message shred job.

### [admin-api/reports.mdx](https://docs.fluxer.com/admin-api/reports/)

- `GET /v1/admin/reports` — List reports.
- `GET /v1/admin/report-reasons` — List report reasons.
- `GET /v1/admin/reports/{report_id}` — Get report.
- `PATCH /v1/admin/reports/{report_id}` — Update report.
- `GET /v1/admin/reports/{report_id}/notes` — List report notes.
- `POST /v1/admin/reports/{report_id}/notes` — Add a note to a report.
- `POST /v1/admin/reports/{report_id}/legal-hold` — Set report legal hold.
- `DELETE /v1/admin/reports/{report_id}` — Delete report.

### [admin-api/search-indexes.mdx](https://docs.fluxer.com/admin-api/search-indexes/)

- `POST /v1/admin/search/indexes/{index_name}/refreshes` — Refresh search index.
- `GET /v1/admin/search/index-refreshes/{job_id}` — Get search index refresh.

### [admin-api/system-dms.mdx](https://docs.fluxer.com/admin-api/system-dms/)

- `POST /v1/admin/system-dms` — Create system DM broadcast.

### [admin-api/threads.mdx](https://docs.fluxer.com/admin-api/threads/)

- `GET /v1/admin/guilds/{guild_id}/threads` — List guild threads.
- `DELETE /v1/admin/channels/{channel_id}` — Delete thread.

### [admin-api/users.mdx](https://docs.fluxer.com/admin-api/users/)

- `GET /v1/admin/users` — List users.
- `GET /v1/admin/users/@me` — Get current Admin user.
- `GET /v1/admin/users/{user_id}` — Get user.
- `POST /v1/admin/users` — Create user.
- `PATCH /v1/admin/users/{user_id}/username` — Change user username.
- `PATCH /v1/admin/users/{user_id}/email` — Change user email.
- `PUT /v1/admin/users/{user_id}/email-verification` — Verify user email.
- `POST /v1/admin/users/{user_id}/verification-email` — Resend verification email.
- `POST /v1/admin/users/{user_id}/password-reset` — Send password reset.
- `POST /v1/admin/users/{user_id}/password-reset-link` — Create password reset link.
- `POST /v1/admin/users/{user_id}/sign-in-link` — Create admin sign-in link.
- `POST /v1/admin/sso/sign-in` — Exchange admin SSO ID token.
- `DELETE /v1/admin/users/{user_id}/recovery-kit` — Revoke user recovery kit.
- `PATCH /v1/admin/users/{user_id}/date-of-birth` — Change user date of birth.
- `DELETE /v1/admin/users/{user_id}/profile-fields` — Clear user profile fields.
- `PUT /v1/admin/users/{user_id}/bot-status` — Set user bot status.
- `PUT /v1/admin/users/{user_id}/system-status` — Set user system status.
- `PUT /v1/admin/users/{user_id}/acls` — Set user ACLs.
- `PUT /v1/admin/users/{user_id}/traits` — Set user traits.
- `PATCH /v1/admin/users/{user_id}/badges` — Update user badges.
- `PATCH /v1/admin/users/{user_id}/flags` — Update user flags.
- `PATCH /v1/admin/users/{user_id}/premium-flags` — Update user premium flags.
- `DELETE /v1/admin/users/{user_id}/premium` — Remove user premium.
- `PUT /v1/admin/users/{user_id}/ban` — Suspend user.
- `GET /v1/admin/users/{user_id}/network-block-candidates` — List network block candidates.
- `DELETE /v1/admin/users/{user_id}/ban` — Lift a suspension without a decision.
- `POST /v1/admin/users/{user_id}/warnings` — Warn user.
- `PUT /v1/admin/users/{user_id}/feature-limits` — Limit user features.
- `PUT /v1/admin/users/{user_id}/deletion` — Schedule user deletion.
- `DELETE /v1/admin/users/{user_id}/deletion` — Cancel user deletion.
- `GET /v1/admin/users/{user_id}/guilds` — List user guilds.
- `GET /v1/admin/users/{user_id}/sso-identities` — List user SSO identities.
- `GET /v1/admin/sso-identities` — Look up an SSO identity.
- `PUT /v1/admin/users/{user_id}/sso-identities` — Bind an SSO subject to a user.
- `DELETE /v1/admin/users/{user_id}/sso-identities` — Release the SSO subjects of a user.
- `POST /v1/admin/sso-identities/migrate` — Move SSO subjects to the provider in use.
- `GET /v1/admin/users/{user_id}/dm-channels` — List user direct message channels.
- `GET /v1/admin/users/{user_id}/applications` — List user applications.
- `GET /v1/admin/users/{user_id}/relationships` — List user relationships.
- `DELETE /v1/admin/users/{user_id}/relationships` — Clear user relationships.
- `DELETE /v1/admin/users/{user_id}/relationships/{target_user_id}` — Remove user relationship.
- `GET /v1/admin/users/{user_id}/sessions` — List user sessions.
- `GET /v1/admin/app-sessions` — List app sessions.
- `DELETE /v1/admin/users/{user_id}/sessions` — Terminate user sessions.
- `GET /v1/admin/users/{user_id}/webauthn-credentials` — List user WebAuthn credentials.
- `DELETE /v1/admin/users/{user_id}/webauthn-credentials/{credential_id}` — Delete user WebAuthn credential.
- `DELETE /v1/admin/users/{user_id}/mfa` — Disable user MFA.
- `DELETE /v1/admin/users/{user_id}/messages` — Delete all user messages.
- `POST /v1/admin/users/{user_id}/message-shreds/preview` — Preview user message shred.
- `POST /v1/admin/users/{user_id}/message-shreds` — Shred user messages.
- `DELETE /v1/admin/users/{user_id}/message-deletion` — Cancel scheduled message deletion.
- `POST /v1/admin/users/{user_id}/archives` — Create user archive.
- `GET /v1/admin/users/{user_id}/change-log` — List user change log.

### [admin-api/voice.mdx](https://docs.fluxer.com/admin-api/voice/)

- `GET /v1/admin/voice/regions` — List voice regions.
- `GET /v1/admin/voice/regions/{region_id}` — Get voice region.
- `POST /v1/admin/voice/regions` — Create voice region.
- `PATCH /v1/admin/voice/regions/{region_id}` — Update voice region.
- `DELETE /v1/admin/voice/regions/{region_id}` — Delete voice region.
- `GET /v1/admin/voice/regions/{region_id}/servers` — List voice servers.
- `GET /v1/admin/voice/regions/{region_id}/servers/{server_id}` — Get voice server.
- `POST /v1/admin/voice/regions/{region_id}/servers` — Create voice server.
- `PATCH /v1/admin/voice/regions/{region_id}/servers/{server_id}` — Update voice server.
- `DELETE /v1/admin/voice/regions/{region_id}/servers/{server_id}` — Delete voice server.
- `POST /v1/admin/voice/regions/{region_id}/servers/{server_id}/test-token` — Create voice server test token.
- `POST /v1/admin/voice/join-tokens` — Create voice join token.
- `GET /v1/admin/voice/join-tokens` — List voice join tokens.
- `DELETE /v1/admin/voice/join-tokens/{token_id}` — Revoke voice join token.
- `POST /v1/voice/join/preview` — Preview a voice join.
- `POST /v1/voice/join` — Join a voice server.
- `GET /v1/voice/node` — Get voice node.
- `PATCH /v1/voice/node` — Update voice node.
- `DELETE /v1/voice/node` — Delete voice node.

### [http-api/applications.mdx](https://docs.fluxer.com/http-api/applications/)

- `GET /v1/users/@me/applications` — List owned applications.
- `GET /v1/oauth2/applications/@me` — Get current application.
- `GET /v1/applications/@me` — Get bot application.
- `GET /v1/oauth2/applications/{id}/public` — Get public application.
- `POST /v1/oauth2/applications` — Create application.
- `GET /v1/oauth2/applications/{id}` — Get application.
- `PATCH /v1/oauth2/applications/{id}` — Update application.
- `PATCH /v1/oauth2/applications/{id}/bot` — Update bot profile.
- `POST /v1/oauth2/applications/{id}/bot/reset-token` — Reset bot token.
- `POST /v1/oauth2/applications/{id}/client-secret/reset` — Reset client secret.
- `DELETE /v1/oauth2/applications/{id}` — Delete application.

### [http-api/authentication.mdx](https://docs.fluxer.com/http-api/authentication/)

- `GET /v1/auth/sso/status` — Get SSO status.
- `POST /v1/auth/sso/start` — Start SSO.
- `POST /v1/auth/sso/complete` — Complete SSO.
- `POST /v1/users/@me/sso/link/start` — Start connecting SSO.
- `DELETE /v1/users/@me/sso` — Disconnect SSO.
- `POST /v1/auth/register` — Register an account.
- `POST /v1/auth/identify` — Identify an account.
- `POST /v1/auth/email-code/send` — Send an email code.
- `POST /v1/auth/email-code/verify` — Verify an email code.
- `GET /v1/auth/register/handoff/challenge` — Get the website sign-up challenge.
- `POST /v1/auth/register/handoff` — Start an account for the website.
- `POST /v1/auth/register/handoff/redeem` — Create a website account.
- `POST /v1/auth/login` — Log in with a password.
- `POST /v1/auth/login/mfa/totp` — Complete login with TOTP.
- `POST /v1/auth/login/mfa/webauthn/authentication-options` — Get WebAuthn MFA options.
- `POST /v1/auth/login/mfa/webauthn` — Complete login with WebAuthn MFA.
- `POST /v1/auth/webauthn/authentication-options` — Get discoverable WebAuthn options.
- `POST /v1/auth/webauthn/authenticate` — Authenticate with WebAuthn.
- `POST /v1/auth/logout` — Log out.
- `POST /v1/auth/verify` — Verify an email address.
- `POST /v1/auth/verify/resend` — Resend email verification.
- `POST /v1/auth/forgot` — Request password recovery.
- `GET /v1/auth/reset/{token}` — Validate a password reset token.
- `POST /v1/auth/reset` — Reset a password.
- `POST /v1/auth/recover` — Recover an account.
- `POST /v1/auth/email-revert` — Revert an email change.
- `GET /v1/auth/sessions` — List authentication sessions.
- `POST /v1/auth/sessions/logout` — Terminate authentication sessions.
- `POST /v1/auth/authorize-ip` — Authorise an IP address.
- `POST /v1/auth/sign-in-link` — Redeem a sign-in link.
- `POST /v1/auth/ip-authorization/resend` — Resend IP authorisation.
- `GET /v1/auth/ip-authorization/poll` — Poll IP authorisation.
- `POST /v1/auth/username-suggestions` — Get username suggestions.
- `GET /v1/auth/username-availability` — Check username availability.
- `POST /v1/auth/handoff/initiate` — Initiate desktop handoff.
- `GET /v1/auth/handoff/{code}/info` — Get desktop handoff information.
- `POST /v1/auth/handoff/complete` — Complete desktop handoff.
- `POST /v1/auth/handoff/{code}/deny` — Deny a desktop handoff.
- `GET /v1/auth/handoff/{code}/status` — Get desktop handoff status.
- `POST /v1/auth/handoff/{code}/status` — Get desktop handoff status with the poll secret.
- `DELETE /v1/auth/handoff/{code}` — Cancel a desktop handoff.
- `POST /v1/auth/origin-handoff` — Create origin handoff.
- `POST /v1/auth/origin-handoff/redeem` — Redeem origin handoff.

### [http-api/billing.mdx](https://docs.fluxer.com/http-api/billing/)

- `POST /v1/stripe/checkout/subscription` — Create subscription checkout.
- `POST /v1/stripe/checkout/gift` — Create gift checkout.
- `POST /v1/stripe/webhook` — Receive Stripe webhook.

### [http-api/calls.mdx](https://docs.fluxer.com/http-api/calls/)

- `GET /v1/channels/{channel_id}/call` — Get call eligibility.
- `PATCH /v1/channels/{channel_id}/call` — Modify call region.
- `POST /v1/channels/{channel_id}/call/ring` — Ring call recipients.
- `POST /v1/channels/{channel_id}/call/stop-ringing` — Stop ringing call recipients.
- `POST /v1/channels/{channel_id}/call/end` — End call session.

### [http-api/channels.mdx](https://docs.fluxer.com/http-api/channels/)

- `GET /v1/channels/{channel_id}` — Get channel.
- `GET /v1/channels/{channel_id}/slowmode` — Get channel slowmode state.
- `GET /v1/channels/{channel_id}/rtc-regions` — List RTC regions.
- `PATCH /v1/channels/{channel_id}` — Modify channel.
- `DELETE /v1/channels/{channel_id}` — Delete or leave channel.
- `PUT /v1/channels/{channel_id}/recipients/{user_id}` — Add group direct message recipient.
- `DELETE /v1/channels/{channel_id}/recipients/{user_id}` — Remove group direct message recipient.
- `PUT /v1/channels/{channel_id}/permissions/{overwrite_id}` — Set channel permission overwrite.
- `DELETE /v1/channels/{channel_id}/permissions/{overwrite_id}` — Delete channel permission overwrite.
- `POST /v1/channels/{channel_id}/followers` — Follow announcement channel.
- `GET /v1/channels/{channel_id}/follower-stats` — Get channel follower stats.

### [http-api/connections.mdx](https://docs.fluxer.com/http-api/connections/)

- `GET /v1/users/@me/connections` — List connections.
- `POST /v1/users/@me/connections` — Initiate connection.
- `POST /v1/users/@me/connections/verify` — Verify and create connection.
- `PATCH /v1/users/@me/connections/{type}/{connection_id}` — Update connection.
- `DELETE /v1/users/@me/connections/{type}/{connection_id}` — Delete connection.
- `PATCH /v1/users/@me/connections/reorder` — Reorder connections.
- `POST /v1/users/@me/connections/bluesky/authorize` — Start Bluesky authorisation.
- `POST /v1/users/@me/connections/oauth/{provider_id}/authorize` — Start provider authorisation.
- `GET /connections/bluesky/client-metadata.json` — Get Bluesky client metadata.
- `GET /connections/bluesky/jwks.json` — Get Bluesky JWKS.

### [http-api/discovery.mdx](https://docs.fluxer.com/http-api/discovery/)

- `GET /v1/discovery/guilds` — Search discovery guilds.
- `GET /v1/discovery/categories` — List discovery categories.
- `GET /v1/discovery/guilds/{guild_id}/channels/{channel_id}` — Preview discovery channel.
- `POST /v1/discovery/guilds/{guild_id}/visit` — Visit discovery guild.
- `POST /v1/discovery/guilds/{guild_id}/join` — Join discovery guild.
- `POST /v1/guilds/{guild_id}/discovery` — Apply for discovery.
- `PATCH /v1/guilds/{guild_id}/discovery` — Edit discovery application.
- `DELETE /v1/guilds/{guild_id}/discovery` — Withdraw discovery application.
- `GET /v1/guilds/{guild_id}/discovery` — Get discovery status.

### [http-api/entrance-sounds.mdx](https://docs.fluxer.com/http-api/entrance-sounds/)

- `GET /v1/users/@me/entrance-sounds` — List entrance sounds.
- `POST /v1/users/@me/entrance-sounds` — Upload entrance sound.
- `PATCH /v1/users/@me/entrance-sounds/{sound_id}` — Rename entrance sound.
- `DELETE /v1/users/@me/entrance-sounds/{sound_id}` — Delete entrance sound.
- `PUT /v1/users/@me/entrance-sound-selections` — Set entrance sound selection.
- `POST /v1/voice/channels/{channel_id}/entrance-sound` — Play entrance sound.

### [http-api/experiments.mdx](https://docs.fluxer.com/http-api/experiments/)

- `GET /v1/experiments` — Get experiment assignments.

### [http-api/expressions.mdx](https://docs.fluxer.com/http-api/expressions/)

- `GET /v1/emojis/{emoji_id}/metadata` — Get emoji metadata.
- `GET /v1/stickers/{sticker_id}/metadata` — Get sticker metadata.
- `GET /v1/emojis/{emoji_id}/source` — Get emoji source guild.
- `GET /v1/stickers/{sticker_id}/source` — Get sticker source guild.

### [http-api/forums.mdx](https://docs.fluxer.com/http-api/forums/)

- `POST /v1/channels/{channel_id}/tags` — Create forum tag.
- `PUT /v1/channels/{channel_id}/tags/{tag_id}` — Modify forum tag.
- `DELETE /v1/channels/{channel_id}/tags/{tag_id}` — Delete forum tag.
- `POST /v1/channels/{channel_id}/post-data` — Get forum post data.

### [http-api/gateway.mdx](https://docs.fluxer.com/http-api/gateway/)

- `GET /v1/gateway/bot` — Get Gateway information.

### [http-api/gifs.mdx](https://docs.fluxer.com/http-api/gifs/)

- `GET /v1/gifs/search` — Search GIFs.
- `GET /v1/gifs/featured` — Get featured GIFs.
- `GET /v1/gifs/trending` — Get trending GIFs.
- `GET /v1/gifs/suggest` — Get GIF search suggestions.
- `POST /v1/gifs/register-share` — Register a GIF share.

### [http-api/gifts.mdx](https://docs.fluxer.com/http-api/gifts/)

- `GET /v1/gifts/{code}` — Get gift.
- `POST /v1/gifts/{code}/redeem` — Redeem gift.

### [http-api/guild-audit-logs.mdx](https://docs.fluxer.com/http-api/guild-audit-logs/)

- `GET /v1/guilds/{guild_id}/audit-logs` — List guild audit logs.

### [http-api/guild-channels.mdx](https://docs.fluxer.com/http-api/guild-channels/)

- `GET /v1/guilds/{guild_id}/channels` — List guild channels.
- `POST /v1/guilds/{guild_id}/channels` — Create guild channel.
- `PATCH /v1/guilds/{guild_id}/channels` — Modify guild channel positions.

### [http-api/guild-emojis.mdx](https://docs.fluxer.com/http-api/guild-emojis/)

- `GET /v1/guilds/{guild_id}/emojis` — List guild emojis.
- `POST /v1/guilds/{guild_id}/emojis` — Create guild emoji.
- `POST /v1/guilds/{guild_id}/emojis/bulk` — Bulk create guild emojis.
- `POST /v1/guilds/{guild_id}/emojis/clone` — Clone guild emoji.
- `PATCH /v1/guilds/{guild_id}/emojis/{emoji_id}` — Modify guild emoji.
- `DELETE /v1/guilds/{guild_id}/emojis/{emoji_id}` — Delete guild emoji.

### [http-api/guild-member-search.mdx](https://docs.fluxer.com/http-api/guild-member-search/)

- `POST /v1/guilds/{guild_id}/members-search` — Search guild members.

### [http-api/guild-members.mdx](https://docs.fluxer.com/http-api/guild-members/)

- `GET /v1/guilds/{guild_id}/members` — List guild members.
- `GET /v1/guilds/{guild_id}/members/@me` — Get current guild member.
- `GET /v1/guilds/{guild_id}/members/{user_id}` — Get guild member.
- `PATCH /v1/guilds/{guild_id}/members/@me` — Modify current guild member.
- `PATCH /v1/guilds/{guild_id}/members/{user_id}` — Modify guild member.
- `DELETE /v1/guilds/{guild_id}/members/{user_id}` — Remove guild member.
- `POST /v1/guilds/{guild_id}/transfer-ownership` — Transfer guild ownership.
- `PUT /v1/guilds/{guild_id}/members/{user_id}/roles/{role_id}` — Add guild member role.
- `DELETE /v1/guilds/{guild_id}/members/{user_id}/roles/{role_id}` — Remove guild member role.

### [http-api/guild-moderation.mdx](https://docs.fluxer.com/http-api/guild-moderation/)

- `GET /v1/guilds/{guild_id}/bans` — List guild bans.
- `GET /v1/guilds/{guild_id}/bans/{user_id}` — Get guild ban.
- `PUT /v1/guilds/{guild_id}/bans/{user_id}` — Create or replace guild ban.
- `DELETE /v1/guilds/{guild_id}/bans/{user_id}` — Remove guild ban.

### [http-api/guild-stickers.mdx](https://docs.fluxer.com/http-api/guild-stickers/)

- `GET /v1/guilds/{guild_id}/stickers` — List guild stickers.
- `POST /v1/guilds/{guild_id}/stickers` — Create guild sticker.
- `POST /v1/guilds/{guild_id}/stickers/bulk` — Bulk create guild stickers.
- `POST /v1/guilds/{guild_id}/stickers/clone` — Clone guild sticker.
- `PATCH /v1/guilds/{guild_id}/stickers/{sticker_id}` — Modify guild sticker.
- `DELETE /v1/guilds/{guild_id}/stickers/{sticker_id}` — Delete guild sticker.

### [http-api/guilds.mdx](https://docs.fluxer.com/http-api/guilds/)

- `POST /v1/guilds` — Create guild.
- `GET /v1/users/@me/guilds` — List current user guilds.
- `GET /v1/guilds/{guild_id}` — Get guild.
- `PATCH /v1/guilds/{guild_id}` — Modify guild.
- `POST /v1/guilds/{guild_id}/delete` — Delete guild.
- `DELETE /v1/users/@me/guilds/{guild_id}` — Leave guild.
- `POST /v1/users/@me/guilds/{guild_id}/messages/bulk-delete-mine` — Bulk delete current user's guild messages.
- `GET /v1/guilds/{guild_id}/vanity-url` — Get guild custom invite URL.
- `PATCH /v1/guilds/{guild_id}/vanity-url` — Modify guild custom invite URL.
- `GET /v1/users/@me/guild-visits` — List guild visits.
- `DELETE /v1/users/@me/guild-visits/{guild_id}` — Stop visiting guild.
- `POST /v1/users/@me/guild-visits/{guild_id}/join` — Join visited guild.

### [http-api/instance.mdx](https://docs.fluxer.com/http-api/instance/)

- `GET /.well-known/fluxer` — Get instance discovery.
- `GET /v1/instance/badges` — List guild badges.
- `GET /v1/ip` — Get client geolocation.
- `POST /v1/instance/setup/token-checks` — Check the setup token.
- `PUT /v1/instance/setup/account-identity` — Set the setup sign-in method.
- `GET /v1/openapi.json` — Get OpenAPI document.

### [http-api/invites.mdx](https://docs.fluxer.com/http-api/invites/)

- `GET /v1/invites/{invite_code}` — Get invite.
- `POST /v1/invites/{invite_code}` — Accept invite.
- `POST /v1/invites/{invite_code}/visit` — Visit invite guild.
- `DELETE /v1/invites/{invite_code}` — Delete invite.
- `POST /v1/channels/{channel_id}/invites` — Create channel invite.
- `GET /v1/channels/{channel_id}/invites` — List channel invites.
- `GET /v1/guilds/{guild_id}/invites` — List guild invites.

### [http-api/memes.mdx](https://docs.fluxer.com/http-api/memes/)

- `GET /v1/users/@me/memes` — List memes.
- `POST /v1/users/@me/memes` — Save meme from URL.
- `POST /v1/channels/{channel_id}/messages/{message_id}/memes` — Save meme from message.
- `GET /v1/users/@me/memes/{meme_id}` — Get meme.
- `PATCH /v1/users/@me/memes/{meme_id}` — Modify meme.
- `DELETE /v1/users/@me/memes/{meme_id}` — Delete meme.
- `POST /v1/users/@me/favorite-gifs/resolve` — Resolve GIF URLs.

### [http-api/messages.mdx](https://docs.fluxer.com/http-api/messages/)

- `GET /v1/channels/{channel_id}/messages` — List channel messages.
- `POST /v1/channels/messages/bulk` — List messages from multiple channels.
- `GET /v1/channels/{channel_id}/messages/{message_id}` — Get message.
- `POST /v1/channels/{channel_id}/attachments` — Request attachment upload URLs.
- `POST /v1/channels/{channel_id}/attachments/complete` — Complete attachment upload.
- `POST /v1/attachments/refresh-urls` — Refresh attachment URLs.
- `GET /v1/channels/{channel_id}/attachments/{attachment_id}/{filename}` — Get attachment file.
- `POST /v1/users/@me/attachment-token` — Create attachment token.
- `POST /v1/channels/{channel_id}/messages` — Create message.
- `PATCH /v1/channels/{channel_id}/messages/{message_id}` — Modify message.
- `POST /v1/channels/{channel_id}/messages/{message_id}/crosspost` — Crosspost message.
- `GET /v1/channels/{channel_id}/messages/{message_id}/crosspost-source` — Get message crosspost source.
- `DELETE /v1/channels/{channel_id}/messages/ack` — Clear channel read state.
- `DELETE /v1/channels/{channel_id}/messages/{message_id}` — Delete message.
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/attachments/{attachment_id}` — Delete message attachment.
- `POST /v1/channels/{channel_id}/messages/bulk-delete` — Bulk delete messages.
- `POST /v1/channels/{channel_id}/messages/purge` — Purge personal notes.
- `POST /v1/channels/{channel_id}/messages/bulk-delete-mine` — Bulk delete own messages.
- `GET /v1/channels/{channel_id}/messages/pins` — List pinned messages.
- `PUT /v1/channels/{channel_id}/pins/{message_id}` — Pin message.
- `DELETE /v1/channels/{channel_id}/pins/{message_id}` — Unpin message.
- `POST /v1/channels/{channel_id}/pins/ack` — Acknowledge pins.
- `GET /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}` — List reaction users unpaged.
- `GET /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/users` — List reaction users.
- `PUT /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/@me` — Add own reaction.
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/@me` — Remove own reaction.
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/{target_id}` — Remove another user's reaction.
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions/{emoji}` — Remove all reactions for emoji.
- `DELETE /v1/channels/{channel_id}/messages/{message_id}/reactions` — Remove all reactions.
- `POST /v1/channels/{channel_id}/typing` — Indicate typing.
- `POST /v1/channels/{channel_id}/messages/{message_id}/ack` — Acknowledge message.

### [http-api/oauth2.mdx](https://docs.fluxer.com/http-api/oauth2/)

- `GET /v1/oauth2/authorize` — Authorise application.
- `POST /v1/oauth2/authorize/consent` — Grant OAuth2 consent.
- `POST /v1/oauth2/token` — Exchange OAuth2 token.
- `GET /v1/oauth2/userinfo` — Get OAuth2 user information.
- `POST /v1/oauth2/introspect` — Introspect OAuth2 token.
- `POST /v1/oauth2/token/revoke` — Revoke OAuth2 token.
- `GET /v1/oauth2/@me` — Get current OAuth2 authorisation.
- `GET /v1/oauth2/@me/authorizations` — List OAuth2 authorisations.
- `DELETE /v1/oauth2/@me/authorizations/{application_id}` — Revoke OAuth2 authorisation.
- `POST /v1/oauth2/@me/authorizations/revoke` — Bulk revoke OAuth2 authorisations.

### [http-api/peer-to-peer-voice.mdx](https://docs.fluxer.com/http-api/peer-to-peer-voice/)

- `POST /v1/voice/p2p/connection-reports` — Report connection outcomes.

### [http-api/permissions.mdx](https://docs.fluxer.com/http-api/permissions/)

- `GET /v1/guilds/{guild_id}/roles` — List guild roles.
- `POST /v1/guilds/{guild_id}/roles` — Create guild role.
- `PATCH /v1/guilds/{guild_id}/roles/{role_id}` — Modify guild role.
- `PATCH /v1/guilds/{guild_id}/roles` — Modify guild role positions.
- `PATCH /v1/guilds/{guild_id}/roles/hoist-positions` — Modify role hoist positions.
- `DELETE /v1/guilds/{guild_id}/roles/hoist-positions` — Reset role hoist positions.
- `DELETE /v1/guilds/{guild_id}/roles/{role_id}` — Delete guild role.

### [http-api/premium.mdx](https://docs.fluxer.com/http-api/premium/)

- `GET /v1/premium/price-ids` — Get price IDs.
- `GET /v1/premium/state` — Get premium state.
- `GET /v1/premium/current-subscription-price` — Get current subscription price.
- `PATCH /v1/premium/perks-disabled` — Set premium perks disabled.
- `POST /v1/premium/customer-portal` — Create customer portal.
- `POST /v1/premium/grace/end` — End premium grace period.
- `POST /v1/premium/cancel-subscription` — Cancel subscription.
- `POST /v1/premium/reactivate-subscription` — Reactivate subscription.
- `POST /v1/premium/change-subscription` — Change subscription billing cycle.
- `POST /v1/premium/cancel-pending-subscription-change` — Cancel pending subscription change.

### [http-api/read-states.mdx](https://docs.fluxer.com/http-api/read-states/)

- `POST /v1/read-states/ack` — Acknowledge read states.
- `POST /v1/read-states/ack-bulk` — Mark channels as read.

### [http-api/reports.mdx](https://docs.fluxer.com/http-api/reports/)

- `GET /v1/reports/flows/{target_type}` — Get report flow.
- `POST /v1/reports/flows/message/submissions` — Submit message report flow.
- `POST /v1/reports/flows/user/submissions` — Submit user report flow.
- `POST /v1/reports/flows/guild/submissions` — Submit community report flow.
- `POST /v1/reports/dsa/email/send` — Send DSA report email.
- `POST /v1/reports/dsa/email/verify` — Verify DSA report email.
- `POST /v1/reports/dsa` — Create DSA report.

### [http-api/search.mdx](https://docs.fluxer.com/http-api/search/)

- `POST /v1/search/messages` — Search messages.

### [http-api/streams.mdx](https://docs.fluxer.com/http-api/streams/)

- `PATCH /v1/streams/{stream_key}/stream` — Modify stream region.
- `GET /v1/streams/{stream_key}/preview` — Get stream preview.
- `POST /v1/streams/{stream_key}/preview` — Upload stream preview.
- `POST /v1/streams/{stream_key}/preview/upload-url` — Create stream preview upload URL.
- `DELETE /v1/streams/{stream_key}/preview` — Delete stream preview.

### [http-api/themes.mdx](https://docs.fluxer.com/http-api/themes/)

- `POST /v1/users/@me/themes` — Create theme.

### [http-api/thread-members.mdx](https://docs.fluxer.com/http-api/thread-members/)

- `PUT /v1/channels/{channel_id}/thread-members/@me` — Join thread.
- `PUT /v1/channels/{channel_id}/thread-members/{user_id}` — Add thread member.
- `DELETE /v1/channels/{channel_id}/thread-members/@me` — Leave thread.
- `DELETE /v1/channels/{channel_id}/thread-members/{user_id}` — Remove thread member.
- `GET /v1/channels/{channel_id}/thread-members/{user_id}` — Get thread member.
- `GET /v1/channels/{channel_id}/thread-members` — List thread members.
- `PATCH /v1/channels/{channel_id}/thread-members/@me/settings` — Modify thread member settings.

### [http-api/threads.mdx](https://docs.fluxer.com/http-api/threads/)

- `POST /v1/channels/{channel_id}/messages/{message_id}/threads` — Start thread from message.
- `POST /v1/channels/{channel_id}/threads` — Start thread.
- `GET /v1/guilds/{guild_id}/threads/active` — List active guild threads.
- `GET /v1/channels/{channel_id}/threads/archived/public` — List public archived threads.
- `GET /v1/channels/{channel_id}/threads/archived/private` — List private archived threads.
- `GET /v1/channels/{channel_id}/users/@me/threads/archived/private` — List joined private archived threads.
- `GET /v1/channels/{channel_id}/threads/search` — Search threads.

### [http-api/unfurl.mdx](https://docs.fluxer.com/http-api/unfurl/)

- `POST /v1/unfurl` — Resolve URL embeds.
- `GET /activitypub/actor` — Get the ActivityPub actor.
- `GET /activitypub/actor/outbox` — Get the ActivityPub outbox.
- `POST /activitypub/actor/inbox` — Post to the ActivityPub inbox.
- `GET /.well-known/webfinger` — Look up the actor with WebFinger.

### [http-api/users/content.mdx](https://docs.fluxer.com/http-api/users/content/)

- `GET /v1/users/@me/mentions` — List recent mentions.
- `POST /v1/users/@me/mentions/read` — Mark recent mentions read.
- `DELETE /v1/users/@me/mentions/{message_id}` — Delete recent mention.
- `GET /v1/users/@me/saved-messages` — List saved messages.
- `POST /v1/users/@me/saved-messages` — Save message.
- `DELETE /v1/users/@me/saved-messages/{message_id}` — Unsave message.
- `POST /v1/users/@me/messages/bulk-delete-mine` — Delete current user's messages.
- `POST /v1/users/@me/messages/delete` — Request bulk message deletion.
- `DELETE /v1/users/@me/messages/delete` — Cancel bulk message deletion.

### [http-api/users/current-user.mdx](https://docs.fluxer.com/http-api/users/current-user/)

- `GET /v1/users/@me` — Get current user.
- `PATCH /v1/users/@me` — Modify current user.
- `PUT /v1/users/@me/date-of-birth` — Set date of birth.
- `POST /v1/users/@me/claim` — Claim an account.
- `POST /v1/users/@me/email-verification/send` — Send an email confirmation code.
- `POST /v1/users/@me/email-verification/confirm` — Confirm the email address.
- `DELETE /v1/users/@me/authorized-ips` — Forget authorised IPs.
- `POST /v1/users/@me/disable` — Disable current account.
- `POST /v1/users/@me/delete` — Schedule current account deletion.
- `POST /v1/users/@me/terms-acceptance` — Accept current policies.
- `POST /v1/users/@me/profile-badges/preview` — Preview profile badges.
- `POST /v1/users/@me/premium/reset` — Reset current premium state.

### [http-api/users/data-harvest.mdx](https://docs.fluxer.com/http-api/users/data-harvest/)

- `POST /v1/users/@me/harvest` — Request data export.
- `POST /v1/users/@me/harvest/filtered` — Request filtered data export.
- `GET /v1/users/@me/harvest/latest` — Get latest data export.
- `GET /v1/users/@me/harvest/{harvest_id}` — Get data export status.
- `GET /v1/users/@me/harvest/{harvest_id}/download` — Get data export download URL.
- `GET /v1/harvest-downloads/{harvest_id}` — Download data export archive.

### [http-api/users/email-and-password.mdx](https://docs.fluxer.com/http-api/users/email-and-password/)

- `POST /v1/users/@me/email-change/start` — Start email change.
- `POST /v1/users/@me/email-change/resend-original` — Resend original email code.
- `POST /v1/users/@me/email-change/verify-original` — Verify original email.
- `POST /v1/users/@me/email-change/request-new` — Request new email.
- `POST /v1/users/@me/email-change/resend-new` — Resend new email code.
- `POST /v1/users/@me/email-change/verify-new` — Verify new email.
- `POST /v1/users/@me/email-change/apply` — Apply email change.
- `POST /v1/users/@me/email-change/bounced/request-new` — Request replacement email for bounced address.
- `POST /v1/users/@me/email-change/bounced/resend-new` — Resend replacement email code.
- `POST /v1/users/@me/email-change/bounced/verify-new` — Verify replacement email for bounced address.
- `POST /v1/users/@me/password-change/start` — Start password change.
- `POST /v1/users/@me/password-change/resend` — Resend password change code.
- `POST /v1/users/@me/password-change/verify` — Verify password change code.
- `POST /v1/users/@me/password-change/complete` — Complete password change.
- `POST /v1/users/@me/password` — Set a new password.
- `GET /v1/users/@me/recovery-kit` — Get recovery kit status.
- `POST /v1/users/@me/recovery-kit` — Create a recovery kit.

### [http-api/users/gifts.mdx](https://docs.fluxer.com/http-api/users/gifts/)

- `GET /v1/users/@me/gifts` — List current user gifts.

### [http-api/users/mfa.mdx](https://docs.fluxer.com/http-api/users/mfa/)

- `POST /v1/users/@me/mfa/totp/enable` — Enable TOTP MFA.
- `POST /v1/users/@me/mfa/totp/disable` — Disable TOTP MFA.
- `POST /v1/users/@me/mfa/backup-codes` — List MFA backup codes.
- `POST /v1/users/@me/mfa/backup-codes/challenge` — Start MFA backup codes challenge.
- `POST /v1/users/@me/mfa/backup-codes/challenge/resend` — Resend MFA backup codes challenge code.
- `POST /v1/users/@me/mfa/backup-codes/challenge/verify` — Verify MFA backup codes challenge code.
- `POST /v1/users/@me/mfa/backup-codes/challenge/regenerate` — Regenerate MFA backup codes.
- `GET /v1/users/@me/mfa/webauthn/credentials` — List WebAuthn credentials.
- `POST /v1/users/@me/mfa/webauthn/credentials/registration-options` — Create WebAuthn registration options.
- `POST /v1/users/@me/mfa/webauthn/credentials` — Register WebAuthn credential.
- `PATCH /v1/users/@me/mfa/webauthn/credentials/{credential_id}` — Rename WebAuthn credential.
- `DELETE /v1/users/@me/mfa/webauthn/credentials/{credential_id}` — Delete WebAuthn credential.
- `PUT /v1/users/@me/mfa/webauthn/two-factor` — Set WebAuthn two-factor authentication.
- `GET /v1/users/@me/sudo/mfa-methods` — Get sudo MFA methods.
- `POST /v1/users/@me/sudo/email-code` — Send a sudo email code.
- `POST /v1/users/@me/sudo/webauthn/authentication-options` — Create sudo WebAuthn authentication options.

### [http-api/users/notes.mdx](https://docs.fluxer.com/http-api/users/notes/)

- `GET /v1/users/@me/notes` — List user notes.
- `GET /v1/users/@me/notes/{target_id}` — Get user note.
- `PUT /v1/users/@me/notes/{target_id}` — Set user note.

### [http-api/users/private-channels.mdx](https://docs.fluxer.com/http-api/users/private-channels/)

- `GET /v1/users/@me/channels` — List private channels.
- `POST /v1/users/@me/channels` — Create private channel.
- `POST /v1/users/@me/preload-messages` — Preload private channel messages.
- `POST /v1/users/@me/channels/messages/preload` — Preload private channel messages by alias.
- `PUT /v1/users/@me/channels/{channel_id}/pin` — Pin private channel.
- `DELETE /v1/users/@me/channels/{channel_id}/pin` — Unpin private channel.

### [http-api/users/push-notifications.mdx](https://docs.fluxer.com/http-api/users/push-notifications/)

- `POST /v1/users/@me/mobile-devices` — Register mobile push device.
- `POST /v1/users/@me/mobile-devices/unregister` — Unregister mobile push device.
- `GET /v1/users/@me/mobile-devices` — List mobile push devices.
- `DELETE /v1/users/@me/mobile-devices/{device_id}` — Delete mobile push device.
- `POST /v1/users/@me/push/subscribe` — Subscribe to push notifications.
- `POST /v1/users/@me/push/rotate` — Rotate a push subscription.
- `GET /v1/users/@me/push/subscriptions` — List push subscriptions.
- `DELETE /v1/users/@me/push/subscriptions/{subscription_id}` — Unsubscribe from push notifications.

### [http-api/users/relationships.mdx](https://docs.fluxer.com/http-api/users/relationships/)

- `GET /v1/users/@me/relationships` — List relationships.
- `POST /v1/users/@me/relationships` — Send friend request by tag.
- `POST /v1/users/@me/relationships/{user_id}` — Send friend request by user ID.
- `PUT /v1/users/@me/relationships/{user_id}` — Accept request or block user.
- `DELETE /v1/users/@me/relationships/{user_id}` — Remove relationship.
- `PATCH /v1/users/@me/relationships/{user_id}` — Modify relationship nickname.
- `POST /v1/users/@me/relationships/bulk-ignore` — Ignore pending requests in bulk.

### [http-api/users/settings.mdx](https://docs.fluxer.com/http-api/users/settings/)

- `GET /v1/users/@me/settings` — Get current user settings.
- `PATCH /v1/users/@me/settings` — Modify current user settings.
- `PUT /v1/users/@me/settings/voice-activity-sharing` — Modify voice activity sharing.
- `PATCH /v1/users/@me/guilds/@me/settings` — Modify DM notification settings.
- `PATCH /v1/users/@me/guilds/{guild_id}/settings` — Modify guild notification settings.

### [http-api/users.mdx](https://docs.fluxer.com/http-api/users/)

- `GET /v1/users/{user_id}` — Get user.
- `GET /v1/users/{target_id}/profile` — Get user profile.
- `GET /v1/users/check-tag` — Check user tag.

### [http-api/webhooks.mdx](https://docs.fluxer.com/http-api/webhooks/)

- `GET /v1/guilds/{guild_id}/webhooks` — List guild webhooks.
- `GET /v1/channels/{channel_id}/webhooks` — List channel webhooks.
- `POST /v1/channels/{channel_id}/webhooks` — Create webhook.
- `GET /v1/webhooks/{webhook_id}` — Get webhook.
- `PATCH /v1/webhooks/{webhook_id}` — Update webhook.
- `DELETE /v1/webhooks/{webhook_id}` — Delete webhook.
- `GET /v1/webhooks/{webhook_id}/{token}` — Get webhook with token.
- `PATCH /v1/webhooks/{webhook_id}/{token}` — Update webhook with token.
- `DELETE /v1/webhooks/{webhook_id}/{token}` — Delete webhook with token.
- `POST /v1/webhooks/{webhook_id}/{token}` — Execute webhook.
- `GET /v1/webhooks/{webhook_id}/{token}/messages/{message_id}` — Get webhook message.
- `PATCH /v1/webhooks/{webhook_id}/{token}/messages/{message_id}` — Edit webhook message.
- `DELETE /v1/webhooks/{webhook_id}/{token}/messages/{message_id}` — Delete webhook message.
- `POST /v1/webhooks/{webhook_id}/{token}/github` — Execute GitHub webhook.
- `POST /v1/webhooks/{webhook_id}/{token}/slack` — Execute Slack webhook.
- `POST /v1/webhooks/{webhook_id}/{token}/instatus` — Execute Instatus webhook.
- `POST /v1/webhooks/{webhook_id}/{token}/libredesk` — Execute Libredesk webhook.

### [media-proxy/routes.mdx](https://docs.fluxer.com/media-proxy/routes/)

- `GET /attachments/{path}` — Get attachment.
- `GET /external/{signature}/{target}` — Get signed external media.
- `GET /themes/{path}` — Get theme CSS.
- `GET /entrance-sounds/{user_id}/{filename}` — Get entrance sound.
- `GET /avatars/{user_id}/{hash}.{ext}` — Get user avatar.
- `GET /icons/{guild_id}/{hash}.{ext}` — Get guild icon.
- `GET /branding/{entity_id}/{hash}.{ext}` — Get instance branding.
- `GET /branding-backdrops/{entity_id}/{hash}.{ext}` — Get instance sign-in backdrop.
- `GET /banners/{owner_id}/{hash}.{ext}` — Get owner banner.
- `GET /splashes/{guild_id}/{hash}.{ext}` — Get guild splash.
- `GET /embed-splashes/{guild_id}/{hash}.{ext}` — Get guild embed splash.
- `GET /role-icons/{role_id}/{hash}.{ext}` — Get role icon.
- `GET /guilds/{guild_id}/users/{user_id}/avatars/{hash}.{ext}` — Get guild member avatar.
- `GET /guilds/{guild_id}/users/{user_id}/banners/{hash}.{ext}` — Get guild member banner.
- `GET /emojis/{emoji_id}.{ext}` — Get emoji image.
- `GET /stickers/{sticker_id}.{ext}` — Get sticker image.
- `GET /{key}` — Get static object.

### [media-proxy/upload-relay.mdx](https://docs.fluxer.com/media-proxy/upload-relay/)

- `PUT /v1/relay/{key}` — Put relay object.

- [404.md](https://docs.fluxer.com/404/) — Overview and linked resources.
- [admin-api/api-keys.mdx](https://docs.fluxer.com/admin-api/api-keys/) — Admin API key object; Admin API key creation object; List Admin API keys; Create Admin API key; Get Admin API key; Update Admin API key; Revoke Admin API key.
- [admin-api/applications.mdx](https://docs.fluxer.com/admin-api/applications/) — Admin application object; The built-in Admin application; List applications; Get application; Transfer application ownership.
- [admin-api/archives.mdx](https://docs.fluxer.com/admin-api/archives/) — Archive object; Archive subject types; Archive download object; List archives; Get archive; Get archive download link; Download signed file.
- [admin-api/badges.mdx](https://docs.fluxer.com/admin-api/badges/) — Admin custom badge object; Built-in badge image object; Badge settings object; List badges; Create badge; Update badge; Delete badge; Move badge; Reorder badges; Update badge settings; Errors while a change is published; Replace built-in badge image; Use built-in badge image; Hide built-in guild badge; Show built-in guild badge.
- [admin-api/blocklists.mdx](https://docs.fluxer.com/admin-api/blocklists/) — Permissions; Blocklist types; Network blocks from decisions; Domain patterns; Content blocklist categories; Content blocklist severities; Profile substring scopes; Blocklist object; Blocklist entry object; Blocklist check object; Blocklist entry creation object; List blocklists; List blocklist entries; Add blocklist entry; Bulk add blocklist entries; Bulk remove blocklist entries; Check blocklist entry; Update blocklist entry; Remove blocklist entry; Block a user's current avatar.
- [admin-api/bulk-jobs.mdx](https://docs.fluxer.com/admin-api/bulk-jobs/) — Bulk job creation object; Bulk task types; Queue bulk job.
- [admin-api/discovery.mdx](https://docs.fluxer.com/admin-api/discovery/) — Admin pending application object; Admin discovery listing object; List discovery applications; Review discovery application; List discovery categories; List guilds in a discovery category; List discovery listings; Move discovery listings to a category; Update discovery listing; Remove discovery listing.
- [admin-api/enforcement.mdx](https://docs.fluxer.com/admin-api/enforcement/) — Concepts; Enforcement decision input; Enforcement decision object; List enforcement decisions; Get enforcement decision; Add a note to an enforcement decision; End an enforcement decision; Change the reason for an enforcement decision.
- [admin-api/gateway.mdx](https://docs.fluxer.com/admin-api/gateway/) — Node statistics object; Gateway node object; Gateway cluster metrics object; Node memory object; Guild memory statistics object; Voice state count object; Region voice state count object; Server voice state count object; Get Gateway node statistics; Get guild memory statistics; Get voice state counts; Reload Gateway guilds.
- [admin-api/gift-codes.mdx](https://docs.fluxer.com/admin-api/gift-codes/) — Gift duration units; Create gift codes; Revoke a gift code.
- [admin-api/guilds.mdx](https://docs.fluxer.com/admin-api/guilds/) — Admin guild object; Admin guild detail object; Admin guild update object; Admin guild expression object; Admin guild asset purge result object; Admin guild asset purge error object; Asset types; List guilds; Get guild; Update guild; Delete guild; List guild members; Add guild member; Remove guild member; Ban guild member; Unban guild member; Clear guild role icon; List guild emojis; List guild stickers; Purge guild assets; List guild audit logs; Reload guild; Shut down guild; Create guild archive.
- [admin-api/index.mdx](https://docs.fluxer.com/admin-api/index/) — Authentication; ACL evaluation; ACL registry; Admin audit entry object; Audit reasons; Errors and rate limits; List ACLs; List audit log entries; Get audit log entry.
- [admin-api/instance.mdx](https://docs.fluxer.com/admin-api/instance/) — Secrets; Instance configuration object; Account identity configuration object; SSO configuration object; SSO group role mapping object; Gateway rollout configuration object; Push relay configuration object; Peer-to-peer voice configuration object; Captcha configuration object; Auth configuration object; Accounts configuration object; Guild visits configuration object; Experiment delivery configuration object; Registration configuration object; Registration modes; Registration URL object; Pending registration object; Pending registration list object; Public application configuration object; Instance policy object; Premium modes; Instance integrations object; Email integration object; Bluesky integration object; Connection provider object; Instance billing object; Billing price set object; Distribution pricing object; Distribution rule object; Distribution channel price object; Instance media object; Branding asset kinds; SMTP TLS mode; SMTP test result object; Registration URL creation object; Limit configuration response object; Limit configuration object; Limit rule object; Limit key metadata object; Get instance configuration; Update instance configuration; Create branding asset; Create SMTP test; Create registration URL; Revoke registration URL; Rename registration URL; List pending registrations; Update pending registration; Get limit configuration; Replace limit configuration.
- [admin-api/jobs.mdx](https://docs.fluxer.com/admin-api/jobs/) — Admin job object; Job cursor object; Job statuses; Processing lanes; Background job task types; List jobs; List active jobs; Get job; Cancel job.
- [admin-api/messages.mdx](https://docs.fluxer.com/admin-api/messages/) — Admin message object; Message shred status object; List channel messages; Get message; Delete message; Search messages; Get message shred job.
- [admin-api/reports.mdx](https://docs.fluxer.com/admin-api/reports/) — Admin report object; Report status; Report type; Admin report detail object; Report message context object; Report profile snapshot object; Report flow answers object; Report reason object; Report resolution object; Report legal hold object; Report note object; Report retention; List reports; List report reasons; Get report; Update report; List report notes; Add a note to a report; Set report legal hold; Delete report.
- [admin-api/search-indexes.mdx](https://docs.fluxer.com/admin-api/search-indexes/) — Search index names; Search index refresh object; Search index refresh progress object; Refresh search index; Get search index refresh.
- [admin-api/system-dms.mdx](https://docs.fluxer.com/admin-api/system-dms/) — Create system DM broadcast.
- [admin-api/threads.mdx](https://docs.fluxer.com/admin-api/threads/) — List guild threads; Delete thread.
- [admin-api/users.mdx](https://docs.fluxer.com/admin-api/users/) — Admin user object; Admin profile badge object; Account flags; Premium flags; Premium types; Deletion reasons; Profile fields; Relationship categories; Password reset link object; Sign-in link object; Admin user session object; Admin app session object; Admin resolved user object; Admin direct message channel object; Admin relationship object; Admin user change log object; Message shred entry object; List users; Get current Admin user; Get user; Create user; Change user username; Change user email; Verify user email; Resend verification email; Send password reset; Create password reset link; Create admin sign-in link; Exchange admin SSO ID token; Revoke user recovery kit; Change user date of birth; Clear user profile fields; Set user bot status; Set user system status; Set user ACLs; Set user traits; Update user badges; Update user flags; Update user premium flags; Remove user premium; Suspend user; List network block candidates; Lift a suspension without a decision; Warn user; Limit user features; Schedule user deletion; Cancel user deletion; List user guilds; List user SSO identities; Look up an SSO identity; Bind an SSO subject to a user; Release the SSO subjects of a user; Move SSO subjects to the provider in use; Admin SSO identity object; List user direct message channels; List user applications; List user relationships; Clear user relationships; Remove user relationship; List user sessions; List app sessions; Terminate user sessions; List user WebAuthn credentials; Delete user WebAuthn credential; Disable user MFA; Delete all user messages; Preview user message shred; Shred user messages; Cancel scheduled message deletion; Create user archive; List user change log.
- [admin-api/voice.mdx](https://docs.fluxer.com/admin-api/voice/) — Changes; Placement eligibility; Admin voice region object; Admin voice server object; Draining; Soft connection limits; Hidden regions; List voice regions; Get voice region; Create voice region; Update voice region; Delete voice region; List voice servers; Get voice server; Create voice server; Update voice server; Delete voice server; Create voice server test token; Voice join tokens; Create voice join token; List voice join tokens; Revoke voice join token; TURN server object; Preview a voice join; Join a voice server; Voice node routes; Get voice node; Update voice node; Delete voice node.
- [authentication.md](https://docs.fluxer.com/authentication/) — Authorisation schemes; Token formats; Bot tokens; OAuth2 access tokens; Admin API keys; Authorisation outcomes; Single sign-on enforcement; Account restrictions; Sudo mode; Gateway authentication; Webhooks and media.
- [code-of-conduct.md](https://docs.fluxer.com/code-of-conduct/) — Technical decisions; Reporting a violation; What we can do.
- [contributing.md](https://docs.fluxer.com/contributing/) — Before you start; AI tools; Commits; Pull requests; Build version and channel; Other ways to help.
- [development-environment.md](https://docs.fluxer.com/development-environment/) — Before you start; Open the dev container; Run Fluxer; Run the checks; Repository layout.
- [downloads/desktop.md](https://docs.fluxer.com/downloads/desktop/) — Paths; Latest version; Downloads; Update files.
- [downloads/linux-repositories.md](https://docs.fluxer.com/downloads/linux-repositories/) — Debian and Ubuntu; Fedora and RHEL; Arch Linux; Flatpak.
- [downloads/overview.md](https://docs.fluxer.com/downloads/overview/) — Channels; Paths.
- [gateway/commands.md](https://docs.fluxer.com/gateway/commands/) — Command list; Malformed commands; Heartbeat; Identify; Resume; Presence Update; Voice State Update; Voice Signal; Request Guild Members; Lazy Request; Request Guild Counts; Request Channel Member Counts.
- [gateway/event-filtering.md](https://docs.fluxer.com/gateway/event-filtering/) — Permission and visibility; Active and passive guilds; Visited guilds; Presence subscriptions; Ignored events; The shard filter; What a bot should send.
- [gateway/events.md](https://docs.fluxer.com/gateway/events/) — Dispatch envelope; Dispatch delivery; Dispatch events; Session and current user; Guilds and channels; Members and moderation; Messages and reactions; Voice and calls; Count response events.
- [gateway/limits-and-rate-limits.md](https://docs.fluxer.com/gateway/limits-and-rate-limits/) — Session lifecycle; Connection and command rate limits; Count timeouts; Replay and backpressure; Command payload limits; Voice admission.
- [gateway/opcodes-and-close-codes.md](https://docs.fluxer.com/gateway/opcodes-and-close-codes/) — Opcodes; Gateway Error; Close codes; Close reasons.
- [gateway/overview.md](https://docs.fluxer.com/gateway/overview/) — Connecting; Connection parameters; Gateway payload; Framing; Hello; Identify; Heartbeats; Resuming a session; Reconnect; Invalid session; Sharding; Ordering.
- [gateway/threads.md](https://docs.fluxer.com/gateway/threads/) — Session flag; Guild threads; Dispatch events; Lazy Request thread options; Request Forum Unreads.
- [http-api/applications.mdx](https://docs.fluxer.com/http-api/applications/) — Application object; Application bot object; Public application object; Current bot application object; Bot profile object; Bot flags; Bot token reset object; List owned applications; Get current application; Get bot application; Get public application; Create application; Get application; Update application; Update bot profile; Reset bot token; Reset client secret; Delete application.
- [http-api/authentication.mdx](https://docs.fluxer.com/http-api/authentication/) — Shared behaviour; Authentication token response object; SSO status object; SSO start object; SSO completion response object; Registration pending approval response object; Network block response; Enforcement notice object; MFA challenge response object; WebAuthn authentication options object; WebAuthn assertion object; Authentication session object; Client info object; Client location object; Password reset validity object; Account recovery response object; IP authorisation poll object; Username suggestions object; Username availability object; Identify response object; Email code send response object; Account handoff object; CAPTCHA challenge object; Handoff initiation object; Handoff information object; Handoff status object; Handoff completion object; Origin handoff object; Origin handoff payload object; Get SSO status; Start SSO; Complete SSO; Start connecting SSO; Disconnect SSO; Register an account; Identify an account; Send an email code; Verify an email code; Get the website sign-up challenge; Start an account for the website; Create a website account; Log in with a password; Complete login with TOTP; Get WebAuthn MFA options; Complete login with WebAuthn MFA; Get discoverable WebAuthn options; Authenticate with WebAuthn; Log out; Verify an email address; Resend email verification; Request password recovery; Validate a password reset token; Reset a password; Recover an account; Revert an email change; List authentication sessions; Terminate authentication sessions; Authorise an IP address; Redeem a sign-in link; Resend IP authorisation; Poll IP authorisation; Get username suggestions; Check username availability; Initiate desktop handoff; Get desktop handoff information; Complete desktop handoff; Deny a desktop handoff; Get desktop handoff status; Get desktop handoff status with the poll secret; Cancel a desktop handoff; Create origin handoff; Redeem origin handoff.
- [http-api/billing.mdx](https://docs.fluxer.com/http-api/billing/) — Redirect URL object; Refund eligibility object; Webhook received object; Create subscription checkout; Create gift checkout; Receive Stripe webhook.
- [http-api/calls.mdx](https://docs.fluxer.com/http-api/calls/) — Call eligibility object; Get call eligibility; Modify call region; Ring call recipients; Stop ringing call recipients; End call session.
- [http-api/channels.mdx](https://docs.fluxer.com/http-api/channels/) — Channel object; Channel types; Permission overwrite object; Permission overwrite types; Content warning levels; Channel slowmode state object; RTC region object; Followed channel object; Channel follower stats object; Get channel; Get channel slowmode state; List RTC regions; Modify channel; Delete or leave channel; Add group direct message recipient; Remove group direct message recipient; Set channel permission overwrite; Delete channel permission overwrite; Follow announcement channel; Get channel follower stats.
- [http-api/connections.mdx](https://docs.fluxer.com/http-api/connections/) — Connection object; Connection types; Connection visibility flags; Connection verification object; Domain ownership proof; Bluesky authorisation object; List connections; Initiate connection; Verify and create connection; Update connection; Delete connection; Reorder connections; Start Bluesky authorisation; Start provider authorisation; Get Bluesky client metadata; Get Bluesky JWKS.
- [http-api/deployment-availability.md](https://docs.fluxer.com/http-api/deployment-availability/) — Flags; Conditional routes; Routes every instance serves.
- [http-api/discovery.mdx](https://docs.fluxer.com/http-api/discovery/) — Discovery guild object; Discovery search result object; Discovery category count object; Discovery application object; Discovery status object; Discovery category object; Discovery channel preview object; Discovery preview guild object; Discovery preview channel object; Discovery categories; Discovery application statuses; Supported primary languages; Custom tags; Search discovery guilds; List discovery categories; Preview discovery channel; Visit discovery guild; Join discovery guild; Apply for discovery; Edit discovery application; Withdraw discovery application; Get discovery status.
- [http-api/entrance-sounds.mdx](https://docs.fluxer.com/http-api/entrance-sounds/) — Clip limits; Supported containers; Entrance sound object; Entrance sound selection object; Entrance sound scopes; List entrance sounds; Upload entrance sound; Rename entrance sound; Delete entrance sound; Set entrance sound selection; Play entrance sound.
- [http-api/errors.md](https://docs.fluxer.com/http-api/errors/) — Error response; Status codes; Validation errors; Extra fields; API error codes; Validation error codes.
- [http-api/experiments.mdx](https://docs.fluxer.com/http-api/experiments/) — Experiment assignments object; Assignment map object; Plutonium page assignment object; Channel threads assignment object; Peer-to-peer voice assignment object; Guild visits assignment object; Get experiment assignments.
- [http-api/expressions.mdx](https://docs.fluxer.com/http-api/expressions/) — Emoji metadata object; Sticker metadata object; Expression source guild object; Get emoji metadata; Get sticker metadata; Get emoji source guild; Get sticker source guild.
- [http-api/forums.mdx](https://docs.fluxer.com/http-api/forums/) — Forum channel fields; Forum post object; Channel types; Channel flags; Forum tag object; Default reaction object; Forum sort orders; Forum layouts; Forum tag settings; Creating and modifying a forum; Create forum tag; Modify forum tag; Delete forum tag; Get forum post data; Webhooks in forums; New post notifications.
- [http-api/gateway.mdx](https://docs.fluxer.com/http-api/gateway/) — Gateway information object; Session start limit object; Get Gateway information.
- [http-api/gifs.mdx](https://docs.fluxer.com/http-api/gifs/) — Provider headers; GIF object; GIF category object; Deprecated vendor paths; Search GIFs; Get featured GIFs; Get trending GIFs; Get GIF search suggestions; Register a GIF share.
- [http-api/gifts.mdx](https://docs.fluxer.com/http-api/gifts/) — Gift object; Gift duration units; Get gift; Redeem gift.
- [http-api/guild-audit-logs.mdx](https://docs.fluxer.com/http-api/guild-audit-logs/) — Audit log reason; Guild audit log response object; Guild audit log entry object; Audit actions; Audit log options object; Audit log change object; Audit log webhook object; List guild audit logs.
- [http-api/guild-channels.mdx](https://docs.fluxer.com/http-api/guild-channels/) — Guild channel types; Create permission overwrite object; Channel position object; List guild channels; Create guild channel; Modify guild channel positions.
- [http-api/guild-emojis.mdx](https://docs.fluxer.com/http-api/guild-emojis/) — Guild emoji object; Emoji create object; Emoji bulk create response object; Expression creation failure object; List guild emojis; Create guild emoji; Bulk create guild emojis; Clone guild emoji; Modify guild emoji; Delete guild emoji.
- [http-api/guild-member-search.mdx](https://docs.fluxer.com/http-api/guild-member-search/) — Join source types; Guild member search result object; Guild member search supplemental object; Guild member search response object; Search guild members.
- [http-api/guild-members.mdx](https://docs.fluxer.com/http-api/guild-members/) — Guild member object; Guild member profile flags; Guild member update object; List guild members; Get current guild member; Get guild member; Modify current guild member; Modify guild member; Remove guild member; Transfer guild ownership; Add guild member role; Remove guild member role.
- [http-api/guild-moderation.mdx](https://docs.fluxer.com/http-api/guild-moderation/) — Guild ban object; List guild bans; Get guild ban; Create or replace guild ban; Remove guild ban.
- [http-api/guild-stickers.mdx](https://docs.fluxer.com/http-api/guild-stickers/) — Guild sticker object; Sticker create object; Sticker bulk create response object; Sticker creation failure object; List guild stickers; Create guild sticker; Bulk create guild stickers; Clone guild sticker; Modify guild sticker; Delete guild sticker.
- [http-api/guilds.mdx](https://docs.fluxer.com/http-api/guilds/) — Guild object; Partial guild object; Guild creation template object; Verification levels; MFA levels; Splash card alignments; Guild explicit content filter levels; Default message notification levels; NSFW levels; Guild content warning levels; System channel flags; Disabled guild operations; Guild features; Visiting guilds; Custom invite URL object; Custom invite URL selection object; Sudo verification fields; Create guild; List current user guilds; Get guild; Modify guild; Delete guild; Leave guild; Bulk delete current user's guild messages; Get guild custom invite URL; Modify guild custom invite URL; List guild visits; Stop visiting guild; Join visited guild.
- [http-api/index.md](https://docs.fluxer.com/http-api/index/) — Base URL; Conventions; Resource pages; Request format; Request body formats; Input normalisation; Authentication; Standard request headers; Standard response headers; Rate limits; Conditional routes; Cross-origin requests; Error response object; Validation error object.
- [http-api/instance.mdx](https://docs.fluxer.com/http-api/instance/) — Instance discovery object; Guild badge object; Built-in guild badge images object; Instance notice object; Instance endpoints object; CAPTCHA configuration object; Instance features object; GIF provider object; Registration policy object; Community policy object; Service availability object; Push configuration object; Limit configuration object; Limit rule object; Limit filters object; Limit keys; Public application configuration object; Public branding object; Public setup state object; Public legal configuration object; Public registration fields object; Age policy object; Age policy region object; Geolocation object; Geo entry object; Account identity object; Get instance discovery; List guild badges; Get client geolocation; Check the setup token; Set the setup sign-in method; Get OpenAPI document.
- [http-api/invites.mdx](https://docs.fluxer.com/http-api/invites/) — Invite object; Invite types; Invite metadata object; Partial invite channel object; Partial invite recipient object; Custom invite URLs; Get invite; Accept invite; Visit invite guild; Delete invite; Create channel invite; List channel invites; List guild invites.
- [http-api/memes.mdx](https://docs.fluxer.com/http-api/memes/) — Limits; Meme object; GIF media format object; GIF media format names; Resolved GIF entry object; List memes; Save meme from URL; Save meme from message; Get meme; Modify meme; Delete meme; Resolve GIF URLs.
- [http-api/messages.mdx](https://docs.fluxer.com/http-api/messages/) — Access and history; Message object; Message types; Message flags; Message attachment object; Attachment flags; Emoji object; Reaction object; Message reference object; Message reference types; Message reference input object; Message snapshot object; Message call object; Channel mention object; Sticker item object; Embed object; Embed types; Embed author object; Embed media object; Embed footer object; Embed field object; Embed provider object; Allowed mentions object; Allowed mention parse values; Message attachment input objects; Rich embed input objects; Attachment upload objects; Refreshed attachment URL object; Channel pin object; Channel pins page object; Reaction users page object; Bulk message request object; Bulk message channel object; Crosspost source object; Crosspost source guild object; List channel messages; List messages from multiple channels; Get message; Request attachment upload URLs; Complete attachment upload; Refresh attachment URLs; Get attachment file; Create attachment token; Create message; Modify message; Crosspost message; Get message crosspost source; Clear channel read state; Delete message; Delete message attachment; Bulk delete messages; Purge personal notes; Bulk delete own messages; List pinned messages; Pin message; Unpin message; Acknowledge pins; Reaction emoji path value; List reaction users unpaged; List reaction users; Add own reaction; Remove own reaction; Remove another user's reaction; Remove all reactions for emoji; Remove all reactions; Indicate typing; Acknowledge message.
- [http-api/oauth2.mdx](https://docs.fluxer.com/http-api/oauth2/) — Authorisation code grant; OAuth2 scopes; OAuth2 error response object; OAuth2 token object; OAuth2 user information object; OAuth2 introspection object; Current OAuth2 authorisation object; OAuth2 application summary object; OAuth2 authorised user object; OAuth2 authorisation object; Authorised application object; OAuth2 consent response object; Authorise application; Grant OAuth2 consent; Exchange OAuth2 token; Get OAuth2 user information; Introspect OAuth2 token; Revoke OAuth2 token; Get current OAuth2 authorisation; List OAuth2 authorisations; Revoke OAuth2 authorisation; Bulk revoke OAuth2 authorisations.
- [http-api/peer-to-peer-voice.mdx](https://docs.fluxer.com/http-api/peer-to-peer-voice/) — Connection report object; Report connection outcomes.
- [http-api/permissions.mdx](https://docs.fluxer.com/http-api/permissions/) — Permissions; Elevated permissions; Permission computation; Communication timeout; Role hierarchy; Guild role object; Role position object; Role hoist position object; List guild roles; Create guild role; Modify guild role; Modify guild role positions; Modify role hoist positions; Reset role hoist positions; Delete guild role.
- [http-api/premium.mdx](https://docs.fluxer.com/http-api/premium/) — Premium types; Billing cycles; Display currencies; Price IDs object; Distributions; Price distribution object; Current subscription price object; Pending subscription change object; List price switch object; Premium state object; Actual premium state object; Effective premium state object; Premium billing state object; Billing subscription object; Billing payment method object; Premium pricing state object; Get price IDs; Get premium state; Get current subscription price; Set premium perks disabled; Create customer portal; End premium grace period; Cancel subscription; Reactivate subscription; Change subscription billing cycle; Cancel pending subscription change.
- [http-api/read-states.mdx](https://docs.fluxer.com/http-api/read-states/) — Read state object; Read state flags; Read state acknowledgement object; Bulk read state acknowledgement object; Acknowledge read states; Mark channels as read.
- [http-api/reports.mdx](https://docs.fluxer.com/http-api/reports/) — Report flows; Report flow object; Report flow screen object; Report flow option object; Report flow outcome object; Report flow checklist object; Report flow checklist item object; Report flow notice object; Report flow step object; Report object; Success object; Ticket object; Report status values; Report flow target types; Report flow surfaces; Report flow outcome types; Report reasons; Report categories; EU country codes; Get report flow; Submit message report flow; Submit user report flow; Submit community report flow; Send DSA report email; Verify DSA report email; Create DSA report.
- [http-api/search.mdx](https://docs.fluxer.com/http-api/search/) — Message search result object; Search indexing object; Search scopes; Search author types; Search content types; Search embed types; Search sort fields; Search sort orders; Search messages.
- [http-api/streams.mdx](https://docs.fluxer.com/http-api/streams/) — Stream key; Access rules; Stream preview upload object; Modify stream region; Get stream preview; Upload stream preview; Create stream preview upload URL; Delete stream preview.
- [http-api/themes.mdx](https://docs.fluxer.com/http-api/themes/) — Create theme.
- [http-api/thread-members.mdx](https://docs.fluxer.com/http-api/thread-members/) — Thread member object; Thread member flags; Join thread; Add thread member; Leave thread; Remove thread member; Get thread member; List thread members; Modify thread member settings.
- [http-api/threads.mdx](https://docs.fluxer.com/http-api/threads/) — Thread object; Thread metadata object; Thread types; Auto archive durations; Thread lifecycle; Thread permissions; Start thread from message; Start thread; Modify thread; Delete thread; List active guild threads; List public archived threads; List private archived threads; List joined private archived threads; Search threads; Thread messages; Client capability.
- [http-api/unfurl.mdx](https://docs.fluxer.com/http-api/unfurl/) — Supported sites; Resolve URL embeds; ActivityPub actor; Get the ActivityPub actor; Get the ActivityPub outbox; Post to the ActivityPub inbox; Look up the actor with WebFinger.
- [http-api/users/content.mdx](https://docs.fluxer.com/http-api/users/content/) — Saved message object; Saved message statuses; Bulk message deletion scopes; Guild filter modes; List recent mentions; Mark recent mentions read; Delete recent mention; List saved messages; Save message; Unsave message; Delete current user's messages; Request bulk message deletion; Cancel bulk message deletion.
- [http-api/users/current-user.mdx](https://docs.fluxer.com/http-api/users/current-user/) — Guild entry object; Date of birth result object; Email code delivery object; Claim result object; Get current user; Modify current user; Set date of birth; Claim an account; Send an email confirmation code; Confirm the email address; Forget authorised IPs; Disable current account; Schedule current account deletion; Accept current policies; Preview profile badges; Reset current premium state.
- [http-api/users/data-harvest.mdx](https://docs.fluxer.com/http-api/users/data-harvest/) — Archive contents; Export status values; Export creation object; Export status object; Export progress steps; Export download object; Export message filter object; Request data export; Request filtered data export; Get latest data export; Get data export status; Get data export download URL; Download data export archive.
- [http-api/users/email-and-password.mdx](https://docs.fluxer.com/http-api/users/email-and-password/) — Tickets and codes; Email change steps; Email change start object; New email request object; Original email verification object; New email verification object; Password change start object; Password verification object; Password change completion object; Recovery kit status object; Recovery kit object; Start email change; Resend original email code; Verify original email; Request new email; Resend new email code; Verify new email; Apply email change; Bounced email recovery; Request replacement email for bounced address; Resend replacement email code; Verify replacement email for bounced address; Start password change; Resend password change code; Verify password change code; Complete password change; Set a new password; Get recovery kit status; Create a recovery kit.
- [http-api/users/gifts.mdx](https://docs.fluxer.com/http-api/users/gifts/) — Gift inventory object; List current user gifts.
- [http-api/users/mfa.mdx](https://docs.fluxer.com/http-api/users/mfa/) — TOTP parameters; Backup codes; Sudo mode; Sudo mode methods object; Sudo mode method availability object; Sudo MFA methods object; Sudo verification object; MFA backup codes object; MFA backup code object; MFA backup codes challenge object; MFA backup codes verification object; WebAuthn credential object; WebAuthn credential descriptor object; WebAuthn authenticator transports; WebAuthn assertion object; WebAuthn assertion response object; WebAuthn registration response object; WebAuthn attestation response object; WebAuthn client extension results object; WebAuthn credential properties object; WebAuthn authentication options object; WebAuthn registration options object; WebAuthn relying party object; WebAuthn registration user object; WebAuthn public key parameter object; WebAuthn authenticator selection object; WebAuthn client extension inputs object; Sudo email code object; WebAuthn two-factor object; Enable TOTP MFA; Disable TOTP MFA; List MFA backup codes; Start MFA backup codes challenge; Resend MFA backup codes challenge code; Verify MFA backup codes challenge code; Regenerate MFA backup codes; List WebAuthn credentials; Create WebAuthn registration options; Register WebAuthn credential; Rename WebAuthn credential; Delete WebAuthn credential; Set WebAuthn two-factor authentication; Get sudo MFA methods; Send a sudo email code; Create sudo WebAuthn authentication options.
- [http-api/users/notes.mdx](https://docs.fluxer.com/http-api/users/notes/) — User note object; User notes record; List user notes; Get user note; Set user note.
- [http-api/users/private-channels.mdx](https://docs.fluxer.com/http-api/users/private-channels/) — Preloaded messages object; Group DM unaddable recipient object; Group DM unaddable reasons; List private channels; Create private channel; Preload private channel messages; Preload private channel messages by alias; Pin private channel; Unpin private channel.
- [http-api/users/push-notifications.mdx](https://docs.fluxer.com/http-api/users/push-notifications/) — Registration formats; Device registration object; Register mobile push device; Unregister mobile push device; Mobile device object; List mobile push devices; Delete mobile push device; Browser push subscriptions; Push subscription object; Push subscription keys object; Subscribe to push notifications; Rotate a push subscription; List push subscriptions; Unsubscribe from push notifications; Handling an incoming push.
- [http-api/users/relationships.mdx](https://docs.fluxer.com/http-api/users/relationships/) — Relationship object; Relationship types; Bulk ignore result object; Bulk ignore filters; Relationship limit; List relationships; Send friend request by tag; Send friend request by user ID; Accept request or block user; Remove relationship; Modify relationship nickname; Ignore pending requests in bulk.
- [http-api/users/settings-protobuf.md](https://docs.fluxer.com/http-api/users/settings-protobuf/) — Reading and writing the snapshot; Synced preferences object; Accessibility settings object; Accessibility overrides object; Textual preview settings object; Usage stat object; Emoji picker state object; Sticker picker state object; Memes picker state object; Emoji state object; Emoji and sticker layout settings object; Favourite GIF settings object; Favourite GIF entry object; Favourite GIF media format object; Favourites state object; Favourite channel object; Favourite category object; Recent mentions settings object; Sidebar preferences object; Member list state object; Unread channels state object; Mention frecency state object; Mention frecency scope object; Mention frecency entry object; Channel frecency state object; Channel frecency entry object; Nagbar dismissals object; Dismissed upsells object; Guild mature content agreements object; What's new state object; Privacy preferences object; Local user spam overrides object; Sound settings object; Spellcheck settings object; Search engine settings object; Permission layout settings object; Guild member layout settings object; Guild folder expanded state object; Hidden guild list buttons object; Keyboard mode intro state object; Input monitoring prompts state object; Voice prompts state object; Announcement prompts state object; Sudo prompt state object; Keybind settings object; Custom keybind object; Keybind combo object; Chat input settings object; Reaction emoji object; Double tap actions; Swipe right to left actions.
- [http-api/users/settings.mdx](https://docs.fluxer.com/http-api/users/settings/) — Presence status values; Theme values; Notification levels; Guild mute configuration object; Guild mute configuration input object; Channel notification override object; Channel notification override input object; User guild settings object; Guild settings update fields; User settings update object; Guild folder input object; Custom status input object; Initial settings; Get current user settings; Modify current user settings; Modify voice activity sharing; Modify DM notification settings; Modify guild notification settings.
- [http-api/users.mdx](https://docs.fluxer.com/http-api/users/) — Partial user object; Public user flags; Reply mention preferences; User object; Pending bulk message deletion object; Authenticator types; Premium types; Account limitation; Account tiers; Profile field privacy flags; User settings object; Custom status object; Guild folder object; Guild folder flags; Guild folder icons; Sticker animation settings; Spoiler rendering settings; Time format settings; Regional formats; Timestamp format settings; Sensitive media filters; Guild sensitive media filters; Profile privacy levels; Friend source flags; Incoming call flags; Group DM add permission flags; User profile object; Guild member profile object; Mutual guild object; Full user profile object; Profile badge object; Get user; Get user profile; Check user tag.
- [http-api/webhooks.mdx](https://docs.fluxer.com/http-api/webhooks/) — Permissions; Origin refusal; Webhook object; Webhook types; Webhook source guild object; Webhook source channel object; Token webhook object; Webhook message body; Webhook message edit body; List guild webhooks; List channel webhooks; Create webhook; Get webhook; Update webhook; Delete webhook; Get webhook with token; Update webhook with token; Delete webhook with token; Execute webhook; Get webhook message; Edit webhook message; Delete webhook message; Slack callback objects; GitHub callback objects; GitHub event types; Instatus callback objects; Instatus status values; Libredesk callback objects; Libredesk event types; Execute GitHub webhook; Execute Slack webhook; Execute Instatus webhook; Execute Libredesk webhook.
- [index.mdx](https://docs.fluxer.com/) — Field notation; Endpoint discovery.
- [media-proxy/overview.md](https://docs.fluxer.com/media-proxy/overview/) — Route families; Base URLs; Authorisation; Deployment modes; Cross-origin reads; Signed attachment URLs; Byte ranges; Representation headers; Content type and disposition.
- [media-proxy/responses-and-limits.md](https://docs.fluxer.com/media-proxy/responses-and-limits/) — Media error response; Request and media limits; Deadlines; Cache policies; Range response headers.
- [media-proxy/routes.mdx](https://docs.fluxer.com/media-proxy/routes/) — Base URLs; Common responses; Get attachment; Get signed external media; Get theme CSS; Get entrance sound; Image asset contract; Get user avatar; Get guild icon; Get instance branding; Get instance sign-in backdrop; Get owner banner; Get guild splash; Get guild embed splash; Get role icon; Get guild member avatar; Get guild member banner; Get emoji image; Get sticker image; Get static object; Operator and internal endpoints.
- [media-proxy/transformations.md](https://docs.fluxer.com/media-proxy/transformations/) — When a transformation runs; Representation parameters; Allowed dimensions; Geometry; Asset size selection; Attachment and external formats; Image asset formats; Quality; Animation; Video thumbnails; Original representations; Transformation limits.
- [media-proxy/upload-relay.mdx](https://docs.fluxer.com/media-proxy/upload-relay/) — Authorisation; Put relay object; Limits.
- [operator/backups.mdx](https://docs.fluxer.com/operator/backups/) — Take a backup; Back up on a schedule; Copy backups off the machine; Restore; What a backup leaves out; Test a restore.
- [operator/bluesky.mdx](https://docs.fluxer.com/operator/bluesky/) — Make a signing key; Give the key to Fluxer; Turn it on; Check that Bluesky can see it; Change the key.
- [operator/build-from-source.mdx](https://docs.fluxer.com/operator/build-from-source/) — Before you start; Build the image; Build the release tarball.
- [operator/configuration.mdx](https://docs.fluxer.com/operator/configuration/) — Where settings go; Change a setting; Secrets in files; GeoIP database; Passwords and keys Fluxer makes.
- [operator/docker.mdx](https://docs.fluxer.com/operator/docker/) — Short version; What this changes; Before you start; Install; Without Compose; Behind your own proxy or tunnel; Voice and video; IPv6; Podman; Day to day; Admin accounts; Remove Fluxer.
- [operator/email.mdx](https://docs.fluxer.com/operator/email/) — Settings; Test it.
- [operator/how-it-works.mdx](https://docs.fluxer.com/operator/how-it-works/) — What runs; Ports inside the instance; Where data is kept; Bundled or proxy mode; Keeping data elsewhere; Availability; Connections Fluxer makes; Health checks.
- [operator/index.mdx](https://docs.fluxer.com/operator/index/) — Start here; Which setup fits you; What you look after; Already on the older Compose install?.
- [operator/kubernetes.mdx](https://docs.fluxer.com/operator/kubernetes/) — Short version; What this changes; Before you start; Install; With Argo CD or Flux CD; Values; Your own PostgreSQL; Ingress or Gateway API; Voice; Network policies; Admin accounts; Backups; Storage; Upgrades and going back; Uninstall; Moving from the 0.x chart.
- [operator/linux-manual.mdx](https://docs.fluxer.com/operator/linux-manual/) — What this changes; Install; Change settings; Upgrade; PostgreSQL upgrades; Which unit to use; Running as the fluxer account; Remove Fluxer.
- [operator/linux.mdx](https://docs.fluxer.com/operator/linux/) — Supported systems; What this changes; Before you start; Install; Change settings; Updating, backups and logs; PostgreSQL versions; Before a release upgrade; Without rexctl; Remove Fluxer; More than one instance.
- [operator/monitoring.mdx](https://docs.fluxer.com/operator/monitoring/) — Health checks; Logs; Metrics; Backups; With rexctl.
- [operator/moving.mdx](https://docs.fluxer.com/operator/moving/) — What happens to older installs; What the move does; Move; What stops a move; Data in folders and custom.compose.yml; Installs from before rexctl; Moving from the 0.x chart.
- [operator/multiple-instances.mdx](https://docs.fluxer.com/operator/multiple-instances/) — One proxy in front.
- [operator/pages.mdx](https://docs.fluxer.com/operator/pages/) — Overview and linked resources.
- [operator/platforms/arch.mdx](https://docs.fluxer.com/operator/platforms/arch/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/caprover.mdx](https://docs.fluxer.com/operator/platforms/caprover/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/casaos.mdx](https://docs.fluxer.com/operator/platforms/casaos/) — Short version; What this changes; Before you start; Install; Upgrade.
- [operator/platforms/cloud-servers.mdx](https://docs.fluxer.com/operator/platforms/cloud-servers/) — Short version; What this changes; Before you start; Install; Hetzner; DigitalOcean; Linode (Akamai); Vultr; OVHcloud; Amazon Lightsail; Oracle Cloud.
- [operator/platforms/cloudflare-tunnel.mdx](https://docs.fluxer.com/operator/platforms/cloudflare-tunnel/) — Short version; What this changes; Before you start; Install; Try it without an account.
- [operator/platforms/coolify.mdx](https://docs.fluxer.com/operator/platforms/coolify/) — Short version; What this changes; Before you start; Install; Upgrade and back up.
- [operator/platforms/debian-ubuntu.mdx](https://docs.fluxer.com/operator/platforms/debian-ubuntu/) — Short version; What this changes; Before you start; Install Docker; Install Fluxer; Firewalls.
- [operator/platforms/docker-desktop.mdx](https://docs.fluxer.com/operator/platforms/docker-desktop/) — Short version; What this changes; Before you start; macOS; Windows; Upgrade.
- [operator/platforms/dokploy.mdx](https://docs.fluxer.com/operator/platforms/dokploy/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/fedora-rhel.mdx](https://docs.fluxer.com/operator/platforms/fedora-rhel/) — Short version; What this changes; Before you start; With Podman; With Docker CE; Firewall; SELinux.
- [operator/platforms/index.mdx](https://docs.fluxer.com/operator/platforms/index/) — Linux; Desktop and virtual machines; NAS and home servers; Self-hosting panels; Kubernetes; Cloud and home networks.
- [operator/platforms/k3s.mdx](https://docs.fluxer.com/operator/platforms/k3s/) — Short version; What this changes; Before you start; Install; More than one node.
- [operator/platforms/managed-kubernetes.mdx](https://docs.fluxer.com/operator/platforms/managed-kubernetes/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/microk8s.mdx](https://docs.fluxer.com/operator/platforms/microk8s/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/nixos.mdx](https://docs.fluxer.com/operator/platforms/nixos/) — Short version; What this changes; Before you start; Install; Upgrade.
- [operator/platforms/podman.mdx](https://docs.fluxer.com/operator/platforms/podman/) — Short version; What this changes; Before you start; Install; Rootful Podman; podman run; SELinux; Firewall; Upgrade; Admin accounts; Remove Fluxer.
- [operator/platforms/portainer.mdx](https://docs.fluxer.com/operator/platforms/portainer/) — Short version; What this changes; Before you start; Install; Upgrade.
- [operator/platforms/proxmox.mdx](https://docs.fluxer.com/operator/platforms/proxmox/) — Short version; What this changes; Before you start; In a virtual machine; In an LXC container; LXC caveats.
- [operator/platforms/qnap.mdx](https://docs.fluxer.com/operator/platforms/qnap/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/raspberry-pi.mdx](https://docs.fluxer.com/operator/platforms/raspberry-pi/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/synology.mdx](https://docs.fluxer.com/operator/platforms/synology/) — Short version; What this changes; Before you start; Install; Open the NAS to the internet; On your home network without a domain; Upgrade and back up.
- [operator/platforms/tailscale.mdx](https://docs.fluxer.com/operator/platforms/tailscale/) — Short version; What this changes; Before you start; Install; With rexctl and no proxy; Docker without tailscale serve; Public with Funnel.
- [operator/platforms/talos.mdx](https://docs.fluxer.com/operator/platforms/talos/) — Short version; What this changes; Before you start; Install.
- [operator/platforms/truenas.mdx](https://docs.fluxer.com/operator/platforms/truenas/) — Short version; What this changes; Before you start; Install; On your home network without a domain.
- [operator/platforms/umbrel.mdx](https://docs.fluxer.com/operator/platforms/umbrel/) — Short version; What you can do today.
- [operator/platforms/unraid.mdx](https://docs.fluxer.com/operator/platforms/unraid/) — Short version; What this changes; Before you start; Install; On your home network without a domain.
- [operator/platforms/yunohost.mdx](https://docs.fluxer.com/operator/platforms/yunohost/) — Short version; What you can do today.
- [operator/requirements.mdx](https://docs.fluxer.com/operator/requirements/) — Machine; Disk; Domain or IP address; Ports; Software; Optional.
- [operator/reverse-proxy.mdx](https://docs.fluxer.com/operator/reverse-proxy/) — Turn on proxy mode; Configs for each proxy; What any other proxy needs to do; Your own certificate; Cloudflare; Calls behind a tunnel.
- [operator/rexctl.mdx](https://docs.fluxer.com/operator/rexctl/) — Commands; Flags for every command; rexctl admins; rexctl auto-upgrade; rexctl backup; rexctl boot; rexctl branding; rexctl config; rexctl detach; rexctl doctor; rexctl down; rexctl email; rexctl install; rexctl invites; rexctl logs; rexctl migrate; rexctl postgres; rexctl proxy; rexctl registration; rexctl restart; rexctl restore; rexctl rollback; rexctl search; rexctl setup; rexctl start; rexctl status; rexctl stop; rexctl uninstall; rexctl upgrade; rexctl use; rexctl users; rexctl version; rexctl voice.
- [operator/running.mdx](https://docs.fluxer.com/operator/running/) — Where the commands run; Status; Logs; Restart one part; Stop and start; Invite people; How people join; Help someone back into their account; Add an admin; Move to a new machine; Change how Fluxer runs.
- [operator/security.mdx](https://docs.fluxer.com/operator/security/) — Licence; How Fluxer runs; Who can connect to what; Data at rest; Secrets; Admin actions and accounts; Releases; Security fixes and advisories; What differs from fluxer.com; What Fluxer doesn't do yet; Report a security problem; Get help.
- [operator/settings.mdx](https://docs.fluxer.com/operator/settings/) — Where settings go; Required; First admin account; Passwords and keys; Public address; Edge and HTTPS; Voice and video; Backups; Updates; File storage; Database; Cache, queue and search; Outgoing proxy; Sign-in; Email; Push notifications; Media; Gateway; Web app; API and worker; Instance and branding; Billing; Integrations; Memory and performance; Older storage and cache services; Internal ports; Logs and health checks; Values from files.
- [operator/sign-in.mdx](https://docs.fluxer.com/operator/sign-in/) — Usernames; Email addresses; Single sign-on; Lost passwords.
- [operator/upgrades.mdx](https://docs.fluxer.com/operator/upgrades/) — How releases work; Knowing when a release is out; Upgrade; Go back a version; Automatic upgrades; Turning the check on; PostgreSQL upgrades.
- [operator/upload-limits.mdx](https://docs.fluxer.com/operator/upload-limits/) — Default limits; Change a limit; Limits for bots; Large files; Reverse proxy body size.
- [operator/voice-servers.mdx](https://docs.fluxer.com/operator/voice-servers/) — Plain LiveKit; With rexctl on another machine; On the Fluxer machine; Hostnames; IPv6; TURN servers; Ports and firewalls; A voice machine with its own web server; Run without the bundled voice server; Look after servers.
- [operator/with-rexctl.mdx](https://docs.fluxer.com/operator/with-rexctl/) — What it manages; Install rexctl; Install Fluxer; Day to day; Stop using rexctl; Remove Fluxer.
- [snowflakes.md](https://docs.fluxer.com/snowflakes/) — Format; Timestamps; Wire format; Pagination.
- [topics/announcement-channels.md](https://docs.fluxer.com/topics/announcement-channels/) — Converting a channel; Publishing; Following; What a copy has; Content rules; Delivery; Edits and deletions; Cleanup; Limits.
- [topics/captcha.md](https://docs.fluxer.com/topics/captcha/) — Turn the check on or off; Solve a challenge; Token format; Gated operations; Error codes.
- [topics/locales.md](https://docs.fluxer.com/topics/locales/) — Supported locales; Negotiation.
- [topics/rate-limits.md](https://docs.fluxer.com/topics/rate-limits/) — Buckets; Rate limit response object; Rate limit headers; Handling a 429; Limits enforced inside a handler; Slowmode; Gateway and media.
- [topics/uploads.md](https://docs.fluxer.com/topics/uploads/) — Choose how to upload; Request an upload plan; Upload the bytes; Complete a multipart upload; Attach the upload; Stream previews.
- [voice/index.md](https://docs.fluxer.com/voice/index/) — Media transport; Placement; Guild voice channels; Private calls; Streams; Entrance sounds; Voice activity sharing.

Inventory totals: 157 documentation documents; 576 HTTP `RouteHeader` operations.
