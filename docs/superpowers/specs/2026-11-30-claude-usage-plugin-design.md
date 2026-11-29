# Claude Code Usage Plugin Design

## Intent

The user runs about ten Claude Code sessions at once, one per terminal tab. Today a Claude Code statusline plugin (claude-hud) shows usage inside Claude's own UI. The user wants this at the terminal level instead: a kTerm plugin shows, in each terminal's status bar, how full that session's context is, plus the account's 5-hour and weekly usage — three percentages, colour-coded.

The real goal is kTerm's plugin architecture, not one plugin. kTerm is open source: the design must hold for strangers' machines (agent not installed, not configured), for other coding agents and harnesses, and must make plugin setup discoverable. Each step also improves the plugin develop / install / use flow in `docs/plugins.md`.

The plugin system is the main deliverable. kTerm core must stay tool-agnostic: it must not know about Claude. The mechanism added here must let more plugins fed by Claude Code (or Codex, or any program running in a terminal) be added later without changing core or re-configuring Claude.

## Where the numbers come from

Claude Code runs its configured statusline command on every refresh and pipes it JSON (this is what claude-hud reads; nothing is computed from transcripts):

| Shown | JSON field |
|---|---|
| Session context | `context_window.used_percentage` (fallback: `context_window.current_usage` / `context_window.context_window_size`) |
| 5-hour usage | `rate_limits.five_hour.used_percentage`, `rate_limits.five_hour.resets_at` (epoch seconds) |
| Weekly usage | `rate_limits.seven_day.used_percentage`, `rate_limits.seven_day.resets_at` |

The 5-hour and weekly values exist only in this feed (not in `~/.claude/projects/*.jsonl`) and are account-wide: every terminal sees the same numbers.

## Goals

### Core (tool-agnostic)

1. **Terminal → plugin events, by topic.**
   - Every shell kTerm spawns gets `KTERM_TERMINAL_ID` (the tab id) and `KTERM_SEND` (an absolute command that sends an event to the running kTerm instance).
   - `$KTERM_SEND <topic>` reads JSON from stdin and delivers it to every enabled plugin whose manifest lists `<topic>` in a new `"events"` array, starting the plugin first if it is not running. It prints nothing, always exits 0 quickly, and does nothing outside kTerm.
   - Topics are free-form dotted names owned by plugin authors (`claude.statusline`, `claude.sessionEnd`, later e.g. `codex.turnComplete`). One Claude registration feeds any number of plugins.
2. **Protocol additions** (unknown fields stay ignored, so existing plugins keep working):
   - kTerm → plugin: `{"type":"event","topic":"claude.statusline","terminal":7,"data":{…}}` (`data` is the stdin JSON; invalid JSON is dropped) and `{"type":"terminalClosed","terminal":7}` to running plugins.
   - plugin → kTerm: `status` may carry `"terminal":7` (shown only while that terminal is active) and, instead of `text`, `"items":[{"label":"ctx","percent":38,"level":"ok","hint":"1h12m"}]`. `level` is `ok`, `info`, `accent`, `warn` or `critical`. Each plugin has one global status and one status per terminal; sending empty `items`/`text` clears it.
3. **Status bar rendering** (style B, chosen by the user from mockups): existing path / branch / pin on the left; on the right the active terminal's per-terminal items, a thin separator, then global items. Each item is a small ring filled to `percent`, an uppercase muted label, the number in the level colour, and a muted hint. Colours: `ok` teal, `info` soft blue, `warn` amber, `critical` rose (exact values from the mockup: `#5fb3a1`, `#7aa2f7`, `#d7a65f`, `#e06c75`). Plain `text` statuses render as today. When space runs out, the path on the left is ellipsised first, then item hints are dropped, then items collapse from the end into `…` with the full text as a tooltip, so account-wide values stay visible as long as possible.
4. **Startup plugins.** A manifest may set `"startup": true`: when enabled, kTerm starts it at launch and sends `{"type":"startup"}`. It may exit right after (e.g. after a check), using no memory afterwards.
5. **Notices.** Plugin → kTerm `{"type":"notice","text":"…"}` (needs a `notice` capability) shows a temporary message in the status bar, like startup notices (10 s).
6. **Global items grouped by plugin.** When more than one plugin has global items, each group is prefixed with the plugin's short manifest `label` (optional field, falls back to `name`), e.g. `Claude 5H 78% 7D 21% │ Codex 5H 40%`. With one plugin, no prefix.
7. **Plugin commands from a terminal.** `$KTERM_SEND <topic>` with an interactive terminal as stdin sends `{}` instead of waiting for input. By convention a plugin's own commands are topics `<pluginId>.<command>` (e.g. `claude-usage.setup`), so users can run plugin actions from any kTerm terminal without PATH changes.
8. **Docs.** `docs/plugins.md` reorganised into *Using plugins* (enable, shortcuts, setup prompts), *Installing plugins* (bundled vs personal folder, overriding) and *Writing plugins* (manifest, protocol, events, agent-integration conventions, testing, contributing).

### Agent-integration plugins (convention, documented in `docs/plugins.md`)

One plugin per agent (Claude Code, Codex, …), all on the same core pieces. A single multi-agent plugin was rejected: agents expose very different data (some no hooks or limits at all), it would grow with every agent, and users of one agent would carry all of them.

- Agent data arrives on topics `<agent>.<event>` from the agent's own hook / notify / statusline commands, registered as `"${KTERM_SEND:-true}" <topic>`.
- `"startup": true` check at launch:
  - agent not installed → one `notice` ("<name>: <agent> not found"), exit 0;
  - installed but not wired to kTerm → global `status` `⚠ <agent> not connected · run "$KTERM_SEND" <id>.setup`, keeps running;
  - wired → keeps running for events (exiting races with events that arrive meanwhile).
- `<id>.setup` edits the agent's config only when the user runs it: backs the original file up once, writes through symlinks, merges the entries, is idempotent, and when it would replace something (another status line) reports that via `notice` and requires `<id>.setup-replace`. Results are reported with `notice`.

### Plugin `claude-usage` (`plugins/claude-usage`, Rust, bundled, disabled by default)

- Manifest: `"label": "Claude"`, `"startup": true`, `"events": ["claude.statusline", "claude.sessionEnd", "claude-usage.setup", "claude-usage.setup-replace"]`, `"capabilities": ["status", "notice"]`, no shortcuts.
- Startup check per the convention: installed = `~/.claude` exists (PATH is unreliable for a GUI-launched app); wired = `~/.claude/settings.json` `statusLine.command` contains `claude.statusline` and `KTERM_SEND`.
- `claude-usage.setup` writes the `statusLine` and appends the `SessionEnd` hook below (backup `settings.json.kterm-backup`); refuses to replace a different `statusLine` unless `claude-usage.setup-replace`. Clears the "not connected" status on success.
- On `claude.statusline`: per-terminal status `[ctx]`; global status `[5h, 7d]` with the time until reset as the hint (`1h12m`, `3d`). Missing fields are simply not shown.
- Levels (claude-hud defaults): ctx `ok` < 70 ≤ `warn` < 85 ≤ `critical`; 5h `info` / 7d `accent` < 75 ≤ `warn` < 90 ≤ `critical` (the three items have distinct normal colours: teal, blue, purple `#bb9af7`).
- Refreshes the global hints once a minute while it has data; drops a window whose reset time has passed.
- On `claude.sessionEnd` or `terminalClosed`: clears that terminal's status.
- README with the one-time Claude setup (`~/.claude/settings.json`):

  ```json
  {
    "statusLine": { "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.statusline" },
    "hooks": { "SessionEnd": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.sessionEnd" }] }] }
  }
  ```

## Validation: a second Claude plugin (design only, not built)

`claude-attention` — mark a tab when its Claude session is waiting for input (the problem in anthropics/claude-code#36885; cmux and cboone's Notify solve it with hooks):
- Claude `Notification` and `Stop` hooks call `$KTERM_SEND claude.notification` / `claude.stop`; the same `UserPromptSubmit` hook clears it.
- The plugin subscribes to those topics and would send a future `{"type":"badge","terminal":7,"state":"attention"}` message.
- Needs no core change beyond a `badge` message and capability, which is added when that plugin is built. It reuses the event channel, topics, terminal ids and `terminalClosed` from this design — that is the validation.

## Non-goals

- Building `claude-attention` or the `badge` message.
- Plugins for other agents (recorded in `docs/TODO.md`).
- A plugin manager UI or installing plugins from the network.
- Cost or cumulative token totals; reading transcripts.
- Showing anything in Claude's own status line (the command prints nothing).
- Windows support for the event channel (CI must still compile; `KTERM_SEND` may be unset there).
- Hot reload of manifests or config.
- Claude started inside tmux, screen or ssh: terminal identity comes from the inherited `KTERM_TERMINAL_ID`, which a multiplexer freezes at its first start. Not supported for now (the user runs one Claude per tab directly).

## Anti-goals

- Anything Claude-specific in core (names, paths, JSON fields).
- Touching the user's Anthropic credentials or any undocumented API.
- A running plugin or event ever slowing a terminal: event delivery is bounded and lossy like the existing plugin queue.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | Claude's statusline command forwards its JSON to kTerm via `KTERM_SEND`; topic-based broadcast to subscribing plugins | Exact numbers, all three values; one-line Claude setup that replaces claude-hud's statusline |
| B | Passive: plugin reads Claude transcripts, matched to terminals by cwd | No Claude setup, but only context usage; no 5h/weekly |
| C | Read Claude's OAuth token from the Keychain and call the usage API | Rejected: touches credentials, undocumented API |

Within A, events are broadcast by topic rather than addressed to a plugin, because Claude allows only one statusline command: addressing one plugin would make every new Claude plugin fight over it and require re-configuring Claude.

## Decided by the user

- Terminal-level plugin, not a Claude plugin; three percentages with colours (session, 5-hour, weekly).
- Approach A; per-terminal context in each terminal's status bar, account-wide values in a fixed place.
- Design the plugin system for further Claude plugins; validate with a popular one.
- Topic broadcast; no limit on plugin count.
- Status bar style B (small rings).
- No tmux/screen/ssh in between: identity via environment variable is enough.
- Setup must be discoverable on other people's machines: B (startup self-check + prompt) + C (one-command setup); handle agent not installed and other agents; design from the plugin-architecture angle and keep improving the develop / install / use flow.

## Builder calls (Claude; user may revisit)

- `claude-attention` validated on paper only; `badge` not built.
- Claude's own status line stays empty.
- `claude.sessionEnd` hook clears a terminal's context when Claude exits.
- Thresholds copied from claude-hud.
- Narrow windows: path ellipsised first, hints next, items last (account-wide values stay visible longest).
- Startup check; the plugin then stays running (unless Claude Code is not installed), since exiting races with incoming events.
- Transient `notice` for "not installed" (no permanent ⚠); permanent status only for "installed but not connected".
- Setup triggered as an event (`"$KTERM_SEND" claude-usage.setup`) rather than adding a CLI to PATH; replacing another status line needs an explicit second command.
- Installed check via `~/.claude`, not PATH.
- Global groups get a short manifest `label`.

## Left to the builder

- IPC transport behind `KTERM_SEND` (e.g. a Unix socket in the platform layer). `KTERM_SEND` is a single path (registered quoted, as it may contain spaces), so it points at a small separate binary rather than "app binary + subcommand".
- Exact status bar layout values, ring size, tooltip mechanics.
- Hint formatting details.
