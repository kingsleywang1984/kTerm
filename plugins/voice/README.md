# Voice input plugin

Local speech-to-text for kTerm. Mixed Chinese/English speech is recognised with Whisper (`large-v3-turbo`, quantised) on the GPU, converted to Simplified Chinese, and typed into the active terminal without pressing Enter.

- Shortcut: `⌘⇧M` toggles listening. While listening, just speak and pause; no key needs to be held.
- Listening pauses while the kTerm window is in the background and the microphone is released.
- The model (~550 MB) is downloaded on first use to `$KTERM_DATA_DIR/models/` (on macOS `~/Library/Application Support/kterm/models/`).
- Speech never leaves the machine.

Enable it in `~/.config/kterm/config.json`, then restart kTerm:

```json
{ "plugins": { "voice": { "enabled": true } } }
```

Development: `cargo test` runs the unit tests. `cargo run --release --example eval -- <model> <sentences.txt> <wav-dir>` transcribes `01.wav`, `02.wav`, … (16 kHz mono) and prints them next to the expected sentences.
