#!/usr/bin/env python3
"""Install the verified static export from the project's public GitHub Pages."""

import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import sys
import tarfile
import tempfile
import urllib.request

SOURCE = "https://alittlepandaman.github.io/mijia-desktop/vps-sync/"
SITE = Path("/srv/mijia-website")
RECEIPT = ".mijia-vps-release.json"
MAX_DOWNLOAD = 64 * 1024 * 1024
MAX_EXTRACTED = 256 * 1024 * 1024
MAX_MEMBERS = 4096


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def fetch(file, limit):
    request = urllib.request.Request(SOURCE + file, headers={
        "User-Agent": "mijia-desktop-vps-website",
        "Cache-Control": "no-cache" if file == "manifest.json" else "max-age=86400",
    })
    with urllib.request.build_opener(NoRedirect).open(request, timeout=25) as response:
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError("Website download exceeds the size limit")
    return data


def manifest(data):
    value = json.loads(data)
    fields = {"commit", "run", "attempt", "file", "sha256", "bytes"}
    if not isinstance(value, dict) or set(value) != fields:
        raise ValueError("Invalid website manifest")
    for key, length in (("commit", 40), ("sha256", 64)):
        if not isinstance(value[key], str) or not re.fullmatch(rf"[0-9a-f]{{{length}}}", value[key]):
            raise ValueError("Invalid website manifest digest")
    if value["file"] != f"site-{value['sha256']}.tar.gz":
        raise ValueError("Invalid website archive name")
    if any(type(value[key]) is not int or not 0 < value[key] < 2**53 for key in ("run", "attempt", "bytes")):
        raise ValueError("Invalid website manifest number")
    if value["bytes"] > MAX_DOWNLOAD:
        raise ValueError("Website archive is too large")
    return value


def extract(archive, destination):
    entries = set()
    total = 0
    with tarfile.open(archive, "r|gz") as contents:
        for member in contents:
            name = PurePosixPath(member.name)
            if name.is_absolute() or ".." in name.parts or "\\" in member.name or ":" in member.name:
                raise ValueError("Invalid website archive path")
            if not (member.isdir() or member.isfile()):
                raise ValueError("Unexpected website archive entry type")
            if not name.parts and member.isdir():
                continue
            if not name.parts or name in entries or str(name) == RECEIPT or len(entries) >= MAX_MEMBERS:
                raise ValueError("Invalid website archive entry")
            entries.add(name)
            target = destination.joinpath(*name.parts)
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            total += member.size
            if total > MAX_EXTRACTED:
                raise ValueError("Website export exceeds the extraction limit")
            target.parent.mkdir(parents=True, exist_ok=True)
            with contents.extractfile(member) as source, target.open("xb") as output:
                shutil.copyfileobj(source, output)
    validate_export(destination)


def link_feedback(directory):
    """Keep the VPS feedback link on older homepage exports until their next release."""
    old = 'href="https://github.com/ALittlePandaMan/mijia-desktop/issues"'
    for name, url in [("index.html", "/feedback/"), ("en/index.html", "/feedback/?lang=en")]:
        page = directory / name
        if not page.is_file():
            continue
        html = page.read_text(encoding="utf-8")
        if old in html:
            html = html.replace(old, f'href="{url}"')
            html = html.replace("</head>", '<script defer src="/feedback/entry.js"></script></head>', 1)
            page.write_text(html, encoding="utf-8")


def validate_export(directory):
    homepage = directory / "index.html"
    if not homepage.is_file() or not (directory / "demo/index.html").is_file():
        raise ValueError("Website export is incomplete")
    if 'href="/demo/"' not in homepage.read_text(encoding="utf-8"):
        raise ValueError("Website export must use the root path")


def release_order(release):
    return release["run"], release["attempt"]


def read_receipt(build):
    return manifest((build / RECEIPT).read_bytes())


def trim_releases(releases, active, previous):
    managed = []
    for path in releases.iterdir():
        if not re.fullmatch(r"gh-\d+-\d+-[0-9a-f]{16}", path.name) or path.is_symlink() or not path.is_dir():
            continue
        try:
            metadata = read_receipt(path)
            if path.name == release_name(metadata):
                managed.append((release_order(metadata), path))
        except (OSError, ValueError):
            continue
    keep = {path for _, path in sorted(managed, reverse=True)[:3]}
    for _, path in managed:
        if path not in keep and path not in (active, previous):
            shutil.rmtree(path)


def release_name(metadata):
    return f"gh-{metadata['run']}-{metadata['attempt']}-{metadata['sha256'][:16]}"


def update(root, download=fetch):
    current = root / "current"
    if current.exists() and not current.is_symlink():
        raise ValueError("The Caddy website's current path must be a symlink")
    previous = current.resolve() if current.is_symlink() else None
    next_release = manifest(download("manifest.json", 8192))
    if previous and (previous / RECEIPT).is_file():
        if release_order(next_release) <= release_order(read_receipt(previous)):
            return False
    releases = root / "releases"
    target = releases / release_name(next_release)
    with tempfile.TemporaryDirectory(dir=releases, prefix=".website-stage-") as staging:
        staging = Path(staging)
        if not target.exists():
            data = download(next_release["file"], next_release["bytes"])
            if len(data) != next_release["bytes"] or hashlib.sha256(data).hexdigest() != next_release["sha256"]:
                raise ValueError("Website archive does not match its manifest")
            archive = staging / "site.tar.gz"
            archive.write_bytes(data)
            extracted = staging / "site"
            extracted.mkdir()
            extract(archive, extracted)
            link_feedback(extracted)
            (extracted / RECEIPT).write_text(json.dumps(next_release) + "\n", encoding="utf-8")
            extracted.rename(target)
        elif target.is_symlink() or read_receipt(target) != next_release:
            raise ValueError("Existing website release does not match its manifest")
        validate_export(target)
        pending = staging / "current"
        pending.symlink_to(target)
        os.replace(pending, current)
    print(f"Published website commit {next_release['commit']}")
    try:
        trim_releases(releases, target, previous)
    except OSError:
        print("Website published. Older automatic releases could not be cleaned up.", file=sys.stderr)
    return True


if __name__ == "__main__":
    try:
        if not update(SITE):
            print("Website is current.")
    except (OSError, ValueError, tarfile.TarError) as error:
        sys.exit(f"Website sync failed: {error}")
