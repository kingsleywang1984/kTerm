use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CAPABILITIES: &[&str] = &["status", "notice", "insertText"];
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const EXIT_POLL: Duration = Duration::from_millis(20);
const MAX_PENDING_MESSAGES: usize = 64;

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
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub startup: bool,
    #[serde(default)]
    pub label: Option<String>,
}

pub struct Event {
    pub topic: String,
    pub terminal: u32,
    pub data: Box<serde_json::value::RawValue>,
}

#[derive(Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    plugins: HashMap<String, PluginConfig>,
    #[serde(default, deserialize_with = "shortcut_values")]
    pub shortcuts: BTreeMap<String, String>,
}

fn shortcut_values<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error> {
    let raw = Option::<BTreeMap<String, serde_json::Value>>::deserialize(deserializer)?;
    Ok(raw
        .unwrap_or_default()
        .into_iter()
        .map(|(id, value)| match value {
            serde_json::Value::String(key) => (id, key),
            other => (id, other.to_string()),
        })
        .collect())
}

#[derive(Deserialize, Default)]
struct PluginConfig {
    #[serde(default)]
    enabled: bool,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ToPlugin<'a> {
    Command { name: &'a str },
    Focus { focused: bool },
    Event { topic: &'a str, terminal: u32, data: &'a serde_json::value::RawValue },
    TerminalClosed { terminal: u32 },
    Startup,
}

#[derive(Deserialize)]
struct FromPlugin {
    #[serde(rename = "type")]
    kind: String,
}

fn valid_name(name: &str, extra: &[char]) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || extra.contains(&c))
}

fn valid_id(id: &str) -> bool {
    valid_name(id, &[])
}

pub fn parse_event(bytes: &[u8]) -> Option<Event> {
    let newline = bytes.iter().position(|&b| b == b'\n')?;
    let header = std::str::from_utf8(&bytes[..newline]).ok()?;
    let (topic, terminal) = header.split_once('\t')?;
    let data = serde_json::from_slice(&bytes[newline + 1..]).ok()?;
    Some(Event { topic: topic.to_string(), terminal: terminal.parse().ok()?, data })
}

pub fn load_manifest(dir: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| e.to_string())?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| format!("invalid plugin.json: {e}"))?;
    let folder = dir.file_name().and_then(|f| f.to_str()).unwrap_or_default();
    if manifest.id != folder {
        return Err(format!("id \"{}\" does not match folder \"{folder}\"", manifest.id));
    }
    let components: Vec<_> = Path::new(&manifest.command).components().collect();
    let inside = components.iter().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !inside || !components.iter().any(|c| matches!(c, Component::Normal(_))) {
        return Err("command must stay inside the plugin folder".into());
    }
    if let Some(unknown) = manifest.capabilities.iter().find(|c| !CAPABILITIES.contains(&c.as_str())) {
        return Err(format!("unknown capability \"{unknown}\""));
    }
    if let Some(bad) = manifest.events.iter().find(|t| !valid_name(t, &['.'])) {
        return Err(format!("invalid event topic \"{bad}\""));
    }
    Ok(manifest)
}

pub fn read_config(path: &Path) -> (Config, Option<String>) {
    let Ok(text) = std::fs::read_to_string(path) else { return (Config::default(), None) };
    match serde_json::from_str(&text) {
        Ok(config) => (config, None),
        Err(e) => (Config::default(), Some(format!("config: {e}"))),
    }
}

pub fn discover(search: &[PathBuf], config: &Config) -> (Vec<(Manifest, PathBuf)>, Vec<String>) {
    let mut errors = Vec::new();
    let mut ids: Vec<&String> = config.plugins.iter().filter(|(_, p)| p.enabled).map(|(id, _)| id).collect();
    ids.sort();
    let mut found = Vec::new();
    for id in ids {
        if !valid_id(id) {
            errors.push(format!("{id}: invalid plugin id"));
            continue;
        }
        let Some(dir) = search.iter().map(|root| root.join(id)).find(|d| d.join("plugin.json").exists()) else {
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

pub fn allowed(manifest: &Manifest, line: &str) -> bool {
    match serde_json::from_str::<FromPlugin>(line) {
        Ok(FromPlugin { kind }) if CAPABILITIES.contains(&kind.as_str()) => manifest.capabilities.contains(&kind),
        Ok(_) => true,
        Err(_) => false,
    }
}

struct Running {
    child: Arc<Mutex<Child>>,
    input: SyncSender<String>,
}

fn exit_code(child: &Mutex<Child>) -> Option<i32> {
    child.lock().unwrap().try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1))
}

fn write_loop(mut stdin: ChildStdin, messages: mpsc::Receiver<String>) {
    for message in messages {
        if writeln!(stdin, "{message}").is_err() {
            break;
        }
    }
}

#[derive(Default)]
pub struct PluginHost {
    running: Arc<Mutex<HashMap<String, Running>>>,
    data_dir: Option<PathBuf>,
}

impl PluginHost {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self { running: Arc::default(), data_dir }
    }

    pub fn run(
        &self,
        manifest: &Manifest,
        dir: &Path,
        command: &str,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> Result<(), String> {
        self.start_and_send(manifest, dir, &ToPlugin::Command { name: command }, on_line, on_exit)
    }

    pub fn start(
        &self,
        manifest: &Manifest,
        dir: &Path,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> Result<(), String> {
        self.start_and_send(manifest, dir, &ToPlugin::Startup, on_line, on_exit)
    }

    pub fn deliver(
        &self,
        manifest: &Manifest,
        dir: &Path,
        event: &Event,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> Result<(), String> {
        let message = ToPlugin::Event { topic: &event.topic, terminal: event.terminal, data: &event.data };
        self.start_and_send(manifest, dir, &message, on_line, on_exit)
    }

    fn start_and_send(
        &self,
        manifest: &Manifest,
        dir: &Path,
        message: &ToPlugin,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> Result<(), String> {
        let mut running = self.running.lock().unwrap();
        if running.get(&manifest.id).is_some_and(|p| exit_code(&p.child).is_some()) {
            running.remove(&manifest.id);
        }
        if !running.contains_key(&manifest.id) {
            running.insert(manifest.id.clone(), self.spawn(manifest, dir, on_line, on_exit)?);
        }
        let message = serde_json::to_string(message).map_err(|e| e.to_string())?;
        if let Some(plugin) = running.get(&manifest.id) {
            let _ = plugin.input.try_send(message);
        }
        Ok(())
    }

    fn spawn(
        &self,
        manifest: &Manifest,
        dir: &Path,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> Result<Running, String> {
        let mut command = Command::new(crate::platform::executable(dir, &manifest.command));
        if let Some(data_dir) = &self.data_dir {
            command.env("KTERM_DATA_DIR", data_dir);
        }
        let mut child = command
            .args(&manifest.args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{}: {e}", manifest.id))?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let (input, messages) = mpsc::sync_channel(MAX_PENDING_MESSAGES);
        std::thread::spawn(move || write_loop(stdin, messages));
        let child = Arc::new(Mutex::new(child));
        let (id, watched, running) = (manifest.id.clone(), child.clone(), self.running.clone());
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            while reader.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                on_line(String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string());
                buf.clear();
            }
            let code = loop {
                if let Some(code) = exit_code(&watched) {
                    break code;
                }
                std::thread::sleep(EXIT_POLL);
            };
            let mut map = running.lock().unwrap();
            let replaced = map.get(&id).is_some_and(|p| !Arc::ptr_eq(&p.child, &watched));
            if !replaced {
                map.remove(&id);
            }
            drop(map);
            if !replaced {
                on_exit(code);
            }
        });
        Ok(Running { child, input })
    }

    pub fn focus(&self, focused: bool) {
        self.broadcast(&ToPlugin::Focus { focused });
    }

    pub fn terminal_closed(&self, terminal: u32) {
        self.broadcast(&ToPlugin::TerminalClosed { terminal });
    }

    fn broadcast(&self, message: &ToPlugin) {
        let Ok(message) = serde_json::to_string(message) else { return };
        for plugin in self.running.lock().unwrap().values() {
            let _ = plugin.input.try_send(message.clone());
        }
    }

    pub fn shutdown(&self) {
        let plugins: Vec<Running> = self.running.lock().unwrap().drain().map(|(_, p)| p).collect();
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        for Running { child, input } in plugins {
            drop(input);
            while Instant::now() < deadline && exit_code(&child).is_none() {
                std::thread::sleep(EXIT_POLL);
            }
            let mut child = child.lock().unwrap();
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::sync::atomic::{AtomicI32, Ordering};
    use tempfile::TempDir;

    #[cfg(unix)]
    fn wait_until(mut f: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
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
            "shortcuts": [{ "key": "Mod+Shift+M", "command": "toggle" }],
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

    #[cfg(unix)]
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
        assert_eq!(m.shortcuts[0].key, "Mod+Shift+M");
        assert_eq!(m.capabilities, ["status", "insertText"]);
    }

    #[test]
    fn manifest_rejects_parent_dir_command() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "demo", &manifest_json("demo", "../evil", &[]));
        assert!(load_manifest(&dir).is_err());
        let dir = write_plugin(root.path(), "abs", &manifest_json("abs", "/bin/sh", &[]));
        assert!(load_manifest(&dir).is_err());
        let dir = write_plugin(root.path(), "colon", &manifest_json("colon", "bin/run:v2", &[]));
        assert!(load_manifest(&dir).is_ok());
        for (id, command) in [("empty", ""), ("dot", ".")] {
            let dir = write_plugin(root.path(), id, &manifest_json(id, command, &[]));
            assert!(load_manifest(&dir).is_err());
        }
        #[cfg(windows)]
        for (id, command) in [("rooted", "\\Windows\\cmd.exe"), ("drive", "C:/Windows/cmd.exe")] {
            let dir = write_plugin(root.path(), id, &manifest_json(id, command, &[]));
            assert!(load_manifest(&dir).is_err());
        }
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
        let (config, error) = read_config(&config);
        assert!(error.is_none());
        let (found, errors) = discover(&[user, bundled], &config);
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
        let (found, errors) = discover(&[user, bundled], &read_config(&config).0);
        assert!(found.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("broken"), "{errors:?}");
    }

    #[test]
    fn config_reads_shortcut_overrides() {
        let root = TempDir::new().unwrap();
        let path = root.path().join("config.json");
        std::fs::write(&path, r#"{"shortcuts":{"newTerminal":"Mod+Shift+N","voice.toggle":""}}"#).unwrap();
        let (config, error) = read_config(&path);
        assert!(error.is_none());
        assert_eq!(config.shortcuts.get("newTerminal").map(String::as_str), Some("Mod+Shift+N"));
        assert_eq!(config.shortcuts.get("voice.toggle").map(String::as_str), Some(""));
    }

    #[test]
    fn bad_shortcut_value_keeps_plugin_config() {
        let root = TempDir::new().unwrap();
        let path = root.path().join("config.json");
        std::fs::write(&path, r#"{"plugins":{"voice":{"enabled":true}},"shortcuts":{"closeTerminal":null}}"#).unwrap();
        let (config, error) = read_config(&path);
        assert!(error.is_none());
        assert!(config.plugins["voice"].enabled);
        assert_eq!(config.shortcuts.get("closeTerminal").map(String::as_str), Some("null"));
        std::fs::write(&path, r#"{"plugins":{"voice":{"enabled":true}},"shortcuts":null}"#).unwrap();
        let (config, error) = read_config(&path);
        assert!(error.is_none() && config.plugins["voice"].enabled && config.shortcuts.is_empty());
    }

    #[test]
    fn invalid_config_is_reported_and_ignored() {
        let root = TempDir::new().unwrap();
        let path = root.path().join("config.json");
        std::fs::write(&path, "{ nope").unwrap();
        let (config, error) = read_config(&path);
        assert!(error.is_some_and(|e| e.starts_with("config:")));
        assert!(config.shortcuts.is_empty() && config.plugins.is_empty());
        assert!(read_config(&root.path().join("missing.json")).1.is_none());
    }

    #[test]
    fn undeclared_capability_is_dropped() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "demo", &manifest_json("demo", "demo", &["status"]));
        let m = load_manifest(&dir).unwrap();
        assert!(allowed(&m, r#"{"type":"status","text":"x"}"#));
        assert!(!allowed(&m, r#"{"type":"insertText","text":"rm -rf"}"#));
        assert!(allowed(&m, r#"{"type":"other"}"#));
        assert!(!allowed(&m, r#"{"type":"notice","text":"x"}"#));
        let noticing = write_plugin(root.path(), "noticing", &manifest_json("noticing", "noticing", &["notice"]));
        assert!(allowed(&load_manifest(&noticing).unwrap(), r#"{"type":"notice","text":"x"}"#));
    }

    #[cfg(unix)]
    #[test]
    fn startup_plugins_receive_startup_message() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.start(&m, &dir, move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        assert!(wait_until(|| lines.lock().unwrap().first().map(String::as_str) == Some(r#"{"type":"startup"}"#)));
        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn run_starts_once_and_forwards_commands() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        for _ in 0..2 {
            let sink = lines.clone();
            host.run(&m, &dir, "toggle", move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        }
        assert!(wait_until(|| lines.lock().unwrap().len() == 2));
        assert_eq!(lines.lock().unwrap()[0], r#"{"type":"command","name":"toggle"}"#);
        host.shutdown();
    }

    #[test]
    fn manifest_events_parse_and_bad_topics_are_rejected() {
        let root = TempDir::new().unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&manifest_json("demo", "demo", &["status"])).unwrap();
        json["events"] = serde_json::json!(["tool.statusline", "tool.session-end_2"]);
        let dir = write_plugin(root.path(), "demo", &json.to_string());
        assert_eq!(load_manifest(&dir).unwrap().events, ["tool.statusline", "tool.session-end_2"]);
        json["events"] = serde_json::json!(["bad topic"]);
        std::fs::write(dir.join("plugin.json"), json.to_string()).unwrap();
        assert!(load_manifest(&dir).unwrap_err().contains("invalid event topic"));
    }

    #[test]
    fn parse_event_reads_header_and_json() {
        let event = parse_event(b"tool.statusline\t7\n{\"a\":1}").unwrap();
        assert_eq!((event.topic.as_str(), event.terminal), ("tool.statusline", 7));
        assert_eq!(event.data.get(), r#"{"a":1}"#);
        assert!(parse_event(b"tool.statusline\n{}").is_none());
        assert!(parse_event(b"tool.statusline\tx\n{}").is_none());
        assert!(parse_event(b"tool.statusline\t7\nnot json").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn event_starts_plugin_and_delivers_it() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let event = parse_event(b"tool.statusline\t7\n{\"a\":1}").unwrap();
        let sink = lines.clone();
        host.deliver(&m, &dir, &event, move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        assert!(wait_until(|| !lines.lock().unwrap().is_empty()));
        assert_eq!(lines.lock().unwrap()[0], r#"{"type":"event","topic":"tool.statusline","terminal":7,"data":{"a":1}}"#);
        host.terminal_closed(7);
        assert!(wait_until(|| lines.lock().unwrap().iter().any(|l| l == r#"{"type":"terminalClosed","terminal":7}"#)));
        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn focus_reaches_running_plugins() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.run(&m, &dir, "toggle", move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        host.focus(false);
        assert!(wait_until(|| lines.lock().unwrap().iter().any(|l| l == r#"{"type":"focus","focused":false}"#)));
        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn plugin_not_reading_stdin_does_not_block() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "sleep 5", &[]);
        let host = PluginHost::default();
        host.run(&m, &dir, "toggle", |_| {}, |_| {}).unwrap();
        let start = Instant::now();
        for _ in 0..5000 {
            host.focus(false);
        }
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
        host.shutdown();
    }

    #[cfg(unix)]
    fn count_processes(marker: &str) -> usize {
        let out = std::process::Command::new("pgrep").args(["-f", marker]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).lines().count()
    }

    #[cfg(unix)]
    #[test]
    fn plugin_that_closes_stdout_is_still_tracked() {
        let root = TempDir::new().unwrap();
        let marker = root.path().to_string_lossy().into_owned();
        let (m, dir) = script_plugin(root.path(), "exec >&-\nsleep 30", &[]);
        let host = PluginHost::default();
        host.run(&m, &dir, "toggle", |_| {}, |_| {}).unwrap();
        assert!(wait_until(|| count_processes(&marker) == 1));
        std::thread::sleep(Duration::from_millis(200));
        host.run(&m, &dir, "toggle", |_| {}, |_| {}).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(count_processes(&marker), 1);
        host.shutdown();
        assert!(wait_until(|| count_processes(&marker) == 0));
    }


    #[cfg(unix)]
    #[test]
    fn non_utf8_output_does_not_stop_reading() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), r#"printf '\377\n'; echo '{"type":"status","text":"ok"}'; sleep 5"#, &["status"]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.run(&m, &dir, "toggle", move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        assert!(wait_until(|| lines.lock().unwrap().iter().any(|l| l.contains("\"ok\""))));
        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn plugin_receives_data_dir() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), r#"echo "$KTERM_DATA_DIR"; sleep 5"#, &[]);
        let host = PluginHost::new(Some(PathBuf::from("/data/kterm")));
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.run(&m, &dir, "toggle", move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        assert!(wait_until(|| lines.lock().unwrap().first().map(String::as_str) == Some("/data/kterm")));
        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn exit_reports_code() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), r#"echo '{"type":"status","text":"x"}'; exit 3"#, &["status"]);
        let host = PluginHost::default();
        let code = Arc::new(AtomicI32::new(-1));
        let c = code.clone();
        host.run(&m, &dir, "toggle", |_| {}, move |exit| c.store(exit, Ordering::SeqCst)).unwrap();
        assert!(wait_until(|| code.load(Ordering::SeqCst) == 3));
    }
}
