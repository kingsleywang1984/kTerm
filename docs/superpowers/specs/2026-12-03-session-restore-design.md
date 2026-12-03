# Session Restore Design

## Intent

The user runs many coding-agent sessions (Claude Code today; Codex, Gemini and others later) across workspaces and tabs. Quitting or restarting kTerm loses all of them, and finding and resuming each session by hand is tedious. After a restart, kTerm should bring back every agent session where it was. Plain shells do not matter to the user and are not restored.

## Goals

1. When kTerm starts, it recreates the workspaces that held agent sessions, with only the tabs that held one, in their previous order and with the workspace names; in each such tab it starts the user's shell in the session's directory and runs the agent's resume command automatically.
2. Which terminals hold a resumable session, and how to resume it, is reported by the agent's bridge plugin; core stays agent-agnostic. The `claude` bridge reports `claude --resume <session id>` in the session's directory.
3. The saved state is kept up to date while kTerm runs (written when it changes), so a crash, a forced quit or a reboot restores the same as a normal quit.
4. Restoring can be turned off in `config.json` (on by default).
5. macOS and Linux only for now; on Windows nothing is saved or restored.

## Non-goals

- Restoring plain shells, terminal output (scrollback) or shell history.
- Continuing an agent turn that was running at quit: the conversation is restored, the user sends the next message.
- Restoring the agent's launch flags (e.g. a model or permission mode passed on the command line); the bridge's resume command is what runs.
- Bridges for agents other than Claude Code (each comes with its own bridge later).
- Restoring the git-panel pins, diff views, cards or manager conversation.

## Anti-goals

- Agent-specific logic in core.
- Restoring a session into a different directory than the one it ran in.
- Running a resume command that did not come from an enabled bridge plugin's report.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | Bridges report a resume command per terminal; core saves the layout of terminals that have one and replays it at launch | Agent-agnostic, exact session ids, one bridge change per agent |
| B | Core inspects each terminal's processes (e.g. a `claude` process) and guesses how to resume | No plugin work, but agent-specific knowledge in core and no reliable session id |
| C | Restore every tab, plain shells as empty shells in their directory | Same layout as before quitting, but the user only cares about agent sessions and it saves more state |

Restoring only agent tabs (A rather than C) is also simpler: plain terminals need no saved state at all.

## Decided by the user

- Only agent sessions are restored; plain-shell tabs are not recreated.
- Resume commands run automatically at launch.
- Support for other agents later, through the same mechanism.
- Developed on its own branch after the manager and repo-awareness branches are merged.

## Design

### Core

- New plugin → kTerm message, capability `resume`:
  `{"type":"resume","terminal":7,"cwd":"/abs/dir","command":["claude","--resume","<id>"]}`; `{"type":"resume","terminal":7,"command":null}` clears it. `cwd` must be an absolute existing directory; `command` a non-empty array of strings without control characters or backslashes (backslashes would be unsafe for fish), whose first element is a plain word (letters, digits, `._/+-`). One validation function in the backend checks this when a report arrives and again at launch. Core keeps the latest per terminal and drops it when the terminal closes; while the reporting plugin is disabled its entries are left out of the saved state; a plugin exit or restart keeps them, because the Claude bridge reports only on `SessionStart`.
- Saved state: `KTERM_DATA_DIR/session.json`, written (debounced, atomically) whenever the set of resumable terminals, their workspace or tab order, or a workspace name changes:
  `{"version":1,"workspaces":[{"name":"api","tabs":[{"plugin":"claude","cwd":"…","command":[…],"title":"…"}]}]}` — only workspaces with at least one resumable tab, tabs in their order; `title` is the user's own tab name (null when the tab was not renamed), never a program-set title.
- At launch (after plugins are known): if restoring is enabled and `session.json` has workspaces, create them and their tabs instead of the initial empty terminal; each tab spawns the shell in `cwd` and writes the command (the first word as is so shell aliases apply, the other arguments shell-quoted, followed by Enter) into the terminal once the shell prints its first output, or after 1 s. A tab whose `cwd` no longer exists, or whose `plugin` is not enabled, is skipped; if nothing is left, the backend deletes `session.json` and kTerm starts as today. The saved session is handed out once per process (`take_session`), so reloading the window does not restore it again. The restored tabs report their resume info again through the bridge once the agent is running, which keeps `session.json` current.
- Config: `"restoreSessions": false` turns it off (no saving, no restoring) and deletes `session.json` at launch. A `session.json` with an unknown version is left untouched: not restored, not overwritten.

### Lifecycle of saved sessions

- A session leaves the saved state only when the user ends it: the agent reports a clear while kTerm is running normally (e.g. the user quits Claude with `/exit`), or the user closes its tab or workspace.
- Once kTerm starts quitting, the saved state is frozen: clears and terminal closes caused by the shutdown do not change `session.json`.
- Entries restored at launch stay saved until their tab reports again (replacing them), the user ends them as above, or 2 minutes pass after the restore without a report (the resume failed), so a quit or crash right after launch loses nothing.
- Entries skipped at launch (directory gone, plugin no longer enabled) are dropped.

### Ownership and safety

- The frontend owns the layout (workspaces, tabs, order, names) and the per-terminal resume map; it sends a snapshot to a backend command whenever it changes, and the backend writes `session.json` (debounced, temp file + rename) and returns it once from `take_session` at launch.
- Resume info is kept per (plugin, terminal); a clear only removes that plugin's entry; if two plugins report for one terminal, the most recent report is the one restored.
- A plugin's manifest declares which executables it may resume with (`"resume": ["claude"]`); core accepts a `resume` message only when `command[0]` is one of them, and checks it again before running at launch.

### `claude` bridge

- Registers a `SessionStart` hook with its payload (`session_id`, `cwd`, `source`), so a new session, `/clear` and `--resume` all report the current id. It keeps a stack of sessions per terminal (Claude started inside Claude): `SessionStart` pushes and reports; `SessionEnd` of the top pops and reports the previous one, or clears when none is left; `SessionEnd` of a deeper one removes it silently. Existing users get a "not connected" prompt and run `kterm claude setup` once to add the hook (the bridge's setup adds missing hooks).
- Emits `resume` with `command: ["claude", "--resume", <session_id>]` and `cwd` from the payload.

## Builder calls (Claude; user may revisit)

- The resume command is typed into a normal shell rather than replacing the shell, so leaving the agent lands the user in a shell in the same directory.
- Saved on change, debounced, atomically (temp file + rename), not only at quit.
- Workspace names and tab names the user set are restored; program titles are not saved.
- A restored workspace keeps its previous position among restored workspaces; non-restored workspaces simply do not exist after restart.
- Ending a session yourself (`/exit`, closing the tab) removes it from restore; quitting kTerm never does (see Lifecycle).
- The frontend owns layout and resume state; the backend owns the file (see Ownership).
- A per-plugin executable allow-list (`resume` in the manifest) limits what a resume command may run.
- Resume info is per (plugin, terminal), most recent wins at restore.
- The repo-awareness branch does not change the workspace/tab model, so the saved schema needs nothing from it.

## Left to the builder

- How "shell is ready" is detected before typing the command: first output, with a 1 s fallback.
- Shell quoting for zsh, bash and fish (POSIX single-quote escaping works in all three); the first word stays unquoted so aliases apply.
- Where the launch-time restore hooks into the frontend's startup sequence.
