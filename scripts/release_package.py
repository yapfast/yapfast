"""What scripts/package-windows.py and scripts/package-linux.py share: the
source snapshot each release carries, and the dependencies' licenses and
notices each package holds."""

import hashlib
import os
import shutil
import subprocess
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCE_FILES = (
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "rust-toolchain.toml",
    "README.md",
    "LICENSE",
    ".gitattributes",
    ".gitignore",
)
SOURCE_DIRECTORIES = (
    ".cargo",
    "src",
    "ui",
    "assets",
    "packaging",
    "crates",
    "scripts",
    "nix",
    "vendor",
    "testing",
    "docs",
)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def zip_directory(source, destination):
    # Nix inputs use an epoch timestamp, which predates ZIP's 1980 minimum.
    with zipfile.ZipFile(
        destination, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6, strict_timestamps=False
    ) as archive:
        for path in sorted(source.rglob("*")):
            if path.is_file():
                archive.write(path, source.name + "/" + path.relative_to(source).as_posix())


def license_file(path):
    name = path.name.upper()
    # FTL.TXT is the FreeType License, which FreeType's LICENSE.TXT only names.
    return path.is_file() and (
        name.startswith(("LICENSE", "COPYING", "NOTICE", "OFL")) or name == "FTL.TXT"
    )


def names_home(contents):
    """Whether a binary names this machine's home folder, as Rust's panic
    messages and C's asserts do when built without scripts/release-env."""
    return any(str(Path.home()).encode(encoding) in contents for encoding in ("utf-8", "utf-16-le"))


def source_snapshot(metadata, base, temporary, destination):
    """Zips the repository's tracked source to destination, with the exact
    upstream RTC source the AGPL dependencies came from when the build has
    them. Returns whether it does."""
    source = temporary / f"{base}-source"
    source.mkdir()
    # Only what the repository tracks: the folders also hold private,
    # ignored material.
    tracked = (
        subprocess.check_output(
            ["git", "ls-files", "-z", "--", *SOURCE_FILES, *SOURCE_DIRECTORIES],
            cwd=ROOT,
            timeout=30,
        )
        .decode()
        .split("\0")
    )
    for name in filter(None, tracked):
        (source / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / name, source / name)
    # Only the Matrix flavour builds the AGPL RTC dependencies.
    rtc = next(
        (package for package in metadata["packages"] if package["name"] == "matrix-rtc-core"), None
    )
    if rtc:
        rtc_root = Path(rtc["manifest_path"]).parent.parent.parent
        shutil.copytree(
            rtc_root,
            source / "upstream/matrix-rust-rtc",
            ignore=shutil.ignore_patterns(".git", "target", "node_modules"),
        )
    # Every file takes the commit's time, so two builds of one commit, such as
    # a nightly's Linux and Windows jobs, zip the same snapshot.
    committed = int(
        subprocess.check_output(["git", "log", "-1", "--format=%ct"], cwd=ROOT, timeout=30)
    )
    for path in source.rglob("*"):
        os.utime(path, (committed, committed))
    zip_directory(source, destination)
    return rtc is not None


def dependency_notices(metadata, package, licenses, webrtc):
    """Copies bundled assets' and dependencies' licenses and notices into
    licenses and returns entries for THIRD-PARTY.json, with paths relative
    to package."""
    dependencies = []
    licenses.mkdir()
    asset_licenses = ROOT / "assets/licenses"
    font_notices = licenses / "fonts"
    shutil.copytree(asset_licenses / "fonts", font_notices)
    attribution = ROOT / "docs/third-party"
    shutil.copy2(attribution / "fonts.md", font_notices / "ATTRIBUTION.md")
    icon_notices = licenses / "icons"
    icon_notices.mkdir()
    shutil.copy2(asset_licenses / "icons/LICENSE", icon_notices / "LICENSE")
    shutil.copy2(attribution / "icons.md", icon_notices / "ATTRIBUTION.md")
    shutil.copy2(asset_licenses / "LICENSE-emojibase.txt", licenses / "LICENSE-emojibase.txt")
    for name, filename, license_id, repository in (
        ("Built-in theme palettes", "LICENSE-theme-palettes.txt", "MIT", None),
        ("tokyonight.nvim palette", "LICENSE-tokyonight.nvim.txt", "Apache-2.0",
         "https://github.com/folke/tokyonight.nvim"),
    ):
        notice = licenses / filename
        shutil.copy2(asset_licenses / filename, notice)
        dependencies.append({
            "name": name,
            "version": None,
            "license": license_id,
            "source": None,
            "repository": repository,
            "license_files": [notice.relative_to(package).as_posix()],
        })
    for item in sorted(metadata["packages"], key=lambda value: (value["name"], value["version"])):
        if item["name"] == "yapfast":
            continue
        directory = Path(item["manifest_path"]).parent
        target = licenses / (item["name"] + "-" + item["version"])
        files = set()
        for parent in (directory, directory.parent, directory.parent.parent):
            files.update(path for path in parent.iterdir() if license_file(path))
        files.update(path for path in directory.rglob("*") if license_file(path))
        copied = []
        for index, path in enumerate(sorted(files)):
            target.mkdir(exist_ok=True)
            name = f"{index}-{path.name}"
            shutil.copy2(path, target / name)
            copied.append((target / name).relative_to(package).as_posix())
        dependencies.append(
            {
                "name": item["name"],
                "version": item["version"],
                "license": item["license"],
                "source": item["source"],
                "repository": item["repository"],
                "license_files": copied,
            }
        )
    shutil.copy2(webrtc / "LICENSE.md", licenses / "libwebrtc-LICENSE.md")
    twemoji = ROOT / "assets/twemoji"
    twemoji_licenses = []
    for source, name in [
        (asset_licenses / "twemoji/LICENSE-GRAPHICS", "twemoji-LICENSE-GRAPHICS"),
        (attribution / "twemoji.md", "twemoji-ATTRIBUTION.md"),
    ]:
        target = licenses / name
        shutil.copy2(source, target)
        twemoji_licenses.append(target.relative_to(package).as_posix())
    dependencies.append(
        {
            "name": "twemoji",
            "version": (twemoji / "REVISION").read_text().strip(),
            "license": "CC-BY-4.0",
            "source": "https://github.com/discord/twemoji",
            "repository": "https://github.com/discord/twemoji",
            "license_files": twemoji_licenses,
        }
    )
    # Some crates ship a license only their owner may read (fnv's are 0600),
    # and the AppImage's files all belong to root.
    for path in licenses.rglob("*"):
        if path.is_file():
            path.chmod(0o644)
    return dependencies
