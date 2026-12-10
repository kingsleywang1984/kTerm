import { renderEntries } from "./assistant";
import type { Transcript } from "./assistant";

const FOG_ENTRIES = 20;

export class FogView {
  private readonly root = document.createElement("div");
  private readonly conversation = document.createElement("div");

  constructor(
    parent: HTMLElement,
    private readonly transcript: Transcript,
  ) {
    this.root.className = "voice-fog";
    this.root.tabIndex = -1;
    this.root.onkeydown = (e) => {
      if (!e.metaKey) e.preventDefault();
    };
    this.conversation.className = "voice-conversation";
    const listening = document.createElement("div");
    listening.className = "voice-listening";
    listening.textContent = "Listening";
    this.root.append(this.conversation, listening);
    this.root.hidden = true;
    parent.append(this.root);
  }

  get focused(): boolean {
    return document.activeElement === this.root;
  }

  fade(seconds: number | undefined): void {
    this.root.classList.toggle("fading", seconds !== undefined);
    this.root.style.transitionDuration = seconds === undefined ? "" : `${seconds}s`;
  }

  enter(): void {
    this.root.hidden = false;
    this.render();
    if (!(document.activeElement instanceof HTMLInputElement)) this.focus();
  }

  exit(): void {
    this.root.hidden = true;
  }

  focus(): void {
    this.root.focus();
  }

  render(): void {
    if (this.root.hidden) return;
    renderEntries(this.conversation, this.transcript.entries().slice(-FOG_ENTRIES), "voice-entry");
  }
}
