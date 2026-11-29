export type Platform = "mac" | "other";

export type CoreAction = { id: string; mac: string; other: string; consumeOn?: Platform };

const MODIFIERS = ["Cmd", "Ctrl", "Alt", "Shift"] as const;
const NAMED_KEYS = new Map([
  ["[", "BracketLeft"],
  ["]", "BracketRight"],
  ["/", "Slash"],
  ["PageUp", "PageUp"],
  ["PageDown", "PageDown"],
]);

export const CORE_ACTIONS: CoreAction[] = [
  { id: "newTerminal", mac: "Cmd+T", other: "Ctrl+Shift+T" },
  { id: "newWorkspace", mac: "Cmd+Shift+T", other: "Ctrl+Shift+N" },
  { id: "closeTerminal", mac: "Cmd+W", other: "Ctrl+Shift+W" },
  { id: "previousTerminal", mac: "Cmd+Shift+[", other: "Ctrl+PageUp" },
  { id: "nextTerminal", mac: "Cmd+Shift+]", other: "Ctrl+PageDown" },
  { id: "toggleDiff", mac: "Cmd+D", other: "Ctrl+Shift+D" },
  { id: "toggleGitPanel", mac: "Cmd+G", other: "Ctrl+Shift+G" },
  { id: "refreshDiff", mac: "Cmd+R", other: "Ctrl+Shift+R", consumeOn: "other" },
  { id: "toggleSidebar", mac: "Cmd+B", other: "Ctrl+Shift+B" },
  ...Array.from({ length: 9 }, (_, i) => ({
    id: `workspace${i + 1}`,
    mac: `Cmd+${i + 1}`,
    other: `Alt+${i + 1}`,
    consumeOn: "mac" as const,
  })),
];

const RESERVED: Record<Platform, string[]> = {
  mac: ["Cmd+Q", "Cmd+H", "Cmd+C", "Cmd+V", "Cmd+X", "Cmd+A", "Cmd+Z", "Cmd+Shift+Z"],
  other: ["Ctrl+Shift+C", "Ctrl+Shift+V"],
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

export function coreBindings(platform: Platform): Map<string, CoreAction> {
  return new Map(CORE_ACTIONS.map((a) => [parseKey(a[platform], platform)!, a]));
}

export function reservedCodes(platform: Platform): Set<string> {
  return new Set(RESERVED[platform].map((k) => parseKey(k, platform)!));
}

const MAC_GLYPHS: Record<string, string> = { Mod: "⌘", Alt: "⌥", Shift: "⇧" };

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
