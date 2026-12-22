# DMs, friends and profiles

## DMs

DMs and group DMs are listed under the DM button after Matrix DMs, the latest
conversation first as in Discord, with the other person's avatar or the
group's icon and a Discord badge. They open, send and keep their messages
like server channels, under the room id `discord:@me:<channel>`, which takes
`@me` for the server as Discord's links do. Every unread message in a DM
counts as a mention, and a muted DM shows neither, as in Discord. A DM
without a read state counts as read, since Discord keeps one for each DM
with something to read. A one-to-one DM shows its person's status dot, with
their custom status or what they're doing under the name. As in Discord's
DM list, a presence comes from friends' presences, and for anyone in a DM or
group DM also from the servers the account shares with them:
READY_SUPPLEMENTAL's `merged_presences`, a server's PRESENCE_UPDATE and
member list rows. Yapfast keeps servers' presences only for people in a DM,
not for every member (`Tracker::in_private`). Someone with none shows the
grey offline ring. These follow PRESENCE_UPDATE live. The header of an open
one-to-one DM shows the same dot on their avatar, and their custom status or
what they're doing in a bubble beside the name. A group DM
shows how many are in it, its custom icon if it has one, else Discord's
group-people placeholder for two members (one of eight colours, picked by
the channel id's timestamp modulo eight) or the first two other members'
overlapping avatars (sorted by user id) for more than two. Its row in the DM
list has a green online dot while any other member is online; the header
shows none. A group DM lists its members by name, with their
presence, and a crown on whoever made it (the channel's `owner_id`), named
"Group Owner", as a server's member list crowns its owner. Yapfast downloads the pictures of the first
150 DMs listed; the rest keep their initials.

While someone other than this account types in a DM or group DM, its row's
avatar shows typing dots in place of the status dot, as Discord's DM list
does (its `PrivateChannel` row's `isTyping`, from the `TypingStore`): in a
one-to-one DM the other person typing, in a group DM anyone but this
account. Discord colours the pill as the person's status; a group DM's,
which has no status of its own, is online's green. It shows in muted DMs and
in the open one too, as Discord's does. TYPING_START comes for every
channel, so a DM's dots show and stop whatever conversation is open: ten
seconds after the last, or when that person's message comes. Blocked
people never light a row here, since Yapfast drops their typing; Discord's
row still would. Switching or signing out of the account clears every
Discord DM's dots, as Discord's own list of typers empties when it
connects.

Friend requests, message requests and spam have their own screen. A
"Requests" entry below Friends at the top of the DM list opens it in place of the
conversation, with a badge counting the people waiting for an answer: an
incoming friend request (spam excluded), a message request, or both.
Message requests come from people outside the account's DMs. The screen
lists each person once, under "Requests": their friend request, with Accept
and Ignore, and under it the latest message of their message request, which
opens the conversation; an unread one is marked New. Clicking a person's
avatar or name opens their full profile. Discord's own client
keeps the two apart, friend requests under Friends and message requests on a
screen of their own; Yapfast puts them together, as one person's asking.
Friend requests this account sent follow under "Sent". Those Discord marks
as spam, friend requests and message requests alike, fold away under
"Spam", so a person Discord misjudged can still be found. The entry stays
highlighted while a request from the screen is open. Opening one shows its messages with Accept and Ignore in place of the
composer: replying waits for accepting, as in Discord. Accepting makes it an
ordinary DM; ignoring removes it, and the sender isn't told. Requests count
no mentions, spam isn't marked unread, and Yapfast never opens a request on its
own when it picks a conversation.

A request's message comes as Discord's client loads it:
`GET /users/@me/message-requests/supplemental-data` with up to 25
`channel_ids`, repeated, answers `[{channel_id, message_preview}]` with a
message object each. Yapfast asks once for each request it hasn't a message
for, after connecting and when a request arrives; MESSAGE_CREATE and
MESSAGE_UPDATE in a request replace it with a newer one, and deleting the
one shown asks again.

The pen in the DM list's header starts a DM: it lists the account's friends
(from READY's relationships), then anyone else Yapfast knows by name, and
opening one posts to `/users/@me/channels`, which finds the DM with them or
starts one. Yapfast opens it once its CHANNEL_CREATE lists it.

## Friends and requests

"Friends", at the top of the DM list, opens the friends list in place of the
conversation. It lists the account's friends from READY's relationships by
name, each with their status dot and custom status or activity, under Online
(for those online, idle or on do not disturb), All, Pending (which goes to the
requests screen) and Blocked, which lists blocked accounts with Unblock and
whose search also matches usernames. Discord's current client has no Blocked
tab and lists them only in Settings; Yapfast keeps both on purpose. A search
field filters the list by name, and "Add Friend" in the
header selects a tab of that name, a pill tinted with the accent, and shows
the add-friend page in place of the list: a title, and the username with "Send
Friend Request" at the right in one 58px box. The other tabs close the page,
as does going to a conversation, a server or the requests screen (the core
drops `add_friend` when the screen changes); where the friends list isn't
showing, Add Friend opens the dialog. A button at the header's end starts a
new group DM, as the pen does. Under it a note, "Looking for accounts you've
blocked or ignored?", opens the Discord settings page and can be closed. Each
row has a message button and, beside it, a kebab that opens the friend's menu.
Discord sends presence for friends in READY_SUPPLEMENTAL's
`merged_presences` and in PRESENCE_UPDATE, so the list keeps up with them.
Clicking a friend, or the message button on their row, opens the DM with them,
or starts one as the pen does and opens it once Discord lists it. A friend in a
voice channel of a server this account is in shows where, as Discord's Active
Now does, both here and in their one-to-one DM's row: a green speaker, the
channel and the server in place of "Online" or an empty line, or, beside a
custom status or activity, the speaker alone, with the channel and server in
its tooltip. Clicking it goes to the channel without joining it. It comes from
the voice states the channel list already keeps, so it shows only servers both
share and channels this account sees. DM calls stay out, as in Discord.

In a window wider than 1200px, Active Now sits in a column at the friends
page's right, taking 30% of the page, from 360px to 420px, as on Discord's,
and the list keeps to the left of it; in a narrower window it isn't shown.
Its cards follow Discord's NowPlayingViewStore: friends in one server's voice
channel share a card, then those in one game party (the
activity's `party.id`), and every other friend has their own; two friends
playing one game apart get two cards. Each counts by their first activity,
which gives a card when Discord can name it: Spotify, a Twitch or YouTube
stream, an activity with an application, or an Xbox game by its name, never
a Hang or a game without an application. A card without one needs a voice
channel. Cards of more than one person come first, then those in voice, then
those doing something, with Spotify's after the rest, and then by name.
A voice card is headed by its friends' names ("Ann, Bob, and 1 other") and
what the one latest at it is doing, or "In a Voice Channel", with a row for
the server and channel and who is in it, which opens the channel; a party's
card has a row of who is in it. A card shows how long they've been at it
from the activity's start, ticking once a second only while the friends page
shows a timer, and a row with Rich Presence's details and state where an
activity has them. Clicking a card's head opens its first friend's menu. The
cards are made only while the friends page shows, as Discord makes them only
while its column is mounted, from the presence and voice states the list
already keeps (`crates/yapfast-iced/src/active_now.rs`); nothing more
is asked of Discord. Unlike Discord's, Active Now doesn't leave out a
server's AFK channel or someone streaming without an activity, which Yapfast
doesn't track, sorts by display name rather than username, and doesn't add
people Discord ranks close to the account who aren't friends.

The person beside the pen, in the same header, adds a friend by username: `POST
/users/@me/relationships` with `{"username": ..., "discriminator": null}` and
`{"location":"Add Friend"}` as the context. Discord's codes 80004 (nobody by
that name), 80000 (they take no requests from strangers) and 80007 (already
friends) get their own words. Discord refuses requests to bots and apps, so
their menus, profile cards and DM headers offer none.

Friend requests show on the requests screen, from READY's
relationships (type 3 sent to this account, 4 sent by it) and kept current by
RELATIONSHIP_ADD and RELATIONSHIP_REMOVE. One sent to this account is
accepted with the check or ignored with the cross; one it sent is cancelled
with the cross. A profile card offers "Send friend request" to someone who
isn't a friend, or "Accept friend request" when they asked first, and the
header of a DM with them offers the same. Sending is
`PUT /users/@me/relationships/{id}` with an empty body, and accepting is the
same with `{"confirm_stranger_request": true}`: Discord calls a request a
stranger's, `stranger_request` in the relationship, when it comes from
someone with no friend and no small server in common, and answers 80013 to an
acceptance that doesn't say so. Ignoring or cancelling is `DELETE` on the
same path, each with the X-Context-Properties
header Discord's client sends: `{"location":"User Profile"}` when sending
from a profile, `{"location":"Friends"}` otherwise, as base64. Discord
doesn't let a client send many requests quickly, and Yapfast only sends one when
the person clicks. Requests Discord took for spam are listed too, marked
"Maybe spam".

Those this account blocked or ignored are listed at the end of Settings,
Discord, as Discord's client lists them under Ignore & Block: "Blocked
accounts" and "Ignored accounts", each with the count, then each person by
avatar, name and, under a display name, username, five at first and five more
with each "See N more", N being how many the click adds. Blocked accounts come
from READY's relationships of type 2 and ignored accounts from relationships
with `user_ignored`, kept current as above; each section shows only while it
isn't empty. Unblock and Unignore on a row send the same `DELETE` requests as
the context menu.

## A DM's menu

Right-clicking a DM offers, besides Profile and copying, these:

- Pin keeps a DM or group DM at the top of the list. Discord's desktop client
  doesn't pin DMs, so Yapfast keeps the pins in `layout.json`, on this device.
- Start call joins the DM's call, as the phone in its header does.
- Add note writes this account's note on the other person:
  `GET /users/@me/notes/{id}` fills the dialog, a 404 meaning there's none,
  and `PUT` with `{"note": ...}` saves it, an empty one removing it. A note
  read is kept in memory, so opening a profile again asks nothing:
  USER_NOTE_UPDATE changes it, and a new session forgets them all.
- Add friend nickname, for a friend, is `PATCH
  /users/@me/relationships/{id}` with `{"nickname": ...}`, or null to remove
  it. RELATIONSHIP_UPDATE carries it back, and Yapfast shows a friend by their
  nickname in the DM list and the friends list, as Discord does.
- Close DM is `DELETE /channels/{id}`; Discord answers with CHANNEL_DELETE,
  and the DM returns when either side writes. A Discord DM's row in the list
  has an x for it, shown while the row is selected or pointed at, as Discord's
  list has; a group's x is Leave Group, asked first.
- Remove friend is `DELETE /users/@me/relationships/{id}`, and Block is `PUT`
  on the same path with `{"type": 2}`, each after the person confirms, with
  `{"location":"ContextMenu"}` as the context. Unblock is the same `DELETE`.
  From a profile's More button all three send
  `{"location":"user profile overflow menu"}`; see [profiles](#profiles).
- Ignore is `PUT /users/@me/relationships/{id}/ignore`, and `DELETE` stops it.
  Discord marks the relationship `user_ignored`, which Yapfast tracks to offer
  the opposite.
- Mute is `PATCH /users/@me/guilds/@me/settings` with the channel's override:
  `muted` and a `mute_config` of `selected_time_window`, in seconds or -1 for
  good, and its `end_time`. Unmute sets `muted` false. USER_GUILD_SETTINGS_UPDATE
  brings the change back, and a muted DM shows faint and counts nothing unread.
- Leave group, in a group DM, asks first with Discord's dialog, whose box
  leaves without notifying the other members. Either way it's `DELETE
  /channels/{id}` with `silent` true or false, which Discord's client always
  sends; Discord posts no "left the group" message with true. CHANNEL_DELETE
  takes the group out of the list.
- Group DM owner actions: in a group DM owned by this account, right-clicking
  another member still in it offers, above Apps, **Remove From Group**
  (`DELETE /channels/{id}/recipients/{user}`), which acts at once as
  Discord's client does, and **Make Group Owner** (`PATCH /channels/{id}`
  with `owner`), which asks first in a Transfer Group Ownership dialog. On
  `CHANNEL_UPDATE`, Yapfast keeps the known recipient list rather than
  replacing it from the update payload, as Discord's client does, because
  Discord builds `recipients` from the acting user's view and omits whoever
  triggered the edit or ownership transfer.

- [Invite to server](servers.md#invite-to-server) sends them an invite to one of this
  account's servers, chosen in its submenu.

Someone who isn't a friend is offered Add friend, Accept friend request or
Cancel friend request in place of Remove friend, unless they're blocked.
Right-clicking the other person's avatar or name in the DM's messages opens
the same menu. The person's choices show only in a one-to-one DM. A message request offers
neither pinning, closing, leaving nor muting, as it waits for an answer.

## A DM's header

A DM or group DM's header has, as Discord's does, its call, its pinned
messages, adding friends, the profile or member list, and a search. Its call
is two buttons, Start Voice Call and Start Video Call, which joins and turns
the camera on once the call connects. Once someone is in the call, the first
reads Join Voice Call and the second goes, and in the call both go; Discord's
keeps a Join Video Call for a call already on video, which Yapfast doesn't
offer. A server's text channel has, after its icon and name,
its topic, then on the right Discord's buttons in Discord's order: the bell
of its [notification settings](messages.md#notification-settings), its pinned
messages, the member list's toggle, bright while the list shows, and the
search. The Threads button comes before the bell; see [a channel's list of
threads](servers.md#a-channels-list-of-threads).

- The topic is the channel's `topic`, from READY and GUILD_CREATE, which
  CHANNEL_UPDATE changes. Yapfast keeps it with the channel, shared between the
  server's snapshots (`Option<Arc<str>>`), and when a channel opens, renders
  its Discord markup as a message's: mentions by name, custom emoji,
  Markdown and links. It sends the result (`Event::Topic`) again only when
  the topic changes, or when it mentions someone and the names Yapfast knows
  change. The header shows it on one line, after a rule, cut at the last
  word that fits; clicking it shows it in full under the header, with its
  links. A channel without one shows none.

- Pinned messages open under the pin, the latest pinned first, from `GET
  /channels/{id}/messages/pins`, whose `items` carry each `message`. Yapfast asks
  each time they open, and for the first 50.
- Notices, such as that someone pinned a message, joined, started a thread
  or a call, changed a group DM's name or icon, added or removed someone from
  a group DM or thread, or that a poll closed, show as Discord's client shows
  them: a row of their own with an icon in place of the avatar, the author's
  name in bold in their role colour, which opens their card, what happened,
  and when. A pin's says "pinned **a message** to this channel. See all
  **pinned messages**.", linking to the message its `message_reference`
  names and to the pinned messages. Group DM name and icon change notices link
  "Edit Group" to the group editor, and member-added or removed notices link
  the affected member's name to their profile card.
- Editing a group DM: Edit group in the group's menu (between Start call
  and Mute, as Discord's group menu has it), its icon and name in the
  header, or "Edit Group" on a group name or icon notice opens Discord's
  Edit Group dialog, to rename the group (up to 100 characters, or empty to
  clear its own name) and change or remove its icon, with `PATCH
  /channels/{id}` carrying only the `name` or `icon` that changed, as
  Discord's client sends it. The field starts empty for a group without a
  name of its own, its members' names suggested, as Discord's does. Group
  icons are cropped to a square (at most 512×512) off the UI thread before
  encoding.
- Search, as in Discord, looks through the DM in a DM, with `GET
  /channels/{id}/messages/search`, and through the whole server in a server
  channel, with `GET /guilds/{id}/messages/search`; the box says "Search"
  and the DM's or the server's name. Results come 25 a page, each of
  `messages` a list whose first is the one found, in the order `sort_by`
  and `sort_order` ask: `timestamp`/`desc` for Newest, which each new search
  from the box starts with, `timestamp`/`asc` for Oldest, `relevance`/`desc`
  for Most Relevant. They take the member list's or the profile's place,
  under "N Results" ("No Results", "1 Result", "Searching…" while the first
  page comes, its count kept while the same search runs again) and the
  Sort menu, which searches again from the first page and does nothing
  while one is on its way; a search from the box starts at Newest. Pages
  are numbered under the results as Discord's are (25 a page, `offset`,
  no `limit`; Back, five numbers with the first and last and gaps, Next;
  at most 400 pages, with Discord's warning on the last), each new page
  from its top. The words searched for are highlighted in the results and
  in the channels' names, as Discord's highlighter picks them: split at
  anything but ASCII letters, digits and `_`, common words left out, and a
  word marked when its Porter stem is one of theirs (`search_words`), but
  not in code blocks. Results from people blocked or ignored are hidden
  behind Discord's "We've hidden 1 result from users you've blocked."
  row, which shows them. A result's right-click menu is Discord's: Copy
  Message Link (`https://discord.com/channels/{server or @me}/{channel}/{message}`,
  from the result's channel, `AppState::found_link`), and with Developer
  Mode on Copy Message ID and Copy Author ID; a click on the result, or
  its Jump, already shows it. On the first page, ten results or more of which
  three in four are bots' or webhooks', with no `authorType:` yet, Discord's
  hint adds `authorType: user` and searches. Nothing found says "We
  searched far and wide. Unfortunately, no results were found."; a failed
  search "We dropped the magnifying glass. Can you try searching again?";
  `doing_deep_historical_index` puts "Indexing" by the count. Results in
  a thread or forum post Yapfast hasn't opened are headed by its name from
  the answer's `threads`, with its channel beside it. Discord indexes
  a DM or a server the first time it's searched, answering 202 with code
  110000; as its client does, Yapfast waits the `Retry-After` header's whole
  seconds (5 s without one), asks again with `attempts=N`, and after a
  sixth 202 stops and shows that Discord is still indexing.
  `doing_deep_historical_index` on a page says older messages are still
  being indexed.
- The box reads Discord's filters as its client's tokenizer does
  (`yapfast_discord::search`). A key may start anywhere, even inside a
  word, any letter case, and its answer may follow a space: `from:` and
  `mentions:` an id of 17 to 19 digits, `@me`, an old `name#1234` or a
  username; `in:` a channel, voice channel or thread of the server by its
  exact name, `#` first if you like, in quotes with backslash escapes when
  it has spaces, or by id, every channel of that name; `has:` image, video,
  link, file, embed, sound, poll, sticker or forward, and `authorType:`
  user, bot or webhook, each in small letters, a `-` first for messages
  without it; `pinned:true` or `false`; `linkFrom:`, `fileType:` and
  `fileName:` any word; `before:`, `after:` and `during:` (or `on:`)
  today, yesterday, week (from Sunday), month, year, a month or weekday
  (of this year or week), a year since 2015, or a day as 2026-10-13 or
  2026-10. Yapfast sends them as the client does, each name where it first
  comes, its values once each: `author_id`, `mentions`, `channel_id`,
  `has` (`snapshot` for forwards), `author_type`, `link_hostname`,
  `attachment_extension`, `attachment_filename`, `pinned`, and `min_id`
  and `max_id`, the snowflakes of the period's local midnights, the last
  date for each. An answer that doesn't check out, such as a username
  nobody has or `has:Image`, is words; the rest of the words, each once,
  are `content`. A box holding only keys asks nothing and isn't searched.
  `from:` and `mentions:` find a username among the people Yapfast knows,
  then in a server through the gateway's member search.
- The box draws its filters as Discord's pills: each key in semibold and
  each answer that checks out joined to it, in Discord's token inks on
  Bonfire. Backspace or Delete takes a key, or a `has:`, `pinned:` or
  `authorType:` answer, whole; names, channels and dates go a letter at a
  time. It holds 512 characters at most, one line that scrolls sideways
  to the caret, and widens while it has the keys. Escape clears it, or
  when empty lets go of the keys.
- While the box has the keys, Discord's popout opens under it. Empty, it
  offers the Filters the place has ("From a specific user" `from:`, "Sent
  in a specific channel" `in:` in a server only, "Includes a specific type
  of data" `has:`, "Mentions a specific user" `mentions:`), which a click
  puts in at the caret, and the place's History: its last five searches,
  each started search kept as the client keeps them (one already there
  goes first, one that goes on from the newest replaces it), in
  `layout.json` per server or DM, with "Clear Search History". With words
  typed it offers "Search for" them, then the people and the server's
  channels the word under the caret may be, three of each under "From
  User", "In Channel" and "Mentions User", which turn the word into that
  filter. Whitespace, including full-width spaces, separates words for
  these suggestions. After a key it lists that filter's answers, ten at
  most with the first lit: `@me` and people for `from:` and `mentions:` (the place's
  members and authors and those the member search finds; in a one-to-one
  DM its other person), the server's channels, voice channels and threads
  for `in:` (the open one first), `has:`'s nine, `authorType:`'s three,
  `pinned:`'s two; a date's key shows a calendar from 2015-05-15 to today.
  An answer, a day or a history row searches at once. Up and Down light a
  row and wrap, Enter takes the lit one or searches, and a search closes
  the popout until the box is typed in again.
- Discord's Filters dialog opens from the popout's "More filters" (dates,
  author type, and more) and "Add search filters" rows and from the
  results' "Filters" button, which counts the search's filters ("Filters
  (2)"). It reads the box into From, In (in a server), Has, Mentions, Date,
  Author Type and Pinned, each with Discord's label and line under it;
  each but Pinned takes several, chosen from a list under it, and Date up
  to four rows of Before, After or During a day from a calendar. "Clear
  Filters (N)" empties them; "Apply Filters", lit once something changed,
  writes the box as Discord's dialog does, from, mentions, in, has, dates,
  author type and pinned, then the words, and searches, or closes the
  results when nothing's left. A filter that would take the search past
  512 characters isn't added: "Unable to add filter" / "You have reached
  the maximum length for a search query." / "Back to editing".
- A server's results are headed by the channel they're in, and the search
  stays open in the server's channels. Clicking a result in another
  channel opens it on the messages around the result
  (`Action::JumpInRoom`). In an unread channel the "New" divider still goes
  in, but neither takes the view from the result nor loads the messages
  around the last read one in place of its window. Another server, a DM or
  a voice channel closes the search.
- In a server, pins and results carry no member profiles, so Yapfast asks the
  gateway for those of authors it doesn't know yet and waits up to five
  seconds for them; then they show with their server nickname, avatar and
  role colour.
- Clicking a pin or a result jumps to it in the timeline, as a reply's
  original does; see [jumping to a message](messages.md#jumping-to-a-message).
  Pins and results show their text and name their files, without
  downloading them.
- Adding friends to a one-to-one DM makes a new group of them and the other
  person with `POST /users/@me/channels` and their ids in `recipients`, as
  Discord's client does, and opens it; the DM stays as it was. In a group,
  each is `PUT /channels/{id}/recipients/{user}`, which CHANNEL_RECIPIENT_ADD
  confirms. A group holds ten people, this account included, so the picker
  stops there, and it offers only friends who aren't there already.

## Profiles

Clicking someone in a channel's member list or under a voice channel, or
following a Discord `/users/{id}` link,
shows their profile in a small card beside it, whose picture or name
enlarges it into a centred one. The card leaves the dates and the roles'
heading to the full profile, and ends in a box, "Message @name", as
Discord's does: Enter opens or starts the DM with them and sends what it
holds there, without touching the DM's own composer. The box shows only for
someone Yapfast can message, never for this account;
right-clicking a DM and choosing "Profile" opens the full one. A one-to-one
DM shows its other person's profile in a panel on the right, with the bio in
full and the mutual servers and friends. Mutual servers show their icon and
the person's nickname there; clicking one opens a card beside it with the
server's banner, member count (from READY's `member_count`), channel count
and "Go to server". Mutual friends show their avatar and status dot;
clicking one opens their profile card beside it, or their full profile from
a full profile; the person icon in the DM's header
hides or shows it, and Yapfast remembers the choice in `layout.json`. Yapfast fetches the
profile once each time the open DM changes to someone else. Yapfast fetches it
from `GET /users/{id}/profile` with the open server's id, so the server's
nickname, avatar, banner, bio and pronouns win over the person's own, and the
profile lists their roles in role order, when they joined Discord and the server,
and the servers and friends the account shares with them. It also carries the
accounts they linked (`connected_accounts`), which the full profile lists under
Connections. The small card leaves them to the full profile, unless Settings ›
Appearance's "Show connections on profile cards" is on (off by default): then
it lists them too, from the same answer, asking for nothing more. Each
connection shows its service mark, or a chain link when there is no icon for
the service. The main profile editor's preview lists the accounts above
"Add Connection". The full profile, the DM's panel and the profile editor's
preview show the dates under "Member Since" in one row, as the client does:
the Discord logo and the account's date, then a bullet, the server's icon
(its initial without one) and the date of joining it; a profile not asked
for a server has only the first. A
friend's full profile, not the DM's panel, also shows "Friends Since", from
`since` on their relationship in READY, RELATIONSHIP_ADD and
RELATIONSHIP_UPDATE, kept for friends alone. These dates read as
the client writes them, "Nov 5, 2026", whatever date format is chosen. Profiles are kept for
five minutes, at most 32 of them. This account's own profile shares its
friends and servers with nobody, so, as in Discord's client, its card shows
no mutual line, its full profile no mutual tabs, and it has no Friends
Since. Presence and activity come from the member list, since the profile
doesn't carry them; one's own says the custom status the account has set,
or none, whatever its presence, as Discord's client does, since the list's
can be from before it changed. Their
custom status, or what
they're doing, sits in a thought bubble beside the picture, as in
Discord's: two lines at most, and all of it while pointed at. One's
own card, small or full, has Edit Profile in place of the friend and
message buttons, which opens the [editor](#editing-ones-main-profile).
The small card and the DM's panel list what they're doing in full; the full
profile leaves that to its Activity tab. No presence comes for this account
itself, so, as Discord's client does, its own profile shows what this session
sends and what the first other active session of the account's shows, from
READY's `sessions` and `SESSIONS_REPLACE`: custom statuses left out, each
`type:application_id:name` once, sorted as anyone's are (this session's first
among equals), with one game at most (`activity::own`,
`Snapshot::own_activities`). On a small card each activity but a bot's has
a "..." menu, as Discord's: View All Activity opens the full profile on its
Activity tab, and on one's own game Manage Privacy opens Settings' game
activity section. Discord's client sends a Spotify or console activity's
Manage Privacy to its Connections settings, which Yapfast doesn't have, so
those have none, as other kinds have none in the client. A song's times read
as the client's, `03:05` and `01:02:03`.
The More button of a card, a full profile and a DM's profile panel opens
the person's menu, as a right click on them does: a member's in a server, a
DM's in their DM, and elsewhere Message, the friend request, Block, or
Unblock for someone blocked, and Copy ID. One's own profile has no Block, as
in Discord. What opens over a card or full profile, such as the note's
dialog, a mutual server's card or a masked link's question, gives the
keyboard back as it closes, so Escape closes the profile again. Block asks
first, as from a DM's menu, and unfriending, blocking
and unblocking from there send `{"location":"user profile overflow menu"}`,
as Discord's client does from its profile's menu, in place of
`{"location":"ContextMenu"}`. Blocking ends a friendship or a friend request,
as Discord does, and neither a profile nor a DM's header offers a friend
request to someone blocked. When Discord refuses, the card
keeps what the member list knew and says so. A linked profile with nobody in
a list to show first opens with the id as its name while that fetch runs.

A profile with a theme, Nitro's two colours, is drawn in them as Discord
draws it: the card, the full profile's panel, the account's card and the
editor's preview run from the first colour to the second under a wash. The
theme is light or dark by its first colour alone, as Discord's client decides
it: light when its red, green and blue, weighed 0.299, 0.587 and 0.114, come
to at least half of full. A light theme lies under 60% white, with text in
black at 96%, 88% and 76% for the strong, subtle and muted kinds, and tiles
and boxes in 24% white; a dark one lies under 60% black, with the same text in
white. Yapfast's own theme, light or dark, changes none of it, as Discord's
light and dark themes don't (`Inks` in
`crates/yapfast-iced/src/profile/look.rs`). A profile
without a theme is drawn in Yapfast's colours.

The profile shows each of the person's activities as a card, as Discord's does:
what they're playing, streaming, listening to, watching or competing in, or
their Hang status, headed by what it is ("LISTENING TO SPOTIFY"), with its
large picture and the small one on its corner, its details and state, and their
party's size as "(2 of 4)". A game with a start shows how long it has run,
"42:10 elapsed"; one with only an end, how long is left; a song with both, a
bar under its words, as Discord's, with how far it's got on its left and how
long it is on its right. A Spotify song is titled by the
song, then "by" the artist and "on" the album; a podcast's episode, which
has no artist, by the episode, then "on" the show. Its title opens the song's
page, `https://open.spotify.com/track/{sync_id}` (or `/episode/` when the
activity's metadata says so); a stream has "Watch stream". Someone else's
Rich Presence buttons, two at most, follow as small buttons, as Discord's do;
one's own card and the account's menu show none, as Discord's don't.
Presences, others' and one's own, carry the labels as strings in `buttons`,
and the addresses only sometimes, in `metadata.button_urls` in the same order;
only `https://` and `http://` addresses are kept, and a button without one
still shows. A click finds the address as Discord's client does, in this
order: in the presence's own `metadata`, when it came with any field; else in
what Discord gave for that person's activity; else asked of Discord then, and
only then, with
`GET /users/{id}/sessions/{session_id}/activities/{application_id}/metadata`
(`0` for an activity without an application), by the activity's
`session_id`. Discord answers the activity's metadata, `button_urls` among
it, or 204 with nothing. The answer is kept per person and activity
(`application/profiles.rs`): Discord's client keeps it by person
(`getActivityMetadata(userId)`) and forgets it on every change of that
person's presence, so here it's kept with the activity's session and
application, and another activity of the same person's is asked about
afresh, while an answer that comes late for the one before opens nothing.
Another click on the same activity asks nothing. The last 16 people's are
kept, a bound of Yapfast's own (Discord's has none), until the account signs
out or another is linked. Without an address for the button, a click does
nothing, as in Discord's client; when Discord can't be asked, the notice
says why. Found, the address asks "Leaving Yapfast" before it opens, as
Discord's client opens them untrusted. The line under the
name goes when it only names one of these. The activities come with the
presence, from READY_SUPPLEMENTAL's `merged_presences`, PRESENCE_UPDATE and the
member list, and the DM panel follows them live. Their pictures resolve as
Discord's client does: an application's asset from `/app-assets/`, `mp:` keys
through the media proxy, a GIF there as an animated WebP
(`format=webp&animated=true`) and a WebP with `animated=true`, and `spotify:`, `youtube:` and `twitch:` keys from
those services' image hosts, which downloads allow for this alone; keys with
anything but plain characters show no picture. A game Discord detected has no
pictures, so its card shows the game's icon, which Yapfast asks for once per
game with `GET /applications/public?application_ids={id}` and downloads from
`/app-icons/`. Application pictures stay in the picture cache. The large
and small pictures in a profile's activity card play when animated,
following Appearance's animation settings. The timers tick
once a second, and only while a profile with one shows; the same clock ticks
every 15 seconds for
[busy voice channels' times](voice.md#how-long-a-channels-call-has-gone-on)
otherwise. Matrix members and
one-to-one Matrix DMs get the same card with their name, Matrix ID, avatar and
room role.

Someone's server tag shows as a small chip, as in Discord: the badge of the
server they represent, then up to four letters. It comes from the
`primary_guild` of their user object, which has the `tag`, the
`identity_guild_id`, a `badge` hash that Yapfast fetches from
`/clan-badges/{guild}/{badge}.png`, and `identity_enabled`, which is true while
they wear it. It's false once they stop, and null until they take up a tag
their server changed; as in Discord's client, those and one without a tag show
nothing. The chip sits after the name on each message that starts a group,
after the name in the member list and in a one-to-one DM's row, and beside the
handle on a profile card. A tag without a badge shows its letters alone.
Yapfast learns tags from every user object it sees, with the names and avatars,
so a tag changes on screen as soon as a message, a member list row or a profile
carries the new one; a user object without `primary_guild`, as a partial one
is, changes nothing, and `null` takes it away. They are kept with the names
across restarts, with the server each is from.

Clicking a tag in a message or on a profile card opens a small card about its
server beside it, as Discord's client does; in the member list a tag opens
nothing, as there. Tab reaches the tag on a profile card, and Enter opens it
there. The card shows the tag at once, with the server's name and icon when
the account is in it, while it asks Discord for the server's profile with
`GET /guilds/{id}/profile`. Its `name`, `icon_hash`, `member_count`,
`online_count` and `description` fill in the icon, name, online and member
counts and description, and the server's id gives "Est." and the month it
was made. For a server Discord lists in Discover (`DISCOVERABLE` among the
profile's `features`), its `custom_banner_hash` is a discovery splash across
the card's top; without one, `brand_color_primary` fills it. Its `traits`,
at most five, show as pills, each with the emoji its `emoji_name` names by
shortcode; a custom emoji's `emoji_id` isn't drawn. The games Discord's card
also shows aren't.

Discord shows the profile to the server's members, and to anyone for a
server it lists publicly; to anyone else it answers 50001 Missing Access, and
the card says "The server has limited who can see this profile." under
"Private Server", or the server's name when the account is in it. Any other
failure says "Unable to load server profile" under "Unknown Server", and a
click on it asks again. An answer, or Missing Access, is given again for a
minute, as Discord's client does, rather than asked for; a failure isn't
kept. A server the account is in has Go to Server, and its name opens it
too, as the server rail does. A server it's not in has no button, as Yapfast
joins servers only by invite, where Discord's client offers Join for one it
lists in Discover. Escape or a click outside closes the card.

The card shows the person's badges, as Discord's does, in pills of pictures
under the name and handle, twelve to a row, more going on to the next row:
HypeSquad, Active Developer, a Nitro subscriber's and the like, in the order
the profile lists them. The account's own card in the account menu and the
profile editor's preview set them the same way. Discord's six and a "+n"
count belongs to its badge-management experiment, which is off by default. They come from the
`badges` of `GET /users/{id}/profile`: each has an `id`, a `description`, an
`icon` hash that Yapfast fetches from `/badge-icons/{icon}.png`, and
sometimes a `link`. Pointing at one shows its description; clicking one that
has a link opens it. A badge missing its description or icon is left out, and
a profile with none shows no row. Badges show on profile cards only, not
beside names in messages or the member list.

The badges that level up (playing time, game variety, streaming, account age
and Quests) say little in the profile: their `description` is only the kind,
"Spielzeit". Discord's tooltip for them shows more: a large picture of the
level, the kind in grey, the level's name in capitals and how far along the
person is ("1.816 Stunden gespielt"). That comes from `GET
/users/{id}/badges`, which works for anyone. Discord answers it more slowly
than the profile, so the card doesn't wait for it: `Discord::profile` returns
at once, and `Discord::badge_levels` asks afterwards, only when a badge has a
`simple_icon_url` or a link, and gives the card its levels as
`Event::BadgeLevels`. It also puts them in the kept and saved copy of the
profile, so the next opening has them from the start, and asks once for each
kept profile, as Discord's client keeps its answer. Each of its `badges` has a `name` (the kind), an `info_label` (the
progress), a `current_tier` naming one of its `tiers`, whose `name` is the
level and `complex_icon_static_url` the large picture, an SVG. A badge
without tiers, such as Quests, shows its own name as the title and its
`simple_icon_url`. Yapfast matches an entry to a profile badge by the
level's `simple_icon_url`, which both lists carry, else by the icon hash in
`simple_icon_raster_url`; one the person doesn't own (`owned: false`) is
skipped. A badge with no entry, such as Nitro's, keeps the plain tooltip, and
so does every badge when the request fails. The SVGs are drawn by
`decode_svg`, with resvg, and only for addresses under Discord's
`/assets/content/`: an attachment or avatar never reaches it. A badge's icon is
decoded at 40px at most. The
card is `badge_level_tip` in `crates/yapfast-iced/src/profile/body.rs`,
shown as the badge's tooltip above everything else, with
Discord's own values: 200px wide, 8px corners, the picture 64px high, the
kind and progress in 14px medium and the level in 16px black.

## The Activity panel

Above a server channel's member list, as Discord's own client, the panel shows
what people are doing and did lately. Forums, DMs and group DMs have none, nor
does a server that turned it off with `ACTIVITY_FEED_DISABLED_BY_USER`; without
either that or `ACTIVITY_FEED_ENABLED_BY_USER`, only one with under 10,000
members shows it.

The feed comes from `GET /content-inventory/users/@me`, in Discord's ranked
order, and isn't any one server's: its entries are everything Discord thinks
this account's people did. A channel shows those whose author is a member of
its server and can see it, asking the gateway for members Yapfast doesn't know
yet, and leaves out a live entry of someone listed offline. Each card has the
author, the title and a 48 px picture, with their presence's picture while it's
live and the feed's otherwise. Cards say:

| Entry | Icon | Time |
| --- | --- | --- |
| Game or Activity, live | controller, green | `for 12 min`, from the presence or else the entry |
| Music or show, live | music or TV, green | the same |
| Finished | the same, grey | `3h ago`, in Discord's steps |
| The week's top game | trophy | `Most played: 13h` |
| The week's top artist | trophy | `31 tracks this week` |

Times step by the minute, on a timer that runs while there are cards, where
Discord's client ticks seconds. Other content types and the feed's badges (new
player, streak, marathon and so on) don't show. Three cards show until the
header opens the rest, whose pictures aren't asked for until then, and the eye
in the header hides them all, as Discord's "Hide Activity Cards" does. Yapfast
remembers that in `layout.json`, and clicking the header brings them back.

Yapfast asks for the feed only while a server's channel shows, when the window
is focused, the gateway connected and someone used Yapfast in the last 15
minutes, and not with the cards hidden once it has a feed. It sends the
`refresh_token` of the last answer, and asks again after
`wait_ms_until_next_fetch`, at least a minute. An answer with
`refresh_stale_inbox_after_ms` waits instead for the gateway's
`CONTENT_INVENTORY_INBOX_STALE`. A failure retries after 1, 2, 4 and 8 minutes
and then leaves the panel empty. A wait that ends while it can't ask leaves the
feed due, for the next time it can. The answer's shape comes from Discord's
client, as docs.discord.food doesn't cover this endpoint.

## The full profile's tabs

The full profile opens a centered dialog with the profile card on the left
and its tabs on the right. The banner and avatar stay in place while the
details below them scroll. The tabs follow the client's order and rules:

| Tab | Shows when |
| --- | --- |
| Board | It's one's own, or they have widgets |
| Activity | Always |
| Wishlist | It's one's own, or it's public and they're a friend or share a server |
| Mutual friends | It's someone else's on Discord, and not a bot's |
| Mutual servers | It's someone else's on Discord |

A bot's keeps Mutual Servers, as the client's bot profile has, and words an
empty one "No servers in common".

The tab is settled as it opens, as in the client: the one a card's mutual
line asks for, else the first, the Board when there is one, else Activity.
A Board that comes with Discord's answer afterwards doesn't take over, and a
chosen tab that goes falls back to the first for good. The mutual tabs read
"Mutual Friends" and "Mutual Servers" while the profile loads, and after a
failed one, then "No Mutual Friends" or "3 Mutual Friends"; the card's line
reads "1 Mutual Friend • 2 Mutual Servers", each part opening its own tab.
An empty tab shows rows the shape of what's coming till Discord has said,
then the client's words in its middle: on Activity, "You don't have any
activity here" on one's own, and on someone else's "Name doesn't have any
activity to share here" with a Message button; on a mutual tab, "You don't
have any friends in common" or "servers in common". Activity starts with
the voice channel they're in, as the client's voice card: "In voice", the
channel and its server, up to four faces and Join, or Open once this account
is there, with no button for a channel it may not join. The popout and the
DM's panel show the same card, worded "Join Voice" and "Open Voice", when
nothing else is going on, or as one more behind the first. Activity then lists their activities, then, under "Recent
activity", from `GET /content-inventory/users/{id}/outbox` when the tab first
opens, what they listened to (`extra.entries[0].media`: its `title`, first
artist and `image_url`), watched (`extra.media_title`) and played
(`extra.game_name`), each with how long ago, from `ended_at`, else
`started_at`, else the snowflake of a listening session's `id`. A game has
the icon of its `extra.application_id`, and a bolt with "13x Streak" from its
trait of `type` 8, `streak_count_days`, when that's three or more and the
entry's `id` is from the last 48 hours, as the client shows it.

The mutual tabs ask only for the pictures of the rows on screen and ten
either side, following the scroll. Yapfast's own: Mutual Friends has a search
by name once it lists more than eight, a right click on a row opens that
person's menu, and on the card the mutual faces and server icons name
themselves when pointed at.

Board and Wishlist come only for the full profile, and only when their tab
opens, read-only: a small card and the DM's panel ask for neither. A
wishlist that failed is asked for again when its tab next opens, and a
profile that arrives after a tab opened asks then. The client fetches a
wishlist when the window opens, and hides the tab if it's empty; Yapfast
asks when the tab opens, and an empty one says so in a line. It leaves out
the wishlist's age check (`nsfwAllowed`), Filter and Browse the Shop.

The Board comes with the profile: `widgets`, each `{id, data: {type,
...}}`. A game list's `data` holds `games: [{game_id, comment, tags}]`, read
as the client reads them, a game listed twice showing once and an unknown
type left out. Their headings are the client's:

| `type` | Heading | Shows |
| --- | --- | --- |
| `favorite_games` | Favorite Game | Its game and comment |
| `current_games` | Games in Rotation | Its games |
| `want_to_play_games` | Want to Play | Its games |
| `played_games` | Games I Like | Its games |
| `application` | The application's name, from `GET /applications/public` | A line that it only shows in Discord |
| `personal` | Personal | The same line |
| `clips_gallery` | Clips Gallery | The same line |

The widgets lay out their games as the client's do. Favorite Game and Games
in Rotation show each game's cover with its name, what was said about it and
its tags beside it; Games in Rotation starts with its first two. Want to Play
and Games I Like are a grid of covers named on hover, starting with the first
eight. Each widget has its own "Show more" and "Show less" when it holds more
than that. Tags use sentence case, as the client's labels do.

Games are named by `GET /games?game_ids=...`, at most 20 at once as the
client asks, when the tab first opens, and only if it has any. A game's
picture is `media.cover`, else `media.icon`, each `{type: "hash" | "url",
value}`, where a hash is at `/app-icons/{game}/{hash}.png`. One Discord
doesn't know is an "Unknown game", as in the client.

The Wishlist is `GET /wishlists/{id}?source=user_profile`, which the client
uses for its own account's and for anyone's, the first id in the profile's
`wishlist_settings` `{id: {updated_at, visibility}}`, where visibility 0 is
private. Its only other route Yapfast knows of, `POST
/users/@me/wishlist/items`, adds an item, which Yapfast never sends. With no
id there's nothing on it, and a 403 or 404 says it's private; a private list
of one's own loads, and says that. An item in `wishlist_items` is named by
`sku.name`, else `sku_name`, and pictured by what it is, `sku.product_line`,
else the item's `sku_product_line`:

| Line | What | Picture |
| --- | --- | --- |
| 1 | Nitro | None: the client draws its own, so the card shows a letter |
| 7 | Avatar decoration, by `type` 0 | `/avatar-decoration-presets/{asset}.png`, its still |
| 7 | Profile effect, by `type` 1 | `thumbnailPreviewSrc`, else `reducedMotionSrc`, `staticFrameSrc` |
| 7 | Nameplate, by `type` 2 | `/media/v1/collectibles-shop/{sku}/static` |
| 7 | Profile frame, by `type` 3 | `/media/v1/collectibles-shop/{sku}/{layer}/static`, the first layer not `responsive` |
| 7 | Bundle | `sku.preview_asset_paths.fg_static`, else the first thing in it with a picture |
| 14 | A game's item | `/app-assets/{sku.application_id}/store/{asset}.webp`, the asset being `tenant_metadata.social_layer.card_image_asset_id`, else `thumbnail_asset_id` |

A collectible's kind and `asset` are in `sku.tenant_metadata.collectibles.item`,
else the item's `collectibles_item` or `bundle_items`. The client's card shows
only lines 1, 7 and 14; Yapfast also shows others it can name, by the store
picture if they have one.

## Avatar decorations and nameplates

What a person equips from Discord's shop shows as it does in Discord's client.
Both come on user objects, wherever Discord sends one: READY, messages and
their mentions, member lists, relationships, DM recipients and `GET
/users/{id}/profile`. `Names` learns them with the person's avatar hash and
keeps them with it, saved with the account and forgotten with the person; a
partial user object that leaves them out changes nothing, and `null` or no
nameplate among `collectibles` takes them off.

- **Avatar decoration**, `avatar_decoration_data: {asset, sku_id, expires_at}`:
  a picture 1.2 times the avatar's size, centred on it, as Discord's
  `--decoration-to-avatar-ratio` has it. It shows around the avatar on
  messages, in the member list and group DM member lists, on the profile card,
  in the DM list for a one-to-one DM, and for this account on its card at the
  bottom of the sidebar and in My account. Not on the small avatar in a reply's
  quote or in a mention, where Discord shows none either. Where the status dot
  sits on an avatar, the dot is drawn over the decoration, on a ring of the
  row's colour, where Discord cuts a hole for it (`Ctx::face` in
  `crates/yapfast-iced/src/pictures.rs`).
- **Nameplate**, `collectibles.nameplate: {sku_id, asset, label, palette}`: a
  strip behind a member's row, a one-to-one DM's row and this account's card.
  A DM's row shows it only while the row is selected, pointed at or focused, as
  in Discord's client, so a long DM list holds none at rest. Its gradient doesn't
  brighten under the pointer, and its picture starts fading in 5 pixels before
  the text's end. A member's row fills with a
  gradient in the palette's colour, `transparent` to 8% at 20% across, 8% to
  50%, then 20% at the right edge (30% hovered, 50% selected), with the plate's
  picture at the right end, the row's height tall, at 60% opacity (90%
  selected). Under the row's text the picture shows at 30% of that, fading to
  full 10 to 60 pixels after the text's end, where Discord masks the picture
  with `mask-image`; Yapfast draws the row's colour over it in the same
  gradient (`PlateRow` in `crates/yapfast-iced-kit/src/widgets/cosmetic.rs`).
  The account card's plate is a 10% to 40% gradient
  under the picture at 40% opacity, with no fade, filling the card and a pixel
  over its top and bottom. A row with a plate keeps 12 pixels free at its
  right, and an offline member's is faded with the rest of the row. The twelve
  palettes (`crimson`, `berry`, `sky`, `teal`, `forest`, `bubble_gum`,
  `violet`, `cobalt`, `clover`, `lemon`, `white`, `black`) have the colours
  of the client's own `darkBackground` and `lightBackground`, by the theme
  (`collectibles.rs`); a palette it
  doesn't know, such as `custom_palette`, shows the plate's picture without
  the gradient. Show nameplates in Appearance (on unless turned off, kept in
  `layout.json` as `nameplates`) hides every plate: none is fetched or drawn.

Both pictures are served by `https://cdn.discordapp.com/media/v1/collectibles-shop/{sku_id}/static`,
a PNG: 288 by 288 for a decoration, 448 by 84 or 672 by 126 for a plate. The
client asks for `/animated`, an APNG, or `/video`, a WebM, and Yapfast
asks for `/animated` (Discord's own client does on Linux and Safari), when
the [profile switches](#profile-switches) let them animate, as they do
unless turned off. A decoration plays on a message while the pointer is on
any message of its group, as in Discord's client (`ANIMATE_CHAT_AVATAR`,
keyed by the group and its author), and on the profile card, in the member
list, a DM's row and the account card while the pointer is on them.
Discord's client plays a card's whenever it's open. A nameplate plays while its row is pointed at, and the
account card's while the card is; a selected row's holds still, as playing
costs some 7% of a core for as long as it's selected. Everything holds still when Yapfast's window isn't focused
(`pictures::plays`), and a surface that stops being pointed at goes back to the
still picture. The animated picture is fetched the first time it's to play,
and decodes the frame showing: `Picture`'s frames come from the kept file one
at a time, as a GIF's do, and a decoder is let go a second after its last frame
shows, so nothing animating off screen keeps anything. The pictures are kept in
the picture cache with avatars. A decoration decodes at up to 160 pixels and a
plate at up to 448 by 84, where other pictures take 128, and the still ones stay
while the screen shows their person (`pictures_on_screen`).

What a member sets for one server alone, `avatar_decoration_data`,
`collectibles` and `display_name_styles` on a member object (member lists,
GUILD_MEMBER_UPDATE, messages' `member`), wins in that server, as in Discord's
client (`lw({userValue, guildValue})`); everywhere else their own show. A
member object that leaves a key out says nothing, and `null` takes the
server's off. `Names` keeps these beside the user's own, by server and user.

## Profile effects

A profile names the effect its person equips, `profile_effect: {id,
expires_at}`, in `user_profile` (or `guild_member_profile`, which wins in its
server). The effect itself is the shop's: Yapfast asks for it once the card
shows, `GET /collectibles-products/{sku}` with the account's own login, as
Discord's client does, and takes the first item with `effects`: its
`staticFrameSrc` (else `reducedMotionSrc`, else `thumbnailPreviewSrc`) and
`effects`, each layer with `src`, `randomizedSources` (one of which plays in
each layer in place of `src`, the same one in all), `loop`, `start`,
`duration` and `loopDelay` in milliseconds, `position` and `zIndex` (the
fields are camelCase, as the client reads them).

Discord's client plays an effect over the card for as long as its window has
the focus. Yapfast shows the still picture, and plays the layers only while
the pointer is on the card, starting them over each time, as a card's
decoration does: playing costs a fifth of a core on the software renderer. An
effect with no layer that loops stops at the end of its last layer and shows
the still picture again.

The layers are APNGs on the CDN, 450 by 880 pixels, scaled to the card; each
picture decodes at no more than `EFFECT_SIZE`, and a layer's is asked for when
it first plays. An effect's pictures are the size of the card, so they go as
soon as its card closes (`let_go_of_effect_pictures`) rather than waiting for
the trim. The backend keeps the last eight effects (`Event::ProfileEffect`);
each card's profile points to one by SKU. A layer plays as many times as its
APNG's `acTL` says, then holds its last frame, as a browser does, and stops
asking for frames; a file that says 0 plays for as long as its layer shows.

## Profile frames

A profile names the frame its person equips in its `collectibles`, the item
of type 3 (`profile_frame` in some answers), in `guild_member_profile` before
`user_profile`. The frame itself is the shop's: Yapfast asks for it with
`GET /collectibles-products/{sku}`, as for an effect, and takes the item with
`layers`, each `{id, type, order, anchor}` and a still at
`/media/v1/collectibles-shop/{sku}/{id}/static`; the client has no moving
version of these. `Discord::profile_frame` keeps each SKU's layers, a few
addresses, for as long as the session runs, so a frame seen once comes with
its card; the first time, `Event::ProfileFrame` brings it after the card.

The card draws the layers as Discord's stylesheet does, from 12px past each
side of a small card and 16px past a full one's: a `staple` once past the
end it's anchored to; a `rail` the card's height with its picture at its
anchor; a `border` repeated down the card. Frames are drawn 1312 wide, and a
staple keeps the same part over the card whatever its height, 412 at the top
and 212 at the foot, as Discord's frame maker lays them out, so a short one
hangs out less. The `back` layers go behind the card's contents and the
others over them. The full profile leaves out the staple at the foot, and
shows none in a window under 785 pixels tall, which leaves no room above
the card. The DM's panel and the editor's preview show none, and the panel
asks for none. Each layer decodes at up to 460 by 1600 (`FRAME_SIZE`), as wide
as a card draws it.

A banner whose hash starts with `a_` moves: the card shows its still PNG and
plays the GIF at the same address once it has come, while animations play
(`pictures::plays`), as a moving decoration does. With animations off in
Settings the GIF isn't asked for. Closing a card releases its frame, effects
and both still and moving banner pictures. A banner shared with the DM panel,
the account or the profile editor stays while that view needs it.

## Animated avatars

A Nitro avatar, a person's own or one they set for a server, has a hash
that starts with `a_`, and Discord serves it as a GIF beside the PNG at the
same address (`looks::moving_avatar`). The GIF plays where Discord's client
plays it: while the pointer is on it (a message's avatar while any message
of its group is pointed at, a member list's row, a DM's row, and the
profile card, the DM's panel and the full profile as their decoration does)
and while someone is speaking in a call, on their tile (the stage's and
popped-out ones) and in the call dock's list, while that shows. Discord's
client does so for its call tiles and its row of faces in a call, while the
window has the focus; the people under a voice channel (`VoiceUser`) and the
account panel stay still there, ringed, and so they do here.
Discord's client (module `45837` in build 676376) plays one while the
window has the focus and the pointer is on the avatar, or on its row or
group while `gifAutoPlay` is on and motion isn't reduced; its profile cards play it whenever they're open, its
member and DM rows while selected too, and it has no switch for avatars of
their own. Yapfast plays them as Messages' Play GIFs, emoji and stickers
says (`pictures::plays`), and Never holds them still; a card plays its
avatar only while pointed at, and a selected row's holds still, as
decorations do.

The GIF is asked for only while it's to play (`pictures_shown`), or in a call
once its owner first speaks, at 128 pixels as other avatars, and decodes the
frame showing; its player, which keeps the frames it made within the shared
32 MiB (`SHARED_FRAME_CACHE_BYTES`), goes with the first view that no longer plays
it (for pointer-hovered avatars) or when leaving the call (for call avatars,
which pause on their still with no redraws while silent so resuming speech
doesn't re-decode from disk). The GIF's file and first frame then go with the
next trim, as an avatar off screen does.

## Display name styles

A name can carry a style, `display_name_styles: {font_id, effect_id, colors}`,
on a user object or a member object (which wins in its server, as the
decorations do): a font, an effect and up to five colours. Yapfast draws it
where Discord's client does: a message's author, a member list's rows, a
one-to-one DM's row and the profile card's name. `looks::name_look`
(`crates/yapfast-iced/src/looks.rs`) makes the colours, as the client's
`lZ` does: lighter against a dark theme's background and darker against a light
one's, until they read, and against #333 for toon on either. A name with
its effect is painted whole as a picture (`paint::styled_name`), since iced's
text draws no gradients or strokes.

- **Fonts**, by `font_id`: 11 is the usual font, then Sakura 3, Jellybean 4,
  Modern 6, Medieval 7, 8Bit 8, Vampyre 10, Tempo 12, Monkey Bars 13,
  Mainframe 14, Headbang 15 and Journal 16, bundled in
  `assets/fonts/display-names`. See the [font attribution](../third-party/fonts.md)
  for each font's source and licence. A name in a script the font lacks shows in
  the usual font.
- **Effects**, by `effect_id`: solid 1, gradient 2 (the colours across the
  name from 10% to 90%), neon 3 (white letters edged in a lighter shade of
  the colour, with a halo), toon 4 (light bands edged in the dark shade),
  pop 5 (white letters edged in the darkest shade over a copy in the colour
  a little lower), glow 6 (a gradient, as Discord's client falls back to),
  prism 7 (the colours once round, back to the first) and gummy 8 (the
  letters in the colours in turn, spaces not counted; a name too long for
  its place is elided in the first colour). An effect this client doesn't know
  is drawn solid.
- **Colours** are made to read against the dark ground as the client does:
  lightened five percent of HSL lightness at a time, at most ten times,
  until they have a contrast of 3 with `#121214` (2.5 for gradient, glow and
  prism); the shades neon, toon and pop use are derived from the first with
  the client's HSL steps (`$0`).

In a server, a message's author and a member row show the style's font
alone, in the row's own colour, with none of its colours or effect, even
while pointed at (`in_server` in `looks::name_look`), so a busy channel
stays calm;
DMs, profile cards and the style's editor show all of it.

What still differs: names are drawn at rest, Discord's `STATIC` display type
and its default; the `ANIMATED` one (neon flicker, toon and pop bounce, prism
scroll and gummy squish, in the client's `_dfb989` keyframes) isn't drawn. Neon's halo is a stroke of the colour at 28% opacity,
where Discord blurs a `text-shadow`.
Toon's light bands are a guess at the gradient the client draws, whose
stops its stylesheet doesn't show.

## Profile switches

Settings → Appearance → Profiles has a switch for each cosmetic that
downloads or animates pictures, as `CONTRIBUTING.md` asks, and one for
name styles (`Cosmetics` in `application/cosmetics.rs`). They're kept in
`layout.json`, unset meaning the
default, and what's off is left out before anything is fetched: the core
asks for none of its pictures (`pictures_on_screen`), and the rows the
window draws carry no address for it, so the window asks for nothing either.

| Switch (`layout.json` key) | Off | Default |
| --- | --- | --- |
| Play profile effects (`profile_effects`) | No `/user-profile-effects` or `/collectibles-products/` request for a profile's effect (`DiscordCommand::Profile`'s `effect`), and none of its layers | On |
| Show avatar decorations (`decorations`) | No decoration on messages, member lists, DM rows, profile cards or the account | On |
| Show nameplates (`nameplates`) | No nameplate in member lists or on the account's card (`AppState::hide_nameplates`) | On |
| Animate decorations and nameplates (`moving_cosmetics`) | Their `/animated` APNG is never asked for (`animated_url` gives none), so only the still is fetched and decoded | On |
| Show name styles (`name_styles`) | Names in the UI's typeface and the theme's colour | On |
| Draw role colour gradients (`name_colours`) | One span a name in the role's first colour, instead of a span a letter redrawn with the name | On |
| Show server tags (`server_tags`) | No tag chip, and no badge picture | On |
| Show badges (`badges`) | No badge picture on a profile card, and no levels request for one | On |
| Show profile frames (`profile_frames`) | No `/collectibles-products/` request for a profile's frame (`DiscordCommand::Profile`'s `frame`), and none of its layers | On |
| Show profile backgrounds (`profile_backgrounds`) | No banner picture asked for, shown or kept going, and the top in the card's own colour rather than the accent or the avatar's | On |

Every switch starts on, so profiles look as in Discord's client. The
switches are there for the cheaper side: an effect's layers are APNGs up
to 450 by 880 decoded frame by frame, and an animated decoration or
nameplate decodes each frame it shows, CPU and memory for looks alone,
and with effects and animation off none of that is fetched or decoded.
Decorations, nameplates and tags are a still each, decoded once, and name
styles use bundled fonts. Turning a switch off takes what it covers off
what's shown at once; turning effects on shows a profile's effect the
next time the profile is fetched.

Role colour gradients, like name styles, fetch nothing; their switch is
over drawing: a gradient name is a text span for every letter, rebuilt
each time the row is drawn, member list and timeline alike, where one
colour is a single span. A client with every switch off asks Discord for
none of these pictures and draws none of them.

## Editing one's main profile

Edit Profile, in the account's menu bottom left, or Edit profile in My
account, opens Yapfast's version of the "Main Profile" tab of Discord's
Profiles settings (`application/profile_editor.rs`, the editor in
`crates/yapfast-iced/src/profile/editor/`, which it shares with the [server
profile's](#editing-ones-server-profile)). It reads the profile with `GET
/users/@me/profile` and edits the fields Discord's tab has:

- Display Name, up to 32 characters. Left empty, the username shows.
- Pronouns, up to 40.
- Avatar, with Change Avatar and, when there's one, Remove Avatar, which
  goes back to Discord's default avatar.
- Without Nitro, Banner Color: the colour the card's banner shows, as
  `#rrggbb` or one of nine swatches, "Default" for none. With Nitro,
  Profile Banner, with Change Banner and Remove Banner, in its place.
- Bio, Markdown up to 190 characters, with what's left counted under it.

With Nitro, it also edits the profile's theme and the display name's style,
and anyone may choose the server tag to wear.

The main profile's editor is laid out as Discord's: a column of what the
profile wears on the left, the profile as it will show in the middle, and
its Board, Activity and Wishlist tabs on the right, where the window is 880
wide or more. Its avatar is 120 across and its banner 152 tall. Both stay
in place while the details scroll beneath them. The details show a scrollbar
when they exceed the available height. A server
profile's banner stays 210. The column lists, in Discord's order, the
nameplate, the avatar and its decoration, the display name style, the theme
and banner, and the profile effect, each showing what's set: the decoration
and effect say they're on even when the [profile
switches](#profile-switches) keep their pictures from showing. Yapfast has no
windows to choose those collectibles, so their tiles open Discord's shop.
Hide Styles slides the column away. The Show Styles tab outside the card's
left edge slides it back. Reduced Motion switches the column instantly.

The name, the pronouns, the bio and the note are outlined while pointed at,
the name with a pencil at its end, and clicking one turns it into a field in
place; Enter, Escape or a click elsewhere on the card ends it. The note
opens the note's dialog, as on anyone's profile. Hovering the avatar or banner
darkens it under a pencil at the center of the avatar or the upper-right
corner of the banner. Clicking it opens the file chooser, or a menu
of Change and Remove when there's one to remove; without Nitro the banner
opens the colour under it. The status bubble beside the avatar opens the
custom status. Once something changed, Discord's bar shows at the card's
foot: "Careful — you have unsaved changes!", with Reset, which puts back what
Discord has, and Save Changes.

The theme's tile has a handle for each of its two colours, top and bottom,
each opening a colour picker of saturation, brightness and hue with the
colour's code; one colour alone is used for both. The display name style's
tile opens Discord's window for it: a font, an effect (Solid, Gradient, Neon,
Toon, Pop, Gummy or Prism) and its colours, from Discord's presets or one's
own, with the name on a profile card, a message and a member row, in light or
dark, and Surprise Me. The window draws each name as names are drawn
everywhere else (`looks::name_look`, `paint::styled_name`), and
offers Discord's eleven fonts, bundled in `assets/fonts`.
The usual font in
Discord's usual white is no style at all. The server tag's chip beside the
pronouns lists the servers this account is in that offer a tag, from their
`profile` in READY, searchable, and No Server Tag.

Discord's client checks the same Nitro as for server profiles: a banner, the
theme and the name style take `canUsePremiumProfileCustomization`, so
`premium_type` 2, and an animated avatar `canUseAnimatedAvatar`, so 1 or 2.
A GIF avatar without it says "An animated avatar takes Nitro." where the
client offers Nitro; the rest, the bio and the server tag included, is free.
The client's colour picker suggests colours from the avatar and has an
eyedropper; Yapfast's takes the hex or a point on the picker.

Save Changes sends what changed, in up to three requests, as the client
does:

1. `PATCH /users/@me` with `global_name`, `avatar` and the name style as
   `display_name_font_id`, `display_name_effect_id` and
   `display_name_colors`, each `null` for none. A cleared display name goes
   as `""`.
2. `PATCH /users/@me/profile` with `bio`, `pronouns`, `banner`,
   `accent_color`, an integer, or `null` for the default, and
   `theme_colors`, the two colours.
3. `PUT /users/@me/clan` with `identity_guild_id` and `identity_enabled`
   for the Server Tag: the server's id and `true`, or `null` and `false`
   for none. The client's own code has `primary_guild_id` for `PATCH
   /users/@me` too, but its editor doesn't save the tag that way.

Discord answers each with USER_UPDATE, which brings the new name and
avatar to the account panel, messages and member lists. A picture goes
as for server profiles: the same crop and size, as a data URI, or `null`
to remove it. The client never sends the bio, pronouns or banner to
`/users/@me`, though Discord's docs list them there.

Saving keeps the editor open, as Discord's does. Afterwards Yapfast asks for
the profile again, once, for the editor, and drops the profiles it kept of
this account. The main profile's answer also fills the account's card,
which draws the tag, name style and theme from it, so it shows what was
saved without a second request. What was written or chosen while the save
and that answer were on their way stays, as a change still to save; the rest takes what Discord now
has. A save that fails part way, its first request through and a later one
refused, shows Discord's refusal, asks for the profile in the same way and
keeps all that's written, so what Discord took is no longer a change and
what it refused still is. Save Changes waits until that answer comes.

The client's tab also edits Profile Widgets, an avatar decoration, a
nameplate, a profile effect, a frame and badges. Yapfast shows those but
doesn't change them. Changing the username, in My Account with the password,
is left for later.

### The editor's tabs

Board and Wishlist show what the account has on Discord, read only, as on
[the full profile](#the-full-profiles-tabs), the board's games named when
the editor reads the profile and the wishlist asked for when its tab first
opens, and again if that failed. The Board lays out its widgets as the full
profile does, and a cover without a picture shows the game's name. Under a
widget's title with games, the client's line says how many it holds:
"Choose 1 game" for Favorite Game, "Add up to 5 games" for Games in
Rotation and "Add up to 20 games" for the others (`u` in the client's
widget limits). Where Discord has its Add buttons, a line
says adding more from Yapfast is coming soon. Activity shows what the
account's own profile lists it doing.

## Changing one's username

Settings → My account shows the account's username with Edit, which opens
Discord's "Change your username" dialog: the new username, filled in with
the current one, and the current password, then Done. Before asking, the
username is checked as Discord's client checks it, in its order and words:
only letters, numbers, underscores and periods, no two periods together,
2 to 32 characters. Done sends both with `PATCH /users/@me`, as Discord's
client does, behind two-factor authentication when Discord asks for it;
what Discord refuses, a wrong password or a taken name, shows in the
dialog in Discord's words. The dialog closes once Discord takes the name,
and its `USER_UPDATE` renames the account everywhere, the switcher's row
too. When Discord's answer carries a new login token, it replaces the old
one as READY's does. Discord's live check of whether a name is free
(`POST /users/@me/pomelo-attempt`) and its rule that the account needs a
verified email or a phone number first are left for later; Discord
refuses such a change itself.

## Editing one's server profile

Edit server profile, in a server's menu, its header's dropdown and one's
own entry in its member list, opens Settings on Profiles, its Per-server
Profiles tab, with that server chosen (`application/profile_editor.rs`, the
same editor as the [main profile's](#editing-ones-main-profile)). Discord's
client offers it to everyone; it reads the profile with `GET
/users/@me/profile?guild_id=...` and edits:

- Server Nickname, up to 32 characters, with no pencil without Change
  Nickname or Manage Nicknames.
- Pronouns, up to 40.
- Avatar, with Change Avatar and Reset Avatar.
- Profile Banner, with Change Banner and Reset Banner.
- Bio, Markdown up to 190 characters, with what's left counted under it.

Settings' Profiles is Discord's own page: a Main Profile tab and a
Per-server Profiles tab, whose dropdown lists the servers this account is
in, each field under its heading (Display Name or Server Nickname, Pronouns,
Avatar, Banner, Profile Theme on the main profile, About Me), and the card
beside it as a preview, under it where the window is narrow. The bar that asks to save
sits over the page's foot once something changed; leaving the page by its
tabs, the server list, another section, Close or Escape while it shows
shakes it instead, as Discord's does, until Save Changes or Reset. What
Nitro takes shows locked, and its button opens Discord's offer. The main
profile's tab leaves the name style, server tag, profile effect and avatar
decoration to the card's Edit Profile, which is unchanged.

The preview shows the profile as the server will, the main profile's name,
pronouns, bio, avatar and banner standing in for each field left empty,
as Discord merges them: an empty text and a missing picture both go by
the main profile. Reset shows in a picture's menu only when the server
has a picture of its own, as it stands or newly chosen. On the page, Change
Avatar and Change Banner are buttons, and Reset Avatar and Reset Banner sit
beside them in the same way.

The nickname and pronouns are free. The avatar, banner and bio take
Discord's full Nitro: the client checks `canUsePremiumProfileCustomization`,
a feature of the Nitro SKU alone, so `premium_type` 2 and not Basic (3) or
Classic (1). Without it Discord still shows them, greyed, under an offer:
"Make unique profiles for each server", "Customize your profile for every
server, from avatar decorations to bios. Only with Nitro.", and "Unlock
with Nitro", or "Upgrade Nitro" with a lesser Nitro, which opens
`https://discord.com/nitro`. Yapfast shows the offer under the name, and
a lock in place of the pencil on each of them.

Change Avatar and Change Banner use the file chooser attachments use. Yapfast
reads the picture off the UI thread, as Discord's cropper sends it: the
middle square of an avatar, at most 1024 pixels, and the middle 17 by 6 of
a banner, at most 2400 by 848, from a PNG, JPG, GIF or WebP under 10 MB.
It keeps only that file, a PNG where the picture has transparency and
otherwise a JPEG, and a preview at the size the card gets everyone's
pictures in, 128 pixels square and 600 by 212; an
animated GIF goes as it is, so it stays animated. The full decoded picture
is dropped at once, and closing the editor drops the rest. Previews any
larger stay held by the renderer after the editor closes.

Save Changes sends what changed, as the client does, in up to two
requests, each only with fields to send:

1. `PATCH /guilds/{id}/members/@me` with `nick` and `avatar`. Discord
   answers with the member and sends GUILD_MEMBER_UPDATE, which Yapfast's
   names already take in, so the nickname and server avatar show in the
   member list and on messages.
2. `PATCH /guilds/{id}/profile/@me` with `banner`, `bio` and `pronouns`.
   No gateway event follows; the client reads its answer.

A picture goes as a data URI, `data:image/png;base64,...`, or `null` to go
back to the main profile's; a cleared text goes as `""`. Discord's docs
say the member endpoint also takes `bio`, `banner` and `pronouns`, but the
client never sends them there.

Discord's editor also has a profile theme, an avatar decoration, display
name styles, a nameplate, a profile effect and a frame, all Nitro and most
bought from its shop. Yapfast leaves them out of the server profile's
editor; it [shows](#avatar-decorations-and-nameplates) what people equip.
Saving keeps it open and reads the profile back, as for the main profile.

A member's server profile shows wherever Yapfast shows them in that server:
their server avatar in the member list and on their messages, from their
member object, and their server banner, bio and pronouns on their profile
card, from `GET /users/{id}/profile?guild_id=...`, whose
`guild_member_profile` wins over their own where it isn't empty. Yapfast
keeps a fetched profile for five minutes, but fetches it again once
GUILD_MEMBER_UPDATE changes their nickname or server avatar, and after
this account saves its own.

`scripts/ui-session do 'pick avatar PATH'` chooses a picture in the editor,
as its file chooser would.

## Rich Presence

Games and tools on Linux and Windows tell Discord what they're doing through
its local RPC socket or named pipe, which the discord-rpc library and
Discord's game SDK use. While the account shares its game
([game detection](#game-detection)), Yapfast
serves that IPC endpoint itself, so no bridge such as arRPC needs to run. The
macOS socket isn't served yet.

On Windows, Yapfast serves the first free `\\.\pipe\discord-ipc-0` to
`\\.\pipe\discord-ipc-9` in byte mode and rejects remote clients. It reserves
the pipe name before accepting clients, so it never adds an instance to
another program's pipe. Each connection has its own instance, and Windows
releases the pipe when its last handle closes. Music players such as Liner
can publish their current track as a Listening activity through this pipe.
Apps such as DAWPresence that parse one response per pipe read receive the
frame header and JSON payload together in a single write.

On Linux, the socket is the first free `discord-ipc-0` to `discord-ipc-9` in
`XDG_RUNTIME_DIR`, or else in `TMPDIR`, `TMP`, `TEMP` or `/tmp`. A socket
another program serves, such as Discord's own app, stays that program's, and
a game that only tries `discord-ipc-0` talks to it instead. A socket left by
an ended program of the same user is taken over. The socket has mode `0600`
and takes only that user's programs. `YAPFAST_DISCORD_RPC=0` turns RPC off
on both platforms. On Linux, `YAPFAST_DISCORD_RPC_DIR` puts it in another
directory, for Wine or a sandboxed game that can't see the runtime directory;
Yapfast doesn't change sandbox permissions or set up Wine's bridge.

In the [logs](../building.md#logs), `Discord RPC listening` gives the exact
socket or pipe Yapfast claimed. If it cannot bind, `Discord RPC could not bind`
gives the directory and the reason, including why each attempted slot was
skipped when none could be claimed. If Yapfast is listening on a numbered slot
other than zero, apps that only try slot zero may be talking to another client.

Yapfast accepts RPC version 1 as a number or as the string `"1"` used by
Seanime. It answers the handshake with READY, PING with PONG, and CLOSE and
SET_ACTIVITY, where `activity: null` clears the activity; other commands get
an error. As Discord's desktop client does when a game connects, it asks
`GET /oauth2/applications/{id}/rpc` for the application's name, and the
first time the game names an image, `GET /oauth2/applications/{id}/assets`
for its images' ids. Images given by https address go to
`POST /applications/{id}/external-assets` and show through the media proxy
as `mp:` assets; each client's cache holds up to 32 addresses. As in Discord's
client, an unknown image key or failed image lookup omits that image but keeps
its hover text. The activity still publishes with its details, timestamps and any resolved image.
When the cache fills,
older images are dropped while keeping both pictures the current activity
uses. Timestamps in
seconds become the gateway's milliseconds, and buttons become labels with
their addresses in the activity's `metadata`. Playing, Listening, Watching
and Competing activities show. As in Discord's client, the activity's
`name` shows in place of the registered name when the game sends one, and a
name that is empty or longer than 128 characters is refused; the application
id always comes from the handshake. Yapfast copies only the fields it knows,
so a game can't replace the custom status or claim another application.

The game that set its activity last shows. When it clears it or
disconnects, the one before shows again, and once none is left, the game
detection found. The activity lasts through reconnecting to the gateway and
is never saved. Presence updates keep to Discord's limit, as every other
presence change does.

Yapfast publishes validated activity with any cached images and replies to the
app immediately. It adds newly resolved images to the current activity without
changing which app has priority. A newer valid update, a clear, or a disconnect
cancels the older lookup. Closing an application restores the previous RPC
activity without waiting for HTTP or the game detector's next scan.
Completed clients are removed before queued
updates are applied. If no RPC activity remains, the process detector verifies
its fallback immediately, and what shows stays until that scan replaces
it. A closed application needs no second periodic scan before another running
application takes its place. The local Playing label is reserved for
activities of type Playing. Local cards follow these changes with the snapshot publisher's
100 ms batching. Sending the update to other users still
obeys the Gateway limit of five presence updates per 20 seconds.

## Connected Apps

Settings → Connected Apps lists what Discord's own settings list there, under
Games & Apps. Opening it asks `GET /users/@me/connections` and `GET
/oauth2/tokens` together (`Discord::connected_apps`,
`connected_apps.rs`), and again whenever USER_CONNECTIONS_UPDATE says the
links changed while it's open (the snapshot's `connections_changed`).

**Connections.** "Add a new connection" shows the services Discord's client
offers, in its order with those already linked last. Each tile shows the
service's icon on its brand colour and names it under the pointer. Like the
client, it leaves out Battle.net, Riot Games and League of Legends, which
now link through their apps, and Domain, which the client links in a dialog
of its own. A click asks `GET /connections/{type}/authorize`
and opens the sign-in page it answers in the browser, where Discord's site
finishes the link; the page says so until the account shows up. Linking
needs the browser signed in to Discord. Each linked account, contact sync
left out, is a card with its name, a check if verified, and its service
with the same icon. Services without an icon show their initials.
"Display on profile" sets `visibility`, and "Display {service} as your
status", for Spotify, Xbox, PlayStation and Crunchyroll as in the client,
`show_activity`, each with
`PATCH /users/@me/connections/{type}/{id}`. The switch moves as it's
clicked, and if Discord refuses, the list loads again to show what it has.
`visibility` goes as a boolean, as the client sends it. The ×
asks "Unlink {service}" first, as the client does, then unlinks with
`DELETE` on the same path. A link Discord no longer
trusts (`revoked`) says to link it again.

**Authorized Apps.** Each app, the latest authorized first, shows its icon,
name and the day it was authorized, which Discord's client reads from the
authorization's id. A search keeps those whose names hold it. The ⋯ opens
it: its description, its terms and privacy links, and what it may do, in the
words of Discord's authorization page (`oauth::scope_wants`), then
Deauthorize, which asks to be sure as the client does, then sends
`DELETE /oauth2/tokens/{id}`.

## Listening to Spotify

Spotify's apps and libraries don't tell Discord what they play; Discord's
client follows the player itself, so it shows for any player on the account,
librespot clients among them. Yapfast does the same, so no other Discord app
needs to run. `spotify.rs` holds it.

For each Spotify link in READY's `connected_accounts` with `show_activity` on,
the setting Discord calls "Display Spotify as your status", Yapfast uses the
link's `access_token`, or else asks
`GET /users/@me/connections/spotify/{id}/access-token`. With no such link it
does nothing. It asks `GET https://api.spotify.com/v1/me/player`, then opens
`wss://dealer.spotify.com/?access_token=...`, pings it every 30 seconds, and
answers the first message, `hm://pusher/v1/connections/{id}`, with
`PUT /v1/me/notifications/player?connection_id={id}`. After that
`PLAYER_STATE_CHANGED` says what plays, and `DEVICE_STATE_CHANGED` asks the
player again, at most every 3 seconds. With more than one link, the first that
plays shows.

As Discord's client does, Yapfast renews a token only when Spotify answers 401,
and reconnects with a wait that grows from half a second to a minute. It asks
for the player before each connection, which is what finds a token expired,
and replaces a socket that hears nothing for three pings. A link Discord
refuses a token for, code 40012 for one revoked, is left until
`USER_CONNECTIONS_UPDATE` changes the list, which comes from
`GET /users/@me/connections`. Tokens stay in memory. Neither they nor the
socket's address reach a log; a socket that fails logs why, such as a TLS
error. The socket trusts the certificates the system trusts, as HTTPS and
Discord's sockets do (`websocket.rs`). The tests' fake dealer speaks `ws://`,
so the ignored `reaches_spotifys_real_dealer` test opens the real one with no
token and expects its 401.

The activity is what Discord's client sends, type 2 and named "Spotify":

- `details`, the song; `state`, up to five artists joined with `; `. Each
  text is cut past 128 characters, the most Discord takes.
- `assets`, `spotify:{cover}` and the album's name; `timestamps`, its start
  and end; `party.id`, `spotify:{user id}`.
- `sync_id`, `flags` 48 (play and sync) and `metadata` with `album_id`,
  `artist_ids`, `type`, `button_urls` and the album as `context_uri`. A local
  file has none of these.

It clears when the player pauses or stops, on an advert, in a private
session, and 5 seconds past the song's end with no word. A status of
invisible sends none. It joins the presence after the custom status and the
game, whatever `show_current_game` says, as that setting covers games.

Like Discord's client, it is hidden while the person is idle: 10 minutes
without input in Yapfast's window (Discord's IdleStore), whatever the status
shows. Every linked Spotify is followed, as Discord's client keeps a socket
per link, and only a link with `show_activity` on is shared.

Where it differs from Discord's client: idle is judged from input in Yapfast's
window, not the whole computer's; a Spotify private session shares nothing,
where Discord's client doesn't look for one; and a playlist isn't given as
`context_uri`, since telling a public one from a private one takes a request
for each.

## Listening along

Discord's Listen Along, on a friend's Spotify card and their full profile:
their song plays here from where they are in it and follows them until they
stop, this player stops, or the person stops it. `listen_along.rs` holds the
follower; the window's buttons and the party panel above the account's card
are Discord's own design, from its web client (SpotifyStore, module 655116
of the bundle read on 2026-12-01).

A card offers it when the activity has a `sync_id`, a `party.id` of
`spotify:…` and the SYNC flag (16) in `flags`, which Discord's client sends
for any song that isn't a local file. Discord's popout has a wide Play on
Spotify with Spotify's mark and an icon button with a person and a play
badge; its full profile has the two in words. Both always show, and go faint
and unclickable with Discord's tooltip when they can't be used (its hooks,
module 353411, and tooltips, 341335): Listen Along when Spotify is not
detected (no active device), when following that person already or in their
party already ("You're already along for this ride."), else its tooltip is
"Listen along with {name}"; Play on Spotify when Spotify is not detected or
this account plays that song already ("You're already playing this."). With
no Spotify linked, Play reads "Connect Spotify", which Discord opens its
connections for; Yapfast has no connections page, so it does nothing.

A click goes as Discord's does (module 533207 and SpotifyUtils 981616): with
no active Spotify device nothing happens (Discord's "Spotify is not
detected"; the device comes from `GET /v1/me/player/devices` when the dealer
socket opens and when devices change, and from each player state); then
Discord's Premium check, `product` from `GET /v1/me` (a link once found
Premium isn't asked again), which a free account fails with Discord's dialog,
"Record Scratch" / "Sorry pal, looks like you aren't a Spotify Premium
member! …" with Cancel and Upgrade Spotify (Spotify's Premium page); then the
play, `PUT /v1/me/player/play?device_id=…` with `{ "uris":
["spotify:track:…"], "position_ms" }`, and `PUT /v1/me/player/repeat?state=off`
unless the player already plays with repeat off. What Spotify answers the play
is only logged, as Discord's client leaves it. Play on Spotify plays the song
from its start on the active device the same way (and stops listening along
first), with no Premium check, as Discord's does.

The rules after that are Discord's client's: the song plays from `max(0, now
- timestamps.start)`; it plays again when the host's `sync_id` or start
changes; their party moving is kept; the host's Spotify activity gone for 5
minutes (counted from the last presence without it) ends it; a player state
of this account's that is paused part way, has no device or plays another
song, with no better one within 5 seconds, ends it; ending pauses this player
when it plays the host's song. While following, this account's own Spotify
activity carries the host's `party.id` in place of `spotify:{me}`, which is
how the host's party counts its listeners: the panel above the account's card
shows "Listening Along" with the party's faces and a stop for the follower,
and "N Listeners" for the host, as Discord's does, from the presences Yapfast
keeps (friends, the open room's members, the profiles on screen).

Discord's auto-pause is here too (`autopause.rs`): talking in a call on this
client for 30 seconds while this account's Spotify plays (a break of more than
100 ms starts the count over) pauses Spotify through the Web API, and the
notice says "Spotify playback paused while transmitting audio." (a card in
the window's corner, which its X closes). Nothing resumes it. Discord also pauses it every 30 seconds while a Go Live shares the
Spotify window with its sound; Yapfast can't tell which app a shared window
is, so that half isn't built.

## Game detection

Settings → Game activity → Share the game you play is the account's own
`show_current_game` setting, which Discord's apps change too. Yapfast reads
it from READY and settings updates and writes it with
`PATCH /users/@me/settings-proto/1`, keeping the status and custom status
[as their changes do](messages.md); it's on unless the account turned it
off, and a newly linked account shares nothing until READY says. While it's
off, nothing scans processes, downloads the game list or serves the RPC
socket.

Every 15 seconds (half a second against the test server, for tests) a
blocking task lists this user's processes with
`sysinfo`, built with only its `system` feature: each one's executable, start
time and user, and the command line only for Wine processes and the few
rules that need arguments. It never reads CPU, memory, environments or
threads, and drops the process list after each scan. A process seen before and unchanged
isn't matched again. Wine and Proton processes match by the Windows program
in their command line, and runtime helpers, crash reporters and anti-cheat
services don't count. Automatic detection also skips Wallpaper Engine's
executables and processes running from its `wallpaper_engine` folder.
The game started last shows: it stays while it runs, and a game launched
after it replaces it on the next scan, even while the first one runs on in
the background. One that ended clears after two scans without it, up to 30 s. Only the
game's name, its application id and when it started go to Discord.

Rich Presence comes first, then the custom games, Discord's list and Steam.
A custom game is an executable and the name to show after Playing: a file
name matches the executable in any folder, a full path only there, and
Windows and Wine paths ignore case. Custom games are this device's, kept in
`layout.json`, and a change rescans at once.

Settings → Game activity → Never show as a game lists the programs this
device never shows as the game played, for a program that Discord's list or
Steam takes for a game and isn't one (`blocked_games` in `layout.json`, handed
over with `discord::set_blocked_games`, and like the custom games a change
rescans at once). An entry is an executable, a file name or a full path
matched as a custom game's is, or the name that would show after Playing,
whatever its case. It applies to what was matched, custom games included,
whichever list matched it. It doesn't reach Rich Presence, which a program
sends for itself.

Each entry has a switch: on, it's hidden; off, it's allowed to show as a game
again, and stays listed to be hidden with one press. `layout.json` keeps each
as `{"name": "...", "on": true}` (`BlockedGame`). Detection is handed only the
names that are on (`Prefs::apply_blocked_games`), so turning one off or on
rescans at once, as adding or removing one does, and one that's off isn't left
out of the detected games below. Adding a name that's listed and off, from
that menu or the field, turns it on.

"Choose from detected games" there opens a menu of the games the last scan
took the running programs for, each by the name that would show after
Playing, once each and in alphabetical order, at most 50
(`Detector::detected`, kept after each scan in `custom_games::set_detected`
and read with `discord::detected_games`). Choosing one adds that name to the
list, so nothing is typed or copied. A program the list already leaves out
isn't taken for a game, so it isn't in the menu. The menu is empty, and the
button off, while nothing scans: when sharing the game is off or no account
is linked.

Discord's list comes from
`https://cdn.discordapp.com/detectables/games-v1.json`, about 4 MB, as
Discord's desktop client fetches it. Yapfast keeps this platform's executables
and the Steam ids in `discord-games.json` beside the account cache, which
accounts share, and the CDN's ETag in `discord-games.etag`. It asks again a day
later with the ETag, so an unchanged list costs a 304; a failed download keeps
the old list and tries again an hour later. Memory holds only a hash of each
executable's file name. A process whose name has one has the file read again
for that name's rules, once per scan for all such processes, and the rules are
kept for the next scans. On Windows, lookups use a temporary disk copy so the
shared cache can be replaced while game detection is running.

Discord's list names many games only by their Windows executable. Steam's
`libraryfolders.vdf` and `appmanifest_*.acf` fill in: a process under a
game's install folder is that game, under Discord's identity when the list
has its Steam id and else under the manifest's name. Proton, the Steam Linux
Runtime and any other install with a `toolmanifest.vdf` don't count, nor do
the Steamworks redistributables. The manifests are read at most once a
minute, from Steam's usual folders, its Flatpak's and the libraries they
name, and the list again only when the games installed change; no game's
files are walked. A sandbox that hides the host's processes from Yapfast
hides their games too.

These take effect at startup:

- `YAPFAST_DISCORD_GAME_DETECTION=0` turns off scanning and the list's
  download. Rich Presence stays, under `YAPFAST_DISCORD_RPC`.
- `YAPFAST_DISCORD_GAMES_CACHE=/path/games.json` keeps the list there.
- `YAPFAST_DISCORD_GAMES_FILE=/path/rules.json` uses that list instead of
  Discord's. Steam still matches; point `YAPFAST_STEAM_DIR` at an empty
  folder too to match only the list.
- `YAPFAST_STEAM_DIR=/path/to/Steam` reads Steam's manifests from there.

A list of your own takes Discord's shape. Use `win32` for a Wine game and
`darwin` on macOS, leave out `id` for a game Discord doesn't know, and give
`arguments` to tell apart games one runtime starts:

```json
[
  {
    "id": "123456789012345678",
    "name": "My Game",
    "executables": [{ "os": "linux", "name": "my-game", "is_launcher": false }]
  }
]
```

`shows_status_and_games` in `crates/yapfast-discord/tests/fake_server/account.rs` gives
the socket, the list and its cache private paths, and plays a handshake,
activities, images, clearing, several clients, the share setting and a detected
process through to the fake gateway. Other runs against the fake leave Rich
Presence and detection off unless those paths are set, so they never take the
desktop's socket.

`yapfast-game-detection-probe` measures the detector alone, without Discord,
and prints counts, times and heap, never process names or paths:

```sh
nix develop path:./nix --command cargo build --profile measure -p yapfast-discord --bin yapfast-game-detection-probe
target/measure/yapfast-game-detection-probe /path/to/discord-games.json 30
```

## Role icons

A role with an icon (`icon` on the role, from GUILD_CREATE and GUILD_ROLE_*)
shows it 20px beside its group's name in the member list, and the highest role
with an icon shows 16px before a member's tag in the list. The picture is
`/role-icons/{role}/{hash}.png?size=64`. Only a server with the `ROLE_ICONS`
feature, or at boost level 2 or 3, shows them: Discord keeps a role's icon when
a server loses its boosts, and its client stops drawing it, so Yapfast does too.
GUILD_UPDATE brings the change. Unicode-emoji role icons and the icon beside a
message author aren't drawn.
