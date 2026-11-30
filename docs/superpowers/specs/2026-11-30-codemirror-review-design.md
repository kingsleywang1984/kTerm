# IDE-style Diff Review (CodeMirror) Design

## Intent

The diff view (`⌘D`) renders patches with diff2html and looks like a pasted patch next to VS Code or Cursor: no syntax highlighting, no folding of unchanged code, no jumping between changes. Make it look and feel like an IDE diff, while keeping the codebase and bundle small. This is step C of a larger idea (review UI as a plugin later); the new view is a self-contained module so it could move behind a plugin UI API without a rewrite.

## Goals

1. The patch pane uses a **CodeMirror 6 merge view** (chosen by the user from a side-by-side comparison with Monaco, for size): read-only, one-dark-style theme matching kTerm, syntax highlighting, unchanged regions folded (expandable), changed characters highlighted.
2. **Side-by-side / inline** toggle in the diff header; the choice persists across opens (localStorage).
3. **Next / previous change** keys inside the diff view (`]` / `[`, following the focused pane), plus the existing file list, `⌘R` refresh and file-list collapse.
4. **Backend:** a command returning both sides of a file — `{ old: string|null, new: string|null, binary, truncated }` — for the same range the current patch uses (work tree vs base, branch vs base; renamed files read the old path on the old side; untracked/added files have no old side, deleted files no new side). A 2 MiB cap per side (full files replace the patch, so the old 1 MiB patch cap no longer fits) and the same binary detection; files with a git `filter` attribute (e.g. LFS) are treated as binary; submodules show `Subproject commit <sha>` like `git diff`. The patch command is removed.
5. **Languages:** TypeScript/JavaScript, Rust, Python, JSON, CSS, HTML, Markdown by file extension; anything else plain text.
6. **Size:** CodeMirror is loaded only when the diff view opens (dynamic import, as the diff view already is), and each language package only when a file of that language is shown. `diff2html` is removed from dependencies.

## Non-goals

- Commenting on lines and sending notes to the agent (next phase).
- Editing files from the diff view; staging/committing.
- Review UI as a plugin (option A, later).
- Changes to the git panel.

## Anti-goals

- Loading the editor at kTerm startup or keeping it in memory after the diff view closes.
- Many language packages "just in case" (each adds size).

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **C (chosen)** | Replace diff2html with CodeMirror merge inside core | Fixes the look now; small; module boundary kept clean for a later plugin move |
| A | Web-view UI plugins with a core data API | Most flexible, but a full project (sandboxing, API, permissions) — deferred |
| Monaco | VS Code's diff editor | Closest look, but ~10× larger — rejected for size |

## Decided by the user

- Option C first; CodeMirror over Monaco to keep the codebase small.

## Builder calls (Claude; user may revisit)

- Feature set: side-by-side/inline toggle (remembered), syntax highlighting, folded unchanged regions, next/previous change keys; line comments deferred.
- Language set above; others plain text.
- Backend returns full old/new contents instead of a patch; diff2html removed.

## Left to the builder

- Exact keys for next/previous change if they clash with CodeMirror defaults; theme colours (match kTerm's palette); header control styling.
