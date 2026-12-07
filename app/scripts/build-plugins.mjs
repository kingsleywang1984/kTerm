import { execFileSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const app = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const pluginsRoot = resolve(app, "../plugins");
const dist = join(app, "src-tauri/plugins-dist");
const windows = process.platform === "win32";

const WINDOWS_EXECUTABLES = [".exe", ".cmd", ".bat", ".com"];
const executable = (command) =>
  windows && !WINDOWS_EXECUTABLES.includes(extname(command).toLowerCase()) ? `${command}.exe` : command;

mkdirSync(dist, { recursive: true });
for (const entry of readdirSync(dist)) {
  if (entry !== ".gitkeep") rmSync(join(dist, entry), { recursive: true, force: true });
}

const cargoBuild = (dir, command) => {
  execFileSync("cargo", ["build", "--release", "--manifest-path", join(dir, "Cargo.toml")], { stdio: "inherit", cwd: dir });
  return join(dir, "target/release", command);
};

const install = (source, target) => {
  mkdirSync(dirname(target), { recursive: true });
  cpSync(source, target);
  if (!windows) chmodSync(target, 0o755);
};

for (const id of existsSync(pluginsRoot) ? readdirSync(pluginsRoot) : []) {
  const dir = join(pluginsRoot, id);
  const manifest = join(dir, "plugin.json");
  if (!existsSync(manifest)) continue;
  const command = executable(JSON.parse(readFileSync(manifest, "utf8")).command);
  const source = existsSync(join(dir, "Cargo.toml")) ? cargoBuild(dir, command) : join(dir, command);
  mkdirSync(join(dist, id), { recursive: true });
  cpSync(manifest, join(dist, id, "plugin.json"));
  install(source, join(dist, id, command));
}

const cli = cargoBuild(join(app, "kterm"), executable("kterm"));
for (const name of ["kterm", "kterm-send"]) install(cli, join(app, "src-tauri/helpers-dist", executable(name)));
