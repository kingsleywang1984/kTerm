use crate::plugins::{Found, valid_resume};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const VERSION: u32 = 1;
const DEBOUNCE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSession {
    pub version: u32,
    pub workspaces: Vec<SavedWorkspace>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedWorkspace {
    pub name: Option<String>,
    pub tabs: Vec<SavedTab>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub plugin: String,
    pub cwd: PathBuf,
    pub command: Vec<String>,
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

pub struct SessionStore {
    path: PathBuf,
    enabled: bool,
    frozen: AtomicBool,
    taken: AtomicBool,
    pending: Arc<Mutex<Option<SavedSession>>>,
}

fn lock(pending: &Mutex<Option<SavedSession>>) -> MutexGuard<'_, Option<SavedSession>> {
    pending.lock().unwrap_or_else(PoisonError::into_inner)
}

fn flush(path: &Path, pending: &mut Option<SavedSession>) {
    let Some(session) = pending.take() else { return };
    let Ok(bytes) = serde_json::to_vec(&session) else { return };
    let temp = path.with_extension("json.tmp");
    if fs::write(&temp, bytes).is_ok() {
        let _ = fs::rename(&temp, path);
    }
}

fn resumable(tab: &SavedTab, found: &[Found]) -> bool {
    let allowed = found
        .iter()
        .filter(|f| f.id == tab.plugin)
        .find_map(Found::active)
        .is_some_and(|m| valid_resume(m, &tab.cwd, &tab.command));
    allowed && tab.cwd.is_dir()
}

impl SessionStore {
    pub fn new(path: PathBuf, enabled: bool) -> Self {
        if !enabled {
            let _ = fs::remove_file(&path);
        }
        let foreign = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok()).is_some_and(|file| file["version"] != VERSION);
        Self { path, enabled: enabled && !foreign, frozen: AtomicBool::new(false), taken: AtomicBool::new(false), pending: Arc::default() }
    }

    pub fn save(&self, snapshot: SavedSession) {
        let mut pending = lock(&self.pending);
        if !self.enabled || self.frozen.load(Ordering::SeqCst) || pending.replace(snapshot).is_some() {
            return;
        }
        let (path, slot) = (self.path.clone(), Arc::clone(&self.pending));
        std::thread::spawn(move || {
            std::thread::sleep(DEBOUNCE);
            flush(&path, &mut lock(&slot));
        });
    }

    pub fn freeze(&self) {
        let mut pending = lock(&self.pending);
        self.frozen.store(true, Ordering::SeqCst);
        flush(&self.path, &mut pending);
    }

    pub fn take(&self, found: &[Found]) -> Option<SavedSession> {
        if !self.enabled || self.taken.swap(true, Ordering::SeqCst) {
            return None;
        }
        let mut session: SavedSession = serde_json::from_slice(&fs::read(&self.path).ok()?).ok().filter(|s: &SavedSession| s.version == VERSION)?;
        for workspace in &mut session.workspaces {
            workspace.tabs.retain(|tab| resumable(tab, found));
        }
        session.workspaces.retain(|w| !w.tabs.is_empty());
        if session.workspaces.is_empty() {
            let _ = fs::remove_file(&self.path);
            return None;
        }
        Some(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tempfile::TempDir;

    fn tab(plugin: &str, cwd: &Path, program: &str) -> SavedTab {
        SavedTab { plugin: plugin.into(), cwd: cwd.into(), command: vec![program.into(), "--resume".into(), "id".into()], title: Some("t".into()), key: Some("k".into()) }
    }

    fn session(names: &[&str], cwd: &Path) -> SavedSession {
        SavedSession {
            version: 1,
            workspaces: names.iter().map(|n| SavedWorkspace { name: Some((*n).into()), tabs: vec![tab("claude", cwd, "claude")] }).collect(),
        }
    }

    fn found(id: &str, enabled: bool) -> Found {
        found_with(id, enabled, &["resume"])
    }

    fn found_with(id: &str, enabled: bool, capabilities: &[&str]) -> Found {
        let manifest = serde_json::from_value(serde_json::json!({ "id": id, "name": id, "command": "x", "capabilities": capabilities, "resume": ["claude"] })).unwrap();
        Found { id: id.into(), dir: PathBuf::from(id), bundled: true, manifest: Ok(manifest), enabled }
    }

    fn saved(path: &Path) -> Option<SavedSession> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    fn wait_for(path: &Path, expected: &SavedSession) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if saved(path).as_ref() == Some(expected) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn save_is_atomic_and_debounced_and_frozen_after_quit() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("session.json");
        let store = SessionStore::new(path.clone(), true);
        store.save(session(&["a"], dir.path()));
        store.save(session(&["b"], dir.path()));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!path.exists());
        assert!(wait_for(&path, &session(&["b"], dir.path())));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        store.save(session(&["c"], dir.path()));
        store.freeze();
        assert_eq!(saved(&path), Some(session(&["c"], dir.path())));
        store.save(session(&["d"], dir.path()));
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(saved(&path), Some(session(&["c"], dir.path())));

        let off = dir.path().join("off.json");
        let disabled = SessionStore::new(off.clone(), false);
        disabled.save(session(&["a"], dir.path()));
        std::thread::sleep(Duration::from_millis(800));
        assert!(!off.exists());
    }

    #[test]
    fn take_drops_disabled_plugins_disallowed_commands_and_missing_dirs() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("session.json");
        let cwd = dir.path();
        let mut injected = tab("claude", cwd, "claude");
        injected.command[2] = "id\nrm -rf ~".into();
        let file = SavedSession {
            version: 1,
            workspaces: vec![
                SavedWorkspace { name: Some("api".into()), tabs: vec![tab("claude", cwd, "claude"), tab("off", cwd, "claude"), tab("claude", cwd, "sh"), tab("claude", &cwd.join("gone"), "claude"), injected] },
                SavedWorkspace { name: None, tabs: vec![tab("missing", cwd, "claude"), tab("claude", Path::new("relative"), "claude")] },
            ],
        };
        let write = || std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let plugins = [found("claude", true), found("off", false)];
        let expected = SavedSession { version: 1, workspaces: vec![SavedWorkspace { name: Some("api".into()), tabs: vec![tab("claude", cwd, "claude")] }] };
        write();
        let store = SessionStore::new(path.clone(), true);
        assert_eq!(store.take(&plugins), Some(expected));
        assert_eq!(store.take(&plugins), None);
        assert!(path.exists());
        assert_eq!(SessionStore::new(path.clone(), true).take(&[found_with("claude", true, &[])]), None);
        assert!(!path.exists());
        write();
        assert_eq!(SessionStore::new(path.clone(), true).take(&[found("off", false)]), None);
        assert!(!path.exists());
        write();
        SessionStore::new(path.clone(), false);
        assert!(!path.exists());
    }

    #[test]
    fn unknown_version_is_left_untouched() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("session.json");
        let future = r#"{"version":2,"layout":{}}"#;
        std::fs::write(&path, future).unwrap();
        let store = SessionStore::new(path.clone(), true);
        assert_eq!(store.take(&[found("claude", true)]), None);
        store.save(session(&["a"], dir.path()));
        store.freeze();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), future);
    }
}
