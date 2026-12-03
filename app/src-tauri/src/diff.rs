use crate::git::{git, git_capped, git_dirs, ref_exists, repo_root, worktrees, Repo};
use std::io::Read;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const BINARY_SNIFF_BYTES: usize = 8 * 1024;
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DiffTarget {
    WorkTree { dir: PathBuf },
    Branch { root: PathBuf, branch: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Added,
    Modified,
    Deleted,
    Renamed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub status: Status,
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
}

#[derive(Debug, Serialize)]
pub struct Versions {
    pub old: Option<String>,
    pub new: Option<String>,
    pub binary: bool,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct PinStatus {
    pub branch: Option<String>,
}

pub fn pin_status(target: &DiffTarget) -> Result<Option<PinStatus>, String> {
    match target {
        DiffTarget::WorkTree { dir } => {
            if !dir.exists() {
                return Ok(None);
            }
            let info = crate::git::repo_info(dir).ok_or("cannot read worktree")?;
            Ok(Some(PinStatus { branch: info.branch }))
        }
        DiffTarget::Branch { root, branch } => {
            if !root.exists() {
                return Ok(None);
            }
            let found = ref_exists(root, &format!("refs/heads/{branch}"))?;
            Ok(found.then(|| PinStatus { branch: Some(branch.clone()) }))
        }
    }
}

fn default_branch(root: &Path) -> Option<String> {
    if let Ok(remote) = git(root, &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"]) {
        return Some(remote.trim().to_string());
    }
    ["main", "master"]
        .into_iter()
        .find(|b| ref_exists(root, &format!("refs/heads/{b}")).unwrap_or(false))
        .map(String::from)
}

fn main_worktree_branch(root: &Path, target: &DiffTarget) -> Option<String> {
    if !matches!(target, DiffTarget::WorkTree { .. }) {
        return None;
    }
    let (git_dir, common) = git_dirs(root)?;
    if git_dir == common {
        return None;
    }
    let head = std::fs::read_to_string(common.join("HEAD")).ok()?;
    let reference = head.trim().strip_prefix("ref: ")?;
    reference.starts_with("refs/heads/").then(|| reference.to_string())
}

fn base(root: &Path, target: &DiffTarget) -> Result<String, String> {
    let head = head_ref(target);
    if !ref_exists(root, &format!("{head}^{{commit}}"))? {
        return match target {
            DiffTarget::WorkTree { .. } => Ok(EMPTY_TREE.to_string()),
            DiffTarget::Branch { branch, .. } => Err(format!("unknown branch {branch}")),
        };
    }
    let fork = main_worktree_branch(root, target)
        .into_iter()
        .chain(default_branch(root))
        .filter_map(|b| git(root, &["merge-base", &b, &head]).ok())
        .map(|commit| commit.trim().to_string())
        .reduce(|main, default| if git(root, &["merge-base", "--is-ancestor", &main, &default]).is_ok() { default } else { main });
    match fork {
        Some(commit) => Ok(commit),
        None => Ok(git(root, &["rev-parse", &head])?.trim().to_string()),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedWorktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub files: usize,
}

pub fn changed_worktrees(repo: &Repo) -> Vec<ChangedWorktree> {
    let worktrees: Vec<_> = worktrees(&repo.main)
        .unwrap_or_default()
        .into_iter()
        .filter(|(path, _)| path.canonicalize().ok().as_ref() != Some(&repo.id))
        .collect();
    worktrees
        .chunks(4)
        .flat_map(|chunk| {
            std::thread::scope(|scope| {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|(path, branch)| {
                        scope.spawn(move || ChangedWorktree { path: path.clone(), branch: branch.clone(), files: changed_count(path).unwrap_or(0) })
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect::<Vec<_>>()
            })
        })
        .filter(|w| w.files > 0)
        .collect()
}

fn changed_count(dir: &Path) -> Result<usize, String> {
    let root = repo_root(dir)?;
    let base = base(&root, &DiffTarget::WorkTree { dir: dir.to_path_buf() })?;
    let tracked = git(&root, &["diff", "--no-ext-diff", "-z", "--name-only", "--find-renames", &base, "--"])?;
    let untracked = untracked(&root, None)?;
    let paths: std::collections::HashSet<&str> =
        tracked.split('\0').filter(|p| !p.is_empty()).chain(untracked.iter().map(String::as_str)).collect();
    Ok(paths.len())
}

pub fn summary(target: &DiffTarget) -> Result<Vec<FileChange>, String> {
    let root = repo_root(target_dir(target))?;
    let range = range(&root, target)?;
    let mut changes = tracked_changes(&root, &range)?;
    if matches!(target, DiffTarget::WorkTree { .. }) {
        let untracked = untracked(&root, None)?;
        changes.retain(|c| c.status != Status::Deleted || !untracked.contains(&c.path));
        changes.extend(untracked.into_iter().map(|path| untracked_change(&root, path)));
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(changes)
}

enum Side {
    Missing,
    Text(String),
    TooBig,
}

fn read_capped(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(BINARY_SNIFF_BYTES).any(|&b| b == 0)
}

fn subproject(sha: &str) -> Side {
    Side::Text(format!("Subproject commit {}\n", sha.trim()))
}

fn stored(root: &Path, rev: &str, path: &str, filters: bool) -> Result<Side, String> {
    let object = format!("{rev}:{path}");
    match git(root, &["cat-file", "-t", &object]).as_deref().map(str::trim) {
        Ok("commit") => Ok(subproject(&git(root, &["rev-parse", &object])?)),
        Ok("blob") => {
            let args: &[&str] = if filters { &["cat-file", "--filters", &object] } else { &["cat-file", "blob", &object] };
            Ok(git_capped(root, args, &[0], MAX_FILE_BYTES)?.map_or(Side::TooBig, Side::Text))
        }
        _ => Ok(Side::Missing),
    }
}

fn on_disk(root: &Path, path: &str) -> Result<Side, String> {
    let full = root.join(path);
    let Ok(meta) = std::fs::symlink_metadata(&full) else { return Ok(Side::Missing) };
    if meta.is_symlink() {
        return Ok(std::fs::read_link(&full).map_or(Side::Missing, |target| Side::Text(target.to_string_lossy().into_owned())));
    }
    if meta.is_dir() {
        if !full.join(".git").exists() {
            return Ok(Side::Missing);
        }
        return Ok(git(&full, &["rev-parse", "HEAD"]).map_or(Side::Missing, |sha| subproject(&sha)));
    }
    let bytes = read_capped(&full).map_err(|e| e.to_string())?;
    Ok(if bytes.len() > MAX_FILE_BYTES { Side::TooBig } else { Side::Text(String::from_utf8_lossy(&bytes).into_owned()) })
}

fn filtered(root: &Path, paths: &[&str]) -> Result<bool, String> {
    let mut args = vec!["check-attr", "filter", "--"];
    args.extend(paths);
    let out = git(root, &args)?;
    Ok(out.lines().filter_map(|line| line.rsplit(": ").next()).any(|value| !["unspecified", "unset", "set"].contains(&value)))
}

pub fn versions(target: &DiffTarget, path: &str, old_path: Option<&str>) -> Result<Versions, String> {
    let root = repo_root(target_dir(target))?;
    if filtered(&root, &[path, old_path.unwrap_or(path)])? {
        return Ok(Versions { old: None, new: None, binary: true, truncated: false });
    }
    let base = base(&root, target)?;
    let work_tree = matches!(target, DiffTarget::WorkTree { .. });
    let untracked = work_tree && !untracked(&root, Some(path))?.is_empty();
    let old = if base == EMPTY_TREE || untracked { Side::Missing } else { stored(&root, &base, old_path.unwrap_or(path), work_tree)? };
    let new = if work_tree { on_disk(&root, path)? } else { stored(&root, &head_ref(target), path, false)? };
    let truncated = matches!(old, Side::TooBig) || matches!(new, Side::TooBig);
    let binary = [&old, &new].iter().any(|side| matches!(side, Side::Text(t) if is_binary(t.as_bytes())));
    let text = |side: Side| match side {
        Side::Text(text) if !truncated && !binary => Some(text),
        _ => None,
    };
    Ok(Versions { old: text(old), new: text(new), binary, truncated })
}

fn target_dir(target: &DiffTarget) -> &Path {
    match target {
        DiffTarget::WorkTree { dir } => dir,
        DiffTarget::Branch { root, .. } => root,
    }
}

fn head_ref(target: &DiffTarget) -> String {
    match target {
        DiffTarget::WorkTree { .. } => "HEAD".into(),
        DiffTarget::Branch { branch, .. } => format!("refs/heads/{branch}"),
    }
}

fn range(root: &Path, target: &DiffTarget) -> Result<Vec<String>, String> {
    let base = base(root, target)?;
    Ok(match target {
        DiffTarget::WorkTree { .. } => vec![base],
        DiffTarget::Branch { .. } => vec![base, head_ref(target)],
    })
}

fn tracked_changes(root: &Path, range: &[String]) -> Result<Vec<FileChange>, String> {
    let diff_args = |mode: &'static str| {
        let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "-z", mode, "--find-renames"];
        args.extend(range.iter().map(String::as_str));
        args.push("--");
        args
    };
    let statuses = git(root, &diff_args("--name-status"))?;
    let numstat = git(root, &diff_args("--numstat"))?;
    let counts: std::collections::HashMap<String, (u32, u32, bool)> =
        parse_numstat(&numstat).into_iter().map(|(p, a, d, b)| (p, (a, d, b))).collect();
    Ok(parse_name_status(&statuses)
        .into_iter()
        .map(|(status, path, old_path)| {
            let (additions, deletions, binary) = counts.get(&path).copied().unwrap_or((0, 0, false));
            FileChange { path, old_path, status, additions, deletions, binary }
        })
        .collect())
}

fn parse_name_status(out: &str) -> Vec<(Status, String, Option<String>)> {
    let mut tokens = out.split('\0').filter(|t| !t.is_empty());
    let mut result = Vec::new();
    while let Some(code) = tokens.next() {
        let status = match code.as_bytes()[0] {
            b'A' => Status::Added,
            b'D' => Status::Deleted,
            b'R' => Status::Renamed,
            _ => Status::Modified,
        };
        if status == Status::Renamed {
            let (Some(old), Some(new)) = (tokens.next(), tokens.next()) else { break };
            result.push((status, new.to_string(), Some(old.to_string())));
        } else if let Some(path) = tokens.next() {
            result.push((status, path.to_string(), None));
        }
    }
    result
}

fn parse_numstat(out: &str) -> Vec<(String, u32, u32, bool)> {
    let mut tokens = out.split('\0');
    let mut result = Vec::new();
    while let Some(entry) = tokens.next() {
        let mut fields = entry.splitn(3, '\t');
        let (Some(add), Some(del), Some(path)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        let path = if path.is_empty() {
            tokens.next();
            tokens.next().unwrap_or_default()
        } else {
            path
        };
        let binary = add == "-";
        result.push((path.to_string(), add.parse().unwrap_or(0), del.parse().unwrap_or(0), binary));
    }
    result
}

fn untracked(root: &Path, path: Option<&str>) -> Result<Vec<String>, String> {
    let mut args = vec!["ls-files", "-z", "--others", "--exclude-standard"];
    if let Some(p) = path {
        args.extend(["--", p]);
    }
    Ok(git(root, &args)?
        .split('\0')
        .filter(|p| !p.is_empty() && !p.ends_with('/'))
        .map(String::from)
        .collect())
}

fn untracked_change(root: &Path, path: String) -> FileChange {
    let full = root.join(&path);
    let regular = std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_file());
    let bytes = if regular { read_capped(&full).unwrap_or_default() } else { Vec::new() };
    let binary = !regular || is_binary(&bytes);
    let additions = if binary || bytes.len() > MAX_FILE_BYTES {
        0
    } else {
        let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
        (newlines + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))) as u32
    };
    FileChange { path, old_path: None, status: Status::Added, additions, deletions: 0, binary }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;
    use crate::git::repo_of;
    use tempfile::TempDir;

    fn work_tree(dir: &Path) -> DiffTarget {
        DiffTarget::WorkTree { dir: dir.to_path_buf() }
    }

    fn paths(changes: &[FileChange]) -> Vec<&str> {
        changes.iter().map(|c| c.path.as_str()).collect()
    }

    fn find<'a>(changes: &'a [FileChange], path: &str) -> &'a FileChange {
        changes.iter().find(|c| c.path == path).unwrap()
    }

    #[test]
    fn worktree_diff_includes_commits_uncommitted_and_untracked() {
        let dir = repo();
        let d = dir.path();
        commit_file(d, "b.txt", "b\n");
        run(d, &["checkout", "-q", "-b", "feat"]);
        commit_file(d, "a.txt", "a\n");
        std::fs::write(d.join("b.txt"), "b changed\n").unwrap();
        std::fs::write(d.join("c.txt"), "c\n").unwrap();
        let changes = summary(&work_tree(d)).unwrap();
        assert_eq!(paths(&changes), ["a.txt", "b.txt", "c.txt"]);
        assert_eq!(find(&changes, "c.txt").status, Status::Added);
        assert_eq!(find(&changes, "b.txt").status, Status::Modified);
    }

    #[test]
    fn branch_target_excludes_working_tree() {
        let dir = repo();
        let d = dir.path();
        run(d, &["checkout", "-q", "-b", "feat"]);
        commit_file(d, "a.txt", "a\n");
        run(d, &["checkout", "-q", "main"]);
        std::fs::write(d.join("README"), "dirty\n").unwrap();
        let target = DiffTarget::Branch { root: d.to_path_buf(), branch: "feat".into() };
        assert_eq!(paths(&summary(&target).unwrap()), ["a.txt"]);
    }

    #[test]
    fn default_branch_prefers_origin_head() {
        let src = repo();
        run(src.path(), &["branch", "-m", "main", "trunk"]);
        let dst = TempDir::new().unwrap();
        run(dst.path(), &["clone", "-q", src.path().to_str().unwrap(), "c"]);
        assert_eq!(default_branch(&dst.path().join("c")).as_deref(), Some("origin/trunk"));
    }

    #[test]
    fn linked_worktree_base_is_the_main_worktree_branch() {
        let dir = repo();
        let d = dir.path();
        run(d, &["checkout", "-q", "-b", "feature"]);
        commit_file(d, "feature.txt", "f\n");
        let wts = TempDir::new().unwrap();
        let wt = wts.path().join("sub");
        run(d, &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "sub"]);
        commit_file(&wt, "sub.txt", "s\n");
        assert_eq!(paths(&summary(&work_tree(&wt)).unwrap()), ["sub.txt"]);
    }

    #[test]
    fn linked_worktree_base_is_the_more_recent_fork_point() {
        let src = repo();
        let dir = TempDir::new().unwrap();
        let d = dir.path().join("c");
        run(dir.path(), &["clone", "-q", src.path().to_str().unwrap(), d.to_str().unwrap()]);
        commit_file(src.path(), "upstream.txt", "u\n");
        run(&d, &["fetch", "-q"]);
        let wt = dir.path().join("wt");
        run(&d, &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "wt", "origin/main"]);
        assert!(summary(&work_tree(&wt)).unwrap().is_empty());
    }

    #[test]
    fn main_worktree_base_is_the_default_branch() {
        let dir = repo();
        let d = dir.path();
        run(d, &["checkout", "-q", "-b", "feature"]);
        commit_file(d, "feature.txt", "f\n");
        let wts = TempDir::new().unwrap();
        run(d, &["worktree", "add", "-q", wts.path().join("sub").to_str().unwrap(), "-b", "sub"]);
        assert_eq!(paths(&summary(&work_tree(d)).unwrap()), ["feature.txt"]);
    }

    #[test]
    fn base_falls_back_to_head_without_default() {
        let dir = repo();
        let d = dir.path();
        run(d, &["branch", "-m", "main", "develop"]);
        commit_file(d, "x.txt", "x\n");
        std::fs::write(d.join("README"), "dirty\n").unwrap();
        assert_eq!(default_branch(d), None);
        assert_eq!(paths(&summary(&work_tree(d)).unwrap()), ["README"]);
    }

    #[test]
    fn base_is_empty_tree_without_commits() {
        let dir = TempDir::new().unwrap();
        init(dir.path());
        std::fs::write(dir.path().join("new.txt"), "n\n").unwrap();
        let changes = summary(&work_tree(dir.path())).unwrap();
        assert_eq!(paths(&changes), ["new.txt"]);
        assert_eq!(changes[0].status, Status::Added);
    }

    #[test]
    fn summary_handles_special_paths() {
        let dir = repo();
        let d = dir.path();
        commit_file(d, "old.txt", "same content\n");
        commit_file(d, "gone.txt", "g\n");
        run(d, &["mv", "old.txt", "new.txt"]);
        std::fs::remove_file(d.join("gone.txt")).unwrap();
        std::fs::write(d.join("my file.txt"), "m\n").unwrap();
        std::fs::write(d.join("日本.txt"), "j\n").unwrap();
        let changes = summary(&work_tree(d)).unwrap();
        assert_eq!(paths(&changes), ["gone.txt", "my file.txt", "new.txt", "日本.txt"]);
        assert_eq!(find(&changes, "gone.txt").status, Status::Deleted);
        let renamed = find(&changes, "new.txt");
        assert_eq!(renamed.status, Status::Renamed);
        assert_eq!(renamed.old_path.as_deref(), Some("old.txt"));
        assert_eq!(find(&changes, "my file.txt").status, Status::Added);
    }

    #[test]
    fn binary_file_marked() {
        let dir = repo();
        std::fs::write(dir.path().join("bin.dat"), [0u8, 1, 2, 0, 255]).unwrap();
        let target = work_tree(dir.path());
        assert!(find(&summary(&target).unwrap(), "bin.dat").binary);
        let versions = versions(&target, "bin.dat", None).unwrap();
        assert!(versions.binary && versions.old.is_none() && versions.new.is_none());
    }

    #[test]
    fn huge_patch_truncated() {
        let dir = repo();
        let d = dir.path();
        run(d, &["checkout", "-q", "-b", "feat"]);
        commit_file(d, "big.txt", &"0123456789abcdef\n".repeat(320 * 1024));
        let result = versions(&work_tree(d), "big.txt", None).unwrap();
        assert!(result.truncated && result.old.is_none() && result.new.is_none());
    }

    #[test]
    fn versions_cover_modified_added_deleted_and_renamed() {
        let dir = repo();
        let d = dir.path();
        commit_file(d, "old.txt", "moved\n");
        commit_file(d, "gone.txt", "bye\n");
        run(d, &["checkout", "-q", "-b", "feat"]);
        std::fs::write(d.join("README"), "changed\n").unwrap();
        std::fs::write(d.join("new.txt"), "hello\n").unwrap();
        std::fs::remove_file(d.join("gone.txt")).unwrap();
        run(d, &["mv", "old.txt", "renamed.txt"]);
        let target = work_tree(d);
        let pair = |path: &str, old: Option<&str>| {
            let v = versions(&target, path, old).unwrap();
            (v.old, v.new)
        };
        assert_eq!(pair("README", None), (Some("init\n".into()), Some("changed\n".into())));
        assert_eq!(pair("new.txt", None), (None, Some("hello\n".into())));
        assert_eq!(pair("gone.txt", None), (Some("bye\n".into()), None));
        assert_eq!(pair("renamed.txt", Some("old.txt")), (Some("moved\n".into()), Some("moved\n".into())));
    }

    #[cfg(unix)]
    #[test]
    fn versions_handle_symlinks_untracked_shadows_submodules_and_filters() {
        let dir = repo();
        let d = dir.path();
        std::os::unix::fs::symlink("a.txt", d.join("link")).unwrap();
        commit_file(d, "shadow.json", "old\n");
        commit_file(d, ".gitattributes", "*.bin filter=lfs\n*.txt -filter\n");
        commit_file(d, "foo/x.txt", "nested\n");
        commit_file(d, "data.bin", "pointer\n");
        let sha = run(d, &["rev-parse", "HEAD"]).trim().to_string();
        run(d, &["update-index", "--add", "--cacheinfo", &format!("160000,{sha},sub")]);
        run(d, &["commit", "-q", "-m", "submodule"]);
        run(d, &["checkout", "-q", "-b", "feat"]);
        std::fs::remove_file(d.join("link")).unwrap();
        std::os::unix::fs::symlink("b.txt", d.join("link")).unwrap();
        run(d, &["rm", "-q", "--cached", "shadow.json"]);
        std::fs::write(d.join("shadow.json"), "new\n").unwrap();
        std::fs::write(d.join("data.bin"), "real content\n").unwrap();
        run(d, &["rm", "-q", "-r", "foo"]);
        std::fs::write(d.join("foo"), "file now\n").unwrap();
        std::fs::create_dir(d.join("sub")).unwrap();
        let target = work_tree(d);
        let shadows: Vec<Status> = summary(&target).unwrap().into_iter().filter(|c| c.path == "shadow.json").map(|c| c.status).collect();
        assert_eq!(shadows, [Status::Added]);
        let v = |path: &str| versions(&target, path, None).unwrap();
        assert_eq!((v("link").old.as_deref(), v("link").new.as_deref()), (Some("a.txt"), Some("b.txt")));
        assert_eq!((v("shadow.json").old, v("shadow.json").new.as_deref()), (None, Some("new\n")));
        assert_eq!((v("sub").old, v("sub").new), (Some(format!("Subproject commit {sha}\n")), None));
        assert!(v("data.bin").binary);
        assert_eq!((v("foo").old, v("foo").new.as_deref()), (None, Some("file now\n")));
        assert!(!v("foo/x.txt").binary);
    }

    #[test]
    fn branch_versions_ignore_the_working_tree() {
        let dir = repo();
        let d = dir.path();
        run(d, &["checkout", "-q", "-b", "feat"]);
        commit_file(d, "README", "on feat\n");
        std::fs::write(d.join("README"), "uncommitted\n").unwrap();
        let target = DiffTarget::Branch { root: d.to_path_buf(), branch: "feat".into() };
        let v = versions(&target, "README", None).unwrap();
        assert_eq!((v.old.as_deref(), v.new.as_deref()), (Some("init\n"), Some("on feat\n")));
    }

    #[test]
    fn bracket_path_is_not_a_glob() {
        let dir = repo();
        let d = dir.path();
        commit_file(d, "[id].tsx", "old\n");
        std::fs::write(d.join("[id].tsx"), "new\n").unwrap();
        std::fs::write(d.join("i.tsx"), "untracked\n").unwrap();
        let v = versions(&work_tree(d), "[id].tsx", None).unwrap();
        assert_eq!((v.old.as_deref(), v.new.as_deref()), (Some("old\n"), Some("new\n")));
    }

    #[test]
    fn nested_repo_is_not_listed() {
        let dir = repo();
        let nested = dir.path().join("wt");
        std::fs::create_dir(&nested).unwrap();
        init(&nested);
        commit_file(&nested, "f.txt", "f\n");
        assert!(summary(&work_tree(dir.path())).unwrap().is_empty());
    }

    #[test]
    fn worktree_pin_is_gone_when_dir_is_missing() {
        let dir = TempDir::new().unwrap();
        let target = work_tree(&dir.path().join("deleted"));
        assert!(pin_status(&target).unwrap().is_none());
    }

    #[test]
    fn worktree_pin_errors_when_git_cannot_read_it() {
        let dir = TempDir::new().unwrap();
        assert!(pin_status(&work_tree(dir.path())).is_err());
    }

    #[test]
    fn worktree_pin_reports_its_branch() {
        let dir = repo();
        assert_eq!(pin_status(&work_tree(dir.path())).unwrap().unwrap().branch.as_deref(), Some("main"));
    }

    #[test]
    fn branch_pin_is_gone_when_branch_is_deleted() {
        let dir = repo();
        let target = DiffTarget::Branch { root: dir.path().to_path_buf(), branch: "feat".into() };
        assert!(pin_status(&target).unwrap().is_none());
        run(dir.path(), &["branch", "feat"]);
        assert_eq!(pin_status(&target).unwrap().unwrap().branch.as_deref(), Some("feat"));
    }

    #[test]
    fn branch_named_like_a_directory_still_diffs() {
        let dir = repo();
        let d = dir.path();
        run(d, &["checkout", "-q", "-b", "docs"]);
        commit_file(d, "docs/a.md", "a\n");
        run(d, &["checkout", "-q", "main"]);
        std::fs::create_dir_all(d.join("docs")).unwrap();
        let target = DiffTarget::Branch { root: d.to_path_buf(), branch: "docs".into() };
        assert_eq!(paths(&summary(&target).unwrap()), ["docs/a.md"]);
        assert_eq!(versions(&target, "docs/a.md", None).unwrap().new.as_deref(), Some("a\n"));
    }

    #[test]
    fn branch_shadowed_by_tag_uses_the_branch() {
        let dir = repo();
        let d = dir.path();
        run(d, &["tag", "foo"]);
        run(d, &["checkout", "-q", "-b", "foo"]);
        commit_file(d, "f.txt", "f\n");
        run(d, &["checkout", "-q", "main"]);
        let target = DiffTarget::Branch { root: d.to_path_buf(), branch: "foo".into() };
        assert_eq!(paths(&summary(&target).unwrap()), ["f.txt"]);
        assert!(pin_status(&target).unwrap().is_some());
    }

    #[test]
    fn user_git_config_does_not_change_versions() {
        let dir = repo();
        let d = dir.path();
        run(d, &["config", "color.ui", "always"]);
        std::fs::write(d.join("README"), "changed\n").unwrap();
        let v = versions(&work_tree(d), "README", None).unwrap();
        assert_eq!((v.old.as_deref(), v.new.as_deref()), (Some("init\n"), Some("changed\n")));
    }

    #[cfg(unix)]
    #[test]
    fn untracked_fifo_does_not_block_summary() {
        let dir = repo();
        let fifo = dir.path().join("pipe");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
        let target = work_tree(dir.path());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(summary(&target).is_ok()).unwrap());
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(3)), Ok(true));
    }

    #[test]
    fn changed_worktrees_lists_only_worktrees_with_changes() {
        let dir = repo();
        let d = dir.path().canonicalize().unwrap();
        let wts = TempDir::new().unwrap();
        let wt = |name: &str| {
            let path = wts.path().canonicalize().unwrap().join(name);
            run(&d, &["worktree", "add", "-q", path.to_str().unwrap(), "-b", name]);
            path
        };
        let (committed, untracked, _clean) = (wt("committed"), wt("untracked"), wt("clean"));
        commit_file(&committed, "c.txt", "c\n");
        std::fs::write(untracked.join("u.txt"), "u\n").unwrap();
        let mut changed: Vec<_> = changed_worktrees(&repo_of(&d).unwrap())
            .into_iter()
            .map(|w| (w.path, w.branch, w.files))
            .collect();
        changed.sort();
        assert_eq!(
            changed,
            [(committed, Some("committed".to_string()), 1), (untracked, Some("untracked".to_string()), 1)]
        );
    }

    #[test]
    fn bare_repo_worktrees_are_one_known_repo() {
        let src = repo();
        let dir = TempDir::new().unwrap();
        let d = dir.path().canonicalize().unwrap();
        let bare = d.join("bare");
        run(&d, &["clone", "-q", "--bare", src.path().to_str().unwrap(), bare.to_str().unwrap()]);
        let (a, b) = (d.join("a"), d.join("b"));
        run(&bare, &["worktree", "add", "-q", a.to_str().unwrap(), "-b", "a"]);
        run(&bare, &["worktree", "add", "-q", b.to_str().unwrap(), "-b", "b"]);
        std::fs::write(a.join("a.txt"), "a\n").unwrap();
        std::fs::write(b.join("b.txt"), "b\n").unwrap();
        let expected = Repo { id: bare.clone(), main: bare.clone() };
        assert_eq!(repo_of(&a), Some(expected.clone()));
        assert_eq!(repo_of(&b), Some(expected.clone()));
        let mut changed: Vec<_> = changed_worktrees(&expected).into_iter().map(|w| w.path).collect();
        changed.sort();
        assert_eq!(changed, [a, b]);
    }

    #[test]
    fn summary_outside_repo_errors() {
        let dir = TempDir::new().unwrap();
        assert!(summary(&work_tree(dir.path())).is_err());
    }
}
