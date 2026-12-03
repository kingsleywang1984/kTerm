use serde_json::Value;

fn needs_you(data: &Value) -> bool {
    match data["notification_type"].as_str() {
        Some(kind) => kind == "permission_prompt" || kind == "elicitation_dialog",
        None => data["message"].as_str().is_some_and(|m| m.to_lowercase().contains("permission")),
    }
}

pub fn next_state(topic: &str, data: &Value) -> Option<(Option<&'static str>, Option<String>)> {
    match topic {
        "claude.userPromptSubmit" | "claude.postToolUse" => Some((Some("busy"), None)),
        "claude.stop" => Some((Some("idle"), None)),
        "claude.notification" if needs_you(data) => Some((Some("waiting"), data["message"].as_str().map(String::from))),
        "claude.sessionEnd" => Some((None, None)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_hooks_to_agent_states() {
        let none = json!({});
        assert_eq!(next_state("claude.userPromptSubmit", &none), Some((Some("busy"), None)));
        assert_eq!(next_state("claude.postToolUse", &none), Some((Some("busy"), None)));
        assert_eq!(next_state("claude.stop", &none), Some((Some("idle"), None)));
        assert_eq!(next_state("claude.sessionEnd", &none), Some((None, None)));
        let permission = json!({ "notification_type": "permission_prompt", "message": "Claude needs your permission to use Bash" });
        assert_eq!(next_state("claude.notification", &permission), Some((Some("waiting"), Some("Claude needs your permission to use Bash".into()))));
        let idle = json!({ "notification_type": "idle_prompt", "message": "Claude is waiting for your input" });
        assert_eq!(next_state("claude.notification", &idle), None);
        assert_eq!(next_state("claude.other", &none), None);
    }
}
