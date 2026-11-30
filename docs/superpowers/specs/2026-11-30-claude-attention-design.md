# Claude Attention Plugin and Agent Bridge Design

## Intent

With about ten Claude Code sessions spread over workspaces and tabs, the user cannot see which ones have stopped and need them without clicking through every tab. Mark those tabs (and their workspaces) inside kTerm, with a different colour when Claude is blocked waiting for a permission.

Building it exposed a structural problem in the current agent-integration pattern: every Claude plugin runs its own setup and writes its own hooks into `~/.claude/settings.json`. Two plugins needing the same hook would register it twice, so Claude fires it twice and, because kTerm broadcasts topics, every subscriber receives every event twice. Connecting an agent to kTerm must happen once; plugins should only subscribe to topics. This design fixes that with one **bridge plugin per agent**.

## Goals

### Core (tool-agnostic)

1. **Badges.** New plugin → kTerm message `{"type":"badge","terminal":7,"state":"done"|"waiting"|null}`, needing a new `badge` capability. Each plugin holds at most one badge per terminal; `null` clears it.
   - A badge appears as a small coloured dot on the terminal's tab and on its workspace in the sidebar (the workspace shows the most urgent badge of its tabs: `waiting` over `done`). Colours: `done` blue (`#4fc1ff`), `waiting` amber (`#d7a65f`).
   - Badges are stored per terminal and shown only for terminals you are not looking at. "Looking at" = the active tab of the active workspace while the kTerm window has focus (an open diff view or git panel still counts as looking).
   - When a terminal becomes looked-at (you switch to it, or the window regains focus on it), its `done` badges clear. `waiting` badges stay until the plugin clears them, so a permission request you glanced at but did not answer is still marked after you switch away.
   - Badges are dropped when their terminal closes or their plugin exits.
2. **Plugin requirements.** Manifest field `"requires": ["<id>", …]`.
   - `kterm plugins enable <id>` also enables what it requires (transitively) and says so.
   - `kterm plugins disable <id>` refuses while enabled plugins require it, naming them.
   - An enabled plugin whose requirement is not enabled or not found is reported in the status bar (it still loads).
   - `kterm plugins` shows requirements next to the description.

### Bridge plugin `claude` (`plugins/claude`, bundled, disabled by default)

- Owns everything about connecting Claude Code: the startup check (not installed → notice; not connected → status with the setup command; connected → nothing) and `"$KTERM_SEND" claude.setup` / `claude.setup-replace` — moved from `claude-usage` unchanged in behaviour (backup once, symlink-safe, private temp file, asks before replacing another status line).
- `setup` registers, once, the status line and these lifecycle hooks, each forwarding Claude's JSON to its own topic: `SessionEnd` → `claude.sessionEnd`, `Stop` → `claude.stop` (no payload), `Notification` → `claude.notification`, `UserPromptSubmit` → `claude.userPromptSubmit` (no payload), `PostToolUse` → `claude.postToolUse` without payload (`</dev/null`; added in review: clears an answered permission), status line → `claude.statusline`. `PreToolUse` is not registered.
- Hooks and status line are connected independently. Setup always adds the missing hooks; it sets the status line only if there is none (or with `setup-replace`). Configs written by the old `claude-usage` setup (status line + `SessionEnd`, same commands) are kept and completed.
- Startup check: hooks missing → status `⚠ Claude Code not connected · run "$KTERM_SEND" claude.setup`; hooks present but another status line in place → nothing at startup (the bridge cannot know whether `claude-usage` is enabled); `claude.setup` keeping a foreign status line says in its notice that usage needs `"$KTERM_SEND" claude.setup-replace`; otherwise nothing. So a user who keeps their own status line (e.g. claude-hud) still gets attention badges.

### `claude-usage` changes

- Drops its startup check and setup; manifest gets `"requires": ["claude"]`, loses `startup` and its setup topics. Behaviour otherwise unchanged.

### Plugin `claude-attention` (`plugins/claude-attention`, Rust, bundled, disabled by default)

- Manifest: `"requires": ["claude"]`, `"capabilities": ["badge"]`, `"events": ["claude.stop", "claude.notification", "claude.userPromptSubmit", "claude.sessionEnd"]`.
- `claude.stop` → badge `done`. `claude.notification` → `waiting` when it is a permission request, otherwise `done` (Claude idle, waiting for input). `claude.userPromptSubmit` / `claude.sessionEnd` → clear. `terminalClosed` → forget.
- README: what it shows; enable with `kterm plugins enable claude-attention` (enables `claude`), then `"$KTERM_SEND" claude.setup` once if not connected.

### Docs

- `docs/plugins.md`: `badge` message and capability, `requires`, and the agent-integration pattern rewritten around bridge plugins (one bridge per agent owns hooks and setup; feature plugins only subscribe and `require` the bridge).
- README plugin table: `claude` and `claude-attention`.

## Non-goals

- macOS notifications, Dock bouncing or sounds.
- Bridges for other agents (Codex etc.) — the pattern is documented, not built.
- Registering `PreToolUse`.

## Anti-goals

- A hook registered more than once in Claude's settings by kTerm plugins.
- Anything Claude-specific in core.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | One bridge plugin per agent owns hooks and setup; feature plugins subscribe and `require` it | Each Claude event reaches kTerm once and fans out to any number of plugins; one place to check and repair the connection |
| B | Each feature plugin registers the hooks it needs | Duplicate hooks → duplicate events; Claude's config edited by several plugins |
| C | A shared library that every feature plugin uses to write the full hook set | No duplicates if idempotent, but every plugin still edits Claude's config and shows its own "not connected" prompt |

## Decided by the user

- Mark only inside kTerm; a different colour for permission waits.
- Bridge-plugin approach so shared hooks are registered once.

## Builder calls (Claude; user may revisit)

- Badge states `done` / `waiting`, colours above; workspace shows the most urgent; badges clear when the terminal is viewed and are not shown for the visible terminal.
- `requires` auto-enables on enable and blocks disable; a missing requirement is a notice, not a load failure.
- Lifecycle hook set above; tool hooks excluded.
- The bridge keeps running after its startup check (exiting raced with incoming setup commands, which were then lost while reported as sent).
- Hooks and status line connect independently (keeping your own status line still gives badges; usage then asks for `setup-replace`).
- Badge visibility model: stored per terminal, hidden while looked-at (active tab + window focused), `done` clears on view, `waiting` stays until cleared by the plugin. Known gap: after approving a permission no hook fires until Claude stops, so an amber dot on a tab you left can outlive the request (tool hooks are not registered).

## Left to the builder

- How a permission request is recognised in the `Notification` payload (field or message text).
- Dot size and placement on tabs and sidebar rows.
