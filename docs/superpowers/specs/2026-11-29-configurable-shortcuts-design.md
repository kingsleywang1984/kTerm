# Configurable Shortcuts Design

## Intent

Shortcuts are hard-coded, so nobody can discover or change them without reading the source. Make every shortcut — kTerm's own and plugins' — configurable in the existing config file, and add an in-app list. Also add a shortcut to jump straight to the Nth terminal tab of the current workspace.

## Goals

1. `~/.config/kterm/config.json` (the platform config dir from `platform.rs`) accepts a `shortcuts` object:

   ```json
   {
     "plugins": { "voice": { "enabled": true } },
     "shortcuts": {
       "newTerminal": "Mod+T",
       "toggleDiff": "Mod+Shift+D",
       "voice.toggle": "Mod+Alt+V",
       "closeTerminal": ""
     }
   }
   ```

   - Keys are core action ids (`newTerminal`, `newWorkspace`, `closeTerminal`, `previousTerminal`, `nextTerminal`, `toggleDiff`, `toggleGitPanel`, `refreshDiff`, `toggleSidebar`, `workspace1`–`9`, `terminal1`–`9`, `showShortcuts`) or `<pluginId>.<command>` for plugin shortcuts.
   - Values use the existing key syntax (`Mod`, `Cmd`, `Ctrl`, `Alt`, `Shift` + key). `""` disables the shortcut. Omitted actions keep their defaults.
   - A user key must contain `Cmd`, `Ctrl`, `Alt` or `Mod`, so plain typing can never become a shortcut. (Looser than plugin manifest rules: this is the user's own choice.)
   - Reserved keys (menu copy/paste/quit etc.) cannot be assigned.
   - Unknown action ids, invalid keys and conflicts are reported in the status bar at startup. On a conflict, core actions win over plugins, then a key you set wins over a default, then earlier entries over later ones.
   - Read once at startup, like the rest of the config.
2. New core actions:
   - `terminal1`–`9`: jump to the Nth terminal tab of the current workspace. Defaults: macOS `Cmd+Alt+1`–`9`, other platforms `Ctrl+Shift+1`–`9` (plain `Ctrl+<key>` stays with the shell).
   - `showShortcuts`: toggles a read-only list of all shortcuts. Defaults: macOS `Cmd+/`, other `Ctrl+Shift+/`.
3. Shortcut list (`⌘/`): an overlay listing every core action and enabled plugin command with its current key (rendered as `⌘⇧T` on macOS, `Ctrl+Shift+T` elsewhere) or "—" when disabled, plus the config file path. Closed with `Esc` or `⌘/`. Keyboard-only; no editing.
4. README and `docs/plugins.md` document the `shortcuts` config and `⌘/`.
5. CI runs on pushes to `main` and on pull requests only (no duplicate runs per PR), split into `build.yml` (macOS, Linux, Windows builds), `core.yml` (frontend and core tests on macOS and Linux) and one workflow per plugin (`plugin-voice.yml`, only when that plugin changes).

## Non-goals

- Editing shortcuts in the UI; hot reload; changing menu shortcuts (copy/paste/quit).

## Anti-goals

- Any change to default behaviour when the config has no `shortcuts` entry (beyond the two new actions).

## Approaches

One sensible way: extend the existing data-driven table (`shortcuts.ts`) with overrides read by the backend alongside plugin config. Alternatives (a separate keymap file; env vars) were rejected earlier in favour of the single config file.

## Decided by the user

- Shortcuts live in `config.json`; plugin shortcuts configurable as `<plugin>.<command>`; empty string disables; startup-only; `⌘/` list; no settings UI.
- Add a jump-to-Nth-terminal shortcut; build it in this branch.

## Builder calls (Claude)

- `terminal1`–`9` defaults (`Cmd+Alt+N` / `Ctrl+Shift+N`) and `showShortcuts` (`Cmd+/` / `Ctrl+Shift+/`).
- User keys must include `Cmd`/`Ctrl`/`Alt`/`Mod`; core beats plugins on conflicts.
- The list is read-only and shows the config path.
- CI trigger change.
