# Claude attention

Marks the tabs whose Claude Code session is waiting for you, so with many sessions open you can see which ones need you without clicking through them:

- **Blue dot**: Claude finished its turn (or has been idle) and waits for your next message.
- **Amber dot**: Claude is blocked on you — a permission request or an MCP server asking for input.

The workspace in the sidebar shows the most urgent dot of its tabs. Nothing is shown for the tab you are looking at. A blue dot clears when you switch to the tab; an amber dot stays until you answer (the tool runs after you approve, you send a message, or the session ends), so a request you glanced at is still marked after you leave.

## Enable

```sh
kterm plugins enable claude-attention
```

This also enables the [Claude Code](../claude) plugin, which forwards Claude's hooks to kTerm; if the status bar asks for it, run `kterm claude setup` once (if a running session does not pick it up, restart it or open `/hooks`). Keeping your own status line (for example claude-hud) is fine: this plugin only needs the hooks.

## Limitations

- If you reject a permission with Esc, Claude sends no hook, so the amber dot stays until your next message.
- Claude must run directly in a kTerm terminal (not inside tmux, screen or ssh).
