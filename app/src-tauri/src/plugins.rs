use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CAPABILITIES: &[&str] = &["status", "notice", "insertText", "badge", "agentState", "card", "assistant", "terminals.read", "terminals.control", "terminals.destroy", "resume", "speech"];
const RESERVED_TOPIC_PREFIXES: [&str; 3] = ["agent.", "assistant.", "card."];
const RESERVED_IDS: &[&str] = &["plugins", "shortcuts", "reload", "send", "help", "completions", "complete", "commands"];
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const EXIT_POLL: Duration = Duration::from_millis(20);
const MAX_PENDING_MESSAGES: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    pub key: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    pub log: Vec<String>,
    #[serde(default)]
    pub startup: bool,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub commands: Vec<PluginCommand>,
    #[serde(default)]
    pub resume: Vec<String>,
    #[serde(skip)]
    pub settings: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

impl Manifest {
    pub fn has_capability(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }

    pub fn subscribes(&self, topic: &str) -> bool {
        self.events.iter().any(|e| e == topic)
            || topic
                .strip_prefix(self.id.as_str())
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|name| self.commands.iter().any(|c| c.name == name))
    }
}

pub struct Found {
    pub id: String,
    pub dir: PathBuf,
    pub bundled: bool,
    pub manifest: Result<Manifest, String>,
    pub enabled: bool,
}

impl Found {
    pub fn active(&self) -> Option<&Manifest> {
        self.manifest.as_ref().ok().filter(|_| self.enabled)
    }
}

pub struct Event {
    pub topic: String,
    pub terminal: u32,
    pub data: Box<serde_json::value::RawValue>,
}

#[derive(Debug, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub plugins: HashMap<String, PluginConfig>,
    #[serde(default, deserialize_with = "shortcut_values")]
    pub shortcuts: BTreeMap<String, String>,
    #[serde(default = "enabled_by_default", rename = "restoreSessions")]
    pub restore_sessions: bool,
}

fn enabled_by_default() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self { plugins: HashMap::new(), shortcuts: BTreeMap::new(), restore_sessions: enabled_by_default() }
    }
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

#[derive(Debug, Deserialize, Default)]
pub struct PluginConfig {
    #[serde(default)]
    enabled: bool,
    #[serde(flatten)]
    settings: serde_json::Map<String, serde_json::Value>,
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
    #[serde(default)]
    action: Option<String>,
}

fn valid_name(name: &str, extra: &[char]) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || extra.contains(&c))
}

fn valid_id(id: &str) -> bool {
    valid_name(id, &[])
}

pub enum Message {
    Event(Event),
    Command(Vec<String>),
}

pub fn parse_message(bytes: &[u8]) -> Option<Message> {
    let (head, body) = match bytes.iter().position(|&b| b == b'\n') {
        Some(newline) => (&bytes[..newline], &bytes[newline + 1..]),
        None => (bytes, &[][..]),
    };
    match std::str::from_utf8(head).ok()?.split_once('\t')? {
        ("event", rest) => {
            let (topic, terminal) = rest.split_once('\t')?;
            let data = serde_json::from_slice(body).ok()?;
            if RESERVED_TOPIC_PREFIXES.iter().any(|prefix| topic.starts_with(prefix)) {
                return None;
            }
            Some(Message::Event(Event { topic: topic.to_string(), terminal: terminal.parse().ok()?, data }))
        }
        ("command", rest) => Some(Message::Command(rest.split('\t').filter(|a| !a.is_empty()).map(String::from).collect())),
        _ => None,
    }
}

pub fn load_manifest(dir: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| e.to_string())?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| format!("invalid plugin.json: {e}"))?;
    let folder = dir.file_name().and_then(|f| f.to_str()).unwrap_or_default();
    if RESERVED_IDS.contains(&manifest.id.as_str()) {
        return Err(format!("id \"{}\" is reserved for a kterm command", manifest.id));
    }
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
    if let Some(bad) = manifest.commands.iter().find(|c| !valid_name(&c.name, &[])) {
        return Err(format!("invalid command name \"{}\"", bad.name));
    }
    if let Some(bad) = manifest.events.iter().find(|t| !valid_name(t, &['.'])) {
        return Err(format!("invalid event topic \"{bad}\""));
    }
    Ok(manifest)
}

fn read_config_text(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("{}".into()),
        result => result.map_err(|e| format!("config: {e}")),
    }
}

pub fn read_config_strict(path: &Path) -> Result<Config, String> {
    serde_json::from_str(&read_config_text(path)?).map_err(|e| format!("config: {e}"))
}

pub fn read_config(path: &Path) -> (Config, Option<String>) {
    match read_config_strict(path) {
        Ok(config) => (config, None),
        Err(e) => (Config::default(), Some(e)),
    }
}

pub fn set_enabled(path: &Path, ids: &[&str], enabled: bool) -> Result<(), String> {
    let mut config: serde_json::Value = serde_json::from_str(&read_config_text(path)?).map_err(|e| format!("config: {e}"))?;
    let invalid = || "config: expected objects for the config, \"plugins\" and the plugin".to_string();
    let plugins = config.as_object_mut().ok_or_else(invalid)?.entry("plugins").or_insert_with(|| serde_json::json!({})).as_object_mut().ok_or_else(invalid)?;
    for id in ids {
        let plugin = plugins.entry(*id).or_insert_with(|| serde_json::json!({}));
        plugin.as_object_mut().ok_or_else(invalid)?.insert("enabled".into(), enabled.into());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("config: {e}"))?;
    }
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let temp = target.with_extension("json.kterm-tmp");
    std::fs::write(&temp, text + "\n").map_err(|e| format!("config: {e}"))?;
    if let Ok(metadata) = std::fs::metadata(&target) {
        let _ = std::fs::set_permissions(&temp, metadata.permissions());
    }
    std::fs::rename(&temp, &target).map_err(|e| format!("config: {e}"))
}

pub fn discover(search: &[(PathBuf, bool)], config: &Config) -> (Vec<Found>, Vec<String>) {
    let mut ids: Vec<String> = search
        .iter()
        .filter_map(|(root, _)| std::fs::read_dir(root).ok())
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("plugin.json").exists())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    ids.extend(config.plugins.iter().filter(|(_, p)| p.enabled).map(|(id, _)| id.clone()));
    ids.sort();
    ids.dedup();
    let mut found = Vec::new();
    let mut errors = Vec::new();
    for id in ids {
        let enabled = config.plugins.get(&id).is_some_and(|p| p.enabled);
        if !valid_id(&id) {
            if enabled {
                errors.push(format!("{id}: invalid plugin id"));
            } else if let Some((root, bundled)) = search.iter().find(|(root, _)| root.join(&id).join("plugin.json").exists()) {
                found.push(Found { dir: root.join(&id), id, bundled: *bundled, manifest: Err("invalid plugin id".into()), enabled });
            }
            continue;
        }
        let Some((dir, bundled)) = search.iter().map(|(root, b)| (root.join(&id), *b)).find(|(d, _)| d.join("plugin.json").exists()) else {
            errors.push(format!("{id}: plugin not found"));
            continue;
        };
        let mut manifest = load_manifest(&dir);
        if let Ok(manifest) = &mut manifest {
            manifest.settings = config.plugins.get(&id).map(|p| p.settings.clone()).unwrap_or_default();
        }
        if let (true, Err(e)) = (enabled, &manifest) {
            errors.push(format!("{id}: {e}"));
        }
        found.push(Found { id, dir, bundled, manifest, enabled });
    }
    (found, errors)
}

pub fn required_capability(action: &str) -> Option<&'static str> {
    match action {
        "terminals.list" | "terminals.output" => Some("terminals.read"),
        "terminals.focus" | "terminals.open" | "terminals.send" | "terminals.interrupt" | "terminals.run" => Some("terminals.control"),
        "terminals.close" => Some("terminals.destroy"),
        _ => None,
    }
}

pub fn allowed(manifest: &Manifest, message: &serde_json::Value) -> bool {
    let Ok(FromPlugin { kind, action }) = FromPlugin::deserialize(message) else { return false };
    match kind.as_str() {
        "log" => false,
        "assistantMessage" => manifest.has_capability("assistant"),
        "speaking" => manifest.has_capability("speech"),
        "call" => action.as_deref().and_then(required_capability).is_some_and(|c| manifest.has_capability(c)),
        "resume" => resume_allowed(manifest, message),
        kind if CAPABILITIES.contains(&kind) => manifest.has_capability(kind),
        _ => true,
    }
}

fn resume_allowed(manifest: &Manifest, message: &serde_json::Value) -> bool {
    match &message["command"] {
        serde_json::Value::Null => manifest.has_capability("resume"),
        command => Vec::<String>::deserialize(command).is_ok_and(|command| message["cwd"].as_str().is_some_and(|cwd| valid_resume(manifest, Path::new(cwd), &command))),
    }
}

pub fn valid_resume(manifest: &Manifest, cwd: &Path, command: &[String]) -> bool {
    let plain = |program: &String| !program.is_empty() && program.chars().all(|c| c.is_ascii_alphanumeric() || "._/+-".contains(c));
    manifest.has_capability("resume")
        && cwd.is_absolute()
        && command.first().is_some_and(|program| plain(program) && manifest.resume.contains(program))
        && command.iter().all(|arg| !arg.chars().any(|c| c.is_ascii_control() || c == '\\'))
}

struct Running {
    child: Arc<Mutex<Child>>,
    input: SyncSender<String>,
    stopped: Arc<AtomicBool>,
}

fn exit_code(child: &Mutex<Child>) -> Option<i32> {
    child.lock().unwrap().try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1))
}

fn terminate(Running { child, input, stopped }: Running, deadline: Instant) {
    stopped.store(true, Ordering::SeqCst);
    drop(input);
    while Instant::now() < deadline && exit_code(&child).is_none() {
        std::thread::sleep(EXIT_POLL);
    }
    let mut child = child.lock().unwrap();
    let _ = child.kill();
    let _ = child.wait();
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
        self.start_and_send(manifest, dir, &ToPlugin::Command { name: command }, true, on_line, on_exit)
    }

    pub fn start(
        &self,
        manifest: &Manifest,
        dir: &Path,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> Result<(), String> {
        self.start_and_send(manifest, dir, &ToPlugin::Startup, false, on_line, on_exit)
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
        self.start_and_send(manifest, dir, &message, true, on_line, on_exit)
    }

    pub fn deliver_to_running(&self, id: &str, event: &Event) -> bool {
        self.send(id, &ToPlugin::Event { topic: &event.topic, terminal: event.terminal, data: &event.data })
    }

    fn start_and_send(
        &self,
        manifest: &Manifest,
        dir: &Path,
        message: &ToPlugin,
        to_running: bool,
        on_line: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(i32) + Send + 'static,
    ) -> Result<(), String> {
        let mut running = self.running.lock().unwrap();
        if running.get(&manifest.id).is_some_and(|p| exit_code(&p.child).is_some()) {
            running.remove(&manifest.id);
        }
        let spawned = !running.contains_key(&manifest.id);
        if spawned {
            running.insert(manifest.id.clone(), self.spawn(manifest, dir, on_line, on_exit)?);
        }
        let message = serde_json::to_string(message).map_err(|e| e.to_string())?;
        if let (true, Some(plugin)) = (spawned || to_running, running.get(&manifest.id)) {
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
        command.env("KTERM_PLUGIN_CONFIG", serde_json::to_string(&manifest.settings).map_err(|e| e.to_string())?);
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
        let stopped = Arc::new(AtomicBool::new(false));
        let (id, watched, running, stopping) = (manifest.id.clone(), child.clone(), self.running.clone(), stopped.clone());
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            while reader.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                if !stopping.load(Ordering::SeqCst) {
                    on_line(String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string());
                }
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
            if !replaced && !stopping.load(Ordering::SeqCst) {
                on_exit(code);
            }
        });
        Ok(Running { child, input, stopped })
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

    pub fn send(&self, id: &str, message: &impl Serialize) -> bool {
        let running = self.running.lock().unwrap();
        let Some(plugin) = running.get(id).filter(|p| exit_code(&p.child).is_none()) else { return false };
        serde_json::to_string(message).is_ok_and(|message| plugin.input.try_send(message).is_ok())
    }

    pub fn running_ids(&self) -> Vec<String> {
        let running = self.running.lock().unwrap();
        running.iter().filter(|(_, p)| exit_code(&p.child).is_none()).map(|(id, _)| id.clone()).collect()
    }

    pub fn stop(&self, id: &str) -> bool {
        let Some(plugin) = self.running.lock().unwrap().remove(id) else { return false };
        plugin.stopped.store(true, Ordering::SeqCst);
        std::thread::spawn(move || terminate(plugin, Instant::now() + SHUTDOWN_GRACE));
        true
    }

    pub fn shutdown(&self) {
        let plugins: Vec<Running> = self.running.lock().unwrap().drain().map(|(_, p)| p).collect();
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        for plugin in plugins {
            terminate(plugin, deadline);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::sync::atomic::{AtomicI32, Ordering};
    use tempfile::TempDir;

    fn json(line: &str) -> serde_json::Value {
        serde_json::from_str(line).unwrap()
    }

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
    fn discover_lists_disabled_and_personal_shadows_bundled() {
        let root = TempDir::new().unwrap();
        let (bundled, user) = (root.path().join("bundled"), root.path().join("user"));
        write_plugin(&bundled, "voice", &manifest_json("voice", "bundled-voice", &[]));
        write_plugin(&bundled, "demo", &manifest_json("demo", "demo", &[]));
        let user_voice = write_plugin(&user, "voice", &manifest_json("voice", "user-voice", &[]));
        let config = root.path().join("config.json");
        std::fs::write(&config, r#"{"plugins":{"voice":{"enabled":true},"gone":{"enabled":true}}}"#).unwrap();
        let (found, errors) = discover(&[(user, false), (bundled, true)], &read_config_strict(&config).unwrap());
        assert_eq!(errors, ["gone: plugin not found"]);
        let summary: Vec<_> = found.iter().map(|f| (f.id.as_str(), f.enabled, f.bundled)).collect();
        assert_eq!(summary, [("demo", false, true), ("voice", true, false)]);
        assert_eq!(found[1].dir, user_voice);
        assert_eq!(found[1].manifest.as_ref().unwrap().command, "user-voice");
    }

    #[test]
    fn disabled_invalid_manifest_is_not_reported() {
        let root = TempDir::new().unwrap();
        let bundled = root.path().join("bundled");
        write_plugin(&bundled, "broken", "{ not json");
        write_plugin(&bundled, "other", "{ not json");
        write_plugin(&bundled, "bad name", &manifest_json("bad name", "x", &[]));
        let config: Config = serde_json::from_str(r#"{"plugins":{"broken":{"enabled":true}}}"#).unwrap();
        let (found, errors) = discover(&[(bundled, true)], &config);
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|f| f.manifest.is_err()));
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("broken:"), "{errors:?}");
    }

    #[test]
    fn set_enabled_keeps_other_keys_and_refuses_invalid_json() {
        let root = TempDir::new().unwrap();
        let path = root.path().join("config.json");
        std::fs::write(&path, r#"{"shortcuts":{"newTerminal":"Mod+T"},"plugins":{"voice":{"enabled":true}}}"#).unwrap();
        set_enabled(&path, &["claude-usage", "extra"], true).unwrap();
        set_enabled(&path, &["voice"], false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.find("shortcuts") < text.find("plugins"));
        let config = read_config_strict(&path).unwrap();
        assert!(config.plugins["claude-usage"].enabled && config.plugins["extra"].enabled && !config.plugins["voice"].enabled);
        std::fs::write(&path, "{ broken").unwrap();
        assert!(set_enabled(&path, &["voice"], true).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
        let fresh = root.path().join("new.json");
        set_enabled(&fresh, &["voice"], true).unwrap();
        assert!(read_config_strict(&fresh).unwrap().plugins["voice"].enabled);
    }

    #[cfg(unix)]
    #[test]
    fn set_enabled_writes_through_a_symlinked_config() {
        let root = TempDir::new().unwrap();
        let (link, real) = (root.path().join("config.json"), root.path().join("dotfiles.json"));
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        set_enabled(&link, &["voice"], true).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(read_config_strict(&real).unwrap().plugins["voice"].enabled);
    }

    #[cfg(unix)]
    #[test]
    fn stop_kills_running_plugin() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "echo $$; exec sleep 30", &[]);
        let host = PluginHost::default();
        let (pid, code) = (Arc::new(Mutex::new(String::new())), Arc::new(AtomicI32::new(i32::MIN)));
        let (p, c) = (pid.clone(), code.clone());
        host.run(&m, &dir, "toggle", move |l| *p.lock().unwrap() = l, move |exit| c.store(exit, Ordering::SeqCst)).unwrap();
        assert!(wait_until(|| !pid.lock().unwrap().is_empty()));
        assert_eq!(host.running_ids(), std::slice::from_ref(&m.id));
        assert!(host.stop(&m.id));
        assert!(!host.stop(&m.id));
        let alive = || std::process::Command::new("kill").args(["-0", &pid.lock().unwrap()]).status().unwrap().success();
        assert!(wait_until(|| !alive()));
        assert!(host.running_ids().is_empty());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(code.load(Ordering::SeqCst), i32::MIN);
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
        std::fs::write(&path, r#"{"restoreSessions":false}"#).unwrap();
        assert!(!read_config(&path).0.restore_sessions);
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
        assert!(allowed(&m, &json(r#"{"type":"status","text":"x"}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"insertText","text":"rm -rf"}"#)));
        assert!(allowed(&m, &json(r#"{"type":"other"}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"notice","text":"x"}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"badge","terminal":1,"state":"done"}"#)));
        let noticing = write_plugin(root.path(), "noticing", &manifest_json("noticing", "noticing", &["notice"]));
        assert!(allowed(&load_manifest(&noticing).unwrap(), &json(r#"{"type":"notice","text":"x"}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"speaking","active":true}"#)));
        let speaking = write_plugin(root.path(), "speaking", &manifest_json("speaking", "speaking", &["speech"]));
        assert!(allowed(&load_manifest(&speaking).unwrap(), &json(r#"{"type":"speaking","active":true}"#)));
    }

    #[test]
    fn assistant_message_needs_the_assistant_capability() {
        let root = TempDir::new().unwrap();
        let plain = write_plugin(root.path(), "plain", &manifest_json("plain", "plain", &["status"]));
        let manager = write_plugin(root.path(), "manager", &manifest_json("manager", "manager", &["assistant"]));
        let line = json(r#"{"type":"assistantMessage","turn":"t1","text":"hi","done":false}"#);
        assert!(!allowed(&load_manifest(&plain).unwrap(), &line));
        assert!(allowed(&load_manifest(&manager).unwrap(), &line));
    }

    #[test]
    fn call_needs_the_capability_of_its_action() {
        let root = TempDir::new().unwrap();
        let dir = write_plugin(root.path(), "demo", &manifest_json("demo", "demo", &["terminals.read"]));
        let m = load_manifest(&dir).unwrap();
        assert!(allowed(&m, &json(r#"{"type":"call","id":1,"action":"terminals.list"}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"call","id":1,"action":"terminals.focus"}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"call","id":1,"action":"unknown"}"#)));
        let control = write_plugin(root.path(), "control", &manifest_json("control", "control", &["terminals.control"]));
        assert!(!allowed(&load_manifest(&control).unwrap(), &json(r#"{"type":"call","id":1,"action":"terminals.close"}"#)));
        let bare = write_plugin(root.path(), "bare", &manifest_json("bare", "bare", &[]));
        assert!(!allowed(&load_manifest(&bare).unwrap(), &json(r#"{"type":"call","id":1,"action":"terminals.list"}"#)));
    }

    #[test]
    fn resume_needs_capability_and_allowed_executable() {
        let root = TempDir::new().unwrap();
        let mut manifest: serde_json::Value = json(&manifest_json("claude", "claude", &["resume"]));
        manifest["resume"] = serde_json::json!(["claude"]);
        let resuming = write_plugin(root.path(), "claude", &manifest.to_string());
        let m = load_manifest(&resuming).unwrap();
        assert!(allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":["claude","--resume","x"]}"#)));
        assert!(allowed(&m, &json(r#"{"type":"resume","terminal":7,"command":null}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":["sh","-c","x"]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":[]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":[1]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":["claude",2]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":["claude","--resume","x\nrm -rf ~"]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":["claude","x\u007f"]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"/tmp","command":["claude","a\\'b"]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"cwd":"tmp","command":["claude"]}"#)));
        assert!(!allowed(&m, &json(r#"{"type":"resume","terminal":7,"command":["claude"]}"#)));
        let bare = write_plugin(root.path(), "bare", &manifest_json("bare", "bare", &[]));
        assert!(!allowed(&load_manifest(&bare).unwrap(), &json(r#"{"type":"resume","terminal":7,"command":null}"#)));
    }

    #[test]
    fn valid_resume_needs_plain_allowed_program_clean_args_and_absolute_cwd() {
        let mut manifest: Manifest = serde_json::from_value(serde_json::json!({ "id": "a", "name": "a", "command": "x", "capabilities": ["resume"], "resume": ["claude", "my agent"] })).unwrap();
        let command = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(valid_resume(&manifest, Path::new("/tmp"), &command(&["claude", "--resume", "it's x"])));
        assert!(!valid_resume(&manifest, Path::new("/tmp"), &command(&["my agent"])));
        assert!(!valid_resume(&manifest, Path::new("tmp"), &command(&["claude"])));
        assert!(!valid_resume(&manifest, Path::new("/tmp"), &command(&["claude", "a\\b"])));
        assert!(!valid_resume(&manifest, Path::new("/tmp"), &command(&["sh"])));
        manifest.capabilities.clear();
        assert!(!valid_resume(&manifest, Path::new("/tmp"), &command(&["claude"])));
    }

    #[test]
    fn reserved_topics_are_rejected_from_terminals() {
        assert!(parse_message(b"event\tagent.state\t3\n{}").is_none());
        assert!(parse_message(b"event\tcard.open\t3\n{}").is_none());
        assert!(parse_message(b"event\tclaude.stop\t3\n{}").is_some());
    }

    #[test]
    fn assistant_topics_are_reserved_from_terminals() {
        assert!(parse_message(b"event\tassistant.reply\t3\n{}").is_none());
        assert!(parse_message(b"event\tassistant.mode\t3\n{}").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn plugin_settings_reach_the_plugin() {
        let root = TempDir::new().unwrap();
        let (_, dir) = script_plugin(root.path(), "echo \"$KTERM_PLUGIN_CONFIG\"; cat > /dev/null", &[]);
        let config: Config = serde_json::from_str(r#"{"plugins":{"demo":{"enabled":true,"command":["a"]}}}"#).unwrap();
        let (found, _) = discover(&[(root.path().to_path_buf(), false)], &config);
        let manifest = found[0].manifest.as_ref().unwrap();
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.start(manifest, &dir, move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        assert!(wait_until(|| lines.lock().unwrap().first().map(String::as_str) == Some(r#"{"command":["a"]}"#)));
        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn send_reaches_a_running_plugin_only() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let message = serde_json::json!({"type":"result","id":1});
        assert!(!host.send(&m.id, &message));
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.start(&m, &dir, move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        assert!(host.send(&m.id, &message));
        assert!(wait_until(|| lines.lock().unwrap().iter().any(|l| l == r#"{"type":"result","id":1}"#)));
        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn running_only_delivery_never_starts_a_plugin() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let event = Event {
            topic: "assistant.reply".into(),
            terminal: 0,
            data: serde_json::value::to_raw_value(&serde_json::json!({"turn": 1})).unwrap(),
        };
        assert!(!host.deliver_to_running(&m.id, &event));
        assert!(host.running_ids().is_empty());
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        host.start(&m, &dir, move |l| sink.lock().unwrap().push(l), |_| {}).unwrap();
        assert!(host.deliver_to_running(&m.id, &event));
        assert!(wait_until(|| lines.lock().unwrap().iter().any(|l| l == r#"{"type":"event","topic":"assistant.reply","terminal":0,"data":{"turn":1}}"#)));
        host.shutdown();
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
        host.start(&m, &dir, |_| {}, |_| {}).unwrap();
        host.focus(true);
        assert!(wait_until(|| lines.lock().unwrap().len() == 2));
        assert_eq!(lines.lock().unwrap()[1], r#"{"type":"focus","focused":true}"#);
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

    fn event(bytes: &[u8]) -> Option<Event> {
        match parse_message(bytes)? {
            Message::Event(event) => Some(event),
            Message::Command(_) => None,
        }
    }

    #[test]
    fn manifest_commands_subscribe_and_reserved_ids_are_rejected() {
        let root = TempDir::new().unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&manifest_json("demo", "demo", &[])).unwrap();
        json["commands"] = serde_json::json!([{ "name": "setup", "description": "Connect" }]);
        json["events"] = serde_json::json!(["tool.stop"]);
        let dir = write_plugin(root.path(), "demo", &json.to_string());
        let m = load_manifest(&dir).unwrap();
        assert_eq!((m.commands[0].name.as_str(), m.commands[0].description.as_str()), ("setup", "Connect"));
        assert!(m.subscribes("demo.setup") && m.subscribes("tool.stop") && !m.subscribes("demo.other"));
        let reserved = write_plugin(root.path(), "plugins", &manifest_json("plugins", "x", &[]));
        assert!(load_manifest(&reserved).unwrap_err().contains("reserved"));
    }

    #[test]
    fn parse_message_reads_events_and_commands() {
        let parsed = event(b"event\ttool.statusline\t7\n{\"a\":1}").unwrap();
        assert_eq!((parsed.topic.as_str(), parsed.terminal), ("tool.statusline", 7));
        assert_eq!(parsed.data.get(), r#"{"a":1}"#);
        for bad in [&b"tool.statusline\t7\n{}"[..], b"event\ttool.statusline\tx\n{}", b"event\ttool.statusline\t7\nnot json", b"commandx\tplugins"] {
            assert!(parse_message(bad).is_none());
        }
        assert!(matches!(parse_message(b"command\tplugins\tenable\tvoice"), Some(Message::Command(args)) if args == ["plugins", "enable", "voice"]));
    }

    #[cfg(unix)]
    #[test]
    fn event_starts_plugin_and_delivers_it() {
        let root = TempDir::new().unwrap();
        let (m, dir) = script_plugin(root.path(), "while read l; do echo \"$l\"; done", &[]);
        let host = PluginHost::default();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let event = event(b"event\ttool.statusline\t7\n{\"a\":1}").unwrap();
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
