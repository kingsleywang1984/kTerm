# Voice Input Design

## Intent

Let the user speak to the terminal instead of typing, mainly to dictate requests to Claude Code. Speech is routinely mixed Chinese and English with technical terms ("帮我 review 一下这个 PR").

Why not macOS dictation (tested 2026-11-26):
- It recognises one language at a time, so mixed zh/en speech is garbled.
- It cannot insert text into terminal apps at all (failed in both k-shell and cmux).

Voice output may come later; it is out of scope here.

## Goals

1. `Cmd+Shift+M` toggles **listening mode**. While on, no key needs to be held: the user speaks, pauses, and the recognised text is typed into the **active terminal** as if typed on the keyboard. **Never sends Enter.** The user reviews and presses Enter.
2. Listening pauses automatically when the k-shell window loses focus and resumes when it regains focus (mode stays on).
3. The status bar shows the voice state: downloading (with %), loading, listening, transcribing, paused, error.
4. Mixed Chinese/English speech is recognised in one utterance without switching languages. Chinese is output in **Simplified** characters.
5. Speech never leaves the machine.

## Non-goals

- Voice commands that control k-shell itself.
- Voice output (TTS).
- Push-to-talk, always-on listening without the toggle, wake words.
- Editing or correcting text by voice.

## Anti-goals

- Any memory cost while listening mode is off. Turning it off must return all model memory to the OS.
- Voice problems (crash, hang, missing model) affecting terminals.
- Garbage text appearing from silence or noise (Whisper hallucinations like "字幕由…提供", "Thank you for watching").

## Constraints

- macOS, Apple Silicon assumed (Metal acceleration).
- Microphone access on macOS requires a bundled `.app` with `NSMicrophoneUsageDescription`; the bare binary cannot get permission.
- The memory rules of the main design still hold: k-shell's own process must not grow because of this feature.
- User rules: no explanatory code comments, minimal code, keyboard-only commands.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| A | whisper-rs + cpal inside the k-shell process | Lowest latency, single process; but model memory lives in k-shell and "unload" depends on the library freeing everything; heavier main build. |
| **B (chosen)** | Separate voice sidecar process (Rust: cpal + whisper-rs + VAD), started on toggle on, killed on toggle off | Unload = process exit, so the OS reclaims all memory; a voice crash cannot take terminals down; main build stays simple. Costs a second binary and a 1–2 s model load on each toggle on. |
| C | Capture audio in the WebView (getUserMedia), transcribe in Rust | WebView mic permission is awkward in Tauri, and streaming audio over IPC repeats the IPC-volume problem fixed earlier. |

The user chose B.

## Design

### Components

1. **`app/voice/`** — a new standalone Rust crate producing the `kshell-voice` binary, bundled into the app as a Tauri sidecar (`bundle.externalBin`).
   - Captures the default input device with `cpal`, resamples to 16 kHz mono f32.
   - Uses voice-activity detection to cut utterances: start on speech, end after ~700 ms of silence, cap at 30 s.
   - Transcribes each utterance with `whisper-rs` (Metal), model `ggml-large-v3-turbo-q5_0.bin`, language auto-detect.
   - Drops results that are empty, punctuation-only, or match a known-hallucination list.
2. **k-shell backend (`src-tauri`)** — a `VoiceManager` that spawns/kills the sidecar, writes control lines to its stdin, reads event lines from its stdout, and forwards them to the frontend as app events. It also downloads models on first use.
3. **k-shell frontend** — `Cmd+Shift+M` toggles the mode; window focus/blur sends pause/resume; `text` events are written to the active terminal with `ptyWrite`; the status bar shows the state.

### Sidecar protocol (JSON lines)

stdin (k-shell → voice), one per line: `pause`, `resume`. EOF means exit.

stdout (voice → k-shell), one JSON object per line:
- `{"event":"state","state":"loading"|"listening"|"transcribing"|"paused"}`
- `{"event":"text","text":"..."}`
- `{"event":"error","message":"..."}`

The sidecar exits on stdin EOF or fatal error. Microphone capture is stopped while paused, so the macOS mic indicator turns off.

### Lifecycle

- Toggle on: if models are missing, download them (state `downloading` with percent), then spawn the sidecar with model paths as arguments.
- Toggle off: kill the sidecar immediately (no idle delay — chosen for simplicity and immediate memory release; reload costs 1–2 s).
- Window blur → `pause`; focus → `resume`.
- Sidecar exits unexpectedly → status bar shows the error, mode turns off, terminals unaffected.

### Text insertion

- Each `text` event is written to the terminal that is active when the event arrives, exactly as keyboard input, with no newline — also while the diff view or git panel covers it, so the user can dictate feedback while reading a diff. (Builder call.)
- Consecutive utterances into the same terminal are joined with a single space when the previous insertion into that terminal ended with a non-space character. Typing into that terminal resets this. (Builder call.)
- Traditional characters are converted to Simplified: bias with a Simplified initial prompt, plus a conversion step as a fallback.

### Recognition engine and acceptance

- First engine: Whisper `large-v3-turbo` (quantised) via whisper-rs.
- **Acceptance test before building the rest:** record 10 sentences of typical mixed speech (e.g. "帮我 review 一下这个 PR", "把 sidebar 的 width 改成 200") and transcribe them. Pass = the English technical terms survive in essentially all of them and the Chinese is correct Simplified text.
- **If it fails, switch the engine to SenseVoice** (built for mixed zh/en, ~230 MB). The sidecar process, protocol and lifecycle stay the same; only the recognition library and downloaded model change. (User decision.)

### Models

- Stored in `~/Library/Application Support/k-shell/models/`, never in git.
- Whisper: `ggml-large-v3-turbo-q5_0.bin` (~550 MB) from the `ggerganov/whisper.cpp` Hugging Face repo.
- VAD: whisper.cpp's Silero VAD model, or an equivalent the builder picks.
- Download on first toggle on without an extra confirmation step (pressing the toggle is the consent); status bar shows progress. Partial downloads must not be treated as complete. (Builder call.)

### Packaging

- Build k-shell as a `.app` bundle with `NSMicrophoneUsageDescription` in Info.plist; the sidecar inherits the app's microphone permission.
- The user launches k-shell from the `.app` from now on (also removes the need for "clean environment" launches).
- Voice works only in the bundled `.app`, not in `tauri dev`. (Builder call.)

## Decided by the user

- Approach B (sidecar process).
- Listening mode toggled by `Cmd+Shift+M`; no holding a key.
- Pause when the window is unfocused, resume on focus.
- Never auto-press Enter.
- Dictation (text into the terminal) only; no voice commands.
- Validate Whisper on mixed speech first; if it fails, switch to SenseVoice.
- Chinese output in Simplified characters.

## Left to the builder

- VAD choice and thresholds (whisper.cpp Silero VAD vs. a crate), and the exact silence duration.
- Whether to bias recognition with an initial prompt of technical terms, and whether auto-detect or a fixed language gives better mixed zh/en results — decide by testing with recorded samples (macOS `say` can generate Chinese and English test audio).
- Download implementation and integrity check.
- Code signing approach for local builds (ad-hoc signing changes per build may re-trigger the microphone prompt).
- Status bar wording and icon.
