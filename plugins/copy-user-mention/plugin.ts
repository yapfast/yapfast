// Port of the Yapfast catalog's Copy User Mention (6gah, GPL-3.0-or-later).
import { post, register, setting } from "../../sdk";

register({
    input({ kind, action, target }) {
        if (kind !== "menu" || action !== "copy" || !target) return;
        const id = target.trim();
        const match = /^(?:discord:)?(\d{1,20})$/.exec(id) ?? /^<@!?(\d{1,20})>$/.exec(id);
        const text = match ? `<@${match[1]}>` : /^@.+:/.test(id) ? id : null;
        if (!text) {
            post("ui.toast", { text: "Couldn't copy the mention: they have no Discord ID" });
            return;
        }
        post("clipboard.write", { text });
        if (setting("toast", false)) post("ui.toast", { text: `Copied ${text}` });
    }
});
