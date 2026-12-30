yapfast.register({
    activate() {
        yapfast.call("ui.mark_row", {
            room: "discord:1:2", badges: [{ text: "SPLIT", tone: "accent" }],
            tooltip: "Ctrl-click opens it beside",
            buttons: [{ id: "join", icon: "play", label: "Join" }]
        });
    },
    input(event) {
        if (event.kind === "row_click") yapfast.call("ui.open_beside", { room: event.room });
        if (event.slot === "channel.rows") yapfast.call("voice.join", { room: event.subject });
    }
});
