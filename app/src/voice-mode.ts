import type { StartupConfig } from "./api";

const EDGE_PUNCTUATION = /^[\s\p{P}]+|[\s\p{P}]+$/gu;
const LEADING_PUNCTUATION = /^[\s\p{P}]+/u;

function normalise(text: string): string {
  return text.replace(EDGE_PUNCTUATION, "").toLowerCase();
}

export function wake(text: string, names: string[]): string | undefined {
  const spoken = text.replace(LEADING_PUNCTUATION, "");
  const lower = spoken.toLowerCase();
  for (const name of names.map(normalise).filter(Boolean)) {
    if (!lower.startsWith(name)) continue;
    const rest = spoken.slice(name.length);
    if (!/^[a-z0-9]/i.test(rest)) return rest.replace(LEADING_PUNCTUATION, "").trim();
  }
  return undefined;
}

export function isEnd(text: string, phrases: string[]): boolean {
  const spoken = normalise(text);
  return phrases.some((phrase) => normalise(phrase) === spoken);
}

const FADE_SECONDS = 20;

export class IdleTimer {
  private readonly fade: number;
  private streaming = false;
  private speaking = false;
  private confirming = false;
  private timers: ReturnType<typeof setTimeout>[] = [];

  constructor(
    private readonly seconds: number,
    private readonly onFade: (seconds: number | undefined) => void,
    private readonly onExpire: () => void,
  ) {
    this.fade = Math.min(FADE_SECONDS, seconds / 2);
  }

  activity(): void {
    this.stop();
    if (this.streaming || this.speaking || this.confirming) return;
    this.timers = [setTimeout(() => this.onFade(this.fade), (this.seconds - this.fade) * 1000), setTimeout(this.onExpire, this.seconds * 1000)];
  }

  reply(done: boolean): void {
    if (!done && this.streaming) return;
    this.streaming = !done;
    this.activity();
  }

  speech(active: boolean): void {
    this.speaking = active;
    this.activity();
  }

  confirmation(active: boolean): void {
    if (active === this.confirming) return;
    this.confirming = active;
    this.activity();
  }

  stop(): void {
    this.timers.forEach(clearTimeout);
    this.timers = [];
    this.onFade(undefined);
  }
}

type Fog = { enter(): void; exit(): void; fade(seconds: number | undefined): void; focus(): void; render(): void };

export class VoiceSession {
  private idle: IdleTimer | undefined;
  private terminal: number | undefined;
  private source: string | undefined;

  constructor(
    private readonly fog: Fog,
    private readonly send: (text: string) => void,
    private readonly restore: (terminal: number | undefined) => void,
    private readonly onMode: (active: boolean) => void,
    private readonly pending: () => ((ok: boolean) => void) | undefined,
    private readonly settled: () => boolean,
  ) {}

  get active(): boolean {
    return this.idle !== undefined;
  }

  get confirming(): boolean {
    return this.active && this.pending() !== undefined;
  }

  route(text: string, settings: StartupConfig["voice"], terminal: number | undefined, source: string): boolean {
    if (!settings) return false;
    if (this.idle) {
      this.source = source;
      const ok = isEnd(text, settings.confirmPhrases) ? true : isEnd(text, settings.cancelPhrases) ? false : undefined;
      if (ok !== undefined && this.answer(ok)) return true;
      if (isEnd(text, settings.endPhrases) && (ok === undefined || !this.confirming)) this.exit();
      else {
        this.idle.activity();
        this.send(text);
      }
      return true;
    }
    const rest = wake(text, [settings.name, ...settings.aliases]);
    if (rest === undefined) return false;
    this.source = source;
    this.terminal = terminal;
    this.idle = new IdleTimer(settings.idleSeconds, (seconds) => this.fog.fade(seconds), () => this.exit());
    this.idle.confirmation(this.pending() !== undefined);
    this.idle.activity();
    this.fog.enter();
    this.onMode(true);
    if (rest) this.send(rest);
    return true;
  }

  reply(done: boolean): void {
    this.idle?.reply(done);
  }

  speech(active: boolean): void {
    this.idle?.speech(active);
  }

  confirmation(active: boolean): void {
    this.idle?.confirmation(active);
  }

  answer(ok: boolean): boolean {
    const answer = this.idle && this.settled() && this.pending();
    if (!answer) return false;
    answer(ok);
    return true;
  }

  focus(): void {
    this.fog.focus();
  }

  render(): void {
    this.fog.render();
  }

  exitFrom(source: string): void {
    if (source === this.source) this.exit();
  }

  exit(): boolean {
    if (!this.idle) return false;
    this.idle.stop();
    this.idle = undefined;
    this.fog.exit();
    this.onMode(false);
    this.restore(this.terminal);
    return true;
  }
}
