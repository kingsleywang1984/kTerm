use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufRead, Write};

fn needs_you(data: &Value) -> bool {
    match data["notification_type"].as_str() {
        Some(kind) => kind == "permission_prompt" || kind == "elicitation_dialog",
        None => data["message"].as_str().is_some_and(|m| m.to_lowercase().contains("permission")),
    }
}

fn next_badge(waiting: &mut HashSet<Option<u64>>, terminal: Option<u64>, topic: &str, data: &Value) -> Option<Option<&'static str>> {
    let badge = match topic {
        "claude.stop" => Some("done"),
        "claude.notification" if needs_you(data) => Some("waiting"),
        "claude.postToolUse" if waiting.contains(&terminal) => None,
        "claude.userPromptSubmit" | "claude.sessionEnd" => None,
        _ => return None,
    };
    if badge == Some("waiting") {
        waiting.insert(terminal);
    } else {
        waiting.remove(&terminal);
    }
    Some(badge)
}

fn main() {
    let mut out = std::io::stdout().lock();
    let mut waiting = HashSet::new();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let terminal = message["terminal"].as_u64();
        if message["type"] == "terminalClosed" {
            waiting.remove(&terminal);
        }
        let (Some("event"), Some(topic)) = (message["type"].as_str(), message["topic"].as_str()) else { continue };
        if let Some(state) = next_badge(&mut waiting, terminal, topic, &message["data"]) {
            let _ = writeln!(out, "{}", json!({ "type": "badge", "terminal": message["terminal"], "state": state }));
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_follow_claude_events() {
        let mut waiting = HashSet::new();
        let mut next = |topic: &str, data: Value| next_badge(&mut waiting, Some(1), topic, &data);
        assert_eq!(next("claude.stop", json!({})), Some(Some("done")));
        assert_eq!(next("claude.notification", json!({ "notification_type": "idle_prompt", "message": "Claude is waiting for your input" })), None);
        assert_eq!(next("claude.notification", json!({ "notification_type": "auth_success" })), None);
        assert_eq!(next("claude.postToolUse", json!({})), None);
        assert_eq!(next("claude.notification", json!({ "notification_type": "permission_prompt" })), Some(Some("waiting")));
        assert_eq!(next("claude.postToolUse", json!({})), Some(None));
        assert_eq!(next("claude.notification", json!({ "message": "Claude needs your permission to use Bash" })), Some(Some("waiting")));
        assert_eq!(next("claude.notification", json!({ "notification_type": "elicitation_dialog" })), Some(Some("waiting")));
        assert_eq!(next("claude.userPromptSubmit", json!({})), Some(None));
        assert_eq!(next("claude.sessionEnd", json!({})), Some(None));
        assert_eq!(next("claude.other", json!({})), None);
    }
}
