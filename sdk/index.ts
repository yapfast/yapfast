import type { Yapfast } from "./src/wire";
import type { LogLevel } from "./src/methods";
export type * from "./src/wire";
export type * from "./src/methods";
export type * from "./src/generated";

// QuickJS supplies this binding to the bundle. Defer access until the first
// call so an author can import a definition in a test without a global host.
declare const yapfast: Yapfast;
export const register: Yapfast["register"] = plugin => yapfast.register(plugin);
export const call: Yapfast["call"] = (method, ...args) => yapfast.call(method, ...args);
export const post: Yapfast["post"] = (method: string, payload?: unknown) => {
    const send = yapfast.post as (method: string, payload?: unknown) => void;
    send(method, payload);
};

/** Encode locally into a fresh byte array. Isolated surrogates retain their three-byte representation. */
export const encodeUtf8: Yapfast["encodeUtf8"] = text => yapfast.encodeUtf8(text);
/** Decode a byte view. Invalid UTF-8 returns undefined unless lossy replacement is requested. */
export const decodeUtf8: Yapfast["decodeUtf8"] = (bytes, lossy = false) => yapfast.decodeUtf8(bytes, lossy);

export function setting(key: string, fallback: boolean): boolean;
export function setting(key: string, fallback: number): number;
export function setting(key: string, fallback: string): string;
export function setting(key: string, fallback: boolean | number | string) {
    const reply = call("settings.get", { key });
    return reply !== "unsupported" && "ok" in reply && typeof reply.ok === typeof fallback
        ? reply.ok : fallback;
}

export function log(message: string, level: LogLevel = "info") {
    post("log", { level, message });
}
export { definePlugin, handlers, context, settings, ui, block } from "./src/define";
export type * from "./src/define";
