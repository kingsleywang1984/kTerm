import { TabInfo, statusParts } from "./tabs";

export class StatusBar {
  home = "";

  constructor(private readonly el: HTMLElement) {}

  render(tab: TabInfo | undefined, voice = ""): void {
    const parts = tab ? statusParts(tab, this.home) : [];
    if (voice) parts.push(voice);
    this.el.replaceChildren(
      ...parts.map((text) => {
        const span = document.createElement("span");
        span.textContent = text;
        return span;
      }),
    );
  }
}
