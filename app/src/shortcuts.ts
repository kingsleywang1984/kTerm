export type Platform = "mac" | "other";

import type { PluginManifest } from "./api";

export type CoreAction = { id: string; label: string; mac: string; other: string };
export type Binding = { kind: "core"; id: string } | { kind: "plugin"; id: string; command: string };
export type ShortcutEntry = { id: string; label: string; key: string };

const MODIFIERS = ["Cmd", "Ctrl", "Alt", "Shift"] as const;
const NAMED_KEYS = new Map([
  ["[", "BracketLeft"],
  ["]", "BracketRight"],
  ["/", "Slash"],
  ["PageUp", "PageUp"],
  ["PageDown", "PageDown"],
]);

export const CORE_ACTIONS: CoreAction[] = [
  { id: "newTerminal", label: "New terminal", mac: "Cmd+T", other: "Ctrl+Shift+T" },
  { id: "newWorkspace", label: "New workspace", mac: "Cmd+Shift+T", other: "Ctrl+Shift+N" },
  { id: "closeTerminal", label: "Close terminal", mac: "Cmd+W", other: "Ctrl+Shift+W" },
  { id: "previousTerminal", label: "Previous terminal", mac: "Cmd+Shift+[", other: "Ctrl+PageUp" },
  { id: "nextTerminal", label: "Next terminal", mac: "Cmd+Shift+]", other: "Ctrl+PageDown" },
  { id: "toggleDiff", label: "Diff view", mac: "Cmd+D", other: "Ctrl+Shift+D" },
  { id: "toggleGitPanel", label: "Git panel", mac: "Cmd+G", other: "Ctrl+Shift+G" },
  { id: "refreshDiff", label: "Refresh diff", mac: "Cmd+R", other: "Ctrl+Shift+R" },
  { id: "toggleSidebar", label: "Collapse left panel", mac: "Cmd+B", other: "Ctrl+Shift+B" },
  { id: "showShortcuts", label: "Show shortcuts", mac: "Cmd+/", other: "Ctrl+Shift+/" },
  ...Array.from({ length: 9 }, (_, i) => ({
    id: `workspace${i + 1}`,
    label: `Workspace ${i + 1}`,
    mac: `Cmd+${i + 1}`,
    other: `Alt+${i + 1}`,
  })),
  ...Array.from({ length: 9 }, (_, i) => ({
    id: `terminal${i + 1}`,
    label: `Terminal ${i + 1}`,
    mac: `Cmd+Alt+${i + 1}`,
    other: `Ctrl+Shift+${i + 1}`,
  })),
];

const RESERVED: Record<Platform, string[]> = {
  mac: ["Cmd+Q", "Cmd+H", "Cmd+C", "Cmd+V", "Cmd+X", "Cmd+A", "Cmd+Z", "Cmd+Shift+Z"],
  other: ["Ctrl+Q", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+A", "Ctrl+Z", "Ctrl+Shift+Z", "Ctrl+Shift+C", "Ctrl+Shift+V"],
};

const SWALLOWED: Record<Platform, string[]> = {
  mac: Array.from({ length: 9 }, (_, i) => `Cmd+${i + 1}`),
  other: ["Ctrl+Shift+R"],
};

export function detectPlatform(): Platform {
  return /Mac/.test(navigator.userAgent) ? "mac" : "other";
}

function keyCode(key: string): string | undefined {
  if (/^[A-Za-z]$/.test(key)) return `Key${key.toUpperCase()}`;
  if (/^[0-9]$/.test(key)) return `Digit${key}`;
  return NAMED_KEYS.get(key);
}

export function parseKey(key: string, platform: Platform): string | undefined {
  const parts = key.split("+");
  const code = keyCode(parts.pop() ?? "");
  if (!code) return undefined;
  const modifiers = new Set<string>();
  for (const part of parts) {
    const modifier = part === "Mod" ? (platform === "mac" ? "Cmd" : "Ctrl") : part;
    if (!(MODIFIERS as readonly string[]).includes(modifier)) return undefined;
    modifiers.add(modifier);
  }
  return [...MODIFIERS.filter((m) => modifiers.has(m)), code].join("+");
}

export function eventCode(e: KeyboardEvent): string {
  const held = [e.metaKey && "Cmd", e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift"];
  return [...held.filter(Boolean), e.code].join("+");
}

function reservedCodes(platform: Platform): Set<string> {
  return new Set(RESERVED[platform].map((k) => parseKey(k, platform)!));
}

export function alwaysConsumed(platform: Platform): Set<string> {
  return new Set(SWALLOWED[platform].map((k) => parseKey(k, platform)!));
}

const MAC_GLYPHS: Record<string, string> = { Mod: "⌘", Cmd: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧" };

export function displayKey(key: string, platform: Platform): string {
  const parts = key.split("+");
  const main = parts.pop() ?? "";
  if (platform === "mac") return parts.map((p) => MAC_GLYPHS[p] ?? p).join("") + main;
  return [...parts.map((p) => (p === "Mod" ? "Ctrl" : p)), main].join("+");
}

export function pluginKeyCode(key: string, platform: Platform): string | undefined {
  const modifiers = key.split("+").slice(0, -1);
  if (!modifiers.includes("Mod") || modifiers.some((m) => m === "Cmd" || m === "Ctrl")) return undefined;
  if (platform === "other" && (!modifiers.includes("Shift") || modifiers.includes("Alt"))) return undefined;
  return parseKey(key, platform);
}

function userKeyCode(key: string, platform: Platform): string | undefined {
  const modifiers = key.split("+").slice(0, -1);
  if (!modifiers.some((m) => ["Mod", "Cmd", "Ctrl", "Alt"].includes(m))) return undefined;
  return parseKey(key, platform);
}

export function resolveBindings(
  platform: Platform,
  plugins: PluginManifest[],
  overrides: Record<string, string>,
): { bindings: Map<string, Binding>; entries: ShortcutEntry[]; notices: string[] } {
  const custom = new Map(Object.entries(overrides));
  const reserved = reservedCodes(platform);
  const bindings = new Map<string, Binding>();
  const notices: string[] = [];
  const candidates = [
    ...CORE_ACTIONS.map((a) => ({ id: a.id, name: a.id, label: a.label, fallback: a[platform], binding: { kind: "core", id: a.id } as Binding })),
    ...plugins.flatMap((p) =>
      p.shortcuts.map(({ key, command }) => ({
        id: `${p.id}.${command}`,
        name: p.name,
        label: `${p.name}: ${command}`,
        fallback: key,
        binding: { kind: "plugin", id: p.id, command } as Binding,
      })),
    ),
  ];
  const rank = (c: (typeof candidates)[number]) => (c.binding.kind === "plugin" ? 2 : 0) + (custom.has(c.id) ? 0 : 1);
  const shown = new Map<string, string>();
  for (const c of [...candidates].sort((a, b) => rank(a) - rank(b))) {
    const override = custom.get(c.id);
    if (override === "") continue;
    const key = override ?? c.fallback;
    const code =
      override !== undefined ? userKeyCode(key, platform) : c.binding.kind === "core" ? parseKey(key, platform) : pluginKeyCode(key, platform);
    const display = displayKey(key, platform);
    if (!code) notices.push(`${c.name}: invalid shortcut ${key}`);
    else if (reserved.has(code)) notices.push(`${c.name}: ${display} is reserved`);
    else if (bindings.has(code)) notices.push(`${c.name}: ${display} is already in use`);
    else {
      bindings.set(code, c.binding);
      shown.set(c.id, display);
    }
  }
  const entries = candidates.map((c) => ({ id: c.id, label: c.label, key: shown.get(c.id) ?? "—" }));
  for (const id of custom.keys()) if (!candidates.some((c) => c.id === id)) notices.push(`${id}: unknown shortcut action`);
  return { bindings, entries, notices };
}
