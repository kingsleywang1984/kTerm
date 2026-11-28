#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
DIST=src-tauri/plugins-dist
rm -rf "$DIST"
for manifest in ../plugins/*/plugin.json; do
  dir=$(dirname "$manifest")
  id=$(basename "$dir")
  command=$(plutil -extract command raw -o - "$manifest")
  if [ -f "$dir/Cargo.toml" ]; then
    cargo build --release --manifest-path "$dir/Cargo.toml"
    source="$dir/target/release/$command"
  else
    source="$dir/$command"
  fi
  mkdir -p "$DIST/$id"
  cp "$manifest" "$DIST/$id/plugin.json"
  cp "$source" "$DIST/$id/$command"
  chmod +x "$DIST/$id/$command"
done
