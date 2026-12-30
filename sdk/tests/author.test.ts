import { expect, test } from "bun:test";
import { block, definePlugin, settings, ui, type Capability } from "../index";
import { mockPlugin } from "../testing";

const base = { name: "Example", id: "org.example.demo", version: "1.0.0", description: "Test a plugin" };
const draft = { room: "r", body: "Hi", attachments: [] };

test("builds declarations and adapts an outgoing draft without mutating its settings", () => {
    const plugin = definePlugin({
        ...base,
        permissions: { capabilities: ["messages.intercept"] },
        settings: { suffix: settings.string({ label: "Suffix", default: "!" }) },
        hooks: {
            messagePreSend({ draft, settings }) {
                if (!draft.body) return block("Empty message");
                return { ...draft, body: draft.body + settings.suffix };
            },
        },
    });
    const host = mockPlugin(plugin);
    expect(host.manifest.activation.on).toEqual(["startup"]);
    expect(host.manifest.settings).toEqual([{ key: "suffix", type: "string", label: "Suffix", default: "!" }]);
    expect(host.callbacks.command).toBeUndefined();
    const hook = host.callbacks.hook!;
    expect(hook({ hook: "message_pre_send", subject: { draft } }))
        .toEqual({ changed: { draft: { ...draft, body: "Hi!" } } });
    host.set("suffix", "?");
    expect(hook({ hook: "message_pre_send", subject: { draft } }))
        .toEqual({ changed: { draft: { ...draft, body: "Hi?" } } });
    expect(hook({ hook: "message_pre_send", subject: { draft: { ...draft, body: "" } } }))
        .toEqual({ block: { reason: "Empty message" } });
    expect(hook({ hook: "typing_pre_send", subject: { typing: { room: "r" } } })).toBe("unchanged");
});

test("permissions must be explicit, including in plain JS definitions", () => {
    expect(() => mockPlugin({ ...base, hooks: { messagePreEdit() {} } })).toThrow("messages.intercept");
    expect(() => mockPlugin({ ...base, events: { message_create() {} } })).toThrow("messages.read");
    expect(() => mockPlugin({ ...base, permissions: { capabilities: ["mystery" as Capability] } })).toThrow("Unknown capability");
    expect(() => mockPlugin({ ...base, events: { typo() {} } as never })).toThrow("Unknown event");
    expect(() => mockPlugin({ ...base, id: "foo" })).toThrow("reverse-DNS");
    expect(() => mockPlugin({ ...base, limits: { memory_pages: 1 } })).toThrow("memory pages");
});

test("user input, commands, storage, typed host replies and a widget", () => {
    const plugin = definePlugin({
        ...base,
        permissions: { capabilities: ["storage"] },
        menus: [{ target: "composer", label: "Clear", action: "reset" }],
        input(input, { storage }) { if (input.action === "reset") storage.clear(); },
        commands: {
            hello: {
                description: "Show time",
                run({ call, storage, post }) {
                    const answer = call("app.now");
                    if (answer === "unsupported" || !("ok" in answer)) return "none";
                    storage.set("last", answer.ok);
                    post("ui.set_slot", { slot: "composer", tree: ui.row(ui.button("go", "Go")) });
                    return { notice: { text: String(answer.ok) } };
                },
            },
        },
    });
    const host = mockPlugin(plugin, { calls: { "app.now": () => ({ ok: 42 }) } });
    expect(host.manifest.activation.on).toEqual(["menu", "command"]);
    expect(JSON.parse(JSON.stringify(host.manifest.commands))).toEqual([{ name: "hello", description: "Show time" }]);
    expect(host.command("hello")).toEqual({ notice: { text: "42" } });
    expect(host.storage.get("last")).toBe(42);
    expect(host.posts[0].method).toBe("ui.set_slot");
    host.callbacks.input!({ kind: "menu", action: "reset" });
    expect(host.storage.size).toBe(0);
    expect(mockPlugin(plugin).command("hello")).toBe("none");
    expect(host.command("toString")).toHaveProperty("failed");
});

test("only subscribed events fire and results still reach batch", () => {
    const seen: string[] = [];
    const host = mockPlugin(definePlugin({
        ...base,
        events: { app_focus({ payload }) {
            if (!("truncated" in payload)) seen.push(String(payload.focused));
        } },
        batch({ results }) { seen.push(String(results[0].call)); },
    }));
    expect(host.manifest.activation.on).toEqual(["event:app_focus"]);
    host.callbacks.event!({
        events: [{ kind: "app_focus", network: "discord", at: 1, own: false, payload: { focused: true } }],
        results: [{ call: 9, answer: { ok: true } }],
    });
    expect(seen).toEqual(["true", "9"]);
});

test("declines asynchronous callbacks even in JavaScript", () => {
    const host = mockPlugin({ ...base, activate: (async () => {}) as never });
    expect(() => host.activate()).toThrow("synchronous");
});

test("timer acknowledgements, active transitions and empty RPC replies match the wire", () => {
    const timer: import("../index").Methods["timers.after"][1] = {
        tag: "tick", interval_ms: 100, repeating: false,
    };
    const repeated: import("../index").Methods["timers.every"][1] = { ...timer, repeating: true };
    const active: import("../index").Payloads["idle_change"] = { idle: false, since_ms: null };
    const rpc: import("../index").Methods["plugin.call"][1] = null;
    expect([timer.repeating, repeated.repeating, active.since_ms, rpc]).toEqual([false, true, null, null]);
});
