export function insertSpacing(text: string, previousEndsWithText: boolean): string {
  return previousEndsWithText && !/^\s/.test(text) ? ` ${text}` : text;
}

export function stripControl(text: string): string {
  return text.replace(/[\x00-\x1f\x7f-\x9f]/g, "");
}

export function exitStatus(last: string | undefined, code: number, name: string): string | undefined {
  if (code === 0 || last?.startsWith("⚠")) return last;
  return `⚠ ${name} exited`;
}
