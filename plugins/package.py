"""Build a deterministic plugin release asset."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parent
MAX_MANIFEST = 1024 * 1024


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("plugin", type=Path, nargs="?", default=Path("."),
                   help="Directory containing Cargo.toml and manifest.json (default: script directory)")
    p.add_argument("--output", type=Path)
    p.add_argument("--host-version", help="Target Desktop version in SemVer format")
    p.add_argument("--validator", type=Path, help="Path to a built mijia-plugin-check executable")
    args = p.parse_args()

    host_version = args.host_version
    host_manifest = ROOT.parent / "src-tauri/Cargo.toml"
    if host_version is None and host_manifest.is_file():
        host_version = tomllib.loads(host_manifest.read_text(encoding="utf-8"))["package"]["version"]
    if args.validator:
        validator = [str(args.validator.resolve())]
    elif (ROOT / "contract/Cargo.toml").is_file():
        validator = [
            "cargo", "run", "--quiet", "--locked", "--manifest-path", str(ROOT / "contract/Cargo.toml"),
            "--bin", "mijia-plugin-check", "--",
        ]
    else:
        p.error("supply --validator with a built mijia-plugin-check executable or include the contract directory")
    env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / "target"))

    def run_checked(command, step):
        try:
            subprocess.run(command, check=True, env=env)
        except FileNotFoundError as error:
            p.error(f"{step}: executable missing ({error.filename or command[0]})")
        except subprocess.CalledProcessError as error:
            p.exit(error.returncode, f"{step} failed. See the diagnostic above.\n")

    def validate(path):
        run_checked([*validator, host_version if host_version is not None else "--no-host-check", str(path)], "Plugin validation")

    directory = (ROOT / args.plugin).resolve()
    manifest_path = directory / "manifest.json"
    validate(manifest_path)
    metadata = json.loads(manifest_path.read_text(encoding="utf-8"))
    manifest = (json.dumps(metadata, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
    if len(manifest) > MAX_MANIFEST:
        p.error("manifest.json exceeds 1 MiB")
    cargo_manifest = directory / "Cargo.toml"
    config = tomllib.loads(cargo_manifest.read_text(encoding="utf-8"))
    crate = config.get("lib", {}).get("name", config["package"]["name"].replace("-", "_"))
    run_checked(
        ["cargo", "build", "--manifest-path", str(cargo_manifest),
         "--locked", "--release", "--target", "wasm32-unknown-unknown"],
        "Adapter build",
    )
    wasm = (ROOT / "target/wasm32-unknown-unknown/release" / (crate + ".wasm")).read_bytes()
    if len(wasm) > 1024 * 1024 or not wasm.startswith(b"\0asm"):
        p.error("WebAssembly module size/format is invalid")
    output = (args.output or ROOT / "dist" / directory.name / "mijia-plugin.zip").resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    extensions = metadata.get("extensions", {})
    paths = {view["image"] for view in extensions.get("views", {}).values() if view.get("image")}
    if extensions.get("icon"):
        paths.add(extensions["icon"])
    members = [("manifest.json", manifest), ("adapter.wasm", wasm)]
    for name in sorted(paths):
        if not re.fullmatch(r"assets/[a-z0-9][a-z0-9-]{0,63}\.(png|webp)", name):
            p.error(f"invalid asset name: {name}")
        path = (directory / name).resolve()
        if not path.is_relative_to(directory) or path.stat().st_size > MAX_MANIFEST:
            p.error(f"invalid asset: {name}")
        members.append((name, path.read_bytes()))
    # Validate the exact bytes that will be published. Keep an existing output on failure.
    fd, staging_name = tempfile.mkstemp(dir=output.parent, suffix=".zip")
    os.close(fd)
    staging = Path(staging_name)
    try:
        with zipfile.ZipFile(staging, "w") as archive:
            for name, data in members:
                member = zipfile.ZipInfo(name)
                member.create_system = 3
                member.external_attr = 0o100644 << 16
                archive.writestr(member, data, compress_type=zipfile.ZIP_DEFLATED)
        validate(staging)
        staging.replace(output)
    finally:
        staging.unlink(missing_ok=True)
    print(f"{metadata['id']} {metadata['version']} {output}")
    print(hashlib.sha256(output.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
