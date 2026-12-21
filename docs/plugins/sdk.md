# Writing a plugin

The [SDK guide](../../sdk/README.md) includes a typed message hook, settings,
UI, storage and testing examples. Run these commands from the Yapfast checkout
to create a TypeScript project. The local SDK works before publication.

```sh
bun sdk/cli/main.ts init ../my-plugin
cd ../my-plugin
bun install
bun test
bun run build
bun dev
```

Load the generated `dist` folder in Settings → Plugins. Run `/myplugin` and
edit `src/plugin.ts`. For JavaScript without a build, use
`bun sdk/cli/main.ts init ../hello-js --js` and load that folder directly.

**Only run the CLI on trusted source.** Bun imports a TypeScript definition to
generate its manifest. Its top-level code runs with your developer account's
permissions. For installed third-party plugins, use the app's installation flow.

## Existing projects

Start with [Ping](../../plugins/ping). Copy its folder, change the id, name and
command in [the manifest](manifest.md) and edit `plugin.js`. Choose **Load
folder** under Settings → Plugins. The development session watches the manifest
and the script it names. For an ordinary install select the JavaScript file
beside its manifest, then enable the plugin.

## JavaScript

A plugin is one UTF-8 function body with a lexical `yapfast` argument. Register
once during evaluation. Include only the callbacks you handle.

```js
yapfast.register({
    command({ name }) {
        return { notice: { text: "You ran /" + name } };
    },
    event({ events, results }) {
        for (const event of events) {
            yapfast.post("log", { level: "info", message: event.kind });
        }
    }
});
```

List triggers such as `command` or `event:message_create` under `activation.on`
and declare the permissions each action needs. See [the callback and host
payloads](abi.md#the-payloads). `call(method, payload)` returns a tagged answer.
Check for `"unsupported"`, `denied` and `error` before using `ok`. For a
`pending` answer, match its tag against `String(result.call)` in a later
`event` batch. `post` sends a request without waiting for a response.
The parent authorizes requests against the calling plugin's identity, grants
and any user gesture the action requires.

Handlers run synchronously. Return an ordinary JSON value or nothing.
Promises and queued jobs are unsupported. Use host timers and results for
delayed work. There is no module loader, DOM, Node, Bun, filesystem or
network API. Bundles cannot include imports that require a runtime resolver.
Custom RPC handlers live under `exports`, for example
`exports: { echo(base64) { return base64; } }`. Keep binary values in
standard padded base64 and service ids as strings.

## TypeScript

[Signature](../../plugins/signature/plugin.ts) signs drafts and draws a
toggle. [Copy User Mention](../../plugins/copy-user-mention/plugin.ts) responds
to a menu gesture. Both use [the typed SDK](../../sdk/index.ts). The SDK types host method
names, request and result pairs, event kinds, hook subjects and widget trees.
See [the ABI](abi.md) for authorization, scheduling and payload details. The SDK and bundler are author tools only.

Run these commands from the repository root with Bun 1.4.3 and TypeScript 5.9.3.

```sh
bunx --package typescript@5.9.3 tsc -p sdk
bun sdk/build.ts plugins/signature/plugin.ts
bun sdk/build.ts plugins/copy-user-mention/plugin.ts
```

The build writes a single minified, self-contained `plugin.js` beside each entry.
Use explicit strings for handler and command names. The bundler can rename
local functions and classes.
Ship the bundle, manifest and named assets. Rebuild after edits and
[test in the actual worker](testing.md). The bundler does not validate
QuickJS behavior. Direct JavaScript works without any build tools.

## Validate a generated project

Set `YAPFAST_PLUGINS` to the absolute path of the matching `yapfast-plugins`
binary or put the binary on PATH. In the generated project, run `bun run check`.
This builds the bundle, runs `check-manifest` with the install parser and
activates it in the real QuickJS worker without a live account. Unavailable
parent services return `"unsupported"`. Run `bun run pack` to archive only
the bundle, manifest and named assets. Nothing is uploaded.

## Maintaining the SDK

The [generator](../../scripts/sdk-types) mirrors the API crate's named records,
event and hook permissions, method names and widget types. Run `scripts/sdk-types`
when changing those contracts. Review the [request and response map](../../sdk/src/methods.ts)
and [event payloads](../../sdk/src/wire.ts) against the implementation. These
associations are maintained by hand. CI checks the generated file, type tests,
mock tests, documentation and packed starters.

```sh
cd sdk
bun install --frozen-lockfile --ignore-scripts
bun run check
bun test tests
bun run docs
bun pm pack
```

Open `target/sdk-docs/index.html` under the repository root for the searchable
reference. With the fast worker built, run `python3 -B sdk/tests/smoke.py`
from the repository root to exercise the SDK archive in fresh projects.
The separate [create-yapfast-plugin](../../sdk/create-yapfast-plugin/package.json)
launcher depends on the matching SDK version. It is for use with `bun create`
after both packages have been published.

## State and resource limits

Each active plugin has an independent heap. The scheduler may evict the
instance between calls. Use `storage` for durable values and settings for user
preferences. On an orderly replacement, `deactivate` can return
`{ state: "..." }` for `activate`. Crashes can skip that handoff. Keep work
within the [deadlines](host.md#deadlines) and [memory limit](manifest.md#limits-a-manifest-may-ask-for).
Handle large operations in bounded batches.

## Migrating an API 1 package or catalog

API 2 replaces the Wasm guest contract. Existing API 1 installs are suspended
and shown by id with an upgrade message. The app preserves the lock record,
settings and storage. Install a reviewed update using the same id, source and
path to keep the existing association and enablement preference. Back up
plugin data before testing a port. Removing an install is unnecessary.
Old code caches are never executed.

1. Keep the id, setting keys, storage formats, grants and activation triggers
   compatible. Set `api` to 2, replace `wasm` with `"script": "plugin.js"`,
   remove `wasi` and bump the package version. Declarative packages need the
   API change too.
2. Rewrite the handlers in JavaScript or TypeScript. Map `yf_event` to
   `event`, `yf_hook` to `hook` and the other standard callbacks likewise.
   Pass plain values to the SDK. Port custom exports using the base64 contract.
3. In the separate **yapfast-plugins** repository, replace the Rust guest kit,
   Wasm build and artifact checks in `scripts/wasm.py`, CI and author docs.
   Update the ports harness to send API 2 activation frames with `script`.
   Test every port's own behaviors and rerun its permission checks.
4. Commit the reviewed bundles with the manifests. Migrate `scripts/index.py`,
   entry and index metadata to API 2, including theme listings. Pin the new
   commit, hash each shipped script for `sha256`, and regenerate the catalog,
   listings and index. Retain the existing ids and paths. Run the
   [verification command](marketplace.md#review-and-ci) for each listing.
   It checks syntax without invoking the bundle, so also exercise activation
   and behavior in the sandbox before publishing.

The two ports in this tree are examples. Updating and releasing the external
catalog, including its remaining packages and tooling, is separate work.
