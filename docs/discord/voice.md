# Discord voice

The gateway voice state reports denied speaking permission through `suppress`.
Yapfast keeps this separate from self-mute and moderator mute. The microphone
stays closed in a stage's audience, including while an invitation to speak
is pending. Discord clears `suppress` on invitation, but its client still
treats the listener as muted until `request_to_speak_timestamp` is null.
Only the gateway can confirm that this session is a speaker. A participant
list from the voice server alone keeps the microphone closed on a stage.
Once confirmed, the microphone opens unless muted. It closes again on
returning to the audience. Yapfast has no control to accept an
invitation yet.

Scope for the beta:

- Server voice channels: join, leave, a participant list, speaking indicators,
  mute, deafen and per-person volume.
- DM and group DM calls, both incoming with ringing and outgoing.
- One connection at a time across Yapfast and Discord. Joining Discord voice asks
  to leave a Yapfast call, and the other way round.
- The same devices, push-to-talk, voice activation, echo cancellation and
  voice leveling as Yapfast calls. Noise suppression is DeepFilterNet, or
  RNNoise, rather than WebRTC's, as described under Microphone below.

Clicking a voice channel joins through the same voice dock and one-call rule as
Matrix voice, and, as Discord's client does, without showing the call: a second
click on the channel, or its line in the dock, does that. Discord's client goes
to the channel as it joins only when its chat has a mention, where it opens the
chat, and from buttons that say so, such as Join Voice on a voice channel's
popout, which Yapfast doesn't have. Calls start with the microphone on unless
Settings turns that off, mute and deafen show in Discord, and a voice gate
sends audio only during speech. Audio goes through `audio_io.rs`, using
PulseAudio or ALSA on Linux, WASAPI on Windows and Audio Queue Services on macOS,
and libwebrtc's processing module; see the
[Windows guide](../windows-beta.md#discord-voice-on-windows) for what's been checked there.
davey's change for Go Live groups is described in
`vendor/davey/README.yapfast.md`.

Linux selects PulseAudio (including PipeWire-Pulse) when its client libraries
and server are reachable on first audio use. Otherwise it opens PCM devices
through ALSA, including the configured default PCM and available device hints.
If the configured default PCM cannot open, Yapfast tries ALSA's `sysdefault`.
The choice lasts until Yapfast restarts. Calls, microphone tests, notification
sounds, and voice messages use the selected backend. Capturing other
applications' sound during Go Live requires PulseAudio or PipeWire-Pulse.

As Discord's client does, Yapfast fetches Discord's RTC probe addresses 1 to
31 seconds after connecting and every 6 hours after, and measures UDP
round-trip time in parallel when its ranking is missing, over an hour old,
or the regions offered changed. It ranks responding regions by the median
of up to three probes per region, for up to 8 regions, and keeps the ranking
for the whole run. Each voice state update in a channel names the ranking,
followed by unmeasured regions from READY's geographic order, or that order
alone until there is a ranking, as `preferred_region` and
`preferred_regions`. Joining never waits for measurements. Discord assigns
the endpoint and applies channel overrides or an ongoing call's existing
allocation.

Discord may move a call to another voice server, saying so with a new
`VOICE_SERVER_UPDATE` while the call is connected. Yapfast connects the call
there and it goes on. The old server may drop the connection before that
word comes, so a dropped connection waits five seconds for it before the
call ends. Someone moving the account to a channel on another voice server
goes that way: its voice state names the channel, the old server closes the
connection with 4014 or 4022 (the old call terminated), and
`VOICE_SERVER_UPDATE` follows some 40 ms later. The call's connection
keeps its media and waits those five seconds for the move. It reports a
disconnect to the window if the wait expires. A stream moves the same way,
with a new `STREAM_CREATE` and
`STREAM_SERVER_UPDATE`: sharing sends to the new server, after waiting up to
five seconds for it when the old connection ends, and watching connects again.

A call whose session expires (4006 or 4009) drops the old transport and
asks the gateway for a fresh assignment once, after half a second. A new
READY also replaces the assignment, even when the window missed the
offline snapshot. RESUMED keeps it. Leave interrupts the wait. The call
shows as reconnecting meanwhile, and the mute and deafening stay as they
were, as in Discord's client; the preferences for joining calls don't apply
again. Sharing and cameras go off. A failed retry leaves the channel
available to join manually.

Voice WebSockets use the URI host for TLS and the system trust store.
Before sending a voice identify or resume, a transient failure opening the
socket gets two more attempts after 250 and 750 ms, each on a fresh
connection with a four-second timeout. Certificate failures are terminal.
A call under way that still can't reach its voice server keeps trying
within its three recovery attempts.

A join that fails says why in the dock. Discord's gateway errors are
sentences of their own ("Discord disconnected while joining voice."); a
voice server that fails says the step: "Couldn't connect to Discord voice:
the voice server didn't answer address discovery, asked 5 times over 5 s.",
where address discovery is the UDP exchange a firewall or VPN may block. The log has a warning at the
default level with the whole chain of causes, whether it was a server's
channel or a DM, and the step: asking Discord, or connecting to its voice
server. A join that times out (Discord sent no complete answer in 15 s) also
logs, without ids, which half of the answer came (this session's voice state in
the channel, the voice server), this session's voice states for no channel or
another, other sessions' voice states, and voice servers still being allocated.
A stream that can't start or be watched logs its chain the same way.
`a_call_that_cant_connect_says_why` checks it, with the fake's voice server
ignoring address discovery (`POST /_control/voice-discovery?off`).

The account may be in voice on another client too, such as Discord's app on
a phone. Yapfast tells that client's voice state from its own by the
`session_id` it carries: READY's is this gateway session's, and a voice
state with another is the other client's. The voice channel lists the
account there as Discord does: dimmed until hovered, without its icons, with
the tooltip "Connected on another client". Joining here takes the call over,
from the channel's row, from Move to in the account's menu there, or by
[dragging it onto another channel](servers.md#dragging-someone-to-another-voice-channel),
and the join waits for a voice state of this session. When the other client
joins voice, Yapfast's call ends without sending op 4 with no channel, which
would end the other client's call too; Yapfast sends that only for a join under
way or a voice state of its own session.

Camera video works in server voice channels and DM calls; see
[Camera video](#camera-video). Go Live is in [go-live.md](go-live.md).

Since March 2026, Discord voice requires its end-to-end encryption, DAVE, and
[rejects clients without
it](https://support.discord.com/hc/en-us/articles/38749827197591-A-V-E2EE-Enforcement-for-Non-Stage-Voice-Calls).
[davey](https://github.com/Snazzah/davey) (MIT) implements DAVE in Rust. Calls
run on Yapfast's own voice connection, the one Go Live uses, rather than
[songbird](https://github.com/serenity-rs/songbird); [How calls carry
video](#how-calls-carry-video) says why.

Yapfast's current audio path runs inside LiveKit's libwebrtc. Discord voice
needs its own Opus encoding and decoding plus the same audio processing.
libwebrtc's device module can't be reused outside a LiveKit room: it hands
captured audio straight to WebRTC and only plays remote WebRTC streams. Its
audio processing module can, through
`livekit::webrtc::native::apm::AudioProcessingModule`. So Discord voice gets a
small path of its own: `audio_io.rs` for the microphone and speakers at 48 kHz,
the processing module for echo cancellation and gain (noise suppression is
DeepFilterNet; see [Microphone](#microphone)), then Yapfast's voice connection
for Opus and DAVE. Feed the speaker mix to the processing module's reverse
stream so echo cancellation has its reference.

Opus comes from the libopus inside Yapfast's libwebrtc archive, called directly
(`yapfast_discord::opus`), not from a crate such as `opus2` that builds a
libopus of its own: two copies of the same symbols risk a clash when
linking, particularly with MSVC on Windows.

## How long a channel's call has gone on

As in Discord's client, a voice channel with people in it says in the
channel list how long its call has gone on, counted from when its first
person joined: `<1m`, `42m`, `1h 05m`, `2d 3h`. Discord keeps that time,
not Yapfast. Opening a server asks for its voice channels' start times with
op 43 (Request Channel Info, `fields: ["status", "voice_start_time"]`, the
web client's own request, whose statuses Yapfast doesn't use), once a
session, and again when the server comes back from an outage or is joined
again; a new session asks again only for the server on screen, and the
others as they're opened. Discord answers with CHANNEL_INFO, which lists the
server's channels with a time on each busy one; a voice channel without one
is quiet. Then it sends VOICE_CHANNEL_START_TIME_UPDATE when a channel's
call starts or ends.
CHANNEL_INFO is documented with an ISO 8601 time and the update with Unix
seconds, so the tracker reads either. A channel that empties stops showing
its time at once, though Discord's word that its call ended may come after.

The time is to the minute, and may run a little over a minute behind, so
the list redraws once a minute rather than each second. It reads
`ActivityClock`, the window's one clock, which ticks every 15 seconds while
a busy channel's row shows one and nothing else needs it, once a second
while a profile times an activity, and not at all otherwise; the rows read
its minute, which changes only as the minute turns.

## Who is in a voice channel

Discord reports who is in every voice channel, and the channel list shows
them under each one without joining it, a hidden one's too while the list
shows hidden channels. As in Discord's client, pointing at
a busy voice channel's row also opens a card beside it: a line summing the
channel up, "3 people · 1 live · 1 camera", then each person with their
camera and LIVE marks, the first eight and how many more. It comes from the
voice states the gateway already sent (`self_stream`, `self_video`), so it
asks Discord nothing; `voice_roster` in yapfast-core counts them. This
account on another client is dimmed there without its marks, as under the
row. The card follows the channel while it shows, moving with its row as
people above join or leave. It goes as the pointer leaves the row, and stays
away after a click, a drag or the row's menu until the pointer comes back; it goes too as
the list scrolls or shows another server, as a dialog, the quick switcher
or a ringing call covers the window, and as its channel empties, is deleted
or is filtered out by the channel search.

## Who is in voice, and where they went missing

The gateway says who is in each voice channel: READY_SUPPLEMENTAL's voice
states for each server (and READY's, should a server there carry them),
GUILD_CREATE's, VOICE_STATE_UPDATE, and for large servers this account
doesn't watch, PASSIVE_UPDATE_V2's updated and removed voice states (V1's
lists everyone in voice there). DM and group DM calls come in CALL_CREATE,
CALL_UPDATE and CALL_DELETE. `service/tracker.rs` keeps them, and snapshots
list them under each voice channel and in the call.

While Yapfast is in a call, the call's voice server says exactly who is
connected to it: op 11 names those who connect (everyone already there when
the call connects), op 13 those who leave, and speaking (op 5) and video
(op 12) messages name a user too. The call keeps that set
(`voice::Call::connected`), and Yapfast passes it on to the gateway's
snapshots (`Discord::heard_in_call`), which list in the call's channel anyone
connected whom the gateway's voice states miss: by the name and avatar
Yapfast knows for them, or as "Discord user", neither muted nor deafened.
The sidebar under the channel and the call's participants both show them.
Once the gateway reports them, its voice state stands; op 13, a move to
another channel and the end of the call take them out. The set outlasts a
new gateway session, so people stay listed while READY's voice states come
again.

To see where someone went missing, `YAPFAST_LOG=yapfast_discord::voice_presence`
turns on debug logs for only this (`YAPFAST_LOG=debug` turns on all of
Yapfast's). Each voice state the tracker applies that joins, moves or
leaves someone logs its server, channel, user and event (`from=`), and each
READY, READY_SUPPLEMENTAL, GUILD_CREATE, PASSIVE_UPDATE_V1/V2 and
CALL_DELETE logs how many voice states it carried or removed per server; the
call's voice connection logs the users op 11, op 12 and op 13 name. They
carry ids only, no messages. `lists_who_the_voice_server_says_is_in_the_call`
checks the list against the fake, whose `POST
/_control/voice-clients?user=ID` sends op 11, and with `&left` op 13.

Pointing at someone under a voice channel says how long they've been in it,
"In voice for 12m", in a tooltip, from when Yapfast saw them join: a
VOICE_STATE_UPDATE that puts them in a channel they weren't in sets the
time (`VoiceMember::joined`, then `VoicePerson::joined`), one that changes
their state in place keeps it, and those already there when a session's
READY, GUILD_CREATE or PASSIVE_UPDATE listed them have none, so their row
says nothing. Discord sends no join time; the tooltip is made as the pointer
arrives, so no clock ticks for it.

## The call's channel line

As in Discord's voice panel, the dock's line under the status ("gen ·
End-to-end encrypted") is a link to the call: a server's voice channel opens
on its server showing its call, and a DM's or group DM's call opens its DM,
the friends list included. While the call's channel or DM already shows, its
chat beside the call included, it does nothing rather than reopening it.
It's underlined with a pointer while hovered, and takes the keyboard's focus
as the dock's buttons do, underlined while focused, Enter or Space following
it. The status and the signal icon open the connection details instead.

## Who's in the call

With Settings › Appearance's "Show who's in the call under Voice
Connected" turned on (off by default, kept in `layout.json` as
`dock_people`), the dock lists who else is in the call under its status, so
they can be seen from anywhere in the app: up to eight rows, each with the person's picture
(ringed while they speak), their name (bold while they speak) and their mic
and headphone marks (red when the server set them), faint while their
connection is gone, then "and N more". A click opens their profile and a
right click their voice menu, as from their tile. This account isn't listed,
and alone in the call there is no list.

The named list is Yapfast's own; that it's opt-in and off by default follows
Discord, whose voice panel has only an opt-in row of faces (from its client's
code): "Show Voice Users" in the menu on the panel's channel line turns it
on, saved in the synced setting `debug.rtcPanelShowVoiceStates`, off by
default. Yapfast's switch is its own and isn't synced. That row is one line of
24 px avatars without names, each with a speaking ring, one status icon and
a tooltip with the name and status; it fits as many as the width allows,
with a "Show All Users" button for the rest, and leaves out the current user
as Yapfast does.

## Connection details

As in Discord's voice panel, the dock's status has a signal icon graded by
the call's connection, and hovering it or the status shows the last ping
("42 ms"). A click on the signal or status opens the details with a
Connection tab with a graph of the ping over the last five minutes, the
connected voice server’s name, average and last ping, and outbound packet
loss. While the call is end-to-end encrypted with someone else in it, a
Privacy tab shows the voice privacy code in six groups of five digits,
with a button that copies it. Discord's client shows its graph only in developer
mode; Yapfast shows it to everyone. A notice at the bottom says "End-to-end
encrypted" while DAVE encrypts the call's frames, and "Secure connection"
otherwise, as Discord's does; the dock's detail line says the same.

The ping is the voice gateway's heartbeat round trip, from op 3's nonce,
the time it was sent, until op 6 echoes it, as Discord's web client
measures it. Heartbeats go every 5 s rather than the 13.75 s the server
asks, as that client caps them, and the call keeps the last 60 pings, 120
bytes. The average is over all of them; Discord's client averages its
oldest 20. The loss rate comes from the RTCP receiver reports Discord's
server sends about this account's audio and camera: the packets reported
lost between two reports, out of those expected, summed over both, as
Discord's client sums its outbound streams. It's 0 while nothing is sent,
and unknown until two reports came. The grades are Discord's: bad past
500 ms or 10% lost, average past 250 ms or 5%, fine below; the icon is
grey until the first ping.

The call's thread writes these into `yapfast_discord::call_stats::CallStats`.
Yapfast copies the pings out only when the tooltip opens and each second while
the popout is open. The state the UI refreshes from changes only when the
grade or the encryption does. `talks_to_the_fake_server` checks the ping and
the loss are measured.

While this account's screen is live, a Stream tab says how it goes out:
the encoder and where it runs ("NVENC on the GPU", "x264 on the CPU"), the
codec Discord chose, what's captured and its size before it's fitted to the
stream ("2560×1440 screen"), the size and frame rate sent, the bitrate sent
over the last second beside the one aimed for, which follows what the uplink
carries ([Go Live](go-live.md)), the keyframes viewers asked for, and the
packets sent and how many of them were resent. While this account watches a
stream, the tab says how it comes in: the decoder ("dav1d on the CPU"), the
codec, the size and pictures decoded a second, the bitrate received, and
since watching began the packets received, those lost even after asking
again, those a resend brought back, the keyframes asked for, and the frames
dropped because they wouldn't decrypt or decode or the decoder was behind.
With both, each comes under its name. Discord's client shows its stream's
numbers only in developer mode. "Copy diagnostics" copies the build, the
system, the connection's numbers and each stream's rows as text for a bug
report, never the privacy code.

The stream worker reports them once a second (`Report::Sending` while it
shares, counting what `StreamSender` sends; `Report::Receiving` while it
watches, from what `StreamReceiver` tallies and copies out each second); the
call keeps the last of each beside its own numbers, without refreshing the
UI's state, and the popout reads them as it reads the pings. A report more
than 3 s old means the stream stopped, and its rows go. `talks_to_the_fake_server`
checks the bytes and packets counted and a resend, and the watching tests
the receiving tally.

Matrix calls don't have these yet. LiveKit's SDK measures its signal
connection's round trip but doesn't expose it, and `Room::get_stats`
serialises all of WebRTC's statistics to JSON and parses them back, too much
to run every few seconds for a graph. A Matrix call's detail line says
"End-to-end encrypted" while LiveKit encrypts its frames.

## How calls carry video

Calls run on the connection Go Live uses (`voice_connection.rs`, shared by
`stream_connection.rs` and `call_connection.rs`), not on songbird with video
added. Video in songbird would have meant patching most of its driver, which
speaks version 4 of the voice gateway and has DAVE for Opus only, and keeping
those patches through its releases, while Yapfast already had a version 8
connection carrying video with DAVE. It also leaves one libopus, libwebrtc's.
`yapfast_core` drives a call through `Call`, `Microphone`, `Track` and
`Listener`, and the fake voice server exchanges audio both ways to test it.

A call's connection sends Opus stereo in its music mode, at 128 kbit/s
unless [Voice modules](#voice-modules) change it, 20 ms a packet, with five silent frames when the microphone pauses, as Discord's
clients do. It marks speaking with op 5 when it starts. A tick with less than
20 ms of the microphone waiting, as when the microphone's thread is held up,
sends nothing, and what waited goes in the next packet: others' clients
conceal the missing one, which sounds smoother than a frame cut short with
silence. The RTP timestamp
goes on 20 ms every tick, sending or not, as a microphone's clock does.
WebRTC's jitter buffer (NetEq), which Discord's clients play others through,
compares packets' arrival times with their timestamps, so with a timestamp
that stopped during pauses, every packet after a pause looked as late as the
pause was long, and the start of speech was held back by up to half the pause
(`decision_logic.cc`, `packet_arrival_history.cc` in NetEq's source). When the
voice gateway drops, the connection resumes with op 7, and connects again
from scratch if resuming fails. Temporary transport failures and voice server
crashes can use the rest of the call's three-attempt recovery limit, with
increasing delays. On Windows this includes Winsock error 11001 when looking
up the voice server during recovery. Rate limits and terminal close codes end
recovery on that server assignment. Leaving or moving the call interrupts
recovery. A connection that stays up for a minute resets the retry limit.
On Windows, a full UDP send queue (Winsock error 10055) drops that packet
during an established call. The call keeps sending subsequent packets.

### Playing what others say

In an active Discord DM or group DM call, the More menu shows Region as
Automatic until someone chooses a region. Participants can use it to change
the region for the entire call. Copy diagnostics includes the chosen region.

On Windows and Linux, Voice & Video settings can request network priority for
outgoing Discord call packets. Voice and camera share this socket. Go Live
uses a separate connection. The setting is off by default and takes effect
when a new call connection opens. Windows uses qWAVE and Linux
marks the packets with DSCP 46. The call continues normally if the OS
rejects the request. Network equipment decides whether to honor the priority.

Received audio waits in a jitter buffer per speaker (`Speaker` in
`call_connection.rs`). Playing starts once 60 ms has arrived, and each 20 ms
tick of the call's thread decodes one frame from everyone and mixes them
(`Hearing` in `discord_audio.rs`). A packet that hasn't come yet plays as
Opus's loss concealment, and the packet itself plays next when it comes, so
nothing is cut; a packet lost while the next has come is rebuilt from the
next one's forward error correction. A packet that has come but that Opus
can't read, or that decodes to nothing, is concealed the same way, so the
sound carries on rather than leaving 20 ms of nothing in a word. A speaker's
audio plays to its end: the
five silent frames Discord's clients send as they stop, and a speaking
message saying they stopped, change nothing, and only after 100 ms with no
packets do they drop out of the mix until they speak again.

A packet that DAVE drops, such as an unencrypted frame in an encrypted call
outside a transition, plays as nothing rather than as a lost frame to
conceal. NetEq plays by timestamp, so Discord's clients never conceal those
frames. Some senders' streams carry such packets between their sealed frames,
one for every frame or bursts of 50 at once, and counting each one as lost
played those speakers at half speed or cut them out. A dropped packet that
held 20 ms of its own, though, its RTP timestamp the one that follows what
played and the next packet to play's later, is concealed in its place, as
NetEq conceals it: played from the next packet instead, everything after
came 20 ms early and the cushion against late packets ran out. Dropped
packets alone never start a speaker who has stopped, however many pile up,
as from someone whose frames stopped decrypting. The log line "dropping a
speaker's audio" gives the first such packet's size and Opus TOC byte. After
an upgrade from transport-only encryption, unencrypted frames pass for 10 s,
libdave's transition expiry, and all along a pending downgrade.

The 40 ms that waits once playing has started is the cushion against late
packets. When more than that waited for a whole second, as a sender whose
clock runs fast makes it, one frame quieter than -50 dBFS is skipped, and
any frame once four more wait. The skipped frame fades into the next over
5 ms so the skip doesn't click. Counting the cushion as surplus, or taking
frames under -40 dBFS as quiet, cut the end of words: the first quiet frame
after a second of speech is usually a word dying away.

Before a tick plays, it reads the packets waiting in the socket, up to 64 of
them and for at most 2 ms; what's left is read between ticks. After a stall,
the ticks missed run at once, and would otherwise run before those packets
were read, concealing audio that had come. The 2 ms keeps the reading from
holding up the next tick's microphone, whatever a packet costs to read.

The mix goes through a queue of up to four frames to the speakers' thread,
which keeps 60 ms queued at the device, and skips a frame quieter than
-50 dBFS when frames have waited to spare for a second, as the speakers'
clock and the call's drift apart. The call's thread and the speakers' thread
raise their priority as they start (`audio_io::raise_thread_priority`): on
Windows they join MMCSS's "Pro Audio" task, as Discord's and browsers' audio
threads do, so a game using every core doesn't hold them up past the 40 ms
the speakers have queued. On Linux they ask for `SCHED_FIFO` at priority 10,
below PipeWire's, which works where the user's limits allow real-time
priority, as PipeWire's set them for its group; otherwise they stay as they
were. The microphone's thread, which runs the noise suppressor, raises its
priority a step below theirs (`audio_io::raise_capture_priority`): MMCSS's
"Audio" task on Windows, `SCHED_FIFO` at 9 on Linux. Above every ordinary
thread, a stream's x264 encoder or a game on a weak processor doesn't hold it
up past the microphone's buffer, which others hear as a robotic voice; see
[Microphone](#microphone) for how it catches up when it's held up all the
same. Each thread logs at info level, once as it starts, whether it was
raised ("an audio thread raised its priority", with `thread` `call`,
`speakers` or `microphone`) or why not. `YAPFAST_VOICE_NO_PRIORITY` leaves
them at normal priority (see [Troubleshooting](#troubleshooting)).

While a call goes on, Yapfast holds `audio_io::FullSpeed`: on Windows the
process opts out of power throttling (`SetProcessInformation` with
`ProcessPowerThrottling`, clearing `PROCESS_POWER_THROTTLING_EXECUTION_SPEED`
and `PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION`), as Windows 11 may
otherwise run a minimized or hidden window's process at EcoQoS, on efficient
cores at a low clock, and asks for a 1 ms timer (`timeBeginPeriod`), so the
call's 20 ms ticks come on time rather than on Windows' 15.6 ms clock. The call
ending gives both back. Linux has neither.

Before it selects the protocol, a connection, a call's or a stream's, learns
its public address and port with UDP address discovery: a 74-byte ask, which
the voice server answers with them. A lost packet would otherwise end the
connection. It first retries after 250 ms, then spaces the remaining
requests across the five-second window. It makes up to five requests and
takes the first valid answer.
After five asks without one, five seconds, the connection fails with "the
voice server didn't answer address discovery". At the default log level, an
answer to a later ask logs at info ("address discovery answered on attempt 3
of 5"), and giving up logs a warning with the number of asks.

Where Settings → Advanced → Network says to send packets before joining a
call (`net::Prime`, off by default), the socket sends them to the voice server
first, the person's own packet if they set one and then `00` and `01` by
default, and waits 50 ms before the first ask, as Discord Drover does: a
filter that blocks flows opening with the discovery ask sees another flow.
The fake lists the short packets and each ask at `GET /_control/voice-primes`.
Where the same section names a proxy (`net::Proxy`), the voice gateway's
WebSocket opens through it, as the main gateway's, linking's and every HTTPS
request do (`websocket.rs`); the call's UDP doesn't.

## Camera video

Turning the camera on in a call does what Discord's clients do: the main
gateway's voice state says `self_video`, and the call's connection announces
the camera with op 12, its video and RTX SSRCs (those op 2 assigned) and one
stream at rid "100", at most 1280×720 and 30 frames a second. Discord's
clients offer a second layer at quality 50; Yapfast sends one, as its Go Live
does. Turning it off sends op 12 again with a video SSRC of 0 and no
streams. Yapfast offers H264 to encode, as for Go Live, and both H264 and VP8 to
decode. The camera's pictures go to x264 on the camera's own thread, at Go
Live's lighter effort and 1.5 Mbit/s, and each frame to the call's thread, which encrypts it with DAVE
and sends it as Go Live's packetizer does: sender reports, a resend from RTX
for each NACK, and a keyframe when someone asks with a PLI. A frame the
call's thread can't take in time is dropped, and the next one is a keyframe.

The others' cameras arrive the same way round. Op 12 says who films on which
SSRC, and Discord forwards a camera only to those who ask for it with op 15
("media sink wants"): `{"any": 0, "<video SSRC>": quality, "pixelCounts":
{...}}`, quality from 0 to 100. The sender films at the quality asked of it, on a
ladder Discord's clients work out from 1280×720: 100 is 1280×720 at up to
2.5 Mbit/s, 90 896×504, 80 672×378, 70 640×360, 60 512×288, 50 416×234 at
264 kbit/s, down to 20. Yapfast asks for each camera whose tile is in
sight as Discord's desktop app does, with the tile's pixels (physical
pixels, at the window's scale, whichever way the camera's frames come): while more
than one camera films, the tile in focus at 100; in a call with one other person, the first step larger
than the tile, as far as all the cameras fit in 1280×720 together; in a
larger call, the largest step at which they fit (90 for two cameras, 80
for three). Any other camera, 0. Frames come together as Go Live's
do (reordering, NACK, a PLI after a loss) and are decrypted with the
sender's DAVE key. Whole frames go to one thread, `yapfast-discord-video`,
up to 48 waiting, as a repaired gap hands on a second's frames at once,
which keeps an FFmpeg H264 or libvpx VP8 decoder on one thread for each
camera in sight, and writes each picture straight into the tile's feed at the
tile's size. A tile that leaves the screen loses its decoder within a second,
and its buffers at once; a new decoder starts from a keyframe. The others'
voice states say `self_video`, which marks them with a camera in the channel
list and gives their tile a feed.

A phone films in its sensor's orientation, on its side when held upright,
and says how to turn each frame in the RTP header extension
`urn:3gpp:video-orientation` (CVO), which Discord's native clients number 4
(their WebRTC SDP says 13; see docs.discord.food, Voice Connections). Its
byte is `0000CFRR`: quarter turns clockwise in `RR`, a left-right flip in
`F`, and the front or back camera in `C`, which changes nothing shown.
libwebrtc sends it on a frame's last packet while the frame isn't upright,
and once more when it turns back, so `rtp::parse` reads it from the
one-byte (or two-byte) extension elements and `call_video.rs` keeps the
last one each camera gave and hands it on with each frame. The decoding
thread then fits the upright picture in the tile: a half turn or a flip
works in the frame's own buffer, and a quarter turn scales the picture as
it came into a buffer of the shown size, which it keeps while frames come
turned, and turns it from there. An upright frame costs nothing more. The
tile's image fits the upright picture, a portrait one with bars at its
sides.

`talks_to_the_fake_server` checks cameras both ways in a server's voice channel
and in a DM call, against the fake's. `testing/measure_discord_cameras.py`
measures a call with cameras; see [measurements](../measurements/README.md).

## DM calls

A DM or group DM has a call, as in Discord. The phone in its header starts
one, or joins the one going on, through the same voice dock and one-call
rule as a voice channel. Joining sends op 4 without a server, naming the DM
as the channel; VOICE_STATE_UPDATE and VOICE_SERVER_UPDATE come back without
a server too, the latter with the channel's id, and the voice connection
identifies with the DM's id where a server's call gives the server's. Yapfast
keeps those voice states under the server `@me`, as DM room ids do.

Discord sends CALL_CREATE, CALL_UPDATE and CALL_DELETE for the DMs' calls,
including one for each call going on when Yapfast connects (the
AUTO_CALL_CONNECT capability Yapfast already asks for). Each names whom the call
rings. Starting a call, rather than joining one with someone in it, rings the
others with `POST /channels/{id}/call/ring` and no recipients, once Discord
has reported the call: it rings only in a call it knows. Calling and ringing
are allowed separately. In a DM, Yapfast rings a friend at once and anyone else
only when `GET /channels/{id}/call` says they're `ringable`, as discord.py-self
does; otherwise, or when Discord refuses, the call says so until someone
comes, and the other person sees the call only in the DM. Yapfast plays a soft
ringback while nobody has come. People
being rung show in the call faded, "Calling...", until they answer or Discord
stops ringing them.

A call ringing this account shows a card at the top of the window with the
DM's picture, Decline and Accept, and Yapfast rings: a rising arpeggio
in the sound set chosen (`ring.rs`), played through `audio_io.rs` on the call's
speakers until the call is answered, declined or stops ringing. While Yapfast isn't in
front a desktop notification says who is calling. On Do Not Disturb the card
shows without the ring or the notification. Accepting joins, leaving any
other call without asking, since answering already chose, and leaves what's
on screen as it was, as Discord's client does for a voice call: the call shows
in the dock, whose channel line opens the DM.
Declining posts `POST /channels/{id}/call/stop-ringing` with this account,
which leaves the call to the others. The DM's own call shows the same choice
above its messages when it's open.

While this account is in a DM's call, the call's stage shows above the DM's
messages, taking less than half the conversation, more while watching a
stream. Without it, a DM with a call going on shows who is in it and a button
to join, and its row in the DM list a green phone. Discord's call messages
(type 3) read "started a call.", and once Discord adds when it ended, "started
a call that lasted 5 minutes.". Go Live works in DM calls too: op 18 with the
type `call` and no server, and the stream key `call:{channel}:{user}`. The
fake server covers all of this. Message requests
have no call until accepted. A DM call through real Discord, and Go Live in
one, haven't been checked by hand yet.

As Discord's client does (its `CallIdleManager`), Yapfast leaves a DM's call,
or a group DM's of one other person, after 3 minutes with nobody else in it,
whether they left or never answered; someone being rung doesn't count until
they join. A group DM of more people is never left, and there is no setting.
The wait starts as the call becomes empty and stops when someone comes.
Leaving, Clyde says why in the DM, a note only this account sees, which
Discord never hears of, as its client's `sendBotMessage` makes one: "It
appears you've been by yourself in this call for more than 3 minutes. The
bandwidth patrol has asked me to disconnect you to save bandwidth. That stuff
doesn't grow on trees!" It stays until dismissed or Yapfast closes. The
timer is in `discord_voice.rs`, the note `Discord::bot_message`;
`a_dm_call_left_alone_ends_with_a_note` checks both against the fake with a
shorter wait.

## Soundboard

The soundboard button, before the camera in the dock and among the call's
controls, opens Discord's sounds: the account's favourites first, then the
call's server's, then with Nitro the account's other servers', then
Discord's own, each with its emoji. Clicking the name or emoji plays the
sound for everyone in the call. The separate speaker button previews it
locally. The star toggles the favourite and stays lit for a favourite. In
a server's voice channel that takes Speak and Use Soundboard, as Discord's
client checks, and other servers' sounds take Use External Sounds too; a DM
call always has the soundboard. While deafened or muted by the server, it
says so and plays nothing, as Discord's does. A sound the server can't keep
without its boosts (`available: false`) doesn't show.

Sounds don't go through the voice connection. Playing one posts
`POST /channels/{id}/send-soundboard-sound` with its id and emoji, and for a
server's sound `source_guild_id`, as Discord's client does. Discord sends
VOICE_CHANNEL_EFFECT_SEND to everyone in the call, and each client
downloads the sound from the CDN, `/soundboard-sounds/{id}`, MP3 or Ogg,
and plays it at the sound's volume. Yapfast plays its own at once, as
Discord's client does, and leaves out the effect that comes back for it.
The sounds mix into the call's speakers in `Hearing`, at the sound's
volume times the soundboard volume times the speakers', so echo
cancellation takes them out of the microphone; eight play at once at
most, and deafening stops them. libwebrtc's FFmpeg demuxes and decodes
the file (`Video::open_sound`), resampled to 48 kHz stereo and cut at
6 s, Discord's limit being 5.2 s. A call keeps the files it downloaded,
up to 2 MiB, to play them again, and lets them go when it ends.

As a call connects, Yapfast asks for Discord's own sounds with
`GET /soundboard-default-sounds`, once a session, and for the server's with
the gateway's op 31, REQUEST_SOUNDBOARD_SOUNDS, which SOUNDBOARD_SOUNDS
answers; Discord's client asks for them then too. With Nitro it asks for
every server's, as Discord's client does; without, only the call's server's,
since no other's can be played. GUILD_SOUNDBOARD_SOUND_CREATE, _UPDATE and
_DELETE, and GUILD_SOUNDBOARD_SOUNDS_UPDATE, keep the list current. When a
sound omits its server ID, Yapfast takes it from the list so it can send
`source_guild_id` when playing the sound in another server. The list lives
in the call and goes with it.

The favourites are Discord's, kept for every client of the account in the
second settings, `FrecencyUserSettings`, as `favorite_soundboard_sounds`
(field 8): the ids, and their order. A call reads them as it connects with
`GET /users/@me/settings-proto/2`, and USER_SETTINGS_PROTO_UPDATE brings
another client's changes; a star writes the whole list back with `PATCH`,
250 at most, Discord's limit.

Someone's menu in a voice channel has Mute Soundboard beside Mute (see
[servers.md](servers.md#someones-menu-in-a-voice-channel)): the sounds they
play from then on stay silent here. Discord's client keeps it locally, and
so does Yapfast, in its layout.

### Soundboard volume and entrance sounds

Discord's soundboard volume is a slider from 0% to 100%. It is in Settings
under Sounds and in the menu that opens when you right-click Open
Soundboard, as in Discord's client (its output device menu has no such
slider). Sounds also has the account's entrance sounds. Discord
keeps both settings for every client in `PreloadedUserSettings`. The volume is
`voice_and_video.soundboard_settings.volume` (fields 5, 9, 1), a float
Discord stores on its slider's curve, (slider / 100)^2.8 × 100, the same
curve as the volume sliders; sounds play at that over 100. Letting go of
the slider writes it.

An entrance sound, a join sound in Discord's code, plays to everyone in a
voice channel as the account joins it, with Nitro. Each server's settings
in `guilds` (field 3, a map by server id) may hold one, `join_sound` (field
6): the sound's id and its own server's, 0 for Discord's own; the entry
under server 0 is the one for every server. Settings chooses one for "All
servers" or a server in the same picker as the call's, listing Discord's
sounds and every server's, which it asks for with op 31 as it opens, and
Remove takes it away. A `PATCH /users/@me/settings-proto/1` replaces each
top-level field it sends whole, so Yapfast reads the settings with `GET`
first and sends the whole of `voice_and_video` or `guilds` with the one
value changed.

As a call connects, with Nitro and outside a stage channel, Yapfast looks
up the server's entrance sound, else the one for every server, as Discord's
client does; a DM's call takes the one for every server. Once the sounds
have come, within 10 s, and if the account may play that one there and
isn't deafened or muted by the server, it plays it here and posts `POST
/channels/{id}/custom-call-sounds` with one of Discord's emoji animations,
`{"animation_type": 0, "animation_id": 10..15}`. Discord reads the sound
from the settings and sends the others VOICE_CHANNEL_EFFECT_SEND.

A server's sounds in its settings aren't there yet. `plays_the_soundboard`
and `keeps_the_soundboards_settings` check the service against the fake,
whose sounds are `testing/fixtures`' tones.

## Microphone

Discord's own client suppresses noise with Krisp, a neural network, and
WebRTC's suppressor sounded different from it. So Yapfast's Discord microphone
runs, in 10 ms blocks: WebRTC's echo cancellation and high-pass filter; if
asked, taking the room's echo out; a noise suppressor, which also tells the
gate which blocks are speech; WebRTC's gain control on what's left; then
Yapfast's leveling and the microphone's volume, from
[Settings](../voice.md#sounds). On Windows the microphone skips the system's
own effects unless asked; see [Windows](../windows-beta.md#discord-voice-on-windows).

Echo cancellation takes each block as it's read, between what the speakers
played before and after it; the rest takes the blocks two at a time, a call's
20 ms frame (`PAIR` in `noise.rs`). DeepFilterNet runs its networks once for
both, which took it from 188 µs to 143 µs per 10 ms on a Ryzen 9 9900X, and
each block comes out as it would alone. The call sends only whole 20 ms
frames, so the first block waited for the second anyway, and what's sent is
no later. In voice activity the 100 ms the gate sends from before it opens
stays queued ahead of the voice until it shuts. Push to talk has no such
queue, so the key is read as each pair comes and both blocks are sent or
neither: what's sent starts and ends with a whole pair, as the call's frames
do, and a key pressed during a pair sends its first block, up to 10 ms from
before the press.

The default build enables `deep-filter`. A [lightweight local build](../building.md)
without it offers RNNoise and Off. A saved DeepFilterNet preference uses
RNNoise in that build and remains available when the full client returns.

The default suppressor is DeepFilterNet 3, through libDF, its Rust implementation on
tract (crate `deep_filter`; the code and the model's weights are MIT or
Apache-2.0). crates.io has only libDF 0.2.5, from before DeepFilterNet 3, so
Yapfast takes the repository's last commit, `d375b2d`, in `vendor/deep_filter`,
ported to tract 0.23 and taking several hops per call, and its `default-model`
feature builds the 8 MB model into Yapfast. It runs both of its stages on every
block but in a pause or while push to talk sends nothing, as libDF's command
line does on every block. The library's defaults skip deep filtering above
20 dB SNR, which dulled clean speech and took up to 5 dB off speech over a
fan. A pause starts after 500 ms of blocks its SNR estimate puts below -10 dB,
past the gate's 400 ms hold, and lasts until a block isn't: only its encoder
runs, a third of its work, and the block's gains are zero, which leaves the
strength's mix of the microphone. A pair starts and ends a pause, and runs the
decoders for both blocks when either isn't noise; in the comparison's mixes
40 blocks of 9,000, all in pauses, came out more than 1 dB apart from one
block at a time, and the gate sent no more of the pauses. Skipping the decoders from the first such
block dulled what the gate sent. Push to talk sends pauses too while the key
is down, so it runs in full then, and with the key up only its encoder runs,
whatever the microphone hears.

RNNoise, through `nnnoiseless` (BSD-3-Clause), lets keyboard clicks through,
and they hold the gate open. Settings → Voice & video → "Noise suppression in
Discord calls" still chooses it, to compare the two, as does Off, for a quiet
room: RNNoise then only tells the gate which blocks are speech. Yapfast keeps
the choice in `layout.json` as `noise_suppression`. The microphone's menu, from
the caret beside mute, has the same three choices. During a Discord call, a
button beside Leave in the call panel turns suppression off, shown red while
it's off, and on again to the kind last used, wherever it was chosen:
DeepFilterNet unless RNNoise was. A Yapfast call has no such button, as WebRTC
suppresses its noise. A
call going on switches at its next pair, after DeepFilterNet's 60 ms load if
switching to it.

The microphone's thread keeps an estimate of how much audio waits in the
microphone's buffer (`Pace` in `discord_audio.rs`): a read that waits found
it empty, and one that doesn't took a block of what waited while the last
block was processed. Once 40 ms waits, past what a device's larger packets
leave, DeepFilterNet runs only its encoder, as in a pause, but passes the
pair as it came, at its usual delay, until less than a block waits. That
takes about a quarter of the time, so a thread held up 60 ms catches up in
about six blocks, rather than losing audio. Those blocks go out with no
noise suppressed, and the gate still decides whether they're sent: 60 ms of
background noise between suppressed audio, where a machine always too slow
for DeepFilterNet would flicker between the two.
Falling behind and catching up log at debug level with counts, as does
Windows saying the microphone lost audio before it was read
(`AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY`).

The call waits up to five seconds for each attempt to open a microphone.
A request that expires in the queue never opens the device. If a device is
already opening, the worker closes it as soon as it opens, without reading
or sending audio.

Muting pauses the track even if the microphone is still reading or processing
audio. A stopped capture cannot resume the track. Repeated unmute requests
keep the existing capture instead of waiting for another microphone to open.
Muting closes the microphone, but the call's microphone thread,
`yapfast-discord-in`, waits with the suppressor until the call ends, 39 MiB
for DeepFilterNet, so unmuting or switching microphones doesn't load it
again. What it kept from before made no difference: after 30 s of another
room, the PESQ of what the gate sent moved by at most 0.02.

"Noise suppression strength" limits how far noise is turned down: Full takes
out all it can, Medium at most 30 dB and Light 20 dB (`noise_strength`, Medium
unless changed). Full cuts people's laughs: DeepFilterNet takes high-pitched
giggles (a pitch of 440-760 Hz) for noise, with its SNR estimate at -15 dB as
for typing, and puts out silence for them. The lighter limits let a few more
chair creaks open the gate. libDF's threshold for silencing a block, a pitch
detector and RNNoise's speech probability as a second opinion didn't save the
giggles: the network's own gains silence them, and the last two found at most
half of each while firing on typing over a hum. libDF mixes the microphone back
into its output spectrum to keep to the limit; RNNoise's output gets the same
mix of the input it lines up with, a block earlier. Below 20 dB, typing that
DeepFilterNet left got past the gate's level after gain control, so there's no
lighter step.

A quiet microphone is lifted for DeepFilterNet (`Lift` in `noise.rs`). The
network goes by the level itself, not only by how far speech is above the
noise: it does best with speech between -32 and -26 dBFS, takes the first
words after a pause for noise when they're quieter, and from about -46 dBFS
loses much of the speech. So the microphone goes into the network louder and
what comes out is turned down as much, sample by sample, to the level the
microphone had: gain control, the gate and the levels above get what they got
before. The lift puts the loudest tenth of the last 5 s of blocks
DeepFilterNet took for speech at -20 dBFS, where speech at -26 dBFS has them
whatever the noise, by up to 24 dB. A microphone that asks for less than 3 dB
stays as it is, to the bit, and none is turned down: louder speech loses a
little in the network, 2 dB over typing from -14 dBFS up. The lift moves
10 dB a second, which costs nothing: swinging between 0 and 14 dB at
48 dB a second scored as a steady lift halfway. It waits for a second of
speech before it leaves where it started, and a call starts from the lift
the last one in the same run ended with (`noise::lift`, which
`noise::set_lift` sets), so only a run's first call learns it: in its first
3-5 s with speech at -34 to -40 dBFS, and in 15-45 s at -46 dBFS, where
DeepFilterNet takes few blocks for speech. From -50 dBFS over typing it takes
none, and such a microphone needs the boost below. A lift that no longer
fits, as after another microphone is chosen, is left after a second of
speech and gone in 3-6 s: starting from 24 dB with speech at -26 dBFS, the
comparison's mixes scored as from none (typing 2.79 against 2.80 PESQ-WB),
and with speech at -20 dBFS the gate opened once on typing in a pause
meanwhile, in three of the six. With speech at -40 dBFS,
the first words after 3 s or more of noise came through 662 ms late on
average over 384 mixes, and 44 ms late lifted. Through the whole microphone,
starting from the lift an earlier call left, five of the comparison's six
mixes 20 dB quieter went from 84-90% of the speech sent to 99-100%, as at
their own level. The network takes no longer for it. RNNoise isn't lifted.

The voice gate opens on three blocks in a row that the suppressor takes for
speech and that are louder than the input sensitivity, -60 dBFS unless changed,
or that are 18 dB louder still. While open, each such block holds it another
400 ms. What DeepFilterNet leaves of a mouse click comes out over two blocks,
since its frames overlap, louder than the sensitivity, and its estimate takes
it for speech, so fewer than three blocks let clicks open the gate. Under
speech, DeepFilterNet turns clicks down far less than in pauses; the declicker,
below, takes out more. Levels are RMS over the block, after gain control and
at the microphone's volume, so at 0% the gate stays shut and a boosted quiet
microphone opens it sooner.
"Input sensitivity in Discord calls" sets it from -80 to 0 dBFS
(`input_sensitivity`); behind its handle, the microphone's level goes from
green through orange at -18 dBFS to red at -6, with whether the gate is open.
While the setting shows, Yapfast runs the chosen microphone through a call's
processing on a thread of its own, `yapfast-gate-meter`, and sends nothing; in
a call that's a second copy of the processing. DeepFilterNet takes a block for
speech when its own estimate of the block's SNR is at least 5 dB, RNNoise when
its speech probability is at least 0.6. A 0 dB threshold let typing open the
gate in pauses, and 10 dB missed quiet speech. RNNoise's probability beside
DeepFilterNet's output did no better, so Yapfast doesn't run both. The gate
keeps the last 100 ms while shut and sends them when it opens, so a soft start
such as an "h" isn't cut off; speech goes out that much later until the gate
closes. It stays shut for the first 200 ms after the microphone opens, while
the suppressor learns the noise.

The declicker (`crates/yapfast-core/src/declick.rs`, on unless
`noise::set_declick` turns it off) takes out what DeepFilterNet leaves of mouse
clicks while someone speaks. A click is a burst above 4 kHz whose band above
12 kHz jumps at least 25 dB within half a millisecond and comes within 15 dB of
the whole signal; an "s" or a "t" comes on slower and is weaker up there. It's
found in DeepFilterNet's input, and when it comes out 30 ms later the band
above 4 kHz is held for up to 30 ms to the level it had just before. A
linear-phase filter splits the bands, which puts the output 1 ms later; one
that shifts phase left much of a click between 4 and 10 kHz. Rebuilding the
click's samples from the speech around them (least-squares AR interpolation)
did worse: at 48 kHz an order of 32 spans less than a pitch period.

"Take out your room's echo in Discord calls" (`reduce_room_echo`, off unless
turned on) is for a voice that sounds far away in a bare room: the reverb the
room puts on it, which echo cancellation doesn't touch, since that only takes
out what the speakers play. It's online weighted prediction error (WPE;
Yoshioka and Nakatani 2012, in Caroselli et al.'s 2017 recursive least squares
form), in `crates/yapfast-core/src/dereverb.rs`: in each band up to 5 kHz, the
reverb in a 20 ms frame is predicted from the 200 ms of frames starting 20 ms
before it, and subtracted. The first 20 ms of the room, which the voice needs
to sound whole, stay. It puts the voice 10 ms later. DeepFilterNet takes some
of a room out on its own, more than RNNoise, but its short view of the past
limits it on late reverb. Its post-filter cut tails a little more without
bringing speech closer to the dry speech, and cost quality on noise, so Yapfast
leaves it off. No open model takes a room out at 48 kHz in real time on a
processor; LocalVQE does at 16 kHz.

`scripts/compare-room-echo` runs the noise comparison's speech through
synthetic rooms (a direct sound, then a decaying diffuse tail) and the whole
microphone.

Echo cancellation is WebRTC's AEC3 with its defaults, fed the speakers' mix
as it's written to PulseAudio. It takes no echo out with the speakers 600 ms
or more behind, past what its delay search covers. A room reverberating for
0.65 s or more leaves enough of the echo for the gate to send some of it,
which longer filters in AEC3's configuration could help.

`scripts/compare-noise-suppression [LIMIT]` compares the two, and Off through
the whole microphone, at a strength's limit in dB, on 90 s of speech, two
Spoken Wikipedia readings at -26 dBFS with 1.5-4 s pauses, mixed with four
keyboard recordings (95% of blocks below -32 dBFS), a recorded fan high-passed
as WebRTC does (-42 dBFS), pink hiss (-45 dBFS), and pairs of them; for the
gate, the pairs again 14 dB quieter. PESQ is wideband, against the clean
speech.

DeepFilterNet is 21 ms later than RNNoise. Both lag by half their 20 ms window,
10 ms, DeepFilterNet also looks two blocks ahead, and the declicker adds 1 ms.
With the gate's 100 ms, speech goes out 131 ms late. The speech it doesn't send
is mostly the first second after the microphone opens, while its normalization
and WebRTC's gain control settle, and 10-50 ms at the quiet ends of words.

To hear the processing, run a recording through it: raw mono 16-bit 48 kHz in
`YAPFAST_AUDIO_IN`, with `YAPFAST_AUDIO_OUT` and optionally `YAPFAST_AUDIO_SENT`, then
`cargo test -p yapfast-core processes_a_recording -- --ignored --nocapture`.
`YAPFAST_SUPPRESSOR=rnnoise` or `off` chooses the suppressor,
`YAPFAST_NOISE_LIMIT` limits it in dB, `YAPFAST_DEREVERB=on` takes the room's echo
out and `YAPFAST_LEVELING=off` turns leveling off. `YAPFAST_NOISE_LIFT=off`
leaves a quiet microphone as it is, and a number is the lift in dB it starts
from, as a call after another does. `YAPFAST_AUDIO_FAR`, in the same
format and as long, is what the speakers played, for echo cancellation;
`YAPFAST_AUDIO_ECHOED` then gets the microphone with only echo cancelled.


## Voice modules

Settings > Voice & video has a group like the voice modules people patch into
Discord's app: one `voice_modules` object in `layout.json`
(`crates/yapfast-core/src/voice_modules.rs`), so anything reading Yapfast's
settings finds them in one place.

- Raw microphone (`raw`) sends the microphone as it comes. None of the
  processing above runs: no echo cancellation or high-pass filter, no noise
  suppression with its declicking and dereverb, no gain control, no leveling
  and no voice gate, so voice activity sends all the time. The microphone's
  volume still applies, clipping at full scale, and push to talk and push to
  mute still decide when it's sent. On Windows, turning it on also turns on
  "Let Windows process your microphone", since WASAPI's raw mode skips the
  system's effects, Equalizer APO among them; it can be turned off again.
- Stereo microphone (`stereo`) records two channels and sends them apart.
  The processing hears one channel, so a stereo microphone goes out raw. The
  call always encoded stereo; before, the microphone went in both channels
  the same.
- Bitrate (`bitrate_kbps`, 8 to 384, 128 unless changed) sets libopus's
  bitrate, which a call going on takes at its next frame, and
  `constant_bitrate` turns off variable bitrate. Discord's own client sends
  the voice channel's bitrate (`SET_CHANNEL_BITRATE` to the engine's
  `encodingVoiceBitRate`, raised to 128 kbit/s while it shares a screen's
  sound). Its channel settings let that go from 8 kbit/s to the server's
  limit, by boost level 96, 128, 256 and 384 kbit/s (the guild premium
  tiers' `limits.bitrate`; a stage channel 64), so 384 is the most it ever
  sends. Patched voice modules send up to 510 or 512; Yapfast stops at 384,
  so Discord's servers never see more than its own app sends. A bitrate
  kept past 384 by an earlier build reads as 384, and
  `yapfast_discord::voice::set_bitrate` holds the encoder within 8 to 384
  too.
- Microphone boost (`boost_db`, 0 to 40 dB) raises the microphone as it's
  read, before anything else hears it, clipping at full scale.

## Push to talk

Settings → Voice & video → Push to talk switches between voice activity and
push to talk, as Discord's Push-to-talk switch does (`input_mode` in
`layout.json`). In push to talk
the microphone sends only while a push-to-talk keybind is held, and for a
release delay after it comes up: 20 ms unless changed, from 0 to 2 s, Discord's
default and its slider's range (`push_to_talk_release_delay`). As in Discord's
client, the voice gate and its sensitivity don't apply then, so the
sensitivity setting hides, and its meter doesn't run; the rest of the
processing still does, though with the key up DeepFilterNet runs only its
encoder (see [Microphone](#microphone)). With the key up nothing is sent and
the track pauses, as when the gate shuts, so Discord, the call's speaking ring
and the account panel's show the account not speaking. Muting still wins, and
so does a Push to Mute keybind held, in either mode: it sends nothing while
held, and the microphone comes back with no release delay.

Discord has no default key, and neither does Yapfast. The Voice page records
one push-to-talk keybind (`push_to_talk_key`), and the Keybinds page may add
more; until there's one, settings say the microphone sends nothing. How
keybinds are recorded, kept and heard in other apps is in
[Keybinds](../keybinds.md). Pressing and releasing a push-to-talk key while
unmuted in a call plays short activation and deactivation sounds
(`Sound::PttActivate` and `Sound::PttDeactivate`), which Settings → Sounds
can adjust, mute or replace like the other call sounds. As Discord's
`ptt_start` and `ptt_stop`, they follow the key, not the microphone: the
release sound plays as the key comes up, before the release delay ends.
Push to Mute plays the same two in voice activity, the other way around, as
Discord's client does. The window plays them (`call::talk_key`), taking each
press and release from `push_to_talk::keys` during a call, so a quick tap still
makes both sounds.

Discord's `EMBEDDED_ACTIVITY_UPDATE_V2` gives who takes part in an Activity, by
instance. The tracker keeps the instances going on, so only a new one is told as
`Live::ActivityStarted`, which sounds in the call it's in
(`Sound::ActivityStart`).

`crates/yapfast-core/src/push_to_talk.rs` keeps the mode, whether push to talk
or push to mute is held, and the delay in atomics. The microphone reads them
for each pair of 10 ms blocks, allocating nothing, and counts the delay in
blocks. Matrix
calls take them too, though their microphone is LiveKit's device module rather
than this processing: while nothing is to be sent their track is disabled,
which sends silence without showing others a mute, so LiveKit's active
speakers, which ring the account, leave it out. `matrix_voice`'s
`persistent_encrypted_voice_and_native_audio` checks it between two processes
on the local stack. `push_to_talk_sends_only_while_the_key_is_held`, against
the fake Discord, checks that beeps with the key up send nothing and with it
held do; it's ignored, and runs by hand (see its comment).

## Troubleshooting

`YAPFAST_VOICE_NO_PRIORITY` leaves audio threads at the priority they start
with, to tell without another build whether raising them is what makes a
machine's calls worse: `1` or `all` for every one, or a comma-separated list
of `call` (the call's thread, which sends the microphone and decodes and
mixes everyone), `speakers` (the thread that plays the mix) and
`microphone` (the thread that reads the microphone and suppresses its
noise). It's read as
each thread starts, so it applies from the next call. On Windows, for a run
from a command prompt:

```
set YAPFAST_VOICE_NO_PRIORITY=call
yapfast.exe
```

The log says for each thread whether it was raised: "an audio thread raised
its priority" or "an audio thread stays at normal priority", with the
reason.

With `YAPFAST_LOG=yapfast_discord::call_connection=debug`, the call's thread
sums up its audio every 5 s in one line, "the call's audio over the last
5 s", counted as it goes without logging anything else: `ticks`;
`mic_frames`, ticks that played the microphone, of which `mic_underfilled`
had less than 20 ms of it waiting and `mic_empty` none, and sent nothing; `mic_fewest`, the fewest samples
waiting as a frame was taken, and `mic_dropped`, samples the microphone's
buffer dropped as too old (more than 250 ms waiting); `late_p99_us` and
`late_most_us`, how late ticks came; `batch_most` and `batch_longest_us`, the
most datagrams a tick read before playing and the longest that took;
`speakers`, and the frames they `skipped` (to cut delay) and `concealed`;
and `dave_dropped`, audio packets DAVE dropped.
