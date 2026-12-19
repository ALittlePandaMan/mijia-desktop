#!/bin/bash
# The CI runner starts clean, with no existing instance or real user data.
set -euo pipefail
[[ "${GITHUB_ACTIONS:-}" == true && "$(uname -s)" == Darwin ]]
cd "$(dirname "$0")/.."
app="$PWD/src-tauri/target/aarch64-apple-darwin/release/bundle/macos/米家Desktop.app"
binary="$app/Contents/MacOS/mijia-desktop"
tmp="$(mktemp -d)"
# Observe only the test process's window geometry. No screen capture or UI scripting.
cat > "$tmp/window.swift" <<'SWIFT'
import Foundation
import CoreGraphics
let pid = Int(CommandLine.arguments[1])!
let visible = CommandLine.arguments[2] == "visible"
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let shown = windows.contains { window in
    guard window[kCGWindowOwnerPID as String] as? Int == pid,
          window[kCGWindowLayer as String] as? Int == 0,
          let bounds = window[kCGWindowBounds as String] as? [String: NSNumber] else { return false }
    return (bounds["Width"]?.intValue ?? 0) >= 480 && (bounds["Height"]?.intValue ?? 0) >= 420
}
print("Main window visible: \(shown), expected: \(visible)")
exit(shown == visible ? 0 : 1)
SWIFT
xcrun swiftc "$tmp/window.swift" -o "$tmp/window"
# Seed the existing opt-in path in a throwaway HOME. Never load a launchd service.
export HOME="$tmp/home"
options="$HOME/Library/Application Support/io.mijiadesktop.client/desktop-options-v1.json"
agent="$HOME/Library/LaunchAgents/米家Desktop.plist"
mkdir -p "$(dirname "$options")" "$(dirname "$agent")"
printf '%s' '{"silentAutostart":true,"menuBarUsage":true}' > "$options"
# Keep automatic QR sign-in offline in this isolated launch test.
printf '%s' '{"mode":"custom","address":"http://127.0.0.1:1"}' > "$(dirname "$options")/network-v1.json"
touch "$agent"
"$binary" --autostart &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
sleep 12
kill -0 "$pid"
plutil -lint "$agent"
test "$(plutil -extract ProgramArguments.0 raw "$agent")" = "$binary"
test "$(plutil -extract ProgramArguments.1 raw "$agent")" = '--autostart'
test "$(plutil -extract RunAtLoad raw "$agent")" = true
"$tmp/window" "$pid" hidden
# A manual launch must bring the original window back, even after silent login.
"$binary"
sleep 5
kill -0 "$pid"
"$tmp/window" "$pid" visible
"$binary" --quit
for attempt in {1..20}; do
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 1
done
if kill -0 "$pid" 2>/dev/null; then exit 1; fi
wait "$pid"
trap - EXIT
