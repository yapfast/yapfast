yapfast.register({
    command() {
        const { ok: reply } = yapfast.call("settings.get", { key: "reply" });
        return { notice: { text: typeof reply === "string" && reply.trim() ? reply : "pong" } };
    }
});
