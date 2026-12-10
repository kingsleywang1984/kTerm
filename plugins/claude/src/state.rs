use serde_json::Value;
use std::collections::HashMap;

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

#[derive(Default)]
pub struct Tracker {
    states: HashMap<u64, &'static str>,
    ended: HashMap<u64, String>,
}

impl Tracker {
    pub fn event(&mut self, terminal: u64, topic: &str, data: &Value) -> Option<(Option<&'static str>, Option<String>)> {
        let session = data["session_id"].as_str();
        let (state, detail) = match topic {
            "claude.sessionStart" | "claude.statusline" => {
                if topic == "claude.sessionStart" {
                    self.ended.remove(&terminal);
                } else if session.is_some() && self.ended.get(&terminal).map(String::as_str) == session {
                    return None;
                }
                if self.states.contains_key(&terminal) {
                    return None;
                }
                (Some("idle"), None)
            }
            _ => next_state(topic, data)?,
        };
        if let ("claude.sessionEnd", Some(session)) = (topic, session) {
            self.ended.insert(terminal, session.to_string());
        }
        if self.states.get(&terminal).copied() == state {
            return None;
        }
        match state {
            Some(state) => self.states.insert(terminal, state),
            None => self.states.remove(&terminal),
        };
        Some((state, detail))
    }

    pub fn forget(&mut self, terminal: u64) {
        self.states.remove(&terminal);
        self.ended.remove(&terminal);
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

    #[test]
    fn a_seen_session_is_idle_until_its_hooks_say_otherwise() {
        let mut tracker = Tracker::default();
        let a = json!({ "session_id": "a" });
        assert_eq!(tracker.event(1, "claude.statusline", &a), Some((Some("idle"), None)));
        assert_eq!(tracker.event(1, "claude.statusline", &a), None);
        assert_eq!(tracker.event(1, "claude.userPromptSubmit", &a), Some((Some("busy"), None)));
        assert_eq!(tracker.event(1, "claude.sessionStart", &a), None);
        assert_eq!(tracker.event(1, "claude.sessionEnd", &a), Some((None, None)));
        assert_eq!(tracker.event(1, "claude.statusline", &a), None);
        assert_eq!(tracker.event(1, "claude.sessionStart", &json!({ "session_id": "b" })), Some((Some("idle"), None)));
        tracker.forget(1);
        assert_eq!(tracker.event(1, "claude.stop", &a), Some((Some("idle"), None)));
    }
}
