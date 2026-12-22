import { mkdir, writeFile } from "node:fs/promises";
import { basename, join, relative, resolve } from "node:path";

export async function scaffold(folder: string, js = false) {
    // Use the exact SDK that created the project, even before an npm release.
    const sdk = "file:" + relative(folder, resolve(import.meta.dir, "..")).replaceAll("\\", "/");
    const name = basename(folder);
    if (!/^[a-z][a-z0-9-]{0,30}[a-z0-9]$/.test(name))
        throw Error("Choose a folder name with 2–32 lowercase letters, digits or hyphens");
    const id = "com.example." + name;
    const command = name.replaceAll("-", "");
    const description = "Show your greeting";
    // Deliberately refuse an existing directory, even if it looks empty.
    await mkdir(folder);
    const write = (file: string, data: string | object) =>
        writeFile(join(folder, file), typeof data === "string" ? data : JSON.stringify(data, null, 2) + "\n", { flag: "wx" });
    await write("package.json", {
        name, private: true, type: "module",
        scripts: {
            dev: "yapfast-plugin dev",
            build: "tsc -p . && yapfast-plugin build",
            check: "tsc -p . && yapfast-plugin check",
        },
        devDependencies: { "@yapfast/sdk": sdk, typescript: "5.9.3" },
    });
    await write("tsconfig.json", {
        compilerOptions: {
            strict: true, noEmit: true, module: "ESNext", moduleResolution: "bundler",
            target: "ES2022", lib: ["ES2022"], types: [], allowJs: js, checkJs: js,
        },
        include: js ? ["plugin.js", "globals.d.ts"] : ["src/**/*.ts"],
    });
    await write(".gitignore", "node_modules/\n");
    if (js) {
        await write("globals.d.ts", 'import "@yapfast/sdk/global";\n');
        await write("yapfast-plugin.json", {
            api: 2, id, name, version: "1.0.0", description,
            script: "plugin.js", activation: { on: ["command"] }, permissions: { capabilities: [] },
            settings: [{ type: "string", key: "greeting", label: "Greeting", default: "Hello!" }],
            commands: [{ name: command, description }],
        });
        await write("plugin.js", `yapfast.register({
    command() {
        const answer = yapfast.call("settings.get", { key: "greeting" });
        const text = answer !== "unsupported" && "ok" in answer && typeof answer.ok === "string"
            ? answer.ok.trim() : "";
        return { notice: { text: text || "Hello!" } };
    },
});
`);
    } else {
        await mkdir(join(folder, "src"));
        await write("src/plugin.ts", `import { definePlugin, settings } from "@yapfast/sdk";

export default definePlugin({
    id: "${id}",
    name: "${name}",
    version: "1.0.0",
    description: "${description}",
    settings: {
        greeting: settings.string({ label: "Greeting", default: "Hello!" }),
    },
    commands: {
        "${command}": {
            description: "${description}",
            run({ settings }) {
                return { notice: { text: settings.greeting.trim() || "Hello!" } };
            },
        },
    },
});
`);
        await write("plugin.test.ts", `import { expect, test } from "bun:test";
import { mockPlugin } from "@yapfast/sdk/testing";
import plugin from "./src/plugin";

test("the command reads the current greeting", () => {
    const host = mockPlugin(plugin);
    host.activate();
    expect(host.command("${command}")).toEqual({ notice: { text: "Hello!" } });
    host.set("greeting", "  Hi!  ");
    expect(host.command("${command}")).toEqual({ notice: { text: "Hi!" } });
});
`);
    }
    const how = js ? "Edit plugin.js directly. The app reloads changes." :
        "Run bun install, bun test and bun run build. Edit src/plugin.ts and run bun dev to rebuild on save.";
    const location = js ? "this folder" : "the dist folder";
    await write("README.md", `# ${name}

${how}

In an API 2 build of Yapfast, open Settings → Plugins → Load folder and choose ${location}. Try /${command}.
Change the example id to your own reverse-DNS id before distributing your plugin.
For editor types and the CLI, run bun install. Set YAPFAST_PLUGINS to the API 2 worker executable
and run bun run check to test activation.
`);
    console.log("Created", folder, "\n" + how, "\nLoad", location, "and try /" + command);
}
