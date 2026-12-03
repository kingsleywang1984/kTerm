# Repo Awareness Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** kTerm remembers every repository its terminals' processes worked in, and the git panel lists every worktree of those repositories that differs from a role-based base.

**Architecture:** The existing per-tab location poll also resolves the working directories of each terminal's descendant processes to repository identities (filesystem walk, no git process) and adds them to a backend set. A new command lists changed worktrees of known repositories on demand. `diff::base` picks the base by worktree role. The git panel groups results by repository.

**Tech Stack:** Rust (Tauri backend, libc on macOS), TypeScript (vitest).

**Spec:** `docs/superpowers/specs/2026-12-03-repo-awareness-design.md`

## Global Constraints

- No background git work: git runs only when the panel opens (and in the diff view as today).
- Repo detection is a filesystem walk (`.git` dir, or `.git` file `gitdir:` → that dir's `commondir`), cached per working directory; identity = canonical common git dir; display path = the main worktree path.
- Base: linked worktree → `merge-base(<main worktree HEAD branch>, HEAD)`; main worktree, detached main, or main without a branch → existing default-branch rule.
- "Changed" = differs from base, committed or uncommitted (including untracked files).
- macOS and Linux; on Windows descendant scanning returns nothing.
- No commits until the user approves. No explanatory comments. No redundant tests.

## Review Focus

1. A subagent worktree in another repo with only committed changes → listed with the right count; with no changes → not listed.
2. A linked worktree's diff in the diff view shows only its own changes, not its parent feature branch's.
3. Nested cwd (`repo/sub/dir`), a worktree cwd (`.git` file), and a non-repo cwd → resolved to the right repository or ignored; the same repository via two worktrees counts once.
4. A process exits between enumeration and cwd lookup → ignored, no error.
5. Many known repos → panel opens immediately and fills as results arrive; a repo deleted from disk is skipped.

---

### Task 1: Repository detection

**Files:** `app/src-tauri/src/platform.rs`, `app/src-tauri/src/pty.rs`, `app/src-tauri/src/git.rs`, `app/src-tauri/src/lib.rs`.

**Interfaces:**
- `platform::descendant_pids(pid: i32) -> Vec<i32>` (macOS `proc_listchildpids` recursively; Linux `/proc/*/stat` ppid scan; other platforms empty).
- `PtyManager::process_cwds(id: u32) -> Vec<PathBuf>`: cwds of the shell and all its descendants (missing/exited ones skipped).
- `git::repo_of(dir: &Path) -> Option<Repo>` with `Repo { id: PathBuf /*canonical common git dir*/, main: PathBuf /*main worktree*/ }`, by walking up for `.git` (no git process).
- `Repos` Tauri state: a `Mutex<HashMap<PathBuf, Option<Repo>>>` cwd cache plus `Mutex<BTreeMap<PathBuf, Repo>>` known set; `tab_location` records `process_cwds(id)` into it on every call.

- [ ] **Step 1: Failing tests:** `repo_of_handles_nested_dirs_worktrees_and_non_repos` (temp repo + `git worktree add`, nested subdir, plain dir); `process_cwds_include_descendants` (pty runs `sh -c 'cd /tmp && sleep 3' & sleep 3`, expects `/tmp` among cwds; macOS/Linux only).
- [ ] **Step 2:** `cargo test --manifest-path app/src-tauri/Cargo.toml` → fail. **Step 3:** implement. **Step 4:** green.

### Task 2: Role-based base and changed worktrees

**Files:** `app/src-tauri/src/diff.rs`, `app/src-tauri/src/git.rs`, `app/src-tauri/src/lib.rs`, `app/src/api.ts`.

**Interfaces:**
- `diff::base` for `DiffTarget::WorkTree` in a linked worktree uses the main worktree's branch (`git worktree list --porcelain`, first entry's `branch`) for the merge-base; otherwise the current rule.
- `git::changed_worktrees(repo: &Repo) -> Vec<ChangedWorktree>` with `ChangedWorktree { path, branch: Option<String>, files: usize }`, only `files > 0`; `files` = number of entries `diff::summary` returns for that worktree.
- Tauri command `changed_worktrees(repo_id: String) -> Vec<ChangedWorktree>` and `known_repos() -> Vec<{ id, main }>`; `api.ts` wrappers.

- [ ] **Step 1: Failing tests:** `linked_worktree_base_is_the_main_worktree_branch` (main on `feature`, linked worktree branch forked from `feature` with one commit → summary has only that file); `main_worktree_base_is_the_default_branch` (unchanged behaviour); `changed_worktrees_lists_only_worktrees_with_changes` (one with a commit, one with an untracked file, one clean).
- [ ] **Step 2:** run → fail. **Step 3:** implement. **Step 4:** green.

### Task 3: Git panel grouped by repository

**Files:** `app/src/git-panel.ts`, `app/src/git-panel.test.ts` (new, pure helpers only), `app/src/main.ts`, `app/src/styles.css`, `README.md`.

**Interfaces:**
- On open: "Follow terminal directory" first; then the active tab's repository group (its changed worktrees plus, as today, its branches without a worktree); then other known repositories' groups (changed worktrees only), each group headed by the repository's main path basename. Each entry: branch (or folder) name, path, "N files". Groups fill in as each `changed_worktrees` call resolves; "No changes" when nothing is listed besides Follow.
- Picking an entry pins the active tab to `{ kind: "workTree", dir }` (or the branch target as today) and opens the diff view as today; keyboard navigation unchanged across groups.
- Pure helper `groupEntries(activeRepo, results)` ordering active repo first, others by name; tested.

- [ ] **Step 1: Failing test:** `active_repository_first_then_others_by_name_and_empty_groups_hidden`.
- [ ] **Step 2:** `pnpm --dir app test` → fail. **Step 3:** implement. **Step 4:** `pnpm --dir app test`, `tsc`, full `cargo test` green; README git-panel paragraph updated.
