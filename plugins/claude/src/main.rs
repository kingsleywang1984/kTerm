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

fn resume_for(sessions: &mut HashMap<u64, Vec<(String, String)>>, terminal: u64, topic: &str, data: &Value) -> Option<Value> {
    let session = data["session_id"].as_str();
    let stack = sessions.entry(terminal).or_default();
    match topic {
        "claude.sessionStart" => {
            let session = session?;
            let cwd = data["cwd"].as_str().filter(|c| std::path::Path::new(c).is_absolute())?;
            stack.retain(|(id, _)| id != session);
            stack.push((session.to_string(), cwd.to_string()));
        }
        "claude.sessionEnd" => match stack.iter().position(|(id, _)| Some(id.as_str()) == session) {
            Some(index) if index + 1 == stack.len() => _ = stack.pop(),
            None if stack.is_empty() => {}
            Some(index) => {
                stack.remove(index);
                return None;
            }
            None => return None,
        },
        _ => return None,
    }
    Some(match stack.last() {
        Some((id, cwd)) => json!({ "type": "resume", "terminal": terminal, "cwd": cwd, "command": ["claude", "--resume", id] }),
        None => json!({ "type": "resume", "terminal": terminal, "command": null }),
    })
}

fn claude_dir() -> std::path::PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(Into::into)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".claude"))
}

fn main() {
    let mut prompting = false;
    let mut states: HashMap<u64, &'static str> = HashMap::new();
    let mut sessions: HashMap<u64, Vec<(String, String)>> = HashMap::new();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let terminal = message["terminal"].as_u64();
        if let (Some("terminalClosed"), Some(terminal)) = (message["type"].as_str(), terminal) {
            states.remove(&terminal);
            sessions.remove(&terminal);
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
            if let Some(resume) = resume_for(&mut sessions, terminal, topic, &message["data"]) {
                emit(resume);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn resume(terminal: u64, cwd: &str, id: &str) -> Option<Value> {
        Some(json!({ "type": "resume", "terminal": terminal, "cwd": cwd, "command": ["claude", "--resume", id] }))
    }

    #[test]
    fn session_start_reports_resume_and_session_end_clears() {
        let mut sessions = HashMap::new();
        let start = |id: &str| json!({ "session_id": id, "cwd": "/work/app", "source": "startup" });
        let clear = Some(json!({ "type": "resume", "terminal": 1, "command": null }));
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionStart", &start("a")), resume(1, "/work/app", "a"));
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionStart", &json!({ "session_id": "a", "cwd": "app" })), None);
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionStart", &json!({ "session_id": "a" })), None);
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionStart", &json!({ "cwd": "/work/app" })), None);
        assert_eq!(resume_for(&mut sessions, 1, "claude.stop", &start("a")), None);
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionEnd", &json!({ "session_id": "a" })), clear);
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionEnd", &json!({ "reason": "exit" })), clear);
    }

    #[test]
    fn nested_sessions_resume_the_outer_one_when_the_inner_ends() {
        let mut sessions = HashMap::new();
        let event = |id: &str, cwd: &str| json!({ "session_id": id, "cwd": cwd });
        resume_for(&mut sessions, 1, "claude.sessionStart", &event("a", "/outer"));
        resume_for(&mut sessions, 1, "claude.sessionStart", &event("b", "/inner"));
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionEnd", &event("b", "/inner")), resume(1, "/outer", "a"));
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionEnd", &event("a", "/outer")), Some(json!({ "type": "resume", "terminal": 1, "command": null })));
        resume_for(&mut sessions, 1, "claude.sessionStart", &event("a", "/outer"));
        resume_for(&mut sessions, 1, "claude.sessionStart", &event("b", "/inner"));
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionEnd", &event("a", "/outer")), None);
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionEnd", &event("x", "/outer")), None);
        assert_eq!(resume_for(&mut sessions, 1, "claude.sessionEnd", &event("b", "/inner")), Some(json!({ "type": "resume", "terminal": 1, "command": null })));
    }
}
