use crate::plugins::{Manifest, allowed};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MS_PER_DAY: u64 = 86_400_000;
const RETENTION: Duration = Duration::from_secs(30 * 86_400);

pub struct EventLog {
    dir: PathBuf,
}

fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

fn file_name(days: u64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("events-{y:04}-{m:02}-{d:02}.jsonl")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl EventLog {
    pub fn new(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self { dir }
    }

    pub fn append(&self, mut entry: Value) {
        let ts = now_ms();
        if let Value::Object(fields) = &mut entry {
            fields.shift_insert(0, "ts".into(), json!(ts));
        }
        let file = OpenOptions::new().create(true).append(true).open(self.dir.join(file_name(ts / MS_PER_DAY)));
        if let Ok(mut file) = file {
            let _ = file.write_all(format!("{entry}\n").as_bytes());
        }
    }

    pub fn prune(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let ours = name.to_str().is_some_and(|n| n.starts_with("events-") && n.ends_with(".jsonl"));
            let expired = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age > RETENTION));
            if ours && expired {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub fn plugin_entry(manifest: &Manifest, message: &Value) -> Option<Value> {
    match message.get("type")?.as_str()? {
        "log" if manifest.has_capability("assistant") => message.get("entry").filter(|e| e.is_object()).cloned(),
        "call" if allowed(manifest, message) => Some(json!({
            "kind": "call",
            "plugin": manifest.id,
            "id": message.get("id"),
            "action": message.get("action"),
            "args": message.get("args"),
        })),
        _ => None,
    }
}

pub fn card_entry(topic: &str, terminal: u32, data: &Value) -> Value {
    let mut entry = json!({ "kind": "card", "topic": topic, "terminal": terminal });
    for field in ["id", "plugin", "title", "outcome"] {
        if let Some(value) = data.get(field) {
            entry[field] = value.clone();
        }
    }
    entry
}

pub fn result_entry(plugin: &str, message: &Value) -> Option<Value> {
    (message.get("type")?.as_str()? == "result").then(|| {
        json!({
            "kind": "call",
            "plugin": plugin,
            "id": message.get("id"),
            "ok": message.get("ok"),
            "outcome": message.get("outcome"),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log_in(dir: &tempfile::TempDir) -> EventLog {
        EventLog::new(dir.path().join("log"))
    }

    #[test]
    fn appends_one_json_line_per_entry_with_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_in(&dir);
        log.append(json!({"kind": "event", "topic": "a"}));
        log.append(json!({"kind": "event", "topic": "b"}));
        let file = log.dir.join(file_name(now_ms() / MS_PER_DAY));
        let lines: Vec<Value> = fs::read_to_string(file).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["topic"], "a");
        assert_eq!(lines[1]["topic"], "b");
        assert!(lines.iter().all(|l| l["ts"].as_u64().is_some()));
    }

    #[test]
    fn card_entry_keeps_only_known_fields() {
        let entry = card_entry("card.close", 3, &json!({"id": "c1", "title": "t", "extra": 1}));
        assert_eq!(entry, json!({"kind": "card", "topic": "card.close", "terminal": 3, "id": "c1", "title": "t"}));
    }

    #[test]
    fn call_entry_carries_the_id_and_no_outcome() {
        let manifest: Manifest = serde_json::from_value(json!({"id": "demo", "name": "demo", "command": "x", "capabilities": ["terminals.control"]})).unwrap();
        let entry = plugin_entry(&manifest, &json!({"type": "call", "id": 4, "action": "terminals.focus", "args": {"terminal": 2}}));
        assert_eq!(entry, Some(json!({"kind": "call", "plugin": "demo", "id": 4, "action": "terminals.focus", "args": {"terminal": 2}})));
    }

    #[test]
    fn prune_removes_only_log_files_older_than_retention() {
        let dir = tempfile::tempdir().unwrap();
        let log = log_in(&dir);
        let (old, recent, other) = (log.dir.join("events-2026-10-01.jsonl"), log.dir.join("events-2026-11-30.jsonl"), log.dir.join("notes.txt"));
        let day = Duration::from_secs(86_400);
        for (path, age) in [(&old, 31 * day), (&recent, 29 * day), (&other, 31 * day)] {
            fs::File::create(path).unwrap().set_modified(SystemTime::now() - age).unwrap();
        }
        log.prune();
        assert!(!old.exists());
        assert!(recent.exists());
        assert!(other.exists());
    }
}
