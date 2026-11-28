# kTerm

A lightweight macOS terminal for running many coding agents (Claude Code, Codex, …) in parallel git worktrees, and reviewing what each one changed without leaving the terminal.

- Workspaces in a sidebar, terminal tabs inside each workspace
- Status bar with the active terminal's path, branch and pinned worktree
- Read-only, syntax-highlighted diff of a worktree or branch (`⌘D`)
- Pick or pin a worktree/branch for a terminal (`⌘G`)
- Local voice input, mixed Chinese/English (`⌘⇧M`)
- Low memory over long uptimes: only the visible terminal holds a GPU renderer, PTY output is flow-controlled

## Build from source

Requirements: macOS on Apple Silicon, [Rust](https://rustup.rs), Node.js with pnpm, and `cmake` (`brew install cmake`).

```bash
cd app
pnpm install
pnpm install:app   # builds kTerm.app and installs it to /Applications
```

For development: `pnpm tauri dev`. Tests: `pnpm test`, `cargo test` in `app/src-tauri` and in `app/voice`.

## Shortcuts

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
| `⌘⇧M` | Toggle voice input |
| `Esc` | Close the diff view or git panel |

Double-click a workspace or tab name to rename it.

## License

kTerm is free to use, modify and build, including at work. Selling it, or a product or service whose value comes substantially from it, is not allowed. See [LICENSE](LICENSE) (MIT with the Commons Clause).
