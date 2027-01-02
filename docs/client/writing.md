# Writing

## Writing

Enabled composer icons and the reply mention toggle fade their background
in and out on hover and brighten it on press. They follow the theme's hover
and press settings without moving the hit area. Reduce motion makes the
change immediate. Custom keycaps keep their own travel.

The main reply bar opens from half height and reserves less space over
140 ms when dismissed. Its controls disappear immediately on dismissal.
Switching rooms or reducing motion sets the final height at once.

The composer (`composer.rs`) shows, in a message
request's place, its Accept and Ignore; over the field, the reply's bar
with "@ On" or "@ Off" (whether the reply mentions its author) and its
cancel; in a channel this account may not write in, Discord's one bar
saying so; on the strip over it, why it can't send (timed out until a
time in the clock Settings chose, Discord disconnected) when it can't,
and in a build with Matrix why a Matrix room can't be written in (this
device not verified, or the room unencrypted and so read only). When
Discord stops reconnecting, a banner over the conversation or Friends
explains why. It offers "Link again" if Discord rejected the login.
The field writes the core's
draft for the open room, which
also tells the room this account is typing; its outline lightens while
it has the keys. Enter sends, Shift+Enter breaks the line, Up in an
empty composer edits the last message of one's own, Ctrl+E opens the
emoji picker, Ctrl+G the GIFs. In a field built on `field.rs` (the
composer, the edit, a thread's and a post's, the searches) a click with
Shift held extends the selection, text selected with the pointer becomes
the desktop's primary selection, and a middle click pastes it at the
pointer, taking no autoscroll; the field that took the keys last, by any
button, holds them alone.

When replying to a message with an attached image, the reply bar shows
an image icon in place of the reply arrow and keeps any caption.

The eye button (Preview formatting) by a composer shows its draft above
it, laid out as the timeline will show the message, by Discord's rules
(`composer::draft_preview`); it follows the typing and closes when the
draft empties. Enter sends the text as typed.

By default, a draft over Discord's limit stays in the composer with an
error. Turn on **Settings → Messages → Sending → Split long Discord messages**
to send it as consecutive messages in channels, threads and DMs, up to
2,000 characters per part or 4,000 with full Nitro. Yapfast prefers
paragraph, line and word boundaries and closes and
reopens fenced code blocks when a cut falls inside one. Replies and files go
with the first part. If a part fails, retry it to continue sending or discard
it to drop the remaining parts. The composer’s 16 KB limit still applies.

Typing with no field focused takes the text reported by the keyboard layout
into the composer. A dead key waits for the next key to produce text.

Files go with the next message (`uploads.rs`) from the system's file
dialog (the + where nothing else can start, or the + menu's "Upload a
File", whose Create Thread shows greyed until threads come; its Create
Poll opens Create a Poll, see [dialogs](dialogs.md)), from Ctrl+V in the
channel's composer, the thread beside's, the New Thread form's or a new
forum post's message (files
copied in a file manager, or a picture, which
the root crate's `paste.rs` reads and saves as `image.<extension>` in a
folder removed as Yapfast closes; text otherwise; files are looked for
even with ten waiting, so the core says why they can't go, and not where
files never go, the preview or a channel not to write in, which take the
text), or dropped on the
window (winit's drops on X11 and Windows, Iced's clipboard device on
Wayland, where winit takes none). Files over the thread
beside below its head go to the thread instead, and over the New Thread
form to its first message (`uploads.rs`'s `over_aside` and
`drop_place`): on Wayland the desktop says where the drag is; on X11 and
Windows, where winit says nothing of where, the root crate's
`drop::Pointer` asks the platform where the pointer is (`Desktop::pointer`,
made once as files come over the window) every 40 ms while they hover
and as they're let go. A drag
shows Discord's card, "Upload to #general", and a drop that can't go whole
says why until Got It. They wait over the text as
tiles: a picture's preview (made off the window's thread at 240 px and
let go with its file) or a file's icon, either under the SPOILER cover
once marked, the name and size, the spoiler button where the room has
spoilers, and the X.

A message of one's own is edited in its row (`edit.rs`), tinted with
Discord's edit tint: the text becomes a field of its own there, with the
emoji button beside it and "escape to cancel • enter to save" under it,
both links. The room's draft and a reply being written stay as they
were. Starting an edit gives the field the keys and scrolls the row into
view. Message fields grow with their text up to half the available window
height. When text overflows, a scrollbar inside the field shows its position,
and the thumb, wheel or touchpad can scroll it. A wheel notch scrolls the
field over several frames, and small touchpad movements accumulate. The
field keeps vertical wheel input at its ends. Dragging a selection past the top or bottom edge
scrolls faster the farther the pointer moves, while extending the selection.
Enter saves (the core asks whether to delete a message emptied), and Escape cancels.

Over the field typed in last (`suggest.rs`), `@` suggests people and roles
and `#` suggests channels. Typing any part of a name or username works,
regardless of case. Within each group, matches at the start of a name,
username or later word come first. For example, `@bo` finds Bob and
Status Bot before Rainbow. A `:name` word of two letters or more suggests
the emoji whose names hold it, a server's own first
(`yapfast_core::emoji`). Up and Down
light one, Tab, Enter or a click takes it, Escape closes them until the
word is left.

Apps' commands (`commands.rs`):
`/` in a Discord channel opens the list of the commands that fit it over
the composer (or says they're coming, or that none match), each with its
app's icon and name, eight rows in view and the rest a wheel away (only
the rows near the view are built; Up and Down scroll it to keep the lit
one in view); one taken, or its whole name and a space typed, shows
its options as pills over the text, which writes the focused one, and the
list offers that option's values. Tab and Shift+Tab move between the
pills, a click takes one (a file's opens the file dialog), Enter runs the
command (or asks for a file option's file), Escape closes the list and
then the command (at once where no list shows, emptying the composer),
and Backspace in the empty first option puts the
command's name back. What they show and do is the core's
(`application/slash.rs`): the draft carries the query and each option's
text, and `Action::Send` runs the command.

The expression picker (`picker/`): in a Discord
room the composer's GIF, sticker and emoji buttons open one panel of three
tabs over them (498 by 486; its left edge drags it wider, up to 8 px
right of the server rail or the window's edge, its grids following, the
width kept in `layout.json` as `picker_width`, and a double click puts it
back); elsewhere, and for the edit or a reaction,
the emoji alone at the reaction popup's size (408 by 432). The emoji tab
lists the Discord account's Favorites, its Frequently Used (for a
reaction, the emoji it reacts with most), each server's custom emoji
(those this account may not use here greyed with a lock), then Unicode's
categories (Symbols ending as Discord's does with the 26 lone letters,
`:regional_indicator_z:` to `:regional_indicator_a:`); the rail jumps
between them, a search lists the matches, the foot names the emoji
pointed at (or the rail's section, by its mark and name), and each
emoji's star keeps it among the
favourites as Discord's settings do. A click puts the emoji in and closes
the picker; Shift and a click puts it in and keeps the picker open, as in
Discord's client, for the composer, the edit and a reaction (a status or a
poll answer takes one, so it closes). The GIFs tab is Discord's over Klipy:
a home of Favorites, Trending GIFs and the trending terms, a search a
quarter second after typing pauses, suggested terms under a search that
found few, the GIFs in a masonry of columns about 200 px wide; a click
sends one, Shift and a click puts it in the composer, its star ("Add to
Favorites", "Remove from Favorites") keeps it, Back goes home,
Escape goes home and then closes, and Ctrl+G closes: the one-line search
passes Ctrl+G on, and the window's keys hand it to `picker::gifs_key`
first. In Trending the search stays under the title, out of sight, so
typing still searches, and a search, which changes the header, asks for
the keys to stay in its field. The stickers tab lists Favorites,
Frequently Used, every server's own (the open server's first) and
Discord's packs in 96 px tiles; the foot names the sticker pointed at, or
the collection on the rail. A click anywhere in the picker leaves the keys
with its search (a press nothing in it takes comes to the frame as
`Event::Pressed`), so typing goes on searching. The tabs share
`picker::kit`; each holds
its layout while it shows and lets go of it, and of the pictures it made,
when another shows or the picker closes, and the GIFs' and stickers'
pictures are asked of the core only for the tiles in sight. Their preview
loads run four at a time, shared by both tabs. Scrolling past a tile or closing the picker cancels
its waiting work, including a favourite waiting for a thumbnail encoder.
Downloads already started may finish, and obsolete results are discarded.
The core keeps the custom emoji pictures. As the grid scrolls into other
rows (`emoji_reach`), those within three screens ahead of the scroll and
one behind it are asked for with
`Action::LoadPicturesFirst`, those in sight first, and the rest let go of
with `Action::KeepEmojiPictures`, which the root sends with every
picture the rest of the window shows (`Request::KeepEmoji`,
`App::pictures_shown`), so a status's or a profile's emoji stays, and
the one just picked for a status being written or a poll's answer;
those already asked for aren't asked for again. An animated custom emoji
plays in its grid cell, greyed or not, from the tab's own players, which
go with the cells that scroll out of the built rows and with the tab; the
rail and the foot show its still. Leaving
the tab lets go of them all the same way (the window going, with
`Action::UnloadEmojiPictures`, as no settle follows), and opening it starts
`Action::CacheEmojiPictures`.

Over the composer is a 16 px strip of the chat's own ground (`typing.rs`),
laid out as Discord's in a text channel, whose 24 px strip fills the 24 px
between the last message and the box; here the list's 8 px tail is part
of those 24 px. The list ends above the strip, so
nothing in it ever lies over a message, and it is there whether anyone
types or not, so nothing moves as its line comes and goes. On its left is
who else is typing, or why this account can't send when it can't. The
typing line has three dots under the avatars, 24 px from the chat's edge,
that pulse in turn as Discord's do (each from 80% and a third of the text
colour to full and back in the first half of its 1.2 s), drawn in their
own widget at twenty frames a second while they show, and still with
Reduce Motion; then, where the
messages' text starts, the core's `typing_line` in 12 px, the names
semibold in the text colour and the rest medium in the secondary one:
"**Sam** is typing...", "**Sam** and **Riley** are typing...", "**A**,
**B** and **C** are typing...", then "**Several people** are typing...".
One to three names too long for the strip give "**Multiple people** are
typing..." (`typing_line_short`). While nobody types there are no dots
and no frames are asked for; while moving pictures don't play
(`pictures::plays`) the dots stand full and still. The same dots, smaller
and white, stand in a DM row's status dot while someone else types there
(`typing::badge`; see [navigation](navigation.md)).

On the strip's right, wherever the channel has a slowmode
(`ChatRoom::slowmode`), Discord's note by a stopwatch: "Slowmode Immune"
for an account that may bypass it (`ChatRoom::slowed` is false), the wait
left as "0:42" after a message of its own, else "Slowmode is enabled.",
with "Slowmode is enabled. Members can send one message every 30
seconds." in its tooltip. The wait is the client's guess, as Discord's:
the slowmode plus 100 ms from when a message or sticker of its own went
(`AppState::slowmode_until`). A message or sticker sent during it isn't
sent: the draft stays, and the note turns red for a second
(`AppState::slowmode_held`). While the wait counts down the window ticks
each second.

Under a message of one's own that didn't go: "Uploading... N%" with a
bar while its files upload to Discord and "Processing..." once they are
up ("Sending..." with Cancel on Matrix), "Not sent yet" while the
connection is down, "Not sent" with Retry; under an answer only this
account sees, "Only you can see this · Dismiss message".

Rows are built only near the view at heights worked out ahead; once built,
`Rows` measures them and the rows keep their real heights. While earlier
messages are read, the message at the view's top stays where it is as
rows change height, new messages come, or the oldest go; sending goes
back to the newest message.

## Apps' forms and commands

An app's form (`bot_modal.rs`) shows over
the dimmed window: its title, then its parts in order (Markdown to read,
a line or a paragraph to write, a select menu with its dropdown, radio
buttons, checkboxes, a checkbox of its own, files to upload with Choose
files and each file's Remove, or a note for a part Yapfast can't fill),
why it failed, and Cancel and Submit ("Submitting…" while Discord
answers). Escape, Cancel or a click outside closes it. What it holds is
the core's; the window keeps only the paragraphs' editors and the text to
read laid out, and lets go of them as it closes.

A message's menu has Apps after Pin message where the room's apps have
message commands: a submenu of them by name with their app's under it,
the chosen one run on the message. The menu asks for the room's command
index as it opens, and is built again with its Apps once the index comes.
