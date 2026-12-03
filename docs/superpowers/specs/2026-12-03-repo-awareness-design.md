# Repo Awareness Design

## Intent

One agent session often directs subagents that each work in their own worktree, and those worktrees can live in other repositories than the session's own directory (e.g. a session in `kindo.services` whose subagents work in worktrees of `kindo.clients` and `kindo.services.v2`). The git panel (`⌘G`) lists only the active tab's repository, so the user cannot find and review that work. kTerm should know which repositories its terminals have worked in and list every worktree in them that has something to review.

## Goals

1. kTerm remembers, for as long as it runs, every git repository any process in any of its terminals has had as its working directory (shells, agents, and the commands subagents run such as `tsc` or `pytest`). Terminal a working in repos 1, 2, 4 and terminal b in 2, 3, 5 make kTerm know 1–5.
2. The git panel lists, grouped by repository, every worktree of the known repositories that differs from its base, with branch name and number of changed files. Choosing one opens the existing diff view for it. Worktrees without changes are not listed; with nothing to show the panel says "No changes".
3. The base depends on the worktree's role, for both the panel and the diff view:
   - a linked worktree (added with `git worktree add`, e.g. a subagent's): the more recent of its fork point with the branch the repository's main worktree is on and its fork point with the default branch (so a worktree created from an up-to-date default branch while the main checkout lags behind shows no upstream commits);
   - the main worktree: the fork point with the default branch (as today);
   - "differs" includes committed and uncommitted changes.

## Non-goals

- Persisting the known repositories across kTerm restarts.
- Detecting a repository in which no terminal process ever had its working directory (e.g. an agent that only edits files there by absolute path).
- Choosing a base by hand.
- Agent-specific detection (hooks, transcripts).

## Anti-goals

- Polling git status or diffs in the background (the user's machine runs an endpoint scanner that reacts to file I/O; git work happens only when the panel opens).
- Listing worktrees without changes.

## Approaches

| | Approach | Trade-off |
|---|---|---|
| A | Repos touched by the active terminal only | Misses work started from other terminals |
| B | Repos of all open tabs' current directories | Misses subagent worktrees that no tab is open in (the case that prompted this) |
| C | Guess related repos from sibling folders | Noisy: the user's repo folder holds 20+ similarly named repos |
| D | Manual "add repository" | Always works but needs the user every time |
| **E (chosen by the user)** | Union of repos any terminal process worked in; list only worktrees with changes vs a role-based base | Finds subagent worktrees across repos, shows only reviewable work; misses repos no process entered |

## Decided by the user

- Repo awareness is kTerm-wide: the union of repos all terminals worked in.
- Only worktrees with a diff are listed, because the panel is for review.
- "Diff" means differs from the base, committed or not.
- Base by role: linked worktree → branch of the main worktree (or the default branch when its fork point is more recent); main worktree → default branch; the diff view uses the same rule.
- Separate branch from the manager/card work.

## Builder calls (Claude; user may revisit)

- Detection piggybacks on the existing location poll (every 3 s while the window is visible): for each terminal, the working directories of its descendant processes are resolved to repository roots (the common git dir, so all worktrees of one repo count as one repository); results are kept in a set in the backend.
- A repository is identified by its canonical common git dir whatever its layout (`.git` directory, bare repository, `--separate-git-dir`, submodule under `.git/modules/...`); it is shown as its main worktree when the common dir is named `.git`, otherwise as the common dir itself.
- A repository whose main worktree is the user's home directory (a dotfiles repo) is never recorded, so processes anywhere under `~` do not make it known.
- Diffs are computed only when the panel opens, in the background, entries appearing as they are ready.
- Branches without a worktree in the active tab's repository stay listed as today (branch pinning keeps working); other repositories list only changed worktrees.
- The "Follow terminal directory" entry stays first.

## Left to the builder

- How descendant processes are enumerated per platform (macOS first; Linux via `/proc`; Windows unsupported for now, as cwd detection already is).
- Panel layout details within the existing style (group headers per repo).
