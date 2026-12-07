use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MODEL_NAME: &str = "ggml-large-v3-turbo-q5_0.bin";
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin";
const KOKORO_NAME: &str = "kokoro-multi-lang-v1_1";
const KOKORO_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-multi-lang-v1_1.tar.bz2";
const KOKORO_UNUSED: &[&str] = &["espeak-ng-data", "dict"];

pub fn ensure_model(progress: impl Fn(u8)) -> Result<PathBuf, String> {
    let model = models_dir().join(MODEL_NAME);
    if !model_ready(&model) {
        download(MODEL_URL, &model, progress)?;
    }
    Ok(model)
}

pub fn ensure_kokoro(progress: impl Fn(u8)) -> Result<PathBuf, String> {
    let dir = models_dir().join(KOKORO_NAME);
    if !dir_ready(&dir) {
        let archive = models_dir().join(format!("{KOKORO_NAME}.tar.bz2"));
        if !model_ready(&archive) {
            download(KOKORO_URL, &archive, progress)?;
        }
        extract(&archive, &dir)?;
        let _ = std::fs::remove_file(&archive);
    }
    Ok(dir)
}

fn models_dir() -> PathBuf {
    std::env::var_os("KTERM_DATA_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join("Library/Application Support/kterm"))
        .join("models")
}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

fn model_ready(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() > 0) && !part_path(path).exists()
}

fn dir_ready(dir: &Path) -> bool {
    dir.is_dir() && !part_path(dir).exists()
}

fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    let part = part_path(dest);
    let _ = std::fs::remove_dir_all(&part);
    let result = (|| {
        std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
        let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
        let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(file));
        for entry in tar.entries().map_err(|e| e.to_string())? {
            let mut entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path().map_err(|e| e.to_string())?.into_owned();
            if path.components().nth(1).is_some_and(|c| KOKORO_UNUSED.iter().any(|u| c.as_os_str() == *u)) {
                continue;
            }
            entry.unpack_in(&part).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_dir_all(dest);
        std::fs::rename(part.join(KOKORO_NAME), dest).map_err(|e| e.to_string())
    })();
    let _ = std::fs::remove_dir_all(&part);
    result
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

#[cfg(test)]
mod tests {
    use super::*;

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
