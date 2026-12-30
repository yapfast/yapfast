// Tests instantiate a fresh plugin with an explicit host. No process-wide
// global is patched, so separate tests can run at the same time.
import { handlers, type Definition, type Schema, type Values } from "./src/define";
import { manifest } from "./src/manifest";
import type { Answer, Fields, Host, Json } from "./src/wire";
import type { Method } from "./src/generated";
import type { Request, Result } from "./src/methods";

function copy<T>(value: T): T { return JSON.parse(JSON.stringify(value)); }

export type MockOptions<S extends Schema> = {
    settings?: Partial<Values<S>>;
    storage?: Fields;
    calls?: { [M in Method]?: (payload: Request<M>) => Answer<Result<M>> };
};
/** Instantiate a definition with an isolated, in-memory host for Bun tests. */
export function mockPlugin<S extends Schema>(plugin: Definition<S>, options: MockOptions<S> = {}) {
    const metadata = manifest(plugin);
    const settings = Object.assign(Object.create(null),
        Object.fromEntries(metadata.settings.map(s => [s.key, s.default])), options.settings);
    const storage = new Map(Object.entries(options.storage ?? {}));
    const posts: { method: Method | "log"; payload: Json }[] = [];
    const host = {
        call(method: Method, payload: Fields = {}): Answer {
            const override = options.calls?.[method];
            if (override) return override(payload as never) as Answer;
            const key = String(payload.key);
            if (method.startsWith("storage.") && !metadata.permissions.capabilities.includes("storage"))
                return { denied: { reason: "Missing storage permission" } };
            switch (method) {
                case "settings.get": return Object.hasOwn(settings, key)
                    ? { ok: settings[key] } : { error: { message: "Unknown setting " + key } };
                case "storage.get": return { ok: copy(storage.get(key) ?? null) };
                case "storage.set": storage.set(key, copy(payload.value)); return { ok: true };
                case "storage.delete": storage.delete(key); return { ok: true };
                case "storage.clear": storage.clear(); return { ok: true };
                case "storage.list": return { ok: [...storage.keys()].filter(k => k.startsWith(String(payload.prefix ?? ""))).sort() };
                default: return "unsupported";
            }
        },
        post(method: Method | "log", payload: Json = {}) {
            posts.push({ method, payload: copy(payload) });
        },
    } as Host;
    const callbacks = handlers(plugin, host);
    return {
        manifest: metadata, callbacks, storage, posts,
        activate(state?: string) { callbacks.activate?.({ api: 2, plugin: plugin.id, state }); },
        command(name: string, options: Fields = {}, room?: string) {
            if (!callbacks.command) throw Error("This plugin has no commands");
            return callbacks.command({ name, options, room });
        },
        set<K extends keyof S>(key: K, value: Values<S>[K]) { settings[key] = value; },
    };
}
