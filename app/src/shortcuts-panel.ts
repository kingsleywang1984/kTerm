import type { ShortcutEntry } from "./shortcuts";

export class ShortcutsPanel {
  private readonly el: HTMLElement;
  private readonly previousFocus = document.activeElement;

  constructor(parent: HTMLElement, entries: ShortcutEntry[], configPath: string, cliHint: boolean) {
    this.el = document.createElement("div");
    this.el.className = "shortcuts-panel";
    this.el.innerHTML = `<div class="shortcuts-box"><header>Shortcuts</header><ul></ul><footer></footer></div>`;
    const list = this.el.querySelector("ul")!;
    list.tabIndex = -1;
    list.replaceChildren(
      ...entries.map(({ id, label, key }) => {
        const li = document.createElement("li");
        li.innerHTML = `<span class="label"></span><span class="action"></span><kbd></kbd>`;
        li.querySelector(".label")!.textContent = label;
        li.querySelector(".action")!.textContent = id;
        li.querySelector("kbd")!.textContent = key;
        return li;
      }),
    );
    this.el.querySelector("footer")!.textContent = [configPath && `Customize in ${configPath}`, cliHint && "Plugins: kterm plugins"].filter(Boolean).join(" · ");
    parent.appendChild(this.el);
    list.focus();
  }

  dispose(): void {
    this.el.remove();
    if (this.previousFocus instanceof HTMLElement) this.previousFocus.focus();
  }
}
