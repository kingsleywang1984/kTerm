# Writing kTerm plugins

kTerm keeps its core small (terminals, workspaces, diff review, worktrees). Optional features are plugins. This guide is the standard for writing one and for contributing it to the repository. The voice input plugin in [`plugins/voice`](../plugins/voice) is the reference implementation.

## What a plugin is

A plugin is a standalone executable plus a `plugin.json` manifest, in a folder named after the plugin id. kTerm starts the executable when one of its shortcuts is pressed and talks to it over stdin/stdout, one JSON object per line. Plugins can be written in any language.

- A plugin that is not running uses no memory. Exiting frees everything it used.
- A crashing plugin never affects terminals.
- A plugin can only do what its manifest declares.

## Folder layout

```
plugins/<id>/
  plugin.json     manifest (required)
  README.md       what it does, how to enable it (required for repo plugins)
  Cargo.toml      optional: built with `cargo build --release`
  <command>       or a prebuilt executable named by "command"
```

Plugins in the repo are built and copied into `kTerm.app/Contents/Resources/plugins/<id>/` by `app/scripts/build-plugins.mjs`. Personal plugins can live in `<kTerm data dir>/plugins/<id>/` (on macOS `~/Library/Application Support/kterm/plugins/<id>/`); a personal plugin with the same id replaces the bundled one.

On Windows, a `command` without an extension means `<command>.exe`.

## Manifest

```json
{
  "id": "voice",
  "name": "Voice input",
  "command": "kterm-voice",
  "args": [],
  "shortcuts": [{ "key": "Mod+Shift+M", "command": "toggle" }],
  "capabilities": ["status", "insertText"]
}
```

| Field | Meaning |
|---|---|
| `id` | Letters, digits, `-`, `_`. Must equal the folder name. |
| `name` | Shown in messages. |
| `command` | Executable path relative to the plugin folder. Absolute paths and `..` are rejected. |
| `args` | Extra arguments, optional. |
| `shortcuts` | `key` (see below) and the `command` name sent to the plugin when it is pressed. |
| `capabilities` | What the plugin may ask kTerm to do: `status`, `insertText`. |

### Shortcut keys

A key is modifiers joined with `+`, then one key: a letter, a digit, `[`, `]`, `/`, `PageUp` or `PageDown`.

- `Mod` is the platform's primary modifier: `⌘` on macOS, `Ctrl` elsewhere. Plugin keys must contain `Mod` and may add `Alt` and `Shift`.
- On Linux and Windows a plugin key must also contain `Shift` and must not contain `Alt`, so plugins never take plain `Ctrl+<key>` from the shell, nor `Ctrl+Alt+…` (which is AltGr on Windows keyboards).
- Explicit `Cmd` and `Ctrl` are reserved for kTerm's own defaults.

Users can rebind or disable a plugin shortcut in their config as `"<id>.<command>": "<key>"` (see the README).

Keys already used by kTerm (including the standard `⌘Q`, `⌘H`, `⌘C`, `⌘V`, `⌘X`, `⌘A`, `⌘Z`, `⌘⇧Z` on macOS, `Ctrl+Q`, `Ctrl+C`, `Ctrl+V`, `Ctrl+X`, `Ctrl+A`, `Ctrl+Z`, `Ctrl+Shift+Z`, `Ctrl+Shift+C` and `Ctrl+Shift+V` elsewhere) or by an earlier plugin are ignored and reported in the status bar. Invalid manifests are skipped and reported the same way.

## Protocol

kTerm → plugin (stdin):

```json
{"type":"command","name":"toggle"}
{"type":"focus","focused":false}
```

- `command`: a shortcut was pressed. If the plugin was not running, it is started first.
- `focus`: the kTerm window gained or lost focus. Sent to running plugins.
- stdin closed (EOF): kTerm is quitting. Exit promptly; kTerm kills plugins that are still running after 2 seconds.

Plugin → kTerm (stdout):

```json
{"type":"status","text":"🎙 listening"}
{"type":"insertText","text":"please review this PR"}
```

- `status` (needs `status`): replaces this plugin's text in the status bar. An empty string clears it.
- `insertText` (needs `insertText`): typed into the active terminal as keyboard input. Control characters (including newlines and escape sequences) are removed, so a plugin can never press Enter. Consecutive inserts into the same terminal are separated by one space unless the user typed in between.

Unknown message types and fields are ignored on both sides, so new ones can be added without breaking existing plugins. Messages for undeclared capabilities are dropped. Write diagnostics to stderr, not stdout.

### Environment

- `KTERM_DATA_DIR`: kTerm's data directory (on macOS `~/Library/Application Support/kterm`). Keep plugin files in a subfolder named after your plugin id (the bundled voice plugin keeps its older `models/` folder so existing downloads are reused). Use it instead of hard-coding platform paths.

## Lifecycle and exit

- kTerm reads manifests and the config once at startup. Restart kTerm after changing either.
- A plugin may exit whenever it is done (voice exits when toggled off). The next shortcut press starts it again.
- Exit code 0 is a normal exit and the plugin's last status text stays as it was (send `""` first to clear it). On a non-zero exit, kTerm keeps the last status only if it starts with `⚠`; otherwise it shows "⚠ <name> exited". So send a status like `⚠ no microphone found` before exiting with an error.

## Enabling plugins

Plugins are disabled until enabled in `~/.config/kterm/config.json`:

```json
{ "plugins": { "voice": { "enabled": true } } }
```

Enabling a third-party plugin is your decision to trust it: it runs as your user.

## Contributing a plugin

1. Add `plugins/<id>/` with `plugin.json`, a `README.md`, and either a `Cargo.toml` or a prebuilt executable.
2. Keep it independent of kTerm's internals; the protocol above is the only interface.
3. Add tests for the plugin's own logic, and make sure `app/scripts/build-plugins.mjs` builds it.
4. Contributions are licensed under the repository's [LICENSE](../LICENSE) (MIT with the Commons Clause).
