import { DiffTarget, Repo, changedWorktrees, gitTargets, knownRepos } from "./api";
import type { Pin } from "./tabs";

type Entry = { key: string; target: DiffTarget; label: string; current?: boolean; files?: number };
type Pinned = { main: string; entry: Entry };

const basename = (path: string) => path.split("/").filter(Boolean).pop() ?? path;

export function groupEntries(
  activeRepo: string | undefined,
  results: Map<string, Entry[]>,
  pinned?: Pinned,
): { name: string; entries: Entry[] }[] {
  const pin = pinned?.entry;
  const isPin = (main: string, e: Entry) =>
    !!pin &&
    (e.key === pin.key ||
      (main === pinned.main && e.target.kind === "branch" && pin.target.kind === "branch" && e.target.branch === pin.target.branch));
  const groups = new Map([...results].map(([main, entries]) => [main, entries.map((e) => (isPin(main, e) ? { ...e, key: pin!.key } : e))]));
  if (pinned && ![...results].some(([main, entries]) => entries.some((e) => isPin(main, e))))
    groups.set(pinned.main, [...(groups.get(pinned.main) ?? []), pinned.entry]);
  return [...groups]
    .filter(([, entries]) => entries.length > 0)
    .map(([main, entries]) => ({ active: main === activeRepo, name: basename(main), entries }))
    .sort((a, b) => Number(b.active) - Number(a.active) || a.name.localeCompare(b.name))
    .map(({ name, entries }) => ({ name, entries }));
}

function entry(target: DiffTarget, label: string, files?: number, current?: boolean): Entry {
  return { key: JSON.stringify(target), target, label, files, current };
}

function repoOf(repos: Repo[], pin: Pin): string | undefined {
  const dir = pin.target.kind === "workTree" ? pin.target.dir : pin.target.root;
  return repos.find((r) => dir === r.main || dir.startsWith(`${r.main}/`))?.main;
}

export class GitPanel {
  private readonly el: HTMLElement;
  private readonly list: HTMLElement;
  private selectedKey: string;
  private readonly results = new Map<string, Entry[]>();
  private activeRepo: string | undefined;
  private pinned: Pinned | undefined;
  private pending = 0;
  private error: string | undefined;

  constructor(
    parent: HTMLElement,
    private readonly root: string | undefined,
    current: Pin | undefined,
    private readonly onPick: (pin: Pin | undefined) => void,
  ) {
    this.el = document.createElement("div");
    this.el.className = "git-panel";
    this.el.tabIndex = -1;
    this.el.innerHTML = `<div class="git-panel-box"><header>Worktrees &amp; branches</header><ul></ul></div>`;
    this.list = this.el.querySelector("ul")!;
    this.el.onkeydown = (e) => this.onKey(e);
    parent.appendChild(this.el);
    this.el.focus();
    this.selectedKey = current ? JSON.stringify(current.target) : "";
    this.load(root, current);
    this.render();
  }

  dispose(): void {
    this.el.remove();
  }

  private load(root: string | undefined, pin: Pin | undefined): void {
    const targets = root ? gitTargets(root) : Promise.resolve([]);
    this.track(
      targets.then((targets) => {
        this.activeRepo = targets.find((t) => t.worktree)?.worktree ?? undefined;
        if (this.activeRepo && root)
          this.add(this.activeRepo, targets.filter((t) => !t.worktree).map((t) => entry({ kind: "branch", root, branch: t.branch! }, t.branch!)), false);
      }),
    );
    this.track(
      Promise.all([knownRepos(), targets.catch(() => [])]).then(([repos, targets]) => {
        if (pin) {
          const pinRoot = pin.target.kind === "workTree" ? pin.target.dir : pin.target.root;
          this.pinned = { main: repoOf(repos, pin) ?? this.activeRepo ?? pinRoot, entry: entry(pin.target, pin.label) };
        }
        const current = targets.find((t) => t.isCurrent)?.worktree;
        for (const repo of repos) {
          this.track(
            changedWorktrees(repo.id).then((changed) =>
              this.add(
                repo.main,
                changed.map((w) => entry({ kind: "workTree", dir: w.path }, w.branch ?? basename(w.path), w.files, w.path === current)),
                true,
              ),
            ),
          );
        }
      }),
    );
  }

  private add(main: string, entries: Entry[], first: boolean): void {
    const existing = this.results.get(main) ?? [];
    this.results.set(main, first ? [...entries, ...existing] : [...existing, ...entries]);
  }

  private track(request: Promise<void>): void {
    this.pending++;
    request
      .catch((e) => (this.error = String(e)))
      .finally(() => {
        this.pending--;
        this.render();
      });
  }

  private render(): void {
    const groups = groupEntries(this.activeRepo, this.results, this.pinned);
    const rows = [this.item("", "Follow terminal directory", "unpin this tab", undefined)];
    if (!this.root) rows.push(this.row("message", "Not a git repository"));
    for (const group of groups) {
      rows.push(this.row("group", group.name));
      for (const e of group.entries) {
        const where = e.target.kind === "workTree" ? e.target.dir : "no worktree";
        rows.push(
          this.item(
            e.key,
            e.current ? `${e.label} (current)` : e.label,
            e.files === undefined ? where : `${where} · ${e.files} ${e.files === 1 ? "file" : "files"}`,
            { target: e.target, label: e.label },
          ),
        );
      }
    }
    if (this.pending > 0) rows.push(this.row("message", "Loading…"));
    else if (this.error) rows.push(this.row("message", this.error));
    else if (groups.length === 0) rows.push(this.row("message", "No changes"));
    this.list.replaceChildren(...rows);
    const items = this.items();
    this.mark(items.find((li) => li.dataset.key === this.selectedKey) ?? items[0]);
  }

  private item(key: string, name: string, where: string, pin: Pin | undefined): HTMLElement {
    const li = document.createElement("li");
    li.dataset.key = key;
    li.innerHTML = `<span class="name"></span><span class="where"></span>`;
    li.querySelector(".name")!.textContent = name;
    li.querySelector(".where")!.textContent = where;
    li.onclick = () => this.onPick(pin);
    return li;
  }

  private row(className: string, text: string): HTMLElement {
    const li = document.createElement("li");
    li.className = className;
    li.textContent = text;
    return li;
  }

  private items(): HTMLElement[] {
    return [...this.list.querySelectorAll<HTMLElement>("li[data-key]")];
  }

  private onKey(e: KeyboardEvent): void {
    const items = this.items();
    const index = items.findIndex((li) => li.classList.contains("selected"));
    if (e.key === "ArrowDown") this.move(items[Math.min(index + 1, items.length - 1)]);
    else if (e.key === "ArrowUp") this.move(items[Math.max(index - 1, 0)]);
    else if (e.key === "Enter") items[index]?.click();
    else return;
    e.preventDefault();
  }

  private move(li: HTMLElement): void {
    this.selectedKey = li.dataset.key!;
    this.mark(li);
  }

  private mark(li: HTMLElement): void {
    for (const item of this.items()) item.classList.toggle("selected", item === li);
    li.scrollIntoView({ block: "nearest" });
  }
}
