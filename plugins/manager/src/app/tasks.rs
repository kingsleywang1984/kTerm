use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

const DAY: u64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Done,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub key: String,
    #[serde(skip_deserializing)]
    pub terminal: Option<u32>,
    pub instruction: String,
    pub created: u64,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unmapped: Option<u64>,
}

fn close(task: &mut Task, result: &str, now: u64) {
    task.status = Status::Done;
    task.result = Some(result.into());
    task.finished = Some(now);
    task.unmapped = None;
}

#[derive(Default, Serialize, Deserialize)]
pub struct Tasks {
    next: u64,
    tasks: Vec<Task>,
    #[serde(skip)]
    dirty: bool,
}

impl Tasks {
    pub fn open(&mut self, key: &str, terminal: u32, instruction: &str, now: u64) -> u64 {
        self.dirty = true;
        if let Some(task) = self.tasks.iter_mut().find(|t| t.status == Status::Open && t.key == key) {
            (task.terminal, task.unmapped, task.instruction) = (Some(terminal), None, instruction.into());
            return task.id;
        }
        self.next += 1;
        let task = Task { id: self.next, key: key.into(), terminal: Some(terminal), instruction: instruction.into(), created: now, status: Status::Open, result: None, finished: None, unmapped: None };
        self.tasks.push(task);
        self.next
    }

    pub fn finish(&mut self, id: u64, result: &str, now: u64) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id && t.status == Status::Open) else { return false };
        close(task, result, now);
        self.dirty = true;
        true
    }

    pub fn for_terminal(&self, terminal: u32) -> Option<&Task> {
        self.tasks.iter().find(|t| t.terminal == Some(terminal) && t.status == Status::Open)
    }

    pub fn remap(&mut self, list: &Value, now: u64) {
        let list = list.as_array().map(Vec::as_slice).unwrap_or_default();
        for task in self.tasks.iter_mut().filter(|t| t.status == Status::Open) {
            let terminal = list.iter().find(|t| t["key"] == task.key.as_str()).and_then(|t| super::terminal_id(&t["terminal"]));
            let unmapped = if terminal.is_some() { None } else { task.unmapped.or(Some(now)) };
            if (terminal, unmapped) != (task.terminal, task.unmapped) {
                (task.terminal, task.unmapped) = (terminal, unmapped);
                self.dirty = true;
            }
        }
    }

    pub fn prune(&mut self, now: u64) {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.status == Status::Open || t.finished.unwrap_or_default() + 7 * DAY >= now);
        self.dirty |= self.tasks.len() != before;
        for task in self.tasks.iter_mut().filter(|t| t.unmapped.is_some_and(|since| since + DAY < now)) {
            close(task, "terminal closed", now);
            self.dirty = true;
        }
    }

    pub fn list(&self) -> &[Task] {
        &self.tasks
    }

    pub fn load(path: &Path) -> Tasks {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&mut self, path: &Path) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serde_json::to_string(self).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn open_updates_existing_open_task_for_the_same_key() {
        let mut tasks = Tasks::default();
        let first = tasks.open("k1", 3, "run the tests", 100);
        let other = tasks.open("k2", 4, "build", 101);
        assert_eq!(tasks.open("k1", 6, "fix the failure", 102), first);
        assert_ne!(other, first);
        assert_eq!(tasks.for_terminal(6).unwrap().instruction, "fix the failure");
        assert!(tasks.for_terminal(3).is_none());
        assert!(tasks.finish(first, "fixed", 103));
        assert!(!tasks.finish(99, "nope", 103));
        assert!(tasks.for_terminal(6).is_none());
        let reopened = tasks.open("k1", 3, "again", 103);
        assert!(reopened > other);
        assert_eq!(tasks.list().len(), 3);
    }

    #[test]
    fn remap_moves_tasks_by_key_and_prunes_stale_ones() {
        let mut tasks = Tasks::default();
        let moved = tasks.open("k1", 3, "go", 100);
        let gone = tasks.open("k2", 4, "build", 100);
        tasks.remap(&json!([{ "terminal": 7, "key": "k1" }, { "terminal": 8, "key": "k9" }]), 1000);
        assert_eq!(tasks.for_terminal(7).unwrap().id, moved);
        assert!(tasks.for_terminal(3).is_none());
        assert!(tasks.for_terminal(4).is_none());
        let status = |tasks: &Tasks, id: u64| tasks.list().iter().find(|t| t.id == id).map(|t| (t.status, t.result.clone()));
        tasks.prune(1000 + DAY);
        assert_eq!(status(&tasks, gone), Some((Status::Open, None)));
        tasks.prune(1001 + DAY);
        assert_eq!(status(&tasks, gone), Some((Status::Done, Some("terminal closed".into()))));
        assert!(tasks.finish(moved, "done", 2000));
        tasks.prune(2000 + 7 * DAY);
        assert_eq!(tasks.list().len(), 2);
        tasks.prune(2001 + 7 * DAY);
        assert_eq!(status(&tasks, moved), None);
        tasks.prune(1002 + 8 * DAY);
        assert!(tasks.list().is_empty());
        assert_eq!(tasks.open("k3", 5, "go", 3000), gone + 1);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("kterm-tasks-{}", std::process::id()));
        let path = dir.join("manager").join("tasks.json");
        let mut tasks = Tasks::default();
        let id = tasks.open("k1", 3, "go", 100);
        tasks.save(&path);
        let mut loaded = Tasks::load(&path);
        assert!(loaded.for_terminal(3).is_none());
        loaded.remap(&json!([{ "terminal": 3, "key": "k1" }]), 100);
        assert_eq!(loaded.list(), tasks.list());
        assert!(loaded.finish(id, "done", 100));
        loaded.prune(101 + 7 * DAY);
        loaded.save(&path);
        assert!(Tasks::load(&path).open("k2", 4, "build", 101) > id);
        assert!(Tasks::load(&dir.join("missing.json")).list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
