use portable_pty::MasterPty;
use std::path::{Path, PathBuf};

pub const IS_MAC: bool = cfg!(target_os = "macos");

#[cfg(target_os = "macos")]
const DEFAULT_SHELL: &str = "/bin/zsh";
#[cfg(all(unix, not(target_os = "macos")))]
const DEFAULT_SHELL: &str = "/bin/sh";
#[cfg(windows)]
const DEFAULT_SHELL: &str = "cmd.exe";

#[cfg(windows)]
const SHELL_VAR: &str = "COMSPEC";
#[cfg(not(windows))]
const SHELL_VAR: &str = "SHELL";

#[cfg(unix)]
pub const SHELL_ARGS: &[&str] = &["-l"];
#[cfg(not(unix))]
pub const SHELL_ARGS: &[&str] = &[];

pub fn default_shell() -> String {
    shell_or_default(std::env::var(SHELL_VAR).ok())
}

fn shell_or_default(found: Option<String>) -> String {
    found.filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_SHELL.into())
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn config_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join(".config/kterm")
    } else if cfg!(windows) {
        env_dir("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming")).join("kterm")
    } else {
        env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("kterm")
    }
}

pub fn data_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/kterm")
    } else if cfg!(windows) {
        env_dir("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local")).join("kterm")
    } else {
        env_dir("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("kterm")
    }
}

pub fn executable(dir: &Path, command: &str) -> PathBuf {
    with_exe(dir.join(command), cfg!(windows))
}

const WINDOWS_EXECUTABLES: &[&str] = &["exe", "cmd", "bat", "com"];

fn with_exe(path: PathBuf, windows: bool) -> PathBuf {
    let executable = path.extension().is_some_and(|e| WINDOWS_EXECUTABLES.iter().any(|x| e.eq_ignore_ascii_case(x)));
    if !windows || executable {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".exe");
    PathBuf::from(name)
}

#[cfg(unix)]
pub fn foreground_pid(master: &dyn MasterPty) -> Option<i32> {
    master.process_group_leader()
}

#[cfg(not(unix))]
pub fn foreground_pid(_master: &dyn MasterPty) -> Option<i32> {
    None
}

#[cfg(unix)]
pub fn listen_events(path: &Path, on_message: impl Fn(Vec<u8>) -> Option<Vec<u8>> + Send + 'static) -> bool {
    use std::io::{Read, Write};
    const MAX_EVENT_BYTES: u64 = (1 << 20) + 4096;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::remove_file(path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(path) else { return false };
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(200)));
            let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(500)));
            let mut bytes = Vec::new();
            if (&stream).take(MAX_EVENT_BYTES).read_to_end(&mut bytes).is_ok()
                && let Some(reply) = on_message(bytes)
            {
                let _ = (&stream).write_all(&reply);
            }
        }
    });
    true
}

#[cfg(not(unix))]
pub fn listen_events(_path: &Path, _on_message: impl Fn(Vec<u8>) -> Option<Vec<u8>> + Send + 'static) -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn process_cwd(pid: i32) -> Option<PathBuf> {
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let ret = unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, &mut info as *mut _ as *mut libc::c_void, size)
    };
    if ret != size {
        return None;
    }
    let path = unsafe { std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char) };
    Some(PathBuf::from(path.to_str().ok()?))
}

#[cfg(target_os = "linux")]
pub fn process_cwd(pid: i32) -> Option<PathBuf> {
    let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    (!cwd.to_string_lossy().ends_with(" (deleted)")).then_some(cwd)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn process_cwd(_pid: i32) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "macos")]
fn child_pids(pid: i32) -> Vec<i32> {
    let mut pids = vec![0i32; 1024];
    let size = (pids.len() * std::mem::size_of::<i32>()) as libc::c_int;
    let ret = unsafe { libc::proc_listchildpids(pid, pids.as_mut_ptr() as *mut libc::c_void, size) };
    pids.truncate(ret.clamp(0, pids.len() as libc::c_int) as usize);
    pids.retain(|&p| p > 0);
    pids
}

#[cfg(target_os = "macos")]
pub fn descendant_pids(pid: i32) -> Vec<i32> {
    walk_children(pid, child_pids)
}

#[cfg(target_os = "linux")]
pub fn descendant_pids(pid: i32) -> Vec<i32> {
    let mut children: std::collections::HashMap<i32, Vec<i32>> = std::collections::HashMap::new();
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    for child in entries.flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()) {
        let parent = std::fs::read_to_string(format!("/proc/{child}/stat"))
            .ok()
            .and_then(|stat| stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse::<i32>().ok());
        if let Some(parent) = parent {
            children.entry(parent).or_default().push(child);
        }
    }
    walk_children(pid, |p| children.get(&p).cloned().unwrap_or_default())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn walk_children(pid: i32, children: impl Fn(i32) -> Vec<i32>) -> Vec<i32> {
    let mut found = Vec::new();
    let mut pending = vec![pid];
    while let Some(parent) = pending.pop() {
        for child in children(parent) {
            if child != pid && !found.contains(&child) {
                found.push(child);
                pending.push(child);
            }
        }
    }
    found
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn descendant_pids(_pid: i32) -> Vec<i32> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_adds_exe_only_on_windows_without_extension() {
        assert_eq!(with_exe(PathBuf::from("p/kterm-voice"), true), PathBuf::from("p/kterm-voice.exe"));
        assert_eq!(with_exe(PathBuf::from("p/run.cmd"), true), PathBuf::from("p/run.cmd"));
        assert_eq!(with_exe(PathBuf::from("p/tool-1.2"), true), PathBuf::from("p/tool-1.2.exe"));
        assert_eq!(with_exe(PathBuf::from("p/kterm-voice"), false), PathBuf::from("p/kterm-voice"));
    }

    #[cfg(unix)]
    #[test]
    fn event_socket_round_trip() {
        use std::io::{Read, Write};
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("k.sock");
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(listen_events(&path, move |bytes| {
            tx.send(bytes).unwrap();
            Some(b"0\nok".to_vec())
        }));
        let mut stream = std::os::unix::net::UnixStream::connect(&path).unwrap();
        stream.write_all(b"command\tplugins").unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert_eq!(reply, "0\nok");
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), b"command\tplugins");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_paths_and_shell_are_unchanged() {
        let home = Path::new("/Users/k");
        assert_eq!(config_dir(home), PathBuf::from("/Users/k/.config/kterm"));
        assert_eq!(data_dir(home), PathBuf::from("/Users/k/Library/Application Support/kterm"));
        assert_eq!(shell_or_default(None), "/bin/zsh");
        assert_eq!(shell_or_default(Some("/bin/bash".into())), "/bin/bash");
    }
}
