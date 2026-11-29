// @vitest-environment jsdom
import { expect, test } from "vitest";
import { CORE_ACTIONS, coreBindings, eventCode, parseKey, pluginKeyCode } from "./shortcuts";

test("mac parsing", () => {
  expect(parseKey("Mod+Shift+M", "mac")).toBe("Cmd+Shift+KeyM");
  expect(parseKey("Cmd+Shift+[", "mac")).toBe("Cmd+Shift+BracketLeft");
  expect(parseKey("Mod+/", "mac")).toBe("Cmd+Slash");
  expect(parseKey("Cmd+1", "mac")).toBe("Cmd+Digit1");
});

test("other platform parsing", () => {
  expect(parseKey("Mod+Shift+M", "other")).toBe("Ctrl+Shift+KeyM");
  expect(parseKey("Ctrl+PageUp", "other")).toBe("Ctrl+PageUp");
  expect(parseKey("Alt+3", "other")).toBe("Alt+Digit3");
});

test("invalid keys", () => {
  expect(parseKey("Mod+Shift+constructor", "mac")).toBeUndefined();
  expect(parseKey("Mod+Hyper+M", "mac")).toBeUndefined();
  expect(parseKey("Mod+F13", "mac")).toBeUndefined();
  expect(parseKey("", "mac")).toBeUndefined();
});

test("event code matches parsed keys", () => {
  const e = new KeyboardEvent("keydown", { code: "KeyM", metaKey: true, shiftKey: true });
  expect(eventCode(e)).toBe(parseKey("Mod+Shift+M", "mac"));
  const ctrl = new KeyboardEvent("keydown", { code: "PageUp", ctrlKey: true });
  expect(eventCode(ctrl)).toBe(parseKey("Ctrl+PageUp", "other"));
});

test("mac defaults are unchanged", () => {
  const codes = [...coreBindings("mac").entries()].map(([code, action]) => `${action.id}=${code}`).sort();
  expect(codes).toEqual(
    [
      "newTerminal=Cmd+KeyT",
      "newWorkspace=Cmd+Shift+KeyT",
      "closeTerminal=Cmd+KeyW",
      "previousTerminal=Cmd+Shift+BracketLeft",
      "nextTerminal=Cmd+Shift+BracketRight",
      "toggleDiff=Cmd+KeyD",
      "toggleGitPanel=Cmd+KeyG",
      "refreshDiff=Cmd+KeyR",
      "toggleSidebar=Cmd+KeyB",
      ...Array.from({ length: 9 }, (_, i) => `workspace${i + 1}=Cmd+Digit${i + 1}`),
    ].sort(),
  );
  expect(CORE_ACTIONS.every((a) => parseKey(a.other, "other"))).toBe(true);
});

test("plugin key rules", () => {
  expect(pluginKeyCode("Mod+Shift+M", "other")).toBe("Ctrl+Shift+KeyM");
  expect(pluginKeyCode("Mod+Shift+M", "mac")).toBeDefined();
  expect(pluginKeyCode("Mod+R", "mac")).toBeDefined();
  expect(pluginKeyCode("Mod+R", "other")).toBeUndefined();
  expect(pluginKeyCode("Mod+Alt+R", "other")).toBeUndefined();
  expect(pluginKeyCode("Mod+Shift+R", "other")).toBeDefined();
  expect(pluginKeyCode("Mod+Alt+Shift+R", "other")).toBeUndefined();
  expect(pluginKeyCode("Mod+Alt+Shift+R", "mac")).toBeDefined();
  expect(pluginKeyCode("Shift+M", "mac")).toBeUndefined();
  expect(pluginKeyCode("Cmd+M", "mac")).toBeUndefined();
  expect(pluginKeyCode("Mod+Ctrl+M", "other")).toBeUndefined();
});
