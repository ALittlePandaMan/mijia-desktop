#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo 'This experimental build requires a native Apple Silicon shell.' >&2
  exit 1
fi
xcrun --find clang >/dev/null
npm run version:check
npm run tauri -- build --ci --target aarch64-apple-darwin -- --locked
node scripts/package-artifacts.mjs macos-arm64
