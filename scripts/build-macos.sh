#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin ]]; then
  echo 'This experimental build requires a native macOS shell.' >&2
  exit 1
fi
case "$(uname -m)" in
  arm64) cpu=aarch64; arch=arm64 ;;
  x86_64) cpu=x86_64; arch=x64 ;;
  *) exit 1 ;;
esac
xcrun --find clang >/dev/null
if [[ ! -f src-tauri/media-decoder/mijia-media-decoder ]]; then
  MIJIA_MEDIA_OS=macos MIJIA_MEDIA_ARCH="$arch" bash scripts/build-media-decoder-unix.sh
fi
npm run version:check
npm run tauri -- build --ci --target "$cpu-apple-darwin" -- --locked
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" && -z "${TAURI_SIGNING_PRIVATE_KEY_PATH:-}" ]]; then
  node scripts/package-artifacts.mjs "macos-$arch" --unsigned-local
else
  node scripts/package-artifacts.mjs "macos-$arch"
fi
