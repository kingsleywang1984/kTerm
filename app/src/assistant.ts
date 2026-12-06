import { insertSpacing } from "./plugins";

export type TranscriptEntry = { role: "user" | "assistant"; text: string; done: boolean };

const MAX_ENTRIES = 200;

export class Transcript {
  private list: (TranscriptEntry & { turn?: string })[] = [];

  user(text: string): void {
    this.push({ role: "user", text, done: true });
  }

  chunk(turn: string, text: string, done: boolean): void {
    const entry = this.list.find((e) => e.turn === turn && !e.done);
    if (entry) {
      entry.text += text;
      entry.done = done;
    } else if (text || !done) this.push({ role: "assistant", text, done, turn });
  }

  entries(): TranscriptEntry[] {
    return this.list.map(({ role, text, done }) => ({ role, text, done }));
  }

  private push(entry: TranscriptEntry & { turn?: string }): void {
    this.list.push(entry);
    if (this.list.length > MAX_ENTRIES) this.list.splice(0, this.list.length - MAX_ENTRIES);
  }
}

function withCodeSpans(text: string): Node[] {
  return text.split("`").map((part, i) => {
    if (i % 2 === 0) return document.createTextNode(part);
    const code = document.createElement("code");
    code.textContent = part;
    return code;
  });
}

export function renderEntries(el: HTMLElement, entries: TranscriptEntry[], prefix: string): void {
  el.replaceChildren(
    ...entries.map(({ role, text }) => {
      const entry = document.createElement("div");
      entry.className = `${prefix} ${role}`;
      entry.append(...withCodeSpans(text));
      return entry;
    }),
  );
  el.scrollTop = el.scrollHeight;
}

export class AssistantView {
  private readonly bar = document.createElement("div");
  private readonly drawer = document.createElement("div");
  private readonly input = document.createElement("input");
  private frame = 0;

  constructor(
    parent: HTMLElement,
    before: HTMLElement,
    private readonly transcript: Transcript,
    private readonly send: (text: string) => void,
    private readonly onClose: () => void,
    private readonly onChange: () => void,
  ) {
    this.bar.className = "assistant-bar";
    this.drawer.className = "assistant-drawer";
    this.input.placeholder = "Ask the assistant";
    const toggle = document.createElement("button");
    toggle.textContent = "Transcript";
    toggle.onclick = () => this.setDrawer(this.drawer.hidden === true);
    this.input.onkeydown = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        this.close();
      } else if (e.key === "Enter" && !e.isComposing) {
        e.preventDefault();
        this.submit();
      }
    };
    this.bar.append(this.input, toggle);
    this.bar.hidden = this.drawer.hidden = true;
    parent.insertBefore(this.drawer, before);
    parent.insertBefore(this.bar, before);
  }

  open(): void {
    this.bar.hidden = false;
    this.input.focus();
  }

  close(): void {
    if (this.bar.hidden) return;
    this.bar.hidden = true;
    this.setDrawer(false);
    this.input.blur();
    this.onClose();
  }

  insert(text: string): boolean {
    if (document.activeElement !== this.input) return false;
    const start = this.input.selectionStart ?? this.input.value.length;
    this.input.setRangeText(insertSpacing(text, /\S$/.test(this.input.value.slice(0, start))), start, this.input.selectionEnd ?? start, "end");
    return true;
  }

  chunk(turn: string, text: string, done: boolean): void {
    this.transcript.chunk(turn, text, done);
    this.frame ||= requestAnimationFrame(() => {
      this.frame = 0;
      this.renderDrawer();
      this.onChange();
    });
  }

  private submit(): void {
    const text = this.input.value.trim();
    if (!text) return;
    this.input.value = "";
    this.drawer.hidden = false;
    this.say(text);
  }

  say(text: string): void {
    this.transcript.user(text);
    this.renderDrawer();
    this.onChange();
    this.send(text);
  }

  private setDrawer(show: boolean): void {
    this.drawer.hidden = !show;
    this.renderDrawer();
  }

  private renderDrawer(): void {
    if (this.drawer.hidden) return;
    renderEntries(this.drawer, this.transcript.entries(), "assistant-entry");
  }
}
