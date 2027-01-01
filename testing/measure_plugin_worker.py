#!/usr/bin/env python3
"""Measure a fresh Linux QuickJS worker with synthetic events and optional catalog activation."""

import argparse
import hashlib
import json
import os
import statistics
import subprocess
import tempfile
from pathlib import Path
from time import perf_counter_ns, sleep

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
            reply.write(
                frame(
                    REPLY,
                    payload["call"],
                    dict(
                        t="return",
                        plugin=payload["plugin"],
                        call=payload["call"],
                        answer="unsupported",
                    ),
                )
            )
            reply.flush()
        if payload["t"] == expected:
            return payload


def exchange(child, request, wanted):
    child.stdin.write(request)
    child.stdin.flush()
    return receive(child.stdout, wanted)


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
        load = dict(
            script=str(script),
            script_sha256=hashlib.sha256(data).hexdigest(),
            memory_pages=meta.get("limits", {}).get("memory_pages", 256),
        )
        requests[plugin] = frame(
            REQUEST, 0, dict(t="kept", plugin=plugin, settings=settings, storage=storage)
        ) + frame(REQUEST, i, dict(t="activate", plugin=plugin, load=load))

    with subprocess.Popen(
        [binary, "run", "--store", folder], env={}, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as child:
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
        result = dict(
            plugins=len(requests),
            all_ms=(perf_counter_ns() - start) / 1e6,
            all_MiB=memory(child.pid),
        )
        for plugin in requests:
            child.stdin.write(frame(REQUEST, 0, dict(t="evict", plugin=plugin)))
        child.stdin.flush()
        if child.wait(timeout=5):
            raise RuntimeError(f"worker exited with {child.returncode}")
        return result


def measure(binary, folder, source, events, handoff_bytes):
    args = [binary, "run", "--store", folder]
    load = dict(
        script=str(source),
        memory_pages=256,
        script_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
    )
    if handoff_bytes:
        load["state"] = "a" * handoff_bytes
    plugins = [f"org.example.echo{i}" for i in range(50)]
    event = dict(
        kind="message_create",
        room="100",
        network="discord",
        at=1000000,
        author="42",
        own=False,
        payload=dict(id="200000", author="42", body="x" * 1024),
    )
    requests = [
        frame(REQUEST, i + 100, dict(t="event", plugin=plugins[i % 50], events=[event]))
        for i in range(events)
    ]
    result = {"bytes": binary.stat().st_size}
    start = perf_counter_ns()
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env={}) as child:
        exchange(child, frame(HELLO, 1, dict(t="hello", api=2)), "ready")
        result["ready_ms"] = (perf_counter_ns() - start) / 1e6
        result["ready_MiB"] = memory(child.pid)
        start = perf_counter_ns()
        for i, plugin in enumerate(plugins):
            reply = exchange(
                child,
                frame(REQUEST, i + 2, dict(t="activate", plugin=plugin, load=load)),
                "activated",
            )
            if reply["plugin"] != plugin or reply.get("state") != load.get("state"):
                raise RuntimeError(f"unexpected activation reply for {plugin}")
            if i == 0:
                result["first_ms"] = (perf_counter_ns() - start) / 1e6
                result["one_MiB"] = memory(child.pid)
        result["all_ms"] = (perf_counter_ns() - start) / 1e6
        result["all_MiB"] = memory(child.pid)
        before = cpu(child.pid)
        times = []
        for request in requests:
            start = perf_counter_ns()
            exchange(child, request, "event_done")
            times.append(perf_counter_ns() - start)
        result["cpu_s"] = cpu(child.pid) - before
        result["p99_us"] = statistics.quantiles(times, n=100)[-1] / 1000
        result["end_MiB"] = memory(child.pid)
    if child.returncode:
        raise RuntimeError(f"worker exited with {child.returncode}")
    return result


def heap_probe(binary, folder, runs):
    """Measure consecutive replies across a usage sample on a nearly full 16 MiB heap."""
    source = folder / "heap.js"
    source.write_text("""
        const a = [];
        for (let i = 0; i < 99000; i++) a.push({i, j:i+1, k:i+2});
        yapfast.register({command(){return {value:a.length};}});
    """)
    plugin = "org.example.heap"
    load = dict(
        script=str(source),
        memory_pages=256,
        script_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
    )
    pairs = []
    with subprocess.Popen(
        [binary, "run", "--store", folder], env={}, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as child:
        exchange(child, frame(HELLO, 1, dict(t="hello", api=2)), "ready")
        exchange(
            child, frame(REQUEST, 2, dict(t="activate", plugin=plugin, load=load)), "activated"
        )
        for i in range(runs):
            # Leave time for the previous pair's trailing usage report.
            sleep(2.08)
            pair = []
            for j in range(2):
                request = frame(
                    REQUEST,
                    3 + i * 2 + j,
                    dict(t="command", plugin=plugin, command=dict(name="demo", options={})),
                )
                start = perf_counter_ns()
                reply = exchange(child, request, "command_done")
                pair.append((perf_counter_ns() - start) / 1e6)
                if reply["outcome"] != {"value": 99000}:
                    raise RuntimeError(reply)
            pairs.append(pair)
    if child.returncode:
        raise RuntimeError(f"worker exited with {child.returncode}")
    return {
        "first_ms": statistics.median(a for a, _ in pairs),
        "second_ms": statistics.median(b for _, b in pairs),
        "pair_ms": statistics.median(a + b for a, b in pairs),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("helper", type=Path)
    parser.add_argument(
        "--handoff-bytes", type=int, default=0, help="Initial state per echo plugin, up to 256 KiB"
    )
    parser.add_argument(
        "--catalog", type=Path, help="Also activate 50 bundles from a built API 2 catalog"
    )
    parser.add_argument(
        "--heap-probe",
        action="store_true",
        help="Measure pairs of commands on a nearly full heap instead of echo events",
    )
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--events", type=int, default=10000)
    args = parser.parse_args()
    if not 0 <= args.handoff_bytes <= 256 * 1024:
        parser.error("--handoff-bytes must be between 0 and 262144")
    if args.runs < 1 or args.events < 2:
        parser.error("need at least one run and two events")
    if args.heap_probe:
        with tempfile.TemporaryDirectory() as work:
            print("heap median", heap_probe(args.helper.resolve(), Path(work), args.runs))
        return
    samples = []
    for _ in range(args.runs):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            source = folder / "echo.js"
            source.write_bytes((ROOT / "testing/plugins/echo.js").read_bytes())
            sample = measure(args.helper.resolve(), folder, source, args.events, args.handoff_bytes)
            samples.append(sample)
            print("echo", json.dumps(sample), flush=True)
    print("echo median", {k: statistics.median(s[k] for s in samples) for k in samples[0]})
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
