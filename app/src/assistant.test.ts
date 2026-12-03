import { expect, test } from "vitest";
import { Transcript } from "./assistant";

test("chunks_of_one_turn_join_and_finish", () => {
  const transcript = new Transcript();
  transcript.user("hi");
  transcript.chunk("t1", "Hello ", false);
  transcript.chunk("t1", "there", false);
  expect(transcript.entries()).toEqual([
    { role: "user", text: "hi", done: true },
    { role: "assistant", text: "Hello there", done: false },
  ]);
  transcript.chunk("t1", "!", true);
  transcript.chunk("t2", "next", false);
  expect(transcript.entries().map((e) => [e.text, e.done])).toEqual([["hi", true], ["Hello there!", true], ["next", false]]);
});

test("entries_are_capped_at_200", () => {
  const transcript = new Transcript();
  for (let i = 0; i < 250; i++) transcript.user(`m${i}`);
  const entries = transcript.entries();
  expect(entries).toHaveLength(200);
  expect(entries[0].text).toBe("m50");
  expect(entries[199].text).toBe("m249");
});

test("a_reused_turn_id_after_done_starts_a_new_entry", () => {
  const transcript = new Transcript();
  transcript.chunk("3", "old", true);
  transcript.user("again");
  transcript.chunk("3", "new", false);
  expect(transcript.entries().map((e) => e.text)).toEqual(["old", "again", "new"]);
});

test("an_empty_done_without_an_open_entry_adds_nothing", () => {
  const transcript = new Transcript();
  transcript.chunk("1", "", true);
  transcript.chunk("2", "hi", false);
  transcript.chunk("2", "", true);
  expect(transcript.entries()).toEqual([{ role: "assistant", text: "hi", done: true }]);
});
