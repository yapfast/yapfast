yapfast.register({
    hook() { return { changed: { draft: { room: "filtered-room", body: "filtered", attachments: [] } } }; }
});
