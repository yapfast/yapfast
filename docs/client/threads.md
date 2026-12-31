# Forums and threads

## Forums

A Discord forum shows in place of a channel's messages and composer
(`forum.rs`): a search of its posts'
titles in the header's search box (`search::search_field`, its Clear
showing the posts again) and New Post, then its posts as cards (tags, title with NEW, who
wrote the first message and how it starts, the top reaction or the
forum's own, replies, how long ago, the first picture), the active ones
first and older ones a page at a time as the list nears its end. Cards for
read and archived posts show the title, author and preview in muted text.
A click opens a post beside the forum, Shift and a click in its place. A right
click on a list or gallery card opens the post's menu at the pointer. Mark as
read (disabled when read), Add to Favorites or Remove from Favorites, Copy link,
Mute post and Notification settings for followed posts, Follow or Unfollow post,
permitted editing and moderation actions, and Copy thread ID in Developer Mode
appear in that order. New Post
shows the form in the list's place (`new_post_view`): the title, tags from
a menu of up to five, the forum's post guidelines folding away, and the
first message with files in a `thread::SideComposer`; Post makes it and
opens it beside, and closing with something written asks first. The cards
are built again only when what they show changed, and go as the forum
closes.

Under the header, Sort & View (`sort_view_menu`) picks the order and,
outside a media channel, List or Gallery View, and the forum's tags
(`filter_tag_pill`) filter the posts, with Clear while any is picked. When
the forum has tags, Tag Matching lets a member choose whether posts must
match some or all of the selected tags. Reset to default restores the
forum's sort, view and tag matching while keeping the selected tags.
Gallery View (`gallery_view`) lays the cards out in
up to four columns at least 250 px wide, each topped by its first picture cut
to fit, a spoiler's placeholder, or the start of its first message.

A post opened in place has its bar under the header (`post_bar_view`):
React to post, opening the picker under itself for the post's first
message once that has loaded, then at the right Follow or Following,
which joins or leaves it where the core says it may
(`Application::thread_followed`), and a button that copies its link.
What the bar shows is kept as the window syncs (`Post::bar`): a room
that isn't a post costs one look, and a post changes it in place.
Its member list shows the participants of that post.

## Threads

A thread opens beside its channel (`thread.rs`), 420 px wide until its
edge is dragged (`widgets::Splitter`)
to between 320 and 800 px, never more than leaves the chat 420 px; the
width is kept in `layout.json` as it's let go, and a double click on the
edge puts it back. It opens: from a
message's thread card, View Thread in its menu, or a listed thread opened
with Shift. The card sits last under its message, after the reactions, as
Discord's client puts it, as wide as its two lines up to 480 px: the
thread's name, cut to leave room for Discord's count ("1 Message ›", "See
Thread ›" before any, "50+" for a thread from before July 2022, which
Discord stopped counting there), underlined while the pointer is on the
card; under them the thread's newest message (its author's avatar, name
and server tag, and its text on one line) and how long ago it came
(Discord's "1m ago" to ">30d ago", then the date). The newest message
comes from Discord's sync of a server's active threads and the messages
that follow; without it, as for an archived thread, the card says there
are no recent messages. Its head is the
thread's icon and name, More (the thread's own menu: Leave thread, Copy
link and the rest, as the sidebar's), Open in full view and Close. Closing
the panel releases its timeline and its references to image previews.
The thread menu offers editing its title and closing or reopening it when
allowed. A forum post also offers Edit Tags when it has editable tags.
The tag picker starts with the applied tags, preserves moderated tags for
members without Manage Threads, and allows up to five. The More menu
also opens the thread in full view, searches it, or shows its pins.
Members can mute the thread or pick its notification level there.
Saving changes to a post in the forum's search results refreshes that
search. Deleting a post also drops its card from loaded archive pages.
A thread's messages are the channel's timeline's rows numbered from
`timeline::ASIDE`, so a message's look, menu, hover bar (two quick
reactions here), spoilers and selection work the same on either side;
selecting stays on one side. It loads earlier messages as its top comes
into view, tells the core which of its messages show, and its composer
(`thread::SideComposer`) has its own draft, reply bar, files and Send.
Closing it, or the core letting go of it, drops its rows.

Keys nothing took (`composer::type_anywhere`) go on the end of the
composer written in last, the
thread's from when it opens or the channel's, which then has the keys:
text, Space, Backspace and Delete, without Ctrl; Tab only gives it the
keys, and Enter doesn't send. Not under a card, a popup, the picker or a
full view, nor while the talk key is held in a call; while stepping
through the messages only a letter or digit leaves them. Escape that
nothing took cancels, in Discord's order, the search, an edit, the
channel's reply, then the thread's reply or the New Thread form.

Create Thread, in a message's menu or the composer's + menu, opens the
New Thread form beside the channel: the message it starts from as a
found card
(`found::Found`), the thread's name (the message's text by default), the
Private Thread switch where the server allows one, and the first
message's composer, Create Thread sending both. The first message takes
files as the channel's composer does (Attach, Ctrl+V, a drop over the
form), and files alone make one, as in Discord's form; they wait in the
form (`NewThread::files`) and go with the first message once the thread
has started. Leaving it with something written or attached asks first
(`thread::leave_question`).
