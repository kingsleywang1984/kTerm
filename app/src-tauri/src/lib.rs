mod diff;
mod platform;
mod plugins;
mod git;
mod pty;

use portable_pty::CommandBuilder;
use diff::DiffTarget;
use pty::PtyManager;
use plugins::PluginHost;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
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
    if let Some(socket) = &events.socket {
        env.push(("KTERM_SOCKET", socket.into()));
        if let Some(send) = &events.send {
            env.push(("KTERM_SEND", send.into()));
        }
    }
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
async fn diff_patch(target: DiffTarget, path: String, old_path: Option<String>) -> Result<diff::Patch, String> {
    diff::patch(&target, &path, old_path.as_deref())
}

#[tauri::command]
async fn git_targets(root: String) -> Result<Vec<git::GitTarget>, String> {
    git::list_targets(std::path::Path::new(&root))
}

struct Plugins {
    found: Vec<(plugins::Manifest, PathBuf)>,
    errors: Vec<String>,
    shortcuts: BTreeMap<String, String>,
    config_path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupConfig {
    plugins: Vec<plugins::Manifest>,
    errors: Vec<String>,
    shortcuts: BTreeMap<String, String>,
    config_path: String,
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
fn startup_config(plugins: State<Plugins>) -> StartupConfig {
    StartupConfig {
        plugins: plugins.found.iter().map(|(m, _)| m.clone()).collect(),
        errors: plugins.errors.clone(),
        shortcuts: plugins.shortcuts.clone(),
        config_path: plugins.config_path.clone(),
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
fn plugin_command(id: String, name: String, app: AppHandle, plugins: State<Plugins>, host: State<PluginHost>) -> Result<(), String> {
    let (manifest, dir) = plugins.found.iter().find(|(m, _)| m.id == id).ok_or("unknown plugin")?;
    let (on_line, on_exit) = plugin_callbacks(&app, manifest);
    host.run(manifest, dir, &name, on_line, on_exit)
}

#[tauri::command]
fn start_plugins(app: AppHandle, plugins: State<Plugins>, host: State<PluginHost>) -> Vec<String> {
    plugins
        .found
        .iter()
        .filter(|(m, _)| m.startup)
        .filter_map(|(manifest, dir)| {
            let (on_line, on_exit) = plugin_callbacks(&app, manifest);
            host.start(manifest, dir, on_line, on_exit).err()
        })
        .collect()
}

struct EventChannel {
    socket: Option<PathBuf>,
    send: Option<PathBuf>,
}

fn start_event_channel(app: &AppHandle) -> EventChannel {
    let socket = std::env::temp_dir().join(format!("kterm-{}.sock", std::process::id()));
    let handle = app.clone();
    let listening = platform::listen_events(&socket, move |bytes| {
        let Some(event) = plugins::parse_event(&bytes) else { return };
        let (found, host) = (handle.state::<Plugins>(), handle.state::<PluginHost>());
        for (manifest, dir) in found.found.iter().filter(|(m, _)| m.events.contains(&event.topic)) {
            let (on_line, on_exit) = plugin_callbacks(&handle, manifest);
            let _ = host.deliver(manifest, dir, &event, on_line, on_exit);
        }
    });
    let send = app
        .path()
        .resource_dir()
        .ok()
        .map(|resources| platform::executable(&resources.join("helpers"), "kterm-send"))
        .filter(|path| path.exists());
    EventChannel { socket: listening.then_some(socket), send }
}

#[tauri::command]
fn plugin_focus(focused: bool, host: State<PluginHost>) {
    host.focus(focused);
}

fn discover_plugins(app: &AppHandle, home: Option<PathBuf>) -> Plugins {
    let (Some(home), Ok(resources)) = (home, app.path().resource_dir()) else {
        let errors = vec!["plugins: cannot locate home or app resources".into()];
        return Plugins { found: Vec::new(), errors, shortcuts: BTreeMap::new(), config_path: String::new() };
    };
    let config_path = platform::config_dir(&home).join("config.json");
    let (config, config_error) = plugins::read_config(&config_path);
    let search = [platform::data_dir(&home).join("plugins"), resources.join("plugins")];
    let (found, mut errors) = plugins::discover(&search, &config);
    if let Some(error) = config_error {
        errors.insert(0, error);
    }
    Plugins { found, errors, shortcuts: config.shortcuts, config_path: config_path.to_string_lossy().into_owned() }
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
            app.manage(discover_plugins(app.handle(), home));
            app.manage(start_event_channel(app.handle()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![pty_spawn, pty_write, pty_resize, pty_kill, pty_kill_all, pty_ack, tab_location, pin_status, diff_summary, diff_patch, git_targets, startup_config, start_plugins, plugin_command, plugin_focus, stress_mode, mark])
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
