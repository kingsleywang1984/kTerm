# Manager

Talks to an ACP agent that watches your terminals and tells you when one needs you.

The manager runs an agent of your choice through its [Agent Client Protocol](https://agentclientprotocol.com) adapter. It watches your worker terminals, speaks up with a card when one needs you, and answers when you press `⌘K` and ask ("what is everyone doing?"). Replies stream into the input bar's transcript drawer, which opens when you send a message. Worker terminals report their state through a bridge plugin, so enable one for your workers, e.g. `claude` (`kterm plugins enable claude`, then `kterm claude setup`).

## Enable

1. Install the adapter (Node.js required; it bundles the agent, a few hundred MB):

   ```sh
   npm i -g @agentclientprotocol/claude-agent-acp
   ```

2. Sign in. Login is between you and the provider: kTerm never handles credentials or login. Follow the provider's terms; for Claude, an API key (`ANTHROPIC_API_KEY` in the environment kTerm is launched from) is the standard route for products built on the Agent SDK. Using your Claude.ai plan login through third-party software may not be allowed by Anthropic's terms, so check them first.

3. Enable the plugin and name the adapter command in `~/.config/kterm/config.json`, then run `kterm reload`:

   ```sh
   kterm plugins enable manager
   ```

   ```json
   {
     "plugins": {
       "manager": {
         "enabled": true,
         "command": ["claude-agent-acp"],
         "permissions": { "terminals.output": "ask" }
       }
     }
   }
   ```

   `permissions` is optional: per action `allow`, `ask` or `deny` (default `allow` for `terminals.list`, `terminals.output`, `terminals.focus`, `terminals.open`); see [docs/plugins.md](../../docs/plugins.md#calls).

The session starts on the first message you send it or the first wake, not at launch, and a new one starts each time kTerm launches. Messages you send are marked as direct, so the agent answers in text and shows cards only when you ask; cards are for wake events. Its working directory is `manager/` in kTerm's data directory, where kTerm writes `CLAUDE.md` once; you may edit it. kTerm never overwrites an existing `CLAUDE.md`, so delete yours to get the current default (for example, the line asking the model to set each card's `kind`: `waiting`, `done` or `info`, which colours the card).

## Voice conversation

With dictation on (the `voice` plugin, `⌘⇧M`), start an utterance with the manager's name to talk to it without the keyboard: "KT, which terminal is waiting?" A fog covers the terminals and shows the conversation; each utterance after that is one message, no Enter needed. The name alone opens the fog and waits. Say `thanks`, `thank you` or `谢谢` (the whole utterance), stay silent for 3 minutes after its last reply (the fog fades during the last 20 seconds, or the last half of a shorter idle time) or press `Esc` to leave. While the fog is up, keys go to the fog, not a terminal; type to the manager with `⌘K`. Leaving returns to the terminal you were in, unless a text field has focus. A name later in a sentence is ignored, so dictation into terminals is unaffected.

Change the defaults in the manager's entry in `config.json` (every key optional):

```json
{
  "plugins": {
    "manager": {
      "enabled": true,
      "command": ["claude-agent-acp"],
      "voice": { "name": "KT", "aliases": ["K.T.", "Katie"], "endPhrases": ["thanks", "thank you", "谢谢"], "idleSeconds": 180 }
    }
  }
}
```

Add `aliases` for the ways dictation misrecognises the name (check what it types when you say it). `idleSeconds` is between 10 and 86400.

## What it can and cannot do

- It can list your terminals (titles, directories, branches, agent state), read their recent output, switch to a terminal, open a terminal in a workspace or a new one (both refused while you are typing, have a text field focused, or have a diff view or the git panel open), and show you cards. It can read files on your machine.
- It cannot type into your terminals, run commands, write files or close anything. It reports and you decide: a card's actions are "Go to terminal" and "Dismiss", and you answer the worker yourself.

## When it wakes

The manager subscribes to `agent.state` from bridge plugins (such as `claude`) and prompts the agent when a worker terminal starts waiting for you or finishes a turn. When a terminal stops waiting (you answered it), starts working again or is gone, the manager closes its cards about it. Changes within 3 seconds are sent as one prompt, marked as untrusted data; a terminal's pending event is dropped when its state changes again. Terminals you are looking at, terminals that are gone, and events that no longer match the terminal's current state (a waiting event for a terminal that is not waiting any more, a finished event for one that is not idle) are left out; if none remain, the agent is not prompted.

## Tools

The agent's only MCP server is kTerm's toolbox, `kterm`: `list_terminals`, `read_output`, `focus`, `open`, `show_card` and `close_card`. Each call goes through kTerm's permissions for this plugin. The toolbox is reached through a socket in a private temporary directory, protected by a random token passed only to the agent's MCP child, and removed when the plugin exits.

## Cost

Every wake is a prompt to the model, and the first prompt of a session carries the adapter's own context. The manager holds wakes while it is answering or while its last terminal list is unanswered, and merges them into one prompt afterwards. While one of its cards about a terminal is open, that terminal's events are held until the card closes and then sent merged; other terminals wake it as usual, and cards without a terminal hold nothing. When a terminal closes, its cards and held events are forgotten. Prompts for terminals you are looking at are skipped. Leave the plugin disabled when you do not want this usage.

## Privacy

The agent receives what the manager sends it: terminal titles, directories, agent state, and terminal output when it calls `read_output`, which goes to your provider. kTerm's [event log](../../docs/plugins.md#event-log) (`log/` in the data directory, kept 30 days) records the manager's tool calls and the conversation as `turn` entries, which may quote terminal text the agent chose to repeat. Terminal output itself is never logged.

## Supported agents

| Agent | Adapter | Supported |
|---|---|---|
| Claude | `@agentclientprotocol/claude-agent-acp` | yes |
| Codex | `@agentclientprotocol/codex-acp` | not yet |
| others | | not yet |

The manager may act only through kTerm's own tools, so each agent needs a lockdown profile:

- **Claude:** your Claude settings, MCP servers, claude.ai connectors and skills are not loaded; the only built-in tools are `Read`, `Glob` and `Grep`; the session runs in `default` mode. `CLAUDE.md` is passed as an addition to the system prompt when the session starts.
- **Codex** is not supported yet: its adapter always loads the MCP servers from your Codex configuration and offers no way to turn them off for one session.

An adapter without a profile is refused. Whatever the agent, the manager rejects every permission request that is not for one of kTerm's tools.

The agent can still read files on your machine.

## Status

| Status | Meaning |
|---|---|
| `◎` | idle |
| `◌ thinking` | working on a message |
| `⚠ manager: no agent configured · see docs` | no `command` in the config |
| `⚠ manager: <command> not found` | the adapter is not installed or not on `PATH` |
| `⚠ manager: <agent> is not supported yet` | the adapter has no lockdown profile |
| `⚠ manager: sign in with <agent>'s own CLI` | the agent is not signed in |
| `⚠ manager: not supported on this platform` | the toolbox needs Unix sockets (macOS, Linux) |

If the adapter exits, the manager restarts it (at most once a minute) and resumes the conversation when the agent supports it.
