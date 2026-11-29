# TODO

Planned work, in order.

1. **`kterm` command line** — a `kterm` command on the PATH of kTerm shells: `kterm plugins` (list bundled and personal plugins with description and enabled state), `kterm plugins enable|disable <id>` (edits `config.json`, then reloads plugins in the running kTerm or says to restart), `kterm shortcuts`, and `kterm send <topic>` replacing `kterm-send`. Needs manifest `description`, discovery of disabled plugins, and request/response over the event socket. Keep `⌘/` for shortcuts (works inside full-screen programs) with a hint pointing to `kterm plugins`. Not in-terminal `/` commands: kTerm cannot see a typed line, and `/` belongs to Claude, vim and the shell.
2. **Claude attention plugin** — mark a tab when its Claude session waits for input (Claude `Notification`/`Stop`/`UserPromptSubmit` hooks → `$KTERM_SEND claude.…` topics); needs a `badge` plugin message and capability. Designed in `docs/superpowers/specs/2026-11-30-claude-usage-plugin-design.md`.
3. **Plugins for other coding agents** (Codex, Gemini CLI, opencode, …) — one plugin per agent following the agent-integration pattern in `docs/plugins.md`; check what data each agent exposes (hooks, notify, status line) first.
4. **MCP control interface** — let agents running in kTerm open tabs/workspaces and run commands, with explicit permissions.
5. **Plugin sandboxing** — plugins run as the user with full file/network access; the manifest only limits what they can make kTerm do. kTerm itself must stay unsandboxed (child shells inherit the sandbox, which breaks a terminal). Options to evaluate when third-party plugins appear:
   - `sandbox-exec` profiles per plugin: simplest, but deprecated by Apple.
   - Plugins as sandboxed helper app bundles with their own entitlements (e.g. `com.apple.security.device.audio-input`, `network.client`): Apple-supported, but needs per-plugin signing and complicates building from source.
   - WebAssembly plugins (WASI, capability-based): strong isolation, but no native GPU/mic access, so not viable for voice-like plugins.

6. **Linux/Windows port** — the code is structured for it (`platform.rs`, `shortcuts.ts`, CI). Known gaps: no cwd detection on Windows; no plugin event channel (`KTERM_SEND`) on Windows (needs a named pipe in `platform::listen_events` and `kterm-send`); the Edit menu's copy/paste accelerators may collide with terminal `Ctrl+C`/`Ctrl+V` on Linux/Windows (route copy/paste through `Ctrl+Shift+C/V` instead); packaging and install scripts are macOS-only (`install.sh`, `measure.sh`); on Linux, closing a tab whose shell left a background job that ignores SIGHUP keeps the PTY reader threads alive until that job exits (macOS revokes the terminal when the shell exits, Linux does not; needs an interruptible PTY read).

Deferred minors:
- Voice resampler drops fractional samples and has no phase carry across audio callback chunks.
- A branch pin is cleared when the worktree it was recorded from is deleted, even if the branch still exists.
- A shortcut override for a disabled or missing plugin is reported as "unknown shortcut action" at every startup.
- Moving a key to another action still reports "already in use" for the default that lost it, at every startup.
- Holding `⌘/` toggles the shortcut list on key repeat (same for `⌘D`/`⌘G`).
- Opening the shortcut list before the config has loaded shows only the defaults; the list cannot be closed with the mouse.
- Shortcut overrides are ignored if the app's resource directory cannot be found.
- A plugin manifest that maps two keys to the same command shares one override id.
