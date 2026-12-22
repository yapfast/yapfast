function check(condition, reason) {
    if (!condition) throw Error(reason);
}

yapfast.register({
    activate() {
        check(Object.isFrozen(yapfast), "mutable API");
        const original = String.prototype.slice;
        String.prototype.slice = () => { throw Error("patched slice"); };
        const { encodeUtf8: encode, decodeUtf8: decode } = yapfast;
        const large = "a".repeat(1048577);
        check(decode(encode(large)) === large, "large text");
        String.prototype.slice = original;
        check(encode("").length === 0 && decode(new Uint8Array()) === "", "empty input");
        const bytes = encode("A\0é🐈");
        check(bytes instanceof Uint8Array && bytes.join() === "65,0,195,169,240,159,144,136", "encoding");
        check(decode(bytes.subarray(1, 4)) === "\0é", "view offsets");
        check(encode("\ud800").join() === "237,160,128", "isolated surrogate");
        check(decode(encode("\ufeff")) === "\ufeff", "BOM");
        for (const [bad, replacements] of [
            [[128], 1], [[192, 175], 2], [[237, 160, 128], 3], [[226, 130], 1], [[244, 144, 128, 128], 4],
        ]) {
            const input = new Uint8Array(bad);
            check(decode(input) === undefined, "accepted invalid UTF-8");
            check(decode(input, true) === "�".repeat(replacements), "wrong replacement count");
        }
        // Straddle the native chunk boundary at every byte of a four-byte character.
        for (let i = 1; i <= 3; i++) {
            const text = "a".repeat(65536 - i) + "🐈!";
            const encoded = encode(text);
            check(encoded.length === 65536 - i + 5 && decode(encoded) === text, "split character");
            encoded[encoded.length - 1] = 128;
            check(decode(encoded) === undefined, "invalid tail");
            check(decode(encoded, true) === text.slice(0, -1) + "�", "lost valid prefix");
        }
        const detached = new Uint8Array(4);
        detached.buffer.transfer();
        for (const input of [detached, new Uint16Array(1), [1], "text"]) {
            let refused = false;
            try { decode(input); } catch { refused = true; }
            check(refused, "invalid view");
        }
    },
    event() {
        const input = new Uint8Array(65536).fill(255);
        while (true) yapfast.decodeUtf8(input, true);
    }
});
