# TODO

Planned work, in order.

1. **Manager agent** — an ACP agent the user talks to that watches all workers and speaks up through cards, acting only through a kTerm toolbox with permissions; see `docs/superpowers/specs/2026-12-01-manager-agent-design.md`. Learning loops (user profile, knowledge base, skill improvement) come after it and need shell integration.
   - **Codex support for the manager**: add a lockdown profile once `codex-acp` can exclude the user's and project's MCP servers for one session (it loads them today, and an empty override does not remove them).
   - **Phase 2** (in the spec): acting on workers (`send`, `interrupt`, `run`, `close`) and answering a worker's permission from a card.
   - Card `detail` while a worker stays `waiting` is not re-sent when it changes; a manager turn that never ends holds wakes indefinitely.
   - **Notifier plugins** on the manager's `card.open`/`card.close` events: macOS system notification (when kTerm is in the background), phone push (ntfy, Telegram, …), voice output. Then a way for a notifier to answer a card (e.g. approve from the phone), which needs a plugin → kTerm card-action message with the same permission rules as on-screen cards.
2. **Plugins for other coding agents** (Codex, Gemini CLI, opencode, …) — a bridge plugin per agent plus feature plugins, following the agent-integration pattern in `docs/plugins.md`; check what data each agent exposes (hooks, notify, status line) first. Each bridge should report `resume` so the agent's sessions are restored after a restart.
3. **Plugin sandboxing** — plugins run as the user with full file/network access; the manifest only limits what they can make kTerm do. kTerm itself must stay unsandboxed (child shells inherit the sandbox, which breaks a terminal). Options to evaluate when third-party plugins appear:
   - `sandbox-exec` profiles per plugin: simplest, but deprecated by Apple.
   - Plugins as sandboxed helper app bundles with their own entitlements (e.g. `com.apple.security.device.audio-input`, `network.client`): Apple-supported, but needs per-plugin signing and complicates building from source.
   - WebAssembly plugins (WASI, capability-based): strong isolation, but no native GPU/mic access, so not viable for voice-like plugins.

4. **Linux/Windows port** — the code is structured for it (`platform.rs`, `shortcuts.rs`, CI). Known gaps: no cwd detection on Windows; no plugin event channel or `kterm` command on Windows (needs a named pipe in `platform::listen_events` and `app/kterm`); the Edit menu's copy/paste accelerators may collide with terminal `Ctrl+C`/`Ctrl+V` on Linux/Windows (route copy/paste through `Ctrl+Shift+C/V` instead); packaging and install scripts are macOS-only (`install.sh`, `measure.sh`); on Linux, closing a tab whose shell left a background job that ignores SIGHUP keeps the PTY reader threads alive until that job exits (macOS revokes the terminal when the shell exits, Linux does not; needs an interruptible PTY read).

5. **Shell integration** (low priority) — load kTerm's own shell init automatically (zsh `ZDOTDIR`, bash `--init-file`, fish `XDG_CONFIG_DIRS`, as VS Code does) so `kterm` Tab completion works without editing shell config, and as the base for future features like command-finished markers. Must not break users' own shell setup.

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
