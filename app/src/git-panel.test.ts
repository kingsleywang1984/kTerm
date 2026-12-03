import { expect, test } from "vitest";
import type { DiffTarget } from "./api";
import { groupEntries } from "./git-panel";

const entry = (target: DiffTarget) => ({ key: JSON.stringify(target), target, label: "x" });
const worktree = (dir: string) => entry({ kind: "workTree", dir });

test("active_repository_first_then_others_by_name_and_empty_groups_hidden", () => {
  const results = new Map([
    ["/r/beta", [worktree("/b1")]],
    ["/r/empty", []],
    ["/r/zeta", [worktree("/z1"), worktree("/z2")]],
    ["/x/alpha", [worktree("/a1")]],
  ]);
  expect(groupEntries("/r/zeta", results)).toEqual([
    { name: "zeta", entries: [worktree("/z1"), worktree("/z2")] },
    { name: "alpha", entries: [worktree("/a1")] },
    { name: "beta", entries: [worktree("/b1")] },
  ]);
});

test("branch_pin_from_another_worktree_is_its_branch_row", () => {
  const row = entry({ kind: "branch", root: "/r/zeta", branch: "feat" });
  const pin = entry({ kind: "branch", root: "/r/zeta-wt", branch: "feat" });
  const results = new Map([["/r/zeta", [row]], ["/r/empty", []]]);
  expect(groupEntries("/r/zeta", results, { main: "/r/zeta", entry: pin })).toEqual([
    { name: "zeta", entries: [{ ...row, key: pin.key }] },
  ]);
  expect(groupEntries("/r/zeta", results, { main: "/r/empty", entry: worktree("/e1") })).toContainEqual({
    name: "empty",
    entries: [worktree("/e1")],
  });
});
