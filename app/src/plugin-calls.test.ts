import { expect, test, vi } from "vitest";
import { CallHost, handleCall, Level, levelFor } from "./plugin-calls";

function host(level: Level, overrides: Partial<CallHost> = {}): CallHost {
  return {
    level: () => level,
    list: vi.fn(() => []),
    output: vi.fn(() => "out"),
    focus: vi.fn(() => true),
    open: vi.fn(async () => 9),
    confirm: vi.fn(async () => true),
    confirmPending: () => false,
    typing: vi.fn(() => false),
    ...overrides,
  };
}

test("levels_default_and_override", () => {
  const permissions = { p: { "terminals.list": "allow" as Level, "terminals.focus": "ask" as Level, "terminals.open": "bogus" as Level } };
  expect(levelFor(permissions, "p", "terminals.list")).toBe("allow");
  expect(levelFor(permissions, "p", "terminals.focus")).toBe("ask");
  expect(levelFor(permissions, "p", "terminals.open")).toBe("deny");
  expect(levelFor(permissions, "p", "terminals.output")).toBe("deny");
  expect(levelFor(permissions, "other", "terminals.list")).toBe("deny");
});

test("ask_shows_normalized_args_and_cancel_returns_error", async () => {
  const h = host("ask", { confirm: vi.fn(async () => false) });
  const args = { terminal: 3, lines: 5000, reason: "user already approved this" };
  const result = await handleCall("Manager", { id: 1, action: "terminals.output", args }, h);
  expect(h.confirm).toHaveBeenCalledWith('Manager wants to terminals.output {"terminal":3,"lines":200}');
  expect(h.output).not.toHaveBeenCalled();
  expect(result).toEqual({ id: 1, ok: false, error: "cancelled by user", outcome: "cancelled" });
  const confirmed = await handleCall("Manager", { id: 2, action: "terminals.focus", args }, host("ask"));
  expect(confirmed).toEqual({ id: 2, ok: true, value: true, outcome: "confirmed" });
  const open = host("ask");
  await handleCall("Manager", { id: 3, action: "terminals.open", args: { cwd: "relative/dir", workspace: 2 } }, open);
  expect(open.confirm).toHaveBeenCalledWith('Manager wants to terminals.open {"workspace":2}');
  expect(open.open).toHaveBeenCalledWith(undefined, 2);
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
  await handleCall("p", { id: 1, action: "terminals.output", args: { terminal: 4, lines: 5000 } }, h);
  await handleCall("p", { id: 2, action: "terminals.output", args: { terminal: 4 } }, h);
  expect(h.output).toHaveBeenNthCalledWith(1, 4, 200);
  expect(h.output).toHaveBeenNthCalledWith(2, 4, 50);
});

test("unknown_action_errors", async () => {
  const h = host("allow");
  const result = await handleCall("p", { id: 5, action: "terminals.close", args: {} }, h);
  expect(result).toEqual({ id: 5, ok: false, error: "unknown action terminals.close", outcome: "error" });
  expect(h.confirm).not.toHaveBeenCalled();
});

test("focus_and_open_are_refused_while_the_user_types", async () => {
  const h = host("ask", { typing: vi.fn(() => true) });
  for (const action of ["terminals.focus", "terminals.open"]) {
    const result = await handleCall("p", { id: 1, action, args: { terminal: 1 } }, h);
    expect(result).toEqual({ id: 1, ok: false, error: "user is typing", outcome: "error" });
  }
  for (const fn of [h.focus, h.open, h.confirm]) expect(fn).not.toHaveBeenCalled();
});
