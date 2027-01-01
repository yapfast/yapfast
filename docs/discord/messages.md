# Channels and messages

Yapfast shows Discord live from its own Discord connection. Every server, channel
and DM is visible without copying anything into Matrix.

Discord REST requests have a 60-second timeout per attempt. JSON responses
are limited to 16 MiB, including when the length is unknown. Media downloads
have separate limits.

With [Split long Discord messages](../client/writing.md) enabled, the composer
splits long outgoing text after mentions and custom emoji take their wire
form. The first part
carries any reply or files. Each next part uses the same send route and
rate-limit handling and waits for the preceding part and any channel slowmode.

Yapfast lists the linked account's Discord servers in the rail with their
channels. Channels the account's roles and channel overwrites keep it out of
show greyed out with a lock, as in Discord; channels hidden from it appear the
same way only with the "Show channels you can't access" setting, which is off
by default. Discord sends a hidden channel with the `OBFUSCATED` flag
(`1 << 17`) and its name and topic as `___hidden___`, so such a channel, or
category, is named "No Access", as Discord's client names it, has no topic,
and counts as hidden whatever its overwrites say. A hidden voice channel
still lists who is in it, from the voice states Discord sends for every
voice channel, as any voice channel does; a click on it joins nothing. Server text channels are listed under their Discord categories and
open in Yapfast's timeline. Clicking a category's heading collapses it, leaving
the open channel, unread ones and voice channels with people in them, as in
Discord; Yapfast remembers which categories are collapsed, per server. History
loads from Discord 50 messages at a time (`GET /channels/{id}/messages` with
`before` the oldest loaded message and `limit=50`) as the timeline scrolls near
its top, one page at a time per channel, until a short page shows the channel's
first message is there; and new messages, edits, deletions and reactions arrive
live. A jump to a message that isn't loaded shows the messages around it; see
[jumping to a message](#jumping-to-a-message). Opening a channel subscribes to
its server, as the web client does, because Discord sends large servers'
messages only to subscribers. Yapfast sends, replies, edits, deletes, reacts
and sends files through Discord's cloud uploads. Mentions show as text, and
timestamps (`<t:SECONDS:STYLE>`) as Discord's client writes each style (`t`,
`T`, `d`, `D`, `f`, `F`, `s`, `S`, `R`), with the app's date format and
12-hour clock where Discord's follows the locale. `R` counts as Discord's
does (seconds under a minute, minutes up to 59, then hours, days, months
and years), when the message renders, as messages render once; a tag with
another style, or a time it can't place, shows as written. The profile
editor's preview writes its bio's the same way. Custom emoji and
stickers show as pictures, every attachment shows, images with previews
scaled by Discord's media proxy, channels the account can't send in are
read-only, and attaching files follows Attach Files. Reacting follows Add
Reactions and Read Message History instead, as in Discord's
client: a channel the account can't send in, such as an announcement channel,
still takes reactions, without Add Reactions it can add to a reaction
already on a message or take its own back, and new custom emoji reactions
from other servers also follow Use External Emojis. A timeout, missing Read
Message History, or an archived thread it couldn't open again, takes
reacting away. A click on a reaction waits for
the one before it on the same reaction to reach Discord, and the account's own
reaction counts once however its events arrive, so clicking fast can't push a
count past the real one. Bots and webhooks have an APP tag after their name.
Each webhook post keeps its own name and avatar, including in reply quotes.
A change to either starts a new message group even on the same webhook.
An author's name takes their highest coloured role's colour, once their roles are
known: live messages carry them, and for history Yapfast asks Discord for the
authors' member profiles. A profile that's opened and a member list that
arrives teach them too, and the open channel and the thread beside it
re-render with the colours.

Yapfast keeps the open channel's messages in memory, and those of the 40
channels open before it, so going back to one shows it at once. A closed
channel keeps its newest 200 messages as metadata. A channel with a split send
in progress stays available until the send finishes or is discarded. A closed
channel follows new messages,
edits, deletions and reactions while it's kept. Opening it again shows those
without asking Discord, as long as it kept up: its latest page came, and no
live event went by without it since, as when the connection drops for a new
session (a resume replays what was missed) or Yapfast falls behind on
events. Otherwise it loads the latest page in the background and fits it
in: messages kept within the page's
span that it lacks were deleted meanwhile, and when a full page starts after
everything kept, more came than a page holds, so only the page stays. The UI
keeps the same 40 channels' last timeline and member list, so going back shows
them before the chat side answers, without "Loading messages...". Channels also
go to disk, as the startup cache below describes, so a channel opened after a
restart shows its saved messages while the latest page loads and fits in the
same way.

All channels share one 8 MiB cache for decoded preview pixels, with least
recently used eviction. Only messages in or near the timeline viewport
request previews, and previews show as loading until then; evicted previews
can be decoded again from the disk cache. The UI drops decoded preview
handles when closing a channel, so remembered UI timelines do not pin pixels
outside the shared cache. After two minutes without a cache hit or insertion,
the next periodic save keeps previews on the open channel and thread rows
plus the most recent 2 MiB of other previews. The window drops unused
handles on its next sync. A quick scroll back uses the full cache. Closing
to the tray or keeping the window minimized for three seconds empties that
cache. Visible rows still own their previews, so they can be shown again
immediately.

The open channel renders each message for the timeline once, with its
author's name, colour and avatar and its mentions as names, and keeps it. A
new message, an edit, a reaction or a preview that arrived renders only that
message again; a change to someone's name, avatar or roles, to the
server's roles or channel names, or to who's blocked, renders them all.
Learning someone seen for the first time, as a busy channel's new posters
are, changes no name shown, so it renders only their message. A closed
channel drops its rendered messages, since they hold its previews.

Unread dots and mention counts follow Discord's read states, mutes and
@everyone and role suppression, including passive updates from large servers.
Yapfast colours a badge by the highest priority mention it counts. A direct
mention, a reply that pings or a DM takes precedence over a role, then
@everyone or @here. Yapfast gives group pings in a muted server, category,
channel or thread the lowest priority. `Unreads::apply` counts each kind as
messages arrive. Mark Unread uses the current mutes for the messages it
leaves unread. Inbox undo restores the saved counts. An acknowledgement
that confirms the same read position and total preserves the colours.
Counts without message details (READY, other acknowledgements, Matrix)
use the direct mention colour.
A message that calls on this account is highlighted in the timeline, as in
Discord: one that mentions it, one of its roles in the server, or @everyone
or @here, from a message's `mentions`, `mention_roles` and
`mention_everyone`, which count only what the author may mention. The
account's settings for the server can suppress @everyone and @here, and
roles. A ping reply puts the account in `mentions`, so it is a mention,
highlighted always, as Discord's client does. A reply to its message with the
ping off is highlighted too, but only while it's new: after the last message
read when the channel or thread opened, by snowflake.
The account's own message that names it is highlighted as well, as
Discord's client does, though it counts as no mention.
Each server in the rail shows its mentions as a count, and the DM button
counts DM mentions and the friend requests waiting for an answer. A voice
channel's unread chat marks its server in the rail only by mentions, as
Discord's client does.
Reading an unread channel marks it read, as Discord's client does: once its
newest message is in view, with the window in front and the "New" divider
placed, so opening a channel at its divider and leaving it doesn't. A
channel whose new messages don't show, deleted, of a kind Yapfast leaves out
or hidden as blocked, has no divider once its newest page has come, and reads
then. With the "Mark messages read on Discord" setting, on by default,
Yapfast collects reads for one second. It acknowledges a single channel
on its own and sends several, as when a server is marked read from its menu,
in batches of up to 100 channels with `POST /read-states/ack-bulk`, as the
official client does. Each session sends one batch at a time. Mark Unread
withdraws a read from any batch still waiting to go. Ending the session
cancels the sender and drops any remaining reads.
Before marking a channel read, Yapfast notes its last read message, from
READY's read state or the last acknowledgement since. The "New" divider goes above the
first message after it from someone else. Snowflakes order messages, so the
divider finds its place even when the last read message was deleted. When
every loaded message is unread, the 50 around the last read one load in
place of the newest, as a window of older messages that opens at the
divider; when even those are all newer, the divider goes above the oldest.
An unread channel that shows nothing yet, neither kept in memory nor on
disk, asks for the 50 around the last read one together with the newest 50,
so it opens at the divider after one round trip rather than two. When the
messages kept on disk reach back to the last read one, they're what shows
around it, at once, and only the newest page is asked for. The divider waits
for that page, which may bring newer messages, and until then nothing reads
the channel; offline, it goes in from what's kept. A page around it with
fewer than half a page from it on reaches the newest message, as Discord's
client takes it, so it shows as the newest rather than as a window.
The open text channel lists its members on the right as Discord's sidebar
does: under hoisted roles, then online, then offline, with offline members
faded. Each shows a status dot for online, idle or do not disturb, their name
in their highest coloured role's colour, and their custom status or what
they're playing below it. As in Discord's client, the list is one scrolling
list sized to everyone in it: a heading over each group, then a row for each
of its members, from the groups' sizes Discord sends. Discord sends rows in
ranges of 100, headings included, only those subscribed with op 37. Yapfast
asks for the ranges its client does (module 361610 of the web client, from
the member list's `updateSubscription`, 50 ms after scrolling stops): the
rows in view and half a view's rows over and under them, in whole ranges,
and always `[0, 99]`. A row Discord hasn't sent shows a placeholder until it
comes; rows of a range Discord stops sending (INVALIDATE) go back to
placeholders. Forum posts subscribe to their own participants with
`thread_member_lists` in op 37. `THREAD_MEMBER_LIST_UPDATE` sends the whole
list, and `THREAD_MEMBERS_UPDATE` changes its membership. Yapfast holds that
list while the post is open and groups it itself, as the client's
ThreadMemberListStore does: those online under their highest hoisted role,
else Online, then Offline, each group by name. Discord keeps one list for all other channels
with the same readers, and
its id says who they are: `everyone` when @everyone sees the channel and no
overwrite hides it, else a MurmurHash3 of the overwrites that allow or deny
seeing it, as Discord's client computes it. Yapfast keys its lists by that id, so
moving between such channels shows the same list and asks Discord for
nothing, and an update applies only to the list it names. Yapfast keeps the last
40 lists, each its first range of rows. An INVALIDATE of a list no longer on
screen, by which Discord stops sending it, leaves its rows as they were, to
show when their channel is again. One Discord still sends, or sent within 10
minutes, shows without asking again while its first range is in view. An older one shows at
once while Yapfast subscribes, and Discord's sync replaces it. A list
on screen that Discord doesn't send is asked for again once it's 10 minutes
old. When no list comes within 8 seconds of opening a channel, the panel
says Discord didn't send one instead of loading on, and the header says
"Members" until a count is known. A build without Matrix shows the Discord
account's name, avatar and connection in the bottom-left panel.

Yapfast starts from Discord as it last saw it, kept in the data directory by
`yapfast_discord::cache`, and Discord's answers replace it as they arrive:

- `discord-account.json` holds the account's name and avatar, its servers
  with their channels, roles and emoji, its DMs, friends, friend requests and
  status. It also holds the names Yapfast learned (users, server nicknames,
  server avatars and members' roles), which messages and member lists show
  people by, and the member lists shown lately. Every message Discord sends
  from any server teaches Yapfast its author, so it keeps the 20,000 people it
  learned most lately and forgets a quarter of them, those learned longest
  ago, once there are more. It's written 20 seconds after a change while
  connected, and at most every 5 minutes, except that a changed status, custom
  status or game sharing doesn't wait for the 5 minutes. Calls and who is in
  voice aren't saved. On the next start Yapfast shows it all at once,
  identifies with the saved status, and READY replaces it. A saved member list shows at once, even before Yapfast
  connects, and Discord's sync replaces it. The list on screen is kept with
  them when the connection drops, so it shows again at once after
  reconnecting.
- `discord-messages/` holds, for each channel shown lately, its newest 100
  messages, written within 20 seconds of a change, when the channel leaves
  the 40 kept in memory, and when Yapfast closes. The 300 channels used last are
  kept. Opening a channel shows its saved messages, and the latest page fits
  in as it does for a channel kept in memory.
- `discord-pictures/` holds public avatars, server icons, emoji and stickers.
  Discord gives each version its own address. The decoder maps public
  pictures of 64 KiB or more into memory when loading avatars and icons.
  The folder is pruned past 64 MiB.
- `discord-previews/` holds the media proxy's encrypted previews of
  attachments and links. The proxy's signature (`ex`, `is` and `hm`)
  isn't part of the key, so a picture signed again is found. Still images
  can be decoded through a reader that decrypts one chunk at a time.
  The folder is pruned past 192 MiB. Both folders keep pictures up to
  8 MiB each and drop the least recently shown first.
- `discord-build-number` holds the web client's build number as its page
  last gave it, which Yapfast sends with every request and the gateway's
  identify, as the web client does. A start with it kept connects at once
  and reads the page meanwhile, keeping what it finds for the next start;
  without it, the page is read before connecting.

Yapfast encrypts the account, messages, profiles, favourite GIFs and
previews with a key kept beside the token in the system credential store.
The encrypted files identify their login by a hash of the token. Another
linked account starts empty, and unlinking deletes the files. Each write
creates a file beside the old one and swaps it in. If the folder has gone,
the write creates it again. While Discord is
unreachable, an open channel shows what was saved, waits, and loads once
Yapfast is back, rather than showing an error.

- Discord servers appear in the server rail with a Discord badge, and Discord
  DMs appear in the DM list with the same badge. A build without Matrix leaves
  the badge off, since everything in it is Discord's.
- A build without Matrix leaves out the composer's line about encryption and
  keys, since everything in it is Discord's; what stops sending still shows
  there. The account's dot in the bottom-left shows its Discord status: idle,
  do not disturb, or the grey ring when invisible or disconnected.
- Discord servers keep the order the account's server list has in Discord,
  from `guild_folders` in its settings, and follow it when it changes
  elsewhere. A server the settings don't list yet, such as one just joined,
  goes first.
- Folders show in the rail as in Discord. Closed, a folder is a tile of its
  colour holding its first four servers' icons, with the pill, unread dot
  and mention count of all its servers; its tooltip is its name, or its
  servers' names when it has none. Clicking opens it: a folder icon in its
  colour, its servers below it on a strip of that colour. Yapfast remembers the
  open folders on this device, in `layout.json`, as Discord's client keeps
  them per device. Settings entries with an id are folders, read with their
  name and colour (`GuildFolder` fields 2 to 4, each in a wrapper); one
  without is a server on its own. Dropping a server on another server or
  folder, or moving a server or a whole folder between tiles, saves the new
  arrangement through `PATCH /users/@me/settings-proto/1`.
  The rail applies the move immediately from the last known server list.
  The update replaces the `guild_folders` field. A failed save restores the
  previous arrangement unless Discord has since sent a newer one.
  A folder's menu leaves out Discord's Move to; what it offers is in
  [Notification settings](#notification-settings) and Folder settings.
  Folder settings, while Discord is connected, opens a dialog with the
  folder's name (up to 32 characters; blank names it by its servers) and its
  colour: Discord's 21 swatches, the first its default, and a colour another
  client picked that isn't a swatch as a swatch of its own. Done saves both in
  one write of the same `guild_folders` field, and the rail applies them at
  once; a refused write puts the list back as it was and the dialog says why
  and stays open. Delete folder takes the folder apart: its servers stay in
  their places, each on its own, as dragging every server out does. The core
  keeps the dialog in `AppState::folder_settings` (`application/rail_folders.rs`)
  and sends `DiscordCommand::EditFolder`; `tracker::edit_folder` applies it
  before Discord confirms it, and `Discord::edit_folder` saves it.
- A server out of reach in a Discord outage (`GUILD_DELETE` with
  `unavailable`, or READY listing it so) stays in the rail, faded, as last
  known, until its `GUILD_CREATE` brings it back. Only a `GUILD_DELETE`
  without `unavailable`, as when the account leaves, removes it.
- Server icons and avatars come from Discord's CDN, which needs no login.
  Yapfast asks for each one once it shows: in the rail, beside people in a
  voice channel of the open server, in the call, or beside a message. A
  member's server avatar wins over their own. Yapfast decodes them at 128px
  before the UI sees them. For a still 128 × 128 PNG under 48 KiB the
  window can trade the original decoded pixels for the first fitted copy
  and keep the PNG in memory. A second size or a request for the original
  restores the full pixels once and releases the PNG. Neither step needs
  another download. Once more than 400 have arrived, those off
  screen go, and Yapfast asks for them again, from disk, when they show.
  Custom emoji stay, since the picker asks for hundreds at once.
  Initials show until a picture arrives or when it fails. A download that
  may work later, when the CDN is out of reach, fails or answers 429, is
  tried up to six times; every download then waits together, 10 seconds
  and doubling up to five minutes, so a CDN in trouble hears from Yapfast
  rarely. One Discord refuses, such as a 404, isn't tried again. A server
  without an icon keeps its initials, and a person without
  an avatar gets Discord's default avatar for their account.
- Who reacted comes as Discord's client asks for it: `GET
  /channels/{c}/messages/{m}/reactions/{emoji}?limit=3&type=0` for a
  reaction's tooltip, and `limit=100` with `after`, the last user id, for each
  page of the Reactions window. Users come by id; those not known in the
  server are asked for over the gateway first, so the names are server
  nicknames, as Discord's client shows them. A moderator removes someone's
  reaction with `DELETE …/reactions/{emoji}/0/{user}?location=Message&burst=false`.
  Super reactions aren't listed apart yet.
- Messages support text, replies, edits, deletions, reactions, mentions and
  attachments. Up to ten files go with a message, uploaded to Discord's
  storage first and then named in the message. As in Discord's client,
  each file asks `POST /channels/{id}/attachments` for its upload URL and
  then `PUT`s itself there, all files at once; if one fails, the others
  are deleted. In server channels and DMs, the pending message shows a
  progress bar based on the total attachment bytes passed to the HTTP client.
  Files stream from disk in 64 KiB chunks, including those in forum posts,
  app commands and forms. Once the bar fills, the row shows
  "Processing...", as Discord's client words it, while Discord finishes
  the uploads and creates the message. Each file is limited as
  Discord limits it: 20 MB without Nitro, 50 MB with
  Nitro Basic or the old Nitro Classic, and 500 MB with Nitro, by the
  account's `premium_type`. A server boosted to level 2 allows 50 MB and one
  at level 3 100 MB to everyone, whichever is higher. Discord sends the
  server's `premium_tier` in READY and GUILD_UPDATE, and the account's
  `premium_type` in READY and USER_UPDATE. The web client's own constant
  without Nitro is still 10 MiB, but `getMaxFileSize` raises every limit to
  at least 20 MiB (`Math.max(0x1400000, …)`) before it checks a file or names
  the limit, so 20 MB is what it enforces.
- Link previews and bots' cards show from the embeds Discord adds to a
  message: Discord's servers read the linked page's Open Graph tags, often a
  moment after sending, and the preview arrives in a message update. A card
  shows the site, author, title, description, fields and footer behind a bar
  of its colour, with its picture large for articles and videos and small
  beside the text otherwise. In an embed's description, field names and field
  values, custom emoji appear as pictures. They keep their inline size even
  when a field or description contains only emoji. In the iced client the
  card on a dark theme is a darker ground (#242429) with a 1px line
  (#313137) round it that its 4px bar
  covers at the left, the bar #3a3a40 when the embed gives no colour; the
  padding is 10px above, 16px below, 12px at the left and 16px at the right,
  the site 1px and the title 2px above what follows, the description, fields
  and footer in the text colour, a large picture 5px under a title (8px with
  none), and 3px under the card as measured against the next message. A video the media proxy has (`video.proxy_url`)
  plays in place, as an attached one does, under the card's thumbnail as its
  poster, whatever the card's type: vxtwitter's posts come as `rich` cards
  with one. Others, such as YouTube's, show a play mark on the poster and
  open in the browser. Other pictures, the thumbnail beside the text too,
  open in the image viewer, where a right click on the picture
  offers Copy Image, Save Image, Copy Link and Open Link, as the message's
  menu does. Editing the message's attachment list closes its open viewer.
  A linked image or GIF
  shows with the message's images, without its address when that's all the
  message says. A link straight to a video file, which Discord embeds as the
  video alone, plays under the message as an attached video does, its first
  frame from the media proxy as its poster. Pictures come through Discord's
  media proxy (`images-ext-*.discordapp.net`), so Yapfast never contacts the
  linked site, and embeds of a message marked to hide them don't show. Link
  previews that arrive as `type: "components"` embeds show as app cards.
  Only their link buttons are active. A spoiler around the link covers the
  whole card until clicked. Turning off link previews or removing embeds
  hides these cards and leaves the message's own components alone. A found
  message (a pin, a search result, a mention, an unread preview, a ping or a
  thread's start) shows each embed as a compact card of its text alone: its
  bar, site, author, title, description, fields and footer, with no pictures;
  turning off link previews hides those too. If a spoiler hides a link,
  the timeline and found cards omit the message's embed cards until the
  link is revealed. Spoilers in embed descriptions and fields each have
  their own cover. A found card reflects reveals when it is rebuilt and
  shows `(spoiler)` for hidden text in its plain title. Hovering
  an embed card on a message you authored (or on anyone's in a server channel
  where you hold `MANAGE_MESSAGES`) shows a `×` beside its top-right corner,
  as Discord's client does, when the message keeps something besides its
  embeds: text, stickers, components or a poll. A picture or GIF shown on its
  own, without a card, has none. The `×` asks first ("Remove All Embeds"),
  unless Shift is held, then calls `PATCH /channels/{id}/messages/{id}` with
  `flags | SUPPRESS_EMBEDS` (`1 << 2`) to remove every embed on that message
  for everyone, leaving only the raw link without marking the message edited.
- Discord's own links to a server, channel, message or person open that
  place in Yapfast, DM links included; an invite opens Join a Server first,
  an event link shows the scheduled event with its Interested button
  ([Event links](servers.md#event-links)), and a gift link
  (`discord.gift/…`, `/gifts/…`) shows the gift and redeems it on the click,
  never from opening the link (`link.rs`, `gift.rs`). A gift code drops the
  dashes that may group it, as Discord's client reads it. A gift that needs
  a payment source, or is from a promotion, offers its link in the browser
  instead, since only Discord redeems those. A dialog closed while its gift
  is redeeming and opened again shows it still redeeming, and Discord's
  answer. The same reader takes web, `discord://` and `yapfast://` links
  handed to a start. Only Discord's own hosts and snowflake ids match, so a
  look-alike stays an ordinary web link. Discord pages Yapfast has no screen for, such
  as the shop and server templates, still open in the browser, as does a
  link Yapfast can't show: to a server the account isn't in, or any while
  Discord is offline (`AppState::opens_discord_route`).
- An authorization link (`/oauth2/authorize`) shows what the application
  asks for, in the words of Discord's page, and authorizes it only on the
  click, in the server picked (`link.rs`, `oauth.rs`). A red line warns of
  the `rpc` scope, which controls the Discord client, and of a bot asking
  for Administrator; a bot's permissions no role switch names count as
  "N more". A link that locks its server shows that server and can't be
  moved to another: if the account can't add apps there, the dialog says so
  and offers no Authorize. Like Discord's client, Yapfast sends only the
  fields it read (`client_id`, `scope`, `response_type`, `redirect_uri`,
  `state`, `nonce`, the PKCE pair, `integration_type`), rebuilt into each
  query, with the server and permissions in the body; a link naming one of
  them twice opens in the browser, as do links without scopes (install
  links, whose scopes Discord's page reads from the application), links
  asking for `webhook.incoming` (which needs a channel picked) and links
  with a scope Yapfast can't describe. Afterwards Yapfast goes where
  Discord's answer (`location`) says: a page of Discord's own ends the
  dialog at "Authorized", a web page opens in the browser, and any other
  address, such as an app's `myapp://`, is shown to copy and never opened,
  as no link in a message starts another program (`links::openable`).
- Animated GIFs, APNGs and animated WebPs play, in messages, as stickers and in
  the image viewer. The media proxy keeps GIFs as GIFs; other pictures come as
  WebP, asked for with `animated=true` as Discord's client does, so an animated
  one, such as vxtwitter's AVIF GIFs, stays animated rather than turning into
  its first frame. An animation keeps its first frame in memory, and its file
  in `discord-pictures/`, or in memory when it isn't kept there, as one over 8
  MB isn't. Its frames decode one at a time on the UI thread as they show,
  reading the file, and a second after it last showed, as when its row scrolls
  away, it lets its decoder go. Decoded whole, a few seconds of a GIF take tens
  of megabytes. Frames shorter than 20 ms play at 100 ms, as browsers do. Tenor
  and Giphy links arrive as MP4 "gifv" embeds, which play the same way, silent
  and looping, from the proxy's copy of the MP4 (`video.proxy_url`): up to a
  minute of it, decoded by the FFmpeg, libvpx and dav1d inside libwebrtc
  (`native/video.c`). One that can't be decoded shows its still picture. It's
  named and saved as its video, not its picture.
- Attached videos show their poster, which the media proxy makes from the
  first frame (`proxy_url?format=webp`), with a play button; they play in
  place, with sound, under a bar to pause, move through them, mute (the
  wheel over the button or its slider turns the volume 5%) and show them
  full screen. Full screen, as the image viewer shows a picture, the
  video is enlarged to fit the window with its bar under it; Space plays or
  pauses it, the arrow keys move five seconds, and Escape brings it back to
  its cell. A right click on it offers Save Video, Copy Link and Open Link. The worker draws its pictures at the size they show: playing,
  the next ones come at a new size; paused, the one showing is redrawn,
  which moving back to it would hold up while playing. MP4, MOV and WebM
  play, with H264, VP8, VP9, AV1 or HEVC pictures in 4:2:0, 4:2:2 or 4:4:4
  at 8 or 10 bits, or 4:2:0 at 12, and AAC, Opus, MP3, Vorbis or FLAC sound.
  HEVC uses the separate FFmpeg decoder on Windows, Linux x86-64 and Linux
  aarch64, where it is built without assembly.
  MP4 and MOV display matrices with quarter turns and reflections are applied
  to the picture and its display size.
  A WebM's transparency shows, at 8 bits: it's a second video, in each block's
  BlockAdditional, whose brightness is the picture's alpha, which
  `native/video.c` decodes with a second libvpx decoder when a packet has one.
  The file downloads into `discord-videos/` beside the account file, and
  plays as it arrives. It downloads in parts, with HTTP Range requests, as
  a browser plays a video (`playback.rs`): from its start, and from any byte
  the worker waits for more than 4 MB past the part arriving, which the
  worker reports (`Report::Needs`) and is told of as bytes arrive
  (`Control::Arrived`). An MP4 whose index comes after its pictures, as OBS
  and many recorders write them, so opens once its last bytes arrive rather
  than the whole file, and moving ahead plays from there; the gaps fill in
  after. A part asked for where the worker waited runs at least 1 MB before
  another wait moves the download. A server that ignores ranges sends the
  whole file, which then downloads from its start as it comes. It goes
  when the video stops, as when its channel, or its thread beside the
  channel, closes. Sound plays on the
  call's speakers through `audio_io.rs`, on Linux and Windows. Over the
  mute button a slider sets how loud, as does the wheel; its travel is
  squared, so its middle sounds about half as loud. Turning it to nothing
  mutes, and unmuting brings back the level it had. The next video plays as
  loud, until Yapfast closes.
- Attached sound files play in their cards, as Discord's audio player has
  them: a file whose name ends `.mp3`, `.m4a`, `.ogg`, `.opus`, `.wav` or
  `.flac`, in any case, and that has no picture's width and height, which is
  Discord's client's own test (`plays_as_audio` in `yapfast-discord`). The
  card is the file's, with a note for its icon, over the controls of a video
  without full screen: Play, its time, the track to move through it, and
  the mute with its volume, which a video's sets too. It plays as a video
  does, from the file's own `url`: the same download in parts into
  `discord-videos/`, the same worker, and one at a time, so it stops a
  video and a video stops it. The worker opens only the file's sound
  (`Job::Play` with `audio`), plays it on the call's speakers, and reports
  its clock's time four times a second and after a move
  (`Report::Played`), as it has no pictures to carry it. It needs the
  speakers: without them it stops and says so. FFmpeg's MP3, AAC, FLAC,
  Ogg (Vorbis and Opus) and WAV (PCM, A-law and mu-law) readers play them.
- A voice message, a message flagged `IS_VOICE_MESSAGE` (`1 << 13`) whose
  only attachment is its Ogg Opus recording, shows as a pill instead of a file
  card, mixing Discord's phone and desktop players: a round button that plays
  or pauses it, its waveform as 32 round bars, and how long it plays. The
  bars come from the attachment's `waveform`, base64 of up to 256 loudness
  bytes, each bar the loudest of its stretch; the length from its
  `duration_secs`, in whole seconds rounded up, as Discord's client has it.
  Playing, the bars fill up to where it has played and the time counts down
  what's left of the recording, at any speed. The time keeps the width of
  its widest, so the pill doesn't change width as it counts. While the
  pointer is on the pill, or its volume is open, a speed button and a volume
  button show after the time; with animations off they always show. The
  speed button goes from 1x to 1.5x to
  2x and back. The volume button mutes and unmutes, keeping the volume to
  unmute to, as Discord's does; the pointer on it opens an upright slider
  over it, as Discord's desktop player has, from 0 to 100%, squared as a
  video's is. The slider stays while the pointer is on the button or on it,
  and goes once the pointer has left both; the wheel over it turns it 5%.
  Once pressed it takes the keys: Up and Down turn it 5%, Page Up and Page
  Down 20%, and Escape closes it. Moving it unmutes, and 0 mutes.
  All of them apply to the one playing at once and to the next, until
  Yapfast closes. The recording downloads whole, up to 16
  MiB, and is kept in memory while it's the last one played; it decodes a
  packet at a time on a thread of its own (`voice_message.rs`), is sped up
  at the same pitch by WSOLA, as FFmpeg's `atempo` does (Yapfast's FFmpeg
  has no filters), and plays on the call's speakers through `audio_io.rs`,
  on Linux and Windows. One plays at a time: playing another stops it, as
  does closing its channel, or its thread beside the channel. Paused, it
  plays on from there; at its end it goes back to its start. Pressing the
  waveform moves it there, and it follows the pointer while held, as in
  Discord: playing, it pauses while held and plays on once let go; paused,
  it stays paused; another voice message waits there paused in place of the
  one playing. Moved, its thread seeks the
  recording 80 ms early, Opus's pre-roll, and leaves out what's before the
  time. In writable Discord DMs, and in server channels other than forums
  where this account may send voice messages (Send Voice Messages, as
  Discord's client asks there, not Attach Files), the composer's microphone
  button records 48 kHz mono audio directly into an
  RFC 7845 Ogg Opus stream (32 kbps, capped at 5 minutes) with live elapsed
  time and waveform bars, uploads `voice-message.ogg`, and sends it with
  `IS_VOICE_MESSAGE` (`1 << 13`), `duration_secs`, and a 256-point base64
  `waveform`.
- Markdown shows as Discord's client shows it. Bold, italics, strikethrough,
  inline code, lists and links are runs of styled text
  (`crates/yapfast-iced/src/markdown.rs`, which reads them with
  pulldown-cmark). Headings (`#` to `###`),
  subtext (`-# `), quotes (`> ` lines, or `>>> ` and the rest) and code fenced
  by three backticks are blocks that `blocks.rs` in `yapfast-core` splits out
  by Discord's rules, read from its web client, before anything else changes
  the text. Each is then drawn apart, spaced as Discord's client spaces them,
  with its mentions, emoji and spoilers. Code shows as typed, in the system's
  monospace font, without highlighting. A block fenced as `ansi` shows in the
  colours and styles its terminal codes set, without the codes, in Discord's
  own palette (`crates/yapfast-iced/src/ansi.rs`). Discord shows headings and
  lists only in messages from 22 March 2023; Yapfast shows them in older ones
  too. Rules
  (`---`) and lines under a line (`===`), which Discord doesn't have, show as
  typed. Embeds' descriptions and field values, pinned messages and search
  results show blocks too, a found message's up to 8 lines each. A reply's
  quote of the message above shows it on one line.
- Spoilers, `||like this||`, show under an opaque cover that a click lifts.
  A covered run is drawn blank on a ground of its own colour, with a link to
  `yapfast:spoiler/{item}/{n}` that the click follows
  (`Ctx::run_span` in `crates/yapfast-iced/src/markdown.rs`). A spoiler in
  a reply
  or a notification reads "(spoiler)". Attachments named `SPOILER_...` or
  flagged as spoilers, and pictures linked inside a spoiler, show blurred with
  a "Spoiler" label until clicked. A spoiler uncovered stays so while its
  channel is open, and covers again once another opens, as Discord's
  client's do: it keeps the reveal only in the message on screen. The eye
  on a file waiting in the composer marks it as a spoiler, which blurs its
  thumbnail; Yapfast uploads it as `SPOILER_` and its name, as Discord's client
  does. Matrix has no spoiler for a file, so its rooms don't offer the eye.
- Custom emoji show as pictures: in messages, in embeds' descriptions and
  fields, as reactions and in the emoji picker, which lists them by server
  after the frequently used ones, the open
  server's first. In a message each is a run of its own in the text
  (`markdown::with_emoji`), which keeps the picture's room on the line, so
  the text wraps and selects round it, and the picture is drawn there; a copy
  gives back its `:name:`. A message's Unicode emoji are text, drawn from
  Twemoji's pictures. They need no font at runtime:
  `crates/yapfast-iced/build.rs` makes one colour bitmap (CBDT) font of all
  of them (`emoji_font_tables.rs`), which the program carries and every text
  falls back to after DM Sans, so an emoji is as cheap as a letter. An
  emoji of one character answers to its own code point, so text that keeps
  it as typed, as the composer's draft does, draws Twemoji's picture too,
  and a sequence, such as a flag or a skin tone, is joined into its one
  picture by the font's ligatures. A
  `:shortcode:` sent without taking its completion draws as its emoji. A
  picture is 22px in the 16px text, and 48px in the large text a message of
  emoji alone shows. Each bitmap has a transparent margin, so a picture that
  reaches its edge keeps its own fading edge when the renderer scales it.
  A click on an emoji, custom or Unicode, opens its card: its name
  between colons, a line saying what it is, and, for a server's, the server it
  is from, which opens on a click. `GET /guilds/{guild.id}/preview` says how
  many of the server's members are online and whether Discover lists it, so
  the card shows "3,999 Online" beside "Discoverable Server". It is asked
  for once for each server and kept; until it answers the count is left out,
  and the note follows whether Yapfast has the server as a Community. An
  emoji of a server that can't be reached, one this account never joined or
  one that's gone, draws no server: its card says it is from a server that is
  either invite-only or unavailable, as Discord's does. The card
  follows the emoji through a link on its run
  (`yapfast:emoji/` and the emoji's code points, or `c/`
  and a custom emoji's id), as a mention follows its own.
  The picker, suggestions and reaction buttons show the picture itself; a
  quiet square holds each place until its picture arrives. A message of only
  emoji, up to 30, shows them large, as Discord does. Without Nitro, the
  picker offers only the open server's emoji, none animated, and sending
  turns `:name:` into Discord's `<:name:id>` only for those.
- The emoji picker's Favorites and the start of its Frequently used are the
  account's own, as every Discord client of it shows them: `favorite_emojis`,
  `emoji_frecency` and, for a reaction's picker, `emoji_reaction_frecency` in
  `FrecencyUserSettings`, the second settings protobuf. They come with the
  favourite GIFs' request when Discord connects, and through
  USER_SETTINGS_PROTO_UPDATE, where a partial update's missing field keeps what
  Yapfast had. They're ranked when they come, as Discord's client ranks them
  (`rank_emojis`, the top 42), which weighs a use by its age otherwise than a
  place's. This computer's reaction counts follow them. The settings name a
  custom emoji by its id, shown greyed if it's locked here and not at all if
  the account has left its server, and a Unicode emoji by Discord's name, such
  as `slight_smile`; `crates/yapfast-core/src/emoji/names.rs`, which
  `scripts/discord-emoji-names` writes from emojibase-data (MIT, whose licence
  packages carry), holds those that differ from GitHub's shortcodes, which the
  `emojis` crate knows. A flag comes from its country's two letters. Yapfast
  doesn't change them yet.
- Stickers show as pictures 160px square, as Discord draws them, whatever size
  their picture came at: the 160px one the CDN gives, decoded at that size
  rather than the timeline's preview. PNG and APNG stickers come from the CDN
  and GIF ones from the media proxy. Lottie stickers render locally from the
  CDN's JSON with ThorVG, one frame at a time, and follow the same animation
  playback setting as GIF stickers. Only a Lottie sticker's address
  (`ready::lottie_sticker`) decodes as Lottie; other pictures never reach
  ThorVG's parser, whatever their bytes.
- Messages from people this account blocked show collapsed as "Blocked
  message", which "Show it" opens, and they don't notify or show typing.
  Yapfast learns the blocked from READY's relationships (type 2) and keeps them
  current from RELATIONSHIP_ADD and RELATIONSHIP_REMOVE.
- Messages from ignored users show collapsed in the timeline with a Show
  button and don't notify. Yapfast reads `user_ignored` from relationships.
- A reply's quoted line jumps to the original and highlights it for a
  moment, as described under [jumping to a message](#jumping-to-a-message).
  It says the original was deleted only when `referenced_message` is
  `null`. A message without the field, such as the update that brings a
  link's preview, didn't look the original up, so an update keeps the quote
  it had. A reply never seen with it looks the original up once it's on
  screen: from the messages loaded, or else with
  `GET /channels/{id}/messages?limit=1&around={id}`, as Discord's client
  does, since user accounts can't ask for one message by its id. Any other
  message in the answer means the original is gone. Replies ask one after
  another, with one request for an original at a time; if Discord doesn't
  answer, the line says it couldn't be loaded and still jumps there, and asks
  again the next time the channel opens.
  The quote reads "@Name" in the author's role colour
  (`Reply.color`, from the member's roles when the original is known), in
  regular weight, before 13px text in the secondary colour, with any custom emoji
  in its first line shown inline at 16px (falling back to `:name:` until loaded).
- A picture in a message sits straight on the message background: a
  transparent PNG or GIF shows no backdrop, as in Discord. Only the
  loading skeleton draws a fill.
- The context menus (channel, server, member and message) use Discord's
  shades (`menu`, `menu_line` and `danger_text` of the kit's `Theme`), a
  255px minimum width (224px for a message's), icons only on the rows
  Discord gives them, and a greyed
  "Mark as read" first row when there is nothing to read.
- Desktop notifications follow the person's Discord settings: each channel's,
  category's or server's level (every message, mentions only or nothing),
  falling back to the server's default, with mutes leaving only mentions. DMs
  notify unless muted; message requests and spam don't. Apps' answers to
  slash commands and context menu commands notify as people's messages do;
  joins, pins and call notices don't. Nothing notifies while the account's
  status is Do Not Disturb, and blocked or ignored authors never notify.
  Blocking someone mid-session collapses their messages already in view,
  or hides them with Hide blocked on; unblocking shows them again.
  Notifications show while Yapfast
  isn't in front, titled with who wrote where, and clicking one opens the
  conversation. On Linux they go to the freedesktop notification service; on
  Windows they're toasts ([Windows](../windows-beta.md#notifications-on-windows)).
  Each also plays Yapfast's message sound, or its mention sound, unless it's in
  the conversation in front; see [voice](../voice.md#sounds).
- Mentions in messages are links on a light fill, in the role's colour for a
  role and the theme's mention colour for anyone else, as Discord shows them:
  a person's mention is not in their role's colour, though their name in a
  message and in the suggestions is. A person's opens their profile
  card beside the mention, and a role's lists the members Yapfast has seen with it (from member lists, messages
  and member requests), each opening their card in turn.
- Typing `@` suggests who to mention: the channel's listed members, those who
  wrote lately, this account among them as in Discord's client, and server
  members a search by name finds (the gateway's
  member request with a query, as Discord's client does), then the roles
  anyone may mention, and every role with @everyone and @here for those
  allowed to mention everyone. Sending turns each `@Name` into Discord's
  `<@id>` or `<@&id>`. Saving an edit also turns the `@Name` of anyone the
  message mentioned into their `<@id>`, even someone no longer suggested; a
  name two of them share stays text.
- Typing `#` in a server channel suggests the server's text and voice
  channels this account can see, in Discord's order, under CHANNELS, voice
  channels with a speaker. Sending turns each `#name` into Discord's `<#id>`;
  of channels whose names differ only in case, the one written so, and of two
  written alike, the first listed. A `<#id>` of a channel in the message's
  server shows as a mention, and clicking it opens the channel, a voice
  channel's chat without joining its call. Any other shows as `#channel`.
- Who else is typing shows above the composer, for ten seconds after Discord
  last said so or until their message arrives, and on a DM's row in the DM
  list, in place of the status dot, whichever conversation is open. Writing
  tells Discord Alice is typing, at most every eight seconds, unless a
  setting turns it off.
- Clicking the account's avatar or name, bottom left, opens a menu of Online,
  Idle, Do Not Disturb and Invisible, as in Discord. Yapfast saves the choice in
  the settings below and sends it with opcode 3. Do Not Disturb holds back
  Yapfast's message notifications. Closing Yapfast takes the person offline, like
  closing the Discord app.
- The same menu ends with Edit Profile, which opens the [main profile's
  editor](people.md#editing-ones-main-profile), as Edit profile in My account does.
- The custom status shows under the account's name. "Change custom status" in
  that menu, or "Set a custom status" in My account, sets it: an emoji from the
  picker, words, and when it clears (never, 30 minutes, an hour, four hours,
  or at midnight). Discord keeps it in the account's settings, a protobuf
  (`PreloadedUserSettings`, field 11), which arrive in READY as
  `user_settings_proto` and change in USER_SETTINGS_PROTO_UPDATE. Yapfast reads
  only the status and custom status from it, and changes either with `PATCH
  /users/@me/settings-proto/1`, whose body sets nothing else. Discord resets
  what such a body leaves out of a top-level field, so each change of the
  status, the custom status or [game sharing](people.md#game-detection)
  sends the whole `StatusSettings` with the one field changed, fields
  Yapfast doesn't know included: a new custom status keeps Do Not Disturb.
  As in Discord's client, a change starts from the `StatusSettings` READY
  or the last update brought, never from a GET, and joins the changes still
  on their way, each PATCH carrying all of them, so changes made quickly
  keep the order they were made in. A new status drops the old one's
  `status_expires_at_ms`, so it stays until changed, and sets
  `status_created_at_ms` to now, or keeps it for the same status; a new
  custom status says when it was set in its `created_at_ms`. A cleared one
  is left out, and an update whose `status` has no custom status clears it,
  as when another device clears it or it runs out there. Each session shows the status to others itself, so Yapfast sends it with
  opcode 3 once connected, whenever the settings change, and clears it when
  it ends. A custom emoji in a status needs Nitro.

## Unread messages in the inbox

The inbox's Unreads tab lists the rooms Discord's would: a channel with
unread messages or a mention, a DM only with a mention, nothing muted
(itself, its category or its server), in Discord's order (DMs, then rooms
with mentions, rooms notifying for all messages, the rest, and those whose
notifications are off last, under "Notifications disabled"). For each room
near its top, and more as it's scrolled (ten at a time, and on by itself
while fewer than six show), Yapfast asks for its unread messages without
opening or reading it:
`GET /channels/{id}/messages?limit=26&after={last read}` (or the newest 26
for a room never read), keeping the oldest 25 and knowing from the 26th
that more wait, for "View all unreads". Discord's client asks one room at a
time, around the read mark (`limit=30&around={last read}`), and keeps those
after it; asking after it gives the unread ones alone. Nothing of them is
kept in the channel's history, and none of them acknowledged; they go when
the tab closes. As in Discord's, a room's messages are asked for once while
the tab is open: those that come after show the next time it opens. A forum,
or a room that isn't Discord's, shows its header alone.
Mark As Read acknowledges the room as its menu does (through the batched
`POST /read-states/ack-bulk`), Mark All as Read every room listed, and
Ctrl+Z after Mark As Read marks the room unread from where it was read up
to, as Mark Unread does (`POST /channels/{id}/messages/{last read}/ack`
with `manual`).

## Recent mentions

When the inbox's Mentions tab first shows, as Discord's client asks, Yapfast
asks Discord for this account's recent mentions,
`GET /users/@me/mentions?limit=100&roles=…&everyone=…[&guild_id=…]`: the
messages that called on it in the past week, by name, by a reply that
pinged it, through one of its roles in the message's server, or with
@everyone or @here, newest first (docs.discord.food, "List Recent
Mentions", where `roles` and `everyone` default to true). Discord keeps
only that week, so an older ping never comes from this page: opening its
channel brings it into the Mentions tab instead, which merges the open
rooms' pings with the fetch, newest first. A reply that didn't ping, or
the account's own message, isn't one. It keeps up to 100 of each in
memory, one per message, and shows the newest 30 as a pinned message or a
search result shows: the author's name, colour and avatar in their server,
and the message's text, files and embeds, their pictures coming when they
show. Nothing is acknowledged at Discord, so the inbox there stays as it
is.

The tab's Filter button (Discord's `navId:"mentions-filter"` menu) holds
three boxes, as Discord's client words them and starts them, all on:
"Include @everyone mentions", sent as `everyone`; "Include @role
mentions", sent as `roles`; and, only while the open room is in a server,
"Include all servers": off, the request names that server as `guild_id`.
The client sends `roles` and `everyone` with every request and `guild_id`
only for one server. A box changed asks again at once; so does the tab
showing after Discord reconnects, and, while only one server's list,
after another channel opened, as the client marks its list unloaded on
selecting a channel. Asked without a server (in a DM, say), "Include all
servers" turns back on, as the client's store does. A narrower filter
keeps the list until the answer replaces it, and hides meanwhile what it
leaves out, as does every ping the open rooms bring: one in another server
while only this one's list, one that calls on the account only with
@everyone or @here, or only through a role, while that kind is left out;
naming it or replying to it always shows. A wider one empties the list
until the answer comes, as the client clears its own. Like the client's
`recentMentionFilterSettings` in local storage, the filter stays on the
device (`recent_mention_filter` in `layout.json`), not with the account.
All of this is from the client's code (the menu, the store's defaults and
its `SET_RECENT_MENTIONS_FILTER` and `CHANNEL_SELECT` handlers, and
`fetchRecentMentions`); which kind a ping in the open rooms is comes from
the mentions its text shows, Yapfast's own reading.

## Bots' buttons, menus and forms

A bot's buttons and select menus under its message work in the timeline and
in a thread, and the form (modal) a bot opens shows as a dialog. Each sends
`POST /interactions` from the linked account's gateway session, as Discord's
client does (docs.discord.food, "Receiving and Responding"): type 3 for a
button or a pick in a menu, with the message, its flags and the control's
`custom_id`, and type 5 for a form submitted, with the form's id and what was
entered. Discord answers 204, then tells over the gateway, by the nonce the
request carried, that the app answered (INTERACTION_SUCCESS), failed
(INTERACTION_FAILURE) or opened a form (INTERACTION_MODAL_CREATE). Only a
click or a submit sends one, and none is sent again on its own.

- A message's controls wait while one of them waits for its bot, and only
  that message's, as Discord's client queues one interaction a message;
  another bot's message can still be used. The gateway's word, by nonce,
  ends the wait. Once Discord took the request, Yapfast waits 15 seconds
  for it, which a reconnect can lose; with none, the bot "did not respond",
  in Discord's words. Discord itself fails a bot after 3 s.
- A failure says why under the message's controls, as Discord's client
  does: "This interaction failed", "The application did not respond" for a
  bot that didn't answer in time, or "Slow down! You're clicking too fast."
  when Discord refused the request for that (429). The line stays until the
  channel changes or a control of that message is used again. Another
  refusal says "This interaction failed"; a request that couldn't be sent
  gives Yapfast's reason.
- The app a control names is the message's `application_id`, or else its
  author's id, which a bot's user shares with its app, as Discord's client
  sends it; Yapfast asks nothing more just to send a click. A menu's picks
  go as `values`, with the menu's kind as `type` beside them.
- A select menu opens as a dropdown under itself, above when there's no room
  below, with each option's emoji and description. A menu of one option
  sends the option clicked at once, and closes; clicking the one it already
  has only closes it. A menu of several sends when it closes, by a click
  outside or Escape, and only if what's picked changed and is as many as it
  takes. Menus of people, roles and channels have a search field.
- `INTERACTION_MODAL_CREATE` opens the app's form wherever Yapfast is, since
  Discord sends it only to the session that asked, even after its control
  stopped waiting; when it leaves out the server, the control's room, or
  else the form's channel, gives it. A form shows its text (TEXT_DISPLAY, as
  Markdown, as a message's, sent back as `{"type": 10}` alone, as Discord's
  client does), text inputs, select menus (the same dropdown,
  taking what's picked rather than sending it), radio groups (RADIO_GROUP,
  sent as `value`), checkbox groups (CHECKBOX_GROUP, as `values`), checkboxes
  (CHECKBOX, a `value` of true or false) and file uploads (FILE_UPLOAD), each
  with its label's description. A file upload's files are uploaded first, as
  a command's are (see "Sending apps' commands"), `data.attachments` naming
  each by its place, and the upload's `values` holding those places as
  numbers. A radio group left alone goes as `"value": null`, as Discord's
  client sends it. A part Yapfast can't fill shows as such,
  and the form can't be sent from Yapfast; a form Yapfast can't read at all
  says so. A form that fails, or isn't complete, stays open with what was
  entered and why, in the form, until something is changed.
- The people, role, mentionable and channel menus offer the people, roles and
  channels Yapfast knows, and searching people asks Discord for the server's
  members who match. Channel menus keep to the bot's channel types, visible
  categories included, and a default pick shows its name, or its id when the
  name isn't known. An optional single pick can be cleared.
- Link buttons open their address. A premium button says "Open in Discord"
  and opens the SKU's store page in the browser,
  `discord.com/application-directory/{app}/store/{sku}` (Discord's own docs,
  "Managing SKUs"), `{app}` the message's application, or the bot's own id
  when the message doesn't name one; nothing is bought through Yapfast, and
  the SKU's name and price aren't asked for.
- Pictures in a gallery or beside a section are read by a screen reader by
  their alt text (`description`), as an attached picture's is.
- An app that answers with a web page in a window
  (INTERACTION_IFRAME_MODAL_CREATE) says to use Discord for it.
- Yapfast doesn't unarchive a thread before a control in it is used, as
  Discord's client does, and doesn't count a bot's reply carrying the nonce
  as its answer; Discord sends `INTERACTION_SUCCESS` as well.
- An app's answer only this account sees (message flag EPHEMERAL, `1 << 6`)
  shows "Only you can see this · Dismiss message" under it, and can't be
  replied to, reacted to, pinned, deleted or forwarded. Discord sends it to
  this account's session alone, perhaps without `guild_id`, so it's placed in
  the server of its channel rather than taken for a DM's message, and it
  counts as neither unread nor read up to. Its channel's history never lists
  it: it stays until it's dismissed or Yapfast closes, and it's never kept on
  disk. Dismiss message hides it for good without asking Discord, which has
  no endpoint for it.
- An answer still to come (flag LOADING, `1 << 7`) shows "{app} is
  thinking…" until Discord updates the message with the answer. Once the
  message is 15 minutes old it says "The application did not respond"
  instead, as Discord's client gives up then; a row already drawn changes
  when it's drawn again.

## Apps' commands

The commands apps offer come from Discord's application command indexes
(docs.discord.food, "Application Commands"): `GET
/guilds/{id}/application-command-index` in a server,
`/channels/{id}/application-command-index` in a one-to-one DM with a bot,
and `/users/@me/application-command-index` for the apps the account
installed for itself. As in Discord's client, no other DM's or group DM's
is asked for. They're merged in the place's order, then the account's; a
command in both is the account's copy, with its app as the place's index
has it. Each is fetched only once the person types `/` in the composer or
opens a message's or a person's menu there, never ahead, and kept until
Discord's client would count it out of date:

- every one in a new gateway session (READY), or after a gateway backlog
  that may have missed a change;
- a server's on GUILD_APPLICATION_COMMAND_INDEX_UPDATE naming a version
  other than the one kept, and with it the DMs with that server's apps'
  bots;
- the account's own on USER_APPLICATION_UPDATE or USER_APPLICATION_REMOVE.

APPLICATION_COMMAND_PERMISSIONS_UPDATE changes nothing, as in Discord's
client. Typing `/` again in the same server asks nothing. An index out of
date is fetched again on its next use, and the one kept is used if that
fails. One that couldn't be had isn't asked for again for 5 seconds, as
Discord's client waits; while Discord is still building one (202), it's
asked again 5 seconds later, up to three times. Up to 16 indexes are kept,
the one used longest ago going first. A DM's that Discord refuses leaves
the account's own. An index changing while the open picker waits for it is
asked for again.

A command is offered where the person may use it, step by step as Discord's
client decides:

- Its `contexts` take the place: a server's channel, the DM with its own
  app's bot (`bot_id`), or any other DM or group DM. A command without
  `contexts` goes in servers and in its bot's DM, unless its
  `dm_permission` is false.
- An age-restricted (`nsfw`) command shows only to an account Discord lets
  see age-restricted content (`nsfw_allowed`), and there only in an
  age-restricted channel (a thread takes its channel's), in a server marked
  explicit or age-restricted (`nsfw_level` 1 or 3), or in DMs when the
  account's settings offer such commands there (`view_nsfw_commands`).
- In a server, an owner or administrator may use every command, and so may
  the account on a command installed for it (from its own index, with
  `USER_INSTALL` among its `integration_types`). Otherwise a command of an
  app installed in the server needs View Channel, Use Application Commands
  and Send Messages in the channel (Send Messages in Threads in a thread).
  Then the channel's override, first the command's, then its app's: the
  channel's own (a thread takes its channel's), else all channels' (the
  server's id less one). Then the command's own override for this account,
  its roles (any allowed, else any denied) and @everyone, which decides;
  without one, the app's, which can only refuse. Last, the command's
  `default_member_permissions` must all be held; `"0"` leaves it to
  administrators. A timed-out member's permissions are those a timeout
  leaves, View Channel and Read Message History, so a server's commands go.

Message and user commands are for those menus (see "Apps" below); the
composer offers the slash commands:

- Typing `/` at the start of a channel's composer opens the picker over it,
  as Discord's does. It lists the slash commands the person may use there, a
  subcommand as its own row, as `config set`, in the index's order, each with
  its app's icon and name, and narrows them as a word of the name is typed,
  or as a name with a subcommand's is, as `config s`. Up and Down choose,
  Tab, Enter or a click picks, and Escape closes it until the `/` goes, also
  while it says the commands are coming or that none match. A
  command's whole name and a space picks it, as in Discord's client, what
  follows going to its first option; text that names no command goes as a
  message. Enter sends nothing while the room's commands are still coming,
  and Up doesn't edit the last message while the picker or a command is
  open.
- A picked command shows as pills over the composer, one for each option,
  each as wide as its name, value and error up to the composer's width,
  wrapping onto more rows as needed, and the composer's text writes the
  focused one. Tab and Shift+Tab move
  between them, as does a click on a pill. Escape stops writing the command,
  and Backspace in an empty first option puts its name back to pick again.
  The `/word` typed to find it isn't kept as a draft, and neither is what an
  option holds.
- An option with `choices` lists them, a boolean lists True and False, and
  user, role, mentionable and channel options list the people, roles and
  channels mentions would offer. A user or mentionable option asks Discord
  for the server's members named as typed, as a mention does, unless it
  already offers enough; a mention or id pasted in names one not listed. A
  channel option keeps to its `channel_types`, by each channel's own type,
  as the command was picked. An option with `autocomplete` lists the app's
  answer to what was typed (see below). A file option opens the file picker
  on Enter or a click.
- Discord leaves the checks to the client ("This validation is client-side
  only"), so Enter runs the command only when each option passes them:
  required options filled, whole numbers and numbers within `min_value` and
  `max_value`, text within `min_length` and `max_length`, a choice's name or
  a known person, role or channel. Until then each wrong pill says why in red,
  and the first takes the composer. The wording is Yapfast's; Discord's isn't
  documented.

### Apps

A message's menu and a person's offer the open channel's message commands
(type 3, `MESSAGE`) and user commands (type 2, `USER`) under "Apps", a
submenu of them by name with their app's name under each, as Discord's
does.
The same rules decide which the person may use there as for slash commands.

- A message's menu has Apps on a Discord message that was sent, not on one
  still sending or failed, an answer only the account sees or one still
  thinking (flag LOADING), or Yapfast's
  "Sending command…" row. It opens beside the menu on hover or a click, on
  the left near the window's right edge. A message in the thread beside the
  channel has none: Apps offers the open channel's commands.
- A person's menu has it before Invite to server and friendship, in the open
  server channel or DM; a DM's own menu in the list has it while that DM is
  open. Matrix people have none.
- Opening either menu asks for the channel's index if it isn't kept, and
  Apps shows once it comes: a person's menu open meanwhile is built again.
- A choice runs the command at once on that message or person, with no
  options; it is sent and shows as sending as a slash command does (below).

## Sending apps' commands

An app's command is sent as Discord's client sends one (docs.discord.food,
"Create Interaction"): `POST /interactions` of type 2 from the gateway
session, with the command's `id`, `name`, `type` and `version` and the whole
entry of the command index as `application_command`. A chat command carries
its `options`, a subcommand or group nesting its own; a context-menu
command carries its `target_id` instead: the message's id or the user's.
An app answers one with a type 23 message, which shows as a reply when it
names the message it ran on (docs.discord.food gives `referenced_message`
for type 23 as for replies). Like Discord's client, every command says
`analytics_location: "slash_ui"`, which docs.discord.food gives as
"executed from the chat bar", a context menu's too, and its `data` always
has `options`, empty for a context menu, and the `guild_id` of a command
made for one server. `application_command` is the index's entry exactly as
Discord sent it. Only sending the command sends one. A 429 sends it once
more after Discord's wait, as Discord's client sends a command or a form
again; a click on a bot's control or an autocomplete isn't.

- Files are uploaded first, as a message's are (`POST
  /channels/{id}/attachments`, then the file to the address it gives), and
  the JSON names them in `data.attachments` as `{id: "0", filename,
  uploaded_filename}`, as Discord's client does; a file option's value is
  that place, as a number. Up to 25 files. Uploads a refused command didn't
  use are deleted.
- As with a bot's buttons, Discord answers 204 and tells the rest over the
  gateway by the nonce: INTERACTION_CREATE gives the interaction's id, which
  the answer's message names in `interaction_metadata`, then
  INTERACTION_SUCCESS or INTERACTION_FAILURE, or a form. A deferred answer
  is a message with the LOADING flag and no content, which a MESSAGE_UPDATE
  fills in.
- Until the answer comes, the channel shows a row from the app saying
  "Sending command…", Discord's client's own words for a command in flight,
  by the command's nonce. The answer's message names the
  interaction INTERACTION_CREATE gave (`interaction_metadata.id`) and takes
  its place; INTERACTION_SUCCESS, or a form, ends it too. A command Discord
  or the app refused, or that Discord never confirmed, says why there
  instead, with Retry, which sends it again with a new nonce, and Cancel.
  The row is Yapfast's own and lives only while Yapfast runs.
- An option whose app completes it (`autocomplete`) asks the app for its
  choices with a type 4 interaction, debounced as Discord's client does it:
  the first keystroke asks at once, and the others once typing pauses for
  500 ms. It carries the same data, without files, the option typed in
  marked `focused` with its value as text. Only the newest answer
  (APPLICATION_COMMAND_AUTOCOMPLETE_RESPONSE) is shown; a keystroke within
  the pause, or one after an older autocomplete was sent, drops the older
  one. Text the app already answered for that option shows its answer
  again without asking, as Discord's client keeps them. A failed or
  unanswered autocomplete keeps the choices shown.

## Who used an app's command

An app's answer names the interaction it answers in `interaction_metadata`
(docs.discord.food, "Message Interaction Metadata Object"), or, on older
messages, only in the deprecated `interaction`, which Yapfast reads
without the other. Over the answer, where a reply would quote, a line says
who used which command, as Discord's client heads one:

- A slash command (`command_type` 1, or the deprecated object): "Ann used
  **/config set**", the name with its subcommand group and subcommand as
  Discord sends it, with Ann's avatar and role colour. A form's answer
  (type 5) names the command that opened the form, from
  `triggering_interaction_metadata`; the person is the one who sent it.
- A user command (2): "Ann used **High five** on @Bob", from `target_user`.
- A message command's answer (type 23, `command_type` 3) quotes the message
  it was used on instead, as a reply: `referenced_message`, which Discord
  sends with it, else the message `message_reference` or
  `target_message_id` names, looked up as a reply's original is.
- A button's or menu's answer quotes the message with the button, by
  `interacted_message_id`, when Discord didn't make it a reply itself; the
  message the button updated, which names itself there, quotes nothing.

Clicking the name opens the person's card. Clicking a slash command in a
channel's timeline, where one may write, writes `/` and its name in the
composer, as typing it
would, so the picker offers it again; subcommands are left for the picker.
The names are the server's, as the timeline's are. Discord's exact
wording for a user command's target, and whether its client writes a
clicked command in the composer, aren't documented; Yapfast's follow the
docs' fields and Discord's client as remembered.

## GIFs

The GIF button left of the emoji button, or Ctrl+G, opens a picker with two
tabs, GIFs and Emoji, as Discord's does; Ctrl+E opens it on Emoji. The two
share the window: its left edge drags it wider, and each tab fits what it shows
to that width. Discord finds GIFs through Klipy, and Yapfast asks Discord as
its desktop client does, unless the dropdown beside the search chose Tenor or
Giphy. Those it asks directly, as Vencord's GifProviderSwitcher does, with the
same public keys (`yapfast-discord/src/gif_provider.rs`): Tenor's v1
`categories`, `search`, `trending` and `search_suggestions`, Giphy's
`gifs/categories`, `gifs/search`, `gifs/trending` and `gifs/search/tags`,
read into the same GIFs and home Discord's answers give. A GIF picked from
them sends its Tenor or Giphy page, which Discord embeds; `/gifs/select` is
only sent for Klipy's, and only Klipy's home is kept on disk. Klipy's flow:

- The home is `GET /gifs/trending?media_format=tinywebp&locale=en-US`:
  trending terms, each with a picture, and one trending GIF. It shows a
  Favorites tile, a "Trending GIFs" tile and the terms, 110px tall, two to a
  row. A term searches for itself; Trending GIFs lists `GET
  /gifs/trending-gifs`.
- Typing searches with `GET /gifs/search?q=` a quarter second after the last
  key, as Discord's does. Results come in Discord's masonry: columns at
  least 200px wide with 12px gutters, each GIF going to the shortest. Within
  1180px of the end, `GET /gifs/suggest?q=&limit=5` offers other terms, as
  buttons under the results ("Your perfect GIF is in another castle").
- A click sends the GIF's page URL as a message, keeping a reply that was
  being written, and a search's pick is reported with `POST /gifs/select`
  `{id, q}`. Discord unfurls the URL into a gifv embed, whose picture Yapfast
  plays. Shift and a click puts the URL in the message instead.
- A favourite's thumbnail is kept in `discord-gifs/`: a video, or a file up to
  256 KiB, as it came, and any other as a VP9 WebM at the tile's width, which
  keeps its frames and timing. One whose GIF is no longer
  favourited goes when Discord's list comes at a start, and past 200 MiB the
  least lately shown go.
- A start fetches ahead, in the background, four at a time, the favourites
  missing that need no encoding, up to 150 MiB in all: videos up to 8 MiB,
  named by their address, and other files up to 256 KiB. Most favourites are
  Discord's media proxy of a file, so these downloads come from Discord, though
  outside its API's rate limits. A larger GIF is left for its tile, which
  downloads and encodes it when it first shows: encoding every favourite at a
  start would take hundreds of MiB. One too large or gone gets a `.skip` file,
  so later starts don't ask for it. A host answering 429 ends the fetching until
  the next start, and the log counts what it came to.
- The first GIF of each of the home's trending terms is kept in
  `discord-gif-home/`, fetched when the home's answer comes and pruned to what it
  then offers, so those tiles animate from the disk. Nothing else of the home is
  kept: the Favorites tile shows a favourite, which `discord-gifs/` holds, and
  the Trending GIFs tile loads as it shows. The answer itself is kept beside
  those pictures in `discord-gif-home.json` with the time it came, and a start
  within a day shows it without asking Discord at all, whose trending terms move
  daily. The favourites and the home are asked for once at a start, before the
  picker is opened; if either fails, opening the picker tries again.
- Discord's GIF endpoints take no page cursor — `/gifs/search` gives "as many as
  Discord gives at once" — so trending and search show one page, as Discord's own
  picker does, and there is nothing further to scroll for.
- Only the GIFs in sight, and a screen either side, load and play; they come
  from Klipy's or Tenor's media hosts, at the size they show, and go when the
  picker closes. Dragging the picker wider moves and stretches the tiles
  already shown; a quarter second after the width stops changing, a picture
  whose tile grew by more than a tenth, and that filled its old tile, is
  fetched again at the new size, the old one showing until it comes.
- Favourites are kept as Discord's are, in the second settings protobuf
  (`FrecencyUserSettings`, field 2): a map from each GIF's page to its
  picture, size, format and order. `GET /users/@me/settings-proto/2` reads
  them, the first time the picker opens or a star is pointed at, and `PATCH`
  writes all of them back; USER_SETTINGS_PROTO_UPDATE with type 2 brings
  changes made elsewhere. A star at a tile's top right, or at the top left of
  a GIF in a message, adds or takes one out; a new one gets the highest
  order, and the Favorites view lists the newest first, searchable by name.
  A message's picture has the star when it moves: a gifv embed, or an
  attachment or image embed whose picture Discord flags `IS_ANIMATED` or
  serves as `image/gif`, or one named `.gif`. As in Discord's client, the
  star keys it by the gifv embed's page, an image embed's own link, as when
  a favourite saved under a direct link to its file is sent, or the
  attachment's address. An address on Discord's CDN or media proxy under
  `/attachments/` or `/ephemeral-attachments/` loses its `ex`, `is` and
  `hm`, the signature that expires; any other stays as it is.
- Favourites show at once, without waiting on Discord or the GIF providers.
  Yapfast keeps the list on disk, shows it when the picker opens and replaces
  it when Discord answers; a star used meanwhile shows at once and is
  applied to Discord's list once it comes, so a change made on another
  device stays. Each favourite shown gets a thumbnail in `discord-gifs/`,
  50 MB at most, the least lately shown going first:
  - Tenor's own small MP4 when the GIF is Tenor's: its links name the
    format with a code, `AAAP1` for that MP4.
  - The picture itself, when it's a video or no larger than 64 KB, which
    keeps a small GIF's transparency.
  - Otherwise a VP9 WebM of it at the tiles' width, made once, off the UI
    thread, with the VP9 encoder already in Yapfast's libwebrtc. It's about
    a fifth of an animated WebP at the same quality, and a fifth of its
    decoding work. A transparent GIF goes over the panel's tone, as VP9
    keeps no transparency.

  The picture downloads to disk as it comes, so a full-size GIF of tens of
  megabytes takes no memory, and the thumbnail plays from its file.

## Mark Unread and message links

A message's menu offers Mark Unread and Copy Message Link after Pin, and
Copy Message ID last, after Delete, as Discord's client orders them, on any
sent message of a Discord channel, thread or DM. Alt+Enter on a message,
Discord's key for it, marks it unread too. Copy Message Link copies
`https://discord.com/channels/{server or @me}/{channel}/{message}`, and Copy
Message ID the message's snowflake. Discord's client shows Copy Message ID
only with Developer Mode on; Yapfast has no such setting, and offers it as
it offers Copy ID on channels, servers and people.

Mark Unread does what Discord's client does: the channel is read up to the
newest loaded message before the one chosen, or up to the millisecond before
it when none is loaded, and `POST
/channels/{channel}/messages/{that one}/ack` says so with `{"manual": true,
"mention_count": n}`, where n counts the loaded messages after it that call
on this account; in a DM every one from someone else counts, as Yapfast
counts DM mentions everywhere. Discord sends back
`MESSAGE_ACK` with `manual` and that count, which sets the channel's read
state as any acknowledgement does. Yapfast sets it at once, drops a read of
the channel still waiting to go, and puts the "New" divider above the
message. With "Mark messages read on Discord" off it stays in Yapfast, as
reads do. The channel then isn't read again while it shows, even with its
newest message in view, until another channel or thread opens, as in
Discord's client.

Discord's client also marks a thread it isn't in, or an archived one, after
joining it or opening it again; Yapfast offers Mark Unread only in threads
this account is in that aren't archived. Its Bookmark Message, which saves a
message to the inbox's "For Later" list with `PUT
/users/@me/saved-messages/{channel}/{message}`, isn't here: it needs that
list to be useful, and Discord's client offers it only where a switch
Discord controls turns it on.

## Stickers

A Stickers tab in the same picker, beside GIFs and Emoji, and a sticker button
of its own between the GIF's and the emoji's. A search field heads it, as
Discord's client's does: what it holds lists the matching stickers alone, the
best first, and Enter sends the first of them. A sticker matches by its name,
by its server's or pack's name, and a server's sticker by its tags (its related
emoji's name), as Discord's search scores them: the whole word, its start, or
within a name. Discord's client doesn't match a pack sticker's tags. So
"wumpus" finds Discord's Wumpus packs. The stickers this account may send there
come first, those that need Nitro after them, as Discord's client splits them.
The collections run down its left — Favorites with a star, Frequently Used with
a clock, every server's stickers (the open server's first, the rest in the
order of the server list, as the emoji picker has them), then Discord's default
packs, in the order Discord lists them — and the
grid shows the one the rail chose under the collection's name, in columns of
96px tiles as Discord's client draws them, 4 of them at the 498px the picker
opens at. A click sends one. The picker's left edge drags it wider as it does
for the GIFs and the emoji, and the grid takes another 96px column as it goes;
the width is the same for all three tabs and comes back at the next start
(`picker_width`).

- Favorites and Frequently Used come from the account's settings, as the
  emoji's do: `favorite_stickers` (field 3, `sticker_ids`, `fixed64`s) and
  `sticker_frecency` (field 4, a map from a sticker's id to its
  `FrecencyItem`) in `FrecencyUserSettings`, read with the favourite GIFs and
  emoji at the picker's first opening and again when `USER_SETTINGS_PROTO_UPDATE`
  carries them. Frequently Used ranks the uses as Discord's client does (the
  same weights as the emoji's) and keeps 20, those whose server or pack is
  known. A sticker sent counts at once in the same list, and the stickers this
  device sent, kept in `layout.json`, follow after. Nothing is listed before a
  sticker is used. A star puts a sticker among `favorite_stickers` and writes
  only that field back; the account's other clients share it. Past 250 the
  star is refused with a notice, as Discord's client refuses it. Without a
  Discord account a star is this device's, and Favorites also lists the
  stickers this device starred before. The rail
  buttons carry a star and a clock, Yapfast's own drawing, rather than a
  system emoji.
- A collection's rail button is its picture, 32px: a server's icon, or a
  pack's cover sticker (`cover_sticker_id`, as Discord's rail has it). A server's heading carries the same icon at 16px
  before its name, which is written as it is named, not in capitals.

- A server's own stickers are the guild object's `stickers`, as READY and
  GUILD_CREATE carry them and GUILD_STICKERS_UPDATE replaces them, which is
  where Discord's client reads them: nothing asks for a server's list. One
  with `available: false`, which the server's boosts no longer cover, isn't
  listed, as Discord's client leaves it out. The picker makes its lists from
  the snapshot as it opens, follows a change while it is open, and lets go of
  them as it closes.
- The default packs are `GET /sticker-packs`, with the sticker packs' ids,
  names and stickers. Yapfast keeps them in `discord-sticker-packs.json`,
  public and unsealed, which unlinking deletes, and shows them at once at a
  start within a day of
  Discord's answer; past that it asks again, which the snapshot asks at every
  start and the picker asks as it opens.
- The pictures of every sticker the picker offers — the collection buttons'
  too — are fetched ahead into `discord-pictures/` through
  `DiscordCommand::PrefetchPictures`, as a start and a changed list bring
  them, which downloads and keeps without decoding or holding anything, so the tiles read them from the disk instead
  of waiting on the CDN, and cost no memory until they show. A tile's picture
  is decoded at 96px when it shows, a Lottie sticker's JSON with ThorVG as
  stickers in messages are, and let go of when the picker closes or the tile
  scrolls out of sight.
- A click sends `POST /channels/{id}/messages` with `sticker_ids`, a message of
  the sticker alone as Discord's client sends it; the gateway's MESSAGE_CREATE
  shows it, as it shows a poll. While the composer replies, it goes as the
  reply, with the same `message_reference` and, with the mention off,
  `allowed_mentions` a text reply has, and the reply bar goes once Discord
  took it, as Discord's client sends it through its composer's send. A
  sticker that couldn't be sent says why in the channel.
- Discord's default packs are anyone's to send, and the open server's own
  stickers too; another server's, and every server's in a DM, need Nitro and
  show greyed with a lock until then, as Discord's client has them
  (`SENDABLE`, `SENDABLE_WITH_PREMIUM`). A favourite or frequent sticker from
  a server this account left is no one's. In a server's channel that denies
  Use External Stickers, another server's are locked even with Nitro, as
  Discord's client locks them; until the server's roles are known they
  aren't.
- A sticker sent closes the picker as closing it does, and the renderer's
  caches go a second later.

## Jumping to a message

A reply's quote, a pin, a search result and the banner over the messages
jump to a message. A loaded one scrolls into view. Otherwise Yapfast asks for
`GET /channels/{id}/messages?around={id}&limit=50`, as Discord's client does,
and the messages around it show in place of the timeline: a window of older
messages, with "You're viewing older messages" and "Jump to present" in a pill
over its end. Discord answers around a snowflake even when no message has it,
so a deleted message's place shows, and Yapfast says it couldn't find the
message. A jump into another channel opens that channel at the message.

Scrolling down the window loads the 50 `after` its newest message, and up,
the 50 `before` its oldest, a page at a time. Discord sends at most half a
page from before the snowflake, and as its client does, Yapfast takes fewer
than that, less one (under 24), as the channel's start, so a window around
the first unread message of a new channel asks for nothing before it.
Otherwise it learns where the channel starts from a page before. It learns
that the window reached the newest message from a short page after, or once
it reaches the newest messages Yapfast kept.

While the window shows, the channel's newest messages wait beside it, at
most 200 as a closed channel keeps, and follow new messages, edits,
deletions and reactions; edits, deletions and reactions show in the window
too, but new messages don't go in it. The channel stays unread, and isn't
marked read, until the newest show. Jump to present, sending a message, or a
page that reaches them shows them again without asking Discord, and the
window goes. Leaving the channel lets the window go too, and only the
newest go to disk. Pages loading for a window that a newer jump or the
present replaced are dropped when they come.

Scrolling up by hand makes a window too, as Discord's client does once it
holds more than 120 messages: past the 200 a channel keeps, an earlier page
leaves the oldest 200 showing as a window, and those after them wait beside
it as above, so the pill shows. Scrolling down loads them back a page at a
time; Jump to present, or leaving the channel, shows the newest 200 of the
window and those beside it together, without asking Discord.

The window holds what was asked for, not every page between it and the
present. Growing upwards past 200 messages, it lets go of its newest,
below the screen, which load again; growing downwards it keeps its oldest,
which are above the rows on screen and would move them if they went, until
it joins the newest messages.

## Forwarding

Forward, in a message's menu or with F on it, opens "Forward To", as
Discord's client has it: a search of the conversations the message can go
to, a checkbox on each, the message as a quote, and "Add an optional
message...". Up to five can be chosen, after which the rest grey out and
the heading says "Maximum 5 places at once." Send, or Enter in the
message field, closes the dialog and forwards to each in parallel; with
one chosen, that conversation opens.

Each forward is `POST /channels/{target}/messages` with no content and a
`message_reference` of type 1 (FORWARD) naming the original's message,
channel and server, with `X-Context-Properties` of `{"location":
"forwarding"}`, as Discord's client sends it. Discord copies the original
into the new message's `message_snapshots`, which Yapfast shows under
"Forwarded". Discord takes no text with a forward (error 160011), so the
message added goes after it as one of its own, with the same location, to
each conversation the forward reached. A slowmode channel this account
doesn't bypass gets the forward alone, as the dialog warns, since the
second message would wait out the slowmode. `@silent` at the start of the
message added notifies nobody of either.

Under a forward, a footer says where the original came from, as Discord's
client words it: from a channel of the same server, its name (`#general`,
a thread's in quotes); from another server this account is in, or a
channel of this one it doesn't list, that server's icon and name. Then `•`
and when the original was sent, from its id's snowflake: the time today,
`Yesterday at …`, the weekday within the week before, the date alone
beyond. Clicking it opens the original's conversation at it; one that
isn't listed is asked for, as a link to a thread is. A forward from a DM,
or from a listed channel of the same server this account can't read, has
no footer.

Messages forward as Discord's client allows: those written, by a person or
an app's command, with no poll, call or activity, and none of the flags it
doesn't forward, such as an ephemeral answer; forwards and voice messages
forward again. In a server, the account needs Read Message History in the
channel, and the server mustn't list `FORWARDING_DISABLED` among its
features. Targets are the DMs, group DMs, channels and threads this account
may send in, but not forums, whose posts start with a title, nor Matrix
rooms. Once each conversation answers, Yapfast says "Message forwarded.",
or opens the dialog again with those it failed in chosen, the message
added kept, and Discord's reason, so Send retries them. If the forward went
but the message added didn't, a notice says where. Each send tracks its
own results even when multiple forwards to the same destination are in
flight.

The dialog lists places in the order Discord's client does. Before a
search, it lists those chosen, the latest first, as they were when the
search last changed; then the last eight conversations opened this
session; then those this account uses most. It shows fifteen at most, and
not the conversation the message is in, unless it's chosen. "Uses most" is
Discord's frecency: `guild_and_channel_frecency`, field 12 of the
`FrecencyUserSettings` that GET `/users/@me/settings-proto/2` returns,
fetched when a Discord message is first forwarded or the quick switcher
first opens ([chat UI](../chat-ui.md#implemented-behavior)), and kept up
to date by USER_SETTINGS_PROTO_UPDATE. It maps each channel's id to how
often it was used and the times of the last ten uses. A use counts 100 on
its day, 70 a day later, 50 at two or three days, 30 up to a week, then 10; a
place's frecency is its uses in all times that sum, over the number of
recent uses. Each conversation opened in Yapfast counts as a use, added
again to each count that comes, as Discord's client does until it saves
its own. Yapfast doesn't save them.

A search lists every place whose name matches, ranked as Discord's search
ranks them. A channel or group DM scores 10 for its whole name, 7 for its
start, 5 for a part, 3 when each word is in its name or server's name,
and 1 for its letters in order; a dash in a channel's name matches a
space. A person's DM scores 10 for the start of their name, 1 for its
letters in order. Each score is raised by up to double for a place used
most, and a person's by 0.2 more for a friend and 0.1 for the DM. `@`
searches people only, `#` channels only. Choosing a place clears the
search. Discord's search also finds people with no DM yet and opens one
to forward to; Yapfast lists only DMs that exist.

Discord's client also greys out a channel where the original's files,
embeds or stickers couldn't be posted, and an age-restricted one. Yapfast
lists those, and Discord's refusal shows when the forward fails there.
Mentions and custom emoji in the message added go as typed.

## Notification settings

Discord keeps the account's notification settings per server, and one set
for DMs: READY lists them in `user_guild_settings`, and
USER_GUILD_SETTINGS_UPDATE replaces a server's
(`yapfast_discord::notifications`). Each holds the server's mute, with
`mute_config`'s `end_time` when it ends, its level (every message, mentions
only, nothing, or the server's own default, `default_message_notifications`),
whether @everyone and @here, and role mentions, call on the account, whether
muted channels hide, and `channel_overrides`: each channel's and
category's own mute and level, where 3 means the category's or server's.
Yapfast publishes each server's settings with the server, shared between
snapshots until Discord changes them, and marks each channel muted when it
or its category is. A muted channel shows faint, as a muted DM does, and a
server set to hide muted channels leaves them out of the channel list, but
for the open one and those that mention the account, whose count the rail
shows. A mute with an end lifts by itself then: the session wakes at the
soonest end and publishes again.

`PATCH /users/@me/guilds/{guild}/settings` changes them, with `@me` for DMs.
The body names only what changes, and Discord keeps the rest; a channel's or
category's goes in `channel_overrides`, keyed by its id rather than listed:
`{"channel_overrides": {"<id>": {"muted": true, "mute_config":
{"selected_time_window": 900, "end_time": "..."}}}}`. A mute for good is
`selected_time_window` -1 and no end, as Discord's client sends it, and a
level is `message_notifications`. `Action::ChangeNotifications` asks for a
change to a server, by its server id, or to a channel or category, by its
room id: a mute for one of the DM menu's times, a level, or one of the
server's switches. A server's menu and its header's dropdown offer the
server's own.

A server text channel and a category offer their own mute and level, as
Discord's do, built alike in `crates/yapfast-iced/src/place_menus.rs`
(`Notify`):

- The bell in the channel's header opens a menu of "Mute channel", whose
  submenu mutes for 15 minutes, 1, 3, 8 or 24 hours, or until unmuted, or
  "Unmute channel" with when the mute ends, then the levels: "Use category
  default", or "Use server default" outside a category, under which the
  level it follows shows, then All messages, Only @mentions and Nothing,
  the chosen one checked. The bell is slashed while the channel is muted,
  itself or through its category.
- Right-clicking the channel offers the same: "Mute channel" with its times,
  or "Unmute channel", and "Notification settings", whose second line is the
  level that applies and whose submenu lists the levels.
- Right-clicking a category's heading, or the Menu key on it, offers "Mute
  category" or "Unmute category" and "Notification settings", for the
  category's own override; a muted category's channels show muted. The
  heading names its first channel, and Yapfast finds the channel's category
  (`Application::category_of`); an empty category's heading names the
  category itself.

A folder's menu changes its servers together, which Discord's own folder
menu doesn't offer: `Action::ChangeNotifications` with the folder's id sends
`DiscordCommand::FolderNotifications`, one `PATCH
/users/@me/guilds/settings` with the same partial settings for each server,
`{"guilds": {"<id>": {"muted": true, "mute_config": {...}}, ...}}`, the
request Discord's client sends a server's own settings through. A mute with
an end ends at the same moment for each. Discord answers with a
USER_GUILD_SETTINGS_UPDATE for each server. A server right-clicked under
Servers opens its own choices, which change that server alone with the
same request its own menu sends.
Mark folder as read marks every server's unread channels read, as each
server's Mark as read does, which is what Discord's client does for a
folder.

## Writing without permission

In Discord mode, in a channel the account can read but not write in (no
`SEND_MESSAGES`, a locked thread or an archived one), the composer is one
disabled bar in place of the box and its toolbar, with Discord's words "You do
not have permission to send messages in this channel."
A timed-out account keeps its own banner.

## Dates

A day divider reads 12px semibold. Dates follow the order shown in
[Language & Time](../client/settings.md). The chat header
puts a 4px round dot between the channel name and its topic.
