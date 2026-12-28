# Servers

## Permissions and roles

What the account may do in a server is its @everyone role's permissions
and those of its roles, everything for the owner and administrators
(`Server::server_permissions`); in a channel, the channel's overwrites for
@everyone, the roles and the member then apply
(`Server::channel_permissions`). Acting on another member, to kick, ban,
time out, rename or change their roles, also needs to outrank them: nobody
outranks the owner, the owner outranks everyone else, and otherwise the
highest role must be higher (`Server::outranks`). A role can be given or
taken by those who may manage roles and whose highest role is above it,
or by the owner, but never @everyone or one an integration manages
(`Server::may_grant`). The core asks through `Application::may`,
`outranks` and `may_grant`, and `server_roles` lists a server's roles,
highest first, with their colours, from the server the latest snapshot
shares. A category keeps its overwrites too, so `may` answers for one by
its room id, and the channel list leaves out an empty category its
permissions hide. Members' roles are learned with their names; member list rows and
`ChatMember::roles` share each member's list with them rather than copying
it.

## A server member's menu

Right-clicking someone in a server channel's member list, or a message's
author there, opens their menu in the order of Discord's: Profile, Mention,
Message, Call for anyone but oneself, an app or someone blocked, which asks
first, as Discord's does, until "Don't ask again" is ticked, Add note and the
friend nickname; Change nickname, [Invite to
server](#invite-to-server), friendship, Ignore and Block; Roles; in red,
Time out, Kick and Ban, each naming them; then Copy ID, last as in
Discord's `GuildChannelUserContextMenu`. In a voice channel it has more; see
[Someone's menu in a voice channel](#someones-menu-in-a-voice-channel).
What shows depends on this account's permissions and on its
highest role against theirs, checked when the menu opens
(`application/members.rs`). The member's roles and timeout come from the
service's names, which each snapshot shares as `SharedNames` rather than
copying them.

- Mention puts `@Name ` in the composer, which sending turns into `<@id>`,
  when the channel can be written in.
- Message opens the DM with them, or starts one with any member through `POST
  /users/@me/channels`. Call opens the DM and starts its call; with a friend
  Yapfast has no DM with, it starts the DM first and calls once it opens.
- Add note works for any member, and the friend nickname for friends, without
  a DM.
- Change nickname: another's needs Manage Nicknames and outranking them,
  and is `PATCH /guilds/{id}/members/{user}` with `{"nick": ...}`; empty
  resets it. One's own entry offers Edit server profile in its place, as
  Discord's menu does, which opens the [per-server profile
  editor](people.md#editing-ones-server-profile).
- Roles needs Manage Roles in the server, whatever the channel's overwrites
  say. Its submenu lists the roles this account can give or take, highest
  first, ticked where they hold it, and scrolls when it's taller than the
  window, as Discord's does. A role at or above this account's highest,
  or one an integration manages, shows only while they hold it, greyed, as in
  Discord's. Ticking one is `PUT` or `DELETE
  /guilds/{id}/members/{user}/roles/{role}`; the box changes at once and the
  menu stays open. Once Discord takes it, the member's known roles change,
  and the member list with them, without waiting for GUILD_MEMBER_UPDATE,
  as Discord's client does.
- Time out needs Moderate Members and outranking them, and isn't offered for
  administrators, whom Discord doesn't let anyone time out. Its dialog offers
  Discord's lengths, 60 seconds to a week, and a reason, then `PATCH
  /guilds/{id}/members/{user}` with `communication_disabled_until`. Someone
  timed out is offered Remove timeout instead, which sends null, and the
  member list marks them with a red clock beside their name.
- Their messages carry a red clock before their name too, but only for an
  account with Moderate Members in the server (not the channel) that
  outranks them, as Discord's client asks before it draws one
  (`canManageUser(MODERATE_MEMBERS, author, guild)` in its message header):
  never on the owner, oneself, or someone whose highest role is as high.
  Its tooltip reads "This is only visible to moderators and indicates this
  user is timed out." The open channel works the permission out once a
  publish (`Rendering::moderates`), and looks an author's roles up only
  while the names say they're timed out (`shown_timeout`); a member update
  that starts or ends a timeout changes the names' version, so the
  channel's messages render again. The end itself wakes nothing: the row
  checks it when it's drawn, as Discord's client checks it when it renders.
- Kick needs Kick Members and outranking them: a confirmation with a reason,
  then `DELETE /guilds/{id}/members/{user}`.
- Ban needs Ban Members and outranking them: how far back their messages go
  (none, the last hour, 6, 12 or 24 hours, 3 or 7 days) and a reason, then
  `PUT /guilds/{id}/bans/{user}` with `delete_message_seconds`.
- Reasons go to the server's audit log in the `X-Audit-Log-Reason` header,
  URL-encoded and cut to the 512 characters Discord keeps.
- One's own entry has Profile, Change nickname, Roles and Copy ID. Nobody
  outranks the owner, so nobody kicks, bans or times out the owner.

## Someone's menu in a voice channel

Right-clicking someone in a server's call or under a voice channel opens
a compact menu with Profile, Message and the controls for that call.
The [stream menu](../client/calls.md) puts playback controls first.
The full member menu is available in chat.

- Mute sits below User volume and silences their voice locally.
  Mute Soundboard silences their soundboard. Yapfast remembers both
  choices and keeps the volume for when you unmute. Your own entry in
  the current call has Mute and Deafen and no volume slider.
- Move to lists the server's other voice channels. Moving someone else
  requires Move Members in both channels and a destination that either
  of you can join. Your own menu lists the channels you can join.
  Choosing a channel for someone else sends `PATCH
  /guilds/{id}/members/{user}` with `{"channel_id": ...}`.
- Moderation actions appear in red directly in the menu. Server mute
  and Server deafen reflect the voice state's `mute` and `deaf`. They
  require Mute Members and Deafen Members respectively and send
  `{"mute": ...}` or `{"deaf": ...}`. Disconnect requires Move Members
  and sends `{"channel_id": null}` immediately. None requires outranking
  the other member.

The tracker keeps a voice state's own `self_mute` and `self_deaf` apart from
the server's `mute` and `deaf`, so the channel list and the call show a
server mute or deafen in red, as Discord's client does. Discord's Disable
Video and Apps aren't offered yet. In a DM or Matrix call, right-click
another participant for volume and local mute.

Discord answers each change with GUILD_MEMBER_UPDATE, or for a kick with
GUILD_MEMBER_REMOVE, and for a ban with GUILD_BAN_ADD as well, and sends the
member list's subscribers its operations. Yapfast learns the member's
nickname, roles, `communication_disabled_until` and `premium_since`, shows
the open member list again when it lists them, and renders the open channel
again, so names, colours and the list follow. As in Discord's client, the
member list marks someone who boosts the server with a pink gem after their
name, whose tooltip says since when ("Server boosting since 3 March 2024");
Show boost gems in Settings > Messages turns the gem off (`boost_gems` in
`layout.json`, on by default). Yapfast keeps the date only for those boosting,
while it runs. A member who leaves is forgotten. A nickname,
timeout, kick or ban that fails says why in its dialog; a role says so in a
notice.

Discord's menu also has Invite to listen (Spotify), Apps and Open in
moderator view, which Yapfast leaves out for now.

### Dragging someone to another voice channel

As in Discord's client, someone under a voice channel in the channel list
can be dragged onto another voice channel of the server, wherever their menu
offers Move to, which `Application::move_targets` decides for both. The drag
starts once the pointer has moved a few pixels with the button down, as a
channel's does, so a click still opens their profile and a right click their
menu. While someone is dragged, the channels Move to lists stay bright and
every other channel dims, the one they're in included, as other channels do
while one is dragged; the one under the pointer is outlined, and the list
scrolls near its top and bottom. Dropping them there does what choosing it
in Move to does (`Application::move_to`): someone else is moved with the
same `PATCH /guilds/{id}/members/{user}` and `{"channel_id": ...}`, and this
account joins it, also when it's in the call on another client. Dropping
anywhere else, beside the list included, or Escape, lets go without moving
anyone. Dragging needs a pointer; Move to in their menu does the same.

## Invites

Invite to server, in a server's menu or its header, and Invite to channel,
in a channel's, make an invite with `POST /channels/{id}/invites` and a
body of `max_age`, in seconds or 0 for good, `max_uses`, 0 for any number,
and `temporary` false; the answer's `code` makes `https://discord.gg/{code}`.
The dialog asks for one at once with the defaults of Discord's dialog,
7 days and any number of uses, and makes another when asked with its
other choices. Discord answers 204, with no invite, when a server paused
invites, which the dialog says. A channel's invite lands people in it. A
server's lands them in the open channel when that's in the server, else
in the first of its channels in Discord's order; each only where the
account may see the channel and create invites (`CREATE_INSTANT_INVITE`),
and the choice shows only then. docs.discord.food doesn't say which
channel Discord's client picks for a server, so Yapfast takes the one it
would open.

## Invite to server

Someone's menu has an Invite to server submenu, as Discord's has, in a
server member's menu after Change nickname, and in a DM's, a group DM
member's and a friend's before friendship, Ignore and Block. It lists, in
the rail's order, the Discord servers where this account may create invites
(`CREATE_INSTANT_INVITE` on the server) or which have a vanity URL. It skips
the server they're shown as a member of. Yapfast also skips servers with no
channel to invite to, where Discord's client would do nothing on selection.
Discord's client lists the rest whether
they're in them or not, as it doesn't ask which servers it shares with
them, and Yapfast does the same. Nobody is offered it for themselves, a
bot, or someone blocked or ignored. Yapfast knows bots from the `bot` field
of user objects, kept with the service's names. The list is built when the
menu opens, from the servers the snapshot shares.

Discord's client picks the first text or announcement channel by `position`
that this account may see and invite to, falling back to a voice channel.
Yapfast checks for that channel even for a vanity link. If the account
lacks the server-wide invite permission, it sends
`https://discord.gg/{vanity_url_code}` in the DM. READY and GUILD_CREATE
provide `vanity_url_code` and GUILD_UPDATE keeps it current, clearing it
to null when the server removes it.

With server-wide permission, even on a server with a vanity URL, it makes
a single-use invite in three requests:

- `POST /channels/{id}/invites` with `{"max_uses": 1, "unique": true}`, so
  it works once and lasts Discord's default day, and an
  `X-Context-Properties` location of "User Invite Context Menu".
- `POST /users/@me/channels` with their id, which finds the DM or starts it.
- `POST /channels/{dm}/messages` with the link, `https://discord.gg/{code}`,
  as its content, and a location of "context_menu".

A vanity invite sends its link the same way, without
`POST /channels/{id}/invites`. Discord's client shows nothing more: the
DM's CHANNEL_CREATE and the message's MESSAGE_CREATE list the DM and show
the link in it. Where Discord's says nothing on a failure, Yapfast says why
in a notice, whether making the invite, opening the DM or sending the
message failed.

## Joining by invite and creating a server

The "+" at the foot of the server rail opens Join a Server (with a **Create a
Server** button to switch to server creation), which takes an
invite link or a bare code, a server's vanity code too, as Discord's dialog
does: `discord.gg/{code}`, or `/invite/{code}` on discord.com, discordapp.com,
canary and ptb, with any query left off; otherwise the last part after a `/`
(`invite.rs`). Clicking an invite link in a message opens the same dialog
without the field, even when the link's text says something else, instead
of the browser. Either looks the invite up first and shows its server,
icon, and how many members it has and how many are online, or the channel
when it has fewer than five members and none online, as Discord's invite
card does; nothing joins until the Join in Browser click. Editing the
code in the manual join form clears the preview until the new code has
been looked up, so a response for the discarded code cannot confirm the
new invite.

- `GET /invites/{code}?with_counts=true&with_expiration=true&with_permissions=true`,
  as Discord's client resolves an invite, with `&inputValue=` and what was
  typed into the dialog when it was. An invite that isn't to a server's
  channel, such as a friend invite, is refused.
- **Create a Server** lets the user enter a server name (2–100 characters) and
  optionally upload an icon (cropped to a 512×512 square off the UI thread with
  live preview), then sends `POST /guilds` with Discord's default template
  (`2TffvPucqHkN`), as Discord's "Create My Own" does. The name starts as
  "{name}'s server" after the Discord account's name, as Discord's client
  suggests, and the new server opens once its `GUILD_CREATE` lists it.

An invite to a server the account is in opens the server instead of
joining, at once for a link; the dialog says so and its button opens it.
For any other server, Join in Browser closes the dialog and opens the
invite's page, `https://discord.gg/{code}`, where Discord's web app joins
it, with its captcha and the server's form for new members. Accounts were
signed out of every device after joining in Yapfast, so until Yapfast's
join request matches Discord's client, Yapfast sends none. Once joined,
the server's GUILD_CREATE lists it, and Yapfast opens the invite's channel
when it does; a voice channel's invite opens the channel without joining
the call. An invalid or expired invite (10006, 50020) shows Discord's
refusal in the dialog.

The in-app join stays in the code, unreached: `POST /invites/{code}` with
`{"session_id": ...}` and Discord's `X-Context-Properties`, its captcha,
and its refusals (`application/join.rs`, `invite.rs`).

## Server onboarding and membership verification

When a server enables onboarding prompts (`GUILD_ONBOARDING` and
`GUILD_ONBOARDING_HAS_PROMPTS`) and this account's guild member flags have
`STARTED_ONBOARDING` (`1 << 3`) without `COMPLETED_ONBOARDING` (`1 << 1`),
as Discord's client checks before taking a member back to onboarding (a
member from before the server turned it on has neither), or when its
member record is still
`pending` under `MEMBER_VERIFICATION_GATE_ENABLED`, opening the server opens
the onboarding and membership verification flow in place of the conversation
(`yapfast-discord/src/onboarding.rs`, `application/onboarding.rs`,
`yapfast-iced/src/onboarding.rs`).

- `GET /guilds/{id}/onboarding` loads the server's prompts and options;
  `POST /guilds/{id}/onboarding-responses` submits initial answers (or `PUT`
  when re-editing answers later via Browse Channels → Customize, the name of
  the tab Discord's client keeps them on) with
  `onboarding_responses`, `onboarding_prompts_seen`, and
  `onboarding_responses_seen`.
- `GET /guilds/{id}/member-verification?with_guild=false` loads the server's
  rules and verification fields (`TERMS`, `TEXT_INPUT`, `PARAGRAPH`,
  `MULTIPLE_CHOICE`), and `PUT /guilds/{id}/requests/@me` submits the filled
  form so Discord clears `pending` via `GUILD_MEMBER_UPDATE`.
- Dismissing the flow keeps a banner above the server's channels so the user
  can reopen and complete it at any time.

## Scheduled events

A server's scheduled events are its upcoming and active ones: READY's
`guild_scheduled_events` lists them, and the gateway's
GUILD_SCHEDULED_EVENT_CREATE, UPDATE and DELETE keep the snapshot's list
current. Each happens in a voice channel, in a stage channel or somewhere
else outside Discord's channels. The name is 1 to 100 characters, the
description up to 1000, and a place somewhere else 1 to 100.

### Event links

Clicking a link to a server's scheduled event, `/events/{server}/{event}`,
opens the event's dialog with its cover picture when it has one, its name,
when it starts and ends, where it happens, who made it, how many are
interested and what it says, with Discord's Interested button, which becomes
Remove interest once pressed. A link to one occurrence of a recurring event,
with a third id, shows the whole series, and interest in it is for the
series (`link.rs`, `application/scheduled_event.rs`). Links to a server the
account isn't in, the guildless `/events/{event}`, and any while Discord is
offline open in the browser.

The same dialog opens from the server's Events list (below) and after the
editor saves. It reads the event with `GET
/guilds/{id}/scheduled-events/{event}?with_user_count=true`, and this
account's subscriptions with `GET /users/@me/scheduled-events?guild_ids={id}`,
which says whether it is interested: a subscription with `response` 1 and no
`guild_scheduled_event_exception_id`, as one for a single occurrence has.
`PUT /guilds/{id}/scheduled-events/{event}/users/@me` with
`{"response": 1}`, as Discord's client sends it, or `DELETE` on the same
path, marks it from a click only. An ended or canceled event offers no
button. The dialog shows the event as it was when it opened or saved; the
Events row follows the gateway's events.

### The Events list

The Events row lists the events the snapshot has, and clicking one opens its
dialog. With Create Events (or Administrator) the menu also offers Create
Event, and the server's menu and header dropdown offer it too
(`application/places.rs`).

### The event editor

Create Event, and Edit Event in an event's dialog, open the editor
(`application/events.rs`, `server_dialogs.rs`): where it happens, Voice
Channel, Stage Channel or Somewhere Else; the voice or stage channel (those
of that kind this account may see and connect to) or the place; the name; the
start and end as this machine writes them, `YYYY-MM-DD` and `HH:MM` in its
time zone, kept as Unix times and sent as UTC ISO 8601 timestamps; and the
description. A new event starts at the next full hour for an hour, in the
server's first voice channel this account may use, else its first stage
channel, else somewhere else. An event in a voice or stage channel may leave
its end empty; one somewhere else needs its end, after its start. Fields
Discord would refuse are said in the editor before Discord sees them.

Saving a new event sends `POST /guilds/{id}/scheduled-events` with `name`,
`privacy_level` 2, `scheduled_start_time`, `entity_type` (1 stage, 2 voice, 3
external), `channel_id` or `entity_metadata: {location}`, and the end time
and description when given; its creator is interested in it at once. Saving
one being changed sends `PATCH /guilds/{id}/scheduled-events/{event}` with
every field, null where the event no longer has one, so moving between kinds
leaves nothing of the old one behind. Discord answers with the event, which
the core reads again with its count and shows in the dialog; a refusal keeps
the editor open with why and what was typed. Cancel Event, on an event being
changed, asks first (Keep Event, or Cancel Event again), then sends `DELETE
/guilds/{id}/scheduled-events/{event}`. Closing the editor without saving
comes back to the event's dialog; switching or unlinking the account closes
both.

### Starting and ending an event

In an event's dialog, its maker with Create Events, or anyone with Manage
Events, gets Start Event while it hasn't begun and End Event while it is
going on, for an event in a voice or stage channel: `PATCH
/guilds/{id}/scheduled-events/{event}` with `{"status": 2}` to start it or
`{"status": 3}` to end it, as Discord's client does. An event somewhere else
starts and ends on its own clock, so it has neither.

Recurring events (`recurrence_rule`) and their exceptions aren't made or
changed here, and the editor has no cover picture upload: an event's cover
shows in its dialog when another client gave it one.

## Channels and categories

Where the account may manage channels (`MANAGE_CHANNELS`, on the server for one
made there, on the category for one made in it, on the channel for the rest),
Create channel and Create category make one with `POST /guilds/{id}/channels`
and a body of its `name`, `type` (0 text, 2 voice, 4 category), `parent_id` for
a category, and for text its `topic`, `rate_limit_per_user` and `nsfw`. Edit
channel opens the channel's or category's [settings](server-settings.md#channel-settings).
Duplicate channel reads the channel and makes another with its type, category,
permission overwrites, topic, age restriction, slowmode and voice settings
under the name given, as Discord's client does. Delete channel uses `DELETE
/channels/{id}`; deleting a category leaves its channels outside any, each with
a CHANNEL_UPDATE before the CHANNEL_DELETE. Yapfast changes its list only from
CHANNEL_CREATE, UPDATE and DELETE, which the service already applies to the one
server they name, so the sidebar rebuilds that server's rows and keeps the
others. Names are 1 to 100 characters and topics up to 1024, checked before
asking.

Each channel's icon in the sidebar and its header says what it is, as in
Discord's client (`Icons::channel`): a hash for text, a megaphone for an
announcement channel (type 5), a forum's and a media channel's own (15 and
16), a speaker for voice and a broadcast mast for a stage (13). The rules
channel, the guild's `rules_channel_id`, has a book with a check instead,
whatever its kind. A warning sign at the icon's top right marks an
age-restricted channel (`nsfw`), and else a lock marks one @everyone is
kept out of: the channel's own overwrite for @everyone denies View
Channel, or for a voice or stage channel, @everyone may not connect
(`Server::private`). Other roles may still be let in, so the lock doesn't
mean the account can't read it; a channel it can't read shows a plain lock,
greyed, as before.

## The server header, events and private channels

In Discord mode the sidebar header shows the server's banner (`guild.banner`,
from GUILD_CREATE) behind its name when it has one: the header grows by 81px,
the name and chevron turn white over a gradient at the top, and the line
under the header goes away. A verified server (`features` has `VERIFIED`)
shows a green badge with a check after its name instead of the community
icon; other community servers keep the community icon. Any other server at
boost level 1 to 3 (`premium_tier`) shows the level as its number in a
scallop before the name, as Discord's client does in place of those badges.
Discord also shows the scallop at level 0 once a server has a boost ("No
Level"); Yapfast doesn't.

When the owner shows the boost progress bar (`premium_progress_bar_enabled`),
a 26px pill under the header reads "Boost Goal" and "N/33 Boosts", then a
chevron, in a row from its start as Discord's, over a pink fill inside the
pill for the share of the goal reached, as Discord's progress bar draws it.
In a narrow sidebar "Boost Goal" stays whole: the count drops "Boosts" first
("7/33"), then the chevron goes, and only then is "Boost Goal" cut with "…".
`N` is `premium_subscription_count` from GUILD_CREATE and GUILD_UPDATE. The 33 is what Discord's own client
showed for a server without boosts; it has no per-level goals here.

Under the header, rows drawn as channel rows (32px, a 20px icon, 38px apart),
then a line, head the channel list as in Discord's client: "Events", or "N
Events", with a calendar icon, in a server with events or one where this
account may create them (Create Events, or Administrator; Manage Events alone
isn't enough in Discord's client, and a plain member sees no row); and
"Server Boosts" with a gem, for an administrator only, as Discord's client
asks. N
counts the scheduled events that haven't ended (status 1 scheduled or 2
active). They come from `guild_scheduled_events` in GUILD_CREATE and are kept
current by GUILD_SCHEDULED_EVENT_CREATE, UPDATE and DELETE. Clicking the row
opens a menu (a single "No upcoming events" row when there are none) with one row per event: its name, and "Happening now" or the
start time (12 or 24 hours as the clock is set) followed by its place; a
click opens the event's dialog, and Create Event comes last for an account
that may make them ([scheduled events](#scheduled-events)).

Server Boosts, or Server Boost first in the header's dropdown (set apart by
a line, while Discord is connected) as in Discord's client, opens a dialog
with the server's level ("No Level" or "Level N", `premium_tier`) and its
boosts (`premium_subscription_count`, kept whether or not the progress bar
shows), a bar to Level 3 marked where each level starts, at Discord's 2, 7
and 14 boosts, how many more the next level takes, and each level's perks,
those reached marked. Boosting itself is left to Discord's client, which
sells it, so the dialog offers no button for it.

## A chat's first message

At the start of a channel's history Discord writes a welcome block, which
Yapfast now draws as well. In a server's first channel: "Welcome to" over the server's name
in 32px semibold, then "This is the beginning of this server." in 14px, all
centred, measured against Discord to 12px between the text and the date
divider. In any other channel: a 68px circle with a hash, "Welcome to
#{name}!" in 32px bold and "This is the start of the #{name} channel." under
it. A one-to-one Discord DM opens with the other person instead, left aligned:
their 80px avatar, their name in 32px bold, their handle in 24px, "This is the
beginning of your direct message history with **name**." in 16px, and a 32px
row with the first mutual server's icon, the mutual servers' count, a dot and
the buttons Discord's client shows by how the account stands with them: Add
Friend and Block for a stranger (Block alone for a bot), Accept Request,
Ignore Request and Block for one who asked, a disabled Friend Request Sent and
Block for one asked, Remove Friend and Block for a friend, and only Unblock
for one blocked. Remove Friend and Block ask first. The
handle and the mutual servers come from the profile beside the DM, so they
show once it has loaded and while it is open. Group DMs and rooms outside
Discord keep the one-line text.

## A channel's menu

Right-clicking a server's channel offers, in order, as Discord's menu
does: Mark as read when it has unread messages, Join voice for a voice
channel, then Invite to channel, Pin channel to top or Unpin channel, the
channel list's choice while it [lists only the channels
followed](#following-channels), and Copy link, then Mute channel and
Notification settings for a text channel, then Edit channel, Duplicate
channel, Create channel and Delete channel where the account may manage
channels, and Copy ID. A thread's menu has none of inviting, pinning,
following or managing.

### Pinning a channel

Pin channel to top, as Discord's client has it, moves a text or voice
channel out of its category into a section at the top of the server's
channel list, headed "Pinned channels", above every category and the
channels outside any. The channel shows only there, with its threads under
it. Pinned channels list by their own `position`, voice channels after
text ones, not in the order they were pinned. The section has no menu and
doesn't fold, and a line ends it. Once a channel is pinned its menu says
Unpin channel. Discord's client sets no limit on how many, and offers it
for every channel but threads and categories.

The pin belongs to the account, so it follows it to every client: it's
the `FAVORITED` flag, `1 << 11`, of the channel's override in the user
guild settings, the same `channel_overrides` that hold its mute and level
(see [Notification settings](messages.md#notification-settings)). Discord's client
pins with `PATCH /users/@me/guilds/settings` and a body of
`{"guilds": {"<guild>": {"channel_overrides": {"<channel>": {"flags":
6144}}}}}`: the override's flags with `FAVORITED` set, and with
`OPT_IN_ENABLED`, `1 << 12`, too if it wasn't. Unpinning sends the flags
with `FAVORITED` cleared and the rest as they were. Discord answers with
each server's settings, and USER_GUILD_SETTINGS_UPDATE tells every session.
`yapfast_discord::notifications` reads the flags with each override and
writes the body (`Override::pin_flags`, `flags_body`); Yapfast changes the
list when the update comes, as it does for a mute.

Yapfast works out the pinned channels when it lists a server's rooms, which
happens only when the server's snapshot changes, and keeps them in the
server's `ChatServer::pinned`; the sidebar rebuilds only when the servers
it hashes change. Discord's "Move to…", which reorders the server's
channels for everyone, and its Favorites server, kept in the settings
protobuf, are different features; Discord's client only hides "Move to…"
and dragging for a pinned channel, which Yapfast has neither of.

### Following channels

A Community server's members may list only the channels they follow, as
Discord's client has them do from the server's menu by unticking Show
All Channels, from a channel's menu, and from [Browse
Channels](#browse-channels). Discord keeps it with the account, so its list
matches Discord's on every client. Its server menu, and the dropdown of its
header, tick Show All Channels above Hide muted channels; a server that
isn't a Community server (`COMMUNITY` among its `features`) has neither the
choice nor the filter, as in Discord's client.

With Show All Channels off, the server's own `flags` in the user guild
settings hold `OPT_IN_CHANNELS_ON`, `1 << 14`, and a text or voice channel
shows in its category only if its override, or its category's, holds
`OPT_IN_ENABLED`, `1 << 12`; its threads go with it. One left out still
shows while it, or a thread of it, is open or mentions the account, and a
pinned channel shows in the pinned section all the same. A channel left
out marks the server on the rail only with its mentions, not its unread
messages. A category whose channels are all left out loses its heading.

The voice channels left out list after the categories instead, as in
Discord's client (the voice section of its guild channels store, folded
by `ChannelListVoiceCategoryStore`): every one the account may see, under
its category's name, then a Hide Voice Channels button. The section starts
folded, showing under "Active Now" only the channels with people in them,
and its button says Show All. Discord's client keeps the fold per server
on the device; Yapfast keeps it with the folded categories. Discord's
client puts a channel left out that's open or mentions the account in a
"Suggested" section at the top, which also suggests new channels; Yapfast
keeps it in its category, a voice channel only while the voice section is
folded and nobody is in it.

A channel's menu then offers Remove from channel list or Add to channel
list, after pinning, by its own flag, or Unfollow channel category when its
category is followed, which removes the category; a category's menu offers
Add to channel list or Remove from channel list after Mark as read.
Discord's client writes them as it pins (`PATCH
/users/@me/guilds/settings` with the override's `flags`): adding sets
`OPT_IN_ENABLED`, and removing clears it and `FAVORITED`, unpinning the
channel. Show All Channels is `PATCH /users/@me/guilds/{guild}/settings`
with the server's `flags`, `OPT_IN_CHANNELS_ON` cleared or set and the rest
as they were. Turned off with no channel or category followed, the same
body follows every text and voice channel the account sees, in
`channel_overrides`, so the list doesn't empty; Discord's client does that
too unless the account finished the server's onboarding, and adds the
onboarding's default channels, which Yapfast doesn't fetch.

`ChatRoom::unlisted` marks a channel left out, and each thread of it, worked
out with the pinned channels when the server's snapshot changes, rather than a
list of their ids on the server. The channel list drops them as it drops muted
channels in a server that hides them (`AppState::scoped_rooms`), and lists the
voice ones `AppState::unfollowed_voice` gives in the voice section.

### Browse Channels

A Community server's channel list starts with Browse channels, as
Discord's client has it, which opens Browse Channels in place of the
conversation: every text and voice channel the account sees, but threads,
under its category's heading in the channel list's order, with a search of
their names. Each channel shows its icon, name and topic, a button that
opens it (View, or Join for a voice channel, Open for a forum) and a box
ticked while the list follows it; clicking the row ticks or clears it. A
category's heading has a Follow category switch, and the channels of a
followed category show ticked and can't change by themselves, as Discord's
tooltip says: "You must unfollow this category to add or remove specific
channels."

Ticking or clearing writes what a channel's menu writes, but it also
turns Show All Channels off, as Discord's client does, in one `PATCH
/users/@me/guilds/{guild}/settings` with the server's `flags` and the
channel's. With Show All Channels on and nothing followed every box shows
ticked. Clearing a channel follows every other channel the account sees.
Clearing a category follows the visible channels outside that category.
Discord's client lets a page of changes wait and sends them when it
closes; Yapfast sends each at once and ticks the box when Discord confirms
it. Its "Channels & Roles" tab of onboarding questions, the Create button
and the channel's subtitle of active threads and when it was last active
are left out, and View opens the channel rather than showing it beside the
list.

`Application::open_browse` keeps the rows in `AppState::browse` only while
it shows, and works them out again from each snapshot.

## Threads

Title edits, forum tag edits and closing or reopening a thread use
`PATCH /channels/{id}` with `name`, `applied_tags` or `archived`,
respectively. The menu checks the thread's ownership, membership, archived
and locked state and the parent channel's permissions. Closed threads
cannot be joined or left. Reopening an unlocked thread requires both send
permissions, even without membership. Only users with Manage Threads can
reopen a locked thread. Discord confirms
the change with `THREAD_UPDATE`. Users with Manage Threads can also
delete the thread from its menu. A member changes mute or notification level
with `PATCH /channels/{id}/thread-members/@me/settings`. The gateway syncs
these settings with `THREAD_MEMBER_UPDATE`.

A text channel's threads (types 10, 11 and 12) are channels of their own,
with a `parent_id` and `thread_metadata`. A user account's READY and
GUILD_CREATE carry only the active threads it's in, each with its own
`member`; THREAD_CREATE, UPDATE, DELETE and LIST_SYNC change them, and
THREAD_MEMBER_UPDATE and THREAD_MEMBERS_UPDATE say when the account joins or
leaves one. The service keeps them in the server's snapshot, newest first,
with the thread's owner, privacy, archiving, locking, message count (which
leaves out the message a thread was started from) and the account's
membership: when it joined, its mute and its notification level (flags 2,
4 and 8 for all messages, mentions only and nothing). A thread takes its
permission overwrites from its parent: it shows with View Channel, a
private one only to its members or with Manage Threads, and writing in it
takes Send Messages in Threads, which a locked thread also asks Manage
Threads for.

The sidebar lists each active thread the account is in under its channel,
joined to it by a line, with its own unread state and mentions, read at
join time until Discord's read state says otherwise. A thread notifies
as its own level says, else as its channel does; one the account isn't in
notifies only of mentions, and a muted thread not at all. Opening one shows
it in place of the channel, its header reading "general › Plans" with the
channel's name a link back, and the channel's member list beside it.

As in Discord's client (`ActiveJoinedThreadsStore`), a thread goes quiet
its `auto_archive_duration` after its newest message, its start or its
`archive_timestamp`, whichever came last, though Discord may archive it
much later. A quiet thread lists only while it's unread and not muted,
mentions the account, or is on screen. The service wakes when the next
thread goes quiet and publishes a snapshot, so the row goes with nothing
else happening (`Tracker::next_quiet`).

A message that started a thread carries it as `thread`, and shows a chip with
its name and count under it; the THREAD_CREATED notice (type 18) links to the
thread through its `message_reference`, and a thread's first message,
THREAD_STARTER_MESSAGE (type 21), shows the message it was started from.
Clicking a chip opens the thread beside the channel, as Discord does, in place
of the member list: its messages, its history and a composer of its own, which
replies, edits and reacts as the timeline does, and takes files from its + and
pastes as the channel's does. Its composer suggests people and roles for `@`,
channels for `#` and emoji for `:name` as the channel's does, from the
channel's members, in the same list just above it; the composer typed in last
has them, and it highlights what it mentions. Its
pictures and link previews shrink to fit its width, worked out again once it's
resized, and its videos play in place as the timeline's do. Files dragged
over it go with its message, and
the card saying where moves over it; the rest of the window takes them for the
channel. Wayland's data device says where the pointer is; winit doesn't on X11
and Windows, so Yapfast asks the X server, or Windows, while files hover. Its
button shows it in place of the channel, and closing it, or opening another
channel, brings the member list back. A thread the account isn't in is read
with `GET /channels/{id}` and listed while it shows, so it reads and marks read
like any other; writing in it joins it, as Discord does. The side panel
acknowledges the thread only while its newest message shows in the focused
window, as Discord's client acknowledges a channel only at its bottom.

A thread's menu offers Join thread, or Leave thread for one the account is in,
after Mark as read, as Discord's client does (its `thread-context` menu). So
does the More button (…) in a thread's header, after its member list, and in
the header of a thread beside its channel: the same menu less Mark as read, as
Discord's "Toolbar Overflow" and "Sidebar Overflow" menus start with joining or
leaving; their other items, such as closing or locking the thread, Yapfast
doesn't have yet. Discord's client checks nothing else: not archiving, locking
or permissions. It sends `POST /channels/{id}/thread-members/@me` to join,
though docs.discord.food says PUT, and `DELETE` to leave, each with the menu's
`location` ("Context Menu", "Toolbar Overflow" or "Sidebar Overflow") and no
body; Discord answers with THREAD_MEMBERS_UPDATE. A thread left stays on
screen, as in Discord's client, and stops listing in the sidebar once it's off
it.

### A channel's list of threads

The Threads button comes first in a text or announcement channel's header,
and in a thread's for its channel, as in Discord's client, which no
permission hides. It opens the channel's threads under it, as Discord's
popout does (`application/threads.rs`, `ThreadsPopover`): "N joined
threads", the active ones the account is in, then "N other active
threads", then "Older threads", the archived ones, each section with the
newest message first. An active thread's row shows its newest message, its
author's avatar and name in their role colour, and how long ago ("5m ago",
">30d ago"), or "No recent messages"; an archived one's shows "Started by"
its owner and when it was last active. On the right are a few of its
members' avatars and how many are in it. Clicking a row opens the thread in
place of the channel, and Shift-click beside it, as Discord's does; a
thread the account isn't in opens as any other does, without joining it.
Sized as in Discord's client (its CSS and list in the web bundle): each
thread is a card 72px tall with 8px under it, the first section's heading
32px tall and later ones 64px, and the popout 35% of the window wide, from
480px to 600px, and as tall as its rows, from 400px to 80% of the window.

What fills it, as Discord's web client does it: the active threads come
from the gateway, never a request. Subscribing to a server with `threads`
(op 37), which Yapfast does for the server on screen, brings THREAD_LIST_SYNC
with its active threads the account may see and each one's newest message
(`most_recent_messages`). The service keeps each thread's newest message
(its text cut to 200 bytes), its member count and preview ids in the
server's snapshot, and follows them with MESSAGE_CREATE and
THREAD_MEMBERS_UPDATE; the list reads them from the snapshot as it shows,
without copying the server. Archived threads come only with Read Message
History, when the list opens and then a page of 25 at a time, from `GET /channels/{id}/threads/search` with
`archived=true&sort_by=last_message_time&sort_order=desc&limit=25`
and an `offset`, as Discord's client asks; it never calls the
`/threads/archived/` endpoints. The next page loads only as a scroll by
hand ends within 200px of the list's end, as Discord's client does it, so
a list too short to scroll loads no more. Archived threads the snapshot
knows are merged in where the pages reach, and none show before the first
page answers. Search, which also needs Read Message
History, runs on Enter with `name=` and no `archived`, so it finds active
and archived threads, and its results replace the sections until it's
cleared; the first search of a channel can answer 202 while Discord indexes
it, and Yapfast asks again. A private thread shows only to its members and
those with Manage Threads. The pages, the search's results and the channel
objects the list found, from which a thread opens without another `GET
/channels/{id}`, are dropped when the list closes or another room opens.

### Starting a thread

A thread starts as in Discord's client, from three places: Create Thread in
a message's menu, the list of threads' Create button (which uses the
channel named by the list, and its empty list's Create Thread), and Create Thread in the composer's + menu, which
then also holds Upload a File. Each opens Discord's "New Thread" form beside
the channel, in place of its member list (`application/threads.rs`,
`new_thread_view` in `crates/yapfast-iced/src/thread.rs`): Thread Name, up
to 100 characters;
Private Thread, "Only people you invite and moderators can see"; and the
first message, "Enter a message to start the conversation!", which takes
the channel composer's draft. From a message the form shows that message,
the name is optional and the thread public; an empty name becomes
Discord's default: the message's embed title, else its first line without
leading `#`, `-` or spaces, grown word by word up to 40 characters and
then "...", else "Thread". Without a message a name is required ("Thread
Name is required"), and a first message always is ("Starter Message is
required"). Closing a form with something written asks "Are you sure you
want to go?" first.

Discord's client offers a public thread with Create Public Threads and
Read Message History, and a message's Create Thread only on a delivered
message without a thread, whose menu offers View Thread instead; a
private one takes Create Private Threads, in a text channel only, and
where only that is allowed, the form starts one. Creating sends `POST
/channels/{id}/messages/{message}/threads` or `POST
/channels/{id}/threads` with the `name`, the `type` (11, 12 for a
private one, 10 in an announcement channel), the channel's
`default_auto_archive_duration`, else 4320 minutes, and the `location`
Discord's client gives ("Message", "Thread Browser Toolbar", "Thread
Browser Empty State", "Plus Button"). Discord then sends THREAD_CREATE
with `newly_created` and THREAD_MEMBERS_UPDATE with the account in it,
updates the message, which now carries the thread, and posts a
THREAD_CREATED notice in the channel for a public thread started without a
message or from an older one. As Discord's client does, Yapfast opens the
thread beside the channel and then sends the form's first message as an
ordinary message in it.

## Forums

A forum (type 15) lists among the text channels, by its position, with its
own icon, and shows its posts in place of messages, as Discord's client
does (`application/forum.rs`, `forum.rs`). A media channel (type 16) has
a forum's fields and is one here, with its own icon, always in gallery layout.
Its posts are public threads
whose parent is the forum, so everything above holds for them: the forum's row
counts its unread posts, and a post's messages tag the post's author "OP";
posts the
account is in list under the forum in the sidebar, the active ones come
with THREAD_LIST_SYNC once the server is subscribed (with `threads`, but
no channel, since a forum has no member list), and archived ones come a
page of 25 at a time from `GET /channels/{id}/threads/search`, as a
channel's list of threads asks, with the tags picked joined by commas in
one `tag` and the forum's `tag_setting`, as Discord's client sends them.
The service keeps the forum's tags
(`available_tags`), whether a post must take one (flag 16), its default
sort order, its default layout (`default_forum_layout`, 2 for gallery), its
tag setting (`default_tag_setting`, `match_some` unless it says `match_all`)
and its default reaction, and each post's `applied_tags` and
whether it's pinned (flag 2). A post's first message has the post's own id
and isn't counted in its `message_count`.

Below the search bar, a row holds "Sort & View" ("Sort" in a media
channel) and the forum's tags, with Clear while any is picked. Sort & View
switches between "Recently Active" and "Date Posted", and in a forum between
"List View" and "Gallery View"; they start as the forum's defaults say and
are forgotten as the forum is left. Picking tags keeps the posts with some
of them, or with all of them when the tag setting says `match_all`, as
Discord's client filters its posts, and asks for the older posts, and the
search that shows, again with them. Changing the sort asks for nothing:
Discord's client asks for older posts by their latest message either way and
sorts those it has. When the forum has tags, "Tag Matching" switches
between "Match Some" and "Match All" (`match_some` and `match_all`). It
starts with the forum's `default_tag_setting` and stays local to the open
forum. When tags are picked, changing the setting asks for older posts and
any open search again. Without tags, pending pages and search results
still apply.

"Reset to default" restores the forum's default sort, layout and tag
matching. As in Discord's client, it keeps the selected tags. Clear drops
them. A media channel stays in gallery layout and offers the same tag
matching and reset options under Sort.

The forum shows its active posts, the pinned one first, then by latest
message, or by when they were made when sorted so, then
"Older posts", the archived ones in the same order, then what a search of
their titles finds while one shows. Each card shows, as Discord's list
layout does: a pin for a pinned post and its first three tags, "+N" for
more; its title and first message's author and preview, bright only for
an active post with messages to read (one never opened has them all), so
muted for a read post and for every archived one; "NEW" for a post made
since the forum was last read that has no read state of its own; the
reaction most given, with super reactions, or the
forum's default reaction without a count; the replies; how long ago it was
last active, or made; and its first picture, a 72px thumbnail from a file
or an embed. In gallery layout (default for forums with
`default_forum_layout == 2` and always for media channels), posts lay out in
responsive columns of cards topped by a larger cover image (or a spoiler
placeholder, or a text preview box when the post has no picture), followed by
the title, tags, and reaction/reply/time footer. Clicking a card opens the
post beside the forum, as Discord's does, and Shift-click in its place.

The author keeps their role colour on read cards too. A deleted first
message shows "Original message was deleted" in the preview.

First messages, as Discord's client gets them: an archived page or a
search brings its posts' `first_messages`; the active posts' come from
`POST /channels/{id}/post-data` with `{"thread_ids": [...]}`, at most ten at
a time, which answers with each post's `first_message`, `most_recent_message`
and `owner`. Yapfast asks for the first 25 cards' when the forum opens and
for 25 more each time the list scrolls near its end, one request at a time,
as Discord's client asks for the cards it shows. The cards, pages and first
messages are kept only while the forum shows. Opening the forum marks it
read, which acknowledges its newest message, as Discord's client does; a
forum's newest message is its newest post, so a post made since makes it
unread (THREAD_CREATE with `newly_created`).

Above an open post's messages a 45px bar has "React to post", which opens the
emoji picker for the post's first message (once it's loaded), and on the right
"Follow" or "Following", which joins or leaves the thread as its menu does, and
a button that copies the post's link.

New Post, beside the search, opens the form for a post in place of the
list, as Discord's client opens it at the top of a forum
(`application/new_post.rs`, `NewPostForm`). Discord's client offers it
with Send Messages on the forum, which is all posting takes. The form has
a title of at most 100 characters; up to five of the forum's tags, its
moderated ones only with Manage Threads; the forum's topic as its "Post
Guidelines"; and a first message, whose files are the forum's staged ones,
so files dropped on a forum open the form. Posting asks for a title, then
a message or a file, then a tag if the forum requires one (flag 16), with
Discord's client's words. The post goes as Discord's client sends it: the
files are uploaded to the forum, then `POST
/channels/{id}/threads?use_nested_fields=true` takes the `name`, the
forum's `default_auto_archive_duration` (three days without one),
`applied_tags`, and the first message nested as `message`, with its
`content` and `attachments`. Discord sends THREAD_CREATE, then the first
message, whose id is the post's; the post opens beside the forum. What was
written stays while other rooms show; closing the form after writing asks
first.

## Leaving a server

Leave server, in a server's menu or at the end of its header's dropdown, asks
first, with Discord's words, then sends `DELETE /users/@me/guilds/{id}` with
`{"lurking": false}`; Discord answers 204 and sends GUILD_DELETE, without
`unavailable`, and GUILD_MEMBER_REMOVE. The tracker already drops a server on
such a GUILD_DELETE, and Yapfast goes to the DMs if it was open. The owner
isn't offered it: Discord has them transfer or delete the server instead.

## Privacy settings

Privacy settings, in a server's menu and header dropdown right after
Notification settings, opens a dialog with the four switches of Discord's
server privacy dialog, in its words: Direct Messages, Message requests, Share
my activity and Activity joining. As in Discord's client, Message requests
shows off and can't be changed while Direct Messages is off.
They live in `PreloadedUserSettings.privacy` (field 8), as four `repeated
fixed64` restriction lists (`restricted_guild_ids` field 3,
`activity_restricted_guild_ids` field 13,
`activity_joining_restricted_guild_ids` field 15, and
`message_request_restricted_guild_ids` field 16): a server listed in one has
that switch off. Toggling a switch reads `GET /users/@me/settings-proto/1`,
updates only those lists while preserving every other field in `privacy`, and
writes field 8 back whole with `PATCH /users/@me/settings-proto/1`, as
Discord's client sends a settings group whole; Discord broadcasts
`USER_SETTINGS_PROTO_UPDATE` back.

## Server Discovery

The Discover tile at the foot of the server rail opens Discord's public server
directory (`DmScreen::Discover`, `application/join.rs`, `discover.rs`). It
fetches discoverable communities from `GET /discoverable-guilds` and searches
with `GET /discoverable-guilds/search`, paging through results with `offset`
and `limit`. As Discord's client does, the directory takes the category as
`categories` and answers with `total`; search takes it as `category_id` and
answers with `total_count`. Load more and the category buttons keep to the
query last searched, not what the field holds since. Clicking a card either opens
the server if the account is already a member or opens its public invite/server
page in the system browser. Discover builds cards and loads their images
only near the viewport, including after a resize changes the number of
columns or makes the whole list fit. It releases images that scroll away
or when leaving the screen, unless another visible view uses them. Search and
category controls stay above the scrolling list. Hovering a description
shows its full text. State is dropped on sign-out.
