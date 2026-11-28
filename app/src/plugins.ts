import type { PluginManifest } from "./api";

export type Binding = { id: string; command: string };

const MODIFIERS: Record<string, string> = { Alt: "⌥", Shift: "⇧" };

export function shortcutCode(key: string): string | undefined {
  const parts = key.split("+");
  const main = parts.pop() ?? "";
  if (parts.some((m) => !(m in MODIFIERS))) return undefined;
  const code = /^[A-Za-z]$/.test(main) ? `Key${main.toUpperCase()}` : /^[0-9]$/.test(main) ? `Digit${main}` : undefined;
  if (!code) return undefined;
  const prefix = ["Alt", "Shift"].filter((m) => parts.includes(m)).map((m) => MODIFIERS[m]).join("");
  return prefix + code;
}

export function bindShortcuts(plugins: PluginManifest[], coreCodes: Set<string>): { bindings: Map<string, Binding>; conflicts: string[] } {
  const bindings = new Map<string, Binding>();
  const conflicts: string[] = [];
  for (const plugin of plugins) {
    for (const { key, command } of plugin.shortcuts) {
      const code = shortcutCode(key);
      if (!code) conflicts.push(`${plugin.name}: invalid shortcut ${key}`);
      else if (coreCodes.has(code) || bindings.has(code)) conflicts.push(`${plugin.name}: ⌘${key} is already in use`);
      else bindings.set(code, { id: plugin.id, command });
    }
  }
  return { bindings, conflicts };
}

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
