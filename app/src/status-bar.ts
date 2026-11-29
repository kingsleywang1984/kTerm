import { TabInfo, statusParts } from "./tabs";

export type StatusItem = { label: string; percent?: number; level: "ok" | "info" | "accent" | "warn" | "critical"; hint?: string };
export type PluginStatus = string | StatusItem[];
export type NamedStatus = { name: string; status: PluginStatus };

function span(className: string, text = ""): HTMLElement {
  const el = document.createElement("span");
  el.className = className;
  el.textContent = text;
  return el;
}

function value({ percent }: StatusItem): string {
  return percent === undefined ? "" : `${Math.round(percent)}%`;
}

function itemText(item: StatusItem): string {
  return [item.label, value(item), item.hint ?? ""].filter(Boolean).join(" ");
}

function itemElement(item: StatusItem): HTMLElement {
  const el = span(`item ${item.level}`);
  const ring = span("ring");
  ring.style.setProperty("--p", String(Math.round(item.percent ?? 0)));
  el.append(ring, span("label", item.label));
  if (item.percent !== undefined) el.append(span("value", value(item)));
  if (item.hint) el.append(span("hint", item.hint));
  return el;
}

function statusElements(statuses: PluginStatus[]): HTMLElement[] {
  return statuses.flatMap((s) => (typeof s === "string" ? [span("", s)] : s.map(itemElement)));
}

function statusText(statuses: PluginStatus[]): string[] {
  return statuses.flatMap((s) => (typeof s === "string" ? [s] : s.map(itemText)));
}

export class StatusBar {
  home = "";

  constructor(private readonly el: HTMLElement) {}

  render(tab: TabInfo | undefined, notices: string[], local: PluginStatus[], global: NamedStatus[]): void {
    const left = [...(tab ? statusParts(tab, this.home) : []), ...notices].map((text) => span("", text));
    const grouped = global.filter((g) => typeof g.status !== "string").length > 1;
    const globalEls = global.flatMap(({ name, status }, i) => [
      ...(grouped && i > 0 ? [span("separator")] : []),
      ...(grouped && typeof status !== "string" ? [span("group", name)] : []),
      ...statusElements([status]),
    ]);
    const localEls = statusElements(local);
    const separator = localEls.length && globalEls.length ? [span("separator")] : [];
    this.el.replaceChildren(...left, span("spacer"), ...localEls, ...separator, ...globalEls);
    this.el.title = [...statusText(local), ...statusText(global.map((g) => g.status))].join(" · ");
  }
}
