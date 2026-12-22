function appLink(url) {
    const spotify = /^https:\/\/open\.spotify\.com\/(?:intl-[^/]+\/)?(track|album|playlist|artist|episode|show)\/([a-zA-Z0-9]+)(?:[/?#]|$)/.exec(url);
    if (spotify) return { label: "Open in Spotify", uri: `spotify:${spotify[1]}:${spotify[2]}` };
    const steam = /^https:\/\/store\.steampowered\.com\/app\/(\d+)(?:[/?#]|$)/.exec(url);
    if (steam) return { label: "Open in Steam", uri: "steam://store/" + steam[1] };
}

function welcome(name) {
    const rows = [
        { cells: [{ kind: "heading", text: name ? "Welcome to #" + name : "Welcome" }] },
        { cells: [{
            kind: "image", text: "Dice, from Wikimedia Commons",
            src: "https://upload.wikimedia.org/wikipedia/commons/thumb/4/47/PNG_transparency_demonstration_1.png/330px-PNG_transparency_demonstration_1.png"
        }] },
        { cells: [{ kind: "text", text: "This welcome is the Extras plugin's, in place of Yapfast's." }] }
    ];
    yapfast.post("ui.set_slot", { slot: "timeline.intro", tree: { rows } });
}

yapfast.register({
    hook({ subject: { link, switcher } }) {
        if (link) {
            const offer = appLink(link.url);
            if (offer) return { changed: { link: { ...link, offer } } };
        }
        if (switcher) {
            switcher.places.sort((a, b) => Number(b.kind === "dm") - Number(a.kind === "dm"));
            return { changed: { switcher } };
        }
    },
    event({ events }) {
        for (const { kind, payload } of events) {
            const person = payload.person ?? "someone";
            const toast = text => yapfast.post("ui.toast", { text });
            switch (kind) {
                case "startup_timing":
                    if (typeof payload.ready_ms === "number")
                        yapfast.post("window.set_title", { suffix: `ready in ${(payload.ready_ms / 1000).toFixed(1)} s` });
                    break;
                case "relationship_add": toast(person + " is your friend now"); break;
                case "relationship_remove":
                    if (payload.was === "friend") toast(person + " is no longer your friend");
                    break;
                case "relationship_request":
                    if (payload.incoming) toast(person + " sent you a friend request");
                    break;
                case "room_selected": welcome(payload.name); break;
            }
        }
    }
});
