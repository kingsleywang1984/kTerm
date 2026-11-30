# Claude usage

Shows Claude Code usage in kTerm's status bar:

- **CTX**: how full the current session's context window is, in the status bar of the terminal running that session.
- **5H** / **7D**: the account's 5-hour and weekly usage, with the time until each resets. These are account-wide, so they are shown for every terminal.

Colours: context is teal, 5-hour usage blue and weekly usage purple; context turns amber at 70% and red at 85%, 5-hour and weekly usage turn amber at 75% and red at 90%.

The numbers come from Claude Code itself: its status line receives them as JSON and the Claude Code plugin forwards it to kTerm. Nothing is read from your Claude credentials or transcripts.

## Enable

```sh
kterm plugins enable claude-usage
```

This also enables the [Claude Code](../claude) plugin, which connects Claude to kTerm; if the status bar then asks for it, run `kterm claude setup` once (or `kterm claude setup-replace` to replace another status line such as claude-hud — usage needs the status line). If a running Claude session does not pick the change up, restart it or open `/hooks` in it. If another status line is in place, a notice at launch reminds you to run `kterm claude setup-replace`.

## Limitations

- Claude must run directly in a kTerm terminal. Inside tmux, screen or ssh the session cannot be matched to its terminal.
- Usage appears after Claude's first status line refresh in a session.
