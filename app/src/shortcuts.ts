export type Binding = { kind: "core"; id: string } | { kind: "plugin"; id: string; command: string };
export type ShortcutEntry = { id: string; label: string; key: string };
export type Shortcuts = { bindings: Record<string, Binding>; entries: ShortcutEntry[]; notices: string[]; consumed: string[] };

export function eventCode(e: KeyboardEvent): string {
  const held = [e.metaKey && "Cmd", e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift"];
  return [...held.filter(Boolean), e.code].join("+");
}
