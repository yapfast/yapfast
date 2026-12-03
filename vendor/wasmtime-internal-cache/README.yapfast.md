# wasmtime-internal-cache 49.0.7, patched

Exactly the crates.io 49.0.7 source, with one change in `src/config.rs`
(`validate_directory_or_default`, marked `YAPFAST PATCH`): when
`fs::canonicalize` of the cache directory fails, use `std::path::absolute`
with the verbatim prefix instead of failing.

Why: in a Windows AppContainer, canonicalize is refused (os error 5) for every
folder, because `GetFinalPathNameByHandleW(VOLUME_NAME_DOS)` needs the mount
manager. Without the patch the plugin helper's compile cache is off, and 15
real plugins take ~3 s and ~10 MB more at each start.

Drop this crate and its `[patch.crates-io]` line once upstream wasmtime has
an equivalent fallback, or when wasmtime is bumped (re-vendor at that version).
