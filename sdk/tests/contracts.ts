import { call, post, register, settings, definePlugin, type Method, type Methods, type Payloads, type Result } from "../index";
import { mockPlugin } from "../testing";

type NoExtraMethods<T extends never> = T;
type Check = NoExtraMethods<Exclude<keyof Methods, Method>>;
// @ts-expect-error unknown method
call("settings.gte", { key: "test" });
// @ts-expect-error storage keys are strings
call("storage.get", { key: 99 });
// @ts-expect-error payload required
call("ui.toast");
// @ts-expect-error toast text must be a string
post("ui.toast", { text: 42 });
// @ts-expect-error nested UI components also have a schema
post("ui.set_slot", { slot: "composer", tree: { rows: [{ cells: [{ kind: "fake" }] }] } });
// @ts-expect-error async handlers are unsupported
register({ async activate() {} });
const time = call("app.now");
if (time !== "unsupported" && "ok" in time) time.ok.toFixed();
const plugin = definePlugin({
    name: "Test", id: "org.test.test", description: "Test", version: "1.0.0",
    settings: { on: settings.bool({ default: true, label: "Enabled" }) },
    hooks: {
        messagePreSend({ draft, settings }) {
            // @ts-expect-error unknown setting
            settings.bad;
            if (settings.on) return draft;
        },
    },
    events: {
        message_create({ payload }) {
            if (!("truncated" in payload)) payload.body.trim();
        },
    },
});
const mock = mockPlugin(plugin);
mock.set("on", false);
// @ts-expect-error boolean settings cannot hold strings
mock.set("on", "false");

// Reply shapes emitted by the host, including the privacy fallback before
// the window has supplied its state and a player without a current item.
const off = { on: false, why: [], surfaces: {}, sounds_silenced: false, notifications_silenced: false };
off satisfies Result<"privacy.state">;
({ ...off, on: true, why: ["hand"], level: 2, surfaces: { usernames: 2 } }) satisfies Payloads["privacy_change"];
({ links: [{ url: "https://example.org", embeds: [] }], other: [] }) satisfies Result<"discord.unfurl">;
({ refused: { members: "pinned" } }) satisfies Result<"ui.fold_panes">;
({ playing: true, shuffle: true, repeat: "track", volume: 70, device: "Laptop" }) satisfies Result<"spotify.now">;
({ playing: false }) satisfies Payloads["spotify_state"];
const player = call("spotify.now");
if (player !== "unsupported" && "ok" in player) {
    // @ts-expect-error a stopped player can return null
    player.ok.playing;
    player.ok?.volume?.toFixed();
}
({ total: 0, hits: [], indexing: true }) satisfies Result<"messages.search">;
({ provider: "spotify", access_token: "test", token_type: "Bearer", expires_at_ms: 100, scopes: [] }) satisfies Result<"oauth.token">;
({ kind: "emoji", id: "1", name: "hi", inserted: true }) satisfies Payloads["expression_pick"];
({ kind: "image", message: "1", index: 0, url: "image.png", width: 42, height: 24 }) satisfies Payloads["media_open"];
({ message: "1", clicks: 1, own: true, ctrl: false, shift: false, alt: false, meta: true }) satisfies Payloads["message_click"];
