#!/usr/bin/env bun
import { resolve, sep } from "node:path";
import { build, pack } from "./build";
import { scaffold } from "./scaffold";
import { check } from "./worker";

const [command, ...args] = Bun.argv.slice(2);
try {
    switch (command) {
        case "init": {
            const folder = args.find(arg => arg !== "--js");
            if (!folder) throw Error("Usage: yapfast-plugin init my-plugin [--js]");
            const local = resolve(import.meta.dir, "..");
            await scaffold(folder, args.includes("--js"), local.split(sep).includes("node_modules") ? undefined : "file:" + local);
            break;
        }
        case "dev": {
            if (await Bun.file("yapfast-plugin.json").exists()) {
                console.log("Load this folder in Settings → Plugins. Yapfast watches plugin.js directly.");
                break;
            }
            const watch = Bun.spawn([process.execPath, "--watch", import.meta.path, "build"], {
                stdin: "inherit", stdout: "inherit", stderr: "inherit",
            });
            process.exitCode = await watch.exited;
            break;
        }
        case "build": await build(); break;
        case "check": await check(await build()); break;
        case "pack": await pack(await build()); break;
        default:
            console.log("Usage: yapfast-plugin init <folder> [--js] | build | dev | check | pack");
            if (command && command !== "--help" && command !== "-h") process.exitCode = 1;
    }
} catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exitCode = 1;
}
