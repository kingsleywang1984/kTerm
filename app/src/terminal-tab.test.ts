// @vitest-environment jsdom
import { expect, test, vi } from "vitest";

const fake = vi.hoisted(() => ({ onData: (_: string) => {}, focus: vi.fn(), lines: [] as string[], cursorY: 0 }));

vi.mock("./api", () => ({ ptyAck: vi.fn(), ptyKill: vi.fn(), ptyResize: vi.fn(), ptySpawn: vi.fn(), ptyWrite: vi.fn(async () => {}) }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));
vi.mock("@xterm/addon-webgl", () => ({ WebglAddon: class { onContextLoss() {} dispose() {} } }));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    buffer = { active: { get baseY() { return 0; }, get cursorY() { return fake.cursorY; }, get length() { return fake.lines.length; }, getLine: (y: number) => ({ translateToString: () => fake.lines[y] }) } };
    loadAddon() {}
    open() {}
    onData(f: (data: string) => void) { fake.onData = f; }
    onResize() {}
    onTitleChange() {}
    focus = fake.focus;
  },
}));

const { TerminalTab } = await import("./terminal-tab");

test("only_keys_and_paste_count_as_typing", () => {
  const tab = new TerminalTab(1, document.body);
  fake.onData("\x1b[I");
  expect(tab.lastInput).toBe(0);
  document.querySelector(".term")!.dispatchEvent(new KeyboardEvent("keydown"));
  expect(tab.lastInput).toBeGreaterThan(0);
});

test("show_keeps_focus_in_an_input", () => {
  const tab = new TerminalTab(2, document.body);
  const input = document.body.appendChild(document.createElement("input"));
  input.focus();
  fake.focus.mockClear();
  tab.show();
  expect(fake.focus).not.toHaveBeenCalled();
  input.remove();
  tab.show();
  expect(fake.focus).toHaveBeenCalled();
});

test("recent_lines_end_at_the_last_non_empty_line", () => {
  const tab = new TerminalTab(3, document.body);
  fake.lines = ["a", "$ ", "b", "c", "", ""];
  fake.cursorY = 1;
  expect(tab.recentLines(2)).toBe("b\nc");
});
