import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { ptyAck, ptyKill, ptyResize, ptySpawn, ptyWrite } from "./api";

const ACK_DELAY_MS = 16;

export class TerminalTab {
  private readonly el: HTMLElement;
  private readonly term: Terminal;
  private readonly fitAddon = new FitAddon();
  private webgl?: WebglAddon;
  onOutput?: (bytes: Uint8Array) => void;
  onTitle?: (title: string) => void;
  onInput?: () => void;
  lastInput = 0;
  insertTail = false;
  private pendingAck = 0;
  private ackTimer?: ReturnType<typeof setTimeout>;

  constructor(readonly id: number, parent: HTMLElement) {
    this.el = document.createElement("div");
    this.el.className = "term";
    parent.appendChild(this.el);
    this.term = new Terminal({
      scrollback: 10000,
      fontFamily: "Menlo, monospace",
      fontSize: 13,
      theme: { background: "#1e1e1e" },
    });
    this.term.loadAddon(this.fitAddon);
    this.term.open(this.el);
    const typed = () => {
      this.insertTail = false;
      this.lastInput = Date.now();
      this.onInput?.();
    };
    this.el.addEventListener("keydown", typed, true);
    this.el.addEventListener("paste", typed, true);
    this.term.onData((data) => ptyWrite(id, data).catch(() => {}));
    this.term.onResize(({ cols, rows }) => ptyResize(id, cols, rows).catch(() => {}));
    this.term.onTitleChange((title) => this.onTitle?.(title));
  }

  start(cwd?: string): Promise<void> {
    return ptySpawn(this.id, this.term.cols, this.term.rows, cwd, (bytes) => {
      this.term.write(bytes, () => this.ack(bytes.length));
      this.onOutput?.(bytes);
    }).catch((e) => this.term.write(`\r\nFailed to start shell: ${e}\r\n`));
  }

  private ack(bytes: number): void {
    this.pendingAck += bytes;
    this.ackTimer ??= setTimeout(() => {
      ptyAck(this.id, this.pendingAck).catch(() => {});
      this.pendingAck = 0;
      this.ackTimer = undefined;
    }, ACK_DELAY_MS);
  }

  show(): void {
    this.el.classList.add("active");
    if (!this.webgl) {
      try {
        const webgl = new WebglAddon();
        webgl.onContextLoss(() => {
          webgl.dispose();
          if (this.webgl === webgl) this.webgl = undefined;
        });
        this.term.loadAddon(webgl);
        this.webgl = webgl;
      } catch {}
    }
    this.fit();
    if (!(document.activeElement instanceof HTMLInputElement)) this.term.focus();
  }

  hide(): void {
    this.el.classList.remove("active");
    this.webgl?.dispose();
    this.webgl = undefined;
  }

  fit(): void {
    this.fitAddon.fit();
  }

  focus(): void {
    this.term.focus();
  }

  get bracketedPaste(): boolean {
    return this.term.modes.bracketedPasteMode;
  }

  recentLines(n: number): string {
    const buffer = this.term.buffer.active;
    let end = buffer.length;
    while (end > 0 && !buffer.getLine(end - 1)?.translateToString(true)) end--;
    const lines: string[] = [];
    for (let y = Math.max(0, end - n); y < end; y++) lines.push(buffer.getLine(y)?.translateToString(true) ?? "");
    return lines.join("\n");
  }

  dispose(): void {
    clearTimeout(this.ackTimer);
    ptyKill(this.id);
    this.webgl?.dispose();
    this.term.dispose();
    this.el.remove();
  }
}
