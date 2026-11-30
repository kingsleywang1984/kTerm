export type BadgeState = "done" | "waiting";

const RANK: Record<BadgeState, number> = { done: 1, waiting: 2 };

export class Badges {
  private readonly byTerminal = new Map<number, Map<string, BadgeState>>();

  set(plugin: string, terminal: number, state: BadgeState | null): void {
    const states = this.byTerminal.get(terminal) ?? new Map<string, BadgeState>();
    if (state) states.set(plugin, state);
    else states.delete(plugin);
    if (states.size) this.byTerminal.set(terminal, states);
    else this.byTerminal.delete(terminal);
  }

  viewed(terminal: number): void {
    for (const [plugin, state] of this.byTerminal.get(terminal) ?? []) {
      if (state === "done") this.set(plugin, terminal, null);
    }
  }

  forgetTerminal(terminal: number): void {
    this.byTerminal.delete(terminal);
  }

  forgetPlugin(plugin: string): void {
    for (const terminal of [...this.byTerminal.keys()]) this.set(plugin, terminal, null);
  }

  of(terminal: number): BadgeState | undefined {
    return this.ofAny([terminal]);
  }

  ofAny(terminals: number[]): BadgeState | undefined {
    let best: BadgeState | undefined;
    for (const terminal of terminals) {
      for (const state of this.byTerminal.get(terminal)?.values() ?? []) {
        if (!best || RANK[state] > RANK[best]) best = state;
      }
    }
    return best;
  }
}
