use portable_pty::MasterPty;
use std::path::{Path, PathBuf};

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
