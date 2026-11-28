use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const MODEL_NAME: &str = "ggml-large-v3-turbo-q5_0.bin";
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin";

static MODEL_DOWNLOAD: Mutex<()> = Mutex::new(());

pub fn ensure_model(progress: impl Fn(u8)) -> Result<PathBuf, String> {
    let model = models_dir().join(MODEL_NAME);
    let _guard = MODEL_DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
    if !model_ready(&model) {
        download(MODEL_URL, &model, progress)?;
    }
    Ok(model)
}

fn models_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/k-shell/models")
}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

fn model_ready(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() > 0) && !part_path(path).exists()
}

fn download(url: &str, dest: &Path, progress: impl Fn(u8)) -> Result<(), String> {
    let part = part_path(dest);
    let result = (|| {
        std::fs::create_dir_all(dest.parent().ok_or("invalid model path")?).map_err(|e| e.to_string())?;
        let mut response = reqwest::blocking::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(30))
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?;
        let total = response.content_length().unwrap_or(0);
        let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 1024 * 1024];
        let (mut written, mut last) = (0u64, u8::MAX);
        loop {
            let n = response.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            written += n as u64;
            let percent = if total > 0 { (written * 100 / total) as u8 } else { 0 };
            if percent != last {
                last = percent;
                progress(percent);
            }
        }
        std::fs::rename(&part, dest).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

struct Running {
    child: Child,
    stdin: ChildStdin,
    stopped: Arc<AtomicBool>,
}

impl Running {
    fn kill(mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub struct VoiceManager {
    running: Mutex<Option<Running>>,
    epoch: AtomicU64,
    paused: AtomicBool,
}

impl VoiceManager {
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    pub fn start(
        &self,
        epoch: u64,
        program: &Path,
        args: &[String],
        on_event: impl Fn(String) + Send + 'static,
        on_exit: impl FnOnce(bool) + Send + 'static,
    ) -> Result<(), String> {
        let mut running = self.running.lock().unwrap();
        if epoch != self.epoch() {
            return Ok(());
        }
        if let Some(previous) = running.take() {
            previous.kill();
        }
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        if self.paused.load(Ordering::SeqCst) {
            let _ = writeln!(stdin, "pause");
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let watched = stopped.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                on_event(line);
            }
            on_exit(watched.load(Ordering::SeqCst));
        });
        *running = Some(Running { child, stdin, stopped });
        Ok(())
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.send("pause");
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.send("resume");
    }

    fn send(&self, line: &str) {
        if let Some(running) = self.running.lock().unwrap().as_mut() {
            let _ = writeln!(running.stdin, "{line}");
        }
    }

    pub fn stop(&self) {
        let mut running = self.running.lock().unwrap();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if let Some(previous) = running.take() {
            previous.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU8;
    use std::time::{Duration, Instant};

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

    const NOT_EXITED: u8 = 0;
    const EXPECTED: u8 = 1;
    const UNEXPECTED: u8 = 2;

    fn start(mgr: &VoiceManager, script: &str) -> (Arc<Mutex<Vec<String>>>, Arc<AtomicU8>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let exit = Arc::new(AtomicU8::new(NOT_EXITED));
        let (sink, flag) = (lines.clone(), exit.clone());
        mgr.start(
            mgr.epoch(),
            Path::new("/bin/sh"),
            &["-c".into(), script.into()],
            move |line| sink.lock().unwrap().push(line),
            move |expected| flag.store(if expected { EXPECTED } else { UNEXPECTED }, Ordering::SeqCst),
        )
        .unwrap();
        (lines, exit)
    }

    #[test]
    fn events_are_forwarded_line_by_line() {
        let mgr = VoiceManager::default();
        let (lines, _) = start(&mgr, r#"echo '{"event":"state","state":"listening"}'; echo '{"event":"text","text":"hi"}'; sleep 5"#);
        assert!(wait_until(|| lines.lock().unwrap().len() == 2));
        assert_eq!(lines.lock().unwrap()[1], r#"{"event":"text","text":"hi"}"#);
        mgr.stop();
    }

    #[test]
    fn send_reaches_stdin() {
        let mgr = VoiceManager::default();
        let (lines, _) = start(&mgr, "read l; echo \"$l\"; sleep 5");
        mgr.send("pause");
        assert!(wait_until(|| lines.lock().unwrap().first().map(String::as_str) == Some("pause")));
        mgr.stop();
    }

    #[test]
    fn stop_kills_and_reports_expected() {
        let mgr = VoiceManager::default();
        let (_, exit) = start(&mgr, "sleep 30");
        mgr.stop();
        assert!(wait_until(|| exit.load(Ordering::SeqCst) == EXPECTED));
    }

    #[test]
    fn exit_without_stop_emits_error() {
        let mgr = VoiceManager::default();
        let (_, exit) = start(&mgr, "exit 1");
        assert!(wait_until(|| exit.load(Ordering::SeqCst) == UNEXPECTED));
    }

    #[test]
    fn start_twice_replaces_process() {
        let mgr = VoiceManager::default();
        let (_, first) = start(&mgr, "sleep 30");
        let (_, second) = start(&mgr, "sleep 30");
        assert!(wait_until(|| first.load(Ordering::SeqCst) == EXPECTED));
        assert_eq!(second.load(Ordering::SeqCst), NOT_EXITED);
        mgr.stop();
    }

    #[test]
    fn concurrent_starts_leave_one_process() {
        let mgr = Arc::new(VoiceManager::default());
        let exits: Vec<_> = (0..4)
            .map(|_| {
                let mgr = mgr.clone();
                std::thread::spawn(move || start(&mgr, "sleep 30").1)
            })
            .map(|h| h.join().unwrap())
            .collect();
        assert!(wait_until(|| exits.iter().filter(|e| e.load(Ordering::SeqCst) == EXPECTED).count() == 3));
        assert_eq!(exits.iter().filter(|e| e.load(Ordering::SeqCst) == UNEXPECTED).count(), 0);
        mgr.stop();
    }

    #[test]
    fn truncated_download_is_rejected() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.bin", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut conn, _) = listener.accept().unwrap();
            let _ = conn.read(&mut [0u8; 1024]);
            let _ = conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc");
        });
        let dir = tempfile::TempDir::new().unwrap();
        let dest = dir.path().join("m.bin");
        assert!(download(&url, &dest, |_| {}).is_err());
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }

    #[test]
    fn start_requested_before_stop_does_not_spawn() {
        let mgr = VoiceManager::default();
        let epoch = mgr.epoch();
        mgr.stop();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        mgr.start(epoch, Path::new("/bin/sh"), &["-c".into(), "echo started; sleep 5".into()], move |l| sink.lock().unwrap().push(l), |_| {})
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(lines.lock().unwrap().is_empty());
    }

    #[test]
    fn pause_before_spawn_reaches_the_new_process() {
        let mgr = VoiceManager::default();
        mgr.pause();
        let (lines, _) = start(&mgr, "read l; echo \"$l\"; sleep 5");
        assert!(wait_until(|| lines.lock().unwrap().first().map(String::as_str) == Some("pause")));
        mgr.stop();
    }

    #[test]
    fn part_file_is_not_a_model() {
        let dir = tempfile::TempDir::new().unwrap();
        let model = dir.path().join("m.bin");
        std::fs::write(&model, b"").unwrap();
        assert!(!model_ready(&model));
        std::fs::write(&model, b"weights").unwrap();
        assert!(model_ready(&model));
        std::fs::write(dir.path().join("m.bin.part"), b"partial").unwrap();
        assert!(!model_ready(&model));
    }
}
