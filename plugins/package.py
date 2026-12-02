"""Build a deterministic v1 plugin release asset."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parent
MAX_MANIFEST = 1024 * 1024


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("plugin", type=Path, help="Directory containing Cargo.toml and manifest.json")
    p.add_argument("--output", type=Path)
    args = p.parse_args()

    directory = (ROOT / args.plugin).resolve()
    manifest_path = directory / "manifest.json"
    metadata = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest = (json.dumps(metadata, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
    if len(manifest) > MAX_MANIFEST:
        p.error("manifest.json exceeds 1 MiB")
    cargo_manifest = directory / "Cargo.toml"
    config = tomllib.loads(cargo_manifest.read_text(encoding="utf-8"))
    crate = config.get("lib", {}).get("name", config["package"]["name"].replace("-", "_"))
    env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / "target"))
    subprocess.run(
        ["cargo", "build", "--manifest-path", str(cargo_manifest),
         "--locked", "--release", "--target", "wasm32-unknown-unknown"],
        check=True, env=env,
    )
    wasm = (ROOT / "target/wasm32-unknown-unknown/release" / (crate + ".wasm")).read_bytes()
    if len(wasm) > 1024 * 1024 or not wasm.startswith(b"\0asm"):
        p.error("WebAssembly module size/format is invalid")
    output = (args.output or ROOT / "dist" / directory.name / "mijia-plugin.zip").resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output, "w") as archive:
        for name, data in [("manifest.json", manifest), ("adapter.wasm", wasm)]:
            member = zipfile.ZipInfo(name)
            member.create_system = 3
            member.external_attr = 0o100644 << 16
            archive.writestr(member, data, compress_type=zipfile.ZIP_DEFLATED)
    print(f"{metadata['id']} {metadata['version']} {output}")
    print(hashlib.sha256(output.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
