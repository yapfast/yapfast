import { capabilities, eventPermissions, hookPermissions } from "./generated";
import { hookNames, type Definition, type Schema } from "./define";
import type { Capability, EventKind, HookKind } from "./wire";

export function manifest<S extends Schema>(plugin: Definition<S>) {
    const { id, version, name, description, authors, homepage, source, license, limits,
        permissions = {}, assets, icon, keybinds, menus } = plugin;
    if (!id || id.length > 128 || !id.includes(".") ||
        id.split(".").some(part => part.length > 63 || !/^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(part)))
        throw Error("Set a lowercase reverse-DNS id such as com.example.hello");
    if (!name?.trim() || !description?.trim()) throw Error("Provide a name and description");
    if (!/^\d+(\.\d+){0,2}([-+].+)?$/.test(version)) throw Error("Invalid plugin version");
    const pages = limits?.memory_pages ?? 256;
    if (!Number.isInteger(pages) || pages < 32 || pages > 1024) throw Error("Expected 32–1024 memory pages");

    const declared = permissions.capabilities ?? [];
    for (const cap of declared) {
        if (!capabilities.includes(cap)) throw Error("Unknown capability " + cap);
    }
    function requireCapability(cap: Capability | null, feature: string) {
        if (cap && !declared.includes(cap)) throw Error(feature + " requires " + cap + " in permissions.capabilities");
    }

    const on = [];
    if (plugin.startup || Object.keys(plugin.hooks ?? {}).length) on.push("startup");
    if (menus?.length) on.push("menu");
    if (plugin.decorate) on.push("decorate");
    if (plugin.member_decorate) on.push("member.decorate");
    if (plugin.identity) on.push("identity");
    if (plugin.code_block) on.push("code");
    if (keybinds?.length) requireCapability("keybinds", "keybinds");
    if ((menus?.length || keybinds?.length) && !plugin.input) throw Error("Menu actions and keybinds require input()");
    if (permissions["local-port"] != null) requireCapability("network.local", "local-port");
    for (const key of Object.keys(plugin.hooks ?? {})) {
        const hook = (Object.keys(hookNames) as HookKind[]).find(k => hookNames[k] === key);
        if (!hook) throw Error("Unknown hook " + key);
        requireCapability(hookPermissions[hook], key);
    }
    for (const event of Object.keys(plugin.events ?? {}) as EventKind[]) {
        if (!Object.hasOwn(eventPermissions, event)) throw Error("Unknown event " + event);
        requireCapability(eventPermissions[event], event);
        on.push("event:" + event);
    }
    const commands = Object.entries(plugin.commands ?? {}).map(([name, cmd]) => {
        if (!name.trim() || !cmd.description?.trim() || typeof cmd.run !== "function")
            throw Error("Each command needs a name, description and run function");
        return { name, description: cmd.description, options: cmd.options };
    });
    if (commands.length) on.push("command");
    const settings = Object.entries(plugin.settings ?? {}).map(([key, spec]) => {
        if (!key.trim() || !spec.label?.trim()) throw Error("Each setting needs a key and label");
        const value = spec.default;
        if (typeof value === "number") {
            if (!Number.isFinite(value) || (spec.type === "integer" && !Number.isInteger(value)) ||
                ("min" in spec && spec.min != null && value < spec.min) ||
                ("max" in spec && spec.max != null && value > spec.max))
                throw Error("Invalid default for " + key);
        }
        if (spec.type === "select" && !spec.options.includes(spec.default))
            throw Error("Missing default option for " + key);
        return { ...spec, key };
    });
    return { api: 2, id, name, version, description, authors, license, homepage, source,
        script: "plugin.js", icon, assets, limits, activation: { on },
        permissions: { ...permissions, capabilities: declared }, settings, commands, menus, keybinds };
}
