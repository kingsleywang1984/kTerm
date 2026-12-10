# kTerm plugins

kTerm keeps its core small (terminals, workspaces, diff review, worktrees). Optional features are plugins. This guide covers using, installing and writing them, and is the standard for contributing one to the repository.

| Plugin | What it does | Reference for |
|---|---|---|
| [`voice`](../plugins/voice) | Local speech-to-text into the active terminal, and spoken manager replies | shortcuts, `insertText`, text status, `speech`, assistant topics |
| [`claude`](../plugins/claude) | Connects Claude Code to kTerm for the Claude plugins | agent bridge: startup check, setup, hook topics |
| [`claude-usage`](../plugins/claude-usage) | Claude Code context and 5-hour/weekly usage in the status bar | events from terminals, per-terminal items, `requires` |
| [`claude-attention`](../plugins/claude-attention) | Marks tabs whose Claude session waits for you | badges |
| [`manager`](../plugins/manager) | An ACP agent that watches your terminals and tells you when one needs you | cards, assistant, terminal calls, config, log |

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
- **Setup prompts**: a plugin that needs one-time setup (for example connecting a coding agent) says so in the status bar with the command to run. Plugin commands are run from any kTerm terminal as `kterm <id> <command>`, e.g. `kterm claude setup`; `kterm <id>` lists a plugin's commands and `kterm help` lists all of them.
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
  "description": "Claude Code session context and 5-hour/weekly usage in the status bar",
  "command": "kterm-claude-usage",
  "args": [],
  "shortcuts": [],
  "capabilities": ["status", "notice"],
  "startup": true,
  "requires": ["claude"],
  "events": ["claude.statusline", "claude.sessionEnd"]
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
| `capabilities` | What the plugin may ask kTerm to do: `status`, `notice`, `insertText`, `badge`, `agentState`, `resume`, `card`, `assistant`, `speech`, `terminals.read`, `terminals.control`, `terminals.destroy`. |
| `resume` | Executables the plugin may ask kTerm to run when restoring a session, optional: `["claude"]`. Needed for the `resume` capability; see [Session restore](#session-restore). |
| `commands` | Commands users run as `kterm <id> <name>`, optional: `[{ "name", "description" }]`. Each is delivered as an `event` on topic `<id>.<name>` (terminal `0`, data `{}`); no need to list them in `events`. Ids that clash with built-in commands are rejected. |
| `requires` | Ids of plugins this one needs, optional. `kterm plugins enable` enables them too; `disable` refuses while they are needed; a missing requirement is reported in the status bar. |
| `startup` | Start the plugin once at kTerm launch with a `startup` message, optional. Use it for checks. |
| `events` | Topics the plugin subscribes to, optional (see [Events from terminals](#events-from-terminals)). Letters, digits, `.`, `-`, `_`. |
| `log` | Subscribed topics whose payload is written to the [event log](#event-log), optional. Without it only the topic and terminal are logged. |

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
{"type":"result","id":1,"ok":true,"value":[],"outcome":"allowed"}
{"type":"pending","id":2}
{"type":"cardAction","id":"c1","action":"focus"}
{"type":"userMessage","text":"what is everyone doing?"}
```

- `command`: a shortcut was pressed. If the plugin was not running, it is started first.
- `startup`: kTerm launched (only for `"startup": true`).
- `focus`: the kTerm window gained or lost focus. Sent to running plugins.
- `event`: a program in terminal `terminal` sent JSON `data` on a topic listed in `events`. If the plugin was not running, it is started first.
- `terminalClosed`: terminal `terminal` was closed. Sent to running plugins; forget anything kept for it.
- `result`: the answer to a `call` (see [Calls](#calls)).
- `pending`: a `call` is waiting for the user's confirmation; its `result` follows when the user answers (see [Calls](#calls)).
- `cardAction`: the user pressed an action on the plugin's [card](#cards).
- `userMessage`: the user sent text to the [assistant](#assistant) (only for the plugin that holds it).
- stdin closed (EOF): kTerm is quitting. Exit promptly; kTerm kills plugins that are still running after 2 seconds.

Plugin → kTerm (stdout):

```json
{"type":"status","text":"🎙 listening"}
{"type":"status","terminal":7,"items":[{"label":"ctx","percent":38,"level":"ok"}]}
{"type":"notice","text":"Claude: Claude Code not found"}
{"type":"insertText","text":"please review this PR"}
{"type":"badge","terminal":7,"state":"waiting"}
{"type":"resume","terminal":7,"cwd":"/work/api","command":["claude","--resume","<id>"]}
{"type":"agentState","terminal":7,"agent":"claude","state":"waiting","detail":"Claude needs your permission to use Bash"}
{"type":"call","id":1,"action":"terminals.output","args":{"terminal":7,"lines":50}}
{"type":"call","id":2,"action":"terminals.send","args":{"terminal":7,"text":"run the tests"},"direct":true}
{"type":"card","id":"c1","terminal":7,"title":"api: Claude wants to run rm -rf build","detail":"…","actions":[{"id":"focus","label":"Go to terminal"}]}
{"type":"assistantMessage","turn":"3","text":"Two are busy.","done":false}
{"type":"speaking","active":true}
{"type":"log","entry":{"kind":"turn","role":"user","text":"…"}}
```

- `status` (needs `status`): replaces this plugin's status in the status bar. An empty `text` or `items` clears it.
  - Without `terminal` it is the plugin's global status, always shown. With `terminal` it is shown only while that terminal is active; each terminal keeps its own.
  - `text` is plain text. `items` is a list of `{"label", "percent", "level", "hint"}` drawn as small rings in kTerm's style: `level` is `ok` (teal), `info` (blue), `accent` (purple), `warn` (amber) or `critical` (rose) — use the first three to tell normal items apart; `percent` (0–100) and `hint` (e.g. a countdown) are optional.
- `notice` (needs `notice`): a message shown briefly, for one-off problems or results.
- `badge` (needs `badge`): a coloured dot on terminal `terminal`'s tab and its workspace: `done` (blue) or `waiting` (amber, more urgent); `null` clears it. Dots are not shown for the terminal the user is looking at; viewing a terminal clears its `done` dots, `waiting` stays until the plugin clears it. Each plugin has one badge per terminal; dots go when the terminal closes or the plugin exits.
- `insertText` (needs `insertText`): typed into the active terminal as keyboard input. Control characters (including newlines and escape sequences) are removed, so a plugin can never press Enter. Consecutive inserts into the same terminal are separated by one space unless the user typed in between.

- `agentState` (needs `agentState`): the state of a coding agent in terminal `terminal`: `state` is `busy`, `idle`, `waiting` or `null` (cleared); `agent` names the tool and `detail` is optional text. kTerm keeps the latest per terminal, publishes it as the `agent.state` event (`{agent, state, detail, plugin}`) and drops it when the terminal closes or the plugin exits; on exit it also publishes `agent.state` with `state: null` for each of the plugin's terminals. Report it only when it changes.
- `resume` (needs `resume`): see [Session restore](#session-restore).
- `call` (needs the capability of its action): see [Calls](#calls).
- `card` (needs `card`): see [Cards](#cards).
- `assistantMessage` (needs `assistant`) and `userMessage`: see [Assistant](#assistant).
- `speaking` (needs `speech`): `active` is `true` when the plugin starts playing a spoken reply and `false` when playback ends or stops. Voice conversation does not time out while it is `true`.
- `log` (needs `assistant`): `entry`, a JSON object, is appended to the [event log](#event-log). It is never forwarded to the window.

Unknown message types and fields are ignored on both sides, so new ones can be added without breaking existing plugins. Messages for undeclared capabilities are dropped. Write diagnostics to stderr, not stdout.

### Events from terminals

Every shell in kTerm has `KTERM_TERMINAL_ID` (the terminal's id) and `KTERM_SEND` (a command). Any program running in that terminal can send JSON to plugins:

```sh
echo '{"any":"json"}' | "$KTERM_SEND" claude.statusline
```

kTerm delivers it as an `event` to every enabled plugin that lists the topic in `events`. With no input (an interactive prompt or empty stdin), `"$KTERM_SEND" <topic>` sends `{}`. `KTERM_SEND` prints nothing, exits immediately and does nothing outside kTerm.

Topics are shared: one registration feeds every plugin that subscribes. Name tool data `<tool>.<event>` (`claude.statusline`, `codex.…`) and reuse existing names; declare a plugin's own user commands in `commands` (topic `<id>.<command>`), so users run them as `kterm <id> <command>` instead of `"$KTERM_SEND"`, which is meant for programs such as agent hooks.

A program started inside tmux, screen or ssh keeps the environment of the terminal where that session began, so its events may reach the wrong terminal. Events are not available on Windows yet.

Topics starting with `agent.`, `assistant.` or `card.` are reserved for kTerm: a program or plugin cannot send them through `KTERM_SEND`.

### Calls

A plugin with `terminals.read` or `terminals.control` can ask kTerm about its terminals. kTerm answers each `call` with a `result` carrying the same `id`:

```json
{"type":"call","id":1,"action":"terminals.list","args":{}}
{"type":"result","id":1,"ok":true,"value":[{"terminal":7,"workspace":1,"workspaceName":"api","title":"zsh","cwd":"/work/api","branch":"main","active":true,"looking":false,"agent":"claude","state":"waiting","detail":"…"}],"outcome":"allowed"}
{"type":"result","id":2,"ok":false,"error":"cancelled by user","outcome":"cancelled"}
```

| Action | Needs | Args | Value |
|---|---|---|---|
| `terminals.list` | `terminals.read` | none | every terminal with its workspace, title, cwd, branch, agent state, `key` (a stable id saved and restored with the session; plain shells get a new one on each launch), `active` and `looking` (it is active, the window is focused and the voice fog is not up) |
| `terminals.output` | `terminals.read` | `terminal`, `lines` (default 50, at most 200) | the last lines of the terminal's screen and scrollback as plain text |
| `terminals.focus` | `terminals.control` | `terminal` | switches to the terminal |
| `terminals.open` | `terminals.control` | `cwd` (absolute path, optional), `workspace` (optional) | the new terminal's id |
| `terminals.send` | `terminals.control` | `terminal`, `text` | types the text into the terminal and submits it; returns `{terminal, key}` |
| `terminals.interrupt` | `terminals.control` | `terminal` | sends Ctrl-C to the terminal |
| `terminals.run` | `terminals.control` | `command` (one line), `cwd` (absolute path, optional), `workspace` (optional) | opens a new terminal, runs the command in it and returns the new terminal's `{terminal, key}` |
| `terminals.close` | `terminals.destroy` | `terminal` | closes the terminal |

`text` and `command` are rejected if they contain control characters (including DEL and U+0080–U+009F); `text` may contain newlines and tabs, but such `text` is rejected when the terminal has no bracketed paste. A `cwd` that is not an absolute path is rejected. A call on an unknown terminal or workspace fails before any confirmation is shown.

`terminals.send` fails with `user is typing in that terminal` while the user typed in the target terminal in the last few seconds, checked before the card and again right before writing; text the user left on the input line earlier is still submitted with it.

`terminals.focus`, `terminals.open` and `terminals.run` fail with `user is typing` while the user typed in a terminal in the last few seconds, while a text field (such as the `⌘K` bar) has focus, or while a diff view or the git panel is open.

Calls for an undeclared capability or an unknown action are dropped without a `result`.

Each action has a permission level, `allow` (run it), `direct` (run it when the `call` line carries `"direct": true`, comes from the plugin holding `assistant` and, for a call on a terminal, that terminal runs a coding agent (it has `agent` in `terminals.list`); otherwise `ask`, so a plain shell always asks), `ask` (show a confirmation card with the action and its normalized arguments, then run it if the user confirms) or `deny`. `terminals.list`, `terminals.output`, `terminals.focus` and `terminals.open` default to `allow`; `terminals.send` and `terminals.interrupt` default to `direct`; `terminals.run` and `terminals.close` default to `ask`. An action is never above its maximum: `terminals.close` is never `allow` or `direct`, a configured `allow` or `direct` is treated as `ask`. The `direct` flag is for calls that carry out something the user just asked for. A confirmation card describes the action from its literal arguments, naming the terminal by workspace, tab title and tab position (`api / zsh (tab 2)`) and showing both `cwd` and `workspace` when both are given. Override them in the plugin's entry in `config.json`:

```json
{ "plugins": { "manager": { "enabled": true, "permissions": { "terminals.output": "ask", "terminals.open": "deny" } } } }
```

Confirmation cards are shown even while the window is unfocused or the user is typing, and wait until answered, however long that takes. When the card appears, kTerm sends the plugin `{"type":"pending","id":N}` with the call's id; the `result` for that id follows once the user answers. A plugin can have one pending confirmation; another `ask` call meanwhile is denied. `outcome` is `allowed`, `confirmed`, `cancelled`, `denied` or `error`.

### Session restore

A plugin that knows how to resume an agent session in a terminal reports it with `resume`; at the next launch kTerm recreates those terminals and runs the command. Plain shells are never restored. Session restore is available on macOS and Linux only; on Windows nothing is saved or restored.

```json
{"type":"resume","terminal":7,"cwd":"/work/api","command":["claude","--resume","<id>"]}
{"type":"resume","terminal":7,"command":null}
```

- `command` is the resume command, `cwd` the directory to run it in. `command: null` clears this plugin's entry for the terminal. A later report replaces the previous one; with several plugins on one terminal the most recent report is restored.
- kTerm accepts a report only when the plugin has the `resume` capability, `command[0]` is listed in the manifest's `resume` and is a plain word (letters, digits and `._/+-`), every element is a string without control characters or backslashes, and `cwd` is an absolute path. It checks the same again, plus that `cwd` is an existing directory, before running anything at launch. A tab that fails, or whose plugin is disabled, is skipped.
- At launch each restored terminal starts the user's shell in `cwd` and types the command followed by Enter once the shell prints its first output (or after 1 s if it prints nothing). `command[0]` is typed as is, so shell aliases apply; the other arguments are shell-quoted.
- A restored entry is kept until the plugin reports the terminal again; if it has not within 2 minutes of the launch (e.g. the resume failed), it is dropped.
- An entry is forgotten when the user ends the session (the plugin reports `command: null`) or closes the tab. While its plugin is disabled or removed it is left out of the saved state. Quitting kTerm or restarting a plugin never forgets it, so report `resume` again only when the session changes (for Claude, on `SessionStart`).
- The layout and the tabs' own names (not titles set by programs) are saved to `session.json` in `KTERM_DATA_DIR` whenever they change, so a crash restores the same as a quit. A saved session is restored once per kTerm launch. Set `"restoreSessions": false` in `config.json` to turn saving and restoring off and delete `session.json` (read at launch). A `session.json` from a newer kTerm version is left untouched.

### Cards

A card tells the user something and offers actions. Core owns what it looks like and what the actions do.

```json
{"type":"card","id":"c1","terminal":7,"kind":"waiting","title":"api: Claude wants to run rm -rf build","detail":"…","actions":[{"id":"focus","label":"Go to terminal"}]}
{"type":"card","id":"c1","close":true}
```

- `id` and `title` are required; `terminal`, `kind` and `detail` are optional. `id` is yours to choose; sending an `id` that is still queued is ignored.
- Actions: `focus` (switch to `terminal`, only valid with one) and `dismiss`. `label` is optional. A Dismiss action is always added. Core executes the action, closes the card and sends `{"type":"cardAction","id":"c1","action":"focus"}`.
- `close` removes the card (also when it is only queued). Cards also go when their terminal closes or the plugin exits.
- `kind` picks the card's colour and label: `waiting` (amber, "Needs you"), `done` (blue, "Done") or `info` (purple, "Info", the default; unknown values become `info`). Confirmation cards are red ("Confirmation").
- Cards stack on the right of the terminal area, confirmations first, then oldest at the top, as many as fit the height; the rest wait behind a "+N more" line and move up when a card closes. A new card, including one waiting behind "+N more", waits while the window is unfocused or the user typed in a terminal in the last few seconds; cards already on screen stay. Cards for the terminal the user is looking at are hidden until they look elsewhere.

kTerm publishes every card's lifecycle as events (reserved topics), so a plugin can deliver cards elsewhere (system notification, phone push, voice) by subscribing in `events`:

| Topic | Data |
|---|---|
| `card.open` | `{id, plugin, terminal, title, detail, actions, shown}`, once when queued; `actions` are in display order, the main one with `primary: true`; `shown` says whether it is already on screen |
| `card.close` | `{id, plugin, terminal, title, outcome}`; `outcome` is `focus`, `dismiss`, `closed` (by the plugin, its exit or stop), `terminalClosed`, `confirmed` or `cancelled` |

Confirmation cards from [Calls](#calls) are published the same way, with `plugin` set to the asking plugin and actions `cancelled` and `confirmed`.

### Assistant

A plugin with `assistant` is the user's conversation partner. Only one enabled plugin may hold it (the first in discovery order; others are reported in the status bar). `⌘K` (`Ctrl+Shift+K` elsewhere; the `askAssistant` shortcut) opens an input bar above the status bar and a transcript drawer, closed by default, opens from it and when the user sends a message. The plugin's `status` shows its presence. Without a holder, `⌘K` does nothing.

- The user's text arrives as `{"type":"userMessage","text":"…"}`.
- The plugin streams its reply as `{"type":"assistantMessage","turn":"3","text":"…","done":false}`: chunks of the same `turn` join into one message, `done: true` ends it. Plain text, backtick spans shown as code.

While a plugin is inserting text (`insertText`, e.g. dictation), an utterance that starts with the assistant's name or an alias, not followed by an ASCII letter or digit (so "KT, …", "KT帮我…" and "KT" alone wake, "KTV" does not), enters voice conversation: a fog over the whole window shows the same transcript, and every inserted utterance is sent as a `userMessage` instead of reaching a terminal (the rest of the waking utterance, if any, is the first one). It ends when an utterance is exactly one of the end phrases (case and edge punctuation ignored), after the idle time with no utterance (counted from the last utterance or finished reply, paused while a reply streams or is being spoken; the fog fades during the last 20 seconds, or the last half of a shorter idle time), if the holder exits, or on `Esc`. While the fog is up it holds keyboard focus (unless a text field has it), so typed keys never reach a terminal; typing to the assistant goes through `⌘K`. Leaving activates the terminal that was active on entry if it still exists, without taking focus from a text field. Typed keys are never routed.

While the fog is up and a confirmation from the assistant holder is pending, an utterance that is exactly one of the confirm phrases confirms it and one of the cancel phrases cancels it (matched like end phrases, and taking precedence over them; such utterances never reach the assistant), except within half a second of the cards changing, when the utterance goes to the assistant as text; while the fog itself has focus (not a text field or a button), `Enter` confirms and `Esc` cancels, ignoring held keys and keys pressed within half a second of the cards changing (in a text field they act as usual); `Esc` leaves the mode only when nothing is pending. The idle timer is paused while the confirmation is pending. Confirmations from other plugins are answered by clicking. The holder's entry in `config.json` sets it, every key optional:

```json
"voice": { "name": "KT", "aliases": [], "endPhrases": ["thanks", "thank you", "谢谢"], "confirmPhrases": ["确认", "confirm", "yes"], "cancelPhrases": ["取消", "cancel", "no"], "idleSeconds": 180 }
```

`idleSeconds` is between 10 and 86400.

kTerm publishes the conversation as events (reserved topics), so a plugin can speak or show it elsewhere by subscribing in `events`. They are delivered only to plugins that are already running; they never start one.

| Topic | Data |
|---|---|
| `assistant.mode` | `{active}`, when voice conversation starts (`true`) or ends (`false`) |
| `assistant.reply` | `{turn, text, done}`: the assistant's reply as it streams; `text` is the new chunk only (a delta), `done: true` ends the turn |

### Event log

kTerm appends one JSON line per entry to `<kTerm data dir>/log/events-YYYY-MM-DD.jsonl` (UTC days) and at startup deletes those not modified in the last 30 days. Every line has `ts` (ms) and `kind`:

- `event`: a published event, with `topic` and `terminal`, and `data` only for topics listed in a subscribing plugin's manifest `log`.
- `call`, `card`: allowed `call` lines (with their `id`) and their `result` outcomes (paired by `id`), card opens and closes (id, plugin, title, outcome). Agent state changes appear as `event` entries with topic `agent.state`.
- Anything else a plugin with `assistant` sends in `log` (the manager logs its conversation turns).

Terminal output is never logged, and neither are card details or the user's keystrokes. `call` entries contain their arguments.

### Environment

- `KTERM_DATA_DIR` (set for plugins): kTerm's data directory (on macOS `~/Library/Application Support/kterm`). Keep plugin files in a subfolder named after your plugin id (the bundled voice plugin keeps its older `models/` folder so existing downloads are reused). Use it instead of hard-coding platform paths.
- `KTERM_PLUGIN_CONFIG` (set for plugins): the plugin's entry in `config.json` as one JSON object, without `enabled` (`{}` if there is none). This is how users pass settings, such as the manager's `command`; kTerm does not interpret them except `permissions` (see [Calls](#calls)). Changing them and running `kterm reload` restarts the plugin; like an exit, this closes its cards and clears its badges, statuses and agent states.
- `KTERM_TERMINAL_ID`, `KTERM_SEND` (set for shells): see above.

### Lifecycle and exit

- A plugin may exit whenever it is done (voice exits when toggled off). The next shortcut press or event starts it again. A message sent while a plugin is exiting can be lost, so a plugin that subscribes to events should stay running unless it knows none will come (e.g. its tool is not installed). When a plugin exits, its per-terminal statuses are cleared.
- Exit code 0 is a normal exit: the plugin's last global `text` status stays as it was (send `""` first to clear it); `items` statuses are cleared. On a non-zero exit, kTerm keeps the last status only if it starts with `⚠`; otherwise it shows "⚠ <name> exited". So send a status like `⚠ no microphone found` before exiting with an error.

### Agent-integration plugins

Connecting a coding agent (Claude Code, Codex, …) is split in two, so each agent event reaches kTerm exactly once however many plugins use it:

- **One bridge plugin per agent** (id = the agent, e.g. [`claude`](../plugins/claude)) owns the agent's configuration and reports the agent's state per terminal with `agentState`, so plugins such as the manager can work for any agent. It registers the agent's hooks / notify / status line once, each forwarding to a topic `<agent>.<event>` with `"${KTERM_SEND:-true}" <agent>.<event>` (quoted: the path may contain spaces). Register lifecycle events, and per-tool hooks only when a plugin needs them (Claude's bridge registers `PostToolUse` so an answered permission clears; frequent hooks that only signal "it happened" should drop their payload with `</dev/null`).
- **Feature plugins** ([`claude-usage`](../plugins/claude-usage), [`claude-attention`](../plugins/claude-attention)) never change the agent's config (reading it for a hint is fine): they subscribe to the bridge's topics and `"requires": ["<agent>"]`. Adding a feature needs no new hooks if the topic exists; if it needs a new event, add it to the bridge.

The bridge follows these rules, so users get the same experience for every agent:

1. **Data**: prefer what the agent documents; never read credentials or call undocumented APIs.
2. **Startup check** (`"startup": true`):
   - agent not installed → one `notice` ("<name>: <agent> not found"), then exit;
   - installed but not wired to kTerm → global `status` `⚠ <agent> not connected · run: kterm <id> setup`, keep running;
   - wired → keep running (exiting races with commands that arrive meanwhile; a lost setup command would be reported as sent).
3. **Setup** (a `setup` command, run as `kterm <id> setup`): change the agent's config only when the user runs it. Back the original file up once, write through symlinks, add only missing entries, keep it idempotent, and report the result with `notice`. Never replace something the user set up (e.g. another status line) without a separate `setup-replace` command; add the rest anyway and say what was kept.
4. **Resume**: report `resume` for each terminal whose agent session can be resumed, with the agent's own session id, and clear it when the user ends the session. Declare the executable in the manifest `resume` field.
5. **README**: the topics it provides, the setup command, and the exact entries it writes so users can add them by hand.

### Testing and contributing

1. Add `plugins/<id>/` with `plugin.json`, a `README.md`, and either a `Cargo.toml` or a prebuilt executable.
2. Keep it independent of kTerm's internals; the protocol above is the only interface. A plugin can be tested by piping protocol lines into it: `echo '{"type":"startup"}' | ./my-plugin`.
3. Add tests for the plugin's own logic, make sure `app/scripts/build-plugins.mjs` builds it, and add a path-filtered CI workflow (copy `.github/workflows/plugin-voice.yml`).
4. Contributions are licensed under the repository's [LICENSE](../LICENSE) (MIT with the Commons Clause).
