# TODO

Planned work, in order.

1. **Plugin system** — voice becomes the first plugin (`docs/superpowers/specs/2026-11-28-plugin-system-design.md`).
2. **Configurable shortcuts** — read core and plugin shortcuts from `~/.config/kterm/config.json`; add an in-app shortcut list (e.g. `Cmd+/`) so users can discover them without reading the source.
3. **Claude Code usage plugin** — per-terminal status (token usage, session state); needs optional per-terminal status and launch-time plugins in the plugin protocol.
4. **MCP control interface** — let agents running in kTerm open tabs/workspaces and run commands, with explicit permissions.

Deferred minors:
- Voice resampler drops fractional samples and has no phase carry across audio callback chunks.
- A branch pin is cleared when the worktree it was recorded from is deleted, even if the branch still exists.
