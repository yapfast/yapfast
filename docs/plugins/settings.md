# Plugin settings

Settings → Plugins is section 10 of the settings screen. It exists only in a
build of the `plugins` Cargo feature, which is on by default: without it,
Settings doesn't list the page. The page is behind an `if` in
`ui/yapfast.slint`, so it costs nothing until it's opened.

The plugin system opens itself: a session starting opens it, and so does any
request from the page, so installing a plugin with nothing running installs it
rather than answering that the system isn't there. A run started with
`--no-plugins` opens nothing, and the page says so when asked to install or
load something; `--preview` opens nothing either, since it draws sample
conversations and the plugins a person installed aren't part of them.

The page has three tabs, **Installed**, **Browse** and **Options**, and at the
strip's end **Add plugin**, a menu for what isn't in the marketplace: from a
link, from a file, [from another client](../../crates/yapfast-iced/src/settings/pages/plugins/bring.rs), and a
development folder. A plugin's page and the screen that brings plugins over open
over the tabs, with *‹ Plugins / name* in Settings' header to go back; going back
returns to where the list was scrolled. Over all of it, the page says when no
plugin can run here (the helper is missing, or crashed three times in a minute),
and repeats what Yapfast last said (`AppState::notice`), whose own strip is behind
Settings.

- **Installed**: a search over each plugin's name, description and id, and a row
  a plugin under *Needs attention* (one that failed, or has an update), *On* and
  *Off*, each with its count. A row has the icon, the name, one line, the button
  that puts it right (**Update** or **Restart**), a gear when it has settings, and
  its switch; a press anywhere else on it opens its page. The line is the
  description unless something matters more, in this order: what went wrong, the
  activity it shows on the person's profile, the update, that it's
  [heavy](#what-a-plugin-costs), or where it doesn't run. **Update all (N)** over
  Needs attention takes the updates that ask for nothing new. The menu beside the
  search has Update all, Select several, Turn all off ([safe mode](#safe-mode)) and the order
  (`plugin_sort`). With nothing installed the tab offers Browse and importing from
  another client.
- **Browse**: the marketplace's plugins (its themes, `kind: "theme"`, aren't
  listed here) as cards, two or three across, one in a narrow window: icon, name,
  category and the client it was ported from, two lines of the description, and
  Install, which is Update or the switch once it's installed. A card warns in a
  line when the plugin's access could do harm (`page::caution`), as *Reads messages
  and goes online*. A press anywhere else on it opens the plugin's page. Above
  them, a search over names, descriptions, categories, tags and what a plugin is
  called in the clients it was ported from (those found by name come first), the
  order (Name, or Fewest permissions; `plugin_market_sort`), and the categories as
  chips, the largest first, one on at a time. A card's icon is the registry's
  `icons/<id>.webp`, asked for only for the plugins the search and the category
  leave, and let go of when the page closes. A marketplace that couldn't be read
  says why, with **Try again**.
- **Options**: what holds for every plugin. *Installing* has **Turn a plugin on
  once it's installed** (`plugin_turn_on_installed`, on unless turned off: a plugin
  from the marketplace or a link starts once it's written, a dangerous permission
  still needs its tick, each permission still asks the first time it's used, and an
  update never turns a plugin on), **Skip the review when nothing is risky**
  (`plugin_skip_review`, off: a marketplace plugin that asks for no powerful
  permission, no host and nothing that reads or sends messages, reads or saves
  files or shares what is yours, `Review::risky`, installs on the click; updates
  that ask for more, and everything from a link, are always reviewed) and **Allow
  powerful plugins** ([permissions](permissions.md)). Then how plugins' drawings
  and menu rows show ([below](#naming-the-plugin)), their toasts, and what helps
  when something goes wrong: turning all of them off, and the
  [rate limit](#discords-rate-limits) warning. *Performance* (the memory budget,
  idle eviction and what counts as heavy), *Which plugin runs first*
  ([hook order](#hook-order)) and *Developer* ([devtools](#devtools) and the
  sandbox check) are folded.

## A plugin's page

One page for a plugin, before it's installed and after.

Before, it has the icon, the name, the version and **Install**; what the plugin
does; a warning when it could send your messages somewhere; everything it will be
able to do, by kind, with the review's own sentences; the names of its settings
(the entry's `setting_labels`); and *About*: who made it, whether a maintainer
read its source, what it's a port of, its license, and a link to its source at the
pinned commit. Since the page says all the review would, Install there needs no
dialog unless the plugin is powerful, could hold messages back, or came back
asking for more ([the marketplace](marketplace.md#what-yapfast-does-with-it)).

Installed, Install gives way to its switch, **Update** or **Restart** when it
needs one, and a menu: Restart (`Request::Restart`: a development folder is read
again, anything else is turned off and on, which clears a suspension), going back
to the version before, copying the details a bug report needs
(`Installed::report`), and Uninstall, which asks whether to delete its data too.
What went wrong comes first, then what's new in its update, its settings
([below](#a-plugins-own-settings)), its sounds, the changes it makes to Yapfast's
look with the switch that turns them off ([interface](interface.md#in-the-window)),
[where it runs](#where-a-plugin-runs), and what it can do. Only what the person was
asked about has **Revoke**: a host they allowed in the popup, a powerful
permission, or changing the profile. A host or permission the manifest declares goes with
an uninstall. *What it uses* and *Log* are folded, the first open when the plugin
is heavy and the second when it failed.

## Installing

The install dialog opens from a card, from **From a link**, and for an update that
asks for more. It shows the plugin's icon, name, version and author above
its full description. For an install from a link, *Unreviewed source* and the URL
come first. For a marketplace install, the review status, repository,
folder and short commit appear below the permissions.

The Permissions panel groups related permissions and lists the hosts first
under Network. The memory limit sits beside the heading. A higher than
usual limit gets its own warning below the panel, alongside any assets and
dependencies. A powerful permission needs a separate confirmation in the
red box before you can install. An update shows *Update from 1.0.0 to 1.1.0*
and *What changed*, and its button says Update. The buttons stay in view as
you scroll. Escape or a click outside cancels the review.
An update that widens access needs review even when the permission names stay
the same. For example, a plugin that could read the home folder needs approval
before it can write there or read the rest of the disk. A plugin that offers
to open links in another app needs approval to add a URI scheme, even if the
link hosts stay the same.
Reading messages with any host to connect to gets a sentence of its own, saying
the plugin could send your messages there, and `messages.send.background` shows
its warning in the danger tone.

**Installing never moves the page.** The review is over it, so the list keeps its
place; confirming closes it and the button says *Installing…* at once
(the write follows as its own request, `Request::Write`, after that has been
drawn), then the switch takes its place. Nothing changes the tab:
only the link dialog closes. Each install keeps its own state by plugin
id (`View::progress`: fetching, waiting for its review, installing, installed or
why not), so several run while the person browses, and their reviews come one at
a time. A plugin that is being fetched says *Fetching…*, one whose review waits
says *Reviewing…*, and one that failed says why on its card or page.

**Select** on Browse, and *Select several* in Installed's menu, put a box
on each plugin that can be ticked (one that is installed, or on its
way, isn't on Browse); Shift with a click ticks the range from the last one touched, in
the order the list shows them; **Select all shown (N)** ticks what the search
and the category leave. While anything is ticked a bar at the foot of the page, which
stays as the list scrolls, says *N selected* with:

- on Browse, **Install N**, which opens one dialog for them all: each
  plugin with its small icons, each powerful permission said under the plugin
  that asks for it with one box to tick that you understand, and *Turn them on
  after installing* (on unless unticked). **Install all** then installs them one
  after another (`Request::InstallMany`) with no review of their own: each is
  fetched, checked against the commit and hash its listing pins, and refused if
  its manifest asks for more than the listing says. The dialog stays, each row
  saying *Waiting*, *Fetching…*, *Installing…*, *Installed* (*and on*),
  *Skipped: already installed* or *Failed: why*, and ends with a summary
  (*3 installed · 1 skipped · 1 failed*). **Stop** leaves the rest unstarted;
  **Done** dismisses the summary.
- on Installed, **Turn on**, **Turn off**, **Update N** (those that ask for
  nothing new, as Update all does) and **Uninstall**, which asks first, with or
  without their data.

The import checklist groups plugins without a category under **Other**.
Imports use the same checks as **Install all**, including for plugins
already installed. Both use the catalog open when the selection
was confirmed. Closing or replacing it invalidates that review. The plugin
is skipped if its ID, pinned commit or module hash differs, or if it requests
an unlisted capability or host. An installed copy must also track the listed
repository and folder. If any check fails, the import leaves its settings and
switch untouched. Plugins that can block messages on failure require
individual review.

Escape closes what is on top, one step a press: a dialog, an open menu, pick mode,
a plugin's page or the import (back to the list), then Settings. Closing Settings
closes the plugin page, as another section does, so the marketplace's registry is read
again the next time.

## Local plugins

**From a file** opens the system's file picker filtered to `.js`; **Load
development folder** opens its folder picker, so a local git repository can be
used directly. A development folder is enabled and reloads when its manifest or
plugin changes.

**The manifest is what a plugin is** — its name and id, the commands it answers,
its settings, what it may reach and when it runs — so it is what an install
reads, and it is looked for beside the picked file and then in the folders above
it. A script needs a manifest. Choose the `plugin.js` named by the manifest
or use Load folder when developing a plugin.

A plugin installed from a file starts **off**, since no review was shown: the row
offers the switch, and the store's `lock.json` is what remembers that the person
turned it on.

## Memory budget

*Performance*'s two runtime pickers offer the steps the plugin API names —
128 MiB to 4 GiB, one minute to an hour — and start at 2 GiB and five minutes.
A choice applies at once: it is
kept in `plugins/budget.json`, so it is still there next time and shown again
when the tab opens, and a helper that is running is told the new pair right
away ([the helper](host.md#eviction-and-the-memory-budget)); one that starts
later is given it right after its `Ready`. A choice that couldn't be written
down still applies, and the page says so. Once a helper has started, *Developer*'s
sandbox check says when an [OS restriction](host.md#the-os-sandbox) was unavailable.

## Hook order

Open **Settings → Plugins → Options → Which plugin runs first**. Choose an action from
the dropdown, then drag a handle or use the up and down chevrons.
Changes apply to the next action. For example, put a text
replacement plugin before a signature plugin to leave the signature untouched.
Sending and editing messages have separate orders. **Reset** restores the
default for that action alone, including any plugins currently turned off.

The dropdown lists actions that two or more enabled plugins have permission
to handle. A plugin can leave the input unchanged or skip an action. For example,
the permission to intercept messages covers both sends and edits. Server and
DM restrictions still apply. Only the first plugin ranks quick switcher
results. Link handlers make independent offers and have no ordering control.

By default, dependencies run first, then plugins in the same dependency layer
run in plugin id order. A move stops at the nearest position that respects
dependencies, including enabled optional dependencies. New plugins join a
custom list at the end in default order unless needed earlier as dependencies.
Turning a plugin off preserves its slot. Yapfast saves these choices in
`plugins/hook-order.json`. Activation, event delivery and the Installed tab's
sort order are independent of these choices.

## A plugin's own settings

A manifest's `settings` array declares a plugin's settings, which its page
draws as a form.
[`plugins/settings.rs`](../../crates/yapfast-plugins/src/settings.rs)
checks it as the manifest is read, into a `Schema`: a setting that can't be
used refuses the whole manifest, with the reason, as
`setting "mode": option "x" is there twice`. The plugin's
page then says so where the settings would be (*Its settings couldn't
be used*, with the reason), and the log has it, rather than showing none.

```json
"settings": [
  { "key": "mode", "type": "select", "label": "When a word matches", "default": "replace",
    "options": [{ "value": "hide", "label": "Hide the message" }, { "value": "replace", "label": "Replace the word" }] },
  { "key": "replacement", "type": "string", "label": "Replacement text", "default": "***",
    "pattern": "[*#!]+", "pattern_message": "Use symbols, such as * or #.",
    "when": { "show": { "setting": "mode", "is": "replace" } } },
  { "key": "words", "type": "list", "label": "Words", "max_rows": 50,
    "fields": [{ "key": "word", "type": "string", "label": "Word" }, { "key": "with", "type": "string", "label": "Replace with" }] }
]
```

Every setting has a `key` (lowercase letters, digits and `_`, starting with
a letter, up to 64 bytes, each once), a `type`, a one-line `label` of up to
64 characters, and may have a `description` of up to 256, a `default` and
`when`. Each type takes its own fields, and no others:

| Type | Its fields | Without a default | The form draws |
| --- | --- | --- | --- |
| `bool` | | `false` | A switch |
| `string` | `max_length` (256, at most 4096), `placeholder`, `pattern`, `pattern_message`, `secret` (drawn hidden, as a password) | Empty | A text field |
| `text` | `max_length`, `placeholder` | Empty | A field several lines high, with Save |
| `select` | `options`: 1 to 256, each a string or `{ "value", "label" }` | The first option | A drop-down, whose list scrolls |
| `slider` | `min` and `max`, `step` (a hundredth of the range); at most 1000 steps | `min` | A slider |
| `number` | `min`, `max`, `step` | 0, or the end of the range nearest it | A text field |
| `integer` | `min`, `max`, `step`, whole numbers | As `number` | A text field |
| `list` | `fields`: 1 to 8, each a `bool`, `string`, `select`, `number` or `integer` with its own fields and no `when`; `max_rows` (64, at most 256) | No rows | Rows with Move up, Move down and Remove, and Add |
| `color` (or `colour`) | | Empty, none | A swatch and its code (`#rgb`, `#rrggbb`, `#rrggbbaa`), saved once the code is whole |
| `person`, `channel`, `server`, `role` | `multiple` | None picked | A drop-down of the ones this account knows (friends, DMs and the open member list; text channels with their server; servers; each server's roles), None first; with `multiple`, the picked ones each with Remove and a drop-down that adds another |
| `heading` | | None: it holds no value | A heading over the settings after it, with its description |
| `widget` | | None: it holds no value | What the plugin draws |

A default, given or not, must suit the setting's own rules. `pattern` is a
regular expression of up to 256 bytes that a whole non-empty value must
match; an empty value always may be, so a list's new row can start empty.
It runs in the `regex` crate, in time linear in the text, whatever the
pattern. A plugin has at most 64 settings.

A picker holds Yapfast's ids: a person's Discord id, a channel's room id
(`discord:<server>:<channel>`), a server's (`discord:<server>`), a role as
`discord:<server>:<role>`; one picked is a string (empty for none), and
`multiple` makes it an array of up to 256. A list's field may be a `color` or
a single picker, typed as its code or id. Any top-level setting but a heading
may be `"hidden": true`: kept, read and written by the plugin with
`settings.set`, and never drawn, for a value its own page draws or an old key
kept while it moves to a new one.

`when` holds `show`, `enable` or both, each a test or a list of up to 8 that
must all hold. A test names a setting declared earlier, so there are no
cycles, and has one of `is`, `not`, `in` (a list of values) or `empty`
(`true` or `false`, for a string, a colour, a picker or a list). A setting shows only while its
`show` tests hold and the settings they name show; it can change only while
it shows, its `enable` tests hold and the settings its tests name can
change. A `widget` setting is drawn by the plugin: until the runtime gives
it a widget tree, the form shows *The plugin draws this while it runs.*

### Values

`Schema::defaults` gives each setting's default, and `Values::to_json` the
values as an object by key, a list as an array of objects, which is what
`settings.json` holds and `settings.get` will give the plugin. Each plugin's
values are kept in `data/<id>/settings.json` under the plugins' folder,
`<data>/plugins`, where `<data>` is Yapfast's data folder or `--data-dir`.

`settings::load` reads one plugin's file, of up to 1 MiB, and keeps each
value the schema takes: a key it doesn't have, a value it refuses, a row of
a list that isn't an object or is past `max_rows`, and a field of a row it
can't use are dropped and logged, and their defaults fill in. A file that
isn't JSON gives the defaults. It reads a small file, and the runtime calls
it on its own thread as it loads a plugin.

A `Store` writes values on a thread of its own, so the interface never waits
on the disk. `save` hands it a plugin's values; it writes them once 500 ms
pass without another change, or 3 s after the first while changes keep
coming, and only if the file would change, to a temporary file in the same
folder that is then renamed over `settings.json`. The thread starts with the
first change and ends after 30 s of none, and dropping the store writes what
waits.

### The form

A `Form` is a plugin's schema, its values, what the form refused and the
trees its widget settings draw, and is what `Installed::settings` holds.
The page sends each change as `Request::Setting` with an `Edit`: setting a
value, setting a field of a list's row, adding a row of the fields'
defaults, removing or moving one, or `Reset` to the defaults. The runtime
applies it with `Form::edit`, which parses what was typed (a select's
option, a number's text) and returns the keys whose values changed. When
there are any, the runtime calls `Store::save` and gives the plugin
`settings.on_change` with those keys, while it runs, without a restart.
A value the form can't take changes nothing: `Form::refused` keeps the
message, in plain words such as *Enter a whole number from 1 to 20.* or the
plugin's `pattern_message`, with what was typed, until that field changes.
A hidden or disabled setting takes no edit. Using a widget a widget
setting draws sends `Request::SettingWidget`.

What the form refused is kept by the runtime, not by the page: a refused value
is never stored, so a page that read its form back from the store would forget
why it refused. `PluginState::page` hands each plugin's refusals to the form it
builds, and a valid value for that field takes them away.

`settings.on_change` is how a running plugin hears of a change. It asks with
that call, is answered `pending`, and gets the keys and their new values as the
answer to that call in its next event batch — the same way a pending
`http.fetch` finishes ([the ABI](abi.md#how-a-pending-call-finishes)). Nothing
restarts, and nothing is kept for an instance that isn't running: the next one
reads the values with `settings.get`, which answers what the person set.
Uninstalling with *delete its data* removes the file with the plugin's storage.

In the [window](../../crates/yapfast-iced/src/settings/pages/plugins.rs),
each list entry has a numbered row with **Move up**, **Move down** and
**Remove** where available. Labels stay above the fields, with switches
grouped below. The two columns stack when space is tight. **Add** puts a
new row at the end. **Reset to defaults** asks first, as it resets all rows.

Single-line fields, including those in a list, save after a pause in typing.
Pressing Enter, editing another field, using a button or switch in the form,
or leaving the page saves the current edit immediately. A row moves with
its edits. A refused value stays in the field with the reason below it,
and the plugin keeps the last valid value. Multi-line text has a **Save**
button. Switches, sliders and drop-downs take effect immediately.

The plugin draws a `widget` setting with the same widgets it uses in a slot.
The page sends interactions back to the plugin as `Request::SettingWidget`
([the ABI](abi.md#the-payloads)). Until the plugin has drawn one, the form says
*The plugin hasn't drawn this yet.*

`--preview`'s Word Filter has a setting of every type, from
[`testing/plugins/word-filter`](../../testing/plugins/word-filter), and starts
with a refused value to show one; its form keeps its values in memory.

## A page the plugin draws

A plugin can have a whole settings page of its own, made of the widget set
([interface](interface.md#widget-trees)): sections, tabs, tables, inputs and the
rest, laid out as it likes. It takes the place of the form under *Settings* on the
plugin's page.

It is what the plugin draws in the `settings.page` slot, up to 256 rows and
cells. Opening it tells the plugin, as an `Input::Widget` on that slot whose id is
`#opened` (no cell's id can start with `#`), which wakes it to draw; until it has
drawn, the page shows its `settings` form instead.

The values are Yapfast's, not the plugin's: **a cell whose id is one of its
settings' keys is that setting.** It shows the saved value (`Local::bound`), and
using it changes the setting exactly as the form does (`Request::Setting`), so
it is checked, kept in `settings.json`, refused with the reason under it,
and told to the running plugin with `settings.on_change`. A toggle bound to a
`bool` saves `true` or `false`; any other cell saves its text, which the setting
parses as its own type. Any other cell goes to the plugin as a slot's cell
does. **Reset to defaults** beside the heading asks first, as a list loses its rows,
and puts every setting back.

So a plugin declares what it keeps in `settings`, with their types, defaults
and rules, and draws the page it wants for them:

```json
{ "rows": [{ "cells": [{ "kind": "section", "id": "basics", "text": "Basics", "rows": [
  { "cells": [{ "kind": "toggle", "id": "loud", "text": "Shout everything" }] },
  { "cells": [{ "kind": "color", "id": "accent", "text": "Accent" }] }
] }] }] }
```

## What a plugin costs

A plugin's page has *What it uses*: the last ten seconds (processor time, the
share of a core and the calls into its code), the same since Yapfast started, its
memory now against its cap and the most it held at once. A plugin over either
mark says *Heavy* on its Installed row, in the warning tone, with what it took, and
its page opens that part. The marks are in Options under *Performance*: 5% of a
core and 64 MiB until changed, each from a few steps or *Never*
(`plugin_heavy_cpu`, `plugin_heavy_memory`). Nothing is capped by them: a heavy
plugin runs as it did, and the person decides. Installed's menu orders each group
by name, by processor time in the last ten seconds, by memory, or by processor
time since Yapfast started, the most first (`plugin_sort`). The tab and the page
are read again each second while they show.

The numbers are the helper's
([`usage.rs`](../../crates/yapfast-plugins/src/usage.rs) keeps them in the
parent). It reads the worker thread's own clock around every call into a plugin
(`CLOCK_THREAD_CPUTIME_ID` on Linux, the wall clock elsewhere) and counts the
call. The worker samples the runtime's allocated bytes when the plugin is
idle between calls. This excludes the worker's own memory and shared libraries.
Each plugin's totals reach the parent
at most once a second (`FromHelper::Usage`), and once more within a second of
its last call or of its instance going, so a plugin that stops is seen to stop.

## Where a plugin runs

A plugin runs in every server and in DMs until the person turns it off
somewhere. Its page has *Where it runs*: **Servers**, which says how many and
whose **Choose** opens a switch for **Servers you join later** (off is "only in the
servers I pick") and one per Discord server this account is in, with its icon;
and **Direct messages** (every DM and group DM). A server's menu in the rail, and a DM's, ends with
**Plugins**: the plugins that are on fold open under it, in the same menu, each
with a checkbox for whether it runs there (a DM's turns it for every DM). The
row on the Installed tab says *Off in 2 servers*, *Only in 1 server and DMs*
and so on, when it isn't everywhere.

Off somewhere is off there completely: events from there aren't handed to it,
its hooks don't hold a send, an edit, an upload or the typing there, it isn't
asked to decorate a row, badge a member or say how someone looks there, its
slash commands aren't offered there, and nothing it draws shows while the person
is there: its slots, its decorations and badges, and its manifest's colours,
parts, rows and buttons, which the window builds again without it. Its own
settings page shows wherever the person is, and Matrix rooms and the home
screen aren't scoped. Nothing it calls is refused because of where it's off: a
plugin that sends to a channel it's off in still sends, as the person allowed.

The choice is kept in `plugins/scopes.json` beside the lock file, one entry
per plugin that isn't everywhere
([`scopes.rs`](../../crates/yapfast-plugins/src/scopes.rs)): `only` says what
happens in a place the lists don't name, and the lists are the exceptions, so a
server joined later follows `only`. Switching *Servers you join later* keeps
every listed place as it is. A file this build can't read is left alone and
every plugin runs everywhere, with a line in the log. Changing where a plugin
runs takes away what it drew under rows and its badges, and the rows on screen
are asked again; going from one server to another costs a comparison unless the
plugins off differ, when the window's plugin changes are built again.

## Discord's rate limits

Every Discord request Yapfast makes for a plugin (a call it made, and what that
call starts) is counted against the plugin
([`rates.rs`](../../crates/yapfast-plugins/src/rates.rs)): the bridge marks the
command (`DiscordCommand::ForPlugin`), and the Discord client carries it out
with a copy of the account's API that shares its login and its limits and tells
the plugin how each request met them: how long Yapfast held it to stay inside a
limit, what Discord said is left of the route's bucket, and whether Discord
refused it as too many (`yapfast_discord::limits::RateNote`).

When a route of a plugin's has a fifth of its bucket left or less, runs out,
has a request held, or is refused, a strip over the conversation says so, as
Yapfast's other notices do, its mark in the warning tone (*A plugin is close to
Discord's rate limit*, *reached*, *Discord refused a plugin's requests*): the
plugin, the route with its channel or server by name, how many requests it made
on it in the last minute, and **Open its page**. It says so again for the same
route only after a minute, or sooner when it got worse, and closes after 12
seconds. Options has **Warn when a plugin nears Discord's limits** to turn the
warning off (`plugin_rate_warnings`). The plugin's page lists each
route that came close this session, the worst first: requests in the last
minute and in all, the bucket's size, how many were held back and for how long,
how many were refused, and when the last went. Nothing is capped: Discord's
limits pace the plugin as they pace the person, and the person decides.
What goes through the gateway (a status, joining a call) is the
session's and isn't counted.

## Naming the plugin

What a plugin draws looks as Yapfast's own does: no caption over it. Each
surface names its plugin on hover instead ([the interface](interface.md#slots)).
Settings → Plugins → Options has **Name the plugin over what it draws**,
off until turned on and kept in `layout.json` (`plugin_credits`): on, a small
*Name plugin* line sits over a plugin's drawings under messages, its notices,
dialogs, picker tabs and the parts it replaces, and *Styled by Name* under words
it styled. **Plugin rows in a menu** (`plugin_menu_rows`, 6 unless chosen; 3, 4,
6, 8, 12 or all) is how many plugins' rows a menu shows before the rest fold under
*N more from plugins*, and under it each pinned row (a right click on a plugin's row
in a menu pins it, `plugin_menu_pins`) with Unpin.

## Devtools

Settings → Plugins → Options → Developer has **Plugin devtools**, off until turned on and
kept in `layout.json` (`plugin_devtools`). While they're on, each plugin's page
shows, under *Devtools*:

- what it used: the processor time its code took in the helper, the host calls it
  made since the devtools came on, and its memory cap, with **Reload**, which is
  Restart: a development folder is read again;
- **Console**: its log, every line the parent keeps, errors in the danger
  tone, drawn again each second while the page shows;
- **Slots**: what each slot shows of it, by slot id, how many cells, their
  kinds and its named part, and whether it waits because the slot is full;
- **Calls**: each host call with its time, method, the bytes sent and answered,
  how long the answer took and whether it was `ok`, `denied`, `error` or
  `pending`, and what Yapfast handed it (events, clicks, decorations, hooks)
  with their size, the newest first.

[`devtools.rs`](../../crates/yapfast-plugins/src/devtools.rs) keeps them: the
last 200 records a plugin, from the bridge as a call arrives and is answered and
as a request is written to the helper. Nothing is recorded while the devtools are
off, which costs one atomic load per call, and turning them off forgets
everything. The processor time is the helper's: it reads the worker thread's own
clock around each export it calls (`CLOCK_THREAD_CPUTIME_ID` on Linux, the wall
clock elsewhere) and reports each plugin's total at most once a second
(`FromHelper::Usage`); the page's *What it uses* has the memory
([above](#what-a-plugin-costs)).

## Where it lives

`crates/yapfast-plugins/src/page.rs` holds what the page shows, `View`,
what it asks for, `Request`, and the plain words for capabilities, statuses
and fetch errors. `ui/plugin_settings.slint` draws the page from the
`PluginPage` global, and `src/ui/plugin_settings.rs` fills that global from a
`View` and turns the page's callbacks into requests.
The plugin runtime is the page's `Source`, and `src/ui/plugin_settings.rs`
implements it over the application: `plugin_settings::attach` gives it to the
page while the window is built, and `plugin_settings::set_view` hands it a fresh
`View` whenever one moves, which redraws the page if it's open.

The `View` itself is built in `crates/yapfast-plugins/src/view.rs` from the
registry, the store's lock file and the grant file: a copy, taken when the page
draws, so a page that is closed holds nothing and holds no lock while it is
open. `crates/yapfast-core/src/application/plugins/page.rs` answers the page's requests: each request
is an `application::Action`, `Effect::Plugin` carries a status back to it, and
`Effect::Plugin(Effect::Page)` redraws it once the runtime has applied a change.

`--preview` keeps the sample plugins instead: the page shows `page::Fixture`,
which answers at once, and `page::Unavailable` says plugins can't run only in a
build whose runtime was never attached.

The page holds rows only while it's open. Opening it sends `Request::Open`;
leaving it, for another section or by closing Settings, sends
`Request::Close`, on which the runtime drops the marketplace's catalog, and
empties the page's models. The catalog is asked for when Marketplace shows.

## Tests

`cargo test --profile fast --features plugins plugin_settings` runs the page's
tests, `cargo test --profile fast -p yapfast-core --features plugins page`
the wording's, `-p yapfast-core --features plugins plugins::settings` the
settings schema's, values' and store's, and `... tweaks` the setting
points'. `scripts/check` runs all of them: the default build has the `plugins`
feature, and its plugin steps run Clippy and the tests on `yapfast-core` with the
feature named.

## Safe mode

**Turn all off**, in Installed's menu and in Options, turns every plugin off and
remembers which were on, in the lock file (`safe_mode.all_off`), so the set outlives a restart; pressed
again, it adds to what it remembered. **Turn them back on** restores exactly
that set: the remembered plugins on and every other off, one uninstalled since
staying uninstalled.

While plugins are on, each run keeps a record in
`<data>/plugins/sessions/<pid>-<started>.json` beside a lock file it holds
locked: the plugins on, what the run turned on, updated, installed, rolled back
or loaded from a folder (newest last), the plugin whose answer the window was
handling when it stopped responding for 8 s or more, a panic and the plugin it
happened in, and the plugins the helper reported failing. A clean exit
deletes both files. So does the system ending Yapfast, unless at least one
session is still hung on a plugin: on Linux with a signal (a logout, shutdown
or Ctrl+C), on Windows at a sign-out, restart or shutdown, or when an
installer closes it. If two sessions hang, recovery in one leaves the other
session's evidence intact.

At the next start, an unlocked record means a run didn't close properly
(a panic, a kill or a hang the person gave up on). A locked record belongs
to another window on the same folder and is left alone.

The next start then asks over the conversation, as Yapfast's own notices are
drawn: *Yapfast didn't close properly.*, what the evidence says (*The last
plugin you turned on was Clear URLs.*, *It stopped responding for 9 s while it
handled Clear URLs.*), how to start once with no plugin (`--no-plugins`), and
**Turn Clear URLs off**, **Turn all plugins off** and **Keep them**. A plugin is
named only on evidence, strongest first: a hang or a panic while handling it,
then the last one changed in that run that was still on, then the last one the
helper reported failing. While one is named, the plugins that were on stay off
until the person answers, so a plugin that crashes Yapfast as it starts can't
do it again before the question is read. With no evidence and plugins on, they
run as usual and the question offers them all off; closing it counts as **Keep
them**. While a plugin is named or held off, closing it answers nothing. With no
plugin on, nothing is asked. The question waits in the lock file
(`safe_mode.crash`) until it is answered, a second crash included;
`--no-plugins` reads and changes none of this.

## Plugin settings in Settings' search

The search at the top of Settings' column finds the installed plugins'
settings as well as Yapfast's sections: every word typed must be in a
setting's label or description, ignoring case. Each plugin's results are listed
under its name as their section, the plugins that are on first; a plugin that
is off is listed in the faint ink with *off* after its name, since its settings
save while it is. Headings, hidden settings and those whose `show` test fails
now aren't listed. A result opens the plugin's page, scrolled to that setting
and marked with the tint a message jumped to has. Past 40 results the list says
how many more there are.
