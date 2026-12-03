# Card Stack Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show several manager cards at once in a styled stack, and make the manager hold wakes per terminal with no time-based expiry.

**Architecture:** `CardQueue` returns an ordered list instead of one card and `CardView` renders a stack (style D); the manager's `Waker` keys its card hold by terminal, forgets closed terminals, and filters stale triggers.

**Tech Stack:** TypeScript (vitest), Rust (manager plugin).

**Spec:** `docs/superpowers/specs/2026-12-03-card-stack-design.md`

## Global Constraints

- Colours: confirmation `#e06c75`, waiting `#d7a65f`, done `#4fc1ff`, other `#bb9af7`.
- Typing window stays `TYPING_MS` (3 s); confirmations ignore don't-disturb rules.
- No time-based expiry of cards or holds.
- Card text via `textContent` only. No commits until the user approves. No explanatory comments. No redundant tests.

## Review Focus

1. Many cards (more than fit) → stack shows the oldest that fit plus "+N"; closing one moves the next up; window resize recomputes.
2. User types while cards are shown → shown cards stay; a card arriving meanwhile appears after 3 s without input.
3. A card about the looked-at terminal → hidden while looked at, shown after switching away, without reordering the others.
4. Manager: a card about T1 open, T2 starts waiting → T2 wakes immediately; T1's new events wait for T1's card to close and arrive merged.
5. Terminal closed with an open manager card → its hold and triggers are forgotten; no lingering idle wakeups.

---

### Task 1: Card stack and style (core)

**Files:** `app/src/cards.ts`, `app/src/cards.test.ts`, `app/src/main.ts`, `app/src/styles.css`, `docs/plugins.md`.

**Interfaces:**
- `CardQueue.visible(ctx) → Card[]` (was `Card | undefined`): confirmations first, then others oldest first; non-confirmation cards excluded when about the looked-at terminal or for vanished terminals; a card is *eligible* to appear for the first time only when focused and not typing; once shown it stays shown while it remains in the queue (track a `shown` flag on the card). Confirmations always eligible.
- `Card.kind: "confirm" | "waiting" | "done" | "info"`; `parseCard` reads optional `kind` (`waiting`/`done`/`info`, unknown → `info`); confirmations are `confirm`.
- `CardView.show(cards: Card[])`: renders a column on the right of `#terminals`, bottom-aligned, as many cards as fit the container height (render, then drop from the newest end while overflowing), and a "+N 条待处理" pill for the rest; style D per spec (header: dot · location · chip; title; detail; outlined buttons, primary tinted; `::after` edge light `linear-gradient(135deg, var(--c), transparent 50%)` with mask; urgent ring for `confirm`/`waiting`); slide-in only for newly added cards; recompute on window resize.
- Chip text: confirm "需要确认", waiting "等你处理", done "已完成", info "提醒".

- [ ] **Step 1: Failing tests** (`cards.test.ts`, replacing single-card tests where they assert one card):
  - `shows_all_eligible_cards_oldest_first_with_confirmations_first`
  - `typing_delays_new_cards_but_keeps_shown_ones`
  - `unfocused_delays_new_cards`
  - `looked_at_terminal_cards_are_hidden_without_reordering`
  - `kind_defaults_to_info_and_unknown_maps_to_info`
- [ ] **Step 2:** `pnpm --dir app test` → fail. **Step 3:** implement. **Step 4:** `pnpm --dir app test`, `pnpm --dir app exec tsc --noEmit` green; update the card section of `docs/plugins.md` (stack, `kind`).

### Task 2: Per-terminal hold (manager)

**Files:** `plugins/manager/src/app/wake.rs`, `plugins/manager/src/app.rs`, `plugins/manager/src/app/toolbox.rs`, `plugins/manager/README.md`.

**Interfaces:**
- `Waker` card hold keyed by terminal: `card_opened(id, terminal: Option<u32>)` (no timestamp), `card_closed(id)`; `due/ready` release triggers for terminals without an open card, keeping held terminals' triggers for later; cards without a terminal hold nothing; no expiry.
- `forget_terminal(terminal)` drops that terminal's cards and triggers; called on `terminalClosed`.
- `wake::prompt` (or the step building it) drops triggers whose `terminals.list` state no longer matches: `waiting` only if state is `waiting`, `finished` only if `idle`; no prompt when none remain.
- `show_card` accepts optional `kind` (`waiting` | `done` | `info`) and passes it in the card message; the role text (`CLAUDE.md` default) tells the model to set it.

- [ ] **Step 1: Failing tests** (`wake.rs`):
  - `a_card_holds_only_its_own_terminal`
  - `held_triggers_go_out_merged_when_the_card_closes`
  - `closed_terminal_forgets_cards_and_triggers`
  - `stale_triggers_are_dropped_against_current_state`
  Remove the timeout-based hold tests (`an_open_card_stops_holding_wakes_at_the_timeout`).
- [ ] **Step 2:** `cargo test --manifest-path plugins/manager/Cargo.toml` → fail. **Step 3:** implement. **Step 4:** tests + clippy + `cargo check --target x86_64-pc-windows-msvc` green; README hold description updated.
