#!/usr/bin/env python3
"""Measure a fresh Linux worker. Optionally compare an archived API 1 executable."""
import argparse
import hashlib
import json
import os
import statistics
import subprocess
import tempfile
from pathlib import Path
from time import perf_counter_ns

from measure_plugins import HEADER, HELLO, REPLY, REQUEST, ROOT, frame


# Fixed sample of different API 2 bundles, independent of marketplace order.
CATALOG = """
anonymise-file-names auto-dnd-while-playing call-timer character-counter clear-urls
custom-timestamps friends-page-sort game-activity-toggle message-click-actions message-logger
music-rich-presence permissions-viewer picker-emoji pin-dms platform-indicators
read-all-notifications-button reveal-all-spoilers send-timestamps server-info show-connections
show-me-your-name silent-typing unsuppress-embeds user-voice-show view-icons
better-activities better-folders block-keywords blur-nsfw bypass-status
channel-tabs edit-users fake-nitro hide-servers image-zoom member-count notification-volume
one-ping-per-dm open-in-app quick-mention quick-reply reply-ping-control reverse-image-search
role-color-everywhere show-badges-in-chat show-hidden-channels show-roles-in-chat
split-messages spotify-controls translate
""".split()


def receive(pipe, expected, reply=None):
    while True:
        size, _, _ = HEADER.unpack(pipe.read(HEADER.size))
        payload = json.loads(pipe.read(size))
        if payload["t"] == "fault":
            raise RuntimeError(payload)
        if payload["t"] == "call":
            if reply is None:
                raise RuntimeError(payload)
            reply.write(frame(REPLY, payload["call"], dict(
                t="return", plugin=payload["plugin"], call=payload["call"], answer="unsupported")))
            reply.flush()
        if payload["t"] == expected:
            return payload


def memory(pid):
    with open(f"/proc/{pid}/smaps_rollup") as status:
        for line in status:
            if line.startswith("Anonymous:"):
                return int(line.split()[1]) / 1024
    raise RuntimeError("anonymous memory unavailable")


def cpu(pid):
    ticks = Path(f"/proc/{pid}/stat").read_text().split()
    return (int(ticks[13]) + int(ticks[14])) / os.sysconf("SC_CLK_TCK")


def catalog_activation(binary, repo, folder):
    """Time activation with default settings, empty storage and no live account."""
    requests = {}
    for i, name in enumerate(CATALOG, 1):
        package = repo / "packages" / name
        meta = json.loads((package / "yapfast-plugin.json").read_bytes())
        plugin = meta["id"]
        script = folder / f"{name}.js"
        data = (package / "plugin.js").read_bytes()
        script.write_bytes(data)
        settings = {s["key"]: s["default"] for s in meta.get("settings", []) if "default" in s}
        storage = {} if "storage" in meta["permissions"]["capabilities"] else None
        load = dict(script=str(script), script_sha256=hashlib.sha256(data).hexdigest(),
                    memory_pages=meta.get("limits", {}).get("memory_pages", 256))
        requests[plugin] = (
            frame(REQUEST, 0, dict(t="kept", plugin=plugin, settings=settings, storage=storage))
            + frame(REQUEST, i, dict(t="activate", plugin=plugin, load=load)))

    with subprocess.Popen([binary, "run", "--store", folder], env={},
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        child.stdin.write(frame(HELLO, 0, dict(t="hello", api=2)))
        child.stdin.flush()
        receive(child.stdout, "ready")
        start = perf_counter_ns()
        for plugin, request in requests.items():
            child.stdin.write(request)
            child.stdin.flush()
            activated = receive(child.stdout, "activated", child.stdin)
            if activated["plugin"] != plugin:
                raise RuntimeError(activated)
        result = dict(plugins=len(requests), all_ms=(perf_counter_ns() - start) / 1e6,
                      all_MiB=memory(child.pid))
        for plugin in requests:
            child.stdin.write(frame(REQUEST, 0, dict(t="evict", plugin=plugin)))
        child.stdin.flush()
        if child.wait(timeout=5):
            raise RuntimeError(f"worker exited with {child.returncode}")
        return result


def measure(binary, folder, source, api, events):
    args = [binary, "run", "--store", folder]
    env = {}
    load = {"script": str(source), "memory_pages": 256,
            "script_sha256": hashlib.sha256(source.read_bytes()).hexdigest()}
    if api == 1:
        args += ["--cache", folder / "cache"]
        env["RAYON_NUM_THREADS"] = "2"
        load = {"wasm": str(source), "wasi": False, "memory_pages": 256}
    plugins = [f"org.example.echo{i}" for i in range(50)]
    event = dict(kind="message_create", room="100", network="discord", at=1000000,
                 author="42", own=False, payload=dict(id="200000", author="42", body="x" * 1024))
    requests = [frame(REQUEST, i + 100, dict(t="event", plugin=plugins[i % 50], events=[event]))
                for i in range(events)]
    result = {"bytes": binary.stat().st_size}
    start = perf_counter_ns()
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env) as child:
        def exchange(request, wanted):
            child.stdin.write(request)
            child.stdin.flush()
            return receive(child.stdout, wanted)

        exchange(frame(HELLO, 1, dict(t="hello", api=api)), "ready")
        result["ready_ms"] = (perf_counter_ns() - start) / 1e6
        result["ready_MiB"] = memory(child.pid)
        start = perf_counter_ns()
        for i, plugin in enumerate(plugins):
            exchange(frame(REQUEST, i + 2, dict(t="activate", plugin=plugin, load=load)), "activated")
            if i == 0:
                result["first_ms"] = (perf_counter_ns() - start) / 1e6
                result["one_MiB"] = memory(child.pid)
        result["all_ms"] = (perf_counter_ns() - start) / 1e6
        result["all_MiB"] = memory(child.pid)
        before = cpu(child.pid)
        times = []
        for request in requests:
            start = perf_counter_ns()
            exchange(request, "event_done")
            times.append(perf_counter_ns() - start)
        result["cpu_s"] = cpu(child.pid) - before
        result["p99_us"] = statistics.quantiles(times, n=100)[-1] / 1000
        result["end_MiB"] = memory(child.pid)
    if child.returncode:
        raise RuntimeError(f"worker exited with {child.returncode}")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("helper", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--catalog", type=Path, help="Also activate 50 bundles from a built API 2 catalog")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--events", type=int, default=10000)
    args = parser.parse_args()
    builds = [(2, args.helper, "echo.js", (ROOT / "testing/plugins/echo.js").read_bytes())]
    if args.baseline:
        old = subprocess.check_output(
            ["git", "show", "a55b3e606c3c0ffeec359a34f2f63c34bd4f26d3:testing/plugins/echo.wasm"],
            cwd=ROOT)
        builds.append((1, args.baseline, "echo.wasm", old))
    results = {api: [] for api, *_ in builds}
    for _ in range(args.runs):
        for api, binary, name, data in builds:
            with tempfile.TemporaryDirectory() as work:
                source = Path(work) / name
                source.write_bytes(data)
                sample = measure(binary.resolve(), Path(work), source, api, args.events)
                results[api].append(sample)
                print(api, json.dumps(sample), flush=True)
        builds.reverse()
    for api, samples in results.items():
        print(api, "median", {k: statistics.median(s[k] for s in samples) for k in samples[0]})
    if args.catalog:
        samples = []
        for _ in range(args.runs):
            with tempfile.TemporaryDirectory() as work:
                sample = catalog_activation(args.helper.resolve(), args.catalog, Path(work))
                samples.append(sample)
                print("catalog", json.dumps(sample), flush=True)
        print("catalog median", {k: statistics.median(s[k] for s in samples) for k in samples[0]})


if __name__ == "__main__":
    main()
