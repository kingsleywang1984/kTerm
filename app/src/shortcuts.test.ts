// @vitest-environment jsdom
import { expect, test } from "vitest";
import { CORE_ACTIONS, alwaysConsumed, eventCode, parseKey, pluginKeyCode, resolveBindings } from "./shortcuts";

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

const voice = { id: "voice", name: "Voice input", shortcuts: [{ key: "Mod+Shift+M", command: "toggle" }] };

test("mac defaults are unchanged", () => {
  const { bindings, notices } = resolveBindings("mac", [], {});
  expect(notices).toEqual([]);
  const codes = [...bindings.entries()].map(([code, b]) => `${b.id}=${code}`).sort();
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
      "showShortcuts=Cmd+Slash",
      ...Array.from({ length: 9 }, (_, i) => `workspace${i + 1}=Cmd+Digit${i + 1}`),
      ...Array.from({ length: 9 }, (_, i) => `terminal${i + 1}=Cmd+Alt+Digit${i + 1}`),
    ].sort(),
  );
  expect(CORE_ACTIONS.every((a) => parseKey(a.other, "other"))).toBe(true);
  expect(CORE_ACTIONS.filter((a) => /^Ctrl\+[^+]+$/.test(a.other)).map((a) => a.other)).toEqual(["Ctrl+PageUp", "Ctrl+PageDown"]);
});

test("plugin shortcuts bind from their manifests", () => {
  const { bindings } = resolveBindings("mac", [voice], {});
  expect(bindings.get("Cmd+Shift+KeyM")).toEqual({ kind: "plugin", id: "voice", command: "toggle" });
});

test("overrides rebind and disable shortcuts", () => {
  const overrides = { newTerminal: "Mod+Shift+N", closeTerminal: "", "voice.toggle": "" };
  const { bindings, entries } = resolveBindings("mac", [voice], overrides);
  expect(bindings.get("Cmd+Shift+KeyN")).toEqual({ kind: "core", id: "newTerminal" });
  expect(bindings.has("Cmd+KeyT")).toBe(false);
  expect(bindings.has("Cmd+KeyW")).toBe(false);
  expect([...bindings.values()].some((b) => b.kind === "plugin")).toBe(false);
  expect(entries).toContainEqual({ id: "newTerminal", label: "New terminal", key: "⌘⇧N" });
  expect(entries).toContainEqual({ id: "closeTerminal", label: "Close terminal", key: "—" });
  expect(entries).toContainEqual({ id: "voice.toggle", label: "Voice input: toggle", key: "—" });
});

test("overrides take keys from defaults regardless of table order", () => {
  const { bindings, entries, notices } = resolveBindings("mac", [], { toggleSidebar: "Mod+T" });
  expect(bindings.get("Cmd+KeyT")).toEqual({ kind: "core", id: "toggleSidebar" });
  expect(notices).toEqual(["newTerminal: ⌘T is already in use"]);
  expect(entries.map((e) => e.id).slice(0, 2)).toEqual(["newTerminal", "newWorkspace"]);
});

test("user keys need a modifier but may use Alt", () => {
  const { bindings, notices } = resolveBindings("mac", [voice], { "voice.toggle": "Alt+V", toggleDiff: "D" });
  expect(bindings.get("Alt+KeyV")).toEqual({ kind: "plugin", id: "voice", command: "toggle" });
  expect(notices).toEqual(["toggleDiff: invalid shortcut D"]);
});

test("reserved, conflicting and unknown entries are reported", () => {
  const overrides = { toggleDiff: "Mod+C", "voice.toggle": "Mod+T", nope: "Mod+Shift+X" };
  const { bindings, notices } = resolveBindings("mac", [voice], overrides);
  expect(bindings.get("Cmd+KeyT")).toEqual({ kind: "core", id: "newTerminal" });
  expect(notices).toEqual(["toggleDiff: ⌘C is reserved", "Voice input: ⌘T is already in use", "nope: unknown shortcut action"]);
});

test("menu keys are reserved and plugin conflicts are reported", () => {
  const other = resolveBindings("other", [], { toggleDiff: "Mod+C" });
  expect(other.notices).toEqual(["toggleDiff: Ctrl+C is reserved"]);
  const second = { ...voice, id: "dictate", name: "Dictate", shortcuts: [{ key: "Mod+Shift+M", command: "go" }, { key: "", command: "stop" }] };
  const { bindings, notices } = resolveBindings("mac", [voice, second], {});
  expect(bindings.get("Cmd+Shift+KeyM")).toEqual({ kind: "plugin", id: "voice", command: "toggle" });
  expect(notices).toEqual(["Dictate: ⌘⇧M is already in use", "Dictate: invalid shortcut "]);
});

test("default keys of consumed actions stay consumed", () => {
  expect([...alwaysConsumed("other")]).toEqual(["Ctrl+Shift+KeyR"]);
  expect(alwaysConsumed("mac").size).toBe(9);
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
