# Claude Usage Plugin Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let programs running in a kTerm terminal send topic events to plugins, let plugins show per-terminal percentage items in the status bar, and ship `claude-usage` on top of that.

**Architecture:** Each shell gets `KTERM_TERMINAL_ID`, `KTERM_SOCKET` and `KTERM_SEND`. `kterm-send <topic>` (a tiny std-only helper) writes `topic\tterminal\n` + stdin to kTerm's Unix socket; the core parses it and forwards `{"type":"event",…}` to every enabled plugin subscribing to the topic, starting it if needed. Plugins answer with `status` messages that may carry `terminal` and `items`; the frontend renders them as rings (style B).

**Tech Stack:** Rust (Tauri core, std-only helper, plugin with serde_json), TypeScript (vitest, jsdom).

**Spec:** `docs/superpowers/specs/2026-11-30-claude-usage-plugin-design.md`

## Global Constraints

- Core stays tool-agnostic: no "claude" string, path or JSON field anywhere under `app/`.
- Platform `#[cfg]`s only in `app/src-tauri/src/platform.rs`, tests, plugins and the helper crate.
- Event delivery is bounded and lossy (existing `MAX_PENDING_MESSAGES` queue, `try_send`); one socket message ≤ 1 MiB.
- Existing plugins and `text` statuses behave exactly as before.
- No commits until the user approves. No explanatory comments. No redundant tests.

## Review Focus

1. A plugin subscribing to a topic is started by its first event and receives that same event (not dropped while spawning).
2. Closing a tab sends `terminalClosed` and the frontend drops that terminal's statuses (no growth over weeks of uptime).
3. A plugin exiting clears its per-terminal statuses; a non-zero exit still shows "⚠ <name> exited".
4. Running `$KTERM_SEND` outside kTerm, with a dead socket, or with invalid JSON exits 0 silently and never blocks Claude's statusline.
5. Narrow window: path ellipsises first, hints disappear next, global items stay visible longest.

---

### Task 1: Core event channel

**Files:** modify `app/src-tauri/src/plugins.rs`, `platform.rs`, `lib.rs`.

**Interfaces:**
- `Manifest.events: Vec<String>` (`#[serde(default)]`); `load_manifest` rejects topics that are empty or contain chars outside `[A-Za-z0-9._-]` (`invalid event topic "<t>"`).
- `pub struct Event { pub topic: String, pub terminal: u32, pub data: serde_json::Value }`; `pub fn parse_event(bytes: &[u8]) -> Option<Event>` (header line `topic\tterminal`, rest JSON).
- `ToPlugin::Event { topic, terminal, data }` → `{"type":"event",…}`; `ToPlugin::TerminalClosed { terminal }` → `{"type":"terminalClosed",…}` (camelCase tag).
- `PluginHost::run` split: `fn ensure_running(&self, manifest, dir, on_line, on_exit) -> Result<(), String>` + `fn send(&self, id, message)`; `pub fn deliver(&self, manifest, dir, event: &Event, on_line, on_exit)`; `pub fn terminal_closed(&self, terminal: u32)` (to running plugins only).
- `platform::listen_events(path: &Path, on_message: impl Fn(Vec<u8>) + Send + 'static) -> bool` — Unix: bind `UnixListener` (remove stale file, mode 0600), accept thread, read each connection to EOF capped at 1 MiB; elsewhere returns `false`.
- `lib.rs`: socket path `std::env::temp_dir()/kterm-<pid>.sock`, started in `setup`, removed on `RunEvent::Exit`; `shell_command(lang, env: &[(&str, OsString)])` sets `KTERM_TERMINAL_ID`, `KTERM_SOCKET`, `KTERM_SEND` (from Task 2; skipped when unknown); one `fn plugin_callbacks(app, manifest) -> (on_line, on_exit)` used by `plugin_command` and event delivery; `pty_spawn`'s exit closure calls `terminal_closed(id)`.

- [ ] Tests (fail first): `manifest_events_parse_and_bad_topics_are_rejected`; `parse_event_reads_header_and_json` (also `None` for bad header / invalid JSON); `event_starts_subscribed_plugin_and_delivers_it` (script plugin appends stdin to a file; assert the event line arrives); `terminal_closed_reaches_running_plugins`; `#[cfg(unix)] event_socket_round_trip` in platform tests; extend `shell_command_*` test for the three env vars.
- [ ] Implement; `cargo test` and clippy green.

### Task 2: `kterm-send` helper and bundling

**Files:** create `app/kterm-send/{Cargo.toml,src/main.rs}`; modify `app/scripts/build-plugins.mjs`, `app/src-tauri/tauri.conf.json`, `lib.rs`, `.gitignore`.

**Interfaces:**
- `kterm-send <topic>`: reads `KTERM_SOCKET`, `KTERM_TERMINAL_ID`; reads stdin (≤ 1 MiB); `fn send(socket: &Path, topic: &str, terminal: &str, body: &[u8]) -> std::io::Result<()>` with a 500 ms write timeout; prints nothing; always exits 0. Non-Unix: `main` returns immediately.
- Build script builds it (`cargo build --release`) into `app/src-tauri/helpers-dist/kterm-send[.exe]`; `tauri.conf.json` resources add `"helpers-dist/": "helpers/"`; `KTERM_SEND = resource_dir/helpers/kterm-send` (via `platform::executable`).

- [ ] Test (fail first): `#[cfg(unix)] sends_header_and_body` (test `UnixListener`, assert bytes `topic\t7\n{…}`); missing socket → `Err` and `main` still exits 0 (assert via `send` only).
- [ ] `node scripts/build-plugins.mjs` produces `helpers-dist/kterm-send`; `pnpm tauri build --bundles app` contains `Contents/Resources/helpers/kterm-send`.

### Task 3: Per-terminal status items in the frontend

**Files:** modify `app/src/status-bar.ts`, `main.ts`, `plugins.ts`, `styles.css`; create `app/src/status-bar.test.ts`.

**Interfaces:**
- `type StatusItem = { label: string; percent?: number; level?: "ok" | "info" | "warn" | "critical"; hint?: string }`; `type PluginStatus = string | StatusItem[]`.
- `StatusBar.render(tab, notices: string[], local: PluginStatus[], global: PluginStatus[])`: tab parts, spacer, local, separator (only when both sides non-empty), global. Items render as `.item.<level>` with a `.ring` (`--p` = percent), `.label`, `.value` (`38%`), `.hint`. Bar `title` = plain text of everything.
- `main.ts`: `pluginStatus: Map<pluginId, PluginStatus>`; `terminalStatus: Map<tabId, Map<pluginId, PluginStatus>>`; `status` with `terminal` goes to `terminalStatus`; empty `text`/`items` deletes; render uses the active tab's map. On plugin exit: delete its per-terminal entries; global via `exitStatus` (items treated as no text). On tab exit/close: delete `terminalStatus` entry.
- CSS (values from the mockup): ring 11px conic-gradient masked; colours `ok #5fb3a1`, `info #7aa2f7`, `warn #d7a65f`, `critical #e06c75`; label 10px uppercase `#6f6f6f`; hint `#5d5d5d`; path span shrinks with ellipsis; `.hint` hidden by a container query under 720px.

- [ ] Tests (fail first, jsdom): `renders local items, separator, then global items`; `item shows ring percent, level class, value and hint`; `text statuses render as plain spans`.
- [ ] `pnpm test`, `tsc` green.

### Task 4: `claude-usage` plugin

**Files:** create `plugins/claude-usage/{plugin.json,Cargo.toml,README.md,src/main.rs,src/usage.rs}`.

**Interfaces:**
- Manifest: `id "claude-usage"`, `name "Claude usage"`, `command "kterm-claude-usage"`, `events ["claude.statusline","claude.sessionEnd"]`, `capabilities ["status"]`.
- `usage.rs`: `fn context_item(data: &Value) -> Option<Item>` (`used_percentage`, else `current_usage`/`context_window_size`); `fn limit_items(limits: &Limits, now: u64) -> Vec<Item>` (5h, 7d; skip missing or past `resets_at`); `fn context_level(p) / quota_level(p)` (ok<70≤warn<85≤critical; info<75≤warn<90≤critical); `fn until(reset: u64, now: u64) -> String` (`3d`, `1h12m`, `12m`).
- `main.rs`: stdin lines + 60 s ticker over one channel; `claude.statusline` → per-terminal `[ctx]` and global `[5h,7d]`; tick → re-send global; `claude.sessionEnd`/`terminalClosed` → per-terminal `items: []`; EOF → exit 0.
- README: what it shows, enabling, the `~/.claude/settings.json` snippet from the spec.

- [ ] Tests (fail first): level thresholds at 69/70/84/85 and 74/75/89/90; `until` formats; `context_item` native and fallback and missing; `limit_items` drops expired and missing windows.
- [ ] `cargo test` green; `node scripts/build-plugins.mjs` bundles it.

### Task 5: Docs, CI, TODO

**Files:** `docs/plugins.md` (manifest `events`, protocol `event`/`terminalClosed`, `status.terminal`/`items`, `KTERM_TERMINAL_ID`/`KTERM_SEND`, writing a plugin fed by a program in the terminal, multiplexer limitation), `README.md` (plugin list), `.github/workflows/core.yml` (test `app/kterm-send`), create `.github/workflows/plugin-claude-usage.yml` (copy of voice, path-filtered), `docs/TODO.md` (remove item 1; add "claude-attention plugin + `badge` message" as the next plugin idea).

- [ ] YAML parses locally.

### Task 6: End-to-end check

- [ ] Full suites; build app; launch with clean env; from this shell, `KTERM_SOCKET=<tmp>/kterm-<pid>.sock KTERM_TERMINAL_ID=<id> helpers/kterm-send claude.statusline < sample.json` with the plugin enabled; user confirms rings, colours, per-tab vs global, and that closing the tab clears it. User then wires the Claude settings snippet and confirms live numbers.

---

## Addendum (spec revised: setup discovery, other agents)

Task 6 (end-to-end) moves after Task 9.

### Task 7: Core startup plugins, notices, labels, terminal commands

**Files:** `app/src-tauri/src/plugins.rs`, `lib.rs`, `app/kterm-send/src/main.rs`, `app/src/api.ts`, `main.ts`, `status-bar.ts`, `status-bar.test.ts`.

**Interfaces:**
- `Manifest.startup: bool`, `Manifest.label: Option<String>` (both `#[serde(default)]`); `ToPlugin::Startup` → `{"type":"startup"}`; `PluginHost::start(manifest, dir, on_line, on_exit)` sends it; `lib.rs` setup starts every found plugin with `startup` after the event channel is up.
- `kterm-send`: stdin that is a terminal (`std::io::IsTerminal`) → body `{}`.
- Frontend: `notice` message (needs `status`) → `showNotices([text])`; `PluginManifest.label?`; `StatusBar.render(tab, notices, local, global: { name?: string; status: PluginStatus }[])` — when more than one global entry has items, each items group is preceded by a `.group` span with its name and groups are split by the separator.

- [ ] Tests (fail first): `startup_plugins_receive_startup_message` (host level); `undeclared_capability_is_dropped` extended for `notice` → needs `status`; status-bar `groups global items by plugin when more than one`; kterm-send unchanged test still green.

### Task 8: claude-usage startup check and setup

**Files:** `plugins/claude-usage/plugin.json`, `src/main.rs`, create `src/setup.rs`, `README.md`.

**Interfaces:**
- `enum State { NotInstalled, NotConnected, Connected }`; `fn state(claude_dir: &Path) -> State`.
- `fn merge(settings: Value, replace: bool) -> Result<Value, String>` (adds `statusLine` and appends the `SessionEnd` hook if absent; `Err` names the existing other status line when `!replace`); `fn setup(claude_dir: &Path, replace: bool) -> Result<String, String>` (backup `settings.json.kterm-backup`, write pretty JSON, message for the notice).
- `main.rs`: `startup` → by state: notice + exit / global status `⚠ Claude Code not connected · run $KTERM_SEND claude-usage.setup` / exit; `claude-usage.setup[-replace]` → setup → notice, clear status on success.

- [ ] Tests (fail first): `state` for missing dir / no settings / other statusLine / wired; `merge` into empty, keeps other keys and hooks, idempotent, refuses other statusLine unless replace.

### Task 9: Plugin docs reorganised; TODO

**Files:** `docs/plugins.md` (Using / Installing / Writing; agent-integration conventions; `startup`, `label`, `notice`, plugin commands), `docs/TODO.md` (plugins for other agents).
