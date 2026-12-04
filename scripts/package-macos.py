"""Build and package a native Discord build as a macOS application ZIP."""

import json
import os
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from release_package import ROOT, dependency_notices


def write_bundle_icon(staging, destination):
    """Reuse the PNG rendition embedded in the shared application icon."""
    icon = (ROOT / "assets/icons/app/yapfast.ico").read_bytes()
    count = struct.unpack_from("<H", icon, 4)[0]
    for index in range(count):
        entry = 6 + 16 * index
        size, offset = struct.unpack_from("<II", icon, entry + 8)
        png = icon[offset : offset + size]
        if icon[entry : entry + 2] == b"\x00\x00" and png.startswith(b"\x89PNG\r\n\x1a\n"):
            source = staging / "Yapfast.png"
            source.write_bytes(png)
            subprocess.run(
                ["sips", "-s", "format", "icns", source, "--out", destination], check=True
            )
            return
    raise RuntimeError("The application ICO is missing its 256 × 256 PNG")


def main(target, test_build=False):
    architecture = {"aarch64-apple-darwin": "arm64", "x86_64-apple-darwin": "x86_64"}[target]
    options = ["--locked"]
    if not test_build:
        options += ["--no-default-features", "--features", "desktop"]
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", *options, "--format-version", "1", "--filter-platform", target],
            cwd=ROOT,
        )
    )
    packages = {package["name"]: package for package in metadata["packages"]}
    app_id = packages["yapfast"]["id"]
    core_id = packages["yapfast-core"]["id"]
    version = packages["yapfast"]["version"]
    binary = None
    webrtc = None
    with subprocess.Popen(
        [
            "cargo",
            "build",
            *options,
            *(["--profile", "fast"] if test_build else ["--release", "--target", target]),
            "--bin",
            "yapfast",
            "--message-format=json",
        ],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        text=True,
    ) as build:
        for line in build.stdout:
            event = json.loads(line)
            if event["reason"] == "compiler-message":
                rendered = event["message"]["rendered"]
                if rendered:
                    sys.stderr.write(rendered)
            if event["reason"] == "compiler-artifact" and event["package_id"] == app_id:
                if event["executable"]:
                    binary = Path(event["executable"])
            if event["reason"] == "build-script-executed" and event["package_id"] == core_id:
                webrtc = Path(os.fsdecode((Path(event["out_dir"]) / "webrtc-dir").read_bytes()))
        if build.wait():
            raise SystemExit(build.returncode)
    if binary is None or webrtc is None:
        raise RuntimeError("Cargo did not report the Yapfast binary and WebRTC archive")
    if subprocess.check_output(["lipo", "-archs", binary], text=True).strip() != architecture:
        raise RuntimeError(f"Expected a native {architecture} binary")
    # Installed applications must work without Homebrew or the build directory.
    libraries = subprocess.check_output(["otool", "-L", binary], text=True).splitlines()[1:]
    for line in libraries:
        if not line.strip().startswith(("/System/Library/", "/usr/lib/")):
            raise RuntimeError(f"Unexpected runtime dependency: {line.strip()}")

    dist = Path(metadata["target_directory"]) / "dist" / "macos"
    dist.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dist) as temporary:
        staging = Path(temporary)
        app = staging / "Yapfast.app"
        contents = app / "Contents"
        executable = contents / "MacOS" / "yapfast"
        resources = contents / "Resources"
        executable.parent.mkdir(parents=True)
        resources.mkdir()
        shutil.copy2(binary, executable)
        shutil.copy2(ROOT / "LICENSE", resources)
        repository = os.environ.get("GITHUB_REPOSITORY", "yapfast/yapfast")
        source = (
            f"https://github.com/{repository}/tree/{os.environ['GITHUB_SHA']}\n"
            if test_build
            else f"https://github.com/{repository}/releases/tag/v{version}\n"
                 f"  Yapfast-{version}-source.zip\n"
        )
        (resources / "SOURCE.txt").write_text(
            f"Source for Yapfast {version}:\n\n"
            f"  {source}",
            encoding="utf-8",
        )
        notices = dependency_notices(metadata, resources, resources / "licenses", webrtc)
        (resources / "THIRD-PARTY.json").write_text(
            json.dumps(notices, indent=2) + "\n", encoding="utf-8"
        )
        with (ROOT / "packaging/macos/Info.plist").open("rb") as plist:
            info = plistlib.load(plist)
        info["CFBundleShortVersionString"] = info["CFBundleVersion"] = version.split("-", 1)[0]
        info["LSMinimumSystemVersion"] = os.environ["MACOSX_DEPLOYMENT_TARGET"]
        write_bundle_icon(staging, resources / info["CFBundleIconFile"])
        with (contents / "Info.plist").open("wb") as plist:
            plistlib.dump(info, plist)
        subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
        subprocess.run(["codesign", "--verify", "--strict", app], check=True)
        subprocess.run([executable, "--smoke-test"], check=True)
        suffix = "-test" if test_build else ""
        archive = staging / f"Yapfast-{version}-macos-{architecture}{suffix}.zip"
        subprocess.run(["ditto", "-c", "-k", "--keepParent", app, archive], check=True)
        destination = dist / archive.name
        archive.replace(destination)
        print(destination)


if __name__ == "__main__":
    main(sys.argv[1], "--test-build" in sys.argv[2:])
