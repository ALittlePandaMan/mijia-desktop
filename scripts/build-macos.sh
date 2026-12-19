#!/bin/bash
# Local builds and the hosted runner use the same Tauri configuration.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo 'This preview requires an Apple Silicon Mac running a native arm64 shell.' >&2
  exit 1
fi

target=aarch64-apple-darwin
version=$(node -p "require('./package.json').version")
output="${MIJIA_ARTIFACTS_ROOT:-artifacts}/macos-arm64"
dmg="mijia-desktop-v$version-macos-arm64.dmg"
app="${CARGO_TARGET_DIR:-src-tauri/target}/$target/release/bundle/macos/米家Desktop.app"

xcrun --find clang >/dev/null
npm run version:check
CI=true npm run tauri -- build --ci --target "$target" -- --locked
node scripts/package-artifacts.mjs macos-arm64

# Check the actual download, including its embedded signature and resources.
hdiutil verify "$output/$dmg"
mount_dir=$(mktemp -d)
cleanup() {
  hdiutil detach "$mount_dir" >/dev/null || true
  rmdir "$mount_dir" || true
}
trap cleanup EXIT
hdiutil attach -readonly -nobrowse -mountpoint "$mount_dir" "$output/$dmg" >/dev/null
installed="$mount_dir/米家Desktop.app"
binary=Contents/MacOS/mijia-desktop
codesign --verify --deep --strict "$installed"
test "$(lipo -archs "$installed/$binary")" = arm64
cmp "$app/$binary" "$installed/$binary"
plist="$installed/Contents/Info.plist"
test "$(plutil -extract CFBundleShortVersionString raw "$plist")" = "$version"
plutil -extract NSLocalNetworkUsageDescription raw "$plist" >/dev/null
plutil -extract NSMicrophoneUsageDescription raw "$plist" >/dev/null
test -f "$installed/Contents/Resources/LICENSE"
test ! -e "$installed/Contents/Resources/media-decoder"
test ! -e "$installed/Contents/MacOS/mijia-hardware-broker"
(cd "$output" && shasum -a 256 "$dmg" > "$dmg.sha256" && shasum -a 256 -c "$dmg.sha256")
echo "Verified $output/$dmg"
