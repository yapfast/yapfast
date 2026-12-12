# Voice, calls and streams

Fluxer's voice is LiveKit, but its signalling is Fluxer's own, and so are its
consent rules. This crate carries the signalling and the grants; the media stack
is Yapfast's existing one, behind a neutral adapter in core, so no second copy of
LiveKit or WebRTC is linked.

## Joining

A `Voice State Update` names the guild, the channel, the mute, deafen and video
flags, and a connection id, which is what tells a reconnect's stale state from the
current one. A private call has a `null` guild. The instance then answers with a
`Voice Server Update`, whose `endpoint` and `token` are the LiveKit grant, and the
client connects with them directly: there is no second HTTP grant request.

## The grant

`voice::Grant` is the endpoint, the token and the region. `check_grant` refuses a
grant whose endpoint is not the discovered host or a subdomain of it, because the
token is a capability and one that pointed elsewhere would carry it to a host the
instance never published.

Grants expire and are replaced. `refresh` and `reconnect` are part of the type so
a replaced grant cannot leave a stale track behind.

## Joining

A grant is joined through `crates/yapfast-core/src/fluxer_voice.rs`, which
implements the `Media` trait: the endpoint and the token go to the same LiveKit
session a Matrix call uses, so a Fluxer call opens no second WebRTC, no second
microphone and no second speaker. Who is in the call and who is talking come from
the room's own events, and leaving — or dropping the call — closes it, which
releases the devices with it.

Core reaches that session through `fluxer_voice::Accounts`, a map from an
account's id to the channel its own task answers grants on. A room id names its
account (`f:<account>:g:<guild>:c:<channel>`), so a call asks *that* account for
its grant and no other: two accounts on one instance can never join each other's
calls. `Accounts::grant` waits at most twenty seconds, because an account whose
task has stopped answers nothing and a call that hangs is worse than one that says
it could not start.

## Camera and screen share

Both are the call's own LiveKit video tracks. `Session::camera` publishes the
track once and then mutes and unmutes it: LiveKit keeps an unpublished track's
sender and encoder in the connection, so publishing again would add a second one.
Turning the camera off closes the device, so nothing holds it after the person
stopped using it.

A screen share gets its own track and its own source, and turning it off
unpublishes the track and drops the capture — a share is only ever on for a while,
so its encoder goes with it rather than staying in the connection for the call's
whole life.

## Peer to peer

A private call may fall back to peer-to-peer, which needs the people in it to
agree. `p2p_allowed(consented, participants)` answers `P2pConsentRequired` unless
that was said, and `false` when there is nobody to be peer-to-peer with. The ICE
servers a grant carries have credentials, and `IceServer::redacted` is what a log
may see.

## Encryption

`voice::Answered::e2e` is `false` for every call Yapfast can join. What Fluxer
sends is a key for the room's transport, and the server holds it too, so it is not
end-to-end encryption and the window must not describe it as one. A call the
instance reports as requiring end-to-end encryption is refused with
`Failure::E2eeRequired`, by name, rather than joined and described as encrypted.

## Failures

A voice failure arrives as a typed `Failure`, not as a socket error:

| Failure | What the person sees |
| --- | --- |
| `Permission` | The call refused this account |
| `Timeout` | The call did not answer in time |
| `Full` | The channel is full |
| `Limit` | This account may send no more pictures or streams |
| `Unverified` | The account has to be verified to use voice |
| `E2eeRequired` | The call needs end-to-end encryption, which Fluxer's key is not |
| `P2pConsentRequired` | The others have not agreed to a peer-to-peer call |
| `UnknownRegion` | The region is not one this instance uses |

A code this build does not know becomes a `Permission` failure with the code in
it, which the person can report, rather than a socket error nobody can act on.

## Streams and the rest

Entrance sounds, stream publication and watch metadata, and voice-activity
privacy are typed in `voice.rs`; their UI is planned, as the readme says.

## What leaving releases

A call that ends releases everything it took, whichever way it ended:

- the camera's device, because the track is closed rather than left open;
- the screen share's capture and its encoder, because the track is unpublished;
- the microphone, which the LiveKit room owns and closes with the room;
- the account's grant channel, which is dropped with the call;
- every participant the window was showing, which is cleared before the last
  state is sent.

None of these outlives the call, and none is shared with another account.
