import { expect, test } from "vitest";
import { Badges } from "./badges";

test("waiting outranks done, viewing clears only done, and badges are forgotten", () => {
  const badges = new Badges();
  badges.set("attention", 1, "done");
  badges.set("other", 1, "waiting");
  badges.set("attention", 2, "done");
  expect(badges.of(1)).toBe("waiting");
  expect(badges.ofAny([2, 3])).toBe("done");
  badges.viewed(1);
  expect(badges.of(1)).toBe("waiting");
  badges.set("other", 1, null);
  expect(badges.of(1)).toBeUndefined();
  badges.viewed(2);
  expect(badges.of(2)).toBeUndefined();
  badges.set("attention", 3, "waiting");
  badges.forgetPlugin("attention");
  expect(badges.of(3)).toBeUndefined();
  badges.set("other", 4, "done");
  badges.forgetTerminal(4);
  expect(badges.ofAny([4])).toBeUndefined();
});
