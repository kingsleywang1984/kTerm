use serde_json::{Value, json};
use std::path::Path;

const STATUS_COMMAND: &str = "\"${KTERM_SEND:-true}\" claude.statusline";
const SESSION_END_COMMAND: &str = "\"${KTERM_SEND:-true}\" claude.sessionEnd";

#[derive(Debug, PartialEq)]
pub enum State {
    NotInstalled,
    NotConnected,
    Connected,
}

fn connected(settings: &Value) -> bool {
    settings["statusLine"]["command"].as_str().is_some_and(|c| c.contains("KTERM_SEND") && c.contains("claude.statusline"))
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
        State::NotInstalled
    } else if read(claude_dir).is_ok_and(|s| connected(&s)) {
        State::Connected
    } else {
        State::NotConnected
    }
}

fn merge(mut settings: Value, replace: bool) -> Result<Value, String> {
    let wired = connected(&settings);
    let object = settings.as_object_mut().ok_or("settings.json is not a JSON object")?;
    if !wired {
        if !replace && let Some(existing) = object.get("statusLine") {
            let existing = existing["command"].as_str().map(str::to_string).unwrap_or_else(|| existing.to_string());
            return Err(format!(
                "this replaces your status line \"{existing}\"; run \"$KTERM_SEND\" claude-usage.setup-replace to confirm"
            ));
        }
        object.insert("statusLine".into(), json!({ "type": "command", "command": STATUS_COMMAND }));
    }
    let hooks = object.entry("hooks").or_insert_with(|| json!({})).as_object_mut().ok_or("hooks is not an object")?;
    let session_end = hooks.entry("SessionEnd").or_insert_with(|| json!([])).as_array_mut().ok_or("hooks.SessionEnd is not a list")?;
    let present = session_end
        .iter()
        .any(|entry| entry["hooks"].as_array().is_some_and(|h| h.iter().any(|c| c["command"] == SESSION_END_COMMAND)));
    if !present {
        session_end.push(json!({ "hooks": [{ "type": "command", "command": SESSION_END_COMMAND }] }));
    }
    Ok(settings)
}

pub fn setup(claude_dir: &Path, replace: bool) -> Result<String, String> {
    let current = read(claude_dir)?;
    let merged = merge(current.clone(), replace)?;
    if merged == current {
        return Ok("Claude usage: already connected".into());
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
    Ok("Claude usage: connected — restart running Claude sessions to see usage".into())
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
    use serde_json::json;

    fn wired() -> Value {
        json!({ "statusLine": { "type": "command", "command": STATUS_COMMAND } })
    }

    #[test]
    fn state_reports_install_and_connection() {
        let root = tempfile::TempDir::new().unwrap();
        let dir = root.path().join(".claude");
        assert_eq!(state(&dir), State::NotInstalled);
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(state(&dir), State::NotConnected);
        std::fs::write(dir.join("settings.json"), json!({ "statusLine": { "command": "claude-hud" } }).to_string()).unwrap();
        assert_eq!(state(&dir), State::NotConnected);
        std::fs::write(dir.join("settings.json"), wired().to_string()).unwrap();
        assert_eq!(state(&dir), State::Connected);
    }

    #[test]
    fn merge_adds_entries_keeps_others_and_is_idempotent() {
        let existing = json!({ "model": "opus", "hooks": { "SessionEnd": [{ "hooks": [{ "type": "command", "command": "other" }] }], "Stop": [] } });
        let merged = merge(existing, false).unwrap();
        assert_eq!(merged["model"], "opus");
        assert_eq!(merged["statusLine"]["command"], STATUS_COMMAND);
        assert_eq!(merged["hooks"]["SessionEnd"].as_array().unwrap().len(), 2);
        assert!(merged["hooks"]["Stop"].is_array());
        assert_eq!(merge(merged.clone(), false).unwrap(), merged);
        assert_eq!(merge(json!({}), false).unwrap()["hooks"]["SessionEnd"][0]["hooks"][0]["command"], SESSION_END_COMMAND);
    }

    #[test]
    fn merge_refuses_another_status_line_unless_replacing() {
        let other = json!({ "statusLine": { "type": "command", "command": "claude-hud" } });
        assert!(merge(other.clone(), false).unwrap_err().contains("claude-hud"));
        assert_eq!(merge(other, true).unwrap()["statusLine"]["command"], STATUS_COMMAND);
        assert!(merge(json!([]), false).is_err());
        assert!(merge(json!({ "statusLine": { "type": "command", "command": ["x"] } }), false).is_err());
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
