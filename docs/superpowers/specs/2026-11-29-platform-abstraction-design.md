# Platform Abstraction Design

## Intent

kTerm is open source and future users may run Linux or Windows. kTerm stays **officially macOS-only** for now, but the code should be structured so that porting later means filling in platform-specific pieces, not rewriting. CI on Linux and Windows keeps that promise honest by proving the code still compiles (and, on Linux, that tests pass).

This work comes before "configurable shortcuts": the shortcut table introduced here is what that feature will make configurable.

## Goals

1. All platform-specific behavior in the core lives in one Rust module, `platform.rs`, with a macOS implementation and explicit fallbacks elsewhere:
   - foreground process cwd of a PTY (macOS `proc_pidinfo`; Linux `/proc/<pid>/cwd`; Windows: `None`);
   - default shell (`$SHELL`, else `/bin/zsh` on macOS — unchanged — and `/bin/sh` on other Unix; Windows `%COMSPEC%`, else `cmd.exe`);
   - config dir (`~/.config/kterm` on macOS/Linux, `%APPDATA%\kterm` on Windows) and data dir (`~/Library/Application Support/kterm` on macOS, `$XDG_DATA_HOME/kterm` or `~/.local/share/kterm` on Linux, `%LOCALAPPDATA%\kterm` on Windows);
   - (the app menu stays in `lib.rs` for all platforms: its Edit items provide copy/paste everywhere).
2. Shortcuts become a data table in the frontend: action id → default key per platform (`mac`, `other`). The keydown handler looks actions up in the table instead of a chain of `if`s. Behavior on macOS is unchanged.
3. Key syntax shared by the table and plugin manifests: modifiers `Mod`, `Cmd`, `Ctrl`, `Alt`, `Shift` joined with `+`, then one key: a letter, a digit, `[`, `]`, `/`, `PageUp`, `PageDown`. `Mod` = `Cmd` on macOS, `Ctrl` elsewhere. The voice manifest becomes `Mod+Shift+M`.
   - Plugin keys must contain `Mod` and may add `Alt`/`Shift`; explicit `Cmd`/`Ctrl` are for the core table only. On Linux/Windows a plugin key must also contain `Shift`, so plugins never take plain `Ctrl+<key>` from the shell nor `Ctrl+Alt+<key>` (AltGr on Windows).
   - The keydown handler matches any modifier combination against the table; keys not in the table pass through to the terminal untouched.
4. Default shortcuts on Linux/Windows follow Linux terminal conventions:

   | Action | macOS | Linux / Windows |
   |---|---|---|
   | New terminal | `Cmd+T` | `Ctrl+Shift+T` |
   | New workspace | `Cmd+Shift+T` | `Ctrl+Shift+N` |
   | Close terminal | `Cmd+W` | `Ctrl+Shift+W` |
   | Previous / next terminal | `Cmd+Shift+[` / `]` | `Ctrl+PageUp` / `PageDown` |
   | Workspace 1–9 | `Cmd+1`–`9` | `Alt+1`–`9` |
   | Diff view | `Cmd+D` | `Ctrl+Shift+D` |
   | Git panel | `Cmd+G` | `Ctrl+Shift+G` |
   | Refresh diff | `Cmd+R` | `Ctrl+Shift+R` |
   | Collapse left panel | `Cmd+B` | `Ctrl+Shift+B` |

   Reserved (plugins cannot take them): macOS `Cmd+Q/H/C/V/X/A/Z/Shift+Z`; other platforms `Ctrl+Shift+C/V` (copy/paste convention).
5. Plugin data dir comes from the core: the host sets `KTERM_DATA_DIR` (kTerm's shared data dir) in each plugin's environment. Plugins should keep their files in a subfolder named after their id; voice keeps its existing `models/` folder so no model is re-downloaded. The voice plugin falls back to its own platform default when the variable is unset. Documented in `docs/plugins.md`.
6. Build scripts that ship with the repo become portable: `build-plugins.sh` (bash + macOS `plutil`) is replaced by a Node script. On Windows, a manifest `command` without an extension resolves to `<command>.exe`, both in the build script and when the host starts the plugin (logic in `platform.rs`). `install.sh` and `measure.sh` stay macOS-only and are named as such in docs.
7. The voice plugin builds on all three: Metal only on macOS (target-specific dependency), `libc::_exit` only on Unix.
8. CI (GitHub Actions) on every push and PR:
   - **Linux** (`ubuntu-latest`): install Tauri/ALSA system packages, `pnpm test`, `pnpm build`, the Node plugin-build script, `cargo test` in `app/src-tauri` and `plugins/voice`.
   - **Windows** (`windows-latest`): `pnpm build`, the Node plugin-build script, `cargo build --all-targets` in `app/src-tauri` (compile only).

## Non-goals

- Official Linux/Windows support, packaging, installers, or manual testing there.
- A working cwd detection on Windows.
- macOS CI (local builds cover macOS).
- Making shortcuts configurable (next feature).

## Anti-goals

- Any behavior change on macOS.
- Platform `#[cfg]`s scattered across the codebase outside `platform.rs` (tests and the voice plugin excepted).

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | One `platform` module + data-driven shortcuts + CI that compiles/tests other OSes | Small, targeted refactor; CI catches regressions early. |
| B | Leave code as is, port later | No work now, but porting later means hunting macOS assumptions everywhere. |
| C | Port to Linux now | Real support, but larger scope and testing burden the user deferred. |

User chose A with CI for both Linux and Windows.

## Decided by the user

- Structure for portability now; official support stays macOS-only.
- CI on Linux and Windows.
- Branch `feature/platform-abstraction`; configurable shortcuts follow on top.

## Builder calls (Claude; user may revisit)

- Implement the Linux cwd lookup now (one `read_link`), since CI can test it; Windows returns `None`.
- Explicit per-platform defaults rather than mechanically substituting the modifier (avoids `Mod+Shift+T` colliding with `Mod+T` on Linux).
- Plugin manifests must use explicit modifiers (`Mod+…`); the old implied-Cmd form is dropped (only the bundled voice plugin exists).
- `KTERM_DATA_DIR` handed to plugins so the core is the single owner of platform paths.
- Unix-only tests are gated with `#[cfg(unix)]`; the macOS-specific cwd assertion is adjusted per platform.
- Builder-check answers: plugin key rules as in Goal 3; `KTERM_DATA_DIR` is the shared root (keeps the voice model path); macOS shell fallback stays `/bin/zsh`; `.exe` handling in both build script and host; CI runs the Node plugin-build script.
- Commits: none until the user approves (user rule); CI can only run after the branch is pushed.

## Left to the builder

- How the frontend detects the platform (e.g. user agent).
- Exact CI package list and caching.
- Error wording for invalid keys.
