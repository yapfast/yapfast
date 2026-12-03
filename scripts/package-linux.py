#!/usr/bin/env python3
"""Package the Linux release as an AppImage: nix/appimage.nix's AppDir, with
the dependencies' licenses and notices added, packed behind the AppImage
runtime. Beside it go the .zsync file AppImageUpdate reads, which the release
must carry too, and the source snapshot.

scripts/build-appimage runs it inside the development shell."""

import argparse
import json
import os
import platform
import shutil
import subprocess
import tempfile
from mmap import ACCESS_READ, mmap
from pathlib import Path

from release_package import (
    ROOT,
    dependency_notices,
    digest,
    names_home,
    source_snapshot,
    update_checksums,
)

DISCORD_FEATURES = ["--no-default-features", "--features", "desktop,discord"]
FULL_FEATURES = ["--no-default-features", "--features", "desktop,discord,matrix"]


def nix_build(installable):
    return Path(
        subprocess.check_output(
            ["nix", "build", "--no-link", "--print-out-paths", installable],
            cwd=ROOT,
            text=True,
            timeout=7200,
        ).strip()
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, help="default: target/dist/linux")
    parser.add_argument(
        "--full", action="store_true", help="include both Discord and Matrix (nightly build)"
    )
    args = parser.parse_args()
    arch = platform.machine()
    if arch not in ("x86_64", "aarch64"):
        raise SystemExit(f"No Linux release target for {arch}")
    target = f"{arch}-unknown-linux-gnu"
    features = FULL_FEATURES if args.full else DISCORD_FEATURES
    appdir = ".#appdir-full" if args.full else ".#appdir"
    # The flake sees only files Git tracks; a new one must be added first.
    parts = nix_build(appdir)
    metadata = json.loads(
        subprocess.check_output(
            [
                "cargo",
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                target,
                *features,
            ],
            cwd=ROOT,
            timeout=30,
        )
    )
    version = next(
        package["version"] for package in metadata["packages"] if package["name"] == "yapfast"
    )
    webrtc = Path(os.environ["LK_CUSTOM_WEBRTC"])
    output = args.output or ROOT / "target/dist/linux"
    output.mkdir(parents=True, exist_ok=True)
    base = f"Yapfast-{version}"
    image = output / f"{base}-{arch}.AppImage"
    flavour = "full" if args.full else "discord"
    source_path = output / f"{base}{'-full' if args.full else ''}-source.zip"
    build = json.loads((parts / "build.json").read_text())
    with tempfile.TemporaryDirectory(prefix="yapfast-linux-package-") as temporary:
        temporary = Path(temporary)
        rtc = source_snapshot(metadata, base, temporary, source_path)

        appdir = temporary / "AppDir"
        shutil.copytree(parts / "AppDir", appdir, symlinks=True)
        for directory in [
            appdir,
            *(path for path in appdir.rglob("*") if path.is_dir() and not path.is_symlink()),
        ]:
            directory.chmod(0o755)
        executable = appdir / "usr/bin/yapfast"
        with (
            executable.open("rb") as stream,
            mmap(stream.fileno(), 0, access=ACCESS_READ) as contents,
        ):
            if names_home(contents):
                raise SystemExit(
                    f"{executable} names {Path.home()}; it should come from the Nix build"
                )

        doc = appdir / "usr/share/doc/yapfast"
        doc.mkdir(parents=True)
        shutil.copy2(ROOT / "LICENSE", doc / "LICENSE")
        (doc / "SOURCE.txt").write_text(
            f"The source code of this build of Yapfast {version} is published with it:\n\n"
            f"  https://github.com/yapfast/yapfast/releases/tag/v{version}\n"
            f"  {source_path.name}, SHA-256 in BUILD.json\n\n"
            + (
                "The archive includes the exact source of the libraries this build includes under the AGPL.\n\n"
                if rtc
                else ""
            )
            + "The repository is at https://github.com/yapfast/yapfast. The licenses folder\n"
            "holds every dependency's own license and notices.\n",
            encoding="utf-8",
        )
        dependencies = dependency_notices(metadata, doc, doc / "licenses", webrtc)
        (doc / "THIRD-PARTY.json").write_text(
            json.dumps(dependencies, indent=2) + "\n", encoding="utf-8"
        )
        lock = json.loads((ROOT / "flake.lock").read_text())["nodes"]["nixpkgs"]["locked"]
        build = {
            "version": version,
            "flavour": flavour,
            "target": target,
            "cargo_features": " ".join(features),
            "built_by": f"nix build {appdir}",
            "nixpkgs_revision": lock["rev"],
            "ui_framework": "iced 0.14, with the patches in vendor/iced_wgpu and "
            "vendor/iced_tiny_skia",
            "renderer_default": "tiny-skia",
            "renderers": "tiny-skia, wgpu (Settings: Render with the GPU)",
            "cargo_lock_sha256": digest(ROOT / "Cargo.lock"),
            "executable_sha256": digest(executable),
            "source_archive_sha256": digest(source_path),
            **build,
        }
        if rtc:
            build["homeserver_default"] = "https://matrix.org"
        (doc / "BUILD.json").write_text(json.dumps(build, indent=2) + "\n", encoding="utf-8")

        # Fixed owners and times, so the same AppDir packs to the same file.
        # mksquashfs takes the times from SOURCE_DATE_EPOCH, which the
        # development shell sets, or its options, not both.
        filesystem = temporary / "AppDir.squashfs"
        environment = {
            name: value for name, value in os.environ.items() if name != "SOURCE_DATE_EPOCH"
        }
        subprocess.run(
            [
                "mksquashfs",
                appdir,
                filesystem,
                "-noappend",
                "-quiet",
                "-no-progress",
                "-root-owned",
                "-no-xattrs",
                "-mkfs-time",
                "0",
                "-all-time",
                "0",
                "-comp",
                "zstd",
                "-Xcompression-level",
                "19",
                "-b",
                "1M",
            ],
            env=environment,
            check=True,
            timeout=1800,
        )
        with image.open("wb") as stream:
            for part in (parts / "runtime", filesystem):
                with part.open("rb") as piece:
                    shutil.copyfileobj(piece, stream)
        image.chmod(0o755)

    offset = subprocess.check_output([image, "--appimage-offset"], text=True, timeout=30).strip()
    if int(offset) != (parts / "runtime").stat().st_size:
        raise SystemExit(f"{image} finds its filesystem at {offset}, not after the runtime")
    update = subprocess.check_output(
        [image, "--appimage-updateinformation"], text=True, timeout=30
    ).strip()
    if update != build["update_information"]:
        raise SystemExit(f"{image} has the update information {update!r}")
    zsync = output / f"{image.name}.zsync"
    subprocess.run(
        ["zsyncmake", "-u", image.name, "-o", zsync, image],
        check=True,
        timeout=600,
        stdout=subprocess.DEVNULL,
    )
    hashes = update_checksums(output, [image, zsync, source_path])
    print(f"Packaged {image} ({image.stat().st_size / 1024 / 1024:.1f} MiB)")
    print(f"Update file: {zsync}")
    print(f"Source snapshot: {source_path}")
    print(f"Checksums: {hashes}")


if __name__ == "__main__":
    main()
