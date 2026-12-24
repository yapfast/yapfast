let playing = true;
function slot(slot, cells) {
    yapfast.call("ui.set_slot", { slot, tree: { rows: [{ cells }] } });
}
function panel() {
    const text = playing ? "Pause" : "Play";
    slot("voice.panel", [
        { kind: "button", id: "back", icon: "previous", text: "Back", tooltip: "Previous song" },
        { kind: "button", id: "toggle", icon: text.toLowerCase(), text, tooltip: text },
        { kind: "button", id: "next", icon: "next", text: "Next", tooltip: "Next song" }
    ]);
}
yapfast.register({
    activate() {
        panel();
        slot("composer", [{ kind: "button", id: "share", text: "Share logo" }]);
    },
    event({ events }) {
        for (const event of events) if (event.kind === "spotify_state") {
            playing = event.payload.playing;
            panel();
        }
    },
    input({ action, id, subject }) {
        switch (id ?? action) {
            case "back": yapfast.call("spotify.previous"); break;
            case "next": yapfast.call("spotify.next"); break;
            case "toggle":
                yapfast.call(playing ? "spotify.pause" : "spotify.play");
                playing = !playing;
                panel();
                break;
            case "share":
                yapfast.call("messages.attach", { room: subject, body: "Sent with the Controls sample",
                    attachments: [{ name: "logo.png", asset: "logo" }] });
        }
    },
    command({ name }) {
        if (name === "controls-activity") return { value: yapfast.call("activity.set", {
            kind: "listening", name: "Controls sample", details: "Skipping songs from Yapfast",
            buttons: [{ label: "Yapfast", url: "https://github.com/yapfast/yapfast" }]
        }) };
        return { value: yapfast.call(name === "controls-clear" ? "activity.clear" : "spotify.now") };
    }
});
