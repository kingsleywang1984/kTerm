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
    const typed = () => (this.insertTail = false);
    this.el.addEventListener("keydown", typed, true);
    this.el.addEventListener("paste", typed, true);
    this.term.onData((data) => ptyWrite(id, data).catch(() => {}));
    this.term.onResize(({ cols, rows }) => ptyResize(id, cols, rows).catch(() => {}));
    this.term.onTitleChange((title) => this.onTitle?.(title));
  }

  start(): Promise<void> {
    return ptySpawn(this.id, this.term.cols, this.term.rows, (bytes) => {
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
    this.term.focus();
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

  dispose(): void {
    clearTimeout(this.ackTimer);
    ptyKill(this.id);
    this.webgl?.dispose();
    this.term.dispose();
    this.el.remove();
  }
}
