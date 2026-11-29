import type { PluginManifest } from "./api";
import { Platform, displayKey, pluginKeyCode } from "./shortcuts";

export type Binding = { id: string; command: string };

export function bindShortcuts(
  plugins: PluginManifest[],
  platform: Platform,
  taken: Set<string>,
): { bindings: Map<string, Binding>; conflicts: string[] } {
  const bindings = new Map<string, Binding>();
  const conflicts: string[] = [];
  for (const plugin of plugins) {
    for (const { key, command } of plugin.shortcuts) {
      const code = pluginKeyCode(key, platform);
      if (!code) conflicts.push(`${plugin.name}: invalid shortcut ${key}`);
      else if (taken.has(code) || bindings.has(code)) {
        conflicts.push(`${plugin.name}: ${displayKey(key, platform)} is already in use`);
      }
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
