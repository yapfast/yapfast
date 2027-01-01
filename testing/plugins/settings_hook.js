yapfast.register({
    hook() {
        const { ok: body } = yapfast.call("settings.get", { key: "signature" });
        return { changed: { draft: { room: "room-1", body, attachments: [] } } };
    }
});
