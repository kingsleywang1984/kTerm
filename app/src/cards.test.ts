// @vitest-environment jsdom
import { expect, test, vi } from "vitest";
import { Card, CardContext, CardQueue, CardView, parseCard } from "./cards";

const card = (id: string, terminal?: number, plugin = "p"): Card => ({ id, plugin, terminal, kind: "info", title: id, actions: [] });
const confirmCard = (id: string, confirm: (ok: boolean) => void = () => {}, plugin = "p"): Card => ({
  ...card(id, undefined, plugin),
  kind: "confirm",
  actions: [{ id: "cancelled", label: "Cancel" }, { id: "confirmed", label: "Confirm", primary: true }],
  confirm,
});
const ctx = (patch: Partial<CardContext> = {}): CardContext => ({ focused: true, typingRecently: false, terminals: new Set([1, 2, 3]), ...patch });

test("shows_all_eligible_cards_oldest_first_with_confirmations_first", () => {
  const queue = new CardQueue();
  const [a, b, c] = [card("a", 1), card("b"), card("c", 2)];
  const confirmation = confirmCard("x");
  [a, b, confirmation, c].forEach((x) => queue.add(x));
  expect(queue.visible(ctx())).toEqual([confirmation, a, b, c]);
  queue.close(a, "dismiss");
  expect(queue.visible(ctx())).toEqual([confirmation, b, c]);
});

test("typing_delays_new_cards_but_keeps_shown_ones", () => {
  const queue = new CardQueue();
  const [a, b] = [card("a", 1), card("b", 2)];
  queue.add(a);
  expect(queue.visible(ctx())).toEqual([a]);
  queue.reveal([a]);
  queue.add(b);
  expect(queue.visible(ctx({ typingRecently: true }))).toEqual([a]);
  expect(queue.visible(ctx())).toEqual([a, b]);
});

test("unfocused_delays_new_cards", () => {
  const queue = new CardQueue();
  const [a, b] = [card("a", 1), card("b", 2)];
  queue.add(a);
  expect(queue.visible(ctx())).toEqual([a]);
  queue.reveal([a]);
  queue.add(b);
  const confirmation = confirmCard("x");
  queue.add(confirmation);
  expect(queue.visible(ctx({ focused: false, typingRecently: true }))).toEqual([confirmation, a]);
  expect(queue.visible(ctx())).toEqual([confirmation, a, b]);
});

test("cards_behind_the_overflow_pill_are_not_revealed", () => {
  const queue = new CardQueue();
  const [a, b] = [card("a", 1), card("b", 2)];
  [a, b].forEach((x) => queue.add(x));
  expect(queue.visible(ctx())).toEqual([a, b]);
  queue.reveal([a]);
  expect(queue.visible(ctx({ typingRecently: true }))).toEqual([a]);
  queue.close(a, "dismiss");
  queue.add(a);
  expect(queue.visible(ctx({ typingRecently: true }))).toEqual([]);
});

test("looked_at_terminal_cards_are_hidden_without_reordering", () => {
  const queue = new CardQueue();
  const [a, b, c] = [card("a", 1), card("b", 2), card("c")];
  [a, b, c].forEach((x) => queue.add(x));
  expect(queue.visible(ctx({ looking: 1 }))).toEqual([b, c]);
  queue.reveal([b, c]);
  expect(queue.visible(ctx({ looking: 1, typingRecently: true }))).toEqual([b, c]);
  expect(queue.visible(ctx({ looking: 2 }))).toEqual([a, c]);
  expect(queue.visible(ctx())).toEqual([a, b, c]);
});

test("kind_defaults_to_info_and_unknown_maps_to_info", () => {
  const kind = (k: unknown) => parseCard("p", { id: "c", title: "t", kind: k })?.kind;
  expect(kind(undefined)).toBe("info");
  expect(kind("waiting")).toBe("waiting");
  expect(kind("done")).toBe("done");
  expect(kind("info")).toBe("info");
  expect(kind("confirm")).toBe("info");
  expect(kind("bogus")).toBe("info");
});

test("forgetting_a_terminal_drops_its_cards", () => {
  const queue = new CardQueue();
  let answer: boolean | undefined;
  const [a, b, c] = [card("a", 1), card("b", 2), card("c", 1, "q")];
  const confirmation = confirmCard("x", (ok) => (answer = ok), "q");
  [a, b, c, confirmation].forEach((x) => queue.add(x));
  expect(queue.forgetTerminal(1)).toEqual({ cards: [a, c], outcome: "terminalClosed" });
  expect(queue.visible(ctx())).toEqual([confirmation, b]);
  expect(queue.confirmPending("q")).toBe(true);
  expect(queue.forgetPlugin("q")).toEqual({ cards: [confirmation], outcome: "closed" });
  expect(answer).toBe(false);
  expect(queue.confirmPending("q")).toBe(false);
  expect(queue.visible(ctx())).toEqual([b]);
});

test("primary_button_is_rightmost", () => {
  const view = new CardView(document.createElement("div"), () => "", () => {});
  const focusCard = parseCard("p", { id: "f", terminal: 1, title: "t", actions: [{ id: "focus" }, { id: "dismiss" }] })!;
  view.show([confirmCard("x"), focusCard]);
  const labels = [...view.el.querySelectorAll(".plugin-card")].map((el) => [...el.querySelectorAll("button")].map((b) => b.textContent));
  expect(labels).toEqual([["Cancel", "Confirm"], ["Dismiss", "Go to terminal"]]);
  expect([...view.el.querySelectorAll("button.primary")].map((b) => b.textContent)).toEqual(["Confirm", "Go to terminal"]);
});

test("cards_settle_after_the_click_delay", () => {
  vi.useFakeTimers();
  const view = new CardView(document.createElement("div"), () => "", () => {});
  view.show([confirmCard("x")]);
  expect(view.settled).toBe(false);
  vi.advanceTimersByTime(500);
  expect(view.settled).toBe(true);
  vi.useRealTimers();
});
