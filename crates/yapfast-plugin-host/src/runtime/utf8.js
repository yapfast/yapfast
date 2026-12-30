// Compiled on first use in this runtime. The bootstrap captured the string
// intrinsics before plugin code ran, so no oversized chunk reaches encode.
(encode, decode, chunk, apply, slice, code) => {
    "use strict";
    return {
        encodeUtf8(text) {
            if (typeof text !== "string") throw TypeError("expected a string");
            if (text.length <= chunk) return encode(text);
            const parts = [];
            let size = 0;
            for (let at = 0; at < text.length;) {
                let end = at + chunk;
                if (end < text.length && (apply(code, text, [end - 1]) & 0xfc00) === 0xd800) end--;
                const part = encode(apply(slice, text, [at, end]));
                parts.push(part);
                size += part.length;
                at = end;
            }
            const bytes = new Uint8Array(size);
            let at = 0;
            for (const part of parts) {
                bytes.set(part, at);
                at += part.length;
            }
            return bytes;
        },
        decodeUtf8(bytes, lossy = false) {
            let part = decode(bytes, lossy, 0);
            if (typeof part !== "object") return part;
            const parts = [];
            while (typeof part === "object") {
                parts.push(part[0]);
                part = decode(bytes, lossy, part[1]);
            }
            if (part === undefined) return;
            parts.push(part);
            return parts.join("");
        },
    };
};
