# Resource measurements

## Vesktop 1.6.7 and Yapfast

| | Vesktop memory | Yapfast memory | Vesktop CPU | Yapfast CPU |
| --- | --- | --- | --- | --- |
| Idle | 724 MB | 30 MB (−96%) | 0.11% | 0.015% (−86%) |
| Image-heavy channel | 706 MB | 41 MB (−94%) | 0.17% | 0.008% (−95%) |
| In a call | 888 MB | 44 MB (−95%) | 0.46% | 0.33% (−28%) |
| Sharing your screen¹ | 1,013 MB | 113 MB (−89%) | 2.15% | 1.1% (−48%) |

Vesktop is basically Discord's own app: the same Discord web app, in the same
Electron, with Vencord on top. So its numbers stand in for Discord's.

¹ Sharing a 1920×1080 monitor at 30 frames a second, while in the call.
Yapfast encodes on the graphics card when it has an encoder, here NVENC
sending H264. Encoding on the processor with x264 instead, it takes 126 MB and
2.5%, a little more CPU than Vesktop.

<details>
<summary>How these were measured</summary>

Measured on 25 October 2026, and screen sharing on 27 October, on the same
PC: an AMD Ryzen 9 9900X (12 cores, 24 threads) with 32 GB of RAM and an NVIDIA
RTX 3090 (driver 580), under NixOS with Hyprland, and each app's default
renderer (the GPU for Vesktop, the CPU for Yapfast). Yapfast is the 0.2.0 Linux
release binary, except while sharing a screen: that's main after 0.2.0, which
encodes on the GPU, or with x264 in place of OpenH264, built for Discord alone
and optimized as the release is.

Memory is what Windows' Task Manager counts: each app's own memory across all
its processes, without the program files and fonts it maps from disk. On
Linux, that's the private anonymous memory of every process in the app, plus
Yapfast's window frames, which Yapfast draws itself. While NVENC encodes, the
NVIDIA driver also maps about 21 MB of shared memory into the stream's process,
which this leaves out, as it leaves out other shared memory. CPU counts the
whole processor as 100%. The percentages compare Yapfast with Vesktop.

Vesktop's window was maximized at 1920×1044. Yapfast's was 1920×1080 on the
test display, and 941×1020 while sharing on the desktop.

- Idle: a DM open, a minute or two after starting.
- Image-heavy channel: scrolled up through about a hundred pictures, then back
  down to the newest.
- In a call: measured from the call's third minute to its fifth, with the
  microphone on and a text channel open. Yapfast's memory held steady from
  the second minute to the sixteenth.
- Sharing your screen: the call, live with one monitor, measured from the
  stream's second minute to its third. Yapfast captures and encodes in a
  second process that runs only while the stream is live; it takes about
  73 MB of the 113 MB. The stream starts in H265, which the test server
  accepts, and switches to H264 a second later, when a viewer who decodes only
  H264 starts watching, as one of Discord's clients would.

Vesktop ran on a real account, which has more servers than Yapfast's, once
for each scenario; its call had one friend talking now and then. Yapfast ran
against the local test server (`testing/fake_discord.ts`), five times for each
scenario, which stayed within 1 MB of each other, and twice for screen
sharing; its call had three people talking without pause. Yapfast shared a
real screen on the Hyprland desktop through the screen sharing portal.

The scripts behind these numbers, with their raw samples, are in the private
`2026-10-25-release-summary` folder beside this file. `suite.sh` ran the idle,
image-heavy and call scenarios through `scripts/ui-session`,
`desktop-share/run.sh` ran screen sharing on the real desktop, and `sample.py`
sampled each app's whole process tree once a second.

</details>

## Targets

| Scenario | Ceiling |
| --- | --- |
| Settled idle after the first sync | Under 250 MiB and under 1% of one core |
| Ten-person audio call | Under 400 MiB |
| Inactive window | No continuous rendering |

These are ceilings; aim lower where the numbers allow. Check them on a
machine of about four cores with 8 GB of RAM and integrated graphics, and on
real Windows.

### Plugins

| Scenario | Ceiling |
| --- | --- |
| Plugins compiled in, none enabled | No helper process and no thread of its own, the parent's `RssAnon` within noise (≤ 100 KiB), idle CPU unchanged, no timers |
| Enabled, none activated yet | As above, plus ≤ 16 KiB a plugin for its registry entry |
| The last plugin disabled or evicted | Helper exited; the parent back within 256 KiB of its earlier level |
| The helper alive with one small plugin | ≤ 6 MiB `RssAnon` |
| Ten activated plugins with 2 MiB modules | ≤ 16 MiB `RssAnon` before their own heaps |
| An event to a subscribed plugin, 1 KiB | ≤ 50 µs p99 of overhead, pipe included |
| An event nobody subscribed to | One relaxed atomic load |
| Startup with plugins installed, none needing `startup` | ≤ 1 ms added on the UI thread |
| The UI thread | Never runs JavaScript, never waits on the helper |

A ceiling here is what the design is meant to reach, not a reading: the helper
stays inside one budget by admission control over its instances, and each
instance inside its own. How the rules that follow from these numbers are kept
is in [plugins](../plugins/README.md#keeping-it-small), and the budgets the
helper enforces itself — 2 GiB of summed instance limits, 256 pages an
instance by default — in [the helper](../plugins/host.md#eviction-and-the-memory-budget).

## How to measure

Measure a `measure` build of the release features, which are the default.
`measure` is optimized as `fast` is and builds into a target folder of its
own, so a measurement never runs a build that tests or local runs made. Use
`release` only when the question is the shipped build's absolute number.

```sh
nix develop path:./nix --command cargo build --locked --profile measure --bin yapfast
```

`scripts/ui-session start --discord --profile measure` builds the same and
runs it against `testing/fake_discord.ts` on a private display; `--bin PATH`
runs a build saved outside `target` instead, so two builds can alternate.

Report memory as the table above does: what Windows' Task Manager shows, the
private working set, and on Linux the app's `RssAnon`, plus `VmSwap` when the
host swaps. RSS and PSS also count the mapped code and fonts, and they fall
whenever the kernel reclaims those pages, so they mislead on a busy host.

To compare two builds, use glibc's heap in use, which reclaim doesn't move:
append `stats` to `.local/ui-session/window-control`, and Yapfast writes
glibc's `malloc_stats` to `.local/ui-session/yapfast.log`.

`scripts/measure-process PID --seconds N` samples one process once a second
and prints the mean and peak RSS, mean PSS and CPU, with one core as 100%; it
doesn't read `RssAnon`. For a process's lifetime peak, read `VmHWM` from
`/proc/PID/status`. `testing/measure_tray.py` measures anonymous memory plus
swap and heap in use with #general open, closed to the tray and in a call;
it takes `--bin` for a saved build. The other `testing/measure_*.py` harnesses
and `testing/join_voice.py` cover cameras, scrolling, the network builds and
joining a call.

The Matrix screenshot harnesses locate the rail in the current default
Bonfire theme or in Yap, which older fixtures can keep. The network harness
uses the same locator and reads the screenshot's actual dimensions.
It compares Discord alone with Discord plus Matrix; `desktop` includes
Discord, so a Matrix-only window is not a supported comparison. Prepare
the two binaries on Linux before starting the harness:

```sh
nix develop path:./nix --command cargo build --locked --profile measure --bin yapfast
mkdir -p target/networks
cp target/measure/yapfast target/networks/yapfast-discord
nix develop path:./nix --command cargo build --locked --profile measure --bin yapfast --features matrix
cp target/measure/yapfast target/networks/yapfast-combined
```

The harness runs both builds against test services, including during the
Matrix warm-up, so the combined build does not use a real Discord account.

Alternate the builds over several runs and give the spread between runs of
one build. Keep the hardware, workload, warm-up, window state and memory
metric with every result. Dated records of past measurements are in the
private `records.md` beside this file.

### The plugin helper

[QuickJS worker measurements](#plugin-worker-measurements) cover the production worker, memory,
startup, event processing and binary size. For the eviction check, run
`python3 testing/measure_plugins.py --helper target/measure/yapfast-plugins --plugin testing/plugins/echo.js`
on Linux. The helper should leave after the final eviction. Run
[the parent measurement](../plugins/testing.md) separately. To exercise the
desktop preview on a private display, build both measure binaries, then pass
`--parent target/measure/yapfast --plugin-dir plugins/ping` to the same script.
It stages a trusted sample in a temporary store with startup activation and
uses the specified worker for the preview.

## Plugin worker measurements

These are Linux x86-64 medians of five fresh processes per build, alternating
order on a Ryzen 9 9900X, Linux 6.18.55. Both are dedicated production workers.
The baseline is the archived locked build of
`a55b3e606c3c0ffeec359a34f2f63c34bd4f26d3`. The current build embeds QuickJS
through rquickjs 0.15.0. One MiB is 1,048,576 bytes.

| Measurement | API 1 baseline | API 2 QuickJS |
| --- | ---: | ---: |
| Stripped helper, bytes | 28,217,008 | 14,070,696 |
| Stripped helper, MiB | 26.91 | 13.42 |
| Spawn to Ready, ms | 1.23 | 1.08 |
| First activation after Ready, ms | 4.44 | 0.58 |
| All 50 activations including first, ms | 15.65 | 14.82 |
| Anonymous memory at Ready, MiB | 0.94 | 0.66 |
| With one active plugin, MiB | 1.86 | 0.90 |
| With 50 active plugins, MiB | 7.47 | 10.47 |
| After 10,000 events, MiB | 7.49 | 10.49 |
| Worker CPU for 10,000 events, seconds | 0.19 | 0.20 |
| Event round trip p99, µs | 27.04 | 24.98 |

The executable shrank by 50.1%. With 50 minimal instances the new worker
used 3.00 MiB more anonymous memory. Each plugin owns a separate runtime.
The CPU difference was one clock tick. The runs do not establish a CPU win.
The test deliberately repeats a tiny handler, so it leaves out most of a
real plugin's workload. In a separate four-instance eviction run the new
worker had seven threads at rest and under load, and exited after the last
eviction in three of three runs.

In a separate test, 50 different bundles from the API 2 catalog at
`80cdf5a` activated together in one worker. Median activation time after
Ready was 233.59 ms for all 50, with 25.19 MiB of anonymous memory. The
worker exited after eviction in all five runs. This sample forces sequential
activation with default settings, empty storage and each manifest's memory
limit. Other host calls receive an unsupported response. It measures startup
without subsequent message traffic. There is no matching API 1 catalog run.

### Reproduce

Build the helper in each checkout with its locked dependencies. Save the
baseline executable outside the build tree. Use the same toolchain for both.

```sh
nix develop path:./nix --command env CARGO_PROFILE_MEASURE_CODEGEN_UNITS=1 CARGO_PROFILE_MEASURE_LTO=thin CARGO_PROFILE_MEASURE_STRIP=symbols CARGO_PROFILE_MEASURE_INCREMENTAL=false cargo build --locked --profile measure -j8 -p yapfast-plugin-host
python3 -B testing/measure_plugin_worker.py target/measure/yapfast-plugins --baseline /tmp/yapfast-sizes/bin/wasm
python3 -B testing/measure_plugins.py --helper target/measure/yapfast-plugins --plugin testing/plugins/echo.js --settle 0.1 --timeout 5
```

For the mixed sample, add `--catalog /path/to/yapfast-plugins` to the
first Python command. The directory must contain the built API 2 packages.
The script fixes the sample and order in `CATALOG` and stages the scripts
in a temporary store before starting the timer.

[The benchmark](../../testing/measure_plugin_worker.py) also runs without
`--baseline`. The comparison needs the base commit in Git for its echo
fixture. Each worker starts with a fresh store and the baseline gets a fresh
compile cache. Each id loads the same echo fixture for its API, with a 16 MiB
budget. The driver sends one request at a time over the real pipe and awaits
each answer. The 50 activations include a memory sample after the first.
Events are synthetic message creates with a 1 KiB body, round-robin across
50 ids. Time covers the request and response, excluding request generation.
CPU is worker user plus system ticks from `/proc/PID/stat` over the event loop,
at 10 ms resolution here. Memory is `Anonymous` from `smaps_rollup`, excluding
mapped code. These are point samples, not peaks. OS file caches were warm.

This exercise does not measure full catalog behavior, parent UI latency,
packaged downloads, live service traffic or Windows. Hardware scheduling
and background load affect the timings. Use a representative plugin workload
before extrapolating these numbers to a full catalog.
