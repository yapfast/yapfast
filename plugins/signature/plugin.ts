// Port of the Yapfast catalog's Signature (6gah, GPL-3.0-or-later).
import { call, post, register, setting, type Cell } from "../../sdk";

let override: boolean | undefined;
let changes: string | undefined;
function on() {
    return override ?? setting("start_on", true);
}
function draw() {
    if (!setting("show_button", true)) {
        post("ui.clear_slot", { slot: "composer" });
        return;
    }
    const selected = on();
    const text = selected ? "Disable Signature" : "Enable Signature";
    const button: Cell = {
        kind: "button", id: "toggle", text, tooltip: text, selected,
        icon: selected ? "pencil-off" : "pencil", tone: selected ? "danger" : "normal"
    };
    post("ui.set_slot", { slot: "composer", tree: { rows: [{ cells: [button] }] } });
}

register({
    activate() {
        const saved = call("storage.get", { key: "on" });
        if (saved !== "unsupported" && "ok" in saved && typeof saved.ok === "boolean") override = saved.ok;
        const watch = call("settings.on_change");
        if (watch !== "unsupported" && "pending" in watch) changes = watch.pending.tag;
        draw();
    },
    event({ results }) {
        if (results.some(result => String(result.call) === changes)) draw();
    },
    input({ kind, id, action }) {
        if (kind === "widget" ? id !== "toggle" : !["menu", "keybind"].includes(kind) || action !== "toggle") return;
        override = !on();
        call("storage.set", { key: "on", value: override });
        draw();
    },
    hook({ hook, subject }) {
        if (hook !== "message_pre_send" || !("draft" in subject) || !on()) return;
        const { body } = subject.draft;
        const name = setting("name", "a chronic discord user").trim();
        if (!name || !body.trim() || (setting("skip_short", false) && !/\S\s+\S/.test(body))) return;
        const line = [setting("header", ">").trim(), name].filter(Boolean).join(" ");
        if (body.trimEnd().endsWith(line)) return;
        return { changed: { draft: { ...subject.draft, body: body + "\n" + line } } };
    }
});
