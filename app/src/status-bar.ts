import { TabInfo, statusParts } from "./tabs";

export class StatusBar {
  home = "";

  constructor(private readonly el: HTMLElement) {}

  render(tab: TabInfo | undefined, extras: string[] = []): void {
    const parts = [...(tab ? statusParts(tab, this.home) : []), ...extras.filter(Boolean)];
    this.el.replaceChildren(
      ...parts.map((text) => {
        const span = document.createElement("span");
        span.textContent = text;
        return span;
      }),
    );
  }
}
