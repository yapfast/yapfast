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

  // plugins/signature/plugin.ts
  var override, changes;
  function on() {
    return override ?? setting("start_on", !0);
  }
  function draw() {
    if (!setting("show_button", !0)) {
      post("ui.clear_slot", { slot: "composer" });
      return;
    }
    let selected = on(), text = selected ? "Disable Signature" : "Enable Signature";
    post("ui.set_slot", { slot: "composer", tree: { rows: [{ cells: [{
      kind: "button",
      id: "toggle",
      text,
      tooltip: text,
      selected,
      icon: selected ? "pencil-off" : "pencil",
      tone: selected ? "danger" : "normal"
    }] }] } });
  }
  register({
    activate() {
      let saved = call("storage.get", { key: "on" });
      if (saved !== "unsupported" && "ok" in saved && typeof saved.ok === "boolean")
        override = saved.ok;
      let watch = call("settings.on_change");
      if (watch !== "unsupported" && "pending" in watch)
        changes = watch.pending.tag;
      draw();
    },
    event({ results }) {
      if (results.some((result) => String(result.call) === changes))
        draw();
    },
    input({ kind, id, action }) {
      if (kind === "widget" ? id !== "toggle" : !["menu", "keybind"].includes(kind) || action !== "toggle")
        return;
      override = !on(), call("storage.set", { key: "on", value: override }), draw();
    },
    hook({ hook, subject }) {
      if (hook !== "message_pre_send" || !("draft" in subject) || !on())
        return;
      let { body } = subject.draft, name = setting("name", "a chronic discord user").trim();
      if (!name || !body.trim() || setting("skip_short", !1) && !/\S\s+\S/.test(body))
        return;
      let line = [setting("header", ">").trim(), name].filter(Boolean).join(" ");
      if (body.trimEnd().endsWith(line))
        return;
      return { changed: { draft: { ...subject.draft, body: body + `
` + line } } };
    }
  });
})();
