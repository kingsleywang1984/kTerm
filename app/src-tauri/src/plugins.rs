use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CAPABILITIES: &[&str] = &["status", "insertText"];
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    pub key: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Deserialize, Default)]
struct Config {
    #[serde(default)]
    plugins: HashMap<String, PluginConfig>,
}

#[derive(Deserialize, Default)]
struct PluginConfig {
    #[serde(default)]
    enabled: bool,
}

#[derive(Serialize)]
struct CommandMessage<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    name: &'a str,
}

#[derive(Serialize)]
struct FocusMessage {
    #[serde(rename = "type")]
    kind: &'static str,
    focused: bool,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn load_manifest(dir: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| e.to_string())?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| format!("invalid plugin.json: {e}"))?;
    let folder = dir.file_name().and_then(|f| f.to_str()).unwrap_or_default();
    if manifest.id != folder {
        return Err(format!("id \"{}\" does not match folder \"{folder}\"", manifest.id));
    }
    let command = Path::new(&manifest.command);
    if command.is_absolute() || command.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("command must stay inside the plugin folder".into());
    }
    if let Some(unknown) = manifest.capabilities.iter().find(|c| !CAPABILITIES.contains(&c.as_str())) {
        return Err(format!("unknown capability \"{unknown}\""));
    }
    Ok(manifest)
}

pub fn discover(bundled: &Path, user: &Path, config: &Path) -> (Vec<(Manifest, PathBuf)>, Vec<String>) {
    let mut errors = Vec::new();
    let config: Config = match std::fs::read_to_string(config) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            errors.push(format!("config: {e}"));
            Config::default()
        }),
        Err(_) => Config::default(),
    };
    let mut ids: Vec<&String> = config.plugins.iter().filter(|(_, p)| p.enabled).map(|(id, _)| id).collect();
    ids.sort();
    let mut found = Vec::new();
    for id in ids {
        if !valid_id(id) {
            errors.push(format!("{id}: invalid plugin id"));
            continue;
        }
        let Some(dir) = [user.join(id), bundled.join(id)].into_iter().find(|d| d.join("plugin.json").exists()) else {
            errors.push(format!("{id}: plugin not found"));
            continue;
        };
        match load_manifest(&dir) {
            Ok(manifest) => found.push((manifest, dir)),
            Err(e) => errors.push(format!("{id}: {e}")),
        }
    }
    (found, errors)
}

fn message_type(line: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    value.get("type")?.as_str().map(String::from)
}

pub fn allowed(manifest: &Manifest, line: &str) -> bool {
    match message_type(line).as_deref() {
        Some(kind @ ("status" | "insertText")) => manifest.capabilities.iter().any(|c| c == kind),
        Some(_) => true,
        None => false,
    }
}

struct Running {
    child: Child,
    stdin: ChildStdin,
}

#[derive(Default)]
pub struct PluginHost {
    running: Arc<Mutex<HashMap<String, Running>>>,
}

impl PluginHost {
    pub fn run(
        &self,
        manifest: &Manifest,
        dir: &Path,
        command: &str,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32, bool) + Send + 'static,
    ) -> Result<(), String> {
        let mut running = self.running.lock().unwrap();
        if !running.contains_key(&manifest.id) {
            running.insert(manifest.id.clone(), self.spawn(manifest, dir, on_line, on_exit)?);
        }
        let message = serde_json::to_string(&CommandMessage { kind: "command", name: command }).map_err(|e| e.to_string())?;
        if let Some(plugin) = running.get_mut(&manifest.id) {
            let _ = writeln!(plugin.stdin, "{message}");
        }
        Ok(())
    }

    fn spawn(
        &self,
        manifest: &Manifest,
        dir: &Path,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32, bool) + Send + 'static,
    ) -> Result<Running, String> {
        let mut child = Command::new(dir.join(&manifest.command))
            .args(&manifest.args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", manifest.id))?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let (id, pid, running) = (manifest.id.clone(), child.id(), self.running.clone());
        std::thread::spawn(move || {
            let mut sent_status = false;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                sent_status |= message_type(&line).as_deref() == Some("status");
                on_line(line);
            }
            let mut map = running.lock().unwrap();
            if map.get(&id).is_some_and(|p| p.child.id() == pid) {
                let mut plugin = map.remove(&id).unwrap();
                drop(map);
                let code = plugin.child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
                on_exit(code, sent_status);
            }
        });
        Ok(Running { child, stdin })
    }

    pub fn focus(&self, focused: bool) {
        let Ok(message) = serde_json::to_string(&FocusMessage { kind: "focus", focused }) else { return };
        for plugin in self.running.lock().unwrap().values_mut() {
            let _ = writeln!(plugin.stdin, "{message}");
        }
    }

    pub fn shutdown(&self) {
        let plugins: Vec<Running> = self.running.lock().unwrap().drain().map(|(_, p)| p).collect();
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        for Running { mut child, stdin } in plugins {
            drop(stdin);
            while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    fn wait_until(mut f: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn manifest_json(id: &str, command: &str, caps: &[&str]) -> String {
        serde_json::json!({
            "id": id,
            "name": format!("{id} plugin"),
            "command": command,
            "args": [],
            "shortcuts": [{ "key": "Shift+M", "command": "toggle" }],
            "capabilities": caps,
        })
        .to_string()
    }

    fn write_plugin(root: &Path, folder: &str, manifest: &str) -> PathBuf {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.json"), manifest).unwrap();
        dir
    }

    fn script_plugin(root: &Path, script: &str, caps: &[&str]) -> (Manifest, PathBuf) {
        let dir = write_plugin(root, "demo", &manifest_json("demo", "run.sh", caps));
        let path = dir.join("run.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        (load_manifest(&dir).unwrap(), dir)
    }

    #[test]
    fn manifest_loads_valid() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "demo", &manifest_json("demo", "bin/demo", &["status", "insertText"]));
        let m = load_manifest(&dir).unwrap();
        assert_eq!(m.id, "demo");
        assert_eq!(m.command, "bin/demo");
        assert_eq!(m.shortcuts[0].key, "Shift+M");
        assert_eq!(m.capabilities, ["status", "insertText"]);
    }

    #[test]
    fn manifest_rejects_parent_dir_command() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "demo", &manifest_json("demo", "../evil", &[]));
        assert!(load_manifest(&dir).is_err());
        let dir = write_plugin(root.path(), "abs", &manifest_json("abs", "/bin/sh", &[]));
        assert!(load_manifest(&dir).is_err());
    }

    #[test]
    fn manifest_rejects_unknown_capability() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "demo", &manifest_json("demo", "demo", &["readOutput"]));
        assert!(load_manifest(&dir).is_err());
    }

    #[test]
    fn manifest_rejects_id_folder_mismatch() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "a", &manifest_json("b", "demo", &[]));
        assert!(load_manifest(&dir).is_err());
    }

    #[test]
    fn discover_uses_config_and_user_override() {
        let root = TempDir::new().unwrap();
        let (bundled, user) = (root.path().join("bundled"), root.path().join("user"));
        write_plugin(&bundled, "voice", &manifest_json("voice", "bundled-voice", &[]));
        write_plugin(&bundled, "demo", &manifest_json("demo", "demo", &[]));
        let user_voice = write_plugin(&user, "voice", &manifest_json("voice", "user-voice", &[]));
        let config = root.path().join("config.json");
        std::fs::write(&config, r#"{"plugins":{"voice":{"enabled":true},"demo":{"enabled":false}}}"#).unwrap();
        let (found, errors) = discover(&bundled, &user, &config);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0.command, "user-voice");
        assert_eq!(found[0].1, user_voice);
    }

    #[test]
    fn discover_reports_broken_manifest() {
        let root = TempDir::new().unwrap();
        let (bundled, user) = (root.path().join("bundled"), root.path().join("user"));
        write_plugin(&bundled, "broken", "{ not json");
        let config = root.path().join("config.json");
        std::fs::write(&config, r#"{"plugins":{"broken":{"enabled":true}}}"#).unwrap();
        let (found, errors) = discover(&bundled, &user, &config);
        assert!(found.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("broken"), "{errors:?}");
    }

    #[test]
    fn undeclared_capability_is_dropped() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "demo", &manifest_json("demo", "demo", &["status"]));
        let m = load_manifest(&dir).unwrap();
        assert!(allowed(&m, r#"{"type":"status","text":"x"}"#));
        assert!(!allowed(&m, r#"{"type":"insertText","text":"rm -rf"}"#));
        assert!(allowed(&m, r#"{"type":"other"}"#));
    }

    #[test]
    fn run_starts_once_and_forwards_commands() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        for _ in 0..2 {
            let sink = lines.clone();
            host.run(&m, &dir, "toggle", move |l| sink.lock().unwrap().push(l), |_, _| {}).unwrap();
        }
        assert!(wait_until(|| lines.lock().unwrap().len() == 2));
        assert_eq!(lines.lock().unwrap()[0], r#"{"type":"command","name":"toggle"}"#);
        host.shutdown();
    }

    #[test]
    fn focus_reaches_running_plugins() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.run(&m, &dir, "toggle", move |l| sink.lock().unwrap().push(l), |_, _| {}).unwrap();
        host.focus(false);
        assert!(wait_until(|| lines.lock().unwrap().iter().any(|l| l == r#"{"type":"focus","focused":false}"#)));
        host.shutdown();
    }

    #[test]
    fn exit_reports_code_and_status() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), r#"echo '{"type":"status","text":"x"}'; exit 3"#, &["status"]);
        let host = PluginHost::default();
        let (code, sent) = (Arc::new(AtomicI32::new(-1)), Arc::new(AtomicBool::new(false)));
        let (c, s) = (code.clone(), sent.clone());
        host.run(&m, &dir, "toggle", |_| {}, move |exit, status| {
            c.store(exit, Ordering::SeqCst);
            s.store(status, Ordering::SeqCst);
        })
        .unwrap();
        assert!(wait_until(|| code.load(Ordering::SeqCst) == 3));
        assert!(sent.load(Ordering::SeqCst));
    }
}
