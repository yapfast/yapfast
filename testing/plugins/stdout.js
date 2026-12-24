yapfast.register({
    event() {
        for (const name of ["std", "os", "process", "Bun", "require", "fetch", "print", "console"]) {
            if (name in globalThis) throw Error("unexpected global " + name);
        }
    }
});
