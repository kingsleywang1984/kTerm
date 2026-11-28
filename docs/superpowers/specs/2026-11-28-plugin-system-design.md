# Plugin System Design

## Intent

kTerm's core is terminals, workspaces, diff review and worktrees. Features like voice input are useful but optional. kTerm is a source-available project that people build from source; the plugin interface is the **common standard for contributors** to add features in a consistent way (e.g. a voice plugin using a different model). Voice becomes the first plugin and the reference example.

Planned later, and used here only to sanity-check the interface: a Claude Code usage plugin (status display per terminal), notification-style integrations. Agent control of kTerm (open tab, run command) is a separate MCP interface, not part of this design.

## Goals (v1)

1. A plugin is a standalone executable plus a `plugin.json` manifest. It talks to kTerm over stdin/stdout, one JSON object per line.
2. Plugin capabilities in v1:
   - register keyboard shortcuts (Cmd+…);
   - receive events: shortcut pressed, window focus changes;
   - show a status text in the status bar;
   - insert text into the active terminal (never Enter).
3. Voice input is reimplemented as a plugin with the same user-visible behavior as today (Cmd+Shift+M toggle, pause on blur, status, Simplified Chinese output, no Enter). The core contains no voice or Whisper code and no model-download code.
4. The voice plugin is bundled with kTerm and **disabled by default**. Third-party plugins are folders placed in the user plugin directory and must be enabled in the config.
5. Plugin processes run only while needed; a plugin that exits frees all its memory. A plugin crash never affects terminals.

## Non-goals (v1)

- Plugin install/uninstall command, marketplace, auto-update.
- Signed/notarised distribution, Gatekeeper/quarantine handling: kTerm is built from source by its users.
- Hot reload: config and plugin changes take effect after restarting kTerm.
- Per-terminal plugin status and plugins started at launch (needed later by a Claude Code usage plugin; to be added as optional manifest/message fields, which the "ignore unknown fields" rule keeps backward compatible).
- Settings UI (config is a file, matching keyboard-only use).
- Plugins reading terminal output, opening panels, or running commands in terminals.
- Plugins written as in-process libraries or WebView scripts.
- The MCP control interface.

## Anti-goals

- Memory used by a plugin that is not running.
- A plugin able to do something its manifest did not declare.
- Core behavior or shortcuts changing because a plugin is installed.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | Plugins are separate processes speaking JSON lines (generalising today's voice sidecar) | Crash isolation, memory reclaimed on exit, any language; costs a process per active plugin and a small protocol. |
| B | In-process dynamic libraries | A plugin crash takes down all terminals; memory cannot be reclaimed by exiting; ABI and toolchain burden on authors. |
| C | JavaScript plugins in the WebView | Cannot do native work like Whisper or mic capture; puts arbitrary code inside the layer that controls every terminal. |

User accepted A (with the voice plugin bundled and disabled by default).

## Design

### Locations

- Repo plugins: `plugins/<id>/` in the repository (voice is `plugins/voice/`), each with its `plugin.json`, source, and a README. Built and copied into the app at `kTerm.app/Contents/Resources/plugins/<id>/`.
- A plugin authoring guide at `docs/plugins.md` is the contributor standard (manifest, protocol, capabilities, how to add a plugin to the repo).
- User plugins: `~/Library/Application Support/kterm/plugins/<id>/`. A user plugin with the same id as a bundled one replaces it.
- Config: `~/.config/kterm/config.json`, e.g. `{ "plugins": { "voice": { "enabled": true } } }`. Missing file or entry = disabled.
- Plugin data (e.g. models) is the plugin's own business; the voice plugin keeps `~/Library/Application Support/kterm/models/`.

### Manifest (`plugin.json`)

```json
{
  "id": "voice",
  "name": "Voice input",
  "command": "kterm-voice",
  "args": [],
  "shortcuts": [{ "key": "Shift+M", "command": "toggle" }],
  "capabilities": ["status", "insertText"]
}
```

- `command` is relative to the plugin folder.
- `key` is a combination added to Cmd, written with modifier names (`Shift+`, `Alt+`) and a key letter or digit.
- `capabilities` lists what the plugin may ask kTerm to do. Messages needing an undeclared capability are dropped.
- Invalid manifests are skipped and reported in the status bar.

### Protocol

kTerm → plugin (stdin):
- `{"type":"command","name":"toggle"}` — a registered shortcut was pressed.
- `{"type":"focus","focused":true|false}` — window focus changed; sent to running plugins.
- stdin EOF — kTerm is quitting; the plugin must exit.

Plugin → kTerm (stdout):
- `{"type":"status","text":"🎙 listening"}` — replaces this plugin's status text; empty string clears it. Needs `status`.
- `{"type":"insertText","text":"…"}` — typed into the active terminal as keyboard input, never with a newline. Needs `insertText`.

Unknown message types are ignored on both sides, so the protocol can grow.

### Lifecycle

- At startup kTerm reads the config and manifests of enabled plugins and registers their shortcuts. No plugin process is started.
- Shortcut pressed: if the plugin is not running, start it, then send the command. Plugins may exit on their own when idle (voice exits when toggled off).
- Exit: the plugin's last status text stays visible. Exit code 0 is a normal exit; on a non-zero exit with no status ever sent, kTerm shows "<name> exited". Terminals are unaffected; the next shortcut press starts it again.
- Voice reports failures by sending a status like "⚠ no microphone found" and exiting non-zero, so today's specific error messages are kept.
- Quit: kTerm closes stdin of running plugins and kills any still alive after a short grace period.

### Core behaviors that stay in kTerm

- Text insertion goes to the active terminal (also when the diff view or git panel covers it).
- Word spacing: consecutive inserts into the same terminal are joined with one space when the previous insert ended with a non-space character; typing in that terminal resets it.
- Status bar shows each running plugin's status text after the terminal path/branch.
- Plugin shortcuts never override core shortcuts; conflicts are ignored and reported.

### Voice as a plugin

- The `kterm-voice` binary owns everything voice: model download with progress (as status text), loading, capture, segmenting, recognition, Simplified conversion, pause/resume on focus events, and exiting on toggle-off.
- First toggle: plugin starts, downloads the model if missing, starts listening. Second toggle: plugin exits.
- Packaged in `Contents/Resources/plugins/voice/` with its `plugin.json`.

## Decided by the user

- Process-based plugins (approach A).
- Voice bundled, disabled by default; third-party plugins via the user plugin directory.
- Config file, no settings UI.
- Build from source only; no signed distribution.
- Plugins are a contribution standard: repo `plugins/` folder plus `docs/plugins.md`.

## Builder calls (made by Claude, user may revisit)

- A plugin starts on its first shortcut press and may exit itself; voice exits on toggle-off.
- Model download moves into the voice plugin; the core drops `reqwest`.
- Word spacing stays a core behavior of `insertText`.
- Capabilities are enforced by dropping undeclared messages; enabling a third-party plugin in the config is the user's consent.
- Plugin shortcuts cannot override core shortcuts.
- Restart required for config changes (no hot reload in v1).
- Per-terminal status and launch-time plugins deferred; added later as optional fields.
- Exit handling: keep the last status; generic "<name> exited" only when the plugin never sent one.
- Replace `zhconv` (GPL-2.0) with `fast2s` (MIT) in the voice plugin so the repo can carry a non-GPL license.

## Left to the builder

- Exact JSON field validation and error wording.
- Grace period length on quit.
- How the status bar lays out several plugin statuses.
