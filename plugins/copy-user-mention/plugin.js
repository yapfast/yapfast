(() => {
  // sdk/index.ts
  var register = (plugin) => yapfast.register(plugin), call = (method, ...args) => yapfast.call(method, ...args), post = (method, payload) => {
    let send = yapfast.post;
    send(method, payload);
  };
  function setting(key, fallback) {
    let reply = call("settings.get", { key });
    return reply !== "unsupported" && "ok" in reply && typeof reply.ok === typeof fallback ? reply.ok : fallback;
  }

  // plugins/copy-user-mention/plugin.ts
  register({
    input({ kind, action, target }) {
      if (kind !== "menu" || action !== "copy" || !target)
        return;
      let id = target.trim(), match = /^(?:discord:)?(\d{1,20})$/.exec(id) ?? /^<@!?(\d{1,20})>$/.exec(id), text = match ? `<@${match[1]}>` : /^@.+:/.test(id) ? id : null;
      if (!text) {
        post("ui.toast", { text: "Couldn't copy the mention: they have no Discord ID" });
        return;
      }
      if (post("clipboard.write", { text }), setting("toast", !1))
        post("ui.toast", { text: `Copied ${text}` });
    }
  });
})();
