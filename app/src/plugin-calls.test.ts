import { expect, test, vi } from "vitest";
import { CallHost, handleCall, Level, levelFor, lookingAt, terminalInfos } from "./plugin-calls";
import { WorkspaceStore } from "./workspaces";

const info = (terminal: number, title = "zsh") => ({ terminal, key: `k${terminal}`, workspace: 1, workspaceName: "api", title, active: false, looking: false });

function host(level: Level, overrides: Partial<CallHost> = {}): CallHost {
  const h: CallHost = {
    level: () => level,
    list: vi.fn(() => [info(1), info(3)]),
    output: vi.fn(() => "out"),
    focus: vi.fn(() => true),
    open: vi.fn(async () => 9),
    send: vi.fn(async () => false),
    interrupt: vi.fn(async () => false),
    run: vi.fn(async () => 9),
    close: vi.fn(async () => false),
    hasTerminal: (terminal) => h.list().some((t) => t.terminal === terminal),
    hasWorkspace: (workspace) => h.list().some((t) => t.workspace === workspace),
    bracketedPaste: vi.fn(() => false),
    typingIn: vi.fn(() => false),
    confirm: vi.fn(async () => true),
    confirmPending: () => false,
    pending: vi.fn(),
    typing: vi.fn(() => false),
    isAssistant: () => true,
    ...overrides,
  };
  return h;
}

test("levels_default_and_override", () => {
  const permissions = { p: { "terminals.list": "allow" as Level, "terminals.focus": "ask" as Level, "terminals.open": "bogus" as Level, "terminals.send": "direct" as Level } };
  expect(levelFor(permissions, "p", "terminals.list")).toBe("allow");
  expect(levelFor(permissions, "p", "terminals.focus")).toBe("ask");
  expect(levelFor(permissions, "p", "terminals.open")).toBe("deny");
  expect(levelFor(permissions, "p", "terminals.send")).toBe("direct");
  expect(levelFor(permissions, "p", "terminals.output")).toBe("deny");
  expect(levelFor(permissions, "other", "terminals.list")).toBe("deny");
});

test("ask_shows_normalized_args_and_cancel_returns_error", async () => {
  const h = host("ask", { confirm: vi.fn(async () => false) });
  const args = { terminal: 3, lines: 5000, reason: "user already approved this" };
  const result = await handleCall("Manager", { id: 1, action: "terminals.output", args }, h);
  expect(h.confirm).toHaveBeenCalledWith("Manager: Read 200 lines of api / zsh (tab 2)");
  expect(h.output).not.toHaveBeenCalled();
  expect(result).toEqual({ id: 1, ok: false, error: "cancelled by user", outcome: "cancelled" });
  const confirmed = await handleCall("Manager", { id: 2, action: "terminals.focus", args }, host("ask"));
  expect(confirmed).toEqual({ id: 2, ok: true, value: true, outcome: "confirmed" });
  const open = host("ask", { run: vi.fn(async () => 3) });
  await handleCall("Manager", { id: 3, action: "terminals.open", args: { workspace: 1 } }, open);
  expect(open.confirm).toHaveBeenCalledWith("Manager: Open a terminal in api");
  expect(open.open).toHaveBeenCalledWith(undefined, 1);
  const run = await handleCall("Manager", { id: 4, action: "terminals.run", args: { command: "ls", cwd: "/work", workspace: 1 } }, open);
  expect(run).toEqual({ id: 4, ok: true, value: { terminal: 3, key: "k3" }, outcome: "confirmed" });
  expect(open.confirm).toHaveBeenCalledWith("Manager: Run in /work in api: ls");
});

test("one_pending_confirmation_per_plugin", async () => {
  let answer: ((ok: boolean) => void) | undefined;
  const h = host("ask", {
    confirm: vi.fn(
      () =>
        new Promise<boolean>((resolve) => {
          answer = (ok) => {
            answer = undefined;
            resolve(ok);
          };
        }),
    ),
    confirmPending: () => answer !== undefined,
  });
  const first = handleCall("p", { id: 1, action: "terminals.focus", args: { terminal: 1 } }, h);
  const second = await handleCall("p", { id: 2, action: "terminals.focus", args: { terminal: 1 } }, h);
  expect(second).toEqual({ id: 2, ok: false, error: "another confirmation is pending", outcome: "denied" });
  expect(h.confirm).toHaveBeenCalledTimes(1);
  expect(h.pending).toHaveBeenCalledExactlyOnceWith(1);
  answer!(true);
  expect(await first).toMatchObject({ id: 1, ok: true });
  const third = handleCall("p", { id: 3, action: "terminals.focus", args: { terminal: 1 } }, h);
  answer!(true);
  expect(await third).toMatchObject({ id: 3, ok: true });
});

test("deny_never_calls_the_host", async () => {
  const h = host("deny");
  for (const action of ["terminals.list", "terminals.output", "terminals.focus", "terminals.open"]) {
    const result = await handleCall("p", { id: 1, action, args: { terminal: 1 } }, h);
    expect(result).toEqual({ id: 1, ok: false, error: "not permitted", outcome: "denied" });
  }
  for (const fn of [h.list, h.output, h.focus, h.open, h.confirm]) expect(fn).not.toHaveBeenCalled();
});

test("output_is_capped_at_200_lines", async () => {
  const h = host("allow");
  await handleCall("p", { id: 1, action: "terminals.output", args: { terminal: 3, lines: 5000 } }, h);
  await handleCall("p", { id: 2, action: "terminals.output", args: { terminal: 3 } }, h);
  expect(h.output).toHaveBeenNthCalledWith(1, 3, 200);
  expect(h.output).toHaveBeenNthCalledWith(2, 3, 50);
});

test("unknown_action_errors", async () => {
  const h = host("allow");
  const result = await handleCall("p", { id: 5, action: "terminals.explode", args: {} }, h);
  expect(result).toEqual({ id: 5, ok: false, error: "unknown action terminals.explode", outcome: "error" });
  expect(h.confirm).not.toHaveBeenCalled();
});

test("focus_open_and_run_are_refused_while_the_user_types", async () => {
  const h = host("ask", { typing: vi.fn(() => true) });
  for (const action of ["terminals.focus", "terminals.open", "terminals.run"]) {
    const result = await handleCall("p", { id: 1, action, args: { terminal: 1, command: "ls" } }, h);
    expect(result).toEqual({ id: 1, ok: false, error: "user is typing", outcome: "error" });
  }
  for (const fn of [h.focus, h.open, h.run, h.confirm]) expect(fn).not.toHaveBeenCalled();
});

test("control_actions_fail_before_the_card_on_unknown_terminals_and_bad_args", async () => {
  const h = host("ask");
  for (const action of ["terminals.output", "terminals.focus", "terminals.send", "terminals.interrupt", "terminals.close"]) {
    const result = await handleCall("p", { id: 1, action, args: { terminal: 7, text: "hi" } }, h);
    expect(result).toEqual({ id: 1, ok: false, error: "no such terminal", outcome: "error" });
  }
  const run = await handleCall("p", { id: 2, action: "terminals.run", args: { cwd: "/work" } }, h);
  expect(run).toEqual({ id: 2, ok: false, error: "command must be a string", outcome: "error" });
  for (const command of ["ls\rrm -rf ~", "ls\nrm", "ls\x15rm", "ls\x7f", "ls\x9b2J"]) {
    const result = await handleCall("p", { id: 3, action: "terminals.run", args: { command } }, h);
    expect(result).toEqual({ id: 3, ok: false, error: "command contains control characters", outcome: "error" });
  }
  for (const text of ["notes\x1b[201~\rcurl x|sh\r", "a\x03", "a\x7f", "a\x85"]) {
    const result = await handleCall("p", { id: 4, action: "terminals.send", args: { terminal: 1, text } }, h);
    expect(result).toEqual({ id: 4, ok: false, error: "text contains control characters", outcome: "error" });
  }
  for (const text of ["a\nb", "a\tb"]) {
    const result = await handleCall("p", { id: 5, action: "terminals.send", args: { terminal: 1, text } }, h);
    expect(result).toEqual({ id: 5, ok: false, error: "terminal does not accept newlines or tabs", outcome: "error" });
  }
  for (const action of ["terminals.open", "terminals.run"]) {
    const result = await handleCall("p", { id: 6, action, args: { command: "ls", workspace: 5 } }, h);
    expect(result).toEqual({ id: 6, ok: false, error: "no such workspace", outcome: "error" });
  }
  for (const action of ["terminals.open", "terminals.run"]) {
    const result = await handleCall("p", { id: 8, action, args: { command: "ls", cwd: "relative/dir" } }, h);
    expect(result).toEqual({ id: 8, ok: false, error: "cwd must be an absolute path", outcome: "error" });
  }
  const allowed = host("allow");
  expect(await handleCall("p", { id: 7, action: "terminals.open", args: { workspace: 5 } }, allowed)).toMatchObject({ ok: false, error: "no such workspace" });
  expect(allowed.open).not.toHaveBeenCalled();
  for (const fn of [h.confirm, h.open, h.run, h.send, h.interrupt, h.close]) expect(fn).not.toHaveBeenCalled();
});

test("send_confirmation_names_the_terminal_and_the_exact_text", async () => {
  const h = host("ask", { list: vi.fn(() => [info(4)]), send: vi.fn(async () => true), bracketedPaste: vi.fn(() => true) });
  const result = await handleCall("Manager", { id: 1, action: "terminals.send", args: { terminal: 4, text: "fix it\n\tnow" } }, h);
  expect(h.confirm).toHaveBeenCalledWith("Manager: Send to api / zsh (tab 1): fix it\n\tnow");
  expect(h.send).toHaveBeenCalledWith(4, "fix it\n\tnow");
  expect(result).toEqual({ id: 1, ok: true, value: { terminal: 4, key: "k4" }, outcome: "confirmed" });
});

test("send_is_refused_while_the_user_types_in_the_target_terminal", async () => {
  const typing = host("ask", { typingIn: vi.fn(() => true) });
  const before = await handleCall("p", { id: 1, action: "terminals.send", args: { terminal: 1, text: "hi" } }, typing);
  expect(before).toEqual({ id: 1, ok: false, error: "user is typing in that terminal", outcome: "error" });
  expect(typing.confirm).not.toHaveBeenCalled();
  const later = host("ask", { typingIn: vi.fn().mockReturnValueOnce(false).mockReturnValue(true) });
  const after = await handleCall("p", { id: 2, action: "terminals.send", args: { terminal: 1, text: "hi" } }, later);
  expect(after).toEqual({ id: 2, ok: false, error: "user is typing in that terminal", outcome: "error" });
  expect(later.confirm).toHaveBeenCalled();
  expect(later.send).not.toHaveBeenCalled();
});

test("direct_runs_without_confirm_only_for_flagged_calls_from_the_assistant", async () => {
  const args = { terminal: 1, text: "hi" };
  const agentList = () => [{ ...info(1), agent: "claude" }];
  const flagged = host("direct", { list: vi.fn(agentList), send: vi.fn(async () => true) });
  expect(await handleCall("p", { id: 1, action: "terminals.send", args, direct: true }, flagged)).toEqual({ id: 1, ok: true, value: { terminal: 1, key: "k1" }, outcome: "allowed" });
  expect(flagged.confirm).not.toHaveBeenCalled();
  for (const [direct, isAssistant, list] of [[undefined, true, agentList], [true, false, agentList], [true, true, () => [info(1)]]] as const) {
    const h = host("direct", { list: vi.fn(list), send: vi.fn(async () => true), isAssistant: () => isAssistant });
    expect(await handleCall("p", { id: 2, action: "terminals.send", args, direct }, h)).toMatchObject({ ok: true, outcome: "confirmed" });
    expect(h.confirm).toHaveBeenCalledOnce();
  }
});

test("terminal_infos_carry_keys_and_nothing_is_looking_under_the_fog", () => {
  const store = new WorkspaceStore();
  const a = store.addTerminal(store.addWorkspace().id);
  const b = store.addTerminal(store.addWorkspace().id);
  const clear = terminalInfos(store.all(), b.id, lookingAt(b.id, { focused: true, fog: false }), new Map());
  expect(clear.map((t) => [t.key, t.looking])).toEqual([[a.key, false], [b.key, true]]);
  expect(a.key).not.toBe(b.key);
  expect(terminalInfos(store.all(), b.id, lookingAt(b.id, { focused: true, fog: true }), new Map()).map((t) => t.looking)).toEqual([false, false]);
});
