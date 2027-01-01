# Packaging and releases

How the Linux, Windows and macOS releases are made and published. Building and
checking Yapfast for development is in [building](building.md).

## The plugin helper

Every release has the plugins feature, and plugins run in `yapfast-plugins`, a
binary of its own that Yapfast looks for beside its own executable (or where
`YAPFAST_PLUGINS` says). A package with only `yapfast` starts, and its Plugins
page says plugins can't run. Each package ships it: the AppImage copies it into
`usr/bin` beside the app (`nix/appimage.nix`), `nix/package.nix` installs and
wraps it, the PKGBUILD installs it into `/usr/bin`, and
`scripts/package-windows.py` puts `yapfast-plugins.exe` beside `yapfast.exe`,
refusing to make a package without it. A plain `cargo build` at the root builds
it, as the workspace's default members include `crates/yapfast-plugin-host`.

## Linux AppImage

`scripts/build-appimage` makes the Linux release in `target/dist/linux`, for
the architecture of the machine it runs on: Nix builds natively, and
`scripts/package-linux.py` names the file after `uname -m` and runs it to
check it. So the x86_64 AppImage needs an x86_64 Linux machine with Nix, and
the aarch64 one an aarch64 Linux machine with Nix. Each build produces
`Yapfast-VERSION-ARCH.AppImage`, its `.zsync` file, the source snapshot and
`SHA256SUMS.txt`. AppImageUpdate and managers such as Gear Lever use the
runtime's architecture-specific update information,
`gh-releases-zsync|yapfast|yapfast|latest|Yapfast-*-ARCH.AppImage.zsync`.
The first build compiles every dependency in the Nix sandbox; packing takes
about 10 seconds after that.

`nix/package.nix` builds the Discord-only release binary.
On aarch64, Nix's Cargo build hook uses GCC as the linker driver. The package
passes `-fuse-ld=lld` to link the ARM64 WebRTC archive with LLD.

`nix/appimage.nix` puts the binary in an AppDir with the desktop file, the icons and
the AppStream metainfo, `packaging/linux/io.github.yapfast.Yapfast.metainfo.xml`.
It sets the binary's interpreter to `/lib64/ld-linux-x86-64.so.2` on x86_64 or
`/lib/ld-linux-aarch64.so.1` on aarch64, and removes Nix's RUNPATH so the binary
runs on the host's loader, glibc and libstdc++, as
one built on a distribution would. That's what lets the host's GPU driver,
Mesa or NVIDIA's, load into it: a driver needs the glibc it was built for, and
NVIDIA's must match the kernel module, so neither can come in the AppImage.
Nothing else is bundled either. Besides the C and C++ runtimes, the binary
links only GLib and PulseAudio's client, which every desktop has, and it
loads EGL, Vulkan, Wayland, X11 and PipeWire at runtime.

The derivation fails if the binary links anything else, or asks for a glibc
newer than 2.39 or a libstdc++ newer than GCC 14's. That covers Ubuntu 24.04,
Fedora 40, Debian 13 and anything newer. The release build links the
compatibility versions (`GLIBC_2.2.5` on x86_64, `GLIBC_2.17` on aarch64) of
the libm functions whose defaults changed in glibc 2.43 and 2.44, including
`remainderf` on aarch64. If a build exceeds a version limit, the log lists the
symbols that require the newest version.
Raise the floors in `nix/appimage.nix` only knowing which distributions that
drops. Older ones, such as Ubuntu 22.04, would need a build against their own
glibc.

`scripts/package-linux.py`, which runs in the development shell, with
squashfs-tools and zsync added from the shell's nixpkgs, adds the
licenses and notices, `THIRD-PARTY.json`, `SOURCE.txt` and `BUILD.json` to
`usr/share/doc/yapfast`, as the Windows package has them, through the helpers
in `scripts/release_package.py` that both packaging scripts use. Then it
packs the AppDir with mksquashfs
(zstd level 19, 1 MiB blocks, fixed owners and times, so the same AppDir packs
to the same file) behind AppImage's official type-2 runtime, pinned by hash.
The runtime is static: it mounts the image with FUSE 3's `fusermount3` and
needs no libfuse, and `--appimage-extract-and-run` runs it without FUSE at all.
The flake sees only the files Git tracks, so add a new file under `nix/` or
`packaging/` before building.

Screen sharing hasn't been tried from the AppImage, and nobody has run the
aarch64 AppImage yet beyond the nightly's `--smoke-test`.

## Windows ZIPs and installer

On x86_64 Linux, the Windows Nix shells cross-build with MSVC's files: `#windows`
for x64 and `#windows-arm64` for ARM64, each with its own WebRTC archive.

```sh
nix develop path:./nix#windows --command scripts/build-windows
nix develop path:./nix#windows-arm64 --command scripts/build-windows
```

`target/dist/discord` then holds `Yapfast-VERSION-windows-x64.zip`, the
per-user installer `Yapfast-VERSION-windows-x64-setup.exe`, and
`Yapfast-VERSION-windows-arm64.zip`. There's no ARM64 installer: Inno Setup
runs under Wine only in the x64 shell, and the ARM64 ZIP is portable only. For
the Matrix preview, pass `full`, and the files land in `target/dist/full`. The
[Windows guide](windows-beta.md) has the rest.

`scripts/package-windows.py --installer-from-zip ZIP` makes the same installer
on Windows from the x64 ZIP, with Inno Setup's own installer, pinned by
SHA-256, unpacked into a temporary folder. The nightly uses it, since Wine
doesn't start on GitHub's Linux runners.

## Arch Linux packages

`packaging/arch/PKGBUILD` builds the Discord-only release from source with
Arch's toolchain, as `nix/package.nix` builds it: `cd packaging/arch && makepkg
-si`. It clones the tag of its `pkgver`, which `scripts/set-version` sets to a
stable version, so run `scripts/set-version 0.2.0` before committing and
tagging `v0.2.0`. The tag's commit holds the PKGBUILD, which can't hold its own
checksum, so that source has none; the libwebrtc archive keeps its own.
Nothing builds this PKGBUILD automatically: build it in a clean
`archlinux:base-devel` container before a release, about 6 minutes from cold.

The releases carry a package of their own binary instead. `scripts/package-arch`,
run after `scripts/build-appimage`, packs the AppImage's binary, desktop file,
icon, metainfo and notices into `yapfast-VERSION-1-x86_64.pkg.tar.zst` beside
it, through `packaging/arch/release.PKGBUILD`, and adds it to
`SHA256SUMS.txt`. It's the AppImage's binary, which runs on the host's loader
and libraries, so the two packages can't differ. The script runs makepkg in an
`archlinux:base-devel` container with Docker, then installs the package there
and runs `yapfast --smoke-test`, in about 20 seconds. A nightly's version
becomes `0.2.0nightly.20261020.5`, which pacman sorts after 0.1.0 and before
0.2.0, as SemVer sorts the nightly; with a dot before `nightly`, pacman would
sort it after 0.2.0. `sudo pacman -U` installs the file or its link; there's no
repository, so `pacman -Syu` doesn't update it.

## macOS packages

On a [macOS development machine](building.md#macos), run
`bash scripts/build-macos`. It builds the Discord desktop app using the
native Rust target and writes `Yapfast-VERSION-macos-ARCH.zip` under
`target/dist/macos`. Each ZIP contains an ad-hoc-signed `Yapfast.app`
for macOS 15 or newer, with the license and third-party notices inside.
The bundle includes the standard Yapfast icon for Finder, converted from the
shared application artwork. With Xcode 26 or newer the packager also compiles
`assets/icons/app/Yapfast.icon`, which macOS 26 and newer draw in the Default,
Dark, Clear and Tinted icon styles. With an older Xcode, or on macOS 15, the
Finder icon is used. `ICON_DEVELOPER_DIR` picks another Xcode for the icon
alone; the packaging workflow sets it.
The plugin helper, `yapfast-plugins`, sits beside `yapfast` in
`Contents/MacOS` and is signed before the bundle.
The packager verifies the Mach-O architecture, checks that both binaries link
only to system libraries, verifies the signature, runs the app's smoke test and
has the helper compile a script inside its sandbox.

The macOS packaging workflow runs for release tags and nightlies, building ZIPs
for Apple Silicon and Intel.

Download the two ZIP artifacts from the tag run and add them to the stable
release alongside the other platform packages and the source snapshot.
Include both ZIPs in `SHA256SUMS.txt` before [signing the release](#signing-releases).
The bundle's ad-hoc signature and the release checksum signature serve
separate purposes. The packaging workflow has no Developer ID signing or
Apple notarization step. The updater checks the signed release checksums
before replacing an installed bundle.

## Stable releases

Stable Linux and Windows packages are built on the maintainer's machines.
After `scripts/set-version VERSION` and the release's commit, from that commit:

- On x86_64 Linux with Nix: `scripts/build-appimage` and
  `scripts/package-arch`, then `scripts/build-windows` in both Windows shells
  ([above](#windows-zips-and-installer)). That makes the x86_64 AppImage and
  its `.zsync` file, the Arch package, both Windows ZIPs and the x64
  installer. No Windows machine is needed.
- On an aarch64 Linux machine with Nix: `scripts/build-appimage`, for the
  aarch64 AppImage and its `.zsync` file. This is the one file that needs ARM64
  hardware; the ARM64 Windows ZIP is cross-built with the rest.

- Add the two macOS ZIPs from [macOS packages](#macos-packages).

A release can go out without the aarch64 AppImage. Then an aarch64 AppImage
can't update to it: About says there's no AppImage for this version, and
AppImageUpdate finds no `.zsync` file. The ARM64 builds have had no run on
ARM64 hardware beyond the nightly's `--smoke-test`; try them on a real
ARM64 PC before the first stable release that carries them.

Put every build's packages in one clean directory, without the builds' own
`SHA256SUMS.txt` files. Each build zips the same source snapshot, so `cmp` the
`Yapfast-VERSION-source.zip` files and keep one.
In that directory run `sha256sum -- * > SHA256SUMS.txt`, then sign it
([Signing releases](#signing-releases)).

## Nightly releases

Run Nightly from GitHub Actions to build packages for the selected ref.
Runs from `main` publish a prerelease. Other runs provide workflow artifacts.
`.github/workflows/nightly.yml` names it after the next
minor version, the day (UTC) and the workflow's run number, such as
`v0.2.0-nightly.20261020.5`, and titles it as the stable releases are, with the
commit: `Yapfast 0.2.0-nightly.20261020.5 (396abe2)`. The run number puts two
nightlies of one day in order, as a commit hash wouldn't, and gives a second
run on one commit a tag of its own. `scripts/set-version` writes that version
into `Cargo.toml` and `Cargo.lock` before building, so the app reports it and
the packages and `SOURCE.txt` name it. Both Linux runners install GLib and the
PulseAudio client libraries on the host for the smoke test. They build the
x86_64 and aarch64 AppImages with `scripts/build-appimage` and start each
with `--smoke-test`. The x86_64 runner also runs `scripts/package-arch`. The
Linux build has no cache: it compiles in the Nix sandbox, which can't reach
one. Two more jobs run `scripts/build-windows` in the x64 and ARM64 Windows
shells, with cargo-xwin's MSVC files and the compiled Rust dependencies
(Kache) cached between runs, per architecture. A Windows runner makes the x64
installer from the x64 ZIP with `scripts/package-windows.py
--installer-from-zip`, installs it and starts the installed copy with
`--smoke-test`; an ARM64 Windows runner starts the ARM64 ZIP's
`yapfast.exe` the same way. Both macOS runners build and smoke-test their ZIPs.
The last job checks that every build zipped the
same source snapshot (each zips it with the commit's time on every file, so
they make the same file), and publishes the AppImages and their `.zsync`
files, the Arch package, both Windows ZIPs, the installer, both macOS ZIPs, the source snapshot,
`SHA256SUMS.txt` and its signature by the nightly key ([Signing
releases](#signing-releases)) as a prerelease on that commit. The release's
notes list the commits since the previous nightly, or the latest release, each
with its author's GitHub account: features and fixes by their Conventional
Commit type, the rest folded away (`.github/nightly-notes.jq`). Every nightly
stays on the releases page. A prerelease is never
`latest`, so the AppImage's update information leaves stable installs on stable
releases, and takes a nightly AppImage to the latest stable release, not the
next nightly.

## Which build is running

Settings shows which build it's in, in two lines under its sections, and
`yapfast --version` prints it, so a report says at once whether it comes from
a stable release, a nightly or a build from source, and whether that has a fix
or a feature. A click on the lines copies them as one line for a bug report:

```
Yapfast v0.4.0-nightly.20261107.12 · Nightly · 59391f96 · 2026-11-07
```

The channel is Stable, Nightly, Pre-release (a release whose version has some
other prerelease part, such as `0.5.0-rc.1`) or Development build, and the
commit and its day, in UTC, follow. A development build's first line names its
commit, not the version of the release it grew from. `src/build_info.rs` makes
the text, and `build.rs` gives it the commit.

A build is a release only when its packaging says so. `Cargo.toml` holds a
stable release's version between releases too, so the version alone would call
every build from source a stable release. `scripts/build-windows`, the
`release` package in the flake (which the AppImage holds), `scripts/build-macos` and the Arch
PKGBUILD set `YAPFAST_RELEASE`; a plain `cargo run` doesn't, and is a
development build. A nightly says what it is in its version, which only the
Nightly workflow sets.

The commit comes from Git where the build runs in a checkout of this
repository. Nix's sandbox has no Git, so the flake gives it `self.rev` as
`YAPFAST_COMMIT`, and the commit's time as `YAPFAST_COMMIT_DATE`; a release
built after `scripts/set-version` has a dirty tree, and the flake's
`dirtyRev` names its commit as well. This makes Nix rebuild the program for a
new commit even when no file it reads changed. A build outside a repository,
such as a source archive, names no commit. A build doesn't look for edits to
files on top of the commit, so a development build can't say it has them.

## Newer releases

Settings' About page shows the build, as the lines under the sections do, and
says whether a newer release is out. A line under the sections tells too:
"Update available" with the release's tag, and a click opens About. About
shows what's new in that release (see below) and offers Update and restart
(when this copy can replace itself), View release, which opens the release's
page in the browser, and Skip this version, which hides that release until a
newer one comes. It also links to the website, the GitHub project and the
Discord server, each button with its mark.

The look is off until a person turns on Check for updates, so a fresh install
makes no request to GitHub. On, Yapfast looks when it starts and every six
hours while it runs, with one request for the list of releases
(`api.github.com/repos/yapfast/yapfast/releases`) that carries only
`Yapfast/VERSION` as its user agent and no account or identifier. A look nobody
asked for tells of a newer release in a notification, once for each release
(`announced_update` in `layout.json`), unless notifications are off or the
release was skipped; clicking it opens About. Check now looks once, whatever
the switch says, and doesn't notify. Nightlies count as newer only with
Include nightly builds, so a stable install isn't offered one. A build from
source is never offered an update: its version is that of the release it grew
from, so every later release would look new. A nightly is offered the stable
release that follows it.

`src/update.rs` compares versions as SemVer does and decides from the list
what to offer, in functions the tests call without a network;
`src/desktop.rs` keeps the last list for the session (its `Updates`), and
`crates/yapfast-iced/src/updates.rs` asks for a look on its timer and shows
what was found, which About draws (`settings/updates.rs`). The saved choices
are `check_for_updates`,
`update_nightlies` and `skipped_update` in `layout.json`.

It also works out how Yapfast was installed, from the program's path and the
`APPIMAGE` and `FLATPAK_ID` variables: Scoop, Chocolatey, WinGet, the Microsoft
Store, Nix, Snap, Homebrew, Flatpak and a distribution's `/usr` are managed, and
About then says to update through that package manager.

### What's new

The text comes from the release's own description on GitHub, which the release
workflow writes: for a stable release a summary and a "What's new" list, for a
nightly the commits since the previous nightly. `update::notes_of` makes plain
lines of it: it leaves out the Install section, the folded "Other changes", the
link to the full comparison and the footer, and it takes the `feat(scope):`
before a commit line and the `by @name in <sha>` after it off. Only the newest
stable release and the newest nightly keep their text in memory. The release's
page has the rest.

### Updating itself

Update and restart is shown only when this copy can replace itself, and
installs only what a person asked for: there is no automatic install, and
About's "Install updates automatically" switch stays greyed out and off.
`src/update/install.rs` does the work:

- **A Linux AppImage** that the person can write to. The release's AppImage
  streams to a unique temporary file beside the old one, hashed as it arrives.
  Unless its SHA-256 matches the release's signed `SHA256SUMS.txt` it is
  deleted. It
  then runs once with `--smoke-test` (a minute at most), so a build that
  can't start on this computer never replaces one that can. It is renamed
  over the old file, which is atomic on one filesystem, and Yapfast
  restarts into that path. The running program keeps the old file open
  until then.
- **Windows' installer**, when `unins000.exe` is beside the program (the
  installer wrote it) and the folder can be written to. The release's
  `Yapfast-VERSION-windows-x64-setup.exe` is downloaded to a unique
  temporary file in `%TEMP%\yapfast-update` and checked the same way. Yapfast quits, and a
  hidden `cmd` runs the installer with `/SILENT /SUPPRESSMSGBOXES /NORESTART
  /CLOSEAPPLICATIONS`, waits for it, starts Yapfast again and deletes the
  installer; the installer's log stays beside it. A silent run of the
  installer starts nothing itself, so that `cmd` does. A path that holds a `%`
  or `"` is refused, as `cmd` would read it as more than a name. If `cmd`
  can't start, the old Yapfast starts again.
- **A macOS application bundle** in a writable folder. Yapfast selects the
  ZIP for its architecture and verifies it against the signed release sums.
  It extracts the ZIP into a private folder on the same volume, checks the
  new bundle with `codesign`, then runs its start-up check. On success it
  atomically exchanges the old and new bundles and restarts from the
  existing application path.

Everything else is left alone, with the reason on the page: a package manager's
or Flatpak's copy (it updates it), a portable ZIP or a build of one's own
(an ARM64 PC has only the ZIP), a release without the file for this install
(a stable release built without the aarch64 AppImage, say), a release
without `SHA256SUMS.txt` or its signature, and a folder that can't be written
to. Any failure (no network, a signature or sum that doesn't match, a failed
start-up check) is shown on the page with the old Yapfast still running and
the downloaded file removed. Cancel stops the current download and cleans up
its temporary file. An immediate retry uses its own file. A file left by an
attempt that died (a crash, a power cut) is removed by a later update once it
is an hour old.
Before anything is downloaded, `src/update/signature.rs` checks the sums'
signature, so a release someone changed on GitHub isn't installed; the sums
then catch a broken or cut-off download.

The window ends with `yapfast_iced::Exit::Update`, and `main::finish_update`
finishes it once the window, the tray icon and the session are gone. Test it
with `cargo test --profile fast update`: the tests serve files from a
local HTTP server, and on Unix start a script as the AppImage.

### New tags

A setting added by an update shows a NEW tag until the person has been on its
page, and so does its section's entry in the list
(`crates/yapfast-core/src/new_tags.rs`). Each tagged setting is listed there,
in `NEW`, with the release it first shipped in.
A setting is new when that release is newer than the version the person's
`layout.json` counts as having met (`first_version`) and they haven't left its
section since; leaving the section or closing Settings saves it as seen
(`seen_new`). A fresh install has met every setting that exists, so it sees no
tags until an update brings a setting; a layout from before the tags existed
has met 0.3.0, so everything tagged since shows. Updating over several
releases without opening Settings shows what each one added.

To tag the next new setting, add its key, page and release to the list and
give its setting the key in `Key::tag` (`settings/catalog.rs`), which tags
its row; a test (`every_tagged_setting_has_its_tag`) fails if a listed
setting has no tag. Remove an entry once its release is old.

## Signing releases

Every release publishes `SHA256SUMS.txt.minisig`, a
[minisign](https://jedisct1.github.io/minisign/) signature of its sums, and
Update and restart installs nothing without it. The app carries the public
keys, `packaging/keys/*.pub`, and checks with the `minisign-verify` crate. Two
kinds of key sign, and the app takes each only for its own releases:

- **Stable**, `stable.pub`, for every version that isn't a nightly. Its secret
  key is in `~/.minisign/yapfast-stable.key` on the maintainer's machine,
  behind a password, and never on GitHub. `stable-backup.pub` is a second key,
  kept offline apart from the first, for when that one is lost or has to be
  retired: without it, installs would have to be updated by hand.
- **Nightly**, `nightly.pub`, for nightlies only. Its secret key, without a
  password, is the `NIGHTLY_SIGNING_KEY` secret of the repository's `nightly`
  environment, which only runs from `main` may use. Whoever gets it can sign
  nightlies, which reach only the people who turned nightlies on.

The trusted comment, which the signature covers, is `yapfast TAG
SHA256SUMS.txt`, and the app requires the tag of the release it is
installing, so one release's signed sums can't stand in for another's.

The Nightly workflow signs its own sums. A stable release is signed on the
maintainer's machine once its sums are final ([Stable
releases](#stable-releases)), with `scripts/sign-release DIR TAG`, which asks
for the key's password and checks the signature against the keys in
`packaging/keys`. Built elsewhere, say by a workflow that leaves a
draft release, the release is signed the same way: download its
`SHA256SUMS.txt`, sign it, upload the signature and publish.

A new key is made with `minisign -G -p packaging/keys/NAME.pub -s
~/.minisign/yapfast-NAME.key`. A build trusts the keys it was built with, so
a key added now signs releases only once the builds that carry it are what
people run; a key retired from the list stops releases it signed from
installing in builds made after.

The tests sign with their own keys in `src/update/testdata`, without a
password; `src/update/testdata/sign` remakes their signatures after a test
changes what it serves.

## The app icon

`assets/icons/app/icon.svg` is Yapfast's icon: the logo in marigold, its dots in
on-accent ink, so it reads on a light taskbar as well as a dark one. The UI
keeps drawing `assets/icons/ui/logo.svg`.

`assets/icons/app/Yapfast.icon` is the same logo as an Icon Composer icon for
macOS: a dark background with the star and its dots as separate layers. macOS
derives the Clear and Tinted styles from these layers. Open it in Icon
Composer (in `Xcode.app/Contents/Applications`) to edit it, or check every
style with `ictool Yapfast.icon --export-image --platform macOS --rendition
ClearDark …`.

On Linux the window's app ID is `io.github.yapfast.Yapfast` (`src/icon.rs`).
Wayland desktops show a window's icon only through the desktop entry of that
name, `packaging/linux/io.github.yapfast.Yapfast.desktop`;
`scripts/install-desktop-entry [EXECUTABLE]` installs it and the icon for
this user, running `target/release/yapfast` unless told otherwise. The
AppImage installs nothing, so Yapfast run from one writes the entry and the
icon to `~/.local/share` itself before it opens its window
(`src/desktop_entry.rs`), with Exec and TryExec naming the AppImage. It
rewrites them when the AppImage has moved, and leaves them alone when a package
has its own entry in `XDG_DATA_DIRS`, or an AppImage manager such as Gear Lever
made one that runs the same file. On X11 the window also carries the icon
itself. Notifications name the entry, so the notification server shows the
same name and icon.

On Windows, `build.rs` compiles `packaging/windows/yapfast.rc` with `llvm-rc`,
or the Windows SDK's `rc.exe` where there is none,
and links the icon into `yapfast.exe`, for Explorer and shortcuts; the window
loads it from there for its title bar and the taskbar, each at the size
Windows draws it. After changing `assets/icons/app/icon.svg`, run
`scripts/make-windows-icon` to regenerate `assets/icons/app/yapfast.ico`.
