# Session Restore Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** After a restart kTerm recreates the workspaces and tabs that held agent sessions and resumes each session automatically; plain shells are not restored.

**Architecture:** Bridge plugins report a per-terminal resume command (new `resume` capability, executables allow-listed in the manifest). The frontend keeps the resume map and the layout and pushes a snapshot to the backend, which writes `session.json` (debounced, atomic) and freezes it once quitting starts. At launch the backend returns the validated saved session in `startup_config`; the frontend rebuilds those tabs and types each resume command into a fresh shell.

**Tech Stack:** Rust (Tauri backend, `claude` bridge), TypeScript (vitest).

**Spec:** `docs/superpowers/specs/2026-12-03-session-restore-design.md`

**Prerequisite:** start only after `feature/manager-agent` and `feature/repo-awareness` are merged to `main`; rebase this branch onto that `main` first (the plugin protocol, `startup_config`, `pty_spawn` cwd and `main.ts` wiring it extends come from those branches).

## Global Constraints

- Core stays agent-agnostic (no "claude" under `app/` except tests' sample data).
- `resume` message: `{type:"resume", terminal, cwd, command, label}`; `command: null` clears. `cwd` absolute existing dir; `command` non-empty string array; `command[0]` must be in the reporting plugin's manifest `resume` list — checked when received and again before running at launch.
- Saved file `KTERM_DATA_DIR/session.json`, `{"version":1,"workspaces":[{"name","tabs":[{"plugin","cwd","command","title"}]}]}`; written debounced (500 ms) via temp file + rename; never written after quitting starts.
- Config `"restoreSessions": false` disables saving and restoring (default on).
- Resume info keyed by (plugin, terminal); a clear removes only that plugin's entry; the most recent report wins at restore.
- No commits until the user approves. No explanatory comments. No redundant tests.

## Review Focus

1. Quit with several Claude tabs → `session.json` still lists them after kTerm exits (shutdown-caused clears, plugin exits and pty kills do not empty it).
2. Launch, then quit or crash within a second → the same sessions are restored again (restored entries persist until re-reported or closed by the user).
3. A resume message whose `command[0]` is not in the plugin's manifest list, or a tampered `session.json` with such a command → never typed into a shell.
4. A saved `cwd` that no longer exists or a plugin no longer enabled → that tab is skipped; a workspace left empty is not created; nothing left → normal empty start.
5. Arguments with spaces/quotes in the resume command → typed correctly quoted in zsh, bash and fish.

---

### Task 1: Backend — capability, file, freeze, startup

**Files:** `app/src-tauri/src/plugins.rs`, `app/src-tauri/src/lib.rs`, create `app/src-tauri/src/session.rs`.

**Interfaces:**
- `Manifest.resume: Vec<String>` (serde default); `CAPABILITIES` adds `"resume"`; `allowed()` passes a `resume` line only if the plugin has the capability and (`command` is null or `command[0]` ∈ `manifest.resume`).
- `Config.restore_sessions: bool` (`restoreSessions`, default true).
- `session.rs`: `struct SavedSession { version: u32, workspaces: Vec<SavedWorkspace> }`, `SavedWorkspace { name: Option<String>, tabs: Vec<SavedTab> }`, `SavedTab { plugin: String, cwd: PathBuf, command: Vec<String>, title: Option<String> }`; `struct SessionStore { path, frozen: AtomicBool, pending: Mutex<Option<SavedSession>>, … }` with `save(snapshot)` (debounced 500 ms, atomic write, no-op when frozen or restore disabled), `freeze()`, `load(found: &[Found]) -> Option<SavedSession>` (drops tabs whose plugin is not active, whose `command[0]` is not in that plugin's manifest `resume`, or whose cwd is not an existing dir; drops empty workspaces; `None` when empty or disabled).
- Tauri command `save_session(snapshot: SavedSession)`; `startup_config` adds `session: Option<SavedSession>`; `RunEvent::ExitRequested` (and `Exit`) call `freeze()` before plugin shutdown.

- [ ] **Step 1: Failing tests:** `resume_needs_capability_and_allowed_executable` (plugins.rs); `save_is_atomic_and_debounced_and_frozen_after_quit`; `load_drops_disabled_plugins_disallowed_commands_and_missing_dirs` (session.rs, temp dirs).
- [ ] **Step 2:** `cargo test --manifest-path app/src-tauri/Cargo.toml` → fail. **Step 3:** implement. **Step 4:** green.

### Task 2: Frontend — resume map, snapshots, restore

**Files:** create `app/src/session.ts`, `app/src/session.test.ts`; modify `app/src/main.ts`, `app/src/api.ts`.

**Interfaces:**
- `session.ts`:
  - `class ResumeMap { report(plugin, terminal, info | null, now); forgetTerminal(t); forgetPlugin(p); restored(terminal, tab: SavedTab); latest(terminal): (SavedTab & { at }) | undefined }` — per (plugin, terminal); restored entries count as reports until replaced.
  - `snapshot(workspaces: {name?: string; tabs: {id: number; title: string}[]}[], map: ResumeMap): SavedSession` — only tabs with an entry, workspace order and names kept, empty workspaces dropped.
  - `quote(arg: string): string` (POSIX single-quote escaping) and `commandLine(command: string[]): string`.
- `main.ts`: `resume` messages → `ResumeMap.report` (frontend trusts the backend's `allowed()` check); push `saveSession(snapshot(...))` after any change to the map, workspace order/name, or tab order/close; user closing a tab/workspace → `forgetTerminal`; plugin exit/disable → `forgetPlugin` (backend freezes on quit, so shutdown exits change nothing on disk).
- Launch: if `startup_config.session` is present and has workspaces, create each workspace (with its name) and tab (title), spawn the shell with `cwd`, and on the shell's first output write `commandLine(command) + "\r"`; mark each with `ResumeMap.restored`; otherwise start as today.

- [ ] **Step 1: Failing tests** (`session.test.ts`): `snapshot_keeps_only_resumable_tabs_in_order_with_names`; `clear_removes_only_that_plugins_entry_and_latest_wins`; `restored_entries_persist_until_replaced_or_forgotten`; `quote_handles_spaces_quotes_and_empty_args`.
- [ ] **Step 2:** `pnpm --dir app test` → fail. **Step 3:** implement. **Step 4:** `pnpm --dir app test`, `tsc`, `cargo test` green.

### Task 3: `claude` bridge — SessionStart and resume

**Files:** `plugins/claude/src/setup.rs`, `plugins/claude/src/main.rs`, `plugins/claude/plugin.json`, `plugins/claude/README.md`.

**Interfaces:**
- `HOOKS` adds `("SessionStart", "claude.sessionStart", true)`; an existing setup without it reads as `NotConnected`, so the status asks the user to run `kterm claude setup` once (setup adds only missing hooks, as today).
- `plugin.json`: capability `resume`, `"resume": ["claude"]`, events add `claude.sessionStart`.
- `main.rs`: on `claude.sessionStart` with `session_id` and absolute `cwd` → emit `{"type":"resume","terminal":t,"cwd":cwd,"command":["claude","--resume",session_id],"label":"Claude"}`; on `claude.sessionEnd` → `{"type":"resume","terminal":t,"command":null}`.
- Pure `fn resume_for(topic, data) -> Option<Value>` tested.

- [ ] **Step 1: Failing tests:** `session_start_reports_resume_and_session_end_clears` (incl. missing/relative cwd → None); setup test: a config lacking SessionStart is NotConnected and setup adds exactly that hook.
- [ ] **Step 2:** `cargo test --manifest-path plugins/claude/Cargo.toml` → fail. **Step 3:** implement. **Step 4:** green.

### Task 4: Docs and end-to-end

**Files:** `docs/plugins.md` (`resume` capability and message, manifest `resume`, session file, `restoreSessions`), `README.md` (session restore paragraph), `docs/TODO.md` (bridges for other agents should report `resume`).

- [ ] Full suites (`cargo test` app + every plugin, `pnpm --dir app test`, `tsc`, `pnpm --dir app build`), `cargo tauri build`.
- [ ] End-to-end (user): run `kterm claude setup`, open Claude in two workspaces plus a plain shell tab, quit kTerm, relaunch → only the Claude tabs return, each in its directory with its conversation; `/exit` one, quit and relaunch → it is gone.
