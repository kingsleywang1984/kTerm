use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Debug)]
pub struct RepoInfo {
    pub root: PathBuf,
    pub branch: Option<String>,
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_with_codes(dir, args, &[0])
}

pub(crate) fn git_with_codes(dir: &Path, args: &[&str], ok_codes: &[i32]) -> Result<String, String> {
    let out = git_command(dir, args).output().map_err(|e| e.to_string())?;
    if !out.status.code().is_some_and(|c| ok_codes.contains(&c)) {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn git_command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args(["-c", "color.ui=never", "-c", "core.quotepath=off"])
        .args(args);
    command
}

pub(crate) fn git_capped(dir: &Path, args: &[&str], ok_codes: &[i32], max: usize) -> Result<Option<String>, String> {
    let mut child = git_command(dir, args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stderr_pipe = child.stderr.take().unwrap();
    let stderr_reader = std::thread::spawn(move || {
        let mut stderr = String::new();
        let _ = stderr_pipe.read_to_string(&mut stderr);
        stderr
    });
    let mut stdout = Vec::new();
    let limit = max.saturating_add(1) as u64;
    if let Err(e) = child.stdout.take().unwrap().take(limit).read_to_end(&mut stdout) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e.to_string());
    }
    if stdout.len() > max {
        let _ = child.kill();
        let _ = child.wait();
        return Ok(None);
    }
    let stderr = stderr_reader.join().unwrap_or_default();
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.code().is_some_and(|c| ok_codes.contains(&c)) {
        return Err(stderr.trim().to_string());
    }
    Ok(Some(String::from_utf8_lossy(&stdout).into_owned()))
}

pub(crate) fn repo_root(dir: &Path) -> Result<PathBuf, String> {
    let root = git(dir, &["rev-parse", "--show-toplevel"]).map_err(|_| "Not a git repository".to_string())?;
    Ok(PathBuf::from(root.trim()))
}

pub(crate) fn ref_exists(root: &Path, reference: &str) -> Result<bool, String> {
    Ok(!git_with_codes(root, &["rev-parse", "--verify", "-q", reference], &[0, 1])?.trim().is_empty())
}

pub fn repo_info(dir: &Path) -> Option<RepoInfo> {
    let root = repo_root(dir).ok()?;
    let branch = git(dir, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .map(|b| b.trim().to_string());
    Some(RepoInfo { root, branch })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Repo {
    pub id: PathBuf,
    pub main: PathBuf,
}

pub(crate) fn git_dirs(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let dot_git = dir.ancestors().map(|d| d.join(".git")).find(|p| p.exists())?;
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        let link = std::fs::read_to_string(&dot_git).ok()?;
        dot_git.parent()?.join(link.strip_prefix("gitdir:")?.trim())
    };
    let common = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => git_dir.join(common.trim()),
        Err(_) => git_dir.clone(),
    };
    Some((git_dir.canonicalize().ok()?, common.canonicalize().ok()?))
}

pub fn repo_of(dir: &Path) -> Option<Repo> {
    let (_, id) = git_dirs(dir)?;
    let main = if id.file_name()? == ".git" { id.parent()?.to_path_buf() } else { id.clone() };
    Some(Repo { id, main })
}

#[derive(Default)]
pub struct Repos {
    home: Option<PathBuf>,
    by_cwd: Mutex<HashMap<PathBuf, Repo>>,
    known: Mutex<BTreeMap<PathBuf, Repo>>,
}

impl Repos {
    pub fn new(home: Option<PathBuf>) -> Self {
        Self { home: home.and_then(|h| h.canonicalize().ok()), ..Self::default() }
    }

    pub fn record(&self, mut cwds: Vec<PathBuf>) {
        cwds.sort();
        cwds.dedup();
        {
            let by_cwd = self.by_cwd.lock().unwrap();
            cwds.retain(|cwd| !by_cwd.contains_key(cwd));
        }
        let found: Vec<(PathBuf, Repo)> = cwds
            .into_iter()
            .filter_map(|cwd| {
                let repo = repo_of(&cwd).filter(|r| Some(&r.main) != self.home.as_ref())?;
                Some((cwd, repo))
            })
            .collect();
        {
            let mut known = self.known.lock().unwrap();
            for (_, repo) in &found {
                known.entry(repo.id.clone()).or_insert_with(|| repo.clone());
            }
        }
        self.by_cwd.lock().unwrap().extend(found);
    }

    pub fn known(&self) -> Vec<Repo> {
        self.known.lock().unwrap().values().cloned().collect()
    }

    pub fn get(&self, id: &Path) -> Option<Repo> {
        self.known.lock().unwrap().get(id).cloned()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitTarget {
    pub branch: Option<String>,
    pub worktree: Option<PathBuf>,
    pub is_current: bool,
}

pub(crate) fn worktrees(dir: &Path) -> Result<Vec<(PathBuf, Option<String>)>, String> {
    Ok(git(dir, &["worktree", "list", "--porcelain"])?
        .split("\n\n")
        .filter_map(|block| {
            let path = PathBuf::from(block.lines().find_map(|l| l.strip_prefix("worktree "))?);
            let branch = block
                .lines()
                .find_map(|l| l.strip_prefix("branch refs/heads/"))
                .map(String::from);
            Some((path, branch))
        })
        .collect())
}

pub fn list_targets(root: &Path) -> Result<Vec<GitTarget>, String> {
    let current = root.canonicalize().ok();
    let mut targets: Vec<GitTarget> = worktrees(root)?
        .into_iter()
        .map(|(path, branch)| {
            let is_current = path.canonicalize().ok() == current;
            GitTarget { branch, worktree: Some(path), is_current }
        })
        .collect();
    let free: Vec<GitTarget> = git(root, &["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads"])?
        .lines()
        .filter(|b| !targets.iter().any(|t| t.branch.as_deref() == Some(*b)))
        .map(|b| GitTarget { branch: Some(b.to_string()), worktree: None, is_current: false })
        .collect();
    targets.extend(free);
    Ok(targets)
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::Path;
    use std::process::Command;
    use tempfile::TempDir;

    pub fn run(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").current_dir(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    pub fn init(dir: &Path) {
        run(dir, &["init", "-q", "-b", "main"]);
        run(dir, &["config", "user.email", "t@t"]);
        run(dir, &["config", "user.name", "t"]);
        run(dir, &["config", "commit.gpgsign", "false"]);
    }

    pub fn commit_file(dir: &Path, path: &str, content: &str) {
        let full = dir.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
        run(dir, &["add", "-A"]);
        run(dir, &["commit", "-q", "-m", path]);
    }

    pub fn repo() -> TempDir {
        let dir = TempDir::new().unwrap();
        init(dir.path());
        commit_file(dir.path(), "README", "init\n");
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn repo_info_reports_root_and_branch() {
        let dir = repo();
        let sub = dir.path().join("a/b");
        std::fs::create_dir_all(&sub).unwrap();
        let info = repo_info(&sub).unwrap();
        assert_eq!(info.root, dir.path().canonicalize().unwrap());
        assert_eq!(info.branch.as_deref(), Some("main"));
    }

    #[test]
    fn repo_info_outside_repo_is_none() {
        let dir = TempDir::new().unwrap();
        assert!(repo_info(dir.path()).is_none());
    }

    #[test]
    fn targets_list_worktrees_then_free_branches() {
        let dir = repo();
        let d = dir.path().canonicalize().unwrap();
        let wt = d.parent().unwrap().join(format!("{}-x", d.file_name().unwrap().to_str().unwrap()));
        run(&d, &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "x"]);
        run(&d, &["branch", "y"]);
        let targets = list_targets(&d).unwrap();
        let summary: Vec<_> = targets
            .iter()
            .map(|t| (t.branch.as_deref(), t.worktree.clone(), t.is_current))
            .collect();
        assert_eq!(
            summary,
            [(Some("main"), Some(d.clone()), true), (Some("x"), Some(wt.clone()), false), (Some("y"), None, false)]
        );
        std::fs::remove_dir_all(wt).unwrap();
    }

    #[test]
    fn targets_list_branch_shadowed_by_tag_by_its_name() {
        let dir = repo();
        run(dir.path(), &["tag", "foo"]);
        run(dir.path(), &["branch", "foo"]);
        let branches: Vec<_> = list_targets(dir.path()).unwrap().into_iter().filter_map(|t| t.branch).collect();
        assert_eq!(branches, ["main", "foo"]);
    }

    #[test]
    fn repo_of_handles_nested_dirs_worktrees_and_non_repos() {
        let dir = repo();
        let d = dir.path().canonicalize().unwrap();
        let sub = d.join("a/b");
        std::fs::create_dir_all(&sub).unwrap();
        let wt = d.parent().unwrap().join(format!("{}-w", d.file_name().unwrap().to_str().unwrap()));
        run(&d, &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "w"]);
        let expected = Some(Repo { id: d.join(".git"), main: d.clone() });
        assert_eq!(repo_of(&d), expected);
        assert_eq!(repo_of(&sub), expected);
        assert_eq!(repo_of(&wt), expected);
        assert_eq!(repo_of(TempDir::new().unwrap().path()), None);
        std::fs::remove_dir_all(wt).unwrap();
    }

    #[test]
    fn repos_recognise_a_dir_initialised_after_it_was_recorded() {
        let dir = TempDir::new().unwrap();
        let d = dir.path().canonicalize().unwrap();
        let repos = Repos::default();
        repos.record(vec![d.clone()]);
        assert!(repos.known.lock().unwrap().is_empty());
        init(&d);
        repos.record(vec![d.clone()]);
        assert_eq!(repos.known.lock().unwrap().keys().collect::<Vec<_>>(), [&d.join(".git")]);
    }

    #[test]
    fn home_repo_is_never_known() {
        let dir = TempDir::new().unwrap();
        let home = dir.path().canonicalize().unwrap();
        init(&home);
        let project = home.join("project");
        std::fs::create_dir(&project).unwrap();
        init(&project);
        let repos = Repos::new(Some(dir.path().to_path_buf()));
        repos.record(vec![home.join("notes"), home.clone(), project.clone()]);
        assert_eq!(repos.known(), [repo_of(&project).unwrap()]);
    }

    #[test]
    fn repo_info_detached_has_no_branch() {
        let dir = repo();
        run(dir.path(), &["checkout", "-q", "--detach"]);
        assert_eq!(repo_info(dir.path()).unwrap().branch, None);
    }
}
