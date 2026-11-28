# Plugin System Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A general process-based plugin interface in kTerm, with voice input moved out of the core into the first bundled plugin, plus the project license.

**Architecture:** The core discovers plugins (repo-bundled in the app's resources, user folder overrides), reads `~/.config/kterm/config.json` to see which are enabled, registers their shortcuts, starts a plugin process on its first shortcut press, and relays JSON lines: `command`/`focus` in, `status`/`insertText` out, dropping messages the manifest did not declare. The voice sidecar becomes `plugins/voice`, owning model download, recognition and its own status text.

**Tech Stack:** Rust (Tauri 2 resources, serde), TypeScript + vitest, voice plugin (whisper-rs, cpal, fast2s, reqwest blocking/rustls).

**Spec:** `docs/superpowers/specs/2026-11-28-plugin-system-design.md`

## Global Constraints

- Manifest fields: `id`, `name`, `command` (relative to plugin folder), `args`, `shortcuts: [{ key, command }]`, `capabilities` ⊆ `["status","insertText"]`. `key` = `Shift+`/`Alt+` modifiers + one letter or digit; Cmd is implied.
- Protocol in: `{"type":"command","name":…}`, `{"type":"focus","focused":bool}`, stdin EOF = quit. Out: `{"type":"status","text":…}`, `{"type":"insertText","text":…}`. Unknown types and fields are ignored.
- Bundled plugins: source in repo `plugins/<id>/`, shipped in `kTerm.app/Contents/Resources/plugins/<id>/`. User plugins: `~/Library/Application Support/kterm/plugins/<id>/` (same id replaces bundled).
- Config: `~/.config/kterm/config.json` `{ "plugins": { "<id>": { "enabled": true } } }`; missing = disabled. Read once at startup.
- Plugin shortcuts never override core shortcuts (`⇧KeyT KeyT KeyW ⇧BracketLeft ⇧BracketRight KeyD KeyG KeyR KeyB Digit1-9`).
- The core keeps no voice/Whisper/model-download code and drops `reqwest`.
- License: MIT + Commons Clause, `Copyright (c) 2026 Kingsley`. No GPL dependencies.
- Build from source only. No git commits by the implementer. No explanatory comments. No tests beyond those listed.

## Review Focus

1. A broken or hostile third-party manifest (bad JSON, `command` escaping the plugin folder via `..`, unknown capability) must be skipped without breaking startup. → Task 2 `manifest_rejects_*` tests.
2. A plugin sending `insertText` without declaring it must not type into a terminal. → Task 2 `undeclared_capability_is_dropped`.
3. Plugin crash or non-zero exit: the last status stays, terminals keep working, the next shortcut restarts it. → Task 2 `exit_reports_code_and_status`, Task 4 manual check.
4. Plugin shortcut colliding with a core shortcut or another plugin: core wins, first plugin wins, conflict shown. → Task 4 `conflicting_shortcuts_*`.
5. Voice behavior unchanged for the user (toggle, pause on blur, status, Simplified, no Enter). → Task 3 tests + Task 6 manual check.

---

### Task 1: License, dependency swap, README

**Files:**
- Create: `LICENSE` (MIT text with `Copyright (c) 2026 Kingsley`, followed by the standard Commons Clause License Condition v1.0 naming "kTerm" as the Software and "Kingsley" as the Licensor)
- Modify: `app/voice/Cargo.toml` (`zhconv` → `fast2s`), `app/voice/src/recognize.rs`, `README.md`

- [ ] **Step 1:** Swap `zhconv` for `fast2s` in `clean_text` (`fast2s::convert`). Run `cd app/voice && cargo test` — expect the 12 existing tests pass, including `converts_traditional_to_simplified`.
- [ ] **Step 2:** Check no GPL dependency remains: `cargo metadata --format-version 1 --manifest-path app/voice/Cargo.toml` and `app/src-tauri/Cargo.toml`; expect no license string containing `GPL` except dual-licensed entries that also offer MIT/Apache.
- [ ] **Step 3:** README: short description, build-from-source steps (`cd app && pnpm install && pnpm install:app`), a shortcut table (core + voice), license section ("Free to use, including at work; selling it or products based on it is not allowed — see LICENSE").

---

### Task 2: Plugin host in the core (Rust)

**Files:**
- Create: `app/src-tauri/src/plugins.rs`
- Modify: `app/src-tauri/src/lib.rs` (replace voice commands), delete `app/src-tauri/src/voice.rs`, `app/src-tauri/Cargo.toml` (remove `reqwest`)

**Interfaces:**
- Produces:
  - `#[derive(Deserialize, Serialize, Clone)] pub struct Manifest { id, name, command, args: Vec<String>, shortcuts: Vec<Shortcut { key, command }>, capabilities: Vec<String> }` (serde camelCase)
  - `pub fn load_manifest(dir: &Path) -> Result<Manifest, String>` — rejects missing fields, `command` that is absolute or contains `..`, unknown capabilities, `id` not equal to the folder name.
  - `pub fn discover(bundled: &Path, user: &Path, config: &Path) -> (Vec<(Manifest, PathBuf)>, Vec<String>)` — enabled plugins (user dir wins on same id) plus error messages for skipped ones.
  - `pub fn allowed(manifest: &Manifest, line: &str) -> bool` — `status` needs `"status"`, `insertText` needs `"insertText"`, other types pass through as ignorable.
  - `pub struct PluginHost` (`Default`): `run(&self, manifest: &Manifest, dir: &Path, command: &str, on_line: impl Fn(String)+Send+'static, on_exit: impl FnOnce(i32, bool)+Send+'static) -> Result<(), String>` (spawns if not running, then writes the command message; `on_exit(code, sent_status)`), `focus(&self, focused: bool)` (to all running), `shutdown(&self)` (close stdin, kill after 2 s).
  - Commands: `plugins_list() -> { plugins: Vec<Manifest>, errors: Vec<String> }`, `plugin_command(id, name)`, `plugin_focus(focused)`. Events: `plugin-message` `{ id, line }` (only allowed lines), `plugin-exit` `{ id, code, sentStatus }`. `RunEvent::Exit` → `shutdown()`.

- [ ] **Step 1: Failing tests** (temp dirs, `sh` scripts as plugins)

```rust
#[test] fn manifest_loads_valid()                     // folder "demo" with full plugin.json → Ok, fields match
#[test] fn manifest_rejects_parent_dir_command()      // command "../evil" → Err
#[test] fn manifest_rejects_unknown_capability()      // capabilities ["readOutput"] → Err
#[test] fn manifest_rejects_id_folder_mismatch()      // folder "a", id "b" → Err
#[test] fn discover_uses_config_and_user_override()   // bundled {voice, demo}, user {voice}, config enables voice only → one entry, from user dir; disabled demo absent
#[test] fn discover_reports_broken_manifest()         // enabled plugin with invalid JSON → no entry, one error mentioning its id
#[test] fn undeclared_capability_is_dropped()         // manifest caps ["status"]: allowed(status line)=true, allowed(insertText line)=false, allowed({"type":"other"})=true
#[test] fn run_starts_once_and_forwards_commands()    // script: while read l; do echo "$l"; done → run "toggle" twice → two lines {"type":"command","name":"toggle"}, one process
#[test] fn focus_reaches_running_plugins()            // same echo script → focus(false) → line {"type":"focus","focused":false}
#[test] fn exit_reports_code_and_status()             // script: echo '{"type":"status","text":"x"}'; exit 3 → on_exit(3, true)
```

- [ ] **Step 2:** `cd app/src-tauri && cargo test plugins` — compile failure. **Step 3:** Implement; reuse the process/stdin/stdout pattern from the old `VoiceManager` (child owned, reaped on kill). Bundled dir = `app.path().resource_dir()/plugins`. **Step 4:** `cargo test` — all pass, `voice.rs` tests removed with the file.

---

### Task 3: Voice as a plugin

**Files:**
- Move: `app/voice/` → `plugins/voice/` (update `.gitignore`, `app/scripts/*`)
- Create: `plugins/voice/plugin.json` (`id "voice"`, `command "kterm-voice"`, shortcut `Shift+M` → `toggle`, capabilities `["status","insertText"]`), `plugins/voice/src/model.rs`, `plugins/voice/README.md`
- Modify: `plugins/voice/src/{protocol.rs,main.rs,lib.rs}`, `plugins/voice/Cargo.toml` (add `reqwest` blocking/rustls, `tempfile` dev)

**Interfaces:**
- Produces:
  - `pub enum Input { Command(String), Focus(bool) }` with `pub fn parse(line: &str) -> Option<Input>` (unknown → None).
  - `pub enum Output { Status(String), InsertText(String) }` with `to_line()` producing the protocol JSON.
  - `pub fn status_text(state: State, detail: &str) -> String` — `⬇ 42%`, `⏳ loading`, `🎙 listening`, `✍ transcribing`, `⏸ paused`, `⚠ <msg>`.
  - `model.rs`: `ensure_model(progress: impl Fn(u8)) -> Result<PathBuf, String>`, private `download`, `model_ready` (moved from core with their tests).
  - `main`: idle until the first `toggle`; then ensure model (status `⬇ n%`), load (`⏳ loading`), listen (`🎙 listening`); `focus false` → pause (`⏸ paused`, mic released), `focus true` → resume; recognised text → `insertText`; second `toggle` or stdin EOF → status `""` and exit 0; fatal error → status `⚠ <msg>`, exit 1.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn parses_inputs()               // {"type":"command","name":"toggle"} → Command("toggle"); {"type":"focus","focused":false} → Focus(false); {"type":"x"} → None; "junk" → None
#[test] fn outputs_serialise()           // Status("🎙 listening") → {"type":"status","text":"🎙 listening"}; InsertText("hi") → {"type":"insertText","text":"hi"}
#[test] fn status_texts()                // (Downloading,"42%") → "⬇ 42%"; (Error,"no mic") → "⚠ no mic"; (Listening,"") → "🎙 listening"
#[test] fn part_file_is_not_a_model()    // moved from core
#[test] fn truncated_download_is_rejected() // moved from core
```

- [ ] **Step 2:** `cd plugins/voice && cargo test` — compile failure. **Step 3:** Implement. **Step 4:** `cargo test` — all pass (existing segmenter/recognize tests included). **Step 5:** `cargo build --release --example eval` still builds.

---

### Task 4: Frontend plugin support

**Files:**
- Create: `app/src/plugins.ts`, `app/src/plugins.test.ts`
- Modify: `app/src/main.ts`, `app/src/api.ts`, `app/src/status-bar.ts`; delete `app/src/voice.ts`, `app/src/voice.test.ts` (keep the spacing rule as `insertSpacing` in `plugins.ts` with its tests)

**Interfaces:**
- Consumes: Task 2 commands/events.
- Produces:
  - `export function shortcutCode(key: string): string | undefined` — `"Shift+M"` → `"⇧KeyM"`, `"M"` → `"KeyM"`, `"Shift+1"` → `"⇧Digit1"`, `"Alt+M"` → `"⌥KeyM"`, invalid → undefined. Core keydown builds the same code (prefix `⌥` when Alt held).
  - `export function bindShortcuts(plugins, coreCodes: Set<string>): { bindings: Map<string, { id, command }>, conflicts: string[] }`
  - `export function insertSpacing(text: string, previousEndsWithText: boolean): string` (the old `dictationText`)
  - `StatusBar.render(tab, pluginTexts: string[])`.

- [ ] **Step 1: Failing tests**

```ts
test("shortcut codes", ...)                       // the four mappings above + "Ctrl+M" → undefined
test("conflicting_shortcuts_core_wins", ...)      // plugin key "Shift+T" with core "⇧KeyT" → not bound, conflict listed
test("conflicting_shortcuts_first_plugin_wins", ...) // two plugins on "Shift+M" → first bound, second in conflicts
test("insert spacing", ...)                       // old dictationText cases
```

- [ ] **Step 2:** `pnpm test` — failures. **Step 3:** Implement: load `plugins_list` at startup (errors and conflicts shown once in the status bar); keydown checks plugin bindings after core shortcuts → `plugin_command`; `blur`/`focus` → `plugin_focus`; `plugin-message` status → per-plugin text, `insertText` → active terminal with spacing; `plugin-exit` with `sentStatus=false` and non-zero code → `"<name> exited"`. **Step 4:** `pnpm test`, `npx tsc --noEmit` — pass.

---

### Task 5: Packaging and docs

**Files:**
- Create: `app/scripts/build-plugins.sh` (for each `plugins/*/plugin.json`: if `Cargo.toml` exists build release; copy `plugin.json` and the `command` binary into `app/src-tauri/plugins-dist/<id>/`), `docs/plugins.md`
- Modify: `app/src-tauri/tauri.conf.json` (remove `externalBin`; `bundle.resources: { "plugins-dist/": "plugins/" }`; `beforeDevCommand`/`beforeBuildCommand` call `build-plugins.sh`), `.gitignore` (`app/src-tauri/plugins-dist/`), delete `app/scripts/build-voice.sh`, `app/src-tauri/Info.plist` stays

- [ ] **Step 1:** `docs/plugins.md`: what a plugin is, folder layout, manifest reference, protocol reference with examples, capabilities, lifecycle and exit rules, enabling via config, how to add a plugin to the repo (folder under `plugins/`, README, build via `Cargo.toml` or a prebuilt executable), contributions licensed under the repo LICENSE.
- [ ] **Step 2:** `cd app && pnpm tauri build` — expect `kTerm.app/Contents/Resources/plugins/voice/{plugin.json,kterm-voice}` and no `Contents/MacOS/kterm-voice`.
- [ ] **Step 3:** All suites: `cd app && pnpm test`, `cd src-tauri && cargo test`, `cd ../../plugins/voice && cargo test` — all pass.

---

### Task 6: Manual acceptance with the user

- [ ] **Step 1:** Without config: `⌘⇧M` does nothing; no plugin process (`pgrep kterm-voice` empty).
- [ ] **Step 2:** Write `~/.config/kterm/config.json` enabling voice, reinstall (`pnpm install:app`), restart. Then repeat the voice checks from the voice plan: toggle on (mic prompt, loading → listening), dictate mixed speech, no Enter, spacing between utterances, blur → paused and mic off, focus → listening, dictate while diff is open, toggle off → process gone.
- [ ] **Step 3:** Break it on purpose: rename the model file → toggle shows `⚠ …`, terminals fine; restore it.
