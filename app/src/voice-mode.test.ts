import { expect, test, vi } from "vitest";
import { IdleTimer, VoiceSession, isEnd, wake } from "./voice-mode";

test("wake_matches_only_at_the_start", () => {
  const names = ["KT", "K.T."];
  expect(wake("KT, 帮我看看测试", names)).toBe("帮我看看测试");
  expect(wake("kt 你好", names)).toBe("你好");
  expect(wake("KT帮我看看", names)).toBe("帮我看看");
  expect(wake("K.T.", names)).toBe("");
  expect(wake("问问 KT 的意见", names)).toBeUndefined();
  expect(wake("KTV", names)).toBeUndefined();
  expect(wake("KT2", names)).toBeUndefined();
});

test("end_phrase_is_the_whole_utterance", () => {
  const phrases = ["thanks", "thank you", "谢谢"];
  expect(isEnd("Thanks!", phrases)).toBe(true);
  expect(isEnd("Thank you!", phrases)).toBe(true);
  expect(isEnd("谢谢。", phrases)).toBe(true);
  expect(isEnd("thanks for fixing that", phrases)).toBe(false);
});

test("idle_timer_pauses_while_streaming_and_restarts_on_activity", () => {
  vi.useFakeTimers();
  let fading: number | undefined;
  let expired = 0;
  const idle = new IdleTimer(60, (seconds) => (fading = seconds), () => expired++);
  idle.activity();
  vi.advanceTimersByTime(30_000);
  idle.reply(false);
  vi.advanceTimersByTime(120_000);
  idle.activity();
  vi.advanceTimersByTime(120_000);
  expect(expired).toBe(0);
  idle.reply(true);
  vi.advanceTimersByTime(39_000);
  expect(fading).toBeUndefined();
  vi.advanceTimersByTime(1_000);
  expect(fading).toBe(20);
  idle.activity();
  expect(fading).toBeUndefined();
  vi.advanceTimersByTime(59_000);
  expect(expired).toBe(0);
  vi.advanceTimersByTime(1_000);
  expect(expired).toBe(1);
  vi.useRealTimers();
});

test("idle_timer_fades_over_half_a_short_idle_time", () => {
  vi.useFakeTimers();
  let fading: number | undefined;
  const idle = new IdleTimer(30, (seconds) => (fading = seconds), () => {});
  idle.activity();
  vi.advanceTimersByTime(14_000);
  expect(fading).toBeUndefined();
  vi.advanceTimersByTime(1_000);
  expect(fading).toBe(15);
  idle.stop();
  vi.useRealTimers();
});

test("idle_timer_ignores_repeated_chunks_and_restarts_on_a_finished_reply", () => {
  vi.useFakeTimers();
  const onFade = vi.fn();
  let expired = 0;
  const idle = new IdleTimer(60, onFade, () => expired++);
  idle.reply(false);
  idle.reply(false);
  expect(onFade).toHaveBeenCalledTimes(1);
  idle.reply(true);
  vi.advanceTimersByTime(50_000);
  idle.reply(true);
  vi.advanceTimersByTime(50_000);
  expect(expired).toBe(0);
  vi.advanceTimersByTime(10_000);
  expect(expired).toBe(1);
  vi.useRealTimers();
});

test("idle_timer_pauses_while_speaking_after_the_reply_is_done", () => {
  vi.useFakeTimers();
  let fading: number | undefined;
  let expired = 0;
  const idle = new IdleTimer(60, (seconds) => (fading = seconds), () => expired++);
  idle.reply(false);
  idle.speech(true);
  idle.reply(true);
  vi.advanceTimersByTime(120_000);
  expect([expired, fading]).toEqual([0, undefined]);
  idle.speech(false);
  vi.advanceTimersByTime(59_000);
  expect([expired, fading]).toEqual([0, 20]);
  vi.advanceTimersByTime(1_000);
  expect(expired).toBe(1);
  vi.useRealTimers();
});

test("idle_timer_pauses_while_a_confirmation_is_pending", () => {
  vi.useFakeTimers();
  let expired = 0;
  const idle = new IdleTimer(60, () => {}, () => expired++);
  idle.activity();
  idle.confirmation(true);
  vi.advanceTimersByTime(120_000);
  expect(expired).toBe(0);
  idle.confirmation(false);
  vi.advanceTimersByTime(60_000);
  expect(expired).toBe(1);
  vi.useRealTimers();
});

test("voice_session_routes_dictation_from_the_name_to_the_end_phrase", () => {
  const sent: string[] = [];
  const restored: (number | undefined)[] = [];
  const fog = { enter: vi.fn(), exit: vi.fn(), fade: vi.fn(), focus: vi.fn(), render: vi.fn() };
  const session = new VoiceSession(fog, (text) => sent.push(text), (terminal) => restored.push(terminal), () => {}, () => undefined, () => true);
  const settings = { name: "KT", aliases: [], endPhrases: ["thanks"], confirmPhrases: ["confirm"], cancelPhrases: ["cancel"], idleSeconds: 60 };
  expect(session.route("KT, hi", null, 1, "voice")).toBe(false);
  expect(session.route("hello KT", settings, 1, "voice")).toBe(false);
  expect(session.route("KT, hi", settings, 1, "voice")).toBe(true);
  expect(session.active).toBe(true);
  expect(session.route("ls", settings, 2, "voice")).toBe(true);
  expect(session.route("Thanks!", settings, 2, "voice")).toBe(true);
  expect(session.active).toBe(false);
  expect(session.exit()).toBe(false);
  expect(sent).toEqual(["hi", "ls"]);
  expect(restored).toEqual([1]);
  expect([fog.enter.mock.calls.length, fog.exit.mock.calls.length]).toEqual([1, 1]);
});

test("confirm_phrase_answers_the_pending_confirmation_and_is_not_sent", () => {
  const sent: string[] = [];
  let answer: ((ok: boolean) => void) | undefined;
  const fog = { enter: vi.fn(), exit: vi.fn(), fade: vi.fn(), focus: vi.fn(), render: vi.fn() };
  let settled = true;
  const session = new VoiceSession(fog, (text) => sent.push(text), () => {}, () => {}, () => answer, () => settled);
  const settings = { name: "KT", aliases: [], endPhrases: ["thanks", "no"], confirmPhrases: ["确认", "yes"], cancelPhrases: ["取消", "no"], idleSeconds: 60 };
  session.route("KT", settings, 1, "voice");
  expect(session.route("确认", settings, 1, "voice")).toBe(true);
  answer = vi.fn();
  expect(session.route("确认。", settings, 1, "voice")).toBe(true);
  expect(session.route("取消", settings, 1, "voice")).toBe(true);
  expect(session.route("No!", settings, 1, "voice")).toBe(true);
  expect(session.route("ls", settings, 1, "voice")).toBe(true);
  settled = false;
  expect(session.route("No!", settings, 1, "voice")).toBe(true);
  expect(answer).toHaveBeenCalledTimes(3);
  expect(vi.mocked(answer).mock.calls).toEqual([[true], [false], [false]]);
  expect(sent).toEqual(["确认", "ls", "No!"]);
  expect(session.active).toBe(true);
});
