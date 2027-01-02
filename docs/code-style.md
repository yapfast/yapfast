# Code style

## Rust design principles

- **Parse, don't validate.** At the boundary, turn input into a type that
  enforces the invariant, e.g. `NonZeroU16` for a nonzero port.
- **Accept general inputs, return concrete types.** Take `&Path` or `&[T]`
  when sufficient. Return the concrete domain type.
- **Fix ownership before cloning.** Shorten the borrow, move the value, or
  pass a reference. Clone when the caller needs another owned value or handle.
- **Use shared mutability only when needed.** Choose a clear owner first. Use
  `Rc<RefCell<T>>` for shared mutation on one thread or `Arc<Mutex<T>>` across
  threads when required. Keep locks short-lived.

## Logging

Use `tracing` for operational events. State what happened in a short,
fixed message. Let the target identify the component and add only fields
needed to diagnose the event, such as status codes, attempt counts, or
codecs. Keep command output and protocol frames on their own streams.

```rust
tracing::debug!(
    attempt,
    status = status.as_u16(),
    "retrying picture download"
);
```

- Use `error` when an operation cannot complete and the component cannot
  recover, `warn` for a failure or fallback worth investigating, and `info`
  for significant lifecycle or state changes. Use `debug` for troubleshooting
  and `trace` for high-volume detail such as individual retry attempts,
  gateway events, or per-frame diagnostics.
- Log a failure once, where the code retries, falls back, or gives up.
  For recurring failures, log transitions or counts. Avoid restating
  the target or fields in the message. Avoid formatting or allocating
  diagnostic data while the level is disabled.
- Keep passwords, tokens, cookies, authorization headers, private keys,
  verification codes, full URLs, private filesystem paths, and user
  content out of every log level. User content includes drafts, search
  text, messages, attachments, and clipboard contents.
- Treat protocol payloads, request and response bodies, plugin output, and
  network or SDK error messages as untrusted data. Log an allowlist of
  typed fields, such as an HTTP status, gateway opcode, or error kind.
  Avoid formatting whole objects or error chains with `Debug` or
  `Display`. For `#[tracing::instrument]`, use `skip_all` and explicitly
  select safe fields.
- Route desktop and worker diagnostics through the application logger so
  the configured level applies. See [Logs](building.md#logs) for
  `YAPFAST_LOG` and the desktop log controls.

## Formatting tools

| Files | Tool and configuration |
| --- | --- |
| Rust | rustfmt from [`rust-toolchain.toml`](../rust-toolchain.toml), standard settings |
| JSON, YAML, TOML, XML | Built-in prek syntax checks |
| Python, C/C++, JavaScript, TypeScript, Markdown, HTML, CSS, shell, Nix | Built-in prek text checks |

[prek.toml](../prek.toml) defines the hooks. The Rust hook runs `cargo fmt --all`
using the installed Rust toolchain and applies formatting changes.
Built-in hooks check trailing whitespace, final newlines and merge conflicts.

Built-in hooks enforce LF line endings (CRLF for `.bat` and `.cmd`) and a final
newline. Markdown permits trailing spaces for hard line breaks. Indentation is
handled by language formatters where configured; text checks do not enforce it.
Editors can use [`.clang-format`](../.clang-format) for C/C++ formatting and
[`ruff.toml`](../ruff.toml) for Python linting and formatting.

Hooks exclude vendored paths, lockfiles, patches, SVG files and font
licenses as listed in `prek.toml`. Do not manually format generated or vendored files.

## Commands

See [Contributing](../CONTRIBUTING.md#lint-and-formatting) for setup.

```sh
# Check and fix the files you changed.
prek run --files path/to/file.py

# Run one hook across tracked files.
prek run check-toml --all-files
```

Inspect automatic changes and rerun until all hooks pass. A hook that modifies
files fails that run. Apply Rust formatting with `cargo fmt --all` in the dev shell.

### PR formatting checks

Before opening or updating a pull request, run every hook defined in
[`prek.toml`](../prek.toml) on the files in the PR. Include the commented-out
hooks. Prek applies each hook's file filters and exclusions.

## CI

[CI](../.github/workflows/ci.yml) runs prek on tracked files for changes that require a build,
the dependency checks (cargo-audit and cargo-machete), strict Clippy and the
workspace tests on Linux in parallel. Prefer focused checks while working.
Run both dependency checks locally for dependency changes as described in
[Contributing](../CONTRIBUTING.md#dependency-changes).
Local `scripts/check --fast` checks Rust formatting, documentation links,
translation catalogs and plugin fixtures, then runs Clippy, tests, a build and a smoke test.

Workflows name GitHub's own actions (`actions/*`) by their major tag, such as
`actions/checkout@v7`. Every other action is pinned to a full commit SHA with
its release in a comment, such as
`oven-sh/setup-bun@0c5077e51419868618aeaa5fe8019c62421857d6 # v2.2.0`, because
anyone who controls that repository can move a tag to new code.
