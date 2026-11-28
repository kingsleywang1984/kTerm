import { expect, test } from "vitest";
import { bindShortcuts, insertSpacing, shortcutCode } from "./plugins";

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
