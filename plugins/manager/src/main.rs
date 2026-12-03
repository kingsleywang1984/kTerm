use serde_json::{Value, json};
use std::io::Write;

#[cfg(unix)]
mod app;

fn emit(message: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn status(text: &str) {
    emit(json!({ "type": "status", "text": text }));
}

fn main() {
    #[cfg(unix)]
    app::run();
    #[cfg(not(unix))]
    status("⚠ manager: not supported on this platform");
}
