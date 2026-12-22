import type { Cell, Tree } from "./generated";
import type { Activation, Batch, Capability, Command, Event, EventKind, HookKind, Host,
    Input, Json, Outcome, Plugin, Reply, Subjects } from "./wire";

export type Scalar = boolean | number | string;
export type Option<T extends Scalar> = { label: string; default: T; description?: string; hidden?: boolean };
export type Text = Option<string> & { placeholder?: string; max_length?: number; secret?: boolean };
export type Numeric = Option<number> & { min?: number; max?: number; step?: number };
function field<K extends string, T>(type: K) {
    return (option: T) => ({ ...option, type });
}
/** Define the user-editable settings and their defaults in the manifest. */
export const settings = {
    string: /* @__PURE__ */ field<"string", Text>("string"),
    text: /* @__PURE__ */ field<"text", Text>("text"),
    color: /* @__PURE__ */ field<"color", Text>("color"),
    bool: /* @__PURE__ */ field<"bool", Option<boolean>>("bool"),
    integer: /* @__PURE__ */ field<"integer", Numeric>("integer"),
    number: /* @__PURE__ */ field<"number", Numeric>("number"),
    slider: /* @__PURE__ */ field<"slider", Numeric>("slider"),
    select: /* @__PURE__ */ field<"select", Option<string> & { options: string[] }>("select"),
};
export type Schema = Record<string, ReturnType<typeof settings[keyof typeof settings]>>;
export type Values<S extends Schema> = { readonly [K in keyof S]: S[K]["default"] };

export const ui = {
    button(id: string, text: string, options: Omit<Cell, "id" | "text" | "kind"> = {}): Cell {
        return { ...options, kind: "button", id, text };
    },
    text(text: string): Cell { return { kind: "text", text }; },
    row(...cells: Cell[]): Tree { return { rows: [{ cells }] }; },
};

export function context<S extends Schema>(schema: S, host: Host) {
    // Defer reads until accessed. A change from the parent is visible even
    // inside a long-lived plugin without polling or a stale settings cache.
    const values = Object.create(null) as Values<S>;
    for (const [key, spec] of Object.entries(schema)) {
        Object.defineProperty(values, key, {
            enumerable: true,
            get() {
                const answer = host.call("settings.get", { key });
                return answer !== "unsupported" && "ok" in answer && typeof answer.ok === typeof spec.default
                    ? answer.ok : spec.default;
            },
        });
    }
    const storage = {
        get: (key: string) => host.call("storage.get", { key }),
        set: (key: string, value: Json) => host.call("storage.set", { key, value }),
        delete: (key: string) => host.call("storage.delete", { key }),
        list: (prefix = "") => host.call("storage.list", { prefix }),
        clear: () => host.call("storage.clear"),
    };
    return { settings: values, storage, call: host.call, post: host.post };
}
export type Context<S extends Schema> = ReturnType<typeof context<S>>;

export const hookNames = {
    message_pre_send: "messagePreSend", message_pre_edit: "messagePreEdit",
    typing_pre_send: "typingPreSend", attachment_pre_upload: "attachmentPreUpload",
    activity_pre_publish: "activityPrePublish", link_open: "linkOpen", switcher_rank: "switcherRank",
    notification_pre_show: "notificationPreShow", toast_pre_show: "toastPreShow", voice_pre_leave: "voicePreLeave",
} as const satisfies Record<HookKind, string>;
export type HookHandlers<S extends Schema> = {
    [K in HookKind as typeof hookNames[K]]?: (input: Subjects[K] & Context<S>) =>
        Subjects[K][keyof Subjects[K]] | void | Block;
};
export class Block {
    constructor(readonly reason: string) {}
}
export const block = (reason: string) => new Block(reason);

export type CommandOption = {
    name: string; type: "string" | "integer" | "number" | "bool" | "choice" | "person" | "channel";
    description?: string; required?: boolean; choices?: string[];
};
export type Menu = {
    target: "message" | "user" | "user_profile" | "channel" | "thread" | "group_dm" | "dm" | "server"
        | "server_header" | "role" | "emoji" | "sticker" | "image" | "stream" | "game" | "forum_tag"
        | "composer" | "attach" | "folder" | "category" | "voice_message" | "tab";
    action: string; label: string; icon?: string; when?: Record<string, Json>;
};
export interface Definition<S extends Schema> {
    id: string;
    name: string;
    version: string;
    description: string;
    license?: string;
    authors?: string[];
    homepage?: string;
    source?: string;
    icon?: string;
    assets?: Record<string, string>;
    limits?: { memory_pages?: number; http_response_bytes?: number; storage_bytes?: number };
    permissions?: {
        files?: { write?: boolean; scope?: "home" | "disk" };
        capabilities?: Capability[]; network?: string[]; "local-port"?: number; schemes?: string[];
        "link-hosts"?: string[]; "listen-port"?: number; "socket-local"?: boolean; "agent-per-minute"?: number;
    };
    startup?: boolean;
    settings?: S;
    menus?: Menu[];
    keybinds?: { action: string; label: string; default?: string; scope?: "window" | "global" }[];
    commands?: Record<string, {
        description: string;
        options?: CommandOption[];
        run(input: Command & Context<S>): Reply;
    }>;
    events?: { [K in EventKind]?: (event: Event<K>, ctx: Context<S>) => undefined };
    hooks?: HookHandlers<S>;
    activate?(ctx: Context<S>, activation: Activation): undefined;
    deactivate?(ctx: Context<S>): { state?: string } | void;
    input?(input: Input, ctx: Context<S>): undefined;
    batch?(batch: Batch, ctx: Context<S>): undefined;
    decorate?: Plugin["decorate"];
    member_decorate?: Plugin["member_decorate"];
    code_block?: Plugin["code_block"];
    identity?: Plugin["identity"];
    exports?: Plugin["exports"];
}

/** Describe a plugin. Export the result as the default in src/plugin.ts. */
export function definePlugin<S extends Schema = {}>(definition: Definition<S>): Definition<S> {
    return definition;
}

function synchronous<T>(value: T): T {
    if (value && typeof (value as { then?: unknown }).then === "function")
        throw Error("Plugin handlers must be synchronous");
    return value;
}

// Only register callbacks the plugin implements. The worker uses their
// presence to decide which messages to send and which lanes to wake.
export function handlers<S extends Schema>(plugin: Definition<S>, host: Host): Plugin {
    const ctx = context(plugin.settings ?? {} as S, host);
    const result: Plugin = {};
    if (plugin.activate) result.activate = data => synchronous(plugin.activate!(ctx, data));
    if (plugin.deactivate) result.deactivate = () => synchronous(plugin.deactivate!(ctx));
    if (plugin.input) result.input = data => synchronous(plugin.input!(data, ctx));
    if (plugin.commands) result.command = command => {
        const cmd = Object.hasOwn(plugin.commands!, command.name) && plugin.commands![command.name];
        return cmd ? synchronous(cmd.run({ ...command, ...ctx })) : { failed: { message: "Unknown command" } };
    };
    if (plugin.events || plugin.batch) result.event = batch => {
        for (const event of batch.events) {
            // The kind is the same key used to select the typed handler.
            const send = plugin.events?.[event.kind] as ((event: Event, ctx: Context<S>) => undefined) | undefined;
            if (send) synchronous(send(event, ctx));
        }
        if (plugin.batch) synchronous(plugin.batch(batch, ctx));
    };
    if (plugin.hooks) result.hook = ({ hook, subject }): Outcome => {
        const run = plugin.hooks![hookNames[hook]];
        if (!run) return "unchanged";
        // The wire pairs a hook with one specific subject. The mapped type
        // enforces that relationship at the declaration site.
        const value = synchronous(run({ ...subject, ...ctx } as never));
        if (value === undefined) return "unchanged";
        if (value instanceof Block) return { block: { reason: value.reason } };
        return { changed: { [Object.keys(subject)[0]]: value } as Subjects[HookKind] };
    };
    if (plugin.decorate) result.decorate = plugin.decorate;
    if (plugin.member_decorate) result.member_decorate = plugin.member_decorate;
    if (plugin.identity) result.identity = plugin.identity;
    if (plugin.code_block) result.code_block = plugin.code_block;
    if (plugin.exports) result.exports = plugin.exports;
    return result;
}
