import { join } from "node:path";
import type { build } from "./build";

// The worker's API 2 protocol uses a little-endian length, kind and id.
// Read a stream of frames. A pipe read can split headers or combine replies.
const HEADER = 13;
const MAX_FRAME = 1 << 20;
function frame(kind: number, id: number, data: object) {
    const body = Buffer.from(JSON.stringify(data));
    if (body.length > MAX_FRAME) throw Error("Worker request exceeds the API 2 frame limit");
    const header = Buffer.alloc(HEADER);
    header.writeUInt32LE(body.length);
    header.writeUInt8(kind, 4);
    header.writeBigUInt64LE(BigInt(id), 5);
    return Buffer.concat([header, body]);
}

export async function check({ dir, meta }: Awaited<ReturnType<typeof build>>) {
    const binary = process.env.YAPFAST_PLUGINS || Bun.which("yapfast-plugins");
    if (!binary) throw Error("Set YAPFAST_PLUGINS to the API 2 yapfast-plugins executable");
    const validation = Bun.spawnSync([binary, "check-manifest", join(dir, "yapfast-plugin.json")], { timeout: 5000 });
    if (!validation.success) throw Error(validation.stderr.toString() || "Manifest validation failed");
    const script = join(dir, meta.script);
    const script_sha256 = new Bun.CryptoHasher("sha256").update(await Bun.file(script).bytes()).digest("hex");
    const worker = Bun.spawn([binary, "run", "--store", dir], {
        env: process.platform === "win32" ? { SystemRoot: process.env.SystemRoot } : {},
        stdin: "pipe", stdout: "pipe", stderr: "inherit",
    });
    const timer = setTimeout(() => worker.kill(), 10000);
    const plugin = meta.id;
    const send = (kind: number, id: number, data: object) => {
        worker.stdin.write(frame(kind, id, data));
        worker.stdin.flush();
    };
    let buffer = Buffer.alloc(0);
    try {
        send(1, 0, { t: "hello", api: 2 });
        for await (const chunk of worker.stdout) {
            buffer = Buffer.concat([buffer, chunk]);
            while (buffer.length >= HEADER) {
                const size = buffer.readUInt32LE();
                if (size > MAX_FRAME) throw Error("Invalid worker frame length");
                if (buffer.length < HEADER + size) break;
                const body = buffer.subarray(HEADER, HEADER + size);
                buffer = buffer.subarray(HEADER + size);
                if (!size) continue;
                const msg = JSON.parse(body.toString());
                switch (msg.t) {
                    case "ready": {
                        if (msg.api !== 2) throw Error("Expected an API 2 QuickJS worker");
                        if (msg.sandbox?.missing?.length) console.warn("Worker sandbox:", msg.sandbox.missing);
                        const settings = Object.fromEntries((meta.settings ?? []).map(s => [s.key, s.default]));
                        send(2, 0, { t: "kept", plugin, settings,
                            storage: meta.permissions?.capabilities?.includes("storage") ? {} : null });
                        send(2, 1, { t: "activate", plugin, load: {
                            script, script_sha256, memory_pages: meta.limits?.memory_pages ?? 256,
                        } });
                        break;
                    }
                    case "call":
                        // No live account, UI, disk writes or outgoing requests.
                        send(3, msg.call, { t: "return", plugin, call: msg.call, answer: "unsupported" });
                        break;
                    case "log": console.log(msg.record.message); break;
                    case "fault": throw Error(msg.fault.kind + " — " + msg.fault.reason);
                    case "activated":
                        if (msg.plugin !== plugin) throw Error("Unexpected activation reply");
                        console.log("QuickJS activation passed");
                        return;
                }
            }
        }
        throw Error("Worker exited or timed out before activation");
    } finally {
        clearTimeout(timer);
        worker.stdin.end();
        worker.kill();
        await worker.exited;
    }
}
