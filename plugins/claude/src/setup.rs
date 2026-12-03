use serde_json::{Value, json};
use std::path::Path;

const STATUS_TOPIC: &str = "claude.statusline";
const HOOKS: [(&str, &str, bool); 6] = [
    ("SessionStart", "claude.sessionStart", true),
    ("SessionEnd", "claude.sessionEnd", true),
    ("Stop", "claude.stop", false),
    ("Notification", "claude.notification", true),
    ("UserPromptSubmit", "claude.userPromptSubmit", false),
    ("PostToolUse", "claude.postToolUse", false),
];

#[derive(Debug, PartialEq)]
pub enum State {
    NotInstalled,
    NotConnected,
    Connected,
}

fn command(topic: &str, payload: bool) -> String {
    let stdin = if payload { "" } else { " </dev/null" };
    format!("\"${{KTERM_SEND:-true}}\" {topic}{stdin}")
}

fn status_connected(settings: &Value) -> bool {
    forwards(&settings["statusLine"]["command"], STATUS_TOPIC)
}

fn forwards(command: &Value, topic: &str) -> bool {
    command.as_str().is_some_and(|c| c.contains("KTERM_SEND") && c.split_whitespace().any(|word| word == topic))
}

fn has_hook(settings: &Value, event: &str, topic: &str) -> bool {
    settings["hooks"][event]
        .as_array()
        .is_some_and(|entries| entries.iter().any(|e| e["hooks"].as_array().is_some_and(|h| h.iter().any(|c| forwards(&c["command"], topic)))))
}

fn read(claude_dir: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(claude_dir.join("settings.json")) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("settings.json: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("settings.json: {e}")),
    }
}

pub fn state(claude_dir: &Path) -> State {
    if !claude_dir.is_dir() {
        return State::NotInstalled;
    }
    let Ok(settings) = read(claude_dir) else { return State::NotConnected };
    if HOOKS.iter().all(|(event, topic, _)| has_hook(&settings, event, topic)) && !settings["statusLine"].is_null() {
        State::Connected
    } else {
        State::NotConnected
    }
}

fn merge(mut settings: Value, replace: bool) -> Result<(Value, Option<String>), String> {
    let missing: Vec<(&str, &str, bool)> = HOOKS.iter().copied().filter(|(event, topic, _)| !has_hook(&settings, event, topic)).collect();
    let wired = status_connected(&settings);
    let object = settings.as_object_mut().ok_or("settings.json is not a JSON object")?;
    let mut note = None;
    if !wired {
        match object.get("statusLine").filter(|s| !s.is_null()) {
            Some(existing) if !replace => {
                let existing = existing["command"].as_str().map(str::to_string).unwrap_or_else(|| existing.to_string());
                note = Some(format!("kept your status line \"{existing}\"; Claude usage needs: kterm claude setup-replace"));
            }
            _ => {
                object.insert("statusLine".into(), json!({ "type": "command", "command": command(STATUS_TOPIC, true) }));
            }
        }
    }
    let hooks = object.entry("hooks").or_insert_with(|| json!({})).as_object_mut().ok_or("hooks is not an object")?;
    for (event, topic, payload) in missing {
        let entries = hooks.entry(event).or_insert_with(|| json!([])).as_array_mut().ok_or(format!("hooks.{event} is not a list"))?;
        entries.push(json!({ "hooks": [{ "type": "command", "command": command(topic, payload) }] }));
    }
    Ok((settings, note))
}

pub fn setup(claude_dir: &Path, replace: bool) -> Result<String, String> {
    let current = read(claude_dir)?;
    let (merged, note) = merge(current.clone(), replace)?;
    let suffix = note.map(|n| format!(" ({n})")).unwrap_or_default();
    if merged == current {
        return Ok(format!("Claude: already connected{suffix}"));
    }
    let link = claude_dir.join("settings.json");
    let backup = claude_dir.join("settings.json.kterm-backup");
    if link.exists() && !backup.exists() {
        std::fs::copy(&link, &backup).map_err(|e| e.to_string())?;
    }
    let path = std::fs::canonicalize(&link).unwrap_or(link);
    let text = serde_json::to_string_pretty(&merged).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.kterm-tmp");
    write_private(&temp, &path, (text + "\n").as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &path).map_err(|e| e.to_string())?;
    Ok(format!("Claude: connected — if a running Claude session doesn't pick it up, restart it or open /hooks{suffix}"))
}

#[cfg(unix)]
fn write_private(temp: &Path, like: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mode = std::fs::metadata(like).map(|m| m.permissions().mode()).unwrap_or(0o600);
    let _ = std::fs::remove_file(temp);
    std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(temp)?.write_all(bytes)
}

#[cfg(not(unix))]
fn write_private(temp: &Path, _like: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(temp, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wired(status: &str) -> Value {
        let mut hooks = serde_json::Map::new();
        for (event, topic, payload) in HOOKS {
            hooks.insert(event.to_string(), json!([{ "hooks": [{ "type": "command", "command": command(topic, payload) }] }]));
        }
        json!({ "statusLine": { "type": "command", "command": status }, "hooks": hooks })
    }

    #[test]
    fn state_reports_install_hooks_and_status_line() {
        let root = tempfile::TempDir::new().unwrap();
        let dir = root.path().join(".claude");
        assert_eq!(state(&dir), State::NotInstalled);
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(state(&dir), State::NotConnected);
        let old = json!({ "statusLine": { "type": "command", "command": command(STATUS_TOPIC, true) }, "hooks": { "SessionEnd": [{ "hooks": [{ "type": "command", "command": command("claude.sessionEnd", true) }] }] } });
        std::fs::write(dir.join("settings.json"), old.to_string()).unwrap();
        assert_eq!(state(&dir), State::NotConnected);
        std::fs::write(dir.join("settings.json"), wired("claude-hud").to_string()).unwrap();
        assert_eq!(state(&dir), State::Connected);
        std::fs::write(dir.join("settings.json"), wired(&command(STATUS_TOPIC, true)).to_string()).unwrap();
        assert_eq!(state(&dir), State::Connected);
    }

    #[test]
    fn setup_adds_only_a_missing_session_start_hook() {
        let root = tempfile::TempDir::new().unwrap();
        let mut old = wired(&command(STATUS_TOPIC, true));
        old["hooks"].as_object_mut().unwrap().remove("SessionStart");
        std::fs::write(root.path().join("settings.json"), old.to_string()).unwrap();
        assert_eq!(state(root.path()), State::NotConnected);
        setup(root.path(), false).unwrap();
        let new: Value = serde_json::from_str(&std::fs::read_to_string(root.path().join("settings.json")).unwrap()).unwrap();
        assert_eq!(state(root.path()), State::Connected);
        old["hooks"]["SessionStart"] = new["hooks"]["SessionStart"].clone();
        assert_eq!(new, old);
        assert!(has_hook(&new, "SessionStart", "claude.sessionStart"));
    }

    #[test]
    fn merge_adds_missing_hooks_once_and_keeps_others() {
        let old = json!({ "model": "opus", "statusLine": { "type": "command", "command": command(STATUS_TOPIC, true) },
            "hooks": { "SessionEnd": [{ "hooks": [{ "type": "command", "command": command("claude.sessionEnd", true) }] }, { "hooks": [{ "type": "command", "command": "other" }] }] } });
        let (merged, note) = merge(old, false).unwrap();
        assert!(note.is_none());
        assert_eq!(merged["model"], "opus");
        assert_eq!(merged["hooks"]["SessionEnd"].as_array().unwrap().len(), 2);
        for (event, topic, _) in HOOKS {
            assert!(has_hook(&merged, event, topic), "{event}");
        }
        assert!(merged["hooks"]["PostToolUse"][0]["hooks"][0]["command"].as_str().unwrap().ends_with("</dev/null"));
        assert_eq!(merge(merged.clone(), false).unwrap().0, merged);
    }

    #[test]
    fn hand_written_hooks_and_null_status_line_are_understood() {
        let mut settings = wired(&command(STATUS_TOPIC, true));
        settings["hooks"]["Stop"] = json!([{ "hooks": [{ "type": "command", "command": "$KTERM_SEND claude.stop" }] }]);
        settings["statusLine"] = Value::Null;
        let (merged, note) = merge(settings, false).unwrap();
        assert!(note.is_none());
        assert_eq!(merged["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(merged["statusLine"]["command"], command(STATUS_TOPIC, true));
    }

    #[test]
    fn merge_keeps_a_foreign_status_line_unless_replacing() {
        let other = json!({ "statusLine": { "type": "command", "command": "claude-hud" } });
        let (kept, note) = merge(other.clone(), false).unwrap();
        assert_eq!(kept["statusLine"]["command"], "claude-hud");
        assert!(kept["hooks"]["Stop"].is_array());
        assert!(note.unwrap().contains("setup-replace"));
        let (replaced, note) = merge(other, true).unwrap();
        assert_eq!((replaced["statusLine"]["command"].as_str(), note), (Some(command(STATUS_TOPIC, true).as_str()), None));
        assert!(merge(json!([]), false).is_err());
    }

    #[test]
    fn setup_backs_up_and_writes_settings() {
        let root = tempfile::TempDir::new().unwrap();
        let dir = root.path();
        std::fs::write(dir.join("settings.json"), r#"{"zeta":1}"#).unwrap();
        setup(dir, false).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("settings.json.kterm-backup")).unwrap(), r#"{"zeta":1}"#);
        assert_eq!(state(dir), State::Connected);
        assert!(setup(dir, false).unwrap().contains("already"));
        std::fs::write(dir.join("settings.json"), r#"{"statusLine":{"command":"x"}}"#).unwrap();
        setup(dir, true).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("settings.json.kterm-backup")).unwrap(), r#"{"zeta":1}"#);
        let text = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(text.find("zeta") < text.find("statusLine"));
    }

    #[cfg(unix)]
    #[test]
    fn setup_writes_through_a_symlinked_settings_file() {
        let root = tempfile::TempDir::new().unwrap();
        let (dir, real) = (root.path().join("claude"), root.path().join("dotfiles.json"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, dir.join("settings.json")).unwrap();
        setup(&dir, false).unwrap();
        assert!(std::fs::symlink_metadata(dir.join("settings.json")).unwrap().file_type().is_symlink());
        assert!(std::fs::read_to_string(&real).unwrap().contains("claude.statusline"));
    }
}
