"""Install the SDK release artifact, build both starters and exercise API 2."""

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "testing"))
from measure_plugins import REPLY, REQUEST, Helper

SDK = Path(__file__).resolve().parents[1]
ROOT = SDK.parent
WORKER = ROOT / "target/fast/yapfast-plugins"


def bun(folder, *args, failure=None):
    run = subprocess.run(
        ["bun", *args],
        check=False,
        cwd=folder,
        timeout=60,
        text=True,
        env={**os.environ, "YAPFAST_PLUGINS": str(WORKER)},
        stderr=subprocess.PIPE if failure else None,
    )
    if failure:
        assert run.returncode and failure in run.stderr, run.stderr
    else:
        run.check_returncode()


def exercise(folder, hook=False, focus=False):
    meta = json.loads((folder / "yapfast-plugin.json").read_text())
    plugin = meta["id"]
    worker = Helper(WORKER, folder, None)
    try:
        worker.hello()
        worker.send(
            REQUEST,
            0,
            dict(t="kept", plugin=plugin, settings={"greeting": "  Ahoj!  "}, storage={}),
        )
        worker.activate(plugin, folder / "plugin.js", 256)
        if focus:
            event = dict(kind="app_focus", network="discord", at=1, payload=dict(focused=True))
            worker.send(REQUEST, 5, dict(t="event", plugin=plugin, events=[event]))
            saved = worker.wait(lambda m: m.get("t") == "call", 5, "counter write")
            assert saved["request"] == dict(
                method="storage.set", payload=dict(key="count", value=1)
            ), saved
            worker.send(
                REPLY,
                saved["call"],
                dict(t="return", plugin=plugin, call=saved["call"], answer={"ok": True}),
            )
            draw = worker.wait(lambda m: m.get("t") == "call", 5, "counter banner")
            assert draw["request"]["method"] == "ui.set_slot", draw
            payload = draw["request"]["payload"]
            assert payload["slot"] == "banner" and '"text": "1"' in json.dumps(payload["tree"]), (
                payload
            )
        elif hook:
            draft = dict(room="r", body="Hi", attachments=[])
            request = dict(hook="message_pre_send", subject=dict(draft=draft))
            worker.send(REQUEST, 4, dict(t="hook", chain=[plugin], request=request))
            done = worker.wait(lambda m: m.get("t") == "hook_done", 5, "hook")
            assert (
                not done["failures"]
                and done["outcome"]["changed"]["draft"]["body"] == "Hi\nSent from Yapfast"
            ), done
        else:
            command = dict(name=meta["commands"][0]["name"], options={})
            worker.send(REQUEST, 3, dict(t="command", plugin=plugin, command=command))
            done = worker.wait(lambda m: m.get("t") == "command_done", 5, "greeting")
            assert done["outcome"] == {"notice": {"text": "Ahoj!"}}, done
    finally:
        worker.close()


with tempfile.TemporaryDirectory(prefix="yapfast-sdk-") as tmp:
    root = Path(tmp)
    bun(SDK, "pm", "pack", "--destination", tmp)
    (archive,) = root.glob("*.tgz")
    for name in ("hello-js", "hello-ts"):
        js = name.endswith("-js")
        project = root / name
        bun(root, str(SDK / "cli/main.ts"), "init", name, *(["--js"] if js else []))
        package = project / "package.json"
        config = json.loads(package.read_text())
        config["devDependencies"]["@yapfast/sdk"] = "file:../" + archive.name
        package.write_text(json.dumps(config))
        bun(project, "install", "--ignore-scripts")
        if not js:
            # The installed CLI must also work before the SDK is published.
            bun(project, "run", "yapfast-plugin", "init", "nested")
            nested = project / "nested"
            dep = json.loads((nested / "package.json").read_text())["devDependencies"][
                "@yapfast/sdk"
            ]
            assert dep.startswith("file:") and (nested / dep[5:] / "index.ts").is_file(), dep
            bun(nested, "install", "--ignore-scripts")
            bun(nested, "run", "check")
            bun(project, "test")
        bun(project, "run", "check")
        exercise(project if js else project / "dist")
        if js:
            path = project / "plugin.js"
            path.write_text("yapfast.register({ activate() { throw Error('bad activation') } });")
            bun(project, "run", "check", failure="bad activation")
            path.write_text("yapfast.register({});")
            manifest = project / "yapfast-plugin.json"
            meta = json.loads(manifest.read_text())
            meta["limits"] = {"memory_pages": 0}
            manifest.write_text(json.dumps(meta))
            bun(project, "run", "check", failure="memory")
        else:
            # Run the published examples verbatim, including the mock test.
            signature, focus, test = re.findall(
                r"```ts\n(.*?)```", (SDK / "README.md").read_text(), re.S
            )
            entry = project / "src/plugin.ts"
            entry.write_text(signature)
            (project / "plugin.test.ts").write_text(test)
            bun(project, "test")
            bun(project, "run", "check")
            exercise(project / "dist", hook=True)
            entry.write_text(focus)
            bun(project, "run", "check")
            exercise(project / "dist", focus=True)
