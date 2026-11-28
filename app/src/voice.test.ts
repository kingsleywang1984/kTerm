import { expect, test } from "vitest";
import { dictationText, voiceLabel } from "./voice";

test("first dictation has no leading space", () => {
  expect(dictationText("帮我", false)).toBe("帮我");
});

test("next dictation is separated by one space", () => {
  expect(dictationText("review 一下", true)).toBe(" review 一下");
});

test("text already starting with space is not doubled", () => {
  expect(dictationText(" ok", true)).toBe(" ok");
});

test("labels per state", () => {
  expect(voiceLabel("off", "")).toBe("");
  expect(voiceLabel("downloading", "42%")).toBe("⬇ 42%");
  expect(voiceLabel("listening", "")).toBe("🎙 listening");
  expect(voiceLabel("error", "x")).toBe("⚠ x");
});
