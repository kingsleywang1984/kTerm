mod setup;
mod usage;

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LATE_STATUSLINE: Duration = Duration::from_secs(2);

enum Input {
    Line(String),
    Tick,
    Eof,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn emit(message: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn notice(text: &str) {
    emit(json!({ "type": "notice", "text": text }));
}

fn claude_dir() -> std::path::PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(Into::into)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".claude"))
}

#[derive(Default)]
struct Statuses(HashMap<Option<u64>, String>);

impl Statuses {
    fn send(&mut self, terminal: Option<u64>, mut status: Value) {
        status["type"] = json!("status");
        if let Some(terminal) = terminal {
            status["terminal"] = json!(terminal);
        }
        let line = status.to_string();
        if self.0.get(&terminal) != Some(&line) {
            emit(status);
            self.0.insert(terminal, line);
        }
    }

    fn limits(&mut self, limits: &usage::Limits) {
        self.send(None, json!({ "items": usage::limit_items(limits, now()) }));
    }
}

fn main() {
    let (tx, rx) = mpsc::channel();
    let ticks = tx.clone();
    std::thread::spawn(move || {
        while ticks.send(Input::Tick).is_ok() {
            std::thread::sleep(Duration::from_secs(60));
        }
    });
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tx.send(Input::Line(line));
        }
        let _ = tx.send(Input::Eof);
    });
    let mut limits = None;
    let mut ended: HashMap<Option<u64>, (String, Instant)> = HashMap::new();
    let mut warned = false;
    let mut statuses = Statuses::default();
    for input in rx {
        let line = match input {
            Input::Eof => break,
            Input::Tick => {
                if let Some(limits) = &limits {
                    statuses.limits(limits);
                }
                continue;
            }
            Input::Line(line) => line,
        };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let terminal = message["terminal"].as_u64();
        match (message["type"].as_str(), message["topic"].as_str()) {
            (Some("startup"), _) => {
                statuses.0.clear();
                match setup::state(&claude_dir()) {
                    setup::State::NotInstalled => {
                        notice("Claude usage: Claude Code not found");
                        break;
                    }
                    setup::State::NotConnected => {
                        warned = true;
                        statuses.send(None, json!({ "text": "⚠ Claude Code not connected · run \"$KTERM_SEND\" claude-usage.setup" }));
                    }
                    setup::State::Connected => {}
                }
            }
            (Some("event"), Some(command @ ("claude-usage.setup" | "claude-usage.setup-replace"))) => {
                match setup::setup(&claude_dir(), command.ends_with("replace")) {
                    Ok(message) => {
                        notice(&message);
                        if std::mem::take(&mut warned) {
                            statuses.send(None, json!({ "text": "" }));
                        }
                    }
                    Err(e) => notice(&format!("Claude usage: {e}")),
                }
            }
            (Some("event"), Some("claude.statusline")) => {
                let session = message["data"]["session_id"].as_str();
                let late = ended
                    .get(&terminal)
                    .is_some_and(|(id, at)| Some(id.as_str()) == session && at.elapsed() < LATE_STATUSLINE);
                if late {
                    continue;
                }
                if std::mem::take(&mut warned) {
                    statuses.send(None, json!({ "text": "" }));
                }
                let items: Vec<_> = usage::context_item(&message["data"]).into_iter().collect();
                statuses.send(terminal, json!({ "items": items }));
                if let Some(latest) = usage::limits(&message["data"]) {
                    statuses.limits(&latest);
                    limits = Some(latest);
                }
            }
            (Some("event"), Some("claude.sessionEnd")) => {
                if let Some(session) = message["data"]["session_id"].as_str() {
                    ended.insert(terminal, (session.to_string(), Instant::now()));
                }
                statuses.send(terminal, json!({ "items": [] }));
            }
            (Some("terminalClosed"), _) => {
                ended.remove(&terminal);
                statuses.0.remove(&terminal);
            }
            _ => {}
        }
    }
}
