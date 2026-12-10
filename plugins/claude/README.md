# Claude Code

Connects Claude Code to kTerm, once, for every Claude plugin ([claude-usage](../claude-usage), [claude-attention](../claude-attention)). It registers Claude's status line and session hooks so that each of them forwards its JSON to a kTerm topic; the feature plugins only subscribe to those topics and require this plugin.

| Claude | kTerm topic |
|---|---|
| status line | `claude.statusline` |
| `SessionStart` hook | `claude.sessionStart` |
| `SessionEnd` hook | `claude.sessionEnd` |
| `Stop` hook | `claude.stop` (no payload) |
| `Notification` hook | `claude.notification` |
| `UserPromptSubmit` hook | `claude.userPromptSubmit` (no payload: your prompt text is not forwarded) |
| `PostToolUse` hook | `claude.postToolUse` (no payload: only that a tool ran) |

It also reports each terminal's Claude state to kTerm (`busy`, `idle`, `waiting`): a session counts as `idle` as soon as its status line or `SessionStart` is seen, so kTerm knows a terminal runs Claude even before it does any work.

## Enable

Enabling a Claude feature plugin enables this one too (`kterm plugins enable claude-attention`). At launch it checks your setup:

- Claude Code not installed (no `~/.claude`): a short notice, then nothing.
- Not connected yet: the status bar shows `⚠ Claude Code not connected · run: kterm claude setup`.
- Connected: nothing to do.

To connect, run in any kTerm terminal:

```sh
kterm claude setup
```

It adds to `~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR/settings.json`), after saving the original once as `settings.json.kterm-backup` (a symlinked file is updated in place):

```json
{
  "statusLine": { "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.statusline" },
  "hooks": {
    "SessionStart": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.sessionStart" }] }],
    "SessionEnd": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.sessionEnd" }] }],
    "Stop": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.stop </dev/null" }] }],
    "Notification": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.notification" }] }],
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.userPromptSubmit </dev/null" }] }],
    "PostToolUse": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.postToolUse </dev/null" }] }]
  }
}
```

Only missing entries are added, so running it again changes nothing, and your other hooks stay. If you already have a status line (for example claude-hud), it is kept and the hooks are added anyway; Claude usage then needs `kterm claude setup-replace` to take over the status line. If a running Claude session does not pick the change up, restart it or open `/hooks` in it. Outside kTerm the commands do nothing.

## Agent state

The plugin turns the hooks into a generic agent state per terminal and reports it to kTerm (`agentState`), which publishes it as the `agent.state` event for other plugins.

| Hook | State |
|---|---|
| `UserPromptSubmit`, `PostToolUse` | `busy` |
| `Stop` | `idle` |
| `Notification` that needs you (permission or question) | `waiting`, with the message as detail |
| `SessionEnd` | cleared |

It is reported only when it changes.

## Session restore

On `SessionStart` the plugin tells kTerm how to resume the session (`resume`): `claude --resume <session_id>` in the session's working directory. `SessionEnd` clears it; when a Claude session was started inside another one in the same terminal, ending the inner one reports the outer one again. kTerm resumes the reported session automatically after a restart (macOS and Linux); only `claude` is allowed by this plugin's manifest (`"resume": ["claude"]`).

If you connected Claude before this feature existed, the status bar asks for `kterm claude setup` again; re-run it once to add the `SessionStart` hook (existing entries are untouched).

## Limitations

- Claude must run directly in a kTerm terminal (not inside tmux, screen or ssh).
- If you set `CLAUDE_CONFIG_DIR` only in your shell profile, set it where kTerm is launched too, or add the entries by hand.
