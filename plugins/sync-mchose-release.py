"""Advance the curated MCHOSE HUB entry to a verified stable release."""

from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import re
from urllib.request import Request, urlopen
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parent
PLUGIN = "mchose.hub"
REPO = "ALittlePandaMan/mijia-desktop-plugin-MCHOSE-HUB"
ASSET = "mijia-plugin.zip"
VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)")
MAX_PACKAGE = 5 * 1024 * 1024


def version_tuple(version):
    if not VERSION.fullmatch(version):
        raise ValueError(f"Invalid stable version: {version}")
    return tuple(map(int, version.split(".")))


def fetch(url, limit, authenticated=False):
    headers = {"User-Agent": "mijia-desktop-plugin-catalog"}
    if authenticated:
        headers["Accept"] = "application/vnd.github+json"
        if token := os.environ.get("GH_TOKEN"):
            headers["Authorization"] = f"Bearer {token}"
    with urlopen(Request(url, headers=headers), timeout=30) as response:
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError("GitHub response exceeds its size limit")
    return data


def verify_package(data, size, digest, version):
    if len(data) != size or sha256(data).hexdigest() != digest:
        raise ValueError("Downloaded plugin does not match the GitHub asset digest")
    with ZipFile(BytesIO(data)) as archive:
        limits = {"manifest.json": 320 * 1024, "adapter.wasm": 1024 * 1024}
        if sorted(archive.namelist()) != sorted(limits):
            raise ValueError("Unexpected files in the plugin package")
        for name, limit in limits.items():
            if archive.getinfo(name).file_size > limit:
                raise ValueError(f"Plugin package member exceeds its limit: {name}")
        manifest = json.loads(archive.read("manifest.json"))
        if not archive.read("adapter.wasm").startswith(b"\x00asm"):
            raise ValueError("Plugin package has no WebAssembly adapter")
    if (manifest["pluginApi"], manifest["id"], manifest["version"]) != (1, PLUGIN, version):
        raise ValueError("Downloaded manifest does not match the catalog entry")


def sync(path, download=fetch):
    catalog = json.loads(path.read_text(encoding="utf-8"))
    entry, = (item for item in catalog["plugins"] if item["id"] == PLUGIN)
    if catalog["pluginApi"] != 1 or entry["repo"].casefold() != REPO.casefold():
        raise ValueError("Catalog publisher does not match the configured MCHOSE HUB repository")

    endpoint = f"https://api.github.com/repos/{REPO}/releases/latest"
    release = json.loads(download(endpoint, 256 * 1024, authenticated=True))
    tag = release["tag_name"]
    if release["draft"] or release["prerelease"] or not tag.startswith("v"):
        raise ValueError("Expected a published stable GitHub Release")
    version = tag[1:]
    incoming, current = version_tuple(version), version_tuple(entry["version"])
    if incoming < current:
        return False

    asset, = (candidate for candidate in release["assets"] if candidate["name"] == ASSET)
    asset_digest = asset.get("digest") or ""
    if (
        asset["state"] != "uploaded"
        or not 0 < asset["size"] <= MAX_PACKAGE
        or not re.fullmatch(r"sha256:[0-9a-f]{64}", asset_digest)
    ):
        raise ValueError("Expected a single uploaded plugin asset with its SHA-256 digest")
    digest = asset_digest.removeprefix("sha256:")
    if incoming == current:
        if entry["tag"] != tag or entry["digest"] != digest:
            raise ValueError("The asset of an already collected version changed")
        return False

    data = download(f"https://github.com/{REPO}/releases/download/{tag}/{ASSET}", MAX_PACKAGE)
    verify_package(data, asset["size"], digest, version)
    entry.update(tag=tag, version=version, digest=digest)
    path.write_text(json.dumps(catalog, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    return True


if __name__ == "__main__":
    changed = sync(ROOT / "registry-v1.json")
    print("Updated the MCHOSE HUB catalog entry." if changed else "MCHOSE HUB is current.")
