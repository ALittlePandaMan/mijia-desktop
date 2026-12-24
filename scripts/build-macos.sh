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
npm run version:check
npm run tauri -- build --ci --target "$cpu-apple-darwin" -- --locked
node scripts/package-artifacts.mjs "macos-$arch"
