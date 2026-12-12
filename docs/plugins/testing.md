# Testing

The plugin system is tested at four levels, because four different things can be
wrong: a guest that breaks the ABI, the helper's ordering and deadlines, the
parent's permissions and network gate, and whether any of it happens at all in a
running Yapfast. Everything runs in the dev shell, with the `fast` profile, as
[the rest of the repository](../development.md) does.

## Standalone starters

From a checkout, run `cargo generate --path pdk --name greeter --define
language=rust --define plugin_id=com.example.greeter --no-workspace` with
an output directory outside Yapfast. Repeat for each [language](pdk.md#starting-here)
in a fresh directory. Follow the generated README. Check that the root
manifest names the built module and that Git includes it. Install the project
root, then try `/hello name: Ada`. Each starter should show a notice containing
`Ada`. A successful build alone cannot check the command's reply format.

## The `.wat` fixtures

`testing/plugins/*.wat` are hand-written WebAssembly text files, one per way a
plugin can behave. They need no WebAssembly toolchain: the helper compiles a
`.wat` as readily as a `.wasm`, and Extism calls an export with no arguments and
reads the answer out of the guest's memory, so a fixture is a short module and a
status code. Zero means the call succeeded.

| Fixture | What it does | What a test expects |
| --- | --- | --- |
| `echo.wat` | `yf_activate` succeeds and does nothing; `yf_event` copies its input back; `yf_hook` answers `"unchanged"` | The bytes a test sent come back through the pipe, the scheduler, the runtime and the guest's memory |
| `spin.wat` | Never leaves `yf_activate` | A `deadline` fault, and a helper still serving afterwards |
| `hog.wat` | Grows linear memory 64 pages at a time until the limit refuses | An `out_of_memory` fault, with the instance loaded under a small page limit |
| `trap.wat` | `unreachable` in `yf_activate` | A `trap` fault, a strike, and the helper carrying on with other plugins |
| `bad_activate.wat` | Returns a non-zero status from `yf_activate` | An `activate_failed` fault, and a helper that is still running |
| `bad_answer.wat` | Answers its own question where a `HookOutcome` belongs | A `bad_answer` fault, the message going out as it was, and the rest of the chain still running |
| `slow_host.wat` | Asks for `http.fetch` in `yf_event` and returns | The call arriving at the parent, its answer arriving as a later event, and another plugin still running while it waits |
| `filter.wat` | Answers `yf_hook` with a draft of its own: another room, other text | The chain carrying that draft, and the send going out with it — M4's first exit criterion |
| `spin_hook.wat` | Activates, then never leaves `yf_hook` | A `deadline` fault, the chain answering without it, and a helper still serving — M4's second |

`testing/plugins/showcase/` is a plugin to install whole, from a folder: a
`plugin.wat` with its `plugin.wasm`, a manifest, and a sound and a picture under
`assets`. Its commands send `audio.play` with its own asset, `files.save`,
`voice.state` and `assets.list`, and its `yf_decorate` answers a line, two marks
and a card. `e2e.rs` runs it through the real helper
(`the_showcase_decorates_and_its_new_calls_reach_the_parent`), and its record,
`showcase/plugin.wasm.sha256`, holds the module with its text, manifest and
assets, checked by the same script as the fixtures.

The bridge tests in `crates/yapfast-plugins/src/bridge/tests/` are grouped by
behavior. Run a category with `cargo test --profile fast -p yapfast-plugins
bridge::tests::hooks` or narrow the filter to a module such as
`bridge::tests::hooks::sends`.

For the showcase, `host_calls/assets.rs` checks permissions, file save limits
and access to packaged assets by name. `interface/inline_decorations.rs` checks
that a plugin activated by `decorate` can add its own annotation. Styling words
in the original message also requires `messages.read`.

`bridge/decorate_cache.rs` tests the cache itself: one question per
plugin version, text and message, a settings change forgetting a plugin's
answers, and the cap.

`echo.wat` exports all six guest functions because a hook chain may include it;
the exports a scenario never reaches return 0 with no answer, which the ABI reads
as nothing.

## The helper

```sh
cargo test --profile fast -p yapfast-plugin-host
```

That runs the crate's unit tests, which cover the parts that are decisions rather
than WebAssembly: the frame coding, the last report written before a pipe closes,
a log ring that keeps the newest lines and belongs to one plugin, the runtime's
classification of a trap against a deadline against running out of pages, a
hand-off cut on a character boundary, and a cache configuration whose path can't
be broken by a quote.

The scheduler is driven through the `Backend` trait with a fake runtime, so lane
priority, one FIFO mailbox per plugin, deadline firing, strike counting and
admission against the helper's budget are tested without loading a module. That
separation is why `backend.rs` exists: the scheduler decides when and in what
order, and knows nothing about Extism.

The fixtures are what `crates/yapfast-plugin-host/tests/e2e.rs` drives: it starts
`yapfast-plugins run` on a pair of pipes, says `hello`, loads a fixture, and reads
the frames back, checking the fault kinds and statuses in the table above. Each
test starts its own helper and kills it when it ends, so a scenario that hangs is
that test's problem alone, and every wait has a budget. A deadline test that
passes only because the fixture was never called is a test that says nothing, so
each one also checks that the helper is still serving afterwards.

## The parent

```sh
cargo test --profile fast -p yapfast-core --features plugins plugins
cargo test --profile fast -p yapfast-core --features plugins --test plugins_gate
```

The filter in the first line matches test names, so it runs the plugin modules'
unit tests; the gate's rules are integration tests of their own and need the
second line.

The plugin system is behind the `plugins` feature, so these tests only exist in a
build that has it. They cover the network gate, permissions, grants, the store,
the registry and the crash counter. The gate's tests are the security ones, in
`crates/yapfast-core/tests/plugins_gate.rs`, one per rule, each refused with a
sentence rather than a status code:

- a request to a name that resolves to a private address, and a redirect that
  does the same on its second hop;
- one to Discord's own hosts;
- one to a host nobody declared and the person hasn't allowed, and one whose
  grant was revoked a moment ago;
- a bare `*` in a manifest, and a host pattern that isn't one;
- a response past the plugin's cap, and a fifth request while four are in flight;
- a loopback address, a port other than the one the manifest named, and a
  `network.local` with no port;
- a header the plugin may not set, and a `User-Agent` that isn't Yapfast's.

The application's side is tested with a fake bridge in
`crates/yapfast-core/src/application/tests.rs`: a send with an intercepting
plugin goes out once, in order, and a chain that fails or runs late lets it go
unchanged.

A hook's budgets are tested where they are enforced, which is two places. In the
helper, `crates/yapfast-plugin-host/tests/e2e.rs` sends a chain to
`spin_hook.wat` and measures the whole thing from the frame to `HookDone`: the
plugin's own 25 ms, not the chain's 100 and not an activation's two seconds, with
a `deadline` fault against it and the helper still serving afterwards. The same
file times 200 hook exchanges against `echo.wat` and 200 JSON round trips of the
same messages, and prints the share JSON is of a hook;
[the measurements](../measurements/README.md#a-hooks-json) record the number and
what it means for MessagePack. In the parent, `plugins_runtime.rs` runs both M4
scenarios through the real helper: `filter.wat` rewrites the text and the
rewritten draft is the answer the send goes out with, and `spin_hook.wat` holds a
send for no longer than its budget while the message goes out as it was written.
`plugins::bridge`'s unit tests cover the rest without a helper: a `block` from a
plugin whose manifest doesn't say `on_failure: "block"` fails open, and a plugin
that asked for `settings.on_change` is answered `pending` and then told of a
change, while one that never asked is told nothing.

What the parent answers itself needs no `.wat` fixture, because the helper only
carries the call: `plugins/world.rs`'s own tests publish an account, a room list
and a timeline and check the answers, the frame cap and that publishing what
hasn't changed replaces nothing, and `yapfast-plugins`' `bridge/` drives a fake session
to check that a read answers and that a read without its capability is refused
by the name of the one it needs.

Three test binaries run the real helper, which is the only way to see the two
halves agree. Each takes the binary `YAPFAST_PLUGINS` names, or the one beside
the test binary in its profile's directory, and fails when it finds neither: a
test that ran nothing doesn't pass, and the message it fails with gives the
build command for the profile it needed.

```sh
cargo build --profile fast -p yapfast-plugin-host
for test in plugins_runtime plugins_install plugins_marketplace; do
  YAPFAST_PLUGINS=$PWD/target/fast/yapfast-plugins \
    cargo test --profile fast -p yapfast-core --features plugins --test $test
done
```

`plugins_runtime.rs` is the runtime's: a plugin installed in a store receives
`message_create` from the helper, and disabling it ends the helper.
`plugins_install.rs` is the install's: a repository made in a temporary
directory is fetched through a `file://` URL, reviewed, installed, rolled back
and removed, and a second folder claiming an installed id is refused.
`plugins_marketplace.rs` is the registry's: a registry repository and a plugin
repository are both made on disk, read through `file://`, and the catalog is
checked entry by entry while the install is compared with the entry that listed
it.

The Settings → Plugins page itself is checked in `src/ui/tests.rs`: binding the
window gives the page the runtime, and a view handed over while it is open is
what it draws.

## Against the fake Discord

```sh
scripts/test-fake-discord plugins
```

runs the tests against `testing/fake_discord.ts`, whose gateway events are what
the Discord event taps turn into plugin events. The argument is a filter, as it is
for any other area; run it with no filter before the last commit of work on the
plugin bridge or the core's Discord side, which takes about 30 seconds.
`scripts/check` runs `cargo test --workspace`, which builds and tests both plugin
crates, and has steps of its own for `yapfast-core` with the `plugins` feature,
which the workspace build doesn't reach. It doesn't run the fake Discord suite
either.

`scripts/ui-session` runs the app on a private display with screenshots and input,
which is how the Plugins page, a plugin's settings rows and a consent dialog are
looked at rather than asserted.

A test binary of `yapfast-core` links the native media stack, so in the Nix
development shell it needs a 64-bit `libstdc++` on the library path to run at
all: `LD_LIBRARY_PATH=$(dirname "$(gcc -print-file-name=libstdc++.so)"):$LD_LIBRARY_PATH`.
Without it the binary exits before a test starts, with a missing
`libstdc++.so.6`.

## Memory

Use the `measure` profile. On Linux, `measure_plugin_parent` starts a fresh
test process three times for each store size. It reports the time to open
and start the plugin system, the change in private anonymous memory
(`RssAnon`), thread count and CPU ticks over one idle second. It measures
zero, one and ten enabled plugins before activation. For the single plugin,
it also activates and disables it, then samples the parent again after
the helper exits.

`testing/measure_plugins.py` measures the helper separately, from startup
through activation and eviction. Use the same module and number of plugins
when comparing runs.

```sh
nix develop path:./nix --command cargo build --locked --profile measure -p yapfast-plugin-host
nix develop path:./nix --command cargo test --locked --profile measure -p yapfast-core \
  --features plugins --test plugins_runtime measure_plugin_parent -- --ignored --nocapture
python3 testing/measure_plugins.py --helper target/measure/yapfast-plugins \
  --plugin testing/plugins/echo.wasm --plugins 10 --runs 3
```

## Speed

`crates/yapfast-plugin-host/tests/perf.rs` measures what a plugin costs in
time, on the real helper with the OS sandbox on: the start to `Ready`, an
activation cold and from the compile cache, a send hook, a typing hook, a
decoration and a 1 KiB event one at a time at p50 and p99, a thousand of them written
back to back, and what the helper holds and how often it wakes while three
plugins sit idle. It is ignored by default and prints a table rather than
asserting a threshold a busy machine could miss:

```sh
nix develop path:./nix --command cargo test --locked --profile measure \
  -p yapfast-plugin-host --test perf -- --ignored --nocapture --test-threads 1
```

`YAPFAST_PLUGINS` names a copy of the helper to measure, so a before and an
after can be run back to back from one build directory that other builds share.

`crates/yapfast-core/tests/plugins_perf.rs` measures the other side: how long
each call the application makes on its own thread holds it, with nothing
installed and with three plugins, how long a held send and a held typing
indicator take to come back as a notice, how long `open` and `start` take, and
what the helper spends while a screenful of decorated rows scrolls for ten
seconds. It needs the helper built first, as `plugins_runtime` does:

```sh
nix develop path:./nix --command cargo build --locked --profile measure -p yapfast-plugin-host
nix develop path:./nix --command cargo test --locked --profile measure -p yapfast-core \
  --features plugins --test plugins_perf -- --ignored --nocapture --test-threads 1
```
