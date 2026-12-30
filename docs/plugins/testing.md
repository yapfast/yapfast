# Testing plugins

On Linux, use the Nix development shell for Cargo commands. In a new worktree
run `scripts/warm-worktree` first. The worker tests start the dedicated binary,
exchange real frames and run the checked-in bundles in QuickJS.

```sh
nix develop path:./nix --command cargo test --locked --profile fast -p yapfast-plugin-host
nix develop path:./nix --command cargo test --locked --profile fast -p yapfast-plugin-api -p yapfast-plugins
nix develop path:./nix --command cargo build --locked --profile fast -p yapfast-plugin-host
nix develop path:./nix --command cargo test --locked --profile fast -p yapfast-core --test plugins_runtime
```

The [worker suite](../../crates/yapfast-plugin-host/tests/e2e.rs) activates
every runnable sample with its declared memory budget. The
[parent tests](../../crates/yapfast-core/tests/plugins_runtime.rs) cover
installed packages, lazy startup, permissions, hook deadlines, command replies,
the two TypeScript ports, recovery after a worker crash on Linux and shutdown. Test with an isolated data directory.
Never use a live Discord session.

## Windows

Use [Developer PowerShell](../building.md#windows) with Git on the path.
Build the worker first so the parent and sandbox tests start the same binary.

```powershell
cargo build --locked --profile fast -p yapfast-plugin-host
$env:YAPFAST_PLUGINS = (Resolve-Path .\target\fast\yapfast-plugins.exe).Path
cargo test --locked --profile fast -p yapfast-plugin-api -p yapfast-plugin-host -p yapfast-plugins
cargo test --locked --profile fast -p yapfast-core --no-default-features --features plugins --test plugins_runtime
```

Run the sandbox tests on native Windows. They check the cache's Low integrity
label, AppContainer isolation, job lifetime and process mitigations. Wine can
exercise the QuickJS worker and IPC, but cannot verify these OS protections.

## Updating samples

Edit the JavaScript fixtures in [testing/plugins](../../testing/plugins)
directly. Rebuild both [TypeScript samples](sdk.md) after changes to the SDK runtime or bundler.
Run `scripts/check-plugin-fixtures` to check the API version and confirm
that each manifest's script, icon and assets exist inside its own directory.
CI type-checks and rebuilds the TypeScript examples with the pinned Bun
version and compares them with the committed files.

## Measurements

See [the worker measurements](../measurements/README.md#plugin-worker-measurements) for a Linux
benchmark. To see the cost of usage sampling, run
`python3 testing/measure_plugin_worker.py target/measure/yapfast-plugins --heap-probe --runs 6`.
The probe retains 99,000 objects under a 16 MiB limit and times two consecutive
command replies after each idle interval. Compare both replies and their
combined time because sampling can run between them.

To measure the parent in isolation, build the measure worker and
run the ignored parent test alone in the same profile.

```sh
nix develop path:./nix --command cargo test --locked --profile measure -p yapfast-core --test plugins_runtime measure_plugin_parent -- --ignored --nocapture
```
