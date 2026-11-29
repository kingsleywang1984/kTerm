# Platform Abstraction Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Isolate macOS-specific code behind `platform.rs` and a data-driven shortcut table so Linux/Windows ports are fill-ins, proven by Linux/Windows CI, with no behavior change on macOS.

**Spec:** `docs/superpowers/specs/2026-11-29-platform-abstraction-design.md`

## Global Constraints

- No behavior change on macOS (shortcuts, paths, shell, menu, voice).
- `#[cfg]` for platforms only in `app/src-tauri/src/platform.rs`, tests, and the voice plugin.
- No commits until the user approves. No explanatory comments. No redundant tests.

## Review Focus

1. macOS shortcuts behave exactly as before, including plugin `⌘⇧M` and reserved menu keys.
2. Plain typing (including `Ctrl+C`, `Alt+letter`) still reaches the terminal on all platforms.
3. A plugin key without `Mod`, or plain `Mod+<key>` on Linux/Windows, is rejected with a notice.
4. Voice model path on macOS unchanged (no re-download).
5. Plugins start on Windows when the manifest `command` has no extension.

---

### Task 1: `platform.rs` in the core

**Files:** create `app/src-tauri/src/platform.rs`; modify `lib.rs`, `pty.rs`, `plugins.rs`.

**Interfaces:**
- `pub fn process_cwd(pid: i32) -> Option<PathBuf>` (macOS proc_pidinfo, Linux `/proc/<pid>/cwd`, else None)
- `pub fn default_shell() -> String` (`$SHELL` / `COMSPEC`, fallback `/bin/zsh` macOS, `/bin/sh` Unix, `cmd.exe` Windows)
- `pub fn config_dir(home: &Path) -> PathBuf`, `pub fn data_dir(home: &Path) -> PathBuf`
- `pub fn executable(dir: &Path, command: &str) -> PathBuf` (adds `.exe` on Windows when no extension)
- `pub fn app_menu(app) -> tauri::Result<Menu>` on macOS only; builder attaches it only on macOS
- `pty.rs` `foreground_cwd` uses `process_group_leader` on Unix, `None` elsewhere, then `platform::process_cwd`
- Host sets `KTERM_DATA_DIR = data_dir(home)` for plugins; `discover` search uses `data_dir(home)/plugins`

- [ ] Tests (fail first): `executable_adds_exe_only_on_windows` (pure helper taking a `windows: bool`), `data_and_config_dirs_on_macos` (`#[cfg(target_os="macos")]`: `~/Library/Application Support/kterm`, `~/.config/kterm`), existing cwd test adjusted (`/private/tmp` on macOS, `/tmp` on Linux) and gated `#[cfg(unix)]`, plugin script tests gated `#[cfg(unix)]`, new `plugin_receives_data_dir` (script echoes `$KTERM_DATA_DIR`).
- [ ] Implement; `cargo test` green.

### Task 2: Shortcut table and key syntax (frontend)

**Files:** create `app/src/shortcuts.ts`, `app/src/shortcuts.test.ts`; modify `main.ts`, `plugins.ts`, `plugins.test.ts`, `plugins/voice/plugin.json`.

**Interfaces:**
- `type Platform = "mac" | "other"`; `detectPlatform(): Platform` (user agent contains "Mac")
- `parseKey(key: string, platform): string | undefined` → canonical code `Cmd+Ctrl+Alt+Shift+<code>` subset, e.g. `"Cmd+Shift+KeyM"`; `eventCode(e: KeyboardEvent): string` produces the same form
- `CORE_ACTIONS: { id, label, mac, other }[]` (table in the spec) and `coreBindings(platform): Map<code, actionId>`
- `RESERVED: Record<Platform, string[]>`
- `validPluginKey(key, platform): boolean` (contains `Mod`; no explicit `Cmd`/`Ctrl`; on `other` also `Shift` or `Alt`)
- `bindShortcuts(plugins, platform, taken: Set<string>)` uses the above

- [ ] Tests (fail first): mac parsing (`Mod+Shift+M` → `Cmd+Shift+KeyM`, `Cmd+[`, `Mod+/`), other parsing (`Mod+Shift+M` → `Ctrl+Shift+KeyM`, `Ctrl+PageUp`), event code from a synthetic KeyboardEvent, core mac bindings equal today's keys, plugin key rules (no `Mod` rejected; `Mod+R` rejected on other, accepted on mac; `Cmd+M` rejected), conflicts with core/reserved/earlier plugin.
- [ ] Replace the keydown `if` chain with `actions[id]()` lookup; unmatched keys pass through. `pnpm test`, `tsc` green.

### Task 3: Voice plugin portability

**Files:** `plugins/voice/Cargo.toml`, `src/main.rs`, `src/model.rs`, `README.md`.
- [ ] `whisper-rs` with `metal` only for `cfg(target_os="macos")`; plain elsewhere. `libc::_exit` on Unix, `std::process::exit` on Windows. Models dir `$KTERM_DATA_DIR/models`, fallback per platform (macOS path unchanged). Test: `models_dir_uses_kterm_data_dir`. `cargo test` green.

### Task 4: Portable plugin build + docs

**Files:** create `app/scripts/build-plugins.mjs`; delete `build-plugins.sh`; modify `tauri.conf.json` hooks, `docs/plugins.md` (key syntax, platform rules, `KTERM_DATA_DIR`, `.exe`), `README.md` (macOS-only support note, shortcut table unchanged).
- [ ] `node app/scripts/build-plugins.mjs` produces `plugins-dist/voice/{plugin.json,kterm-voice}`; `pnpm tauri build` produces the same bundle as before.

### Task 5: CI

**Files:** create `.github/workflows/ci.yml` (Linux + Windows jobs per spec).
- [ ] Validate YAML locally; local cross-check `cargo check --target x86_64-pc-windows-msvc` for the core if the toolchain allows. Real CI runs only after the user approves a push.

### Task 6: macOS regression check
- [ ] Full suites; build app; launch with clean env; voice CLI toggle test (exit 0); shortcuts manual list for the user.
