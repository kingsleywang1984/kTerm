import { tabTitle } from "./tabs";
import { Workspace, workspaceName } from "./workspaces";

export type Level = "allow" | "direct" | "ask" | "deny";
export type Permissions = Record<string, Record<string, Level>>;
export type Outcome = "allowed" | "confirmed" | "cancelled" | "denied" | "error";

export type TerminalInfo = {
  terminal: number;
  key: string;
  workspace: number;
  workspaceName: string;
  title: string;
  cwd?: string;
  branch?: string;
  active: boolean;
  looking: boolean;
  agent?: string;
  state?: string;
  detail?: string;
};

export type CallHost = {
  level(action: string): Level;
  list(): TerminalInfo[];
  output(terminal: number, lines: number): string | undefined;
  focus(terminal: number): boolean;
  open(cwd?: string, workspace?: number): Promise<number>;
  send(terminal: number, text: string): Promise<boolean>;
  interrupt(terminal: number): Promise<boolean>;
  run(command: string, cwd?: string, workspace?: number): Promise<number>;
  close(terminal: number): Promise<boolean>;
  hasTerminal(terminal: number): boolean;
  hasWorkspace(workspace: number): boolean;
  bracketedPaste(terminal: number): boolean | undefined;
  typingIn(terminal: number): boolean;
  confirm(text: string): Promise<boolean>;
  confirmPending(): boolean;
  pending(id: number): void;
  typing(): boolean;
  isAssistant(): boolean;
};

export type Call = { id: number; action: string; args: Record<string, unknown>; direct?: boolean };
export type CallResult = { id: number; ok: boolean; value?: unknown; error?: string; outcome: Outcome };

const MAX_LINES = 200;
const DEFAULT_LINES = 50;

export function levelFor(permissions: Permissions, plugin: string, action: string): Level {
  const level = permissions[plugin]?.[action];
  return level === "allow" || level === "direct" || level === "ask" || level === "deny" ? level : "deny";
}

function integer(value: unknown, name: string): number {
  if (!Number.isInteger(value)) throw new Error(`${name} must be an integer`);
  return value as number;
}

function optional<T>(value: unknown, check: (v: unknown) => T): T | undefined {
  return value === undefined ? undefined : check(value);
}

function text(value: unknown, name: string): string {
  if (typeof value !== "string") throw new Error(`${name} must be a string`);
  return value;
}

function printable(value: string, name: string, allowed = ""): string {
  if ([...value].some((c) => /[\x00-\x1f\x7f-\x9f]/.test(c) && !allowed.includes(c))) throw new Error(`${name} contains control characters`);
  return value;
}

function lineCount(value: unknown): number {
  const n = Math.floor(Number(value ?? DEFAULT_LINES));
  return Number.isNaN(n) ? DEFAULT_LINES : Math.min(MAX_LINES, Math.max(1, n));
}

function existing<T>(value: T | undefined | false): T {
  if (value === undefined || value === false) throw new Error("no such terminal");
  return value;
}

type Action<A> = {
  parse(args: Record<string, unknown>): A;
  describe(args: A, list: TerminalInfo[]): string;
  check?(args: A, host: CallHost): void;
  run(args: A, host: CallHost): unknown;
};

const action = <A>(a: Action<A>) => a as Action<unknown>;

type Place = { cwd?: string; workspace?: number };

function place(args: Record<string, unknown>): Place {
  const cwd = optional(args.cwd, (v) => text(v, "cwd"));
  if (cwd !== undefined && !cwd.startsWith("/")) throw new Error("cwd must be an absolute path");
  return { cwd, workspace: optional(args.workspace, (v) => integer(v, "workspace")) };
}

function terminalName(terminal: number, list: TerminalInfo[]): string {
  const info = existing(list.find((t) => t.terminal === terminal));
  const tab = list.filter((t) => t.workspace === info.workspace).indexOf(info) + 1;
  return `${info.workspaceName} / ${info.title} (tab ${tab})`;
}

function placeName({ cwd, workspace }: Place, list: TerminalInfo[]): string {
  if (workspace === undefined) return cwd ?? "a new workspace";
  const name = list.find((t) => t.workspace === workspace)?.workspaceName;
  if (name === undefined) throw new Error("no such workspace");
  return cwd ? `${cwd} in ${name}` : name;
}

function terminalExists<A extends { terminal: number }>({ terminal }: A, host: CallHost): void {
  if (!host.hasTerminal(terminal)) throw new Error("no such terminal");
}

function workspaceExists<A extends Place>({ workspace }: A, host: CallHost): void {
  if (workspace !== undefined && !host.hasWorkspace(workspace)) throw new Error("no such workspace");
}

function sendable({ terminal, text }: { terminal: number; text: string }, host: CallHost): void {
  if (host.typingIn(terminal)) throw new Error("user is typing in that terminal");
  if (/[\n\t]/.test(text) && host.bracketedPaste(terminal) === false) throw new Error("terminal does not accept newlines or tabs");
}

function located(terminal: number, host: CallHost): { terminal: number; key?: string } {
  return { terminal, key: host.list().find((t) => t.terminal === terminal)?.key };
}

const target = (args: Record<string, unknown>) => ({ terminal: integer(args.terminal, "terminal") });

const ACTIONS = new Map<string, Action<unknown>>([
  ["terminals.list", action({ parse: () => ({}), describe: () => "List terminals", run: (_, host) => host.list() })],
  [
    "terminals.output",
    action({
      parse: (args) => ({ terminal: integer(args.terminal, "terminal"), lines: lineCount(args.lines) }),
      describe: ({ terminal, lines }, list) => `Read ${lines} lines of ${terminalName(terminal, list)}`,
      check: terminalExists,
      run: ({ terminal, lines }, host) => existing(host.output(terminal, lines)),
    }),
  ],
  [
    "terminals.focus",
    action({
      parse: target,
      describe: ({ terminal }, list) => `Focus ${terminalName(terminal, list)}`,
      check: terminalExists,
      run: ({ terminal }, host) => existing(host.focus(terminal)),
    }),
  ],
  [
    "terminals.open",
    action({
      parse: place,
      describe: (args, list) => `Open a terminal in ${placeName(args, list)}`,
      check: workspaceExists,
      run: ({ cwd, workspace }, host) => host.open(cwd, workspace),
    }),
  ],
  [
    "terminals.send",
    action({
      parse: (args) => ({ ...target(args), text: printable(text(args.text, "text"), "text", "\n\t") }),
      describe: ({ terminal, text }, list) => `Send to ${terminalName(terminal, list)}: ${text}`,
      check: (args, host) => {
        terminalExists(args, host);
        sendable(args, host);
      },
      run: async (args, host) => {
        sendable(args, host);
        existing(await host.send(args.terminal, args.text));
        return located(args.terminal, host);
      },
    }),
  ],
  [
    "terminals.interrupt",
    action({
      parse: target,
      describe: ({ terminal }, list) => `Interrupt ${terminalName(terminal, list)}`,
      check: terminalExists,
      run: async ({ terminal }, host) => existing(await host.interrupt(terminal)),
    }),
  ],
  [
    "terminals.run",
    action({
      parse: (args) => ({ ...place(args), command: printable(text(args.command, "command"), "command") }),
      describe: ({ command, ...where }, list) => `Run in ${placeName(where, list)}: ${command}`,
      check: workspaceExists,
      run: async ({ command, cwd, workspace }, host) => located(await host.run(command, cwd, workspace), host),
    }),
  ],
  [
    "terminals.close",
    action({
      parse: target,
      describe: ({ terminal }, list) => `Close ${terminalName(terminal, list)}`,
      check: terminalExists,
      run: async ({ terminal }, host) => existing(await host.close(terminal)),
    }),
  ],
]);

function agentTarget(args: unknown, host: CallHost): boolean {
  const { terminal } = args as { terminal?: number };
  return terminal === undefined || host.list().find((t) => t.terminal === terminal)?.agent !== undefined;
}

const MOVES_FOCUS = new Set(["terminals.focus", "terminals.open", "terminals.run"]);

export async function handleCall(plugin: string, call: Call, host: CallHost): Promise<CallResult> {
  const { id, action, args } = call;
  const handler = ACTIONS.get(action);
  if (!handler) return { id, ok: false, error: `unknown action ${action}`, outcome: "error" };
  const configured = host.level(action);
  if (configured === "deny") return { id, ok: false, error: "not permitted", outcome: "denied" };
  try {
    const parsed = handler.parse(args);
    handler.check?.(parsed, host);
    const level = configured === "direct" ? (call.direct === true && host.isAssistant() && agentTarget(parsed, host) ? "allow" : "ask") : configured;
    if (MOVES_FOCUS.has(action) && host.typing()) return { id, ok: false, error: "user is typing", outcome: "error" };
    if (level === "ask") {
      if (host.confirmPending()) return { id, ok: false, error: "another confirmation is pending", outcome: "denied" };
      const answer = host.confirm(`${plugin}: ${handler.describe(parsed, host.list())}`);
      host.pending(id);
      if (!(await answer)) {
        return { id, ok: false, error: "cancelled by user", outcome: "cancelled" };
      }
    }
    return { id, ok: true, value: await handler.run(parsed, host), outcome: level === "ask" ? "confirmed" : "allowed" };
  } catch (e) {
    return { id, ok: false, error: e instanceof Error ? e.message : String(e), outcome: "error" };
  }
}

export type AgentState = { agent: string; state: string; detail?: string };

export function lookingAt(terminal: number | undefined, { focused, fog }: { focused: boolean; fog: boolean }): number | undefined {
  return focused && !fog ? terminal : undefined;
}

export function terminalInfos(workspaces: Workspace[], active: number | undefined, looking: number | undefined, agents: Map<number, AgentState>): TerminalInfo[] {
  return workspaces.flatMap((ws) =>
    ws.tabs.list().map((tab) => {
      const agent = agents.get(tab.id);
      return {
        terminal: tab.id,
        key: tab.key,
        workspace: ws.id,
        workspaceName: workspaceName(ws),
        title: tabTitle(tab),
        cwd: tab.cwd,
        branch: tab.branch,
        active: tab.id === active,
        looking: tab.id === looking,
        agent: agent?.agent,
        state: agent?.state,
        detail: agent?.detail,
      };
    }),
  );
}
