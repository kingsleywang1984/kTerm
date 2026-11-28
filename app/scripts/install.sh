#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
TARGET="/Applications/k-shell.app"
if pgrep -f "$TARGET/Contents/MacOS/app" > /dev/null; then
  echo "k-shell is running from $TARGET. Quit it first, then run this script again." >&2
  exit 1
fi
pnpm tauri build
rm -rf "$TARGET"
ditto src-tauri/target/release/bundle/macos/k-shell.app "$TARGET"
echo "Installed $TARGET"
