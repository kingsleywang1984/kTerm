#[cfg(unix)]
fn main() {
    use std::io::Read;
    let (Some(topic), Some(socket), Some(terminal)) =
        (std::env::args().nth(1), std::env::var_os("KTERM_SOCKET"), std::env::var("KTERM_TERMINAL_ID").ok())
    else {
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut body = Vec::new();
        if !std::io::IsTerminal::is_terminal(&stdin) && stdin.take(1 << 20).read_to_end(&mut body).is_ok() {
            let _ = tx.send(body);
        }
    });
    let mut body = rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap_or_default();
    if body.is_empty() {
        body.extend_from_slice(b"{}");
    }
    let _ = send(std::path::Path::new(&socket), &topic, &terminal, &body);
}

#[cfg(not(unix))]
fn main() {}

#[cfg(unix)]
fn send(socket: &std::path::Path, topic: &str, terminal: &str, body: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(std::time::Duration::from_millis(500)))?;
    stream.write_all(format!("{topic}\t{terminal}\n").as_bytes())?;
    stream.write_all(body)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn sends_header_and_body() {
        let dir = std::env::temp_dir().join(format!("kterm-send-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.sock");
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            listener.accept().unwrap().0.read_to_end(&mut bytes).unwrap();
            bytes
        });
        send(&path, "tool.statusline", "7", b"{\"a\":1}").unwrap();
        assert_eq!(reader.join().unwrap(), b"tool.statusline\t7\n{\"a\":1}");
        assert!(send(&dir.join("missing.sock"), "t", "7", b"{}").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
