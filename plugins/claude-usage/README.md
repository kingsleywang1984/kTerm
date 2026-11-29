# Claude usage

Shows Claude Code usage in kTerm's status bar:

- **CTX**: how full the current session's context window is, in the status bar of the terminal running that session.
- **5H** / **7D**: the account's 5-hour and weekly usage, with the time until each resets. These are account-wide, so they are shown for every terminal.

Colours: context is teal, 5-hour usage blue and weekly usage purple; context turns amber at 70% and red at 85%, 5-hour and weekly usage turn amber at 75% and red at 90%.

The numbers come from Claude Code itself: its status line command receives them as JSON, and this plugin asks you to point that command at kTerm. Nothing is read from your Claude credentials or transcripts.

## Enable

1. Enable the plugin in `~/.config/kterm/config.json` and restart kTerm:

   ```json
   { "plugins": { "claude-usage": { "enabled": true } } }
   ```

2. At launch the plugin checks your Claude Code setup:
   - Claude Code not installed (no `~/.claude`): a short notice, then nothing.
   - Not connected yet: the status bar shows `⚠ Claude Code not connected · run "$KTERM_SEND" claude-usage.setup`.
   - Connected: nothing to do.

3. To connect, run in any kTerm terminal:

   ```sh
   "$KTERM_SEND" claude-usage.setup
   ```

   It adds these entries to `~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR/settings.json`), after saving the original once as `settings.json.kterm-backup` (a symlinked settings file is updated in place):

   ```json
   {
     "statusLine": { "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.statusline" },
     "hooks": {
       "SessionEnd": [{ "hooks": [{ "type": "command", "command": "\"${KTERM_SEND:-true}\" claude.sessionEnd" }] }]
     }
   }
   ```

   If you already have a status line (for example claude-hud), it stops and tells you; run `"$KTERM_SEND" claude-usage.setup-replace` to replace it. Running setup again changes nothing. Restart running Claude sessions afterwards. You can also add the entries by hand.

Claude's own status line stays empty; outside kTerm the commands do nothing.

## Limitations

- Claude must run directly in a kTerm terminal. Inside tmux, screen or ssh the session cannot be matched to its terminal.
- Usage appears after Claude's first status line refresh in a session.
- If you set `CLAUDE_CONFIG_DIR` in your shell profile, set it where kTerm is launched too (or add the entries by hand): the plugin's check and setup use kTerm's environment.
