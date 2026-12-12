# The Gateway

## One connection per account

Each account has its own connection, its own sequence, its own resume buffer and
its own backoff. A lost line on one account is not an event on another.

## The connection

The discovered Gateway URL keeps its own query, and the connection adds

    v=1&encoding=json&compress=zstd-stream&stream=1

Compression is for the whole connection, Hello included. A decoder is therefore
made once when the socket opens and fed every frame in order: a decoder per frame
would lose the dictionary the next frame depends on. A frame may arrive in
pieces and a piece may carry more than one frame, so the decoder keeps the
partial input and hands out one frame at a time.

A stream belongs to one connection and starts again, magic and dictionary, on
the next, so every socket gets fresh codecs: reading a new stream through the
decoder the last one filled is what shows up as `Data corruption detected` after
a reconnect. The session is untouched by that, which is what a resume names.

## The envelope

Every frame is `{ op, d?, s?, t? }`. Every documented opcode has a number here,
and an opcode this build does not know is kept rather than treated as a protocol
error. Opcode 5 is reserved for the server, and nothing in this crate builds it.

## The session

`Hello` sets the heartbeat interval, and the first heartbeat is jittered into it
so many accounts on one instance do not beat together. A server heartbeat is
acknowledged at once. `Heartbeat ACK` clears the outstanding beat.

**A dispatch is acknowledged only when the tracker has applied it.** `Session::dispatch`
keeps the frame in a bounded replay buffer and returns its sequence; `Session::applied`
records it, and that is what the next heartbeat and any resume name. A duplicate,
or an event older than the acknowledged sequence, is not applied twice.

The ways a line can end are distinct:

| Ending | What happens |
| --- | --- |
| The socket closed, or the network went | Reconnect and resume, after a jittered, doubling, capped wait |
| Opcode 7, reconnect asked for | The same |
| Opcode 9 with `d: true` | Resume |
| Opcode 9 with `d: false` | Identify again; nothing may name the old session |
| The token was refused | Stop, and ask the person to sign in |
| The protocol was broken | Stop, showing what was wrong |
| The account was removed | Stop, and forget everything |

A resume replays the frames in the buffer after the acknowledged sequence, in
order, and live-only subscriptions are rebuilt after `Resumed`. When the buffer
has evicted what the instance would need, the session identifies instead, which
is honest about losing events rather than pretending to have them.

`Identify` says what Yapfast is: the operating system, `Yapfast/<version>`, and
a device name. It does not claim to be another client, and it does not copy
another client's capabilities.

Opening a room is `Lazy Request` with the visible member range; closing it
releases the subscription. A guild's whole state replaces what was kept on
`GUILD_CREATE` and `GUILD_SYNC`; every other dispatch is a delta.

## Events

Every event named in the appendix has a typed variant. One this build does not
know is kept whole with its token fields replaced, so it can be logged for
diagnostics without carrying a secret, and it changes no state. A known event
whose payload is not what was documented is a bounded `Applied::Failed`, with the
sequence left unacknowledged so a resume replays it, rather than a panic.
