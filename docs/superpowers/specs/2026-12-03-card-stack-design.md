# Card Stack Design

Follow-up to `2026-12-01-manager-agent-design.md`, after the first real use.

## Intent

One visible card at a time hid other workers' cards behind a card the user had not dealt with, and the manager's wake hold delayed urgent events from other terminals. The user wants to see several cards at once, and cards must never go away because time passed: a card stays until it is handled.

## Decided by the user

- Several cards are shown at once, stacked on the right of the terminal area, oldest at the top, as many as fit the height; the rest stay queued behind a "+N" line at the bottom and move up when a card closes.
- Style D from the mockups: solid dark card (gradient `#2f2f33 → #29292c`, 1px `#3a3a3f` border, soft shadow), a header with a glowing colour dot, the location (workspace · tab) and a coloured chip, a 1px edge light from the top-left corner in the card's colour (fading out by the middle), an extra faint outer ring for urgent cards, outlined buttons with the primary one tinted in the card's colour, and a short slide-in. Colours: confirmation `#e06c75`, waiting `#d7a65f`, done `#4fc1ff`, other `#bb9af7`.
- No time-based expiry of cards or of the manager's hold.

## Design

### Core (frontend)

- `CardQueue.visible(...)` returns the cards to show in order (confirmations first, then oldest first); the view renders as many as fit the terminal area's height and a "+N" line for the rest.
- Don't-disturb rules for a stack:
  - kTerm unfocused: newly arrived cards stay queued; when the window is focused again they appear.
  - User typing (key input in the last 3 s): newly arrived cards wait; cards already on screen stay.
  - Cards about the terminal being looked at are not shown; they appear when the user looks elsewhere.
  - Confirmations ignore these rules, as today.
- Card kinds for colour: confirmation, `waiting`, `done`, other. The manager's `show_card` gains an optional `kind` (`waiting` | `done` | `info`, default `info`); core maps unknown values to `info`.

### Manager

- The wake hold is per terminal: while the manager has an open card about terminal T, triggers for T accumulate and are sent, merged, when that card closes; triggers for other terminals wake it as usual. Cards without a terminal do not hold anything.
- The 300 s hold expiry is removed. On `terminalClosed` the manager forgets that terminal's cards and triggers.
- When a terminal goes busy (works again), the manager closes its cards about that terminal, as it does when the terminal leaves `waiting` or its state is cleared. Any state change drops that terminal's pending trigger before a new one is considered.
- Before prompting, triggers whose terminal's current state (from `terminals.list`) no longer matches are dropped: `waiting` only if still `waiting`, `finished` only if still `idle`.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | Stack in core, per-terminal hold in the manager | Every terminal's news reaches the user promptly; one worker cannot flood the stack |
| B | Stack, no hold at all | Simplest, but each event of a busy worker costs a model prompt and may add a card |
| C | Keep one card, add a "+N" counter | No layout work, but the user still cannot see what is waiting |

## Builder calls (Claude)

- Typing and unfocused rules only delay new cards instead of hiding shown ones (hiding would flash the whole stack on every key).
- Confirmations sit at the top of the stack.
- `show_card` `kind` lets the manager pick the colour; the stale-trigger filter from the deferred minors is folded in.

## Left to the builder

- How "fits the height" is measured (render and drop overflow, or a max count from the container height).
- Exact animation timing.
