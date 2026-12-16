#!/usr/bin/env python3
"""Build Freefall's download page alongside the signed F-Droid repository."""

from __future__ import annotations

import html
import json
import re
import shutil
import sys
from pathlib import Path
from string import Template

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "docs/site"
RELEASES = "https://github.com/colonelpanic8/freefall/releases"
VIDEO = """\
          <video hidden controls playsinline preload="none" aria-label="Skydive marks a Python typo on Hyprland">
            <source src="freefall-hyprland.mp4" type="video/mp4">
            <track src="captions.vtt" kind="captions" label="English" srclang="en">
          </video>
          <script type="application/ld+json">
          {
            "@context": "https://schema.org",
            "@type": "VideoObject",
            "name": "Freefall on Hyprland — Skydive marks a Python typo",
            "description": "Skydive uses a workspace shortcut, reads a traceback and draws the correction over the editor at actual speed.",
            "uploadDate": "2026-12-16T09:44:54Z",
            "duration": "PT19S",
            "thumbnailUrl": "https://colonelpanic8.github.io/freefall/code-overlay.webp",
            "contentUrl": "https://colonelpanic8.github.io/freefall/freefall-hyprland.mp4"
          }
          </script>"""


def download_links(build: Path) -> dict[str, str]:
    metadata = build / "release.json"
    data = json.loads(metadata.read_text(encoding="utf-8")) if metadata.exists() else {}
    tag = data.get("tag_name", "")
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        tag = ""
    version = tag.removeprefix("v")
    release = f"{RELEASES}/tag/{tag}" if tag else f"{RELEASES}/latest"
    assets = {asset["name"] for asset in data.get("assets", [])}
    names = {
        "appimage": f"Freefall-{version}-x86_64.AppImage",
        "deb": f"freefall_{version}_amd64.deb",
        "rpm": f"freefall-{version}-1.x86_64.rpm",
        "installer": f"Freefall-{version}-x86_64-setup.exe",
        "portable": f"freefall-{tag}-windows-x86_64.zip",
        "apk": "freefall.apk",
    }
    links = {
        key: f"{RELEASES}/download/{tag}/{name}" if tag and name in assets else release
        for key, name in names.items()
    }
    return dict(links, release=release, version=tag or "Latest")


def build_page(build: Path, output: Path) -> None:
    config = (ROOT / "fdroid/config.yml").read_text(encoding="utf-8")
    match = re.search(r"^repo_url:\s*(https://\S+)\s*$", config, re.MULTILINE)
    if not match:
        raise ValueError("repo_url missing from fdroid/config.yml")
    repo_url = match.group(1)
    fingerprint = (build / "fingerprint.txt").read_text(encoding="utf-8").strip()
    if not re.fullmatch(r"[0-9a-fA-F]{64}", fingerprint):
        raise ValueError("Invalid F-Droid SHA-256 fingerprint")

    output.parent.mkdir(parents=True, exist_ok=True)
    for asset in (
        SITE / "site.css",
        SITE / "site.js",
        SITE / "captions.vtt",
        SITE / "share.png",
        ROOT / "src/brand/mark.svg",
        ROOT / "src/brand/wordmark.svg",
        ROOT / "docs/images/code-overlay.webp",
        ROOT / "docs/images/android-overlay.webp",
    ):
        shutil.copyfile(asset, output.parent / asset.name)

    video = (output.parent / "freefall-hyprland.mp4").is_file()
    template = Template((SITE / "index.html").read_text(encoding="utf-8"))
    output.write_text(
        template.substitute(
            **download_links(build),
            add_url=html.escape(f"{repo_url}?fingerprint={fingerprint}"),
            repo_url=html.escape(repo_url),
            fingerprint=bytes.fromhex(fingerprint).hex(" ").upper(),
            duration="19s" if video else "22s",
            video=VIDEO if video else "",
        ),
        encoding="utf-8",
    )


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(f"Usage: {sys.argv[0]} FDROID_BUILD_DIR OUTPUT_HTML")
    build_page(Path(sys.argv[1]), Path(sys.argv[2]))
