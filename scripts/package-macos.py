"""Build and package a native Discord build as a macOS application ZIP."""

import argparse
import json
import os
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path
from struct import unpack_from
from tempfile import TemporaryDirectory

from release_package import ROOT, dependency_notices

ARCHITECTURES = {"aarch64-apple-darwin": "arm64", "x86_64-apple-darwin": "x86_64"}
CARGO_OPTIONS = ("--locked", "--no-default-features", "--features", "desktop,discord,plugins,deep-filter")


def write_bundle_icon(staging: Path, destination: Path) -> None:
    """Reuse the PNG rendition embedded in the shared application icon."""
    icon = (ROOT / "assets/icons/app/yapfast.ico").read_bytes()
    count = unpack_from("<H", icon, 4)[0]
    for index in range(count):
        entry = 6 + 16 * index
        size, offset = unpack_from("<II", icon, entry + 8)
        png = icon[offset : offset + size]

        if icon[entry : entry + 2] == b"\x00\x00" and png.startswith(b"\x89PNG\r\n\x1a\n"):
            source = staging / "Yapfast.png"
            source.write_bytes(png)
            subprocess.run(
                ["sips", "-s", "format", "icns", source, "--out", destination], check=True
            )
            return
    raise RuntimeError("The application ICO is missing its 256 × 256 PNG")


def write_layered_icon(staging: Path, resources: Path, deployment_target: str) -> bool:
    """Compile the Icon Composer icon, which macOS 26 draws in its Default, Dark,
    Clear and Tinted styles. Without Xcode 26 the bundle keeps only the ICNS icon."""
    env = dict(os.environ)
    # Lets CI use a newer Xcode for the icon than for the build.
    if developer_dir := env.get("ICON_DEVELOPER_DIR"):
        env["DEVELOPER_DIR"] = developer_dir
    found = subprocess.run(["xcrun", "actool", "--version"], capture_output=True, env=env)
    version = "0"
    if found.returncode == 0:
        version = plistlib.loads(found.stdout)["com.apple.actool.version"]["short-bundle-version"]
    if int(version.split(".")[0]) < 26:
        print("The layered icon needs Xcode 26: packaging only the ICNS icon", file=sys.stderr)
        return False
    compiled = staging / "icon"
    compiled.mkdir()
    subprocess.run(
        [
            "xcrun", "actool", ROOT / "assets/icons/app/Yapfast.icon",
            "--compile", compiled,
            "--app-icon", "Yapfast",
            "--include-all-app-icons",
            "--enable-on-demand-resources", "NO",
            "--development-region", "en",
            "--target-device", "mac",
            "--platform", "macosx",
            "--minimum-deployment-target", deployment_target,
            "--output-partial-info-plist", compiled / "partial.plist",
            "--errors", "--warnings",
        ],
        check=True,
        env=env,
        stdout=sys.stderr,
    )
    shutil.copy2(compiled / "Assets.car", resources)
    return True


def build_release(
    target: str, app_id: str, helper_id: str, core_id: str
) -> tuple[Path, Path, Path]:
    binary = None
    helper = None
    webrtc_marker = None
    with subprocess.Popen(
        [
            "cargo",
            "build",
            *CARGO_OPTIONS,
            "--release",
            "--target",
            target,
            "--bin",
            "yapfast",
            "--bin",
            "yapfast-plugins",
            "--message-format=json-render-diagnostics",
        ],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        encoding="utf-8",
    ) as build:
        assert build.stdout is not None
        for line in build.stdout:
            # Cargo can interleave plain text with the structured messages.
            if not line.startswith("{"):
                sys.stderr.write(line)
                continue

            match json.loads(line):
                case {
                    "reason": "compiler-artifact",
                    "package_id": package_id,
                    "executable": str(executable),
                } if package_id == app_id:
                    binary = Path(executable)
                case {
                    "reason": "compiler-artifact",
                    "package_id": package_id,
                    "executable": str(executable),
                } if package_id == helper_id:
                    helper = Path(executable)
                case {
                    "reason": "build-script-executed",
                    "package_id": package_id,
                    "out_dir": out_dir,
                } if package_id == core_id:
                    webrtc_marker = Path(out_dir) / "webrtc-dir"

        if status := build.wait():
            raise SystemExit(status)

    if binary is None:
        raise RuntimeError("Cargo did not report the Yapfast executable")
    if helper is None:
        raise RuntimeError("Cargo did not report the plugin helper executable")
    if webrtc_marker is None:
        raise RuntimeError("Cargo did not report the yapfast-core build directory")

    return binary, helper, Path(os.fsdecode(webrtc_marker.read_bytes()))


def verify_binary(binary: Path, architecture: str) -> None:
    actual = subprocess.check_output(["lipo", "-archs", binary], text=True).strip()
    if actual != architecture:
        raise RuntimeError(f"Expected a native {architecture} binary, got {actual!r}")
    # Installed applications must work without Homebrew or the build directory.
    libraries = subprocess.check_output(["otool", "-L", binary], text=True).splitlines()[1:]
    for library in map(str.strip, libraries):
        if not library.startswith(("/System/Library/", "/usr/lib/")):
            raise RuntimeError(f"Unexpected runtime dependency: {library}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=ARCHITECTURES)
    target = parser.parse_args().target
    deployment_target = os.environ.get("MACOSX_DEPLOYMENT_TARGET")
    if not deployment_target:
        parser.error("set MACOSX_DEPLOYMENT_TARGET or run scripts/build-macos")

    architecture = ARCHITECTURES[target]
    metadata = json.loads(
        subprocess.check_output(
            [
                "cargo",
                "metadata",
                *CARGO_OPTIONS,
                "--format-version",
                "1",
                "--filter-platform",
                target,
            ],
            cwd=ROOT,
        )
    )
    packages = {package["name"]: package for package in metadata["packages"]}
    app_package = packages["yapfast"]
    version = app_package["version"]
    binary, helper, webrtc = build_release(
        target,
        app_package["id"],
        packages["yapfast-plugin-host"]["id"],
        packages["yapfast-core"]["id"],
    )
    verify_binary(binary, architecture)
    verify_binary(helper, architecture)

    dist = Path(metadata["target_directory"]) / "dist" / "macos"
    dist.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=dist) as temporary:
        staging = Path(temporary)
        app = staging / "Yapfast.app"
        contents = app / "Contents"
        executable = contents / "MacOS" / "yapfast"
        resources = contents / "Resources"

        executable.parent.mkdir(parents=True)
        resources.mkdir()
        shutil.copy2(binary, executable)
        # Yapfast looks for its plugin helper beside itself.
        plugins = executable.with_name("yapfast-plugins")
        shutil.copy2(helper, plugins)
        shutil.copy2(ROOT / "LICENSE", resources)
        repository = os.environ.get("GITHUB_REPOSITORY", "yapfast/yapfast")
        (resources / "SOURCE.txt").write_text(
            f"Source for Yapfast {version}:\n\n"
            f"  https://github.com/{repository}/releases/tag/v{version}\n"
            f"  Yapfast-{version}-source.zip\n",
            encoding="utf-8",
        )
        notices = dependency_notices(metadata, resources, resources / "licenses", webrtc)
        (resources / "THIRD-PARTY.json").write_text(
            json.dumps(notices, indent=2) + "\n", encoding="utf-8"
        )
        with (ROOT / "packaging/macos/Info.plist").open("rb") as plist:
            info = plistlib.load(plist)

        info["CFBundleShortVersionString"] = info["CFBundleVersion"] = version.split("-", 1)[0]
        info["LSMinimumSystemVersion"] = deployment_target
        write_bundle_icon(staging, resources / info["CFBundleIconFile"])
        if write_layered_icon(staging, resources, deployment_target):
            info["CFBundleIconName"] = "Yapfast"
        with (contents / "Info.plist").open("wb") as plist:
            plistlib.dump(info, plist)

        # Nested code first: signing the bundle doesn't sign the helper.
        for code in (plugins, app):
            subprocess.run(["codesign", "--force", "--sign", "-", code], check=True)
        subprocess.run(["codesign", "--verify", "--strict", app], check=True)
        subprocess.run([executable, "--smoke-test"], check=True)
        # Fails unless the helper can sandbox itself and compile a script.
        subprocess.run(
            [plugins, "check-script", "256"], input=b"yapfast.register({});", check=True
        )
        archive = staging / f"Yapfast-{version}-macos-{architecture}.zip"
        subprocess.run(["ditto", "-c", "-k", "--keepParent", app, archive], check=True)
        destination = dist / archive.name
        archive.replace(destination)
        print(destination)


if __name__ == "__main__":
    main()
