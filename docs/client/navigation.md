# Rail and sidebar

The rail (`rail.rs`) holds, from the top: the DM home (the logo; its
badge counts DM mentions and friend
requests), the DMs with unread messages, a line, then the servers and
folders, then the "Add a server" tile after the last of them, which opens Join a Server (a plus
cut from a disc on a raised ground, a step toward the rail's at rest; it has no menu and is
there while Discord is connected or in the preview). A message in the DM
being read (its newest message in view, the window in front) shows neither on
the rail nor in the DM home's count while its read is on its way to Discord,
as Discord's client marks it read as it comes; scrolled up, or with the window
behind another, it shows. A server without an icon shows its
initials, smaller the more letters it has, as Discord's server list sizes
them (18 px for one or two, 16 for three). Each tile has its pill at the
rail's edge (open, pointed at, unread), its mentions in a badge that
briefly grows when its count increases, a speaker at its top right and
its name in a tooltip. The badge shows the total. By default, the highest
priority mention sets its colour, in order from red for a direct mention
through teal for a role and blurple for @everyone or @here to grey for
a muted group ping. Turn off **Colour badges by mention type** in
Appearance to use the theme's red for every badge.

A server out of reach in a Discord outage shows faded, its tooltip "Name
(unavailable in a Discord outage)". The server's menu offers View Server
Icon when it has an icon. While a server's invites are paused,
its tooltip says "Invites paused for this server" under its name, only to
an account that may Manage Server (`ChatServer::invites_paused_until`,
which the core leaves empty for anyone else), as Discord's server tooltip
does; the line is made under the pointer only, which checks when they
resume.
On the standard left rail, drag a Discord server onto another server to
create a folder, or onto an existing folder to add it. The dragged icon
follows the pointer. An outline
marks a tile that will take the server, and a line marks an insertion point
between tiles. Drag a folder by its icon to move it with all its servers.
Discord saves the resulting folders and order to your account.
The speaker is green while this account is in a call there, and grey
while others are in a Discord server's voice channels. It follows
Discord's server list (GuildMediaStateStore): a screen when someone
shares theirs, else a camera when someone has theirs on, else a speaker;
in the call this account is in, a screen only for its own share. Those
counted are in voice channels this account may see, other than Stages,
the inactive (AFK) channel and muted channels (Discord leaves out only
a channel muted itself, not one in a muted category), and aren't
blocked or ignored. A muted server shows none unless this account is in
a call there.
Under the pointer, a server with people in voice has a card for its
tooltip, made then and only for it: its name, the paused invites' line
when it has one, then each busy voice
channel's name, by a screen when someone in it shares theirs, else a
speaker, over its people's overlapping faces, the first four channels
and six faces each, with how many more. Discord's card puts everyone in
one row; by channel, it says who is together. A muted server still lists
them.
Click a folder to show its servers on a strip of the folder's colour.
Click again to close it. In a combined server tree, the same click
shows or hides the folder's servers immediately, even when the selected
channel stays open. A closed folder shows its first four servers'
icons by default. With **Use plain folder icons** on in Appearance, it
shows the same coloured folder icon as an open folder. In either case,
a closed folder shows the speaker only for the call this account is in.
The icon rail builds rows near the visible area using the height and
scroll position reported on redraw. The rail reports them even when all
rows fit, so it can recover a stale viewport when the window reopens or
a folder closes.
A right click on a server, a folder or an unread DM opens its menu, the
one its row in the sidebar opens. A folder's starts with Mark folder as
read, greyed while none of its servers has anything to read, as Discord's;
while Discord is connected and knows each server's settings, Mute folder
(the server menu's times beside it, a click on the row itself muting until
it's turned back on; Unmute folder once all are muted, with when the last
mute ends) and Notification settings (a level checked when every server
has it, the switches ticked when every server has them on) change all its
servers in one request (`place_menus::folder_levels`). Servers lists them
beside the menu, each saying how it notifies, and a click goes to one; a
right click on one opens its own choices beside the list
(`place_menus::server_choices`, `Menu::side`): mute for each time or
Unmute server, its levels and its two switches, which change that server
alone and leave the menu open, a level or a switch checked in place.
While Discord is connected, Folder settings comes after Servers
(`server_dialogs.rs`): a dialog with the folder's name, its colour from
Discord's 21 swatches (the first its default, and a colour another client
picked that isn't a swatch as a swatch of its own), Delete folder, Cancel
and Done. Enter saves and Escape closes; the rail shows the new name and
colour at once, and a refused save puts them back and says why in the
dialog. Delete folder takes the folder apart, leaving its servers where
they were, each on its own. Close all folders comes last while a folder is
open.
A middle click on a server or a folder marks it all read, as its menu's
Mark as read does.

Themes can list servers by name on a vertical rail. Set `chrome.rail.mode`
to `text` for names alone or `hybrid` for an icon beside each name. Hybrid
rows use initials when a server has no picture. Hiding `server-icons` in
`chrome.hide` keeps the names alone. Set `chrome.rail.width` (96–320 px)
to leave room for names and counts. Both list modes conflict with
`layout.rail_tiles`.

Under `chrome.rail.rows`, themes can set the row `height` (16–48 px),
corner `radius` (0–24, at most half the height), `gap` (0–12), horizontal
`padding` (0–16), `spacing` between items (0–16), hybrid `icon` size
(12–24, limited to the row height) and `text` size (11–18). The selected
row uses the accent colour unless `selected` is `neutral`, which gives
it a faint background in the theme's text colour.

With Peek at channels on (Settings → Messages, `peek_channels`), holding Alt
alone over a channel or DM row shows its newest messages beside the
sidebar (`peek.rs`), as found cards, newest at the bottom; the row is asked
for once the pointer stays on it 120 ms, and letting go of Alt, leaving the
row or the window losing the focus closes it. The pointer's place is
followed only while Alt is held with the switch on.

The sidebar's right edge and the member list's left are each a kit
`Splitter` laid over the panel's edge (`app/view.rs`, `members.rs`): a drag
sets `sidebar_width` or `members_width` in the layout, within the panel's
limits and what leaves the conversation 420 px, and letting go writes it;
a double click unsets it. Everything that places itself by either panel
reads `sidebar::width`, `members::width` or `conversation::navigation`,
never the panels' own widths.

A theme can make a vertical text rail resizable. Set `chrome.rail.resize`
to the id of an active slider that sets `chrome.rail.width` within 96–320 px.
For example, a slider with `"id": "width"` and
`"paths": ["chrome.rail.width"]` pairs with `"resize": "width"`.
Dragging the rail's inner edge previews the width in the slider's steps.
Releasing it saves the same option as Settings. Double-clicking the edge
restores the slider's default.

The sidebar builds rows near the visible area using the scroll position
reported on redraw. When the list shrinks, it limits that position to the
new scroll range before choosing which rows to build. A list that fits
starts directly below its header and reports a scroll position of zero.
DM Home, Favorites and each server remember their own scroll position while
the app is open. The combined server tree has one position of its own.
When a plugin opens the sidebar over chat, only the open panel reports
its scroll position. The folded strip's space stays reserved beside the rail.

The sidebar (`sidebar/`: its rows' model in `rows.rs`, the top, channels,
voice and DM rows each a file) shows, on the DM
home, the search field (which keeps the DMs whose names hold its text,
and empties as the rail goes elsewhere), or with "Search DMs with the
quick switcher" on (`dm_search_switcher`, off by default) "Find or start a
conversation", a button drawn as a field that opens the quick switcher, as
Discord's does,
Friends and Requests (rows 38 px tall, in the navigation greys), "Direct
Messages" and each DM with its person's
presence, the voice channel they're in (a click goes to it, in its
server) and what they're up to; a Discord DM's row, under the pointer or
while selected, has a close button (an x), which closes the DM as its menu's
Close DM does, or for a group asks to leave it as Leave Group does; in a
server its name, which opens the server's menu, then its pinned channels,
then each category's heading and channels. A category folds on a click,
keeping the open channel, unread ones and busy voice channels, as
Discord's does; under the pointer its heading offers a "+" that makes a
channel in it, where this account may. A channel's row shows its kind's
icon, its unread mark at the sidebar's edge, its mentions, and muted or
locked faint; a forum's row counts its unread posts in a bold number
where a text channel's mentions go, and its badge the mentions in its posts
(the row alone: the server's badge counts each post already). Listed threads
and forum posts have a curved connector under the parent channel's icon.
Its 2 px stem starts one pixel below the parent row and spans the gaps
between threads. The arms are 2 px thick and curve into the stem. The
last arm ends the stem with a taller outer bend. A channel's row under
the pointer or while selected offers Create invite, to that
channel, for those who may invite. A capped Discord voice channel shows
Discord's limit pill, who is in it against its limit, zero-padded (`03`
then `04` on a stronger ground), in the subtle ink even when full; not on
the open channel nor where this account may not connect, a mention badge
takes its place, and it takes the call's clock's. A busy
voice channel lists who is in it (the call this
account is in, in the call's order: this account first; this account in
the call from another client dimmed until pointed at, without its marks,
its tooltip "Connected on another client"; anyone else's, made only under the
pointer, "In voice for 12m" when Yapfast saw them join) and how long the
call has gone on, which a timer set for the next whole minute brings up
to date only while one shows (the same timer as open polls', the
Activity panel's cards' and Active Now's); under the pointer, a card beside its row names who is there
(how many, who is live or filming, the first eight and how many more), put
away by a click or its menu until the pointer leaves. A voice channel with a chat offers Open chat on its row under
the pointer or while selected, which shows the chat without joining; the
header's button goes back to the call's view, or to the chat again. A right click on
a row opens its menu (`place_menus.rs`), built from the core's
`menu_choices`, at the pointer, each row with its icon. A server's
menu mutes it (for a time, in a submenu, or until it's turned back on
with a click on the row itself) or unmutes it, saying until when; its
Notification settings' submenu picks the level and ticks Suppress
@everyone and @here and Suppress all role @mentions; Hide muted channels
and Show all channels are boxes ticked in place. A channel's or category's
mutes it the same way and picks its level (or its category's or server's
default, named under it); the header's bell opens the open channel's
mute and levels under it, 6 px down from its left edge. Pin and Unpin, Add to and Remove from the channel list,
Unfollow category, Join and Leave thread, Invite, Create channel and
category, Duplicate and Delete, and Leave server go to the core, those
that ask first or need more opening their dialog (see
[dialogs](dialogs.md)). A menu
taller than the window scrolls, kept inside it. A
DM's menu mutes it for a time and, for its person, offers what their own
menu does, with Invite to server and Apps in submenus.

While someone else types in a DM or group DM, its row's avatar shows
Discord's typing badge in place of the status dot (`typing::badge`): the
status's colour, or online's green for a group DM, as a pill two and a
half dots wide in the dot's ring, centred on it and reaching past the
avatar's edge, with the composer strip's three dots pulsing in white
within. The core keeps those DMs in `AppState::typing_dms` as each typing
change comes, so a row looks itself up once. A Discord DM's stays as other
rooms open, and goes with the account when it's switched or signed out. A
Matrix one's counts only while its room is open, and goes as it closes,
since Matrix says who types only there. The dots ask for frames only
while a row shows them, so a DM list nobody types in draws nothing; while
moving pictures don't play they stand still.

In a Discord server, channels and categories drag to move them
(`arrange.rs`): each category and
each channel showing outside a folded one has a place, as Discord's client
lists them (pinned channels and threads stay put). A row pressed and moved
4 px (`widgets::Drags`) starts a drag where the core lets this account
move it; a press let go sooner is a click. While it's dragged, a faint copy
follows the pointer, the rows it can't land among dim (all under a
category, voice and text channels under each other), the green line
(`drop_line_view`) marks where it would land, across the top of the row it's
over when dragged up and the foot when dragged down, and the list scrolls
8 px each 16 ms while the pointer is within 40 px of its ends. Let go over
a place it may land on, the core moves it there; a channel moved into a
category whose permissions it could take asks first, "Sync permissions?",
Sync Permissions or Keep Current Permissions, closing it leaving the
channel where it was.

Someone listed under a voice channel drags the same way onto another
voice channel of the server, which moves them as their menu's Move to
does (`Application::move_to`: this account joins it, someone else is
moved there), where Move to offers one. While they're dragged the channels
it offers stay bright and the rest of the list dims, the one under the
pointer is outlined in the same green, they follow the pointer just below
it, and the list scrolls near its ends; let go anywhere else, beside the
list included, or Escape, and nothing moves. The drag stops once no
channel listed takes them, as when another list shows. The servers on the
rail don't drag.

A server's top: with a banner, the picture with a
shade over its top and the name and chevron in white on it, the banner
asked for only while the server is open; Invite people beside the name for
those who may invite; under it, while the server shows its Boost progress
bar, the Boost Goal pill (its boosts of 33, filled in pink; in a narrow
sidebar its count drops "Boosts", then its chevron, before "Boost Goal" is
cut); then, drawn as channel rows (`sidebar/top.rs`), the Events row on a
server with events or one where this account may create them, and the
Server Boosts row for an administrator. Events' menu lists
each event with "Happening now" or when it starts and where, or "No
upcoming events" greyed; clicking an event opens its dialog (`link_dialogs.rs`),
and Create Event, for an account that may make them, opens the event editor
(`server_dialogs.rs`): where it happens, its channel or place, its name, the
dates and times it starts and ends, and its description, with Cancel Event,
asking first, on one being changed. The dialog offers Interested, and for the
event's maker with Create Events or anyone with Manage Events, Edit Event,
Start Event and End Event, and shows its cover picture when it has one (see
[Scheduled events](../discord/servers.md#scheduled-events)). Server Boosts, and
Server Boost first in the server's dropdown, open the boosts dialog
(`sidebar/boosts.rs`): the level, the boosts on a bar to Level 3, what the
next level takes and each level's perks. A verified
server's name has Discord's green badge before it
(`Look::drawn`, an icon in its own colours), a Community server's the
Community badge, and another at Boost level 1 to 3 has the level, its
number in a scallop, before the name.

The home tile starts level with the sidebar. Its divider lines up with
the bottom of the 50 px sidebar and chat headers. The default sidebar
outline curves around the top left corner and continues across the chat.
The title bar leaves 8 px between the back and forward buttons.

The account's card (`account.rs`) spans the foot of both. The standard
card is 58 px tall with a 6 px inset at the sides and bottom. Its fill
distinguishes it from the rail. A theme can set the fill with `account`.
It shows the avatar with
its decoration and presence, in a green ring while the microphone carries
voice in a call (without a Discord presence, in the preview or a Matrix
build, a dot instead: the accent in the preview, green online, grey
offline), the name and status (the username under the
pointer), with the account's nameplate filling the card (`PlateRow::account`:
.4 strong, .6 and playing under the pointer, its palette from .1 to .4), and
the mic, headphones and Settings. As Discord's, the buttons keep their
carets at every width and the name and status are cut with "…" to what
they leave. When Discord is connected and no activity or custom status
takes the line, it shows the chosen presence, including Invisible.
The avatar and the name open the
status's popover once Discord is linked. Right-click the account avatar
in the dock or click the larger avatar in the popover to open it in the
image viewer. Without a linked Discord account, clicking the dock avatar
opens it directly when an image is available. The mic and headphones mute and
deafen in a call, greyed while it joins or leaves; out of
one they set whether the next call starts unmuted or deafened. The carets
beside the mic and headphones, or a right click on either, open the input
and output menus, and a muted
or deafened one sits on a dark ground with a faint seam before its caret. Settings
open on the section they last showed (`Window::settings_section`), My
Account at first. While
Yapfast is offline (not in the preview), Reconnect stands before Settings
and connects again at once (`Action::RetrySync`), greyed while a sync
runs. The call's
dock sits above the card while this account is in a call (see
[calls](calls.md)).

In a voice channel someone is in, each person's row shows them speaking
(a green ring), muted or deafened, and LIVE while they stream, which
watches the stream on a click, joining the call first. A click on the
row opens their card at the pointer, and a right click their voice menu.
In a narrow sidebar the name gives way first, cut with an ellipsis but
keeping its start, and then the server tag and a plugin's badges drop,
each whole, so that LIVE and the mute marks keep their room and nothing
is drawn over them (`NameLine` in the kit, as the member list's).

Open folders, folded categories and Developer Mode (which shows Copy ID)
are kept in the data folder's `layout.json` (`layout.rs`), and so is what
the core counts of this device's use, handed back to it as the window
opens (`Layout::remember`, `Layout::keep_uses`): each server's channel
last open, which a click on the server opens again, how often each
reaction was added, and the stickers sent and kept. The last channels
are handed back again whenever a backend starts (`Client::started`), as
signing out forgets them. Each change
sets its one key in the file as
it's kept in memory, and a thread of its own writes it a second after the
changes stop (reading it, and the window ending, write what waits first),
through a file beside it renamed over it (`yapfast_core::layout_file`).
A key that doesn't read loses
only itself, and a file that isn't a layout is kept aside as
`layout.json.unread` rather than overwritten.

A link, a mention or any other way into a conversation in another server
or the DMs shows that conversation at once, as Discord's client goes
straight to a link's channel: the channel last open there doesn't show
on the way, so a forum there isn't read.

Browse Channels (`browse_channels.rs`),
from the top of a Community server's list, takes the conversation's place:
a search of the channels' names, then each category's heading with its
Follow category switch and its channels, each with its icon, name, topic,
View, Open or Join, which does what a click on the channel in the list
does (Join joins a voice channel's call), and a box ticked while the
channel list follows it; a
click on the row ticks it or clears it, unless its category follows it.
