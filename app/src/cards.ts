export type CardAction = { id: string; label: string; primary?: boolean };

const PLUGIN_KINDS = ["waiting", "done", "info"] as const;

export type CardKind = "confirm" | (typeof PLUGIN_KINDS)[number];

export type Card = {
  id: string;
  plugin: string;
  terminal?: number;
  kind: CardKind;
  title: string;
  detail?: string;
  actions: CardAction[];
  confirm?: (ok: boolean) => void;
};

export type ClosedCards = { cards: Card[]; outcome: string };

export type CardContext = { focused: boolean; looking?: number; typingRecently: boolean; terminals: Set<number> };

const CLICK_DELAY_MS = 500;
const LABELS = { focus: "Go to terminal", dismiss: "Dismiss" };
const CHIPS: Record<CardKind, string> = { confirm: "Confirmation", waiting: "Needs you", done: "Done", info: "Info" };

export function parseCard(plugin: string, message: Record<string, unknown>): Card | undefined {
  const { id, terminal, kind, title, detail, actions } = message;
  if (typeof id !== "string" || typeof title !== "string") return undefined;
  if (terminal !== undefined && !Number.isInteger(terminal)) return undefined;
  const given = Array.isArray(actions) ? actions : [];
  const action = (id: keyof typeof LABELS): CardAction => {
    const label = given.find((a) => a?.id === id)?.label;
    return { id, label: typeof label === "string" && label ? label : LABELS[id] };
  };
  const focus = terminal !== undefined && given.some((a) => a?.id === "focus");
  return {
    id,
    plugin,
    terminal: terminal as number | undefined,
    kind: PLUGIN_KINDS.find((k) => k === kind) ?? "info",
    title,
    detail: typeof detail === "string" ? detail : undefined,
    actions: [action("dismiss"), ...(focus ? [{ ...action("focus"), primary: true }] : [])],
  };
}

export class CardQueue {
  private cards: Card[] = [];
  private revealed = new Set<Card>();

  add(card: Card): void {
    this.cards.push(card);
  }

  get empty(): boolean {
    return this.cards.length === 0;
  }

  confirmPending(plugin: string): boolean {
    return this.confirmation(plugin) !== undefined;
  }

  confirmation(plugin: string): Card | undefined {
    return this.cards.find((c) => c.confirm && c.plugin === plugin);
  }

  find(plugin: string, id: string): Card | undefined {
    return this.cards.find((c) => !c.confirm && c.plugin === plugin && c.id === id);
  }

  close(card: Card, outcome: string): boolean {
    if (!this.cards.includes(card)) return false;
    this.cards = this.cards.filter((c) => c !== card);
    this.revealed.delete(card);
    card.confirm?.(outcome === "confirmed");
    return true;
  }

  visible(ctx: CardContext): Card[] {
    const eligible = ctx.focused && !ctx.typingRecently;
    const others = this.cards.filter(
      (c) => !c.confirm && (this.revealed.has(c) || eligible) && (c.terminal === undefined || (c.terminal !== ctx.looking && ctx.terminals.has(c.terminal))),
    );
    return [...this.cards.filter((c) => c.confirm), ...others];
  }

  reveal(cards: Card[]): void {
    cards.forEach((c) => this.revealed.add(c));
  }

  forgetTerminal(terminal: number): ClosedCards {
    return this.forget((c) => c.terminal === terminal, "terminalClosed");
  }

  forgetPlugin(plugin: string): ClosedCards {
    return this.forget((c) => c.plugin === plugin, "closed");
  }

  private forget(match: (c: Card) => boolean, outcome: string): ClosedCards {
    const removed = this.cards.filter(match);
    removed.forEach((c) => this.close(c, outcome));
    return { cards: removed, outcome };
  }
}

export class CardView {
  readonly el = document.createElement("div");
  private cards: Card[] = [];
  private count = 0;
  private elements = new Map<Card, HTMLElement>();
  private readonly more = document.createElement("div");
  private shownAt = 0;

  constructor(parent: HTMLElement, private readonly location: (card: Card) => string, private readonly onAction: (card: Card, action: string) => void) {
    this.el.className = "plugin-cards";
    this.el.hidden = true;
    this.el.addEventListener("mousedown", (e) => e.preventDefault());
    this.more.className = "more";
    parent.appendChild(this.el);
  }

  get settled(): boolean {
    return Date.now() - this.shownAt >= CLICK_DELAY_MS;
  }

  get shown(): Card[] {
    return this.cards.slice(0, this.count);
  }

  show(cards: Card[]): void {
    if (same(cards, this.cards)) return;
    const before = this.shown;
    this.cards = cards;
    this.elements = new Map(cards.map((card) => [card, this.elements.get(card) ?? this.render(card)]));
    this.el.hidden = !cards.length;
    if (cards.length) this.layout(before);
    else this.place(0);
  }

  layout(before = this.shown): void {
    if (!this.cards.length) return;
    const elements = [...this.elements.values()];
    this.el.replaceChildren(...elements, this.more);
    const bottoms = elements.map((el) => el.offsetTop + el.offsetHeight);
    const last = bottoms[bottoms.length - 1];
    const pill = this.more.offsetTop + this.more.offsetHeight - last;
    const room = this.el.clientHeight;
    this.place(last <= room ? elements.length : Math.max(1, bottoms.filter((bottom) => bottom + pill <= room).length));
    if (!same(this.shown, before)) this.shownAt = Date.now();
  }

  private place(count: number): void {
    this.count = count;
    const shown = this.shown.map((card) => this.elements.get(card)!);
    this.more.textContent = `+${this.cards.length - count} more`;
    this.el.replaceChildren(...shown, ...(count < this.cards.length ? [this.more] : []));
  }

  private render(card: Card): HTMLElement {
    const el = document.createElement("div");
    el.className = `plugin-card ${card.kind} enter`;
    el.addEventListener("animationend", () => el.classList.remove("enter"), { once: true });
    const head = document.createElement("div");
    head.className = "head";
    const dot = document.createElement("span");
    dot.className = "dot";
    const where = document.createElement("span");
    where.className = "where";
    where.textContent = this.location(card);
    const chip = document.createElement("span");
    chip.className = "chip";
    chip.textContent = CHIPS[card.kind];
    head.append(dot, where, chip);
    const title = document.createElement("div");
    title.className = "title";
    title.textContent = card.title;
    el.append(head, title);
    if (card.detail) {
      const detail = document.createElement("div");
      detail.className = "detail";
      detail.textContent = card.detail;
      el.append(detail);
    }
    const buttons = document.createElement("div");
    buttons.className = "actions";
    for (const action of card.actions) {
      const button = document.createElement("button");
      button.tabIndex = -1;
      button.textContent = action.label;
      button.classList.toggle("primary", action.primary === true);
      button.addEventListener("click", () => this.settled && this.onAction(card, action.id));
      buttons.append(button);
    }
    el.append(buttons);
    return el;
  }
}

function same(a: Card[], b: Card[]): boolean {
  return a.length === b.length && a.every((card, i) => card === b[i]);
}
