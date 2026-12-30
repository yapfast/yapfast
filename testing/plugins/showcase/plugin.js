yapfast.register({
    command({ name }) {
        const calls = {
            "showcase-play": ["audio.play", { asset: "beep", volume: 60 }],
            "showcase-file": ["files.save", { name: "showcase.txt", text: "Saved by the Showcase plugin. It chose these words; you chose the folder." }],
            "showcase-call": ["voice.state"],
            "showcase-list": ["assets.list"]
        };
        return { value: yapfast.call(...calls[name]) };
    },
    decorate() {
        return {
            annotation: { text: "a line under the message, from the plugin and never part of it", tone: "accent" },
            marks: [{ text: "preview", style: "highlight" }, { text: "game", style: "bold" }],
            tree: { rows: [{ cells: [
                { kind: "icon", src: "asset:logo.png", text: "logo" },
                { kind: "text", text: "A card the plugin drew under this message." }
            ] }] }
        };
    }
});
