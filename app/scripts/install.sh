#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
TARGET="/Applications/kTerm.app"
if pgrep -f "$TARGET/Contents/MacOS/kterm" > /dev/null; then
  echo "kTerm is running from $TARGET. Quit it first, then run this script again." >&2
  exit 1
fi
pnpm tauri build
rm -rf "$TARGET"
ditto src-tauri/target/release/bundle/macos/kTerm.app "$TARGET"
rm -rf src-tauri/target/release/bundle/macos/kTerm.app
echo "Installed $TARGET"
