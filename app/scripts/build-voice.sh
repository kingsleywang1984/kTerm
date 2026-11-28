#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --manifest-path voice/Cargo.toml
mkdir -p src-tauri/binaries
cp voice/target/release/kshell-voice "src-tauri/binaries/kshell-voice-$(rustc -vV | sed -n 's/^host: //p')"
