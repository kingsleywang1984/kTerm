import { expect, test } from "vitest";
import { bindShortcuts, exitStatus, insertSpacing, shortcutCode, stripControl } from "./plugins";

const plugin = (id: string, key: string) => ({
  id,
  name: id,
  command: id,
  args: [],
  shortcuts: [{ key, command: "toggle" }],
  capabilities: [],
});

test("shortcut codes", () => {
  expect(shortcutCode("Shift+M")).toBe("⇧KeyM");
  expect(shortcutCode("M")).toBe("KeyM");
  expect(shortcutCode("Shift+1")).toBe("⇧Digit1");
  expect(shortcutCode("Alt+M")).toBe("⌥KeyM");
  expect(shortcutCode("Ctrl+M")).toBeUndefined();
});

test("conflicting shortcuts: core wins", () => {
  const { bindings, conflicts } = bindShortcuts([plugin("a", "Shift+T")], new Set(["⇧KeyT"]));
  expect(bindings.size).toBe(0);
  expect(conflicts).toHaveLength(1);
});

test("conflicting shortcuts: first plugin wins", () => {
  const { bindings, conflicts } = bindShortcuts([plugin("a", "Shift+M"), plugin("b", "Shift+M")], new Set());
  expect(bindings.get("⇧KeyM")).toEqual({ id: "a", command: "toggle" });
  expect(conflicts).toHaveLength(1);
});

test("insert spacing", () => {
  expect(insertSpacing("帮我", false)).toBe("帮我");
  expect(insertSpacing("review 一下", true)).toBe(" review 一下");
  expect(insertSpacing(" ok", true)).toBe(" ok");
});

test("control characters are stripped from inserted text", () => {
  expect(stripControl("rm -rf build\r")).toBe("rm -rf build");
  expect(stripControl("a\x1b[31mb\x7f\nc")).toBe("a[31mbc");
  expect(stripControl("帮我 review")).toBe("帮我 review");
  expect(stripControl("a\u009b31mb\u0085c")).toBe("a31mbc");
});

test("exit status keeps an error the plugin reported", () => {
  expect(exitStatus("⚠ no microphone found", 1, "Voice")).toBe("⚠ no microphone found");
});

test("exit status replaces a stale state on a crash", () => {
  expect(exitStatus("🎙 listening", 101, "Voice")).toBe("⚠ Voice exited");
  expect(exitStatus(undefined, -1, "Voice")).toBe("⚠ Voice exited");
});

test("exit status keeps the last text on a normal exit", () => {
  expect(exitStatus("", 0, "Voice")).toBe("");
});
