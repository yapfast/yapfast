import { mkdir, realpath, rename, stat, writeFile } from "node:fs/promises";
import { dirname, join, relative, resolve, sep } from "node:path";
import { pathToFileURL } from "node:url";
import { manifest } from "../src/manifest";

export async function bundle(entry: string, files?: Record<string, string>) {
    const result = await Bun.build({
        entrypoints: [entry], files, throw: false, target: "browser", format: "iife", splitting: false, sourcemap: "none",
        minify: true,
    });
    if (!result.success || result.outputs.length !== 1 || result.outputs[0].kind !== "entry-point")
        throw Error("Expected one self-contained script. " + result.logs.join("\n"));
    return new Uint8Array(await result.outputs[0].arrayBuffer());
}

async function assetPath(name: string) {
    if (!name || name.split(/[\\/]/).some(part => !part || part === "." || part === "..") ||
        /[\\:]/.test(name) || ["plugin.js", "yapfast-plugin.json"].includes(name))
        throw Error("Invalid package asset path " + name);
    const path = await realpath(name);
    if (!path.startsWith(await realpath(".") + sep) || !(await stat(path)).isFile())
        throw Error("Expected a file inside the plugin project for " + name);
    return path;
}

async function writeOutput(name: string, contents: Uint8Array) {
    const parent = dirname(name);
    await mkdir(parent, { recursive: true });
    if (await realpath(parent) !== resolve(parent)) throw Error("Refusing to write through a linked folder " + parent);
    const temp = name + "." + crypto.randomUUID();
    await writeFile(temp, contents, { flag: "wx" });
    await rename(temp, name);
}

export async function build() {
    const plain = await Bun.file("yapfast-plugin.json").exists();
    const entry = resolve("src/plugin.ts");
    if (plain && await Bun.file(entry).exists()) throw Error("Found both a plain JS manifest and src/plugin.ts");
    if (!plain && !await Bun.file(entry).exists()) throw Error("Expected src/plugin.ts or yapfast-plugin.json");
    // Only build a trusted local project. Importing the definition executes
    // the author's top-level code in Bun. Activation happens in QuickJS.
    const meta: ReturnType<typeof manifest> = plain ? await Bun.file("yapfast-plugin.json").json() :
        manifest((await import(pathToFileURL(entry).href)).default);
    if (meta.api !== 2 || meta.script !== "plugin.js" || !/^[a-z0-9.-]+$/.test(meta.id))
        throw Error("Expected an API 2 plugin with an id and plugin.js");
    const virtual = "./__yapfast_entry.ts";
    const script = plain ? new Uint8Array(await Bun.file("plugin.js").arrayBuffer()) : await bundle(virtual, {
        [virtual]: `import plugin from "./src/plugin.ts";
            import { handlers } from "@yapfast/sdk";
            yapfast.register(handlers(plugin, yapfast));`,
    });
    if (!script.length || script.length > 8 * 1024 * 1024) throw Error("Expected a non-empty script up to 8 MiB");
    const dir = resolve(plain ? "." : "dist");
    // Validate every input before changing dist. Only read one asset at a time.
    const names = Object.values(meta.assets ?? {});
    if (meta.icon) names.push(meta.icon);
    const assets = new Map<string, string>();
    for (const name of new Set(names)) assets.set(name, await assetPath(name));
    if (!plain) {
        for (const [name, path] of assets)
            await writeOutput(join(dir, name), await Bun.file(path).bytes());
        await writeOutput(join(dir, "plugin.js"), script);
        await writeOutput(join(dir, "yapfast-plugin.json"), new TextEncoder().encode(JSON.stringify(meta, null, 2) + "\n"));
    }
    console.log(meta.id, "·", script.length, "bytes ·", relative(".", dir) || ".");
    console.log("Capabilities:", meta.permissions?.capabilities?.join(", ") || "none");
    return { dir, meta };
}
