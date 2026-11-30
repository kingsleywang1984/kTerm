# TODO

Planned work, in order.

1. **Claude attention plugin** — mark a tab when its Claude session waits for input (Claude `Notification`/`Stop`/`UserPromptSubmit` hooks → `$KTERM_SEND claude.…` topics); needs a `badge` plugin message and capability. Designed in `docs/superpowers/specs/2026-11-30-claude-usage-plugin-design.md`.
2. **Plugins for other coding agents** (Codex, Gemini CLI, opencode, …) — one plugin per agent following the agent-integration pattern in `docs/plugins.md`; check what data each agent exposes (hooks, notify, status line) first.
3. **MCP control interface** — let agents running in kTerm open tabs/workspaces and run commands, with explicit permissions.
4. **Plugin sandboxing** — plugins run as the user with full file/network access; the manifest only limits what they can make kTerm do. kTerm itself must stay unsandboxed (child shells inherit the sandbox, which breaks a terminal). Options to evaluate when third-party plugins appear:
   - `sandbox-exec` profiles per plugin: simplest, but deprecated by Apple.
   - Plugins as sandboxed helper app bundles with their own entitlements (e.g. `com.apple.security.device.audio-input`, `network.client`): Apple-supported, but needs per-plugin signing and complicates building from source.
   - WebAssembly plugins (WASI, capability-based): strong isolation, but no native GPU/mic access, so not viable for voice-like plugins.

5. **Linux/Windows port** — the code is structured for it (`platform.rs`, `shortcuts.rs`, CI). Known gaps: no cwd detection on Windows; no plugin event channel or `kterm` command on Windows (needs a named pipe in `platform::listen_events` and `app/kterm`); the Edit menu's copy/paste accelerators may collide with terminal `Ctrl+C`/`Ctrl+V` on Linux/Windows (route copy/paste through `Ctrl+Shift+C/V` instead); packaging and install scripts are macOS-only (`install.sh`, `measure.sh`); on Linux, closing a tab whose shell left a background job that ignores SIGHUP keeps the PTY reader threads alive until that job exits (macOS revokes the terminal when the shell exits, Linux does not; needs an interruptible PTY read).

6. **Shell integration** (low priority) — load kTerm's own shell init automatically (zsh `ZDOTDIR`, bash `--init-file`, fish `XDG_CONFIG_DIRS`, as VS Code does) so `kterm` Tab completion works without editing shell config, and as the base for future features like command-finished markers. Must not break users' own shell setup.

Deferred minors:
- Voice resampler drops fractional samples and has no phase carry across audio callback chunks.
- A branch pin is cleared when the worktree it was recorded from is deleted, even if the branch still exists.
- A shortcut override for a disabled or missing plugin is reported as "unknown shortcut action" at every startup.
- Moving a key to another action still reports "already in use" for the default that lost it, at every startup.
- Holding `⌘/` toggles the shortcut list on key repeat (same for `⌘D`/`⌘G`).
- Shortcuts (and the shortcut list) are empty until the frontend has loaded the resolved table from the backend; the list cannot be closed with the mouse.
- A plugin manifest that maps two keys to the same command shares one override id.
- `kterm` is not found when a shell rc resets PATH (`$KTERM_SEND` still works).
- Diff view: `versions` re-derives the base and runs several git commands per file selection; `git diff --raw` in the summary could carry blob ids and filter/binary flags so selection only reads blobs. Branch targets use the work tree's `.gitattributes`.
