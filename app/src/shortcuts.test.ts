// @vitest-environment jsdom
import { expect, test } from "vitest";
import { eventCode } from "./shortcuts";

test("event codes match the backend key format", () => {
  expect(eventCode(new KeyboardEvent("keydown", { code: "KeyM", metaKey: true, shiftKey: true }))).toBe("Cmd+Shift+KeyM");
  expect(eventCode(new KeyboardEvent("keydown", { code: "PageUp", ctrlKey: true }))).toBe("Ctrl+PageUp");
});
