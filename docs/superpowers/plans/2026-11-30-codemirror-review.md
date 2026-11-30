# IDE-style Diff Review Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Replace the diff2html patch pane with a lazily loaded CodeMirror 6 merge view fed by both file versions from the backend.

**Spec:** `docs/superpowers/specs/2026-11-30-codemirror-review-design.md`

## Global Constraints

- CodeMirror loads only when the diff view opens; diff2html removed.
- Same diff range, rename/add/delete handling, 1 MiB cap and binary detection as today.
- No commits until the user approves. No explanatory comments. No redundant tests.

## Review Focus

1. Renamed files show the old path's content on the left; added files an empty left side; deleted files an empty right side.
2. Branch targets read the branch tip, never the working tree.
3. Binary or over-cap files show a message, not an editor.
4. Closing the diff view destroys the editor (no leaked listeners over weeks).
5. Keys typed in the diff view (`[`, `]`, toggle) never reach the terminal.

---

### Task 1: Backend file versions

**Files:** `app/src-tauri/src/diff.rs`, `lib.rs`.

**Interfaces:** `#[derive(Serialize)] pub struct Versions { old: Option<String>, new: Option<String>, binary: bool, truncated: bool }`; `pub fn versions(target, path, old_path) -> Result<Versions, String>` — old side `git cat-file blob <base>:<old_path|path>` (none when absent or base is the empty tree); new side: work tree reads the file (none if missing or not a regular file), branch reads `refs/heads/<branch>:<path>`; either side over `MAX_PATCH_BYTES` → both none + `truncated`; NUL in the first 8 KiB of either → `binary` with both none. Command `diff_versions` replaces `diff_patch`; `patch`/`Patch` removed.

- [ ] Tests (fail first): `versions_cover_modified_added_deleted_and_renamed`; `branch_versions_ignore_the_working_tree`; existing binary / huge / bracket-path / user-git-config tests switched to `versions`.

### Task 2: CodeMirror review editor

**Files:** create `app/src/review-editor.ts`, `app/src/review-editor.test.ts`; modify `diff-view.ts`, `api.ts`, `styles.css`, `package.json` (add `@codemirror/merge`, `@codemirror/state`, `@codemirror/view`, `@codemirror/language`, `@codemirror/lang-javascript`, `@codemirror/lang-rust`, `@codemirror/lang-python`, `@codemirror/lang-json`, `@codemirror/lang-css`, `@codemirror/lang-html`, `@codemirror/lang-markdown`; remove `diff2html`).

**Interfaces:** `languageFor(path): LanguageSupport | undefined` (by extension); `class ReviewEditor { constructor(parent, old, new, path, mode: "split" | "inline"); setMode(mode); next(); previous(); destroy() }` — read-only, folded unchanged regions, character highlights, kTerm-coloured theme. `DiffView` lazy-imports it, adds a header toggle (mode in localStorage `kterm.diffMode`), `]`/`[` keys, and messages for binary/truncated/no-changes as today.

- [ ] Test: `languageFor` maps the listed extensions and returns undefined for others.
- [ ] `pnpm test`, `tsc`, `pnpm build` green; compare built asset sizes before/after.

### Task 3: Docs and end-to-end

- [ ] README diff description; full suites; build; user checks a real repo (modified, added, deleted, renamed, binary file, branch pin, toggle, `[`/`]`).
