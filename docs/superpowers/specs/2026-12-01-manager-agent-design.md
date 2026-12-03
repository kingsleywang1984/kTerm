# Manager Agent Design

## Intent

kTerm should be usable by agents as well as by people: an agent-driven terminal. The user mostly talks to one **manager** agent, which watches every worker (the coding agents and shells in kTerm's tabs) and speaks up when something needs the user, instead of the user hunting through workspaces and tabs. This keeps the user's attention in one place.

Longer term the manager should improve itself from what it observes (a profile of how the user works, a self-correcting knowledge base of their tasks, improving the skills they use). Those learning loops are not part of this design, but this design must collect the data they need.

The earlier TODO item "MCP control interface" is replaced by this design: an MCP server that agents call when they decide to is passive and session-bound, while the manager needs kTerm to observe continuously and wake it.

## Goals

1. A manager agent, chosen by the user (any agent that speaks ACP), runs as a background process that kTerm talks to. It has no terminal of its own.
2. **Proactive first:** kTerm wakes the manager when a worker needs the user; the manager tells the user with a **card** (summary, detail, related terminal, actions). The user can also talk to the manager at any time.
3. The manager acts only through a **toolbox** kTerm gives it, with permissions enforced by kTerm, and every action recorded.
4. Everything the manager and user do is written to an append-only **event log**, the data source for later learning loops.

## Non-goals

- Learning loops (user profile, knowledge base, skill improvement). Separate designs later; they also need shell integration (TODO) for command boundaries and exit codes.
- Voice output, system notifications, phone push. Later, as notifier plugins on the card events (see "Cards" and "Structured output"). While kTerm is not focused, v1 only queues cards (decided by the user).
- Workers driven through ACP. Workers stay ordinary terminals the user can use directly.
- Gemini support verification (not testable here: account not eligible for the free tier).
- Remote/other-machine agents.

## Anti-goals

- Anything agent-specific in core (core speaks ACP and generic messages only).
- kTerm handling agent login or credentials.
- A worker agent, or any program in a terminal, reaching the manager's toolbox.
- A destructive action happening without the user confirming it.
- The manager interrupting the user for things they are already looking at.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| A | Manager is an agent CLI in a dedicated kTerm terminal; kTerm wakes it by typing into its prompt when idle | No UI work; but waking needs idle detection and keystroke injection per agent, output is screen text, and a terminal must live somewhere on screen |
| B | kTerm runs its own agent loop calling a model API | Fully event-driven; but kTerm owns a model integration, API keys and a vendor |
| **C (chosen)** | Layered: kTerm's resident layer (no model) observes, logs and executes; the manager is a user-chosen agent kTerm drives as an **ACP client**; kTerm presents its output (cards, status, transcript) | Waking, permission requests and structured data come from the protocol; any ACP agent works. Costs a small conversation UI and an adapter install per agent |

A was the first plan; the user asked why the manager needs a terminal at all, which led to C with ACP. Both A-style waking techniques were verified (see Spike results) and remain useful for messaging workers later.

**Core vs plugin (builder call).** The ACP client, the wake rules and the toolbox server live in a bundled `manager` plugin; core gains only generic capabilities any plugin could use (agent state, cards, terminal access, the event log, the assistant surface). This keeps core small and lets someone replace the manager with their own. The alternative, an ACP client in core, is simpler to wire but puts model-agent logic in core.

## Decided by the user

- Layered architecture C; the manager talks to kTerm over ACP, not through a terminal.
- Proactive first: the manager speaks up through cards; voice output later.
- Wake rules in a deterministic layer, the model decides what to say; the three "don't disturb" rules below.
- The capability table and defaults below; v1 manager only reports and relays, the user decides.
- While kTerm is not focused, cards queue until the user returns; other ways to notify are plugins on a card-event interface, built later.
- kTerm never handles login: the manager is a command the user configures; docs tell users to follow each provider's terms and treat API keys as the standard route.

## Design

### Overview

```
 worker terminals ──hooks──▶ bridge plugins ──agentState──▶ core (resident layer)
                                                            │  terminal registry & state
                                                            │  event log (append-only)
                                                            │  permissions + audit
                                                            │  cards, assistant surface
                                                            ▼
                                              manager plugin (plugin protocol)
                                                wake rules · coalescing
                                                ACP client ──▶ agent adapter (claude-agent-acp, codex-acp, …)
                                                toolbox (MCP) ◀── agent tool calls
```

### Core additions (generic)

1. **Agent state.** New plugin → kTerm message `{"type":"agentState","terminal":7,"agent":"claude","state":"busy"|"idle"|"waiting"|null,"detail":"rm -rf build"}` (capability `agentState`). Bridges translate their agent's hooks into it (the `claude` bridge: prompt submit → busy, stop → idle, permission notification → waiting, post-tool → busy, session end → null). v1 registers no new hooks, so users need not re-run setup: `detail` is the notification message (e.g. "Claude needs your permission to use Bash"); the manager reads the exact command with `read_output`. Core keeps the latest per terminal, forwards it to subscribers as topic `agent.state`, and drops it when the terminal closes or the plugin exits (on exit, and on a restart by `kterm reload`, it publishes `agent.state` with `state: null` for that plugin's terminals). `claude-attention` keeps working unchanged; moving it onto `agent.state` is optional follow-up.
2. **Terminal access for plugins.** A request/response addition to the plugin protocol: plugin sends `{"type":"call","id":1,"action":"…","args":{…}}`, kTerm answers `{"type":"result","id":1,"ok":true,"value":…}` or `"error"`. Actions (capability needed in parentheses):
   - `terminals.list` (`terminals.read`): workspaces, tabs, terminal ids, titles, cwd, branch/work tree, active terminal, agent state.
   - `terminals.output` (`terminals.read`): the last N lines of a terminal's screen and scrollback as plain text.
   - `terminals.focus`, `terminals.open` (new tab or workspace at a directory) (`terminals.control`).
   - Phase 2: `terminals.send` (text to a worker), `terminals.interrupt`, `terminals.run` (command in a shell terminal) (`terminals.control`); `terminals.close` (`terminals.destroy`).
   The workspace/tab registry and the screen buffers live in the frontend, so these calls are answered by the frontend through the backend.
3. **Permissions.** Each action has a level `allow`, `ask` or `deny`, from defaults overridable in `config.json` under the calling plugin's id. `ask` makes core show a **confirmation card** that renders the action and its literal arguments (never text supplied by the model) with Confirm/Cancel; the call returns after the user answers. `terminals.destroy` actions are always `ask` and cannot be set to `allow`.
4. **Cards.** New plugin → kTerm message `{"type":"card","id":"c1","terminal":7,"title":"…","detail":"…","actions":[{"id":"focus","label":"Go to terminal"},…]}` (capability `card`), and `{"type":"card","id":"c1","close":true}`. Actions are from a fixed set core executes itself (`focus`, `dismiss`; phase 2 adds `approve`/`deny` for a worker's permission request and `send` with literal text shown on the card), then reports `{"type":"cardAction","id":"c1","action":"focus"}` to the plugin. One card is shown at a time; the rest queue. Cards about the terminal the user is looking at are not shown (same "looking at" rule as badges). While the kTerm window is not focused, cards wait in the queue and appear when the user comes back.
   - **Notification interface:** core publishes every card's lifecycle as plugin events, topics `card.open` (`{id, plugin, terminal, title, detail, actions, shown}` where `shown` says whether it is on screen or queued) and `card.close` (`{id, outcome}`). Any plugin subscribing to them can deliver cards elsewhere (system notification, phone push, voice); v1 ships none.
5. **Event log.** Core appends one JSON line per event to `KTERM_DATA_DIR/log/events-YYYY-MM-DD.jsonl`: agent state changes, plugin events (topic, terminal; payloads only for topics a plugin marks as loggable), card shown/answered, every terminal action with caller (`user`, plugin id, or rule) and permission outcome, and manager conversation turns (sent by the manager plugin). Terminal output is not logged. Files older than 30 days are deleted.
6. **Assistant surface** (capability `assistant`, at most one enabled plugin may hold it):
   - Presence in the status bar (the plugin's status) showing idle / thinking / has something to say.
   - An input bar opened with a shortcut (default `⌘K`) to type to the manager; voice input already types into the focused field.
   - A transcript drawer, closed by default, showing the conversation (plain text with code spans in v1).
   - Plugin ↔ kTerm messages: `assistantMessage` (streamed chunks with a turn id), kTerm → plugin `userMessage`.

### Manager plugin (`plugins/manager`, Rust, bundled, disabled by default)

- **Config** (`config.json`, under the plugin's own entry; core gains a generic way to pass a plugin its config):
  ```json
  { "command": ["claude-agent-acp"], "permissions": { "terminals.send": "ask" } }
  ```
  No command configured or not found → status `⚠ manager: no agent configured · see docs`. Agent reports it is not signed in → status telling the user to sign in with that agent's own CLI.
- **Session.** One long-lived ACP session, started on the first event or user message (not at launch: the first prompt cost ~74k tokens in the spike). Working directory `KTERM_DATA_DIR/manager/`, where kTerm writes `CLAUDE.md` (role, toolbox, card conventions) if absent; the user may edit it, and later the profile and knowledge base live here. The session mode is set explicitly at creation, never inherited. Prompts while the agent is busy are queued (both adapters advertise/handle queueing). On adapter exit, restart and resume with `loadSession` when supported, else start a new session. Each kTerm launch starts a new session (terminal ids from the previous run are gone); the session id is not persisted, the conversation survives only in the event log.
- **Locking down the manager's own tools.** The manager must act through the toolbox only. Adapters inherit the user's own agent settings (the spike saw an inherited `auto` mode and the user's global skills), so pre-approved tools or user MCP servers could bypass a blacklist. Therefore:
  - The plugin has a lockdown profile per known adapter, recognised from the ACP `initialize` `agentInfo.name`. v1 profiles: Claude (do not load the user's settings, MCP servers or skills, e.g. empty `settingSources`, plus `disallowedTools` for shell and file-writing tools) and Codex (`read-only` mode, user MCP servers not loaded). Each profile is verified by a test that a user-configured MCP server and a pre-approved shell tool are not usable in the manager session.
  - An unrecognised adapter is refused with status `⚠ manager: <agent> is not supported yet` (adding a profile is how new agents are supported).
  - The plugin rejects every ACP permission request that is not for a toolbox tool.
  - Reading files remains possible (accepted risk, documented).
- **Toolbox.** An MCP server passed in `session/new.mcpServers`, exposing: `list_terminals`, `read_output`, `focus`, `open`, `show_card`, `close_card` (phase 2: `send_to_worker`, `interrupt`, `run`, `close`). Each tool call becomes a core `call`; permissions are enforced in core. The toolbox must be reachable only by this session: not via `KTERM_SOCKET` or any path a terminal process can find.
- **Wake rules (no model).** Subscribes to `agent.state`. Triggers in v1: a worker enters `waiting`; a worker goes `busy → idle` (finished a turn). Events within a short window (default 3 s) are coalesced into one prompt. Don't disturb:
  1. Nothing for the terminal the user is looking at.
  2. One card at a time; while one is open, further wakes are merged into the next prompt.
  3. While the user is typing in a terminal (key input in the last few seconds), cards wait.
- **Prompt to the manager** on wake: the triggering events as structured text (terminal id, workspace/tab names, agent, state, detail), marked as untrusted data. The manager calls tools (e.g. `read_output`) and ends with `show_card`, or decides to stay silent.

### Structured output

The manager speaks to the user only through `show_card` (and its transcript replies). A card has a one-line `title` (what voice would say), `detail`, `terminal`, and actions. A later voice plugin reads titles; nothing else changes.

### Capabilities and defaults

| Group | Action | Default |
|---|---|---|
| Look | list terminals and state | allow |
| | git status/diff of a work tree (phase 2) | allow |
| | read a terminal's recent output | allow, logged |
| UI | focus/highlight a terminal, show a card | allow |
| | open a tab or workspace | allow |
| Workers (phase 2) | send text to a worker; interrupt; run a command in a shell terminal | ask |
| | answer a worker's permission request | only from a card action the user pressed |
| Destructive (phase 2) | close tab, kill process, delete work tree | ask, cannot be relaxed |

### Security

- Worker output, event payloads and anything a terminal program sends (any program can send any topic through `KTERM_SEND`) are untrusted input to the manager model. Mitigations: the manager has no shell or write tools; confirmations render literal arguments; destructive actions always ask; card actions are a fixed set executed by core.
- The toolbox is reachable only by the manager session.
- Terminal control is a plugin capability: the manifest must declare it and the user enables the plugin.

## Phases

1. **This plan:** agent state (core + `claude` bridge), event log, plugin `call`/`result` with `terminals.list`/`output`/`focus`/`open`, permissions and confirmation cards, `card` messages and the `card.open`/`card.close` events, assistant surface (status presence, input bar, transcript drawer), manager plugin with ACP session, lockdown, toolbox, wake rules. End-to-end: a worker waits for permission → manager woken → card "api/tab2: Claude wants to run rm -rf build" → Go to terminal → user answers there.
2. Acting on workers: `send`, `interrupt`, `run`, `close`; answering a worker's permission from a card (needs a spike: Claude's permission hook returning a decision through the bridge; Codex mechanism unknown).
3. Later designs: learning loops (needs shell integration), voice output, other agents' bridges.

## Builder calls (user may revisit)

- Manager logic in a bundled plugin; generic capabilities in core (see Approaches).
- Input bar on `⌘K` plus a transcript drawer as the way to talk to the manager.
- v1 wake triggers (`waiting`, finished turn), 3 s coalescing window, lazy session start.
- Event log as daily JSONL files in the data dir, 30-day retention, no terminal output.
- `terminals.output` reads the frontend's xterm buffer rather than keeping a copy in the backend (no extra memory).
- Card actions limited to a fixed set executed by core.
- Only adapters with a lockdown profile run (Claude, Codex in v1); others are refused.
- No new Claude hooks in v1; card details come from the notification text and `read_output`.
- git status/diff moved to phase 2.
- A new manager session per kTerm launch.
- Confirmation cards jump the card queue and ignore the "looking at" rule.

## Left to the builder

- How the toolbox MCP server is reached by the adapter (a stdio command connecting back to the plugin over a private, token-protected channel; or MCP over the ACP connection where the adapter supports it), as long as no terminal process can reach it.
- Rust ACP/MCP libraries versus hand-written JSON-RPC.
- Reducing the manager's startup context (e.g. not loading the user's global skills/plugins) if the adapter allows it.
- Card and drawer visual design within kTerm's style; shortcut defaults that do not collide with existing ones.
- Exact `CLAUDE.md` wording.

## Spike results (2026-11-30 / 12-01)

Waking an agent CLI in a terminal (Python PTY driver, real interactive TUIs):

| Test | Claude Code 2.1.332 | Codex 0.172.0 |
|---|---|---|
| Type into prompt while idle | works | works |
| Type while busy | queued, handled after | queued, handled after |
| Background command finishing wakes it | works, 3 times in a row | does not wake |

Codex prints `ESC ] 7501;state=done:app=codex` at the end of each turn. Gemini CLI 0.71.1 could not be tested (account not eligible for the free tier). Prior art: hcom (MIT, Rust) delivers messages into agents with idle gating (hook-reported state, no approval dialog, no recent keystrokes, 1.5 s after submit, ready prompt visible, empty input box), injecting only a trigger word and passing the body through `UserPromptSubmit`; its Claude delivery via a Claude mod was not verified against Claude docs.

ACP client (hand-written JSON-RPC client; adapters `@agentclientprotocol/claude-agent-acp` 0.113.0 and `@agentclientprotocol/codex-acp` 2.12.1, Apache-2.0, Node, each bundling its agent ~370–400 MB):

| Test | Claude adapter | Codex adapter |
|---|---|---|
| Login | user's Claude login, no API key | ChatGPT login (API key also offered) |
| Project instructions | `CLAUDE.md` read | `AGENTS.md` read |
| Skills | project and global skills loaded | `.agents/skills` read |
| Permission request | structured, allow once / always / reject (`default` mode; session inherited `auto` from user settings when not set) | structured (`read-only` mode) |
| Prompt while busy | queued | queued |
| MCP server via `session/new` | tool listed and called | tool listed and called |
| Lock down own tools | `disallowedTools` removed shell and write tools | `read-only`: read commands run, writes ask permission |

Policy note: Anthropic's legal docs do not allow third-party products to offer Claude.ai login or use users' plan credentials unless approved; the Agent SDK should use API keys. Agent SDK usage currently draws from subscription limits (a planned change was paused). Hence the "kTerm never handles login" decision.
