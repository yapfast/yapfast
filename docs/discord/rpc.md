# Apps over RPC

Apps on the same computer talk to Discord's client over its local RPC socket: games show Rich Presence through it, and apps such as a Stream Deck's plugin mute the microphone or join a voice channel. Yapfast serves that socket itself, but not the WebSocket Discord's client also has, which StreamKit's overlay uses. [Rich Presence](people.md#rich-presence) covers the socket, its place and SET_ACTIVITY; this covers the other commands and the events of [Discord's RPC documentation](https://docs.discord.com/developers/topics/rpc).

- [What an app may do](#what-an-app-may-do), and how it's taken back
- [Commands](#commands), with [the voice settings](#voice-settings) and [game invites](#game-invites)
- [Events](#events)
- [How it's built](#how-its-built)

The socket is there whether or not the account shares its game (Settings → Game activity). While it doesn't, an app's SET_ACTIVITY is answered but doesn't show, and Discord isn't asked for its images or which application connected. It's asked once the game is shared; an activity of an application Discord can't name then doesn't show.

## What an app may do

Any program of this user may connect and show Rich Presence. Reading the account or controlling the call takes an access token, which only the person gives:

1. The app sends AUTHORIZE with its scopes. Yapfast comes to the front with [the dialog an authorization link opens](messages.md), which says which app the program calls itself and that Yapfast can't tell whether it is, and authorizes on the click. It asks each time, also with `prompt: "none"` or an `rpc_token`: any program can connect with another app's id. Authorize takes a click only a second after each request shows, and while one authorization is open another is refused, so no app can put its own under a click meant for something else. The dialog closes when its app disconnects. After one closes without a click on Authorize, apps can't ask for 5 seconds, and twice as long each time after, up to about 11 minutes.
2. The app gets Discord's `code`, trades it for a token on its own, and sends the token in AUTHENTICATE. Yapfast asks Discord whose it is with `GET /oauth2/@me`, sent with that token rather than the account's login, and refuses one for another application or account. Discord names the account only for a token with the `identify` scope. Without it, the token may be anyone's, so Yapfast takes it only on a connection whose AUTHORIZE the person clicked, and it does no more than they approved there, nor than this account let the application do (`GET /oauth2/tokens`). An app that keeps its token to connect without asking needs `identify`. A token that's no good answers 4009: when Discord can't be asked it's 1001, and after 60 tokens within ten minutes, 5011.
3. Each command and event then needs a scope the token has, or answers 4006.

Discord gives the `rpc` scopes only to apps it approved and their testers. When the person deauthorizes an app in Settings → Connected Apps, Discord says so with OAUTH2_TOKEN_DELETE, or OAUTH2_TOKEN_REVOKE for one token, and Yapfast closes the app's connection with 4003, as it does when the token runs out. When the account stops or changes, its apps are disconnected. A new gateway session doesn't repeat what was taken back while Yapfast was offline, so Yapfast asks about each app's token again then. It also asks when a token is revoked and the app's own names no account, as it may be another account's. Meanwhile commands that need a scope answer 1001, and events and earlier commands that need one wait. If the token gives less than before, the connection closes too. These checks don't count toward the 60; when Discord can't be asked, Yapfast tries again after a second, then less often, up to a minute apart.

## Commands

| Command | Scope | What Yapfast does |
| --- | --- | --- |
| AUTHORIZE, AUTHENTICATE | | [As above](#what-an-app-may-do) |
| SUBSCRIBE, UNSUBSCRIBE | the event's | [Events](#events) |
| GET_GUILDS, GET_GUILD, GET_CHANNELS | `rpc` | From the account's snapshot; channels its roles hide are left out |
| GET_CHANNEL | `rpc`, or for a server's `guilds` or `guilds.channels.read`, or for a DM those and `dm_channels.read` | With who is in its call, and with `messages.read` its last 50 messages, or none if they don't load; they stay unread, and are the same when asked again within five seconds |
| GET_SELECTED_VOICE_CHANNEL | `rpc` or `rpc.voice.read` | The call on this device |
| SELECT_VOICE_CHANNEL | `rpc` | Joins or leaves a Discord call; in another one, a Matrix call too, joining needs `force`, or answers 5003. `navigate` shows it too. Answers as GET_CHANNEL |
| SELECT_TEXT_CHANNEL | `rpc` | Opens the channel, or the friends page for `null`. Answers as GET_CHANNEL |
| GET_VOICE_SETTINGS | `rpc` or `rpc.voice.read` | [Voice settings](#voice-settings) |
| SET_VOICE_SETTINGS | `rpc` or `rpc.voice.write` | The same |
| SET_USER_VOICE_SETTINGS | `rpc` or `rpc.voice.write` | Someone's volume and mute, as from their menu, and their pan, at most until Yapfast closes |
| SET_CERTIFIED_DEVICES | | While that app is connected and one of its microphones is the one chosen, Yapfast leaves out what the microphone says it does itself of echo cancellation, noise suppression and gain control |
| SEND_ACTIVITY_JOIN_INVITE, CLOSE_ACTIVITY_REQUEST | | [Game invites](#game-invites) |

A `timeout`, in seconds up to 60, waits for a server or channel the account doesn't list yet. Other commands of Discord's client, which its documentation leaves out, answer 4002.

### Voice settings

They're the ones of Settings → Voice & Video. Volumes are the sliders' percentages, and the device `default` is the system's own. Muting and deafening act on a Discord call as its buttons do, and out of a call they say how the next one starts, as the account card's buttons do. In a Matrix call they're refused, and read as how the next call starts. A mute, deafening or device that doesn't show within six seconds answers 1000, as an unmute does when no microphone opens. Device changes take effect in the order they were sent, and nothing else waits for them, not even in the same command: the rest of it holds also when the device is refused. Only an unmute or undeafening sent with another input device waits for it, so that the one chosen before doesn't open: it isn't made if the device is refused, or if a mute or deafening came since. `automatic_gain_control` off turns off WebRTC's gain control in Discord calls and evening out the voice; turning Even out your voice on in Settings brings both back.

As Discord documents, one app at a time changes them, people's own included, and when it disconnects each goes back to how it was before the app's first change, unless the person or a plugin changed it since. That includes muting: a microphone the app muted opens again, unless the person muted, unmuted or deafened since. Undoing a mute doesn't undeafen what the app didn't deafen. When Yapfast ends the connection itself (the token was taken back or ran out, or the account stopped or changed), what decides how open the microphone is stays as the app left it: mute, deafening, input mode, release delay, threshold, input device and input volume. The rest goes back, the speakers after the account stopped or changed the next time voice is used. If Yapfast ends first, they go back at its next start. Settings → Voice & Video → Advanced → Undo apps' voice changes when they disconnect turns this off (`undo_app_voice` in `layout.json`): then changes stay and any number of apps can make them. Unlike Discord's client, Yapfast doesn't apply an app's earlier changes again when it reconnects; the app sets them itself.

Yapfast has no setting for `echo_cancellation`, `silence_warning` and `mode.auto_threshold`, and records `mode.shortcut` only in its own settings, where the desktop may have to allow it. Changing one of these is refused with 4000, and then nothing else in the command changes either. Sending back the value that was read is fine, so an app can change one field of what it got.

### Game invites

Someone who asks to join the game an app shows writes a DM with a message activity of type 5. The app hears ACTIVITY_JOIN_REQUEST, and answers with SEND_ACTIVITY_JOIN_INVITE, which sends an invite to the activity's party into that DM, or with CLOSE_ACTIVITY_REQUEST, which drops the request. Only someone who asked can be invited (4012 otherwise), as these commands take no token.

## Events

| Event | Scope |
| --- | --- |
| CURRENT_USER_UPDATE, ACTIVITY_JOIN_REQUEST, ACTIVITY_INVITE, ENTITLEMENT_CREATE, ENTITLEMENT_DELETE | |
| GUILD_STATUS, GUILD_CREATE, CHANNEL_CREATE, VOICE_CHANNEL_SELECT | `rpc` |
| VOICE_STATE_CREATE, VOICE_STATE_UPDATE, VOICE_STATE_DELETE, VOICE_SETTINGS_UPDATE, VOICE_CONNECTION_STATUS, SPEAKING_START, SPEAKING_STOP | `rpc` or `rpc.voice.read` |
| MESSAGE_CREATE, MESSAGE_UPDATE, MESSAGE_DELETE | `rpc` and `messages.read` |
| NOTIFICATION_CREATE | `rpc` and `rpc.notifications.read` |
| RELATIONSHIP_UPDATE | `relationships.read` |

Messages leave out `content_parsed`. An app hears changes from when it subscribes, not how things are then. Once the account no longer sees a server or channel, the subscriptions about it end without a word, and the app subscribes again if it comes back. Large servers send their messages only to those who ask, so Yapfast subscribes to a server while an app follows MESSAGE events in it. NOTIFICATION_CREATE follows the account's notification settings. VOICE_CONNECTION_STATUS comes as the connection changes and, while connected, every five seconds with new pings. SPEAKING events are of the call on this device, as only it carries audio.

ACTIVITY_JOIN and ACTIVITY_SPECTATE can be subscribed to, as games do when they start, but never come: Yapfast has no Join button on game invites, and Discord took spectating out of its own client.

## How it's built

`rpc.rs` in `crates/yapfast-discord` holds the socket, the frames and Rich Presence. `rpc/control.rs` is one client's other commands and events, `rpc/topics.rs` lists the events with their scopes, and `rpc/shapes.rs` makes Discord's objects. Messages and other gateway events are copied to RPC clients (`Tap`) only while one follows them.

That crate knows nothing of the call or the window, so `rpc_client.rs` has the trait `Application` for both, which the core's `discord_rpc.rs` implements. It reads the call and the settings where they are, without the window's thread. What changes something goes to `application/rpc.rs` as `Event::Rpc` or `Event::RpcAuthorize`, and settings the window keeps go on to it as `Effect::VoiceSettings`, which plugins' `voice.set` uses too. The app gets its answer once the window kept them. `application/rpc.rs` also notes what each setting was before the app changed it (`Borrowed` in `voice_settings.rs`), and the window keeps that in `layout.json` as `borrowed_voice`.

`scripts/test-fake-discord over_rpc` runs an app against [the fake](../../testing/fake_discord.ts).
