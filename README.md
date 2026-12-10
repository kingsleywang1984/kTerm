# kTerm

A lightweight macOS terminal for running many coding agents (Claude Code, Codex, …) in parallel git worktrees, and reviewing what each one changed without leaving the terminal.

- Workspaces in a sidebar, terminal tabs inside each workspace
- Status bar with the active terminal's path, branch and pinned worktree
- Read-only, IDE-style diff of a worktree or branch (`⌘D`): side by side or inline, syntax highlighting, unchanged code folded, `]` / `[` to jump between changes
- Git panel (`⌘G`) to pick or pin a worktree/branch for a terminal: lists, grouped by repository, every worktree with changes in the repositories your terminals have worked in (plus the active repository's branches without a worktree); a linked worktree is compared with the more recent of its fork points with the main worktree's branch and the default branch, the main worktree with the default branch
- Plugins for optional features; bundled: local, mixed Chinese/English dictation (`⌘⇧M`), Claude Code usage in the status bar, and a manager agent you ask with `⌘K`
- Low memory over long uptimes: only the visible terminal holds a GPU renderer, PTY output is flow-controlled

## Platform support

kTerm is developed and supported on macOS. The code keeps platform-specific parts in one place (`app/src-tauri/src/platform.rs`, the shortcut table in `app/src-tauri/src/shortcuts.rs`), and CI builds it on macOS, Linux and Windows, but only macOS is supported for now.

## Build from source

Requirements: macOS on Apple Silicon, [Rust](https://rustup.rs), Node.js with pnpm, and `cmake` (`brew install cmake`).

```bash
cd app
pnpm install
pnpm install:app   # builds kTerm.app and installs it to /Applications
```

For development: `pnpm tauri dev`. Tests: `pnpm test`, `cargo test` in `app/src-tauri`, `app/kterm` and each `plugins/<id>`.

## Plugins

Optional features are plugins, disabled until you enable them. In any kTerm terminal:

```sh
kterm plugins                    # list plugins and whether they are enabled
kterm plugins enable voice       # takes effect immediately
kterm plugins disable voice
```

`kterm help` lists every command. For Tab completion, add `command -v kterm >/dev/null && eval "$(kterm completions zsh)"` to `~/.zshrc` (`bash` likewise; fish: `command -q kterm; and kterm completions fish | source`). The check keeps other terminals, where `kterm` does not exist, quiet.

| Plugin | What it does |
|---|---|
| [voice](plugins/voice) | Local speech-to-text into the active terminal, mixed Chinese/English, with spoken replies |
| [claude](plugins/claude) | Connects Claude Code to kTerm (used by the Claude plugins below) |
| [claude-usage](plugins/claude-usage) | Claude Code session context and 5-hour/weekly usage in the status bar |
| [claude-attention](plugins/claude-attention) | Marks tabs whose Claude session waits for you (amber for permission requests) |
| [manager](plugins/manager) | An agent (via ACP, Claude in v1) that watches your terminals and shows a card when one needs you; ask it anything with `⌘K`, or have it message, interrupt, open or close terminals (it asks you to confirm unless you told it to) |

To use, install, write or contribute a plugin, see [docs/plugins.md](docs/plugins.md).

## Voice conversation

With dictation on (`⌘⇧M`) and the manager enabled, start an utterance with the manager's name (default `KT`, e.g. "KT, what is everyone doing?") to talk to it hands-free. A fog covers the whole window and shows the conversation; each utterance goes to the manager as one message, without pressing Enter. Say an end phrase (default `thanks`, `thank you` or `谢谢`, the whole utterance), stay silent for the idle time (default 3 minutes after its last reply; the fog fades during the last 20 seconds, or the last half if the idle time is shorter) or press `Esc` to leave. While the fog is up, keyboard focus is on it, so keys never reach a terminal; type to the manager with `⌘K`. Leaving returns to the terminal you were in, unless a text field has focus. The name only counts at the start of an utterance, so dictation into terminals works as before. See [plugins/manager](plugins/manager#voice-conversation) to change the name, aliases, end phrase or idle time.

The manager's replies are spoken aloud in a local voice while you are in the conversation; see [plugins/voice](plugins/voice#spoken-replies) to change the voice or turn it off.

## Session restore

Claude Code sessions are resumed automatically after kTerm restarts (macOS and Linux): each returns in its workspace, tab and directory with `claude --resume`. Plain shells are not restored. A session you end (`/exit`) or whose tab you close is forgotten; quitting kTerm never forgets it. Set `"restoreSessions": false` in `config.json` to turn it off. It needs the `claude` plugin enabled (`kterm plugins enable claude`); if you set up Claude before this feature existed, run `kterm claude setup` once to add the `SessionStart` hook.

## Shortcuts

Press `⌘/` in kTerm (or run `kterm shortcuts`) to see every global shortcut, including plugin shortcuts and your changes (keys that only work inside the diff view, like `]` / `[`, are listed in the table below). The table below lists the macOS defaults; other platforms follow Linux terminal conventions (`Ctrl+Shift+T`, `Ctrl+PageUp`/`PageDown`, `Alt+1`–`9`, …), see `app/src-tauri/src/shortcuts.rs`.

| Shortcut | Action |
|---|---|
| `⌘T` | New terminal tab in the current workspace |
| `⌘⇧T` | New workspace |
| `⌘W` | Close the current terminal (closing the last one closes the workspace) |
| `⌘1` – `⌘9` | Switch workspace |
| `⌘⌥1` – `⌘⌥9` | Jump to terminal tab N of the current workspace |
| `⌘⇧[` / `⌘⇧]` | Previous / next terminal tab |
| `⌘D` | Toggle the diff view for the current terminal |
| `⌘G` | Git panel: pick a worktree or branch to pin to this terminal |
| `⌘R` | Refresh the diff view |
| `]` / `[` | Next / previous change in the diff view |
| `⌘B` | Collapse / expand the left panel |
| `⌘⇧M` | Toggle voice input (voice plugin) |
| `⌘K` | Ask the manager (manager plugin) |
| `⌘/` | Show all shortcuts |
| `Esc` | Close the shortcut list, git panel or diff view |

Double-click a workspace or tab name to rename it.

### Changing shortcuts

Add a `shortcuts` object to `~/.config/kterm/config.json` and run `kterm reload` (or restart kTerm). `kterm shortcuts` prints the current list. Use the action names shown in the `⌘/` list (`<plugin>.<command>` for plugin shortcuts); an empty string disables a shortcut:

```json
{
  "shortcuts": {
    "toggleDiff": "Mod+Shift+D",
    "voice.toggle": "Mod+Alt+V",
    "closeTerminal": ""
  }
}
```

Keys are modifiers (`Mod` = `⌘` on macOS / `Ctrl` elsewhere, `Cmd`, `Ctrl`, `Alt`, `Shift`) plus a letter, digit, `[`, `]`, `/`, `PageUp` or `PageDown`, and must include `Mod`, `Cmd`, `Ctrl` or `Alt`. Action names: `newTerminal`, `newWorkspace`, `closeTerminal`, `previousTerminal`, `nextTerminal`, `toggleDiff`, `toggleGitPanel`, `refreshDiff`, `toggleSidebar`, `showShortcuts`, `workspace1`–`workspace9`, `terminal1`–`terminal9`. A key you set takes precedence over a default (a default that loses its key is disabled); kTerm actions take precedence over plugins. Invalid or conflicting entries are reported in the status bar at startup.

## License

kTerm is free to use, modify and build, including at work. Selling it, or a product or service whose value comes substantially from it, is not allowed. See [LICENSE](LICENSE) (MIT with the Commons Clause).
