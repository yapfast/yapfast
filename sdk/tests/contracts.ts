import { call, post, register, settings, definePlugin, type Method, type Methods } from "../index";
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
