"""Binary packages must carry notices for embedded fonts and palettes."""
import importlib.util
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("release_package", Path(__file__).resolve().parents[1] / "scripts/release_package.py")
if spec is None or spec.loader is None:
    raise SystemExit("could not load scripts/release_package.py")
release_package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_package)


class FontNoticesTest(unittest.TestCase):
    def test_packages_keep_font_and_palette_notices(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            fonts = root / "crates/yapfast-iced-kit/fonts"
            fonts.mkdir(parents=True)
            notices = {"LICENSE-OFL-DisplayNames.txt": "display name fonts' license", "LICENSE-OFL-DMSans.txt": "DMSans license", "README.md": "font provenance"}
            for name, text in notices.items():
                (fonts / name).write_text(text)
            (fonts / "DMSans-Regular.ttf").write_bytes(b"font embedded in binary")
            package = root / "package"
            package.mkdir()
            (root / "LICENSE.md").write_text("libwebrtc license")
            (root / "src").mkdir()
            (root / "src/LICENSE-emojibase.txt").write_text("emojibase license")
            twemoji = root / "vendor/twemoji"
            twemoji.mkdir(parents=True)
            for name in ["LICENSE-GRAPHICS", "LICENSE", "README.md", "README.yapfast.md"]:
                (twemoji / name).write_text("Twemoji notice")
            (twemoji / "REVISION").write_text("revision")
            palette_licenses = {
                "LICENSE-theme-palettes.txt": "MIT",
                "LICENSE-tokyonight.nvim.txt": "Apache-2.0",
            }
            palette_source = release_package.ROOT / "assets/licenses"
            palette_fixture = root / "assets/licenses"
            palette_fixture.mkdir(parents=True)
            for filename in palette_licenses:
                shutil.copy2(palette_source / filename, palette_fixture / filename)
            with patch.object(release_package, "ROOT", root):
                entries = release_package.dependency_notices({"packages": []}, package, package / "licenses", root)
            copied = package / "licenses/fonts"
            self.assertEqual({p.name: p.read_text() for p in copied.iterdir()}, notices)
            indexed = {file: entry["license"] for entry in entries for file in entry["license_files"]}
            for filename, license_id in palette_licenses.items():
                relative = f"licenses/{filename}"
                self.assertEqual((package / relative).read_bytes(), (palette_source / filename).read_bytes())
                self.assertEqual(indexed[relative], license_id)


if __name__ == "__main__":
    unittest.main()
