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
  pluginSend,
  publish,
  saveSession,
  startPlugins,
  startupConfig,
  takeSession,
} from "./api";
import type { PluginManifest, StartupConfig, SavedSession, SavedTab } from "./api";
import type { DiffView } from "./diff-view";
import { GitPanel } from "./git-panel";
import { CollapsiblePanel } from "./resizer";
import { Sidebar } from "./sidebar";
import { AssistantView, Transcript } from "./assistant";
import { Badges } from "./badges";
import { Card, CardQueue, CardView, ClosedCards, parseCard } from "./cards";
import { AgentState, CallHost, Permissions, handleCall, levelFor, lookingAt, terminalInfos } from "./plugin-calls";
import { PluginStatus, StatusBar, StatusItem } from "./status-bar";
import { TabBar } from "./tab-bar";
import { Pin, TabInfo, diffTargetFor, pinRefresh, tabTitle } from "./tabs";
import { TerminalTab } from "./terminal-tab";
import { exitStatus, insertSpacing, stripControl } from "./plugins";
import { ShortcutsPanel } from "./shortcuts-panel";
import { Shortcuts, eventCode } from "./shortcuts";
import { Workspace, WorkspaceStore, workspaceName } from "./workspaces";
import { ResumeMap, commandLine, onFirstOutput, snapshot } from "./session";
import { VoiceSession } from "./voice-mode";
import { FogView } from "./fog";

const LOCATION_POLL_MS = 3000;
const RESUME_CONFIRM_MS = 120_000;
const SUBMIT_DELAY_MS = 80;

const store = new WorkspaceStore();
const terminals = new Map<number, TerminalTab>();
const container = document.getElementById("terminals")!;
const sidebar = new Sidebar(document.getElementById("workspaces")!, {
  select: activateWorkspace,
  rename: (id, name) => {
    const ws = store.get(id);
    if (ws) ws.name = name;
    saveSnapshot();
  },
});
const tabBar = new TabBar(document.getElementById("tabbar")!, {
  select: activateTerminal,
  rename: (id, title) => {
    const tab = store.terminal(id);
    if (tab) tab.manualTitle = title;
    render();
    saveSnapshot();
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
const agentStates = new Map<number, AgentState & { plugin: string }>();
let notices: string[] = [];
let noticeTimer: ReturnType<typeof setTimeout> | undefined;
const TYPING_MS = 3000;
let permissions: Permissions = {};
const cards = new CardQueue();
const cardView = new CardView(container, cardLocation, onCardAction);
let cardTimer: ReturnType<typeof setTimeout> | undefined;
let confirmations = 0;
let assistantId: string | undefined;
let voice: StartupConfig["voice"] = null;
const resume = new ResumeMap();
const emptySnapshot = JSON.stringify(snapshot([], resume, new Set()));
let savedSnapshot = emptySnapshot;
const transcript = new Transcript();
const fog = new FogView(document.body, transcript);
const assistantView = new AssistantView(
  document.getElementById("card")!,
  document.getElementById("statusbar")!,
  transcript,
  (text) => assistantId && pluginSend(assistantId, { type: "userMessage", text }).catch(() => {}),
  focusTerminal,
  () => voiceSession.render(),
);
const voiceSession = new VoiceSession(fog, (text) => assistantView.say(text), (id) => (id !== undefined && terminals.has(id) ? activateTerminal(id) : render()), onVoiceMode, pendingAnswer, () => cardView.settled);

function visible(): TerminalTab | undefined {
  return visibleId === undefined ? undefined : terminals.get(visibleId);
}

function saveSnapshot(): void {
  if (resume.empty && savedSnapshot === emptySnapshot) return;
  const workspaces = store.all().map((ws) => ({ name: ws.name, tabs: ws.tabs.list().map((t) => ({ id: t.id, key: t.key, title: t.manualTitle || undefined })) }));
  const next = snapshot(workspaces, resume, new Set(pluginManifests.keys()));
  const json = JSON.stringify(next);
  if (json === savedSnapshot) return;
  savedSnapshot = json;
  saveSession(next).catch(() => {});
}

function addWorkspace(name?: string): Workspace {
  const ws = store.addWorkspace();
  ws.name = name;
  sidebar.add(ws);
  store.activate(ws.id);
  return ws;
}

async function newWorkspace(cwd?: string, command?: string): Promise<TerminalTab> {
  return newTerminal(addWorkspace().id, cwd, undefined, command);
}

async function newTerminal(workspaceId: number, cwd?: string, saved?: SavedTab, command = saved && commandLine(saved.command)): Promise<TerminalTab> {
  const info = store.addTerminal(workspaceId);
  const terminal = new TerminalTab(info.id, container);
  terminal.onTitle = (title) => {
    const ws = store.workspaceOf(info.id);
    if (ws?.tabs.update(info.id, { programTitle: title }) && ws === store.active()) scheduleRender();
  };
  if (saved) {
    info.manualTitle = saved.title ?? undefined;
    info.key = saved.key ?? info.key;
    resume.restored(info.id, saved);
  }
  terminal.onInput = renderCards;
  terminals.set(info.id, terminal);
  render();
  let armFallback: (() => void) | undefined;
  const written =
    command === undefined
      ? undefined
      : new Promise<void>((resolve, reject) => (armFallback = onFirstOutput(terminal, () => ptyWrite(info.id, `${command}\r`).then(resolve, reject))));
  written?.catch(() => {});
  await terminal.start(cwd);
  armFallback?.();
  await written;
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
  renderCards();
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

function insertText(source: string, text: string): void {
  const terminal = visible();
  const clean = stripControl(text);
  if (clean && voiceSession.route(clean, voice, store.activeTerminal()?.id, source)) return;
  if (!clean || assistantView.insert(clean) || !terminal) return;
  const written = insertSpacing(clean, terminal.insertTail);
  ptyWrite(terminal.id, written).catch(() => {});
  terminal.insertTail = !/\s$/.test(written);
}

function onPluginMessage(id: string, line: string): void {
  if (!pluginManifests.has(id)) return;
  const message = JSON.parse(line);
  if (message.type === "notice" && message.text) showNotices([String(message.text)], "");
  else if (message.type === "insertText") insertText(id, String(message.text ?? ""));
  else if (message.type === "status" && setPluginStatus(id, message.terminal, parseStatus(message))) renderStatus();
  else if (message.type === "badge" && typeof message.terminal === "number" && terminals.has(message.terminal)) {
    badges.set(id, message.terminal, message.state === "done" || message.state === "waiting" ? message.state : null);
    renderBadges();
  } else if (message.type === "agentState" && typeof message.terminal === "number" && terminals.has(message.terminal)) {
    if (typeof message.state === "string") {
      agentStates.set(message.terminal, { agent: String(message.agent ?? id), state: message.state, detail: typeof message.detail === "string" ? message.detail : undefined, plugin: id });
    } else agentStates.delete(message.terminal);
  } else if (message.type === "resume" && typeof message.terminal === "number" && terminals.has(message.terminal)) {
    resume.report(id, message.terminal, Array.isArray(message.command) ? { cwd: message.cwd, command: message.command } : null, Date.now());
    saveSnapshot();
  } else if (message.type === "call" && Number.isInteger(message.id)) onCall(id, message);
  else if (message.type === "card") onCardMessage(id, message);
  else if (message.type === "speaking") voiceSession.speech(message.active === true);
  else if (message.type === "assistantMessage" && id === assistantId && typeof message.turn === "string") {
    assistantView.chunk(message.turn, String(message.text ?? ""), message.done === true);
    voiceSession.reply(message.done === true);
    if (voiceSession.active) publish("assistant.reply", { turn: message.turn, text: String(message.text ?? ""), done: message.done === true }, 0).catch(() => {});
  }
}

function typingLeft(tab: TerminalTab | undefined): number {
  return TYPING_MS - (Date.now() - (tab?.lastInput ?? 0));
}

function typingRecently(): boolean {
  return typingLeft(visible()) > 0;
}

function renderCards(): void {
  clearTimeout(cardTimer);
  voiceSession.confirmation(assistantId !== undefined && cards.confirmPending(assistantId));
  if (cards.empty && !cardView.shown.length) return;
  const focused = document.hasFocus();
  const left = typingLeft(visible());
  cardView.show(cards.visible({ focused, looking: lookingAt(visibleId, { focused, fog: voiceSession.active }), typingRecently: left > 0, terminals: new Set(terminals.keys()) }));
  cards.reveal(cardView.shown);
  if (left > 0 && !cards.empty) cardTimer = setTimeout(renderCards, left);
}

function cardLocation(card: Card): string {
  const name = pluginManifests.get(card.plugin)?.name ?? card.plugin;
  if (card.terminal === undefined) return name;
  const ws = store.workspaceOf(card.terminal);
  const tab = ws?.tabs.get(card.terminal);
  return ws && tab ? `${workspaceName(ws)} · ${tabTitle(tab)}` : name;
}

function onVoiceMode(active: boolean): void {
  publish("assistant.mode", { active }, 0).catch(() => {});
  renderCards();
}

function pendingAnswer(): ((ok: boolean) => void) | undefined {
  const card = assistantId === undefined ? undefined : cards.confirmation(assistantId);
  return card && ((ok) => closeCard(card, ok ? "confirmed" : "cancelled"));
}

function openCard(card: Card): void {
  cards.add(card);
  renderCards();
  const { id, plugin, terminal, title, detail, actions } = card;
  publish("card.open", { id, plugin, terminal, title, detail, actions, shown: cardView.shown.includes(card) }, terminal ?? 0).catch(() => {});
}

function closeCards({ cards: removed, outcome }: ClosedCards): void {
  for (const { id, plugin, terminal, title } of removed) publish("card.close", { id, plugin, terminal, title, outcome }, terminal ?? 0).catch(() => {});
  if (removed.length) renderCards();
}

function closeCard(card: Card, outcome: string): void {
  if (cards.close(card, outcome)) closeCards({ cards: [card], outcome });
}

function onCardAction(card: Card, action: string): void {
  if (card.confirm) return closeCard(card, action);
  if (action === "focus" && card.terminal !== undefined) activateTerminal(card.terminal);
  closeCard(card, action);
  pluginSend(card.plugin, { type: "cardAction", id: card.id, action }).catch(() => {});
}

function onCardMessage(plugin: string, message: Record<string, unknown>): void {
  const existing = typeof message.id === "string" ? cards.find(plugin, message.id) : undefined;
  if (message.close === true) {
    if (existing) closeCard(existing, "closed");
    return;
  }
  const card = parseCard(plugin, message);
  if (card && !existing && (card.terminal === undefined || terminals.has(card.terminal))) openCard(card);
}

async function openTerminal(cwd?: string, workspace?: number, command?: string): Promise<TerminalTab> {
  if (workspace !== undefined && !store.get(workspace)) throw new Error("no such workspace");
  return workspace === undefined ? newWorkspace(cwd, command) : newTerminal(workspace, cwd, undefined, command);
}

async function withTerminal(terminal: number, act: (tab: TerminalTab) => unknown): Promise<boolean> {
  const tab = terminals.get(terminal);
  if (!tab) return false;
  await act(tab);
  return true;
}

function callHost(plugin: string): CallHost {
  return {
    level: (action) => levelFor(permissions, plugin, action),
    list: () => {
      const active = store.activeTerminal()?.id;
      return terminalInfos(store.all(), active, lookingAt(active, { focused: document.hasFocus(), fog: voiceSession.active }), agentStates);
    },
    output: (terminal, lines) => terminals.get(terminal)?.recentLines(lines),
    focus: (terminal) => {
      if (!terminals.has(terminal)) return false;
      activateTerminal(terminal);
      return true;
    },
    open: async (cwd, workspace) => (await openTerminal(cwd, workspace)).id,
    send: (terminal, text) =>
      withTerminal(terminal, async (tab) => {
        await ptyWrite(terminal, tab.bracketedPaste ? `\x1b[200~${text}\x1b[201~` : text);
        await new Promise((resolve) => setTimeout(resolve, SUBMIT_DELAY_MS));
        await ptyWrite(terminal, "\r");
      }),
    interrupt: (terminal) => withTerminal(terminal, () => ptyWrite(terminal, "\x03")),
    run: async (command, cwd, workspace) => (await openTerminal(cwd, workspace, command)).id,
    close: (terminal) => withTerminal(terminal, () => closeTerminal(terminal)),
    hasTerminal: (terminal) => store.terminal(terminal) !== undefined,
    hasWorkspace: (workspace) => store.get(workspace) !== undefined,
    bracketedPaste: (terminal) => terminals.get(terminal)?.bracketedPaste,
    typingIn: (terminal) => typingLeft(terminals.get(terminal)) > 0,
    confirm: (text) =>
      new Promise((resolve) => {
        const card: Card = {
          id: `confirm-${++confirmations}`,
          plugin,
          kind: "confirm",
          title: text,
          actions: [{ id: "cancelled", label: "Cancel" }, { id: "confirmed", label: "Confirm", primary: true }],
          confirm: resolve,
        };
        openCard(card);
      }),
    confirmPending: () => cards.confirmPending(plugin),
    pending: (id) => pluginSend(plugin, { type: "pending", id }).catch(() => {}),
    typing: () => typingRecently() || document.activeElement instanceof HTMLInputElement || diffView !== undefined || gitPanel !== undefined,
    isAssistant: () => plugin === assistantId,
  };
}

function onCall(plugin: string, message: { id: number; action?: unknown; args?: unknown; direct?: unknown }): void {
  const args = message.args && typeof message.args === "object" && !Array.isArray(message.args) ? (message.args as Record<string, unknown>) : {};
  const name = pluginManifests.get(plugin)?.name ?? plugin;
  handleCall(name, { id: message.id, action: String(message.action), args, direct: message.direct === true }, callHost(plugin))
    .then((result) => pluginSend(plugin, { type: "result", ...result }))
    .catch(() => {});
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
  if (id === assistantId) voiceSession.exit();
  voiceSession.exitFrom(id);
  badges.forgetPlugin(id);
  renderBadges();
  for (const [terminal, agent] of agentStates) {
    if (agent.plugin !== id) continue;
    agentStates.delete(terminal);
    publish("agent.state", { agent: agent.agent, state: null, detail: null, plugin: id }, terminal).catch(() => {});
  }
  closeCards(cards.forgetPlugin(id));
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
  permissions = config.permissions;
  assistantId = config.assistant ?? undefined;
  voice = config.voice;
  if (!voice) voiceSession.exit();
  if (!assistantId) assistantView.close();
  for (const statuses of [pluginStatus, ...terminalStatus.values()]) {
    for (const id of [...statuses.keys()]) if (!pluginManifests.has(id)) statuses.delete(id);
  }
  for (const [id, manifest] of previous) {
    if (JSON.stringify(pluginManifests.get(id)) === manifest) continue;
    badges.forgetPlugin(id);
    closeCards(cards.forgetPlugin(id));
  }
  saveSnapshot();
  renderStatus();
  renderBadges();
  return [...config.errors, ...config.shortcuts.notices];
}

function focusTerminal(): void {
  if (diffView || gitPanel || shortcutsPanel) return;
  if (voiceSession.active) voiceSession.focus();
  else visible()?.focus();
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
  agentStates.delete(id);
  closeCards(cards.forgetTerminal(id));
  resume.forgetTerminal(id);
  store.removeTerminal(id);
  saveSnapshot();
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
  if (changed) {
    render();
    saveSnapshot();
  }
  setTimeout(pollLocations, LOCATION_POLL_MS);
}

function cycleTerminal(delta: number): void {
  if (store.cycle(delta)) render();
}

function onKeyDown(e: KeyboardEvent): void {
  if (e.key === "Escape") openToken++;
  const confirming = (e.key === "Enter" || e.key === "Escape") && !e.isComposing && voiceSession.confirming;
  if (confirming && (fog.focused || document.activeElement === document.body)) {
    e.preventDefault();
    e.stopPropagation();
    if (!e.repeat) voiceSession.answer(e.key === "Enter");
    return;
  }
  if (e.key === "Escape" && !e.repeat && !confirming && voiceSession.exit()) {
    e.preventDefault();
    e.stopPropagation();
    return;
  }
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
    case "askAssistant":
      if (assistantId) assistantView.open();
      return assistantId !== undefined;
    case "toggleSidebar":
      diffView ? diffView.toggleFiles() : sidebarPanel.toggle();
      return true;
  }
  return false;
}

const sidebarPanel = new CollapsiblePanel(document.getElementById("sidebar-handle")!, document.getElementById("sidebar")!, 120, 600);
new ResizeObserver(() => {
  visible()?.fit();
  cardView.layout();
  cards.reveal(cardView.shown);
}).observe(container);
window.addEventListener("keydown", onKeyDown, true);
listen<number>("pty-exit", (e) => closeTerminal(e.payload));
const pluginListeners = Promise.all([
  listen<{ id: string; line: string }>("plugin-message", (e) => onPluginMessage(e.payload.id, e.payload.line)),
  listen<{ id: string; code: number }>("plugin-exit", (e) => onPluginExit(e.payload.id, e.payload.code)),
]);
window.addEventListener("blur", () => {
  pluginFocus(false).catch(() => {});
  renderBadges();
  renderCards();
});
window.addEventListener("focus", () => {
  pluginFocus(true).catch(() => {});
  renderBadges();
  renderCards();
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
function restoreSession(session: SavedSession): void {
  const restored = session.workspaces.map((saved) => {
    const ws = addWorkspace(saved.name ?? undefined);
    saved.tabs.forEach((tab) => newTerminal(ws.id, tab.cwd, tab).catch(() => {}));
    return ws;
  });
  activateWorkspace(restored[0].id);
  saveSnapshot();
  setTimeout(() => {
    resume.dropUnconfirmed();
    saveSnapshot();
  }, RESUME_CONFIRM_MS);
}

Promise.all([ptyKillAll().catch(() => {}), stressMode(), takeSession().catch(() => null)]).then(async ([, on, session]) => {
  if (!on && session) return restoreSession(session);
  if (!on) return void newWorkspace();
  addWorkspace();
  const { stress } = await import("./stress");
  stress({
    newTab: () => newTerminal(store.activeId!),
    closeTab: closeTerminal,
    activate: activateTerminal,
  });
});
