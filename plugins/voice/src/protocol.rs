use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    Command(String),
    Focus(bool),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum RawInput {
    Command { name: String },
    Focus { focused: bool },
}

impl Input {
    pub fn parse(line: &str) -> Option<Self> {
        Some(match serde_json::from_str::<RawInput>(line).ok()? {
            RawInput::Command { name } => Input::Command(name),
            RawInput::Focus { focused } => Input::Focus(focused),
        })
    }
}

pub enum Output {
    Status(String),
    InsertText(String),
}

#[derive(Serialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    text: &'a str,
}

impl Output {
    pub fn to_line(&self) -> String {
        let (kind, text) = match self {
            Output::Status(text) => ("status", text),
            Output::InsertText(text) => ("insertText", text),
        };
        serde_json::to_string(&Line { kind, text }).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum State {
    Downloading,
    Loading,
    Listening,
    Transcribing,
    Paused,
    Error,
}

pub fn status_text(state: State, detail: &str) -> String {
    let label = match state {
        State::Downloading => "⬇",
        State::Loading => "⏳ loading",
        State::Listening => "🎙 listening",
        State::Transcribing => "✍ transcribing",
        State::Paused => "⏸ paused",
        State::Error => "⚠",
    };
    format!("{label} {detail}").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inputs() {
        assert_eq!(Input::parse(r#"{"type":"command","name":"toggle"}"#), Some(Input::Command("toggle".into())));
        assert_eq!(Input::parse(r#"{"type":"focus","focused":false}"#), Some(Input::Focus(false)));
        assert_eq!(Input::parse(r#"{"type":"x"}"#), None);
        assert_eq!(Input::parse("junk"), None);
    }

    #[test]
    fn outputs_serialise() {
        assert_eq!(Output::Status("🎙 listening".into()).to_line(), r#"{"type":"status","text":"🎙 listening"}"#);
        assert_eq!(Output::InsertText("hi".into()).to_line(), r#"{"type":"insertText","text":"hi"}"#);
    }

    #[test]
    fn status_texts() {
        assert_eq!(status_text(State::Downloading, "42%"), "⬇ 42%");
        assert_eq!(status_text(State::Error, "no mic"), "⚠ no mic");
        assert_eq!(status_text(State::Listening, ""), "🎙 listening");
    }
}
