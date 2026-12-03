mod setup;
mod state;

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};

const PROMPT: &str = "⚠ Claude Code not connected · run: kterm claude setup";

fn emit(message: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn claude_dir() -> std::path::PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(Into::into)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".claude"))
}

fn main() {
    let mut prompting = false;
    let mut states: HashMap<u64, &'static str> = HashMap::new();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let terminal = message["terminal"].as_u64();
        if let (Some("terminalClosed"), Some(terminal)) = (message["type"].as_str(), terminal) {
            states.remove(&terminal);
        }
        if let (Some("event"), Some(topic), Some(terminal)) = (message["type"].as_str(), message["topic"].as_str(), terminal) {
            if let Some((state, detail)) = state::next_state(topic, &message["data"]) {
                if states.get(&terminal).copied() != state {
                    match state {
                        Some(state) => states.insert(terminal, state),
                        None => states.remove(&terminal),
                    };
                    emit(json!({ "type": "agentState", "terminal": terminal, "agent": "claude", "state": state, "detail": detail }));
                }
            }
        }
        match (message["type"].as_str(), message["topic"].as_str()) {
            (Some("startup"), _) => match setup::state(&claude_dir()) {
                setup::State::NotInstalled => {
                    emit(json!({ "type": "notice", "text": "Claude: Claude Code not found" }));
                    break;
                }
                setup::State::NotConnected => {
                    prompting = true;
                    emit(json!({ "type": "status", "text": PROMPT }));
                }
                setup::State::Connected => {}
            },
            (Some("event"), Some(command @ ("claude.setup" | "claude.setup-replace"))) => {
                let text = match setup::setup(&claude_dir(), command.ends_with("replace")) {
                    Ok(message) => {
                        if std::mem::take(&mut prompting) {
                            emit(json!({ "type": "status", "text": "" }));
                        }
                        message
                    }
                    Err(e) => format!("Claude: {e}"),
                };
                emit(json!({ "type": "notice", "text": text }));
            }
            _ => {}
        }
    }
}
