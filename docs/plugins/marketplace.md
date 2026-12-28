# The marketplace

The marketplace is a git repository. There is no server, no API and no account:
browsing fetches the registry the way installing fetches a plugin, reads JSON and
pictures out of it, and keeps nothing once Settings → Plugins is closed.

```
yapfast-plugins/
  plugins/com.example.word-filter.json   one entry per plugin or theme
  icons/com.example.word-filter.webp     128×128, at most 24 KiB
  index.json                             what the repository lists, built by CI
```

The registry lives at <https://github.com/yapfast/plugins>. A build can
be pointed at another one with `YAPFAST_PLUGIN_REGISTRY=<url>`, which is how a
registry is tried before it is published, and how the tests reach a repository on
this disk (`file:///…`).

## Nightly compatibility

The default registry serves API 2. Earlier nightlies reject this index when
refreshing the marketplace. Their installed API 1 plugins can still run.
After updating Yapfast, those plugins appear suspended until replaced with
API 2 versions. Keep the existing installs and update them in place to
preserve settings and storage. An install from
`https://github.com/6gah/yapfast-plugins-catalog`, where this registry was
before, updates from the new address. That one address is the only exception to
an install keeping its source: a fork or a branch you named updates from
itself. See [the upgrade guide](sdk.md#migrating-an-api-1-package-or-catalog).

## What a listing promises

An entry pins one commit and the SHA-256 of the module at that commit, names the
public `source` a maintainer read, and carries the manifest's own words so that
browsing reads one repository:

```json
{
  "api": 2,
  "id": "com.example.word-filter",
  "name": "Word Filter",
  "version": "1.4.0",
  "description": "Hides words you'd rather not read.",
  "authors": ["Ada"],
  "repo": "https://codeberg.org/ada/word-filter",
  "path": "",
  "rev": "051b765bb6abe4fe95d5e4f489f03ad7b137edbc",
  "sha256": "0c1779c48f56f94b3e3624d76f55e38215870c59ccb3d41f6ba8b2bc22f218f5",
  "category": "Chat",
  "tags": ["filtering"],
  "source": "https://codeberg.org/ada/word-filter",
  "license": "MIT",
  "icon": "icons/com.example.word-filter.webp",
  "permissions": {
    "capabilities": ["messages.read", "messages.intercept"],
    "network": ["api.example.com"]
  }
}
```

| Field | What it is, and what is refused |
| --- | --- |
| `kind` | `plugin` or `theme`. An entry without one is a plugin, so a registry written before themes still reads; a kind this Yapfast doesn't know is refused rather than listed as a plugin. |
| `api` | The plugin API version. Names another one and the entry isn't read. |
| `id` | Reverse-DNS, the plugin's own id. It is the entry's file name: `plugins/<id>.json`. |
| `name`, `version` | What the row shows. They are the manifest's, and CI compares them. |
| `description`, `authors`, `category`, `tags` | What the card and the plugin's page show. The category is one of Browse's chips ("fun" and "Fun" are one), and the search looks at the tags too. |
| `repo` | The repository the plugin installs from: `https`. `file` is for development only. |
| `path` | The folder inside it holding `yapfast-plugin.json`, empty for the root. It can't be absolute or climb out with `..`. |
| `rev` | The pin: the full 40-character commit. A branch or a short id leaves nothing to check an install against. |
| `sha256` | The SHA-256 of the module at that commit, in lowercase hex; for a theme, of its `theme.json`. |
| `source` | The public link a maintainer read. It must name `repo`, or the folder or ref in it: review read the code that is installed. |
| `license` | An OSI-approved license, as SPDX writes it: `MIT`, `Apache-2.0`, `GPL-3.0-or-later`, `MIT OR Apache-2.0`. The manifest's `license` must be the same. |
| `changes` | Optional: one line on what this version changed, at most 200 characters (the first line is kept, and a longer one is cut with an ellipsis). A plugin installed from an older commit shows it on its row and in the update's review as *What changed*; without it they say only the two versions, `1.0.0 to 1.1.0`. |
| `icon` | `icons/<id>.webp`, a 128×128 WebP of at most 24 KiB, in the registry itself. Pointing at an image host is refused: browsing contacts one repository, and no plugin author learns who is looking. |
| `permissions.capabilities`, `permissions.network` | What the plugin reaches, which is what the row sums up as `messages, 1 host`. A bare `*` host is refused; a wildcard is `*.example.com`. A theme has no code, and a theme entry that asks for either is refused. |
| `ported_from` | Optional: the plugins it ports, `[{ "mod": "Vencord", "name": "ViewIcons", "url": "..." }]`. Add plugin → From another client matches another client's plugins by these names (ignoring case, spaces, `-` and `_`); a `mod` that isn't Vencord, Equicord or BetterDiscord is kept and never matched. |
| `import` | Optional: how another client's saved settings become this plugin's. `names` lists, per mod, names that client stores it under when they differ from `ported_from`; `settings` maps, per mod, their setting key (a dotted path into a BetterDiscord plugin's config) to a key of the manifest's `settings`, as is or through a transform (`map`, `colour`, `list`, `rows`, `not`, `scale`, `number`, `join`, `replace`); `"Equicord": "Vencord"` reuses a map. Each value is still checked by its setting's own rules when it is brought over, and an `import` this Yapfast can't read loses only the map, never the listing. |

### Themes

A theme is listed by the same registry, in the same `plugins/` folder and the
same `index.json`, as an entry with `"kind": "theme"`. It has no module and no
manifest: `rev` pins its commit, `sha256` pins its `theme.json`, and `id` is the
id that file declares. Everything else is a plugin entry's, except
`permissions`, which a theme leaves out. Settings → Plugins lists only plugins;
the catalog keeps the theme listings beside them, marked by
`Listing::kind`, for the page that installs themes.

## The index

`index.json` says what the repository lists. CI builds it from the entry files:

```json
{
  "api": 2,
  "plugins": ["com.example.word-filter", "org.example.timestamps"],
  "delisted": [
    {
      "id": "org.example.leaky",
      "reason": "it uploaded the messages it read",
      "security": true
    }
  ]
}
```

The `plugins` array is required and can be empty, including when the last
plugin has been delisted. Duplicate and invalid ids are refused.
A delisted entry is one whose file was removed and whose id moved
to `delisted`. One with `security: true` was taken down because running it can't be
trusted: a person who has it is told so, with a line offering removal, the next
time they open the page. One delisted for another reason — abandoned, renamed —
is simply not listed.

Settings → Plugins → Add plugin → From another client recognizes Equicord's
NormalizeMessageLinks as built in. Copy Message Link already uses
`discord.com` for Discord messages. You can uninstall the retired plugin.
Links you type into a message stay as you wrote them.

## Review and CI

*Reviewed* is a person's claim, and the repository is where it is made. A pull
request adds one entry and its icon, and CI runs:

```
cargo build --profile fast -p yapfast-plugin-host
target/fast/yapfast-plugins verify-entry plugins/com.example.word-filter.json
```

`verify-entry` checks what a machine can check (a theme's entry: the first
three, then `theme.json`'s hash and id in place of 4 to 6, then the icon):

1. the schema, the entry's file name against its `id`, the API version;
2. an OSI-approved `license`, and a `source` that names the repository;
3. the commit: it fetches `repo` **at `rev`**, exactly as an install does, and
   refuses a repository that gives another commit;
4. the hash: it hashes the script the manifest names and compares it with
   `sha256`;
5. the manifest: schema, limits, QuickJS syntax without running the script, and its permission hosts,
   where a bare `*` never gets past `HostPattern::parse`;
6. what the page will show: the entry's name, version, capabilities, hosts and
   license must be the manifest's;
7. the icon: a 128×128 WebP of at most 24 KiB, read from its header rather than
   decoded.

What no machine does is read the source. **A maintainer reads the code at
`source` and its permissions before merging**, for every new entry and every
updated pin — an update re-pins `rev` and `sha256`, so it is a new review. That
reading is what *A marketplace maintainer read its source* on the plugin's page
and the review dialog's *Reviewed* line stand for. A URL install shows *Unreviewed source* instead, because nobody read it.

The registry is a repository like any other: merging the pull request publishes
the entry, and taking an entry out of `index.json` delists it.

## What Yapfast does with it

**Browsing.** The catalog is read when the page opens, once per time it is open,
and it is held in memory only while the page is open. `Request::Close` drops
the catalog, its entries and icon bytes from memory. The last successful
snapshot is streamed to disk if it fits within 8 MiB. Opening the same
registry within one minute reads and validates that snapshot without a
Git fetch. An expired, unreadable or mismatched snapshot causes a fresh
fetch. Explicit retries and refreshes always fetch Git, and opening a
cached copy preserves its original age. A
registry that arrives after the page closed can update the disk snapshot and
is dropped from memory. Each icon is decoded once the catalog is read, for
the plugins the page shows (so a search or a category that narrows the list lets
go of the rest's, and the page's closing lets go of all): the card
carries an address of `plugin-icon://<id>`, the picture store asks for it like any
other picture, and the application decodes it from the catalog's own bytes at that
moment.

**A copy that has aged.** An update goes by the commit the registry pins now, not
the one it pinned when the page opened. *Update* and *Update all* read the
registry again first when the copy is a minute old or more (once, whatever the
number of updates pressed meanwhile; the list keeps showing the old copy until
the new one lands, and if the second read fails the update goes by the old copy
and says so). A window that comes back to the front with the page open reads a
copy five minutes old or more again. The registry is a git repository fetched by
the helper, so there is no web cache in front of it to get around; the entry's
pin and hash checks are the same ones, against the newer entry.

**Installing.** *Install* fetches the entry's pinned commit through the
same helper an install from a link uses, then compares what came back with the entry: the
commit and the hash of the module. A repository that changed under its pin is
refused, in a sentence saying so, and nothing is installed. What is installed is
the directory `store/<sha256>/`, the lock entry, and the reviewed dialog's
permissions, as for any install. On the plugin's own page, which lists what it
can do beside the button, Install shows no review of its own
(`Request::InstallRead`) unless there is something the page didn't say: the plugin
came back asking for more than its listing, wants more memory than usual, or needs
a plugin that isn't installed. One that asks for a powerful permission or could hold
messages back is always reviewed.

**Updating.** A new registry commit can change a plugin’s manifest or assets
even when the version and JavaScript bundle stay the same. Yapfast offers the
update and keeps the installed pin until the whole package has been fetched,
checked and installed. An older version is skipped. Adding a capability, host,
memory allowance or permission to block messages opens the review again.
*Go back to* the version before, in the menu on its page, restores that package.

URL installs keep their repository, chosen branch or tag, and subfolder.
Yapfast checks that the returned plugin has the requested id before installing
an update. A listing for a different source or folder cannot redirect it.

## What is not there yet

- After the snapshot expires, browsing fetches the registry even if its
  `HEAD` is unchanged. The helper has no remote-refs query yet.
- URL installs have no daily remote-ref check, so an update there is asked for
  rather than offered: the row has no *Update* until the person asks for one.
- **Updates.** A plugin installed from the marketplace whose entry now pins another
  commit has an update: *Update* on its Installed row, its card and its page,
  which has the entry's `changes` under *What's new*. *Update all* on the
  Installed tab updates, one after another, those that ask for nothing the person
  hasn't already given (no new capability, host or memory); a plugin that asks
  for more shows its review, which ends Update all, and the rest are updated from
  their rows. An update keeps the plugin's switch and its settings, which sit
  outside the version it replaces.
- Auto-update for marketplace plugins is not implemented, and nothing offers it
today: every update is a click, and an install that follows a registry's pin on
its own would be a new setting rather than something the page already carries.
- The registry repository itself is not in this repository: the schema, the
  validator and the checks above are what this tree ships.
- Nothing signs the registry itself. An entry pins a full commit and its
  module's SHA-256, so a listed plugin can't change under Yapfast, but whoever
  controls the registry repository chooses which commit and hash are listed.
  A key shipped in Yapfast that signs `index.json` and its entries is the
  follow-up.
