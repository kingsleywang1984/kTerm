import { tabTitle } from "./tabs";
import { Workspace, workspaceName } from "./workspaces";

export type Level = "allow" | "ask" | "deny";
export type Permissions = Record<string, Record<string, Level>>;
export type Outcome = "allowed" | "confirmed" | "cancelled" | "denied" | "error";

export type TerminalInfo = {
  terminal: number;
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
  confirm(text: string): Promise<boolean>;
  confirmPending(): boolean;
  typing(): boolean;
};

export type Call = { id: number; action: string; args: Record<string, unknown> };
export type CallResult = { id: number; ok: boolean; value?: unknown; error?: string; outcome: Outcome };

const MAX_LINES = 200;
const DEFAULT_LINES = 50;

export function levelFor(permissions: Permissions, plugin: string, action: string): Level {
  const level = permissions[plugin]?.[action];
  return level === "allow" || level === "ask" || level === "deny" ? level : "deny";
}

function integer(value: unknown, name: string): number {
  if (!Number.isInteger(value)) throw new Error(`${name} must be an integer`);
  return value as number;
}

function optional<T>(value: unknown, check: (v: unknown) => T): T | undefined {
  return value === undefined ? undefined : check(value);
}

function text(value: unknown): string {
  if (typeof value !== "string") throw new Error("cwd must be a string");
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

type Action<A> = { parse(args: Record<string, unknown>): A; run(args: A, host: CallHost): unknown };

const action = <A>(a: Action<A>) => a as Action<unknown>;

const ACTIONS = new Map<string, Action<unknown>>([
  ["terminals.list", action({ parse: () => ({}), run: (_, host) => host.list() })],
  [
    "terminals.output",
    action({
      parse: (args) => ({ terminal: integer(args.terminal, "terminal"), lines: lineCount(args.lines) }),
      run: ({ terminal, lines }, host) => existing(host.output(terminal, lines)),
    }),
  ],
  [
    "terminals.focus",
    action({
      parse: (args) => ({ terminal: integer(args.terminal, "terminal") }),
      run: ({ terminal }, host) => existing(host.focus(terminal)),
    }),
  ],
  [
    "terminals.open",
    action({
      parse: (args) => {
        const cwd = optional(args.cwd, text);
        return { cwd: cwd?.startsWith("/") ? cwd : undefined, workspace: optional(args.workspace, (v) => integer(v, "workspace")) };
      },
      run: ({ cwd, workspace }, host) => host.open(cwd, workspace),
    }),
  ],
]);

const MOVES_FOCUS = new Set(["terminals.focus", "terminals.open"]);

export async function handleCall(plugin: string, call: Call, host: CallHost): Promise<CallResult> {
  const { id, action, args } = call;
  const handler = ACTIONS.get(action);
  if (!handler) return { id, ok: false, error: `unknown action ${action}`, outcome: "error" };
  const level = host.level(action);
  if (level === "deny") return { id, ok: false, error: "not permitted", outcome: "denied" };
  try {
    const parsed = handler.parse(args);
    if (MOVES_FOCUS.has(action) && host.typing()) return { id, ok: false, error: "user is typing", outcome: "error" };
    if (level === "ask") {
      if (host.confirmPending()) return { id, ok: false, error: "another confirmation is pending", outcome: "denied" };
      if (!(await host.confirm(`${plugin} wants to ${action} ${JSON.stringify(parsed)}`))) {
        return { id, ok: false, error: "cancelled by user", outcome: "cancelled" };
      }
    }
    return { id, ok: true, value: await handler.run(parsed, host), outcome: level === "ask" ? "confirmed" : "allowed" };
  } catch (e) {
    return { id, ok: false, error: e instanceof Error ? e.message : String(e), outcome: "error" };
  }
}

export type AgentState = { agent: string; state: string; detail?: string };

export function terminalInfos(workspaces: Workspace[], active: number | undefined, focused: boolean, agents: Map<number, AgentState>): TerminalInfo[] {
  return workspaces.flatMap((ws) =>
    ws.tabs.list().map((tab) => {
      const agent = agents.get(tab.id);
      return {
        terminal: tab.id,
        workspace: ws.id,
        workspaceName: workspaceName(ws),
        title: tabTitle(tab),
        cwd: tab.cwd,
        branch: tab.branch,
        active: tab.id === active,
        looking: focused && tab.id === active,
        agent: agent?.agent,
        state: agent?.state,
        detail: agent?.detail,
      };
    }),
  );
}
