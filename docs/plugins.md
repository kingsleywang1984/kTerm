# kTerm plugins

kTerm keeps its core small (terminals, workspaces, diff review, worktrees). Optional features are plugins. This guide covers using, installing and writing them, and is the standard for contributing one to the repository.

| Plugin | What it does | Reference for |
|---|---|---|
| [`voice`](../plugins/voice) | Local speech-to-text into the active terminal | shortcuts, `insertText`, text status |
| [`claude-usage`](../plugins/claude-usage) | Claude Code context and 5-hour/weekly usage in the status bar | events from terminals, per-terminal items, startup check and setup |

## Using plugins

Plugins are disabled until you enable them. Every kTerm terminal has the `kterm` command:

```sh
kterm plugins                         # bundled and personal plugins, enabled or not, with descriptions
kterm plugins enable claude-usage     # takes effect immediately; running terminals are untouched
kterm plugins disable claude-usage    # stops the plugin
kterm reload                          # after editing ~/.config/kterm/config.json by hand
```

Mistyped commands get a suggestion, and `kterm plugins enable` without an id lists the plugins you can enable. For Tab completion of commands and plugin ids, add `command -v kterm >/dev/null && eval "$(kterm completions zsh)"` to your shell config (`bash` likewise; fish: `command -q kterm; and kterm completions fish | source`).

`enable`/`disable` write `"plugins": { "<id>": { "enabled": true } }` in `~/.config/kterm/config.json` (keeping your other entries, but rewriting the file with standard 2-space formatting; a symlinked file is updated in place). You can also edit it yourself.

In `kterm plugins`, **ENABLED** means kTerm may use the plugin (its shortcuts work, it receives events, it may start at launch); **RUNNING** means its process is alive right now. An enabled plugin that only acts on a shortcut, like `voice`, shows `RUNNING no` until you press it.

Enabling a third-party plugin is your decision to trust it: it runs as your user.

- **Shortcuts**: a plugin's keys appear in the shortcut list (`⌘/` or `kterm shortcuts`). Rebind or disable them in the same config as `"shortcuts": { "<id>.<command>": "<key>" }` (see the README).
- **Status bar**: plugins show their status on the right. Items for the current terminal come first, then items for every terminal; with several plugins each group is labelled.
- **Setup prompts**: a plugin that needs one-time setup (for example connecting a coding agent) says so in the status bar with the command to run. Plugin commands are run from any kTerm terminal as `"$KTERM_SEND" <id>.<command>`, e.g. `"$KTERM_SEND" claude-usage.setup`.
- **Notices**: problems (invalid config, a plugin that cannot start, an agent that is not installed) appear briefly in the status bar.

## Installing plugins

- **Bundled** plugins (the table above) ship inside kTerm and only need enabling.
- **Personal** plugins go in `<kTerm data dir>/plugins/<id>/` (on macOS `~/Library/Application Support/kterm/plugins/<id>/`): copy the folder with its `plugin.json` and executable there, then `kterm reload` and `kterm plugins enable <id>`. A personal plugin with the same id replaces the bundled one.

`kterm plugins` lists every plugin it finds and marks broken manifests as `invalid`; an enabled plugin that cannot be loaded is also reported in the status bar.

## Writing plugins

A plugin is a standalone executable plus a `plugin.json` manifest, in a folder named after the plugin id. kTerm starts the executable when one of its shortcuts is pressed, an event it subscribes to arrives, or at launch if it asks to, and talks to it over stdin/stdout, one JSON object per line. Plugins can be written in any language.

- A plugin that is not running uses no memory. Exiting frees everything it used.
- A crashing plugin never affects terminals.
- A plugin can only do what its manifest declares.

### Folder layout

```
plugins/<id>/
  plugin.json     manifest (required)
  README.md       what it does, how to enable and set it up (required for repo plugins)
  Cargo.toml      optional: built with `cargo build --release`
  <command>       or a prebuilt executable named by "command"
```

Repo plugins are built and copied into `kTerm.app/Contents/Resources/plugins/<id>/` by `app/scripts/build-plugins.mjs`. On Windows, a `command` without an extension means `<command>.exe`.

### Manifest

```json
{
  "id": "claude-usage",
  "name": "Claude usage",
  "label": "Claude",
  "command": "kterm-claude-usage",
  "args": [],
  "shortcuts": [],
  "capabilities": ["status", "notice"],
  "startup": true,
  "events": ["claude.statusline", "claude.sessionEnd", "claude-usage.setup", "claude-usage.setup-replace"]
}
```

| Field | Meaning |
|---|---|
| `id` | Letters, digits, `-`, `_`. Must equal the folder name. |
| `name` | Shown in messages and `kterm plugins`. |
| `description` | One line shown by `kterm plugins`, optional. |
| `label` | Short name for the status bar group, optional (defaults to `name`). |
| `command` | Executable path relative to the plugin folder. Absolute paths and `..` are rejected. |
| `args` | Extra arguments, optional. |
| `shortcuts` | `key` (see below) and the `command` name sent to the plugin when it is pressed. |
| `capabilities` | What the plugin may ask kTerm to do: `status`, `notice`, `insertText`. |
| `startup` | Start the plugin once at kTerm launch with a `startup` message, optional. Use it for checks. |
| `events` | Topics the plugin subscribes to, optional (see [Events from terminals](#events-from-terminals)). Letters, digits, `.`, `-`, `_`. |

#### Shortcut keys

A key is modifiers joined with `+`, then one key: a letter, a digit, `[`, `]`, `/`, `PageUp` or `PageDown`.

- `Mod` is the platform's primary modifier: `⌘` on macOS, `Ctrl` elsewhere. Plugin keys must contain `Mod` and may add `Alt` and `Shift`.
- On Linux and Windows a plugin key must also contain `Shift` and must not contain `Alt`, so plugins never take plain `Ctrl+<key>` from the shell, nor `Ctrl+Alt+…` (which is AltGr on Windows keyboards).
- Explicit `Cmd` and `Ctrl` are reserved for kTerm's own defaults.

Keys already used by kTerm (including the standard `⌘Q`, `⌘H`, `⌘C`, `⌘V`, `⌘X`, `⌘A`, `⌘Z`, `⌘⇧Z` on macOS, `Ctrl+Q`, `Ctrl+C`, `Ctrl+V`, `Ctrl+X`, `Ctrl+A`, `Ctrl+Z`, `Ctrl+Shift+Z`, `Ctrl+Shift+C` and `Ctrl+Shift+V` elsewhere) or by an earlier plugin are ignored and reported in the status bar.

### Protocol

kTerm → plugin (stdin):

```json
{"type":"command","name":"toggle"}
{"type":"startup"}
{"type":"focus","focused":false}
{"type":"event","topic":"claude.statusline","terminal":7,"data":{}}
{"type":"terminalClosed","terminal":7}
```

- `command`: a shortcut was pressed. If the plugin was not running, it is started first.
- `startup`: kTerm launched (only for `"startup": true`).
- `focus`: the kTerm window gained or lost focus. Sent to running plugins.
- `event`: a program in terminal `terminal` sent JSON `data` on a topic listed in `events`. If the plugin was not running, it is started first.
- `terminalClosed`: terminal `terminal` was closed. Sent to running plugins; forget anything kept for it.
- stdin closed (EOF): kTerm is quitting. Exit promptly; kTerm kills plugins that are still running after 2 seconds.

Plugin → kTerm (stdout):

```json
{"type":"status","text":"🎙 listening"}
{"type":"status","terminal":7,"items":[{"label":"ctx","percent":38,"level":"ok"}]}
{"type":"notice","text":"Claude usage: Claude Code not found"}
{"type":"insertText","text":"please review this PR"}
```

- `status` (needs `status`): replaces this plugin's status in the status bar. An empty `text` or `items` clears it.
  - Without `terminal` it is the plugin's global status, always shown. With `terminal` it is shown only while that terminal is active; each terminal keeps its own.
  - `text` is plain text. `items` is a list of `{"label", "percent", "level", "hint"}` drawn as small rings in kTerm's style: `level` is `ok` (teal), `info` (blue), `accent` (purple), `warn` (amber) or `critical` (rose) — use the first three to tell normal items apart; `percent` (0–100) and `hint` (e.g. a countdown) are optional.
- `notice` (needs `notice`): a message shown briefly, for one-off problems or results.
- `insertText` (needs `insertText`): typed into the active terminal as keyboard input. Control characters (including newlines and escape sequences) are removed, so a plugin can never press Enter. Consecutive inserts into the same terminal are separated by one space unless the user typed in between.

Unknown message types and fields are ignored on both sides, so new ones can be added without breaking existing plugins. Messages for undeclared capabilities are dropped. Write diagnostics to stderr, not stdout.

### Events from terminals

Every shell in kTerm has `KTERM_TERMINAL_ID` (the terminal's id) and `KTERM_SEND` (a command). Any program running in that terminal can send JSON to plugins:

```sh
echo '{"any":"json"}' | "$KTERM_SEND" claude.statusline
```

kTerm delivers it as an `event` to every enabled plugin that lists the topic in `events`. With no input (an interactive prompt or empty stdin), `"$KTERM_SEND" <topic>` sends `{}`. `KTERM_SEND` prints nothing, exits immediately and does nothing outside kTerm.

Topics are shared: one registration feeds every plugin that subscribes. Name tool data `<tool>.<event>` (`claude.statusline`, `codex.…`) and reuse existing names; name a plugin's own commands `<id>.<command>`.

A program started inside tmux, screen or ssh keeps the environment of the terminal where that session began, so its events may reach the wrong terminal. Events are not available on Windows yet.

### Environment

- `KTERM_DATA_DIR` (set for plugins): kTerm's data directory (on macOS `~/Library/Application Support/kterm`). Keep plugin files in a subfolder named after your plugin id (the bundled voice plugin keeps its older `models/` folder so existing downloads are reused). Use it instead of hard-coding platform paths.
- `KTERM_TERMINAL_ID`, `KTERM_SEND` (set for shells): see above.

### Lifecycle and exit

- A plugin may exit whenever it is done (voice exits when toggled off). The next shortcut press or event starts it again. A message sent while a plugin is exiting can be lost, so a plugin that subscribes to events should stay running unless it knows none will come (e.g. its tool is not installed). When a plugin exits, its per-terminal statuses are cleared.
- Exit code 0 is a normal exit: the plugin's last global `text` status stays as it was (send `""` first to clear it); `items` statuses are cleared. On a non-zero exit, kTerm keeps the last status only if it starts with `⚠`; otherwise it shows "⚠ <name> exited". So send a status like `⚠ no microphone found` before exiting with an error.

### Agent-integration plugins

Plugins that connect a coding agent (Claude Code, Codex, …) to kTerm follow one pattern, so users get the same experience for every agent. Write one plugin per agent; [`claude-usage`](../plugins/claude-usage) is the reference.

1. **Data**: the agent's own hook, notify or status line commands call `"${KTERM_SEND:-true}" <agent>.<event>` (quoted: the path may contain spaces); the plugin subscribes to those topics. Prefer what the agent documents; never read credentials or call undocumented APIs.
2. **Startup check** (`"startup": true`):
   - agent not installed → one `notice` ("<name>: <agent> not found"), then exit;
   - installed but not wired to kTerm → global `status` `⚠ <agent> not connected · run "$KTERM_SEND" <id>.setup`, keep running;
   - wired → keep running for events.
3. **Setup** (`<id>.setup` event): change the agent's config only when the user runs it. Back the original file up once, write through symlinks, merge rather than overwrite, keep it idempotent, and report the result with `notice`. If it would replace something the user set up (e.g. another status line), stop, say what, and require `<id>.setup-replace`.
4. **README**: what it shows, the setup command, and the exact entries it writes so users can add them by hand.

### Testing and contributing

1. Add `plugins/<id>/` with `plugin.json`, a `README.md`, and either a `Cargo.toml` or a prebuilt executable.
2. Keep it independent of kTerm's internals; the protocol above is the only interface. A plugin can be tested by piping protocol lines into it: `echo '{"type":"startup"}' | ./my-plugin`.
3. Add tests for the plugin's own logic, make sure `app/scripts/build-plugins.mjs` builds it, and add a path-filtered CI workflow (copy `.github/workflows/plugin-voice.yml`).
4. Contributions are licensed under the repository's [LICENSE](../LICENSE) (MIT with the Commons Clause).
