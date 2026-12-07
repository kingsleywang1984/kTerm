# Voice input plugin

Local speech-to-text for kTerm. Mixed Chinese/English speech is recognised with Whisper (`large-v3-turbo`, quantised) on the GPU, converted to Simplified Chinese, and typed into the active terminal without pressing Enter.

- Shortcut: `⌘⇧M` toggles listening. While listening, just speak and pause; no key needs to be held.
- Listening pauses while the kTerm window is in the background and the microphone is released.
- The model (~550 MB) is downloaded on first use to `$KTERM_DATA_DIR/models/` (on macOS `~/Library/Application Support/kterm/models/`).
- Speech never leaves the machine.

Enable it in any kTerm terminal:

```sh
kterm plugins enable voice
```

## Spoken replies

In [voice conversation](../../docs/plugins.md#assistant) the manager's replies are spoken with Kokoro v1.1 through sherpa-onnx, locally. Nothing is transcribed while kTerm speaks, nor for a short guard time after, so it does not hear itself.

- The model package `kokoro-multi-lang-v1_1` (about 365 MB) is downloaded on the first voice conversation to `$KTERM_DATA_DIR/models/`. It is loaded only while in the mode and released 5 minutes after leaving it. Loaded, it takes roughly 0.8 GB of memory.
- Voice names and samples: https://huggingface.co/hexgrad/Kokoro-82M-v1.1-zh. `zf_*` are Mandarin female voices and `zm_*` Mandarin male. An unknown voice falls back to the default with a notice.

Configure it in the voice plugin's entry in `config.json`, every key optional:

```json
{ "plugins": { "voice": { "enabled": true, "speech": { "enabled": true, "voice": "zf_001", "speed": 1.0, "guardMs": 300 } } } }
```

`enabled: false` downloads and speaks nothing. `guardMs` is the silence after speech ends before listening resumes.

Licenses: sherpa-onnx and Kokoro v1.1 are Apache-2.0; the archive and tar extraction crates (`bzip2`, `tar`) are MIT or Apache-2.0, and `bzip2`'s default backend is under the permissive bzip2-1.0.6 license.

Development: `cargo test` runs the unit tests. `cargo run --release --example eval -- <model> <sentences.txt> <wav-dir>` transcribes `01.wav`, `02.wav`, … (16 kHz mono) and prints them next to the expected sentences.
