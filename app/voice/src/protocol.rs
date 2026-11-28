use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Loading,
    Listening,
    Transcribing,
    Paused,
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub enum Event {
    State { state: State },
    Text { text: String },
    Error { message: String },
}

impl Event {
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Pause,
    Resume,
}

impl Command {
    pub fn parse(line: &str) -> Option<Self> {
        match line.trim() {
            "pause" => Some(Command::Pause),
            "resume" => Some(Command::Resume),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_serialise_to_protocol() {
        assert_eq!(Event::Text { text: "hi".into() }.to_line(), r#"{"event":"text","text":"hi"}"#);
        assert_eq!(Event::State { state: State::Listening }.to_line(), r#"{"event":"state","state":"listening"}"#);
        assert_eq!(Event::Error { message: "x".into() }.to_line(), r#"{"event":"error","message":"x"}"#);
    }

    #[test]
    fn commands_parse() {
        assert_eq!(Command::parse("pause\n"), Some(Command::Pause));
        assert_eq!(Command::parse("resume"), Some(Command::Resume));
        assert_eq!(Command::parse("x"), None);
    }
}
