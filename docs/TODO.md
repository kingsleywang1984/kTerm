# TODO

Planned work, in order.

1. **Plugin system** — voice becomes the first plugin (`docs/superpowers/specs/2026-11-28-plugin-system-design.md`).
2. **Configurable shortcuts** — read core and plugin shortcuts from `~/.config/kterm/config.json`; add an in-app shortcut list (e.g. `Cmd+/`) so users can discover them without reading the source.
3. **Claude Code usage plugin** — per-terminal status (token usage, session state); needs optional per-terminal status and launch-time plugins in the plugin protocol.
4. **MCP control interface** — let agents running in kTerm open tabs/workspaces and run commands, with explicit permissions.
5. **Plugin sandboxing** — plugins run as the user with full file/network access; the manifest only limits what they can make kTerm do. kTerm itself must stay unsandboxed (child shells inherit the sandbox, which breaks a terminal). Options to evaluate when third-party plugins appear:
   - `sandbox-exec` profiles per plugin: simplest, but deprecated by Apple.
   - Plugins as sandboxed helper app bundles with their own entitlements (e.g. `com.apple.security.device.audio-input`, `network.client`): Apple-supported, but needs per-plugin signing and complicates building from source.
   - WebAssembly plugins (WASI, capability-based): strong isolation, but no native GPU/mic access, so not viable for voice-like plugins.

Deferred minors:
- Voice resampler drops fractional samples and has no phase carry across audio callback chunks.
- A branch pin is cleared when the worktree it was recorded from is deleted, even if the branch still exists.
