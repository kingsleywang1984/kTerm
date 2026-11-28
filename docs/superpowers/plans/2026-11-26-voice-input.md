# Voice Input Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `Cmd+Shift+M` toggles a listening mode that types locally recognised, mixed Chinese/English speech (Simplified) into the active terminal without pressing Enter.

**Architecture:** A standalone Rust sidecar `kshell-voice` (cpal capture → energy VAD segmenter → whisper-rs on Metal → cleanup) talks JSON lines over stdin/stdout. k-shell's backend spawns/kills it, downloads models, and forwards events; the frontend toggles the mode, pauses on blur, writes text to the active PTY and shows state in the status bar. k-shell ships as a `.app` so the microphone can be granted.

**Tech Stack:** Rust (whisper-rs with `metal` feature, cpal, zhconv, serde_json, reqwest with rustls), Tauri 2 sidecar (`bundle.externalBin`), TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-11-26-voice-input-design.md`

## Global Constraints

- Sidecar crate at `app/voice/`, binary name `kshell-voice`; bundled as `binaries/kshell-voice-aarch64-apple-darwin`.
- Protocol: stdin lines `pause` / `resume`, EOF = exit. stdout JSON lines `{"event":"state","state":"loading"|"listening"|"transcribing"|"paused"}`, `{"event":"text","text":"…"}`, `{"event":"error","message":"…"}`.
- Utterance: ends after 700 ms of silence, hard cap 30 s.
- Models in `~/Library/Application Support/k-shell/models/`: `ggml-large-v3-turbo-q5_0.bin` from `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin`. Download to `<name>.part`, rename on success.
- Chinese output is Simplified. Never append a newline or Enter.
- Toggle off kills the sidecar immediately. Blur → `pause`, focus → `resume`.
- Voice works only in the bundled `.app`.
- No git commits by the implementer. No explanatory comments. No tests beyond those listed.

## Review Focus

1. Silence, coughs and keyboard noise must produce no text (Whisper hallucination). → Task 1 `clean_text` tests, Task 2 segmenter `silence_never_emits`.
2. Sidecar crash or missing model while listening: status bar shows the error, mode turns off, terminals keep working. → Task 3 test `exit_without_stop_emits_error`.
3. Toggling quickly on/off/on must not leave two sidecars running. → Task 3 test `start_twice_replaces_process`.
4. A half-downloaded model from an interrupted download must not be loaded. → Task 3 test `part_file_is_not_a_model`.
5. Dictated text must land in the terminal that is active when it arrives, with spacing tracked per terminal. → Task 4 tests for `dictationText`.

---

### Task 1: Recognition core and acceptance gate

**Files:**
- Create: `app/voice/Cargo.toml` (`whisper-rs` with `metal`, `zhconv`), `app/voice/src/lib.rs`, `app/voice/src/recognize.rs`, `app/voice/examples/eval.rs`, `app/voice/samples/` (generated WAVs, git-ignored)

**Interfaces:**
- Produces: `pub struct Recognizer` with `pub fn load(model: &Path) -> Result<Self, String>` and `pub fn transcribe(&self, samples: &[f32]) -> Result<String, String>` (16 kHz mono f32; language auto; initial prompt `"以下是简体中文和英文混合的技术对话。"`; result passed through `clean_text`).
- Produces: `pub fn clean_text(raw: &str) -> Option<String>` — trims, converts to Simplified (`zhconv` zh-Hans), returns `None` for empty, punctuation-only, or known hallucinations.

- [ ] **Step 1: Failing tests for `clean_text`**

```rust
#[test] fn converts_traditional_to_simplified()   // clean_text("幫我看一下這個檔案") == Some("帮我看一下这个档案")
#[test] fn keeps_english_terms()                  // clean_text(" 帮我 review 一下这个 PR ") == Some("帮我 review 一下这个 PR")
#[test] fn drops_punctuation_only()               // clean_text("。。") == None; clean_text("   ") == None
#[test] fn drops_known_hallucinations()           // None for "字幕由Amara.org社区提供", "谢谢观看", "Thank you for watching.", "请不吝点赞 订阅 转发 打赏支持明镜与点点栏目"
```

- [ ] **Step 2:** `cd app/voice && cargo test` — expect compile failure.
- [ ] **Step 3:** Implement `clean_text` (hallucination list matched after removing whitespace/punctuation) and `Recognizer`.
- [ ] **Step 4:** `cargo test` — expect 4 passed.
- [ ] **Step 5: Acceptance samples.** Generate 10 sentences with `say -v Tingting -o x.aiff "<sentence>"` then `afconvert -f WAVE -d LEI16@16000 -c 1 x.aiff x.wav`. Sentences:
  帮我 review 一下这个 PR / 把 sidebar 的 width 改成 200 / 这个 function 的 return type 不对 / 跑一下 cargo test 看看有没有 fail / 把这个 branch rebase 到 main 上 / 这个 API 的 response 太慢了 / 给 TabStore 加一个 unit test / 帮我看一下 git diff 里的改动 / 这个 bug 是 race condition 导致的 / 用 TypeScript 重写这个 component
- [ ] **Step 6:** Download the model once to `~/Library/Application Support/k-shell/models/` (curl), run `cargo run --release --example eval -- <model> samples/*.wav`; it prints expected vs got per file.
- [ ] **Step 7: Gate.** Pass = in ≥ 9/10 sentences every English term appears in Latin letters and the Chinese is Simplified. Report the table to the user. **On fail, stop and bring the results back to the user; the SenseVoice switch is a new plan.** Also ask the user to record 3 of the sentences in their own voice (`afconvert` the recordings) and run eval on them before continuing.

---

### Task 2: Sidecar binary (capture, segmenting, protocol)

**Files:**
- Create: `app/voice/src/segmenter.rs`, `app/voice/src/resample.rs`, `app/voice/src/protocol.rs`, `app/voice/src/main.rs`
- Modify: `app/voice/Cargo.toml` (`cpal`, `serde`, `serde_json`), `app/voice/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 `Recognizer`.
- Produces:
  - `pub struct Segmenter` — `pub fn new(sample_rate: u32) -> Self`, `pub fn push(&mut self, samples: &[f32]) -> Option<Vec<f32>>`. Frames of 30 ms; speech when RMS > adaptive threshold (noise floor × 3, floor tracked over non-speech frames, minimum 0.01); utterance starts on 3 consecutive speech frames (keeps 300 ms pre-roll), ends after 700 ms of non-speech or at 30 s; utterances shorter than 300 ms of speech are dropped.
  - `pub fn to_16k(samples: &[f32], channels: u16, rate: u32) -> Vec<f32>` (downmix + linear interpolation).
  - `pub enum Event` serialised as the protocol JSON; `pub enum Command { Pause, Resume }` with `pub fn parse(line: &str) -> Option<Command>`.
  - `main`: args `<model-path>`; prints `loading`, loads model, starts default input stream, prints `listening`; segmenter output → `transcribing` → `text` (if `clean_text` returns Some) → `listening`. `pause` drops the stream and prints `paused`; `resume` rebuilds it. stdin EOF → exit 0. Fatal errors → `error` event, exit 1.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn silence_never_emits()            // 10 s of 0.001-amplitude noise at 16k → push never returns Some
#[test] fn speech_then_pause_emits_once()   // 0.5 s silence, 1 s 220 Hz sine at 0.3, 1 s silence → exactly one Some, length ≈ 1.3–1.6 s of samples
#[test] fn long_speech_is_cut_at_cap()      // 35 s sine → first Some has len == 30 s of samples
#[test] fn short_blip_is_dropped()          // 100 ms sine then 1 s silence → None
#[test] fn downmix_and_resample()           // to_16k(stereo 48k constant 0.5, 2, 48000) has len/3 samples all ≈ 0.5
#[test] fn events_serialise_to_protocol()   // Event::Text("hi") → {"event":"text","text":"hi"}; Event::State(Listening) → {"event":"state","state":"listening"}
#[test] fn commands_parse()                 // parse("pause\n")==Some(Pause); parse("resume")==Some(Resume); parse("x")==None
```

- [ ] **Step 2:** `cargo test` — expect compile failure. **Step 3:** Implement. **Step 4:** `cargo test` — all pass.
- [ ] **Step 5:** `cargo build --release`; manual: run `target/release/kshell-voice <model>` from iTerm (iTerm holds mic permission), speak one sentence, see `text` line; type `pause`, see `paused` and the mic indicator turn off; Ctrl-D exits.

---

### Task 3: k-shell backend — models and VoiceManager

**Files:**
- Create: `app/src-tauri/src/voice.rs`
- Modify: `app/src-tauri/src/lib.rs`, `app/src-tauri/Cargo.toml` (`reqwest` with `blocking`, `rustls-tls`, no default features)

**Interfaces:**
- Produces:
  - `pub fn models_dir() -> PathBuf` (`$HOME/Library/Application Support/k-shell/models`)
  - `pub fn model_ready(path: &Path) -> bool` (exists, non-empty, and no `<name>.part` beside it)
  - `pub fn download(url: &str, dest: &Path, progress: impl Fn(u8)) -> Result<(), String>` (streams to `.part`, renames on success, deletes `.part` on error)
  - `pub struct VoiceManager` (`Default`): `start(&self, program: &Path, args: &[String], on_event: impl Fn(String) + Send + 'static, on_exit: impl FnOnce(bool) + Send + 'static) -> Result<(), String>` (kills any existing process first; `on_event` gets each stdout line; `on_exit(expected)` is `false` when the process ended without `stop`), `send(&self, line: &str)`, `stop(&self)`.
  - Commands: `voice_start` (async: ensure model with `voice-download` progress events, resolve sidecar path next to the app executable, start; forwards lines as `voice` events, unexpected exit as `{"event":"error","message":"voice process exited"}`), `voice_stop`, `voice_pause`, `voice_resume`.

- [ ] **Step 1: Failing tests** (fake sidecar = `sh -c` script)

```rust
#[test] fn events_are_forwarded_line_by_line()  // script: echo '{"event":"state","state":"listening"}'; echo '{"event":"text","text":"hi"}'; sleep 5 → two lines received in order
#[test] fn send_reaches_stdin()                 // script: read l; echo "$l"; sleep 5 → send("pause") → line "pause" received
#[test] fn stop_kills_and_reports_expected()    // sleep 30 → stop() → on_exit(true) within 2 s
#[test] fn exit_without_stop_emits_error()      // script: exit 1 → on_exit(false) within 2 s
#[test] fn start_twice_replaces_process()       // start sleep 30 twice → first on_exit(true) fires; only one child alive (pgrep -P self)
#[test] fn part_file_is_not_a_model()           // dest exists + dest.part exists → model_ready false; only dest → true; empty dest → false
```

- [ ] **Step 2:** `cargo test voice` — compile failure. **Step 3:** Implement and register commands. **Step 4:** `cargo test` — all pass.

---

### Task 4: Frontend — toggle, focus, insertion, status

**Files:**
- Create: `app/src/voice.ts`, `app/src/voice.test.ts`
- Modify: `app/src/api.ts`, `app/src/main.ts`, `app/src/status-bar.ts`, `app/src/terminal-tab.ts`, `app/src/styles.css`

**Interfaces:**
- Consumes: Task 3 commands and events.
- Produces:
  - `export type VoiceState = "off" | "downloading" | "loading" | "listening" | "transcribing" | "paused" | "error"`
  - `export function dictationText(text: string, previousEndsWithText: boolean): string` (prefix one space when `previousEndsWithText` and `text` does not start with whitespace)
  - `export function voiceLabel(state: VoiceState, detail?: string): string` (e.g. `🎙 listening`, `⬇ 42%`, `⚠ voice process exited`; `""` for off)
  - `StatusBar.render(tab, voice: string)` shows the voice label at the right end.
  - `TerminalTab.dictationTail: boolean` — set after a dictation write, cleared on any keyboard `onData`.

- [ ] **Step 1: Failing tests**

```ts
test("first dictation has no leading space", ...)          // dictationText("帮我", false) === "帮我"
test("next dictation is separated by one space", ...)      // dictationText("review 一下", true) === " review 一下"
test("text already starting with space is not doubled", ...) // dictationText(" ok", true) === " ok"
test("labels per state", ...)                               // voiceLabel("off") === ""; voiceLabel("downloading","42") === "⬇ 42%"; voiceLabel("listening") === "🎙 listening"; voiceLabel("error","x") === "⚠ x"
```

- [ ] **Step 2:** `pnpm test` — failures. **Step 3:** Implement: `Cmd+Shift+M` (`⇧KeyM`) toggles `voice_start`/`voice_stop`; `window` `blur`/`focus` → pause/resume while on; `voice` events update state, `text` → `ptyWrite(activeTerminal, dictationText(...))`; `error` → state error and mode off; `voice-download` → downloading %. **Step 4:** `pnpm test` and `npx tsc --noEmit` — pass.

---

### Task 5: Package as `.app` with microphone permission

**Files:**
- Create: `app/src-tauri/Info.plist` (`NSMicrophoneUsageDescription` = "k-shell uses the microphone for voice input."), `app/scripts/build-voice.sh` (builds `app/voice` release and copies to `app/src-tauri/binaries/kshell-voice-aarch64-apple-darwin`)
- Modify: `app/src-tauri/tauri.conf.json` (`bundle.targets: ["app"]`, `bundle.externalBin: ["binaries/kshell-voice"]`), `app/package.json` (`"build:app": "scripts/build-voice.sh && tauri build"`), `.gitignore` (`app/src-tauri/binaries/`, `app/voice/target/`, `app/voice/samples/`)

- [ ] **Step 1:** `pnpm build:app` — expect `src-tauri/target/release/bundle/macos/k-shell.app` containing `Contents/MacOS/kshell-voice`.
- [ ] **Step 2:** `plutil -p k-shell.app/Contents/Info.plist | grep NSMicrophone` — expect the description.
- [ ] **Step 3:** Run all suites: `cd app && pnpm test`, `cd src-tauri && cargo test`, `cd ../voice && cargo test` — all pass.
- [ ] **Step 4: Manual check with the user** (open the `.app` from Finder): first `Cmd+Shift+M` shows the mic prompt and loading/listening; speak a mixed sentence in Claude Code → text appears, no Enter; switch to another app → `paused` and mic indicator off; return → listening; `Cmd+Shift+M` → state cleared and `kshell-voice` gone (`pgrep kshell-voice` empty); dictate while the diff view is open → text lands in the terminal.
