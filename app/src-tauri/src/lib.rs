mod diff;
mod event_log;
mod platform;
mod plugins;
mod session;
mod shortcuts;
mod git;
mod pty;

use portable_pty::CommandBuilder;
use diff::DiffTarget;
use event_log::EventLog;
use pty::PtyManager;
use plugins::PluginHost;
use session::{SavedSession, SessionStore};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockReadGuard};
use tauri::Manager;
use tauri::ipc::{Channel, InvokeResponseBody};
use serde::Serialize;
use tauri::menu::{Menu, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, State};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TabLocation {
    cwd: String,
    repo_root: Option<String>,
    branch: Option<String>,
}

fn shell_command(lang: Option<OsString>, env: &[(&str, OsString)]) -> CommandBuilder {
    let mut cmd = CommandBuilder::new(platform::default_shell());
    cmd.args(platform::SHELL_ARGS);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "kTerm");
    cmd.env("LANG", lang.unwrap_or_else(|| "en_US.UTF-8".into()));
    for (key, value) in env {
        cmd.env(key, value);
    }
    if let Some(home) = std::env::home_dir() {
        cmd.cwd(home);
    }
    cmd
}

#[tauri::command]
fn pty_spawn(
    id: u32,
    cols: u16,
    rows: u16,
    cwd: Option<String>,
    on_data: Channel<InvokeResponseBody>,
    app: AppHandle,
    ptys: State<PtyManager>,
    events: State<EventChannel>,
) -> Result<(), String> {
    let mut env = vec![("KTERM_TERMINAL_ID", OsString::from(id.to_string()))];
    env.extend(events.env.iter().cloned());
    let mut cmd = shell_command(std::env::var_os("LANG"), &env);
    if let Some(dir) = cwd.map(PathBuf::from).filter(|d| d.is_absolute() && d.is_dir()) {
        cmd.cwd(dir);
    }
    ptys.spawn(
        id,
        cmd,
        cols,
        rows,
        move |bytes| {
            let _ = on_data.send(InvokeResponseBody::Raw(bytes));
        },
        move || {
            app.state::<PluginHost>().terminal_closed(id);
            let _ = app.emit("pty-exit", id);
        },
    )
}

#[tauri::command]
fn pty_write(id: u32, data: String, ptys: State<PtyManager>) -> Result<(), String> {
    ptys.write(id, data.as_bytes())
}

#[tauri::command]
fn pty_resize(id: u32, cols: u16, rows: u16, ptys: State<PtyManager>) -> Result<(), String> {
    ptys.resize(id, cols, rows)
}

#[tauri::command]
async fn pty_kill(id: u32, ptys: State<'_, PtyManager>) -> Result<(), String> {
    ptys.kill(id);
    Ok(())
}

#[tauri::command]
async fn pty_kill_all(ptys: State<'_, PtyManager>) -> Result<(), String> {
    ptys.kill_all();
    Ok(())
}

#[tauri::command]
fn pty_ack(id: u32, bytes: usize, ptys: State<PtyManager>) {
    ptys.ack(id, bytes);
}

#[tauri::command]
async fn tab_location(id: u32, with_git: bool, ptys: State<'_, PtyManager>, repos: State<'_, git::Repos>) -> Result<Option<TabLocation>, String> {
    repos.record(ptys.process_cwds(id));
    let Some(cwd) = ptys.foreground_cwd(id) else { return Ok(None) };
    let repo = with_git.then(|| git::repo_info(&cwd)).flatten();
    Ok(Some(TabLocation {
        cwd: cwd.to_string_lossy().into_owned(),
        repo_root: repo.as_ref().map(|r| r.root.to_string_lossy().into_owned()),
        branch: repo.and_then(|r| r.branch),
    }))
}

#[tauri::command]
async fn pin_status(target: DiffTarget) -> Result<Option<diff::PinStatus>, String> {
    diff::pin_status(&target)
}

#[tauri::command]
async fn diff_summary(target: DiffTarget) -> Result<Vec<diff::FileChange>, String> {
    diff::summary(&target)
}

#[tauri::command]
async fn diff_versions(target: DiffTarget, path: String, old_path: Option<String>) -> Result<diff::Versions, String> {
    diff::versions(&target, &path, old_path.as_deref())
}

#[tauri::command]
async fn git_targets(root: String) -> Result<Vec<git::GitTarget>, String> {
    git::list_targets(std::path::Path::new(&root))
}

#[tauri::command]
async fn known_repos(repos: State<'_, git::Repos>) -> Result<Vec<git::Repo>, String> {
    Ok(repos.known())
}

#[tauri::command]
async fn changed_worktrees(repo_id: String, repos: State<'_, git::Repos>) -> Result<Vec<diff::ChangedWorktree>, String> {
    let Some(repo) = repos.get(Path::new(&repo_id)) else { return Ok(Vec::new()) };
    tauri::async_runtime::spawn_blocking(move || diff::changed_worktrees(&repo)).await.map_err(|e| e.to_string())
}

struct Snapshot {
    found: Vec<plugins::Found>,
    errors: Vec<String>,
    shortcuts: shortcuts::Resolved,
    assistant: Option<String>,
}

impl Snapshot {
    fn load(search: &[(PathBuf, bool)], config: &plugins::Config) -> Self {
        let (found, mut errors) = plugins::discover(search, config);
        errors.extend(requirement_errors(&found));
        let (assistant, assistant_errors) = assistant_holder(&found);
        errors.extend(assistant_errors);
        let active: Vec<&plugins::Manifest> = found.iter().filter_map(plugins::Found::active).collect();
        let shortcuts = shortcuts::resolve(shortcuts::Platform::current(), &active, &config.shortcuts);
        Self { found, errors, shortcuts, assistant }
    }

    fn active(&self) -> Vec<(plugins::Manifest, PathBuf)> {
        self.found.iter().filter_map(|f| f.active().map(|m| (m.clone(), f.dir.clone()))).collect()
    }
}

struct Kterm {
    snapshot: RwLock<Snapshot>,
    search: Vec<(PathBuf, bool)>,
    config_path: Option<PathBuf>,
    restore_sessions: bool,
}

impl Kterm {
    fn new(home: Option<PathBuf>, resources: Option<PathBuf>) -> Self {
        let search: Vec<(PathBuf, bool)> = [
            home.as_deref().map(|h| (platform::data_dir(h).join("plugins"), false)),
            resources.as_deref().map(|r| (r.join("plugins"), true)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let config_path = home.as_deref().map(|h| platform::config_dir(h).join("config.json"));
        let (config, error) = config_path.as_deref().map(plugins::read_config).unwrap_or_default();
        let mut snapshot = Snapshot::load(&search, &config);
        snapshot.errors.splice(0..0, error);
        if home.is_none() || resources.is_none() {
            snapshot.errors.insert(0, "plugins: cannot locate home or app resources".into());
        }
        Self { snapshot: RwLock::new(snapshot), search, config_path, restore_sessions: config.restore_sessions }
    }

    fn snapshot(&self) -> RwLockReadGuard<'_, Snapshot> {
        self.snapshot.read().unwrap_or_else(PoisonError::into_inner)
    }
}

fn reload(app: &AppHandle) -> Result<(Vec<String>, Vec<String>), String> {
    let kterm = app.state::<Kterm>();
    let path = kterm.config_path.as_deref().ok_or("cannot locate the config file")?;
    let fresh = Snapshot::load(&kterm.search, &plugins::read_config_strict(path)?);
    let host = app.state::<PluginHost>();
    let mut current = kterm.snapshot.write().unwrap_or_else(PoisonError::into_inner);
    let new = fresh.active();
    let old = current.active();
    let stopped: Vec<String> = old.into_iter().filter(|plugin| !new.contains(plugin)).map(|(m, _)| m.id).filter(|id| host.stop(id)).collect();
    let all: Vec<String> = fresh.errors.iter().chain(&fresh.shortcuts.notices).cloned().collect();
    let shown: Vec<String> = current.errors.iter().chain(&current.shortcuts.notices).cloned().collect();
    *current = fresh;
    drop(current);
    for id in stopped {
        let _ = app.emit("plugin-exit", PluginExit { id, code: 0 });
    }
    let fresh_notices: Vec<String> = all.iter().filter(|n| !shown.contains(n)).cloned().collect();
    let _ = app.emit("config-changed", &fresh_notices);
    Ok((all, fresh_notices))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupConfig {
    plugins: Vec<plugins::Manifest>,
    errors: Vec<String>,
    shortcuts: shortcuts::Resolved,
    config_path: String,
    cli: bool,
    permissions: BTreeMap<String, BTreeMap<&'static str, &'static str>>,
    assistant: Option<String>,
    voice: Option<VoiceSettings>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceSettings {
    name: String,
    aliases: Vec<String>,
    end_phrases: Vec<String>,
    confirm_phrases: Vec<String>,
    cancel_phrases: Vec<String>,
    idle_seconds: u64,
}

fn voice_settings(settings: &serde_json::Map<String, serde_json::Value>) -> VoiceSettings {
    let field = |key: &str| settings.get("voice").and_then(|v| v.get(key));
    let str_or = |key: &str, default: &str| field(key).and_then(|v| v.as_str()).unwrap_or(default).to_string();
    let strings = |key: &str| field(key).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>());
    let u64_or = |key: &str, default: u64| field(key).and_then(|v| v.as_u64()).unwrap_or(default);
    let phrases = |key: &str, default: [&str; 3]| strings(key).filter(|p| !p.is_empty()).unwrap_or_else(|| default.map(String::from).to_vec());
    VoiceSettings {
        name: str_or("name", "KT"),
        aliases: strings("aliases").unwrap_or_default(),
        end_phrases: strings("endPhrases")
            .filter(|p| !p.is_empty())
            .or_else(|| field("endPhrase").and_then(|v| v.as_str()).map(|p| vec![p.to_string()]))
            .unwrap_or_else(|| ["thanks", "thank you", "谢谢"].map(String::from).to_vec()),
        confirm_phrases: phrases("confirmPhrases", ["确认", "confirm", "yes"]),
        cancel_phrases: phrases("cancelPhrases", ["取消", "cancel", "no"]),
        idle_seconds: u64_or("idleSeconds", 180).clamp(10, 86400),
    }
}

const LEVELS: [&str; 4] = ["allow", "direct", "ask", "deny"];

const DEFAULT_PERMISSIONS: [(&str, &str, &str); 8] = [
    ("terminals.list", "allow", "allow"),
    ("terminals.output", "allow", "allow"),
    ("terminals.focus", "allow", "allow"),
    ("terminals.open", "allow", "allow"),
    ("terminals.send", "direct", "allow"),
    ("terminals.interrupt", "direct", "allow"),
    ("terminals.run", "ask", "allow"),
    ("terminals.close", "ask", "ask"),
];

fn plugin_permissions(settings: &serde_json::Map<String, serde_json::Value>) -> BTreeMap<&'static str, &'static str> {
    let overrides = settings.get("permissions");
    DEFAULT_PERMISSIONS
        .into_iter()
        .map(|(action, default, max)| {
            let level = overrides.and_then(|o| o.get(action)).and_then(|v| v.as_str());
            let resolved = LEVELS.into_iter().find(|l| Some(*l) == level).unwrap_or(default);
            (action, LEVELS.into_iter().rev().find(|l| *l == resolved || *l == max).unwrap_or(resolved))
        })
        .collect()
}

#[derive(Clone, Serialize)]
struct PluginMessage {
    id: String,
    line: String,
}

#[derive(Clone, Serialize)]
struct PluginExit {
    id: String,
    code: i32,
}

#[tauri::command]
fn startup_config(kterm: State<Kterm>, events: State<EventChannel>) -> StartupConfig {
    let snapshot = kterm.snapshot();
    let active: Vec<plugins::Manifest> = snapshot.found.iter().filter_map(plugins::Found::active).cloned().collect();
    let voice = snapshot.assistant.as_ref().and_then(|id| active.iter().find(|m| &m.id == id)).map(|m| voice_settings(&m.settings));
    StartupConfig {
        permissions: active.iter().map(|m| (m.id.clone(), plugin_permissions(&m.settings))).collect(),
        plugins: active,
        errors: snapshot.errors.clone(),
        shortcuts: snapshot.shortcuts.clone(),
        config_path: kterm.config_path.as_deref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        cli: events.cli,
        assistant: snapshot.assistant.clone(),
        voice,
    }
}

#[tauri::command]
fn take_session(kterm: State<Kterm>, app: AppHandle) -> Option<SavedSession> {
    app.try_state::<SessionStore>()?.take(&kterm.snapshot().found)
}

#[tauri::command]
fn save_session(snapshot: SavedSession, app: AppHandle) {
    if let Some(store) = app.try_state::<SessionStore>() {
        store.save(snapshot);
    }
}

fn agent_state_event(plugin: &str, message: &serde_json::Value) -> Option<plugins::Event> {
    if message["type"] != "agentState" {
        return None;
    }
    let terminal = u32::try_from(message["terminal"].as_u64()?).ok()?;
    let data = serde_json::json!({ "agent": message["agent"], "state": message["state"], "detail": message["detail"], "plugin": plugin });
    Some(plugins::Event { topic: "agent.state".into(), terminal, data: serde_json::value::to_raw_value(&data).ok()? })
}

fn plugin_callbacks(app: &AppHandle, manifest: &plugins::Manifest) -> (impl Fn(String) + Send + 'static, impl FnOnce(i32) + Send + 'static) {
    let (lines, exits, filter) = (app.clone(), app.clone(), manifest.clone());
    let (line_id, exit_id) = (manifest.id.clone(), manifest.id.clone());
    (
        move |line: String| {
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else { return };
            if let Some(log) = lines.try_state::<EventLog>() {
                if let Some(entry) = event_log::plugin_entry(&filter, &message) {
                    log.append(entry);
                }
            }
            if plugins::allowed(&filter, &message) {
                if let Some(event) = agent_state_event(&line_id, &message) {
                    publish_event(&lines, &event);
                }
                let _ = lines.emit("plugin-message", PluginMessage { id: line_id.clone(), line });
            }
        },
        move |code| {
            let _ = exits.emit("plugin-exit", PluginExit { id: exit_id, code });
        },
    )
}

#[tauri::command]
fn plugin_command(id: String, name: String, app: AppHandle, kterm: State<Kterm>, host: State<PluginHost>) -> Result<(), String> {
    let snapshot = kterm.snapshot();
    let plugin = snapshot.found.iter().find(|f| f.id == id).ok_or("unknown plugin")?;
    let manifest = plugin.active().ok_or("unknown plugin")?;
    let (on_line, on_exit) = plugin_callbacks(&app, manifest);
    host.run(manifest, &plugin.dir, &name, on_line, on_exit)
}

#[tauri::command]
fn start_plugins(app: AppHandle, kterm: State<Kterm>, host: State<PluginHost>) -> Vec<String> {
    let snapshot = kterm.snapshot();
    snapshot
        .found
        .iter()
        .filter_map(|plugin| plugin.active().filter(|m| m.startup).map(|m| (m, &plugin.dir)))
        .filter_map(|(manifest, dir)| {
            let (on_line, on_exit) = plugin_callbacks(&app, manifest);
            host.start(manifest, dir, on_line, on_exit).err()
        })
        .collect()
}

struct EventChannel {
    socket: Option<PathBuf>,
    env: Vec<(&'static str, OsString)>,
    cli: bool,
}

fn shell_env(socket: &Path, helpers: Option<PathBuf>) -> Vec<(&'static str, OsString)> {
    let mut env = vec![("KTERM_SOCKET", socket.into())];
    let Some(helpers) = helpers else { return env };
    env.push(("KTERM_SEND", platform::executable(&helpers, "kterm-send").into()));
    let inherited = std::env::var_os("PATH").filter(|p| !p.is_empty()).unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".into());
    let rest = std::env::split_paths(&inherited).filter(|p| !p.as_os_str().is_empty());
    if let Ok(path) = std::env::join_paths(std::iter::once(helpers).chain(rest)) {
        env.push(("PATH", path));
    }
    env
}

fn align(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(|i| rows.iter().filter_map(|r| r.get(i)).map(|c| c.chars().count()).max().unwrap_or(0)).collect();
    rows.iter()
        .map(|row| {
            let last = row.len().saturating_sub(1);
            let cells = row.iter().enumerate().map(|(i, c)| if i == last { c.clone() } else { format!("{c:<w$}", w = widths[i]) });
            cells.collect::<Vec<_>>().join("  ")
        })
        .collect()
}

fn plugins_table(found: &[plugins::Found], running: &[String]) -> String {
    if found.is_empty() {
        return "No plugins found.".into();
    }
    let yes_no = |b: bool| if b { "yes" } else { "no" }.to_string();
    let requires = |f: &plugins::Found| f.manifest.as_ref().map(|m| m.requires.clone()).unwrap_or_default();
    let installed = |id: &str| found.iter().any(|f| f.id == id);
    let row = |f: &plugins::Found, label: String| {
        let (run, name, description) = match &f.manifest {
            Ok(m) => {
                let missing: Vec<&String> = m.requires.iter().filter(|r| !installed(r)).collect();
                let note = missing.iter().map(|r| format!(" (requires {r} — not installed)")).collect::<String>();
                (yes_no(running.contains(&f.id)), m.name.clone(), m.description.clone().unwrap_or_default() + &note)
            }
            Err(e) => ("—".into(), "—".into(), format!("invalid: {e}")),
        };
        vec![label, yes_no(f.enabled), run, if f.bundled { "bundled" } else { "personal" }.into(), name, description]
    };
    fn walk<'a>(
        found: &'a [plugins::Found],
        plugin: &'a plugins::Found,
        label: String,
        indent: String,
        path: &mut Vec<&'a str>,
        out: &mut Vec<(&'a plugins::Found, String)>,
    ) {
        out.push((plugin, label));
        path.push(&plugin.id);
        let children: Vec<&plugins::Found> = found
            .iter()
            .filter(|f| !path.contains(&f.id.as_str()) && f.manifest.as_ref().is_ok_and(|m| m.requires.contains(&plugin.id)))
            .collect();
        for (i, child) in children.iter().enumerate() {
            let last = i + 1 == children.len();
            let label = format!("{indent}{}{}", if last { "└─ " } else { "├─ " }, child.id);
            let indent = format!("{indent}{}", if last { "   " } else { "│  " });
            walk(found, child, label, indent, path, out);
        }
        path.pop();
    }
    let mut ordered = Vec::new();
    for plugin in found.iter().filter(|f| requires(f).iter().all(|r| !installed(r))) {
        walk(found, plugin, plugin.id.clone(), String::new(), &mut Vec::new(), &mut ordered);
    }
    for plugin in found {
        if !ordered.iter().any(|(f, _)| f.id == plugin.id) {
            walk(found, plugin, plugin.id.clone(), String::new(), &mut Vec::new(), &mut ordered);
        }
    }
    let header = ["ID", "ENABLED", "RUNNING", "SOURCE", "NAME", "DESCRIPTION"].map(String::from).to_vec();
    let rows = ordered.into_iter().map(|(f, label)| row(f, label));
    let mut lines = align(&std::iter::once(header).chain(rows).collect::<Vec<_>>());
    lines.push(String::new());
    lines.push("Enabled plugins start on their shortcut, an event, or at launch.".into());
    lines.push("Enable with: kterm plugins enable <id>; see a plugin's commands with: kterm <id>".into());
    lines.join("\n")
}

fn with_notices(text: String, notices: &[String]) -> String {
    std::iter::once(text).chain(notices.iter().map(|n| format!("⚠ {n}"))).collect::<Vec<_>>().join("\n")
}

fn shortcuts_table(resolved: &shortcuts::Resolved) -> String {
    let header = ["ACTION", "KEY", "ID"].map(String::from).to_vec();
    let rows = resolved.entries.iter().map(|e| vec![e.label.clone(), e.key.clone(), e.id.clone()]);
    with_notices(align(&std::iter::once(header).chain(rows).collect::<Vec<_>>()).join("\n"), &resolved.notices)
}

fn plugin_choices(found: &[plugins::Found], enabling: bool) -> Vec<String> {
    found.iter().filter(|f| f.manifest.is_ok() && f.enabled != enabling).map(|f| f.id.clone()).collect()
}

fn choices_line(found: &[plugins::Found], enabling: bool) -> String {
    let verb = if enabling { "enable" } else { "disable" };
    let ids = plugin_choices(found, enabling);
    if ids.is_empty() { format!("No plugins to {verb}.") } else { format!("Plugins you can {verb}: {}", ids.join(", ")) }
}

fn manifest<'a>(found: &'a [plugins::Found], id: &str) -> Option<&'a plugins::Manifest> {
    found.iter().find(|f| f.id == id).and_then(|f| f.manifest.as_ref().ok())
}

fn requirements(found: &[plugins::Found], id: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut pending = vec![id.to_string()];
    while let Some(next) = pending.pop() {
        for required in manifest(found, &next).into_iter().flat_map(|m| &m.requires) {
            if required != id && !all.contains(required) {
                all.push(required.clone());
                pending.push(required.clone());
            }
        }
    }
    all
}

fn dependents(found: &[plugins::Found], id: &str) -> Vec<String> {
    found.iter().filter(|f| f.active().is_some_and(|m| m.requires.iter().any(|r| r == id))).map(|f| f.id.clone()).collect()
}

fn disable_plan(found: &[plugins::Found], id: &str) -> Result<Vec<String>, Vec<String>> {
    if !found.iter().any(|f| f.id == id && f.enabled) {
        return Ok(Vec::new());
    }
    let cycle = requirements(found, id);
    let together: Vec<String> = dependents(found, id).into_iter().filter(|d| cycle.contains(d)).collect();
    let leaving: Vec<&str> = together.iter().map(String::as_str).chain(std::iter::once(id)).collect();
    let mut blocking: Vec<String> = Vec::new();
    for dependent in leaving.iter().flat_map(|l| dependents(found, l)) {
        if !leaving.contains(&dependent.as_str()) && !blocking.contains(&dependent) {
            blocking.push(dependent);
        }
    }
    if blocking.is_empty() { Ok(together) } else { Err(blocking) }
}

fn requirement_errors(found: &[plugins::Found]) -> Vec<String> {
    let enabled = |id: &str| found.iter().any(|f| f.id == id && f.active().is_some());
    found
        .iter()
        .filter_map(|f| f.active().map(|m| (f, m)))
        .flat_map(|(f, m)| m.requires.iter().filter(|r| !enabled(r)).map(move |r| format!("{}: requires {r} (kterm plugins enable {r})", f.id)))
        .collect()
}

fn assistant_holder(found: &[plugins::Found]) -> (Option<String>, Vec<String>) {
    let mut holders = found.iter().filter_map(plugins::Found::active).filter(|m| m.has_capability("assistant"));
    let first = holders.next().map(|m| m.id.clone());
    let errors = match &first {
        Some(holder) => holders.map(|m| format!("{}: only one plugin may provide the assistant ({holder} already does)", m.id)).collect(),
        None => vec![],
    };
    (first, errors)
}

fn set_plugin(app: &AppHandle, id: &str, enabled: bool) -> (i32, String) {
    let kterm = app.state::<Kterm>();
    let Some(path) = kterm.config_path.as_deref() else { return (1, "kterm: cannot locate the config file".into()) };
    let config = match plugins::read_config_strict(path) {
        Ok(config) => config,
        Err(e) => return (1, format!("kterm: {e}")),
    };
    let (found, _) = plugins::discover(&kterm.search, &config);
    let name = match found.iter().find(|f| f.id == id).map(|f| &f.manifest) {
        None if !enabled && config.plugins.contains_key(id) => id.to_string(),
        None => return (1, format!("kterm: unknown plugin '{id}'.\n{}", choices_line(&found, enabled))),
        Some(Err(e)) if enabled => return (1, format!("kterm: {id} cannot be enabled: {e}")),
        Some(manifest) => manifest.as_ref().map(|m| m.name.clone()).unwrap_or_else(|_| id.to_string()),
    };
    let extra: Vec<String> = if enabled {
        let needed = requirements(&found, id);
        if let Some(missing) = needed.iter().find(|r| manifest(&found, r).is_none()) {
            return (1, format!("kterm: {id} requires {missing}, which is not installed or invalid"));
        }
        needed.into_iter().filter(|r| !found.iter().any(|f| f.id == *r && f.enabled)).collect()
    } else {
        match disable_plan(&found, id) {
            Ok(together) => together,
            Err(blocking) => {
                let (verb, them) = if blocking.len() == 1 { ("requires", "it") } else { ("require", "them") };
                return (1, format!("kterm: {} {verb} {id}; disable {them} first.", blocking.join(", ")));
            }
        }
    };
    let ids: Vec<&str> = extra.iter().map(String::as_str).chain(std::iter::once(id)).collect();
    if let Err(e) = plugins::set_enabled(path, &ids, enabled) {
        return (1, format!("kterm: {e}"));
    }
    let also = if extra.is_empty() { String::new() } else { format!(" (and {})", extra.join(", ")) };
    match reload(app) {
        Ok((_, notices)) => (0, with_notices(format!("{} {name}{also}.", if enabled { "Enabled" } else { "Disabled" }), &notices)),
        Err(e) => (1, format!("kterm: {e}")),
    }
}

const UNKNOWN_COMMAND: &str = "kterm: unknown command (see kterm help)";

fn plugin_commands(found: &[plugins::Found]) -> Vec<(String, String, String)> {
    found
        .iter()
        .filter_map(|f| f.active().map(|m| (f, m)))
        .flat_map(|(f, m)| m.commands.iter().map(move |c| (f.id.clone(), c.name.clone(), c.description.clone())))
        .collect()
}

fn run_plugin_command(app: &AppHandle, id: &str, name: Option<&str>) -> (i32, String) {
    let kterm = app.state::<Kterm>();
    let snapshot = kterm.snapshot();
    let Some(plugin) = snapshot.found.iter().find(|f| f.id == id) else {
        return (2, UNKNOWN_COMMAND.into());
    };
    let Some(manifest) = plugin.active() else {
        return (1, format!("kterm: {id} is not enabled (kterm plugins enable {id})"));
    };
    let listing = || {
        let rows: Vec<Vec<String>> = manifest.commands.iter().map(|c| vec![format!("kterm {id} {}", c.name), c.description.clone()]).collect();
        if rows.is_empty() { format!("{} has no commands.", manifest.name) } else { align(&rows).join("\n") }
    };
    let Some(name) = name else { return (0, listing()) };
    if !manifest.commands.iter().any(|c| c.name == name) {
        return (2, format!("kterm: {id} has no command '{name}'.\n{}", listing()));
    }
    let event = plugins::Event {
        topic: format!("{id}.{name}"),
        terminal: 0,
        data: serde_json::value::RawValue::from_string("{}".into()).expect("valid JSON"),
    };
    let (on_line, on_exit) = plugin_callbacks(app, manifest);
    match app.state::<PluginHost>().deliver(manifest, &plugin.dir, &event, on_line, on_exit) {
        Ok(()) => (0, format!("Sent '{name}' to {}; the result appears in kTerm's status bar.", manifest.name)),
        Err(e) => (1, format!("kterm: {e}")),
    }
}

fn run_command(app: &AppHandle, args: &[&str]) -> (i32, String) {
    let kterm = app.state::<Kterm>();
    match args {
        ["plugins"] => {
            let running = app.state::<PluginHost>().running_ids();
            (0, plugins_table(&kterm.snapshot().found, &running))
        }
        ["plugins", action @ ("enable" | "disable"), id] => set_plugin(app, id, *action == "enable"),
        ["plugins", action @ ("enable" | "disable")] => {
            let found = &kterm.snapshot().found;
            (2, format!("usage: kterm plugins {action} <id>\n{}", choices_line(found, *action == "enable")))
        }
        ["plugins", "choices", action @ ("enable" | "disable")] => {
            let found = &kterm.snapshot().found;
            (0, plugin_choices(found, *action == "enable").join("\n"))
        }
        ["shortcuts"] => (0, shortcuts_table(&kterm.snapshot().shortcuts)),
        ["reload"] => match reload(app) {
            Ok((all, _)) => (0, with_notices("Reloaded config and plugins.".into(), &all)),
            Err(e) => (1, format!("kterm: {e}")),
        },
        ["commands"] => {
            let lines = plugin_commands(&kterm.snapshot().found).into_iter().map(|(id, name, description)| format!("{id}\t{name}\t{description}"));
            (0, lines.collect::<Vec<_>>().join("\n"))
        }
        ["plugins" | "shortcuts" | "reload" | "commands", ..] => (2, "kterm: unexpected arguments (see kterm help)".into()),
        [id] => run_plugin_command(app, id, None),
        [id, name] => run_plugin_command(app, id, Some(name)),
        _ => (2, UNKNOWN_COMMAND.into()),
    }
}

fn publish_event(app: &AppHandle, event: &plugins::Event) {
    let (host, kterm) = (app.state::<PluginHost>(), app.state::<Kterm>());
    let snapshot = kterm.snapshot();
    let subscribers: Vec<_> = snapshot.found.iter().filter_map(|f| f.active().map(|m| (f, m))).filter(|(_, m)| m.subscribes(&event.topic)).collect();
    if let Some(log) = app.try_state::<EventLog>().filter(|_| !event.topic.starts_with("card.") && !event.topic.starts_with("assistant.")) {
        let mut entry = serde_json::json!({ "kind": "event", "topic": event.topic, "terminal": event.terminal });
        if subscribers.iter().any(|(_, m)| m.log.contains(&event.topic)) {
            entry["data"] = serde_json::from_str(event.data.get()).unwrap_or_default();
        }
        log.append(entry);
    }
    for (plugin, manifest) in subscribers {
        if event.topic.starts_with("assistant.") {
            host.deliver_to_running(&manifest.id, event);
            continue;
        }
        let (on_line, on_exit) = plugin_callbacks(app, manifest);
        let _ = host.deliver(manifest, &plugin.dir, event, on_line, on_exit);
    }
}

fn window_may_publish(topic: &str, data: &serde_json::Value) -> bool {
    topic.starts_with("card.") || matches!(topic, "assistant.mode" | "assistant.reply") || (topic == "agent.state" && data.get("state").is_some_and(serde_json::Value::is_null))
}

#[tauri::command]
fn publish(topic: String, data: serde_json::Value, terminal: u32, app: AppHandle) -> Result<(), String> {
    if !window_may_publish(&topic, &data) {
        return Err("only card. topics, assistant.mode, assistant.reply and cleared agent.state can be published".into());
    }
    if let (Some(log), "card.open" | "card.close") = (app.try_state::<EventLog>(), topic.as_str()) {
        log.append(event_log::card_entry(&topic, terminal, &data));
    }
    let data = serde_json::value::to_raw_value(&data).map_err(|e| e.to_string())?;
    publish_event(&app, &plugins::Event { topic, terminal, data });
    Ok(())
}

#[tauri::command]
fn plugin_send(id: String, message: serde_json::Value, app: AppHandle, host: State<PluginHost>) -> bool {
    if let (Some(log), Some(entry)) = (app.try_state::<EventLog>(), event_log::result_entry(&id, &message)) {
        log.append(entry);
    }
    host.send(&id, &message)
}

fn start_event_channel(app: &AppHandle) -> EventChannel {
    let socket = std::env::temp_dir().join(format!("kterm-{}.sock", std::process::id()));
    let handle = app.clone();
    let listening = platform::listen_events(&socket, move |bytes| {
        let event = match plugins::parse_message(&bytes)? {
            plugins::Message::Command(args) => {
                let (code, out) = run_command(&handle, &args.iter().map(String::as_str).collect::<Vec<_>>());
                return Some(format!("{code}\n{out}").into_bytes());
            }
            plugins::Message::Event(event) => event,
        };
        publish_event(&handle, &event);
        None
    });
    let helpers = app
        .path()
        .resource_dir()
        .ok()
        .map(|resources| resources.join("helpers"))
        .filter(|dir| ["kterm", "kterm-send"].iter().all(|name| platform::executable(dir, name).exists()));
    let cli = listening && helpers.is_some();
    let env = if listening { shell_env(&socket, helpers) } else { Vec::new() };
    EventChannel { socket: listening.then_some(socket), env, cli }
}

#[tauri::command]
fn plugin_focus(focused: bool, host: State<PluginHost>) {
    host.focus(focused);
}

#[tauri::command]
fn stress_mode() -> bool {
    std::env::var("KTERM_STRESS").is_ok()
}

#[tauri::command]
fn mark(label: String) {
    let Ok(path) = std::env::var("KTERM_MARKS") else { return };
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(f, "{ts} {label}");
    }
}

fn app_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let main = Submenu::with_items(app, "kTerm", true, &[&PredefinedMenuItem::quit(app, None)?])?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&main, &edit])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .menu(app_menu)
        .manage(PtyManager::default())
        .manage(git::Repos::new(std::env::home_dir()))
        .setup(|app| {
            let home = app.path().home_dir().ok();
            let data_dir = home.as_deref().map(platform::data_dir);
            if let Some(dir) = &data_dir {
                let log = EventLog::new(dir.join("log"));
                log.prune();
                app.manage(log);
            }
            let kterm = Kterm::new(home, app.path().resource_dir().ok());
            if let Some(dir) = data_dir.as_ref().filter(|_| cfg!(unix)) {
                app.manage(SessionStore::new(dir.join("session.json"), kterm.restore_sessions));
            }
            app.manage(PluginHost::new(data_dir));
            app.manage(kterm);
            app.manage(start_event_channel(app.handle()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![pty_spawn, pty_write, pty_resize, pty_kill, pty_kill_all, pty_ack, tab_location, pin_status, diff_summary, diff_versions, git_targets, known_repos, changed_worktrees, startup_config, take_session, save_session, start_plugins, plugin_command, plugin_send, publish, plugin_focus, stress_mode, mark])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            if let (tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit, Some(store)) = (&event, app.try_state::<SessionStore>()) {
                store.freeze();
            }
            if let tauri::RunEvent::Exit = event {
                if let Some(socket) = &app.state::<EventChannel>().socket {
                    let _ = std::fs::remove_file(socket);
                }
                app.state::<PluginHost>().shutdown();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, enabled: bool, manifest: Result<&str, &str>) -> plugins::Found {
        plugins::Found {
            id: id.into(),
            dir: PathBuf::from(id),
            bundled: id != "mine",
            manifest: manifest
                .map(|name| serde_json::from_value(serde_json::json!({ "id": id, "name": name, "command": "x", "description": format!("{name} things") })).unwrap())
                .map_err(String::from),
            enabled,
        }
    }

    fn requiring(id: &str, enabled: bool, requires: &[&str]) -> plugins::Found {
        let mut plugin = found(id, enabled, Ok(id));
        if let Ok(m) = &mut plugin.manifest {
            m.requires = requires.iter().map(|r| r.to_string()).collect();
        }
        plugin
    }

    #[test]
    fn only_the_first_enabled_assistant_holder_counts() {
        let holding = |id: &str, enabled: bool| {
            let mut plugin = found(id, enabled, Ok(id));
            if let Ok(m) = &mut plugin.manifest {
                m.capabilities = vec!["assistant".into()];
            }
            plugin
        };
        let plugins = [found("plain", true, Ok("plain")), holding("off", false), holding("first", true), holding("second", true)];
        let (holder, errors) = assistant_holder(&plugins);
        assert_eq!(holder.as_deref(), Some("first"));
        assert_eq!(errors, ["second: only one plugin may provide the assistant (first already does)"]);
        assert_eq!(assistant_holder(&plugins[..2]), (None, vec![]));
    }

    #[test]
    fn voice_settings_default_and_override() {
        let settings = |v: serde_json::Value| v.as_object().unwrap().clone();
        let default = voice_settings(&settings(serde_json::json!({})));
        assert_eq!(default.name, "KT");
        assert!(default.aliases.is_empty());
        assert_eq!(default.end_phrases, ["thanks", "thank you", "谢谢"]);
        assert_eq!(default.idle_seconds, 180);
        assert_eq!(default.confirm_phrases, ["确认", "confirm", "yes"]);
        assert_eq!(default.cancel_phrases, ["取消", "cancel", "no"]);
        let partial = voice_settings(&settings(serde_json::json!({ "voice": { "name": "Jarvis", "aliases": ["jar"] } })));
        assert_eq!((partial.name.as_str(), partial.aliases, partial.end_phrases.len()), ("Jarvis", vec!["jar".to_string()], 3));
        let list = voice_settings(&settings(serde_json::json!({ "voice": { "endPhrases": ["bye", 5], "endPhrase": "old", "confirmPhrases": ["ok"], "cancelPhrases": [] } })));
        assert_eq!(list.end_phrases, ["bye"]);
        assert_eq!(list.confirm_phrases, ["ok"]);
        assert_eq!(list.cancel_phrases.len(), 3);
        let legacy = voice_settings(&settings(serde_json::json!({ "voice": { "endPhrase": "old" } })));
        assert_eq!(legacy.end_phrases, ["old"]);
        let wrong = voice_settings(&settings(serde_json::json!({ "voice": { "name": 5, "aliases": "x", "endPhrase": [], "idleSeconds": "9" } })));
        assert_eq!((wrong.name.as_str(), wrong.end_phrases.len(), wrong.idle_seconds), ("KT", 3, 180));
        assert!(wrong.aliases.is_empty());
        let clamped = voice_settings(&settings(serde_json::json!({ "voice": { "idleSeconds": 3 } })));
        assert_eq!(clamped.idle_seconds, 10);
        let huge = voice_settings(&settings(serde_json::json!({ "voice": { "idleSeconds": u64::MAX } })));
        assert_eq!(huge.idle_seconds, 86400);
    }

    #[test]
    fn plugin_commands_list_only_enabled_plugins() {
        let mut bridge = found("claude", true, Ok("Claude Code"));
        let mut off = found("other", false, Ok("Other"));
        for plugin in [&mut bridge, &mut off] {
            if let Ok(m) = &mut plugin.manifest {
                m.commands = vec![plugins::PluginCommand { name: "setup".into(), description: "Connect".into() }];
            }
        }
        assert_eq!(plugin_commands(&[bridge, off]), [("claude".to_string(), "setup".to_string(), "Connect".to_string())]);
    }

    #[test]
    fn requirements_dependents_and_missing_requirements() {
        let all = [
            requiring("attention", true, &["bridge"]),
            requiring("bridge", false, &["base"]),
            requiring("base", false, &[]),
            requiring("usage", true, &["bridge"]),
            requiring("orphan", true, &["gone"]),
        ];
        assert_eq!(requirements(&all, "attention"), ["bridge", "base"]);
        assert_eq!(dependents(&all, "bridge"), ["attention", "usage"]);
        let cycle = [requiring("a", true, &["b"]), requiring("b", true, &["a"])];
        assert_eq!(disable_plan(&cycle, "a"), Ok(vec!["b".to_string()]));
        let blocked = [requiring("a", true, &["b"]), requiring("b", true, &["a"]), requiring("c", true, &["b"])];
        assert_eq!(disable_plan(&blocked, "a"), Err(vec!["c".to_string()]));
        assert_eq!(disable_plan(&all, "bridge"), Ok(vec![]));
        assert_eq!(disable_plan(&all, "base"), Ok(vec![]));
        assert_eq!(requirements(&cycle, "a"), ["b"]);
        assert_eq!(
            requirement_errors(&all),
            [
                "attention: requires bridge (kterm plugins enable bridge)",
                "usage: requires bridge (kterm plugins enable bridge)",
                "orphan: requires gone (kterm plugins enable gone)"
            ]
        );
        let table = plugins_table(&all, &[]);
        let width = table.find("ENABLED").unwrap();
        let ids: Vec<String> = table.lines().skip(1).take(5).map(|l| l.chars().take(width).collect::<String>().trim_end().to_string()).collect();
        assert_eq!(ids, ["base", "└─ bridge", "   ├─ attention", "   └─ usage", "orphan"]);
        assert!(table.contains("(requires gone — not installed)"));
        let cycle_table = plugins_table(&cycle, &[]);
        assert!(cycle_table.contains("\na ") && cycle_table.contains("└─ b"));
    }

    #[test]
    fn plugins_table_shows_enabled_running_source_and_description() {
        let table = plugins_table(
            &[found("claude-usage", true, Ok("Claude usage")), found("voice", true, Ok("Voice input")), found("mine", false, Ok("Mine")), found("broken", true, Err("invalid plugin.json"))],
            &["claude-usage".to_string()],
        );
        let rows: Vec<Vec<&str>> = table.lines().map(|l| l.split_whitespace().collect()).collect();
        assert_eq!(rows[0], ["ID", "ENABLED", "RUNNING", "SOURCE", "NAME", "DESCRIPTION"]);
        assert_eq!(rows[1][..5], ["claude-usage", "yes", "yes", "bundled", "Claude"]);
        assert_eq!(rows[2][..4], ["voice", "yes", "no", "bundled"]);
        assert_eq!(rows[3][..4], ["mine", "no", "no", "personal"]);
        assert_eq!(rows[4][..5], ["broken", "yes", "—", "bundled", "—"]);
        assert!(table.lines().nth(4).unwrap().ends_with("invalid: invalid plugin.json"));
        assert!(table.lines().nth(1).unwrap().ends_with("Claude usage things"));
        assert!(table.contains("Enabled plugins start on their shortcut, an event, or at launch."));
    }

    #[test]
    fn plugin_choices_list_valid_ids_by_state() {
        let all = [found("claude-usage", true, Ok("Claude usage")), found("voice", false, Ok("Voice input")), found("broken", false, Err("bad"))];
        assert_eq!(plugin_choices(&all, true), ["voice"]);
        assert_eq!(plugin_choices(&all, false), ["claude-usage"]);
    }

    #[test]
    fn shortcuts_table_lists_entries_and_notices() {
        let resolved = shortcuts::resolve(shortcuts::Platform::Mac, &[], &[("toggleDiff".to_string(), "D".to_string())].into());
        let table = shortcuts_table(&resolved);
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines[0].split_whitespace().collect::<Vec<_>>(), ["ACTION", "KEY", "ID"]);
        assert!(lines[1].starts_with("New terminal") && lines[1].contains("⌘T") && lines[1].ends_with("newTerminal"));
        assert!(table.contains("Diff view") && table.ends_with("⚠ toggleDiff: invalid shortcut D"));
    }

    #[test]
    fn shell_command_defaults_to_utf8_and_truecolor() {
        let cmd = shell_command(None, &[]);
        assert_eq!(cmd.get_env("LANG").and_then(|v| v.to_str()), Some("en_US.UTF-8"));
        assert_eq!(cmd.get_env("COLORTERM").and_then(|v| v.to_str()), Some("truecolor"));
    }

    #[test]
    fn shell_command_keeps_existing_lang_and_adds_env() {
        let cmd = shell_command(Some("zh_CN.UTF-8".into()), &[("KTERM_TERMINAL_ID", "7".into())]);
        assert_eq!(cmd.get_env("KTERM_TERMINAL_ID").and_then(|v| v.to_str()), Some("7"));
        assert_eq!(cmd.get_env("LANG").and_then(|v| v.to_str()), Some("zh_CN.UTF-8"));
    }

    #[test]
    fn permissions_default_and_override() {
        let settings = serde_json::json!({"permissions": {"terminals.focus": "ask", "terminals.open": "bogus", "terminals.close": "allow"}});
        let levels = plugin_permissions(settings.as_object().unwrap());
        assert_eq!(levels.len(), 8);
        assert_eq!((levels["terminals.list"], levels["terminals.output"]), ("allow", "allow"));
        assert_eq!((levels["terminals.focus"], levels["terminals.open"]), ("ask", "allow"));
        assert_eq!(levels["terminals.close"], "ask");
        assert_eq!((levels["terminals.send"], levels["terminals.interrupt"], levels["terminals.run"]), ("direct", "direct", "ask"));
        let direct = serde_json::json!({"permissions": {"terminals.close": "direct", "terminals.run": "direct"}});
        let levels = plugin_permissions(direct.as_object().unwrap());
        assert_eq!((levels["terminals.close"], levels["terminals.run"]), ("ask", "direct"));
    }

    #[test]
    fn window_may_publish_assistant_topics() {
        assert!(window_may_publish("assistant.mode", &serde_json::json!({"active": true})));
        assert!(window_may_publish("assistant.reply", &serde_json::json!({"turn": 1, "text": "hi", "done": false})));
        assert!(!window_may_publish("assistant.other", &serde_json::json!({})));
    }

    #[test]
    fn the_window_publishes_card_topics_and_cleared_agent_states_only() {
        assert!(window_may_publish("card.open", &serde_json::json!({"id": "c1"})));
        assert!(window_may_publish("agent.state", &serde_json::json!({"agent": "claude", "state": null, "plugin": "claude"})));
        assert!(!window_may_publish("agent.state", &serde_json::json!({"agent": "claude", "state": "busy"})));
        assert!(!window_may_publish("agent.state", &serde_json::json!({"agent": "claude"})));
        assert!(!window_may_publish("claude.statusline", &serde_json::json!({})));
    }

    #[test]
    fn agent_state_lines_become_agent_state_events() {
        let event = agent_state_event("claude", &serde_json::json!({"type": "agentState", "terminal": 3, "agent": "claude", "state": "busy"})).unwrap();
        assert_eq!((event.topic.as_str(), event.terminal), ("agent.state", 3));
        assert_eq!(event.data.get(), r#"{"agent":"claude","state":"busy","detail":null,"plugin":"claude"}"#);
        assert!(agent_state_event("claude", &serde_json::json!({"type": "agentState", "agent": "claude", "state": "busy"})).is_none());
        assert!(agent_state_event("claude", &serde_json::json!({"type": "badge", "terminal": 3})).is_none());
    }
}
