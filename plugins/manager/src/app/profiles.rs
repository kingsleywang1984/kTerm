use serde_json::{Value, json};

pub struct Profile {
    pub agent: &'static str,
    pub mode: &'static str,
    pub meta: Value,
    pub instructions: &'static str,
}

pub fn profile_for(agent_name: &str) -> Option<Profile> {
    match agent_name {
        "@agentclientprotocol/claude-agent-acp" => Some(Profile {
            agent: "Claude",
            mode: "default",
            meta: json!({"claudeCode":{"options":{"settingSources":[],"tools":["Read","Glob","Grep"],"strictMcpConfig":true}}}),
            instructions: "CLAUDE.md",
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_for_known_and_unknown_names() {
        let claude = profile_for("@agentclientprotocol/claude-agent-acp").unwrap();
        assert_eq!(claude.mode, "default");
        assert_eq!(
            claude.meta,
            json!({"claudeCode":{"options":{"settingSources":[],"tools":["Read","Glob","Grep"],"strictMcpConfig":true}}})
        );
        assert_eq!(claude.instructions, "CLAUDE.md");
        assert!(profile_for("@agentclientprotocol/codex-acp").is_none());
        assert!(profile_for("@example/other-acp").is_none());
    }
}
