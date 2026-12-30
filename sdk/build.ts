// Reproduce the low-level register() examples with hand-written manifests.
import { bundle } from "./cli/build";
const entry = Bun.argv[2];
if (!entry?.endsWith(".ts")) throw Error("usage: bun sdk/build.ts path/to/plugin.ts");
await Bun.write(entry.replace(/\.ts$/, ".js"), await bundle(entry));
