# `kterm` Command Line Design

## Intent

Users cannot see which plugins kTerm ships, what they do, or how to turn them on: disabled plugins are invisible, and enabling one means hand-editing `config.json` and restarting kTerm, which kills every running session. Add a `kterm` command in kTerm's shells to browse plugins, enable/disable them with immediate effect, and list shortcuts — and make the backend the single owner of config, plugins and shortcuts so the command line and the UI always agree.

Part of the plugin architecture work: it completes the *use* and *install* side of the plugin develop / install / use flow.

## Goals

1. **`kterm` command** on the `PATH` of every kTerm shell:

   ```
   kterm plugins                     list bundled and personal plugins: id, name, description, enabled/disabled, source
   kterm plugins enable <id>         enable, effective immediately
   kterm plugins disable <id>        disable, effective immediately (running plugin is stopped)
   kterm shortcuts                   list every shortcut: label, action id, key (as in the ⌘/ panel), plus notices
   kterm reload                      re-read config.json and plugins (e.g. after editing shortcuts by hand)
   kterm send <topic>                same as today's kterm-send
   kterm help                        usage
   ```

   - Plain text output for people (aligned columns), exit code 0 on success, non-zero with a one-line error otherwise (unknown id, invalid config, not running inside kTerm).
   - `kterm` is a thin client: it never reads or writes files itself. Every command is a request to the running kTerm over the existing socket, which answers with the text to print and an exit code.
   - Outside kTerm (or where the socket is unavailable, e.g. Windows): `kterm: not running inside kTerm`, exit 1. `kterm send` keeps its silent, always-exit-0 contract.

2. **Compatibility:** `KTERM_SEND` stays a single path that behaves exactly like `kterm send` (existing Claude settings keep working). `kterm-send` becomes the same binary dispatching on its name, or a copy of it.

3. **Request/response on the socket:** the socket carries either an event (as today, no reply) or a command, to which kTerm writes a reply before closing. Bounded and timed out like events; one connection never blocks others for long.

4. **Backend owns config, plugins and shortcuts:**
   - **Discovery** lists every plugin folder in the personal and bundled plugin directories (personal overrides bundled by id), reads each `plugin.json` without starting anything, and marks it enabled from `config.json`. Invalid manifests are reported, as today.
   - **Manifest `description`** (new, optional, one line) is shown by `kterm plugins`; the bundled plugins get one.
   - **Shortcut resolution moves to Rust** (`shortcuts.ts` rules unchanged: key syntax, `Mod`, plugin key rules, user keys, reserved keys, conflicts and precedence, display glyphs, always-consumed keys). Platform comes from the build target instead of the user agent.
   - The frontend only reads: it receives the resolved table (key code → action, list entries, notices, always-consumed codes), turns keyboard events into key codes, looks them up and runs the action. Action implementations stay in the frontend.
   - **Writes:** `enable`/`disable` change only `plugins.<id>.enabled` in `config.json`, keeping the rest of the file (key order, other entries) intact; a missing file is created.
   - **Reload** (after enable/disable/`kterm reload`): re-read config, re-discover, stop plugins that are no longer enabled, recompute shortcuts, then tell the frontend, which refetches the table and plugin list, drops statuses of disabled plugins and starts newly enabled startup plugins. Running terminals are untouched.
   - **Invalid config on reload:** the new state is computed in full first and applied only if `config.json` parses; otherwise the command fails with the parse error and everything keeps running as before. `enable`/`disable` refuse to write an unparsable file. (At launch the existing fallback to defaults stays.)
   - **Invalid manifests:** for enabled plugins, reported in the status bar as today; for disabled ones, shown only in `kterm plugins` as `invalid: <reason>`. A broken personal manifest shadows the bundled one with the same id (no silent fallback), as today.
   - **Warnings:** notices produced by a reload (shortcut conflicts, missing plugins) are printed by `kterm` after its output, exit code still 0, and shown in the status bar once; notices already shown at launch are not repeated.

5. **UI:** the `⌘/` panel lists shortcuts as now and its footer gains `Plugins: kterm plugins`.

6. **Docs:** README and `docs/plugins.md` (*Using* / *Installing*) describe `kterm`; `description` documented in the manifest table.

## Non-goals

- In-terminal `/` commands; a plugin manager UI; installing plugins from the network.
- JSON output or shell completion.
- Watching `config.json` for changes (explicit `kterm reload` instead).
- Windows support for `kterm` (needs the event channel there first).

## Anti-goals

- Two writers of `config.json` (the command line must never edit it directly).
- Any change to shortcut behaviour, defaults or precedence while moving resolution to Rust.
- Reload interrupting running terminals.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | Thin `kterm` client → running kTerm over the socket; backend owns config, plugins and shortcuts; frontend reads | One source of truth, immediate effect; shortcut rules ported to Rust |
| B | `kterm` reads/writes config and manifests itself; frontend keeps resolving shortcuts | Less porting, but two writers, duplicated rules, and no way to apply changes without asking the app anyway |
| C | In-terminal `/kt:…` commands | Rejected: kTerm cannot see a typed line, and `/` belongs to Claude, vim and the shell |

## Decided by the user

- `kterm` command line instead of `/` commands; keep `⌘/` for shortcuts with a hint to `kterm plugins`.
- Enable/disable take effect immediately.
- `kterm shortcuts` in this branch.
- Shortcut resolution moves to the backend; the frontend only reads.
- Thin client; backend is the only writer of config.

## Builder calls (Claude; user may revisit)

- `kterm reload` added (cheap once reload exists; lets hand-edited shortcuts apply without restart).
- Plain-text output only; errors on stderr with non-zero exit.
- `KTERM_SEND` contract kept; `kterm` and `kterm-send` are one binary.
- Disabling stops the running plugin; its statuses disappear.
- `⌘/` footer hint text: `Plugins: kterm plugins`.
- Reload with an invalid config keeps the previous state and fails the command; enable/disable never overwrite an unparsable config.
- Invalid manifests of disabled plugins appear only in `kterm plugins`.
- Reload warnings: printed by `kterm` (exit 0) and shown once in the status bar.

## Left to the builder

- Socket framing for events vs commands and the reply format.
- How `kterm` is put on `PATH` (prepend the bundled helpers directory for spawned shells).
- Column layout of the listings.
