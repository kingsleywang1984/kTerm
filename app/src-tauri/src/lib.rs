mod diff;
mod platform;
mod plugins;
mod shortcuts;
mod git;
mod pty;

use portable_pty::CommandBuilder;
use diff::DiffTarget;
use pty::PtyManager;
use plugins::PluginHost;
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
    on_data: Channel<InvokeResponseBody>,
    app: AppHandle,
    ptys: State<PtyManager>,
    events: State<EventChannel>,
) -> Result<(), String> {
    let mut env = vec![("KTERM_TERMINAL_ID", OsString::from(id.to_string()))];
    env.extend(events.env.iter().cloned());
    ptys.spawn(
        id,
        shell_command(std::env::var_os("LANG"), &env),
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
async fn tab_location(id: u32, with_git: bool, ptys: State<'_, PtyManager>) -> Result<Option<TabLocation>, String> {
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

struct Snapshot {
    found: Vec<plugins::Found>,
    errors: Vec<String>,
    shortcuts: shortcuts::Resolved,
}

impl Snapshot {
    fn load(search: &[(PathBuf, bool)], config: &plugins::Config) -> Self {
        let (found, errors) = plugins::discover(search, config);
        let active: Vec<&plugins::Manifest> = found.iter().filter_map(plugins::Found::active).collect();
        let shortcuts = shortcuts::resolve(shortcuts::Platform::current(), &active, &config.shortcuts);
        Self { found, errors, shortcuts }
    }

    fn active(&self) -> Vec<(plugins::Manifest, PathBuf)> {
        self.found.iter().filter_map(|f| f.active().map(|m| (m.clone(), f.dir.clone()))).collect()
    }
}

struct Kterm {
    snapshot: RwLock<Snapshot>,
    search: Vec<(PathBuf, bool)>,
    config_path: Option<PathBuf>,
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
        Self { snapshot: RwLock::new(snapshot), search, config_path }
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
    for (manifest, _) in old.iter().filter(|plugin| !new.contains(plugin)) {
        host.stop(&manifest.id);
    }
    let all: Vec<String> = fresh.errors.iter().chain(&fresh.shortcuts.notices).cloned().collect();
    let shown: Vec<String> = current.errors.iter().chain(&current.shortcuts.notices).cloned().collect();
    *current = fresh;
    drop(current);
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
    StartupConfig {
        plugins: snapshot.found.iter().filter_map(plugins::Found::active).cloned().collect(),
        errors: snapshot.errors.clone(),
        shortcuts: snapshot.shortcuts.clone(),
        config_path: kterm.config_path.as_deref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        cli: events.cli,
    }
}

fn plugin_callbacks(app: &AppHandle, manifest: &plugins::Manifest) -> (impl Fn(String) + Send + 'static, impl FnOnce(i32) + Send + 'static) {
    let (lines, exits, filter) = (app.clone(), app.clone(), manifest.clone());
    let (line_id, exit_id) = (manifest.id.clone(), manifest.id.clone());
    (
        move |line: String| {
            if plugins::allowed(&filter, &line) {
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
    let header = ["ID", "ENABLED", "RUNNING", "SOURCE", "NAME", "DESCRIPTION"].map(String::from).to_vec();
    let yes_no = |b: bool| if b { "yes" } else { "no" }.to_string();
    let rows = found.iter().map(|f| {
        let (run, name, description) = match &f.manifest {
            Ok(m) => (yes_no(running.contains(&f.id)), m.name.clone(), m.description.clone().unwrap_or_default()),
            Err(e) => ("—".into(), "—".into(), format!("invalid: {e}")),
        };
        vec![f.id.clone(), yes_no(f.enabled), run, if f.bundled { "bundled" } else { "personal" }.into(), name, description]
    });
    let mut lines = align(&std::iter::once(header).chain(rows).collect::<Vec<_>>());
    lines.push(String::new());
    lines.push("Enabled plugins start on their shortcut, an event, or at launch.".into());
    lines.push("Enable with: kterm plugins enable <id>".into());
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
    if let Err(e) = plugins::set_enabled(path, id, enabled) {
        return (1, format!("kterm: {e}"));
    }
    match reload(app) {
        Ok((_, notices)) => (0, with_notices(format!("{} {name}.", if enabled { "Enabled" } else { "Disabled" }), &notices)),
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
        ["plugins" | "shortcuts" | "reload", ..] => (2, "kterm: unexpected arguments (see kterm help)".into()),
        _ => (2, "kterm: unknown command (see kterm help)".into()),
    }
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
        let (host, kterm) = (handle.state::<PluginHost>(), handle.state::<Kterm>());
        let snapshot = kterm.snapshot();
        for plugin in &snapshot.found {
            if let Some(manifest) = plugin.active().filter(|m| m.events.contains(&event.topic)) {
                let (on_line, on_exit) = plugin_callbacks(&handle, manifest);
                let _ = host.deliver(manifest, &plugin.dir, &event, on_line, on_exit);
            }
        }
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
        .setup(|app| {
            let home = app.path().home_dir().ok();
            app.manage(PluginHost::new(home.as_deref().map(platform::data_dir)));
            app.manage(Kterm::new(home, app.path().resource_dir().ok()));
            app.manage(start_event_channel(app.handle()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![pty_spawn, pty_write, pty_resize, pty_kill, pty_kill_all, pty_ack, tab_location, pin_status, diff_summary, diff_versions, git_targets, startup_config, start_plugins, plugin_command, plugin_focus, stress_mode, mark])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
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
}
