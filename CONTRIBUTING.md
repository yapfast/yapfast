# Contributing

Bug fixes and features are both welcome. Before a large change, say what you're
building in an issue or on the
[Yapfast Discord server](https://yapfast.com/discord-invite). A small fix can go
straight to a pull request.

Follow the [Code of Conduct](CODE_OF_CONDUCT.md) when taking part in the
project. Use the [Security Policy](SECURITY.md) to report a vulnerability
privately.

## Before you start

- Search [open and draft PRs](https://github.com/yapfast/yapfast/pulls) by issue,
  feature, or symptom. Coordinate with the author if an existing PR overlaps.
- Run `git fetch` and branch from `origin/main`. Use a descriptive name such
  as `fix/cpu-emoji-rendering`.

## Scope and review

- One feature or fix per PR. Remove unrelated formatting, renames, and refactors.
- For large features, split out preparation, then ship independently testable
  vertical slices. Target `main` and link prerequisite PRs in merge order.
- Put necessary mechanical changes in separate commits. Tell reviewers which
  commits or files they can skim.
- Change `Cargo.lock` or CI only when required. Explain why in the PR.
- Use [Conventional Commits](https://www.conventionalcommits.org/) for commit
  subjects and PR titles, in the present tense, saying what changes for the
  user: `feat(discord): join and leave threads from their menu`. The body says
  what it does and why.

## Build and test

### Lint and formatting

Install [prek](https://prek.j178.dev/installation/) 0.6.2 (the version used in CI),
then run the hooks from the repository root:

```sh
prek run --all-files
```

Hooks can apply changes. Inspect them and rerun until all hooks pass.
A full run may modify files outside your change. For focused checks, use
`prek run --files path/to/file.py`. CI runs prek when the change requires a build.

For automatic checks of staged files, run
`prek install`. If you previously installed hooks with pre-commit, replace them
with `prek install -f`. The hook in `.githooks`, enabled with
`git config core.hooksPath .githooks`, does not need prek: it only checks Rust
formatting, inside the Nix shell.

The active hooks in `prek.toml` use the installed Rust toolchain for formatting
and prek's built-in text and syntax checks.

See [Code style](docs/code-style.md) for formatting rules, exclusions and commands.
The configuration files linked there define the rules.

### Build checks

[Development](docs/development.md) covers running the app, and
[Architecture](docs/architecture.md) shows where code lives and how a UI change
flows from the window to `application/`.

On Linux, `nix develop path:./nix` gives you the pinned toolchain and
libraries; run the Cargo commands below inside that shell. Nix is optional:
without it, [Without Nix](README.md#without-nix) lists what Linux needs. On
Windows, use Cargo directly in PowerShell with the
[Windows prerequisites](docs/building.md#windows). On macOS, use native Cargo
with the [macOS prerequisites](docs/building.md#macos).
Build with the `fast` profile, and format before you check:

```sh
cargo build --locked --profile fast
cargo fmt --all
```

On Linux, run this once before you ask for a review:

```sh
scripts/check --fast
```

`scripts/check` runs formatting, doc links, Clippy, the tests and a smoke run of
the default build. It enters the dev shell when Nix is installed, and uses your
own tools otherwise. Its steps run one after another, as two compiles at once
can run a machine out of memory. Add `--matrix` when you change code that
Matrix shares.

`scripts/test-fake-discord` runs the Discord service tests against
`testing/fake_discord.ts`, and needs Bun, Python and curl. Run it when you change
`crates/yapfast-discord`, `discord_text` or the fake; while you work, name the
area you changed, as `scripts/test-fake-discord forum`.

On Windows and macOS, run the checks directly through Cargo. Say which additional
checks you skipped in the pull request, so someone else can run them:

```sh
cargo fmt --all -- --check
cargo clippy --locked --profile fast --all-targets --workspace -- -D warnings
cargo test --locked --profile fast --workspace
cargo build --locked --profile fast --workspace
cargo run --locked --profile fast -- --smoke-test
```

On macOS, follow [Testing a macOS package](docs/building.md#testing-a-macos-package)
for changes to system notifications, links from other apps or other bundle
integration. Report the architecture and any checks you could only run in CI.

Run the packaging font notices test with `python -B testing/test_font_notices.py`.

For a Discord feature, follow
[Adding a Discord feature](docs/discord/adding-a-feature.md), which goes through
it layer by layer. Look up the endpoint, payload or gateway event on
https://docs.discord.food, and give the fake the same shape.

The window (`crates/yapfast-iced`) is laid out in
[How the client is built](docs/client/structure.md): one module per area with
its own state, events, `update` and `view`, and the kit they build from. A
new screen or dialog follows
[Adding a screen](docs/client/structure.md#adding-a-screen), and each area's
behaviour is written down in its doc under [docs/client](docs/client/README.md).

To see a Discord change, run your build against the fake, with the fake in one
terminal and Yapfast in another:

```sh
bun testing/fake_discord.ts --port 18400
YAPFAST_DISCORD_TEST_SERVER=http://127.0.0.1:18400 cargo run --locked --profile fast -- --data-dir .local/fake-discord
```

`YAPFAST_DISCORD_TEST_SERVER` makes Yapfast use a test token kept in memory and
leave the system's credential store alone. Keep it on every run: without it,
Yapfast signs in to any Discord account linked on your machine. `--data-dir`
keeps the run's settings and cache apart from your own, and lets it run beside a
Yapfast you already have open. Add `YAPFAST_DISCORD_TEST_UNLINKED=1` to go through
linking an account against the fake. The comment at the top of
`testing/fake_discord.ts` lists its options, such as `--servers 3` and `--dms 50`.

In PowerShell, set the fake server before the Cargo command:

```powershell
$env:YAPFAST_DISCORD_TEST_SERVER = 'http://127.0.0.1:18400'
cargo run --locked --profile fast -- --data-dir .local/fake-discord
```

On Linux, `scripts/ui-session` does the same on a private display, and adds
screenshots and scripted input; run it with `--help`.

A coding agent is fine. `AGENTS.md` gives it these commands and rules for
native Cargo on Windows and Nix on Linux. Read what it wrote and run the result
before you open the pull request.

## Dependency changes

Before adding a dependency, check whether a crate already used in the workspace
can do the job. Choose the latest version compatible with the pinned Rust
toolchain, supported platforms, and related dependencies. In the PR, name the
new crate and version, explain why it is needed, and say why the existing
workspace dependencies do not suffice.

Whenever you add, remove, or update a dependency, run both checks from the
repository root and report their results, including any findings and how you
addressed them:

```sh
cargo audit
cargo machete
```

Neither tool comes with the Nix dev shell; install both with
`cargo install --locked cargo-audit cargo-machete`. `cargo audit` fails on
vulnerabilities scored high or critical and on ones without a score, as CI's
does. It skips lower-scored ones and only warns about unmaintained, unsound or
yanked crates. It also skips the advisories listed in `.cargo/audit.toml`; one
that would fail but has to stay needs an entry there with the reason. Run Cargo
commands inside the Nix dev shell on Linux and natively on Windows.

## Memory and CPU

Memory is a product goal. Share data held in two places (`Arc`, a borrow), make
work that runs on every event or frame touch only what changed, and stream data
to a file or socket as it's made.

A change that adds a cache, keeps more data in memory or bundles files gives its
cost in the pull request: the heap measured as
[Measurements](docs/measurements/README.md) describes, and the size of the files
it adds. A commit that saves memory gives the numbers it measured.

Every optimization PR must include before and after measurements. Name the
baseline and changed revisions, the tests or workloads and their inputs, and
the commands or steps to reproduce them. Report the metric, units, and results
under the same conditions, including the relevant hardware, OS, build profile,
and number of runs. Use the `measure` profile for profiling and benchmarks.

A cosmetic that downloads or animates pictures needs a switch in settings. With
the switch off, it downloads and decodes nothing. Where a feature trades CPU for
quality, default to the cheaper setting and put the heavier one behind a switch.

## Pull requests

[CI](.github/workflows/ci.yml) checks documentation links, translation catalogs
and plugin fixture hashes on every pull request and push to `main`. Changes
confined to docs, Markdown or the listed media types skip the build when the base
commit is available. Starting CI manually runs all jobs.

Linux x86_64 jobs use the pinned Nix dev shell on Ubuntu. Two runners
share the work, each with its own compiler cache.

- The Clippy job checks the workspace, then lints and links the tests for
  `yapfast-core` with only the `plugins` feature and its dependencies.
- The tests job checks packaging font notices, runs the workspace with
  `cargo nextest` and runs `scripts/test-fake-discord`. It then builds the
  default workspace binaries and runs `yapfast --smoke-test`.

Linux ARM64 runs `cargo check --locked --profile fast` in the same Nix dev
shell on a native runner. Windows and macOS run that check on native x86_64 and
ARM64 runners. Windows CI uses the LLVM version pinned in Nix with the runner's
Visual Studio and Windows SDK. macOS CI uses Xcode's SDK and Clang.

The other jobs run prek (including rustfmt), `cargo audit` with the settings
in `.cargo/audit.toml`, and `cargo machete`. Use
**Actions → Matrix and plugin DNS → Run workflow** for the extended checks.
That workflow needs network access for the live DNS test.

- Describe the problem and the resulting behavior. Link each GitHub issue the
  PR addresses. Use `Fixes #123` when merging completes the issue, or
  `Refs #123` when the PR covers part of it. For work tracked on the Yapfast
  Discord server, link the issue thread or message and summarize the relevant
  context for reviewers who cannot open it.
- A change in behavior updates its doc in the same commit. Docs describe how
  things work now; history and measurements go in the commit message.
- Translations are optional when you add or change UI text. To contribute
  translations, follow the [catalog workflow](docs/i18n.md#working-with-catalogs).
- In the description, give steps to verify the change and say what you ran,
  what passed, what you skipped, and which systems you tried it on.
- For every UI change, attach before and after screenshots or a recording
  showing both states. Use the same scenario and comparable settings. For a new
  screen or control, show the previous flow or the place where it was missing.
- The maintainer has no Mac, so a macOS change needs a run on a real Mac by you
  or another contributor.

Your contribution is licensed under the [GPL, version 3 or later](LICENSE), as
the rest of Yapfast is.

## Reporting a bug

Give the Yapfast version, your system and the steps that show the bug, and add a
screenshot or video if it's visual. For voice and streaming problems, include
your graphics card and the settings you used.
