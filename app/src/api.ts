import type { Permissions } from "./plugin-calls";
import type { Shortcuts } from "./shortcuts";
import { Channel, invoke } from "@tauri-apps/api/core";

export type TabLocation = { cwd: string; repoRoot: string | null; branch: string | null };

export function ptySpawn(id: number, cols: number, rows: number, cwd: string | undefined, onData: (bytes: Uint8Array) => void) {
  const channel = new Channel<ArrayBuffer>();
  channel.onmessage = (buf) => onData(new Uint8Array(buf));
  return invoke<void>("pty_spawn", { id, cols, rows, cwd: cwd ?? null, onData: channel });
}

export const ptyWrite = (id: number, data: string) => invoke<void>("pty_write", { id, data });
export const ptyResize = (id: number, cols: number, rows: number) => invoke<void>("pty_resize", { id, cols, rows });
export const ptyKill = (id: number) => invoke<void>("pty_kill", { id });
export const ptyKillAll = () => invoke<void>("pty_kill_all");
export const ptyAck = (id: number, bytes: number) => invoke<void>("pty_ack", { id, bytes });
export const pinStatus = (target: DiffTarget) => invoke<{ branch: string | null } | null>("pin_status", { target });
export const tabLocation = (id: number, withGit: boolean) => invoke<TabLocation | null>("tab_location", { id, withGit });
export type PluginManifest = {
  id: string;
  name: string;
  label?: string;
};

export type StartupConfig = {
  plugins: PluginManifest[];
  errors: string[];
  shortcuts: Shortcuts;
  configPath: string;
  cli: boolean;
  permissions: Permissions;
  assistant: string | null;
  voice: { name: string; aliases: string[]; endPhrases: string[]; confirmPhrases: string[]; cancelPhrases: string[]; idleSeconds: number } | null;
};

export type SavedTab = { plugin: string; cwd: string; command: string[]; title: string | null; key?: string };
export type SavedSession = { version: number; workspaces: { name: string | null; tabs: SavedTab[] }[] };

export const startupConfig = () => invoke<StartupConfig>("startup_config");
export const takeSession = () => invoke<SavedSession | null>("take_session");
export const saveSession = (snapshot: SavedSession) => invoke<void>("save_session", { snapshot });
export const startPlugins = () => invoke<string[]>("start_plugins");
export const pluginCommand = (id: string, name: string) => invoke<void>("plugin_command", { id, name });
export const pluginSend = (id: string, message: unknown) => invoke<boolean>("plugin_send", { id, message });
export const publish = (topic: string, data: unknown, terminal: number) => invoke<void>("publish", { topic, data, terminal });
export const pluginFocus = (focused: boolean) => invoke<void>("plugin_focus", { focused });
export const stressMode = () => invoke<boolean>("stress_mode");
export const mark = (label: string) => invoke<void>("mark", { label });

export type DiffTarget = { kind: "workTree"; dir: string } | { kind: "branch"; root: string; branch: string };
export type FileStatus = "added" | "modified" | "deleted" | "renamed";
export type FileChange = {
  path: string;
  oldPath: string | null;
  status: FileStatus;
  additions: number;
  deletions: number;
  binary: boolean;
};
export type Versions = { old: string | null; new: string | null; binary: boolean; truncated: boolean };
export type GitTarget = { branch: string | null; worktree: string | null; isCurrent: boolean };

export const diffSummary = (target: DiffTarget) => invoke<FileChange[]>("diff_summary", { target });
export const diffVersions = (target: DiffTarget, path: string, oldPath: string | null) =>
  invoke<Versions>("diff_versions", { target, path, oldPath });
export const gitTargets = (root: string) => invoke<GitTarget[]>("git_targets", { root });
export type Repo = { id: string; main: string };
export type ChangedWorktree = { path: string; branch: string | null; files: number };
export const knownRepos = () => invoke<Repo[]>("known_repos");
export const changedWorktrees = (repoId: string) => invoke<ChangedWorktree[]>("changed_worktrees", { repoId });
