#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --manifest-path voice/Cargo.toml
mkdir -p src-tauri/binaries
cp voice/target/release/kterm-voice "src-tauri/binaries/kterm-voice-$(rustc -vV | sed -n 's/^host: //p')"
