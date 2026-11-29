// @vitest-environment jsdom
import { expect, test } from "vitest";
import { StatusBar } from "./status-bar";

const ctx = { label: "ctx", percent: 38, level: "ok" as const };
const fiveHour = { label: "5h", percent: 78, level: "warn" as const, hint: "1h12m" };

function render(local: Parameters<StatusBar["render"]>[2], global: Parameters<StatusBar["render"]>[3]): HTMLElement {
  const el = document.createElement("div");
  new StatusBar(el).render(undefined, [], local, global);
  return el;
}

const one = (status: Parameters<StatusBar["render"]>[2][number], name = "Claude") => ({ name, status });

test("renders local items, separator, then global items", () => {
  const el = render([[ctx]], [one([fiveHour])]);
  expect([...el.children].map((c) => c.className)).toEqual(["spacer", "item ok", "separator", "item warn"]);
  expect(el.title).toBe("ctx 38% · 5h 78% 1h12m");
});

test("item shows ring percent, level, value and hint", () => {
  const item = render([], [one([fiveHour])]).querySelector(".item")! as HTMLElement;
  expect(item.querySelector<HTMLElement>(".ring")!.style.getPropertyValue("--p")).toBe("78");
  expect(item.querySelector(".label")!.textContent).toBe("5h");
  expect(item.querySelector(".value")!.textContent).toBe("78%");
  expect(item.querySelector(".hint")!.textContent).toBe("1h12m");
});

test("text statuses render as plain spans", () => {
  const el = document.createElement("div");
  new StatusBar(el).render(undefined, ["⚠ notice"], [], [one("🎙 listening", "Voice")]);
  expect([...el.children].map((c) => c.textContent)).toEqual(["⚠ notice", "", "🎙 listening"]);
});

test("groups global items by plugin when more than one", () => {
  const el = render([], [one([fiveHour]), one([{ label: "5h", percent: 40, level: "info" }], "Codex")]);
  expect([...el.children].map((c) => c.className)).toEqual(["spacer", "group", "item warn", "separator", "group", "item info"]);
  expect([...el.querySelectorAll(".group")].map((g) => g.textContent)).toEqual(["Claude", "Codex"]);
});
