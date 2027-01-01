# Calls

The call's views and what they do are in `call/`.

- A voice channel this account isn't in shows its name, who is there and
  Join voice (Switch voice channel while in another call), or why it can't
  be joined. A click on the channel in the sidebar joins it without
  showing it, as Discord's client does; a second click, or the dock's
  channel line, shows the call.
- The stage (`call/stage/`; `layout.rs` places the tiles with no window
  in it)
  lays the tiles out in a grid, or one large with the rest in a row under
  it; a click on a tile makes it large, and a click beside it the grid
  again. While a tile is large beside others, a pill on the strip's top
  edge (Hide Members) hides the strip under it, so the other participants'
  cameras in the strip stop decoding and the large tile fills the stage's
  height. The local camera stays visible in a small preview near the
  bottom right of the focused tile, including in full screen, while
  Show My Own Camera is on.
  The pill then sits just over the controls (Show Members) to bring the
  strip back. Each voice channel keeps its choice while Yapfast runs,
  through leaving and joining again, as Discord's client keeps it.
  The stage takes the height left
  between the line over it and the controls, laid out where it is drawn
  (`responsive`), so a banner over the call (the preview's line, a notice)
  never pushes the tiles under the controls; the size it last had is kept
  (`Call::stage_seen`) for placing the cameras' frames. Everyone fits while
  tiles stay 120 px wide, and the tiles scroll past that. On a tile under
  200 px tall the avatar sits above the name's chip, where its neighbours'
  do, and Watch stream goes on the chip's line opposite it, or as its eye
  icon alone where both don't fit. Each tile is a
  `tile::Tile`: a camera, a stream or the avatar (a camera shows the
  avatar until its first frame, and keeps its last if frames stop), a green ring while the
  person speaks, their name and marks, LIVE and how many watch. On a
  full-screen stream the green ring goes around the streamer's name chip
  at the bottom left, leaving the edges of the screen clear. A stream
  not watched shows the last still its streamer's client sent Discord, blurred
  as it's decoded (`chat::BLURRED`) and never kept on disk, on its tile, in
  its pop-out and on the [Game Overlay](overlay.md) (`call/previews.rs`).
  Discord is asked for it only while one of those shows: each minute until
  there's one, then every 5 minutes, and the last one stays until the next is
  here. Without one the tile shows the avatar. A stream not watched offers
  Watch stream, and while another is watched the eye with a plus beside it
  (Start watching multiple streams), which watches
  it beside the others; a plain click watches it in place of the one
  watched, unless two or more are, and Shift and a click beside them
  ([Go Live](../discord/go-live.md)). Each watched stream keeps its own
  tile, with its own Stop watching under the pointer, and its pictures are
  looked for only while the tile is in sight. A watched one shows large
  with Stop watching, Mute Stream and the full-screen button under the pointer.
  Beside Mute Stream is the stream's volume (`stage::volume_control`), on the
  voice menu's scale: a slider, on a small tile only while the pointer is over
  the button, and the wheel over either changes it by 5%. Changing it to more
  than 0 unmutes the stream, as in Discord's client.
  A double click on a streaming participant in the sidebar watches their
  stream. A single click opens their profile after 300 ms, even if the
  list changes order during that time.
  Clicking a large watched stream returns to the grid without stopping playback.
  While watching a stream in a voice channel, Open chat in the channel's
  header shows that channel's messages and composer next to the stage.
  Hide chat gives the stage the conversation's whole width again, without
  stopping any stream. In a narrow conversation the stage sits above the
  chat so both remain usable. When the last watched stream in the main
  window ends or moves to a pop-out, the open chat takes the conversation's
  whole space again.
  The full-screen button opens the stage over the whole window and the window
  full screen on the desktop until Escape, the button, a double click, or
  the tile or the call going (`call::fit_screen`, after every update). A
  window the desktop had full screen already stays so after. Closed to
  the tray meanwhile, the tile is back in the call and the next window
  opens as a window; brought forward while full screen, it stays so. A
  stream or screen share shown large (not a camera) comes closer with the
  wheel, as Discord's client zooms a focused stream: 1.1 times a notch
  about the pointer, from its fitted size up to 5 times, and a drag moves
  it while it's closer, never past its tile's edges (`media_zoom`). Its
  frames are then wanted that much larger, which a stream's worker holds
  to the size the stream is sent at. Under the pointer it has Discord's
  zoom controls: Zoom in, and while it's closer Zoom out and the zoom
  level's slider between them, a magnifier stepping 0.25 about the
  middle. The zoom holds into and out of full screen and goes when
  another tile is shown large. A right click opens the participant or
  stream menu, with Pop Out near the top.
- A tile pops out into a window of its own from its menu, as Discord's
  client's: Pop Out Stream on a stream or the screen shared, Pop Out
  Video on a camera, Pop Out User on someone without one
  (`call/popout.rs`). The window opens at 854 by 480, named by whose it
  is (Bob, Bob's Stream), and shows that one tile filling it: the call's
  stage keeps the others, and the corner never shows it. A tile shown
  large that pops out isn't large any more. Under the pointer it has a
  stream's zoom controls (its own zoom, the wheel and a drag as on the
  stage), Stay On Top (Remove From Top while it is), and Return to
  Yapfast, which closes it. Watched streams also have a mute button.
  A right click opens the same menu in that
  window without Pop Out. A stream popped out that isn't watched is watched,
  beside any others, and one stopped elsewhere offers Watch Stream in the
  window. Someone sharing without a camera keeps their own tile, with
  their picture, while their stream is out. Each tile has one window,
  which closes, its tile back in the call, by Return or its own close, as
  its tile goes (they leave, the stream or the share ends), and with the
  call. With every tile out the stage says All Participants Are Popped
  Out. A pop-out's frames are made at its size.
- Participants whose speaking permission Discord denies show a red blocked
  microphone. The local microphone control shows the restriction in both
  the account panel and the call stage.
- The controls under the stage, in this order: mute and
  deafen (each with its device menu), the camera, Go Live, the soundboard,
  and leave. The mute and deafen glyphs draw their strike-through as
  their state changes, both here and on the account panel.
- The device menus (`call/popups/`: the device menus, the share menu,
  the soundboard and someone's voice menu each a file): the device to use (one chosen that
  went away shows as not connected), its volume, which plays while it's
  dragged and is kept in `layout.json` when let go, and on the input side
  the microphone's level, measured only while the menu shows and read
  as it's drawn, and the noise suppression kind. Right-clicking deafen
  opens the output menu, as Discord's does, and right-clicking the
  soundboard button opens Discord's Soundboard volume slider on its own.
  Right-clicking the camera button, on the stage or in the dock, opens
  the camera menu: the cameras there are, the one filming ticked, and
  Voice & Video Settings. Choosing one films with it at once, in place
  of the one before, and keeps it for the next call, as Settings'
  choice does.
- Go Live's menu (`call/popups/share.rs`) lists what to share: screen and
  window previews two to a row, or where the system's dialog picks, the
  entire screen, which it asks about once, and the dialog itself
  (docs/client/overlay.md, Going live), then the
  available cameras, which scroll past two rows of previews. The preview
  worker exits when it finishes or the menu closes. Under them, always in
  view, each setting is one row that names what's chosen (Audio,
  Resolution, Frame rate), then Higher quality's checkbox and the action
  button. Click a row to open its choices, or point at Resolution or
  Frame rate. The list opens beside its row with the current choice
  ticked. Like a context submenu, it uses `Place::beside` to fit on the
  right or the left. The menu stays in place and keeps its size.
  One list shows at a time; a choice is taken and its list closes, as it
  does with the pointer on Higher quality, a source picked, or Escape,
  which closes the menu only after. The audio's list scrolls where many
  windows are open. Source shows the selected screen's dimensions once known.
  Presets above its height are disabled. A saved preset above that height
  falls back to Source for the current stream. To share text, choose
  Source and set Frame rate to 5 fps. This keeps the original resolution
  up to 4K while sending fewer frames.
  Higher quality controls the encoder selected in Advanced. CPU and GPU
  quality preferences are remembered independently.
  Click Audio to open or close its choices. The audio chosen is the call's at once
  and is kept for the next start. On Linux the menu lists applications playing
  through PulseAudio or PipeWire's PulseAudio server when the menu opens.
  Open the menu again after starting playback to refresh the list. If the
  chosen application stops, the stream stays silent until that application
  plays again or you choose another source.
  On Windows an application is kept by its program
  and found again by a window it has as the menu opens, and everything
  is shared while it isn't running
  ([Go Live](../discord/go-live.md)). During a stream, open Stream Quality
  from Stream Settings in the dock or on the stage, from the ellipsis in
  the corner preview, or from your stream tile's context menu. The dock
  shows the stream and source above Voice connected. Stream Settings also
  offers Stop Streaming, Change Stream and Share Stream Audio. Turning
  audio back on restores the last audio source used in this stream, even
  after choosing No audio in Change Stream.
  The selected resolution and frame rate stay marked even if the window
  shrinks below that resolution or a plugin chose a custom frame rate.
  Those values appear as read-only rows. Changes apply to the running
  stream and are remembered for the next share. To share another source,
  pick it in the share menu and select Switch. Audio changes there apply
  immediately. If the system dialog is the only source while switching,
  it opens directly. Escape, a second click, another popup or leaving the
  call cancels a pending source listing.
- The soundboard shows two sounds per row. Click a sound's name or emoji
  to play it for the call. The speaker beside it previews it just for you.
  The star adds it to your favourites or removes it.
- Right-click a participant to adjust User volume or mute their voice.
  Disable Video replaces their camera with their avatar and leaves their
  screen share alone. Yapfast remembers this choice per person across
  restarts. On Discord it requests zero camera quality. On Matrix it asks
  LiveKit to pause camera delivery and keeps the subscription for quick resume.
  In a Discord server, Profile and Message come first. Mute Soundboard
  silences their soundboard separately. Move to lists available channels.
  Server mute, Server deafen and Disconnect appear directly below when
  permitted. Your own menu offers mute and deafen.
- Right-click a stream to watch it, stop watching or pop it out. Your
  own stream offers Show My Screen Share, Stop sharing and Stream Quality.
  Uncheck Show My Screen Share to replace your preview with a hidden-stream
  notice, including in the corner and pop-out. This pauses local preview
  frame processing while the outgoing stream continues. Check it again, or
  click the notice on the stage or in the pop-out, to restore the preview.
  The choice stays in effect while Yapfast runs.
  Someone else's stream puts Stream volume first, then User volume for their voice.
  Each slider sits above
  its mute control in the same menu, including in pop-outs. Mute Stream
  appears while watching and affects only that stream. Yapfast remembers
  mutes and volumes per person. Both sliders run from 0% to 400% with
  100% in the middle. Drag a slider to hear changes and release
  to save, or select it with Up or Down and adjust with Left or Right.
- The dock (`call/dock.rs`) at the sidebar's foot: the connection's state
  and the call's time, the channel line (underlined under the pointer)
  that shows the call, noise suppression's toggle, which turns back on the
  kind last used, leave; with Voice & video's switch on (`dock_people`, off
  by default), who else is in the call, up to eight rows then "and N more",
  each a click from their card and a right click from their voice menu
  (Yapfast's own list, not Discord's; see `docs/discord/voice.md`);
  while sharing its state with a stop; the streamer mode, soundboard,
  camera and Go Live buttons, in that order; an error with Dismiss. In a narrow sidebar the connection's
  status ends in an ellipsis so the full call time stays visible.
- More Options (…) switches between Grid View and a large tile, opens
  Voice & Video Settings and toggles the local camera tile and the tiles
  of participants without video. Both are shown by default. Hiding those
  tiles only affects this window. Server calls offer Invite to Voice
  where permitted. Discord DM and group DM calls have a Region picker
  that displays Automatic until a region is chosen.
- The connection's details (`call/details.rs`): once the call measures
  its connection, the dock's signal shows the last ping as its tooltip. A
  click on the signal or the dock's status opens the details above the dock.
  Connection shows a ping graph for the last five minutes, the average and
  last ping, the Discord voice server’s name and packet loss. Privacy, while the call is end-to-end
  encrypted with someone else in it, the voice privacy code in groups of
  five with Copy; Stream, while this account's screen is live, its
  encoder, codec, what's captured, size, bitrate sent and aimed for,
  keyframes asked for and packets sent and resent, and while it watches
  streams, the first one's decoder, codec, size, bitrate received, packets lost and
  resent and frames dropped, with "Copy diagnostics" for all of it as text;
  and how the call is secured. What they show is copied
  out of the call only while they or the tooltip show, again each second.
  Their words and graph are the core's `call_details`.
- A DM's call (`call/dm.rs`) shows above its messages, taking more room
  while a tile is large by default. Dragging its bottom edge sets the height,
  within the available space for the call and messages, and saves it for the
  next session. Double-clicking the edge restores the automatic height.
  The panel shows the stage and controls while in it, else who is
  in it with Join the call, or Accept and Decline while it rings. A call
  ringing in a DM that isn't open shows a card at the window's top, its
  ring round the caller pulsing once a second (`call::dm::Pulse`, drawn
  anew 30 times a second only while it rings, steady with Reduce Motion), and
  switching calls asks first (Escape cancels, Enter confirms). The DM's
  header starts a voice or video call. Once someone is in the call, it
  offers Join Voice Call. If anyone has their camera on or shares their
  screen, it also offers Join Video Call. Choosing video turns on the camera
  once the new call connects. When switching calls, the confirmation asks
  whether to switch with the camera on. Both buttons are greyed while the
  call can't be joined (Discord offline, another call joining or leaving).
  Settings → Sounds can play files of the user's own for the ring and the
  ringback.
- While the call isn't on screen, the stream watched last, this account's
  screen or a camera stays in a corner of the window (`call/corner.rs`),
  its title and stop under the pointer; a click returns to the call, a
  drag moves it to the nearest corner. A drag at its grip, the corner of
  it away from the window's, where the pointer takes the shape that
  resizes, makes it larger or smaller, its 16:9 shape kept, as Discord's
  picture in picture: the width follows the pointer across only, 320 px
  at first, from 200 px up to the window's room (where Discord's stops at
  960 px), and settles on the nearest 40 px when let go. The grip takes
  its press before the stop button under it (the picture sat top left). The width is kept in `layout.json` (`corner_width`), narrowed
  while the window has less room, and its frames are made at it.
- Sounds play as the core says (joining, leaving, muting, someone
  streaming), and a DM's call rings while it's incoming. Push to talk's
  sounds are the window's own (`call::push_to_talk`): it hears the key
  through `yapfast_core::push_to_talk::changes` only during a push-to-talk
  call.
- Push to talk and the other keybinds (the root `src/keybinds.rs`,
  started by `keybinds.rs`, which runs with Settings closed): the
  keybinds kept in `layout.json` are watched through the
  desktop portal's global shortcuts, X11 or Windows' hooks, beside the
  window. In a call, unmuted, the last key of a push to talk keybind
  (told by its scan code) types nothing into the composer it would go
  to; every other key types as ever, held or not.

Only what shows takes frames: a tile's video is mapped while its tile is
in view, in the corner or popped out, at the size it shows in the window's pixels
(the display's scale, as the window says it as it opens and moves, times
the zoom), as a message's video and the camera's preview in Settings
are; `Video` lays a frame out in those pixels, so one made at its tile's
size is copied one to one.
