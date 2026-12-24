# Plugins

Plugins are behind the `plugins` Cargo feature, which is on by default, so a
plain build carries them. This document is the interface's side of the system:
reading and checking what a plugin's manifest changes in Yapfast's own
interface, and what a running plugin draws in it
([`settings.md`](settings.md) is the Plugins page).

## Trying a plugin

Installing a plugin from a repository is what ships: Settings → Plugins has a
marketplace and *Add from URL*, the page's request turns into
`yapfast-plugins fetch`, which is the helper's other subcommand, and what it
reads is reviewed, installed and then turned on from the Installed list
([the marketplace](marketplace.md)). The Advanced tab also installs a local
plugin from its `.js` file through the system's file picker, or loads a local
plugin repository through its folder picker. The latter is the development
loop: the plugin is enabled and reloads when its manifest or plugin changes.

Turning a plugin on, off, updating or removing it changes the window at once:
the application notices that the enabled plugins changed (a hash of their ids
and installs, checked when a status arrives, so a plugin going idle reads no
manifest), reads the enabled manifests from the store, and builds their colours,
parts, buttons and names again. What the plugins still on drew stays drawn.

For trying a manifest without installing it, `YAPFAST_PLUGINS_DIR` names a
folder that a build with plugins reads beside the store's plugins, ahead of
them: one subfolder each, with its
`yapfast-plugin.json`, in the order of the subfolders' names, which is the order
their changes win in. Nothing of it is installed and no module of it runs, so it
is the loop for trying a manifest's changes of Yapfast's own interface, and a
`slots.json` beside the manifest for trying what a plugin would draw. A manifest
that can't be used is skipped and logged, and so is each change refused; run
with `YAPFAST_LOG=info` to see them.
[`testing/plugins`](../../testing/plugins) has examples:

```sh
YAPFAST_PLUGINS_DIR=testing/plugins cargo run --profile fast -- --preview
```

`yapfast --no-plugins` starts in safe mode: no plugin's changes apply, and
which plugins are enabled stays as it was. It's the way back from an
interface a plugin made unusable. A restart, such as after the GPU fails,
keeps it.

## The manifest's interface changes

The iced window applies everything below: the menu rows a manifest adds, its
rail items and its header buttons, and `ui`'s colours, its hidden and replaced
parts, its hidden, relabelled and moved menu rows, and every size, with the
limits a theme has ([In the window](#in-the-window)).

[`crates/yapfast-plugins/src/lib.rs`](../../crates/yapfast-plugins/src/lib.rs)
reads a manifest, `yapfast-plugin.json`. It's strict JSON, and must name
`"api": 2`, a reverse-DNS `id` and a `name` of up to 48 characters, on one
line, with no character that hides or turns text around, and not spelling
"Yapfast" (`crates/yapfast-plugin-api/src/text.rs`). The
interface reads only `id`, `name`, `script`, `permissions`, `menus`, `rail_items`,
`header_buttons`, `ui`, `settings` and `tweaks`, and leaves the rest of the
manifest to the runtime. Inside `menus`, `rail_items`, `header_buttons`, `ui` and
each setting a field Yapfast doesn't know is an error, so a misspelt change fails
loudly. `script` is optional: a plugin
without it only changes what its manifest names. Its own settings, the
`settings` array, are in [`settings.md`](settings.md#a-plugins-own-settings).

```json
{
  "api": 2,
  "id": "com.example.quiet",
  "name": "Quiet",
  "permissions": { "capabilities": ["ui.modify"] },
  "menus": [
    { "target": "user", "label": "Wave", "action": "wave", "when": { "network": "discord" } }
  ],
  "ui": {
    "menu": [
      { "target": "user", "row": "copy-id", "label": "Copy user ID", "before": "mention" },
      { "target": "server", "row": "hide-muted", "hide": true }
    ],
    "parts": { "hide": ["timeline.typing", "message.actions.react"] },
    "colors": { "accent": "#7aa2ff" },
    "sizes": { "message-group-gap": 8 }
  }
}
```

[`plugins/ui.rs`](../../crates/yapfast-plugins/src/ui.rs) checks each
change with `check`, which keeps what applies and says why it refused the
rest, in words a plugin's page can show:

- **`ui` needs `ui.modify`.** Without the capability, nothing in `ui`
  applies. Rows and buttons added through `menus`, `rail_items` and
  `header_buttons` need no capability.
- **Rail items and header buttons** are the plugin's own: a `label` of 1 to 64
  characters and an `action`, drawn at the foot of the server rail
  ([`rail.rs`](../../crates/yapfast-iced/src/rail.rs)) once the iced window
  draws them, and at the end of the conversation's header
  ([`header.rs`](../../crates/yapfast-iced/src/header.rs)). Choosing one is a
  menu row's path exactly: the action goes to the runtime as `Input::Menu`,
  with the open conversation as its target.
- **Menu rows** are named by `target` and the row's id. `target` is a closed
  list (`message`, `user`, `channel`, `thread`, `dm`, `group_dm`, `server`,
  `server_header` and the rest), and Yapfast applies the rows of a menu it has.
  The input of a row the plugin added names what the menu was about by its
  one id ([Ids](abi.md#ids)): a message `d:<id>`, a person's bare snowflake, a
  server's bare guild, a room `discord:<guild>:<channel>`, a picture
  `d:<id>:<index>`, an emoji `name:id` (or the character) with an `emoji`
  object beside it, a role `<server>:<role>`; and `room`, the conversation
  open as it was chosen. `stream`, `game` and `forum_tag` are names no menu
  offers yet.
  Only rows in `EDITABLE_ROWS` change, so a new
  built-in row is protected until it's listed there. Rows drawn in the
  danger tone (`DANGER_ROWS`: Block, Ban, Leave Server and the others),
  rows that show or control a call, and the friend and block rows aren't
  listed. A row is hidden, relabelled, or moved `before` or `after` another
  editable row; not both. Labels are plain text on one line, 1 to 64
  characters.
- **`when`** is a closed set of fields, all of which must match: `network`
  (`discord` or `matrix`), `own` (the account's own message, or the account
  itself), `dm`, `has_attachment`, `has_embeds`, `voice` (a voice channel's
  menu), `is_bot` and
  `role`, a role id the person the menu is about has where the open member
  list knows their roles, and `setting`, a test
  over one of the plugin's own settings (as a setting's `when` has), which the
  window applies when it builds the plugin's rows and again whenever the
  plugin's settings change.
- **Parts** are a closed list of IDs. `sidebar.banner`, `timeline.typing`,
  `message.actions.reply`, `message.actions.react`,
  `message.actions.more`, `composer.plus`, `composer.gif`,
  `composer.sticker` and `composer.emoji` can be hidden (at run time too, with
  `ui.hide_parts`), and so can four of the window's panes, for a plugin that
  folds the window down to the conversation: `rail` (the server rail),
  `sidebar` (the channel list, with its splitter), `header` (the
  conversation's header, in a call too) and `account.panel` (mute and deafen
  keep their shortcuts, Shift+M and Shift+D). The way back is always there:
  the plugin turning off, or its "changes Yapfast's look" switch on its page
  (Settings opens with its shortcut, Ctrl+/ for the keybinds page), safe mode
  and `--no-plugins` all bring every pane back. `sidebar.banner`,
  `account.identity` and `timeline.intro` can be replaced, which needs
  `script`, as the plugin draws the replacement. An ID that no longer exists
  is skipped with *this part no longer exists*; one naming something no
  plugin can touch, such as `composer.send` or anything under `call.`, is
  refused as such.
- **Colours** are the token names of `ui/theme.slint` (`COLOURS`).
  `danger`, `danger-hover` and `on-danger` can't be set, and a text colour
  must be opaque. Readability depends on the theme, so it's checked when
  the colours are laid over one; see [Colours](#colours).
- **Sizes** are a closed list in logical pixels, each clamped to a range:
  `text-size` 12–20, `sidebar-width` 200–420, `members-width` 200–360,
  `channel-row-height` 24–48, `message-gap` 0–12, `message-group-gap` 0–32.
- **Caps:** 64 changes to built-in UI and 64 added rows per plugin. One
  plugin changing the same thing twice keeps the first.

`derive` builds one `Option<Arc<UiOverrides>>` from the enabled plugins'
checked changes, in order. It's `None` when no plugin changes anything, so
the interface tests one `Option` where a change could apply. Two plugins
hiding the same part, or setting a colour or size to the same value, agree.
Any other overlap is a `Conflict`: the first plugin keeps the change unless
the choices passed in name the other, and the plugin that loses keeps its
other changes. Nothing stores those choices yet; `grants.json` will.

## Setting points

A setting point is a behaviour of Yapfast a manifest switches by name, in
`tweaks`, with no code: `{ "tweaks": { "messages.attachments.mosaic": false } }`.
[`tweaks.rs`](../../crates/yapfast-plugins/src/tweaks.rs) is their registry: the
`points!` list in it declares each point once, as a field of `Tweaks` with
its type (`bool`, or a whole number in a range), its default and a doc
line, and the point's name. Code reads the field where the behaviour
applies.

`check` keeps a manifest's points that the registry lists with a value of
their type, up to 64, and refuses the rest with the reason: a point this
Yapfast doesn't have, perhaps one a newer one does, or a value of the wrong
type. `derive` lays the enabled plugins' points over the defaults, in their
order, into one `Option<Arc<Tweaks>>`, `None` while no plugin sets a point,
so nothing is held for them otherwise. Two plugins setting a point to the
same value agree; to different values they're a `Conflict` naming both
plugins, and the first keeps it unless the choices passed in name the
other. The window logs refusals and conflicts as it loads plugins.

Points are added one at a time, as a behaviour is worth exposing, and
Yapfast lists none yet, so every point a manifest sets is refused as
unknown.

## In the window

[`state.rs`](../../crates/yapfast-core/src/plugins/state.rs) holds a session's
plugins as `Option<Box<PluginState>>`: `None` without any, so no model, timer
or thread exists for them. The window reads what they want through the
application, and a change applies where Yapfast already builds that part:

- **Menus.** A menu is built in
  [`menus.rs`](../../crates/yapfast-iced/src/menus.rs),
  [`place_menus.rs`](../../crates/yapfast-iced/src/place_menus.rs) and
  [`person_menu.rs`](../../crates/yapfast-iced/src/person_menu.rs) as rows,
  then `plugins_ui::edit_rows` hides, relabels and moves the rows the
  manifests name. A row is found by `row_name`, which names only the rows in
  `EDITABLE_ROWS`, so a danger row, a call row or a friend row is never
  touched; a relabelled row says *Renamed by the Name plugin* under its label,
  and a row moved before or after one this menu doesn't have stays where it
  was. Plugins' own
  rows follow, under a line, after the built-in rows and before a last
  group holding a danger row, one line over each plugin's run of them. A
  row shows its plugin's name under its label where another row of the menu
  has the same words, so no plugin's row passes for Yapfast's own, and a
  button's `icon` draws beside it. Its id is
  `plugin/<index>/<action>`, by the plugin's place in `UiOverrides`. A
  server's menu is `server`, its header's dropdown `server_header`; a
  person's and someone's in a call are `user`; a one-to-one DM's row on the
  DM home is `dm` (a `group_dm` row shows there too), a group DM's is
  `group_dm`, a thread's `thread`, and any other channel's `channel`. A
  message's menu is `message`. A running plugin also adds rows
  from what it draws in the `menu.message` and `menu.user` slots
  ([Slots](#slots)).
- **Choosing a plugin's row.** `choose` checks for the `plugin/` prefix
  before anything else and sends `Action::PluginInput(Input::Menu)`, carrying
  the row's target and its action. No `Effect` carries it back: `plugin_input`
  in [`application.rs`](../../crates/yapfast-core/src/application.rs) hands it
  to `PluginState::deliver`, which sends `Request::Input` down the pipe, and
  the helper activates the plugin if it was evicted, then calls `yf_input`
  with it ([the ABI](abi.md)). Nothing answers, so nothing waits on it: a
  plugin that wants to be seen draws again or calls a host method.
- **Parts.** [`ui.rs`](../../crates/yapfast-plugins/src/ui.rs) names the parts
  that can be hidden, and each is drawn behind a test of
  `plugins_ui::hides`: the server banner over the channel list (the header is
  then as tall as without one), who's typing, and the hover bar's Reply, Add
  Reaction and More. Shift's Delete takes More's place whether or not More is
  hidden. A part a manifest replaces is drawn by its plugin, through the slot
  of the part's own name (`sidebar.banner`, `account.identity`,
  `timeline.intro`), in the box Yapfast's own part takes, so nothing around it
  moves; until the plugin draws, Yapfast's own part shows. Each names its
  plugin in a tooltip; with **Name the plugin over what it draws** on
  (`plugin_credits`) the banner and the welcome carry a small *Name plugin*
  line over what it drew too; the
  picture, the status menu and the call buttons beside it stay Yapfast's, and
  a DM's welcome, which holds Block, isn't replaced.
- **Sizes.** `text-size` is the timeline's text size, in place of the one
  Messages chose, and the rows are measured again when it changes.
  `sidebar-width` and `members-width` are the sidebar's and the member list's
  widths before the person drags them, and what a double click returns them
  to (`Layout::plugin_sidebar_width`, kept by the window and never written to
  `layout.json`). `message-group-gap` is the gap above a group of messages,
  and `message-gap` the gap between two messages of a group, half above and
  half under each, in measuring and in drawing. `channel-row-height` is a
  channel row's height in the sidebar, a thread's line included; a DM's row
  keeps its own.
- **Links.** A web link the person clicks on a host some plugin's `link-hosts`
  lists asks those plugins (`link_open`, [the ABI](abi.md)), and the leaving
  dialog shows even for a plain link, so the person chooses: each offer is a
  button beside Visit site with *Offered by the Name plugin* beside it, and
  opens the address the plugin gave, whose scheme its manifest lists. A link
  no plugin is asked about opens as it always did.
- **The quick switcher.** A plugin with `switcher.rank` is asked about each
  search, and the list takes its order when it answers, with *Sorted by the
  Name plugin* under it.
- **The title.** `window.set_title`'s words go after Yapfast's own title,
  after a dot.
- **A plugin's sound.** While a plugin's `audio.play` sound plays, a line over
  the conversation says *The Name plugin is playing a sound*.
- **Colours.** [`plugins_ui.rs`](../../crates/yapfast-iced/src/plugins_ui.rs)
  keeps the person's theme and the same theme with the plugins' colours laid
  over it (`Looks`), made again when the theme or the plugins change, so they
  follow every change of theme and the theme editor's preview. A colour that
  would bring text under 4.5:1 on a surface it's drawn on is left out
  ([Colours](#colours)) and logged.
- **Protected screens.** Signing in and its security question, a plugin's
  question about a site, the question before following a link, and Settings →
  Plugins show the person's theme without any plugin's colours
  (`plugins_ui::protected`), so no plugin can restyle the screens that decide
  what it may do, or hide the switch that turns it off. The theme shown is
  worked out after every update, and swapped only when what shows changes.
- **Turning them off.** A plugin's page lists each change it makes to
  Yapfast's look in words, and each refused with why, under *Apply its changes
  to Yapfast's look*. Off (kept in `layout.json` as `plugin_looks_off`), the
  plugin keeps running and drawing in its slots, and its colours, sizes and
  hidden parts go. `yapfast --no-plugins` still turns every plugin's off.

### Colours

`unreadable` takes the theme a person chose and a plugin's colours, and
leaves out any colour that would bring text under 4.5:1 against a surface
it's drawn on (`TEXT_ON`): `text`, `secondary`, `muted`, `faint` and `link`
on the sidebar, panel, chat, raised and field surfaces, and `on-accent` on
`accent`. A surface colour can be refused the same way. Where a theme's own
pair is already under 4.5:1, as muted text often is, the overlay only has
to keep the theme's own contrast; 4.5:1 throughout would
refuse every muted colour on those themes.

### Widget trees

What a plugin draws in a slot is a `Tree`: rows of cells, and a few kinds of
cell hold rows or cells of their own. It is data, never code: a plugin says
what to show, and the window draws it with the theme's tokens and the kit's
widgets, so a theme styles a plugin's drawing as it styles Yapfast's.

| Kind | What it draws | Its fields |
| --- | --- | --- |
| `text`, `muted`, `heading` | Markdown: bold, italic, strikethrough, inline code and links; a custom emoji named by Discord's markup (`<:name:id>`, `<a:name:id>`, as a message's text or `messages.history` carries it) draws as its picture, fetched from Discord's CDN with the tree's other pictures (16 of them a cell at most), `:name:` until it comes; with `icon`, one of Yapfast's icons before the words, 16 px in their tone (the secondary ink when plain), as a row's icon (in a notice, the notice's mark) | `text`, `icon` |
| `title` | A dialog's or page's title, 20 px bold | `text` |
| `caption` | A group's heading as Settings draws one (THEME, PROFILES): 12 px bold capitals in the muted ink, whatever case it was written in | `text` |
| `code` | Monospaced text on the sunken ground | `text` |
| `badge` | A small mark in its tone, as Yapfast's marks after a name are: a coloured tone or `colour` solid as the APP tag, `normal` and `muted` plain words; `variant` `ghost` or `link` plain, `primary`, `danger` or `success` solid; `icon` before its words, or alone without them | `text`, `tone`, `colour`, `variant`, `icon` |
| `icon`, `image` | A picture, 16 px square or up to 240 × 135 (an image of another shape sits at the left of its box at the size it fits to, and one under 48 px that hasn't come leaves its room empty), round when `round`; an `icon` cell with no `src` that names one of Yapfast's icons is that glyph, 16 px (or `width`), in its tone | `src`, `icon`, `text` while it isn't there, `round` |
| `settings_form` | The manifest's settings form, drawn and saved as the plugin's page draws it, where this row is: only on the plugin's own settings page (`settings.page`), nothing anywhere else | `options`: the settings' keys it shows, every shown one when empty |
| `tile` | A picture (or, with no `src`, one of Yapfast's icons by `icon`) over its label in one card of a fixed width (96 px unless `width`), so a grid of them lines up, lit under the pointer and on the chosen ground while `selected`, as a picker's choices; a button when it has an `id` | `src`, `text`, `id`, and the picture fields below |
| `button`, `link` | A button, or a link's words; a button with a `src` wears that picture (a service's logo) before its words, 16 px, once it has come | `id`, `text`, `enabled`, and a button's `icon`, `src`, `variant` and `small` |
| `toggle` | The kit's switch, its label before it; with a `description`, Settings' own switch row: the label, the description under it, the switch at the row's end, and a click anywhere on the row flips it | `id`, `text`, `checked`, `description` |
| `empty` | What a list or page shows with nothing in it, centred: one of Yapfast's icons (`icon`, 40 px and faint), what isn't there (`text`) and what to do about it (`description`) | `icon`, `text`, `description` |
| `item` | One row of a list as Settings draws one: a picture (`src`, 32 px with a `description`, else 24; round when `round`), its name (`text`, semibold, as a list's names are) with the `description` under it, and its `cells`, its actions, at the end, a button among them drawn small; with an `id` the whole row is pressed, lit while `selected`. Each line of the `description` is a line of its own; `width` sizes the picture, and a row with a `width` keeps the picture's box with Yapfast's avatar initial (the name's first letter, white, on the tint the name picks) when it has no `src` or its picture hasn't come, so a list with and without pictures lines up; `hover_src` is a picture shown large while the pointer rests on the small one; `small` is a player's compact row: the name 14 px semibold over 12 px lines, each on one line and cut short | `src`, `round`, `width`, `hover_src`, `text`, `description`, `cells`, `id`, `selected`, `small` |
| `setting` | A setting's row as Settings draws one: `text` (15 px) with `description` (13 px, muted) under it at the start, and its `cells`, the controls, at the end, a button among them drawn small | `text`, `description`, `cells` |
| `select` | Its options as a row of buttons, the chosen one lit | `id`, `options`, `value` |
| `segmented` | Settings' own row of choices: its options side by side on the sunken ground, the chosen one raised and bold, for two to four short options worth seeing at once; its label over it when `text` has one | `id`, `options`, `value`, `text` |
| `dropdown` | The kit's drop-down, its label over it, 200 px or its row's width with `fill`; with `icons`, a round picture before each option's name (a server's icon, a person's avatar), one `src` per option by its place, an empty one none | `id`, `text`, `options`, `value`, `icons`, `fill` |
| `input` | A one-line field, Yapfast's own (`form::field`: the sunken ground, no edge at rest, the accent ring with the keys); on the plugin's settings page, whose cards may be the field's colour, with a 1 px edge | `id`, `text` (its placeholder), `value` |
| `textarea` | A field of four lines, its label over it | `id`, `text`, `value` |
| `number` | A field with − and + beside it | `id`, `text`, `value`, `min`, `max`, `step` |
| `color` | A swatch, the `#rrggbb` field and eight colours to pick | `id`, `text`, `value` |
| `slider` | The kit's slider, showing the plugin's own number: 200 px, or its row's width with `fill` | `id`, `text`, `value`, `min`, `max`, `fill` |
| `progress` | A bar, its label over it: 200 px, or its row's width with `fill`; 6 px tall, or 3 with `small` (a player's seek bar, filled in the text's ink); with an `id`, a seek bar: dragged at once, the plugin told the value where it's let go | `text`, `value`, `min`, `max`, `tone`, `fill`, `small`, `id` |
| `spinner` | Eight dots turning, beside its label | `text`, `tone` |
| `list` | Its items, numbered when `ordered`, each markdown | `items`, `ordered` |
| `table` | Its column names over its rows, each cell markdown | `header`, `table` |
| `grid` | Its cells in `columns` (1 to 8) of equal width | `cells`, `columns` |
| `tabs` | Its tabs' labels as Yapfast's own tabs (`controls::tab`, as a full profile's: bold in the text's ink with a 2 px bar under it while chosen, the muted ink otherwise, 20 px apart) over a line, and the chosen tab's rows | `id`, `tabs`: `{ "label", "rows" }` |
| `section` | A heading that folds its rows open and shut; in the sidebar's slots (the voice and account panels, the sidebar banner) a channel list's category heading: 14 px semibold in the read channel's ink, the chevron after it | `id`, `text`, `rows`, `collapsed` |
| `divider`, `spacer` | A line, or a gap | |

A button's `variant` is its face, as Yapfast's own buttons have them:
`primary` (the accent, for the one main action of a dialog or page),
`secondary` (the neutral face, and what a button without one has), `danger`
(red, for what deletes or can't be undone), `ghost` (no face until the pointer
is on it, as a list row's Remove), `link` (the accent's words) or `success`. A
`small` button is 28 px tall rather than 36, as Settings' buttons in a row are.

A button may name one of Yapfast's own icons in `icon` — `previous`, `play`,
`shuffle`, `repeat`, `repeat-one`,
`pause`, `next`, `stop`, `volume`, `volume-off`, `music`, `star`, `bell`,
`pin`, `link`, `download`, `refresh`, `search`, `settings`, `inbox`, `users`, `user`, `message`, `image`, `clock`, `eye`, `eye-off`, `shield`, `file`, `sticker`, `gif`, `trash`, `copy`, `pencil`, `plus`, `check`, `close`, `mic`, `hash`, `palette`, `history`, `ban`, `at`, `calendar`, `globe`, `smile`, `forward`, `bell-off`, `pin-off`, `folder`, `headphones`, `mic-off`, `crown`, `gamepad`, `platform-desktop`, `platform-web`, `platform-mobile`, `platform-console`, `platform-vr`, `lock`, `reply`, `translate`, `bold`, `italic`, `strikethrough`, `code`, `pencil-off`, `text-case`, `bot`, `sparkles`, `chevron-left`, `chevron-right`, `id`, `external`, `chain` or `arrows-left-right` — and is drawn as
an icon button with its `text` as what the tooltip and a screen reader say, so
it looks like the buttons beside it (28 px, or `width` across with a glyph
three quarters of that; `selected` draws its glyph in its tone, the accent's
when `normal`, as Yapfast's toggles show they're on, on no ground). Beside the
composer, on the hover bar and in a call it is drawn by that row's own builder,
with one tooltip, as Yapfast's own: the cell's `tooltip`, else its words (with
**Name the plugin over what it draws** on, its plugin too: *Translate ·
Translator plugin*). A name this build doesn't have draws the text. In the
voice panel each button is a tile of the panel's own row, its tooltip saying
what it does the same way.

Rows are 6 px apart, and a few stand further from what is over them, as
Settings' own groups do: 16 px over a row that starts with a `caption`, and 12
over a `setting` row, a toggle with a `description` and a row of `end` cells.

A row with `framed` is a card: a light wash over the ground it lies on and a
hairline round it, so it shows on a settings page, in a dialog and on a toast
alike. Under a message it is Yapfast's own embed card instead
(`message::card_frame`, what a link's and a bot's embeds are drawn in): the
bar at its left in the row's `colour` (`#rrggbb`; the card's own grey without
one), the embed's ground and line, its padding, a theme's embed dress, at most
432 px wide, and a button of words in it a bot card's button. A drawing under
a message with no framed row that reads as a card (it has a title, a heading or
a picture) is one such card as a whole; words and buttons alone are a line
under the message; `indent` (0 to 3) steps a row in from the start, and `center` puts its
cells in the middle of its width, as a player's buttons sit.

Any cell takes `private`: streamer mode covers it as it covers Yapfast's own
private things (blurred, as shapes or under a bar, by the level the person
chose), `true` under the What plugins mark private switch, or a detail's name
(`usernames`, `display_names`, `avatars`, `messages`, `profiles`, `statuses`,
`account`, `invites`, `servers`, `dm_previews`, `notifications`) to follow that
switch and level instead. A cell under
the cover still takes clicks; its tooltip shows only while the person peeks.
Any cell takes a `tooltip`, plain text shown when the pointer rests on it, and
`end`: the row's cells with `end` sit together at its end, in their order, and
the rest wrap from its start, so a dialog's Cancel and Delete sit at its right
as Yapfast's own do; in a grid, an `end` cell sits at its column's end. A
cell's `tone` is `normal`, `muted`, `accent`, `success`, `warning`, `danger` or
`link` (a link's ink, as an embed's title that leads somewhere), or
`status_online`, `status_idle` or `status_dnd` (the colours of Discord's status
dot, so a mark of someone's status matches the dot on their avatar), never a
colour. A row's cells sit side by side while they fit the slot and wrap
onto lines of their own when they don't, each at its natural width, so a plugin
needn't size a row for the narrowest window; a row holding a container, a table,
a list or a text area stacks its cells and gives each the row's width.

`Tree::checked_within` holds every tree to its slot's limits before anything
draws it:

- **Size.** A small slot (a toast, a decoration, a row of buttons) takes 64 rows
  and cells together; a banner, a dialog, a profile section, a picker's tab and
  a settings page take 256 (`Limits`). Rows, cells, tabs, a list's items and a
  table's cells each count as one.
- **Depth.** Containers nest four levels at most, the tree's own rows being the
  first: a section in a tab in a section, and no deeper.
- **Counts.** A `tabs` cell has 1 to 8 tabs, each with a label; a table or a
  grid has 8 columns at most; a select or a drop-down 64 options.
- **Ids.** Every interactive cell, and every `tabs` and `section`, has a plain
  id (letters, digits, `-`, `_`, `.`, `:` and `@`, up to 64, so a DM's
  `discord:@me:123` is one).
- **Text.** Characters that hide themselves or turn a line around (N5,
  `yapfast_plugin_api::text`) are taken out of every text, value, item, cell,
  label and tooltip; a cell's text is cut to 4 KiB, a label or an option to 64
  characters and a tooltip to 256.
- **Values.** A `color` whose value isn't `#rgb`, `#rrggbb` or `#rrggbbaa`, and a
  `number` whose value isn't one, start empty rather than refusing the drawing.
  A cell holds only what its kind draws: rows given to a `text` are dropped.
- **Pictures.** `src` is `asset:<path>`, a picture inside the plugin's own
  package (`png`, `jpg`, `gif` or `webp`, no `..`, no absolute path), or an
  `https://` address. Anything else is cleared.

```json
{ "rows": [
  { "cells": [{ "kind": "heading", "text": "Daily digest" }, { "kind": "spinner", "text": "Syncing" }] },
  { "cells": [{ "kind": "tabs", "id": "pages", "tabs": [
    { "label": "Overview", "rows": [{ "cells": [{ "kind": "table", "header": ["Channel", "New"],
      "table": [["#general", "14"], ["#art", "3"]] }] }] },
    { "label": "Advanced", "rows": [{ "cells": [{ "kind": "number", "id": "retries", "text": "Retries",
      "value": "3", "min": 0, "max": 10, "tooltip": "How often a failed digest is tried again" }] }] }
  ] }] },
  { "cells": [{ "kind": "button", "id": "open", "text": "Open" }] }
] }
```

**Pictures.** An `asset:` picture is one of the plugin's own assets, named as
its manifest's `assets` names it, and the window reads it from the store the way
`assets.get` does (`Bridge::picture`): checked again as it is read, within the
asset caps, and only when it is a picture. A `YAPFAST_PLUGINS_DIR` preview has no
store entry, so its pictures are read from its folder, at most 1 MiB and never
through a link out of it (`plugin_slots::read_picture`). A picture from the web
is not fetched by the window: its cell keeps its room and shows its `text`.

**What the window keeps.** A drawing's [`Local`](../../crates/yapfast-iced/src/plugin_tree.rs)
is what the window holds of it between the plugin's draws, by plugin and slot:
what was typed into a field, a text area's editor, which tab shows, whether a
section is open and whether a drop-down is. A field shows what was typed at
once, and the plugin is told each keystroke; when the plugin draws again with
its own text for that field, its text shows from then on. Choosing a tab,
folding a section or opening a drop-down tells the plugin nothing.
The window releases a picture once no drawing or overlay uses it. A toast
keeps its pictures until it finishes fading out.

## Colours of a plugin's own

Where a plugin names a tone (`normal`, `muted`, `accent`, `success`,
`warning`), it may name a colour of its own as well, `#rgb`, `#rrggbb` or
`#rrggbbaa` (its alpha left out), which draws in place of the tone's: an
annotation's `colour`, an author badge's and a member badge's `colour` (the
chip's ground and its words) and `text_colour` (its words alone), a mark's
`colour` (the words) and `background` (a ground behind them) with any style,
or style `colour` for only those, and a widget cell's `colour` (its words, or
a badge's ink). A `swatch` cell shows a colour without choosing one: a small
square of `colour`, with `text` beside it, as a role's dot. A colour that
isn't one refuses a decoration, as a tone that isn't one does; a cell's is
left out. A plugin can't know whether the theme is light or dark, so the
colour of a cell's words and of an annotation is moved toward the theme's text
until it reads on the theme's ground at 4.5:1 (`plugin_tree::readable`): a
pastel stays itself on a dark theme and darkens on a light one. The warning
tone goes through the same, as some light themes make it a pale orange. A
mark's and a badge's colours, and a badge's ground, are drawn as given.

## Decorating messages

A plugin that adds to how a message renders declares `decorate` in its
activation:

```json
{ "activation": { "on": ["decorate"] } }
```

When a row comes on screen, the parent asks the plugin for that row with
`yf_decorate`, naming its author by id (`author`, the person id every other
surface sends) and by the name the row shows (`author_name`), with its text as
the row shows it (`body`) and as Discord holds it (`body_raw`), with the row
above it (`previous_message`, `previous_author`, empty for the first row kept or
under a notice) and `first_of_group`, whether the row starts a group of its
author's rows (shows the name and avatar) rather than following one within
seven minutes: what BetterBlockedUsers folds a run of blocked rows by. The
answer may carry these, each optional:

| Part | What it does | Needs |
| --- | --- | --- |
| `tree` | A small drawing under the message, from the widget set, as its own accessories are | `decorate` |
| `annotation` | One line under the text, such as a translation or a tag: `{ "text": "hello (French)", "tone": "muted" }`, at most 280 characters, in `normal`, `muted`, `accent`, `success` or `warning` | `decorate` (a plugin without `messages.read` has no words to echo, and may still say "2 more hidden") |
| `marks` | Styles over words the text already says: `[{ "text": "bonjour", "style": "highlight" }]`, at most 16, each naming 1 to 200 characters, styled `bold`, `italic`, `strike`, `highlight`, `spoiler` (covered until clicked, as a spoiler is), `link` (with `"url"`, an `http` or `https` address, which asks before it leaves as a masked link does), `wiggle` or `rainbow` (the letters bob, or run through the rainbow, 20 frames a second while the row is on screen, and still when pictures don't play); any mark may carry a `"tooltip"` shown while the pointer is on its words | `messages.read` |
| `pictures` | Small pictures set into the text, before (or with `"after": true` after) words it says, a person's mentions or a role's: `[{ "src": "https://cdn.discordapp.com/avatars/1/a.png", "mention": "1", "round": true }]`, `{ "src": "https://cdn.discordapp.com/role-icons/30/i.png", "role": "30" }` (in every `@role` pill, the icon `servers.details` lists for it) or `{ "src": "emoji:<id>", "text": "France", "after": true }`; `src` is a Discord CDN address (`cdn.discordapp.com`, `media.discordapp.net`, fetched through Yapfast's own session) or `emoji:<id>`; at most 16, each with an optional `tooltip` | `messages.read` |
| `reactions` | Pictures and words added to the message's reaction chips, as WhoReacted shows who reacted: `[{ "key": "👍", "avatars": ["https://cdn.discordapp.com/avatars/1/a.png"], "text": "+3", "tooltip": "Ada, Bob and 3 others" }]`; `key` is the reaction as the message's `reactions` name it (the emoji, or `name:id` for a custom one), `avatars` up to 8 Discord CDN addresses or `emoji:<id>` drawn 16 px round and stacked after the count, `text` up to 24 characters after them, `tooltip` one line shown on hover with the plugin's name; at most 20 chips; a chip whose key no reaction has draws nothing. The people come from `discord.reaction_users` | `decorate` |
| `tooltips` | A line shown while the pointer is on a link the message has, or a person's mentions: `[{ "link": "https://bit.ly/x", "text": "goes to example.com" }, { "mention": "1", "text": "Ada, the admin" }]`, at most 16 | `messages.read` |
| `emoji` | Emoji hidden from the text, or shown as something else: `[{ "emoji": "<custom id>" }, { "emoji": ":kekw:", "with": "lol" }, { "emoji": "\u2764", "with_emoji": "<custom id>" }]`; `emoji` is a custom emoji's id or `:name:` or a typed emoji; `with` is up to 32 characters, `with_emoji` another custom emoji's picture; at most 64 | `messages.read` |
| `replace` | Words of the text shown as other words, on this screen only, as Vencord's TextReplace does for what you read: `[{ "from": "teh", "to": "the" }, { "from": "?utm_source=x", "to": "" }]`; each `from` (up to 500 characters) is found in the text as Discord holds it, every time it appears, in order, and shown as `to` (up to 4,000, markdown of its own, may be empty) before the text is laid out; at most 32. The message stays as it was sent, for everyone, and a copy, a reply or an edit takes the real text. A custom emoji `to` writes in Discord's markup (`<:name:id>`, `<a:name:id>`) draws as its picture, as a message's own emoji do (large when it is all the text there is), which is how FakeNitro shows an emoji's link as the emoji. An image linked on its own is all a message's text, which the timeline leaves out (its picture shows instead); `body_raw` is that link, and replacing it shows `to` in the empty text's place | `messages.read` and `messages.filter` |
| `hide_links` | The previews of these links of the message hidden, for the person alone: a picture linked on its own (an image's or GIF's address) shows nowhere, as FakeNitro hides the picture of an emoji's link it drew in the text: `["https://cdn.discordapp.com/emojis/42.webp?size=48&name=pog"]`, each a link as `body_raw` says it, at most 16. Other links' previews stay | `messages.filter` |
| `sticker_links` | The pictures linked from these links shown as the message's stickers (on their own, at a sticker's size, without a frame, a click opening their card) rather than as linked pictures: `["https://media.discordapp.net/stickers/7.png?size=160"]`, at most 16 | `messages.filter` |
| `hide`, `hide_media` | Keep the row, or its pictures and files, out of view | `messages.filter` ([below](#keeping-a-deleted-row-and-hiding-one)) |
| `collapse` | With `hide`: leave a muted "1 blocked message · Show Message" line in the row's place, as Discord does for a blocked person's message; Show Message draws the message again. Several plugins hiding one row leave the line only when all of them ask | `messages.filter` |
| `blur_media` | Cover the row's pictures, blurred under the spoiler's cover, until the person clicks one, as BlurNSFW does; a room's `nsfw` (in `rooms.get`, `rooms.list` and `room_selected`) says the channel is age-restricted. `blur_label` is what the cover says in place of "SPOILER" ("NSFW", "Sensitive"), up to 24 characters | `messages.filter` |

A bare widget tree is still an answer, so a plugin that only draws a card says
what it always said.

**What it can never touch.** The author's line, the time, the reply line and
Yapfast's own badges are drawn above the text, and nothing in the answer reaches
them: a plugin's line and drawing are drawn under the text, as the message's
own accessories, on no ground of their own, and name their plugin once the
pointer rests on them (with **Name the plugin over what it draws** on, under one
small credit line, *Translator plugin*, with the plugin's id in its tooltip),
and a mark
names words rather than offsets, so it styles what the message says and can't
say anything it doesn't. A mark never applies to a mention, a custom emoji, a
spoiler or a code block, so it can't dress one up as another. On a web link's
words it styles and colours them, but a `spoiler` or `link` mark passes a link
by, so its words are never covered or sent somewhere else. A mark has
no tone at all, so nothing a plugin styles looks like Yapfast's warning or
danger. A `link` mark's words always ask before they leave, since they aren't
the address, and a `spoiler` mark is counted apart from the message's own
spoilers, so revealing one never reveals the other. With the credits on, a
message a plugin styled without adding a line says so under the text, *Styled
by Translator*. An annotation in a tone Yapfast keeps for itself, a mark
list past its cap, or text with a control or direction character is dropped
where it arrives and the rest of the answer still draws.

**What it costs.** Only the rows the person can see are asked about, a pass is
capped at a screenful (64 rows), and the row is drawn plain until the answer
comes, which is bounded at 16 ms in the guest. Each answer is kept by the
parent under the plugin, its version and module, the message and a hash of its
author and text (`bridge/decorate_cache.rs`), 2048 answers in all, the least
recently asked going first. A row that stays on screen is looked at again at
most once a second while its text stays the same: a scroll reports the screen
twenty times a second, and only the row that came on screen is new. A row that scrolls back into view is answered from
there without waking the guest; an edit, an update of the plugin or a change of
its settings is a key nothing was kept under, so the plugin is asked again. A
question that got no answer in two seconds — a deadline, a refused tree, a
helper that went away — is asked again on the next pass rather than leaving the
row plain for good. The interface lays the row's text out again only when an
answer about it really changed.

What the plugin is told is the row's own summary — the room, the message's id,
who wrote it, what it says and whether this account wrote it. What it says is
message content, so a plugin without `messages.read` is told the rest with the
body empty, and its `annotation` and `marks` are dropped: it has no words to
style. A plugin that wants the whole message reads it with `messages.get`.
Nothing a plugin answers here changes the message: it is display only.

A tree the widget set refuses is dropped where it arrives, and the row stays as
it was. Turning the plugin off takes its decorations with it, and so does
suspending it.


A decoration's `hide_embeds: true` hides the row's link previews and bots'
embeds for the person alone, with `messages.filter` as `hide` and
`hide_media` are; `messages.suppress_embeds` hides them for everyone, the
way Discord's X on an embed does. A plugin draws an embed of its own under
the row with a card-like tree ([`discord.unfurl`](abi.md#host-calls) makes
one from a link the way Discord would).

## How people look

A plugin that changes how people appear declares `identity` in its activation,
and needs `people.read`:

```json
{ "activation": { "on": ["identity"] },
  "permissions": { "capabilities": ["people.read"] } }
```

The parent asks with `yf_identity` **once per (person, server)** and not once
per message, because a channel shows one author twenty times and a member list
shows a hundred people. What comes back is a description of a person: a display
name, a name colour, an avatar, a banner, a decoration, a pronouns line,
badges and the two colours of their profile's theme, every one of them
optional. The fields and their caps are in
[`abi.md`](abi.md#the-payloads); a field Yapfast won't draw is dropped and the
rest of the answer still applies.

[`plugins/identity.rs`](../../crates/yapfast-core/src/plugins/identity.rs)
keeps the answers, and is the whole cost of the feature when nothing is drawn
from it:

- **One answer per (person, server)**, keyed by the pair, so the second message
  from one author costs nothing. A DM and a room no server holds are one pair,
  with no server.
- **Asked on a miss, never on a timer.** A person is asked about when a surface
  that shows them finds no answer for them, or finds one older than five
  minutes: the cache is what decides, so a person nobody shows is never asked
  about.
- **Capped at 256 people**, the least lately shown forgotten first, so a long
  session in a large server keeps the people it has shown lately.
- **One answer that changes nothing is kept too**, because "nobody changed this
  person" is an answer: without it every surface would ask again.
- **The chain's order decides, not the arrival order.** Every plugin whose
  activation says `identity` and whose manifest says `people.read` is asked, and
  the answer from the earlier plugin in the chain wins while it is fresh. A
  plugin that declares the trigger without the capability is never asked at all.
- **A change stamp**, `Identities::changes`, so the interface redraws on an
  answer that changed how somebody looks and on nothing else.
- **Turning a plugin off takes the answers with it**, so what a plugin that no
  longer runs said about somebody doesn't stay on screen.

**Which surfaces use it.** Every one that shows a person:

- **The profile card**, opened from a message, the member list, a DM or the
  friends list: name, name colour, avatar, banner, avatar decoration and
  pronouns.
- **The timeline**: each message's author line and avatar (name, colour, avatar,
  decoration) and the people it mentions (a mention says `@` and the plugin's
  name in the plugin's colour), from
  [`plugins/dress.rs`](../../crates/yapfast-core/src/plugins/dress.rs), which
  copies only the rows a plugin changed.
- **The member list's rows**, the **voice list** and the **typing strip**: the
  same name, colour, avatar and decoration.
- **The `badges` field** is drawn on the author line, after the name, as
  solid tags, as the APP tag is.

The people on screen are asked about as they come: the last sixty authors of the
open conversation and the first two hundred of its member list, each a lookup
when a fresh answer is kept. What Yapfast made is kept beside what is shown, so
a plugin turned off puts Yapfast's own back, and a plugin reading `messages.get`,
`people.get` or the events sees people as Yapfast made them, never as another
plugin dressed them.

**The author line.** A decoration may also answer `author`, up to three small
badges after the author's name: `[{ "text": "MOD", "tone": "accent", "tooltip":
"Moderator" }]`, each 1 to 24 characters in one of the annotation tones, saying
whose it is on hover. Each is drawn as one of Yapfast's own marks after a name
(`plugin_tree::badge_face`): `"look": "solid"` the APP tag's face
(`looks::tag`: its colour's ground, its words white or black, whichever reads),
`"tint"` a faint ground of its colour with its words in it, `"plain"` its words
alone in its colour, 12 px semibold as the time is. Left out, a badge in a
coloured tone or a colour of its own is solid, and one in `normal` or `muted` is
plain. `"icon"` names one of Yapfast's icons before its words, and with no
words it is the icon alone, 16 px in its colour, as a role's icon beside a
name. It needs no capability: it says something about the
author, not the text. `people.badges` reads a person's own Discord badges
([the ABI](abi.md)) for a plugin that draws them there.

## Badging people in the member list

A plugin that puts a mark beside people's names in the member list declares
`member.decorate`, and needs no capability of its own: what comes back is a mark
beside a name in a list it already shows.

```json
{ "activation": { "on": ["member.decorate"] } }
```

The parent asks with `yf_member_decorate` for the rows the list is showing as it
scrolls, one person at a time, and what comes back is a few characters and a
tone — a mark rather than a tree, with the author badge's `look` and `icon`
(an icon alone needs no text). [`plugins/slots.rs`](../../crates/yapfast-plugins/src/slots.rs)
keeps them under `BADGES`: at most 640 people, 3 badges a person and 16
characters a badge, so a name stays a name. A badge may carry a `tooltip`
(its words on hover, before the plugin's name) and `also`, up to five more
badges of the same plugin drawn after it, each with its own `tone`
(`danger` and the three status tones too), `icon` and `tooltip`: one icon per
platform a person is on, drawn 2 px apart when a badge's are icons alone, at
the size Vencord draws a platform mark (`platform-*` icons: 20 px, the phone
17, 3 less in a member list).
An author badge may be `danger` or a status tone too, and a line takes four. `ui/people.slint` draws a member
row's badges beside Discord's own, each saying whose it is to a screen reader,
and a member list whose snapshot changed — a role, a name, someone leaving —
forgets them all and asks again, because what a plugin said about a person may
no longer hold.

## Marking the rail and the friends page

A plugin marks a place Yapfast lists with `ui.mark_place`, pushed rather than
asked for, so a rail nobody marks pays one test while it draws
([`places.rs`](../../crates/yapfast-plugins/src/places.rs)):

```json
{ "place": "server", "id": "1", "badges": [{ "text": "3", "tone": "accent" }],
  "tooltip": "3 friends online", "name": "My server", "hidden": false }
```

| Place | `id` | What a mark does there |
| --- | --- | --- |
| `server` | the server's id, as `servers.list` names it (`discord:<guild>` is taken too) | A server's tile on the rail, in a folder or not: the first badge's words are the pill at its corner, where Discord counts mentions; `name` is its tooltip and initials; `icon` a Discord CDN picture for its tile, or one from a host the manifest's `network` lists, with `images.web`; `unread` forces the dot; `colour` tints it inside an open folder; `hidden` takes it off the rail |
| `folder` | the folder's id | A folder: the same, `colour` is the folder's own, `icon` a picture shown on the closed folder, and `hidden` takes the folder and its servers away |
| `home` | none | The DM home at the top: `icon` one of the kit's icons in place of the logo, a badge, the dot and tooltip lines |
| `rail_item` | one of the plugin's own `rail_items` actions | That button: `name` its label, `icon` a kit icon, the first badge's words its pill, `unread` its dot, the tooltip's lines under its label, and `hidden` takes it off the rail until a mark without it (as when there is nothing to count). A manifest's own `icon` is drawn too |
| `friend` | the person's id | Their row on the friends page, in every tab: badges after the name, the tooltip on hover, `name` in place of the name it shows, `hidden` off the list, and `order` where it sorts, lowest first; rows no plugin orders keep Yapfast's order after them |

Badges are member badges' shapes, three a plugin on one place, and a tooltip is
at most 200 characters on 4 lines: both are the plugin's own marks and need no
capability. Anything that changes the list Yapfast draws (`hidden`, `name`,
`icon`, `unread`, `colour`, `order`) needs `ui.modify`. Each plugin's mark is
its own, kept apart from another's: two plugins badge a server side by side, and
the first that renames it wins. The server on screen and the server of the call
this account is in stay on the rail whatever hides them. Marks are coalesced as
a slot's drawings are, 4,096 at most from every plugin together, and they go
with the plugin: `ui.clear_places { place?, id? }` takes back one place's, one
list's or all of them.

## The expression picker and the suggestions

`ui.picker_options`, with `ui.modify`, changes how the picker and the `:`
suggestions behave while the plugin runs; each field left out stays as
Yapfast has it, the first plugin to set one wins, and the servers they hide add
up. `locked_emoji` and `locked_stickers` need `messages.intercept` instead,
so the plugin can replace them before sending. If the hook leaves one
unchanged, Yapfast tries the original and Discord may reject it. While a
message or edit is pending, picking a locked sticker to send leaves the
picker open to try again.

| Field | Values | What it does |
| --- | --- | --- |
| `gif_pick` | `send`, `insert` | A picked GIF's link goes into the composer, as Shift and a pick does, instead of being sent |
| `sticker_pick` | `send`, `insert` | A picked sticker's link (`media.discordapp.net/stickers/<id>.webp`) goes into the composer instead of the sticker being sent |
| `hide_unavailable` | `true`, `false` | Emoji this account can't use where it is leave the picker |
| `hide_servers` | server ids | Those servers' emoji leave the picker and the suggestions |
| `suggest` | `all`, `unicode`, `here` | Which emoji `:` suggests: every server's, Unicode's alone, or Unicode's and the open server's |
| `favourites_first` | `true`, `false` | The account's favourite emoji first among the suggestions |
| `gif_tab` | `trending`, `favourites` | What the GIF tab opens on, with nothing searched |
| `locked_emoji` | `true`, `false` | Custom emoji this account can't use where it writes (another server's without Nitro or Use External Emojis, an animated one without Nitro, one its server's boosts no longer cover) are offered as any other, without the grey and the lock, in the picker of the composer and of an edit and in the `:` suggestions; a reaction, a status and a poll keep Discord's rule. A message carrying them reaches `message_pre_send` and `message_pre_edit` with each written as `<:name:id>` and named in the draft's `locked_emoji`, for the plugin to replace (FakeNitro sends its link) |
| `locked_stickers` | `true`, `false` | Stickers this account can't send where it is (another server's without Nitro or Use External Stickers, one its server's boosts no longer cover) are offered as any other in the sticker picker; one picked reaches `message_pre_send` as a draft of its own, `stickers` and `locked_stickers` set and `body` empty, and the answer's `stickers: []` sends its text in the sticker's place |

`ui.set_suggestions { items: [{ name, insert, detail? }] }` offers the
plugin's own suggestions after `:` and two letters, after Yapfast's emoji
(ten at most): a name that starts with what was typed first, then one that
holds it. Choosing one writes its `insert` in place of the `:name`; its row
shows the first characters of what it writes and the `detail` beside its
name. It needs no capability, since what it writes is only ever where the
person chose it.

What the person picks, in the picker or the suggestions, reaches the plugins
with `drafts.read` that subscribe to `expression_pick`, as a gesture.

## The picture viewer and the players

`ui.media_options`, with `ui.modify`, changes the viewer and the players
while the plugin runs; each field left out stays as Yapfast has it and the
first plugin to set one wins:

| Field | Values | What it does |
| --- | --- | --- |
| `viewer_zoom` | `true`, `false` | The viewer zooms with the wheel, the point under the pointer staying under it, and a drag pans the zoomed picture inside its box; stepping to another picture or closing starts over |
| `zoom_speed` | 0.1 to 5, 0.5 by default | How much a notch of the wheel zooms |
| `max_zoom` | 1 to 50, 10 by default | The most it zooms in |
| `invert_scroll` | `true`, `false` | The wheel the other way |
| `video_loop` | `true`, `false` | A video or a sound file in the timeline starts again when it ends |
| `voice_loop` | `true`, `false` | A voice message starts again when it plays to its end, until it is paused |
| `voice_speed` | 0.5 to 2 | How fast voice messages play, over the range Yapfast's player keeps their pitch |

The viewer zooms the picture it has, the full one once it came. A video's
speed, a player of the plugin's own and a picture-in-picture window aren't
there yet. `media_open`, with `media.read`, says when a picture opened or a
video, a sound file or a voice message started.

## Marking the channel list

A plugin that declares `channels.decorate` marks rows of the channel list, the
DM list's rows on the DM home (a DM is a room), and the people under a voice
channel, with `ui.mark_row`: a mark is pushed when the
plugin has something to say (a typing event, someone joining a call, a timer)
rather than asked for row by row, so a plugin that marks nothing costs the list
one test.

```json
{ "room": "discord:1:2", "badges": [{ "text": "NEW", "tone": "accent" }],
  "tooltip": "Busy since noon", "buttons": [{ "id": "peek", "icon": "eye", "label": "Peek" }] }
```

- **Badges** are a member badge's shape (`text`, `tone`, `look`, `icon`,
  `colour`, `text_colour`), at most 3 a row from one plugin, drawn after the
  name as the member list draws its badges, each naming its plugin on hover.
- **A tooltip** shows while the pointer rests on the row, on the right as the
  voice channel's card does, its plugin named under each plugin's words.
- **Buttons** are the row's own icon buttons, as Create invite and Open chat
  are, shown while the pointer is on the row (or it's open); an icon from the
  kit's set, its `label` the tooltip. A press reaches the plugin as a `widget`
  input from the `channel.rows` slot, with the button's `id`, the room as its
  `subject` and, on a person's row, the person as its `value`; it is a gesture,
  so the plugin may open or join something then.
- **`order`**, with `ui.modify`, sorts a DM's row on the DM home: rows a
  plugin orders come first, lowest first, after Discord's own pinned DMs
  are sorted, and the DMs no plugin orders keep their place after them, as
  PinDMs pins conversations. The first plugin that orders a row wins.
- **`name`**, with `ui.modify`, shows in place of the room's name in the
  list, or a category's when the row is the category's id (as the
  `category` menu target names it), up to 100 characters on one line, as
  EditChannels and CleanChannelName rename them. The room keeps its name
  everywhere else (its header, mentions, the switcher), and the first
  plugin that renames a row wins.
- **`line`** is the plugin's own words under a DM's name, in place of what
  the person is up to, up to 128 characters on one line, as MessagePeek
  shows a DM's last message there. A channel's row is one line high, so it
  takes no line.
- **`hidden`** keeps the row out of the list, or a person out of a voice
  channel's people. An open room and the call this account is in always show,
  so the person never loses where they are.
- **`colour`**, with `ui.modify`, is the colour (`#rrggbb`) the row's name
  is drawn in, or a category's heading when the row is the category's id, as
  EditChannels colours them; the open row keeps the selection's ink. The
  first plugin that colours a row wins.
- **`muted`** draws the row as a muted channel's: faded, in the muted ink a
  theme gives such rows, as ShowHiddenChannels draws the channels it lists.
- **`section`**, with `ui.modify`, groups a DM's row on the DM home under a
  heading of that name (up to 32 characters), as PinDMs' categories: the
  DMs of one section sit together, in the order they had, sections first in
  the order they first appear, and the heading folds as a category's does,
  keeping only the open DM and unread ones. `section_colour` (`#rrggbb`)
  draws the heading in the section's colour, the first mark naming one for
  a section winning. While any DM has a section, Yapfast's own "Direct
  Messages" heading (with Add a friend and New message) leaves the top of
  the list and sits under the sections, spaced as any heading, before the
  DMs no plugin grouped, as Vencord's PinDMs moves Discord's header; it is
  drawn in the preview too then.

A plugin's marks are its own, as its slots are: they stay while it is evicted
for being idle, go when it is turned off, and don't show where it is turned
off ([where it runs](settings.md)). The window keeps at most 4,096 marks from
all plugins together; past that a new one waits until one goes.
[`slots.rs`](../../crates/yapfast-plugins/src/slots.rs) keeps them by room,
and the sidebar (`plugin_slots::row_marks`) reads them as it draws a row.

## Keeping a deleted row, and hiding one

A plugin that declares `messages.retain` keeps a deleted row on screen. When a
backend's timeline no longer holds a message the timeline had, the parent keeps
the row it had, in place, flagged `deleted`, with its text and without its
reactions or its actions
([`plugins/retention.rs`](../../crates/yapfast-core/src/plugins/retention.rs)).
The merge is one pass over the messages already in memory, and nothing at all
while no plugin declares the capability. A plugin stores what a message said from
the `message_delete` event it is already sent, and draws it as a decoration.

A plugin that declares `messages.filter` may answer a `yf_decorate` question with
`hide` or `hide_media`, which keeps the row, or its pictures and files, out of
view. `Slots::hidden(message)` says what is hidden for one message across every
plugin that asked: a row any of them hides is hidden.

**Which surfaces draw it.** The kept row is drawn by the timeline like any other,
with the `deleted` flag the row already had. What a plugin hides is kept in
[`plugins/slots.rs`](../../crates/yapfast-plugins/src/slots.rs) and consumed
where the channel's timeline is built. A hidden row is filtered out of every
message whose `hidden(message).row` is set, for the list the window shows and
for the one it compares against, so a hidden row takes its place away rather
than leaving a gap, and the rows are built again when what is hidden changes.
For media, the same row build hides the galleries, stickers and files of a row
whose `hidden(message).media` is set and keeps its text.
The thread panel beside a channel builds its rows from its own timeline and
applies neither, so a hidden message is still a row there.

## Colouring code blocks

A plugin that colours code blocks declares `code` in its activation, and needs
`messages.read`, because a block is message content:

```json
{ "activation": { "on": ["code"] },
  "permissions": { "capabilities": ["messages.read"] } }
```

The parent asks with `yf_code_block` for **one block at a time**, named by the
hash of its content and language, and only for the blocks of the messages on
screen. That is what "on-screen blocks only" means here: the same action that
reports the visible rows is the one that reads their markdown for fences
(`code_block::fences`), and a block whose answer is already kept is never asked
about again.

[`plugins/code_block.rs`](../../crates/yapfast-plugins/src/code_block.rs)
keeps the answers:

- **Keyed by the content hash**, language included, so a block never goes stale
  and two messages quoting the same snippet are one answer.
- **Capped at 128 blocks**, the least lately asked forgotten first, so scrolling
  a channel of code keeps what has been on screen lately.
- **An answer that colours nothing is kept too**, so a block nobody coloured is
  asked about once and not once per frame.
- **The earlier plugin in the chain wins**, whatever order two answers arrive
  in, and the same spans again change nothing.
- **A change stamp**, `CodeBlocks::changes`, for an interface that redraws a
  block that was coloured.
- **The spans must spell the block exactly** (see
  [`abi.md`](abi.md#the-payloads)): a plugin colours a block and never changes
  what it says, so the check is in the helper, which holds the text, and a set
  that doesn't add up is refused where it arrives.

**Which surfaces draw it.** A message's text, in the timeline and in the thread
beside it. `markdown::colour_code` cuts a fenced block into the spans kept for
it as the message's text is laid out, and the theme colours each tone, so a
theme colours a plugin's code without knowing a tone: a comment in the muted
ink, a keyword in the accent, a string in the live one, a number in the loud, a
function in the link's, a type between a keyword's and a number's, a variable in
the secondary, an operator or punctuation in the faint, an error in the danger
one, and `plain` in the text's. The block's ground is drawn around the whole of
it, not by each span.

A row keeps the code block's key as its text is laid out, so whether it still
shows what the plugins answer is a question it can answer: a block coloured
since the row was drawn, one coloured differently and one whose colours went are
all laid out again, which `Effect::CodeBlocks` asks the interface for. A set of
spans that doesn't spell its block is dropped here as the helper drops it.

## How links open

`ui.link_options`, with `ui.modify`, changes how links open while the plugin
runs; a field left out stays as Yapfast has it and the first plugin to set
one wins. `ask_masked: false` opens a masked link (a link whose words aren't
its address) at once, as Vencord's AlwaysTrust does, instead of showing where
it goes with Go back and Visit site; a plugin that offers to open the link
(the `link_open` hook) still makes the dialog show, so its offer is there.
`{}` takes the ask back, and it goes with the plugin. The review names the
plugin as one that changes Yapfast's interface, since it removes a question
Yapfast asks to keep a person from being misled.

`ui.open_page { "page": … }` opens one of Yapfast's own pages as a click on its
button does: `friends` (the friends list), `requests` (friend and message
requests), `dms` (the DM home), `favorites`, `settings` (on My Account) or
`settings/<section>` (`account`, `voice`, `messages`, `accessibility`,
`notifications`, `discord`, `sounds`, `advanced`, `appearance`, `themes`,
`games`, `keybinds`, `plugins`, `about`). It is a navigation, so it needs a
click of the person's, or `startup.open`, which lets a plugin open one page
once in the first minute after Yapfast starts (what StartUpPage does; a room
goes through `discord.open_room`). Yapfast has no Discover, Shop or Quests page.

## Hiding parts and colouring the window while running

A manifest's `ui.parts.hide` and `ui.colors` are fixed when the plugin is
installed. A plugin that decides at run time, from its settings or the
person's theme, asks the same of the window with two calls under `ui.modify`:
`ui.hide_parts { "parts": ["composer.gif", "composer.sticker"] }` hides those
parts (the same closed list as the manifest's, with the composer's own
buttons, `composer.plus`, `composer.gif`, `composer.sticker`,
`composer.emoji`, and the panes `rail`, `sidebar`, `header` and
`account.panel`; `composer.input` and `composer.send` stay protected) in place
of its last list, `{}` showing them again; `ui.set_colors { "colors": {
"accent": "#7aa2ff" } }` lays colours over the person's theme by the manifest's
tokens, `{}` taking them back. Both are kept with the plugin's other asks
(`Slots::hidden_parts`, `Slots::colours`), so they go when the plugin stops
or is turned off where the person is, and one wrong id or colour refuses the
whole call. The window lays them over the manifests' overrides
(`plugins_ui::with_asked`) when it builds them again (`Effect::Interface`):
a part either hides is hidden, a manifest's colour wins over a call's, the
first plugin to set a colour wins, a colour that would leave text hard to read
is left out (`ui::unreadable`) and the protected screens (signing in, the
plugin questions, Settings > Plugins) keep the person's theme.

`ui.colors {}` answers the person's theme's colours by token, `#rrggbb`
(`#rrggbbaa` with an alpha), as the window last reported them
(`Action::ThemeColours`, whenever the theme changes) and before any plugin's
over them, so a plugin derives its own set from the theme the person chose.
It needs no capability.

### The tab strip

`ui.set_tabs`, with `ui.modify`, gives the window a row of tabs over the
conversation's header (or under its composer, `position: "bottom"`), as a
browser's and as ChannelTabs draws them, which the window draws in Yapfast's
own look (`plugin_tabs.rs`, `Slot::Tabs`, id `tabs`): the plugin lists the
tabs and the window does the rest.

```json
{ "tabs": [
    { "id": "t1", "label": "general", "room": "discord:1:2", "active": true },
    { "id": "t2", "label": "Ann", "room": "discord:@me:9", "compact": true },
    { "id": "t3", "label": "Quests", "icon": "star", "mentions": 2 }
  ],
  "bookmarks": [{ "id": "b1", "label": "rules", "room": "discord:1:3" }],
  "add_button": true, "numbers": "left" }
```

- **A tab** is `id` (the plugin's own, what its inputs name), `label`,
  `room`, `icon` (one of the kit's icons or a picture's `https://` address
  from the plugin's `images.web` hosts or Discord's CDN), `unread`,
  `mentions`, `compact` (the face alone, as the original's compact tabs),
  `active` (one at a time, lit on the raised ground with the accent round
  it), `closable` (false leaves its close button out), `tooltip` and
  `colour` (`#rrggbb`, its words and dot). A tab that names a `room` takes
  the room's own face (a channel's hash, a voice channel's speaker, a DM's
  avatar), unread dot and mention count from the window unless the plugin
  gives its own, so a strip of rooms is live without the plugin watching
  them.
- **The strip** is 36 px on the chat's ground with the header's line under
  it, its tabs 184 px wide at `width_percent: 100` (50 to 200; a compact tab
  is 44 px), and scrolls sideways when they outgrow the window (the wheel
  scrolls it). `add_button` puts a plus after the tabs; `close_buttons:
  false` leaves the X off every tab (a middle click still closes);
  `numbers` puts 1 to 9 on the first nine tabs, `left` of the face or
  `right` of the words, for the plugin's keybinds; `opens_rooms: false`
  leaves the opening of a tab's room to the plugin.
- **Bookmarks** are a second, lower row of pills (28 px) under the tabs, the
  same shape as a tab; their clicks are `tab_select` with `bookmark: true`.
- **What the person does** reaches the plugin as inputs of its own, each a
  gesture: `tab_select { id, bookmark }` (the window opened the tab's
  room already, unless `opens_rooms` is false), `tab_close { id }` (its X
  or a middle click; the strip keeps the tab until the plugin sets the
  strip again without it), `tab_reorder { id, to }` (dragged and dropped at
  index `to` among the tabs, before the strip changes; the drop's slot is
  marked in the accent while the drag is on) and `tab_add {}` (the plus
  button). A right click on a tab or bookmark opens the plugin's rows on
  the `tab` menu target, the tab's `id` as the target; the strip has no
  rows of Yapfast's own. Keybinds (Ctrl+W, Ctrl+Tab, Ctrl+1...) are the
  plugin's manifest `keybinds`, with their suggested keys, as any plugin's.
- One plugin's strip shows at a time, the first to set one; a plugin
  turned off where the person is shows none. The strip is the plugin's
  until `ui.clear_tabs`, a strip with nothing in it, or the plugin stops.
  `ui.set_slot` refuses the `tabs` slot: it takes tabs, not a tree.

### The column by the rail

`ui.set_column`, with `ui.modify`, gives the window a narrow column of the
plugin's own between the server rail and the channel list, as wide as the
rail and on its ground, drawn with the rail's own tiles (`plugin_column.rs`,
`rail::column_view`, `Slot::Column`, id `rail.column`), as BetterFolders
puts an open folder's servers in a bar of their own.

```json
{ "items": [
    { "kind": "folder", "id": "discord-folder:1" },
    { "kind": "divider" },
    { "kind": "server", "id": "1600000000000000001" },
    { "kind": "item", "id": "all-read", "label": "Mark all read", "icon": "check", "badge": "3" }
  ] }
```

- **A folder** entry draws the folder's face, open, over its servers as the
  rail nests them (its strip in the folder's colour), with every server's
  own icon, unread dot, mention count and voice speaker from the window.
  The folder stays closed in the rail while the column lists it (the rail
  reads its open folders less the column's), so its servers show once.
  `folder_faces: false` leaves the faces out and stands the servers as the
  rail's own (the original's "show the folder icon" choice).
- **A server** entry is one server's tile, by its bare id; **`divider`** a
  line; **an item** the plugin's own tile: its `label` (the initials on the
  raised ground), an `icon` as a picture's `https://` address, a `badge` of
  a few characters at its corner, `unread`, `selected` and `tooltip`.
- **Clicks** do what the rail's do and are told to the plugin: a server's
  opens the server (`column_click { entry: "server", id }`, the id bare),
  a folder's face toggles the folder as the rail's does (`entry:
  "folder"`), an item's does nothing but tell the plugin (`entry: "item"`).
  A server's right-click menu and middle click (mark read) are the rail's
  own. A real row of the column — a folder's face, a server in or out of a
  folder — drags as the rail's rows do, and a drop commits as a rail drop
  does (`FileServer`): beside the row it lands on, or into the folder it
  lands in the middle of. A folder member takes a drop above or below it
  even when `folder_faces: false` hides the folder's icon. The plugin's
  own `item` rows never drag. The plugin hears only the usual
  `folders_change` when a drop changes the list.
- The folders the person has open are told to plugins as `folder_toggle`
  events (`servers.read`), and `servers.folders` says which are `open`, so
  a plugin that keeps open folders' servers in its column hears each
  toggle and sets the column again.
- The column hides with no entries unless `keep_open`; one plugin's shows
  at a time. It is the plugin's until `ui.clear_column` or it stops.
  `ui.set_slot` refuses the `rail.column` slot: it takes entries, not a
  tree.

`ui.open_folder`, with `ui.modify`, opens or closes one of the rail's
folders (`{ folder, open }`) as the person's click on it would: the window
takes it once, keeps it in its layout, and tells every plugin `folder_toggle`,
so a plugin that closes other folders as one opens, or opens a server's
folder as the server opens (BetterFolders), does it with the rail's own
state. A folder the rail doesn't have is refused.

### The pane beside the conversation

A room a plugin shows in split view (`ui.open_beside`) is the panel a
thread opens in, and it stays beside the friends list and a call too, as the
owner's split view does. It keeps a width of its own (`split_width` in
layout.json), half the room beside the sidebar until its edge is dragged, and
a double click on the edge takes it back to half. Its head draws the
`aside.header` slot's buttons before its own More, Open in full view and
Close. `ui.mark_beside`, with `channels.decorate`, puts an 8 px dot in the
text's ink by its name (`thread::aside_view`) while any plugin asks for one.
`ui.focus_beside` moves typing between its composer and the conversation's
(`thread::plugin_focus`, which takes the ask once as the window syncs), and
the window tells the core where typing is as it moves (`Action::BesideFocus`,
`thread::tell_beside_focus`), which plugins hear as `beside_focus`.

A manifest's keybind may say `"scope": "window"`: its keys are left out of
the desktop's watcher and heard only while Yapfast's window has the keys
(`keybinds::window_keys`), and with `"when": { "beside": "split" }` only while
a room shows in split view, so keys every app uses (`Ctrl+Tab`, `Ctrl+W`) are
safe defaults. The window listens for keys only while one of them may run.

A manifest's `row_drags: ["beside"]`, with `channels.decorate`, arms a drag
on the sidebar's channel, thread and DM rows (`row_drag.rs`, from the owner's
split_drag): once the pointer has moved 8 px with the button down, a faint
copy of the row follows it and the conversation's right half shows a drop
zone with left and right arrows, lit while the pointer is over it, in the
theme's accent. Let go there and the plugin hears `row_drop { room, zone:
"beside" }`, its gesture; let go elsewhere or press Escape and nothing
happens. A channel dragged to rearrange the list shows the same zone once the
pointer leaves the list. The window follows the pointer only while a drag is
armed, and the first enabled plugin that names the zone takes it.

### Folding panes

`ui.fold_panes`, with `ui.modify`, folds the channel list and the member list
as the owner's folding panels did (`pane_fold.rs`). Folded, the channel list
is a sliver beside the rail (`sidebar/fold.rs`): each row keeps its place and
its icon, an unread channel's bright with the rail's notch at the edge and its
mentions counted on the icon's corner, a DM's picture at 24 px with its
status dot, up to three faces of who's in a voice channel under its icon and
then "+N" (a red dot on anyone sharing a screen, and by "+N" for someone
further down), and the open server's icon, or the logo on the DM home, where
the header was; headings and the filter go. The member list is its column of
faces, the theme's collapsed strip (`members.rs` `collapsed_view`). The
pointer resting on a sliver unrolls the pane after `open_ms`, over the chat
with the theme's raised shadow (`over`, `shadow`), its rows keeping their
width as it slides out over `animate_ms`; the channel list stays open while
the pointer goes back over the rail, and either folds `close_ms` after the
pointer leaves. Its foot (the account, the call's dock) folds with the
channel list and comes back under it unrolled. A pin at the top of each,
while it's unrolled or pinned, keeps it open and taking its room; plugins
hear `pane_fold` as it unrolls, folds, is pinned or unpinned, and
`ui.pin_pane` pins it from a keybind. The window reports what the theme keeps
from folding (`Action::FixedPanes`), which the call's answer names. A plugin
turning off, or its look turned off on its page, unfolds both.

`ui.hide_parts` takes `members` too: the member list pane goes, its header
button staying.

## Slots

[`plugins/slots.rs`](../../crates/yapfast-plugins/src/slots.rs) keeps what
plugins draw, in `AppState::plugins`, which is `None` with no plugin enabled.
The plugin runtime changes it by sending `Event::PluginSlot` with an `Output`:
`SetSlot` and `ClearSlot` for a slot, and `Decorate` for what a plugin draws
under a message. The same tree again changes nothing. `Reach::of` sends that
event to `show_plugin_slots` alone, which builds again only the slots whose
count of changes moved, and only the message rows whose decorations changed.

| Slot | Id | Where | Draws | Plugins shown | Tree |
| --- | --- | --- | --- | --- | --- |
| Banner | `banner` | A strip across the top of the conversation, under Yapfast's own notices and drawn as they are (`banners::strip`): the notice's mark, the drawing, Dismiss | Any widget | 4 | 256 |
| Toast | `toast` | A card of its own floating in a corner of the window, over everything but dialogs (Settings › Plugins › Advanced › Toasts: corner, order, how many at once, how long), one per `ui.toast` (keyed by `Tree::subject`, at most `slots::TOASTS_EACH` per plugin); a tree drawn with `ui.set_slot` is one more card. Gone after the person's time (6 s unless changed; held while the pointer is on the toasts), or when closed or taken back; the plugin hears `dismissed` when its last one goes | Any widget | all (the window shows as many as chosen, "+N more" for the rest) | 64 |
| Composer | `composer` | Beside the composer's GIF, sticker and emoji buttons, an icon button drawn as theirs (`composer::composer_face`: 32 px, a 22 px glyph in the secondary ink, the text's ink while `selected`), words as a ghost button | 3 buttons | 4 | 64 |
| Hover bar | `message.actions` | On a message's hover bar, before More, in the open channel, an icon button drawn as Reply is (`hover_bar::bar_button`: 32 px, a 20 px glyph, the theme's `actions-hover` wash; the text's ink while `selected`), words as a ghost button | 2 buttons | 2 | 64 |
| Message | `message` | Under a message's text, attachments and cards, before its reactions | Any widget | — | 64 |
| Dialog | `dialog` | Over the window, modal, drawn as Yapfast's own dialogs: the first row's title (or heading) on the first line with the close button, else the plugin's name; the body's plain words in the secondary ink; the kit's scroller. One per plugin, so another replaces it, and one shown at a time. Escape always wins: one the person closed can't come back for 3 seconds without a click of theirs, and after three closed inside a minute every later one needs the click (`ui.open_dialog` in abi.md). `ui.open_dialog` with `lock` (under `ui.lock`) draws it without the close button and keeps Escape and clicks outside from closing it (`Tree::lock`), until the plugin clears the slot or is turned off; the Settings layer lies under it, so a locked dialog covers Settings too, and the review says so | Any widget | 3 | 256 |
| Profile badges | `profile.badges` | On the open person's card, under their own details and above its notes: a drawing of pictures alone (images, icons) is a row of 20 px badges in Discord's badge pill as the person's own are, each saying its words and plugin on hover; anything else is drawn as it is, its plugin named on hover | Any widget | 4 | 64 |
| Message menu | `menu.message` | A message's right-click menu: each button a row, after Yapfast's, one line over the plugin's rows, its icon beside it (the Plugins glyph when it names none, so it stands as Yapfast's icon rows do), each toggle a row with a checkbox at its end, a danger button a danger row, its plugin's name under it only where another row has its words. A picture's and a sticker's plugin rows go with these, at the menu's end. All plugins' rows are one section under one line; past the few a menu shows (Settings, 6 by default) the rest fold under *N more from plugins*, which opens them inline; pinned rows always show | 4 buttons or toggles | 4 | 64 |
| Person menu | `menu.user` | A person's menu, the same way | 4 buttons or toggles | 4 | 64 |
| Profile section | `profile.section` | On a person's card and full profile, after Yapfast's own sections (Member Since, Roles, the note), each one of the card's own sections (`profile::body::section_box`): its title, as written, in the card's ink (a theme's section frame round it), the drawing's first row when that is a title, heading or caption alone, else the plugin's name; in the card's own inks on a person's profile colours | Any widget | 4 | 256 |
| Voice panel | `voice.panel` | In the voice panel over the account while in a call, on a line under Yapfast's buttons | 3 buttons | 4 | 64 |
| Account panel | `account.panel` | Over the account at the sidebar's foot, always shown, in or out of a call: on the voice panel's ground, 12 px in with a line under it, as Vencord's players there, the plugin named in a tooltip beside it: a small player, a status, buttons | Any widget | 2 | 64 |
| Side panel | `aside` | Beside the conversation, where a thread or the member list shows, as wide as the thread's panel and on its ground and edge (so a theme and the see-through window colour it the same): a head with the drawing's first row when that is a title or heading (else the plugin's name) and Close, whose tooltip names the plugin, over the drawing, which scrolls. Yapfast's search, a thread and a room beside come first; closing it sends `dismissed`. Its widgets' subject is the open conversation | Any widget | 1 | 256 |
| Beside header | `aside.header` | In the head of the pane beside the conversation while it shows a room in split view (`ui.open_beside`), after the room's name and before the pane's own More, Open in full view and Close, an icon button drawn as theirs (`look.icon_button`, its tooltip under it; the text's ink while `selected`), words as a ghost button; its widgets' subject is that room, so Swap sides (`arrows-left-right`) acts on it. Not drawn over a thread | 3 buttons | 2 | 64 |
| Add Friend | `friends.add` | On the friends list's Add Friend page, under the username's box, as Discord's own sections there: a line over each, its title (the drawing's first row when that is a title, heading or caption alone, else the plugin's name) in the page's heading ink, over the drawing; the page scrolls once they outgrow it. Its widgets' subject is empty | Any widget | 4 | 256 |
| Tab strip | `tabs` | Over the conversation's header (or under its composer): the tabs a plugin lists with `ui.set_tabs`, drawn by the window ([the tab strip](#the-tab-strip)); `ui.set_slot` refuses it | Tabs | 1 | — |
| Column | `rail.column` | Between the rail and the channel list: the folders, servers and items a plugin lists with `ui.set_column`, drawn as the rail's tiles ([the column by the rail](#the-column-by-the-rail)); `ui.set_slot` refuses it | Entries | 1 | — |
| Channel rows | `channel.rows` | Marks on the channel list's rows and the people under a voice channel, from `ui.mark_row` and not a tree ([Marking the channel list](#marking-the-channel-list)); `ui.set_slot` refuses it, and its buttons' presses come from it | Badges, a tooltip, 3 buttons | — | — |
| Call controls | `call.actions` | In a call's controls, after a line, before Leave, an icon button drawn as Mute is (`controls::round_button`: 52 px round, a 22 px glyph in the text's ink, the live wash while `selected`) | 2 buttons | 2 | 64 |
| Picker tab | `picker.tab` | A tab of the composer's emoji and sticker picker, named by the plugin, after Yapfast's three, its drawing from the panel's edge | Any widget | 4 | 256 |
| Settings page | `settings.page` | The plugin's own page under Settings → Plugins ([settings](settings.md#a-plugins-own-page)) | Any widget | its own | 256 |
| Sidebar banner | `sidebar.banner` | In place of a server's banner over its channels, for the plugin whose manifest replaces it | Any widget | 1 | 64 |
| Account | `account.identity` | In place of the account's name over the voice panel, the same way | Any widget | 1 | 64 |
| Welcome | `timeline.intro` | In place of a channel's or server's welcome at the top of its history, the same way | Any widget | 1 | 64 |

*Plugins shown* is how many plugins a slot shows at once (`Slot::most_plugins`):
the first to draw there show, and the others' trees wait until one of them goes,
so no crowd of plugins pushes Yapfast's own controls away. A slot of buttons
keeps that many of one plugin's buttons (`Slot::buttons_each`) and drops the
rest of its tree. *Tree* is the most rows and cells the slot takes. Every surface
names the plugin, without a caption a native surface doesn't have: a notice's
Dismiss and a dialog's close button say it in their tooltips, as a button and a
picker's tab do, a drawing under a message once the pointer rests on it, a menu
row under its label where another row has its words, and a profile section in
its title when the drawing gives none. **Name the plugin over what it draws** in
Settings → Plugins → Advanced (`plugin_credits`) puts a small *Name plugin* line
over drawings under messages, notices, dialogs and picker tabs as well. With no plugin enabled `AppState::plugin_slots`
is `None` and each surface pays one test of it.

The header buttons and rail items of a manifest, and the member list's badges
(`member.decorate`), are slots of their own kind, above; the slots' ids are
dotted names of where they are, as the theme system's named parts will be, so a
slot and the part around it can share one.

### How a plugin draws

A guest asks with `ui.set_slot` and `ui.clear_slot`; `ui.notice` is the
same thing in one line, and `ui.open_dialog` is `ui.set_slot` on the
`dialog` slot. A notice is the strip Yapfast's own notices are: the notice's
mark (the warning triangle in the accent) unless the drawing starts with an
icon or a picture of its own (a text cell naming an icon, an image, a list row
with a picture) or is more than a line of words, the drawing (a framed row in
it drawn without its card, as a notice has none) with its words at 15 px, and
Dismiss, whose tooltip names the plugin. Yapfast's warning about a plugin and
Discord's rate limits is the first of them.

A toast (`ui.toast`) is a card of its own (`plugin_toasts`): the bridge makes
its tree (an image cell for the picture, so the window fetches it as any
plugin picture, and one text cell; when another plugin gates toasts with
`toast_pre_show` the drawing waits for that chain's answer, up to 150 ms, and
is changed or dropped as it says) and sets `Tree::toast` to the rest
(`ui::ToastCard`: title, from, avatar, icon, time) and `Tree::subject` to the
toast's name, its `key` or a count, so the toast slot keeps one drawing per
toast. The window draws each in the theme's `toast` surface (its paint, else
the menus' ground; radius, border, shadow, inset, width and text colour; its
art and glass through `theme_art::surface`), the picture round at 36 px (the
initial on a tint until it comes), the title in the `names` role, where it's
from in `small` and muted, and the words in `body`, cut to three lines with
"…". They come and go in the theme's popup motion (a slide from their edge
and a fade; a fade alone with Reduce motion or a fading theme), and the
pointer on any holds every clock. A toast that names a `room` or an `id`
(`ui::Click` on its tree, set by the bridge) takes a click anywhere but its
X: `Input::Clicked`, which opens the room (`JumpInRoom` with a `message`),
clears that toast and hands the plugin
`clicked`. `notify.send` takes the same two; its `Alert` carries a
`PluginAlert`, and the shell hands the notifier a name of its own
(`yapfast:plugin-alert:<n>`) in place of the room, so the click comes back to
the plugin that sent it and to no other. None of them needs a capability: a slot is a
plugin's own surface, and only changes to Yapfast's own interface need
`ui.modify`.

The bridge in [`plugins/bridge/`](../../crates/yapfast-plugins/src/bridge/)
answers the call, not the interface, so a guest never waits on a frame:

- **The tree is checked first.** `Tree::parse` refuses one over the cap or an
  interactive cell without an id, and the answer says why in words a plugin's
  author can act on: *"the tree can't be drawn: it has 80 rows and cells, over
  64"*.
- **A slot this build has no place for is refused, not dropped.** `panel`,
  a name this build doesn't have (the side panel is `aside`), answers *"Yapfast has no slot called `panel`;
  the slots are banner, toast, composer, …"*, naming them all, and the
  `message` slot answers that what a plugin draws under a message is a
  `message.decorate` answer, not a slot. A tree is checked against its slot's
  limits (`Slot::limits`).
- **Drawings are coalesced to a frame and capped at ten a second per plugin.**
  A plugin that draws on every event costs one update per frame: the last tree
  for a slot (or for one decorated message) replaces the one before it, and a
  plugin that keeps drawing waits out a 100 ms window between frames. Nothing
  reaches the interface while nothing is queued, so an idle plugin wakes no
  timer.
- **The interface touches only what changed.** The application keeps the trees
  in `Slots`, which counts changes per slot, and `show_plugin_slots` builds
  again only the slots whose count moved; the same tree again changes nothing
  and draws nothing.
- **What a plugin drew goes when it stops running.** Turning it off, suspending
  it after three faults, and installing or uninstalling anything take its trees
  away, because a plugin that isn't running shows nothing. An instance evicted
  for being idle keeps them: it is still enabled, and draws them again — or
  doesn't — the next time it runs.

A message's decorations are in `MessageRow::plugin`, one field: an empty
model unless a plugin decorated that row, so a timeline without plugins
carries one empty model per row. `Slots` keeps the decorations of the last
512 messages decorated and drops the least recent, and a decoration is keyed by
the plugin and the message and by nothing else.

Every time the set of rows on screen changes, the plugin is asked again about
the rows that are there: a row that scrolls away and comes back is asked about
anew, and so is one the 512 dropped. A row the plugin was asked about under a
second ago, with the same text and the same enabled plugins, is skipped, so a
scroll asks about the row it brought on screen rather than the forty that
stayed; the bridge keeps that second per question, by a hash. What no pass asks about is a message that
changed while it stayed on screen — an edit, or a plugin's own retention of a
deleted one — so a row keeps the decoration it was first given until something
moves the rows under it. Rows of the thread beside a channel aren't decorated
at all: the thread's rows are built from their own timeline, which nothing asks
the runtime about.

Settings → Plugins is
[`plugins.rs`](../../crates/yapfast-iced/src/settings/pages/plugins.rs): the
helper's state, a row per installed plugin and the switch that runs it, from
`Application::plugins_page` and back as a `page::Request`. Every surface a
plugin draws is in that window: its settings form and page, each of the
fourteen slots ([`plugin_slots.rs`](../../crates/yapfast-iced/src/plugin_slots.rs),
drawn with `plugin_tree`), its rail items and header buttons, and its menu rows. The
colours it gives code blocks are drawn in its tones (above). The core keeps what
they all draw in
[`slots.rs`](../../crates/yapfast-plugins/src/slots.rs) and
[`ui.rs`](../../crates/yapfast-plugins/src/ui.rs).

**Pictures that are buttons, frames and pixel art.** An `image` or a `tile`
takes `crop: [x, y, width, height]`, the part of its picture shown in the
picture's own pixels, so one atlas holds a whole sprite sheet; `pixelated:
true`, drawn pixel-sharp; `width` and `height`, 8 to 512; `selected: true`,
on the chosen ground (a tile) or with an accent ring (an image); and `hover_src` or `hover_crop`, another picture or
another part of the same while the pointer is on it. With an `id` it is a
button: a press reports `{ id, value: id }` as a button's does.

An `image` cell's `src` may be an `https://` address on one of the hosts the
manifest's `network` lists, for a plugin that holds `images.web`. The window
never fetches it: it asks the bridge, which makes the request through that
plugin's network gate, as `http.fetch` would and never with a question to the
person, at most 752 KiB of it (what one answer carries), and decodes it on a
blocking thread to at most 512 px a side. The core keeps the last 48 pictures
(`WebPictures`), each asked for once, and forgets a plugin's when it stops. The
cell shows *Loading picture…*, or its own words, until it arrives, and its
words if it never does, on a faint wash that shows on any ground. A round
picture with words (an avatar) shows Yapfast's own avatar without a picture
instead, as a list row's missing picture does: the first letter of its words in
white on the tint those words pick (`pictures::initial_face`).

A `src` on Discord's own CDN (`cdn.discordapp.com`, `media.discordapp.net`: an
avatar `people.get` gave, a server's icon) needs neither: the window asks the
core's picture store for it with the avatars on screen (`plugin_slots::cdn_pictures`),
through Yapfast's own session, and shows it while the store holds it
(`Source::discord_cdn`).

What the person does goes back as `Message::PluginAct`, which keeps what only
the window keeps ([What the window keeps](#widget-trees)) and hands the rest to
the runtime as `Input::Widget`: the plugin, the slot, the cell's id, its value
(`true` or `false` for a toggle, the option, the text, the number, `#rrggbb` for
a colour; nothing for a button) and its subject: the message a widget is drawn
on or a message menu's row is about, the person of a person menu or a profile,
the call's channel for a voice panel or call button, or the open conversation. Closing a notice, a toast or a dialog sends
`Input::Dismissed`, which takes it away at once and then reaches the plugin.
Both go to `yf_input` the way a menu row's choice does, and neither comes back.

## The overlay

A plugin with `overlay` draws a free-floating layer of its own pictures over the
whole window, as a cat that follows the pointer is drawn: `overlay.set` says
what the layer shows, each sprite one of the package's picture assets at a place
in the window's logical pixels, with a size, the part of a sheet of frames to
show and an opacity if it wants, and how many frames a second it wants to be
asked for, up to 60.

```json
{ "fps": 12, "sprites": [
    { "id": "neko", "image": "cat", "x": 412, "y": 300, "crop": [64, 0, 32, 32],
      "width": 32, "height": 32 } ] }
```

Each frame comes to `yf_input` as `{ "kind": "overlay_frame", "at_ms": …,
"pointer": [x, y], "width": …, "height": … }`, the pointer left out while it is
outside the window, and the plugin answers it with its next `overlay.set`. A
frame isn't sent while the one before is unanswered (for a second at most), so
a plugin slower than its pace gets frames at its own rather than a queue of
them. It costs little by construction:

- **Nothing is drawn while nothing shows.** With no plugin showing an overlay
  there is no layer at all, and `overlay.clear`, or the plugin stopping, takes
  one away.
- **Nothing ticks while nothing moves.** `fps: 0`, the default, asks for no
  frames: a layer that stands still costs no redraw and no call. A cat that
  falls asleep sets it to 0 and back when the pointer moves.
- **The pace is the window's.** An empty widget at the top of the layer hands
  each plugin its frame when a redraw reaches it and asks for the next redraw
  at the fastest pace asked; handing a frame publishes no message, so it
  rebuilds nothing, and a window that isn't shown draws nothing and ticks
  nothing. The pictures are read once each.
- **Clicks go through.** The layer takes no event, so everything under it
  works as if it weren't there, except a sprite the plugin made
  `"clickable": true`, which comes back as `{ "kind": "overlay_click", "id": … }`.

The layer is over everything plugins draw and under Yapfast's own questions:
the leaving dialog, a plugin's site question and the MFA prompt are never
covered. At most 64 sprites a layer.

### Named parts

A tree is drawn as a part when its plugin's manifest names one for its slot
([manifest](manifest.md#named-parts)). The bridge decides which, not the tree:
`ui::part_id` takes the name `ui.set_slot` asked for, or the first the manifest
gives the slot, and refuses a name the manifest doesn't give that slot with the
reason, as it refuses a tree. The name rides on the tree as `Tree::part`,
`<plugin-id>/<name>`, which a tree's JSON can't set, and `Slots::part` answers
which slot a named part is drawn in, or `None` while none is on screen. The
same tree under another name is a change, since a theme may draw it
differently.

In the window, `PluginPart` carries it as `part-id`, empty for a tree no
manifest named, and `PluginWidgets`, `PluginBanner`, `PluginToast` and
`PluginDialog` expose it as an `out` property of the same name. That is the
whole hook: nothing draws differently for a name, so a part looks exactly as an
unnamed tree does until a theme styles it, and a plugin that names nothing
costs one empty string per tree.

`slots.json` beside a manifest in `YAPFAST_PLUGINS_DIR` stands in for the
runtime, for trying widgets without writing a `.js`: an object from a slot's
id, or `message:` and a message's id, to a tree, shown as the plugins load.
Its trees go through the same checks, and each is the first part its manifest
names for its slot. [`testing/plugins/widgets`](../../testing/plugins/widgets)
shows each widget that way.
