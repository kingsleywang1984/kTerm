# kTerm

A lightweight macOS terminal for running many coding agents (Claude Code, Codex, …) in parallel git worktrees, and reviewing what each one changed without leaving the terminal.

- Workspaces in a sidebar, terminal tabs inside each workspace
- Status bar with the active terminal's path, branch and pinned worktree
- Read-only, syntax-highlighted diff of a worktree or branch (`⌘D`)
- Pick or pin a worktree/branch for a terminal (`⌘G`)
- Plugins for optional features; the bundled voice plugin does local, mixed Chinese/English dictation (`⌘⇧M`)
- Low memory over long uptimes: only the visible terminal holds a GPU renderer, PTY output is flow-controlled

## Platform support

kTerm is developed and supported on macOS. The code keeps platform-specific parts in one place (`app/src-tauri/src/platform.rs`, the shortcut table in `app/src/shortcuts.ts`), and CI checks that it builds on Linux and Windows, but those platforms are not supported yet.

## Build from source

Requirements: macOS on Apple Silicon, [Rust](https://rustup.rs), Node.js with pnpm, and `cmake` (`brew install cmake`).

```bash
cd app
pnpm install
pnpm install:app   # builds kTerm.app and installs it to /Applications
```

For development: `pnpm tauri dev`. Tests: `pnpm test`, `cargo test` in `app/src-tauri` and in `plugins/voice`.

## Plugins

Optional features are plugins, disabled until you enable them in `~/.config/kterm/config.json` and restart kTerm:

```json
{ "plugins": { "voice": { "enabled": true } } }
```

| Plugin | What it does |
|---|---|
| [voice](plugins/voice) | Local speech-to-text into the active terminal, mixed Chinese/English |

To write or contribute a plugin, see [docs/plugins.md](docs/plugins.md).

## Shortcuts

These are the macOS defaults. Other platforms follow Linux terminal conventions (`Ctrl+Shift+T`, `Ctrl+PageUp`/`PageDown`, `Alt+1`–`9`, …); the full table is in `app/src/shortcuts.ts`.

| Shortcut | Action |
|---|---|
| `⌘T` | New terminal tab in the current workspace |
| `⌘⇧T` | New workspace |
| `⌘W` | Close the current terminal (closing the last one closes the workspace) |
| `⌘1` – `⌘9` | Switch workspace |
| `⌘⇧[` / `⌘⇧]` | Previous / next terminal tab |
| `⌘D` | Toggle the diff view for the current terminal |
| `⌘G` | Git panel: pick a worktree or branch to pin to this terminal |
| `⌘R` | Refresh the diff view |
| `⌘B` | Collapse / expand the left panel |
| `⌘⇧M` | Toggle voice input (voice plugin) |
| `Esc` | Close the diff view or git panel |

Double-click a workspace or tab name to rename it.

## License

kTerm is free to use, modify and build, including at work. Selling it, or a product or service whose value comes substantially from it, is not allowed. See [LICENSE](LICENSE) (MIT with the Commons Clause).
