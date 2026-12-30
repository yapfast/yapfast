// Compiled into the worker. The bundle only receives this frozen API.
(bundle, bridge, names, loadCodecs) => {
    "use strict";
    const { parse, stringify } = JSON;
    const handlers = Object.create(null);
    const rpc = Object.create(null);
    const define = Object.defineProperty;
    const entries = Object.entries;
    let registered = false;
    let mask = 0;
    const apply = Reflect.apply;
    const { slice, charCodeAt } = String.prototype;
    let codecs;
    const api = Object.freeze({
        get encodeUtf8() {
            return (codecs ??= loadCodecs(apply, slice, charCodeAt)).encodeUtf8;
        },
        get decodeUtf8() {
            return (codecs ??= loadCodecs(apply, slice, charCodeAt)).decodeUtf8;
        },
        call(method, payload = {}) {
            return parse(bridge(false, stringify({ method, payload })));
        },
        post(method, payload = {}) {
            bridge(true, stringify({ method, payload }));
        },
        register(plugin) {
            if (registered) throw Error("register only once");
            registered = true;
            for (const [name, fn] of entries(plugin)) {
                if (name === "exports") {
                    for (const [key, handler] of entries(fn)) {
                        if (typeof handler !== "function" || /^(yf_|_|$)/.test(key))
                            throw Error("invalid RPC export " + key);
                        rpc[key] = handler;
                    }
                    continue;
                }
                const index = names.indexOf("yf_" + name);
                if (index < 0 || typeof fn !== "function")
                    throw Error("invalid plugin handler " + name);
                handlers[names[index]] = fn;
                mask |= 1 << index;
            }
        }
    });
    bundle(api);
    if (!registered) throw Error("bundle must call yapfast.register");
    define(globalThis, "__hasRpc", { value: name => typeof rpc[name] === "function" });
    define(globalThis, "__dispatch", {
        value(name, input, custom) {
            const fn = (custom ? rpc : handlers)[name];
            if (!fn) throw Error("missing plugin export " + name);
            const value = fn(input);
            if (value && typeof value.then === "function")
                throw Error("plugin handlers must be synchronous");
            return value;
        }
    });
    return mask;
}
