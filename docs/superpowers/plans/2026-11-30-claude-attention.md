# Claude Attention and Agent Bridge Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Per-terminal attention badges for Claude sessions, built on a generic `badge` capability, plugin `requires`, and a `claude` bridge plugin that owns all Claude hooks.

**Spec:** `docs/superpowers/specs/2026-11-30-claude-attention-design.md`

## Global Constraints

- Core stays tool-agnostic (no "claude" under `app/`).
- Each Claude hook is registered once, by the bridge only; existing `claude-usage` setups keep working.
- No commits until the user approves. No explanatory comments. No redundant tests.

## Review Focus

1. A permission request seen but not answered keeps its amber dot after switching away; a `done` dot clears when the tab is viewed.
2. A tab that finishes while the kTerm window is in the background gets a dot.
3. Badges vanish when their terminal closes or their plugin is disabled.
4. Enabling `claude-attention` enables `claude`; disabling `claude` is refused while dependents are enabled.
5. A user keeping their own status line gets hooks (and badges) without losing it.

---

### Task 1: Core `badge` capability and `requires`

**Files:** `app/src-tauri/src/plugins.rs`, `lib.rs`.

**Interfaces:**
- `CAPABILITIES` adds `"badge"`; `Manifest.requires: Vec<String>` (`#[serde(default)]`).
- `fn requirements(found, id) -> Vec<String>` (transitive, enabled-or-not) and `fn dependents(found, id) -> Vec<String>` (enabled plugins requiring `id`); `set_plugin` enable writes every requirement too (message `Enabled X (and Y).`); disable refuses with `kterm: <dependents> require <id>; disable them first.`
- `Snapshot::load` adds `"<id>: requires <dep>"` errors for enabled plugins whose requirement is not enabled/found.
- `plugins_table` appends `(requires a, b)` to the description.

- [ ] Tests (fail first): `badge_needs_its_capability` (allowed()); `requirements_and_dependents` (pure, over `Found`); `missing_requirement_is_reported` (Snapshot errors); table shows requirements.

### Task 2: Frontend badges

**Files:** `app/src/badges.ts` (+ test), `main.ts`, `tab-bar.ts`, `sidebar.ts`, `styles.css`, `api.ts`.

**Interfaces:**
- `type BadgeState = "done" | "waiting"`; `class Badges { set(plugin, terminal, state|null); viewed(terminal); forgetTerminal(terminal); forgetPlugin(plugin); of(terminal): BadgeState|undefined; ofWorkspace(terminals): BadgeState|undefined }` — `waiting` beats `done`; `viewed` drops `done` only.
- `main.ts`: `badge` messages (from plugins with the capability) → `Badges.set`; looked-at terminal = active tab while `document.hasFocus()`; on render/activate and window focus → `viewed(visibleId)`; hidden for the looked-at terminal; drop on tab close, plugin exit, and plugins no longer enabled after reload.
- `TabBar.render` / `Sidebar.render` draw a `.badge.done|.waiting` dot (blue `#4fc1ff`, amber `#d7a65f`).

- [ ] Tests (fail first, `badges.test.ts`): precedence, `viewed` keeps `waiting`, workspace aggregate, forget by terminal/plugin.

### Task 3: `claude` bridge plugin; `claude-usage` slimmed

**Files:** create `plugins/claude/{plugin.json,Cargo.toml,README.md,src/main.rs,src/setup.rs}` (setup moved from `claude-usage`); modify `plugins/claude-usage/{plugin.json,src/main.rs,README.md,Cargo.toml}` (remove setup/startup), workflows.

**Interfaces:**
- `setup.rs`: `HOOKS: [(event, topic)]` for SessionStart/SessionEnd/Stop/Notification/UserPromptSubmit; `State { NotInstalled, NotConnected, OtherStatusLine, Connected }` (hooks missing → NotConnected; hooks present + foreign status line → OtherStatusLine); `merge(settings, replace)` always adds missing hooks, sets the status line only when absent or `replace`, never errors on a foreign status line (returns a note instead).
- `main.rs`: startup → state; `NotConnected` → status prompt; `OtherStatusLine` → nothing at startup (the plugin cannot know whether `claude-usage` is enabled); `claude.setup` keeping a foreign status line says so in its notice ("kept your status line; usage needs `claude.setup-replace`"); `claude.setup[-replace]` clears the prompt on success.
- Manifest `claude`: `startup`, `events: ["claude.setup","claude.setup-replace"]`, `capabilities: ["status","notice"]`. `claude-usage`: `requires: ["claude"]`, events statusline/sessionEnd only, capabilities `["status"]`.

- [ ] Tests (fail first): moved setup tests adapted (hooks added with a foreign status line kept; idempotent; old two-entry config completed; state for each case).

### Task 4: `claude-attention` plugin

**Files:** create `plugins/claude-attention/{plugin.json,Cargo.toml,README.md,src/main.rs}`, workflow.

**Interfaces:** `fn badge_for(topic, data) -> Option<Option<&'static str>>` (stop → done; notification → waiting if permission else done; userPromptSubmit/sessionEnd → clear); permission detection: `notification_type == "permission_prompt"` or message contains "permission".

- [ ] Tests (fail first): `badge_for` cases.

### Task 5: Docs and end-to-end

- [ ] `docs/plugins.md` (badge, requires, bridge pattern), README plugin table, TODO; full suites; build; user: enable attention, `claude.setup`, run two Claude tabs, check dots/colours/clearing.
