import { DiffTarget, FileChange, diffSummary, diffVersions } from "./api";
import { CollapsiblePanel } from "./resizer";
import { DiffMode, ReviewEditor, loadLanguage } from "./review-editor";

const MODE_KEY = "kterm.diffMode";

function readMode(): DiffMode {
  try {
    return localStorage.getItem(MODE_KEY) === "inline" ? "inline" : "split";
  } catch {
    return "split";
  }
}

const STATUS_LETTER = { added: "A", modified: "M", deleted: "D", renamed: "R" } as const;

export class DiffView {
  private readonly el: HTMLElement;
  private readonly files: HTMLElement;
  private readonly patch: HTMLElement;
  private readonly filesPanel: CollapsiblePanel;
  private readonly modeButton: HTMLButtonElement;
  private editor?: ReviewEditor;
  private mode: DiffMode = readMode();
  private request = 0;

  constructor(parent: HTMLElement, private readonly target: DiffTarget | undefined, title: string) {
    this.el = document.createElement("div");
    this.el.className = "diff-view";
    this.el.tabIndex = -1;
    this.el.innerHTML = `
      <header><span class="diff-title"></span><span class="diff-count"></span><button class="diff-mode"></button></header>
      <div class="diff-body"><ul class="diff-files"></ul><div class="resize-handle"></div><div class="diff-patch"></div></div>`;
    this.el.querySelector(".diff-title")!.textContent = title;
    this.files = this.el.querySelector(".diff-files")!;
    this.patch = this.el.querySelector(".diff-patch")!;
    this.modeButton = this.el.querySelector(".diff-mode")!;
    this.modeButton.onclick = () => this.toggleMode();
    this.showMode();
    this.el.addEventListener("keydown", (e) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "]") this.editor?.next();
      else if (e.key === "[") this.editor?.previous();
      else return;
      e.preventDefault();
    });
    parent.appendChild(this.el);
    this.filesPanel = new CollapsiblePanel(this.el.querySelector(".resize-handle")!, this.files, 150, 800);
    this.el.focus();
    this.refresh();
  }

  toggleFiles(): void {
    this.filesPanel.toggle();
  }

  dispose(): void {
    this.request++;
    this.editor?.destroy();
    this.el.remove();
  }

  private toggleMode(): void {
    this.mode = this.mode === "split" ? "inline" : "split";
    try {
      localStorage.setItem(MODE_KEY, this.mode);
    } catch {}
    this.showMode();
    this.editor?.setMode(this.mode);
  }

  private showMode(): void {
    this.modeButton.textContent = this.mode === "split" ? "Inline" : "Side by side";
  }

  async refresh(): Promise<void> {
    const request = ++this.request;
    this.files.replaceChildren();
    if (!this.target) return this.message("Not a git repository");
    this.message("Loading…");
    try {
      const changes = await diffSummary(this.target);
      if (request !== this.request) return;
      this.el.querySelector(".diff-count")!.textContent = `${changes.length} files`;
      if (changes.length === 0) return this.message("No changes");
      changes.forEach((change) => this.files.appendChild(this.fileItem(change)));
      this.select(changes[0], this.files.firstElementChild as HTMLElement);
    } catch (e) {
      if (request === this.request) this.message(String(e));
    }
  }

  private fileItem(change: FileChange): HTMLElement {
    const li = document.createElement("li");
    li.innerHTML = `<span class="status ${change.status}"></span><span class="path"></span><span class="stat"></span>`;
    li.querySelector(".status")!.textContent = STATUS_LETTER[change.status];
    li.querySelector(".path")!.textContent = change.path;
    li.querySelector(".path")!.setAttribute("title", change.oldPath ? `${change.oldPath} → ${change.path}` : change.path);
    li.querySelector(".stat")!.textContent = change.binary ? "bin" : `+${change.additions} −${change.deletions}`;
    li.onclick = () => this.select(change, li);
    return li;
  }

  private async select(change: FileChange, li: HTMLElement): Promise<void> {
    this.files.querySelectorAll("li").forEach((item) => item.classList.toggle("selected", item === li));
    const request = ++this.request;
    if (change.binary) return this.message("Binary file");
    if (change.additions + change.deletions === 0) return this.message("No content changes");
    this.message("Loading…");
    try {
      const [versions, language] = await Promise.all([diffVersions(this.target!, change.path, change.oldPath), loadLanguage(change.path)]);
      if (request !== this.request) return;
      if (versions.truncated) return this.message("Diff too large to display");
      if (versions.binary) return this.message("Binary file");
      const [before, after] = [versions.old ?? "", versions.new ?? ""];
      const lf = (text: string) => text.replace(/\r\n?/g, "\n");
      if (before === after) return this.message("No content changes");
      if (lf(before) === lf(after)) return this.message("Only line endings changed");
      this.patch.replaceChildren();
      this.editor = new ReviewEditor(this.patch, before, after, language, this.mode);
    } catch (e) {
      if (request === this.request) this.message(String(e));
    }
  }

  private message(text: string): void {
    this.editor?.destroy();
    this.editor = undefined;
    const p = document.createElement("p");
    p.className = "diff-message";
    p.textContent = text;
    this.patch.replaceChildren(p);
  }
}
