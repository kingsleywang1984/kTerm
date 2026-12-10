import type { SavedSession, SavedTab } from "./api";

export type ResumeInfo = { cwd: string; command: string[] };
type Entry = SavedTab & { at: number };

export class ResumeMap {
  private readonly entries = new Map<number, Map<string, Entry>>();

  get empty(): boolean {
    return this.entries.size === 0;
  }

  report(plugin: string, terminal: number, info: ResumeInfo | null, now: number): void {
    const byPlugin = this.entries.get(terminal) ?? new Map<string, Entry>();
    if (info) byPlugin.set(plugin, { plugin, cwd: info.cwd, command: info.command, title: null, at: now });
    else byPlugin.delete(plugin);
    if (byPlugin.size) this.entries.set(terminal, byPlugin);
    else this.entries.delete(terminal);
  }

  restored(terminal: number, tab: SavedTab): void {
    this.entries.set(terminal, new Map([[tab.plugin, { ...tab, at: -Infinity }]]));
  }

  dropUnconfirmed(): void {
    for (const [terminal, byPlugin] of [...this.entries]) {
      for (const entry of byPlugin.values()) if (entry.at === -Infinity) this.report(entry.plugin, terminal, null, 0);
    }
  }

  forgetTerminal(terminal: number): void {
    this.entries.delete(terminal);
  }

  latest(terminal: number, active: ReadonlySet<string>): Entry | undefined {
    const all = [...(this.entries.get(terminal)?.values() ?? [])].filter((e) => active.has(e.plugin));
    return all.reduce<Entry | undefined>((best, e) => (best && best.at >= e.at ? best : e), undefined);
  }
}

export function snapshot(workspaces: { name?: string; tabs: { id: number; key: string; title?: string }[] }[], map: ResumeMap, active: ReadonlySet<string>): SavedSession {
  return {
    version: 1,
    workspaces: workspaces
      .map((ws) => ({
        name: ws.name ?? null,
        tabs: ws.tabs.flatMap((tab) => {
          const entry = map.latest(tab.id, active);
          return entry ? [{ plugin: entry.plugin, cwd: entry.cwd, command: entry.command, title: tab.title ?? null, key: tab.key }] : [];
        }),
      }))
      .filter((ws) => ws.tabs.length > 0),
  };
}

export function quote(arg: string): string {
  return `'${arg.replace(/'/g, "'\\''")}'`;
}

export function commandLine([program, ...args]: string[]): string {
  return [/^[A-Za-z0-9._/+-]+$/.test(program) ? program : quote(program), ...args.map(quote)].join(" ");
}

export function onFirstOutput(tab: { onOutput?: (bytes: Uint8Array) => void }, run: () => void, fallbackMs = 1000): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const once = () => {
    clearTimeout(timer);
    tab.onOutput = undefined;
    run();
  };
  tab.onOutput = once;
  return () => {
    if (tab.onOutput === once) timer = setTimeout(once, fallbackMs);
  };
}
