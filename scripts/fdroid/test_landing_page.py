"""Exercise the published download links and the offline build fallback."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

GENERATOR = Path(__file__).with_name("landing-page.py")
RELEASES = "https://github.com/colonelpanic8/freefall/releases"


class LandingPageTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.output = self.root / "site/index.html"
        (self.root / "fingerprint.txt").write_text("a0" * 32 + "\n")

    def render(self):
        subprocess.run(
            [sys.executable, GENERATOR, self.root, self.output],
            check=True,
            capture_output=True,
        )
        return self.output.read_text(encoding="utf-8")

    def test_only_advertises_uploaded_assets(self):
        tag = "v1.2.3"
        exe = "Freefall-1.2.3-x86_64-setup.exe"
        release = {"tag_name": tag, "assets": [{"name": exe}, {"name": "freefall.apk"}]}
        (self.root / "release.json").write_text(json.dumps(release))
        self.output.parent.mkdir()
        (self.output.parent / "freefall-hyprland.mp4").touch()

        page = self.render()
        self.assertIn(f'href="{RELEASES}/download/{tag}/{exe}"', page)
        self.assertIn(f'href="{RELEASES}/download/{tag}/freefall.apk"', page)
        self.assertIn(f'href="{RELEASES}/tag/{tag}">Get AppImage', page)
        self.assertIn('src="freefall-hyprland.mp4"', page)

    def test_without_release_or_clip_preserves_signed_repository_link(self):
        page = self.render()
        self.assertIn(f'href="{RELEASES}/latest">Get installer', page)
        self.assertIn("fdroid/repo?fingerprint=" + "a0" * 32, page)
        self.assertNotIn("<video", page)
        self.assertIn('id="play" href="https://drive.google.com/', page)


if __name__ == "__main__":
    unittest.main()
