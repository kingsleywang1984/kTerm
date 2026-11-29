# TODO

Planned work, in order.

1. **Plugin system** — voice becomes the first plugin (`docs/superpowers/specs/2026-11-28-plugin-system-design.md`).
2. **Configurable shortcuts** — read core and plugin shortcuts from `~/.config/kterm/config.json`; add an in-app shortcut list (e.g. `Cmd+/`) so users can discover them without reading the source; add `Cmd+Alt+1`–`9` to jump to the Nth terminal tab of the current workspace.
3. **Claude Code usage plugin** — per-terminal status (token usage, session state); needs optional per-terminal status and launch-time plugins in the plugin protocol.
4. **MCP control interface** — let agents running in kTerm open tabs/workspaces and run commands, with explicit permissions.
5. **Plugin sandboxing** — plugins run as the user with full file/network access; the manifest only limits what they can make kTerm do. kTerm itself must stay unsandboxed (child shells inherit the sandbox, which breaks a terminal). Options to evaluate when third-party plugins appear:
   - `sandbox-exec` profiles per plugin: simplest, but deprecated by Apple.
   - Plugins as sandboxed helper app bundles with their own entitlements (e.g. `com.apple.security.device.audio-input`, `network.client`): Apple-supported, but needs per-plugin signing and complicates building from source.
   - WebAssembly plugins (WASI, capability-based): strong isolation, but no native GPU/mic access, so not viable for voice-like plugins.

6. **Linux/Windows port** — the code is structured for it (`platform.rs`, `shortcuts.ts`, CI). Known gaps: no cwd detection on Windows; the Edit menu's copy/paste accelerators may collide with terminal `Ctrl+C`/`Ctrl+V` on Linux/Windows (route copy/paste through `Ctrl+Shift+C/V` instead); packaging and install scripts are macOS-only (`install.sh`, `measure.sh`); on Linux, closing a tab whose shell left a background job that ignores SIGHUP keeps the PTY reader threads alive until that job exits (macOS revokes the terminal when the shell exits, Linux does not; needs an interruptible PTY read).

Deferred minors:
- Voice resampler drops fractional samples and has no phase carry across audio callback chunks.
- A branch pin is cleared when the worktree it was recorded from is deleted, even if the branch still exists.
