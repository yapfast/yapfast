# Yapfast plugin SDK

Write a JavaScript or TypeScript plugin for Yapfast API 2. Plugins run in QuickJS. The client supplies a small host API and a declarative UI. Plugin users need only Yapfast.

## Create a project

From the Yapfast source checkout, use Bun 1.4.3 to create a project outside the repository. No registry release is required. The scaffold points to this checkout's SDK.

```sh
bun sdk/cli/main.ts init ../my-plugin
cd ../my-plugin
bun install
bun test
bun run build
bun dev
```

Open **Settings → Plugins → Load folder**, select **dist** and try **/myplugin**. Change the greeting in plugin settings. Edit **src/plugin.ts** while the watcher is running. It rebuilds the script and manifest, and the app reloads them. The watcher skips type checking, so run **bun run build** before sharing.

Change the example id to a unique reverse-DNS name before distribution. Keep the same id and setting keys across updates. A development project can depend on a local SDK tarball instead of the checkout. Install it with `bun add -d ./yapfast-sdk-0.1.0.tgz`.

### Plain JavaScript

Run `bun sdk/cli/main.ts init ../hello-js --js` from the checkout. Load **hello-js** itself. Edit **plugin.js** and **yapfast-plugin.json** directly. The app watches both. No build or package installation is necessary. For editor suggestions, run `bun install` in the generated folder. An existing JavaScript project can add a declaration file containing `import "@yapfast/sdk/global";`.

```js
yapfast.register({
    command({ name }) {
        return { notice: { text: "You ran /" + name } };
    },
});
```

The worker injects the lexical binding `yapfast`. Register once. Scripts have no module loader, DOM, Bun, Node, filesystem or direct network API. Browser-compatible dependencies must bundle into the script and work in QuickJS.

## Text and bytes

Use `encodeUtf8(text)` and `decodeUtf8(bytes)` from `@yapfast/sdk` inside a callback. Plain JavaScript uses `yapfast.encodeUtf8` and `yapfast.decodeUtf8`. The worker converts text locally without permissions or IPC. Use the matching worker for these helpers. Older development builds of API 2 lack them.

Encoding returns a fresh `Uint8Array`. Keep it typed and use `subarray` to read part of a buffer. Decoding returns `undefined` for invalid UTF-8. For previews, `decodeUtf8(bytes, true)` replaces malformed sequences with U+FFFD. Decoding keeps a leading BOM. QuickJS encodes isolated UTF-16 surrogates as three bytes each, which strict decoding rejects.

## A typed message hook

Replace the TypeScript entry with this example. The SDK generates the manifest, including the setting, activation triggers and explicitly declared permission. It refuses to generate the manifest if the hook's permission is missing. Update the generated greeting test when replacing the command.

```ts
import { definePlugin, settings } from "@yapfast/sdk";

export default definePlugin({
    id: "org.example.signature",
    name: "Signature",
    version: "1.0.0",
    description: "Append a line to messages before sending.",
    permissions: { capabilities: ["messages.intercept"] },
    settings: {
        signature: settings.string({ label: "Signature", default: "Sent from Yapfast" }),
    },
    hooks: {
        messagePreSend({ draft, settings }) {
            const line = settings.signature.trim();
            if (!line || !draft.body.trim()) return;
            return { ...draft, body: draft.body + "\n" + line };
        },
    },
});
```

Returning nothing keeps the original subject. Return a replacement value to change it. For a hook that can be cancelled, return `block("Reason")` to request cancellation. The parent decides whether the plugin may block. Do not retain a draft after returning.

## Events, storage and UI

An event handler receives the envelope and a context. Commands and hooks receive the same context fields alongside their input. Settings are inferred from the schema and read on demand. Storage calls return tagged answers. Check for an `ok` value before using it. The plugin may be evicted between callbacks.

```ts
import { definePlugin, ui } from "@yapfast/sdk";

export default definePlugin({
    id: "org.example.focus",
    name: "Focus counter",
    description: "Count how often you return to the window.",
    version: "1.0.0",
    permissions: { capabilities: ["storage"] },
    events: {
        app_focus({ payload }, { storage, post }) {
            if ("truncated" in payload || !payload.focused) return;
            const answer = storage.get("count");
            if (answer === "unsupported" || !("ok" in answer)) return;
            const count = (typeof answer.ok === "number" ? answer.ok : 0) + 1;
            const saved = storage.set("count", count);
            if (saved !== "unsupported" && "ok" in saved)
                post("ui.set_slot", { slot: "banner", tree: ui.row(ui.text(String(count))) });
        },
    },
});
```

Use the **Methods** type to look up payloads and successful results. The **Answer** union also covers unsupported methods, denials, errors and pending replies. A pending tag matches `String(result.call)` in a later `batch({ results })` callback. Use host timers and batch events for delayed work. The worker requires synchronous callbacks. A truncated event carries a preview and its byte count.

Permissions for hooks, subscribed events and keybinds are checked when generating a manifest. Runtime grants, gesture requirements, network hosts and payload-dependent permissions remain the parent's responsibility. An SDK check cannot prove the user has granted access.

## Tests and distribution

Use the test host with a fresh definition in each Bun test. The mock simulates settings, storage, commands and posted messages. Inject additional calls explicitly. Unhandled calls return `"unsupported"`. Tests run in Bun and do not enforce the worker sandbox.

```ts
import { expect, test } from "bun:test";
import { mockPlugin } from "@yapfast/sdk/testing";
import plugin from "./src/plugin";

test("the signature uses the current setting", () => {
    const host = mockPlugin(plugin);
    host.set("signature", "Sam");
    const draft = { room: "r", body: "Hi", attachments: [] };
    const outcome = host.callbacks.hook!({ hook: "message_pre_send", subject: { draft } });
    expect(outcome).toEqual({ changed: { draft: { ...draft, body: "Hi\nSam" } } });
});
```

| Command | What it does |
| --- | --- |
| `bun test` | Runs the TypeScript starter's tests |
| `bun dev` | Watches the TypeScript entry and its imports |
| `bun run build` | Checks types and writes a minified script, manifest and declared assets to dist for TypeScript |
| `bun run check` | Builds, validates the manifest with the Rust installer parser and activates the script in a local QuickJS worker |
| `bun run pack` | Builds and archives the manifest, script, icon and named assets in a local tar.gz file |

For **check**, put the matching API 2 `yapfast-plugins` executable on PATH or set `YAPFAST_PLUGINS` to its absolute path. It must support the `check-manifest` subcommand. The worker gets default settings and no live account. Unavailable parent services reply `"unsupported"`. Test actions needing the application in a disposable development profile. A successful activation does not exercise every callback.

**Build only trusted source projects.** The TypeScript build imports the author's module in Bun to read the definition. Top-level code and dependencies run with your developer account's privileges. Keep side effects inside callbacks. Use Yapfast's install flow for third-party bundles. Review the generated manifest before distribution. Extract archives before loading a folder. No CLI command publishes a package.
