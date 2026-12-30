# WebRTC build helper

The Rust source is unchanged from LiveKit's Apache-2.0
[webrtc-sys-build 0.3.18](https://crates.io/crates/webrtc-sys-build/0.3.18)
at upstream commit `a4f41cdcae5214986ab4ac5a8cb8507e5cc7ee6e`.
The published crate's SHA-256 is
`7d46da6b5a5cbd091fae0400f77189f4ca4807c0d9442b85838a584f28720570`.

The manifest requires zip 9.0.5 or later in the 9.x series for
[GHSA-m665-v7pm-7grj](https://github.com/advisories/GHSA-m665-v7pm-7grj)
and [GHSA-8hxf-qr8p-62x4](https://github.com/advisories/GHSA-8hxf-qr8p-62x4).
Only deflate support is needed for extracting the downloaded library.

Both build scripts must use the same helper and the same native archive.
Remove the workspace patch when moving the bindings and platform archives
to a release whose upstream helper uses a fixed zip version.
