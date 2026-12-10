import { expect, test } from "vitest";
import { ResumeMap, commandLine, quote, snapshot } from "./session";

const claude = (id: string) => ({ cwd: "/repo", command: ["claude", "--resume", id] });
const active = new Set(["claude", "codex"]);

test("snapshot_keeps_only_resumable_tabs_in_order_with_manual_names", () => {
  const map = new ResumeMap();
  map.report("claude", 3, claude("c"), 1);
  map.report("claude", 1, claude("a"), 2);
  const session = snapshot(
    [
      { name: "api", tabs: [{ id: 1, key: "a", title: "one" }, { id: 2, key: "b", title: "shell" }, { id: 3, key: "c" }] },
      { tabs: [{ id: 4, key: "d", title: "plain" }] },
    ],
    map,
    active,
  );
  expect(session).toEqual({
    version: 1,
    workspaces: [
      {
        name: "api",
        tabs: [
          { plugin: "claude", cwd: "/repo", command: ["claude", "--resume", "a"], title: "one", key: "a" },
          { plugin: "claude", cwd: "/repo", command: ["claude", "--resume", "c"], title: null, key: "c" },
        ],
      },
    ],
  });
});

test("clear_removes_only_that_plugins_entry_and_latest_active_wins", () => {
  const map = new ResumeMap();
  map.report("claude", 1, claude("a"), 1);
  map.report("codex", 1, { cwd: "/other", command: ["codex", "resume"] }, 2);
  expect(map.latest(1, active)?.plugin).toBe("codex");
  expect(map.latest(1, new Set(["claude"]))?.plugin).toBe("claude");
  map.report("claude", 1, claude("b"), 3);
  expect(map.latest(1, active)?.command).toEqual(["claude", "--resume", "b"]);
  map.report("claude", 1, null, 4);
  expect(map.latest(1, active)?.plugin).toBe("codex");
  expect(map.latest(1, new Set(["claude"]))).toBeUndefined();
});

test("restored_entries_persist_until_replaced_forgotten_or_unconfirmed", () => {
  const map = new ResumeMap();
  map.restored(1, { plugin: "claude", cwd: "/repo", command: ["claude", "--resume", "old"], title: "t" });
  map.restored(2, { plugin: "claude", cwd: "/repo", command: ["claude", "--resume", "x"], title: "u" });
  map.restored(3, { plugin: "claude", cwd: "/repo", command: ["claude", "--resume", "y"], title: null });
  expect(map.latest(1, active)?.command).toEqual(["claude", "--resume", "old"]);
  map.report("claude", 1, claude("new"), 5);
  expect(map.latest(1, active)?.command).toEqual(["claude", "--resume", "new"]);
  map.forgetTerminal(2);
  expect(map.latest(2, active)).toBeUndefined();
  map.dropUnconfirmed();
  expect(map.latest(1, active)?.command).toEqual(["claude", "--resume", "new"]);
  expect(map.latest(3, active)).toBeUndefined();
});

test("quote_handles_spaces_quotes_and_empty_args", () => {
  expect(quote("plain")).toBe("'plain'");
  expect(quote("a b")).toBe("'a b'");
  expect(quote("it's")).toBe("'it'\\''s'");
  expect(quote("")).toBe("''");
  expect(commandLine(["claude", "--resume", "id 1", ""])).toBe("claude '--resume' 'id 1' ''");
  expect(commandLine(["my agent", "x"])).toBe("'my agent' 'x'");
});
