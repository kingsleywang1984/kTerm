export type VoiceState = "off" | "downloading" | "loading" | "listening" | "transcribing" | "paused" | "error";

const LABELS: Record<VoiceState, string> = {
  off: "",
  downloading: "⬇",
  loading: "⏳ loading",
  listening: "🎙 listening",
  transcribing: "✍ transcribing",
  paused: "⏸ paused",
  error: "⚠",
};

export function dictationText(text: string, previousEndsWithText: boolean): string {
  return previousEndsWithText && !/^\s/.test(text) ? ` ${text}` : text;
}

export function voiceLabel(state: VoiceState, detail: string): string {
  return `${LABELS[state]} ${detail}`.trim();
}
