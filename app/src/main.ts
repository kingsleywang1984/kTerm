import "@xterm/xterm/css/xterm.css";
import { listen } from "@tauri-apps/api/event";
import { homeDir } from "@tauri-apps/api/path";
import {
  DiffTarget,
  pinStatus,
  ptyKillAll,
  ptyWrite,
  stressMode,
  tabLocation,
  pluginCommand,
  pluginFocus,
  startPlugins,
  startupConfig,
} from "./api";
import type { PluginManifest } from "./api";
import type { DiffView } from "./diff-view";
import { GitPanel } from "./git-panel";
import { CollapsiblePanel } from "./resizer";
import { Sidebar } from "./sidebar";
import { Badges } from "./badges";
import { PluginStatus, StatusBar, StatusItem } from "./status-bar";
import { TabBar } from "./tab-bar";
import { Pin, TabInfo, diffTargetFor, pinRefresh, tabTitle } from "./tabs";
import { TerminalTab } from "./terminal-tab";
import { exitStatus, insertSpacing, stripControl } from "./plugins";
import { ShortcutsPanel } from "./shortcuts-panel";
import { Shortcuts, eventCode } from "./shortcuts";
import { Workspace, WorkspaceStore } from "./workspaces";

const LOCATION_POLL_MS = 3000;

const store = new WorkspaceStore();
const terminals = new Map<number, TerminalTab>();
const container = document.getElementById("terminals")!;
const sidebar = new Sidebar(document.getElementById("workspaces")!, {
  select: activateWorkspace,
  rename: (id, name) => {
    const ws = store.get(id);
    if (ws) ws.name = name;
  },
});
const tabBar = new TabBar(document.getElementById("tabbar")!, {
  select: activateTerminal,
  rename: (id, title) => {
    const tab = store.terminal(id);
    if (tab) tab.manualTitle = title;
    render();
  },
});
const statusBar = new StatusBar(document.getElementById("statusbar")!);
let visibleId: number | undefined;
let openToken = 0;
let shortcuts: Shortcuts = { bindings: {}, entries: [], notices: [], consumed: [] };
let configPath = "";
let cliHint = false;
let shortcutsPanel: ShortcutsPanel | undefined;
const NOTICE_MS = 10000;
const pluginManifests = new Map<string, PluginManifest>();
const pluginStatus = new Map<string, PluginStatus>();
const terminalStatus = new Map<number, Map<string, PluginStatus>>();
const badges = new Badges();
let notices: string[] = [];
let noticeTimer: ReturnType<typeof setTimeout> | undefined;

function visible(): TerminalTab | undefined {
  return visibleId === undefined ? undefined : terminals.get(visibleId);
}

function addWorkspace(): Workspace {
  const ws = store.addWorkspace();
  sidebar.add(ws);
  store.activate(ws.id);
  return ws;
}

async function newWorkspace(): Promise<TerminalTab> {
  return newTerminal(addWorkspace().id);
}

async function newTerminal(workspaceId: number): Promise<TerminalTab> {
  const info = store.addTerminal(workspaceId);
  const terminal = new TerminalTab(info.id, container);
  terminal.onTitle = (title) => {
    const ws = store.workspaceOf(info.id);
    if (ws?.tabs.update(info.id, { programTitle: title }) && ws === store.active()) scheduleRender();
  };
  terminals.set(info.id, terminal);
  render();
  await terminal.start();
  return terminal;
}

let renderScheduled = false;

function scheduleRender(): void {
  if (renderScheduled) return;
  renderScheduled = true;
  requestAnimationFrame(() => {
    renderScheduled = false;
    render();
  });
}

function render(): void {
  const ws = store.active();
  const tab = store.activeTerminal();
  if (visibleId !== tab?.id) {
    openToken++;
    closeGitPanel();
    closeDiff();
    visible()?.hide();
    visibleId = tab?.id;
    visible()?.show();
    if (tab) refreshLocation(tab).then((changed) => changed && render());
  }
  if (!(document.activeElement instanceof HTMLInputElement)) focusTerminal();
  sidebar.setActive(ws?.id);
  renderBadges();
  renderStatus();
}

function renderBadges(): void {
  const seen = document.hasFocus() ? visibleId : undefined;
  if (seen !== undefined) badges.viewed(seen);
  tabBar.render(store.active(), (tab) => (tab === seen ? undefined : badges.of(tab)));
  for (const ws of store.all()) sidebar.setBadge(ws.id, badges.ofAny(ws.tabs.list().map((t) => t.id).filter((id) => id !== seen)));
}

function renderStatus(): void {
  const tab = store.activeTerminal();
  const local = tab ? [...(terminalStatus.get(tab.id)?.values() ?? [])] : [];
  const global = [...pluginStatus].map(([id, status]) => ({ name: pluginManifests.get(id)?.label ?? pluginManifests.get(id)?.name ?? id, status }));
  statusBar.render(tab, notices, local, global);
}

function showNotices(messages: string[], mark = "⚠ "): void {
  if (messages.length === 0) return;
  notices = [...new Set([...notices, ...messages.map((m) => `${mark}${m}`)])];
  renderStatus();
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => {
    notices = [];
    renderStatus();
  }, NOTICE_MS);
}

function insertText(text: string): void {
  const terminal = visible();
  const clean = stripControl(text);
  if (!terminal || !clean) return;
  const written = insertSpacing(clean, terminal.insertTail);
  ptyWrite(terminal.id, written).catch(() => {});
  terminal.insertTail = !/\s$/.test(written);
}

function onPluginMessage(id: string, line: string): void {
  if (!pluginManifests.has(id)) return;
  const message = JSON.parse(line);
  if (message.type === "notice" && message.text) showNotices([String(message.text)], "");
  else if (message.type === "insertText") insertText(String(message.text ?? ""));
  else if (message.type === "status" && setPluginStatus(id, message.terminal, parseStatus(message))) renderStatus();
  else if (message.type === "badge" && typeof message.terminal === "number" && terminals.has(message.terminal)) {
    badges.set(id, message.terminal, message.state === "done" || message.state === "waiting" ? message.state : null);
    renderBadges();
  }
}

function parseStatus(message: { text?: unknown; items?: unknown }): PluginStatus | undefined {
  if (Array.isArray(message.items)) {
    const levels = ["ok", "info", "accent", "warn", "critical"];
    const items: StatusItem[] = message.items
      .filter((i) => typeof i?.label === "string")
      .map((i) => ({
        label: i.label,
        percent: typeof i.percent === "number" ? i.percent : undefined,
        level: levels.includes(i.level) ? i.level : "ok",
        hint: typeof i.hint === "string" ? i.hint : undefined,
      }));
    return items.length ? items : undefined;
  }
  return message.text ? String(message.text) : undefined;
}

function put(statuses: Map<string, PluginStatus>, id: string, status: PluginStatus | undefined): void {
  if (status === undefined) statuses.delete(id);
  else statuses.set(id, status);
}

function setPluginStatus(id: string, terminal: unknown, status: PluginStatus | undefined): boolean {
  if (typeof terminal !== "number") {
    put(pluginStatus, id, status);
    return true;
  }
  if (!terminals.has(terminal)) return false;
  if (!terminalStatus.has(terminal)) terminalStatus.set(terminal, new Map());
  put(terminalStatus.get(terminal)!, id, status);
  return terminal === store.activeTerminal()?.id;
}

function onPluginExit(id: string, code: number): void {
  badges.forgetPlugin(id);
  renderBadges();
  for (const statuses of terminalStatus.values()) statuses.delete(id);
  const last = pluginStatus.get(id);
  const name = pluginManifests.get(id)?.name ?? id;
  put(pluginStatus, id, exitStatus(typeof last === "string" ? last : undefined, code, name));
  renderStatus();
}

async function loadConfig(): Promise<string[]> {
  const config = await startupConfig();
  const previous = new Map([...pluginManifests].map(([id, p]) => [id, JSON.stringify(p)]));
  pluginManifests.clear();
  config.plugins.forEach((p) => pluginManifests.set(p.id, p));
  shortcuts = config.shortcuts;
  configPath = config.configPath;
  cliHint = config.cli;
  for (const statuses of [pluginStatus, ...terminalStatus.values()]) {
    for (const id of [...statuses.keys()]) if (!pluginManifests.has(id)) statuses.delete(id);
  }
  for (const [id, manifest] of previous) {
    if (JSON.stringify(pluginManifests.get(id)) !== manifest) badges.forgetPlugin(id);
  }
  renderStatus();
  renderBadges();
  return [...config.errors, ...config.shortcuts.notices];
}

function focusTerminal(): void {
  if (!diffView && !gitPanel && !shortcutsPanel) visible()?.focus();
}

function toggleShortcuts(): void {
  if (shortcutsPanel) closeShortcuts();
  else {
    openToken++;
    shortcutsPanel = new ShortcutsPanel(document.body, shortcuts.entries, configPath, cliHint);
  }
}

function closeShortcuts(): void {
  shortcutsPanel?.dispose();
  shortcutsPanel = undefined;
  focusTerminal();
}

function activateWorkspace(id: number): void {
  store.activate(id);
  render();
}

function activateTerminal(id: number): void {
  const ws = store.workspaceOf(id);
  if (!ws) return;
  store.activate(ws.id);
  ws.tabs.activate(id);
  render();
}

function closeTerminal(id: number): void {
  const terminal = terminals.get(id);
  const ws = store.workspaceOf(id);
  if (!terminal || !ws) return;
  if (visibleId === id) {
    closeGitPanel();
    closeDiff();
    visibleId = undefined;
  }
  terminal.dispose();
  terminals.delete(id);
  terminalStatus.delete(id);
  badges.forgetTerminal(id);
  store.removeTerminal(id);
  if (!store.get(ws.id)) sidebar.remove(ws.id);
  if (store.all().length === 0) newWorkspace();
  else render();
}

let diffView: DiffView | undefined;

async function openDiff(target: DiffTarget | undefined, title: string): Promise<void> {
  const token = ++openToken;
  closeDiff();
  const { DiffView } = await import("./diff-view");
  if (token !== openToken) return;
  closeDiff();
  diffView = new DiffView(container, target, title);
}

function closeDiff(): void {
  if (!diffView) return;
  diffView.dispose();
  diffView = undefined;
  focusTerminal();
}

let gitPanel: GitPanel | undefined;

function closeGitPanel(): void {
  gitPanel?.dispose();
  gitPanel = undefined;
  focusTerminal();
}

async function openGitPanel(tab: TabInfo): Promise<void> {
  if (!(await refreshBeforeOpen(tab))) return;
  closeGitPanel();
  gitPanel = new GitPanel(container, tab.repoRoot, tab.pin, (pin) => {
    closeGitPanel();
    setPin(tab, pin);
    if (pin) openDiff(pin.target, pin.label);
  });
}

function setPin(tab: TabInfo, pin: Pin | undefined): void {
  tab.pin = pin;
  tab.pinnedBranch = undefined;
  render();
}

async function refreshBeforeOpen(tab: TabInfo): Promise<boolean> {
  const token = ++openToken;
  if (await refreshLocation(tab)) render();
  return token === openToken && visibleId === tab.id;
}

async function openTabDiff(tab: TabInfo): Promise<void> {
  if (!(await refreshBeforeOpen(tab))) return;
  await openDiff(diffTargetFor(tab), tab.pin?.label ?? tabTitle(tab));
}

async function refreshLocation(tab: TabInfo): Promise<boolean> {
  const withGit = tab.id === visibleId;
  const location = await tabLocation(tab.id, withGit).catch(() => null);
  const tabs = store.workspaceOf(tab.id)?.tabs;
  if (!tabs) return false;
  let changed = false;
  if (location) {
    changed = tabs.update(
      tab.id,
      withGit
        ? { cwd: location.cwd, repoRoot: location.repoRoot ?? undefined, branch: location.branch ?? undefined }
        : { cwd: location.cwd },
    );
  }
  const pin = tab.pin;
  if (pin && withGit) {
    const info = await pinStatus(pin.target).catch(() => undefined);
    const patch = pinRefresh(pin, tab.pin, info);
    if (patch) changed = tabs.update(tab.id, patch) || changed;
  }
  return changed;
}

async function pollLocations(): Promise<void> {
  let changed = false;
  if (!document.hidden) for (const tab of store.terminals()) changed = (await refreshLocation(tab)) || changed;
  if (changed) render();
  setTimeout(pollLocations, LOCATION_POLL_MS);
}

function cycleTerminal(delta: number): void {
  if (store.cycle(delta)) render();
}

function onKeyDown(e: KeyboardEvent): void {
  if (e.key === "Escape") openToken++;
  if (e.key === "Escape" && (shortcutsPanel || gitPanel || diffView)) {
    e.preventDefault();
    if (shortcutsPanel) closeShortcuts();
    else if (gitPanel) closeGitPanel();
    else closeDiff();
    return;
  }
  const code = eventCode(e);
  const binding = shortcuts.bindings[code];
  if (shortcutsPanel && binding && !(binding.kind === "core" && binding.id === "showShortcuts")) closeShortcuts();
  let handled = false;
  if (binding?.kind === "core") {
    handled = runAction(binding.id);
  } else if (binding) {
    if (!e.repeat) pluginCommand(binding.id, binding.command).catch((err) => showNotices([String(err)]));
    handled = true;
  }
  handled ||= shortcuts.consumed.includes(code);
  if (handled) {
    e.preventDefault();
    e.stopPropagation();
  }
}

function runAction(id: string): boolean {
  const ws = store.active();
  const tab = store.activeTerminal();
  const terminal = /^terminal([1-9])$/.exec(id);
  if (terminal) {
    const target = ws?.tabs.list()[Number(terminal[1]) - 1];
    if (target) activateTerminal(target.id);
    return target !== undefined;
  }
  const workspace = /^workspace([1-9])$/.exec(id);
  if (workspace) {
    const target = store.byIndex(Number(workspace[1]) - 1);
    if (target) activateWorkspace(target.id);
    return target !== undefined;
  }
  switch (id) {
    case "newWorkspace":
      newWorkspace();
      return true;
    case "newTerminal":
      if (ws) newTerminal(ws.id);
      return ws !== undefined;
    case "closeTerminal":
      if (tab) closeTerminal(tab.id);
      return tab !== undefined;
    case "previousTerminal":
      cycleTerminal(-1);
      return true;
    case "nextTerminal":
      cycleTerminal(1);
      return true;
    case "toggleDiff":
      if (tab) diffView ? closeDiff() : openTabDiff(tab);
      return tab !== undefined;
    case "toggleGitPanel":
      if (tab) gitPanel ? closeGitPanel() : openGitPanel(tab);
      return tab !== undefined;
    case "refreshDiff":
      diffView?.refresh();
      return diffView !== undefined;
    case "showShortcuts":
      toggleShortcuts();
      return true;
    case "toggleSidebar":
      diffView ? diffView.toggleFiles() : sidebarPanel.toggle();
      return true;
  }
  return false;
}

const sidebarPanel = new CollapsiblePanel(document.getElementById("sidebar-handle")!, document.getElementById("sidebar")!, 120, 600);
new ResizeObserver(() => visible()?.fit()).observe(container);
window.addEventListener("keydown", onKeyDown, true);
listen<number>("pty-exit", (e) => closeTerminal(e.payload));
const pluginListeners = Promise.all([
  listen<{ id: string; line: string }>("plugin-message", (e) => onPluginMessage(e.payload.id, e.payload.line)),
  listen<{ id: string; code: number }>("plugin-exit", (e) => onPluginExit(e.payload.id, e.payload.code)),
]);
window.addEventListener("blur", () => {
  pluginFocus(false).catch(() => {});
  renderBadges();
});
window.addEventListener("focus", () => {
  pluginFocus(true).catch(() => {});
  renderBadges();
});
listen<string[]>("config-changed", (e) => {
  loadConfig()
    .then(() => showNotices(e.payload))
    .then(startPlugins)
    .then(showNotices)
    .catch((err) => showNotices([String(err)]));
});
loadConfig()
  .then(showNotices)
  .catch((e) => showNotices([String(e)]))
  .then(() => pluginListeners)
  .then(startPlugins)
  .then((errors) => showNotices(errors))
  .catch((e) => showNotices([String(e)]));
setTimeout(pollLocations, LOCATION_POLL_MS);
homeDir()
  .then((home) => {
    statusBar.home = home;
    render();
  })
  .catch(() => {});
Promise.all([ptyKillAll().catch(() => {}), stressMode()]).then(async ([, on]) => {
  if (!on) return void newWorkspace();
  addWorkspace();
  const { stress } = await import("./stress");
  stress({
    newTab: () => newTerminal(store.activeId!),
    closeTab: closeTerminal,
    activate: activateTerminal,
  });
});
